//! The main window. Starts on the welcome screen; opening a project switches
//! to the workspace: title bar, tool strips, side / editor / bottom islands
//! and a status bar. See docs/2026-12-12-look-and-feel.md.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TryRecvError};

use egui::{Key, Modifiers, Ui, ViewportCommand};
use egui_phosphor::regular as icon;

use crate::activity::{self, Kind};
use crate::commands::{self, Cmd};
use crate::editor::changes;
use crate::find::Query;
use crate::menu;
#[cfg(target_os = "macos")]
use crate::menu::MenuAction;
use crate::panels::editor::EditorState;
use crate::panels::settings_window::{self, SettingsUi};
use crate::panels::target_offer::{self, Offer, Wanted};
use crate::panels::{
    bookmarks, bottom_panel,
    bottom_tabs::{self, StripAction, Tab},
    editor, file_tree, side_panel, status_bar, title_bar, tool_strip, welcome,
};
use crate::projects::{Project, RecentProjects};
use crate::settings::Settings;
use crate::theme;

/// Things panels ask the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    OpenFolder,
    /// File › New Window (#28): a Welcome window.
    NewWindow,
    /// File › Close Window, or the window's red button.
    CloseWindow,
    /// Choose where the Welcome screen's dialog puts a project (#69).
    ChooseProjectFolder,
    OpenProject(PathBuf),
    /// Open Settings at the MCP server (#34).
    McpSettings,
    /// Settings › AI Prompts (#29).
    AiPromptsSettings,
    CloseProject,
    ForgetProject(PathBuf),
    Reveal(PathBuf),
    Settings,
    /// Ask for a file name for doc `id`, save it, and close it if `close`.
    SaveAs {
        id: u64,
        close: bool,
    },
    /// Quit the app (asks first if there are unsaved changes).
    Quit,
    /// Open the project's root Makefile, or offer to create one (#24 A).
    OpenMakefile,
    /// Create the root Makefile from the starter template and open it.
    CreateMakefile,
    /// Run a Makefile target in a new terminal tab named after it (#24 B).
    RunMakeTarget(String),
    /// Offer to add a debug target to the Makefile (#60).
    OfferDebugTarget,
    /// Run a registry command (buttons that mirror menu items).
    Command(Cmd),
    /// Show the Problems panel (#13, the title bar's error count).
    ShowProblems,
    /// Open the branch popup (#14) hanging from a point (below it, or
    /// above when `true`); None: under the title bar's branch.
    Branches(Option<(egui::Pos2, bool)>),
    /// Run a plugin (#40) on the current file or selection.
    RunPlugin(crate::plugins::Id),
    /// End the plugin that's running.
    StopPlugin,
    /// Show the Plugin Editor (#12): Settings › Plugins.
    PluginEditor,
    /// Approve the project's plugin file as it is now.
    ApprovePlugins,
    /// Open a web page (a pull request on GitHub).
    OpenUrl(String),
    /// Add plugins from a file you choose to yours.
    ImportPlugins,
}

/// A native file dialog that is open; see [`AckyDevelop::start_dialog`].
pub(crate) enum DialogFor {
    OpenFolder,
    /// Where the Welcome screen's dialog will put a project.
    ProjectFolder,
    SaveAs {
        id: u64,
        close: bool,
    },
    /// A file of plugins to add to yours (#12).
    ImportPlugins,
}

/// Leaving the workspace, waiting on "unsaved changes" confirmation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Leave {
    Quit,
    /// File › Close Window or the red button (#28).
    CloseWindow,
    CloseProject,
    OpenProject(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SideTool {
    Project,
    Commit,
    Structure,
    Bookmarks,
    PullRequests,
}

impl SideTool {
    pub const ALL: [Self; 5] = [
        Self::Project,
        Self::Commit,
        Self::Structure,
        Self::Bookmarks,
        Self::PullRequests,
    ];

    /// Whether it's in the left strip: Pull Requests only while the GitHub
    /// integration and its panel are on.
    pub fn shown(self, github: &crate::settings::GitHub) -> bool {
        self != Self::PullRequests || github.panel_on()
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Project => icon::FOLDER_SIMPLE,
            Self::Commit => icon::GIT_COMMIT,
            Self::Structure => icon::TREE_STRUCTURE,
            Self::Bookmarks => icon::BOOKMARK_SIMPLE,
            Self::PullRequests => icon::GIT_PULL_REQUEST,
        }
    }

    /// Tooltip title; shortcuts come from the command registry.
    pub fn title(self) -> String {
        match self {
            Self::Project => commands::tooltip(Cmd::ToggleProject),
            Self::Commit => "Commit (⌘0)".to_owned(),
            Self::Structure => commands::tooltip(Cmd::ToggleStructure),
            Self::Bookmarks => commands::tooltip(Cmd::ToggleBookmarks),
            Self::PullRequests => commands::tooltip(Cmd::TogglePullRequests),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BottomTool {
    Terminal,
    Find,
    Problems,
    Debug,
    Git,
    /// Answers from AI prompts (#29). Not in `ALL`: it opens when an
    /// answer comes.
    Ai,
}

impl BottomTool {
    pub const ALL: [Self; 5] = [
        Self::Terminal,
        Self::Find,
        Self::Problems,
        Self::Debug,
        Self::Git,
    ];

    pub fn icon(self) -> &'static str {
        match self {
            Self::Terminal => icon::TERMINAL_WINDOW,
            Self::Find => icon::MAGNIFYING_GLASS,
            Self::Problems => icon::WARNING_CIRCLE,
            Self::Debug => icon::BUG,
            Self::Git => icon::GIT_BRANCH,
            Self::Ai => icon::SPARKLE,
        }
    }

    /// Tooltip title; shortcuts come from the command registry.
    pub fn title(self) -> String {
        commands::tooltip(match self {
            Self::Ai => return "AI Answers".to_owned(),
            Self::Terminal => Cmd::ToggleTerminal,
            Self::Find => Cmd::FindInFiles,
            Self::Problems => Cmd::ToggleProblems,
            Self::Debug => Cmd::ToggleDebug,
            Self::Git => Cmd::ToggleGit,
        })
    }
}

/// Which side and bottom panels are showing.
pub struct Layout {
    pub side: Option<SideTool>,
    /// The bottom tool shown; None hides the bottom panel (its tabs stay).
    pub bottom: Option<BottomTool>,
    /// Tool tabs open in the bottom panel (#49), in the order opened.
    /// Terminal sessions have their own tabs, so Terminal isn't listed.
    pub tools: Vec<BottomTool>,
    /// Tabs shown in windows of their own (#57). They keep their place in
    /// `tools`, or among the terminals, for when they're reattached.
    pub floating: Vec<Floating>,
    /// Bring the main window forward (from a floating one).
    pub raise_main: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            side: Some(SideTool::Project),
            bottom: Some(BottomTool::Terminal),
            tools: Vec::new(),
            floating: Vec::new(),
            raise_main: false,
        }
    }
}

impl Layout {
    /// Show `tool` in the bottom panel, opening its tab if it hasn't one.
    /// If it's floating, its window comes forward instead.
    pub fn show_bottom(&mut self, tool: BottomTool) {
        if self.raise(Tab::Tool(tool)) {
            return;
        }
        if tool != BottomTool::Terminal && !self.tools.contains(&tool) {
            self.tools.push(tool);
        }
        self.bottom = Some(tool);
    }

    /// The tool strip and menu toggles: showing `tool` hides the panel
    /// (its tabs stay open); otherwise show it.
    pub fn toggle_bottom(&mut self, tool: BottomTool) {
        if self.bottom == Some(tool) {
            self.bottom = None;
        } else {
            self.show_bottom(tool);
        }
    }

    /// Close a tool's tab. If it was showing, show its right-hand
    /// neighbour, else its left, else a terminal (`terminals` open), else
    /// hide the panel.
    pub fn close_tool(&mut self, tool: BottomTool, terminals: bool) {
        let Some(i) = self.tools.iter().position(|t| *t == tool) else {
            return;
        };
        self.tools.remove(i);
        if self.bottom == Some(tool) {
            self.bottom = self
                .tools
                .iter()
                .skip(i)
                .chain(self.tools.iter().take(i).rev())
                .copied()
                .find(|t| !self.is_floating(Tab::Tool(*t)))
                .or(terminals.then_some(BottomTool::Terminal));
        }
    }

    /// The last terminal closed: show the first tool tab, or hide the
    /// panel.
    pub fn terminals_gone(&mut self) {
        if self.bottom == Some(BottomTool::Terminal) {
            let mut tools = self.tools.iter().copied();
            self.bottom = tools.find(|t| !self.is_floating(Tab::Tool(*t)));
        }
    }
}

pub enum Screen {
    Welcome(Box<welcome::WelcomeState>),
    Workspace(Box<Workspace>),
}

