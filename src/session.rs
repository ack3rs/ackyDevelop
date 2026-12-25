//! Reopen a project where you left it (#50): its open tabs, each one's
//! caret and scroll position, the active tab, and the side and bottom
//! panels. Kept per project and per machine in `.acky/cache/session.toml`
//! (git-ignored), never committed.

use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE: &str = "session.toml";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Open file tabs, in order.
    pub tabs: Vec<Tab>,
    /// Index into `tabs`.
    pub active: usize,
    /// The side panel shown, by name ("Project"), or none.
    pub side: Option<String>,
    /// The bottom panel shown, by name ("Terminal"), or none.
    pub bottom: Option<String>,
    /// Tool tabs open in the bottom panel, by name, in order (#49).
    pub bottom_tabs: Vec<String>,
    /// Where the window was, so the project reopens there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
}

/// The window's place in points: the top-left of its frame and the size of
/// its content. While maximised or full screen this is the place it had
/// before, which it goes back to when it stops being so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub maximised: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fullscreen: bool,
}

impl Window {
    /// The window as egui sees it now, given what was seen before. None
    /// until the window has a place. `usable` is each screen less its menu
    /// bar and Dock (macOS; empty elsewhere and in tests).
    pub fn seen(
        info: &egui::ViewportInfo,
        before: Option<Window>,
        usable: &[egui::Rect],
    ) -> Option<Window> {
        let (outer, inner) = (info.outer_rect?, info.inner_rect?);
        // On macOS egui reads the zoom state only when the window opens
        // (emilk/egui#3494), so it can't see the window resized by hand
        // or zoomed with the green button. A zoomed window fills its
        // screen's usable area: go by that.
        let maximised = if usable.is_empty() {
            info.maximized == Some(true)
        } else {
            let near = |a: f32, b: f32| (a - b).abs() <= 2.0;
            usable
                .iter()
                .any(|s| near(s.width(), outer.width()) && near(s.height(), outer.height()))
        };
        let fullscreen = info.fullscreen == Some(true);
        let place = match before {
            Some(before) if maximised || fullscreen => before,
            _ => Window {
                x: outer.min.x,
                y: outer.min.y,
                width: inner.width(),
                height: inner.height(),
                ..Default::default()
            },
        };
        Some(Window {
            maximised,
            fullscreen,
            ..place
        })
    }

    /// The window to remember, from what was kept, what was seen last
    /// frame and what is seen now. A new size or place counts once it
    /// holds for two frames, so the sizes a zoom animates through aren't
    /// kept as the one to go back to.
    pub fn settled(
        kept: Option<Window>,
        last: Option<Window>,
        now: Option<Window>,
    ) -> Option<Window> {
        match now {
            Some(w) if w.maximised || w.fullscreen || last == Some(w) => Some(w),
            _ => kept,
        }
    }

