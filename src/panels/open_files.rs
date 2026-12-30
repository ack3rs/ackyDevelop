//! The open files as a list at the top of the Project panel: List mode,
//! Settings › Editor › Open files. Each row is the file's icon and name in
//! its Git colour, with its folder dimmed after it, and a dot for unsaved
//! changes that turns into × on hover, as a tab's does. Click a row to show
//! the file; × or a middle click closes it, and the × in the header closes
//! them all (#135). A right click opens the close items (Close, Close
//! Others, Close All, Close Saved), Reveal in Project, then the Project
//! tree's menu for the file (#76, #45).
//!
//! The keyboard (#45): a clicked row keeps focus; ↑/↓ move it, Enter shows
//! that file and goes to it, Delete or ⌘W closes it. Drag a row to reorder
//! the files: the session keeps the order, as it does for tabs.

use std::path::{Path, PathBuf};

use egui::{Align2, CornerRadius, FontId, Key, Sense, TextStyle, Ui, vec2};
use egui_phosphor::regular as icon;

use super::editor::{Closing, EditorState};
use super::file_tree::{FileTree, tints};
use crate::theme;

/// The list's share of the panel's height before it scrolls, so the tree
/// below it always has room.
const MOST: f32 = 0.4;

/// What the keyboard asked of the focused row.
enum Keys {
    Up,
    Down,
    Open,
    Close,
}

pub fn show(ui: &mut Ui, editor: &mut EditorState, tree: &mut FileTree, root: &Path) {
    let c = theme::c();
    let mut close_all = false;
    super::side_panel::header(ui, |ui| {
        ui.label(theme::panel_title("Open Files"));
        ui.label(crate::widgets::dim(editor.docs.len().to_string()));
        if !editor.docs.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close_all = close_all_button(ui).clicked();
            });
        }
    });
    if editor.docs.is_empty() {
        ui.label(crate::widgets::dim("  No files open"));
        ui.add_space(4.0);
        return;
    }
    let mut pick = None;
    let mut close = None;
    let mut closing = None;
    // The keyboard (#45): one focus for the whole list, and the row it's on.
    let list_id = ui.make_persistent_id("open_files_keys");
    let mut cursor = ui
        .data(|d| d.get_temp::<u64>(list_id))
        .filter(|id| editor.docs.iter().any(|d| d.id == *id))
        .or_else(|| editor.docs.get(editor.active).map(|d| d.id));
    let focused = ui.memory(|m| m.has_focus(list_id));
    let mut take_focus = false;
    let mut go = None;
    // Typed while a row has focus: into that file.
    let mut type_on = None;
    // A drag: from, to.
    let mut moved = None;
    // A file picked with the menu's Open.
    let mut opened: Option<PathBuf> = None;
    egui::ScrollArea::vertical()
        .id_salt("open_files")
        .max_height(ui.available_height() * MOST)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let row_id = |ui: &Ui, id: u64| ui.make_persistent_id(("open_file_row", id));
            let top = ui.cursor().top();
            // Each row's height and the gap after it.
            let height = theme::panel_row_height(ui) + ui.spacing().item_spacing.y;
            let count = editor.docs.len();
            // What holds the keyboard focus, said aloud as the row it's on.
            // Under the rows (first), so they still take clicks and drags.
            let said = cursor
                .and_then(|id| editor.docs.iter().find(|d| d.id == id))
                .map(|d| spoken(&d.title(), d.is_dirty()))
                .unwrap_or_default();
            let area = egui::Rect::from_min_size(
                ui.cursor().min,
                vec2(ui.available_width(), height * count as f32),
            );
            let holder = ui.interact(area, list_id, Sense::FOCUSABLE);
            holder.widget_info(|| egui::WidgetInfo::labeled(egui::Role::List, true, &said));
            let at = cursor.and_then(|id| editor.docs.iter().position(|d| d.id == id));
            if focused {
                match keys(ui, list_id) {
                    Some(Keys::Up) => cursor = at.map(|i| editor.docs[i.saturating_sub(1)].id),
                    Some(Keys::Down) => {
                        cursor = at.map(|i| editor.docs[(i + 1).min(count - 1)].id);
                    }
                    Some(Keys::Open) => go = at,
                    Some(Keys::Close) => close = cursor,
                    None => {}
                }
                // Typing goes on into the file, as from the Project tree.
                if ui.input(|i| {
                    i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_)))
                }) {
                    type_on = at;
                }
            }
            for (i, doc) in editor.docs.iter().enumerate() {
                let path = doc.path.as_deref();
                let tint = path.and_then(|p| tree.tint(p, false));
                let mut colour = tint.map_or(c.project_text, |t| tints::colour(t, &c));
                if tint.is_none() && doc.is_dirty() {
                    colour = c.cyan;
                }
                let row = Row {
                    id: row_id(ui, doc.id),
                    title: doc.title(),
                    folder: path.and_then(|p| folder(p, root)),
                    icon: if doc.is_diff() {
                        Glyph::Phosphor(icon::GIT_DIFF, c.cyan)
                    } else {
                        Glyph::File
                    },
                    colour,
                    dirty: doc.is_dirty(),
                    active: i == editor.active,
                    focused: focused && cursor == Some(doc.id),
                    tip: path.map_or_else(|| "Not saved yet".to_owned(), crate::projects::tilde),
                };
                let (click, response) = row.show(ui);
                match click {
                    Click::Select => {
                        pick = Some(i);
                        cursor = Some(doc.id);
                        take_focus = true;
                    }
                    Click::Close => close = Some(doc.id),
                    Click::None => {}
                }
                // Dragged onto another row's place: a line where it lands,
                // and the move when it's let go.
                if (response.dragged() || response.drag_stopped())
                    && let Some(at) = ui.ctx().pointer_interact_pos()
                {
                    let to = (((at.y - top) / height).floor().max(0.0) as usize).min(count - 1);
                    if response.drag_stopped() {
                        moved = Some((i, to));
                    } else {
                        if to != i {
                            let y = top + height * if to > i { to + 1 } else { to } as f32;
                            let stroke = egui::Stroke::new(2.0, c.accent);
                            ui.painter().hline(response.rect.x_range(), y, stroke);
                        }
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                }
                response.context_menu(|ui| {
                    if let Some(what) = super::editor::close_menu(ui, editor) {
                        closing = Some((what, doc.id));
                    }
                    // Diff tabs and files not saved yet have no file to act on.
                    if let Some(path) = path.filter(|_| !doc.is_diff()) {
                        ui.separator();
                        if ui.button("Reveal in Project").clicked() {
                            tree.reveal(path);
                            ui.close();
                        }
                        ui.separator();
                        tree.file_menu(ui, path, &mut opened);
                    }
                });
                if path.is_some() && !doc.is_diff() {
                    tree.status_request |= response.secondary_clicked();
                }
            }
            if take_focus {
                holder.request_focus();
            }
        });
    if let Some(id) = cursor {
        ui.data_mut(|d| d.insert_temp(list_id, id));
    }
    if focused {
        editor.list_focus = cursor;
    }
    if let Some(path) = opened {
        pick = editor
            .docs
            .iter()
            .position(|d| !d.is_diff() && d.path.as_deref() == Some(path.as_path()));
    }
    ui.add_space(4.0);
    if let Some(i) = pick {
        editor.active = i;
    }
    if let Some(i) = go.or(type_on) {
        editor.active = i;
        editor.focus_active();
    }
    if let Some((from, to)) = moved {
        editor.move_doc(from, to);
    }
    if let Some(id) = close {
        editor.request_close(id);
    }
    if let Some((what, id)) = closing {
        let ids = editor.closing(what, id);
        editor.request_close_many(&ids);
    }
    if close_all {
        let ids = editor.closing(Closing::All, 0);
        editor.request_close_many(&ids);
    }
}

