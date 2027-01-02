//! Git from the workspace: branches, commit, stash, update, push, merge,
//! rollback and pull requests, and the overlays that ask about them.
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;

impl Workspace {
    /// The branch popup and what git did (#14). Returns a command the
    /// popup picked (Commit…, Push…, Update Project…).
    pub(super) fn branches(&mut self, ctx: &egui::Context) -> Option<Cmd> {
        use crate::panels::branches::{self, Pick, Prompt};
        let list = self.git.branches();
        let recent = self.git.recent();
        let busy = self.git.busy();
        self.branch_popup.error = self.git.branches_error();
        match branches::show(
            ctx,
            &mut self.branch_popup,
            list.as_ref().map(|l| l.as_slice()),
            self.git.version(),
            &recent,
            busy.as_ref(),
        ) {
            Some(Pick::Compare(left, right)) => self.editor.open_diff(
                crate::panels::diff::Viewer::open(&self.git, left, right, None),
            ),
            Some(Pick::Command(cmd)) => return Some(cmd),
            Some(Pick::Run(action)) => {
                if let Err(why) = self.git.run(action) {
                    self.notices.error("Git is busy", why);
                }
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
        // Stopped with conflicts (a merge, rebase or update): show them,
        // also when only putting the uncommitted changes back clashed
        // after an update (#163), which isn't a merge.
        let stash_conflicts = matches!(
            outcome.action,
            Git::StashApply { .. } | Git::Update { .. } | Git::Sync { .. } | Git::Pull(_)
        ) && self.git.changes().is_some_and(|changes| {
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
                    Git::Sync { paths, .. } if paths.is_empty() => {
                        "Synced: updated and pushed".to_owned()
                    }
                    Git::Sync { .. } => {
                        self.commit.committed();
                        "Synced: committed, updated and pushed".to_owned()
                    }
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
                // A copy of the uncommitted changes stayed in the stash:
                // offer to drop it once they're resolved (#163).
                if let Some(rest) = e.split(crate::git::work::AUTOSTASH_KEPT).nth(1)
                    && let Some(hash) = rest.trim_start().strip_prefix('(')
                    && let Some((hash, _)) = hash.split_once(')')
                {
                    self.commit.saved_copy = Some(hash.to_owned());
                }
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
                // The upstream was rewritten or deleted on the remote
                // (#164): ask how to go on, rather than undo their change.
                let push = matches!(
                    &outcome.action,
                    Git::Sync { .. } | Git::Resume { push: true, .. }
                );
                let asks =
                    e.contains(crate::git::work::REWRITTEN) || e.contains(crate::git::work::GONE);
                if asks && e.starts_with("Committed, but") {
                    self.commit.committed();
                }
                if e.contains(crate::git::work::REWRITTEN) {
                    let why = e.trim_start_matches("Committed, but the sync stopped:\n");
                    self.branch_popup.prompt = Some(Prompt::Rewritten {
                        why: why.to_owned(),
                        push,
                    });
                    return None;
                }
                if e.contains(crate::git::work::GONE)
                    && let Some(branch) = self.git.branch()
                {
                    let why = e.trim_start_matches("Committed, but the sync stopped:\n");
                    let merged_into = why
                        .lines()
                        .find_map(|l| l.strip_prefix(crate::git::work::MERGED_INTO))
                        .map(|d| d.trim_end_matches('.').to_owned());
                    self.branch_popup.prompt = Some(Prompt::Gone {
                        branch,
                        why: why.to_owned(),
                        merged_into,
                    });
                    return None;
                }
                // Checking out would leave a detached HEAD's commits on no
                // branch (#167): ask.
                if let Git::Checkout(target) = &outcome.action
                    && e.contains(crate::git::LEAVES_COMMITS)
                {
                    self.branch_popup.prompt = Some(Prompt::LeaveCommits {
                        target: target.clone(),
                        why: e.clone(),
                    });
                    return None;
                }
                // A commit that pushed (or synced) but failed to push
                // still committed.
                if matches!(
                    &outcome.action,
                    Git::Commit { push: true, .. } | Git::Sync { .. }
                ) && e.starts_with("Committed, but")
                {
                    self.commit.committed();
                }
                // Git's own words, when the message was made shorter.
                if let Some(raw) = &outcome.raw {
                    activity::add_with_detail(
                        Kind::Git,
                        activity::Tone::Plain,
                        format!("{title}: git's full output"),
                        raw.clone(),
                    );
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

    /// Commit the ticked files (#15): save edited files first, so git
    /// commits what's on screen.
    pub(super) fn start_commit(&mut self, push: bool) {
        // What's ticked, including files only edited in the editor (which
        // drop out of the list once saved), then save.
        let changes = self.changes().unwrap_or_default();
        let paths = self.commit.selection(&changes);
        if let Err(e) = self.editor.save_files() {
            self.notices
                .error("Couldn't save files before committing", e);
            return;
        }
        let commit = crate::git::Action::Commit {
            message: self.commit.message.trim().to_owned(),
            paths,
            amend: self.commit.amend,
            push,
        };
        if let Err(why) = self.git.run(commit) {
            self.notices.error("Git is busy", why);
        }
    }

    /// Sync (#144): commit what's ticked in the Commit tool (if anything),
    /// bring in the remote's commits and push, in one go. Ticked changes
    /// with no message open the Commit tool for one instead.
    pub(super) fn start_sync(&mut self, rebase: bool) {
        let Some(changes) = self.changes() else {
            self.layout.side = Some(SideTool::Commit);
            self.git.load_status();
            // Git can't list them (#161): say why, not "in a moment".
            let why = self.git.status_error().or(self.git.damaged());
            let why =
                why.unwrap_or_else(|| "Still reading the changes: Sync again in a moment.".into());
            self.notices.error("Can't sync", why);
            return;
        };
        // Ticks as the Commit tool would show them, if it hasn't yet.
        self.commit.sync(&changes);
        let paths = self.commit.selection(&changes);
        let message = self.commit.message.trim().to_owned();
        let why = if paths.is_empty() {
            None
        } else if self.commit.amend {
            Some("Untick Amend: Sync makes a new commit, and never rewrites one.")
        } else if message.is_empty() {
            Some("Write a commit message for the ticked files, then Sync again.")
        } else {
            None
        };
        if let Some(why) = why {
            self.layout.side = Some(SideTool::Commit);
            self.commit.tab = crate::panels::commit::Tab::Commit;
            self.commit.focus_message = true;
            self.notices.error("Can't sync yet", why);
            return;
        }
        if let Err(e) = self.editor.save_files() {
            self.notices.error("Couldn't save files before syncing", e);
            return;
        }
        let sync = crate::git::Action::Sync {
            message,
            paths,
            rebase,
        };
        if let Err(why) = self.git.run(sync) {
            self.notices.error("Git is busy", why);
        }
    }

    /// Make, apply or drop a stash (#65). Open files are saved first, so
    /// what's on screen is what's stashed, or what git won't overwrite.
    pub(super) fn start_stash(&mut self, action: crate::git::Action) {
        let drop = matches!(action, crate::git::Action::StashDrop { .. });
        if !drop && let Err(e) = self.editor.save_files() {
            self.notices.error("Couldn't save files first", e);
            return;
        }
        if let Err(why) = self.git.run(action) {
            self.notices.error("Git is busy", why);
        }
    }

    /// Update Project (#15): save, then stash, pull and restore.
    pub(super) fn start_update(&mut self, rebase: bool) {
        if let Err(e) = self.editor.save_files() {
            self.notices.error("Couldn't save files before updating", e);
            return;
        }
        if let Err(why) = self.git.run(crate::git::Action::Update { rebase }) {
            self.notices.error("Git is busy", why);
        }
    }

    /// Open the Push dialog for the current branch (#15).
    pub(super) fn open_push(&mut self) {
        self.commit.push = Some(crate::panels::commit::PushDialog::open(&self.git));
    }

    /// The changed files for the Commit tool: git's list plus files with
    /// unsaved edits (they're saved when you commit, as in GoLand).
    pub(super) fn changes(&self) -> Option<Vec<crate::git::work::Change>> {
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
    pub(super) fn open_merge(&mut self, path: &Path) {
        let top = self.git.top().unwrap_or_else(|| self.project.path.clone());
        let sides = crate::git::conflict::sides(&top);
        match crate::panels::merge::MergeTool::open(path, sides) {
            Ok(m) => self.merge = Some(m),
            Err(e) => self.notices.error("Can't resolve this file", e),
        }
    }

    /// Files went back to how they are at HEAD (#66): their tabs take that
    /// as one edit, unsaved changes and all, so ⌘Z can bring it back.
    pub(super) fn rolled_back(&mut self, files: &[crate::git::rollback::Item]) {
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
    pub(super) fn pull_request_overlays(
        &mut self,
        ctx: &egui::Context,
        github: &mut crate::settings::GitHub,
    ) {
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
        // A merge or close changes the status bar's count.
        self.github_counts.refresh();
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
    pub(super) fn project_git(&mut self, ctx: &egui::Context) {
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
            Some(Answer::Run(action)) => match self.git.run(action) {
                Ok(()) => {
                    self.rolling_back = true;
                    self.rollback = None;
                }
                Err(why) => self.notices.error("Git is busy", why),
            },
            Some(Answer::Cancel) => self.rollback = None,
            Some(Answer::Nothing(why)) => {
                self.notices.error("Nothing was rolled back", why);
                self.rollback = None;
            }
            None => {}
        }
    }

    /// The resolver, the Push dialog, Rollback and the notifications.
    pub(super) fn git_overlays(&mut self, ctx: &egui::Context) {
        self.project_git(ctx);
        if let Some(m) = &mut self.merge {
            use crate::panels::merge::{self, MergePick};
            match merge::show(ctx, m) {
                Some(MergePick::Apply(content)) => {
                    let path = m.path.clone();
                    // Refused, the merge stays open: the resolution isn't lost.
                    match self.git.run(crate::git::Action::Resolve { path, content }) {
                        Ok(()) => self.merge = None,
                        Err(why) => self.notices.error("Git is busy", why),
                    }
                }
                Some(MergePick::Cancel) => self.merge = None,
                None => {}
            }
        }
        if let Some(dialog) = &mut self.commit.push {
            let (action, open) = crate::panels::commit::push_dialog(ctx, dialog);
            if let Some(action) = action
                && let Err(why) = self.git.run(action)
            {
                self.notices.error("Git is busy", why);
            }
            if !open {
                self.commit.push = None;
            }
        }
    }
}
