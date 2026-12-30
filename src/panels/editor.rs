//! Central editor island: open files as tabs, each shown in the custom
//! editor (`crate::editor`). With nothing open it shows the shortcut hints.
//!
//! `Doc.text` mirrors the editor's text and is what saving and the
//! changed-on-disk checks use; it is refreshed after every edit.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Align, CornerRadius, Layout, RichText, Sense, TextStyle, Ui, vec2};
use egui_phosphor::regular as icon;

use crate::editor::view::{self, ViewState};
use crate::editor::{Config, EditorCore};
use crate::highlight::Lang;
use crate::settings::Settings;
use crate::theme;

/// Refuse to open files larger than this.
pub(crate) const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// What a file looked like on disk when we last loaded or saved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiskStamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl DiskStamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        Some(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

/// How a file on disk compares with what the editor last saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    Same,
    Changed,
    Missing,
}

/// A change made outside the editor to a tab with unsaved edits, waiting on
/// the user (shown as a bar above the text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum External {
    Changed,
    Deleted,
}

#[derive(Debug, PartialEq)]
pub enum SaveError {
    NoPath,
    /// The file changed on disk since it was loaded or saved; writing would
    /// throw that change away. The caller must ask the user.
    ChangedOnDisk,
    Io(String),
}

pub struct Doc {
    /// Stable id; tab positions change as tabs close.
    pub id: u64,
    pub path: Option<PathBuf>,
    pub text: String,
    /// Text as last loaded or saved, to tell whether there are changes.
    saved: String,
    /// The file on disk as of the last load or save.
    stamp: Option<DiskStamp>,
    /// An outside change still waiting on the user.
    pub external: Option<External>,
    pub lang: Lang,
    /// The editor: text, cursors, undo, layout and syntax.
    core: EditorCore,
    /// Per-tab drawing state (scroll caches, popup, IME composition).
    view: ViewState,
    /// 1-based line and column of the cursor.
    pub cursor: (usize, usize),
    /// Bumped whenever `text` changes (edits, reloads), so others (the
    /// bookmarks index) can tell when to re-read it.
    pub revision: u64,
    /// (gopls diagnostics version, text version) the view's diagnostics
    /// were converted for.
    diagnostics_key: Option<(u64, u64)>,
    /// YAML checking for this tab (#48).
    yaml: YamlCheck,
    /// This tab is a Git diff, not a text file (#45).
    diff: Option<Box<super::diff::Viewer>>,
    /// Saved since the app last asked (for plugins that run on save, #40).
    just_saved: bool,
    /// (repository version, text version) the change markers are for.
    changes_key: Option<(u64, u64)>,
    blame: Option<(PathBuf, Option<String>, super::diff::Load<Vec<String>>)>,
    /// Indent for this file, from the status bar (spaces, width); None
    /// follows Settings.
    pub indent: Option<(bool, usize)>,
    /// The file can't be written (checked with the disk).
    pub read_only: bool,
}

/// Checking a YAML tab in the background (#48).
#[derive(Default)]
struct YamlCheck {
    /// The text version last seen.
    version: Option<u64>,
    /// Whether a check has run for this tab (the first is immediate;
    /// later ones wait for a pause in typing).
    ran: bool,
    /// When to start the check (egui time).
    due: Option<f64>,
    /// A check running: the version it's for, and its answer.
    pending: Option<(
        u64,
        std::sync::mpsc::Receiver<Vec<crate::yaml_check::Finding>>,
    )>,
    /// The problems found for the last answer, for the Errors list and
    /// the title bar's count.
    problems: Vec<crate::lsp::Diagnostic>,
    /// The findings themselves, with their fixes; empty while the text is
    /// newer than the last answer.
    findings: Vec<crate::yaml_check::Finding>,
    /// There has been an answer for this tab.
    answered: bool,
}

/// How long typing must pause before a YAML tab is checked again.
const YAML_CHECK_DELAY: f64 = 0.3;

impl Doc {
    /// The diff this tab shows, if it is one (tests).
    #[cfg(test)]
    pub fn diff(&self) -> Option<&super::diff::Viewer> {
        self.diff.as_deref()
    }

    /// The blame column's text, one entry per line (tests).
    #[cfg(test)]
    pub fn attribution(&self) -> &[String] {
        &self.view.attribution
    }

    /// A Git diff tab (#45): no text, nothing to save.
    pub fn is_diff(&self) -> bool {
        self.diff.is_some()
    }

    /// The problems the YAML checker found, for the Errors list (#48).
    pub fn yaml_problems(&self) -> &[crate::lsp::Diagnostic] {
        &self.yaml.problems
    }

    /// Whether this tab's YAML has been checked (before that, what's known
    /// about the file on disk stands).
    pub fn yaml_checked(&self) -> bool {
        self.yaml.answered
    }

    /// A YAML problem here has a fix to suggest (#52).
    pub fn can_fix(&self) -> bool {
        self.yaml.findings.iter().any(|f| f.fix.is_some())
    }

    /// The problem to fix from `line` (0-based): the one on it, or the next
    /// one after it, or the first.
    fn fixable_from(&self, line: usize) -> Option<&crate::yaml_check::Finding> {
        let fixable = || self.yaml.findings.iter().filter(|f| f.fix.is_some());
        fixable()
            .find(|f| self.core.buffer.line_of(f.start) >= line)
            .or_else(|| fixable().next())
    }

    /// Put the caret at the start of `line` (0-based, clamped), scroll it
    /// into view and focus the editor.
    pub fn go_to_line(&mut self, line: usize) {
        let buf = &self.core.buffer;
        let at = buf.line_start(line.min(buf.len_lines().saturating_sub(1)));
        self.core
            .set_cursor(crate::editor::selection::Selection::cursor(at), false);
        self.view.reveal();
    }

    fn preview(&self, f: &crate::yaml_check::Finding) -> super::yaml_fix::Preview {
        super::yaml_fix::Preview::new(self.id, self.version(), self.core.buffer.rope(), f)
    }

    pub fn toggle_blame(&mut self) {
        self.view.annotate = !self.view.annotate;
        self.blame = None;
        self.view.attribution.clear();
        self.view.blame_message = None;
    }

    fn refresh_blame(&mut self, git: Option<&crate::git::Repo>) {
        if !self.view.annotate {
            return;
        }
        let (Some(repo), Some(path)) = (git, &self.path) else {
            return;
        };
        let head = repo.head();
        if self
            .blame
            .as_ref()
            .is_none_or(|(p, h, _)| p != path || *h != head)
        {
            let p = path.clone();
            let h = head.clone();
            self.blame = Some((
                path.clone(),
                head,
                super::diff::Load::Waiting(
                    repo.read(move |top| crate::git::review::blame(top, &p, h.as_deref())),
                ),
            ));
            self.view.attribution.clear();
            self.view.blame_message = Some("Loading blame…".into());
        }
        let (_, _, state) = self.blame.as_mut().unwrap();
        state.poll();
        match state {
            super::diff::Load::Ready(lines) => {
                if self.view.blame_message.take().is_some() {
                    self.view.attribution = std::mem::take(lines);
                }
            }
            super::diff::Load::Error(e) => self.view.blame_message = Some(e.clone()),
            _ => {}
        }
    }

    /// The title of the AI prompt at work in this tab.
    pub fn ai_running(&self) -> Option<String> {
        self.view.ai_running().map(str::to_owned)
    }

    /// What this tab's preview is made from (see `ai_preview`).
    pub fn ai_preview_key(&self) -> crate::panels::settings_window::ai_prompts::PreviewKey {
        let s = self.core.selections.first();
        (
            self.id,
            self.revision,
            s.map_or(0, |s| s.anchor),
            s.map_or(0, |s| s.head),
        )
    }

    /// This tab for Settings › AI Prompts' "Sent for" line (#29).
    pub fn ai_preview(
        &mut self,
        root: &Path,
        stamp: u64,
    ) -> Option<crate::panels::settings_window::ai_prompts::Preview> {
        let path = self.path.as_ref()?;
        let path = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();
        let first = self.core.selections.first()?;
        let caret = first.head;
        let selection = Some(first.range()).filter(|r| !r.is_empty());
        let function = self.core.function_at(self.lang, caret);
        Some(crate::panels::settings_window::ai_prompts::Preview {
            path,
            text: self.text.clone(),
            lang: self.lang,
            selection,
            function,
            stamp,
        })
    }

    /// Put `text` on the lines after `original` (from the AI panel).
    pub fn insert_below(
        &mut self,
        original: &str,
        near: &std::ops::Range<usize>,
        version: u64,
        text: &str,
    ) -> bool {
        if !crate::editor::view::insert_below(&mut self.core, original, near, version, text) {
            return false;
        }
        self.text = self.core.text();
        self.revision += 1;
        self.view.scroll_to_cursor();
        true
    }

    /// What AI prompts did since last asked.
    pub fn take_ai_notes(&mut self) -> Vec<crate::editor::view::AiNote> {
        std::mem::take(&mut self.view.ai_notes)
    }

    pub fn take_suggestion_error(&mut self) -> Option<String> {
        self.view.inline.take_error()
    }

    /// Fold commands (#28).
    pub fn fold(&mut self, cmd: crate::commands::Cmd) {
        use crate::commands::Cmd;
        match cmd {
            Cmd::Fold => self.core.fold_at_caret(self.lang),
            Cmd::Unfold => self.core.unfold_at_caret(),
            Cmd::FoldAll => self.core.fold_all(self.lang),
            Cmd::UnfoldAll => self.core.unfold_all(),
            _ => {}
        }
        self.view.scroll_to_cursor();
    }

