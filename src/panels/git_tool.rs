//! The Git tool window (#17, ⌘9): the **Log** (commit graph, filters,
//! the selected commit's details; a file opens its diff) and the
//! **Worktrees** (list, add, open in a new window, remove).

use super::dialog::{self, Button, Tone};
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, RichText, TextEdit, Ui, pos2, vec2};
use egui_phosphor::regular as icon;

use super::diff::Load;
use super::side_panel::header;
use crate::git::history::{self, Commit, Details, Filter, GraphRow};
use crate::git::worktree::{self, Worktree};
use crate::git::{Action, Branch, Repo};
use crate::{theme, widgets};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Log,
    Worktrees,
}

/// The Add Worktree prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddPrompt {
    pub branch: String,
    pub new: bool,
    pub path: String,
    /// The path was typed (don't overwrite it with the default).
    edited: bool,
    /// Put the cursor in the branch field (just opened).
    focus: bool,
}

type Log = (Filter, Option<String>, Load<(Vec<Commit>, Vec<String>)>);

#[derive(Default)]
pub struct GitTool {
    pub tab: Tab,
    pub filter: Filter,
    /// The log: what it was loaded for (filter, HEAD), the commits and
    /// their graph.
    log: Option<Log>,
    /// A newer log on its way. The old one stays up until it's here, so
    /// the rows and details don't blink and clicks aren't lost (#46).
    next: Option<Log>,
    /// Load the log again even though nothing seems to have changed.
    reload: bool,
    graph: Vec<GraphRow>,
    pub selected: Option<String>,
    details: Option<(String, Load<Details>)>,
    worktrees: Option<Load<Vec<Worktree>>>,
    pub add: Option<AddPrompt>,
    /// Removing: the worktree and whether it has uncommitted work.
    confirm_remove: Option<(Worktree, bool)>,
}

/// What the tool asks the app to do.
pub enum GitToolAction {
    /// Compare a commit's file with its first parent.
    Diff {
        left: String,
        right: String,
        path: PathBuf,
    },
    Run(Action),
    OpenWindow(PathBuf),
}

impl GitTool {
    /// Load the worktrees again (after adding or removing one).
    pub fn refresh_worktrees(&mut self) {
        self.worktrees = None;
    }

    /// The log for one file or folder, relative to the repository (#66).
    pub fn show_history(&mut self, path: &Path) {
        self.tab = Tab::Log;
        self.filter = Filter {
            path: path.to_string_lossy().replace('\\', "/"),
            ..Default::default()
        };
        self.selected = None;
    }

    /// Open the Add Worktree prompt (from the branch popup).
    pub fn new_worktree(&mut self) {
        self.tab = Tab::Worktrees;
        self.add = Some(AddPrompt {
            new: true,
            focus: true,
            ..Default::default()
        });
    }