pub struct Workspace {
    pub project: Project,
    pub layout: Layout,
    pub editor: editor::EditorState,
    pub file_tree: file_tree::FileTree,
    /// The open file's path under the title bar.
    pub breadcrumbs: crate::panels::breadcrumbs::Breadcrumbs,
    /// The Structure panel (#68).
    structure: crate::panels::structure::Structure,
    /// Rollback Changes is asking (#66).
    pub rollback: Option<crate::panels::rollback::Ask>,
    /// One is running. Its tabs take the files' old text as an edit, so
    /// nothing else may reload them first.
    rolling_back: bool,
    /// Bookmarks, TODOs and links found in the project (#21).
    pub bookmarks: bookmarks::BookmarksPanel,
    /// Terminal tabs (#12); shells start the first time the panel shows.
    pub terminal: crate::terminal::TerminalPanel,
    /// Find in Files (#29).
    pub search: crate::panels::search_panel::SearchPanel,
    /// CSS classes, routes and templates for completions (#13).
    pub index: crate::index::ProjectIndex,
    /// YAML files that aren't open, checked in the background (#52).
    pub yaml: crate::yaml_check::project::Scanner,
    /// gopls (#13): started when the first Go file opens.
    pub gopls: Option<crate::lsp::Gopls>,
    /// The project's Git repository (#14), if it has one.
    pub git: crate::git::Repo,
    /// The diff viewer (#16), when open.
    /// The branch popup (#14).
    pub branch_popup: crate::panels::branches::BranchPopup,
    /// The Commit tool and Push dialog (#15).
    pub commit: crate::panels::commit::CommitPanel,
    /// The Pull Requests panel (GitHub).
    pub pull_requests: crate::panels::pull_requests::PullRequests,
    /// Notifications in the corner (#15), each also in the Activity log.
    pub notices: crate::panels::notices::Notices,
    /// The code suggestion error last said in Activity, so it's said once.
    pub suggestion_error: Option<String>,
    /// The floating Activity window: open, collapsed.
    pub activity: crate::panels::activity::State,
    /// Breakpoints (#30), saved per project.
    pub breakpoints: crate::dap::Breakpoints,
    /// Expressions to show at each stop (#60), and as last saved.
    pub watches: crate::panels::debug::Watches,
    /// Answers from AI prompts (#29).
    pub ai: crate::panels::ai_panel::AiPanel,
    watches_saved: Vec<String>,
    /// The debug session (#30).
    pub debug: Option<DebugSession>,
    /// The tabs a debug target and the `run` target were started in (#60),
    /// until they end.
    debug_tab: Option<u64>,
    run_tab: Option<u64>,
    /// A target to start once the run or session before it has ended.
    start_next: Option<String>,
    /// The open files as they were when that target was started, until the
    /// session it's for begins.
    debug_built: Option<std::collections::HashMap<PathBuf, String>>,
    /// Offering to add a target (#60), or to install Delve.
    offer: Option<Offer>,
    ask_install_delve: bool,
    /// The debugger state last shown (to follow it when it stops).
    debug_seen: (u64, Option<(PathBuf, usize)>),
    /// The text of each open file when the running program was built, to
    /// translate its line numbers after edits (#43).
    debug_sources: std::collections::HashMap<PathBuf, String>,
    /// The paused line in the editor, and the (file, program line, text
    /// version) it was worked out for.
    debug_line: (Option<(PathBuf, usize, u64)>, Option<usize>),
    /// The Git tool window: log and worktrees (#17).
    pub git_tool: crate::panels::git_tool::GitTool,
    /// The conflict resolver, when open (#17).
    pub merge: Option<crate::panels::merge::MergeTool>,
    /// The status bar's indent menu: open, and where the item is.
    indent_menu: (bool, egui::Rect),
    /// Why gopls isn't running (not found, failed), so it isn't retried
    /// every frame; cleared when the gopls settings change.
    pub gopls_error: Option<String>,
    /// The gopls settings it was started with (on, path).
    gopls_setting: (bool, String),
    /// Tabs that had unsaved changes last frame (to tell gopls of saves).
    gopls_dirty: std::collections::HashSet<u64>,
    /// Diagnostics shown in Problems, refreshed when gopls' version changes.
    problems: (
        u64,
        std::collections::HashMap<PathBuf, Vec<crate::lsp::Diagnostic>>,
    ),
    /// When open files were last checked against the disk (egui time, s).
    last_disk_check: f64,
    /// Window focus last frame, to spot it coming back.
    was_focused: bool,
    /// Asking whether to create a root Makefile.
    ask_create_makefile: bool,
    /// The session last written to `.acky/cache/session.toml` (#50), and
    /// when it was last compared.
    session_saved: crate::session::Session,
    /// Files shown lately, for ⌘E (#64).
    recent_files: crate::recent_files::RecentFiles,
    session_checked: f64,
    /// Where the window is, saved with the session.
    window: Option<crate::session::Window>,
    /// The window as seen last frame: a size counts once it settles.
    window_seen: Option<crate::session::Window>,
    /// Plugin Runner state (#40): the project's plugins and any run.
    pub plugins: PluginState,
    /// A folder to open in a window of its own (a worktree, #28).
    pub open_elsewhere: Option<PathBuf>,
}

/// A debug session, wherever its window is shown.
pub struct DebugSession {
    pub name: String,
    pub debugger: crate::dap::Debugger,
    /// The terminal tab Delve and the program run in (#60).
    pub tab: u64,
}

/// How long leaving a project waits for Delve to end and delete its build.
const DEBUG_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

impl Drop for Workspace {
    fn drop(&mut self) {
        // Closing the terminals would kill Delve before it has tidied up.
        if let Some(s) = self.debug.take() {
            s.debugger.stop();
            self.terminal.wait_for_delve(s.tab, DEBUG_GRACE);
        }
    }
}

/// The root Makefile's text: as it is in its tab, if that's open.
pub fn makefile_text(root: &Path, editor: &EditorState) -> Option<String> {
    let path = crate::makefile::find(root)?;
    match editor.doc_at(&path) {
        Some(doc) => Some(doc.text.clone()),
        None => std::fs::read_to_string(path).ok(),
    }
}

/// How often open files are checked for outside changes.
const DISK_CHECK_SECS: f64 = 2.0;

impl Workspace {
    /// Tabs, positions and panels as they are now (#50).
    fn session(&self) -> crate::session::Session {
        let (tabs, active) = self.editor.session_tabs();
        crate::session::Session {
            tabs,
            active,
            side: self.layout.side.map(|t| format!("{t:?}")),
            bottom: self.layout.bottom.map(|t| format!("{t:?}")),
            bottom_tabs: self.layout.tools.iter().map(|t| format!("{t:?}")).collect(),
            window: self.window,
        }
    }

    /// Reopen the tabs and panels saved last time (#50).
    fn restore_session(&mut self) {
        let saved = crate::session::load(&self.project.path);
        if saved == crate::session::Session::default() {
            return;
        }
        self.window = saved.window;
        self.editor.restore_tabs(&saved.tabs, saved.active);
        let named = |name: &Option<String>| name.clone();
        self.layout.side = named(&saved.side)
            .and_then(|n| SideTool::ALL.into_iter().find(|t| format!("{t:?}") == n));
        let tool = |n: &String| BottomTool::ALL.into_iter().find(|t| format!("{t:?}") == *n);
        self.layout.tools = saved
            .bottom_tabs
            .iter()
            .filter_map(tool)
            .filter(|t| *t != BottomTool::Terminal)
            .collect();
        self.layout.bottom = None;
        if let Some(t) = saved.bottom.as_ref().and_then(tool) {
            self.layout.show_bottom(t);
        }
        self.session_saved = self.session();
        // Last used before there was a list: the tabs are a start.
        if self.recent_files.others(None).is_empty() {
            for tab in saved.tabs.iter().rev() {
                self.recent_files
                    .showing(&self.project.path.join(&tab.path));
            }
        }
    }

    /// Write the session when it changed: at most once a second (scrolling
    /// changes it every frame), or now when `force` (leaving the project).
    fn save_session(&mut self, now: f64, force: bool) {
        if !force && now - self.session_checked < 1.0 {
            return;
        }
        self.session_checked = now;
        let session = self.session();
        if session != self.session_saved {
            crate::session::save(&self.project.path, &session);
            self.session_saved = session;
        }
    }

    /// Take in finished scans, and let open tabs (with unsaved edits)
    /// override the disk for their files.
    fn sync_bookmarks(&mut self) {
        self.bookmarks.poll();
        let index = &mut self.bookmarks.index;
        let mut open = Vec::new();
        for doc in &self.editor.docs {
            if let Some(path) = &doc.path
                && doc.external != Some(editor::External::Deleted)
            {
                index.set_buffer(path, doc.revision, || doc.text.clone());
                open.push(path.as_path());
            }
        }
        index.keep_buffers(&open);
        // The project index (#13) reads open tabs the same way.
        self.index.poll();
        self.yaml.poll();
        if let Ok(mut index) = self.index.shared.write() {
            let mut open = Vec::new();
            for doc in &self.editor.docs {
                if let Some(path) = &doc.path
                    && doc.external != Some(editor::External::Deleted)
                {
                    index.set_buffer(path, doc.revision, || doc.text.clone());
                    open.push(path.as_path());
                }
            }
            index.keep_buffers(&open);
        }
    }

