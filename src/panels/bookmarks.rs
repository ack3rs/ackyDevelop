//! The Bookmarks panel (#21): Bookmarks, TODOs and Links found in source
//! comments across the project, each section collapsible. Clicking a row
//! opens the file at the marker (or a link's target).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{
    Align2, Color32, CornerRadius, FontId, Role, Sense, TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;

use crate::bookmarks::{self, Index, Kind, LinkTarget, Marker, Scanner};
use crate::theme;
use crate::widgets;

/// What the panel asks the workspace to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Nav {
    /// Open `path`, at `line` (0-based) if given, reusing an open tab.
    Open { path: PathBuf, line: Option<usize> },
    /// Show this message (a link that can't be followed).
    Error(String),
}

/// Per-project panel state. A new project gets a new one, so entries from
/// the previous project never linger.
pub struct BookmarksPanel {
    pub root: PathBuf,
    pub index: Index,
    pub scanner: Scanner,
    collapsed: HashSet<Kind>,
}

impl BookmarksPanel {
    pub fn new(root: &Path, ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self {
            root: root.to_path_buf(),
            index: Index::default(),
            scanner: Scanner::start(root.to_path_buf(), move || ctx.request_repaint()),
            collapsed: HashSet::new(),
        }
    }

    /// Take in finished scans.
    pub fn poll(&mut self) {
        for update in self.scanner.poll() {
            self.index.apply(update);
        }
    }
}

const SECTIONS: [(Kind, &str); 3] = [
    (Kind::Bookmark, "Bookmarks"),
    (Kind::Todo, "TODOs"),
    (Kind::Link, "Links"),
];

fn kind_icon(kind: Kind) -> (&'static str, Color32) {
    let c = theme::c();
    match kind {
        Kind::Bookmark => (icon::BOOKMARK_SIMPLE, c.cyan),
        Kind::Todo => (icon::CHECK_SQUARE, c.orange),
        Kind::Link => (icon::LINK_SIMPLE, c.purple),
    }
}

fn hint(kind: Kind) -> &'static str {
    match kind {
        Kind::Bookmark => "Add // BOOKMARK: name to any file",
        Kind::Todo => "Add // TODO: name, description",
        Kind::Link => "Add // LINK: path/in/project",
    }
}

pub fn show(ui: &mut Ui, panel: &mut BookmarksPanel) -> Option<Nav> {
    let mut nav = None;
    super::side_panel::header(ui, |ui| {
        ui.label(crate::theme::title("Bookmarks"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Rescan the project")
                .clicked()
            {
                panel.scanner.request();
            }
        });
    });
    if !panel.index.ready {
        ui.label(widgets::dim("Scanning the project…"));
        return None;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (kind, title) in SECTIONS {
                let entries = panel.index.entries(kind);
                let open = !panel.collapsed.contains(&kind);
                if section_header(ui, kind, title, entries.len(), open).clicked() {
                    if open {
                        panel.collapsed.insert(kind);
                    } else {
                        panel.collapsed.remove(&kind);
                    }
                }
                if !open {
                    continue;
                }
                if entries.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.label(widgets::dim(hint(kind)).small());
                    });
                }
                for marker in entries {
                    if row(ui, &panel.root, marker).clicked() {
                        nav = Some(navigate(&panel.root, marker));
                    }
                }
                ui.add_space(6.0);
            }
        });
    nav
}

/// Where a marker leads: to its comment, or for a link to its target.
pub fn navigate(root: &Path, marker: &Marker) -> Nav {
    match marker.kind {
        Kind::Link => match bookmarks::resolve_link(root, marker) {
            LinkTarget::File(path) => Nav::Open { path, line: None },
            LinkTarget::Missing(msg) | LinkTarget::OutsideProject(msg) => Nav::Error(msg),
        },
        _ => Nav::Open {
            path: marker.path.clone(),
            line: Some(marker.line),
        },
    }
}

