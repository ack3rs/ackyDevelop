//! The command registry (#8): every command once, with its title, menu,
//! shortcut and when it is available. The native menu bar (`menu.rs`) is
//! built from it; the command palette (#9), later shortcuts and the MCP
//! server (#34) use the same list, so a command has one name and one
//! shortcut everywhere.

/// A command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmd {
    // App
    Settings,
    Quit,
    // File
    NewWindow,
    NewFile,
    NewTerminal,
    Open,
    ClearRecent,
    CloseTab,
    CloseWindow,
    CloseProject,
    Save,
    SaveAs,
    SaveAll,
    RevealInFinder,
    ToggleReadOnly,
    // Edit
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    FindNext,
    FindPrevious,
    Replace,
    FindInFiles,
    CommentLine,
    Indent,
    Outdent,
    DuplicateLine,
    FixProblem,
    // View
    ToggleProject,
    ToggleBookmarks,
    ToggleTerminal,
    ToggleProblems,
    ToggleDebug,
    ToggleGit,
    WrapLines,
    Breadcrumbs,
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
    ZoomIn,
    ZoomOut,
    ActualSize,
    // Go
    Back,
    Forward,
    CommandPalette,
    SearchEverywhere,
    GoToFile,
    RecentFiles,
    GoToLine,
    GoToDefinition,
    NextTab,
    PreviousTab,
    // Run
    PluginEditor,
    Run,
    Debug,
    Build,
    Stop,
    OpenMakefile,
    UpdateModule,
    UpdateAllModules,
    CheckModuleUpdates,
    // Git
    ToggleCommit,
    ToggleStructure,
    TogglePullRequests,
    Commit,
    Push,
    UpdateProject,
    Sync,
    ShowDiff,
    Annotate,
    NewWorktree,
    Branches,
    NewBranch,
    CheckoutRevision,
    Fetch,
    // Help
    Help,
    ReportIssue,
}

pub struct Command {
    pub cmd: Cmd,
    /// Stable id (menu item ids, palette history, MCP).
    pub id: &'static str,
    pub title: &'static str,
    /// Shortcut in accelerator form ("Cmd+Shift+S"), if any.
    pub shortcut: Option<&'static str>,
}

const fn c(
    cmd: Cmd,
    id: &'static str,
    title: &'static str,
    shortcut: Option<&'static str>,
) -> Command {
    Command {
        cmd,
        id,
        title,
        shortcut,
    }
}

use Cmd as C;

