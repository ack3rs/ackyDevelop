//! Actions and commands: what panels ask for (`Action`), the command
//! registry's commands (`Cmd`), shortcuts, and the settings file.
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;

impl AckyDevelop {
    pub(super) fn handle(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            // With no window open, a Welcome window comes for the dialog.
            Action::OpenFolder if self.in_hidden_root() => {
                self.open_window(ctx, None);
                if let Some(win) = self.opening.last_mut() {
                    win.queued.push(Cmd::Open);
                }
            }
            Action::OpenFolder => self.start_dialog(ctx, DialogFor::OpenFolder, || {
                rfd::FileDialog::new()
                    .set_title("Open Folder")
                    .pick_folder()
            }),
            Action::ChooseProjectFolder => self.start_dialog(ctx, DialogFor::ProjectFolder, || {
                rfd::FileDialog::new()
                    .set_title("Choose Folder")
                    .pick_folder()
            }),
            Action::OpenProject(path) => self.open_project(ctx, path),
            Action::OpenFile(path) => self.open_file(ctx, path),
            Action::NewWindow => self.open_window(ctx, None),
            Action::McpSettings => {
                self.settings_ui.open = true;
                self.settings_ui.show_pane(settings_window::Pane::Mcp);
            }
            Action::AiPromptsSettings => {
                self.settings_ui.open = true;
                self.settings_ui.show_pane(settings_window::Pane::AiPrompts);
            }
            Action::CloseProject => self.leave(ctx, Leave::CloseProject),
            Action::Quit => {
                self.quitting = true;
                self.quit_step(ctx);
            }
            Action::CloseWindow => self.leave(ctx, Leave::CloseWindow),
            Action::SaveAs { id, close } => {
                let (dir, name) = match &self.win.screen {
                    Screen::Workspace(ws) => (
                        ws.project.path.clone(),
                        ws.editor
                            .docs
                            .iter()
                            .find(|d| d.id == id)
                            .map(|d| d.title())
                            .unwrap_or_default(),
                    ),
                    Screen::Welcome(_) => return,
                };
                self.start_dialog(ctx, DialogFor::SaveAs { id, close }, move || {
                    rfd::FileDialog::new()
                        .set_title("Save As")
                        .set_directory(dir)
                        .set_file_name(name)
                        .save_file()
                });
            }
            Action::ForgetProject(path) => self.recent.remove(&path),
            Action::Reveal(path) => reveal(&path),
            Action::Command(cmd) => {
                let mut more = Vec::new();
                self.run(ctx, cmd, &mut more);
                for action in more {
                    self.handle(ctx, action);
                }
            }
            Action::Branches(at) => {
                if let Screen::Workspace(ws) = &mut self.win.screen
                    && ws.git.is_repo() == Some(true)
                {
                    let (anchor, upwards) =
                        at.unwrap_or((egui::pos2(160.0, theme::TITLE_BAR_HEIGHT), false));
                    ws.git.load_branches();
                    let root = ws.project.path.clone();
                    ws.branch_popup.open(&root, anchor, upwards);
                }
            }
            Action::ShowProblems => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    ws.layout.show_bottom(BottomTool::Problems);
                }
            }
            Action::OpenMakefile => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    match crate::makefile::find(&ws.project.path) {
                        Some(path) => {
                            ws.editor.open(&path);
                            ws.editor.focus_active();
                        }
                        None => ws.ask_create_makefile = true,
                    }
                }
            }
            Action::CreateMakefile => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    ws.ask_create_makefile = false;
                    let root = ws.project.path.clone();
                    let path = root.join("Makefile");
                    // Never overwrite one that appeared meanwhile.
                    let made = match crate::makefile::find(&root) {
                        Some(_) => Ok(()),
                        None => std::fs::write(&path, crate::makefile::template(&root)),
                    };
                    match made {
                        Ok(()) => {
                            let path = crate::makefile::find(&root).unwrap_or(path);
                            ws.editor.open(&path);
                            ws.editor.focus_active();
                            ws.file_tree.refresh();
                        }
                        Err(e) => {
                            ws.editor.error = Some(format!("Couldn't create the Makefile: {e}"))
                        }
                    }
                }
            }
            Action::RunMakeTarget(target) => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    ws.run_target(ctx, &target, &self.settings);
                }
            }
            Action::OfferDebugTarget => {
                if let Screen::Workspace(ws) = &mut self.win.screen {
                    ws.offer_target(Wanted::Debug, false);
                }
            }
            Action::Settings => {
                if self.settings_ui.open {
                    ctx.send_viewport_cmd_to(
                        settings_window::viewport_id(),
                        ViewportCommand::Focus,
                    );
                }
                self.settings_ui.open = true;
            }
            Action::RunPlugin(id) => {
                if let Screen::Workspace(ws) = &mut self.win.screen
                    && let Err(why) = ws.run_plugin(ctx, &self.settings, &id)
                {
                    ws.notices.error(format!("{} didn't run", id.name), why);
                }
            }
            Action::StopPlugin => {
                if let Screen::Workspace(ws) = &self.win.screen {
                    ws.plugins.stop();
                }
            }
            Action::PluginEditor => {
                self.settings_ui.show_pane(settings_window::Pane::Plugins);
                self.handle(ctx, Action::Settings);
                ctx.request_repaint();
            }
            Action::OpenUrl(url) => {
                #[cfg(test)]
                self.opened_urls.push(url);
                #[cfg(not(test))]
                open_url(&url);
            }
            Action::ApprovePlugins => {
                if let Screen::Workspace(ws) = &self.win.screen {
                    ws.approve_plugins(&mut self.settings);
                }
            }
            Action::ImportPlugins => self.start_dialog(ctx, DialogFor::ImportPlugins, || {
                rfd::FileDialog::new()
                    .set_title("Import Plugins")
                    .add_filter("TOML", &["toml"])
                    .pick_file()
            }),
        }
    }

    /// Open settings.toml in an editor tab, or show it in Finder when no
    /// project is open.
    pub(super) fn edit_settings_file(&mut self, ctx: &egui::Context) {
        let Some(file) = self.settings_file.clone() else {
            return;
        };
        if !file.exists() {
            self.settings.save_to(&file);
            self.settings_stamp = Settings::modified(&file);
        }
        match &mut self.win.screen {
            Screen::Workspace(ws) => {
                ws.editor.open(&file);
                ctx.send_viewport_cmd_to(self.win.viewport, ViewportCommand::Focus);
            }
            Screen::Welcome(_) => reveal(&file),
        }
    }

    /// Read settings.toml again (Reload, or it changed on disk).
    pub(super) fn reload_settings(&mut self, ctx: &egui::Context) {
        let Some(file) = &self.settings_file else {
            return;
        };
        self.settings_ui.theme_reloaded();
        self.settings = Settings::load_from(file);
        self.saved_settings = self.settings.clone();
        self.settings_stamp = Settings::modified(file);
        theme::apply(ctx, &self.settings);
        crate::suggestions::use_never_send(&self.settings.never_send);
        if !self.settings.problems.is_empty()
            && let Screen::Workspace(ws) = &mut self.win.screen
        {
            ws.notices.error(
                "Problems in settings.toml",
                self.settings.problems.join("\n"),
            );
        }
        ctx.request_repaint();
    }

    /// Once a second, read settings.toml back if something else (the
    /// editor, another app) changed it.
    pub(super) fn watch_settings_file(&mut self, ctx: &egui::Context) {
        let Some(file) = &self.settings_file else {
            return;
        };
        let now = std::time::Instant::now();
        if self
            .settings_checked
            .is_some_and(|t| now.duration_since(t).as_secs_f32() < 1.0)
        {
            return;
        }
        self.settings_checked = Some(now);
        let stamp = Settings::modified(file);
        if stamp.is_some() && stamp != self.settings_stamp {
            self.reload_settings(ctx);
        }
    }

    /// Run `cmd` at the start of the next frame, as if picked from the menu.
    /// Used by the command palette (#9) and tests.
    /// Run `cmd` in the focused window, as a menu pick does.
    pub fn queue(&mut self, cmd: Cmd) {
        if self.nothing_shown() {
            self.hidden_picks.push(cmd);
        } else {
            self.focused_window().queued.push(cmd);
        }
    }

    /// What the app looks like, for command availability.
    pub(super) fn command_state(&self, ctx: &egui::Context) -> commands::State {
        let recent_projects = !self.recent.projects.is_empty();
        match &self.win.screen {
            Screen::Welcome(_) => commands::State {
                recent_projects,
                window: !self.in_hidden_root(),
                ..Default::default()
            },
            Screen::Workspace(ws) => {
                let doc = ws.editor.active_doc();
                let floating = ws.layout.focused();
                commands::State {
                    window: true,
                    workspace: true,
                    has_doc: doc.is_some(),
                    doc_has_path: doc.is_some_and(|d| d.path.is_some()),
                    any_dirty: ws.editor.any_dirty(),
                    can_undo: doc.is_some_and(editor::Doc::can_undo),
                    can_redo: doc.is_some_and(editor::Doc::can_redo),
                    can_fix: doc.is_some_and(editor::Doc::can_fix),
                    read_only: doc.is_some_and(|d| d.read_only),
                    can_comment: doc.is_some_and(|d| crate::editor::lines::can_comment(d.lang)),
                    has_tab: ws.editor.active_tab_id().is_some() || floating.is_some(),
                    several_tabs: ws.editor.docs.len() > 1,
                    can_go_back: ws.back().is_some(),
                    can_go_forward: ws.forward().is_some(),
                    terminal_focused: match floating {
                        Some(tab) => matches!(tab, Tab::Terminal(_)),
                        None => {
                            ws.layout.bottom == Some(BottomTool::Terminal)
                                && ws.terminal.has_focus(ctx)
                        }
                    },
                    git: ws.git.is_repo() == Some(true),
                    running: ws.running() || ws.debugging(),
                    recent_projects,
                    module_file: doc
                        .and_then(|d| d.path.as_deref())
                        .is_some_and(|p| crate::gomod::is_go_mod(p) || crate::gomod::is_go_work(p)),
                }
            }
        }
    }

    /// Ticks on the View menu.
    pub(super) fn menu_checks(&self) -> menu::Checks {
        let wrap = self.settings.editor.wrap_lines;
        let breadcrumbs = self.settings.editor.breadcrumbs;
        match &self.win.screen {
            Screen::Welcome(_) => menu::Checks {
                wrap,
                breadcrumbs,
                ..Default::default()
            },
            Screen::Workspace(ws) => menu::Checks {
                project: ws.layout.side == Some(SideTool::Project),
                bookmarks: ws.layout.side == Some(SideTool::Bookmarks),
                structure: ws.layout.side == Some(SideTool::Structure),
                terminal: ws.layout.shows(BottomTool::Terminal),
                problems: ws.layout.shows(BottomTool::Problems),
                git: ws.layout.shows(BottomTool::Git),
                wrap,
                breadcrumbs,
            },
        }
    }

    /// Run a command from the menu bar, a shortcut or (later) the palette.
    /// Does nothing when the command isn't available now.
    pub fn run(&mut self, ctx: &egui::Context, cmd: Cmd, actions: &mut Vec<Action>) {
        if commands::available(cmd, &self.command_state(ctx)).is_err() {
            return;
        }
        let settings_focused = self.settings_ui.open && self.settings_ui.focused;
        if !settings_focused
            && let Screen::Workspace(ws) = &mut self.win.screen
            && ws.floating_command(ctx, cmd)
        {
            ctx.request_repaint();
            return;
        }
        if commands::is_text_command(cmd) {
            // The menu took the key, so hand egui the event it would have
            // made, in the window that has focus.
            let Some(event) = text_event(cmd) else {
                return;
            };
            if settings_focused {
                self.settings_ui.inject.push(event);
            } else {
                ctx.input_mut(|i| i.events.push(event));
            }
            return;
        }
        let toggle_side = |ws: &mut Workspace, tool| {
            ws.layout.side = if ws.layout.side == Some(tool) {
                None
            } else {
                Some(tool)
            };
        };
        let default_size = crate::settings::Theme::default().editor_font_size;
        let ws = match &mut self.win.screen {
            Screen::Workspace(ws) => Some(ws.as_mut()),
            Screen::Welcome(_) => None,
        };
        match (cmd, ws) {
            (Cmd::Settings, _) => actions.push(Action::Settings),
            (Cmd::Quit, _) => actions.push(Action::Quit),
            (Cmd::Open, _) => actions.push(Action::OpenFolder),
            (Cmd::NewWindow, _) => actions.push(Action::NewWindow),
            (Cmd::CloseWindow, _) => actions.push(Action::CloseWindow),
            (Cmd::OpenMakefile, _) => actions.push(Action::OpenMakefile),
            (Cmd::UpdateModule, Some(ws)) => {
                // The caret's line (the status bar's line is 1-based).
                if let Some(doc) = ws.editor.active_doc() {
                    let line = doc.cursor.0.saturating_sub(1);
                    ws.editor.module_action =
                        Some(crate::editor::view::modules::ModAction::Update(line));
                }
            }
            (Cmd::UpdateAllModules, Some(ws)) => {
                let work = ws
                    .editor
                    .active_doc()
                    .and_then(|d| d.path.as_deref())
                    .is_some_and(crate::gomod::is_go_work);
                ws.editor.module_action = Some(if work {
                    crate::editor::view::modules::ModAction::UpdateWorkspace
                } else {
                    crate::editor::view::modules::ModAction::UpdateAll
                });
            }
            (Cmd::CheckModuleUpdates, Some(ws)) => ws.modules.refresh_all(ctx),
            (Cmd::PluginEditor, _) => actions.push(Action::PluginEditor),
            (Cmd::ClearRecent, _) => {
                let paths: Vec<PathBuf> = self
                    .recent
                    .projects
                    .iter()
                    .map(|p| p.path.clone())
                    .collect();
                for path in paths {
                    self.recent.remove(&path);
                }
            }
            (
                Cmd::CommandPalette | Cmd::SearchEverywhere | Cmd::GoToFile | Cmd::RecentFiles,
                ws,
            ) => {
                use crate::panels::palette::Scope;
                let scope = match cmd {
                    Cmd::GoToFile => Scope::Files,
                    Cmd::RecentFiles => Scope::Recent,
                    Cmd::SearchEverywhere => Scope::Everything,
                    _ => Scope::Commands,
                };
                let root = ws.map(|ws| ws.project.path.clone());
                self.win.palette.open(ctx, scope, root.as_deref());
            }
            (Cmd::Help, _) => open_url("https://github.com/ack3rs/ackyDevelop#readme"),
            (Cmd::ReportIssue, _) => open_url("https://github.com/ack3rs/ackyDevelop/issues/new"),
            (Cmd::WrapLines, _) => {
                self.settings.editor.wrap_lines = !self.settings.editor.wrap_lines
            }
            (Cmd::Breadcrumbs, _) => {
                self.settings.editor.breadcrumbs = !self.settings.editor.breadcrumbs
            }
            (Cmd::ZoomIn, _) => {
                let size = &mut self.settings.theme_mut().editor_font_size;
                *size = (*size + 1.0).min(28.0)
            }
            (Cmd::ZoomOut, _) => {
                let size = &mut self.settings.theme_mut().editor_font_size;
                *size = (*size - 1.0).max(9.0)
            }
            (Cmd::ActualSize, _) => self.settings.theme_mut().editor_font_size = default_size,
            // ⌘W with Settings in front closes Settings, not an editor tab.
            // …unless a shortcut recorder in Settings is listening (⌘W is
            // its key then).
            (Cmd::CloseTab, _) if settings_focused => {
                if !crate::widgets::recording_shortcut(ctx) {
                    self.settings_ui.open = false;
                }
            }
            (Cmd::CloseProject, Some(_)) => actions.push(Action::CloseProject),
            (Cmd::NewFile, Some(ws)) => ws.editor.new_buffer(),
            (Cmd::NewTerminal, Some(ws)) => {
                ws.layout.show_bottom(BottomTool::Terminal);
                ws.terminal.new_tab(ctx, &self.settings.terminal);
            }
            // ⌘W in a terminal closes its tab, not the editor's.
            (Cmd::CloseTab, Some(ws)) if ws.terminal.has_focus(ctx) => {
                ws.terminal.close_active(ctx);
                if ws.terminal.current().is_none() {
                    ws.layout.terminals_gone();
                    ws.editor.focus_active();
                }
            }
            (Cmd::CloseTab, Some(ws)) => {
                // An Open Files row with focus closes its own file (#45).
                if let Some(id) = ws.editor.list_focus.or_else(|| ws.editor.active_tab_id()) {
                    ws.editor.request_close(id);
                }
            }
            (Cmd::Save, Some(ws)) => {
                if let Some(editor::EditorAction::SaveAs { id, close }) = ws.editor.save_active() {
                    actions.push(Action::SaveAs { id, close });
                }
                ws.file_tree.refresh();
            }
            (Cmd::SaveAs, Some(ws)) => {
                if let Some(id) = ws.editor.active_doc().map(|d| d.id) {
                    actions.push(Action::SaveAs { id, close: false });
                }
            }
            (Cmd::SaveAll, Some(ws)) => {
                if !ws.editor.save_all() && ws.editor.error.is_none() {
                    ws.editor.error =
                        Some("Untitled files need a name: save them with ⌘S first".to_owned());
                }
                ws.file_tree.refresh();
            }
            (Cmd::ToggleReadOnly, Some(ws)) => {
                ws.editor.toggle_read_only();
            }
            (Cmd::RevealInFinder, Some(ws)) => {
                if let Some(path) = ws.editor.active_path() {
                    reveal(path);
                }
            }
            (Cmd::ToggleProject, Some(ws)) => toggle_side(ws, SideTool::Project),
            (Cmd::ToggleDebug, Some(ws)) => ws.toggle_bottom(BottomTool::Debug),
            (Cmd::NewWorktree, Some(ws)) => {
                ws.layout.show_bottom(BottomTool::Git);
                ws.git_tool.new_worktree();
                ws.git.load_branches();
            }
            (Cmd::Run, Some(ws)) => ws.start_running(ctx, &self.settings),
            (Cmd::Debug, Some(ws)) => ws.start_debugging(ctx, &self.settings),
            (Cmd::Build, Some(ws)) => ws.build(ctx, &self.settings),
            (Cmd::Stop, Some(ws)) => ws.stop(),
            (Cmd::ToggleCommit, Some(ws)) => {
                toggle_side(ws, SideTool::Commit);
                ws.git.load_status();
            }
            (Cmd::Commit, Some(ws)) => {
                ws.layout.side = Some(SideTool::Commit);
                ws.commit.tab = crate::panels::commit::Tab::Commit;
                ws.commit.focus_message = true;
                ws.git.load_status();
            }
            (Cmd::Push, Some(ws)) => ws.open_push(),
            (Cmd::UpdateProject, Some(ws)) => {
                ws.start_update(self.settings.git.rebase_on_update);
            }
            (Cmd::Sync, Some(ws)) => ws.start_sync(self.settings.git.rebase_on_update),
            (Cmd::ToggleBookmarks, Some(ws)) => toggle_side(ws, SideTool::Bookmarks),
            (Cmd::ToggleStructure, Some(ws)) => toggle_side(ws, SideTool::Structure),
            (Cmd::TogglePullRequests, Some(ws)) => {
                if SideTool::PullRequests.shown(&self.settings.github) {
                    toggle_side(ws, SideTool::PullRequests);
                }
            }
            // ⌃`: show and focus the terminal; from the terminal, hide it
            // and go back to the editor.
            (Cmd::ToggleTerminal, Some(ws)) => {
                if ws.layout.bottom != Some(BottomTool::Terminal) {
                    ws.toggle_bottom(BottomTool::Terminal);
                    if ws.layout.bottom == Some(BottomTool::Terminal) {
                        ws.terminal.focus(ctx);
                    }
                } else if ws.terminal.has_focus(ctx) {
                    ws.layout.bottom = None;
                    ws.editor.focus_active();
                } else {
                    ws.terminal.focus(ctx);
                }
            }
            (Cmd::ToggleProblems, Some(ws)) => ws.toggle_bottom(BottomTool::Problems),
            (Cmd::ToggleGit, Some(ws)) => ws.toggle_bottom(BottomTool::Git),
            // In a terminal, ⌘F searches its scrollback (#37).
            (Cmd::Find, Some(ws)) if ws.terminal.has_focus(ctx) => ws.terminal.open_find(),
            (Cmd::FindNext | Cmd::FindPrevious, Some(ws)) if ws.terminal.has_focus(ctx) => {
                ws.terminal.find_again(cmd == Cmd::FindNext)
            }
            (Cmd::Find | Cmd::Replace, Some(ws)) => ws.editor.open_find(cmd == Cmd::Replace),
            (Cmd::FindNext | Cmd::FindPrevious, Some(ws)) => {
                ws.editor.find_again(cmd == Cmd::FindNext)
            }
            (Cmd::Fold | Cmd::Unfold | Cmd::FoldAll | Cmd::UnfoldAll, Some(ws)) => {
                let active = ws.editor.active;
                if let Some(doc) = ws.editor.docs.get_mut(active) {
                    doc.fold(cmd);
                }
            }
            (Cmd::CommentLine | Cmd::DuplicateLine | Cmd::Indent | Cmd::Outdent, Some(ws)) => {
                let active = ws.editor.active;
                if let Some(doc) = ws.editor.docs.get_mut(active) {
                    doc.edit_lines(cmd);
                }
            }
            (Cmd::FixProblem, Some(ws)) => ws.editor.fix_problem(None),
            (Cmd::GoToDefinition, Some(ws)) => ws.editor.go_to_definition(),
            (Cmd::ShowDiff, Some(ws)) => {
                let viewer = crate::panels::diff::Viewer::open(
                    &ws.git,
                    "HEAD".into(),
                    None,
                    ws.editor.active_path().map(Path::to_owned),
                );
                ws.editor.open_diff(viewer)
            }
            (Cmd::Annotate, Some(ws)) => {
                if let Some(doc) = ws.editor.docs.get_mut(ws.editor.active) {
                    doc.toggle_blame();
                }
            }
            (Cmd::Branches, Some(_)) => actions.push(Action::Branches(None)),
            (Cmd::NewBranch, Some(ws)) => {
                ws.branch_popup.prompt = Some(crate::panels::branches::Prompt::NewBranch {
                    from: None,
                    name: String::new(),
                    checkout: true,
                });
            }
            (Cmd::CheckoutRevision, Some(ws)) => {
                ws.branch_popup.prompt =
                    Some(crate::panels::branches::Prompt::Revision(String::new()));
            }
            (Cmd::Fetch, Some(ws)) => {
                if let Err(why) = ws.git.run(crate::git::Action::Fetch) {
                    ws.notices.error("Git is busy", why);
                }
            }
            (Cmd::GoToLine, Some(ws)) => ws.editor.go_to_line = Some(String::new()),
            (Cmd::FindInFiles, Some(ws)) => {
                ws.layout.show_bottom(BottomTool::Find);
                let selected = ws.editor.active_doc().map(|d| {
                    let sel = d.selection();
                    d.text
                        .chars()
                        .skip(sel.start)
                        .take(sel.len().min(256))
                        .collect()
                });
                ws.search.open(selected);
            }
            (Cmd::Back | Cmd::Forward, Some(ws)) => {
                let open = |p: &Path| ws.editor.is_open(p);
                let step = if cmd == Cmd::Back {
                    ws.history.back(open)
                } else {
                    ws.history.forward(open)
                };
                if let Some(step) = step {
                    ws.editor.open_at(&step.path, Some(step.line));
                    ws.editor.focus_active();
                }
            }
            (Cmd::NextTab | Cmd::PreviousTab, Some(ws)) => {
                let n = ws.editor.docs.len();
                if n > 0 {
                    let step = if cmd == Cmd::NextTab { 1 } else { n - 1 };
                    ws.editor.active = (ws.editor.active + step) % n;
                    ws.editor.focus_active();
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}

/// The event a text command stands for (None: nothing to paste).
pub(super) fn text_event(cmd: Cmd) -> Option<egui::Event> {
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    Some(match cmd {
        Cmd::Undo => key(Key::Z, Modifiers::COMMAND),
        Cmd::Redo => key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
        Cmd::SelectAll => key(Key::A, Modifiers::COMMAND),
        Cmd::Cut => egui::Event::Cut,
        Cmd::Copy => egui::Event::Copy,
        _ => egui::Event::Paste(clipboard_text()?),
    })
}

/// Commands whose shortcuts were pressed in this window and that no native
/// menu took first.
pub(super) fn shortcuts(ctx: &egui::Context, state: &commands::State) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    let mut check = |cmd, shortcut: Option<egui::KeyboardShortcut>| {
        if commands::available(cmd, state).is_ok()
            && let Some(shortcut) = shortcut
            && ctx.input_mut(|i| i.consume_shortcut(&shortcut))
        {
            cmds.push(cmd);
        }
    };
    for c in commands::COMMANDS {
        if !commands::is_text_command(c.cmd) && c.cmd != Cmd::Quit {
            check(c.cmd, c.shortcut.and_then(commands::egui_shortcut));
        }
    }
    for (cmd, shortcut) in commands::EXTRA_SHORTCUTS {
        check(*cmd, commands::egui_shortcut(shortcut));
    }
    cmds
}
