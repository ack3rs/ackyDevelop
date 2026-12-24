//! The Commit tool's Stash tab (#65): put every change aside, and list the
//! stashes. Picking one shows its files, and Apply, Pop and Drop.

use std::path::PathBuf;

use egui::{Id, RichText, TextEdit, Ui, UiBuilder};

use super::commit::CommitAction;
use super::dialog::{self, Button, Tone};
use super::diff::Load;
use crate::git::review::NO_FILE;
use crate::git::stash::{self, File, Stash};
use crate::git::work::{Change, Status};
use crate::git::{Action, Repo};
use crate::{theme, widgets};

#[derive(Default)]
pub struct StashPanel {
    pub message: String,
    /// Include unversioned files.
    pub untracked: bool,
    list: Option<Load<Vec<Stash>>>,
    /// A newer list on its way; the old one stays up until it's here.
    next: Option<Load<Vec<Stash>>>,
    /// Read the list again: something may have changed it.
    pub reload: bool,
    /// The stash picked, by hash, and its files.
    selected: Option<String>,
    files: Option<(String, Load<Vec<File>>)>,
    /// Drop is asking.
    confirm: Option<Stash>,
}

/// What to call a stash.
fn title(s: &Stash) -> String {
    s.message.clone().unwrap_or_else(|| "No message".into())
}

pub fn show(
    ui: &mut Ui,
    p: &mut StashPanel,
    repo: &Repo,
    changes: &[Change],
    unsaved: &[PathBuf],
    busy: bool,
) -> Option<CommitAction> {
    let mut action = None;
    form(ui, p, repo, changes, unsaved, busy, &mut action);
    ui.separator();
    if p.list.is_none() || std::mem::take(&mut p.reload) {
        p.next = Some(Load::Waiting(repo.read(stash::list)));
    }
    if let Some(next) = &mut p.next {
        next.poll();
        if p.list.is_none() || !matches!(next, Load::Waiting(_)) {
            p.list = p.next.take();
        }
    }
    let list = p.list.as_mut()?;
    list.poll();
    let stashes = match list {
        Load::Waiting(_) => {
            ui.add(egui::Spinner::new());
            return action;
        }
        Load::Error(e) => {
            ui.label(RichText::new(e.as_str()).color(theme::c().red));
            return action;
        }
        Load::Ready(stashes) => stashes.clone(),
    };
    if stashes.is_empty() {
        ui.label(widgets::dim("Nothing stashed"));
    }
    egui::ScrollArea::vertical()
        .id_salt("stashes")
        .auto_shrink(false)
        .show(ui, |ui| {
            for s in &stashes {
                let open = p.selected.as_deref() == Some(s.hash.as_str());
                let row = ui
                    // Its own id, whatever is shown above the list.
                    .scope_builder(UiBuilder::new().scope_id(Id::unique(&s.hash)), |ui| {
                        let name = RichText::new(title(s)).strong();
                        ui.add(
                            egui::Button::selectable(open, name)
                                .truncate()
                                .min_size(egui::vec2(ui.available_width(), 22.0)),
                        )
                    })
                    .inner;
                if row.clicked() {
                    p.selected = (!open).then(|| s.hash.clone());
                }
                ui.label(widgets::dim(format!("{} · {}", s.branch, s.when)));
                if open {
                    picked(ui, p, repo, s, busy, &mut action);
                }
                ui.add_space(6.0);
            }
        });
    confirm(ui, p, busy, &mut action);
    action
}