    /// The log, once it's up to date.
    #[cfg(test)]
    pub fn commits(&self) -> Option<Vec<Commit>> {
        match &self.log {
            Some((_, _, Load::Ready((c, _)))) if self.next.is_none() => Some(c.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn worktree_list(&mut self) -> Option<Vec<Worktree>> {
        let load = self.worktrees.as_mut()?;
        load.poll();
        match load {
            Load::Ready(w) => Some(w.clone()),
            _ => None,
        }
    }
}

const LANE: f32 = 12.0;

fn lane_colour(lane: usize, c: &theme::Colours) -> Color32 {
    [c.cyan, c.green, c.orange, c.purple, c.pink, c.red][lane % 6]
}

pub fn show(
    ui: &mut Ui,
    t: &mut GitTool,
    repo: &Repo,
    root: &Path,
    branches: &[Branch],
) -> Option<GitToolAction> {
    let mut action = None;
    header(ui, |ui| {
        if widgets::pill(ui, "Log", t.tab == Tab::Log).clicked() {
            t.tab = Tab::Log;
        }
        if widgets::pill(ui, "Worktrees", t.tab == Tab::Worktrees).clicked() {
            t.tab = Tab::Worktrees;
        }
    });
    match t.tab {
        Tab::Log => log_tab(ui, t, repo, branches, &mut action),
        Tab::Worktrees => worktrees_tab(ui, t, repo, root, branches, &mut action),
    }
    action
}

fn log_tab(
    ui: &mut Ui,
    t: &mut GitTool,
    repo: &Repo,
    branches: &[Branch],
    action: &mut Option<GitToolAction>,
) {
    let c = theme::c();
    // Filters.
    ui.horizontal(|ui| {
        let label = t
            .filter
            .branch
            .clone()
            .unwrap_or_else(|| "All branches".into());
        egui::ComboBox::from_id_salt("log_branch")
            .selected_text(format!("{} {label}", icon::GIT_BRANCH))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut t.filter.branch, None, "All branches");
                for b in branches {
                    ui.selectable_value(&mut t.filter.branch, Some(b.name.clone()), &b.name);
                }
            });
        ui.add(
            TextEdit::singleline(&mut t.filter.author)
                .hint_text("Author")
                .desired_width(110.0),
        );
        ui.add(
            TextEdit::singleline(&mut t.filter.path)
                .hint_text("Path")
                .desired_width(140.0),
        );
        ui.add(
            TextEdit::singleline(&mut t.filter.text)
                .hint_text("Text or hash")
                .desired_width(140.0),
        );
        let filtered = t.filter != Filter::default();
        if ui
            .add_enabled(filtered, egui::Button::new("Clear"))
            .clicked()
        {
            t.filter = Filter::default();
        }
        if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Refresh").clicked() {
            t.reload = true;
        }
        if t.next.is_some() && t.log.is_some() {
            ui.add(egui::Spinner::new().size(12.0));
        }
    });
    // (Re)load when the filter or HEAD changes.
    let head = repo.head();
    let stale = t
        .next
        .as_ref()
        .or(t.log.as_ref())
        .is_none_or(|(f, h, _)| *f != t.filter || *h != head);
    if stale || std::mem::take(&mut t.reload) {
        let f = t.filter.clone();
        t.next = Some((
            t.filter.clone(),
            head,
            Load::Waiting(repo.read(move |top| history::log(top, &f))),
        ));
    }
    if let Some((_, _, load)) = &mut t.next {
        load.poll();
        if !matches!(load, Load::Waiting(_)) {
            t.log = t.next.take();
            t.graph.clear();
        }
    }
    let Some((_, _, load)) = &t.log else {
        ui.add(egui::Spinner::new());
        return;
    };
    let commits = match load {
        Load::Waiting(_) => return,
        Load::Error(e) => {
            ui.label(RichText::new(e.as_str()).color(c.red));
            return;
        }
        Load::Ready((commits, skipped)) => {
            if !skipped.is_empty() {
                ui.label(RichText::new(format!(
                    "Left out, pointing at a missing commit: {}. Run git fsck to see what's damaged.",
                    skipped.join(", ")
                ))
                .color(c.red));
            }
            commits.clone()
        }
    };
    if t.graph.len() != commits.len() {
        t.graph = history::graph(&commits);
    }
    if commits.is_empty() {
        ui.label(widgets::dim("No commits match"));
        return;
    }
    let width = ui.available_width();
    let list_w = (width * 0.6).max(300.0);
    ui.horizontal_top(|ui| {
        // The list.
        // Top to bottom inside the side-by-side row (a plain allocate_ui
        // would inherit the row's left-to-right layout).
        ui.allocate_ui_with_layout(
            vec2(list_w, ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let lanes = t.graph.iter().map(|g| g.width).max().unwrap_or(1).min(12);
                let graph_w = lanes as f32 * LANE + 8.0;
                let row_height = theme::panel_row_height(ui);
                egui::ScrollArea::vertical()
                    .id_salt("log_rows")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_height, commits.len(), |ui, range| {
                        for i in range {
                            let commit = &commits[i];
                            let row = &t.graph[i];
                            let (rect, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), row_height),
                                egui::Sense::click(),
                            );
                            let painter = ui.painter_at(rect);
                            let selected = t.selected.as_deref() == Some(commit.hash.as_str());
                            if selected || response.hovered() {
                                painter.rect_filled(
                                    rect,
                                    3,
                                    if selected { c.accent_fill } else { c.hover_bg },
                                );
                            }
                            let x = |lane: usize| rect.left() + 6.0 + lane as f32 * LANE;
                            let y = rect.center().y;
                            for &lane in &row.incoming {
                                if lane < 12 {
                                    painter.line_segment(
                                        [pos2(x(lane), rect.top()), pos2(x(lane), y)],
                                        egui::Stroke::new(1.5, lane_colour(lane, &c)),
                                    );
                                }
                            }
                            for &(from, to) in &row.edges {
                                if from < 12 && to < 12 {
                                    painter.line_segment(
                                        [pos2(x(from), y), pos2(x(to), rect.bottom())],
                                        egui::Stroke::new(1.5, lane_colour(to, &c)),
                                    );
                                }
                            }
                            let node = pos2(x(row.lane.min(11)), y);
                            if commit.parents.len() > 1 {
                                painter.circle_stroke(
                                    node,
                                    4.0,
                                    egui::Stroke::new(1.5, lane_colour(row.lane, &c)),
                                );
                            } else {
                                painter.circle_filled(node, 4.0, lane_colour(row.lane, &c));
                            }
                            // Subject with ref badges, then author and date.
                            let font = egui::TextStyle::Body.resolve(ui.style());
                            let mut tx = rect.left() + graph_w;
                            for r in &commit.refs {
                                use crate::git::history::RefKind;
                                let label = r.name.as_str();
                                let colour = match r.kind {
                                    RefKind::Tag => c.orange,
                                    RefKind::Remote => c.purple,
                                    RefKind::Local | RefKind::Head => c.green,
                                };
                                let galley =
                                    painter.layout_no_wrap(label.to_owned(), font.clone(), colour);
                                let badge = egui::Rect::from_min_size(
                                    pos2(tx, y - galley.size().y / 2.0 - 1.0),
                                    galley.size() + vec2(8.0, 2.0),
                                );
                                painter.rect_stroke(
                                    badge,
                                    3,
                                    egui::Stroke::new(1.0, colour),
                                    egui::StrokeKind::Inside,
                                );
                                painter.galley(badge.min + vec2(4.0, 1.0), galley, colour);
                                tx = badge.right() + 4.0;
                            }
                            let right = rect.right() - 6.0;
                            let date = painter.text(
                                pos2(right, y),
                                Align2::RIGHT_CENTER,
                                &commit.when,
                                font.clone(),
                                c.text_dim,
                            );
                            let author_right = date.left() - 10.0;
                            let author = painter.text(
                                pos2(author_right, y),
                                Align2::RIGHT_CENTER,
                                &commit.author,
                                font.clone(),
                                c.text_dim,
                            );
                            painter
                                .with_clip_rect(egui::Rect::from_x_y_ranges(
                                    tx..=author.left() - 8.0,
                                    rect.y_range(),
                                ))
                                .text(
                                    pos2(tx, y),
                                    Align2::LEFT_CENTER,
                                    &commit.subject,
                                    font,
                                    c.text,
                                );
                            let response = response
                                .on_hover_text(format!("{}  {}", commit.short, commit.subject));
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    commit.subject.clone(),
                                )
                            });
                            if response.clicked() {
                                t.selected = Some(commit.hash.clone());
                            }
                        }
                    });
            },
        );
        ui.separator();
        // The selected commit.
        ui.vertical(|ui| {
            let Some(hash) = t.selected.clone() else {
                ui.label(widgets::dim("Select a commit to see its details"));
                return;
            };
            if t.details.as_ref().is_none_or(|(h, _)| *h != hash) {
                let h = hash.clone();
                t.details = Some((
                    hash.clone(),
                    Load::Waiting(repo.read(move |top| history::details(top, &h))),
                ));
            }
            let Some((_, load)) = &mut t.details else {
                return;
            };
            load.poll();
            match load {
                Load::Waiting(_) => {
                    ui.add(egui::Spinner::new());
                }
                Load::Error(e) => {
                    ui.label(RichText::new(e.as_str()).color(c.red));
                }
                Load::Ready(d) => {
                    egui::ScrollArea::vertical()
                        .id_salt("log_details")
                        .show(ui, |ui| {
                            ui.label(RichText::new(&d.message).strong());
                            ui.add_space(4.0);
                            ui.label(widgets::dim(format!("{} <{}>", d.author, d.email)));
                            ui.label(widgets::dim(&d.date));
                            ui.label(widgets::dim(&d.hash[..d.hash.len().min(12)]));
                            if d.parents.len() > 1 {
                                let parents: Vec<&str> =
                                    d.parents.iter().map(|p| &p[..p.len().min(8)]).collect();
                                ui.label(widgets::dim(format!(
                                    "Merge of {}",
                                    parents.join(" and ")
                                )));
                            }
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} file{}",
                                    d.files.len(),
                                    if d.files.len() == 1 { "" } else { "s" }
                                ))
                                .small()
                                .color(c.text_dim),
                            );
                            for (status, path) in &d.files {
                                let colour = match status.as_str() {
                                    "A" => c.green,
                                    "D" => c.text_dim,
                                    _ => c.cyan,
                                };
                                let row = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("{status}  {path}"))
                                                .color(colour),
                                        )
                                        .frame_when_inactive(false),
                                    )
                                    .on_hover_text("Show the diff");
                                if row.clicked() {
                                    let left =
                                        d.parents.first().cloned().unwrap_or_else(|| "HEAD".into());
                                    *action = Some(GitToolAction::Diff {
                                        left,
                                        right: d.hash.clone(),
                                        path: PathBuf::from(path),
                                    });
                                }
                            }
                        });
                }
            }
        });
    });
}

