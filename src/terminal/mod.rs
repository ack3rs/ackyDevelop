//! The Terminal panel (#12): Ghostty sessions as tabs in the bottom panel.
//!
//! Shells start on demand: the first time the Terminal panel is shown, not
//! when a project opens. Each tab is its own process with its own folder
//! and scrollback; hiding the panel keeps them running; closing a tab ends
//! its process and closing the project ends them all (sessions kill their
//! child on drop).
//!
//! Other features open named sessions through [`TerminalPanel::open_session`]
//! (Makefile targets, #24, and the builds ⌘B starts).

pub mod input;
pub mod links;
pub mod mouse;
pub mod session;
mod shell;
pub mod view;

use std::path::{Path, PathBuf};

use egui::{Id, Ui};

use crate::settings::Terminal as TermSettings;

use session::{Effect, Session, Spawn};

/// One tab: a running (or exited) session, or the error that stopped it
/// starting, with the spec to retry or restart.
pub struct Tab {
    pub id: u64,
    pub spec: Spawn,
    pub session: Option<Session>,
    pub error: Option<String>,
    pub view: view::ViewState,
    /// Palette the session's colours were last set from.
    colours: Option<crate::theme::Colours>,
    /// When the program last rang the bell (egui time), for the flash.
    bell_at: Option<f64>,
    /// The bell rang while this tab wasn't on screen; cleared when shown.
    pub unseen_bell: bool,
    /// Delve has run in this tab (#60).
    delve: bool,
    /// Shown in its own window (#57), not in the strip.
    pub floating: bool,
}

impl Tab {
    /// The tab's label: the program's title when it set one, else its name.
    pub fn label(&self) -> String {
        let title = self.session.as_ref().and_then(|s| s.title.clone());
        let label = title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| self.spec.name.clone());
        if label.chars().count() > 24 {
            format!("{}…", label.chars().take(23).collect::<String>())
        } else {
            label
        }
    }

    pub fn exited(&self) -> Option<&str> {
        self.session.as_ref().and_then(|s| s.exit.as_deref())
    }

    fn selected_text(&mut self) -> Option<String> {
        let sel = self.view.selection?;
        let lines = self.session.as_mut()?.screen_cells();
        Some(view::selection_text(&lines, sel))
    }

    /// The egui id of this tab's terminal widget (for keyboard focus).
    pub fn widget_id(&self) -> Id {
        widget_id(self.id)
    }
}

/// How long Stop waits after Ctrl-C before killing (#30).
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

fn widget_id(tab: u64) -> Id {
    Id::unique(("terminal", tab))
}

pub struct TerminalPanel {
    root: PathBuf,
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
    /// The first shell has been started (on demand).
    started: bool,
    /// Focus was asked for before any tab existed; the next tab takes it.
    focus_pending: bool,
    /// Tabs being stopped (#30): killed if still running at this time.
    stopping: Vec<(u64, std::time::Instant)>,
    /// Closed tabs whose debugger is still ending (#60): killing it would
    /// leave its build behind. Dropped when done, or at this time.
    closing: Vec<(Session, std::time::Instant)>,
    /// Addresses Delve has printed, by tab, for the app to connect to.
    pub delve: Vec<(u64, std::net::SocketAddr)>,
    /// Settings' Delve path. Shells get the Delve it finds as `DLV`, for
    /// Makefiles: an app started from the Finder has a short PATH (#60).
    pub dlv_path: String,
    /// ⌘F in a terminal (#37): #29's find bar over the scrollback.
    pub find: crate::panels::find_bar::FindBar,
    /// A link ⌘-clicked in a terminal (#148), for the workspace to open.
    pub opened: Option<links::Target>,
}

