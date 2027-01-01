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
    /// Open a file macOS handed over (#152), in the project that holds it.
    OpenFile(PathBuf),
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
    /// Open pull requests and issues for the status bar (#92).
    pub github_counts: crate::github::counts::Counts,
    /// Newer module versions in the project's go.mod files (#94).
    pub modules: crate::gomod::Modules,
    /// The project's go.mod files are being watched.
    pub modules_watched: bool,
    /// go.mod and go.work tabs with unsaved edits, to notice a save.
    modules_dirty: std::collections::HashSet<u64>,
    /// The status bar's module menu: open, and where the item is.
    pub modules_menu: (bool, egui::Rect),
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
    /// Back and Forward through the files shown (#75).
    history: crate::history::History,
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

mod actions;
mod draw;
mod frame;
mod git_ops;
mod modules;
mod targets;
mod windows;
mod workspace;
use actions::*;
use draw::*;
use windows::*;
pub use workspace::makefile_text;

mod app_window;
pub use app_window::{WindowState, builder as window_builder};

mod bottom;
pub use bottom::Floating;
use bottom::Outcome;

mod plugin_host;
pub use plugin_host::PluginRow;
use plugin_host::PluginState;

#[cfg(test)]
mod tests;