    /// Start gopls when a Go file is open (and it's on), keep it in step
    /// with open Go tabs, and tell it of saves (#13).
    fn sync_gopls(&mut self, ctx: &egui::Context, languages: &crate::settings::Languages) {
        let setting = (languages.use_gopls, languages.gopls_path.clone());
        if setting != self.gopls_setting {
            self.gopls_setting = setting;
            self.gopls = None;
            self.gopls_error = None;
        }
        if !languages.use_gopls {
            self.gopls = None;
            self.editor.gopls = None;
            return;
        }
        let go_open = self
            .editor
            .docs
            .iter()
            .any(|d| d.lang == crate::highlight::Lang::Go && d.path.is_some());
        if self.gopls.is_none() && self.gopls_error.is_none() && go_open {
            match crate::lsp::find_gopls(&languages.gopls_path) {
                Some(exe) => {
                    let wake = {
                        let ctx = ctx.clone();
                        move || ctx.request_repaint()
                    };
                    match crate::lsp::Gopls::start(&exe, &self.project.path, wake) {
                        Ok(g) => {
                            activity::note(Kind::Language, "Started gopls");
                            self.gopls = Some(g);
                        }
                        Err(e) => {
                            activity::error(Kind::Language, format!("gopls didn't start: {e}"));
                            self.gopls_error = Some(e);
                        }
                    }
                }
                None => {
                    self.gopls_error = Some(if languages.gopls_path.trim().is_empty() {
                        "gopls wasn't found. Install it with `go install golang.org/x/tools/gopls@latest`, or set its path in Settings › Languages.".to_owned()
                    } else {
                        format!("gopls wasn't found at {}.", languages.gopls_path.trim())
                    });
                }
            }
        }
        if let Some(Err(e)) = self.gopls.as_ref().map(crate::lsp::Gopls::status) {
            activity::error(Kind::Language, format!("gopls stopped: {e}"));
            self.gopls_error = Some(e);
            self.gopls = None;
        }
        self.editor.gopls.clone_from(&self.gopls);
        let Some(gopls) = &self.gopls else { return };
        let mut open = Vec::new();
        for doc in &self.editor.docs {
            let Some(path) = &doc.path else { continue };
            if doc.lang != crate::highlight::Lang::Go {
                continue;
            }
            gopls.sync(path, doc.version(), || doc.text.clone());
            let dirty = doc.is_dirty();
            if !dirty && self.gopls_dirty.remove(&doc.id) {
                gopls.saved(path);
            } else if dirty {
                self.gopls_dirty.insert(doc.id);
            }
            open.push(path.as_path());
        }
        gopls.keep_open(&open);
        let version = gopls.diagnostics_version();
        if version != self.problems.0 {
            self.problems = gopls.diagnostics();
        }
    }

    /// The branch popup and what git did (#14). Returns a command the
    /// popup picked (Commit…, Push…, Update Project…).
    fn branches(&mut self, ctx: &egui::Context) -> Option<Cmd> {
        use crate::panels::branches::{self, Pick, Prompt};
        let list = self.git.branches();
        let recent = self.git.recent();
        let busy = self.git.busy();
        match branches::show(
            ctx,
            &mut self.branch_popup,
            list.as_deref(),
            &recent,
            busy.as_ref(),
        ) {
            Some(Pick::Compare(left, right)) => self.editor.open_diff(
                crate::panels::diff::Viewer::open(&self.git, left, right, None),
            ),
            Some(Pick::Command(cmd)) => return Some(cmd),
            Some(Pick::Run(action)) => {
                self.git.run(action);
            }
            None => {}
        }
        let outcome = self.git.take_outcome()?;
        use crate::git::Action as Git;
        if let Git::Rollback { planned, .. } = &outcome.action {
            self.rolling_back = false;
            if outcome.result.is_ok() {
                self.rolled_back(planned);
            }
        }
        // Whatever happened, files may have changed (a checkout, a rebase
        // that stopped): reload clean tabs (edited ones get the usual
        // choice) and rescan.
        self.editor.check_disk();
        self.file_tree.refresh();
        self.bookmarks.scanner.request();
        self.index.scanner.request();
        self.yaml.request();
        let title = outcome.action.label();
        if matches!(
            outcome.action,
            Git::AddWorktree { .. } | Git::RemoveWorktree { .. }
        ) {
            self.git_tool.refresh_worktrees();
            self.git.load_branches();
        }
        // Stopped with conflicts (a merge, rebase or update): show them.
        let stash_conflicts = matches!(outcome.action, Git::StashApply { .. })
            && self.git.changes().is_some_and(|changes| {
                let mut changes = changes.iter();
                changes.any(|c| c.status == crate::git::work::Status::Conflicted)
            });
        if self.git.operation().is_some() || stash_conflicts {
            self.layout.side = Some(SideTool::Commit);
            self.commit.tab = crate::panels::commit::Tab::Commit;
        }
        self.commit.stash.reload = true;
        match outcome.result {
            Ok(out) => {
                // Commit and Push puts the commit's summary first.
                let synced = out.lines().any(|l| l == crate::git::work::SYNCED);
                let done = match &outcome.action {
                    Git::Commit {
                        push: false, amend, ..
                    } => {
                        self.commit.committed();
                        if *amend {
                            "Amended the last commit"
                        } else {
                            "Committed"
                        }
                        .to_owned()
                    }
                    Git::Commit { push: true, .. } => {
                        self.commit.committed();
                        if synced {
                            "Committed, updated and pushed"
                        } else {
                            "Committed and pushed"
                        }
                        .to_owned()
                    }
                    Git::PushWith { branch, .. } | Git::Push(branch) if synced => {
                        format!("Updated and pushed {branch}")
                    }
                    Git::PushWith { branch, .. } | Git::Push(branch) => format!("Pushed {branch}"),
                    Git::Update { .. } => "Project updated".to_owned(),
                    Git::Resolve { .. } => "Marked as resolved".to_owned(),
                    Git::Stash { .. } => {
                        self.commit.stash.message.clear();
                        "Changes stashed".to_owned()
                    }
                    Git::StashApply { pop: false, .. } => "Stash applied".to_owned(),
                    Git::StashApply { pop: true, .. } => "Stash applied and deleted".to_owned(),
                    Git::StashDrop { .. } => "Stash dropped".to_owned(),
                    Git::Rollback { target, planned } => {
                        let what = match planned.as_slice() {
                            [one] => &one.path,
                            _ => &target.path,
                        };
                        let name = what.file_name().unwrap_or_default().to_string_lossy();
                        match planned.len() {
                            1 => format!("Rolled back {name}"),
                            n => format!("Rolled back {n} files in {name}"),
                        }
                    }
                    Git::Continue => "Done".to_owned(),
                    Git::Abort => "Aborted".to_owned(),
                    Git::AddWorktree { branch, .. } => format!("Added a worktree for {branch}"),
                    Git::RemoveWorktree { .. } => "Worktree removed".to_owned(),
                    Git::Fetch => "Fetched".to_owned(),
                    _ => {
                        // Branch actions speak for themselves; just log them.
                        activity::note(Kind::Git, format!("{}: done", title.trim_end_matches('…')));
                        return None;
                    }
                };
                // A push's porcelain output is noise; a commit's and an
                // update's summary is worth showing.
                let body = match &outcome.action {
                    Git::PushWith { .. } | Git::Push(_) => String::new(),
                    _ => out.lines().take(6).collect::<Vec<_>>().join("\n"),
                };
                // Successes go only to the Activity log: the change shows
                // for itself. Failures still pop up, with git's output.
                self.notices.log_only(Kind::Git, done, body);
            }
            Err(e) => {
                if let Git::Delete { name, force: false } = &outcome.action
                    && e.contains("not fully merged")
                {
                    activity::warn(
                        Kind::Git,
                        format!("{name} isn't fully merged: asked before deleting it"),
                    );
                    self.branch_popup.prompt = Some(Prompt::ForceDelete(name.clone()));
                    return None;
                }
                // A commit that pushed but failed to push still committed.
                if let Git::Commit { push: true, .. } = &outcome.action
                    && e.starts_with("Committed, but")
                {
                    self.commit.committed();
                }
                // Git's own output, without its hint lines.
                let reason: Vec<&str> = e
                    .lines()
                    .filter(|l| !l.starts_with("hint:") && !l.trim().is_empty())
                    .collect();
                self.notices
                    .error_as(Kind::Git, format!("{title} failed"), reason.join("\n"));
            }
        }
        None
    }

    /// ⌘B: the Makefile's `build` target, else the whole module.
    fn build(&mut self, ctx: &egui::Context, settings: &Settings) {
        if self.has_target("build") {
            self.run_target(ctx, "build", settings);
            return;
        }
        let command = Some("go build ./...");
        self.terminal
            .open_session(ctx, "Build", None, command, &settings.terminal);
        self.layout.show_bottom(BottomTool::Terminal);
    }

