//! Whole-app tests (#5): drive `AckyDevelop::frame` headlessly with real
//! input events, and press buttons in prompts through the accessibility
//! tree, the way VoiceOver would. Each test works in its own temporary
//! project and never touches the user's settings or recent projects.

use std::fs;
use std::path::PathBuf;

use egui::{
    Event, Key, Modifiers, RawInput, Rect, ViewportCommand, ViewportEvent, ViewportId, accesskit,
    pos2, vec2,
};

use super::*;
use crate::bookmarks::Kind;
use crate::panels::editor::External;

mod editor;
mod floating;
mod git;
mod git_menu;
mod gomod;
mod layout;
mod mcp;
mod plugins;
mod project;
mod run;
mod settings;
// Helpers shared between the feature files.
use {editor::*, run::*};

pub(super) struct Harness {
    ctx: egui::Context,
    app: AckyDevelop,
    dir: PathBuf,
    time: f64,
    /// The accessibility tree from the last frame.
    nodes: Vec<(accesskit::NodeId, accesskit::Node)>,
    /// Window commands the app sent in the last frame.
    commands: Vec<ViewportCommand>,
    /// Text copied to the clipboard, ever.
    copied: Vec<String>,
    /// egui says the root window is full screen.
    fullscreen: bool,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    /// A project with `main.go`, opened, with `main.go` in a tab.
    pub(super) fn new(name: &str) -> Self {
        Self::with_files(name, &[])
    }

    /// Like `new`, with extra project files (relative path, contents).
    pub(super) fn with_files(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("acky-app-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.go"), "package main\n").unwrap();
        for (path, text) in files {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let dir = dir.canonicalize().unwrap();

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        // gopls only where a test asks for it (it's a real process).
        let mut settings = Settings::default();
        settings.languages.use_gopls = false;
        let app = AckyDevelop::for_tests(&ctx, settings);
        let mut h = Self {
            ctx,
            app,
            dir,
            time: 0.0,
            nodes: Vec::new(),
            commands: Vec::new(),
            copied: Vec::new(),
            fullscreen: false,
        };
        let dir = h.dir.clone();
        h.app.reopen(&h.ctx.clone(), dir.clone());
        h.ws().editor.open(&dir.join("main.go"));
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    pub(super) fn ws(&mut self) -> &mut Workspace {
        match &mut self.app.win.screen {
            Screen::Workspace(ws) => ws,
            Screen::Welcome(_) => panic!("expected a workspace"),
        }
    }

    pub(super) fn file(&self) -> String {
        fs::read_to_string(self.dir.join("main.go")).unwrap()
    }

    pub(super) fn doc_text(&mut self) -> String {
        self.ws().editor.active_doc().unwrap().text.clone()
    }

    pub(super) fn run(&mut self, events: Vec<Event>, close_requested: bool) {
        self.time += 0.1;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1200., 800.))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let root = input.viewports.entry(ViewportId::ROOT).or_default();
        root.focused = Some(floating::focused().is_none());
        root.fullscreen = Some(self.fullscreen);
        if close_requested {
            root.events.push(ViewportEvent::Close);
        }
        let app = &mut self.app;
        floating::before_frame(self.time);
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        floating::after_frame(&out);
        self.nodes = out
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|u| u.nodes.clone())
            .unwrap_or_default();
        for command in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.push(text.clone());
            }
        }
        self.commands = out
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        out.drop_without_applying_deltas();
    }

    pub(super) fn frame(&mut self, events: Vec<Event>) {
        self.run(events, false);
    }

    /// Let time pass so the disk check runs.
    pub(super) fn wait(&mut self, seconds: f64) {
        self.time += seconds;
        self.frame(vec![]);
        self.frame(vec![]);
    }

    pub(super) fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    /// Type a line and press Enter (Enter is a key, not text).
    pub(super) fn type_line(&mut self, text: &str) {
        self.type_text(text);
        self.frame(vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }

    pub(super) fn shortcut(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
    }

    /// Run frames until the bookmark scanner has delivered (it runs on a
    /// background thread).
    pub(super) fn wait_for_scan(&mut self, entries: usize) {
        for _ in 0..300 {
            self.frame(vec![]);
            let ws = self.ws();
            let n = [Kind::Bookmark, Kind::Todo, Kind::Link]
                .iter()
                .map(|k| ws.bookmarks.index.entries(*k).len())
                .sum::<usize>();
            if ws.bookmarks.index.ready && n >= entries {
                self.frame(vec![]);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("scan didn't finish");
    }

    /// A prompt is laid out invisibly on its first frame; give it one more.
    pub(super) fn settle(&mut self) {
        self.frame(vec![]);
    }

    pub(super) fn is_disabled(&self, id: accesskit::NodeId) -> bool {
        self.nodes.iter().any(|(i, n)| *i == id && n.is_disabled())
    }

    /// How far down the button labelled `label` is.
    pub(super) fn button_y(&self, label: &str) -> f64 {
        let id = self
            .button(label)
            .unwrap_or_else(|| panic!("{label} on screen"));
        let node = &self.nodes.iter().find(|(i, _)| *i == id).unwrap().1;
        node.bounds().unwrap().y0
    }

    pub(super) fn has_button(&self, label: &str) -> bool {
        self.button(label).is_some()
    }

    pub(super) fn button(&self, label: &str) -> Option<accesskit::NodeId> {
        self.nodes
            .iter()
            .find(|(_, n)| {
                n.role() == accesskit::Role::Button
                    && (n.label() == Some(label) || n.value() == Some(label))
            })
            .map(|(id, _)| *id)
    }

    /// Press a button by its label, as a screen reader would.
    pub(super) fn click(&mut self, label: &str) {
        let node = self
            .button(label)
            .unwrap_or_else(|| panic!("no “{label}” button on screen"));
        self.frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: node,
                data: None,
            },
        )]);
        self.frame(vec![]);
    }
}
