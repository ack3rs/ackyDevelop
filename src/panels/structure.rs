//! The Structure panel (#68): the active file's outline. Clicking an entry
//! goes to it, and the one the caret is in is highlighted.

use egui::{Align2, CornerRadius, FontId, Sense, TextStyle, Ui, vec2};

use super::editor::Doc;
use super::side_panel::{empty, header};
use crate::highlight::{Lang, MAX_HIGHLIGHT_BYTES};
use crate::outline::{self, Entry};
use crate::{theme, widgets};

#[derive(Default)]
pub struct Structure {
    /// The tab, text and language `entries` are for.
    key: Option<(u64, u64, Lang)>,
    entries: Vec<Entry>,
    /// The entry highlighted last frame.
    current: Option<usize>,
    /// The rows on screen: how far down, and how tall.
    view: (f32, f32),
}

/// What was clicked in the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    /// An entry: its line (0-based).
    Line(usize),
    /// Fold every function's body, and nothing else.
    CollapseFunctions,
    /// Unfold every function's body.
    ExpandFunctions,
}

pub fn show(ui: &mut Ui, s: &mut Structure, doc: Option<&Doc>) -> Option<Picked> {
    header(ui, |ui| {
        ui.label(crate::theme::title("Structure"));
    });
    let Some(doc) = doc else {
        empty(ui, "Open a file to see its structure");
        return None;
    };
    if !outline::supported(doc.lang) {
        empty(ui, &format!("No structure for {} files", doc.lang.name()));
        return None;
    }
    if doc.text.len() > MAX_HIGHLIGHT_BYTES {
        empty(ui, "This file is too big to show its structure");
        return None;
    }
    let key = Some((doc.id, doc.revision, doc.lang));
    if s.key != key {
        s.entries = outline::outline(doc.lang, &doc.text);
        s.key = key;
    }
    if s.entries.is_empty() {
        empty(ui, "Nothing to list in this file yet");
        return None;
    }
    let mut picked = None;
    // Fold or unfold just the functions, where the editor folds them.
    let folds = matches!(doc.lang, Lang::Go | Lang::JavaScript);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(folds, |ui| {
            let why = "Functions fold in Go and JavaScript files";
            let collapse = widgets::icon_button(
                ui,
                egui_phosphor::regular::ARROWS_IN_LINE_VERTICAL,
                false,
                "Collapse functions",
            )
            .on_disabled_hover_text(why);
            if collapse.clicked() {
                picked = Some(Picked::CollapseFunctions);
            }
            let expand = widgets::icon_button(
                ui,
                egui_phosphor::regular::ARROWS_OUT_LINE_VERTICAL,
                false,
                "Expand functions",
            )
            .on_disabled_hover_text(why);
            if expand.clicked() {
                picked = Some(Picked::ExpandFunctions);
            }
        });
    });
    ui.add_space(2.0);
    let row_height = theme::panel_row_height(ui);
    let current = outline::at(&s.entries, doc.cursor.0 - 1);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("structure")
        .auto_shrink(false);
    // Keep the caret's entry on screen as it moves; a highlighted item
    // offscreen is a technically correct ghost story.
    if current != s.current
        && let Some(i) = current
    {
        let (top, height) = s.view;
        let y = i as f32 * row_height;
        if y < top || y + row_height > top + height {
            area = area.vertical_scroll_offset((y - height / 2.0).max(0.0));
        }
    }
    s.current = current;
    let mut clicked = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    let entries = &s.entries;
    let shown = area.show_rows(ui, row_height, entries.len(), |ui, rows| {
        for i in rows {
            if row(ui, &entries[i], current == Some(i)).clicked() {
                clicked = Some(entries[i].line);
            }
        }
    });
    s.view = (shown.state.clamped_offset().y, shown.inner_rect.height());
    picked.or(clicked.map(Picked::Line))
}

fn row(ui: &mut Ui, entry: &Entry, current: bool) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), theme::panel_row_height(ui)),
        Sense::click(),
    );
    let painter = ui.painter_at(rect);
    if current {
        painter.rect_filled(rect, CornerRadius::same(4), c.accent_fill);
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, CornerRadius::same(4), c.hover_bg);
    }
    widgets::tree_guides(&painter, rect, rect.left() + 12.0, 14.0, entry.depth);
    let x = rect.left() + 12.0 + entry.depth as f32 * 14.0;
    let y = rect.center().y;
    painter.text(
        egui::pos2(x, y),
        Align2::CENTER_CENTER,
        entry.icon,
        FontId::proportional(13.0),
        c.text_dim,
    );
    painter.text(
        egui::pos2(x + 13.0, y),
        Align2::LEFT_CENTER,
        &entry.name,
        TextStyle::Body.resolve(ui.style()),
        c.project_text,
    );
    response.widget_info(|| {
        let label = format!("{}, {}", entry.name, entry.what);
        egui::WidgetInfo::selected(egui::Role::Button, true, current, label)
    });
    response
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The colour `text` was painted in by `draw`.
    pub(crate) fn painted(text: &str, draw: impl FnMut(&mut Ui)) -> Option<egui::Color32> {
        let ctx = egui::Context::default();
        let mut draw = draw;
        let output = ctx.run_ui(egui::RawInput::default(), |ui| draw(ui));
        let colour = output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == text => {
                Some(t.galley.job.sections[0].format.color)
            }
            _ => None,
        });
        output.drop_without_applying_deltas();
        colour
    }

    #[test]
    fn names_are_in_the_project_trees_colour() {
        let entry = Entry {
            name: "Shop.list".into(),
            what: "function",
            icon: "ƒ",
            depth: 0,
            line: 0,
            end: 1,
        };
        let colour = painted("Shop.list", |ui| {
            row(ui, &entry, false);
        });
        assert_eq!(colour, Some(theme::c().project_text));
    }
}