    /// Edit › Comment Line, Duplicate Line, Indent and Outdent (#67).
    pub fn edit_lines(&mut self, cmd: crate::commands::Cmd) {
        use crate::commands::Cmd;
        let version = self.core.buffer.version();
        match cmd {
            Cmd::CommentLine => self.core.toggle_comment(self.lang),
            Cmd::DuplicateLine => self.core.duplicate_lines(),
            Cmd::Indent => self.core.indent(),
            Cmd::Outdent => self.core.outdent(),
            _ => {}
        }
        if self.core.buffer.version() != version {
            self.text = self.core.text();
            self.revision += 1;
        }
        self.view.reveal();
    }

    /// Header lines of the folded regions.
    pub fn folded_lines(&self) -> Vec<usize> {
        self.core.folds.headers()
    }

    /// Fold every function's body, and nothing else.
    pub fn fold_functions(&mut self) {
        self.core.fold_functions(self.lang);
    }

    /// Unfold every function's body; other folds stay.
    pub fn unfold_functions(&mut self) {
        self.core.unfold_functions(self.lang);
    }

    /// Fold these regions again (restoring a saved state).
    pub fn restore_folds(&mut self, lines: &[usize]) {
        self.core.fold_lines(lines, self.lang);
    }

    /// The change markers, for tests: (kind, editor lines).
    #[cfg(test)]
    pub fn change_marks(&self) -> Vec<(crate::editor::changes::Kind, std::ops::Range<usize>)> {
        self.view
            .changes
            .iter()
            .map(|h| (h.kind(), h.new.clone()))
            .collect()
    }

    /// The completion list showing, for tests.
    #[cfg(test)]
    pub fn completion_items(&self) -> Vec<String> {
        self.view.completion_items()
    }

    /// The line the debugger is paused on, if it's in this file (#30).
    pub fn set_paused_line(&mut self, line: Option<usize>) {
        self.view.exec_line = line;
    }

    #[cfg(test)]
    pub fn paused_line(&self) -> Option<usize> {
        self.view.exec_line
    }

    #[cfg(test)]
    pub fn selections(&self) -> Vec<crate::editor::selection::Selection> {
        self.core.selections.clone()
    }

    /// Breakpoints to show in this file, and keep on their lines (#43).
    pub fn set_breakpoints(&mut self, lines: BTreeSet<usize>) {
        self.core.breakpoints.lines = lines;
    }

    /// This file's breakpoints, if its text moved them since the last call.
    fn take_moved_breakpoints(&mut self) -> Option<BTreeSet<usize>> {
        self.core
            .breakpoints
            .take_moved()
            .then(|| self.core.breakpoints.lines.clone())
    }

    /// Breakpoints as lines of the text on disk, which unsaved edits may
    /// have moved them away from.
    pub fn saved_breakpoints(&self) -> BTreeSet<usize> {
        let mut breakpoints = self.core.breakpoints.clone();
        if self.is_dirty() {
            breakpoints.replaced(&self.text, &self.saved);
        }
        breakpoints.lines
    }

    /// The text as last loaded or saved.
    pub fn saved_text(&self) -> &str {
        &self.saved
    }

    /// Put the caret at a 0-based line and UTF-16 column (from gopls).
    pub fn go_to_position(&mut self, line: usize, column: usize) {
        let at = crate::lsp::offset(self.core.buffer.rope(), line, column);
        self.core
            .set_cursor(crate::editor::selection::Selection::cursor(at), false);
        self.view.reveal();
    }

    /// Bumped by every change to the text (find results key off it).
    pub fn version(&self) -> u64 {
        self.core.buffer.version()
    }

    /// The main selection (char offsets).
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.core.primary().range()
    }

    /// Select `range` and scroll it into view, leaving keyboard focus
    /// where it is (the find field keeps it).
    /// The main selection's text.
    #[cfg(test)]
    pub fn selected_text(&self) -> String {
        self.core.buffer.slice(self.core.primary().range())
    }

    pub fn select_and_show(&mut self, range: std::ops::Range<usize>) {
        self.core.select(range);
        self.view.scroll_to_cursor();
    }

    /// Replace ranges as one undo step (find and replace).
    pub fn replace_ranges(
        &mut self,
        edits: &[(std::ops::Range<usize>, String)],
        cursor_after: Option<usize>,
    ) {
        if edits.is_empty() {
            return;
        }
        self.core.replace_ranges(edits, cursor_after);
        self.text = self.core.text();
        self.revision += 1;
        self.view.scroll_to_cursor();
    }

    /// Find matches to highlight in this tab (None hides them).
    pub fn set_find_marks(&mut self, marks: Option<std::sync::Arc<Vec<std::ops::Range<usize>>>>) {
        self.view.find_marks = marks;
    }

    /// The find matches this tab is showing (tests).
    #[cfg(test)]
    pub fn view_find_marks(&self) -> Vec<std::ops::Range<usize>> {
        self.view.find_marks.as_deref().cloned().unwrap_or_default()
    }

    /// Focus the editor and scroll the caret into view.
    pub fn focus(&mut self) {
        self.view.reveal();
    }

    pub fn can_undo(&self) -> bool {
        self.core.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.core.history.can_redo()
    }

    pub fn title(&self) -> String {
        if let Some(diff) = &self.diff {
            return diff.title();
        }
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }

    /// Compare the file on disk with what we last loaded or saved.
    pub fn disk_state(&self) -> DiskState {
        let Some(path) = &self.path else {
            return DiskState::Same;
        };
        match DiskStamp::of(path) {
            None => DiskState::Missing,
            Some(now) if Some(now) != self.stamp => DiskState::Changed,
            Some(_) => DiskState::Same,
        }
    }

    /// Save to the doc's own path, refusing if the file changed on disk.
    /// A missing file is recreated.
    pub fn save(&mut self) -> Result<(), SaveError> {
        if self.path.is_none() {
            return Err(SaveError::NoPath);
        }
        if self.disk_state() == DiskState::Changed {
            return Err(SaveError::ChangedOnDisk);
        }
        if self.external == Some(External::Deleted)
            && let Some(parent) = self.path.as_deref().and_then(Path::parent)
        {
            fs::create_dir_all(parent).map_err(|e| {
                SaveError::Io(format!("Could not restore {}: {e}", parent.display()))
            })?;
        }
        self.write(None)
    }

    /// Write to `path` (or the doc's own path) without checking the disk:
    /// Save As (the dialog already asked) and "Overwrite".
    pub fn write(&mut self, path: Option<PathBuf>) -> Result<(), SaveError> {
        let path = path
            .or_else(|| self.path.clone())
            .ok_or(SaveError::NoPath)?;
        crate::safe_write::replace(&path, self.text.as_bytes(), crate::safe_write::Access::Keep)
            .map_err(|e| SaveError::Io(format!("Could not save {}: {e}", path.display())))?;
        self.saved = self.text.clone();
        self.core.mark_saved();
        self.core.breakpoints.touch();
        self.stamp = DiskStamp::of(&path);
        self.external = None;
        self.lang = Lang::from_path(&path);
        self.path = Some(path);
        self.just_saved = true;
        crate::activity::note(
            crate::activity::Kind::Save,
            format!("Saved {}", self.title()),
        );
        Ok(())
    }

    /// Whether the tab was saved since the last call (and forget it).
    pub fn take_just_saved(&mut self) -> bool {
        std::mem::take(&mut self.just_saved)
    }

    /// Take what a command did to the file on disk into the tab as **one
    /// undoable edit**, changing only the lines that differ (so the caret,
    /// folds and bookmarks stay put), and treat it as saved. Ok(true) when
    /// the text changed.
    pub fn adopt_disk_edit(&mut self) -> Result<bool, String> {
        let path = self.path.clone().ok_or("This file has no name yet")?;
        let disk = read_text(&path)?;
        let changed = match crate::plugins::minimal_edit(&self.text, &disk) {
            Some((range, new)) => {
                self.replace_ranges(&[(range, new)], None);
                true
            }
            None => false,
        };
        self.saved = disk;
        self.core.mark_saved();
        self.core.breakpoints.touch();
        self.stamp = DiskStamp::of(&path);
        self.external = None;
        Ok(changed)
    }

    /// Newer module versions to show in this tab (#94).
    pub fn set_modules(&mut self, marks: Option<crate::editor::view::modules::Marks>) {
        if self.view.modules != marks {
            self.view.modules = marks;
        }
    }

    /// Replace the text with what is on disk, dropping unsaved edits.
    pub fn reload(&mut self) -> Result<(), String> {
        let path = self.path.clone().ok_or("This file has no name yet")?;
        let text = read_text(&path)?;
        self.core.set_text(&text);
        self.saved = text.clone();
        self.text = text;
        self.revision += 1;
        self.stamp = DiskStamp::of(&path);
        self.external = None;
        crate::activity::note(
            crate::activity::Kind::Reload,
            format!("Reloaded {} from disk", self.title()),
        );
        Ok(())
    }

    /// Keep the editor's text and treat the current disk version as seen,
    /// so the next save overwrites it without asking again.
    pub fn keep_mine(&mut self) {
        if let Some(path) = &self.path {
            self.stamp = DiskStamp::of(path);
        }
        self.external = None;
    }
}

/// Which tabs a menu's close item closes (#45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    This,
    Others,
    All,
    Saved,
}