/// Every command. Where each sits in the menu bar is `menu::LAYOUT`.
pub const COMMANDS: &[Command] = &[
    c(C::Settings, "app.settings", "Settings…", Some("Cmd+,")),
    c(C::Quit, "app.quit", "Quit ackyDevelop", Some("Cmd+Q")),
    c(
        C::NewWindow,
        "file.new_window",
        "New Window",
        Some("Cmd+Shift+N"),
    ),
    c(C::NewFile, "file.new", "New File", Some("Cmd+N")),
    c(
        C::NewTerminal,
        "file.new_terminal",
        "New Terminal",
        Some("Cmd+T"),
    ),
    c(C::Open, "file.open", "Open…", Some("Cmd+O")),
    c(C::ClearRecent, "file.recent.clear", "Clear Menu", None),
    c(C::CloseTab, "file.close_tab", "Close Tab", Some("Cmd+W")),
    c(
        C::CloseWindow,
        "file.close_window",
        "Close Window",
        Some("Cmd+Shift+W"),
    ),
    c(C::CloseProject, "file.close_project", "Close Project", None),
    c(C::Save, "file.save", "Save", Some("Cmd+S")),
    c(C::SaveAs, "file.save_as", "Save As…", Some("Cmd+Shift+S")),
    c(C::SaveAll, "file.save_all", "Save All", Some("Cmd+Alt+S")),
    c(C::RevealInFinder, "file.reveal", "Reveal in Finder", None),
    c(
        C::ToggleReadOnly,
        "file.read_only",
        "Toggle Read-Only",
        None,
    ),
    c(C::Undo, "edit.undo", "Undo", Some("Cmd+Z")),
    c(C::Redo, "edit.redo", "Redo", Some("Cmd+Shift+Z")),
    c(C::Cut, "edit.cut", "Cut", Some("Cmd+X")),
    c(C::Copy, "edit.copy", "Copy", Some("Cmd+C")),
    c(C::Paste, "edit.paste", "Paste", Some("Cmd+V")),
    c(C::SelectAll, "edit.select_all", "Select All", Some("Cmd+A")),
    c(C::Find, "edit.find", "Find…", Some("Cmd+F")),
    c(C::FindNext, "edit.find_next", "Find Next", Some("Cmd+G")),
    c(
        C::FindPrevious,
        "edit.find_previous",
        "Find Previous",
        Some("Cmd+Shift+G"),
    ),
    c(C::Replace, "edit.replace", "Replace…", Some("Cmd+Alt+F")),
    c(
        C::FindInFiles,
        "edit.find_in_files",
        "Find in Files…",
        Some("Cmd+Shift+F"),
    ),
    c(
        C::CommentLine,
        "edit.comment",
        "Comment Line",
        Some("Cmd+/"),
    ),
    c(C::Indent, "edit.indent", "Indent", Some("Cmd+]")),
    c(C::Outdent, "edit.outdent", "Outdent", Some("Cmd+[")),
    c(
        C::DuplicateLine,
        "edit.duplicate",
        "Duplicate Line",
        Some("Cmd+D"),
    ),
    c(
        C::FixProblem,
        "edit.fix_problem",
        "Fix Problem…",
        Some("Alt+Enter"),
    ),
    c(C::ToggleProject, "view.project", "Project", Some("Cmd+1")),
    c(
        C::ToggleBookmarks,
        "view.bookmarks",
        "Bookmarks",
        Some("Cmd+2"),
    ),
    c(
        C::ToggleTerminal,
        "view.terminal",
        "Terminal",
        Some("Ctrl+`"),
    ),
    c(C::ToggleProblems, "view.problems", "Errors", Some("Cmd+6")),
    c(C::ToggleDebug, "view.debug", "Debug", Some("Cmd+5")),
    c(C::ToggleGit, "view.git", "Git", Some("Cmd+9")),
    c(C::WrapLines, "view.wrap", "Wrap Lines", None),
    c(C::Breadcrumbs, "view.breadcrumbs", "Breadcrumbs", None),
    c(C::Fold, "view.fold", "Fold", Some("Cmd+Alt+[")),
    c(C::Unfold, "view.unfold", "Unfold", Some("Cmd+Alt+]")),
    c(
        C::FoldAll,
        "view.fold_all",
        "Fold All",
        Some("Cmd+Alt+Shift+["),
    ),
    c(
        C::UnfoldAll,
        "view.unfold_all",
        "Unfold All",
        Some("Cmd+Alt+Shift+]"),
    ),
    c(C::ZoomIn, "view.zoom_in", "Zoom In", Some("Cmd+=")),
    c(C::ZoomOut, "view.zoom_out", "Zoom Out", Some("Cmd+-")),
    c(C::ActualSize, "view.actual_size", "Actual Size", None),
    c(
        C::CommandPalette,
        "go.command_palette",
        "Command Palette…",
        Some("Cmd+Shift+P"),
    ),
    c(
        C::SearchEverywhere,
        "go.search_everywhere",
        "Search Everywhere…",
        None,
    ),
    c(C::Back, "go.back", "Back", Some("Cmd+Alt+Left")),
    c(C::Forward, "go.forward", "Forward", Some("Cmd+Alt+Right")),
    c(C::GoToFile, "go.file", "Go to File…", Some("Cmd+Shift+O")),
    c(C::RecentFiles, "go.recent", "Recent Files", Some("Cmd+E")),
    c(C::GoToLine, "go.line", "Go to Line…", Some("Cmd+L")),
    c(
        C::GoToDefinition,
        "go.definition",
        "Go to Definition",
        Some("Cmd+I"),
    ),
    c(C::NextTab, "go.next_tab", "Next Tab", Some("Cmd+Shift+]")),
    c(
        C::PreviousTab,
        "go.previous_tab",
        "Previous Tab",
        Some("Cmd+Shift+["),
    ),
    c(C::Run, "run.run", "Run", None),
    c(C::Debug, "run.debug", "Debug", None),
    c(C::Build, "run.build", "Build", Some("Cmd+B")),
    c(C::Stop, "run.stop", "Stop", Some("Cmd+.")),
    c(C::OpenMakefile, "run.makefile", "Open Makefile", None),
    c(C::UpdateModule, "run.update_module", "Update Module", None),
    c(
        C::UpdateAllModules,
        "run.update_all_modules",
        "Update All Modules",
        None,
    ),
    c(
        C::CheckModuleUpdates,
        "run.check_modules",
        "Check for Newer Module Versions",
        None,
    ),
    c(C::PluginEditor, "plugins.editor", "Plugin Editor…", None),
    c(
        C::Branches,
        "git.branches",
        "Branches…",
        Some("Ctrl+Shift+`"),
    ),
    c(
        C::NewBranch,
        "git.new_branch",
        "New Branch…",
        Some("Cmd+Alt+N"),
    ),
    c(
        C::CheckoutRevision,
        "git.checkout_revision",
        "Checkout Tag or Revision…",
        None,
    ),
    c(C::ToggleCommit, "view.commit", "Commit", Some("Cmd+0")),
    c(
        C::ToggleStructure,
        "view.structure",
        "Structure",
        Some("Cmd+7"),
    ),
    c(
        C::TogglePullRequests,
        "view.pull_requests",
        "Pull Requests",
        None,
    ),
    c(C::Commit, "git.commit", "Commit…", Some("Cmd+K")),
    c(C::Push, "git.push", "Push…", Some("Cmd+Shift+K")),
    c(C::UpdateProject, "git.update", "Update Project…", None),
    c(
        C::Sync,
        "git.sync",
        "Sync (Commit, Update and Push)",
        Some("Cmd+Alt+K"),
    ),
    c(C::ShowDiff, "git.diff", "Show Git Diff…", None),
    c(C::NewWorktree, "git.new_worktree", "New Worktree…", None),
    c(C::Annotate, "git.annotate", "Toggle Git Blame", None),
    c(C::Fetch, "git.fetch", "Fetch", None),
    c(C::Help, "help.help", "ackyDevelop Help", None),
    c(
        C::ReportIssue,
        "help.report_issue",
        "Report an Issue…",
        None,
    ),
];

