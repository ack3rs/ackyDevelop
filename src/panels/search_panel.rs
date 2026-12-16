//! The Find in Files panel (⇧⌘F, #29) in the bottom area: a query with the
//! find bar's options, results grouped by file, and Replace in Files.
//!
//! Searching restarts (on a background thread) whenever the query changes.
//! Clicking a line opens the file there with the match selected. Replace
//! asks first; open files are edited in the editor as one undoable step
//! each, closed files are written only if unchanged since the search.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, RichText, TextEdit, Ui};

use super::editor::EditorState;
use super::side_panel::header;
use crate::find::Query;
use crate::search::{self, FileHits, Msg, Search};
use crate::{theme, widgets};

#[derive(Default)]
pub struct SearchPanel {
    pub query: Query,
    pub replacement: String,
    /// The replace row is showing.
    pub replace: bool,
    /// Results so far, sorted by path.
    pub results: Vec<FileHits>,
    /// Files unticked for Replace.
    pub excluded: HashSet<PathBuf>,
    running: Option<Search>,
    /// Files searched and whether the result cap was hit, once finished.
    done: Option<(usize, bool)>,
    error: Option<String>,
    /// What the current results are for.
    searched: Option<Query>,
    /// Put the cursor in the search field next frame.
    pub focus_field: bool,
    /// The query changed or Enter was pressed: search again this frame.
    pub rerun: bool,
    /// Asking "Replace N matches in M files?".
    confirming: bool,
    /// What the last replace did.
    pub report: Option<String>,
}

/// What the panel asks the app to do.
pub enum SearchAction {
    /// Open `path` with `range` (chars) selected.
    Open(PathBuf, Range<usize>),
    /// The user confirmed Replace in Files.
    Replace,
}

impl SearchPanel {
    /// ⇧⌘F: show the panel with the cursor in the field; a one-line
    /// selection becomes the query.
    pub fn open(&mut self, selected: Option<String>) {
        if let Some(text) = selected.filter(|t| !t.is_empty() && !t.contains('\n'))
            && text != self.query.text
        {
            self.query.text = text;
            self.rerun = true;
        }
        self.focus_field = true;
    }

    /// Start searching `root` (cancelling any search still running).
    pub fn start(&mut self, ctx: &egui::Context, root: &Path, editor: &EditorState) {
        self.rerun = false;
        self.running = None;
        self.results.clear();
        self.excluded.clear();
        self.done = None;
        self.error = None;
        self.searched = None;
        let matcher = match self.query.compile() {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        // Unsaved edits are searched as they are in the editor.
        let buffers: HashMap<PathBuf, String> = editor
            .docs
            .iter()
            .filter(|d| d.is_dirty())
            .filter_map(|d| Some((d.path.clone()?, d.text.clone())))
            .collect();
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        self.running = Some(search::spawn(root, matcher, buffers, wake));
        self.searched = Some(self.query.clone());
    }

    /// Take results from the search thread.
    pub fn poll(&mut self) {
        let Some(search) = &self.running else { return };
        while let Ok(msg) = search.rx.try_recv() {
            match msg {
                Msg::File(f) => {
                    let at = self.results.partition_point(|r| r.path < f.path);
                    self.results.insert(at, f);
                }
                Msg::Done { files, capped } => {
                    self.done = Some((files, capped));
                    self.running = None;
                    return;
                }
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Results ticked for Replace: (files, matches).
    pub fn included(&self) -> (usize, usize) {
        self.results
            .iter()
            .filter(|f| !self.excluded.contains(&f.path))
            .fold((0, 0), |(f, m), r| (f + 1, m + r.count))
    }

    /// The query the shown results came from (Replace uses it, so editing
    /// the field after searching can't change what gets replaced).
    pub fn searched_query(&self) -> Option<&Query> {
        self.searched.as_ref()
    }
}

/// Draw the panel. `root` makes paths relative.
pub fn show(ui: &mut Ui, panel: &mut SearchPanel, root: &Path) -> Option<SearchAction> {
    let c = theme::c();
    let mut action = None;
    panel.poll();

    header(ui, |ui| {
        let field = ui.add(
            TextEdit::singleline(&mut panel.query.text)
                .id_salt("project_find_field")
                .hint_text("Search the project")
                .desired_width(260.0),
        );
        if std::mem::take(&mut panel.focus_field) {
            field.request_focus();
            // Select what's there so typing replaces it.
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(panel.query.text.chars().count()),
                );
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), field.id);
            }
        }
        if field.changed() {
            panel.rerun = true;
        }
        if (field.has_focus() || field.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            panel.rerun = true;
            field.request_focus();
        }
        for (on, label, tip) in [
            (&mut panel.query.match_case, "Aa", "Match case"),
            (&mut panel.query.whole_word, "W", "Whole word"),
            (&mut panel.query.regex, ".*", "Regex"),
        ] {
            if ui
                .selectable_label(*on, RichText::new(label).monospace())
                .on_hover_text(tip)
                .clicked()
            {
                *on = !*on;
                panel.rerun = true;
            }
        }
        if ui
            .selectable_label(panel.replace, "Replace")
            .on_hover_text("Replace in files")
            .clicked()
        {
            panel.replace = !panel.replace;
        }
        ui.add_space(6.0);
        let (files, matches) = (
            panel.results.len(),
            panel.results.iter().map(|r| r.count).sum::<usize>(),
        );
        let status = if let Some(e) = &panel.error {
            RichText::new(e).color(c.red)
        } else if panel.query.text.is_empty() {
            RichText::new("")
        } else if panel.is_running() {
            widgets::dim(format!("Searching… {matches} in {files} files"))
        } else if let Some((searched, capped)) = panel.done {
            let more = if capped { "+" } else { "" };
            if matches == 0 {
                RichText::new(format!("No results in {searched} files")).color(c.red)
            } else {
                widgets::dim(format!(
                    "{matches}{more} results in {files} of {searched} files"
                ))
            }
        } else {
            RichText::new("")
        };
        ui.label(status);
    });

