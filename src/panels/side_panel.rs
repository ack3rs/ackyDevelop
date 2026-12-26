//! The left island: whichever tool is picked in the left strip. The Project
//! tool shows the file tree; the others are placeholders for now.

use std::path::{Path, PathBuf};

use egui::{Align, Layout, Ui};
use egui_phosphor::regular as icon;

use super::bookmarks::{self, BookmarksPanel, Nav};
use super::file_tree::FileTree;
use crate::app::SideTool;
use crate::projects::Project;
use crate::widgets;

/// Returns where to go when a file or marker is clicked.
pub fn show(
    ui: &mut Ui,
    tool: SideTool,
    project: &Project,
    tree: &mut FileTree,
    marks: &mut BookmarksPanel,
    active: Option<&Path>,
) -> Option<Nav> {
    match tool {
        SideTool::Project => {
            header(ui, |ui| {
                ui.label(crate::theme::panel_title("Project"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Reload from disk")
                        .clicked()
                    {
                        tree.refresh();
                    }
                });
            });
            let _ = project;
            return tree
                .show(ui, active)
                .map(|path: PathBuf| Nav::Open { path, line: None });
        }
        // These panels need workspace state owned by app.rs; duplicating that
        // plumbing here buys only future confusion.
        SideTool::Commit | SideTool::Structure | SideTool::PullRequests => {}
        SideTool::Bookmarks => return bookmarks::show(ui, marks),
    }
    None
}

/// The header row at the top of every panel, with a hairline under it.
pub fn header(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        add(ui);
    });
    ui.separator();
}

/// One dim line, centred in the remaining space.
pub fn empty(ui: &mut Ui, text: &str) {
    ui.add_space((ui.available_height() / 2.0 - 10.0).max(0.0));
    ui.vertical_centered(|ui| {
        ui.label(widgets::dim(text));
    });
}
