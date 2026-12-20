//! One window's own state (#28): its screen, its dialogs and prompts, its
//! palette and its MCP host. Settings, recent projects and the menu bar
//! are the app's, shared by every window.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use super::{DialogFor, Leave, Screen};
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
    /// What MCP clients ask for (#34).
    pub mcp: crate::mcp::host::Host,
    /// The egui viewport this window is drawn in.
    #[expect(dead_code, reason = "read once there are several windows")]
    pub viewport: egui::ViewportId,
}

impl WindowState {
    /// A Welcome window. `sockets`: the MCP host may listen (not in tests).
    pub fn welcome(viewport: egui::ViewportId, sockets: bool) -> Self {
        let mut mcp = crate::mcp::host::Host::default();
        if sockets && let Some(dir) = crate::mcp::socket_dir() {
            mcp.set_dir(dir);
        }
        Self {
            screen: Screen::Welcome(Default::default()),
            dialog: None,
            leaving: None,
            palette: Default::default(),
            queued: Vec::new(),
            mcp,
            viewport,
        }
    }
}