impl TerminalPanel {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            started: false,
            focus_pending: false,
            stopping: Vec::new(),
            closing: Vec::new(),
            delve: Vec::new(),
            dlv_path: String::new(),
            find: Default::default(),
            opened: None,
        }
    }

    fn delve_env(&self) -> Vec<(String, String)> {
        // One set outside the app stays; a recipe's `$(DLV)` isn't quoted,
        // so a path with a space can't go in it.
        std::env::var_os("DLV")
            .is_none()
            .then(|| crate::dap::find_dlv(&self.dlv_path))
            .flatten()
            .and_then(|p| p.into_os_string().into_string().ok())
            .filter(|p| !p.contains(char::is_whitespace))
            .map(|p| ("DLV".to_owned(), p))
            .into_iter()
            .collect()
    }

    /// Open a new tab and make it active. `cwd` defaults to the project
    /// root; `command` runs instead of an interactive shell. Returns the
    /// tab id. Used by the + button, Makefile targets (#24) and ⌘B.
    pub fn open_session(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        cwd: Option<&Path>,
        command: Option<&str>,
        settings: &TermSettings,
    ) -> u64 {
        self.next_id += 1;
        let spec = Spawn {
            name: name.to_owned(),
            cwd: cwd.unwrap_or(&self.root).to_path_buf(),
            shell: settings.shell.clone(),
            command: command.map(str::to_owned),
            integration: settings.shell_integration,
            env: self.delve_env(),
            cols: 80,
            rows: 24,
        };
        let mut tab = Tab {
            id: self.next_id,
            spec,
            session: None,
            error: None,
            view: Default::default(),
            colours: None,
            bell_at: None,
            unseen_bell: false,
            delve: false,
            floating: false,
        };
        start(&mut tab, ctx);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.started = true;
        if std::mem::take(&mut self.focus_pending) {
            self.focus(ctx);
        }
        self.next_id
    }

    /// Something is running in the tab: its command, or a program started
    /// from its shell.
    pub fn is_busy(&self, id: u64) -> bool {
        self.tabs
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.session.as_ref())
            .is_some_and(Session::busy)
    }

    /// Wait for Delve to finish in `id`, or in tabs already closed, for at
    /// most `limit` (leaving the project: #60).
    pub fn wait_for_delve(&self, id: u64, limit: std::time::Duration) {
        let start = std::time::Instant::now();
        while start.elapsed() < limit
            && (self.is_busy(id) || self.closing.iter().any(|(s, _)| s.busy()))
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Stop a tab's program: Ctrl-C now, and a kill if it's still running
    /// after a few seconds (checked in [`TerminalPanel::pump`]).
    pub fn stop(&mut self, id: u64) {
        if let Some(session) = self
            .tabs
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| t.session.as_mut())
        {
            session.interrupt();
            self.stopping.retain(|(t, _)| *t != id);
            self.stopping
                .push((id, std::time::Instant::now() + STOP_GRACE));
        }
    }

    /// A new interactive shell named `name` that runs `command` as if the
    /// user typed it at the prompt (Makefile targets, #24): the shell stays
    /// open afterwards, with the command in its history. Takes focus.
    pub fn run_typed(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        command: &str,
        settings: &TermSettings,
    ) -> u64 {
        self.type_command(ctx, name, &format!("{command}\r"), settings)
    }

    /// A new interactive shell named `name` with `typed` at its prompt, the
    /// cursor after it. Nothing runs until Enter (#56). Takes focus.
    pub fn type_command(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        typed: &str,
        settings: &TermSettings,
    ) -> u64 {
        let id = self.open_session(ctx, name, None, None, settings);
        if let Some(session) = self.tabs.last_mut().and_then(|t| t.session.as_mut()) {
            session.type_when_ready(typed.as_bytes());
        }
        self.focus(ctx);
        id
    }

    /// A new interactive shell (+, ⌘T) in the active shell's current
    /// folder, falling back to the project root. Takes keyboard focus.
    pub fn new_tab(&mut self, ctx: &egui::Context, settings: &TermSettings) -> u64 {
        let cwd = self
            .current()
            .and_then(|t| t.session.as_ref())
            .and_then(|s| s.cwd())
            .filter(|p| p.is_dir());
        let id = self.open_session(ctx, "Local", cwd.as_deref(), None, settings);
        self.focus(ctx);
        id
    }

    /// Start the first shell the first time the panel is shown.
    pub fn ensure_started(&mut self, ctx: &egui::Context, settings: &TermSettings) {
        if !self.started && self.tabs.is_empty() {
            self.open_session(ctx, "Local", None, None, settings);
        }
    }

    /// Give the active terminal keyboard focus (or the first tab, once the
    /// panel starts it).
    pub fn focus(&mut self, ctx: &egui::Context) {
        match self.current() {
            Some(tab) => ctx.memory_mut(|m| m.request_focus(tab.widget_id())),
            None => self.focus_pending = true,
        }
    }

    /// The active terminal, or its find bar, has keyboard focus.
    pub fn has_focus(&self, ctx: &egui::Context) -> bool {
        self.find.has_focus(ctx)
            || self
                .current()
                .is_some_and(|t| ctx.memory(|m| m.has_focus(t.widget_id())))
    }

    /// ⌘F in the terminal: open the find bar, seeded with a one-line
    /// selection.
    pub fn open_find(&mut self) {
        let selected = self.active_tab().and_then(Tab::selected_text);
        self.find.open_plain(selected);
    }

    /// ⌘G / ⇧⌘G in the terminal: the next older / newer match, or open
    /// the bar if there's nothing to search for yet.
    pub fn find_again(&mut self, older: bool) {
        if !self.find.open || self.find.query.text.is_empty() {
            self.open_find();
            return;
        }
        let text = self.find.query.text.clone();
        if let Some(session) = self.active_tab().and_then(|t| t.session.as_mut()) {
            session.find(&text);
            session.find_go(older);
        }
    }

    /// ⌘F (`older` None), ⌘G or ⇧⌘G in a floating terminal (#57), which
    /// has its own find bar.
    pub fn find_in(
        &mut self,
        id: u64,
        bar: &mut crate::panels::find_bar::FindBar,
        older: Option<bool>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        match older {
            Some(older) if bar.open && !bar.query.text.is_empty() => {
                if let Some(session) = &mut tab.session {
                    session.find(&bar.query.text);
                    session.find_go(older);
                }
            }
            _ => bar.open_plain(tab.selected_text()),
        }
    }

    /// The find bar closed: stop every tab's search.
    pub fn end_find(&mut self, ctx: &egui::Context) {
        self.find.open = false;
        for session in self.tabs.iter_mut().filter_map(|t| t.session.as_mut()) {
            session.find("");
        }
        self.focus(ctx);
    }

    /// Close the active tab (⌘W in the terminal), keeping focus in the
    /// terminal when another tab remains.
    pub fn close_active(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.current().map(|t| t.id) {
            self.close(id);
            self.focus(ctx);
        }
    }

    /// Close a tab, ending its process.
    pub fn close(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            let tab = self.tabs.remove(i);
            if let Some(session) = tab.session.filter(|s| tab.delve && s.busy()) {
                self.closing
                    .push((session, std::time::Instant::now() + STOP_GRACE));
            }
            self.settle_active();
        }
    }

    /// Start a tab's command again (after an error or after it exited).
    pub fn restart(&mut self, id: u64, ctx: &egui::Context, settings: &TermSettings) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.spec.shell = settings.shell.clone();
            tab.spec.integration = settings.shell_integration;
            tab.session = None;
            tab.colours = None;
            start(tab, ctx);
        }
    }

    /// Feed output to every session, shown or not, so background tabs keep
    /// up and their clipboard requests are honoured.
    /// `shown` is whether the Terminal panel is on screen.
    pub fn pump(&mut self, ctx: &egui::Context, shown: bool, notify: bool) {
        // Stop's fallback: kill what ignored Ctrl-C.
        if !self.stopping.is_empty() {
            let now = std::time::Instant::now();
            let tabs = &mut self.tabs;
            self.stopping.retain(|(id, at)| {
                let Some(session) = tabs
                    .iter_mut()
                    .find(|t| t.id == *id)
                    .and_then(|t| t.session.as_mut())
                else {
                    return false;
                };
                if !session.busy() {
                    return false;
                }
                if now >= *at {
                    session.kill();
                    return false;
                }
                true
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if !self.closing.is_empty() {
            let now = std::time::Instant::now();
            self.closing.retain_mut(|(session, until)| {
                session.pump();
                session.busy() && now < *until
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Typing waits for a quiet shell, which no output event announces.
        if self
            .tabs
            .iter()
            .any(|t| t.session.as_ref().is_some_and(Session::is_waiting))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let visible = tab.floating || (shown && i == self.active);
            if visible {
                tab.unseen_bell = false;
            }
            if let Some(session) = &mut tab.session {
                for effect in session.pump() {
                    let bell = BellState {
                        at: &mut tab.bell_at,
                        unseen: &mut tab.unseen_bell,
                        visible,
                        notify,
                    };
                    apply(ctx, bell, effect);
                }
                if let Some(addr) = session.delve.take() {
                    tab.delve = true;
                    self.delve.push((tab.id, addr));
                }
            }
        }
    }

    /// The strip's active terminal; None when it has none (#57: they may
    /// all be floating).
    pub fn current(&self) -> Option<&Tab> {
        self.tabs.get(self.active).filter(|t| !t.floating)
    }

    pub fn active_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active).filter(|t| !t.floating)
    }

    /// Make `id` the strip's active terminal.
    pub fn select(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            self.active = i;
        }
    }

    /// Move a terminal to its own window or back (#57). It keeps its place
    /// among the tabs.
    pub fn set_floating(&mut self, id: u64, floating: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.floating = floating;
            // The strip's find bar stays behind.
            if let Some(session) = &mut tab.session {
                session.find("");
            }
        }
        self.settle_active();
    }

    /// Put keyboard focus in a floating terminal, from its own window.
    pub fn focus_tab(&self, ctx: &egui::Context, id: u64) {
        ctx.memory_mut(|m| m.request_focus(widget_id(id)));
    }

    /// When the active terminal has left the strip, the next one is active,
    /// or the one before.
    fn settle_active(&mut self) {
        if self.current().is_none() {
            let (at, len) = (self.active.min(self.tabs.len()), self.tabs.len());
            let mut near = (at..len).chain((0..at).rev());
            self.active = near.find(|i| !self.tabs[*i].floating).unwrap_or(0);
        }
    }
}