/// The close items of a tab's menu, shared by the tab bar and Open Files.
pub fn close_menu(ui: &mut Ui, state: &EditorState) -> Option<Closing> {
    let mut picked = None;
    let others = state.docs.len() > 1;
    let saved = state.docs.iter().any(|d| !d.is_dirty());
    for (label, what, enabled, key) in [
        ("Close", Closing::This, true, "⌘W"),
        ("Close Others", Closing::Others, others, ""),
        ("Close All", Closing::All, true, ""),
        ("Close Saved", Closing::Saved, saved, ""),
    ] {
        let mut button = egui::Button::new(label);
        if !key.is_empty() {
            button = button.shortcut_text(key);
        }
        if ui.add_enabled(enabled, button).clicked() {
            picked = Some(what);
            ui.close();
        }
    }
    picked
}

/// What the editor needs the app to do (dialogs live in the app).
#[derive(Debug, Clone, PartialEq)]
pub enum EditorAction {
    /// Ask for a file name, save, then close the tab if `close`.
    SaveAs { id: u64, close: bool },
}

#[derive(Default)]
pub struct EditorState {
    godoc: Option<crate::godoc::Service>,
    pub docs: Vec<Doc>,
    pub active: usize,
    next_id: u64,
    /// A tab waiting on "Save changes?".
    pub confirm_close: Option<u64>,
    /// Unsaved tabs still to ask about after it (Close All, Close Others).
    close_queue: Vec<u64>,
    /// The Open Files row with keyboard focus (#45), so ⌘W closes it.
    pub list_focus: Option<u64>,
    /// A tab's menu asked to show its file in the Project tree.
    pub reveal_request: Option<PathBuf>,
    /// A save refused because the file changed on disk; waiting on
    /// Overwrite / Reload / Cancel. `close` closes the tab after saving.
    pub conflict: Option<(u64, bool)>,
    /// Last error, shown above the text until dismissed.
    pub error: Option<String>,
    /// The find bar (#29), shared by all tabs.
    pub find: super::find_bar::FindBar,
    /// "Go to line" is asking for a number (⌘L).
    pub go_to_line: Option<String>,
    /// A fix to open once the file's check is in: file, 0-based line (#52).
    fix_wanted: Option<(PathBuf, usize)>,
    /// The fix being previewed.
    fix_preview: Option<super::yaml_fix::Preview>,
    /// The project folder, where fold state is kept (#28).
    root: Option<PathBuf>,
    /// The file tab last active, for the Plugin Editor's variables (#12).
    pub last_file: Option<u64>,
    /// The project index (#13), shared with each tab's completions.
    pub index: Option<crate::index::Shared>,
    /// gopls (#13), when it's running; set by the workspace each frame.
    pub gopls: Option<crate::lsp::Gopls>,
    /// A definition gopls is still looking up.
    pending_definition: Option<(crate::lsp::Gopls, u64)>,
    /// The project's repository (#14), for the gutter's change markers.
    pub git: Option<crate::git::Repo>,
    /// A breakpoint the gutter toggled this frame: file, line (#30).
    pub breakpoint_toggle: Option<(PathBuf, usize)>,
    /// Something is being debugged: variables can be watched.
    pub debugging: bool,
    /// A `LINK:` destination clicked this frame (#58).
    pub link: Option<crate::bookmarks::Marker>,
    /// What the right-click menu asked to watch this frame.
    pub watch: Option<String>,
    /// Right-click › AI › Edit AI Prompts… was picked this frame (#29).
    pub edit_prompts: bool,
    /// Every plugin, for Right-click › Plugins; set by the workspace.
    pub plugin_menu: Vec<crate::app::PluginRow>,
    /// A plugin picked there this frame, and Plugin Editor… picked.
    pub run_plugin: Option<crate::plugins::Id>,
    pub edit_plugins: bool,
    /// A "!" popup or the right-click menu asked to update modules (#94).
    pub module_action: Option<crate::editor::view::modules::ModAction>,
    /// Breakpoints of tabs closed without saving, back on the saved text.
    closed_breakpoints: Vec<(PathBuf, BTreeSet<usize>)>,
    /// Fold version last saved, per tab id.
    folds_saved: std::collections::HashMap<u64, u64>,
}

/// Folded regions per file, in `.acky/cache/folds.toml` (#28): header
/// lines by project-relative path.
const FOLDS_FILE: &str = "folds.toml";

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedFolds {
    #[serde(default)]
    files: std::collections::BTreeMap<String, Vec<usize>>,
}

impl SavedFolds {
    fn load(root: &Path) -> Self {
        std::fs::read_to_string(crate::project_dir::cache_path(root, FOLDS_FILE))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }
}

impl EditorState {
    pub fn for_project(path: &Path, ctx: &egui::Context) -> Self {
        Self {
            godoc: Some(crate::godoc::Service::new(path, ctx.clone())),
            root: Some(path.to_path_buf()),
            ..Default::default()
        }
    }

    /// Preview the fix for a YAML problem (#52): the one on the caret's line
    /// or after it, or in `at` (file, 0-based line), just opened.
    pub fn fix_problem(&mut self, at: Option<(PathBuf, usize)>) {
        self.fix_preview = None;
        if at.is_some() {
            self.fix_wanted = at;
        } else if let Some(doc) = self.docs.get(self.active) {
            self.fix_preview = doc
                .fixable_from(doc.cursor.0.saturating_sub(1))
                .map(|f| doc.preview(f));
        }
    }

    /// Go to the definition of what's under the caret (⌘I).
    pub fn go_to_definition(&mut self) {
        if let Some(at) = self.active_doc().map(|d| d.core.primary().head) {
            self.go_to_definition_at(at);
        }
    }