fn section_header(
    ui: &mut Ui,
    kind: Kind,
    title: &str,
    count: usize,
    open: bool,
) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), theme::panel_row_height(ui) + 2.0),
        Sense::click(),
    );
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), c.hover_bg);
    }
    let y = rect.center().y;
    let p = ui.painter();
    crate::widgets::disclosure(p, pos2(rect.left() + 8.0, y), open, c.text_dim);
    let (glyph, colour) = kind_icon(kind);
    p.text(
        pos2(rect.left() + 24.0, y),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(14.0),
        colour,
    );
    p.text(
        pos2(rect.left() + 36.0, y),
        Align2::LEFT_CENTER,
        title,
        TextStyle::Body.resolve(ui.style()),
        c.project_text,
    );
    p.text(
        pos2(rect.right() - 6.0, y),
        Align2::RIGHT_CENTER,
        count.to_string(),
        TextStyle::Small.resolve(ui.style()),
        c.text_dim,
    );
    let label = format!(
        "{title}, {count}, {}",
        if open { "expanded" } else { "collapsed" }
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    response
}

fn row(ui: &mut Ui, root: &Path, marker: &Marker) -> egui::Response {
    let c = theme::c();
    let lines = if marker.description.is_some() {
        3.0
    } else {
        2.0
    };
    let line_height = ui.text_style_height(&TextStyle::Body).max(16.0);
    let body = TextStyle::Body.resolve(ui.style());
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), line_height * lines + 6.0),
        Sense::click(),
    );
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), c.hover_bg);
    }
    let p = ui.painter_at(rect);
    let left = rect.left() + 24.0;
    let mut y = rect.top() + 3.0;
    let (glyph, colour) = kind_icon(marker.kind);
    p.text(
        pos2(left, y + line_height / 2.0),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(13.0),
        colour,
    );
    let text_left = left + 12.0;
    p.text(
        pos2(text_left, y),
        Align2::LEFT_TOP,
        &marker.name,
        body.clone(),
        c.project_text,
    );
    y += line_height;
    if let Some(desc) = &marker.description {
        p.text(
            pos2(text_left, y),
            Align2::LEFT_TOP,
            desc,
            FontId::new(body.size - 1.0, body.family.clone()),
            c.text_dim,
        );
        y += line_height;
    }
    let rel = marker.path.strip_prefix(root).unwrap_or(&marker.path);
    let place = format!("{}:{}", rel.display(), marker.line + 1);
    let name = marker
        .path
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    crate::file_icons::paint(
        &p,
        pos2(text_left + 5.0, y + line_height / 2.0),
        10.0,
        crate::file_icons::for_file(&name),
    );
    p.text(
        pos2(text_left + 13.0, y),
        Align2::LEFT_TOP,
        &place,
        TextStyle::Small.resolve(ui.style()),
        c.text_dim,
    );

    let kind = match marker.kind {
        Kind::Bookmark => "Bookmark",
        Kind::Todo => "TODO",
        Kind::Link => "Link",
    };
    let label = format!("{kind} {}, {place}", marker.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    response.on_hover_text(match &marker.description {
        Some(d) => format!("{}\n{d}\n{place}", marker.name),
        None => place.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::structure::tests::painted;

    #[test]
    fn names_are_in_the_project_trees_colour() {
        let marker = Marker {
            kind: Kind::Bookmark,
            name: "where requests come in".into(),
            description: None,
            path: "/p/main.go".into(),
            line: 3,
        };
        let colour = painted("where requests come in", |ui| {
            row(ui, std::path::Path::new("/p"), &marker);
        });
        assert_eq!(colour, Some(crate::theme::c().project_text));
        let colour = painted("Bookmarks", |ui| {
            section_header(ui, Kind::Bookmark, "Bookmarks", 1, true);
        });
        assert_eq!(colour, Some(crate::theme::c().project_text));
    }
}
