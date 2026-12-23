//! The Activity window: the log in `crate::activity`, floating over the
//! editor so it can stay open while you work. Each line is a time, an icon
//! and a description, newest first. Clear empties the log; collapse leaves
//! the title bar with the newest line; close hides it until the status bar's
//! icon opens it again.

use egui::{Align, Color32, FontId, Id, Layout, RichText, Ui};
use egui_phosphor::regular as icon;

use crate::activity::{self, Entry, Kind, Tone};
use crate::{theme, widgets};

/// How wide the window is, room allowing.
const WIDTH: f32 = 720.0;
/// The list's greatest height before it scrolls.
const LIST_HEIGHT: f32 = 320.0;

#[derive(Default)]
pub struct State {
    pub open: bool,
    pub collapsed: bool,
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

pub fn show(ctx: &egui::Context, state: &mut State) {
    if !state.open {
        return;
    }
    // Open, so whatever it shows has been seen.
    activity::mark_read();
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - 48.0).max(280.0);
    let frame = egui::Frame::popup(&ctx.global_style())
        .inner_margin(egui::Margin::symmetric(0, 4))
        .corner_radius(egui::CornerRadius::same(10));
    egui::Window::new("Activity")
        .id(Id::unique("activity_window"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .frame(frame)
        .default_pos(egui::pos2(
            screen.right() - width - 24.0,
            screen.bottom() - theme::STATUS_BAR_HEIGHT - LIST_HEIGHT - 80.0,
        ))
        .show(ctx, |ui| {
            ui.set_width(width);
            header(ui, state);
            if !state.collapsed {
                list(ui);
            }
        });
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
                    line(ui, &entry);
                });
            }
        });
    });
}

fn list(ui: &mut Ui) {
    let entries = activity::newest_first();
    ui.add(egui::Separator::default().spacing(4.0));
    if entries.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(widgets::dim(
                "Nothing yet. Saves, plugins, git, MCP calls and reloads show here.",
            ));
        });
        ui.add_space(6.0);
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("activity_list")
        .max_height(LIST_HEIGHT)
        .auto_shrink([false, true])
        .show_rows(ui, row_height(ui), entries.len(), |ui, rows| {
            for entry in &entries[rows] {
                ui.horizontal(|ui| {
                    ui.set_min_height(row_height(ui));
                    ui.add_space(14.0);
                    line(ui, entry);
                });
            }
        });
}

fn row_height(ui: &Ui) -> f32 {
    ui.text_style_height(&egui::TextStyle::Body) + 8.0
}

/// One line: time, icon, description (cut to fit, whole in the tooltip).
fn line(ui: &mut Ui, entry: &Entry) {
    let c = theme::c();
    let small = ui.style().text_styles[&egui::TextStyle::Small].size;
    ui.spacing_mut().item_spacing.x = 10.0;
    ui.label(
        RichText::new(&entry.time)
            .font(FontId::monospace(small))
            .color(c.text_dim),
    );
    let (glyph, colour) = look(entry.kind, entry.tone);
    ui.label(RichText::new(glyph).color(colour));
    ui.add(egui::Label::new(RichText::new(&entry.text).color(text_colour(entry.tone))).truncate())
        .on_hover_text(&entry.text);
}
