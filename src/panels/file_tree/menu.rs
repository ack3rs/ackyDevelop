//! Project context menus and inline name editing. Workspace applies changes
//! after drawing so tree iteration never observes a half-updated directory.
use super::{Entry, FileTree};
use crate::file_ops::{self, Operation, Template};
use crate::git::Base;
use crate::git::work::Status;
use egui::{
    Key, Modifiers, Ui,
    text::{CCursor, CCursorRange},
};
use std::path::{Path, PathBuf};

const NO_REPOSITORY: &str = "This project isn’t in a Git repository";
pub const CHECKING: &str = "Checking for changes…";

#[derive(Clone)]
pub(super) struct Clipboard {
    pub source: PathBuf,
    pub cut: bool,
}

enum Purpose {
    Rename,
    New(Template),
    Paste(Clipboard),
}

pub(super) struct Draft {
    pub anchor: PathBuf,
    purpose: Purpose,
    name: String,
    pub error: Option<String>,
    pub focus: bool,
}

impl Draft {
    pub fn rename(&self) -> bool {
        matches!(self.purpose, Purpose::Rename)
    }

    fn operation(&self) -> std::io::Result<Operation> {
        file_ops::validate_name(&self.name)?;
        Ok(match &self.purpose {
            Purpose::New(kind) => {
                Operation::Create(*kind, self.anchor.join(kind.filename(&self.name)))
            }
            Purpose::Rename => {
                Operation::Move(self.anchor.clone(), self.anchor.with_file_name(&self.name))
            }
            Purpose::Paste(clip) => clip.paste(self.anchor.join(&self.name)),
        })
    }
}

impl Clipboard {
    fn paste(&self, path: PathBuf) -> Operation {
        if self.cut {
            Operation::Move(self.source.clone(), path)
        } else {
            Operation::Copy(self.source.clone(), path)
        }
    }
}

impl FileTree {
    fn begin(&mut self, anchor: &Path, purpose: Purpose, name: String) {
        if !matches!(purpose, Purpose::Rename) {
            self.expanded.insert(anchor.to_owned());
        }
        self.draft = Some(Draft {
            anchor: anchor.to_owned(),
            purpose,
            name,
            error: None,
            focus: true,
        });
    }

    fn paste(&mut self, dir: &Path) {
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        let Some(name) = clip.source.file_name() else {
            return;
        };
        let dest = dir.join(name);
        if dest == clip.source && clip.cut {
            return;
        }
        self.expanded.insert(dir.to_owned());
        if dest.symlink_metadata().is_ok() {
            let name = file_ops::copy_name(dir, &clip.source);
            if dest != clip.source {
                self.begin(dir, Purpose::Paste(clip), name);
            } else {
                self.pending = Some(clip.paste(dir.join(name)));
            }
        } else {
            self.pending = Some(clip.paste(dest));
        }
    }