    /// Go to the definition of what's at `at` in the active tab: from the
    /// project index in HTML and templates, from gopls in Go (#13).
    fn go_to_definition_at(&mut self, at: usize) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        match doc.lang {
            Lang::Html | Lang::GoTemplate => {
                let found = self.index.as_ref().and_then(|index| {
                    let index = index.read().ok()?;
                    crate::editor::markup::definition(doc.core.buffer.rope(), at, &index)
                });
                if let Some((path, line)) = found {
                    self.open_at(&path, Some(line));
                }
            }
            Lang::Go => {
                if let (Some(gopls), Some(path)) = (&self.gopls, &doc.path) {
                    let ticket = gopls.definition(
                        path,
                        doc.core.buffer.version(),
                        doc.core.buffer.rope(),
                        at,
                    );
                    self.pending_definition = Some((gopls.clone(), ticket));
                }
            }
            _ => {}
        }
    }

    /// Open a definition gopls found.
    fn poll_definition(&mut self) {
        let Some((gopls, ticket)) = &self.pending_definition else {
            return;
        };
        match gopls.definition_answer(*ticket) {
            crate::lsp::Answer::Waiting => {}
            crate::lsp::Answer::Ready(found) => {
                self.pending_definition = None;
                if let Some(loc) = found {
                    self.open_location(&loc);
                }
            }
        }
    }

    /// Open a file gopls named, with the caret on the place.
    fn open_location(&mut self, loc: &crate::lsp::Location) {
        self.open_at(&loc.path, Some(loc.line));
        let active = self.active;
        if let Some(doc) = self.docs.get_mut(active)
            && doc.path.as_deref() == Some(loc.path.as_path())
        {
            let rope = doc.core.buffer.rope();
            let at = crate::lsp::offset(rope, loc.line, loc.column);
            doc.core
                .set_cursor(crate::editor::selection::Selection::cursor(at), false);
            doc.view.reveal();
        }
    }

    fn relative(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(self.root.as_ref()?).ok()?;
        Some(rel.to_string_lossy().into_owned())
    }

    /// Save fold state for tabs whose folds changed. Call every frame;
    /// writes only when something changed.
    pub fn save_folds(&mut self) {
        let changed: Vec<(String, Vec<usize>)> = self
            .docs
            .iter()
            .filter(|d| self.folds_saved.get(&d.id) != Some(&d.core.folds.version))
            .filter_map(|d| Some((self.relative(d.path.as_deref()?)?, d.folded_lines())))
            .collect();
        for d in &self.docs {
            self.folds_saved.insert(d.id, d.core.folds.version);
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if changed.is_empty() {
            return;
        }
        let mut saved = SavedFolds::load(&root);
        for (rel, lines) in changed {
            if lines.is_empty() {
                saved.files.remove(&rel);
            } else {
                saved.files.insert(rel, lines);
            }
        }
        if let (Ok(file), Ok(text)) = (
            crate::project_dir::cache_file(&root, FOLDS_FILE),
            toml::to_string(&saved),
        ) {
            let _ = crate::project_dir::write_atomic(&file, &text);
        }
    }
    fn push(&mut self, path: Option<PathBuf>, text: String) {
        self.next_id += 1;
        let lang = path.as_deref().map_or(Lang::Plain, Lang::from_path);
        let stamp = path.as_deref().and_then(DiskStamp::of);
        self.docs.push(Doc {
            id: self.next_id,
            path,
            saved: text.clone(),
            core: EditorCore::new(&text, Config::default()),
            text,
            stamp,
            external: None,
            lang,
            view: ViewState::default(),
            cursor: (1, 1),
            revision: 0,
            diagnostics_key: None,
            yaml: YamlCheck::default(),
            diff: None,
            just_saved: false,
            changes_key: None,
            blame: None,
            indent: None,
            read_only: false,
        });
        if let Some(doc) = self.docs.last_mut() {
            doc.read_only = doc.path.as_deref().is_some_and(read_only);
        }
        self.active = self.docs.len() - 1;
        // Fold what was folded last time.
        let saved = self
            .docs
            .last()
            .and_then(|d| self.relative(d.path.as_deref()?))
            .zip(self.root.as_deref())
            .and_then(|(rel, root)| SavedFolds::load(root).files.remove(&rel));
        if let Some(doc) = self.docs.last_mut() {
            if let Some(lines) = saved {
                doc.restore_folds(&lines);
            }
            self.folds_saved.insert(doc.id, doc.core.folds.version);
        }
    }

    /// Keep the existing buffer, undo history, cursor and last disk stamp.
    pub fn move_tabs(&mut self, old: &Path, new: &Path) {
        for doc in &mut self.docs {
            if let Some(path) = doc
                .path
                .as_deref()
                .and_then(|p| crate::file_ops::relocated(p, old, new))
            {
                doc.lang = Lang::from_path(&path);
                doc.path = Some(path);
            }
        }
    }

    /// Open the find bar (⌘F, or ⌥⌘F with `replace`) on the active tab.
    pub fn open_find(&mut self, replace: bool) {
        self.find.open(self.docs.get(self.active), replace);
    }

    /// ⌘G / ⇧⌘G: the next or previous match, or open the bar if there's
    /// nothing to find yet.
    pub fn find_again(&mut self, forward: bool) {
        if self.find.query.text.is_empty() {
            self.open_find(false);
        } else if let Some(doc) = self.docs.get_mut(self.active) {
            self.find.go(doc, forward);
        }
    }

    pub fn focus_active(&mut self) {
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.view.reveal();
        }
    }

    pub fn new_buffer(&mut self) {
        self.push(None, String::new());
    }

    /// Open `path`, or switch to its tab if it is already open.
    pub fn open(&mut self, path: &Path) {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path))
        {
            self.active = i;
            return;
        }
        match read_text(path) {
            Ok(text) => self.push(Some(path.to_path_buf()), text),
            Err(e) => self.error = Some(e),
        }
    }

    /// The open file tabs, in order, with their carets and scroll
    /// positions, and which is active (#50). Untitled tabs aren't kept.
    pub fn session_tabs(&self) -> (Vec<crate::session::Tab>, usize) {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (i, doc) in self.docs.iter().enumerate() {
            let Some(path) = doc.path.as_deref().and_then(|p| self.relative(p)) else {
                continue;
            };
            if i == self.active {
                active = tabs.len();
            }
            let buf = &doc.core.buffer;
            let head = doc.core.primary().head;
            let line = buf.line_of(head);
            tabs.push(crate::session::Tab {
                path,
                line,
                column: head - buf.line_start(line),
                scroll: [doc.view.scroll.x, doc.view.scroll.y],
            });
        }
        (tabs, active)
    }

    /// Reopen saved tabs at their positions (#50). Files that are gone are
    /// skipped; the saved active tab is chosen.
    pub fn restore_tabs(&mut self, tabs: &[crate::session::Tab], active: usize) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut chosen = None;
        for (i, tab) in tabs.iter().enumerate() {
            let path = root.join(&tab.path);
            if !path.is_file() {
                continue;
            }
            self.open(&path);
            let Some(doc) = self.docs.get_mut(self.active) else {
                continue;
            };
            if doc.path.as_deref() != Some(path.as_path()) {
                continue;
            }
            let buf = &doc.core.buffer;
            let line = tab.line.min(buf.len_lines().saturating_sub(1));
            let start = buf.line_start(line);
            let end = buf.line_end(line);
            let at = (start + tab.column).min(end);
            doc.core
                .set_cursor(crate::editor::selection::Selection::cursor(at), false);
            doc.view.restore_scroll = Some(egui::vec2(tab.scroll[0], tab.scroll[1]));
            if i == active {
                chosen = Some(self.active);
            }
        }
        if let Some(i) = chosen {
            self.active = i;
        }
    }

    /// Open `path` (reusing its tab, keeping unsaved edits) and, if given,
    /// go to `line` (0-based).
    pub fn open_at(&mut self, path: &Path, line: Option<usize>) {
        self.open(path);
        if let Some(line) = line
            && let Some(doc) = self.docs.get_mut(self.active)
            && doc.path.as_deref() == Some(path)
        {
            doc.go_to_line(line);
        }
    }

    /// Whether `path` has a tab (a file tab, not a diff of it).
    pub fn is_open(&self, path: &Path) -> bool {
        self.docs
            .iter()
            .any(|d| !d.is_diff() && d.path.as_deref() == Some(path))
    }

    /// The active text file. A diff tab (#45) isn't one: commands, the
    /// status bar and the like see "no file" while it's showing.
    pub fn active_doc(&self) -> Option<&Doc> {
        self.docs.get(self.active).filter(|d| !d.is_diff())
    }

    /// The file tab shown last (the active one, or the one before a
    /// diff): what a plugin's `$FILE` and the like are about.
    pub fn last_file_doc(&self) -> Option<&Doc> {
        self.active_doc()
            .or_else(|| self.docs.iter().find(|d| Some(d.id) == self.last_file))
    }

    /// The active tab, whatever it is (⌘W closes it).
    pub fn active_tab_id(&self) -> Option<u64> {
        self.docs.get(self.active).map(|d| d.id)
    }

    /// Show a Git diff in a tab (#45): the tab already comparing the same
    /// two things is reused, else a new one opens next to the others.
    pub fn open_diff(&mut self, viewer: super::diff::Viewer) {
        let existing = self
            .docs
            .iter()
            .position(|d| d.diff.as_ref().is_some_and(|v| v.compares_with(&viewer)));
        match existing {
            Some(i) => {
                self.docs[i].diff = Some(Box::new(viewer));
                self.active = i;
            }
            None => {
                self.push(None, String::new());
                if let Some(doc) = self.docs.last_mut() {
                    doc.diff = Some(Box::new(viewer));
                }
            }
        }
    }

    /// Roll a change back from the Git diff (#53): `edit` (a char range and
    /// its replacement) becomes one undoable edit in the file's tab, opened
    /// behind the current one if it has none. Ok(false), with nothing
    /// changed, when the file's text is no longer `shown`, which the edit
    /// was made for.
    pub fn roll_back(
        &mut self,
        path: &Path,
        shown: &str,
        edit: (std::ops::Range<usize>, String),
    ) -> Result<bool, String> {
        let tab = |s: &Self| s.docs.iter().position(|d| d.path.as_deref() == Some(path));
        let i = match tab(self) {
            Some(i) => i,
            None => {
                let text = read_text(path)?;
                if text != shown {
                    return Ok(false);
                }
                let active = self.active;
                self.push(Some(path.to_path_buf()), text);
                self.active = active;
                self.docs.len() - 1
            }
        };
        let doc = &mut self.docs[i];
        if doc.text != shown {
            return Ok(false);
        }
        doc.replace_ranges(&[edit], None);
        Ok(true)
    }

    pub fn active_path(&self) -> Option<&Path> {
        self.active_doc().and_then(|d| d.path.as_deref())
    }

    pub fn doc_mut(&mut self, id: u64) -> Option<&mut Doc> {
        self.docs.iter_mut().find(|d| d.id == id)
    }

    pub fn any_dirty(&self) -> bool {
        self.docs.iter().any(Doc::is_dirty)
    }

    /// Close without asking.
    pub fn close(&mut self, id: u64) {
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            let doc = self.docs.remove(i);
            if doc.is_dirty()
                && !doc.core.breakpoints.lines.is_empty()
                && let Some(path) = doc.path.clone()
            {
                self.closed_breakpoints
                    .push((path, doc.saved_breakpoints()));
            }
            if self.active >= i && self.active > 0 {
                self.active -= 1;
            }
        }
    }

    /// Files whose breakpoints moved with their text since the last call.
    pub fn take_moved_breakpoints(&mut self) -> Vec<(PathBuf, BTreeSet<usize>)> {
        let mut moved = std::mem::take(&mut self.closed_breakpoints);
        for doc in &mut self.docs {
            if let Some(lines) = doc.take_moved_breakpoints()
                && let Some(path) = doc.path.clone()
            {
                moved.push((path, lines));
            }
        }
        moved
    }

    /// The open tab for `path`.
    pub fn doc_at(&self, path: &Path) -> Option<&Doc> {
        self.docs.iter().find(|d| d.path.as_deref() == Some(path))
    }

    /// Add text to the end of a file, as one undoable edit, and save it.
    /// Opens it if it isn't.
    pub fn append(&mut self, path: &Path, text: &str) -> Result<(), String> {
        self.open(path);
        let doc = self
            .docs
            .iter_mut()
            .find(|d| d.path.as_deref() == Some(path));
        let Some(doc) = doc else {
            return Err(self.error.take().unwrap_or_default());
        };
        let end = doc.core.buffer.rope().len_chars();
        doc.replace_ranges(&[(end..end, text.to_owned())], None);
        doc.save().map_err(|e| match e {
            SaveError::Io(e) => e,
            _ => format!("{} changed on disk", doc.title()),
        })
    }

    /// Close several tabs: saved ones at once, then "Save changes?" for
    /// each unsaved one in turn. Cancel stops there and keeps the rest.
    pub fn request_close_many(&mut self, ids: &[u64]) {
        let mut ask = Vec::new();
        for &id in ids {
            match self.docs.iter().find(|d| d.id == id) {
                Some(doc) if doc.is_dirty() => ask.push(id),
                Some(_) => self.close(id),
                None => {}
            }
        }
        self.close_queue = ask;
        self.close_queue.reverse();
        self.ask_next_close();
    }

    /// The tabs a close item in a tab's menu acts on.
    pub fn closing(&self, what: Closing, id: u64) -> Vec<u64> {
        self.docs
            .iter()
            .filter(|d| match what {
                Closing::This => d.id == id,
                Closing::Others => d.id != id,
                Closing::All => true,
                Closing::Saved => !d.is_dirty(),
            })
            .map(|d| d.id)
            .collect()
    }

    /// The next queued "Save changes?", if nothing else is being asked.
    fn ask_next_close(&mut self) {
        if self.confirm_close.is_none() {
            while let Some(id) = self.close_queue.pop() {
                if self.docs.iter().any(|d| d.id == id && d.is_dirty()) {
                    self.confirm_close = Some(id);
                    return;
                }
                self.close(id);
            }
        }
    }

    /// Move tab `from` to `to` (Open Files, by dragging), keeping the same
    /// file active. The session keeps the order.
    pub fn move_doc(&mut self, from: usize, to: usize) {
        if from >= self.docs.len() || to >= self.docs.len() || from == to {
            return;
        }
        let active = self.docs.get(self.active).map(|d| d.id);
        let doc = self.docs.remove(from);
        self.docs.insert(to, doc);
        if let Some(i) = active.and_then(|id| self.docs.iter().position(|d| d.id == id)) {
            self.active = i;
        }
    }

    /// Close, asking first if there are unsaved changes.
    pub fn request_close(&mut self, id: u64) {
        match self.docs.iter().find(|d| d.id == id) {
            Some(doc) if doc.is_dirty() => self.confirm_close = Some(id),
            Some(_) => self.close(id),
            None => {}
        }
    }

    /// Save doc `id`, then close it if `close`. Untitled docs need a name
    /// from the app; a file changed on disk opens the conflict prompt.
    pub fn save(&mut self, id: u64, close: bool) -> Option<EditorAction> {
        let doc = self.doc_mut(id)?;
        match doc.save() {
            Ok(()) => {
                if close {
                    self.close(id);
                }
            }
            Err(SaveError::NoPath) => return Some(EditorAction::SaveAs { id, close }),
            Err(SaveError::ChangedOnDisk) => self.conflict = Some((id, close)),
            Err(SaveError::Io(e)) => self.error = Some(e),
        }
        None
    }

    /// Lock or unlock the active file on disk (#8): its write permission
    /// off or on, so Git, other editors and the terminal see the same.
    /// Locking saves unsaved changes first. True if it changed; why not
    /// goes in `error`, and nothing changes.
    pub fn toggle_read_only(&mut self) -> bool {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return false;
        };
        let Some(path) = doc.path.clone() else {
            return false;
        };
        let lock = !doc.read_only;
        let name = path
            .file_name()
            .map_or_else(|| doc.title(), |n| n.to_string_lossy().into_owned());
        let saved = if lock && doc.is_dirty() {
            match doc.save() {
                Ok(()) => Ok(()),
                Err(SaveError::Io(e)) => Err(e),
                Err(SaveError::ChangedOnDisk) => {
                    Err(format!("{name} changed on disk: save it first"))
                }
                Err(SaveError::NoPath) => return false,
            }
        } else {
            Ok(())
        };
        let what = if lock { "read-only" } else { "writable" };
        let done = saved.and_then(|()| {
            set_writable(&path, !lock).map_err(|e| format!("Couldn't make {name} {what}: {e}"))
        });
        match done {
            Ok(()) => {
                doc.read_only = lock;
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// Save the active doc (⌘S).
    pub fn save_active(&mut self) -> Option<EditorAction> {
        let id = self.active_doc()?.id;
        self.save(id, false)
    }

    /// Save every doc with unsaved changes. Returns false if any could not
    /// be saved without asking (untitled, changed on disk) or failed.
    /// Save every edited file that has a path (before a commit or an
    /// update, so git sees what's on screen). Untitled buffers are left
    /// alone. Err lists what couldn't be saved.
    pub fn save_files(&mut self) -> Result<(), String> {
        let mut problems = Vec::new();
        for doc in self
            .docs
            .iter_mut()
            .filter(|d| d.is_dirty() && d.path.is_some())
        {
            match doc.save() {
                Ok(()) => {}
                Err(SaveError::ChangedOnDisk) => {
                    problems.push(format!("{} changed on disk", doc.title()))
                }
                Err(SaveError::Io(e)) => problems.push(e),
                Err(SaveError::NoPath) => {}
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    pub fn save_all(&mut self) -> bool {
        let mut ok = true;
        let mut problems = Vec::new();
        for doc in self.docs.iter_mut().filter(|d| d.is_dirty()) {
            match doc.save() {
                Ok(()) => {}
                Err(SaveError::NoPath) => {
                    problems.push(format!("{} needs a name", doc.title()));
                    ok = false;
                }
                Err(SaveError::ChangedOnDisk) => {
                    problems.push(format!("{} changed on disk", doc.title()));
                    ok = false;
                }
                Err(SaveError::Io(e)) => {
                    problems.push(e);
                    ok = false;
                }
            }
        }
        if !ok {
            self.error = Some(format!(
                "Not saved: {}. Save these with ⌘S.",
                problems.join("; ")
            ));
        }
        ok
    }

    /// Open tabs of `path` (or inside it, a folder) were deleted here, by
    /// the Project tree: they say so, and the next disk check doesn't call
    /// it a change from outside. ⌘S still saves them again.
    pub fn deleted_here(&mut self, path: &std::path::Path) {
        for doc in &mut self.docs {
            if doc.path.as_deref().is_some_and(|p| p.starts_with(path)) {
                doc.external = Some(External::Deleted);
            }
        }
    }

    /// Look for outside changes to open files. Tabs without unsaved edits
    /// reload quietly; tabs with edits get a "changed on disk" bar.
    /// Returns true if anything changed.
    pub fn check_disk(&mut self) -> bool {
        self.check_disk_except(None)
    }

    /// Like [`Self::check_disk`], leaving tab `skip` alone (a file plugin
    /// is changing it).
    pub fn check_disk_except(&mut self, skip: Option<u64>) -> bool {
        let mut changed = false;
        let mut errors = Vec::new();
        let others = self.docs.iter_mut().filter(|d| Some(d.id) != skip);
        for doc in others.filter(|d| d.path.is_some()) {
            let locked = doc.path.as_deref().is_some_and(read_only);
            if locked != doc.read_only {
                doc.read_only = locked;
                changed = true;
            }
            match doc.disk_state() {
                DiskState::Same => {
                    if doc.external == Some(External::Deleted) {
                        doc.external = None; // it came back unchanged
                        changed = true;
                    }
                }
                DiskState::Missing => {
                    if doc.external != Some(External::Deleted) {
                        doc.external = Some(External::Deleted);
                        crate::activity::warn(
                            crate::activity::Kind::Reload,
                            format!("{} was deleted outside ackyDevelop", doc.title()),
                        );
                        changed = true;
                    }
                }
                DiskState::Changed => {
                    if !doc.is_dirty() {
                        if let Err(e) = doc.reload() {
                            errors.push(e);
                        }
                        changed = true;
                    } else if doc.external != Some(External::Changed) {
                        doc.external = Some(External::Changed);
                        crate::activity::warn(
                            crate::activity::Kind::Reload,
                            format!(
                                "{} changed outside ackyDevelop while you had unsaved edits",
                                doc.title()
                            ),
                        );
                        changed = true;
                    }
                }
            }
        }
        if let Some(e) = errors.pop() {
            self.error = Some(e);
        }
        changed
    }
}

/// Turn a file's write permission on (for you) or off (for everyone).
fn set_writable(path: &Path, writable: bool) -> std::io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = permissions.mode();
        permissions.set_mode(if writable {
            mode | 0o200
        } else {
            mode & !0o222
        });
    }
    #[cfg(not(unix))]
    permissions.set_readonly(!writable);
    fs::set_permissions(path, permissions)
}

/// The file exists and can't be written.
fn read_only(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

fn read_text(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "{} is too large to open (over 20 MB)",
            path.display()
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| format!("{} is not a UTF-8 text file", path.display()))
}

const HINTS: [(&str, &str); 6] = [
    ("Search Everywhere", "⇧⇧"),
    ("Project", "⌘1"),
    ("Go to File", "⇧⌘O"),
    ("Recent Files", "⌘E"),
    ("New Scratch Buffer", "⌘N"),
    ("Drop files here to open them", ""),
];

pub fn show(ui: &mut Ui, state: &mut EditorState, settings: &Settings) -> Option<EditorAction> {
    let mut action = None;
    if !state.docs.is_empty() {
        state.active = state.active.min(state.docs.len() - 1);
        // List mode: the open files are in the Project panel instead.
        if settings.editor.tabs() {
            tab_bar(ui, state);
            ui.add(egui::Separator::default().spacing(4.0));
        }
    }

    if let Some(error) = state.error.clone() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {error}", icon::WARNING)).color(theme::c().red));
            if ui.small_button("Dismiss").clicked() {
                state.error = None;
            }
        });
    }

    if state.docs.is_empty() {
        empty_hints(ui);
        return None;
    }
    if let Some(doc) = state.active_doc() {
        state.last_file = Some(doc.id);
    }
    state.poll_definition();
    for (i, doc) in state.docs.iter_mut().enumerate() {
        if i != state.active {
            doc.view.inline.clear();
        }
    }
    // A Git diff tab (#45) draws itself: no text, find bar or saving.
    if state.docs[state.active].is_diff() {
        let mut viewer = state.docs[state.active].diff.take();
        if let (Some(viewer), Some(repo)) = (viewer.as_mut(), state.git.clone()) {
            viewer.show(ui, &repo, state);
        }
        state.docs[state.active].diff = viewer;
        if let Some(id) = state.confirm_close
            && let Some(a) = confirm_close(ui, state, id)
        {
            action = Some(a);
        }
        return action;
    }
    let doc = &mut state.docs[state.active];
    disk_bar(ui, doc, &mut state.error);
    super::find_bar::show(ui, &mut state.find, doc);
    doc.view.godoc.clone_from(&state.godoc);
    doc.view.index.clone_from(&state.index);
    doc.view.root.clone_from(&state.root);
    let go = doc.lang == Lang::Go && doc.path.is_some();
    doc.view.gopls = state.gopls.clone().filter(|_| go);
    if doc.view.path != doc.path {
        doc.view.package_path = doc
            .path
            .as_deref()
            .filter(|_| go)
            .and_then(crate::index::import_path);
        doc.view.path.clone_from(&doc.path);
    }
    refresh_diagnostics(doc);
    refresh_yaml(doc, ui.ctx());
    refresh_changes(doc, state.git.as_ref());
    doc.refresh_blame(state.git.as_ref());
    doc.view.directory = doc
        .path
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_owned);
    doc.view.debugging = state.debugging;
    if doc.view.plugins != state.plugin_menu {
        doc.view.plugins.clone_from(&state.plugin_menu);
    }
    let output = text_area(ui, doc, settings);
    let (definition, breakpoint) = (output.definition, output.breakpoint);
    if let Some((line, name)) = output.link {
        // A tab never saved has no folder of its own: from the project's.
        let path = doc
            .path
            .clone()
            .or_else(|| Some(state.root.as_ref()?.join("Untitled")));
        state.link = path.map(|path| crate::bookmarks::Marker {
            kind: crate::bookmarks::Kind::Link,
            name,
            description: None,
            path,
            line,
        });
    }
    if output.watch.is_some() {
        state.watch = output.watch;
    }
    state.edit_prompts |= output.edit_prompts;
    state.edit_plugins |= output.edit_plugins;
    if output.run_plugin.is_some() {
        state.run_plugin = output.run_plugin;
    }
    if output.module.is_some() {
        state.module_action = output.module;
    }
    if let (Some(line), Some(path)) = (breakpoint, state.docs[state.active].path.clone()) {
        state.breakpoint_toggle = Some((path, line));
    }
    if let Some(at) = definition {
        state.go_to_definition_at(at);
    }
    if let Some(loc) = output.open {
        state.open_location(&loc);
    }

    if let Some(id) = state.confirm_close
        && let Some(a) = confirm_close(ui, state, id)
    {
        action = Some(a);
    }
    if let Some((id, close)) = state.conflict {
        disk_conflict(ui, state, id, close);
    }
    go_to_line(ui, state);
    yaml_fix(ui, state);
    action
}