fn worktrees_tab(
    ui: &mut Ui,
    t: &mut GitTool,
    repo: &Repo,
    root: &Path,
    branches: &[Branch],
    action: &mut Option<GitToolAction>,
) {
    let c = theme::c();
    ui.horizontal(|ui| {
        if ui.button(format!("{} Add Worktree…", icon::PLUS)).clicked() {
            t.new_worktree();
        }
        if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Refresh").clicked() {
            t.worktrees = None;
        }
    });
    if t.worktrees.is_none() {
        t.worktrees = Some(Load::Waiting(repo.read(worktree::list)));
    }
    let Some(load) = &mut t.worktrees else { return };
    load.poll();
    match load {
        Load::Waiting(_) => {
            ui.add(egui::Spinner::new());
        }
        Load::Error(e) => {
            ui.label(RichText::new(e.as_str()).color(c.red));
        }
        Load::Ready(list) => {
            let here = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            for w in list.clone() {
                let this = w.path.canonicalize().unwrap_or_else(|_| w.path.clone()) == here;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::TREE_STRUCTURE).color(c.text_dim));
                    ui.label(
                        RichText::new(
                            w.branch
                                .clone()
                                .unwrap_or_else(|| format!("detached {}", w.head)),
                        )
                        .strong(),
                    );
                    ui.label(widgets::dim(crate::projects::tilde(&w.path)));
                    if w.main {
                        ui.label(RichText::new("main worktree").small().color(c.cyan));
                    }
                    if this {
                        ui.label(RichText::new("this window").small().color(c.green));
                    }
                    if w.prunable {
                        ui.label(RichText::new("folder missing").small().color(c.orange));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_remove = !w.main && !this;
                        if ui
                            .add_enabled(can_remove, egui::Button::new("Remove…"))
                            .on_disabled_hover_text(if w.main {
                                "The main worktree can't be removed"
                            } else {
                                "This window is using it"
                            })
                            .clicked()
                        {
                            let dirty = worktree::dirty(&w.path);
                            t.confirm_remove = Some((w.clone(), dirty));
                        }
                        if ui
                            .add_enabled(
                                !this && !w.prunable,
                                egui::Button::new("Open in New Window"),
                            )
                            .clicked()
                        {
                            *action = Some(GitToolAction::OpenWindow(w.path.clone()));
                        }
                    });
                });
            }
        }
    }
    // Add.
    if let Some(prompt) = &mut t.add {
        let mut done = false;
        let modal = dialog::show(ui.ctx(), "add_worktree", 480.0, |ui| {
            dialog::header(ui, dialog::icon::WORKTREE, Tone::Ask, "New worktree");
            ui.horizontal(|ui| {
                ui.label("Branch");
                let field = ui.add(
                    TextEdit::singleline(&mut prompt.branch)
                        .hint_text("feature/x")
                        .desired_width(220.0),
                );
                if std::mem::take(&mut prompt.focus) {
                    field.request_focus();
                }
                widgets::checkbox(ui, egui::Checkbox::new(&mut prompt.new, "Create it"));
            });
            if !prompt.new {
                ui.horizontal_wrapped(|ui| {
                    for b in branches.iter().filter(|b| !b.remote && !b.current).take(8) {
                        if ui.small_button(&b.name).clicked() {
                            prompt.branch = b.name.clone();
                        }
                    }
                });
            }
            if !prompt.edited {
                prompt.path = if prompt.branch.trim().is_empty() {
                    String::new()
                } else {
                    worktree::default_path(root, prompt.branch.trim())
                        .display()
                        .to_string()
                };
            }
            ui.horizontal(|ui| {
                ui.label("Folder");
                if ui
                    .add(TextEdit::singleline(&mut prompt.path).desired_width(360.0))
                    .changed()
                {
                    prompt.edited = true;
                }
            });
            let ok = !prompt.branch.trim().is_empty() && !prompt.path.trim().is_empty();
            dialog::footer(ui, |ui| {
                if dialog::button(ui, "Create", Button::Main, ok).clicked() {
                    *action = Some(GitToolAction::Run(Action::AddWorktree {
                        path: PathBuf::from(prompt.path.trim()),
                        branch: prompt.branch.trim().to_owned(),
                        new: prompt.new,
                    }));
                    done = true;
                }
                if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                    done = true;
                }
            });
        });
        if done || modal.should_close() {
            t.add = None;
        }
    }
    // Remove.
    if let Some((w, dirty)) = t.confirm_remove.clone() {
        let mut done = false;
        let modal = dialog::show(ui.ctx(), "remove_worktree", 460.0, |ui| {
            dialog::header(
                ui,
                dialog::icon::DELETE,
                Tone::Danger,
                "Remove this worktree?",
            );
            dialog::well(ui, |ui| {
                ui.label(RichText::new(crate::projects::tilde(&w.path)).color(c.text));
            });
            if dirty {
                dialog::undo_note(
                    ui,
                    false,
                    "It has uncommitted changes. Removing it deletes them.",
                );
            } else {
                dialog::text(ui, "Its folder is deleted; the branch stays.");
            }
            dialog::footer(ui, |ui| {
                let label = if dirty { "Remove Anyway" } else { "Remove" };
                if dialog::button(ui, label, Button::Danger, true).clicked() {
                    *action = Some(GitToolAction::Run(Action::RemoveWorktree {
                        path: w.path.clone(),
                        force: dirty,
                    }));
                    done = true;
                }
                if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                    done = true;
                }
            });
        });
        if done || modal.should_close() {
            t.confirm_remove = None;
        }
    }
}