fn start(tab: &mut Tab, ctx: &egui::Context) {
    let wake = {
        let ctx = ctx.clone();
        move || ctx.request_repaint()
    };
    match Session::spawn(&tab.spec, wake) {
        Ok(session) => {
            tab.session = Some(session);
            tab.error = None;
        }
        Err(e) => {
            tab.session = None;
            tab.error = Some(e);
        }
    }
}

/// Where a bell is recorded.
struct BellState<'a> {
    at: &'a mut Option<f64>,
    unseen: &'a mut bool,
    visible: bool,
    /// Settings › Terminal › Notifications.
    notify: bool,
}

fn apply(ctx: &egui::Context, bell: BellState, effect: Effect) {
    match effect {
        Effect::Copy(text) => ctx.copy_text(text),
        Effect::Bell => {
            *bell.at = Some(ctx.input(|i| i.time));
            if !bell.visible {
                *bell.unseen = true;
            }
            // Never bounce the Dock icon (Ackers' rule): the flash and the
            // tab's bell mark are enough.
            ctx.request_repaint();
        }
        // Only while the window is in the background: in front, the
        // output itself is the news. Where notifications can't be posted
        // (unbundled builds) nothing happens: never a Dock bounce.
        Effect::Notify { title, body } => {
            // Any of the app's windows counts (#57).
            let background = ctx.input(|i| {
                let mut windows = i.raw.viewports.values();
                !windows.any(|v| v.focused.unwrap_or(true))
            });
            if bell.notify && background {
                crate::notify::post(&title, &body);
            }
        }
        // A click, not output: `show_body` passes it on.
        Effect::Open(_) => {}
    }
}

