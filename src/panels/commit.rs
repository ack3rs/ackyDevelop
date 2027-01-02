//! The Commit tool (#15), GoLand's non-modal commit: the left strip's
//! Commit tool (⌘0, or ⌘K to start a commit).
//!
//! Changed files with tick boxes (changes ticked, new files not, until you
//! say otherwise), a message box with recent messages, Amend, and Commit /
//! Commit and Push, and Sync in the header (#144). What's ticked is committed as it is on disk, whatever
//! is staged (see `git::work::commit`). Clicking a file opens it;
//! double-clicking shows its diff. Conflicted files are listed for #17.
//!
//! The Push dialog (⇧⌘K) lists the commits a push would send, with their
//! files, and offers set upstream (a new branch) and force-with-lease.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{Key, RichText, TextEdit, Ui};
use egui_phosphor::regular as icon;

use super::diff::Load;
use super::side_panel::{empty, header};
use super::stash::StashPanel;
use crate::git::work::{Change, Outgoing, Status};
use crate::git::{Action, Repo};
use crate::{theme, widgets};

/// What the Commit tool asks the app to do.
#[derive(Debug, PartialEq, Eq)]
pub enum CommitAction {
    /// Commit the ticked files (and push if asked).
    Commit {
        push: bool,
    },
    Open(PathBuf),
    Diff(PathBuf),
    Update,
    Push,
    /// Commit what's ticked (with the message), update and push (#144).
    Sync,
    /// Open the conflict resolver for a file (#17).
    Resolve(PathBuf),
    /// Finish or give up the merge/rebase in progress (#17).
    Continue,
    Abort,
    /// Make, apply or drop a stash (#65).
    Stash(Action),
    /// Make a branch at HEAD (on a detached HEAD, #167).
    NewBranch,
    /// Show a file (relative to the repository) in two commits.
    Compare {
        left: String,
        right: String,
        path: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Commit,
    Stash,
}

#[derive(Default)]
pub struct CommitPanel {
    pub tab: Tab,
    pub stash: StashPanel,
    /// Ticked paths.
    pub ticked: HashSet<PathBuf>,
    /// Paths listed before (new ones get their default tick).
    seen: HashSet<PathBuf>,
    pub message: String,
    pub amend: bool,
    /// Recent messages, newest first (`.acky/cache/commit.toml`).
    recent: Vec<String>,
    root: Option<PathBuf>,
    /// Put the cursor in the message box next frame.
    pub focus_message: bool,
    /// The last commit's message, loading for Amend.
    last_message: Option<Load<String>>,
    /// The Push dialog, when open.
    pub push: Option<PushDialog>,
    /// A stash holding a copy of uncommitted changes an update couldn't
    /// put back cleanly (#163): offered for dropping once resolved.
    pub saved_copy: Option<String>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    #[serde(default)]
    recent: Vec<String>,
}

const SAVED: &str = "commit.toml";
const RECENT: usize = 15;

impl CommitPanel {
    /// Load the recent messages for this project (once).
    pub fn set_root(&mut self, root: &Path) {
        if self.root.as_deref() == Some(root) {
            return;
        }
        self.root = Some(root.to_path_buf());
        self.recent = std::fs::read_to_string(crate::project_dir::cache_path(root, SAVED))
            .ok()
            .and_then(|t| toml::from_str::<Saved>(&t).ok())
            .map(|s| s.recent)
            .unwrap_or_default();
    }

    /// Bring the tick boxes in line with the changes: new tracked changes
    /// are ticked, new untracked files aren't, files no longer changed are
    /// forgotten.
    pub fn sync(&mut self, changes: &[Change]) {
        let now: HashSet<PathBuf> = changes.iter().map(|c| c.path.clone()).collect();
        for c in changes {
            if self.seen.insert(c.path.clone())
                && !matches!(c.status, Status::Untracked | Status::Conflicted)
            {
                self.ticked.insert(c.path.clone());
            }
        }
        self.ticked.retain(|p| now.contains(p));
        self.seen.retain(|p| now.contains(p));
    }

    /// The ticked paths among the current changes, in order.
    pub fn selection(&self, changes: &[Change]) -> Vec<PathBuf> {
        changes
            .iter()
            .filter(|c| self.ticked.contains(&c.path))
            .map(|c| c.path.clone())
            .collect()
    }