    fn has_target(&self, name: &str) -> bool {
        self.makefile().is_some_and(|m| {
            let targets = crate::makefile::targets(&m);
            targets.iter().any(|t| t.name == name)
        })
    }

    /// The open files as they are on disk, which is what gets built.
    fn sources_on_disk(&self) -> std::collections::HashMap<PathBuf, String> {
        let docs = self.editor.docs.iter();
        docs.filter_map(|d| Some((d.path.clone()?, d.saved_text().to_owned())))
            .collect()
    }

    /// The Makefile's text, if there is one: as it is in its tab, if open.
    fn makefile(&self) -> Option<String> {
        makefile_text(&self.project.path, &self.editor)
    }

    /// 🐞: run the Makefile's debug target, or offer to add one (#60).
    fn start_debugging(&mut self, ctx: &egui::Context, settings: &Settings) {
        let makefile = self.makefile();
        match makefile.as_deref().and_then(crate::makefile::debug_target) {
            Some(target) => self.run_target(ctx, &target, settings),
            None if crate::makefile::is_go(&self.project.path) => {
                self.offer_target(Wanted::Debug, true);
            }
            None => self.notices.error(
                "No debug target",
                "Add a target to the Makefile that runs `dlv` with `--headless`.",
            ),
        }
    }

    /// ▶: run the Makefile's `run` target, or offer to add one (#60).
    fn start_running(&mut self, ctx: &egui::Context, settings: &Settings) {
        if self.has_target("run") {
            self.run_target(ctx, "run", settings);
        } else if crate::makefile::is_go(&self.project.path) {
            self.offer_target(Wanted::Run, true);
        } else {
            self.notices.error(
                "No run target",
                "Add a target called `run` to the Makefile.",
            );
        }
    }

    /// Offer to add a target to the Makefile, and to `start` it.
    fn offer_target(&mut self, wanted: Wanted, start: bool) {
        let makefile = self.makefile();
        self.offer = Some(Offer::new(wanted, &self.project.path, makefile, start));
    }

    /// Add what was offered to the Makefile, creating it if need be.
    fn add_target(&mut self, offer: &Offer) {
        let root = self.project.path.clone();
        let added = match crate::makefile::find(&root) {
            Some(path) => {
                // As it is now: it may have changed while it asked.
                let addition = offer.addition(&root, &self.makefile().unwrap_or_default());
                self.editor
                    .append(&path, &addition.text)
                    .map(|()| addition.name)
            }
            None => {
                let path = root.join("Makefile");
                let made = std::fs::write(&path, offer.whole(&root));
                self.editor.open(&path);
                self.file_tree.refresh();
                made.map(|()| offer.wanted.name().to_owned())
                    .map_err(|e| e.to_string())
            }
        };
        match added {
            // Once the offer has gone, so the terminal can take focus.
            Ok(target) if offer.start => self.start_next = Some(target),
            Ok(_) => self.editor.focus_active(),
            Err(e) => self.notices.error("Couldn't change the Makefile", e),
        }
    }

    /// The offers to add a target and to install Delve (#60).
    fn debug_offers(&mut self, ctx: &egui::Context, settings: &Settings) {
        if let Some(offer) = &mut self.offer {
            match target_offer::show(ctx, offer, &self.project.path) {
                Some(true) => {
                    let offer = self.offer.take().expect("just shown");
                    self.add_target(&offer);
                    ctx.request_repaint();
                }
                Some(false) => self.offer = None,
                None => {}
            }
        }
        if self.ask_install_delve
            && let Some(install) = target_offer::show_delve(ctx)
        {
            self.ask_install_delve = false;
            if install {
                self.layout.show_bottom(BottomTool::Terminal);
                self.terminal.run_typed(
                    ctx,
                    "Install Delve",
                    crate::dap::INSTALL,
                    &settings.terminal,
                );
            }
        }
    }

    /// Run a Makefile target in a new terminal tab. One marked
    /// `# ackyDevelop: param` (#56) waits at the prompt for its arguments.
    /// One that starts the debugger (#60) saves edited files first. It and
    /// the `run` target wait for the one before to end.
    fn run_target(&mut self, ctx: &egui::Context, target: &str, settings: &Settings) {
        let makefile = self.makefile().unwrap_or_default();
        let debugs = crate::makefile::debug_targets(&makefile).contains(&target);
        if debugs {
            if crate::makefile::needs_delve(&makefile, target)
                && crate::dap::find_dlv(&settings.languages.dlv_path).is_none()
            {
                self.ask_install_delve = true;
                return;
            }
            if let Err(e) = self.editor.save_files() {
                self.notices
                    .error("Couldn't save files before debugging", e);
                return;
            }
        }
        let before = match target {
            _ if debugs => self.debugging().then_some(self.debug_tab).flatten(),
            "run" => self.run_tab.filter(|id| self.terminal.is_busy(*id)),
            _ => None,
        };
        if let Some(tab) = before {
            match &self.debug {
                Some(s) if debugs && s.debugger.live() => s.debugger.stop(),
                _ => self.terminal.stop(tab),
            }
            self.start_next = Some(target.to_owned());
            return;
        }
        self.layout.show_bottom(BottomTool::Terminal);
        let command = crate::makefile::command(target);
        let edit = crate::makefile::targets(&makefile)
            .iter()
            .any(|t| t.edit && t.name == target);
        if edit {
            // A space, ready for the first argument.
            self.terminal
                .type_command(ctx, target, &format!("{command} "), &settings.terminal);
            return;
        }
        let id = self
            .terminal
            .run_typed(ctx, target, &command, &settings.terminal);
        if debugs {
            self.debug_tab = Some(id);
            self.debug_built = Some(self.sources_on_disk());
        } else if target == "run" {
            self.run_tab = Some(id);
        }
    }

    /// Connect to Delve when it says it's ready in any terminal (#60), and
    /// start a target that waited for the session before it.
    fn watch_for_delve(&mut self, ctx: &egui::Context, settings: &Settings) {
        let dlv = &settings.languages.dlv_path;
        if self.terminal.dlv_path != *dlv {
            self.terminal.dlv_path.clone_from(dlv);
        }
        for (tab, addr) in std::mem::take(&mut self.terminal.delve) {
            self.follow_breakpoints();
            // Started by hand: built from what's on disk now.
            let built = self
                .debug_built
                .take()
                .filter(|_| self.debug_tab == Some(tab));
            self.debug_sources = built.unwrap_or_else(|| self.sources_on_disk());
            let breakpoints = self
                .breakpoints
                .keys()
                .map(|p| (p.clone(), self.program_breakpoints(p)))
                .collect();
            let wake = {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            };
            // Nothing there: the line was old output, or Delve has gone.
            let Ok(debugger) = crate::dap::Debugger::attach(addr, breakpoints, wake) else {
                continue;
            };
            // One session at a time.
            if let Some(old) = self.debug.take() {
                old.debugger.stop();
            }
            let name = self.terminal.tabs.iter().find(|t| t.id == tab);
            self.debug = Some(DebugSession {
                name: name.map(|t| t.spec.name.clone()).unwrap_or_default(),
                debugger,
                tab,
            });
            self.debug_tab = Some(tab);
            self.debug_line = (None, None);
            self.debug_seen = (0, None);
            // A floating one is already on screen; the keyboard stays with
            // the program.
            if !self.layout.is_floating(Tab::Tool(BottomTool::Debug)) {
                self.layout.show_bottom(BottomTool::Debug);
            }
        }
        // Its tab was closed.
        if let Some(s) = &self.debug
            && s.debugger.live()
            && !self.terminal.tabs.iter().any(|t| t.id == s.tab)
        {
            s.debugger.stop();
        }
        // Once they've ended, what else is done in their tabs isn't ours.
        if !self.debugging() {
            self.debug_tab = None;
        }
        if !self.running() {
            self.run_tab = None;
        }
        if self.debug_tab.is_some() || self.run_tab.is_some() {
            // A program ending under a shell announces nothing.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some(target) = self.start_next.take() {
            let waiting = if target == "run" {
                self.run_tab.is_some()
            } else {
                self.debug_tab.is_some()
            };
            if waiting || ctx.memory(|m| m.top_modal_layer().is_some()) {
                self.start_next = Some(target);
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            } else {
                self.run_target(ctx, &target, settings);
            }
        }
    }

    /// Stop the debug session, else what ▶ started.
    fn stop(&mut self) {
        self.start_next = None;
        if let Some(s) = &self.debug
            && s.debugger.live()
        {
            s.debugger.stop();
            return;
        }
        // Still building, or Delve isn't answering; else the `run` target.
        let busy = |id: &u64| self.terminal.is_busy(*id);
        if let Some(id) = self.debug_tab.filter(busy).or(self.run_tab.filter(busy)) {
            self.terminal.stop(id);
        }
    }

    /// The `run` target ▶ started is still going.
    fn running(&self) -> bool {
        self.run_tab.is_some_and(|id| self.terminal.is_busy(id))
    }