/// The preview of a YAML fix (#52), when one is asked for.
fn yaml_fix(ui: &Ui, state: &mut EditorState) {
    let Some(doc) = state.docs.get_mut(state.active) else {
        return;
    };
    if let Some((path, line)) = &state.fix_wanted {
        if doc.path.as_ref() != Some(path) {
            state.fix_wanted = None;
        } else if doc.yaml.answered && doc.yaml.pending.is_none() && doc.yaml.due.is_none() {
            state.fix_preview = doc.fixable_from(*line).map(|f| doc.preview(f));
            state.fix_wanted = None;
        }
    }
    let Some(preview) = &state.fix_preview else {
        return;
    };
    // Another tab, or the text changed (reloaded from disk): out of date.
    if preview.doc != doc.id || preview.version != doc.version() {
        state.fix_preview = None;
        return;
    }
    if let Some(apply) = super::yaml_fix::show(ui, preview) {
        if apply {
            let edits = preview.fix.edits.clone();
            doc.replace_ranges(&edits, None);
            crate::activity::note(
                crate::activity::Kind::Fix,
                format!("Applied a fix to {}: {}", doc.title(), preview.what),
            );
        }
        state.fix_preview = None;
        doc.focus();
    }
}

/// ⌘L: a small prompt for a line number (or line:column).
fn go_to_line(ui: &mut Ui, state: &mut EditorState) {
    let Some(text) = state.go_to_line.as_mut() else {
        return;
    };
    let Some(doc) = state.docs.get_mut(state.active) else {
        state.go_to_line = None;
        return;
    };
    let lines = doc.text.lines().count().max(1);
    let mut done = None;
    let modal = crate::panels::dialog::show(ui.ctx(), "go_to_line", 280.0, |ui| {
        use crate::panels::dialog::{self, Tone};
        dialog::header(ui, dialog::icon::GO_TO_LINE, Tone::Ask, "Go to Line");
        let field = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(format!("1–{lines}"))
                .desired_width(f32::INFINITY),
        );
        if (field.has_focus() || field.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            done = Some(true);
        }
        field.request_focus();
    });
    if modal.should_close() {
        done.get_or_insert(false);
    }
    match done {
        Some(true) => {
            let line = text
                .split(':')
                .next()
                .and_then(|n| n.trim().parse::<usize>().ok());
            if let Some(line) = line {
                doc.go_to_line(line.saturating_sub(1));
            }
            state.go_to_line = None;
        }
        Some(false) => {
            state.go_to_line = None;
            doc.focus();
        }
        None => {}
    }
}

