//! Drawing the workspace: the side, editor and bottom islands, the
//! breadcrumbs and the plugin list.
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;

/// Every side panel (Project, Commit, Structure, Bookmarks) has the editor's
/// background, so switching tools never changes the pane's colour.
pub(super) fn side_panel_frame(_tool: SideTool) -> egui::Frame {
    theme::content()
}

/// What Settings › Plugins shows of a project window (#12): its plugins,
/// whether you've approved them, and what `$FILE` and the others hold.
pub(super) fn project_plugins(
    ws: &Workspace,
    settings: &Settings,
) -> crate::panels::plugin_settings::ProjectPlugins {
    let doc = ws.editor.last_file_doc();
    crate::panels::plugin_settings::ProjectPlugins {
        name: ws.project.name.clone(),
        plugins: ws.plugins.project.clone(),
        approved: ws.plugins_approved(settings),
        scripts: ws.plugins.scripts.keys().cloned().collect(),
        changed: ws.changed_scripts(settings),
        error: ws.plugins.error.clone(),
        vars: crate::panels::plugin_editor::Vars {
            file: doc.and_then(|d| d.path.clone()),
            project: Some(ws.project.path.clone()),
            line: doc.map_or(1, |d| d.cursor.0),
            selection: doc
                .and_then(|d| d.text.get(d.selection()))
                .unwrap_or_default()
                .to_owned(),
        },
    }
}

/// The open file's path under the title bar: a part lists its folder.
pub(super) fn breadcrumbs_bar(ui: &mut Ui, ws: &mut Workspace) {
    use crate::panels::breadcrumbs::Out;
    let file = ws.editor.active_path().map(Path::to_path_buf);
    let picked = egui::Panel::top("breadcrumbs")
        .exact_size(theme::BREADCRUMB_HEIGHT)
        // The folder icon sits over the tool strip's icons.
        .frame(theme::bare_chrome().inner_margin(egui::Margin {
            left: (theme::TOOL_STRIP_WIDTH / 2.0 - crate::panels::breadcrumbs::FIRST_ICON_CENTRE)
                as i8,
            right: 12,
            top: 0,
            bottom: crate::design::BREADCRUMB_GAP as i8,
        }))
        .show_separator_line(false)
        .show(ui, |ui| {
            let tree = &ws.file_tree;
            ws.breadcrumbs
                .show(ui, &ws.project.path, file.as_deref(), &|path, is_dir| {
                    tree.tint(path, is_dir)
                })
        })
        .inner;
    match picked {
        Some(Out::Open(path)) => ws.editor.open(&path),
        Some(Out::Reveal(path)) => {
            ws.layout.side = Some(SideTool::Project);
            ws.file_tree.reveal(&path);
        }
        None => {}
    }
}