    fn debugging(&self) -> bool {
        self.debug.as_ref().is_some_and(|s| s.debugger.live())
            || self.debug_tab.is_some_and(|id| self.terminal.is_busy(id))
    }

    /// Take in breakpoints that moved with their text (#43). Returns the
    /// files they're in.
    fn follow_breakpoints(&mut self) -> Vec<PathBuf> {
        let moved = self.editor.take_moved_breakpoints();
        moved
            .into_iter()
            .map(|(path, lines)| {
                self.breakpoints.insert(path.clone(), lines);
                path
            })
            .collect()
    }

    /// Save the breakpoints as lines of the files on disk, so edits that
    /// are never saved don't leave them in the wrong place.
    fn save_breakpoints(&self) {
        let mut saved = self.breakpoints.clone();
        for doc in self.editor.docs.iter().filter(|d| d.is_dirty()) {
            if let Some(lines) = doc.path.as_ref().and_then(|p| saved.get_mut(p)) {
                *lines = doc.saved_breakpoints();
            }
        }
        crate::dap::save_breakpoints(&self.project.path, &saved);
    }

    /// The changes from the text the running program was built from to
    /// what's in the editor, or None when there are none.
    fn changes_since_build(&self, path: &Path, reverse: bool) -> Option<Vec<changes::Hunk>> {
        let built = self.debug_sources.get(path)?;
        let now = &self.editor.doc_at(path)?.text;
        (built != now).then(|| {
            if reverse {
                changes::hunks(now, built)
            } else {
                changes::hunks(built, now)
            }
        })
    }

    /// Where a line of the running program is in the editor now; None if
    /// it has been deleted.
    fn editor_line(&self, path: &Path, line: usize) -> Option<usize> {
        match self.changes_since_build(path, false) {
            Some(hunks) => changes::follow(&hunks, line),
            None => Some(line),
        }
    }

    /// Tell a live session about a file's breakpoints.
    fn send_breakpoints(&self, path: &Path) {
        if let Some(s) = &self.debug {
            s.debugger
                .set_breakpoints(path, &self.program_breakpoints(path));
        }
    }

    /// A file's breakpoints as lines of the program being debugged: edits
    /// since it was built aren't in it.
    fn program_breakpoints(&self, path: &Path) -> std::collections::BTreeSet<usize> {
        let mut lines = self.breakpoints.get(path).cloned().unwrap_or_default();
        if let Some(hunks) = self.changes_since_build(path, true) {
            lines = lines
                .iter()
                .filter_map(|l| changes::follow(&hunks, *l))
                .collect();
        }
        lines
    }

    /// Open a file where the debugger says it is.
    fn open_debug_position(&mut self, path: &Path, line: usize) {
        let line = self.editor_line(path, line).unwrap_or(line);
        self.editor.open_at(path, Some(line));
    }

    /// Breakpoints toggled in the gutter or moved by edits, the paused
    /// line, and following the debugger to where it stopped (#30). Call
    /// before drawing.
    fn sync_debug(&mut self) {
        // Files opened since the program was built, as they were then.
        if self.debug.is_some() {
            for doc in &self.editor.docs {
                if let Some(path) = &doc.path
                    && !self.debug_sources.contains_key(path)
                {
                    self.debug_sources
                        .insert(path.clone(), doc.saved_text().to_owned());
                }
            }
        }
        let mut changed = self.follow_breakpoints();
        if let Some((path, line)) = self.editor.breakpoint_toggle.take() {
            let lines = self.breakpoints.entry(path.clone()).or_default();
            if !lines.remove(&line) {
                lines.insert(line);
            }
            changed.push(path);
        }
        if !changed.is_empty() {
            for path in &changed {
                self.send_breakpoints(path);
            }
            // Before saving: it reads the lines from the tabs.
            self.mark_breakpoints();
            self.save_breakpoints();
        }
        self.editor.debugging = self.debug.as_ref().is_some_and(|s| s.debugger.live());
        if let Some(expr) = self.editor.watch.take() {
            self.watches.add(&expr);
            self.save_watches();
            self.layout.show_bottom(BottomTool::Debug);
        }
        let position = self.debug.as_ref().and_then(|s| s.debugger.position());
        if let Some(s) = &self.debug {
            s.debugger.set_watches(&self.watches.list);
            let version = s.debugger.version();
            if version != self.debug_seen.0 {
                self.debug_seen.0 = version;
                if position.is_some() && position != self.debug_seen.1 {
                    let (path, line) = position.clone().unwrap();
                    self.open_debug_position(&path, line);
                }
                self.debug_seen.1.clone_from(&position);
            }
        }
        self.mark_breakpoints();
        // The paused line, looked up again only when it or the text changes.
        let key = position.map(|(path, line)| {
            let version = self.editor.doc_at(&path).map_or(0, |d| d.version());
            (path, line, version)
        });
        if key != self.debug_line.0 {
            let line = key.as_ref().and_then(|(p, l, _)| self.editor_line(p, *l));
            self.debug_line = (key, line);
        }
        let (key, line) = &self.debug_line;
        for doc in &mut self.editor.docs {
            let here = key.as_ref().map(|(p, ..)| p) == doc.path.as_ref() && key.is_some();
            doc.set_paused_line(line.filter(|_| here));
        }
    }

    /// Keep the watches for next time; whether they'd changed.
    fn save_watches(&mut self) -> bool {
        let changed = self.watches.list != self.watches_saved;
        if changed {
            crate::dap::save_watches(&self.project.path, &self.watches.list);
            self.watches_saved.clone_from(&self.watches.list);
        }
        changed
    }

    /// Open what a bookmark, a link or the Project tree leads to, or say
    /// why not.
    fn go(&mut self, nav: bookmarks::Nav, focus: bool) {
        match nav {
            bookmarks::Nav::Open { path, line } => {
                self.editor.open_at(&path, line);
                if focus {
                    self.editor.focus_active();
                }
            }
            bookmarks::Nav::Error(message) => self.editor.error = Some(message),
        }
    }

    /// Give every tab its breakpoints.
    fn mark_breakpoints(&mut self) {
        for doc in &mut self.editor.docs {
            let lines = doc.path.as_ref().and_then(|p| self.breakpoints.get(p));
            doc.set_breakpoints(lines.cloned().unwrap_or_default());
        }
    }

    /// Commit the ticked files (#15): save edited files first, so git
    /// commits what's on screen.
    fn start_commit(&mut self, push: bool) {
        // What's ticked, including files only edited in the editor (which
        // drop out of the list once saved), then save.
        let changes = self.changes().unwrap_or_default();
        let paths = self.commit.selection(&changes);
        if let Err(e) = self.editor.save_files() {
            self.notices
                .error("Couldn't save files before committing", e);
            return;
        }
        self.git.run(crate::git::Action::Commit {
            message: self.commit.message.trim().to_owned(),
            paths,
            amend: self.commit.amend,
            push,
        });
    }

    /// Make, apply or drop a stash (#65). Open files are saved first, so
    /// what's on screen is what's stashed, or what git won't overwrite.
    fn start_stash(&mut self, action: crate::git::Action) {
        let drop = matches!(action, crate::git::Action::StashDrop { .. });
        if !drop && let Err(e) = self.editor.save_files() {
            self.notices.error("Couldn't save files first", e);
            return;
        }
        self.git.run(action);
    }

    /// Update Project (#15): save, then stash, pull and restore.
    fn start_update(&mut self, rebase: bool) {
        if let Err(e) = self.editor.save_files() {
            self.notices.error("Couldn't save files before updating", e);
            return;
        }
        self.git.run(crate::git::Action::Update { rebase });
    }

    /// Open the Push dialog for the current branch (#15).
    fn open_push(&mut self) {
        self.commit.push = Some(crate::panels::commit::PushDialog::open(&self.git));
    }

    /// The changed files for the Commit tool: git's list plus files with
    /// unsaved edits (they're saved when you commit, as in GoLand).
    fn changes(&self) -> Option<Vec<crate::git::work::Change>> {
        use crate::git::work::{Change, Status};
        let mut list = self.git.changes()?;
        for doc in self.editor.docs.iter().filter(|d| d.is_dirty()) {
            let Some(path) = &doc.path else { continue };
            if path.starts_with(&self.project.path) && !list.iter().any(|c| &c.path == path) {
                list.push(Change {
                    path: path.clone(),
                    from: None,
                    status: Status::Modified,
                    staged: false,
                    unstaged: true,
                });
            }
        }
        list.sort_by(|a, b| {
            (a.status == Status::Untracked)
                .cmp(&(b.status == Status::Untracked))
                .then(a.path.cmp(&b.path))
        });
        Some(list)
    }

    /// Open the conflict resolver on a file (#17).
    fn open_merge(&mut self, path: &Path) {
        let top = self.git.top().unwrap_or_else(|| self.project.path.clone());
        let sides = crate::git::conflict::sides(&top);
        match crate::panels::merge::MergeTool::open(path, sides) {
            Ok(m) => self.merge = Some(m),
            Err(e) => self.notices.error("Can't resolve this file", e),
        }
    }

