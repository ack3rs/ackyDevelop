//! Newer module versions (#94), in the workspace: keep the checks going,
//! turn what they found into marks for the open go.mod or go.work, and do
//! what the "!" popups, the right-click menu, the palette and the status
//! bar ask.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use super::Workspace;
use crate::editor::view::modules::{Mark, MarkPopup, Marks, ModAction};
use crate::gomod::{self, LineState, version};

/// `path` with `.` and `..` worked out, without touching the disk.
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn dir_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new("")).to_path_buf()
}

/// "Checked by A, B · B failed: why".
fn footer(report: &gomod::check::Report) -> String {
    let names: Vec<&str> = report.sources.iter().map(|(n, _)| *n).collect();
    let mut text = if names.is_empty() {
        String::new()
    } else {
        format!("Checked by {}", names.join(", "))
    };
    for (name, result) in &report.sources {
        if let Err(why) = result {
            let why = why.lines().next().unwrap_or_default();
            text.push_str(&format!(" · {name} failed: {why}"));
        }
    }
    text
}

impl Workspace {
    /// Each frame: checks, finished updates, saves, actions, and the
    /// active tab's marks.
    pub(super) fn sync_modules(&mut self, ctx: &egui::Context, on: bool) {
        if !on {
            for doc in &mut self.editor.docs {
                doc.set_modules(None);
            }
            self.editor.module_action = None;
            return;
        }
        if !self.modules_watched {
            self.modules.watch_project(&self.project.path, ctx);
            self.modules_watched = true;
        }
        self.modules.tick(ctx);
        // A saved go.mod or go.work: check it again, and look for new ones.
        let mut saved = false;
        for doc in &self.editor.docs {
            let Some(path) = &doc.path else { continue };
            if !(gomod::is_go_mod(path) || gomod::is_go_work(path)) {
                continue;
            }
            if doc.is_dirty() {
                self.modules_dirty.insert(doc.id);
            } else if self.modules_dirty.remove(&doc.id) {
                if gomod::is_go_mod(path) {
                    self.modules.refresh(&dir_of(path));
                    // A failed go get running now leaves this save be (#95).
                    self.modules.saved_by_hand(path);
                }
                saved = true;
            }
        }
        // Updated: the tabs take the new go.mod as an undoable edit.
        let finished = self.modules.take_finished();
        for dir in &finished {
            for doc in &mut self.editor.docs {
                if doc
                    .path
                    .as_deref()
                    .is_some_and(|p| dir_of(p) == *dir && gomod::is_go_mod(p))
                    && !doc.is_dirty()
                    && let Err(e) = doc.adopt_disk_edit()
                {
                    crate::activity::error(crate::activity::Kind::Language, e);
                }
            }
        }
        // Results older than an hour (and go.mod changed elsewhere, by
        // git pull or go get in a terminal): look again.
        if self.modules.due() {
            self.modules.refresh_all(ctx);
        } else if saved || !finished.is_empty() {
            self.modules.watch_project(&self.project.path, ctx);
        }
        if let Some(wait) = self.modules.next_due() {
            ctx.request_repaint_after(wait.max(std::time::Duration::from_secs(1)));
        }
        if let Some(action) = self.editor.module_action.take() {
            self.module_action(action, ctx);
        }
        let active = self.editor.active;
        for (i, doc) in self.editor.docs.iter_mut().enumerate() {
            doc.set_modules(None);
            if i != active {
                continue;
            }
            let Some(path) = doc.path.clone() else {
                continue;
            };
            let mut marks = if gomod::is_go_mod(&path) {
                gomod_marks(&self.modules, &path, &doc.text)
            } else if gomod::is_go_work(&path) {
                gowork_marks(&self.modules, &path, &doc.text)
            } else {
                continue;
            };
            marks.dirty = doc.is_dirty();
            doc.set_modules(Some(marks));
        }
    }

    /// Any go.mod or go.work tab has unsaved edits.
    pub fn module_files_dirty(&self) -> bool {
        self.editor.docs.iter().any(|d| {
            d.is_dirty()
                && d.path
                    .as_deref()
                    .is_some_and(|p| gomod::is_go_mod(p) || gomod::is_go_work(p))
        })
    }

    /// Do what was asked, for the active go.mod or go.work tab.
    pub fn module_action(&mut self, action: ModAction, ctx: &egui::Context) {
        if action == ModAction::Check {
            self.modules.refresh_all(ctx);
            return;
        }
        let Some(path) = self.editor.active_doc().and_then(|d| d.path.clone()) else {
            return;
        };
        let text = self
            .editor
            .active_doc()
            .map(|d| d.text.clone())
            .unwrap_or_default();
        let dir = dir_of(&path);
        let use_dir = |line: usize| {
            gomod::parse_work(&text)
                .uses
                .into_iter()
                .find(|u| u.line == line)
                .map(|u| clean(&dir.join(u.dir)))
        };
        if let ModAction::OpenGoMod(line) = action {
            if let Some(module) = use_dir(line) {
                self.editor.open(&module.join("go.mod"));
            }
            return;
        }
        if self.module_files_dirty() {
            crate::activity::warn(crate::activity::Kind::Language, "Save go.mod first");
            return;
        }
        let mut work = Vec::new();
        let mut sync = None;
        match action {
            ModAction::Update(line) => {
                let wanted = gomod::parse_mod(&text)
                    .requires
                    .into_iter()
                    .find(|r| r.line == line)
                    .map(|r| r.path);
                let items: Vec<_> = self
                    .modules
                    .pending(&dir)
                    .into_iter()
                    .filter(|(p, _)| Some(p) == wanted.as_ref())
                    .collect();
                work.push((dir, items));
            }
            ModAction::UpdateAll => work.push((dir.clone(), self.modules.pending(&dir))),
            ModAction::UpdateUse(line) => {
                if let Some(module) = use_dir(line) {
                    work.push((module.clone(), self.modules.pending(&module)));
                }
            }
            ModAction::UpdateWorkspace => {
                for u in gomod::parse_work(&text).uses {
                    let module = clean(&dir.join(u.dir));
                    work.push((module.clone(), self.modules.pending(&module)));
                }
                sync = Some(dir);
            }
            ModAction::OpenGoMod(_) | ModAction::Check => {}
        }
        work.retain(|(_, items)| !items.is_empty());
        if !work.is_empty() {
            self.modules.update(work, sync, ctx);
        }
    }

