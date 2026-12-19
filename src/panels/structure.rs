//! The Structure panel (#68): the active file's outline. Clicking an entry
//! goes to it, and the one the caret is in is highlighted.

use egui::{Align2, CornerRadius, FontId, Sense, Ui, vec2};

use super::editor::Doc;
use super::side_panel::{empty, header};
use crate::highlight::{Lang, MAX_HIGHLIGHT_BYTES};
use crate::outline::{self, Entry};
use crate::{theme, widgets};

const ROW: f32 = 22.0;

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

/// Returns the line (0-based) of an entry that was clicked.
pub fn show(ui: &mut Ui, s: &mut Structure, doc: Option<&Doc>) -> Option<usize> {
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
        let y = i as f32 * ROW;
        if y < top || y + ROW > top + height {
            area = area.vertical_scroll_offset((y - height / 2.0).max(0.0));
        }
    }
    s.current = current;
    let mut clicked = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    let entries = &s.entries;
    let shown = area.show_rows(ui, ROW, entries.len(), |ui, rows| {
        for i in rows {
            if row(ui, &entries[i], current == Some(i)).clicked() {
                clicked = Some(entries[i].line);
            }
        }
    });
    s.view = (shown.state.clamped_offset().y, shown.inner_rect.height());
    clicked
}

fn row(ui: &mut Ui, entry: &Entry, current: bool) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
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
        FontId::proportional(13.0),
        c.text,
    );
    response.widget_info(|| {
        let label = format!("{}, {}", entry.name, entry.what);
        egui::WidgetInfo::selected(egui::Role::Button, true, current, label)
    });
    response
}
