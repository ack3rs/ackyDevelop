//! The Activity window: the log in `crate::activity`, floating over the
//! editor so it can stay open while you work. Each line is a time, an icon
//! and a description, newest first. Clear empties the log; collapse leaves
//! the title bar with the newest line; close hides it until the status bar's
//! icon opens it again. With lines from more than one project, each says
//! which, dimmed at its end (#44). Its title bar is in the interface font; the lines
//! are panel content, in the panel font and size (Settings › Appearance).
//! Drag its edges or corners to resize it.

use egui::{Align, Color32, FontId, Id, Layout, RichText, Ui};
use egui_phosphor::regular as icon;

use crate::activity::{self, Entry, Kind, Tone};
use crate::{theme, widgets};

/// How big the window starts, room allowing.
const WIDTH: f32 = 720.0;
const HEIGHT: f32 = 320.0;
/// Smaller than this and it's no use.
const MIN: egui::Vec2 = egui::vec2(320.0, 120.0);

#[derive(Default)]
pub struct State {
    pub open: bool,
    pub collapsed: bool,
    /// Opened by a failure: when it closes by itself (egui time). Gone once
    /// you point at it or open it yourself.
    pub closes_at: Option<f64>,
}

/// How long a window opened by a failure stays, in seconds.
pub const FAILURE_SECS: f64 = 8.0;

/// A failure was logged: show it. Opened this way, the window closes by
/// itself after `FAILURE_SECS`; if you had it open already, it stays.
pub fn open_for_failure(ctx: &egui::Context, state: &mut State) {
    if state.open && state.closes_at.is_none() {
        return;
    }
    state.open = true;
    state.collapsed = false;
    state.closes_at = Some(ctx.input(|i| i.time) + FAILURE_SECS);
}

/// A line's icon and its colour.
pub fn look(kind: Kind, tone: Tone) -> (&'static str, Color32) {
    let c = theme::c();
    let glyph = match kind {
        Kind::Save => icon::FLOPPY_DISK,
        Kind::Reload => icon::ARROW_CLOCKWISE,
        Kind::Plugin => icon::PLUG,
        Kind::Git => icon::GIT_BRANCH,
        Kind::Mcp => icon::ROBOT,
        Kind::Ai => icon::SPARKLE,
        Kind::Language => icon::WRENCH,
        Kind::Fix => icon::MAGIC_WAND,
        Kind::Info => icon::INFO,
    };
    let colour = match (tone, kind) {
        (Tone::Error, _) => c.red,
        (Tone::Warning, _) => c.orange,
        (_, Kind::Git) => c.purple,
        (_, Kind::Mcp | Kind::Ai) => c.green,
        (_, Kind::Plugin | Kind::Language | Kind::Fix) => c.cyan,
        _ => c.text_dim,
    };
    (glyph, colour)
}

/// The text's colour: warnings and errors stand out.
fn text_colour(tone: Tone) -> Color32 {
    let c = theme::c();
    match tone {
        Tone::Plain => c.text,
        Tone::Warning => c.orange,
        Tone::Error => c.red,
    }
}

pub fn show(ctx: &egui::Context, state: &mut State, panel_size: f32) {
    if !state.open {
        return;
    }
    // Open, so whatever it shows has been seen.
    activity::mark_read();
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - 48.0).max(MIN.x);
    let frame = egui::Frame::popup(&ctx.global_style())
        .inner_margin(egui::Margin::symmetric(0, 4))
        .corner_radius(egui::CornerRadius::same(10));
    let window = egui::Window::new("Activity")
        .id(Id::unique("activity_window"))
        .title_bar(false)
        .collapsible(false)
        .frame(frame)
        .default_pos(egui::pos2(
            screen.right() - width - 24.0,
            screen.bottom() - theme::STATUS_BAR_HEIGHT - HEIGHT - 40.0,
        ))
        .default_width(width)
        .min_width(MIN.x);
    // Collapsed, only its width can change: the height is the title bar's.
    let window = if state.collapsed {
        window.resizable([true, false])
    } else {
        window
            .resizable(true)
            .default_height(HEIGHT)
            .min_height(MIN.y)
    };
    let shown = window.show(ctx, |ui| {
        header(ui, state);
        if !state.collapsed {
            theme::panel_fonts(ui, panel_size);
            list(ui);
        }
    });
    if let Some(at) = state.closes_at {
        let touched = shown.is_some_and(|s| s.response.contains_pointer());
        let now = ctx.input(|i| i.time);
        if touched || !state.open {
            // You're reading it, or closed it: it's yours now.
            state.closes_at = None;
        } else if now >= at {
            state.open = false;
            state.closes_at = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
        }
    }
}

