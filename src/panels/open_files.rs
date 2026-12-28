//! The open files as a list at the top of the Project panel: List mode,
//! Settings › Editor › Open files. Each row is the file's icon and name in
//! its Git colour, with its folder dimmed after it, and a dot for unsaved
//! changes that turns into × on hover, as a tab's does. Click a row to show
//! the file; × or a middle click closes it. A right click opens the Project
//! tree's menu for the file (#76).

use std::path::{Path, PathBuf};

use egui::{Align2, CornerRadius, FontId, Sense, TextStyle, Ui, vec2};
use egui_phosphor::regular as icon;

use super::editor::EditorState;
use super::file_tree::{FileTree, tints};
use crate::theme;

/// The list's share of the panel's height before it scrolls, so the tree
/// below it always has room.
const MOST: f32 = 0.4;

pub fn show(ui: &mut Ui, editor: &mut EditorState, tree: &mut FileTree, root: &Path) {
    let c = theme::c();
    super::side_panel::header(ui, |ui| {
        ui.label(theme::panel_title("Open Files"));
        ui.label(crate::widgets::dim(editor.docs.len().to_string()));
    });
    if editor.docs.is_empty() {
        ui.label(crate::widgets::dim("  No files open"));
        ui.add_space(4.0);
        return;
    }
    let mut pick = None;
    let mut close = None;
    // A file picked with the menu's Open.
    let mut opened: Option<PathBuf> = None;
    egui::ScrollArea::vertical()
        .id_salt("open_files")
        .max_height(ui.available_height() * MOST)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, doc) in editor.docs.iter().enumerate() {
                let path = doc.path.as_deref();
                let tint = path.and_then(|p| tree.tint(p, false));
                let mut colour = tint.map_or(c.project_text, |t| tints::colour(t, &c));
                if tint.is_none() && doc.is_dirty() {
                    colour = c.cyan;
                }
                let row = Row {
                    id: doc.id,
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
                    tip: path.map_or_else(|| "Not saved yet".to_owned(), crate::projects::tilde),
                };
                let (click, response) = row.show(ui);
                match click {
                    Click::Select => pick = Some(i),
                    Click::Close => close = Some(doc.id),
                    Click::None => {}
                }
                // Diff tabs and files not saved yet have no file to act on.
                if let Some(path) = path.filter(|_| !doc.is_diff()) {
                    tree.status_request |= response.secondary_clicked();
                    response.context_menu(|ui| tree.file_menu(ui, path, &mut opened));
                }
            }
        });
    if let Some(path) = opened {
        pick = editor
            .docs
            .iter()
            .position(|d| !d.is_diff() && d.path.as_deref() == Some(path.as_path()));
    }
    ui.add_space(4.0);
    if let Some(i) = pick {
        editor.active = i;
        editor.focus_active();
    }
    if let Some(id) = close {
        editor.request_close(id);
    }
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
    /// The document's id, so the row keeps its menu if the list changes.
    id: u64,
    title: String,
    folder: Option<String>,
    icon: Glyph,
    colour: egui::Color32,
    dirty: bool,
    active: bool,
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
        let response = ui.interact(
            rect,
            ui.make_persistent_id(("open_file_row", self.id)),
            Sense::click(),
        );
        let title = self.title.clone();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
        let painter = ui.painter_at(rect);
        if self.active || response.context_menu_opened() {
            painter.rect_filled(rect, CornerRadius::same(4), c.accent_fill);
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(4), c.hover_bg);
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
