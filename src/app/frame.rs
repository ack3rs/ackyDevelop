//! One frame: eframe's entry points and the frame of each window.
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;
use crate::terminal::links::Target;

impl eframe::App for AckyDevelop {
    /// Also called while the window is hidden, when `ui` isn't: an MCP
    /// client's reading and commands carry on.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.route_mcp(ctx);
        let ids: Vec<egui::ViewportId> = self.others.iter().map(|w| w.viewport).collect();
        for id in std::iter::once(self.win.viewport).chain(ids) {
            self.in_window(id, |app| {
                if app.win.mcp.is_waiting()
                    && let Screen::Workspace(ws) = &mut app.win.screen
                {
                    let shown = ws.layout.bottom == Some(BottomTool::Terminal);
                    ws.terminal
                        .pump(ctx, shown, app.settings.terminal.notifications);
                }
                app.poll_mcp(ctx);
            });
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    /// Clear with the chrome colour, not eframe's near-black default, so
    /// anything not covered by a panel (the rounded corners of the pane
    /// block, #31) matches the title bar and tool strips.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::c().window_bg.to_normalized_gamma_f32()
    }
}

impl AckyDevelop {
    /// One frame of the whole app. Separate from `eframe::App::ui` so tests
    /// can drive it with a plain `egui::Context`.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // Before the windows resize under it this frame (#147).
        crate::window_layers::anchor_contents();
        // Menu picks go to the window in front (#28).
        #[cfg(target_os = "macos")]
        if let Some(menu) = &self.menu {
            for pick in menu.poll() {
                match pick {
                    MenuAction::Cmd(cmd) => self.queue(cmd),
                    MenuAction::OpenRecent(path) if self.nothing_shown() => {
                        self.handle(&ctx, Action::OpenProject(path));
                    }
                    MenuAction::OpenRecent(path) => {
                        let win = self.focused_window();
                        win.actions.push(Action::OpenProject(path));
                    }
                }
            }
        }
        // The Dock icon clicked with no window open (#145).
        if menu::reopened() {
            self.queue(Cmd::NewWindow);
        }
        // Folders and files macOS handed over (#152): `open -a ackyDevelop .`,
        // a drop on the Dock icon, Finder's Open With. On a cold start they
        // are here by the first frame, so Welcome is never seen.
        #[cfg(target_os = "macos")]
        for path in menu::take_opened() {
            let action = match path.is_dir() {
                true => Action::OpenProject(path),
                false => Action::OpenFile(path),
            };
            match self.nothing_shown() {
                true => self.handle(&ctx, action),
                false => self.focused_window().actions.push(action),
            }
        }
        self.route_mcp(&ctx);
        // Picks with no window to go to run here, in the hidden root.
        for cmd in std::mem::take(&mut self.hidden_picks) {
            let mut actions = Vec::new();
            self.run(&ctx, cmd, &mut actions);
            for action in actions {
                self.handle(&ctx, action);
            }
        }
        if self.root_open {
            self.window_frame(ui);
            if let Some(left) = self.root_reveal {
                self.root_reveal = left.checked_sub(1).filter(|n| *n > 0);
                match self.root_reveal {
                    None => menu::root_shown(),
                    Some(_) => ctx.request_repaint(),
                }
            }
        }
        self.draw_others(&ctx);
        self.arrange_windows(&ctx);
        if self.quitting {
            self.quit_step(&ctx);
        }
        // Woken by a pick that made no window: out of sight again.
        let nothing = self.nothing_shown();
        if nothing {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Visible(false));
        }
        if let Some(menu) = &self.menu {
            menu.set_nothing_shown(nothing);
        }
        self.app_frame(&ctx);
        let any = ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)));
        self.app_active = std::mem::take(&mut self.seen_focus) || any;
        // Don't Save only holds during a Quit: however it ended, the edits
        // are asked about again.
        if !self.quitting {
            for win in std::iter::once(&mut self.win).chain(&mut self.others) {
                win.discard_on_quit = false;
            }
        }
    }

    /// One frame of the window in `self.win`, inside its own viewport.
    pub(super) fn window_frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // What this window does goes in Activity under its project (#44).
        let _scope = self.win.activity_scope();
        // Chrome colour under everything: the rounded corners of the pane
        // block show this, seamlessly, instead of the clear colour.
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::c().window_bg);
        if ctx.input(|i| i.viewport().focused) == Some(true) {
            self.focused = self.win.viewport;
            self.seen_focus = true;
        }
        self.poll_dialog(&ctx);
        self.poll_mcp(&ctx);
        let mut actions: Vec<Action> = std::mem::take(&mut self.win.actions);

        // The window is closing: remember the tabs for next time (#50).
        if ctx.input(|i| i.viewport().close_requested()) {
            match &mut self.win.screen {
                Screen::Workspace(ws) => ws.save_session(ctx.input(|i| i.time), true),
                // Stops a clone that's running (#69).
                Screen::Welcome(w) => w.dialog = None,
            }
        }

        // The red button closes this window (#28), asking first about
        // unsaved changes; only ⌘Q ends the app.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            actions.push(Action::CloseWindow);
        }

        // Commands: menu picks, then shortcuts no native menu took first
        // (tests, other platforms, disabled menu items). Run before the
        // panels so forwarded edit events reach the focused widget.
        let mut cmds: Vec<Cmd> = std::mem::take(&mut self.win.queued);
        let state = self.command_state(&ctx);
        // While a shortcut recorder listens (the Plugin Editor, #12), the
        // keys are the shortcut being recorded, not commands to run.
        let recording = crate::widgets::recording_shortcut(&ctx);
        if !recording {
            cmds.extend(shortcuts(&ctx, &state));
        }
        // Plugin shortcuts (#40). One that can't run now says why.
        if let Screen::Workspace(ws) = &self.win.screen
            && !recording
        {
            for row in ws.plugin_rows(&self.settings) {
                if let Some(shortcut) = commands::egui_shortcut(&row.shortcut)
                    && ctx.input_mut(|i| i.consume_shortcut(&shortcut))
                {
                    actions.push(Action::RunPlugin(row.id));
                }
            }
        }
        // ⇧⇧: Search Everywhere.
        let (shift, other, time) = ctx.input(|i| {
            let other = i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::Paste(_)
                )
            });
            (i.modifiers.shift, other, i.time)
        });
        if self.win.palette.double_shift.update(shift, other, time) && !self.win.palette.open {
            cmds.push(Cmd::SearchEverywhere);
        }
        for cmd in cmds {
            self.run(&ctx, cmd, &mut actions);
        }
        self.show_palette(&ctx);
        // A folder dropped on the window opens it as a project; files
        // dropped on a workspace open in the editor.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(dir) = dropped.iter().find(|p| p.is_dir()) {
            actions.push(Action::OpenProject(dir.clone()));
        } else if let Screen::Workspace(ws) = &mut self.win.screen {
            for file in dropped.iter().filter(|p| p.is_file()) {
                ws.editor.open(file);
            }
        }

        match &mut self.win.screen {
            Screen::Welcome(state) => {
                egui::Panel::top("title_bar")
                    .exact_size(theme::TITLE_BAR_HEIGHT)
                    .frame(theme::chrome())
                    .show_separator_line(false)
                    .show(ui, title_bar::show_welcome);
                egui::Panel::left("welcome_sidebar")
                    .exact_size(240.0)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(theme::chrome().inner_margin(egui::Margin::symmetric(12, 0)))
                    .show(ui, |ui| {
                        actions.extend(welcome::show_sidebar(ui, &self.sidebar_icon))
                    });
                let projects = self
                    .recent
                    .projects
                    .iter()
                    .map(|p| p.path.clone())
                    .collect();
                self.project_stats
                    .set_github(self.settings.github.badges_on());
                self.project_stats.refresh(projects, &ctx);
                egui::CentralPanel::default()
                    .frame(theme::content().inner_margin(egui::Margin::symmetric(20, 12)))
                    .show(ui, |ui| {
                        actions.extend(welcome::show_main(
                            ui,
                            state,
                            &self.recent,
                            &self.project_stats,
                            &self.icon,
                        ))
                    });
            }
            Screen::Workspace(ws) => {
                ws.watch_disk(&ctx);
                // For the Welcome screen's badge (#5): saved when it changes,
                // once there's something trustworthy to save.
                if let Some(counts) = ws.problems_to_keep() {
                    self.project_stats.record_problems(&ws.project.path, counts);
                }
                ws.sync_gopls(&ctx, &self.settings.languages);
                ws.sync_modules(&ctx, self.settings.languages.check_module_updates);
                if ws
                    .layout
                    .side
                    .is_some_and(|t| !t.shown(&self.settings.github))
                {
                    ws.layout.side = None;
                }
                if ws.layout.side != Some(SideTool::PullRequests) {
                    ws.pull_requests.cancel();
                }
                ws.git.set_sync(crate::git::work::Sync {
                    retry: self.settings.git.update_on_rejected_push,
                    rebase: self.settings.git.rebase_on_update,
                });
                ws.sync_debug();
                if let Some(link) = ws.editor.link.take() {
                    ws.go(bookmarks::navigate(&ws.project.path, &link), true);
                }
                // A link ⌘-clicked in a terminal (#148).
                match ws.terminal.opened.take() {
                    Some(Target::File { path, line, column }) => {
                        let line = line.map(|l| l - 1);
                        ws.editor.open_at(&path, line);
                        if let (Some(line), Some(column)) = (line, column)
                            && let Some(doc) = ws.editor.docs.get_mut(ws.editor.active)
                        {
                            doc.go_to_position(line, column - 1);
                        }
                        ws.editor.focus_active();
                        // From a terminal in a window of its own: this one.
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        ctx.request_repaint();
                    }
                    Some(Target::Url(url)) => {
                        #[cfg(test)]
                        self.opened_urls.push(url);
                        #[cfg(not(test))]
                        open_url(&url);
                    }
                    None => {}
                }
                // Background tabs keep reading their output.
                let shown = ws.layout.bottom == Some(BottomTool::Terminal);
                ws.terminal
                    .pump(&ctx, shown, self.settings.terminal.notifications);
                ws.watch_for_delve(&ctx, &self.settings);
                ws.sync_bookmarks();
                let mcp = crate::panels::status_bar::mcp_item(&self.mcp);
                // A file opened since the last frame, before Back is drawn.
                ws.note_shown();
                show_workspace(ui, ws, &self.settings, mcp, &mut actions);
                ws.pull_request_overlays(&ctx, &mut self.settings.github);
                ws.editor.save_folds();
                let usable = crate::screens::usable();
                let seen =
                    ctx.input(|i| crate::session::Window::seen(i.viewport(), ws.window, &usable));
                ws.window = crate::session::Window::settled(ws.window, ws.window_seen, seen);
                ws.window_seen = seen;
                ws.save_session(ctx.input(|i| i.time), false);
                if let Some(path) = ws.editor.active_path() {
                    ws.recent_files.showing(path);
                }
                // A file clicked this frame: Back is drawn again for it.
                if ws.note_shown() {
                    ctx.request_repaint();
                }
                if let Some(cmd) = ws.branches(&ctx) {
                    actions.push(Action::Command(cmd));
                }
                if let Some(folder) = ws.open_elsewhere.take() {
                    actions.push(Action::OpenProject(folder));
                }
                ws.git_overlays(&ctx);
                // A failure opens Activity, which closes again by itself.
                if std::mem::take(&mut ws.notices.failed) {
                    crate::panels::activity::open_for_failure(&ctx, &mut ws.activity);
                }
                crate::panels::activity::show(
                    &ctx,
                    &mut ws.activity,
                    self.settings.theme().panel_font_size,
                );
                let typed = ws.floating_windows(&ctx, &self.settings, &state);
                actions.extend(typed.into_iter().map(Action::Command));
                ws.debug_offers(&ctx, &self.settings);
                if let Some(op) = ws.file_tree.pending.take() {
                    if let Err(e) = ws.apply_file_operation(&op)
                        && let Some(message) = ws.file_tree.report_error(e.to_string())
                    {
                        ws.editor.error = Some(message);
                    }
                    ctx.request_repaint();
                }
            }
        }

        for action in actions {
            self.handle(&ctx, action);
        }
        self.confirm_leave(&ctx);
        // What an MCP client wants to change (#34).
        let state = self.command_state(&ctx);
        let ws = match &mut self.win.screen {
            Screen::Workspace(ws) => Some(&mut **ws),
            Screen::Welcome(_) => None,
        };
        let asked = self.win.mcp.show(&ctx, ws, &self.settings, &state);
        self.win.queued.extend(asked);

        // Plugins (#40): finish a run, start the next after a save, and keep
        // the project's plugin file and Settings in step.
        if let Screen::Workspace(ws) = &mut self.win.screen {
            ws.plugin_tick(&ctx, &mut self.settings);
        }
        // A floated bottom tab with focus counts as its window's focus.
        if let Screen::Workspace(ws) = &self.win.screen
            && ws.layout.focused().is_some()
        {
            self.focused = self.win.viewport;
        }
        if self.focused == self.win.viewport {
            self.menu_state = Some((self.command_state(&ctx), self.menu_checks()));
        }
    }

    /// Once a frame, after every window: what the whole app shares.
    pub(super) fn app_frame(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.settings_ui.mcp = self.mcp.http();
        self.settings_ui.mcp_project = match &self.focused_window().screen {
            Screen::Workspace(ws) => Some(ws.project.name.clone()),
            Screen::Welcome(_) => None,
        };
        if self.settings_ui.open && self.settings_ui.pane() == settings_window::Pane::AiPrompts {
            // Made again only when the tab, its text or its caret change:
            // copying a big file every frame would slow Settings down.
            let known = self.settings_ui.ai_preview_key;
            let stamp = self.settings_ui.ai_preview.as_ref().map_or(0, |p| p.stamp) + 1;
            let fresh = match &mut self.focused_window().screen {
                Screen::Workspace(ws) => {
                    let root = ws.project.path.clone();
                    let active = ws.editor.active;
                    ws.editor.docs.get_mut(active).map(|d| {
                        let key = d.ai_preview_key();
                        let preview = (known != Some(key)).then(|| d.ai_preview(&root, stamp));
                        (Some(key), preview)
                    })
                }
                _ => None,
            };
            match fresh {
                Some((key, Some(preview))) => {
                    self.settings_ui.ai_preview_key = key;
                    self.settings_ui.ai_preview = preview;
                }
                Some((_, None)) => {}
                None => {
                    self.settings_ui.ai_preview_key = None;
                    self.settings_ui.ai_preview = None;
                }
            }
        }
        // Settings › Plugins (#12) edits the project window's plugins as a
        // copy: in step before Settings draws, handed back if changed.
        let plugins_shown =
            self.settings_ui.open && self.settings_ui.pane() == settings_window::Pane::Plugins;
        let before = if plugins_shown {
            let id = self.focused;
            let mut seen = None;
            self.in_window(id, |app| {
                if let Screen::Workspace(ws) = &app.win.screen {
                    seen = Some(project_plugins(ws, &app.settings));
                }
            });
            seen
        } else {
            None
        };
        self.settings_ui.plugin_project = before.clone();
        settings_window::show(&ctx, &mut self.settings_ui, &mut self.settings);
        if let (Some(before), Some(after)) = (before, &self.settings_ui.plugin_project)
            && before.plugins != after.plugins
        {
            let plugins = after.plugins.clone();
            let id = self.focused;
            self.in_window(id, |app| {
                if let Screen::Workspace(ws) = &mut app.win.screen {
                    ws.plugins.project = plugins;
                }
            });
            ctx.request_repaint();
        }
        // Its failures open Activity in the window you came from.
        if std::mem::take(&mut self.settings_ui.notices.failed) {
            let id = self.focused;
            self.in_window(id, |app| {
                if let Screen::Workspace(ws) = &mut app.win.screen {
                    ws.notices.failed = true;
                }
            });
        }
        for request in std::mem::take(&mut self.settings_ui.requests) {
            match request {
                settings_window::Request::EditFile => {
                    let id = self.focused;
                    self.in_window(id, |app| app.edit_settings_file(&ctx));
                }
                settings_window::Request::Reload => self.reload_settings(&ctx),
                settings_window::Request::OpenUrl(url) => {
                    #[cfg(test)]
                    self.opened_urls.push(url.to_owned());
                    #[cfg(not(test))]
                    open_url(url);
                }
                settings_window::Request::ApprovePlugins => {
                    self.focused_window().actions.push(Action::ApprovePlugins);
                    ctx.request_repaint();
                }
                settings_window::Request::ImportPlugins => {
                    let id = self.focused;
                    self.in_window(id, |app| app.handle(&ctx, Action::ImportPlugins));
                }
            }
        }
        self.watch_settings_file(&ctx);
        if self.menu.is_some() {
            let (state, checks) = match self.menu_state.take() {
                Some(seen) => seen,
                None => (self.command_state(&ctx), self.menu_checks()),
            };
            let recent: Vec<&Path> = self
                .recent
                .projects
                .iter()
                .map(|p| p.path.as_path())
                .collect();
            if let Some(menu) = &mut self.menu {
                menu.sync(&state, &checks, &recent);
            }
        }
        // Tokens code suggestions used since last frame (#35).
        let (prompt, completion, requests) = crate::suggestions::take_usage();
        if requests > 0 {
            self.settings
                .suggestion_usage
                .add(prompt, completion, requests);
        }
        // Suggestions shown, accepted and dismissed, per model (#35).
        let taken = crate::suggestions::take_acceptance();
        if !taken.is_empty() {
            self.settings.suggestion_acceptance.add(taken);
        }
        // Apply and save straight away, so changes show live and survive a restart.
        if self.settings != self.saved_settings {
            theme::apply(&ctx, &self.settings);
            crate::suggestions::use_never_send(&self.settings.never_send);
            if let Some(file) = &self.settings_file {
                self.settings.save_to(file);
                self.settings_stamp = Settings::modified(file);
            }
            self.saved_settings = self.settings.clone();
            ctx.request_repaint();
        }
    }
}
