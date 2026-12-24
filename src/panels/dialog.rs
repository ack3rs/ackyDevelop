//! One look for every dialog: Rollback, Push, "Save changes?" and the rest.
//!
//! A card with room round it and a soft shadow. At the top an icon in a
//! tinted square (red when the action can't be undone) beside a bold title
//! that asks the question. Then what will happen, then the fields. Then a
//! hairline and the buttons at the right: Cancel, then the action last,
//! filled (red when it can't be undone).

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, RichText, Stroke, Ui, Vec2};
use egui_phosphor::regular as ph;

use crate::theme;

/// What the dialog is for: its icon's colour and its main button's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// An ordinary question or job.
    Ask,
    /// An action that can't be undone, or loses something.
    Danger,
    /// Something to choose about before going on (a warning).
    Caution,
}

impl Tone {
    pub fn colour(self) -> Color32 {
        let c = theme::c();
        match self {
            Self::Ask => c.accent,
            Self::Danger => c.red,
            Self::Caution => c.orange,
        }
    }
}

/// A button in the footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Cancel, Close, Don't Save: plain.
    Plain,
    /// The dialog's action, filled in the accent colour.
    Main,
    /// An action that can't be undone, filled red.
    Danger,
}

/// Icons for the usual dialogs.
pub mod icon {
    pub use egui_phosphor::regular::{
        ARROW_COUNTER_CLOCKWISE as ROLLBACK, ARROW_FAT_LINES_UP as PUSH, BUG as DEBUG,
        FILE_PLUS as NEW_FILE, FLOPPY_DISK as SAVE, FOLDER_PLUS as NEW_PROJECT,
        GIT_BRANCH as BRANCH, GIT_FORK as WORKTREE, MAGIC_WAND as FIX, SWAP as REPLACE,
        TEXT_INDENT as GO_TO_LINE, TRASH as DELETE, WARNING,
    };
}

/// Room inside the card.
const MARGIN: i8 = 20;
/// The icon's square.
const BADGE: f32 = 30.0;

/// The card every dialog is drawn on.
pub fn frame() -> egui::Frame {
    let c = theme::c();
    egui::Frame::new()
        .fill(theme::mix(c.island_bg, c.text, 0.025))
        .stroke(Stroke::new(1.0, theme::mix(c.hairline, c.text, 0.08)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(MARGIN))
        .shadow(egui::Shadow {
            offset: [0, 16],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(140),
        })
}

/// A modal dialog `width` wide, drawn on [`frame`], the window behind
/// dimmed. `add` draws it: [`header`], the body, then [`footer`].
pub fn show<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    egui::Modal::new(egui::Id::unique(id))
        .frame(frame())
        .backdrop_color(Color32::from_black_alpha(110))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui)
        })
}

/// The icon in its tinted square, and the bold title beside it.
pub fn header(ui: &mut Ui, glyph: &str, tone: Tone, title: impl Into<String>) {
    let colour = tone.colour();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(BADGE), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), colour.gamma_multiply(0.16));
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph,
            FontId::new(17.0, theme::icons()),
            colour,
        );
        ui.add(egui::Label::new(theme::title(title)).wrap());
    });
    ui.add_space(8.0);
}

/// Body text, at full brightness.
pub fn text(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(theme::c().text)).wrap());
}

/// A small heading over a list ("Changes lost, staged or not").
pub fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).color(theme::c().text_dim));
}

/// A list of files or things, on a darker well so it reads as one block.
pub fn well<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let c = theme::c();
    egui::Frame::new()
        .fill(theme::mix(c.window_bg, c.island_bg, 0.4))
        .stroke(Stroke::new(1.0, theme::mix(c.hairline, c.window_bg, 0.3)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            add(ui)
        })
        .inner
}

/// A file in a [`well`]: its icon, name and, dim after it, its folder.
pub fn file(ui: &mut Ui, name: &str, folder: &str) {
    let c = theme::c();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let size = ui.text_style_height(&egui::TextStyle::Body);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        let base = name.rsplit('/').next().unwrap_or(name);
        crate::file_icons::paint(
            ui.painter(),
            rect.center(),
            size * 0.9,
            crate::file_icons::for_file(base),
        );
        ui.label(RichText::new(name).color(c.text));
        if !folder.is_empty() {
            ui.label(RichText::new(folder).color(c.text_dim));
        }
    });
}

/// A note with an icon, dim: what undoes it, or what it can't.
pub fn note(ui: &mut Ui, glyph: &str, text: &str) {
    let c = theme::c();
    ui.add_space(2.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(glyph)
                .family(theme::icons())
                .color(c.text_dim),
        );
        ui.add(egui::Label::new(RichText::new(text).color(c.text_dim)).wrap());
    });
}

/// "⌘Z brings it back" or "This cannot be undone", as a [`note`].
pub fn undo_note(ui: &mut Ui, undoable: bool, text: &str) {
    note(
        ui,
        if undoable {
            ph::ARROW_U_UP_LEFT
        } else {
            ph::WARNING
        },
        text,
    );
}

/// A hairline, then the buttons `add` draws, right to left: the action
/// first (it ends up at the right), then Cancel.
pub fn footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let c = theme::c();
    ui.add_space(10.0);
    let y = ui.cursor().top();
    let x = ui.max_rect().x_range();
    let margin = f32::from(MARGIN);
    ui.painter().hline(
        (x.min - margin)..=(x.max + margin),
        y,
        Stroke::new(1.0, theme::mix(c.hairline, c.text, 0.04)),
    );
    ui.add_space(14.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    })
    .inner
}

/// In a [`footer`], after the buttons at the right: buttons at the far
/// left, apart from them (Don't Save).
pub fn aside<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::left_to_right(Align::Center), add)
        .inner
}

/// A footer button, a little larger than a panel's.
pub fn button(ui: &mut Ui, label: &str, kind: Button, enabled: bool) -> egui::Response {
    let c = theme::c();
    let (fill, text) = match kind {
        Button::Plain => (None, c.text),
        // Dark text: the accent is light, and white on it is hard to read.
        Button::Main => (Some(c.accent), c.window_bg),
        Button::Danger => (
            Some(theme::mix(c.red, Color32::BLACK, 0.12)),
            Color32::WHITE,
        ),
    };
    let mut b = egui::Button::new(RichText::new(label).color(text))
        .min_size(Vec2::new(84.0, 30.0))
        .corner_radius(CornerRadius::same(7));
    if let Some(fill) = fill {
        b = b
            .fill(fill)
            .stroke(Stroke::new(1.0, theme::mix(fill, Color32::WHITE, 0.12)));
    }
    ui.add_enabled(enabled, b)
}
