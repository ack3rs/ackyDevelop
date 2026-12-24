//! The Rollback Changes question (#66): what will be lost, by name.

use std::path::{Path, PathBuf};

use egui::Ui;

use super::dialog::{self, Button, Tone};
use super::diff::Load;
use crate::git::rollback::{Fate, Item, Target, plan};
use crate::git::{Action, Repo};

pub struct Ask {
    root: PathBuf,
    target: Target,
    plan: Load<Vec<Item>>,
}

/// What became of the question.
pub enum Answer {
    Run(Action),
    Cancel,
    /// There's nothing to ask: why.
    Nothing(String),
}

impl Ask {
    pub fn new(root: &Path, repo: &Repo, target: Target) -> Self {
        // Compute the consequences before asking; a destructive button should
        // not be a lucky dip.
        let wanted = target.clone();
        Self {
            root: root.to_path_buf(),
            target,
            plan: Load::Waiting(repo.read(move |top| plan(top, &wanted))),
        }
    }

    /// The files listed.
    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        match &self.plan {
            Load::Ready(items) => items.iter().map(|i| name(&self.root, &i.path)).collect(),
            _ => Vec::new(),
        }
    }
}

/// Relative to the project, if it's in it.
pub fn name(root: &Path, path: &Path) -> String {
    let path = path.strip_prefix(root).unwrap_or(path);
    path.display().to_string()
}

/// Draw the question once git has said what would happen. `in_tab` says
/// whether a file is open, where ⌘Z can bring its changes back.
pub fn show(
    ctx: &egui::Context,
    ask: &mut Ask,
    busy: bool,
    in_tab: impl Fn(&Path) -> bool,
) -> Option<Answer> {
    ask.plan.poll();
    let items = match &ask.plan {
        Load::Waiting(_) => return None,
        Load::Error(e) => return Some(Answer::Nothing(e.clone())),
        Load::Ready(items) if items.is_empty() => {
            let same = "It's already the same as the last commit.";
            return Some(Answer::Nothing(same.into()));
        }
        Load::Ready(items) => items,
    };
    let mut answer = None;
    let modal = dialog::show(ctx, "rollback", 460.0, |ui| {
        dialog::header(
            ui,
            dialog::icon::ROLLBACK,
            Tone::Danger,
            "Roll back to the last commit?",
        );
        egui::ScrollArea::vertical()
            .max_height(300.0)
            .show(ui, |ui| {
                for (fate, title) in [
                    (Fate::Reverts, "Changes lost, staged or not"),
                    (Fate::Returns, "Brought back"),
                    (Fate::Unversioned, "Kept, but no longer added to Git"),
                ] {
                    list(
                        ui,
                        title,
                        items.iter().filter(|i| i.fate == fate),
                        &ask.root,
                    );
                }
            });
        let lost = items.iter().filter(|i| i.fate == Fate::Reverts);
        let (open, closed): (Vec<_>, Vec<_>) = lost.partition(|i| in_tab(&i.path));
        let undo = match (open.is_empty(), closed.is_empty()) {
            (true, true) => None,
            (false, true) => Some((true, "⌘Z in the file’s tab brings the changes back.")),
            (true, false) => Some((false, "This cannot be undone.")),
            (false, false) => Some((
                false,
                "⌘Z brings changes back in files that are open in a tab. The rest cannot be undone.",
            )),
        };
        if let Some((undoable, text)) = undo {
            dialog::undo_note(ui, undoable, text);
        }
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Rollback", Button::Danger, !busy).clicked() {
                answer = Some(Answer::Run(Action::Rollback {
                    target: ask.target.clone(),
                    planned: items.clone(),
                }));
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                answer = Some(Answer::Cancel);
            }
        });
    });
    if modal.should_close() {
        answer = Some(Answer::Cancel);
    }
    answer
}

fn list<'a>(ui: &mut Ui, title: &str, items: impl Iterator<Item = &'a Item>, root: &Path) {
    let mut items = items.peekable();
    if items.peek().is_none() {
        return;
    }
    dialog::caption(ui, title);
    dialog::well(ui, |ui| {
        for item in items {
            let rel = name(root, &item.path);
            let (folder, file) = rel.rsplit_once('/').unwrap_or(("", &rel));
            dialog::file(ui, file, folder);
        }
    });
}