    pub(super) fn menu(&mut self, ui: &mut Ui, entry: &Entry, clicked: &mut Option<PathBuf>) {
        // Queue filesystem changes until drawing finishes; mutating this tree
        // mid-iteration is how menus get haunted.
        let path = &entry.path;
        let root = *path == self.root;
        let parent = if entry.is_dir {
            path.as_path()
        } else {
            path.parent().unwrap_or(path)
        };
        ui.set_min_width(196.);
        if entry.is_dir {
            ui.menu_button("New", |ui| {
                ui.set_min_width(155.);
                for &(kind, label, name) in Template::MENU {
                    if kind == Template::Folder {
                        ui.separator();
                    }
                    if ui.button(label).clicked() {
                        self.begin(path, Purpose::New(kind), name.into());
                        ui.close();
                    }
                }
            });
        }
        if ui.button("Open").clicked() {
            if entry.is_dir {
                self.expanded.insert(path.clone());
            } else {
                *clicked = Some(path.clone());
            }
            ui.close();
        }
        if ui
            .button(if cfg!(target_os = "macos") {
                "Reveal in Finder"
            } else {
                "Show in File Manager"
            })
            .clicked()
        {
            crate::app::reveal(path);
            ui.close();
        }
        ui.separator();
        for (label, cut) in [("Cut", true), ("Copy", false)] {
            if ui.add_enabled(!root, egui::Button::new(label)).clicked() {
                self.clipboard = Some(Clipboard {
                    source: path.clone(),
                    cut,
                });
                ui.close();
            }
        }
        if ui
            .add_enabled(self.clipboard.is_some(), egui::Button::new("Paste"))
            .clicked()
        {
            self.paste(parent);
            ui.close();
        }
        for (label, value) in [
            ("Copy Path", path.as_path()),
            (
                "Copy Relative Path",
                path.strip_prefix(&self.root).unwrap_or(path),
            ),
        ] {
            if ui.button(label).clicked() {
                ui.ctx().copy_text(if value.as_os_str().is_empty() {
                    ".".into()
                } else {
                    value.display().to_string()
                });
                ui.close();
            }
        }
        ui.separator();
        ui.add_enabled_ui(!root, |ui| {
            if ui
                .add(egui::Button::new("Rename…").shortcut_text("F2"))
                .clicked()
            {
                self.begin(path, Purpose::Rename, entry.name.clone());
                ui.close();
            }
            if ui
                .add(egui::Button::new("Move to Trash").shortcut_text("⌘⌫"))
                .clicked()
            {
                self.pending = Some(Operation::Remove {
                    path: path.clone(),
                    permanent: false,
                });
                ui.close();
            }
            if ui.button("Delete Permanently…").clicked() {
                self.confirm = Some(path.clone());
                ui.close();
            }
        });
        ui.separator();
        ui.menu_button("Git", |ui| {
            if ui
                .add_enabled(
                    self.git_enabled && !entry.is_dir,
                    egui::Button::new("Compare with HEAD"),
                )
                .clicked()
            {
                self.diff_request = Some(Some(path.clone()));
                ui.close();
            }
            let blocked = self.rollback_blocked(path, entry.is_dir);
            let mut button =
                ui.add_enabled(blocked.is_none(), egui::Button::new("Rollback Changes…"));
            if let Some(why) = blocked {
                button = button.on_disabled_hover_text(why);
            }
            if button.clicked() {
                self.rollback_request = Some(path.clone());
                ui.close();
            }
            let history = ui
                .add_enabled(self.git_enabled, egui::Button::new("Show History"))
                .on_disabled_hover_text(NO_REPOSITORY);
            if history.clicked() {
                self.history_request = Some(path.clone());
                ui.close();
            }
        });
    }

    /// The same menu for a file in the Open Files list (#76). A new name is
    /// typed in the tree, so Rename… shows the file there first.
    pub fn file_menu(&mut self, ui: &mut Ui, path: &Path, clicked: &mut Option<PathBuf>) {
        let entry = Entry {
            path: path.to_owned(),
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            is_dir: false,
        };
        let renaming = |tree: &Self| {
            tree.draft
                .as_ref()
                .is_some_and(|d| d.rename() && d.anchor == path)
        };
        let before = renaming(self);
        self.menu(ui, &entry, clicked);
        if !before && renaming(self) {
            self.reveal(path);
        }
    }