    /// Files went back to how they are at HEAD (#66): their tabs take that
    /// as one edit, unsaved changes and all, so ⌘Z can bring it back.
    fn rolled_back(&mut self, files: &[crate::git::rollback::Item]) {
        use crate::git::rollback::Fate;
        for file in files {
            if file.fate == Fate::Unversioned {
                self.git.forget(&file.path);
                continue;
            }
            let docs = self.editor.docs.iter_mut();
            for doc in docs.filter(|d| d.path.as_ref() == Some(&file.path)) {
                if let Err(e) = doc.adopt_disk_edit() {
                    self.editor.error = Some(e);
                }
            }
        }
    }

    /// The Pull Requests panel's dialog and what its actions did.
    fn pull_request_overlays(&mut self, ctx: &egui::Context, github: &mut crate::settings::GitHub) {
        if let Some(action) = self.pull_requests.dialog(ctx) {
            self.pull_requests.run(action, ctx);
        }
        if let Some(method) = self.pull_requests.take_merge_choice() {
            github.merge_method = method;
        }
        let Some((action, result)) = self.pull_requests.take_outcome() else {
            return;
        };
        use crate::github::pulls::PrAction;
        if matches!(action, PrAction::Checkout(_)) {
            // Like a git action: the branch and files changed underneath.
            self.git.refresh();
            self.git.load_status();
            self.git.load_branches();
            self.editor.check_disk();
            self.file_tree.refresh();
        }
        match result {
            Ok(_) => self.notices.log_only(Kind::Git, action.done(), ""),
            Err(why) => self.notices.error_as(Kind::Git, "GitHub", why),
        }
    }

    /// Project › Git › Rollback Changes… and Show History (#66).
    fn project_git(&mut self, ctx: &egui::Context) {
        use crate::panels::rollback::{self, Answer, Ask};
        if std::mem::take(&mut self.file_tree.status_request) {
            self.git.load_status();
        }
        if let Some(path) = self.file_tree.history_request.take() {
            let top = self.git.top().unwrap_or_default();
            let rel = path.strip_prefix(&top).unwrap_or(&path);
            self.git_tool.show_history(rel);
            self.layout.show_bottom(BottomTool::Git);
        }
        if let Some(path) = self.file_tree.rollback_request.take() {
            let dirty = self.editor.docs.iter().filter(|d| d.is_dirty());
            let target = crate::git::rollback::Target {
                unsaved: dirty.filter_map(|d| d.path.clone()).collect(),
                path,
            };
            self.rollback = Some(Ask::new(&self.project.path, &self.git, target));
        }
        let Some(ask) = &mut self.rollback else {
            return;
        };
        let busy = self.git.busy().is_some();
        let open = |path: &Path| self.editor.doc_at(path).is_some();
        match rollback::show(ctx, ask, busy, open) {
            Some(Answer::Run(action)) => {
                if self.git.run(action) {
                    self.rolling_back = true;
                    self.rollback = None;
                }
            }
            Some(Answer::Cancel) => self.rollback = None,
            Some(Answer::Nothing(why)) => {
                self.notices.error("Nothing was rolled back", why);
                self.rollback = None;
            }
            None => {}
        }
    }

    /// The resolver, the Push dialog, Rollback and the notifications.
    fn git_overlays(&mut self, ctx: &egui::Context) {
        self.project_git(ctx);
        if let Some(m) = &mut self.merge {
            use crate::panels::merge::{self, MergePick};
            match merge::show(ctx, m) {
                Some(MergePick::Apply(content)) => {
                    let path = m.path.clone();
                    self.git.run(crate::git::Action::Resolve { path, content });
                    self.merge = None;
                }
                Some(MergePick::Cancel) => self.merge = None,
                None => {}
            }
        }
        if let Some(dialog) = &mut self.commit.push {
            let (action, open) = crate::panels::commit::push_dialog(ctx, dialog);
            if let Some(action) = action {
                self.git.run(action);
            }
            if !open {
                self.commit.push = None;
            }
        }
    }

    /// Every problem known, by file: gopls' and the YAML checker's.
    pub fn all_problems(&self) -> std::collections::HashMap<PathBuf, Vec<crate::lsp::Diagnostic>> {
        let mut all = self.yaml_problems();
        if self.gopls.is_some() {
            for (path, found) in &self.problems.1 {
                all.entry(path.clone()).or_default().extend(found.clone());
            }
        }
        all
    }

    /// The YAML checker's findings by file (#48): an open tab's are for
    /// its text, the rest for the files on disk (#52).
    pub fn yaml_problems(&self) -> std::collections::HashMap<PathBuf, Vec<crate::lsp::Diagnostic>> {
        let mut all = self.yaml.problems.clone();
        for doc in self.editor.docs.iter().filter(|d| d.yaml_checked()) {
            let Some(path) = &doc.path else { continue };
            if doc.yaml_problems().is_empty() {
                all.remove(path);
            } else {
                all.insert(path.clone(), doc.yaml_problems().to_vec());
            }
        }
        all
    }

    /// The counts to remember for the Welcome screen (#5): None until
    /// gopls, when running, has reported at least once, and None when
    /// there's nothing to say, so a quick visit keeps the last known count.
    pub fn problems_to_keep(&self) -> Option<(usize, usize)> {
        if self.gopls.is_some() && self.problems.0 == 0 {
            return None;
        }
        self.problem_counts()
    }

    /// (errors, warnings) in gopls' report (when it's running) and in
    /// YAML files. None when there's nothing to say: gopls isn't
    /// running and YAML is clean.
    pub fn problem_counts(&self) -> Option<(usize, usize)> {
        let go = self
            .gopls
            .as_ref()
            .map(|_| crate::panels::problems::counts(&self.problems.1));
        let yaml = crate::panels::problems::counts(&self.yaml_problems());
        match go {
            Some((e, w)) => Some((e + yaml.0, w + yaml.1)),
            None if yaml != (0, 0) => Some(yaml),
            None => None,
        }
    }

    /// Replace in Files (#29): every ticked result. Open files are edited
    /// in the editor (one undo step each); closed files are written only if
    /// unchanged since the search (#1). Leaves a report on the panel.
    pub fn replace_in_files(&mut self) {
        let Some(Ok(Some(matcher))) = self.search.searched_query().map(Query::compile) else {
            return;
        };
        let replacement = self.search.replacement.clone();
        let (mut files, mut matches) = (0, 0);
        let mut skipped: Vec<String> = Vec::new();
        let root = self.project.path.clone();
        let targets: Vec<_> = self
            .search
            .results
            .iter()
            .filter(|f| !self.search.excluded.contains(&f.path))
            .map(|f| (f.path.clone(), f.stamp))
            .collect();
        for (path, stamp) in targets {
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();
            if let Some(doc) = self
                .editor
                .docs
                .iter_mut()
                .find(|d| d.path.as_deref() == Some(path.as_path()))
            {
                let edits: Vec<_> = matcher
                    .find_all(&doc.text)
                    .iter()
                    .map(|h| {
                        (
                            h.chars.clone(),
                            matcher.replacement(&doc.text, h, &replacement),
                        )
                    })
                    .collect();
                if !edits.is_empty() {
                    files += 1;
                    matches += edits.len();
                    doc.replace_ranges(&edits, None);
                }
                continue;
            }
            // Searched as an unsaved buffer that has since been closed.
            let Some(stamp) = stamp else {
                skipped.push(format!("{rel} (closed since the search)"));
                continue;
            };
            match crate::search::replace_on_disk(&path, stamp, &matcher, &replacement) {
                Ok(0) => {}
                Ok(n) => {
                    files += 1;
                    matches += n;
                }
                Err(crate::search::Skipped::Changed) => {
                    skipped.push(format!("{rel} (changed on disk)"))
                }
                Err(crate::search::Skipped::Failed(e)) => skipped.push(format!("{rel} ({e})")),
            }
        }
        let mut report = format!("Replaced {matches} in {files} files");
        if !skipped.is_empty() {
            report.push_str(&format!("; skipped {}", skipped.join(", ")));
        }
        self.search.report = Some(report);
        self.file_tree.refresh();
    }

    fn apply_file_operation(&mut self, op: &crate::file_ops::Operation) -> std::io::Result<()> {
        use crate::file_ops::{Operation, Template};
        if let Some(to) = op.destination()
            && self
                .editor
                .docs
                .iter()
                .any(|d| d.path.as_ref().is_some_and(|p| p.starts_with(to)))
        {
            return Err(std::io::Error::other(
                "That destination already has an open tab.",
            ));
        }
        op.run(&self.project.path)?;
        self.file_tree.applied(op);
        self.bookmarks.poll();
        match op {
            Operation::Move(from, to) => {
                self.editor.move_tabs(from, to);
                self.recent_files.moved(from, to);
                self.bookmarks.index.change_paths(from, Some(to));
                if let Ok(mut index) = self.index.shared.write() {
                    index.forget(from);
                }
            }
            Operation::Remove { path, permanent } => {
                self.editor.deleted_here(path);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                activity::note(
                    Kind::Info,
                    if *permanent {
                        format!("Deleted {name}")
                    } else {
                        format!("Moved {name} to the Trash")
                    },
                );
                self.bookmarks.index.change_paths(path, None);
                if let Ok(mut index) = self.index.shared.write() {
                    index.forget(path);
                }
            }
            Operation::Create(kind, path) if *kind != Template::Folder => {
                self.editor.open(path);
            }
            _ => {}
        }
        self.editor.check_disk();
        self.editor.focus_active();
        self.sync_bookmarks();
        self.bookmarks.scanner.request();
        self.index.scanner.request();
        self.yaml.request();
        Ok(())
    }