/// Bar above the text when the file changed or vanished on disk while the
/// tab has unsaved edits.
fn disk_bar(ui: &mut Ui, doc: &mut Doc, error: &mut Option<String>) {
    let Some(external) = doc.external else { return };
    let c = theme::c();
    egui::Frame::new()
        .fill(c.hover_bg)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| match external {
                External::Changed => {
                    ui.label(
                        RichText::new(format!(
                            "{} This file changed on disk, and you have unsaved edits.",
                            icon::WARNING
                        ))
                        .color(c.orange),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button("Keep Mine")
                            .on_hover_text(
                                "Keep your edits; the next save overwrites the disk version",
                            )
                            .clicked()
                        {
                            doc.keep_mine();
                        }
                        if ui
                            .button("Reload")
                            .on_hover_text("Load the disk version and drop your edits")
                            .clicked()
                            && let Err(e) = doc.reload()
                        {
                            *error = Some(e);
                        }
                    });
                }
                External::Deleted => {
                    ui.label(
                        RichText::new(format!(
                            "{} This file was deleted or moved on disk. ⌘S saves it again.",
                            icon::WARNING
                        ))
                        .color(c.orange),
                    );
                }
            });
        });
    ui.add_space(4.0);
}

/// A save was refused because the file changed on disk.
fn disk_conflict(ui: &mut Ui, state: &mut EditorState, id: u64, close: bool) {
    let Some(doc) = state.docs.iter().find(|d| d.id == id) else {
        state.conflict = None;
        return;
    };
    let title = doc.title();
    let mut choice = 0;
    crate::panels::dialog::show(ui.ctx(), "disk_conflict", 440.0, |ui| {
        use crate::panels::dialog::{self, Button, Tone};
        dialog::header(
            ui,
            dialog::icon::WARNING,
            Tone::Caution,
            format!("“{title}” changed on disk"),
        );
        dialog::text(
            ui,
            "Something else (git, a formatter, another app) changed this file \
             since you opened it. Saving now would replace that change.",
        );
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Overwrite", Button::Danger, true).clicked() {
                choice = 1;
            }
            if dialog::button(ui, "Reload", Button::Plain, true)
                .on_hover_text("Drop your edits and load the disk version")
                .clicked()
            {
                choice = 2;
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                choice = 3;
            }
        });
    });
    if choice == 0 {
        return;
    }
    state.conflict = None;
    let Some(doc) = state.doc_mut(id) else { return };
    let result = match choice {
        1 => doc.write(None).map_err(|e| match e {
            SaveError::Io(e) => e,
            other => format!("{other:?}"),
        }),
        2 => doc.reload(),
        _ => return,
    };
    match result {
        Ok(()) if close && choice == 1 => state.close(id),
        Ok(()) => {}
        Err(e) => state.error = Some(e),
    }
}

fn tab_bar(ui: &mut Ui, state: &mut EditorState) {
    let mut close = None;
    let mut pick = None;
    let mut closing = None;
    let mut reveal = None;
    egui::ScrollArea::horizontal()
        .id_salt("tabs")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, doc) in state.docs.iter().enumerate() {
                    let selected = i == state.active;
                    let (click, response) = tab(ui, doc, selected);
                    match click {
                        TabClick::Select => pick = Some(i),
                        TabClick::Close => close = Some(doc.id),
                        TabClick::None => {}
                    }
                    // The same menu as an Open Files row's close items (#45).
                    response.context_menu(|ui| {
                        if let Some(what) = close_menu(ui, state) {
                            closing = Some((what, doc.id));
                        }
                        if let Some(path) = doc.path.as_ref().filter(|_| !doc.is_diff()) {
                            ui.separator();
                            if ui.button("Reveal in Project").clicked() {
                                reveal = Some(path.clone());
                                ui.close();
                            }
                            if ui.button("Copy Path").clicked() {
                                ui.ctx().copy_text(path.display().to_string());
                                ui.close();
                            }
                        }
                    });
                }
            });
        });
    if let Some(i) = pick {
        state.active = i;
    }
    if let Some(id) = close {
        state.request_close(id);
    }
    if let Some((what, id)) = closing {
        let ids = state.closing(what, id);
        state.request_close_many(&ids);
    }
    if reveal.is_some() {
        state.reveal_request = reveal;
    }
}

