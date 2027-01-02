//! What the bottom panel's tabs show, and the windows they can float in
//! (#57). A floating tab stays in `Layout::tools` (or among the terminals)
//! with all its state, so only where it's drawn changes.

use egui::{Event, Ui, ViewportBuilder, ViewportCommand, ViewportId};

use super::{BottomTool, Cmd, Layout, Workspace, shortcuts, text_event};
use crate::commands;
use crate::panels::bottom_tabs::{Tab, tool_label};
use crate::panels::find_bar::FindBar;
use crate::panels::search_panel::SearchAction;
use crate::panels::{bottom_panel, title_bar};
use crate::settings::Settings;
use crate::theme;

/// A tab in a window of its own.
pub struct Floating {
    tab: Tab,
    /// The window has keyboard focus.
    focused: bool,
    /// Bring the window forward, once it exists.
    raise: bool,
    frames: u8,
    /// ⌘F in a floating terminal.
    find: FindBar,
    /// Events the menu bar took from the window.
    inject: Vec<Event>,
}

/// What using a tab leads to outside it.
pub enum Outcome {
    /// It opened something in the editor.
    Editor,
    /// It asks to see this terminal.
    Terminal(u64),
}

/// A floating tab's viewport: one per tab per window (#28).
fn viewport_id(window: ViewportId, tab: Tab) -> ViewportId {
    ViewportId::from_hash_of(("floating", window, format!("{tab:?}")))
}

impl Layout {
    fn window(&mut self, tab: Tab) -> Option<&mut Floating> {
        self.floating.iter_mut().find(|f| f.tab == tab)
    }

    pub fn is_floating(&self, tab: Tab) -> bool {
        self.floating.iter().any(|f| f.tab == tab)
    }

    /// The floating tab whose window has the keyboard.
    pub fn focused(&self) -> Option<Tab> {
        self.floating.iter().find(|f| f.focused).map(|f| f.tab)
    }

    /// Bring a floating tab's window forward. False if it isn't floating.
    pub fn raise(&mut self, tab: Tab) -> bool {
        let window = self.window(tab);
        window.map(|f| f.raise = true).is_some()
    }

    /// Whether `tool` is on screen, in the panel or floating.
    pub fn shows(&self, tool: BottomTool) -> bool {
        self.bottom == Some(tool) || self.is_floating(Tab::Tool(tool))
    }

    /// The tools with a tab in the strip.
    pub fn docked_tools(&self) -> Vec<BottomTool> {
        let mut tools = self.tools.clone();
        tools.retain(|t| !self.is_floating(Tab::Tool(*t)));
        tools
    }
}

impl Workspace {
    /// The strip's tabs, in order.
    fn docked(&self) -> Vec<Tab> {
        let terminals = self.terminal.tabs.iter().filter(|t| !t.floating);
        let tools = self.layout.docked_tools().into_iter().map(Tab::Tool);
        terminals
            .map(|t| Tab::Terminal(t.id))
            .chain(tools)
            .collect()
    }