/// Second shortcuts, handled by the app (the menu shows only the first):
/// ⇧⌘A is JetBrains' "Find Action". ⇧⇧ for Search Everywhere is a double
/// tap, detected in `panels::palette`.
pub const EXTRA_SHORTCUTS: &[(Cmd, &str)] = &[
    (C::CommandPalette, "Cmd+Shift+A"),
    // On layouts that report a separate plus key, Cmd+= never reaches us.
    (C::ZoomIn, "Cmd++"),
];

/// The menu a command lives in, shown beside it in the palette.
pub fn category(cmd: Cmd) -> &'static str {
    match cmd {
        C::Settings | C::Quit => "ackyDevelop",
        C::Help | C::ReportIssue => "Help",
        C::ClearRecent => "File",
        _ => crate::menu::LAYOUT
            .iter()
            .find(|(_, cmds)| cmds.contains(&Some(cmd)))
            .map_or("", |(menu, _)| menu),
    }
}

/// A command's name in the palette, where it has no menu around it:
/// "Terminal" in the View menu is "Toggle Terminal" here.
pub fn palette_title(cmd: Cmd) -> std::borrow::Cow<'static, str> {
    match cmd {
        C::ToggleProject
        | C::ToggleBookmarks
        | C::ToggleTerminal
        | C::ToggleProblems
        | C::ToggleDebug
        | C::ToggleCommit
        | C::ToggleStructure
        | C::TogglePullRequests
        | C::ToggleGit => format!("Toggle {}", get(cmd).title).into(),
        C::ClearRecent => "Clear Recent Projects".into(),
        _ => get(cmd).title.trim_end_matches('…').to_owned().into(),
    }
}

