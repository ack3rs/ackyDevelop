//! Windows, dialogs and prompts: opening projects and windows, native file
//! dialogs, leaving with unsaved changes, quitting, the palette and routing
//! MCP calls to their window (#28, #33).
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;

impl AckyDevelop {
    /// Show a native file dialog without blocking the frame.
    ///
    /// The dialog runs its own modal event loop. Started from inside a frame
    /// (a winit event handler) it lets winit receive events re-entrantly,
    /// which aborts the app, e.g. when the window is moved. So it is started
    /// from a thread (rfd hands it to the main queue, outside any handler)
    /// and the answer comes back through a channel.
    pub(super) fn start_dialog(
        &mut self,
        ctx: &egui::Context,
        purpose: DialogFor,
        dialog: impl FnOnce() -> Option<PathBuf> + Send + 'static,
    ) {
        if self.win.dialog.is_some() {
            return; // one at a time
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(dialog());
            ctx.request_repaint();
        });
        self.win.dialog = Some((rx, purpose));
    }

    /// Act on a finished dialog, if any.
    pub(super) fn poll_dialog(&mut self, ctx: &egui::Context) {
        let Some((rx, _)) = &self.win.dialog else {
            return;
        };
        let path = match rx.try_recv() {
            Ok(path) => path,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let Some((_, purpose)) = self.win.dialog.take() else {
            return;
        };
        let Some(path) = path else { return }; // cancelled
        match purpose {
            DialogFor::OpenFolder => self.handle(ctx, Action::OpenProject(path)),
            DialogFor::ImportPlugins => match crate::plugins::import(&path) {
                Ok(plugins) => {
                    let n = crate::panels::plugin_editor::add_imported(
                        &mut self.settings.plugins,
                        plugins,
                    );
                    let noun = if n == 1 { "plugin" } else { "plugins" };
                    if let Screen::Workspace(ws) = &mut self.win.screen {
                        ws.notices
                            .success(
                            format!("Added {n} {noun} to yours"),
                            "Switched off until you've read them: turn each on in the Plugin Editor.",
                        );
                    }
                }
                Err(e) => {
                    if let Screen::Workspace(ws) = &mut self.win.screen {
                        ws.notices.error("Couldn't import plugins", e);
                    }
                }
            },
            DialogFor::ProjectFolder => {
                if let Screen::Welcome(w) = &mut self.win.screen
                    && let Some(dialog) = &mut w.dialog
                {
                    dialog.folder = crate::projects::tilde(&path);
                }
            }
            DialogFor::SaveAs { id, close } => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    // The dialog already confirmed replacing an existing file.
                    let result = ws.editor.doc_mut(id).map(|d| d.write(Some(path)));
                    match result {
                        Some(Ok(())) => {
                            ws.file_tree.refresh();
                            if close {
                                ws.editor.close(id);
                            }
                        }
                        Some(Err(editor::SaveError::Io(e))) => ws.editor.error = Some(e),
                        Some(Err(e)) => ws.editor.error = Some(format!("Could not save: {e:?}")),
                        None => {}
                    }
                }
            }
        }
    }

    pub(super) fn has_unsaved(&self) -> bool {
        self.win.unsaved()
    }

    /// Leave now, or ask first when there are unsaved changes.
    pub(super) fn leave(&mut self, ctx: &egui::Context, leave: Leave) {
        if self.has_unsaved() {
            self.win.leaving = Some(leave);
            return;
        }
        // Remember the tabs for next time (#50).
        if let Screen::Workspace(ws) = &mut self.win.screen {
            ws.save_session(ctx.input(|i| i.time), true);
        }
        match leave {
            // `quit_step` goes on to the next window, or quits.
            Leave::Quit => {}
            Leave::CloseWindow => {
                self.win.closed = true;
                ctx.request_repaint();
            }
            Leave::CloseProject => {
                self.recent.reload();
                self.project_stats.invalidate();
                self.win.screen = Screen::Welcome(Default::default());
                self.win.mcp.reset("The project was closed");
                ctx.send_viewport_cmd(ViewportCommand::Title("ackyDevelop".to_owned()));
            }
            Leave::OpenProject(path) => self.open(ctx, &path),
        }
    }

    /// "Unsaved changes" prompt while leaving.
    pub(super) fn confirm_leave(&mut self, ctx: &egui::Context) {
        let Some(leave) = self.win.leaving.clone() else {
            return;
        };
        let Screen::Workspace(ws) = &mut self.win.screen else {
            self.win.leaving = None;
            return;
        };
        let dirty: Vec<String> = ws
            .editor
            .docs
            .iter()
            .filter(|d| d.is_dirty())
            .map(|d| d.title())
            .collect();
        let verb = match leave {
            Leave::Quit => "quitting",
            Leave::CloseWindow => "closing the window",
            _ => "closing the project",
        };
        let mut choice = 0;
        crate::panels::dialog::show(ctx, "confirm_leave", 440.0, |ui| {
            use crate::panels::dialog::{self, Button, Tone};
            dialog::header(
                ui,
                dialog::icon::SAVE,
                Tone::Ask,
                format!("Save changes before {verb}?"),
            );
            dialog::caption(ui, "Unsaved");
            dialog::well(ui, |ui| {
                for name in &dirty {
                    dialog::file(ui, name, "");
                }
            });
            if let Some(error) = &ws.editor.error {
                ui.label(egui::RichText::new(error).color(theme::c().red));
            }
            dialog::footer(ui, |ui| {
                if dialog::button(ui, "Save All", Button::Main, true).clicked() {
                    choice = 1;
                }
                if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                    choice = 2;
                }
                dialog::aside(ui, |ui| {
                    if dialog::button(ui, "Don’t Save", Button::Plain, true).clicked() {
                        choice = 3;
                    }
                });
            });
        });
        match choice {
            1 => {
                if ws.editor.save_all() {
                    self.win.leaving = None;
                    self.leave(ctx, leave);
                } else if ws.editor.error.is_none() {
                    ws.editor.error =
                        Some("Untitled files need a name: save them with ⌘S first".to_owned());
                }
            }
            2 => {
                self.win.leaving = None;
                // Cancel in any window stops the whole quit, and windows
                // that said Don't Save keep their edits.
                if leave == Leave::Quit {
                    self.quitting = false;
                    for win in std::iter::once(&mut self.win).chain(&mut self.others) {
                        win.discard_on_quit = false;
                    }
                }
            }
            // During a Quit, the edits go only if the Quit does.
            3 if leave == Leave::Quit => {
                self.win.discard_on_quit = true;
                self.win.leaving = None;
                self.leave(ctx, leave);
            }
            3 => {
                ws.editor.docs.clear();
                self.win.leaving = None;
                self.leave(ctx, leave);
            }
            _ => {}
        }
    }

    /// No window on screen or on its way (#28).
    pub(super) fn nothing_shown(&self) -> bool {
        menu::wakes(self.root_open, self.others.len()) && self.opening.is_empty()
    }

    /// `self.win` is the hidden root's empty slot, not a window.
    pub(super) fn in_hidden_root(&self) -> bool {
        !self.root_open && self.win.viewport == egui::ViewportId::ROOT
    }

    /// Open `path` in this window, in place of its project (tests that
    /// switch or reload a project).
    #[cfg(test)]
    pub fn reopen(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.leave(ctx, Leave::OpenProject(path));
    }

    /// Run `f` with window `id` swapped into `self.win` (or the root's).
    pub(super) fn in_window(&mut self, id: egui::ViewportId, f: impl FnOnce(&mut Self)) {
        match self.others.iter().position(|w| w.viewport == id) {
            Some(i) => {
                std::mem::swap(&mut self.win, &mut self.others[i]);
                let scope = self.win.activity_scope();
                f(self);
                drop(scope);
                std::mem::swap(&mut self.win, &mut self.others[i]);
            }
            None => {
                let _scope = self.win.activity_scope();
                f(self);
            }
        }
    }

    /// The window the menu bar acts on.
    pub(super) fn focused_window(&mut self) -> &mut WindowState {
        let id = self.focused;
        match self.others.iter_mut().position(|w| w.viewport == id) {
            Some(i) => &mut self.others[i],
            None => &mut self.win,
        }
    }

    /// The window with `project` open (or opening), if there is one.
    pub(super) fn window_with(&self, project: &Path) -> Option<egui::ViewportId> {
        let same = |p: &Path| p == project || p.canonicalize().is_ok_and(|p| p == project);
        std::iter::once(&self.win)
            .chain(&self.others)
            .chain(&self.opening)
            .filter(|w| !w.closed)
            .find(|w| w.project().is_some_and(same))
            .map(|w| w.viewport)
    }

    /// Open a project (#28): bring its window forward if it's open already;
    /// else in this window from Welcome, or in a new one.
    pub(super) fn open_project(&mut self, ctx: &egui::Context, path: PathBuf) {
        let path = path.canonicalize().unwrap_or(path);
        if let Some(id) = self.window_with(&path) {
            ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
            return;
        }
        match self.win.screen {
            Screen::Welcome(_) if !self.in_hidden_root() => {
                self.leave(ctx, Leave::OpenProject(path));
            }
            _ => self.open_window(ctx, Some(path)),
        }
    }

    /// Open a file macOS handed over (#152): in the window whose project
    /// holds it, else its folder as the project, with the file in a tab.
    pub(super) fn open_file(&mut self, ctx: &egui::Context, file: PathBuf) {
        let file = file.canonicalize().unwrap_or(file);
        if let Screen::Workspace(ws) = &mut self.win.screen
            && file.starts_with(&ws.project.path)
        {
            ws.editor.open(&file);
            return;
        }
        let holder = self
            .others
            .iter_mut()
            .chain(&mut self.opening)
            .filter(|w| !w.closed)
            .find(|w| w.project().is_some_and(|p| file.starts_with(p)));
        if let Some(win) = holder {
            ctx.send_viewport_cmd_to(win.viewport, ViewportCommand::Focus);
            win.actions.push(Action::OpenFile(file));
            ctx.request_repaint_of(win.viewport);
            return;
        }
        let Some(dir) = file.parent().map(Path::to_path_buf) else {
            return;
        };
        self.open_project(ctx, dir);
        // Opened here, from Welcome; or in a new window, on its way.
        match &mut self.win.screen {
            Screen::Workspace(ws) if file.starts_with(&ws.project.path) => ws.editor.open(&file),
            _ => {
                if let Some(win) = self.opening.last_mut() {
                    win.actions.push(Action::OpenFile(file));
                }
            }
        }
    }

    /// A new window: Welcome, or opening `project` (in its own first frame,
    /// so its title and place go to it, not to this window).
    pub(super) fn open_window(&mut self, ctx: &egui::Context, project: Option<PathBuf>) {
        let id = egui::ViewportId::from_hash_of(("window", self.next_window));
        self.next_window += 1;
        let mut win = WindowState::welcome(id);
        // A little down and right of this one, the size it is unzoomed: not
        // the screen's, or the new one would be saved as zoomed (#147).
        let kept = match &self.win.screen {
            Screen::Workspace(ws) => ws.window,
            Screen::Welcome(_) => None,
        };
        let usable = crate::screens::usable();
        win.place = ctx.input(|i| crate::session::Window::beside(i.viewport(), kept, &usable));
        win.actions.extend(project.map(Action::OpenProject));
        self.opening.push(win);
        ctx.request_repaint();
    }

    /// After every window's frame: drop closed windows, show new ones.
    /// Runs in the root pass, where `self.win` is the root's.
    pub(super) fn arrange_windows(&mut self, ctx: &egui::Context) {
        for win in self.others.iter_mut().filter(|w| w.closed) {
            win.mcp.reset("The project was closed");
        }
        self.others.retain(|w| !w.closed);
        if self.win.closed
            && self.others.is_empty()
            && self.opening.is_empty()
            && !menu::runs_without_windows()
        {
            // The last window, and no menu bar to bring one back: quit.
            self.win.closed = false;
            self.allow_close = true;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Close);
            return;
        }
        if self.win.closed {
            // The root window can't go without ending the app: hide it.
            self.win.mcp.reset("The project was closed");
            self.win = WindowState::welcome(egui::ViewportId::ROOT);
            self.root_open = false;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Visible(false));
        }
        for mut win in std::mem::take(&mut self.opening) {
            if self.root_open {
                self.others.push(win);
                continue;
            }
            // The hidden root window takes it.
            win.viewport = egui::ViewportId::ROOT;
            self.win = win;
            self.root_open = true;
            // Not the title of the window that was here before.
            let title = ViewportCommand::Title(self.win.title());
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, title);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Visible(true));
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
            // Not still zoomed or full screen as the window it held was
            // (#147): a new window's size, in the middle of the main
            // screen. A project with a saved place is put there instead,
            // by `place_window` when it opens.
            let root = egui::ViewportId::ROOT;
            let placed = self
                .win
                .project()
                .is_some_and(|p| crate::session::load(p).window.is_some());
            if !placed {
                if ctx.input_for(root, |i| i.viewport().fullscreen == Some(true)) {
                    ctx.send_viewport_cmd_to(root, ViewportCommand::Fullscreen(false));
                }
                ctx.send_viewport_cmd_to(root, ViewportCommand::Maximized(false));
                let size = super::app_window::DEFAULT_SIZE;
                ctx.send_viewport_cmd_to(root, ViewportCommand::InnerSize(size));
                if let Some(main) = crate::screens::list().first() {
                    let size = size.min(main.size());
                    let pos = main.center() - size / 2.0;
                    ctx.send_viewport_cmd_to(root, ViewportCommand::OuterPosition(pos));
                }
            }
            // Seen once its first frames are drawn (one to run what it was
            // opened for, one to draw that).
            self.root_reveal = Some(2);
            ctx.request_repaint();
        }
        let open = |id| {
            (self.root_open && id == egui::ViewportId::ROOT)
                || self.others.iter().any(|w| w.viewport == id)
        };
        if !open(self.focused) {
            self.focused = match self.others.last() {
                Some(w) if !self.root_open => w.viewport,
                _ => egui::ViewportId::ROOT,
            };
        }
    }

    /// ⌘Q (#28): each window with unsaved changes asks in turn, brought to
    /// the front; Cancel in any stops it. Then the app ends.
    pub(super) fn quit_step(&mut self, ctx: &egui::Context) {
        // Any window may be the one swapped into `self.win` just now.
        let hidden_root = !self.root_open;
        let mut windows: Vec<&mut WindowState> = std::iter::once(&mut self.win)
            .chain(&mut self.others)
            .filter(|w| !(hidden_root && w.viewport == egui::ViewportId::ROOT))
            .collect();
        if windows.iter().any(|w| w.leaving.is_some()) {
            return;
        }
        if let Some(win) = windows.iter_mut().find(|w| w.unsaved()) {
            win.leaving = Some(Leave::Quit);
            ctx.send_viewport_cmd_to(win.viewport, ViewportCommand::Focus);
            ctx.request_repaint();
            return;
        }
        let time = ctx.input(|i| i.time);
        for win in windows {
            if let Screen::Workspace(ws) = &mut win.screen {
                ws.save_session(time, true);
            }
        }
        self.quitting = false;
        self.allow_close = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Close);
    }

    /// Draw every window but the root one, each in its own viewport, with
    /// its state swapped into `self.win` while it's drawn.
    pub(super) fn draw_others(&mut self, ctx: &egui::Context) {
        let mut i = 0;
        while i < self.others.len() {
            std::mem::swap(&mut self.win, &mut self.others[i]);
            let mut builder = window_builder().with_title(self.win.title());
            if let Some((pos, size)) = self.win.place {
                builder = builder.with_position(pos).with_inner_size(size);
            }
            ctx.show_viewport_immediate(self.win.viewport, builder, |ui, _class| {
                self.window_frame(ui);
            });
            std::mem::swap(&mut self.win, &mut self.others[i]);
            i += 1;
        }
    }

    /// Draw the palette (before the panels, so its keys don't reach them)
    /// and carry out what was picked.
    pub(super) fn show_palette(&mut self, ctx: &egui::Context) {
        use crate::panels::palette::{self, PaletteAction};
        if !self.win.palette.open {
            return;
        }
        let state = self.command_state(ctx);
        let plugins = match &self.win.screen {
            Screen::Workspace(ws) => ws.plugin_rows(&self.settings),
            Screen::Welcome(_) => Vec::new(),
        };
        let recent_files = match &self.win.screen {
            Screen::Workspace(ws) if self.win.palette.scope == palette::Scope::Recent => {
                ws.recent_files.others(ws.editor.active_path())
            }
            _ => Vec::new(),
        };
        let (shared, file) = match &self.win.screen {
            Screen::Workspace(ws) => (
                Some(ws.index.shared.clone()),
                ws.editor.active_path().map(Path::to_path_buf),
            ),
            Screen::Welcome(_) => (None, None),
        };
        let index = shared.as_ref().and_then(|s| s.read().ok());
        let cx = palette::Context {
            state: &state,
            recent: &self.settings.palette.recent,
            recent_files: &recent_files,
            plugins: &plugins,
            index: index.as_deref(),
            file: file.as_deref(),
        };
        let action = palette::show(ctx, &mut self.win.palette, &cx);
        // Carrying it out may need to write to the index.
        drop(index);
        let Some(action) = action else {
            return;
        };
        match action {
            PaletteAction::Run(cmd) => {
                self.settings.palette.ran(commands::get(cmd).id);
                // Next frame, once focus is back where it was (Undo,
                // Copy… go to whatever had it).
                self.queue(cmd);
                ctx.request_repaint();
            }
            PaletteAction::OpenFile(path, line) => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    ws.editor.open_at(&path, line.map(|l| l - 1));
                    ws.editor.focus_active();
                }
            }
            // The selection is in the document, not in keyboard focus, so
            // it runs straight away.
            PaletteAction::RunPlugin(id) => self.handle(ctx, Action::RunPlugin(id)),
            PaletteAction::OpenSetting(pane, label) => {
                self.settings_ui.reveal(pane, label);
                self.handle(ctx, Action::Settings);
            }
            PaletteAction::GoToLine(line) => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    let active = ws.editor.active;
                    if let Some(doc) = ws.editor.docs.get_mut(active) {
                        doc.go_to_line(line - 1);
                    }
                    ws.editor.focus_active();
                }
            }
        }
    }

    /// Keep the MCP server in step with Settings, and answer its clients
    /// (#34).
    pub(super) fn poll_mcp(&mut self, ctx: &egui::Context) {
        let state = self.command_state(ctx);
        let ws = match &mut self.win.screen {
            Screen::Workspace(ws) => Some(&mut **ws),
            Screen::Welcome(_) => None,
        };
        let commands = self.win.mcp.poll(ctx, ws, &self.settings, &state);
        self.win.queued.extend(commands);
        // A question: this window comes forward to ask, if the app is in
        // front; if it isn't, a notification, never the Dock icon.
        if let Some(text) = self.win.mcp.take_front() {
            let now = self.seen_focus
                || ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)));
            match how_to_ask(self.app_active, now, self.focused == self.win.viewport) {
                Ask::Notify => {
                    crate::notify::post("ackyDevelop", &text);
                }
                Ask::Focus => {
                    ctx.send_viewport_cmd_to(self.win.viewport, ViewportCommand::Focus);
                }
                Ask::Nothing => {}
            }
            ctx.request_repaint();
        }
    }

    /// The open projects, by window, for the MCP server.
    pub(super) fn open_projects(&self) -> Vec<crate::mcp::route::Open<egui::ViewportId>> {
        std::iter::once(&self.win)
            .chain(&self.others)
            .filter(|w| !w.closed)
            .filter_map(|w| match &w.screen {
                Screen::Workspace(ws) => Some(crate::mcp::route::Open {
                    key: w.viewport,
                    name: ws.project.name.clone(),
                    path: ws.project.path.clone(),
                }),
                Screen::Welcome(_) => None,
            })
            .collect()
    }

    /// Keep the one MCP server in step with Settings, and give each call to
    /// the window with its project open (#28). Runs between windows' frames,
    /// with `self.win` the root's.
    pub(super) fn route_mcp(&mut self, ctx: &egui::Context) {
        let open = self.open_projects();
        let named = open.iter().map(|o| (o.name.clone(), o.path.clone()));
        let stopped = self.mcp.sync(ctx, &mut self.settings.mcp, named.collect());
        if stopped {
            for win in std::iter::once(&mut self.win).chain(&mut self.others) {
                win.mcp.reset("The MCP server was turned off");
            }
        }
        for call in self.mcp.take_calls() {
            // Sent just before it went off: never runs.
            if stopped || self.mcp.is_off() {
                let off = Err("The MCP server was turned off".to_owned());
                crate::mcp::host::answer(&call, off);
                continue;
            }
            match crate::mcp::route::route(&open, &call.to) {
                Ok(id) => {
                    hand_over(
                        std::iter::once(&mut self.win).chain(&mut self.others),
                        id,
                        call,
                    );
                    ctx.request_repaint();
                }
                Err(why) => crate::mcp::host::answer(&call, Err(why)),
            }
        }
    }

    pub(super) fn open(&mut self, ctx: &egui::Context, path: &Path) {
        if !path.is_dir() {
            return;
        }
        self.recent.touch(path);
        self.win.mcp.reset("Another project was opened");
        let project = Project::new(path);
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "{} — ackyDevelop",
            project.name
        )));
        let index = crate::index::ProjectIndex::new(path, ctx);
        let mut editor = editor::EditorState::for_project(path, ctx);
        editor.index = Some(index.shared.clone());
        let git = {
            let ctx = ctx.clone();
            crate::git::Repo::open(path, move || ctx.request_repaint())
        };
        editor.git = Some(git.clone());
        self.win.screen = Screen::Workspace(Box::new(Workspace {
            index,
            yaml: crate::yaml_check::project::Scanner::start(path, ctx),
            git,
            branch_popup: Default::default(),
            commit: Default::default(),
            pull_requests: crate::panels::pull_requests::PullRequests::new(path.to_path_buf()),
            github_counts: crate::github::counts::Counts::new(path.to_path_buf()),
            modules: crate::gomod::Modules::real(),
            modules_watched: false,
            modules_dirty: Default::default(),
            modules_menu: (false, egui::Rect::NOTHING),
            notices: Default::default(),
            suggestion_error: None,
            activity: Default::default(),
            breakpoints: crate::dap::load_breakpoints(path),
            watches: crate::panels::debug::Watches::new(crate::dap::load_watches(path)),
            ai: Default::default(),
            watches_saved: crate::dap::load_watches(path),
            debug: None,
            debug_tab: None,
            debug_built: None,
            run_tab: None,
            start_next: None,
            offer: None,
            ask_install_delve: false,
            debug_seen: (0, None),
            debug_sources: Default::default(),
            debug_line: (None, None),
            git_tool: Default::default(),
            merge: None,
            indent_menu: (false, egui::Rect::NOTHING),
            gopls: None,
            gopls_error: None,
            gopls_setting: (false, String::new()),
            gopls_dirty: Default::default(),
            problems: Default::default(),
            file_tree: file_tree::FileTree::new(path),
            breadcrumbs: Default::default(),
            structure: Default::default(),
            rollback: None,
            rolling_back: false,
            bookmarks: bookmarks::BookmarksPanel::new(path, ctx),
            terminal: crate::terminal::TerminalPanel::new(path),
            search: Default::default(),
            project,
            layout: Layout::default(),
            editor,
            last_disk_check: 0.0,
            ask_create_makefile: false,
            was_focused: true,
            session_saved: Default::default(),
            recent_files: crate::recent_files::RecentFiles::load(path),
            history: Default::default(),
            session_checked: 0.0,
            window: None,
            window_seen: None,
            plugins: PluginState::load(path),
            open_elsewhere: None,
        }));
        // Back where you left it (#50).
        if let Screen::Workspace(ws) = &mut self.win.screen {
            ws.restore_session();
            if let Some(window) = ws.window {
                place_window(ctx, window);
            }
        }
    }
}