/// What the tab body asks for.
pub enum BodyAction {
    Restart(u64),
    /// A link was ⌘-clicked (#148).
    Open(links::Target),
}

/// Draw the active tab's terminal (or its error/exit state).
pub fn show_body(ui: &mut Ui, tab: &mut Tab, settings: &TermSettings) -> Option<BodyAction> {
    // The size comes from the theme (#11).
    let font_size = crate::theme::terminal_font().size;
    let c = crate::theme::c();
    if let Some(error) = tab.error.clone() {
        let mut action = None;
        ui.add_space(8.0);
        ui.label(egui::RichText::new(error).color(c.red));
        if ui.button("Retry").clicked() {
            action = Some(BodyAction::Restart(tab.id));
        }
        return action;
    }
    let Some(session) = &mut tab.session else {
        return None;
    };
    if tab.colours != Some(c) {
        session.set_colours(&c);
        tab.colours = Some(c);
    }
    let mut action = None;
    let exited = session.exit.clone();
    if let Some(msg) = &exited {
        ui.horizontal(|ui| {
            ui.label(crate::widgets::dim(msg));
            if ui.small_button("Restart").clicked() {
                action = Some(BodyAction::Restart(tab.id));
            }
        });
    }
    let id = widget_id(tab.id);
    let rect = ui.available_rect_before_wrap();
    // Paths the shell prints are looked for where it is, then where it started.
    let folders = [tab.spec.cwd.clone()];
    for effect in view::show(ui, id, session, &mut tab.view, font_size, &folders) {
        if let Effect::Open(target) = effect {
            action = Some(BodyAction::Open(target));
            continue;
        }
        let bell = BellState {
            at: &mut tab.bell_at,
            unseen: &mut tab.unseen_bell,
            visible: true,
            notify: settings.notifications,
        };
        apply(ui.ctx(), bell, effect);
    }
    if session.delve.is_some() {
        // Collected in the next frame's pump.
        ui.ctx().request_repaint();
    }
    // Visual bell: the panel's edge flashes in the accent colour.
    if let Some(at) = tab.bell_at {
        let age = (ui.input(|i| i.time) - at) as f32;
        const FLASH: f32 = 0.4;
        if age < FLASH {
            let alpha = 1.0 - age / FLASH;
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                4.0,
                egui::Stroke::new(2.0, c.accent.gamma_multiply(alpha)),
                egui::StrokeKind::Inside,
            );
            ui.ctx().request_repaint();
        } else {
            tab.bell_at = None;
        }
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drawing a terminal reads its output too; Delve's address has to
    /// reach the app whoever read it (#60).
    #[test]
    fn delves_address_is_kept_until_the_panel_collects_it() {
        let ctx = egui::Context::default();
        let mut panel = TerminalPanel::new(&std::env::temp_dir());
        let id = panel.open_session(
            &ctx,
            "t",
            None,
            Some("echo 'API server listening at: 127.0.0.1:9'"),
            &TermSettings::default(),
        );
        // As the view does, until the program has finished.
        let session = panel.tabs[0].session.as_mut().unwrap();
        let start = std::time::Instant::now();
        while session.exit.is_none() && start.elapsed().as_secs() < 10 {
            session.pump();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panel.pump(&ctx, true, false);
        assert_eq!(panel.delve, [(id, "127.0.0.1:9".parse().unwrap())]);
        panel.pump(&ctx, true, false);
        assert_eq!(panel.delve.len(), 1, "once");
    }

    /// Ackers' rule: the app never bounces its Dock icon, for the bell,
    /// notifications or anything else.
    #[test]
    fn nothing_requests_user_attention() {
        let needle = ["Request", "User", "Attention"].concat();
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    assert!(
                        !text.contains(&needle),
                        "{} bounces the Dock icon",
                        path.display()
                    );
                }
            }
        }
    }
}