pub fn get(cmd: Cmd) -> &'static Command {
    COMMANDS
        .iter()
        .find(|c| c.cmd == cmd)
        .expect("every Cmd is in COMMANDS")
}

pub fn by_id(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// macOS-style label for a shortcut: "Cmd+Shift+S" → "⇧⌘S".
pub fn shortcut_label(shortcut: &str) -> String {
    let mut mods = String::new();
    let mut key = String::new();
    for part in shortcut.split('+').filter(|p| !p.is_empty()) {
        match part {
            "Ctrl" => mods.push('⌃'),
            "Alt" => mods.push('⌥'),
            "Shift" => mods.push('⇧'),
            "Cmd" => mods.push('⌘'),
            "Left" => key = "←".to_owned(),
            "Right" => key = "→".to_owned(),
            k => key = k.to_owned(),
        }
    }
    // Apple's order: ⌃ ⌥ ⇧ ⌘.
    let order = |c: &char| "⌃⌥⇧⌘".find(*c).unwrap_or(9);
    let mut mods: Vec<char> = mods.chars().collect();
    mods.sort_by_key(order);
    if shortcut.ends_with("++") {
        key = "+".to_owned();
    }
    mods.into_iter().collect::<String>() + &key
}

/// A pressed shortcut as settings text ("Cmd+Shift+/"), which
/// [`egui_shortcut`] reads back.
pub fn shortcut_text(modifiers: egui::Modifiers, key: egui::Key) -> String {
    let mut parts = Vec::new();
    if cfg!(target_os = "macos") {
        if modifiers.mac_cmd || modifiers.command {
            parts.push("Cmd");
        }
        if modifiers.ctrl {
            parts.push("Ctrl");
        }
    } else if modifiers.ctrl || modifiers.command {
        parts.push("Ctrl");
    }
    if modifiers.alt {
        parts.push("Alt");
    }
    if modifiers.shift {
        parts.push("Shift");
    }
    parts.push(key.name());
    parts.join("+")
}

/// Commands egui already turns into text events (Event::Copy, ⌘Z, ⌘A…).
/// From the menu they are forwarded to whatever has focus; their keys are
/// never consumed as app shortcuts.
pub fn is_text_command(cmd: Cmd) -> bool {
    matches!(
        cmd,
        Cmd::Undo | Cmd::Redo | Cmd::Cut | Cmd::Copy | Cmd::Paste | Cmd::SelectAll
    )
}

/// The shortcut as an egui shortcut, for when no native menu takes the
/// key first (tests, other platforms, disabled menu items).
pub fn egui_shortcut(shortcut: &str) -> Option<egui::KeyboardShortcut> {
    let mut mods = egui::Modifiers::NONE;
    let mut key = None;
    // "Cmd++" is Cmd and the + key; a trailing "+" is the key.
    let mut parts: Vec<&str> = shortcut
        .trim()
        .split('+')
        .filter(|p| !p.is_empty())
        .collect();
    if shortcut.trim().ends_with("++") || shortcut.trim() == "+" {
        parts.push("+");
    }
    for part in parts {
        let part = part.trim();
        // Typed by hand in Settings: any case, and the Mac symbols.
        match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "⌘" => mods |= egui::Modifiers::COMMAND,
            // Off the Mac, Ctrl is egui's command key: pressing it sets both.
            "ctrl" | "control" | "⌃" if !cfg!(target_os = "macos") => {
                mods |= egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
            }
            "ctrl" | "control" | "⌃" => mods |= egui::Modifiers::CTRL,
            "alt" | "option" | "opt" | "⌥" => mods |= egui::Modifiers::ALT,
            "shift" | "⇧" => mods |= egui::Modifiers::SHIFT,
            _ => {
                let k = part;
                let upper = k.to_ascii_uppercase();
                // "space" → "Space", "pageup" stays unknown (PageUp).
                let title: String = k
                    .chars()
                    .take(1)
                    .flat_map(char::to_uppercase)
                    .chain(k.chars().skip(1).flat_map(char::to_lowercase))
                    .collect();
                key = egui::Key::from_name(k)
                    .or_else(|| egui::Key::from_name(&upper))
                    .or_else(|| egui::Key::from_name(&title))
                    .or(match k {
                        "`" => Some(egui::Key::Backtick),
                        "=" => Some(egui::Key::Equals),
                        "-" => Some(egui::Key::Minus),
                        "," => Some(egui::Key::Comma),
                        "." => Some(egui::Key::Period),
                        "/" => Some(egui::Key::Slash),
                        "[" => Some(egui::Key::OpenBracket),
                        "]" => Some(egui::Key::CloseBracket),
                        _ => None,
                    })
            }
        }
    }
    Some(egui::KeyboardShortcut::new(mods, key?))
}