pub(super) fn show_workspace(
    ui: &mut Ui,
    ws: &mut Workspace,
    settings: &Settings,
    mcp: crate::panels::status_bar::Item,
    actions: &mut Vec<Action>,
) {
    // Set again below while an Open Files row has keyboard focus.
    ws.editor.list_focus = None;
    // The project's colour bleeds into the window edge around its badge;
    // the edge panels over it paint nothing of their own.
    theme::paint_glow(
        ui.painter(),
        title_bar::glow_centre(ui.max_rect().left_top()),
        ws.project.badge_colour(),
    );
    // Order matters in egui: outer panels first, central panel last.
    egui::Panel::top("title_bar")
        .exact_size(theme::TITLE_BAR_HEIGHT)
        .frame(theme::bare_chrome())
        .show_separator_line(false)
        .show(ui, |ui| {
            let branch = ws.git.branch().or_else(|| ws.project.branch.clone());
            let run = title_bar::RunBar {
                running: ws.running(),
                debugging: ws.debugging(),
                debug_window: ws.layout.shows(BottomTool::Debug),
                plugins: ws.plugin_rows(settings),
                plugin_running: ws.plugins.running().map(str::to_owned),
            };
            let name = |s: &crate::history::Step| {
                s.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            };
            let history = title_bar::History {
                back: ws.back().map(name),
                forward: ws.forward().map(name),
            };
            actions.extend(title_bar::show_workspace(
                ui,
                &ws.project,
                &ws.editor,
                branch.as_deref(),
                &history,
                ws.problem_counts(),
                &run,
            ));
            if ws.ask_create_makefile {
                match ask_create_makefile(ui.ctx(), &ws.project.name) {
                    Some(true) => actions.push(Action::CreateMakefile),
                    Some(false) => ws.ask_create_makefile = false,
                    None => {}
                }
            }
        });
    if settings.editor.breadcrumbs {
        breadcrumbs_bar(ui, ws);
    } else {
        ws.breadcrumbs.close();
    }
    egui::Panel::bottom("status_bar")
        .exact_size(theme::STATUS_BAR_HEIGHT)
        .frame(theme::chrome())
        .show_separator_line(false)
        .show(ui, |ui| {
            let mut tasks = Vec::new();
            if let Some(name) = ws.plugins.running() {
                tasks.push(format!("Running {name}…"));
            }
            if ws.gopls.as_ref().is_some_and(|g| g.status() == Ok(false)) {
                tasks.push("Starting gopls…".to_owned());
            }
            let branch = ws.git.branch().filter(|_| ws.git.is_repo() == Some(true));
            let mut items = status_bar::items(&ws.editor, settings, branch.as_deref(), &tasks);
            if let Some(action) = ws.git.busy() {
                let running = ws.git.busy_for().unwrap_or_default();
                items.push(status_bar::git_item(&action.label(), running));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
            }
            items.insert(0, status_bar::index_item(&ws.index));
            items.insert(1, mcp);
            if let Some(title) = ws.editor.docs.iter().find_map(editor::Doc::ai_running) {
                items.push(status_bar::ai_item(&title));
            }
            if ws.bookmarks.index.ready {
                items.extend(status_bar::marker_items(ws.bookmarks.index.counts()));
            }
            let every = std::time::Duration::from_secs(
                u64::from(settings.github.refresh_minutes.max(1)) * 60,
            );
            let github = ws
                .github_counts
                .tick(ui.ctx(), settings.github.status_bar_on(), every)
                .cloned();
            if let Some(open) = &github {
                items.extend(status_bar::github_items(open, settings.github.panel_on()));
            }
            if ws.git.is_repo() == Some(true)
                && let Some(stat) = ws.git.diff_stat()
            {
                items.push(status_bar::changes_item(stat));
            }
            if let Some(why) = ws.git.damaged().or_else(|| ws.git.status_error()) {
                items.push(status_bar::git_error_item(&why));
            }
            // List mode with the list out of sight: say what's unsaved.
            let list_shown = settings.editor.list() && ws.layout.side == Some(SideTool::Project);
            if !settings.editor.tabs()
                && !list_shown
                && let Some(item) =
                    status_bar::unsaved_item(ws.editor.docs.iter().filter(|d| d.is_dirty()).count())
            {
                items.push(item);
            }
            let module_summary = ws.modules.summary();
            if settings.languages.check_module_updates
                && let Some(item) = status_bar::modules_item(
                    &module_summary,
                    ws.modules.progress(),
                    &ws.project.path,
                )
            {
                items.push(item);
            }
            items.push(status_bar::activity_item(ws.activity.open));
            if std::mem::take(&mut ws.editor.edit_prompts) {
                actions.push(Action::AiPromptsSettings);
            }
            if std::mem::take(&mut ws.editor.edit_plugins) {
                actions.push(Action::PluginEditor);
            }
            actions.extend(ws.editor.run_plugin.take().map(Action::RunPlugin));
            match status_bar::show(ui, &items) {
                Some((status_bar::Click::GoToLine, _)) => {
                    actions.push(Action::Command(Cmd::GoToLine));
                }
                Some((status_bar::Click::Mcp, _)) => actions.push(Action::McpSettings),
                Some((status_bar::Click::Activity, _)) => {
                    // Opened or closed by you: no closing by itself.
                    ws.activity.open = !ws.activity.open;
                    ws.activity.closes_at = None;
                }
                Some((status_bar::Click::Bookmarks, _)) => {
                    ws.layout.side = Some(SideTool::Bookmarks)
                }
                Some((status_bar::Click::Indent, rect)) => ws.indent_menu = (true, rect),
                Some((status_bar::Click::ReadOnly, _)) => {
                    actions.push(Action::Command(Cmd::ToggleReadOnly));
                }
                Some((status_bar::Click::Branch, rect)) => {
                    actions.push(Action::Branches(Some((
                        rect.left_top() - egui::vec2(0.0, 4.0),
                        true,
                    ))));
                }
                Some((status_bar::Click::PullRequests, _)) => {
                    if settings.github.panel_on() {
                        ws.layout.side = Some(SideTool::PullRequests);
                    } else if let Some(url) = github.as_ref().and_then(|o| o.url("pulls")) {
                        actions.push(Action::OpenUrl(url));
                    }
                }
                Some((status_bar::Click::Issues, _)) => {
                    if let Some(url) = github.as_ref().and_then(|o| o.url("issues")) {
                        actions.push(Action::OpenUrl(url));
                    }
                }
                Some((status_bar::Click::ModuleUpdates, rect)) => ws.modules_menu = (true, rect),
                Some((status_bar::Click::Changes, _)) => ws.layout.side = Some(SideTool::Commit),
                Some((status_bar::Click::StopGit, _)) => ws.git.stop(),
                // The list, or Recent Files when it's switched off.
                Some((status_bar::Click::Unsaved, _)) if settings.editor.list() => {
                    ws.layout.side = Some(SideTool::Project);
                }
                Some((status_bar::Click::Unsaved, _)) => {
                    actions.push(Action::Command(Cmd::RecentFiles));
                }
                None | Some((status_bar::Click::Index, _)) => {}
            }
            let dirty = ws.module_files_dirty();
            let (open, at) = &mut ws.modules_menu;
            match status_bar::modules_menu(
                ui.ctx(),
                *at,
                open,
                &module_summary,
                &ws.project.path,
                dirty,
            ) {
                Some(status_bar::ModMenu::Open(path)) => ws.editor.open(&path),
                Some(status_bar::ModMenu::UpdateAll) => ws.update_all_modules(ui.ctx()),
                Some(status_bar::ModMenu::Check) => ws.modules.refresh_all(ui.ctx()),
                None => {}
            }
            let (open, at) = &mut ws.indent_menu;
            if let Some(choice) = status_bar::indent_menu(ui.ctx(), *at, open) {
                let active = ws.editor.active;
                if let Some(doc) = ws.editor.docs.get_mut(active) {
                    doc.indent = choice;
                }
            }
        });
    egui::Panel::left("left_strip")
        .exact_size(theme::TOOL_STRIP_WIDTH)
        .resizable(false)
        .frame(theme::bare_chrome())
        .show_separator_line(false)
        .show(ui, |ui| {
            if let Some(tool) = tool_strip::show_left(ui, &mut ws.layout, &settings.github) {
                ws.toggle_bottom(tool);
            }
        });
    egui::Panel::right("right_strip")
        .exact_size(theme::TOOL_STRIP_WIDTH)
        .resizable(false)
        .frame(theme::bare_chrome())
        .show_separator_line(false)
        .show(ui, |ui| {
            let plugins = ws.plugin_rows(settings);
            let picked = tool_strip::show_right(ui, &plugins);
            actions.extend(picked.map(Action::RunPlugin));
            // The same list for the editor's Right-click › Plugins.
            if ws.editor.plugin_menu != plugins {
                ws.editor.plugin_menu = plugins;
            }
        });

    // Rounded outer corners of the pane block (#31).
    let (side_corners, editor_corners, bottom_corners) =
        theme::workspace_corners(ws.layout.side.is_some(), ws.layout.bottom.is_some());
    if let Some(tool) = ws.layout.bottom {
        egui::Panel::bottom("bottom_panel")
            .resizable(true)
            .default_size(260.0)
            .min_size(80.0)
            .frame(bottom_corners.apply(theme::content()))
            .show_separator_line(true)
            .show(ui, |ui| {
                // One strip of tabs for every terminal and open tool (#49).
                if !ws.layout.tools.contains(&tool) && tool != BottomTool::Terminal {
                    ws.layout.show_bottom(tool);
                }
                let errors = ws.problem_counts().map_or(0, |(errors, _)| errors);
                let tools = ws.layout.docked_tools();
                match bottom_tabs::strip(ui, tool, &tools, &ws.terminal, errors) {
                    Some(StripAction::Select(tab)) => ws.select_tab(tab),
                    Some(StripAction::Float(tab)) => ws.float(tab),
                    Some(StripAction::Close(Tab::Terminal(id))) => {
                        ws.terminal.close(id);
                        if ws.terminal.current().is_none() {
                            ws.layout.terminals_gone();
                        }
                    }
                    Some(StripAction::Close(Tab::Tool(t))) => {
                        let terminals = ws.terminal.current().is_some();
                        ws.layout.close_tool(t, terminals);
                    }
                    Some(StripAction::NewTerminal) => {
                        ws.terminal.new_tab(ui.ctx(), &settings.terminal);
                        ws.layout.show_bottom(BottomTool::Terminal);
                    }
                    None => {}
                }
                // What the strip changed shows next frame.
                if ws.layout.bottom != Some(tool) {
                    ui.ctx().request_repaint();
                    ui.take_available_space();
                    return;
                }
                let tab = match tool {
                    BottomTool::Terminal => None,
                    tool => Some(Tab::Tool(tool)),
                };
                let outcome = match tab {
                    Some(tab) => ws.tab_contents(ui, tab, settings),
                    None => {
                        bottom_panel::show(ui, &mut ws.terminal, settings);
                        None
                    }
                };
                if let Some(Outcome::Terminal(id)) = outcome {
                    ws.show_terminal(ui.ctx(), id);
                }
                ui.take_available_space(); // panels size to content otherwise
            });
    }
    if let Some(tool) = ws.layout.side {
        egui::Panel::left("side_panel")
            .resizable(true)
            .default_size(300.0)
            .min_size(180.0)
            .frame(side_corners.apply(side_panel_frame(tool)))
            .show_separator_line(true)
            .show(ui, |ui| {
                theme::panel_fonts(ui, settings.theme().panel_font_size);
                let active = ws.editor.active_path().map(Path::to_path_buf);
                ws.file_tree.git_enabled = ws.git.is_repo() == Some(true);
                // Names in their Git colours (#7), rebuilt when Git's state
                // or the set of unsaved files changes.
                if ws.file_tree.git_enabled {
                    let mut dirty: Vec<PathBuf> = ws
                        .editor
                        .docs
                        .iter()
                        .filter(|d| d.is_dirty())
                        .filter_map(|d| d.path.clone())
                        .collect();
                    dirty.sort();
                    let key = (ws.git.version(), dirty);
                    if ws.file_tree.tints_stale(&key) {
                        let tints = crate::panels::file_tree::tints::Tints::new(
                            &ws.project.path,
                            &ws.changes().unwrap_or_default(),
                            &ws.git.ignored().unwrap_or_default(),
                        );
                        ws.file_tree.set_tints(Some(key), Some(tints));
                    }
                } else {
                    ws.file_tree.set_tints(None, None);
                }
                // Only a menu needs these.
                ws.file_tree.git =
                    egui::Popup::is_any_open(ui.ctx()).then(|| (ws.git.clone(), ws.changes()));
                if tool == SideTool::Commit {
                    use crate::panels::commit::{self, CommitAction};
                    let root = ws.project.path.clone();
                    ws.commit.set_root(&root);
                    let changes = ws.changes();
                    let busy = ws.git.busy().is_some();
                    let unsaved = ws.editor.docs.iter().filter(|d| d.is_dirty());
                    let unsaved: Vec<_> = unsaved.filter_map(|d| d.path.clone()).collect();
                    match commit::show(
                        ui,
                        &mut ws.commit,
                        &ws.git,
                        changes.as_deref(),
                        &unsaved,
                        &root,
                        busy,
                    ) {
                        Some(CommitAction::Stash(action)) => ws.start_stash(action),
                        Some(CommitAction::Compare { left, right, path }) => {
                            let top = ws.git.top().unwrap_or_else(|| root.clone());
                            ws.editor.open_diff(crate::panels::diff::Viewer::open(
                                &ws.git,
                                left,
                                Some(right),
                                Some(top.join(path)),
                            ));
                        }
                        Some(CommitAction::Commit { push }) => ws.start_commit(push),
                        Some(CommitAction::Open(path)) => {
                            ws.editor.open(&path);
                            ws.editor.focus_active();
                        }
                        Some(CommitAction::Diff(path)) => {
                            ws.editor.open_diff(crate::panels::diff::Viewer::open(
                                &ws.git,
                                "HEAD".into(),
                                None,
                                Some(path),
                            ));
                        }
                        Some(CommitAction::Resolve(path)) => ws.open_merge(&path),
                        Some(CommitAction::NewBranch) => {
                            ws.branch_popup.prompt =
                                Some(crate::panels::branches::Prompt::NewBranch {
                                    from: None,
                                    name: String::new(),
                                    checkout: true,
                                });
                        }
                        Some(CommitAction::Continue) => {
                            if let Err(why) = ws.git.run(crate::git::Action::Continue) {
                                ws.notices.error("Git is busy", why);
                            }
                        }
                        Some(CommitAction::Abort) => {
                            if let Err(why) = ws.git.run(crate::git::Action::Abort) {
                                ws.notices.error("Git is busy", why);
                            }
                        }
                        Some(CommitAction::Update) => {
                            actions.push(Action::Command(Cmd::UpdateProject))
                        }
                        Some(CommitAction::Push) => actions.push(Action::Command(Cmd::Push)),
                        Some(CommitAction::Sync) => actions.push(Action::Command(Cmd::Sync)),
                        None => {}
                    }
                    ui.take_available_space();
                    return;
                }
                if tool == SideTool::PullRequests {
                    use crate::panels::pull_requests::PanelAction;
                    let refresh = std::time::Duration::from_secs(
                        u64::from(settings.github.refresh_minutes.max(1)) * 60,
                    );
                    let picked = ws
                        .pull_requests
                        .show(ui, refresh, settings.github.merge_method);
                    match picked {
                        Some(PanelAction::Open(url)) if url.starts_with("https://") => {
                            actions.push(Action::OpenUrl(url));
                        }
                        Some(PanelAction::Open(_)) | None => {}
                        Some(PanelAction::Copy(url)) => ui.ctx().copy_text(url),
                        Some(PanelAction::Compare(n)) => {
                            ws.editor.open_diff(crate::panels::diff::Viewer::open(
                                &ws.git,
                                "HEAD".into(),
                                Some(format!("refs/remotes/origin/pr/{n}")),
                                None,
                            ));
                        }
                        Some(PanelAction::Run(action)) => {
                            let checkout =
                                matches!(action, crate::github::pulls::PrAction::Checkout(_));
                            match ws.editor.save_files() {
                                Err(e) if checkout => ws
                                    .notices
                                    .error("Couldn't save files before checking out", e),
                                _ => ws.pull_requests.run(action, ui.ctx()),
                            }
                        }
                    }
                    ui.take_available_space();
                    return;
                }
                if tool == SideTool::Structure {
                    let doc = ws.editor.active_doc();
                    use crate::panels::structure::Picked;
                    let picked = crate::panels::structure::show(ui, &mut ws.structure, doc);
                    let active = ws.editor.active;
                    if let Some(picked) = picked
                        && let Some(doc) = ws.editor.docs.get_mut(active)
                    {
                        match picked {
                            Picked::Line(line) => {
                                doc.go_to_line(line);
                                ws.editor.focus_active();
                            }
                            Picked::CollapseFunctions => doc.fold_functions(),
                            Picked::ExpandFunctions => doc.unfold_functions(),
                        }
                    }
                    ui.take_available_space();
                    return;
                }
                if tool == SideTool::Project && settings.editor.list() {
                    crate::panels::open_files::show(
                        ui,
                        &mut ws.editor,
                        &mut ws.file_tree,
                        &ws.project.path,
                    );
                }
                if let Some(nav) = side_panel::show(
                    ui,
                    tool,
                    &ws.project,
                    &mut ws.file_tree,
                    &mut ws.bookmarks,
                    active.as_deref(),
                ) {
                    let focus = tool != SideTool::Project || ui.memory(|m| m.focused().is_none());
                    ws.go(nav, focus);
                }
                ui.take_available_space();
            });
    }
    if let Some(path) = ws.editor.reveal_request.take() {
        ws.layout.side = Some(SideTool::Project);
        ws.file_tree.reveal(&path);
    }
    if let Some(path) = ws.file_tree.diff_request.take() {
        ws.editor.open_diff(crate::panels::diff::Viewer::open(
            &ws.git,
            "HEAD".into(),
            None,
            path,
        ));
    }
    egui::CentralPanel::default()
        .frame(editor_corners.apply(theme::content()))
        .show(ui, |ui| {
            if let Some(editor::EditorAction::SaveAs { id, close }) =
                editor::show(ui, &mut ws.editor, settings)
            {
                actions.push(Action::SaveAs { id, close });
            }
            for note in ws
                .editor
                .docs
                .iter_mut()
                .flat_map(editor::Doc::take_ai_notes)
            {
                use crate::editor::view::AiNote;
                match note {
                    AiNote::Started { title, body } | AiNote::Done { title, body } => {
                        ws.notices.success_as(Kind::Ai, &title, body);
                    }
                    AiNote::Failed { title, body } => {
                        ws.notices.error_as(Kind::Ai, &title, body);
                    }
                    AiNote::Answer(answer) => {
                        ws.ai.add(answer);
                        ws.layout.show_bottom(BottomTool::Ai);
                    }
                }
            }
            if let Some(Err((title, error))) = ws.ai.poll() {
                ws.notices.error_as(Kind::Ai, &title, error);
            }
            // Said once in Activity, not on every keystroke: again only
            // when it changes, or after suggestions were switched off.
            if !settings.suggestions.enabled {
                ws.suggestion_error = None;
            } else if let Some(error) = ws
                .editor
                .docs
                .get_mut(ws.editor.active)
                .and_then(editor::Doc::take_suggestion_error)
                && ws.suggestion_error.as_deref() != Some(error.as_str())
            {
                ws.notices.error_as(Kind::Ai, "Code suggestions", &error);
                ws.suggestion_error = Some(error);
            }
        });
}