/// The message, what goes in, and the button.
fn form(
    ui: &mut Ui,
    p: &mut StashPanel,
    repo: &Repo,
    changes: &[Change],
    unsaved: &[PathBuf],
    busy: bool,
    action: &mut Option<CommitAction>,
) {
    ui.add(
        TextEdit::singleline(&mut p.message)
            .id_salt("stash_message")
            .hint_text("Message (optional)")
            .desired_width(f32::INFINITY),
    );
    widgets::checkbox(
        ui,
        egui::Checkbox::new(&mut p.untracked, "Include unversioned files"),
    );
    let new = |c: &&Change| c.status == Status::Untracked;
    let count = changes.iter().filter(|c| p.untracked || !new(c)).count();
    if !unsaved.is_empty() {
        let names = unsaved.iter().filter_map(|f| f.file_name());
        let names: Vec<_> = names.map(|n| n.to_string_lossy()).collect();
        ui.add(egui::Label::new(widgets::dim(format!("Saved first: {}", names.join(", ")))).wrap());
    }
    let blocked = if changes.iter().any(|c| c.status == Status::Conflicted) {
        Some("Resolve the conflicts first")
    } else if repo.operation().is_some() {
        Some("Finish or abort the merge or rebase first")
    } else if count == 0 {
        Some("There are no changes to stash")
    } else {
        None
    };
    ui.horizontal(|ui| {
        let button = ui.add_enabled(
            blocked.is_none() && !busy,
            egui::Button::new("Stash Changes"),
        );
        if button
            .on_disabled_hover_text(blocked.unwrap_or("Git is busy"))
            .clicked()
        {
            *action = Some(CommitAction::Stash(Action::Stash {
                message: p.message.trim().to_owned(),
                untracked: p.untracked,
            }));
        }
        ui.label(widgets::dim(match count {
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        }));
        if busy {
            ui.add(egui::Spinner::new().size(12.0));
        }
    });
}

/// The picked stash: what can be done with it, and its files.
fn picked(
    ui: &mut Ui,
    p: &mut StashPanel,
    repo: &Repo,
    s: &Stash,
    busy: bool,
    action: &mut Option<CommitAction>,
) {
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!busy, |ui| {
            for (label, pop, tip) in [
                ("Apply", false, "Put the changes back and keep the stash"),
                ("Pop", true, "Put the changes back and delete the stash"),
            ] {
                if ui.button(label).on_hover_text(tip).clicked() {
                    let hash = s.hash.clone();
                    *action = Some(CommitAction::Stash(Action::StashApply { hash, pop }));
                }
            }
            if ui
                .button("Drop…")
                .on_hover_text("Delete the stash")
                .clicked()
            {
                p.confirm = Some(s.clone());
            }
        });
    });
    if p.files.as_ref().is_none_or(|(hash, _)| *hash != s.hash) {
        let stash = s.clone();
        let load = Load::Waiting(repo.read(move |top| stash::files(top, &stash)));
        p.files = Some((s.hash.clone(), load));
    }
    let Some((_, load)) = &mut p.files else {
        return;
    };
    load.poll();
    match load {
        Load::Waiting(_) => {
            ui.add(egui::Spinner::new().size(12.0));
        }
        Load::Error(e) => {
            ui.label(RichText::new(e.as_str()).color(theme::c().red));
        }
        Load::Ready(files) => {
            for f in files {
                let label = format!("{}  {}", f.status, f.path);
                let row = egui::Button::new(label)
                    .frame_when_inactive(false)
                    .truncate();
                if ui.add(row).on_hover_text("Show the diff").clicked() {
                    let (left, right) = match &s.untracked {
                        Some(commit) if f.status == '?' => (NO_FILE.to_owned(), commit.clone()),
                        _ => (s.parent.clone(), s.hash.clone()),
                    };
                    *action = Some(CommitAction::Compare {
                        left,
                        right,
                        path: PathBuf::from(&f.path),
                    });
                }
            }
        }
    }
}

fn confirm(ui: &Ui, p: &mut StashPanel, busy: bool, action: &mut Option<CommitAction>) {
    let Some(s) = p.confirm.clone() else {
        return;
    };
    let modal = dialog::show(ui.ctx(), "drop_stash", 420.0, |ui| {
        dialog::header(ui, dialog::icon::DELETE, Tone::Danger, "Drop this stash?");
        dialog::well(ui, |ui| {
            ui.label(title(&s));
            ui.label(widgets::dim(format!("{} · {}", s.branch, s.when)));
        });
        dialog::text(ui, "Its changes will be deleted.");
        dialog::undo_note(ui, false, "This cannot be undone.");
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Drop Stash", Button::Danger, !busy).clicked() {
                let hash = s.hash.clone();
                *action = Some(CommitAction::Stash(Action::StashDrop { hash }));
                p.confirm = None;
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                p.confirm = None;
            }
        });
    });
    if modal.should_close() {
        p.confirm = None;
    }
}