enum TabClick {
    None,
    Select,
    Close,
}

/// One tab: name, then a dot for unsaved changes that turns into × on hover.
fn tab(ui: &mut Ui, doc: &Doc, selected: bool) -> (TabClick, egui::Response) {
    let c = theme::c();
    let font = theme::interface_font(0.0);
    let title = doc.title();
    let deleted = doc.external == Some(External::Deleted);
    let galley = if deleted {
        let mut job = egui::text::LayoutJob::simple_singleline(title, font, c.text);
        if let Some(section) = job.sections.first_mut() {
            section.format.strikethrough = egui::Stroke::new(1.0, c.text_dim);
        }
        ui.painter().layout_job(job)
    } else {
        ui.painter().layout_no_wrap(title, font, c.text)
    };
    let size = vec2(galley.size().x + 58.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(5), c.accent_fill);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(5), c.hover_bg);
    }
    let text_colour = if selected { c.text } else { c.text_dim };
    if doc.is_diff() {
        painter.text(
            rect.left_center() + vec2(17.0, 0.0),
            egui::Align2::CENTER_CENTER,
            icon::GIT_DIFF,
            theme::interface_icons(1.0),
            c.cyan,
        );
    } else {
        let icon = crate::file_icons::for_file(&doc.title());
        crate::file_icons::paint(painter, rect.left_center() + vec2(17.0, 0.0), 13.0, icon);
    }
    painter.galley(
        rect.left_center() + vec2(28.0, -galley.size().y / 2.0),
        galley,
        text_colour,
    );

    let close_rect =
        egui::Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(16.0, 16.0));
    let close_hovered = ui.rect_contains_pointer(close_rect);
    let glyph = if close_hovered || (response.hovered() && !doc.is_dirty()) {
        Some(icon::X)
    } else if doc.is_dirty() {
        Some(icon::CIRCLE) // shown filled-looking at small size
    } else {
        None
    };
    if close_hovered {
        painter.rect_filled(close_rect, CornerRadius::same(3), c.pressed_bg);
    }
    if let Some(glyph) = glyph {
        painter.text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            theme::interface_icons(-2.0),
            text_colour,
        );
    }

    let hover_path = if doc.is_diff() {
        "Git diff (read-only)".to_owned()
    } else {
        doc.path
            .as_ref()
            .map_or_else(|| "Not saved yet".to_owned(), |p| crate::projects::tilde(p))
    };
    let response = response.on_hover_text(hover_path);
    let said = if doc.is_dirty() {
        format!("{}, unsaved", doc.title())
    } else {
        doc.title()
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, &said));
    let click = if response.middle_clicked() || (response.clicked() && close_hovered) {
        TabClick::Close
    } else if response.clicked() {
        TabClick::Select
    } else {
        TabClick::None
    };
    (click, response)
}

/// Keep the active tab's change markers (#16, #25) up to date: diff the
/// text against the file at HEAD when either changes.
fn refresh_changes(doc: &mut Doc, git: Option<&crate::git::Repo>) {
    use crate::editor::changes::{self, Hunk};
    use crate::git::Base;
    let (Some(git), Some(path)) = (git, doc.path.clone()) else {
        doc.view.changes.clear();
        return;
    };
    let key = (git.version(), doc.core.buffer.version());
    if doc.changes_key == Some(key) {
        return;
    }
    doc.view.changes = match git.base(&path) {
        // Ask again next frame; keep the old markers meanwhile.
        Base::Loading => return,
        Base::Untracked => Vec::new(),
        Base::New => vec![Hunk {
            new: 0..doc.core.buffer.len_lines(),
            old: 0..0,
            old_text: String::new(),
            old_total: 0,
        }],
        Base::Text(head) => changes::hunks(&head, &doc.text),
    };
    doc.changes_key = Some(key);
}

/// Check a YAML tab (#48): on a thread, a moment after typing stops, and
/// only the newest answer is used. The underline and tooltip come from
/// `view.diagnostics`, the same path gopls' messages take.
fn refresh_yaml(doc: &mut Doc, ctx: &egui::Context) {
    if doc.lang != Lang::Yaml {
        return;
    }
    let now = ctx.input(|i| i.time);
    let version = doc.core.buffer.version();
    if doc.yaml.version != Some(version) {
        // Edited: the old marks may sit on the wrong text now. (The
        // Errors list keeps its entry until the new answer.)
        doc.yaml.version = Some(version);
        doc.yaml.pending = None;
        doc.yaml.findings.clear();
        doc.view.diagnostics.clear();
        doc.yaml.due = Some(if doc.yaml.ran {
            now + YAML_CHECK_DELAY
        } else {
            now
        });
    }
    if let Some(due) = doc.yaml.due {
        if now >= due {
            doc.yaml.due = None;
            doc.yaml.ran = true;
            let text = doc.core.text();
            let (send, receive) = std::sync::mpsc::channel();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(crate::yaml_check::check(&text));
                wake.request_repaint();
            });
            doc.yaml.pending = Some((version, receive));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
        }
    }
    let Some((for_version, receive)) = &doc.yaml.pending else {
        return;
    };
    let Ok(found) = receive.try_recv() else {
        return;
    };
    let current = *for_version == version;
    doc.yaml.pending = None;
    if !current {
        return;
    }
    let rope = doc.core.buffer.rope();
    doc.view.diagnostics.clear();
    doc.yaml.problems.clear();
    doc.yaml.answered = true;
    for f in &found {
        let end = f.end.min(rope.len_chars());
        let mut message = f.message.clone();
        if f.fix.is_some() {
            let key = crate::commands::shortcut_label("Alt+Enter");
            message.push_str(&format!("\n{key} shows a fix."));
        }
        doc.view
            .diagnostics
            .push((f.start.min(end)..end, f.severity, message));
        doc.yaml
            .problems
            .push(crate::yaml_check::project::diagnostic(rope, f));
    }
    doc.yaml.findings = found;
}

/// Keep the active tab's gopls diagnostics as char ranges, converting only
/// when they or the text change.
fn refresh_diagnostics(doc: &mut Doc) {
    // YAML tabs have their own checker (refresh_yaml).
    if doc.lang == Lang::Yaml {
        return;
    }
    let Some((gopls, path)) = doc.view.gopls.clone().zip(doc.path.clone()) else {
        doc.view.diagnostics.clear();
        return;
    };
    let key = (gopls.diagnostics_version(), doc.core.buffer.version());
    if doc.diagnostics_key == Some(key) {
        return;
    }
    doc.diagnostics_key = Some(key);
    let rope = doc.core.buffer.rope();
    doc.view.diagnostics = gopls
        .diagnostics_for(&path)
        .into_iter()
        .map(|d| {
            let start = crate::lsp::offset(rope, d.start.0, d.start.1);
            let end = crate::lsp::offset(rope, d.end.0, d.end.1).max(start);
            (start..end, d.severity, d.message)
        })
        .collect();
}

/// Draw the text; returns what clicks in it asked for.
fn text_area(ui: &mut Ui, doc: &mut Doc, settings: &Settings) -> view::Output {
    let font = TextStyle::Monospace.resolve(ui.style());
    let Doc {
        text,
        lang,
        core,
        view: view_state,
        cursor,
        id,
        revision,
        path,
        indent: doc_indent,
        ..
    } = doc;
    let mut suggestions = settings.suggestions_config();
    // Never for .env files, keys, credentials or our own settings, and
    // never for anything highlighted as an env file (Ackers: "NEVER send
    // a .env file").
    if *lang == Lang::Env || path.as_deref().is_some_and(crate::suggestions::never_send) {
        suggestions.enabled = false;
    }
    view_state.inline.configure(&suggestions);
    if view_state.prompts != settings.ai.prompts {
        view_state.prompts = settings.ai.prompts.clone();
    }
    if view_state.ai_setup.profiles != settings.ai_profiles
        || view_state.ai_setup.default != settings.ai.profile
        || view_state.ai_setup.base != settings.suggestions
    {
        view_state.ai_setup = settings.ai_setup();
    }
    view_state.line_height = settings.editor.line_height;
    view_state.nesting_guides = settings.editor.nesting_guides;
    view_state.markup = crate::editor::markup::Options {
        classes: settings.languages.index_css_classes,
        htmx: settings.languages.htmx_completions,
    };
    // Make needs real tabs before recipe lines, whatever the setting says.
    let makefile = path.as_deref().is_some_and(crate::makefile::is_makefile);
    let (spaces, width) = doc_indent.unwrap_or((
        settings.editor.insert_spaces,
        settings.editor.tab_width.max(1) as usize,
    ));
    core.config = Config {
        tab_width: width,
        insert_spaces: spaces && !makefile,
    };
    let output = view::show(
        ui,
        *id,
        core,
        view_state,
        *lang,
        font,
        settings.editor.wrap_lines,
    );
    if output.changed {
        *text = core.text();
        *revision += 1;
    }
    let (line, col) = core.cursor_line_col();
    *cursor = (line + 1, col + 1);
    output
}

