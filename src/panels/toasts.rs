//! Notifications in the bottom-right corner (#15): what a git action did.
//! Successes fade after a few seconds; failures stay, with git's output,
//! until closed. Nothing here bounces the Dock icon (Ackers' rule). Each
//! toast is also a line in the Activity log.

use std::time::Instant;

use egui::{Align2, Id, Popup, PopupCloseBehavior, RectAlign, RichText, Ui};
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

/// A message in the bell's list (#68), kept after its toast has gone.
struct Note {
    id: u64,
    title: String,
    body: String,
    error: bool,
    when: Instant,
    unread: bool,
}

/// The most messages the bell keeps.
const KEPT: usize = 200;

#[derive(Default)]
pub struct Toasts {
    pub list: Vec<Toast>,
    /// Every message this session, oldest first.
    notes: Vec<Note>,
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
        if self.notes.len() >= KEPT {
            self.notes.remove(0);
        }
        self.notes.push(Note {
            id: self.next,
            title: title.clone(),
            body: body.trim().to_owned(),
            error,
            when: Instant::now(),
            unread: true,
        });
        self.ids.push(self.next);
        self.list.push(Toast {
            title,
            body,
            error,
            at: None,
        });
    }

    /// The bell in the right-hand strip: a dot when something is unread, and
    /// a list of this session's messages when clicked.
    pub fn bell(&mut self, ui: &mut Ui) {
        let c = theme::c();
        let unread = self.notes.iter().filter(|n| n.unread).count();
        let label = match unread {
            0 => "Notifications".to_owned(),
            n => format!("Notifications ({n} unread)"),
        };
        // A fixed id: the label changes, and the list hangs off it.
        let bell = ui
            .push_id("bell", |ui| {
                widgets::icon_button(ui, icon::BELL, false, &label)
            })
            .inner;
        if unread > 0 {
            let at = bell.rect.right_top() + egui::vec2(-8.0, 8.0);
            ui.painter().circle_filled(at, 3.5, c.accent);
        }
        let list = Popup::from_toggle_button_response(&bell)
            .align(RectAlign::LEFT_START)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.notes_list(ui));
        if list.is_some() && unread > 0 {
            // They've been read now: draw the bell without its dot.
            ui.ctx().request_repaint();
        }
    }

    fn notes_list(&mut self, ui: &mut Ui) {
        ui.set_width(360.0);
        ui.horizontal(|ui| {
            ui.label(crate::theme::title("Notifications"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let any = !self.notes.is_empty();
                if ui
                    .add_enabled(any, egui::Button::new("Clear All"))
                    .clicked()
                {
                    self.notes.clear();
                }
            });
        });
        ui.separator();
        if self.notes.is_empty() {
            ui.label(widgets::dim("No notifications yet"));
            return;
        }
        let c = theme::c();
        egui::ScrollArea::vertical()
            .id_salt("notifications")
            .max_height(420.0)
            .show(ui, |ui| {
                for note in self.notes.iter_mut().rev() {
                    note.unread = false;
                    ui.horizontal(|ui| {
                        let (glyph, colour) = if note.error {
                            (icon::WARNING_CIRCLE, c.red)
                        } else {
                            (icon::CHECK_CIRCLE, c.green)
                        };
                        ui.label(RichText::new(glyph).color(colour));
                        let ago = ago(note.when.elapsed().as_secs());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(widgets::dim(&ago));
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| ui.add(egui::Label::new(&note.title).truncate()),
                            );
                        });
                    });
                    if !note.body.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&note.body).monospace()).wrap());
                    }
                    ui.add_space(6.0);
                }
            });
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
        let mut read = None;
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
                                        read = Some(self.ids[i]);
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
        // Closing one counts as reading it; fading away doesn't.
        if let Some(note) = self.notes.iter_mut().find(|n| Some(n.id) == read) {
            note.unread = false;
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

fn ago(secs: u64) -> String {
    match secs / 60 {
        0 => "just now".to_owned(),
        m @ 1..60 => format!("{m} min ago"),
        m => format!("{} h ago", m / 60),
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
    fn the_bell_keeps_the_newest_messages_and_says_how_old_they_are() {
        let mut t = Toasts::default();
        for i in 0..KEPT + 3 {
            t.success(format!("{i}"), "");
        }
        assert_eq!(t.notes.len(), KEPT);
        assert_eq!(t.notes[0].title, "3");
        assert_eq!(
            [0, 59, 60, 3599, 7300].map(ago),
            ["just now", "just now", "1 min ago", "59 min ago", "2 h ago"]
        );
    }
}