    /// Pick up changes from outside the app on focus and every two seconds.
    fn watch_disk(&mut self, ctx: &egui::Context) {
        let (now, focused) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
        let regained = focused && !self.was_focused;
        self.was_focused = focused;
        if regained || now - self.last_disk_check >= DISK_CHECK_SECS {
            self.last_disk_check = now;
            let skip = self.plugins.changing();
            if !self.rolling_back && self.editor.check_disk_except(skip) {
                ctx.request_repaint();
            }
            self.file_tree.refresh();
            self.bookmarks.scanner.request();
            self.index.scanner.request();
            self.yaml.request();
            self.git.refresh();
            // The tree's colours need it too (#7), not only Commit; only
            // while a side panel shows them, so a hidden one costs nothing.
            if self.layout.side.is_some() && self.git.is_repo() == Some(true) {
                self.git.load_status();
            }
            if self.layout.side == Some(SideTool::Commit) {
                self.commit.stash.reload = true;
            }
        }
        // The branch follows checkouts made outside the app.
        if let Some(branch) = self.git.branch()
            && self.project.branch.as_ref() != Some(&branch)
        {
            self.project.branch = Some(branch);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(DISK_CHECK_SECS));
    }
}

pub struct AckyDevelop {
    /// The window being drawn (#28); see [`WindowState`]. Between frames,
    /// the one in the root viewport.
    pub win: WindowState,
    /// Every other window, each in a viewport of its own.
    pub others: Vec<WindowState>,
    /// The window the menu bar and its shortcuts act on.
    focused: egui::ViewportId,
    /// Numbers new windows' viewports.
    next_window: u64,
    /// The one MCP server, for every window (#28).
    pub mcp: crate::mcp::host::Host,
    /// One of the app's windows had focus last frame: a question can bring
    /// its window forward without taking focus from another app.
    app_active: bool,
    /// A window had focus this frame.
    seen_focus: bool,
    /// The root window took a window while out of sight: draws left before
    /// it's seen, so it never shows empty, or a Welcome screen on its way to
    /// a project.
    root_reveal: Option<u8>,
    /// The focused window's state, for the menu bar.
    menu_state: Option<(commands::State, menu::Checks)>,
    /// New windows, made between windows' frames (#28).
    opening: Vec<WindowState>,
    /// A window is in the root viewport. With none, the root window is
    /// hidden: the app keeps running with no windows.
    pub root_open: bool,
    /// ⌘Q: asking each window with unsaved changes in turn.
    quitting: bool,
    /// Menu picks made with no window on screen (#28).
    hidden_picks: Vec<Cmd>,
    pub recent: RecentProjects,
    /// The Welcome screen's badges (#5).
    pub project_stats: crate::project_stats::ProjectStats,
    pub icon: egui::TextureHandle,
    /// The Welcome sidebar's own small logo.
    pub sidebar_icon: egui::TextureHandle,
    pub settings: Settings,
    /// What is on disk; compared each frame to spot changes.
    saved_settings: Settings,
    settings_ui: SettingsUi,
    /// Web pages asked for; tests don't open a browser.
    #[cfg(test)]
    opened_urls: Vec<String>,
    /// Set once the user has agreed to quit, so the close goes through.
    allow_close: bool,
    /// settings.toml: changes are written there, and edits made to it
    /// elsewhere are read back (#11). None in tests.
    settings_file: Option<PathBuf>,
    /// When settings.toml last changed, as far as the app knows.
    settings_stamp: Option<std::time::SystemTime>,
    /// When settings.toml was last checked for outside edits.
    settings_checked: Option<std::time::Instant>,
    /// The native menu bar (macOS). None in tests.
    menu: Option<menu::MenuBar>,
}

impl AckyDevelop {
    /// `folder` (a folder or file from the command line) opens straight away.
    pub fn new(ctx: &egui::Context, folder: Option<PathBuf>) -> Self {
        let mut app = Self::without_menu(ctx, folder);
        app.menu = Some(menu::MenuBar::install(ctx));
        app
    }

    /// Without the native menu bar, which needs a real window (tests).
    pub fn without_menu(ctx: &egui::Context, folder: Option<PathBuf>) -> Self {
        theme::install_fonts(ctx);
        let settings_file = crate::settings::settings_file();
        let settings = settings_file
            .as_deref()
            .map(Settings::load_from)
            .unwrap_or_default();
        theme::apply(ctx, &settings);
        crate::suggestions::use_never_send(&settings.never_send);
        let mut app = Self {
            saved_settings: settings.clone(),
            settings,
            settings_ui: SettingsUi::default(),
            #[cfg(test)]
            opened_urls: Vec::new(),
            win: WindowState::welcome(egui::ViewportId::ROOT),
            others: Vec::new(),
            focused: egui::ViewportId::ROOT,
            next_window: 0,
            mcp: {
                let mut mcp = crate::mcp::host::Host::default();
                if let Some(dir) = crate::mcp::socket_dir() {
                    mcp.set_dir(dir);
                }
                mcp
            },
            app_active: false,
            seen_focus: false,
            root_reveal: None,
            menu_state: None,
            opening: Vec::new(),
            root_open: true,
            quitting: false,
            hidden_picks: Vec::new(),
            recent: RecentProjects::load(),
            project_stats: crate::project_stats::ProjectStats::load(),
            icon: crate::icon::texture(ctx),
            sidebar_icon: crate::icon::sidebar_texture(ctx),
            allow_close: false,
            settings_stamp: settings_file.as_deref().and_then(Settings::modified),
            settings_file,
            settings_checked: None,
            menu: None,
        };
        // A file opens its folder as the project, with the file in a tab.
        match folder.and_then(|f| f.canonicalize().ok()) {
            Some(path) if path.is_file() => {
                if let Some(dir) = path.parent() {
                    app.open(ctx, dir);
                }
                if let Screen::Workspace(ws) = &mut app.win.screen {
                    ws.editor.open(&path);
                }
            }
            Some(dir) => app.open(ctx, &dir),
            None => {}
        }
        app
    }

    /// An app that never reads or writes the user's settings or recent
    /// projects, for tests.
    #[cfg(test)]
    pub fn for_tests(ctx: &egui::Context, settings: Settings) -> Self {
        theme::install_fonts(ctx);
        theme::apply(ctx, &settings);
        Self {
            saved_settings: settings.clone(),
            settings,
            settings_ui: SettingsUi::default(),
            #[cfg(test)]
            opened_urls: Vec::new(),
            win: WindowState::welcome(egui::ViewportId::ROOT),
            others: Vec::new(),
            focused: egui::ViewportId::ROOT,
            next_window: 0,
            mcp: Default::default(),
            app_active: false,
            seen_focus: false,
            root_reveal: None,
            menu_state: None,
            opening: Vec::new(),
            root_open: true,
            quitting: false,
            hidden_picks: Vec::new(),
            recent: RecentProjects::default(),
            project_stats: Default::default(),
            icon: crate::icon::texture(ctx),
            sidebar_icon: crate::icon::sidebar_texture(ctx),
            allow_close: false,
            settings_file: None,
            settings_stamp: None,
            settings_checked: None,
            menu: None,
        }
    }