    /// The commit went in: remember the message, start afresh.
    pub fn committed(&mut self) {
        let message = self.message.trim().to_owned();
        if !message.is_empty() {
            self.recent.retain(|m| m != &message);
            self.recent.insert(0, message);
            self.recent.truncate(RECENT);
            if let Some(root) = &self.root {
                let saved = Saved {
                    recent: self.recent.clone(),
                };
                if let (Ok(file), Ok(text)) = (
                    crate::project_dir::cache_file(root, SAVED),
                    toml::to_string(&saved),
                ) {
                    let _ = crate::project_dir::write_atomic(&file, &text);
                }
            }
        }
        self.message.clear();
        self.amend = false;
    }

    pub fn can_commit(&self, changes: &[Change]) -> bool {
        !self.message.trim().is_empty() && (self.amend || !self.selection(changes).is_empty())
    }
}

pub(crate) fn status_colour(s: Status, c: &theme::Colours) -> egui::Color32 {
    match s {
        Status::Modified => c.cyan,
        Status::Added | Status::Untracked => c.green,
        Status::Deleted => c.text_dim,
        Status::Renamed => c.purple,
        Status::Conflicted => c.red,
    }
}

/// Draw the Commit tool.
pub fn show(
    ui: &mut Ui,
    p: &mut CommitPanel,
    repo: &Repo,
    changes: Option<&[Change]>,
    unsaved: &[PathBuf],
    root: &Path,
    busy: bool,
) -> Option<CommitAction> {
    let c = theme::c();
    let mut action = None;
    header(ui, |ui| {
        for (tab, label) in [(Tab::Commit, "Commit"), (Tab::Stash, "Stash")] {
            if widgets::pill(ui, label, p.tab == tab).clicked() {
                p.tab = tab;
                p.stash.reload = true;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let sync = "Sync (⌥⌘K): commit what's ticked, update and push";
            if widgets::icon_button(ui, icon::ARROWS_DOWN_UP, false, sync).clicked() {
                action = Some(CommitAction::Sync);
            }
            if widgets::icon_button(ui, icon::UPLOAD_SIMPLE, false, "Push… (⇧⌘K)").clicked() {
                action = Some(CommitAction::Push);
            }
            if widgets::icon_button(ui, icon::DOWNLOAD_SIMPLE, false, "Update Project").clicked() {
                action = Some(CommitAction::Update);
            }
            if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Refresh").clicked() {
                repo.load_status();
                p.stash.reload = true;
            }
        });
    });
    let Some(changes) = changes else {
        // Git's own message when it can't read the repository (#161),
        // never a spinner that never ends.
        if let Some(why) = repo.damaged().or_else(|| repo.status_error()) {
            ui.add_space(8.0);
            ui.label(RichText::new("Git can't read this repository").strong());
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(why).color(theme::c().red)).wrap());
        } else if repo.is_repo() == Some(false) {
            empty(ui, "Not a Git repository");
        } else {
            ui.add(egui::Spinner::new());
        }
        return action;
    };
    p.sync(changes);
    if p.tab == Tab::Stash {
        return super::stash::show(ui, &mut p.stash, repo, changes, unsaved, busy).or(action);
    }
    // Trouble git's status doesn't show, such as a broken submodule (#173).
    if let Some(why) = repo.status_error() {
        ui.add(egui::Label::new(RichText::new(why).color(theme::c().red)).wrap());
        ui.add_space(4.0);
    }
    // A merge or rebase in progress (#17): finish it or give it up.
    if let Some(op) = repo.operation() {
        let remaining = changes
            .iter()
            .filter(|c| c.status == Status::Conflicted)
            .count();
        egui::Frame::new()
            .fill(c.orange.gamma_multiply(0.12))
            .corner_radius(4)
            .inner_margin(6)
            .show(ui, |ui| {
                let stale = repo.stale_operation();
                ui.label(crate::theme::title(if stale {
                    format!("An unfinished {} was left behind", op.name())
                } else {
                    format!("A {} is in progress", op.name())
                }));
                if stale {
                    ui.label(widgets::dim(
                        "Git's record of it is incomplete (after a crash?). Abort clears it without touching your files.",
                    ));
                } else if remaining > 0 {
                    ui.label(widgets::dim(format!(
                        "{remaining} file{} still in conflict",
                        if remaining == 1 { "" } else { "s" }
                    )));
                } else {
                    ui.label(widgets::dim("No conflicts left."));
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            remaining == 0 && !busy && !stale,
                            egui::Button::new(format!("Continue {}", op.name())),
                        )
                        .on_disabled_hover_text("Resolve every conflict first")
                        .clicked()
                    {
                        action = Some(CommitAction::Continue);
                    }
                    if ui.add_enabled(!busy, egui::Button::new("Abort")).clicked() {
                        action = Some(CommitAction::Abort);
                    }
                });
            });
    }

    // An update's copy of the uncommitted changes, once they're resolved.
    if let Some(hash) = p.saved_copy.clone()
        && !changes.iter().any(|c| c.status == Status::Conflicted)
    {
        egui::Frame::new()
            .fill(c.accent.gamma_multiply(0.12))
            .corner_radius(4)
            .inner_margin(6)
            .show(ui, |ui| {
                ui.label(widgets::dim(
                    "Resolved. The copy of your changes saved before the update is still in the stash.",
                ));
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new("Drop the Copy")).clicked() {
                        action = Some(CommitAction::Stash(Action::StashDrop { hash }));
                        p.saved_copy = None;
                    }
                    if ui.button("Keep It").clicked() {
                        p.saved_copy = None;
                    }
                });
            });
    }

    // The list fills the space above the message box.
    let bottom_h = 190.0;
    let list_h = (ui.available_height() - bottom_h).max(80.0);
    egui::ScrollArea::vertical()
        .id_salt("commit_changes")
        .max_height(list_h)
        .min_scrolled_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if changes.is_empty() {
                ui.add_space(8.0);
                ui.label(widgets::dim("No local changes"));
                return;
            }
            fn group(c: &Change) -> &'static str {
                match c.status {
                    Status::Conflicted => "Merge Conflicts",
                    Status::Untracked => "Unversioned Files",
                    _ => "Changes",
                }
            }
            for title in ["Merge Conflicts", "Changes", "Unversioned Files"] {
                let files: Vec<&Change> = changes.iter().filter(|c| group(c) == title).collect();
                if files.is_empty() {
                    continue;
                }
                let conflicts = title == "Merge Conflicts";
                ui.horizontal(|ui| {
                    if conflicts {
                        ui.label(RichText::new(icon::WARNING).color(c.red));
                    } else {
                        let all = files.iter().all(|f| p.ticked.contains(&f.path));
                        let mut on = all;
                        let any = files.iter().any(|f| p.ticked.contains(&f.path));
                        let response = widgets::checkbox(
                            ui,
                            egui::Checkbox::new(&mut on, "").indeterminate(any && !all),
                        )
                        .on_hover_text(if all {
                            "Untick all"
                        } else {
                            "Tick all"
                        });
                        if response.changed() {
                            for f in &files {
                                if on {
                                    p.ticked.insert(f.path.clone());
                                } else {
                                    p.ticked.remove(&f.path);
                                }
                            }
                        }
                    }
                    ui.label(crate::theme::title(title).color(c.project_text));
                    ui.label(widgets::dim(format!(
                        "{} file{}",
                        files.len(),
                        if files.len() == 1 { "" } else { "s" }
                    )));
                });
                if conflicts {
                    ui.label(widgets::dim(
                        "Click one to resolve it: theirs | result | yours.",
                    ));
                }
                for f in files {
                    let rel = f.path.strip_prefix(root).unwrap_or(&f.path);
                    let name = rel
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let dir = rel
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        if !conflicts {
                            let mut on = p.ticked.contains(&f.path);
                            if widgets::checkbox(ui, egui::Checkbox::new(&mut on, "")).changed() {
                                if on {
                                    p.ticked.insert(f.path.clone());
                                } else {
                                    p.ticked.remove(&f.path);
                                }
                            }
                        }
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        crate::file_icons::paint(
                            ui.painter(),
                            rect.center(),
                            13.0,
                            crate::file_icons::for_file(&name),
                        );
                        let colour = status_colour(f.status, &c);
                        let mut label = RichText::new(&name).color(colour);
                        if f.status == Status::Deleted {
                            label = label.strikethrough();
                        }
                        let row = ui
                            .add(egui::Label::new(label).sense(egui::Sense::click()))
                            .on_hover_text(format!(
                                "{}{}{}",
                                rel.display(),
                                if f.staged { " · staged" } else { "" },
                                if f.staged && f.unstaged {
                                    " (and more since)"
                                } else {
                                    ""
                                }
                            ));
                        ui.label(widgets::dim(dir));
                        if conflicts {
                            if ui.small_button("Resolve…").clicked() || row.clicked() {
                                action = Some(CommitAction::Resolve(f.path.clone()));
                            }
                        } else if row.double_clicked() {
                            action = Some(CommitAction::Diff(f.path.clone()));
                        } else if row.clicked() && f.status != Status::Deleted {
                            action = Some(CommitAction::Open(f.path.clone()));
                        }
                        row.context_menu(|ui| {
                            if ui.button("Show Diff").clicked() {
                                action = Some(CommitAction::Diff(f.path.clone()));
                                ui.close();
                            }
                            if f.status != Status::Deleted && ui.button("Open").clicked() {
                                action = Some(CommitAction::Open(f.path.clone()));
                                ui.close();
                            }
                        });
                    });
                }
                ui.add_space(4.0);
            }
        });

    // Amend fills in the last message.
    if let Some(load) = &mut p.last_message {
        load.poll();
        match load {
            Load::Ready(m) => {
                if p.message.trim().is_empty() {
                    p.message = std::mem::take(m);
                }
                p.last_message = None;
            }
            Load::Error(_) => p.last_message = None,
            Load::Waiting(_) => {}
        }
    }
    ui.separator();
    ui.horizontal(|ui| {
        if widgets::checkbox(ui, egui::Checkbox::new(&mut p.amend, "Amend"))
            .on_hover_text("Rewrite the last commit (with no files ticked: just its message)")
            .changed()
            && p.amend
            && p.message.trim().is_empty()
        {
            p.last_message = Some(Load::Waiting(repo.read(crate::git::work::last_message)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(!p.recent.is_empty(), |ui| {
                ui.menu_button(icon::CLOCK_COUNTER_CLOCKWISE, |ui| {
                    ui.set_max_width(360.0);
                    for m in p.recent.clone() {
                        let first = m.lines().next().unwrap_or_default().to_owned();
                        if ui.button(first).on_hover_text(&m).clicked() {
                            p.message = m;
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Recent messages");
            });
        });
    });
    // On a detached HEAD, commits belong to no branch (#167).
    if repo.detached() {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Not on a branch: commits here aren't kept by any branch.")
                    .color(theme::c().orange),
            );
            if ui.small_button("Create Branch…").clicked() {
                action = Some(CommitAction::NewBranch);
            }
        });
    }
    let field = ui.add(
        TextEdit::multiline(&mut p.message)
            .id_salt("commit_message")
            .hint_text("Commit message")
            .desired_rows(5)
            .desired_width(f32::INFINITY),
    );
    if std::mem::take(&mut p.focus_message) {
        field.request_focus();
    }
    let can = !busy && p.can_commit(changes);
    let shortcut =
        field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                can,
                egui::Button::new(if p.amend {
                    "Amend Commit"
                } else if repo.operation() == Some(crate::git::conflict::Operation::Merge) {
                    // The merge, whole, with the message (#166).
                    "Commit Merge"
                } else {
                    "Commit"
                }),
            )
            .on_hover_text("⌘Enter")
            .clicked()
            || (shortcut && can)
        {
            action = Some(CommitAction::Commit { push: false });
        }
        if ui
            .add_enabled(can, egui::Button::new("Commit and Push"))
            .clicked()
        {
            action = Some(CommitAction::Commit { push: true });
        }
        if busy {
            ui.add(egui::Spinner::new().size(12.0));
        }
    });
    action
}