/// "Save changes?" for a tab being closed.
fn confirm_close(ui: &mut Ui, state: &mut EditorState, id: u64) -> Option<EditorAction> {
    let Some(doc) = state.docs.iter().find(|d| d.id == id) else {
        state.confirm_close = None;
        return None;
    };
    let title = doc.title();
    let has_path = doc.path.is_some();
    let mut choice = None;
    crate::panels::dialog::show(ui.ctx(), "confirm_close", 420.0, |ui| {
        use crate::panels::dialog::{self, Button, Tone};
        dialog::header(
            ui,
            dialog::icon::SAVE,
            Tone::Ask,
            format!("Save changes to “{title}”?"),
        );
        dialog::text(ui, "Your changes will be lost if you don’t save them.");
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Save", Button::Main, true).clicked() {
                choice = Some(1);
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                choice = Some(0);
            }
            dialog::aside(ui, |ui| {
                if dialog::button(ui, "Don’t Save", Button::Plain, true).clicked() {
                    choice = Some(2);
                }
            });
        });
    });
    match choice {
        Some(1) => {
            state.confirm_close = None;
            let _ = has_path;
            let action = state.save(id, true);
            // A name to ask for, a clash or an error: stop the queue there.
            if action.is_some() || state.conflict.is_some() || state.error.is_some() {
                state.close_queue.clear();
            } else {
                state.ask_next_close();
            }
            return action;
        }
        Some(2) => {
            state.confirm_close = None;
            state.close(id);
            state.ask_next_close();
        }
        Some(_) => {
            state.confirm_close = None;
            state.close_queue.clear();
        }
        None => {}
    }
    None
}

fn empty_hints(ui: &mut Ui) {
    let line_height = 28.0;
    let size = egui::vec2(300.0, line_height * HINTS.len() as f32);
    let rect = egui::Rect::from_center_size(ui.max_rect().center(), size);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            for (label, keys) in HINTS {
                ui.horizontal(|ui| {
                    ui.set_min_height(line_height);
                    ui.label(
                        RichText::new(label)
                            .font(theme::interface_font(1.0))
                            .color(theme::c().text_dim),
                    );
                    if !keys.is_empty() {
                        ui.label(
                            RichText::new(keys)
                                .font(theme::interface_font(1.0))
                                .color(theme::c().text),
                        );
                    }
                });
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_unsaved_changes_and_saves() {
        let dir = std::env::temp_dir().join(format!("acky-editor-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("main.go");
        fs::write(&file, "package main\n").unwrap();

        let mut state = EditorState::default();
        state.open(&file);
        state.open(&file); // second open just switches
        assert_eq!(state.docs.len(), 1);
        assert_eq!(state.docs[0].lang, Lang::Go);
        assert!(!state.any_dirty());

        state.docs[0].text.push_str("func main() {}\n");
        assert!(state.any_dirty());
        assert_eq!(state.save_active(), None);
        assert!(!state.any_dirty());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\nfunc main() {}\n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_untitled_as_markdown_selects_the_language() {
        let file = temp_file("markdown", "").with_file_name("notes.md");
        let mut state = EditorState::default();
        state.new_buffer();
        let doc = &mut state.docs[0];
        doc.text = "# Notes".into();
        doc.write(Some(file.clone())).unwrap();
        assert_eq!(doc.lang.name(), "Markdown");
        assert!(!doc.is_dirty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "# Notes");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn closing_dirty_doc_asks_first() {
        let mut state = EditorState::default();
        state.new_buffer();
        let id = state.docs[0].id;
        state.docs[0].text = "x".into();
        state.request_close(id);
        assert_eq!(state.confirm_close, Some(id));
        assert_eq!(state.docs.len(), 1);
        assert_eq!(
            state.save_active(),
            Some(EditorAction::SaveAs { id, close: false })
        );
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_lock_makes_a_file_read_only_and_writable_again() {
        let file = temp_file("lock", "package main\n");
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        let mut state = EditorState::default();
        state.open(&file);
        assert!(state.toggle_read_only());
        assert!(
            state.docs[0].read_only,
            "at once, not at the next disk check"
        );
        assert_eq!(mode(&file), 0o444, "no one can write it");
        assert!(state.toggle_read_only());
        assert!(!state.docs[0].read_only);
        assert_eq!(mode(&file), 0o644, "you can write it again, as before");
        assert_eq!(state.error, None);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn locking_saves_unsaved_changes_first() {
        let file = temp_file("lock-save", "package main\n");
        let mut state = EditorState::default();
        state.open(&file);
        state.docs[0].text.push_str("// kept\n");
        assert!(state.toggle_read_only());
        assert!(!state.any_dirty());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\n// kept\n"
        );
        assert!(state.docs[0].read_only);
        state.toggle_read_only();
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_lock_that_fails_says_why_and_changes_nothing() {
        let file = temp_file("lock-gone", "package main\n");
        let mut state = EditorState::default();
        state.open(&file);
        fs::remove_file(&file).unwrap();
        assert!(!state.toggle_read_only());
        assert!(!state.docs[0].read_only);
        let error = state.error.clone().unwrap_or_default();
        assert!(
            error.starts_with("Couldn't make main.go read-only:"),
            "{error}"
        );
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_untitled_file_has_no_lock() {
        let mut state = EditorState::default();
        state.new_buffer();
        assert!(!state.toggle_read_only());
        assert_eq!(state.error, None);
    }

    fn temp_file(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("acky-disk-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("main.go");
        fs::write(&file, text).unwrap();
        file
    }

    #[test]
    fn clean_tab_reloads_when_file_changes() {
        let file = temp_file("clean", "package main\n");
        let mut state = EditorState::default();
        state.open(&file);
        fs::write(&file, "package main // from git checkout\n").unwrap();
        assert!(state.check_disk());
        assert_eq!(state.docs[0].text, "package main // from git checkout\n");
        assert!(!state.docs[0].is_dirty());
        assert_eq!(state.docs[0].external, None);
        assert!(!state.check_disk(), "nothing new the second time");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    /// #39: saving replaces the file whole, so a crash part-way can't leave
    /// it empty. Something that opened it before the save still reads the
    /// old text, which writing into the file would change under it.
    #[test]
    fn saving_replaces_the_file_whole_instead_of_writing_into_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.go");
        fs::write(&file, "package main\n").unwrap();
        let mut reader = fs::File::open(&file).unwrap();

        let mut state = EditorState::default();
        state.open(&file);
        state.docs[0].text.push_str("func main() {}\n");
        assert_eq!(state.save_active(), None);

        let mut seen = String::new();
        std::io::Read::read_to_string(&mut reader, &mut seen).unwrap();
        assert_eq!(seen, "package main\n");
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\nfunc main() {}\n"
        );
        assert!(!state.any_dirty());
    }

    #[test]
    fn save_refuses_to_overwrite_outside_change() {
        let file = temp_file("dirty", "package main\n");
        let mut state = EditorState::default();
        state.open(&file);
        state.docs[0].text.push_str("// my edit\n");
        fs::write(&file, "package main\n// gofmt was here\n").unwrap();

        // Noticed while open: bar, no reload.
        assert!(state.check_disk());
        assert_eq!(state.docs[0].external, Some(External::Changed));
        assert!(state.docs[0].text.contains("my edit"));

        // ⌘S does not write; it asks.
        assert_eq!(state.save_active(), None);
        let id = state.docs[0].id;
        assert_eq!(state.conflict, Some((id, false)));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\n// gofmt was here\n"
        );

        // Save All refuses too.
        assert!(!state.save_all());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\n// gofmt was here\n"
        );

        // "Overwrite" writes on purpose.
        state.docs[0].write(None).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\n// my edit\n"
        );
        assert_eq!(state.docs[0].external, None);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn keep_mine_then_save_overwrites_without_asking() {
        let file = temp_file("keep", "a\n");
        let mut state = EditorState::default();
        state.open(&file);
        state.docs[0].text = "mine\n".into();
        fs::write(&file, "theirs, longer\n").unwrap();
        state.check_disk();
        state.docs[0].keep_mine();
        assert_eq!(state.save_active(), None);
        assert_eq!(state.conflict, None);
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine\n");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn reload_drops_edits() {
        let file = temp_file("reload", "old\n");
        let mut state = EditorState::default();
        state.open(&file);
        state.docs[0].text = "edited\n".into();
        fs::write(&file, "new on disk\n").unwrap();
        state.docs[0].reload().unwrap();
        assert_eq!(state.docs[0].text, "new on disk\n");
        assert!(!state.docs[0].is_dirty());
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn deleted_file_is_marked_and_save_recreates_it() {
        let file = temp_file("deleted", "package main\n");
        let mut state = EditorState::default();
        state.open(&file);
        fs::remove_file(&file).unwrap();
        assert!(state.check_disk());
        assert_eq!(state.docs[0].external, Some(External::Deleted));
        assert_eq!(state.docs[0].text, "package main\n", "text kept");
        assert_eq!(state.save_active(), None);
        assert_eq!(state.conflict, None);
        assert_eq!(fs::read_to_string(&file).unwrap(), "package main\n");
        assert_eq!(state.docs[0].external, None);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn rejects_binary_files() {
        let file = std::env::temp_dir().join(format!("acky-bin-{}", std::process::id()));
        fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_text(&file).is_err());
        fs::remove_file(&file).unwrap();
    }
}