    /// Show a tab of the strip.
    pub fn select_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Terminal(id) => {
                self.terminal.select(id);
                self.layout.show_bottom(BottomTool::Terminal);
            }
            Tab::Tool(tool) => self.layout.show_bottom(tool),
        }
    }

    /// Move a tab of the strip to its own window. If it was showing, its
    /// neighbour shows instead, or the panel hides.
    pub fn float(&mut self, tab: Tab) {
        let docked = self.docked();
        let Some(at) = docked.iter().position(|t| *t == tab) else {
            return;
        };
        let showing = match self.layout.bottom {
            Some(BottomTool::Terminal) => self.terminal.current().map(|t| Tab::Terminal(t.id)),
            tool => tool.map(Tab::Tool),
        };
        self.layout.floating.push(Floating {
            tab,
            focused: false,
            raise: true,
            frames: 0,
            find: FindBar::default(),
            inject: Vec::new(),
        });
        if let Tab::Terminal(id) = tab {
            self.terminal.set_floating(id, true);
        }
        if showing == Some(tab) {
            let neighbour = docked.get(at + 1).or(at.checked_sub(1).map(|i| &docked[i]));
            match neighbour {
                Some(next) => self.select_tab(*next),
                None => self.layout.bottom = None,
            }
        }
    }

    /// Put a floating tab back in the strip and show it.
    fn reattach(&mut self, ctx: &egui::Context, tab: Tab) {
        self.layout.floating.retain(|f| f.tab != tab);
        if let Tab::Terminal(id) = tab {
            self.terminal.set_floating(id, false);
        }
        self.select_tab(tab);
        if matches!(tab, Tab::Terminal(_)) {
            self.terminal.focus(ctx);
        }
        self.layout.raise_main = true;
    }

    /// Show a terminal and put the keyboard in it, wherever it is.
    pub fn show_terminal(&mut self, ctx: &egui::Context, id: u64) {
        if !self.layout.raise(Tab::Terminal(id)) {
            self.select_tab(Tab::Terminal(id));
            self.terminal.focus(ctx);
        }
    }

    /// The icon strip and the View menu: show or hide a tool. A floating
    /// one comes forward, as does a terminal when they're all floating.
    pub fn toggle_bottom(&mut self, tool: BottomTool) {
        let hidden = self.layout.bottom != Some(tool);
        if tool == BottomTool::Terminal && hidden && self.terminal.current().is_none() {
            let mut windows = self.layout.floating.iter_mut().rev();
            if let Some(f) = windows.find(|f| matches!(f.tab, Tab::Terminal(_))) {
                f.raise = true;
                return;
            }
        }
        self.layout.toggle_bottom(tool);
    }

    /// A command given while a floating window has the keyboard. True if it
    /// was for that window; the rest act on the main one, which comes
    /// forward if there will be something to see or type there.
    pub fn floating_command(&mut self, ctx: &egui::Context, cmd: Cmd) -> bool {
        let Some(tab) = self.layout.focused() else {
            return false;
        };
        if commands::is_text_command(cmd) {
            if let (Some(event), Some(f)) = (text_event(cmd), self.layout.window(tab)) {
                f.inject.push(event);
            }
            return true;
        }
        match (cmd, tab) {
            (Cmd::CloseTab, _) => self.reattach(ctx, tab),
            (Cmd::Find | Cmd::FindNext | Cmd::FindPrevious, Tab::Terminal(id)) => {
                let Some(f) = self.layout.floating.iter_mut().find(|f| f.tab == tab) else {
                    return true;
                };
                let older = (cmd != Cmd::Find).then_some(cmd == Cmd::FindNext);
                self.terminal.find_in(id, &mut f.find, older);
            }
            (Cmd::ToggleTerminal, Tab::Terminal(_)) => {
                self.layout.raise_main = true;
                self.editor.focus_active();
            }
            _ => {
                // Window commands act on this tab's window from here (#28);
                // Close Window comes forward only to ask about edits.
                let in_place = matches!(cmd, Cmd::NewWindow | Cmd::Quit)
                    || (cmd == Cmd::CloseWindow && !self.editor.any_dirty())
                    || matches!(
                        cmd,
                        Cmd::Settings
                            | Cmd::Help
                            | Cmd::ReportIssue
                            | Cmd::ClearRecent
                            | Cmd::Save
                            | Cmd::SaveAll
                            | Cmd::Stop
                            | Cmd::Fetch
                            | Cmd::WrapLines
                            | Cmd::ZoomIn
                            | Cmd::ZoomOut
                            | Cmd::ActualSize
                    );
                self.layout.raise_main |= !in_place;
                return false;
            }
        }
        true
    }

    /// A floating window's title; None once its terminal has gone.
    fn tab_title(&self, tab: Tab) -> Option<String> {
        match tab {
            Tab::Terminal(id) => {
                let mut tabs = self.terminal.tabs.iter();
                tabs.find(|t| t.id == id).map(|t| t.label())
            }
            Tab::Tool(tool) => Some(tool_label(tool, 0)),
        }
    }

    /// Draw the floating windows. Returns commands typed in them.
    pub fn floating_windows(
        &mut self,
        ctx: &egui::Context,
        settings: &Settings,
        state: &commands::State,
    ) -> Vec<Cmd> {
        let mut typed = Vec::new();
        let tabs: Vec<Tab> = self.layout.floating.iter().map(|f| f.tab).collect();
        for tab in tabs {
            let Some(title) = self.tab_title(tab) else {
                self.layout.floating.retain(|f| f.tab != tab);
                continue;
            };
            let Some(f) = self.layout.window(tab) else {
                continue;
            };
            // These are drawn with the main window, which only runs on
            // input. Keep it running until a new one has painted.
            if f.frames < 3 {
                f.frames += 1;
                ctx.request_repaint();
            }
            let raise = f.raise && f.frames >= 2;
            if raise {
                f.raise = false;
                self.layout.raise_main = false;
                ctx.send_viewport_cmd_to(
                    viewport_id(ctx.viewport_id(), tab),
                    ViewportCommand::Focus,
                );
            }
            let Some(f) = self.layout.window(tab) else {
                continue;
            };
            let mut find = std::mem::take(&mut f.find);
            let inject = std::mem::take(&mut f.inject);
            let builder = ViewportBuilder::default()
                .with_title(&title)
                .with_inner_size([760.0, 440.0])
                .with_min_inner_size([360.0, 200.0])
                .with_fullsize_content_view(true)
                .with_titlebar_shown(false)
                .with_title_shown(false)
                .with_icon(crate::icon::builder_icon());
            let (focused, back, outcome) = ctx.show_viewport_immediate(
                viewport_id(ctx.viewport_id(), tab),
                builder,
                |ui, _class| {
                    let (focused, closing) = ui.ctx().input_mut(|i| {
                        i.events.extend(inject.iter().cloned());
                        let window = i.viewport();
                        (window.focused.unwrap_or(false), window.close_requested())
                    });
                    if focused {
                        typed.extend(shortcuts(ui.ctx(), state));
                    }
                    let back = egui::Panel::top("floating_title")
                        .exact_size(theme::TITLE_BAR_HEIGHT)
                        .frame(theme::chrome())
                        .show_separator_line(false)
                        .show(ui, |ui| title_bar::show_floating(ui, &title))
                        .inner;
                    let outcome = egui::CentralPanel::default()
                        .frame(theme::content())
                        .show(ui, |ui| match tab {
                            Tab::Terminal(id) => {
                                if raise {
                                    self.terminal.focus_tab(ui.ctx(), id);
                                }
                                let term = &mut self.terminal;
                                bottom_panel::show_floating(ui, term, id, &mut find, settings);
                                None
                            }
                            tab => self.tab_contents(ui, tab, settings),
                        })
                        .inner;
                    (focused, back || closing, outcome)
                },
            );
            if let Some(f) = self.layout.window(tab) {
                f.find = find;
                f.focused = focused;
            }
            if outcome.is_some() || back {
                ctx.request_repaint();
            }
            match outcome {
                // Picking a stack frame only shows its line, so the
                // debugger keeps the keyboard.
                Some(Outcome::Editor) => self.layout.raise_main = true,
                Some(Outcome::Terminal(id)) => {
                    self.show_terminal(ctx, id);
                    self.layout.raise_main = true;
                }
                None => {}
            }
            if back {
                self.reattach(ctx, tab);
            }
        }
        // A floating window that's on its way forward wins.
        if std::mem::take(&mut self.layout.raise_main)
            && !self.layout.floating.iter().any(|f| f.raise)
        {
            ctx.send_viewport_cmd_to(ctx.viewport_id(), ViewportCommand::Focus);
        }
        typed
    }

    /// A tool tab's contents, in the panel or in its window.
    pub fn tab_contents(&mut self, ui: &mut Ui, tab: Tab, settings: &Settings) -> Option<Outcome> {
        let Tab::Tool(tool) = tab else {
            return None;
        };
        theme::panel_fonts(ui, settings.theme().panel_font_size);
        let root = self.project.path.clone();
        let mut outcome = None;
        match tool {
            // Terminals are drawn by `bottom_panel`.
            BottomTool::Terminal => {}
            BottomTool::Find => {
                if self.search.rerun {
                    self.search.start(ui.ctx(), &root, &self.editor);
                }
                match crate::panels::search_panel::show(ui, &mut self.search, &root) {
                    Some(SearchAction::Open(path, range)) => {
                        self.editor.open(&path);
                        if let Some(doc) = self.editor.docs.get_mut(self.editor.active) {
                            doc.select_and_show(range);
                            doc.focus();
                        }
                        outcome = Some(Outcome::Editor);
                    }
                    Some(SearchAction::Replace) => {
                        self.replace_in_files();
                        self.search.start(ui.ctx(), &root, &self.editor);
                    }
                    None => {}
                }
            }
            BottomTool::Git => {
                use crate::panels::git_tool::{self, GitToolAction};
                let branches = self.git.branches().unwrap_or_default();
                if self.git.branches().is_none() {
                    self.git.load_branches();
                }
                match git_tool::show(ui, &mut self.git_tool, &self.git, &root, &branches) {
                    Some(GitToolAction::Diff { left, right, path }) => {
                        let top = self.git.top().unwrap_or_else(|| root.clone());
                        self.editor.open_diff(crate::panels::diff::Viewer::open(
                            &self.git,
                            left,
                            Some(right),
                            Some(top.join(path)),
                        ));
                        outcome = Some(Outcome::Editor);
                    }
                    Some(GitToolAction::Run(action)) => {
                        if let Err(why) = self.git.run(action) {
                            self.notices.error("Git is busy", why);
                        }
                    }
                    Some(GitToolAction::OpenWindow(path)) => self.open_elsewhere = Some(path),
                    None => {}
                }
            }
            BottomTool::Debug => {
                let session = self.debug.as_ref();
                let tab =
                    session.and_then(|s| self.terminal.tabs.iter().position(|t| t.id == s.tab));
                let picked = crate::panels::debug::show(
                    ui,
                    session.map(|s| &s.debugger),
                    session.map_or("", |s| s.name.as_str()),
                    tab.map(|i| self.terminal.tabs[i].spec.name.as_str()),
                    &mut self.watches,
                );
                if self.save_watches() {
                    ui.ctx().request_repaint();
                }
                use crate::panels::debug::DebugAction;
                match (picked, tab) {
                    (Some(DebugAction::Open(path, line)), _) => {
                        self.open_debug_position(&path, line);
                    }
                    (Some(DebugAction::Terminal), Some(tab)) => {
                        outcome = Some(Outcome::Terminal(self.terminal.tabs[tab].id));
                    }
                    _ => {}
                }
            }
            BottomTool::Ai => {
                use crate::panels::ai_panel::PanelAction;
                match self.ai.show(ui) {
                    Some(PanelAction::Copy(i)) => {
                        ui.ctx().copy_text(self.ai.answers[i].text.clone());
                        let title = self.ai.answers[i].title.clone();
                        self.notices
                            .success(&title, "Copied the answer to the clipboard");
                    }
                    Some(PanelAction::InsertBelow(i)) => {
                        let a = self.ai.answers[i].clone();
                        if let Some(path) = &a.path {
                            self.editor.open(path);
                            let active = self.editor.active;
                            let put = self.editor.docs.get_mut(active).is_some_and(|d| {
                                d.insert_below(&a.original, &a.range, a.version, &a.text)
                            });
                            if put {
                                outcome = Some(Outcome::Editor);
                            } else {
                                self.notices.error(
                                    &a.title,
                                    "The code it was sent has changed, so nothing was inserted",
                                );
                            }
                        }
                    }
                    Some(PanelAction::AskAgain(i)) => {
                        self.ai.ask_again(i, &settings.ai_setup(), ui.ctx());
                    }
                    None => {}
                }
            }
            BottomTool::Problems => {
                use crate::panels::problems::{self, Status};
                let status = if !settings.languages.use_gopls {
                    Status::Off
                } else if let Some(e) = &self.gopls_error {
                    Status::Failed(e)
                } else if self.gopls.is_some() {
                    Status::Running(&self.problems.1)
                } else {
                    Status::Idle
                };
                let yaml = self.yaml_problems();
                if let Some(problems::Picked {
                    path,
                    line,
                    column,
                    fix,
                }) = problems::show(ui, status, &yaml, &root)
                {
                    self.editor.open_at(&path, Some(line));
                    let active = self.editor.active;
                    if let Some(doc) = self.editor.docs.get_mut(active) {
                        doc.go_to_position(line, column);
                    }
                    if fix {
                        self.editor.fix_problem(Some((path, line)));
                    }
                    outcome = Some(Outcome::Editor);
                }
            }
        }
        outcome
    }
}
