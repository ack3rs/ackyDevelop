//! Notifications in the bottom-right corner (#15). Successes fade after a
//! few seconds; failures stay, with their full output, until closed.
//! Nothing here bounces the Dock icon (Ackers' rule). Every message is also
//! a line in the Activity log, which is where earlier ones are found; some
//! (git's successes) go only there.

use egui::{Align2, Id, RichText};
use egui_phosphor::regular as icon;

use crate::activity::{self, Kind};
use crate::{theme, widgets};

/// How long a success stays, in seconds.
const SUCCESS_SECS: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub title: String,
    /// Detail, such as git's output (selectable, monospace).
    pub body: String,
    pub error: bool,
    /// egui time it appeared (successes expire from it).
    at: Option<f64>,
}

/// The most messages kept in `said`.
const KEPT: usize = 200;

#[derive(Default)]
pub struct Toasts {
    /// Showing in the corner.
    pub list: Vec<Toast>,
    /// Every message, shown or only logged, oldest first: the newest few
    /// hundred, for tests and for code that asks what was last said.
    pub said: Vec<Toast>,
    next: u64,
    ids: Vec<u64>,
}

impl Toasts {
    pub fn success(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.success_as(Kind::Info, title, body);
    }

    pub fn error(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.error_as(Kind::Info, title, body);
    }

    /// A success, logged in Activity with the icon for `kind`.
    pub fn success_as(&mut self, kind: Kind, title: impl Into<String>, body: impl Into<String>) {
        let (title, body) = (title.into(), body.into());
        activity::note(kind, log_line(&title, &body));
        self.push(title, body, false);
    }

    /// A failure, logged in Activity with the icon for `kind`.
    pub fn error_as(&mut self, kind: Kind, title: impl Into<String>, body: impl Into<String>) {
        let (title, body) = (title.into(), body.into());
        activity::error(kind, log_line(&title, &body));
        self.push(title, body, true);
    }

    /// A success that only goes in the Activity log: no toast.
    pub fn log_only(&mut self, kind: Kind, title: impl Into<String>, body: impl Into<String>) {
        let (title, body) = (title.into(), body.into());
        activity::note(kind, log_line(&title, &body));
        self.remember(Toast {
            title,
            body,
            error: false,
            at: None,
        });
    }

    fn remember(&mut self, toast: Toast) {
        if self.said.len() >= KEPT {
            self.said.remove(0);
        }
        self.said.push(toast);
    }

    /// A success already logged in Activity, in its own words.
    pub fn success_unlogged(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.push(title.into(), body.into(), false);
    }

    pub fn dismiss_title(&mut self, title: &str) {
        for index in (0..self.list.len()).rev() {
            if self.list[index].title == title {
                self.list.remove(index);
                self.ids.remove(index);
            }
        }
    }

    fn push(&mut self, title: String, body: String, error: bool) {
        // Keep the corner tidy: the newest few.
        if self.list.len() >= 4 {
            self.list.remove(0);
            self.ids.remove(0);
        }
        self.next += 1;
        self.ids.push(self.next);
        let toast = Toast {
            title,
            body,
            error,
            at: None,
        };
        self.remember(toast.clone());
        self.list.push(toast);
    }

    /// Draw them stacked above the status bar.
    pub fn show(&mut self, ctx: &egui::Context) {
        if self.list.is_empty() {
            return;
        }
        let c = theme::c();
        let now = ctx.input(|i| i.time);
        let screen = ctx.content_rect();
        let mut bottom = screen.bottom() - theme::STATUS_BAR_HEIGHT - 12.0;
        let mut close = None;
        for (i, toast) in self.list.iter_mut().enumerate().rev() {
            let at = *toast.at.get_or_insert(now);
            if !toast.error && now - at > SUCCESS_SECS {
                close = Some(i);
                continue;
            }
            let area = egui::Area::new(Id::unique(("toast", self.ids[i])))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(screen.right() - 16.0, bottom))
                .pivot(Align2::RIGHT_BOTTOM)
                .show(ctx, |ui| {
                    let (width, body_height) = toast_size(toast.error, &toast.body, screen.size());
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            let (glyph, colour) = if toast.error {
                                (icon::WARNING_CIRCLE, c.red)
                            } else {
                                (icon::CHECK_CIRCLE, c.green)
                            };
                            ui.label(RichText::new(glyph).color(colour));
                            ui.label(crate::theme::title(toast.title.clone()));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::icon_button(ui, icon::X, false, "Close").clicked() {
                                        close = Some(i);
                                    }
                                },
                            );
                        });
                        if !toast.body.trim().is_empty() {
                            egui::ScrollArea::vertical()
                                .id_salt(("toast_body", i))
                                .max_height(body_height)
                                .show(ui, |ui| {
                                    let mut body = toast.body.trim().to_owned();
                                    ui.add(
                                        egui::TextEdit::multiline(&mut body)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(1)
                                            .interactive(true),
                                    );
                                });
                        }
                    });
                });
            bottom = area.response.rect.top() - 8.0;
            if !toast.error {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        if let Some(i) = close {
            self.list.remove(i);
            self.ids.remove(i);
        }
    }
}

/// A toast as one line of the Activity log: its title, and its body's
/// first line when there is one.
fn log_line(title: &str, body: &str) -> String {
    match body.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(first) => format!("{title}: {first}"),
        None => title.to_owned(),
    }
}

/// A toast's width and its body's greatest height. An error with a lot to
/// say (a command's output) gets room to read it: wider, and up to nearly
/// half the window tall, while leaving space around it.
fn toast_size(error: bool, body: &str, screen: egui::Vec2) -> (f32, f32) {
    let (width, height) = (380.0, 160.0);
    let long = body.lines().count() > 4 || body.len() > 240;
    if !(error && long) {
        return (width, height);
    }
    let wide = (screen.x * 0.6).clamp(width, 720.0);
    let tall = (screen.y * 0.5 - 50.0).clamp(height, 450.0);
    (wide, tall)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_error_gets_a_bigger_box() {
        let screen = egui::vec2(1600.0, 1000.0);
        assert_eq!(toast_size(false, "Pushed", screen), (380.0, 160.0));
        assert_eq!(toast_size(true, "Not found", screen), (380.0, 160.0));
        let output = "[error] templates/docs/index.gohtml: SyntaxError\n".repeat(12);
        let (width, height) = toast_size(true, &output, screen);
        assert_eq!((width, height), (720.0, 450.0));
        // A small window still leaves room around it.
        let (width, height) = toast_size(true, &output, egui::vec2(900.0, 600.0));
        assert!(
            width <= 900.0 * 0.6 && height <= 600.0 * 0.5,
            "{width} {height}"
        );
        assert!(width >= 380.0);
    }

    #[test]
    fn toasts_are_logged_in_one_line() {
        assert_eq!(log_line("Pushed main", ""), "Pushed main");
        assert_eq!(
            log_line("Commit failed", "\n  nothing to commit\nmore"),
            "Commit failed: nothing to commit"
        );
    }

    #[test]
    fn keeps_the_newest_messages_said() {
        let mut t = Toasts::default();
        for i in 0..KEPT + 3 {
            t.success(format!("{i}"), "");
        }
        t.log_only(Kind::Git, "Fetched", "");
        assert_eq!(t.said.len(), KEPT);
        assert_eq!(t.said[0].title, "4");
        assert_eq!(t.said.last().unwrap().title, "Fetched");
        assert!(t.list.len() <= 4, "the corner keeps only a few");
    }
}
