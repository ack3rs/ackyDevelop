//! The branch popup (#14), GoLand style: opened from the branch in the
//! title bar or the status bar (or Git › Branches…).
//!
//! A search field filters actions and branches together. Below it: the
//! actions (Update, Commit and Push, #15; worktrees, #17), the recently
//! checked-out branches with favourites ★, then Local and Remote branches as trees grouped by prefix (`feat/`, `fix/`). Each branch has a
//! › submenu (Checkout, New Branch from…, rebase and merge, Update, Push,
//! Rename…, Delete). Clicking a branch, resting the pointer on it, Enter or
//! → opens that submenu rather than checking out (#6); in it the arrows
//! move and Enter runs. ← or Esc closes the submenu, and Esc again the popup.

use super::dialog::{self, Button, Tone};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::{Align2, Id, Key, RichText, TextEdit};
use egui_phosphor::regular as icon;

use crate::git::{Action, Branch};
use crate::{theme, widgets};

/// Something to ask before acting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// A name for a new branch from `from` (None: HEAD).
    NewBranch {
        from: Option<String>,
        name: String,
        checkout: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    /// A tag, commit or other revision to check out (detached).
    Revision(String),
    /// Delete a branch git says isn't merged.
    ForceDelete(String),
    /// Check out `target`, leaving a detached HEAD's commits (listed in
    /// `why`) on no branch (#167).
    LeaveCommits {
        target: String,
        why: String,
    },
    /// The upstream was force-pushed to drop commits we have (#164): how
    /// to go on with the Update, or Sync when `push`.
    Rewritten {
        why: String,
        push: bool,
    },
    /// `branch`'s upstream was deleted on the remote (#164).
    Gone {
        branch: String,
        why: String,
        /// The default branch it's merged into, if it is (#173).
        merged_into: Option<String>,
    },
}

/// What the popup asks the app to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Pick {
    Compare(String, Option<String>),
    Run(Action),
    /// Run a registry command (Commit…, Push…, Update Project…).
    Command(crate::commands::Cmd),
}

#[derive(Default)]
pub struct BranchPopup {
    pub open: bool,
    /// Where it hangs from, and whether it opens upwards (status bar).
    anchor: egui::Pos2,
    upwards: bool,
    pub query: String,
    selected: usize,
    focus_field: bool,
    /// The branch whose › submenu is open.
    submenu: Option<String>,
    /// The highlighted item in that submenu.
    sub_selected: usize,
    /// The branch row under the pointer, and since when (hovering opens
    /// its submenu after [`HOVER_SECS`]). No time yet: the row came under
    /// the pointer without it moving (the list changed), or a key was
    /// pressed since, so it waits for the pointer to move.
    hovered: Option<(String, Option<f64>)>,
    /// Folders folded shut ("Local/feat").
    collapsed: BTreeSet<String>,
    pub prompt: Option<Prompt>,
    /// Favourite branch names, saved per project.
    favourites: BTreeSet<String>,
    root: Option<PathBuf>,
    /// Why git couldn't list the branches, if it couldn't (#161).
    pub error: Option<String>,
    /// The rows as last built, and what they were built from (#171):
    /// thousands of branches aren't sorted into folders every frame.
    rows_cache: Option<(RowsKey, std::sync::Arc<Vec<Row>>)>,
}