/// The header's ×, over the rows' own × and drawn as they are: Close All.
fn close_all_button(ui: &mut Ui) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let close_rect = egui::Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(close_rect, CornerRadius::same(3), c.pressed_bg);
    }
    painter.text(
        close_rect.center(),
        Align2::CENTER_CENTER,
        icon::X,
        theme::panel_icons(-2.0),
        if response.hovered() {
            c.text
        } else {
            c.text_dim
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close All"));
    response.on_hover_text("Close All")
}

/// A row as a screen reader says it: "main.go, unsaved".
fn spoken(title: &str, dirty: bool) -> String {
    if dirty {
        format!("{title}, unsaved")
    } else {
        title.to_owned()
    }
}

/// The list's own keys while it has focus (`id`). ↑/↓ don't move focus out
/// of the list as they would by default.
fn keys(ui: &Ui, id: egui::Id) -> Option<Keys> {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    ui.input_mut(|i| {
        let none = egui::Modifiers::NONE;
        if i.consume_key(none, Key::ArrowUp) {
            Some(Keys::Up)
        } else if i.consume_key(none, Key::ArrowDown) {
            Some(Keys::Down)
        } else if i.consume_key(none, Key::Enter) {
            Some(Keys::Open)
        } else if i.consume_key(none, Key::Delete) || i.consume_key(none, Key::Backspace) {
            Some(Keys::Close)
        } else {
            None
        }
    })
}

/// The file's folder within the project ("deploy/charts"), or None at the
/// top or outside it.
fn folder(path: &Path, root: &Path) -> Option<String> {
    let parent = path.parent()?.strip_prefix(root).ok()?;
    let text = parent.to_string_lossy();
    (!text.is_empty()).then(|| text.into_owned())
}

enum Glyph {
    /// The file's own icon, by its name.
    File,
    Phosphor(&'static str, egui::Color32),
}

struct Row {
    /// From the document's id, so the row keeps its menu and focus if the
    /// list changes.
    id: egui::Id,
    title: String,
    folder: Option<String>,
    icon: Glyph,
    colour: egui::Color32,
    dirty: bool,
    active: bool,
    /// The keyboard is on this row.
    focused: bool,
    tip: String,
}

enum Click {
    None,
    Select,
    Close,
}

impl Row {
    fn show(self, ui: &mut Ui) -> (Click, egui::Response) {
        let c = theme::c();
        let width = ui.available_width();
        let (_, rect) = ui.allocate_space(vec2(width, theme::panel_row_height(ui)));
        // Not focusable itself: the list holds the keyboard for its rows.
        let response = ui.interact(rect, self.id, Sense::CLICK | Sense::DRAG);
        // Said aloud: "main.go, unsaved", and whether it's the one shown.
        let said = spoken(&self.title, self.dirty);
        let active = self.active;
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &said));
        let painter = ui.painter_at(rect);
        if self.active || response.context_menu_opened() {
            painter.rect_filled(rect, CornerRadius::same(4), c.accent_fill);
        } else if response.hovered() || self.focused {
            painter.rect_filled(rect, CornerRadius::same(4), c.hover_bg);
        }
        if self.focused {
            painter.rect_stroke(
                rect.shrink(0.5),
                CornerRadius::same(4),
                egui::Stroke::new(1.0, c.accent),
                egui::StrokeKind::Inside,
            );
        }
        let y = rect.center().y;
        let at = egui::pos2(rect.left() + 14.0, y);
        match self.icon {
            Glyph::File => {
                let icon = crate::file_icons::for_file(&self.title);
                crate::file_icons::paint(&painter, at, 14.0, icon);
            }
            Glyph::Phosphor(glyph, colour) => {
                painter.text(
                    at,
                    Align2::CENTER_CENTER,
                    glyph,
                    theme::panel_icons(1.0),
                    colour,
                );
            }
        }
        // Room on the right for the dot or ×.
        let close_rect =
            egui::Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(16.0, 16.0));
        let font = TextStyle::Body.resolve(ui.style());
        let x = rect.left() + 28.0;
        let name = painter.text(
            egui::pos2(x, y),
            Align2::LEFT_CENTER,
            &self.title,
            font.clone(),
            self.colour,
        );
        if let Some(folder) = &self.folder {
            // Dimmed, and cut short before the ×.
            let room = close_rect.left() - 6.0 - (name.right() + 8.0);
            if room > 20.0 {
                let galley = painter.layout(
                    folder.clone(),
                    FontId::new(font.size * 0.9, font.family.clone()),
                    c.text_dim,
                    f32::INFINITY,
                );
                let clip = egui::Rect::from_min_max(
                    egui::pos2(name.right() + 8.0, rect.top()),
                    egui::pos2(close_rect.left() - 6.0, rect.bottom()),
                );
                ui.painter_at(clip).galley(
                    egui::pos2(clip.left(), y - galley.size().y / 2.0),
                    galley,
                    c.text_dim,
                );
            }
        }
        let close_hovered = ui.rect_contains_pointer(close_rect);
        let glyph = if close_hovered || (response.hovered() && !self.dirty) {
            Some(icon::X)
        } else if self.dirty {
            Some(icon::CIRCLE)
        } else {
            None
        };
        if close_hovered {
            painter.rect_filled(close_rect, CornerRadius::same(3), c.pressed_bg);
        }
        if let Some(glyph) = glyph {
            painter.text(
                close_rect.center(),
                Align2::CENTER_CENTER,
                glyph,
                theme::panel_icons(-2.0),
                c.text_dim,
            );
        }
        let response = response.on_hover_text(&self.tip);
        let click = if response.middle_clicked() || (response.clicked() && close_hovered) {
            Click::Close
        } else if response.clicked() {
            Click::Select
        } else {
            Click::None
        };
        (click, response)
    }
}

#[cfg(test)]
mod tests {
    use super::folder;
    use std::path::Path;

    #[test]
    fn names_the_folder_within_the_project() {
        let root = Path::new("/p");
        assert_eq!(
            folder(Path::new("/p/deploy/charts/values.yaml"), root).as_deref(),
            Some("deploy/charts")
        );
        assert_eq!(folder(Path::new("/p/main.go"), root), None);
        assert_eq!(folder(Path::new("/elsewhere/x.go"), root), None);
    }
}