/// "Terminal (⌃`)": a command's title with its shortcut, for tooltips.
pub fn tooltip(cmd: Cmd) -> String {
    let c = get(cmd);
    match c.shortcut {
        Some(k) => format!("{} ({})", c.title, shortcut_label(k)),
        None => c.title.to_owned(),
    }
}

/// What the app looks like right now, for availability checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// A window is open (#28): with none, there's nothing to close.
    pub window: bool,
    pub workspace: bool,
    pub has_doc: bool,
    /// Something is showing in the editor area: a file, or a Git diff
    /// tab (#45), which has no text for the file commands.
    pub has_tab: bool,
    pub doc_has_path: bool,
    pub any_dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The file can't be written.
    pub read_only: bool,
    /// The file's language has comments.
    pub can_comment: bool,
    /// A problem in this tab has a fix to suggest (#52).
    pub can_fix: bool,
    pub several_tabs: bool,
    /// Back and Forward have a file to go to (#75).
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// The project is in a Git repository.
    pub git: bool,
    /// What ▶ started is running, or a debug session is on.
    pub running: bool,
    /// A terminal (or its find bar) has keyboard focus: ⌘W closes its
    /// tab, ⌘F searches its scrollback.
    pub terminal_focused: bool,
    pub recent_projects: bool,
    /// The tab is a go.mod or go.work (#94).
    pub module_file: bool,
}