/// Put the window back where a project had it.
pub(super) fn place_window(ctx: &egui::Context, window: crate::session::Window) {
    // Say what we want rather than ask: on macOS egui's maximised flag is
    // only what it last told the window (emilk/egui#3494), and the window
    // ignores a request for the state it's already in.
    let now_fullscreen = ctx.input(|i| i.viewport().fullscreen == Some(true));
    if now_fullscreen && !window.fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }
    if !window.maximised {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
    }
    let (pos, size) = window.placed(&crate::screens::list());
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
    if window.maximised {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
    }
    if window.fullscreen && !now_fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
    }
}

/// What a question does about the window it's for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Focus,
    Notify,
    Nothing,
}

/// Bring the window forward only if the app has been in front, last frame
/// and this one: never take focus from another app.
pub(super) fn how_to_ask(was_active: bool, active_now: bool, in_front: bool) -> Ask {
    match (was_active && active_now, in_front) {
        (false, _) => Ask::Notify,
        (true, false) => Ask::Focus,
        (true, true) => Ask::Nothing,
    }
}

/// "No Makefile — create one?" Some(true) for Create, Some(false) for
/// Cancel (or Escape), None while it waits.
pub(super) fn ask_create_makefile(ctx: &egui::Context, project: &str) -> Option<bool> {
    let mut choice = None;
    let modal = crate::panels::dialog::show(ctx, "create_makefile", 420.0, |ui| {
        use crate::panels::dialog::{self, Button, Tone};
        dialog::header(ui, dialog::icon::NEW_FILE, Tone::Ask, "Create a Makefile?");
        dialog::text(
            ui,
            format!(
                "{project} has no Makefile in its root folder. Create one with some starter targets?"
            ),
        );
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Create", Button::Main, true).clicked() {
                choice = Some(true);
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                choice = Some(false);
            }
        });
    });
    if modal.should_close() && choice.is_none() {
        choice = Some(false);
    }
    choice
}

/// Give a routed MCP call to its window. One that has closed since the call
/// was routed is answered so, not dropped: a dropped call reads to the
/// client as the server being turned off (#33).
pub(super) fn hand_over<'a>(
    windows: impl IntoIterator<Item = &'a mut WindowState>,
    id: egui::ViewportId,
    call: crate::mcp::server::Call,
) {
    match windows.into_iter().find(|w| w.viewport == id) {
        Some(win) => win.mcp.take(call),
        None => crate::mcp::host::answer(&call, Err("The project was closed".into())),
    }
}

#[cfg(test)]
mod asking_tests {
    use super::{Ask, how_to_ask};

    #[test]
    fn a_question_never_takes_focus_from_another_app() {
        assert_eq!(how_to_ask(true, true, false), Ask::Focus);
        assert_eq!(how_to_ask(true, true, true), Ask::Nothing);
        // Another app has the user now, or had them last frame.
        assert_eq!(how_to_ask(true, false, false), Ask::Notify);
        assert_eq!(how_to_ask(false, true, false), Ask::Notify);
        assert_eq!(how_to_ask(false, false, true), Ask::Notify);
    }
}