fn header(ui: &mut Ui, state: &mut State) {
    let c = theme::c();
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.add_space(12.0);
        ui.label(RichText::new(icon::PULSE).color(c.cyan));
        ui.label(RichText::new("Activity").strong().color(c.text));
        // Collapsed: the newest line beside the title.
        let newest = state.collapsed.then(activity::newest).flatten();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            if widgets::icon_button(ui, icon::X, false, "Close").clicked() {
                state.open = false;
            }
            let (glyph, tip) = if state.collapsed {
                (icon::CORNERS_OUT, "Expand")
            } else {
                (icon::MINUS, "Collapse")
            };
            if widgets::icon_button(ui, glyph, false, tip).clicked() {
                state.collapsed = !state.collapsed;
            }
            let any = activity::len() > 0;
            let clear = ui
                .add_enabled(
                    any,
                    egui::Button::new(format!("{} Clear", icon::TRASH)).frame_when_inactive(false),
                )
                .on_hover_text("Empty the log");
            // Read out by name, not with the icon's character.
            clear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, any, "Clear"));
            if clear.clicked() {
                activity::clear();
            }
            if let Some(entry) = newest {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(8.0);
                    line(ui, &entry, activity::many_projects());
                });
            }
        });
    });
}

fn list(ui: &mut Ui) {
    let count = activity::len();
    // Which project each line is from, once there's more than one (#44).
    let projects = activity::many_projects();
    ui.add(egui::Separator::default().spacing(4.0));
    if count == 0 {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(widgets::dim(
                "Nothing yet. Saves, plugins, git, MCP calls and reloads show here.",
            ));
        });
        // Fill the window, so it keeps the size it was given.
        ui.allocate_space(ui.available_size());
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("activity_list")
        .auto_shrink([false, false])
        .show_rows(ui, row_height(ui), count, |ui, rows| {
            // Only the rows on screen are copied out of the log.
            for entry in activity::rows(rows) {
                ui.horizontal(|ui| {
                    ui.set_min_height(row_height(ui));
                    ui.add_space(14.0);
                    line(ui, &entry, projects);
                });
            }
        });
}

fn row_height(ui: &Ui) -> f32 {
    ui.text_style_height(&egui::TextStyle::Body) + 8.0
}

/// One line: time, icon, description (cut to fit, whole in the tooltip),
/// and the project it's from, dimmed, when `project` and it has one.
fn line(ui: &mut Ui, entry: &Entry, project: bool) {
    let c = theme::c();
    let small = ui.style().text_styles[&egui::TextStyle::Small].size;
    ui.spacing_mut().item_spacing.x = 10.0;
    ui.label(
        RichText::new(&entry.time)
            .font(FontId::monospace(small))
            .color(c.text_dim),
    );
    // The icon font by name: the panel font may have no icons of its own.
    let (glyph, colour) = look(entry.kind, entry.tone);
    let size = ui.text_style_height(&egui::TextStyle::Body);
    ui.label(
        RichText::new(glyph)
            .font(FontId::new(size * 0.85, theme::icons()))
            .color(colour),
    );
    // The project at the right end, so the text is cut before it.
    if let Some(name) = entry.project.as_deref().filter(|_| project) {
        let small = ui.style().text_styles[&egui::TextStyle::Small].size;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(14.0);
            ui.label(RichText::new(name).size(small).color(c.text_dim));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                message(ui, entry);
            });
        });
    } else {
        message(ui, entry);
    }
}

/// The line's text: the whole message on hover (git's output, say), and
/// Copy for it.
fn message(ui: &mut Ui, entry: &Entry) {
    let text = ui
        .add(
            egui::Label::new(RichText::new(&entry.text).color(text_colour(entry.tone)))
                .truncate()
                .sense(egui::Sense::click()),
        )
        .on_hover_text(&entry.detail);
    text.context_menu(|ui| {
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(entry.detail.clone());
            ui.close();
        }
    });
}