/// Whether `cmd` can run now; `Err` explains why not (for the palette).
pub fn available(cmd: Cmd, s: &State) -> Result<(), &'static str> {
    const NO_PROJECT: &str = "Open a project first";
    const NO_FILE: &str = "No file open";
    let need = |ok: bool, why: &'static str| if ok { Ok(()) } else { Err(why) };
    match cmd {
        C::Settings | C::Quit | C::Open | C::NewWindow | C::Help | C::ReportIssue => Ok(()),
        C::CloseWindow => need(s.window, "No window open"),
        // Text commands go to whatever has focus (editor, terminal, fields).
        C::Cut | C::Copy | C::Paste | C::SelectAll => Ok(()),
        C::ClearRecent => need(s.recent_projects, "No recent projects"),
        C::UpdateModule | C::UpdateAllModules => need(s.module_file, "Open a go.mod or go.work"),
        C::CheckModuleUpdates => need(s.workspace, NO_PROJECT),
        C::NewFile | C::NewTerminal | C::OpenMakefile | C::PluginEditor => {
            need(s.workspace, NO_PROJECT)
        }
        C::CloseProject => need(s.workspace, NO_PROJECT),
        C::CloseTab => need(s.has_doc || s.has_tab || s.terminal_focused, NO_FILE),
        C::SaveAs => need(s.has_doc, NO_FILE),
        C::Save => need(s.has_doc, NO_FILE),
        C::SaveAll => need(s.any_dirty, "Nothing to save"),
        C::RevealInFinder | C::ToggleReadOnly => need(s.doc_has_path, NO_FILE),
        C::Undo => need(s.can_undo, "Nothing to undo"),
        C::Redo => need(s.can_redo, "Nothing to redo"),
        C::FixProblem => need(s.can_fix, "No problem here has a fix to suggest"),
        C::ToggleProject
        | C::ToggleBookmarks
        | C::ToggleTerminal
        | C::ToggleProblems
        | C::ToggleDebug
        | C::ToggleStructure
        | C::TogglePullRequests
        | C::ToggleGit => need(s.workspace, NO_PROJECT),
        C::WrapLines | C::Breadcrumbs | C::ZoomIn | C::ZoomOut | C::ActualSize => Ok(()),
        C::Fold | C::Unfold | C::FoldAll | C::UnfoldAll => need(s.has_doc, NO_FILE),
        C::NextTab | C::PreviousTab => need(s.several_tabs, "Only one tab open"),
        // A focused terminal searches its scrollback (#37).
        C::Find | C::FindNext | C::FindPrevious => need(s.has_doc || s.terminal_focused, NO_FILE),
        C::Replace | C::GoToLine | C::GoToDefinition => need(s.has_doc, NO_FILE),
        C::FindInFiles => need(s.workspace, NO_PROJECT),
        C::CommandPalette | C::SearchEverywhere => Ok(()),
        C::GoToFile | C::RecentFiles => need(s.workspace, NO_PROJECT),
        C::Back => need(s.can_go_back, "No file to go back to"),
        C::Forward => need(s.can_go_forward, "No file to go forward to"),
        C::CommentLine | C::DuplicateLine | C::Indent | C::Outdent => {
            need(s.has_doc, NO_FILE)?;
            // ⌘D and the like aren't for a file behind the terminal.
            need(!s.terminal_focused, "The terminal has the keyboard")?;
            need(!s.read_only, "This file is read-only")?;
            need(
                cmd != C::CommentLine || s.can_comment,
                "This kind of file has no comments",
            )
        }
        C::Run | C::Debug | C::Build => need(s.workspace, NO_PROJECT),
        C::Stop => need(s.running, "Nothing is running"),
        C::Annotate => need(s.git && s.doc_has_path, "Open a file in a Git repository"),
        C::ToggleCommit | C::Commit | C::Push | C::UpdateProject | C::Sync => {
            need(s.git, "Not a Git repository")
        }
        C::NewWorktree
        | C::ShowDiff
        | C::Branches
        | C::NewBranch
        | C::CheckoutRevision
        | C::Fetch => need(s.git, "Not a Git repository"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_and_shortcuts_are_unique() {
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        for c in COMMANDS {
            assert!(ids.insert(c.id), "duplicate id {}", c.id);
            if let Some(k) = c.shortcut {
                assert!(keys.insert(k), "duplicate shortcut {k}");
            }
        }
        for (_, k) in EXTRA_SHORTCUTS {
            assert!(keys.insert(k), "duplicate shortcut {k}");
            assert!(egui_shortcut(k).is_some());
        }
    }

    #[test]
    fn palette_names_and_categories() {
        assert_eq!(palette_title(Cmd::ToggleTerminal), "Toggle Terminal");
        assert_eq!(palette_title(Cmd::SaveAs), "Save As");
        assert_eq!(category(Cmd::SaveAll), "File");
        assert_eq!(category(Cmd::GoToLine), "Go");
        assert_eq!(category(Cmd::Settings), "ackyDevelop");
        for c in COMMANDS {
            assert!(!category(c.cmd).is_empty(), "{:?} has no category", c.cmd);
        }
    }

    #[test]
    fn every_shortcut_parses_as_a_menu_accelerator() {
        #[cfg(target_os = "macos")]
        for c in COMMANDS {
            if let Some(k) = c.shortcut {
                assert!(k.parse::<muda::accelerator::Accelerator>().is_ok(), "{k}");
            }
        }
    }

    #[test]
    fn recorded_shortcuts_read_back() {
        use egui::{Key, Modifiers};
        for (mods, key) in [
            (Modifiers::COMMAND | Modifiers::SHIFT, Key::Slash),
            (Modifiers::COMMAND, Key::Questionmark),
            (Modifiers::COMMAND | Modifiers::ALT, Key::Space),
            (Modifiers::COMMAND, Key::Plus),
        ] {
            let text = shortcut_text(mods, key);
            let s = egui_shortcut(&text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(s.logical_key, key, "{text}");
            assert!(s.modifiers.command, "{text}");
        }
    }

    #[test]
    fn hand_typed_shortcuts_parse_in_any_case() {
        let s = egui_shortcut("cmd+?").unwrap();
        assert_eq!(s.logical_key, egui::Key::Questionmark);
        assert!(s.modifiers.command);
        let s = egui_shortcut("Option+Command+space").unwrap();
        assert_eq!(s.logical_key, egui::Key::Space);
        assert!(s.modifiers.alt && s.modifiers.command);
        assert_eq!(egui_shortcut("ctrl+k").unwrap().logical_key, egui::Key::K);
        assert_eq!(egui_shortcut("⌘+⇧+P").unwrap().logical_key, egui::Key::P);
        assert!(egui_shortcut("cmd+").is_none());
    }

    #[test]
    fn every_shortcut_converts_to_an_egui_shortcut() {
        for c in COMMANDS {
            if let Some(k) = c.shortcut {
                assert!(egui_shortcut(k).is_some(), "{k}");
            }
        }
        let s = egui_shortcut("Cmd+Shift+S").unwrap();
        assert_eq!(s.logical_key, egui::Key::S);
        assert_eq!(
            s.modifiers,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
        );
        assert_eq!(
            egui_shortcut("Ctrl+`").unwrap().logical_key,
            egui::Key::Backtick
        );
    }

    #[test]
    fn labels_use_apple_symbols_in_apple_order() {
        assert_eq!(shortcut_label("Cmd+Shift+S"), "⇧⌘S");
        assert_eq!(shortcut_label("Cmd+Alt+S"), "⌥⌘S");
        assert_eq!(shortcut_label("Ctrl+`"), "⌃`");
        assert_eq!(get(Cmd::Save).title, "Save");
        assert_eq!(tooltip(Cmd::ToggleTerminal), "Terminal (⌃`)");
        assert_eq!(tooltip(Cmd::ToggleProject), "Project (⌘1)");
        assert_eq!(by_id("file.save").map(|c| c.cmd), Some(Cmd::Save));
    }

    #[test]
    fn module_commands_need_a_go_mod_or_go_work() {
        let editing = State {
            workspace: true,
            has_doc: true,
            ..Default::default()
        };
        let why = Err("Open a go.mod or go.work");
        assert_eq!(available(Cmd::UpdateModule, &editing), why);
        assert_eq!(available(Cmd::UpdateAllModules, &editing), why);
        assert!(available(Cmd::CheckModuleUpdates, &editing).is_ok());
        let module = State {
            module_file: true,
            ..editing
        };
        assert!(available(Cmd::UpdateModule, &module).is_ok());
        assert!(available(Cmd::UpdateAllModules, &module).is_ok());
        assert_eq!(get(Cmd::UpdateAllModules).title, "Update All Modules");
        assert_eq!(category(Cmd::CheckModuleUpdates), "Run");
    }

    #[test]
    fn availability_follows_state_and_explains_why() {
        let welcome = State::default();
        assert!(available(Cmd::Open, &welcome).is_ok());
        assert_eq!(available(Cmd::Save, &welcome), Err("No file open"));
        assert_eq!(
            available(Cmd::CloseProject, &welcome),
            Err("Open a project first")
        );
        let editing = State {
            workspace: true,
            has_doc: true,
            doc_has_path: true,
            any_dirty: true,
            can_undo: true,
            ..Default::default()
        };
        assert!(available(Cmd::Save, &editing).is_ok());
        assert_eq!(available(Cmd::Redo, &editing), Err("Nothing to redo"));
        let line = [
            Cmd::CommentLine,
            Cmd::DuplicateLine,
            Cmd::Indent,
            Cmd::Outdent,
        ];
        for cmd in line {
            let with = |f: fn(&mut State)| {
                let mut s = State {
                    can_comment: true,
                    has_doc: true,
                    ..Default::default()
                };
                f(&mut s);
                available(cmd, &s)
            };
            assert_eq!(with(|_| {}), Ok(()));
            assert_eq!(with(|s| s.has_doc = false), Err("No file open"));
            assert_eq!(with(|s| s.read_only = true), Err("This file is read-only"));
            assert!(with(|s| s.terminal_focused = true).is_err());
            let plain = with(|s| s.can_comment = false);
            assert_eq!(plain.is_err(), cmd == Cmd::CommentLine);
        }
    }
}
