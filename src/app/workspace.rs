//! The workspace's own upkeep: its session, bookmarks and gopls, problems, file
//! operations and watching the disk.
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;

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
pub(super) const DISK_CHECK_SECS: f64 = 2.0;

impl Workspace {
    /// Tabs, positions and panels as they are now (#50).
    pub(super) fn session(&self) -> crate::session::Session {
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
    pub(super) fn restore_session(&mut self) {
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
    pub(super) fn save_session(&mut self, now: f64, force: bool) {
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
    pub(super) fn sync_bookmarks(&mut self) {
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
    pub(super) fn sync_gopls(
        &mut self,
        ctx: &egui::Context,
        languages: &crate::settings::Languages,
    ) {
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

    /// Open what a bookmark, a link or the Project tree leads to, or say
    /// why not.
    /// Note the file showing in Back and Forward's history (#75). True
    /// when it's a new step.
    pub(super) fn note_shown(&mut self) -> bool {
        let Some(doc) = self.editor.active_doc() else {
            return false;
        };
        let Some(path) = &doc.path else {
            return false;
        };
        self.history.showing(path, doc.cursor.0.saturating_sub(1))
    }

    /// Where Back would go (#75): a file still open.
    pub(super) fn back(&self) -> Option<&crate::history::Step> {
        self.history.peek_back(|p| self.editor.is_open(p))
    }

    /// Where Forward would go.
    pub(super) fn forward(&self) -> Option<&crate::history::Step> {
        self.history.peek_forward(|p| self.editor.is_open(p))
    }

    pub(super) fn go(&mut self, nav: bookmarks::Nav, focus: bool) {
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

    pub(super) fn apply_file_operation(
        &mut self,
        op: &crate::file_ops::Operation,
    ) -> std::io::Result<()> {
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
                self.history.moved(from, to);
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
    pub(super) fn watch_disk(&mut self, ctx: &egui::Context) {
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