    /// The status bar's Update all: every go.mod in the project, then
    /// `go work sync` if there's a go.work.
    pub fn update_all_modules(&mut self, ctx: &egui::Context) {
        if self.module_files_dirty() {
            crate::activity::warn(crate::activity::Kind::Language, "Save go.mod first");
            return;
        }
        let summary = self.modules.summary();
        let work: Vec<_> = summary
            .per_mod
            .iter()
            .map(|m| {
                let dir = dir_of(&m.gomod);
                let items = self.modules.pending(&dir);
                (dir, items)
            })
            .filter(|(_, items)| !items.is_empty())
            .collect();
        if !work.is_empty() {
            let sync = summary.work.as_deref().map(dir_of);
            self.modules.update(work, sync, ctx);
        }
    }
}

/// Marks for a go.mod: each `require` with something newer, or being
/// updated, worked out from the tab's text as it is now.
fn gomod_marks(modules: &gomod::Modules, path: &Path, text: &str) -> Marks {
    let dir = dir_of(path);
    let parsed = gomod::parse_mod(text);
    let report = modules.report(&dir).unwrap_or_default();
    let mut skip: HashSet<String> = modules.skip(&dir);
    skip.extend(parsed.replaced.iter().cloned());
    let mut marks = Marks {
        footer: footer(&report),
        ..Marks::default()
    };
    for r in &parsed.requires {
        let state = modules.line_state(&dir, &r.path);
        let newer = report
            .updates
            .get(&r.path)
            .filter(|f| !skip.contains(&r.path) && version::newer(&r.version, &f.version));
        if newer.is_none() && state == LineState::Idle {
            continue;
        }
        let new = newer.map_or_else(|| r.version.clone(), |f| f.version.clone());
        if newer.is_some() {
            marks.all += 1;
        }
        marks.marks.push(Mark {
            line: r.line,
            indirect: r.indirect,
            hint: if newer.is_some() {
                format!("→ {new}")
            } else {
                String::new()
            },
            tip: format!("{} → {new} · click to update", r.version),
            label: format!("{}: {} → {new}", r.path, r.version),
            state,
            popup: MarkPopup::Module {
                path: r.path.clone(),
                old: r.version.clone(),
                bump: version::bump(&r.version, &new),
                time: newer.and_then(|f| f.time.clone()),
                new,
            },
        });
    }
    marks
}

/// Marks for a go.work: each `use` whose module has something newer.
fn gowork_marks(modules: &gomod::Modules, path: &Path, text: &str) -> Marks {
    let root = dir_of(path);
    let mut marks = Marks {
        workspace: true,
        ..Marks::default()
    };
    for u in gomod::parse_work(text).uses {
        let dir = clean(&root.join(&u.dir));
        let Some(gomod) = modules.gomod(&dir) else {
            continue;
        };
        let report = modules.report(&dir).unwrap_or_default();
        if marks.footer.is_empty() {
            marks.footer = footer(&report);
        }
        let list: Vec<(String, String, String, bool)> = {
            let mut list: Vec<_> = modules
                .behind(&dir)
                .into_iter()
                .map(|(r, f)| (r.path, r.version, f.version, r.indirect))
                .collect();
            list.sort_by_key(|(_, _, _, indirect)| *indirect);
            list
        };
        let busy = gomod
            .requires
            .iter()
            .any(|r| modules.line_state(&dir, &r.path) == LineState::Busy);
        if list.is_empty() && !busy {
            continue;
        }
        let n = list.len();
        let indirect = list.iter().all(|l| l.3);
        marks.all += n;
        let count = if n == 1 {
            "1 update".to_owned()
        } else {
            format!("{n} updates")
        };
        marks.marks.push(Mark {
            line: u.line,
            indirect,
            hint: if indirect {
                format!("{count} (indirect)")
            } else {
                count.clone()
            },
            tip: format!("{count} in {}/go.mod · click for the list", u.dir),
            label: format!("{}: {count}", u.dir),
            state: if busy {
                LineState::Busy
            } else {
                LineState::Idle
            },
            popup: MarkPopup::Workspace {
                dir: u.dir.clone(),
                module: gomod.module.clone().unwrap_or_default(),
                list,
            },
        });
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_drops_dots() {
        assert_eq!(clean(Path::new("/p/./api/../lib")), PathBuf::from("/p/lib"));
    }
}