/// What the rows depend on.
#[derive(PartialEq)]
struct RowsKey {
    version: u64,
    query: String,
    collapsed: BTreeSet<String>,
    favourites: BTreeSet<String>,
    recent: Vec<String>,
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Header(&'static str),
    /// A thin line between groups.
    Separator,
    Action {
        icon: &'static str,
        label: &'static str,
        shortcut: &'static str,
        id: ActionId,
    },
    Folder {
        key: String,
        name: String,
        depth: usize,
    },
    Branch {
        branch: Branch,
        depth: usize,
        /// Shown under Recent.
        recent: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionId {
    Update,
    Commit,
    Push,
    NewBranch,
    NewWorktree,
    CheckoutRevision,
}

/// (icon, label, shortcut, action). A line follows Push (#6).
const ACTIONS: &[(&str, &str, &str, ActionId)] = &[
    (
        icon::ARROW_DOWN_LEFT,
        "Update Project…",
        "",
        ActionId::Update,
    ),
    (icon::GIT_COMMIT, "Commit…", "⌘K", ActionId::Commit),
    (icon::ARROW_UP_RIGHT, "Push…", "⇧⌘K", ActionId::Push),
    (icon::PLUS, "New Branch…", "⌥⌘N", ActionId::NewBranch),
    (icon::GIT_FORK, "New Worktree…", "", ActionId::NewWorktree),
    (
        icon::TAG,
        "Checkout Tag or Revision…",
        "",
        ActionId::CheckoutRevision,
    ),
];

/// Favourites live in `.acky/cache/branches.toml` (personal, not shared).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    #[serde(default)]
    favourites: Vec<String>,
}

const SAVED: &str = "branches.toml";

impl BranchPopup {
    /// Open below (`upwards` false) or above a point.
    pub fn open(&mut self, root: &Path, anchor: egui::Pos2, upwards: bool) {
        self.open = true;
        self.anchor = anchor;
        self.upwards = upwards;
        self.query.clear();
        self.selected = usize::MAX;
        self.submenu = None;
        self.focus_field = true;
        if self.root.as_deref() != Some(root) {
            self.root = Some(root.to_path_buf());
            self.favourites = std::fs::read_to_string(crate::project_dir::cache_path(root, SAVED))
                .ok()
                .and_then(|t| toml::from_str::<Saved>(&t).ok())
                .map(|s| s.favourites.into_iter().collect())
                .unwrap_or_default();
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.submenu = None;
        self.hovered = None;
    }

    /// Show `branch`'s options, with the first one that applies highlighted.
    fn open_submenu(&mut self, branch: &Branch, current: Option<&str>) {
        self.submenu = Some(branch.name.clone());
        self.sub_selected = submenu(branch, current)
            .iter()
            .position(|(_, what)| what.is_ok())
            .unwrap_or(0);
    }

    fn toggle_favourite(&mut self, name: &str) {
        if !self.favourites.remove(name) {
            self.favourites.insert(name.to_owned());
        }
        if let Some(root) = &self.root {
            let saved = Saved {
                favourites: self.favourites.iter().cloned().collect(),
            };
            if let (Ok(file), Ok(text)) = (
                crate::project_dir::cache_file(root, SAVED),
                toml::to_string(&saved),
            ) {
                let _ = crate::project_dir::write_atomic(&file, &text);
            }
        }
    }

    #[cfg(test)]
    pub fn toggle_favourite_for_test(&mut self, name: &str) {
        self.toggle_favourite(name);
    }

    /// The branch whose options are showing.
    #[cfg(test)]
    pub fn submenu_for_test(&self) -> Option<&str> {
        self.submenu.as_deref()
    }

    pub fn is_favourite(&self, name: &str) -> bool {
        self.favourites.contains(name)
    }

    /// The rows to show for the branches and the search text.
    fn rows(&self, branches: &[Branch], recent: &[String]) -> Vec<Row> {
        let query = self.query.trim();
        let mut rows = Vec::new();
        if !query.is_empty() {
            // Flat: matching actions, then matching branches, best first.
            for (icon, label, shortcut, id) in ACTIONS {
                if crate::fuzzy::score(query, label).is_some() {
                    rows.push(Row::Action {
                        icon,
                        label,
                        shortcut,
                        id: *id,
                    });
                }
            }
            let mut found: Vec<(i32, &Branch)> = branches
                .iter()
                .filter_map(|b| Some((crate::fuzzy::score(query, &b.name)?.score, b)))
                .collect();
            found.sort_by_key(|(s, b)| (std::cmp::Reverse(*s), b.remote, b.name.clone()));
            for (_, b) in found {
                rows.push(Row::Branch {
                    branch: b.clone(),
                    depth: 0,
                    recent: false,
                });
            }
            return rows;
        }
        for (icon, label, shortcut, id) in ACTIONS {
            if *id == ActionId::NewBranch {
                rows.push(Row::Separator);
            }
            rows.push(Row::Action {
                icon,
                label,
                shortcut,
                id: *id,
            });
        }
        // Recent: favourites first, then the reflog's order; the current
        // branch is always there.
        let mut picked: Vec<&Branch> = Vec::new();
        let local = |name: &str| branches.iter().find(|b| !b.remote && b.name == name);
        for b in branches
            .iter()
            .filter(|b| !b.remote && (b.current || self.favourites.contains(&b.name)))
        {
            picked.push(b);
        }
        for name in recent {
            if picked.len() >= 6 {
                break;
            }
            if let Some(b) = local(name)
                && !picked.iter().any(|p| p.name == b.name)
            {
                picked.push(b);
            }
        }
        if !picked.is_empty() {
            rows.push(Row::Separator);
            rows.push(Row::Header("Recent"));
            for b in picked {
                rows.push(Row::Branch {
                    branch: b.clone(),
                    depth: 0,
                    recent: true,
                });
            }
        }
        for (header, remote) in [("Local", false), ("Remote", true)] {
            let list: Vec<&Branch> = branches.iter().filter(|b| b.remote == remote).collect();
            if list.is_empty() {
                continue;
            }
            rows.push(Row::Separator);
            rows.push(Row::Header(header));
            self.tree(&mut rows, header, &list);
        }
        rows
    }

    /// Branches as a tree: `feat/login` sits in a `feat` folder.
    fn tree(&self, rows: &mut Vec<Row>, top: &str, list: &[&Branch]) {
        let mut open_folders: Vec<String> = Vec::new();
        for b in list {
            let parts: Vec<&str> = b.name.split('/').collect();
            let folders = &parts[..parts.len() - 1];
            // Close folders this branch isn't in.
            while open_folders.len() > folders.len()
                || open_folders
                    .iter()
                    .zip(folders.iter())
                    .any(|(a, b)| a.rsplit('/').next() != Some(*b))
            {
                open_folders.pop();
            }
            let mut hidden = false;
            for depth in open_folders.len()..folders.len() {
                let key = format!("{top}/{}", folders[..=depth].join("/"));
                let shut_above = (0..depth).any(|d| {
                    self.collapsed
                        .contains(&format!("{top}/{}", folders[..=d].join("/")))
                });
                if !shut_above {
                    rows.push(Row::Folder {
                        key: key.clone(),
                        name: folders[depth].to_owned(),
                        depth,
                    });
                }
                open_folders.push(folders[..=depth].join("/"));
            }
            for d in 0..folders.len() {
                if self
                    .collapsed
                    .contains(&format!("{top}/{}", folders[..=d].join("/")))
                {
                    hidden = true;
                }
            }
            if !hidden {
                rows.push(Row::Branch {
                    branch: (*b).clone(),
                    depth: folders.len(),
                    recent: false,
                });
            }
        }
    }
}

/// How long the pointer rests on a branch before its options open.
const HOVER_SECS: f64 = 0.3;

/// Branch actions in a branch's › submenu: (label, action or why not).
fn submenu(b: &Branch, current: Option<&str>) -> Vec<(String, Result<SubPick, &'static str>)> {
    let cur = current.unwrap_or("HEAD");
    let reference = format!(
        "refs/{}/{}",
        if b.remote { "remotes" } else { "heads" },
        b.name
    );
    let is_current = b.current;
    let mut out: Vec<(String, Result<SubPick, &'static str>)> = Vec::new();
    let local = !b.remote;
    out.push((
        "Checkout".into(),
        if is_current {
            Err("Already checked out")
        } else {
            // A remote one in full: a local branch can share its name.
            Ok(SubPick::Run(Action::Checkout(if b.remote {
                reference.clone()
            } else {
                b.name.clone()
            })))
        },
    ));
    out.push((
        format!("New Branch from '{}'…", b.name),
        Ok(SubPick::Prompt(Prompt::NewBranch {
            from: Some(b.name.clone()),
            name: String::new(),
            checkout: true,
        })),
    ));
    if !is_current {
        out.push((
            format!("Checkout and Rebase onto '{cur}'"),
            if local {
                Ok(SubPick::Run(Action::CheckoutAndRebase(b.name.clone())))
            } else {
                Err("Check out a local branch first")
            },
        ));
        out.push((
            format!("Rebase '{cur}' onto '{}'", b.name),
            Ok(SubPick::Run(Action::RebaseOnto(reference.clone()))),
        ));
        out.push((
            format!("Merge '{}' into '{cur}'", b.name),
            Ok(SubPick::Run(Action::Merge(reference.clone()))),
        ));
        out.push((
            format!("Compare with '{cur}'"),
            Ok(SubPick::Compare(reference.clone(), Some("HEAD".into()))),
        ));
    }
    out.push((
        "Show Diff with Working Tree".into(),
        Ok(SubPick::Compare(reference, None)),
    ));
    if local {
        out.push((
            "Update".into(),
            if b.upstream.is_some() {
                Ok(SubPick::Run(Action::Pull(b.name.clone())))
            } else {
                Err("No upstream to update from")
            },
        ));
        out.push((
            "Push".into(),
            Ok(SubPick::Run(Action::Push(b.name.clone()))),
        ));
        out.push((
            "Rename…".into(),
            Ok(SubPick::Prompt(Prompt::Rename {
                from: b.name.clone(),
                to: b.name.clone(),
            })),
        ));
        out.push((
            "Delete".into(),
            if is_current {
                Err("Check out another branch first")
            } else {
                Ok(SubPick::Run(Action::Delete {
                    name: b.name.clone(),
                    force: false,
                }))
            },
        ));
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum SubPick {
    Compare(String, Option<String>),
    Run(Action),
    Prompt(Prompt),
}

/// "↓2 ↑1": incoming and outgoing commits against the upstream.
fn counts(b: &Branch) -> String {
    let mut s = String::new();
    if b.behind > 0 {
        s.push_str(&format!("{}{} ", icon::ARROW_DOWN, b.behind));
    }
    if b.ahead > 0 {
        s.push_str(&format!("{}{}", icon::ARROW_UP, b.ahead));
    }
    s.trim().to_owned()
}

/// The line under a recent branch: where it stands against its upstream.
fn about(b: &Branch) -> String {
    let Some(up) = &b.upstream else {
        return "Not pushed yet".to_owned();
    };
    if b.gone {
        return format!("{up} is gone");
    }
    let mut parts = Vec::new();
    if b.ahead > 0 {
        parts.push(format!("{} ahead", b.ahead));
    }
    if b.behind > 0 {
        parts.push(format!("{} behind", b.behind));
    }
    if parts.is_empty() {
        format!("{up} · up to date")
    } else {
        format!("{up} · {}", parts.join(", "))
    }
}

/// How tall a row is: recent branches take two lines, as in the
/// Code Suggestions provider list.
fn row_height(row: &Row) -> f32 {
    match row {
        Row::Header(_) => widgets::POPUP_CAPTION_HEIGHT,
        Row::Separator => widgets::POPUP_DIVIDER_HEIGHT,
        Row::Branch { recent: true, .. } => RECENT_HEIGHT,
        _ => ROW_HEIGHT,
    }
}

/// Draw the popup and any prompt. Returns what to do.
/// `version` changes whenever the branch list does.
pub fn show(
    ctx: &egui::Context,
    p: &mut BranchPopup,
    branches: Option<&[Branch]>,
    version: u64,
    recent: &[String],
    busy: Option<&Action>,
) -> Option<Pick> {
    let mut pick = prompt(ctx, p);
    if !p.open {
        return pick;
    }
    let c = theme::c();
    let empty = Vec::new();
    let list = branches.unwrap_or(&empty);
    let current = list.iter().find(|b| b.current).map(|b| b.name.clone());
    let fresh = p.rows_cache.as_ref().is_some_and(|(k, _)| {
        k.version == version
            && k.query == p.query
            && k.collapsed == p.collapsed
            && k.favourites == p.favourites
            && k.recent == recent
    });
    if !fresh {
        let key = RowsKey {
            version,
            query: p.query.clone(),
            collapsed: p.collapsed.clone(),
            favourites: p.favourites.clone(),
            recent: recent.to_vec(),
        };
        p.rows_cache = Some((key, std::sync::Arc::new(p.rows(list, recent))));
    }
    let rows = p
        .rows_cache
        .as_ref()
        .map(|(_, r)| r.clone())
        .unwrap_or_default();
    let selectable: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !matches!(r, Row::Header(_) | Row::Separator))
        .map(|(i, _)| i)
        .collect();
    // Start on the first branch (the current one, under Recent) rather
    // than an action.
    if p.selected == usize::MAX && branches.is_some() {
        p.selected = selectable
            .iter()
            .position(|i| matches!(rows[*i], Row::Branch { .. }))
            .unwrap_or(0);
    }
    if !selectable.is_empty() && p.selected != usize::MAX {
        p.selected = p.selected.min(selectable.len() - 1);
    }

    // Open options follow their branch when the list changes under them
    // (a search, a fetch), and close when it's gone.
    if let Some(name) = p.submenu.clone() {
        let is_it =
            |i: &usize| matches!(&rows[*i], Row::Branch { branch, .. } if branch.name == name);
        if !selectable.get(p.selected).is_some_and(is_it) {
            match selectable.iter().position(is_it) {
                Some(at) => p.selected = at,
                None => p.submenu = None,
            }
        }
    }
    // A key press isn't a hover: the row under the pointer waits for it to
    // move again before its options open.
    let (moved, typed) = ctx.input(|i| {
        (
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerMoved(_))),
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)
                )
            }),
        )
    });
    if typed && let Some((_, since)) = &mut p.hovered {
        *since = None;
    }

    // The open submenu's items, if its branch is still listed.
    let sub_items = p
        .submenu
        .as_ref()
        .and_then(|name| list.iter().find(|b| &b.name == name))
        .map(|b| submenu(b, current.as_deref()));

    // Keys (the search field keeps focus).
    let (up, down, enter, right, left, esc) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowRight),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
        )
    });
    if p.prompt.is_none() {
        if esc {
            if p.submenu.is_some() {
                p.submenu = None;
            } else {
                p.close();
                return pick;
            }
        }
        if let Some(items) = &sub_items {
            // The options are open: the arrows move within them.
            let enabled: Vec<usize> = (0..items.len()).filter(|i| items[*i].1.is_ok()).collect();
            if !enabled.is_empty() && (up || down) {
                let at = enabled
                    .iter()
                    .position(|i| *i == p.sub_selected)
                    .unwrap_or(0);
                let n = enabled.len();
                let next = if down { (at + 1) % n } else { (at + n - 1) % n };
                p.sub_selected = enabled[next];
            }
        } else if !selectable.is_empty() {
            let n = selectable.len();
            if p.selected == usize::MAX && (up || down) {
                p.selected = 0;
            }
            if down {
                p.selected = (p.selected + 1) % n;
                p.submenu = None;
            }
            if up {
                p.selected = (p.selected + n - 1) % n;
                p.submenu = None;
            }
        }
    }
    let chosen = selectable.get(p.selected).map(|i| rows[*i].clone());
    // Enter in the options runs the highlighted one.
    let mut chosen_item = match &sub_items {
        Some(items) if enter && p.prompt.is_none() => items
            .get(p.sub_selected)
            .and_then(|(_, what)| what.clone().ok()),
        _ => None,
    };
    let mut activate: Option<Row> = None;
    if sub_items.is_none() && p.prompt.is_none() {
        match &chosen {
            // Enter or → on a branch opens its options (#6).
            Some(Row::Branch { branch, .. }) if enter || right => {
                p.open_submenu(branch, current.as_deref());
            }
            Some(row) if enter => activate = Some(row.clone()),
            _ => {}
        }
    }
    if left {
        p.submenu = None;
    }

    let width = 380.0;
    let pivot = if p.upwards {
        Align2::LEFT_BOTTOM
    } else {
        Align2::LEFT_TOP
    };
    let screen = ctx.content_rect();
    let anchor = egui::pos2(
        p.anchor
            .x
            .min(screen.right() - width - 8.0)
            .max(screen.left() + 8.0),
        p.anchor.y,
    );
    let mut submenu_row: Option<egui::Rect> = None;
    let now = ctx.input(|i| i.time);
    let mut hovering = false;
    let area = egui::Area::new(Id::unique("branch_popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .pivot(pivot)
        .show(ctx, |ui| {
            widgets::popup_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    // A dark, outlined field, as on the settings pages.
                    let v = ui.visuals_mut();
                    v.extreme_bg_color = c.window_bg;
                    v.text_edit_bg_color = Some(c.window_bg);
                    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered] {
                        w.bg_stroke = egui::Stroke::new(1.0, c.control_edge);
                        w.corner_radius = egui::CornerRadius::same(6);
                    }
                    v.widgets.active.corner_radius = egui::CornerRadius::same(6);
                    v.selection.stroke = egui::Stroke::new(1.0, c.accent);
                    let field = ui.add(
                        TextEdit::singleline(&mut p.query)
                            .id_salt("branch_search")
                            .hint_text(format!(
                                "{}  Search branches and actions",
                                icon::MAGNIFYING_GLASS
                            ))
                            .margin(egui::Margin::symmetric(10, 7))
                            .desired_width(width - 40.0),
                    );
                    if std::mem::take(&mut p.focus_field) {
                        field.request_focus();
                    }
                    if field.changed() {
                        p.selected = 0;
                        p.submenu = None;
                    }
                    if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Fetch").clicked() {
                        pick = Some(Pick::Run(Action::Fetch));
                    }
                });
                if let Some(action) = busy {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(widgets::dim(format!("{}…", action.label())));
                    });
                }
                if let Some(error) = &p.error {
                    ui.label(RichText::new(error).color(c.red));
                } else if branches.is_none() {
                    ui.label(widgets::dim("Listing branches…"));
                }
                ui.add_space(8.0);
                let max = (screen.height() * 0.6).min(520.0);
                // Claim the rows' height up front: the list arrives after
                // the popup first sizes itself.
                let wanted = rows.iter().map(row_height).sum::<f32>().min(max);
                egui::ScrollArea::vertical()
                    .id_salt("branch_rows")
                    .max_height(max)
                    .min_scrolled_height(wanted)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let mut index = 0;
                        // Rows out of sight are only space (#171): with
                        // thousands of branches, drawing them all took 11 ms
                        // a frame. Heights are exact, so the scrollbar is too.
                        let clip = ui.clip_rect().expand(ROW_HEIGHT * 4.0);
                        let gap = ui.spacing().item_spacing.y;
                        let mut skipped = 0.0;
                        for row in rows.iter() {
                            if let Row::Action { .. } | Row::Branch { .. } = row {
                                let top = ui.cursor().top() + skipped;
                                let h = row_height(row);
                                let keep = index == p.selected && (up || down);
                                if !keep && (top > clip.bottom() || top + h < clip.top()) {
                                    skipped += h + gap;
                                    index += 1;
                                    continue;
                                }
                            }
                            if skipped > 0.0 {
                                ui.add_space(skipped);
                                skipped = 0.0;
                            }
                            if let Row::Header(text) = row {
                                let colour = match *text {
                                    "Local" => c.green,
                                    "Remote" => c.orange,
                                    _ => c.text_dim,
                                };
                                widgets::popup_caption(ui, text, colour);
                                continue;
                            }
                            if let Row::Separator = row {
                                widgets::popup_divider(ui);
                                continue;
                            }
                            let selected = index == p.selected;
                            index += 1;
                            let r = draw_row(ui, row, selected, p, &c);
                            if selected && (up || down) {
                                r.response.scroll_to_me(None);
                            }
                            if r.star_clicked {
                                if let Row::Branch { branch, .. } = row {
                                    p.toggle_favourite(&branch.name.clone());
                                }
                            } else if r.chevron_clicked || r.response.clicked() {
                                p.selected = index - 1;
                                // A branch opens its options; the rest act.
                                if let Row::Branch { branch, .. } = row {
                                    p.open_submenu(branch, current.as_deref());
                                } else {
                                    activate = Some(row.clone());
                                }
                            }
                            if let Row::Branch { branch, .. } = row
                                && r.response.hovered()
                            {
                                hovering = true;
                                let since = match &p.hovered {
                                    Some((name, at)) if *name == branch.name => {
                                        at.or((moved && !typed).then_some(now))
                                    }
                                    _ => (moved && !typed).then_some(now),
                                };
                                p.hovered = Some((branch.name.clone(), since));
                                if let Some(since) = since
                                    && p.submenu.as_deref() != Some(branch.name.as_str())
                                {
                                    if now - since >= HOVER_SECS {
                                        p.selected = index - 1;
                                        p.open_submenu(branch, current.as_deref());
                                    } else {
                                        ctx.request_repaint_after(
                                            std::time::Duration::from_secs_f64(HOVER_SECS),
                                        );
                                    }
                                }
                            }
                            if let Row::Branch { branch, .. } = row
                                && p.submenu.as_deref() == Some(branch.name.as_str())
                                && p.selected == index - 1
                            {
                                submenu_row = Some(r.response.rect);
                            }
                        }
                        if skipped > 0.0 {
                            ui.add_space(skipped);
                        }
                        if index == 0 && branches.is_some() {
                            ui.label(widgets::dim("Nothing matches"));
                        }
                    });
            });
        });

    if !hovering {
        p.hovered = None;
    }

    // The › submenu, beside its row: to the right of the popup when it
    // fits, else to its left (the status bar's popup sits against the right
    // edge, #159), and upwards when it would run off the bottom. Its size is
    // last frame's, or a guess on the first.
    if let (Some(items), Some(row)) = (&sub_items, submenu_row) {
        let sub_id = Id::unique("branch_submenu");
        let size = ctx
            .memory(|m| m.area_rect(sub_id))
            .map(|r| r.size())
            .unwrap_or(egui::vec2(260.0, items.len() as f32 * 30.0 + 12.0));
        let popup = area.response.rect;
        let (x, left) = if popup.right() + 4.0 + size.x <= screen.right() {
            (popup.right() + 4.0, true)
        } else {
            (popup.left() - 4.0, false)
        };
        let (y, top) = if row.top() + size.y <= screen.bottom() {
            (row.top(), true)
        } else {
            (row.bottom(), false)
        };
        let pivot = match (left, top) {
            (true, true) => Align2::LEFT_TOP,
            (true, false) => Align2::LEFT_BOTTOM,
            (false, true) => Align2::RIGHT_TOP,
            (false, false) => Align2::RIGHT_BOTTOM,
        };
        let shown = egui::Area::new(sub_id)
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(x, y))
            .pivot(pivot)
            .show(ctx, |ui| {
                widgets::popup_frame().show(ui, |ui| {
                    ui.set_min_width(240.0);
                    ui.spacing_mut().button_padding = egui::vec2(10.0, 6.0);
                    ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::same(6);
                    ui.visuals_mut().widgets.active.corner_radius = egui::CornerRadius::same(6);
                    ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(6);
                    for (i, (label, what)) in items.iter().enumerate() {
                        let enabled = what.is_ok();
                        let mut b = ui.add_enabled(
                            enabled,
                            egui::Button::new(label.as_str())
                                .frame_when_inactive(false)
                                .selected(enabled && i == p.sub_selected),
                        );
                        if let Err(why) = what {
                            b = b.on_disabled_hover_text(*why);
                        }
                        if b.clicked() {
                            chosen_item = what.clone().ok();
                        }
                    }
                });
            });
        // A click on the popup raises it; the options stay above it.
        ctx.move_to_top(shown.response.layer_id);
    }
    match chosen_item {
        Some(SubPick::Compare(a, b)) => {
            pick = Some(Pick::Compare(a, b));
            p.close();
        }
        Some(SubPick::Run(action)) => {
            pick = Some(Pick::Run(action));
            p.close();
        }
        Some(SubPick::Prompt(prompt)) => {
            p.prompt = Some(prompt);
            p.close();
        }
        None => {}
    }

    // Branches open their options instead (above).
    match activate {
        Some(Row::Folder { key, .. }) => {
            if !p.collapsed.remove(&key) {
                p.collapsed.insert(key);
            }
        }
        Some(Row::Action {
            id: id @ (ActionId::Update | ActionId::Commit | ActionId::Push | ActionId::NewWorktree),
            ..
        }) => {
            use crate::commands::Cmd;
            pick = Some(Pick::Command(match id {
                ActionId::Update => Cmd::UpdateProject,
                ActionId::Commit => Cmd::Commit,
                ActionId::NewWorktree => Cmd::NewWorktree,
                _ => Cmd::Push,
            }));
            p.close();
        }
        Some(Row::Action { id, .. }) => {
            p.prompt = Some(match id {
                ActionId::CheckoutRevision => Prompt::Revision(String::new()),
                _ => Prompt::NewBranch {
                    from: None,
                    name: String::new(),
                    checkout: true,
                },
            });
            p.close();
        }
        _ => {}
    }

    // A click outside closes it.
    if p.open
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
        && !area.response.rect.contains(pos)
        && ctx
            .layer_id_at(pos)
            .is_none_or(|l| l.id != Id::unique("branch_submenu"))
    {
        p.close();
    }
    pick
}