    /// Show a native file dialog without blocking the frame.
    ///
    /// The dialog runs its own modal event loop. Started from inside a frame
    /// (a winit event handler) it lets winit receive events re-entrantly,
    /// which aborts the app, e.g. when the window is moved. So it is started
    /// from a thread (rfd hands it to the main queue, outside any handler)
    /// and the answer comes back through a channel.
    fn start_dialog(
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
    fn poll_dialog(&mut self, ctx: &egui::Context) {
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

    fn has_unsaved(&self) -> bool {
        self.win.unsaved()
    }

    /// Leave now, or ask first when there are unsaved changes.
    fn leave(&mut self, ctx: &egui::Context, leave: Leave) {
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
    fn confirm_leave(&mut self, ctx: &egui::Context) {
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

    fn handle(&mut self, ctx: &egui::Context, action: Action) {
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
    fn edit_settings_file(&mut self, ctx: &egui::Context) {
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
    fn reload_settings(&mut self, ctx: &egui::Context) {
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
    fn watch_settings_file(&mut self, ctx: &egui::Context) {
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

    /// No window on screen or on its way (#28).
    fn nothing_shown(&self) -> bool {
        menu::wakes(self.root_open, self.others.len()) && self.opening.is_empty()
    }

    /// `self.win` is the hidden root's empty slot, not a window.
    fn in_hidden_root(&self) -> bool {
        !self.root_open && self.win.viewport == egui::ViewportId::ROOT
    }

    /// Open `path` in this window, in place of its project (tests that
    /// switch or reload a project).
    #[cfg(test)]
    pub fn reopen(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.leave(ctx, Leave::OpenProject(path));
    }

    /// Run `f` with window `id` swapped into `self.win` (or the root's).
    fn in_window(&mut self, id: egui::ViewportId, f: impl FnOnce(&mut Self)) {
        match self.others.iter().position(|w| w.viewport == id) {
            Some(i) => {
                std::mem::swap(&mut self.win, &mut self.others[i]);
                f(self);
                std::mem::swap(&mut self.win, &mut self.others[i]);
            }
            None => f(self),
        }
    }

    /// The window the menu bar acts on.
    fn focused_window(&mut self) -> &mut WindowState {
        let id = self.focused;
        match self.others.iter_mut().position(|w| w.viewport == id) {
            Some(i) => &mut self.others[i],
            None => &mut self.win,
        }
    }

    /// The window with `project` open (or opening), if there is one.
    fn window_with(&self, project: &Path) -> Option<egui::ViewportId> {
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
    fn open_project(&mut self, ctx: &egui::Context, path: PathBuf) {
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

    /// A new window: Welcome, or opening `project` (in its own first frame,
    /// so its title and place go to it, not to this window).
    fn open_window(&mut self, ctx: &egui::Context, project: Option<PathBuf>) {
        let id = egui::ViewportId::from_hash_of(("window", self.next_window));
        self.next_window += 1;
        let mut win = WindowState::welcome(id);
        // A little down and right of this one, the same size.
        win.place = ctx.input(|i| {
            let v = i.viewport();
            Some((
                v.outer_rect?.min + egui::vec2(30.0, 30.0),
                v.inner_rect?.size(),
            ))
        });
        win.actions.extend(project.map(Action::OpenProject));
        self.opening.push(win);
        ctx.request_repaint();
    }

    /// After every window's frame: drop closed windows, show new ones.
    /// Runs in the root pass, where `self.win` is the root's.
    fn arrange_windows(&mut self, ctx: &egui::Context) {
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
    fn quit_step(&mut self, ctx: &egui::Context) {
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
    fn draw_others(&mut self, ctx: &egui::Context) {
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
    fn show_palette(&mut self, ctx: &egui::Context) {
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
    fn poll_mcp(&mut self, ctx: &egui::Context) {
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
    fn open_projects(&self) -> Vec<crate::mcp::route::Open<egui::ViewportId>> {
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
    fn route_mcp(&mut self, ctx: &egui::Context) {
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

    /// What the app looks like, for command availability.
    fn command_state(&self, ctx: &egui::Context) -> commands::State {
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
                }
            }
        }
    }

    /// Ticks on the View menu.
    fn menu_checks(&self) -> menu::Checks {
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
                if let Some(id) = ws.editor.active_tab_id() {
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
                ws.git.run(crate::git::Action::Fetch);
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

    fn open(&mut self, ctx: &egui::Context, path: &Path) {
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
fn place_window(ctx: &egui::Context, window: crate::session::Window) {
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

/// The text on the system clipboard (in tests, what the test put there).
pub(crate) fn clipboard_text() -> Option<String> {
    #[cfg(test)]
    {
        TEST_CLIPBOARD.with(|c| c.borrow().clone())
    }
    #[cfg(not(test))]
    {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }
}

#[cfg(test)]
thread_local! {
    static TEST_CLIPBOARD: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Put `text` on the tests' clipboard.
#[cfg(test)]
pub(crate) fn set_test_clipboard(text: &str) {
    TEST_CLIPBOARD.with(|c| *c.borrow_mut() = Some(text.to_owned()));
}

fn open_url(url: &str) {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(cmd).arg(url).spawn();
}

pub fn reveal(path: &Path) {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(cmd);
    if cfg!(target_os = "macos") {
        command.arg("-R");
    }
    let _ = command.arg(path).spawn();
}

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

/// What a question does about the window it's for.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Focus,
    Notify,
    Nothing,
}

/// Bring the window forward only if the app has been in front, last frame
/// and this one: never take focus from another app.
fn how_to_ask(was_active: bool, active_now: bool, in_front: bool) -> Ask {
    match (was_active && active_now, in_front) {
        (false, _) => Ask::Notify,
        (true, false) => Ask::Focus,
        (true, true) => Ask::Nothing,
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

impl AckyDevelop {
    /// One frame of the whole app. Separate from `eframe::App::ui` so tests
    /// can drive it with a plain `egui::Context`.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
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
    fn window_frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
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
                // Background tabs keep reading their output.
                let shown = ws.layout.bottom == Some(BottomTool::Terminal);
                ws.terminal
                    .pump(&ctx, shown, self.settings.terminal.notifications);
                ws.watch_for_delve(&ctx, &self.settings);
                ws.sync_bookmarks();
                let mcp = crate::panels::status_bar::mcp_item(&self.mcp);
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
    fn app_frame(&mut self, ctx: &egui::Context) {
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

/// The event a text command stands for (None: nothing to paste).
fn text_event(cmd: Cmd) -> Option<egui::Event> {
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
fn shortcuts(ctx: &egui::Context, state: &commands::State) -> Vec<Cmd> {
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

/// "No Makefile — create one?" Some(true) for Create, Some(false) for
/// Cancel (or Escape), None while it waits.
fn ask_create_makefile(ctx: &egui::Context, project: &str) -> Option<bool> {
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

/// Every side panel (Project, Commit, Structure, Bookmarks) has the editor's
/// background, so switching tools never changes the pane's colour.
fn side_panel_frame(_tool: SideTool) -> egui::Frame {
    theme::content()
}

/// What Settings › Plugins shows of a project window (#12): its plugins,
/// whether you've approved them, and what `$FILE` and the others hold.
fn project_plugins(
    ws: &Workspace,
    settings: &Settings,
) -> crate::panels::plugin_settings::ProjectPlugins {
    let doc = ws.editor.last_file_doc();
    crate::panels::plugin_settings::ProjectPlugins {
        name: ws.project.name.clone(),
        plugins: ws.plugins.project.clone(),
        approved: ws.plugins_approved(settings),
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
fn breadcrumbs_bar(ui: &mut Ui, ws: &mut Workspace) {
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

fn show_workspace(
    ui: &mut Ui,
    ws: &mut Workspace,
    settings: &Settings,
    mcp: crate::panels::status_bar::Item,
    actions: &mut Vec<Action>,
) {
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
            actions.extend(title_bar::show_workspace(
                ui,
                &ws.project,
                &ws.editor,
                branch.as_deref(),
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
            if let Some(action) = ws.git.busy() {
                tasks.push(format!("{}…", action.label()));
            }
            if let Some(name) = ws.plugins.running() {
                tasks.push(format!("Running {name}…"));
            }
            if ws.gopls.as_ref().is_some_and(|g| g.status() == Ok(false)) {
                tasks.push("Starting gopls…".to_owned());
            }
            let branch = ws.git.branch().filter(|_| ws.git.is_repo() == Some(true));
            let mut items = status_bar::items(&ws.editor, settings, branch.as_deref(), &tasks);
            items.insert(0, status_bar::index_item(&ws.index));
            items.insert(1, mcp);
            if let Some(title) = ws.editor.docs.iter().find_map(editor::Doc::ai_running) {
                items.push(status_bar::ai_item(&title));
            }
            if ws.bookmarks.index.ready {
                items.extend(status_bar::marker_items(ws.bookmarks.index.counts()));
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
                None | Some((status_bar::Click::Index, _)) => {}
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
                        Some(CommitAction::Continue) => {
                            ws.git.run(crate::git::Action::Continue);
                        }
                        Some(CommitAction::Abort) => {
                            ws.git.run(crate::git::Action::Abort);
                        }
                        Some(CommitAction::Update) => {
                            actions.push(Action::Command(Cmd::UpdateProject))
                        }
                        Some(CommitAction::Push) => actions.push(Action::Command(Cmd::Push)),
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
                        &ws.file_tree,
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

#[path = "app_window.rs"]
mod app_window;
pub use app_window::{WindowState, builder as window_builder};

#[path = "bottom.rs"]
mod bottom;
pub use bottom::Floating;
use bottom::Outcome;

#[path = "plugin_host.rs"]
mod plugin_host;
pub use plugin_host::PluginRow;
use plugin_host::PluginState;

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

/// Give a routed MCP call to its window. One that has closed since the call
/// was routed is answered so, not dropped: a dropped call reads to the
/// client as the server being turned off (#33).
fn hand_over<'a>(
    windows: impl IntoIterator<Item = &'a mut WindowState>,
    id: egui::ViewportId,
    call: crate::mcp::server::Call,
) {
    match windows.into_iter().find(|w| w.viewport == id) {
        Some(win) => win.mcp.take(call),
        None => crate::mcp::host::answer(&call, Err("The project was closed".into())),
    }
}