    /// Where to put the window on these screens (points, the first is the
    /// main one): where it was if its title bar is on one of them, else
    /// centred on the main screen and no bigger than it.
    pub fn placed(&self, screens: &[egui::Rect]) -> (egui::Pos2, egui::Vec2) {
        let pos = egui::pos2(self.x, self.y);
        let size = egui::vec2(self.width, self.height);
        let title_bar = egui::Rect::from_min_size(pos, egui::vec2(self.width, 28.0));
        let shows = |s: &egui::Rect| {
            let seen = s.intersect(title_bar);
            seen.is_positive() && seen.width() >= 100.0_f32.min(self.width)
        };
        let Some(main) = screens.first() else {
            return (pos, size);
        };
        if screens.iter().any(shows) {
            return (pos, size);
        }
        let size = size.min(main.size());
        (main.center() - size / 2.0, size)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tab {
    /// Relative to the project folder.
    pub path: String,
    /// The caret, 0-based line and column (characters).
    pub line: usize,
    pub column: usize,
    /// Scroll position in points, across and down.
    pub scroll: [f32; 2],
}

/// The saved session, or an empty one.
pub fn load(root: &Path) -> Session {
    std::fs::read_to_string(crate::project_dir::cache_path(root, FILE))
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(root: &Path, session: &Session) {
    if let (Ok(file), Ok(text)) = (
        crate::project_dir::cache_file(root, FILE),
        toml::to_string(session),
    ) {
        let _ = crate::project_dir::write_atomic(&file, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_a_missing_or_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Session::default());
        let session = Session {
            tabs: vec![Tab {
                path: "cmd/main.go".into(),
                line: 12,
                column: 4,
                scroll: [0.0, 180.5],
            }],
            active: 0,
            side: Some("Project".into()),
            bottom: None,
            bottom_tabs: vec!["Git".into()],
            window: Some(Window {
                x: 40.0,
                y: 60.0,
                width: 1400.0,
                height: 900.0,
                maximised: true,
                fullscreen: false,
            }),
        };
        save(dir.path(), &session);
        assert!(dir.path().join(".acky/cache/session.toml").is_file());
        assert_eq!(load(dir.path()), session);
        std::fs::write(dir.path().join(".acky/cache/session.toml"), "not [toml").unwrap();
        assert_eq!(load(dir.path()), Session::default());
    }

    #[test]
    fn an_old_session_without_a_window_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let file = crate::project_dir::cache_file(dir.path(), FILE).unwrap();
        std::fs::write(&file, "active = 0\nbottom_tabs = []\n").unwrap();
        assert_eq!(load(dir.path()).window, None);
        assert_eq!(load(dir.path()), Session::default());
    }

    fn window(x: f32, y: f32) -> Window {
        Window {
            x,
            y,
            width: 1000.0,
            height: 700.0,
            ..Default::default()
        }
    }

    fn screen(x: f32, y: f32, w: f32, h: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    #[test]
    fn a_window_on_a_connected_screen_goes_back_where_it_was() {
        let screens = [
            screen(0.0, 0.0, 1512.0, 982.0),
            screen(1512.0, 0.0, 2560.0, 1440.0),
        ];
        let (pos, size) = window(2000.0, 100.0).placed(&screens);
        assert_eq!(pos, egui::pos2(2000.0, 100.0));
        assert_eq!(size, egui::vec2(1000.0, 700.0));
    }

    #[test]
    fn a_window_on_a_missing_screen_is_centred_on_the_main_one() {
        let screens = [screen(0.0, 0.0, 1600.0, 1000.0)];
        let (pos, size) = window(3000.0, 100.0).placed(&screens);
        assert_eq!(size, egui::vec2(1000.0, 700.0));
        assert_eq!(pos, egui::pos2(300.0, 150.0));
    }

    #[test]
    fn a_window_bigger_than_the_screen_left_is_shrunk_to_fit() {
        let screens = [screen(0.0, 0.0, 800.0, 600.0)];
        let (pos, size) = window(4000.0, 0.0).placed(&screens);
        assert_eq!(size, egui::vec2(800.0, 600.0));
        assert_eq!(pos, egui::pos2(0.0, 0.0));
    }

    #[test]
    fn with_no_screens_known_the_window_goes_where_it_was() {
        let (pos, size) = window(-50.0, 20.0).placed(&[]);
        assert_eq!(pos, egui::pos2(-50.0, 20.0));
        assert_eq!(size, egui::vec2(1000.0, 700.0));
    }

    #[test]
    fn the_window_is_read_from_egui_and_keeps_its_size_while_maximised() {
        let mut info = egui::ViewportInfo::default();
        assert_eq!(Window::seen(&info, None, &[]), None);
        info.outer_rect = Some(screen(10.0, 20.0, 1000.0, 728.0));
        info.inner_rect = Some(screen(10.0, 48.0, 1000.0, 700.0));
        let normal = Window::seen(&info, None, &[]).unwrap();
        assert_eq!(
            normal,
            Window {
                x: 10.0,
                y: 20.0,
                ..window(0.0, 0.0)
            }
        );
        info.maximized = Some(true);
        info.outer_rect = Some(screen(0.0, 0.0, 1512.0, 982.0));
        info.inner_rect = Some(screen(0.0, 0.0, 1512.0, 982.0));
        let zoomed = Window::seen(&info, Some(normal), &[]).unwrap();
        assert_eq!(
            zoomed,
            Window {
                maximised: true,
                ..normal
            }
        );
    }

    #[test]
    fn on_a_mac_maximised_means_filling_the_screen_not_what_egui_last_heard() {
        // egui reads the zoom state on macOS only when the window opens:
        // after that it says "maximised" until the app says otherwise, even
        // once the window is resized by hand.
        let usable = [screen(0.0, 25.0, 1512.0, 900.0)];
        let mut info = egui::ViewportInfo {
            maximized: Some(true),
            outer_rect: Some(screen(100.0, 80.0, 1000.0, 728.0)),
            inner_rect: Some(screen(100.0, 108.0, 1000.0, 700.0)),
            ..Default::default()
        };
        let resized = Window::seen(&info, Some(window(1400.0, 880.0)), &usable).unwrap();
        assert!(!resized.maximised, "{resized:?}");
        assert_eq!(resized.width, 1000.0);
        // The green button, which egui never hears about: the window fills
        // the screen less the menu bar and Dock.
        info.maximized = Some(false);
        info.outer_rect = Some(screen(0.0, 25.0, 1512.0, 900.0));
        info.inner_rect = Some(screen(0.0, 25.0, 1512.0, 900.0));
        let zoomed = Window::seen(&info, Some(resized), &usable).unwrap();
        assert!(zoomed.maximised);
        assert_eq!(zoomed.width, 1000.0, "keeps the size it goes back to");
    }

    #[test]
    fn a_size_counts_once_the_window_stops_changing() {
        // While macOS animates a zoom, each frame is a size on the way.
        let start = window(1000.0, 700.0);
        let step = window(1300.0, 820.0);
        assert_eq!(Window::settled(Some(start), None, Some(step)), Some(start));
        assert_eq!(
            Window::settled(Some(start), Some(step), Some(step)),
            Some(step)
        );
        let zoomed = Window {
            maximised: true,
            ..start
        };
        assert_eq!(
            Window::settled(Some(start), Some(step), Some(zoomed)),
            Some(zoomed)
        );
        assert_eq!(Window::settled(Some(start), None, None), Some(start));
    }
}