    /// Why `path` can't be rolled back, if it can't.
    pub fn rollback_blocked(&self, path: &Path, is_dir: bool) -> Option<&'static str> {
        let Some((repo, changes)) = self.git.as_ref().filter(|_| self.git_enabled) else {
            return Some(NO_REPOSITORY);
        };
        if repo.head().is_none() {
            return Some("Nothing has been committed yet");
        }
        if repo.operation().is_some() {
            return Some("Finish or abort the merge or rebase first (Commit tool)");
        }
        let Some(changes) = changes else {
            return Some(CHECKING);
        };
        let inside = |p: &PathBuf| p.starts_with(path);
        let mut here = changes
            .iter()
            .filter(|c| inside(&c.path) || c.from.as_ref().is_some_and(inside))
            .peekable();
        let found = here.peek().is_some();
        let mut versioned = here.filter(|c| c.status != Status::Untracked).peekable();
        // Git doesn't list ignored files, but their tabs may have edits.
        let listed = versioned.peek().is_some_and(|c| c.staged);
        if !is_dir && !listed {
            match repo.base(path) {
                Base::Loading => return Some(CHECKING),
                Base::Untracked => return Some("This file isn’t in Git yet"),
                _ => {}
            }
        }
        if versioned.peek().is_none() {
            return Some(if found {
                "Only files that aren’t in Git have changed here"
            } else {
                "No changes since the last commit"
            });
        }
        versioned
            .any(|c| c.status == Status::Conflicted)
            .then_some("Resolve the conflicts first (Commit tool)")
    }

    pub(super) fn shortcuts(&mut self, ui: &Ui, entry: &Entry) {
        if self.root == entry.path
            || self.draft.is_some()
            || self.confirm.is_some()
            || egui::Popup::is_any_open(ui.ctx())
        {
            return;
        }
        if ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::F2) || i.consume_key(Modifiers::SHIFT, Key::F6)
        }) {
            self.begin(&entry.path, Purpose::Rename, entry.name.clone());
        } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Backspace)) {
            self.pending = Some(Operation::Remove {
                path: entry.path.clone(),
                permanent: false,
            });
        }
    }

    pub(super) fn edit_name(&mut self, ui: &mut Ui, depth: usize) {
        let Some(draft) = &mut self.draft else { return };
        let id = ui.make_persistent_id(("project_name", &draft.anchor));
        let first = std::mem::take(&mut draft.focus);
        if first {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let submit = focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let cancel = focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let indent = depth as f32 * 14. + 20.;
        let top = ui.cursor().min;
        let line = ui.horizontal(|ui| {
            ui.add_space(indent);
            let mut output = egui::TextEdit::singleline(&mut draft.name)
                .id(id)
                .desired_width((ui.available_width() - 4.).max(112.))
                .show(ui);
            if output.response.changed() {
                draft.error = None;
            }
            if first {
                // The click that picked New can land in this same frame
                // (press and release together, as from an idle window), and
                // egui hands focus away from a field the click wasn't on, as
                // the field is drawn. Take it back, or the box closes on the
                // next frame before it's ever seen (#88).
                output.response.request_focus();
                output.state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(draft.name.chars().count()),
                )));
                output.state.store(ui.ctx(), id);
                output.response.scroll_to_me(None);
            }
        });
        let row = line.response.rect;
        crate::widgets::tree_guides(ui.painter(), row, top.x + 10.0, 14.0, depth);
        if cancel || (!first && !focused && !submit) {
            self.draft = None;
            return;
        }
        if submit {
            match draft.operation() {
                Ok(Operation::Move(from, to)) if from == to => {
                    self.draft = None;
                    return;
                }
                Ok(op) => self.pending = Some(op),
                Err(e) => draft.error = Some(e.to_string()),
            }
        }
        if let Some(message) = &draft.error {
            ui.colored_label(crate::theme::c().red, message);
        } else if matches!(draft.purpose, Purpose::Paste(_)) {
            ui.label("Name in use. Press Enter to paste with this name.");
        }
    }

    pub(super) fn confirm_delete(&mut self, ui: &Ui) {
        let Some(path) = self.confirm.clone() else {
            return;
        };
        use crate::panels::dialog::{self, Button, Tone};
        let modal = dialog::show(ui.ctx(), "permanent_delete", 420.0, |ui| {
            dialog::header(
                ui,
                dialog::icon::DELETE,
                Tone::Danger,
                "Delete permanently?",
            );
            let rel = path
                .strip_prefix(&self.root)
                .unwrap_or(&path)
                .display()
                .to_string();
            let (folder, file) = rel.rsplit_once('/').unwrap_or(("", &rel));
            dialog::well(ui, |ui| dialog::file(ui, file, folder));
            dialog::text(
                ui,
                "This removes the item and its contents without using the Trash.",
            );
            dialog::undo_note(ui, false, "This cannot be undone.");
            dialog::footer(ui, |ui| {
                if dialog::button(ui, "Delete Permanently", Button::Danger, true).clicked() {
                    self.pending = Some(Operation::Remove {
                        path: path.clone(),
                        permanent: true,
                    });
                    self.confirm = None;
                }
                if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                    self.confirm = None;
                }
            });
        });
        if modal.should_close() {
            self.confirm = None;
        }
    }
}