struct Drawn {
    response: egui::Response,
    star_clicked: bool,
    chevron_clicked: bool,
}

/// An action or branch row's height, and a recent branch's (two lines).
const ROW_HEIGHT: f32 = 30.0;
const RECENT_HEIGHT: f32 = 46.0;

fn draw_row(
    ui: &mut egui::Ui,
    row: &Row,
    selected: bool,
    p: &BranchPopup,
    c: &theme::Colours,
) -> Drawn {
    let height = row_height(row);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let painter = ui.painter_at(rect);
    let hovered = response.hovered();
    if selected || hovered {
        painter.rect_filled(rect, 6, if selected { c.accent_fill } else { c.hover_bg });
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let y = rect.center().y;
    let mut star_clicked = false;
    let mut chevron_clicked = false;
    let label;
    match row {
        Row::Header(_) | Row::Separator => unreachable!(),
        Row::Action {
            icon: glyph,
            label: text,
            shortcut,
            ..
        } => {
            label = text.to_string();
            painter.text(
                egui::pos2(rect.left() + 12.0, y),
                Align2::LEFT_CENTER,
                glyph,
                font.clone(),
                c.text_dim,
            );
            painter.text(
                egui::pos2(rect.left() + 36.0, y),
                Align2::LEFT_CENTER,
                text,
                font.clone(),
                c.text,
            );
            if !shortcut.is_empty() {
                painter.text(
                    egui::pos2(rect.right() - 12.0, y),
                    Align2::RIGHT_CENTER,
                    shortcut,
                    font.clone(),
                    c.text_dim,
                );
            }
        }
        Row::Folder { key, name, depth } => {
            label = name.clone();
            let x = rect.left() + 10.0 + *depth as f32 * 14.0;
            let shut = p.collapsed.contains(key);
            widgets::disclosure(&painter, egui::pos2(x + 4.0, y), !shut, c.text_dim);
            painter.text(
                egui::pos2(x + 16.0, y),
                Align2::LEFT_CENTER,
                format!("{} {name}", icon::FOLDER),
                font.clone(),
                c.text,
            );
        }
        Row::Branch {
            branch,
            depth,
            recent,
        } => {
            label = branch.name.clone();
            let x = rect.left() + 12.0 + *depth as f32 * 14.0;
            // ★ for favourites (click to toggle); the current branch is
            // marked with a tag icon instead.
            let star_rect =
                egui::Rect::from_center_size(egui::pos2(x + 8.0, y), egui::vec2(16.0, 16.0));
            let fav = p.is_favourite(&branch.name);
            let (glyph, colour) = if branch.current {
                (icon::TAG, c.accent)
            } else if fav {
                (icon::STAR, c.orange)
            } else if hovered || selected {
                (icon::STAR, c.text_dim.gamma_multiply(0.6))
            } else {
                (icon::GIT_BRANCH, c.text_dim)
            };
            painter.text(
                star_rect.center(),
                Align2::CENTER_CENTER,
                glyph,
                font.clone(),
                colour,
            );
            if !branch.current && !branch.remote {
                let star = ui.interact(star_rect, response.id.with("star"), egui::Sense::click());
                star_clicked = star.clicked();
            }
            let name = branch.name.rsplit('/').next().unwrap_or(&branch.name);
            let shown = if *depth == 0 {
                branch.name.as_str()
            } else {
                name
            };
            // Right side: counts, upstream, ›.
            let chevron = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 10.0, y),
                egui::vec2(18.0, height),
            );
            painter.text(
                chevron.center(),
                Align2::CENTER_CENTER,
                icon::CARET_RIGHT,
                font.clone(),
                c.text_dim,
            );
            chevron_clicked = ui
                .interact(chevron, response.id.with("more"), egui::Sense::click())
                .clicked();
            let left = (x + 24.0).min(chevron.left());
            if *recent {
                // Two lines, as the provider list: the name, then where it stands.
                let lines = |top: f32, bottom: f32| {
                    egui::Rect::from_min_max(
                        egui::pos2(left, top),
                        egui::pos2(chevron.left() - 4.0, bottom),
                    )
                };
                row_text(
                    &painter,
                    shown,
                    lines(rect.top() + 4.0, rect.center().y + 1.0),
                    &font,
                    if branch.current { c.accent } else { c.text },
                    false,
                );
                let small = egui::FontId::new(font.size * 0.86, font.family.clone());
                row_text(
                    &painter,
                    &about(branch),
                    lines(rect.center().y + 1.0, rect.bottom() - 4.0),
                    &small,
                    if branch.gone { c.red } else { c.text_dim },
                    false,
                );
            } else {
                let available = (chevron.left() - 4.0 - left).max(0.0);
                let count = counts(branch);
                let count_width = if count.is_empty() {
                    0.0
                } else {
                    (painter
                        .layout_no_wrap(count.clone(), font.clone(), c.cyan)
                        .size()
                        .x
                        + 8.0)
                        .min(available * 0.25)
                };
                let right = left + available - count_width;
                let upstream = branch.upstream.as_ref().map(|up| {
                    if branch.gone {
                        format!("{up} (gone)")
                    } else {
                        up.clone()
                    }
                });
                let upstream_width = upstream.as_ref().map_or(0.0, |text| {
                    painter
                        .layout_no_wrap(text.clone(), font.clone(), c.text_dim)
                        .size()
                        .x
                        .min((right - left) * 0.42)
                });
                let upstream_left = right - upstream_width;
                let name_right = if upstream.is_some() {
                    (upstream_left - 8.0).max(left)
                } else {
                    right
                };
                let column = |from: f32, to: f32| {
                    egui::Rect::from_min_max(
                        egui::pos2(from, rect.top()),
                        egui::pos2(to.max(from), rect.bottom()),
                    )
                };
                row_text(
                    &painter,
                    shown,
                    column(left, name_right),
                    &font,
                    if branch.current { c.accent } else { c.text },
                    false,
                );
                if let Some(upstream) = upstream {
                    row_text(
                        &painter,
                        &upstream,
                        column(upstream_left, right),
                        &font,
                        if branch.gone { c.red } else { c.text_dim },
                        true,
                    );
                }
                if !count.is_empty() {
                    row_text(
                        &painter,
                        &count,
                        column(right + 4.0, left + available),
                        &font,
                        c.cyan,
                        true,
                    );
                }
            }
        }
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = if let Row::Branch { branch, .. } = row {
        let mut description = branch.name.clone();
        if let Some(upstream) = &branch.upstream {
            description.push_str(&format!(
                "\nUpstream: {upstream}{}",
                if branch.gone { " (gone)" } else { "" }
            ));
        }
        let counts = counts(branch);
        if !counts.is_empty() {
            description.push_str(&format!("\n{counts}"));
        }
        response.on_hover_text(description)
    } else {
        response
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    Drawn {
        response,
        star_clicked,
        chevron_clicked,
    }
}

/// Keep each label inside its column and elide long names on one row.
fn row_text(
    painter: &egui::Painter,
    text: &str,
    rect: egui::Rect,
    font: &egui::FontId,
    colour: egui::Color32,
    right: bool,
) {
    if rect.width() <= 0.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font.clone(), colour);
    job.wrap = egui::text::TextWrapping {
        max_width: rect.width(),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let galley = painter.layout_job(job);
    let x = if right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    let position = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
    painter
        .with_clip_rect(rect.intersect(painter.clip_rect()))
        .galley(position, galley, colour);
}

/// Draw the open prompt (new branch, rename, revision, force delete).
fn prompt(ctx: &egui::Context, p: &mut BranchPopup) -> Option<Pick> {
    let prompt = p.prompt.as_mut()?;
    let mut pick = None;
    let mut done = false;
    // The prompt that follows this one, if any.
    let mut next = None;
    let modal = dialog::show(ctx, "branch_prompt", 420.0, |ui| {
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        match prompt {
            Prompt::NewBranch {
                from,
                name,
                checkout,
            } => {
                let title = match from {
                    Some(f) => format!("New branch from {f}"),
                    None => "New branch".to_owned(),
                };
                dialog::header(ui, dialog::icon::BRANCH, Tone::Ask, title);
                let field = ui.add(
                    TextEdit::singleline(name)
                        .hint_text("Branch name")
                        .desired_width(f32::INFINITY),
                );
                field.request_focus();
                widgets::checkbox(ui, egui::Checkbox::new(checkout, "Checkout branch"));
                let ok = !name.trim().is_empty();
                dialog::footer(ui, |ui| {
                    if dialog::button(ui, "Create", Button::Main, ok).clicked() || (enter && ok) {
                        pick = Some(Pick::Run(Action::NewBranch {
                            name: name.trim().to_owned(),
                            from: from.clone(),
                            checkout: *checkout,
                        }));
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
            Prompt::Rename { from, to } => {
                dialog::header(
                    ui,
                    dialog::icon::BRANCH,
                    Tone::Ask,
                    format!("Rename {from}"),
                );
                ui.add(TextEdit::singleline(to).desired_width(f32::INFINITY))
                    .request_focus();
                let ok = !to.trim().is_empty() && to.trim() != from;
                dialog::footer(ui, |ui| {
                    if dialog::button(ui, "Rename", Button::Main, ok).clicked() || (enter && ok) {
                        pick = Some(Pick::Run(Action::Rename {
                            from: from.clone(),
                            to: to.trim().to_owned(),
                        }));
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
            Prompt::Revision(rev) => {
                dialog::header(
                    ui,
                    dialog::icon::BRANCH,
                    Tone::Ask,
                    "Checkout tag or revision",
                );
                ui.add(
                    TextEdit::singleline(rev)
                        .hint_text("v1.2.0, a1b2c3d, HEAD~2…")
                        .desired_width(f32::INFINITY),
                )
                .request_focus();
                dialog::note(
                    ui,
                    egui_phosphor::regular::INFO,
                    "Checks out without a branch (detached HEAD).",
                );
                let ok = !rev.trim().is_empty();
                dialog::footer(ui, |ui| {
                    if dialog::button(ui, "Checkout", Button::Main, ok).clicked() || (enter && ok) {
                        pick = Some(Pick::Run(Action::Checkout(rev.trim().to_owned())));
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
            Prompt::LeaveCommits { target, why } => {
                dialog::header(
                    ui,
                    dialog::icon::DELETE,
                    Tone::Danger,
                    "Leave these commits behind?",
                );
                dialog::text(
                    ui,
                    format!(
                        "{why}\n\nThey'd only be reachable from the reflog. A branch keeps them."
                    ),
                );
                dialog::footer(ui, |ui| {
                    if dialog::button(ui, "Leave Them", Button::Danger, true).clicked() {
                        pick = Some(Pick::Run(Action::CheckoutLeaving(target.clone())));
                        done = true;
                    }
                    if dialog::button(ui, "Create Branch…", Button::Main, true).clicked() {
                        next = Some(Prompt::NewBranch {
                            from: None,
                            name: String::new(),
                            checkout: true,
                        });
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
            Prompt::Rewritten { why, push } => {
                dialog::header(
                    ui,
                    dialog::icon::BRANCH,
                    Tone::Danger,
                    "Someone rewrote the remote branch",
                );
                dialog::text(
                    ui,
                    format!(
                        "{why}\n\nRebase puts your own commits on top of theirs and leaves those out. Merge keeps them{}.",
                        if *push { ", and pushes them back" } else { "" }
                    ),
                );
                dialog::footer(ui, |ui| {
                    if dialog::button(ui, "Rebase Mine onto Theirs", Button::Main, true).clicked() {
                        pick = Some(Pick::Run(Action::Resume {
                            rebase: true,
                            push: *push,
                        }));
                        done = true;
                    }
                    if dialog::button(ui, "Merge Anyway", Button::Danger, true).clicked() {
                        pick = Some(Pick::Run(Action::Resume {
                            rebase: false,
                            push: *push,
                        }));
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
            Prompt::Gone {
                branch,
                why,
                merged_into,
            } => {
                dialog::header(
                    ui,
                    dialog::icon::BRANCH,
                    Tone::Ask,
                    format!("{branch} was deleted on the remote"),
                );
                dialog::text(
                    ui,
                    match merged_into {
                        Some(onto) => format!(
                            "{why}\n\nDelete This Branch checks out {onto}, brings it up to date and deletes {branch}. Or push it again, as a new branch there."
                        ),
                        None => format!(
                            "{why}\n\nIf it was merged, check out another branch and delete this one. Or push it again, as a new branch there."
                        ),
                    },
                );
                dialog::footer(ui, |ui| {
                    if let Some(onto) = merged_into
                        && dialog::button(ui, "Delete This Branch", Button::Main, true).clicked()
                    {
                        pick = Some(Pick::Run(Action::DeleteMerged {
                            branch: branch.clone(),
                            onto: onto.clone(),
                        }));
                        done = true;
                    }
                    let push = if merged_into.is_some() {
                        Button::Plain
                    } else {
                        Button::Main
                    };
                    if dialog::button(ui, "Push as a New Branch", push, true).clicked() {
                        pick = Some(Pick::Run(Action::PushWith {
                            branch: branch.clone(),
                            force_with_lease: false,
                            set_upstream: true,
                        }));
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
            Prompt::ForceDelete(name) => {
                dialog::header(
                    ui,
                    dialog::icon::DELETE,
                    Tone::Danger,
                    format!("Delete {name} anyway?"),
                );
                dialog::text(
                    ui,
                    "It has commits that aren't merged anywhere else. They'll only be reachable from the reflog.",
                );
                dialog::footer(ui, |ui| {
                    if dialog::button(ui, "Delete", Button::Danger, true).clicked() {
                        pick = Some(Pick::Run(Action::Delete {
                            name: name.clone(),
                            force: true,
                        }));
                        done = true;
                    }
                    if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                        done = true;
                    }
                });
            }
        }
    });
    if modal.should_close() {
        done = true;
    }
    if done {
        p.prompt = next;
    }
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(name: &str, remote: bool, current: bool) -> Branch {
        Branch {
            name: name.into(),
            remote,
            current,
            upstream: None,
            ahead: 0,
            behind: 0,
            gone: false,
        }
    }

    fn labels(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Header(h) => format!("# {h}"),
                Row::Separator => "---".to_owned(),
                Row::Action { label, .. } => format!("> {label}"),
                Row::Folder { name, depth, .. } => format!("{}{name}/", "  ".repeat(*depth)),
                Row::Branch { branch, depth, .. } => {
                    format!(
                        "{}{}",
                        "  ".repeat(*depth),
                        branch.name.rsplit('/').next().unwrap()
                    )
                }
            })
            .collect()
    }

    fn list() -> Vec<Branch> {
        vec![
            b("feat/login", false, false),
            b("feat/ui/menu", false, false),
            b("fix/typo", false, false),
            b("main", false, true),
            b("origin/feat/login", true, false),
            b("origin/main", true, false),
        ]
    }

    #[test]
    fn branches_group_into_folders_with_recent_first() {
        let p = BranchPopup::default();
        let rows = labels(&p.rows(&list(), &["fix/typo".into(), "main".into()]));
        let from = rows.iter().position(|r| r == "# Recent").unwrap();
        assert_eq!(
            rows[from..],
            [
                "# Recent",
                "main",
                "typo",
                "---",
                "# Local",
                "feat/",
                "  login",
                "  ui/",
                "    menu",
                "fix/",
                "  typo",
                "main",
                "---",
                "# Remote",
                "origin/",
                "  feat/",
                "    login",
                "  main",
            ]
        );
    }

    #[test]
    fn recent_branches_say_where_they_stand() {
        let mut main = b("main", false, true);
        main.upstream = Some("origin/main".into());
        assert_eq!(about(&main), "origin/main · up to date");
        main.ahead = 2;
        main.behind = 1;
        assert_eq!(about(&main), "origin/main · 2 ahead, 1 behind");
        main.gone = true;
        assert_eq!(about(&main), "origin/main is gone");
        assert_eq!(about(&b("fix/typo", false, false)), "Not pushed yet");
        let recent = Row::Branch {
            branch: main.clone(),
            depth: 0,
            recent: true,
        };
        let local = Row::Branch {
            branch: main,
            depth: 0,
            recent: false,
        };
        assert!(row_height(&recent) > row_height(&local), "two lines");
    }

    #[test]
    fn folders_collapse_and_search_flattens() {
        let mut p = BranchPopup::default();
        p.collapsed.insert("Local/feat".into());
        let rows = labels(&p.rows(&list(), &[]));
        let local = rows.iter().position(|r| r == "# Local").unwrap();
        assert_eq!(
            rows[local + 1..local + 3],
            ["feat/", "fix/"],
            "feat's branches hidden"
        );
        p.query = "login".into();
        let rows = labels(&p.rows(&list(), &[]));
        assert_eq!(rows, ["login", "login"], "local and remote, flat");
        p.query = "new br".into();
        assert!(labels(&p.rows(&list(), &[])).contains(&"> New Branch…".to_owned()));
    }

    #[test]
    fn sections_are_split_by_lines_but_search_is_not() {
        let p = BranchPopup::default();
        let rows = labels(&p.rows(&list(), &[]));
        assert_eq!(
            rows[..7],
            [
                "> Update Project…",
                "> Commit…",
                "> Push…",
                "---",
                "> New Branch…",
                "> New Worktree…",
                "> Checkout Tag or Revision…",
            ]
        );
        for (i, r) in rows.iter().enumerate() {
            if r.starts_with("# ") {
                assert_eq!(rows[i - 1], "---", "a line above {r}: {rows:?}");
            }
            if r == "---" {
                assert_ne!(
                    rows.get(i + 1).map(String::as_str),
                    Some("---"),
                    "no double lines: {rows:?}"
                );
            }
        }
        assert_ne!(rows.last().unwrap(), "---", "no trailing line");
        let p = BranchPopup {
            query: "login".into(),
            ..Default::default()
        };
        let found = labels(&p.rows(&list(), &[]));
        assert!(
            !found.contains(&"---".to_owned()),
            "search is flat: {found:?}"
        );
    }

    #[test]
    fn long_branch_labels_have_disjoint_clipped_columns() {
        for width in [180.0, 380.0] {
            for size in [13.0, 20.0] {
                let ctx = egui::Context::default();
                let mut branch = b("feat/41-paa-v1-migration-with-a-long-name", false, false);
                branch.upstream = Some("origin/feat/41-paa-v1-migration-with-a-long-name".into());
                branch.ahead = 123;
                branch.behind = 456;
                branch.gone = true;
                let row = Row::Branch {
                    branch,
                    depth: 2,
                    recent: false,
                };
                let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    ui.style_mut()
                        .text_styles
                        .insert(egui::TextStyle::Body, egui::FontId::monospace(size));
                    ui.set_width(width);
                    draw_row(ui, &row, false, &BranchPopup::default(), &theme::c());
                });
                let columns: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|shape| {
                        let egui::Shape::Text(text) = &shape.shape else {
                            return None;
                        };
                        (text.galley.job.text.contains("41-paa")
                            || text.galley.job.text.contains("123"))
                        .then_some((shape.clip_rect, &text.galley))
                    })
                    .collect();
                assert_eq!(columns.len(), 3);
                for (rect, galley) in &columns {
                    assert_eq!(galley.rows.len(), 1);
                    assert!(galley.size().x <= rect.width() + 0.1);
                }
                assert!(columns[0].0.right() < columns[1].0.left());
                assert!(columns[1].0.right() < columns[2].0.left());
                output.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn submenu_offers_what_applies() {
        let mut feat = b("feat/login", false, false);
        feat.upstream = Some("origin/feat/login".into());
        let items = submenu(&feat, Some("main"));
        let enabled: Vec<&str> = items
            .iter()
            .filter(|(_, w)| w.is_ok())
            .map(|(l, _)| l.as_str())
            .collect();
        assert_eq!(
            enabled,
            [
                "Checkout",
                "New Branch from 'feat/login'…",
                "Checkout and Rebase onto 'main'",
                "Rebase 'main' onto 'feat/login'",
                "Merge 'feat/login' into 'main'",
                "Compare with 'main'",
                "Show Diff with Working Tree",
                "Update",
                "Push",
                "Rename…",
                "Delete",
            ]
        );
        let main = submenu(&b("main", false, true), Some("main"));
        assert!(
            main.iter().any(|(l, w)| l == "Delete" && w.is_err()),
            "not the current one"
        );
        let remote = submenu(&b("origin/x", true, false), Some("main"));
        assert!(!remote.iter().any(|(l, _)| l == "Rename…"));
    }
}
