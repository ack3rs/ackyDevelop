//! One window's own state (#28): its screen, its dialogs and prompts, its
//! palette and the MCP calls for its project. Settings, recent projects and the menu bar
//! are the app's, shared by every window.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use super::{Action, DialogFor, Leave, Screen};
use crate::commands::Cmd;

pub struct WindowState {
    pub screen: Screen,
    /// A native file dialog that is still showing, and what it is for.
    pub(crate) dialog: Option<(Receiver<Option<PathBuf>>, DialogFor)>,
    /// Waiting on the user before leaving a workspace with unsaved changes.
    pub(crate) leaving: Option<Leave>,
    /// The command palette (#9).
    pub palette: crate::panels::palette::Palette,
    /// Commands to run at the start of the next frame (palette, tests).
    pub queued: Vec<Cmd>,
    /// What MCP clients ask of this window's project (#34, #28).
    pub mcp: crate::mcp::host::WindowCalls,
    /// The egui viewport this window is drawn in.
    pub viewport: egui::ViewportId,
    /// For its next frame: what the menu or another window asked of it.
    pub actions: Vec<Action>,
    /// Where a new window first appears: outer position and inner size.
    pub place: Option<(egui::Pos2, egui::Vec2)>,
    /// Closed this frame: it goes once every window has been drawn.
    pub closed: bool,
    /// Don't Save was chosen during a Quit: its edits go only if the Quit
    /// does, so a cancelled Quit leaves them (#28).
    pub discard_on_quit: bool,
}

impl WindowState {
    /// A Welcome window.
    pub fn welcome(viewport: egui::ViewportId) -> Self {
        Self {
            screen: Screen::Welcome(Default::default()),
            dialog: None,
            leaving: None,
            palette: Default::default(),
            queued: Vec::new(),
            mcp: Default::default(),
            viewport,
            actions: Vec::new(),
            place: None,
            closed: false,
            discard_on_quit: false,
        }
    }

    /// Edits not yet saved.
    pub fn unsaved(&self) -> bool {
        !self.discard_on_quit
            && matches!(&self.screen, Screen::Workspace(ws) if ws.editor.any_dirty())
    }

    /// The window's title: the project's name, or the app's on Welcome.
    pub fn title(&self) -> String {
        match &self.screen {
            Screen::Workspace(ws) => format!("{} — ackyDevelop", ws.project.name),
            Screen::Welcome(_) => "ackyDevelop".to_owned(),
        }
    }

    /// The Plugin Editor's window (#12), when this window has it open.
    pub fn plugin_window(&mut self) -> Option<&mut crate::panels::plugin_window::PluginWindow> {
        match &mut self.screen {
            Screen::Workspace(ws) => ws.plugin_window.as_deref_mut(),
            Screen::Welcome(w) => w.plugins.as_deref_mut(),
        }
    }

    pub fn close_plugin_window(&mut self) {
        match &mut self.screen {
            Screen::Workspace(ws) => ws.plugin_window = None,
            Screen::Welcome(w) => w.plugins = None,
        }
    }

    /// The project open in this window, or about to open in it.
    pub fn project(&self) -> Option<&std::path::Path> {
        if let Screen::Workspace(ws) = &self.screen {
            return Some(&ws.project.path);
        }
        self.actions.iter().find_map(|a| match a {
            Action::OpenProject(path) => Some(path.as_path()),
            _ => None,
        })
    }
}

/// Every ackyDevelop window: our own title bar under the traffic lights.
pub fn builder() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("ackyDevelop")
        .with_inner_size([1280.0, 840.0])
        .with_min_inner_size([720.0, 480.0])
        // macOS: draw our own title bar under the traffic lights.
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_drag_and_drop(true)
        .with_icon(crate::icon::window_icon())
}