    if panel.replace {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.add(
                TextEdit::singleline(&mut panel.replacement)
                    .id_salt("project_replace_field")
                    .hint_text(if panel.query.regex {
                        "Replace ($1 for groups)"
                    } else {
                        "Replace with"
                    })
                    .desired_width(260.0),
            );
            let (files, matches) = panel.included();
            let ready = !panel.is_running() && matches > 0 && panel.error.is_none();
            if ui
                .add_enabled(
                    ready,
                    egui::Button::new(format!("Replace in {files} files…")),
                )
                .on_hover_text("Untick files below to leave them out")
                .clicked()
            {
                panel.confirming = true;
            }
            if let Some(report) = &panel.report {
                ui.label(widgets::dim(report));
            }
        });
    }
    ui.add_space(2.0);

    let font = egui::TextStyle::Monospace.resolve(ui.style());
    egui::ScrollArea::vertical()
        .id_salt("project_find_results")
        .auto_shrink(false)
        .show(ui, |ui| {
            for file in &panel.results {
                let rel = file.path.strip_prefix(root).unwrap_or(&file.path);
                ui.horizontal(|ui| {
                    if panel.replace {
                        let mut on = !panel.excluded.contains(&file.path);
                        if widgets::checkbox(ui, egui::Checkbox::new(&mut on, "")).changed() {
                            if on {
                                panel.excluded.remove(&file.path);
                            } else {
                                panel.excluded.insert(file.path.clone());
                            }
                        }
                    }
                    let name = rel
                        .file_name()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or_default();
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    crate::file_icons::paint(
                        ui.painter(),
                        rect.center(),
                        13.0,
                        crate::file_icons::for_file(&name),
                    );
                    ui.label(RichText::new(name.as_ref()).strong());
                    let dir = rel
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    ui.label(widgets::dim(dir));
                    let unsaved = if file.stamp.is_none() {
                        " · unsaved"
                    } else {
                        ""
                    };
                    ui.label(widgets::dim(format!("{}{unsaved}", file.count)));
                });
                for hit in &file.lines {
                    let job = line_job(hit.line + 1, &hit.preview, &hit.marks, &font, &c);
                    let row = ui.add(
                        egui::Button::new(job)
                            .frame_when_inactive(false)
                            .min_size(egui::vec2(ui.available_width(), 0.0)),
                    );
                    if row.clicked() {
                        action = Some(SearchAction::Open(file.path.clone(), hit.first.clone()));
                    }
                }
            }
        });

    if panel.confirming {
        let (files, matches) = panel.included();
        let mut choice = None;
        let modal =
            egui::Modal::new(egui::Id::unique("confirm_project_replace")).show(ui.ctx(), |ui| {
                ui.set_width(420.0);
                ui.label(crate::theme::title(format!(
                    "Replace {matches} matches in {files} files?"
                )));
                ui.label(widgets::dim(
                    "Open files change in the editor, where ⌘Z undoes it. Other files are written \
                 to disk now, except any that changed since the search.",
                ));
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Replace").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if modal.should_close() {
            choice.get_or_insert(false);
        }
        if let Some(go) = choice {
            panel.confirming = false;
            if go {
                action = Some(SearchAction::Replace);
            }
        }
    }
    action
}

/// "  12  the line with the match highlighted".
fn line_job(
    number: usize,
    preview: &str,
    marks: &[Range<usize>],
    font: &FontId,
    c: &theme::Colours,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let plain = TextFormat::simple(font.clone(), c.text);
    let dim = TextFormat::simple(font.clone(), c.text_dim);
    let mut hit = plain.clone();
    hit.background = c.orange.gamma_multiply(0.3);
    job.append(&format!("{number:>5}  "), 0.0, dim);
    let chars: Vec<char> = preview.chars().collect();
    let mut at = 0;
    for m in marks {
        let (s, e) = (m.start.min(chars.len()), m.end.min(chars.len()));
        if s < at {
            continue;
        }
        job.append(&chars[at..s].iter().collect::<String>(), 0.0, plain.clone());
        job.append(&chars[s..e].iter().collect::<String>(), 0.0, hit.clone());
        at = e;
    }
    job.append(&chars[at..].iter().collect::<String>(), 0.0, plain);
    job
}