/// The Push dialog's state.
pub struct PushDialog {
    pub outgoing: Load<Outgoing>,
    pub force_with_lease: bool,
    /// Set the upstream (ticked for a branch that has none).
    pub set_upstream: Option<bool>,
}

impl PushDialog {
    pub fn open(repo: &Repo) -> Self {
        Self {
            outgoing: Load::Waiting(repo.read(crate::git::work::outgoing_current)),
            force_with_lease: false,
            set_upstream: None,
        }
    }
}

/// Draw the Push dialog. Returns the push to run (and closes), or whether
/// it's still open.
pub fn push_dialog(ctx: &egui::Context, d: &mut PushDialog) -> (Option<Action>, bool) {
    let c = theme::c();
    d.outgoing.poll();
    let mut action = None;
    let mut open = true;
    let modal = super::dialog::show(ctx, "push_dialog", 560.0, |ui| {
        use super::dialog::{self, Button, Tone};
        match &d.outgoing {
            Load::Waiting(_) => {
                dialog::header(ui, dialog::icon::PUSH, Tone::Ask, "Push");
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new());
                    ui.label("Finding outgoing commits…");
                });
            }
            Load::Error(e) => {
                dialog::header(ui, dialog::icon::PUSH, Tone::Danger, "Can't push");
                ui.label(RichText::new(e).color(c.red));
            }
            Load::Ready(out) => {
                let target = match &out.upstream {
                    Some(up) => up.clone(),
                    None => format!("{}/{} (new)", out.remote, out.branch),
                };
                let tone = if d.force_with_lease {
                    Tone::Danger
                } else {
                    Tone::Ask
                };
                dialog::header(
                    ui,
                    dialog::icon::PUSH,
                    tone,
                    format!("Push {} → {target}", out.branch),
                );
                if out.commits.is_empty() {
                    dialog::note(
                        ui,
                        egui_phosphor::regular::CHECK,
                        "Nothing to push: the remote has every commit.",
                    );
                } else {
                    let n = out.commits.len();
                    dialog::caption(ui, &format!("{n} commit{}", if n == 1 { "" } else { "s" }));
                }
                if !out.commits.is_empty() {
                    dialog::well(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("push_commits")
                            .max_height(300.0)
                            .show(ui, |ui| {
                                for commit in &out.commits {
                                    egui::CollapsingHeader::new(RichText::new(format!(
                                        "{}  {}",
                                        commit.short, commit.subject
                                    )))
                                    .id_salt(("push_commit", &commit.short))
                                    .show(ui, |ui| {
                                        ui.label(widgets::dim(format!(
                                            "{} · {}",
                                            commit.author, commit.when
                                        )));
                                        for (s, path) in &commit.files {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(s).monospace().color(c.text_dim),
                                                );
                                                ui.label(path);
                                            });
                                        }
                                    });
                                }
                            });
                    });
                }
                let set = d.set_upstream.get_or_insert(out.upstream.is_none());
                ui.add_space(6.0);
                widgets::checkbox(
                    ui,
                    egui::Checkbox::new(
                        set,
                        format!("Set upstream ({}/{})", out.remote, out.branch),
                    ),
                )
                .on_hover_text("Track the remote branch, so Update and ahead/behind counts work");
                widgets::checkbox(ui, egui::Checkbox::new(&mut d.force_with_lease, "Force push (with lease)"))
                    .on_hover_text("Overwrite the remote branch, but only if nobody else has pushed to it since your last fetch");
                let branch = out.branch.clone();
                let nothing =
                    out.commits.is_empty() && out.upstream.is_some() && !d.force_with_lease;
                dialog::footer(ui, |ui| {
                    let (label, kind) = if d.force_with_lease {
                        ("Force Push", Button::Danger)
                    } else {
                        ("Push", Button::Main)
                    };
                    if dialog::button(ui, label, kind, !nothing).clicked() {
                        action = Some(Action::PushWith {
                            branch,
                            force_with_lease: d.force_with_lease,
                            set_upstream: *set,
                        });
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        open = false;
                    }
                });
                return;
            }
        }
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Close", Button::Plain, true).clicked() {
                open = false;
            }
        });
    });
    if modal.should_close() {
        open = false;
    }
    if action.is_some() {
        open = false;
    }
    (action, open)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(p: &str, status: Status) -> Change {
        Change {
            from: None,
            path: PathBuf::from(p),
            status,
            staged: false,
            unstaged: true,
        }
    }

    #[test]
    fn changes_start_ticked_new_files_dont_and_choices_stick() {
        let mut p = CommitPanel::default();
        let list = vec![
            change("/r/a.go", Status::Modified),
            change("/r/new.go", Status::Untracked),
        ];
        p.sync(&list);
        assert_eq!(p.selection(&list), [PathBuf::from("/r/a.go")]);
        // The user unticks a.go and ticks new.go: kept across refreshes.
        p.ticked.remove(Path::new("/r/a.go"));
        p.ticked.insert(PathBuf::from("/r/new.go"));
        p.sync(&list);
        assert_eq!(p.selection(&list), [PathBuf::from("/r/new.go")]);
        // A file that's no longer changed is forgotten.
        let fewer = vec![change("/r/a.go", Status::Modified)];
        p.sync(&fewer);
        assert!(p.selection(&fewer).is_empty());
        // Can commit only with a message and something to commit.
        p.ticked.insert(PathBuf::from("/r/a.go"));
        assert!(!p.can_commit(&fewer));
        p.message = "Fix".into();
        assert!(p.can_commit(&fewer));
        p.committed();
        assert!(p.message.is_empty());
        assert_eq!(p.recent, ["Fix"]);
    }
}
