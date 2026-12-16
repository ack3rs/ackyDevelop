//! The Git diff, as an editor tab (#45, #42): two sides, with syntax
//! colours, changed lines tinted, one horizontal scroll shared by both
//! sides (with a scroll bar you can reach), and next/previous change
//! (F7 / ⇧F7). The text is read-only; against HEAD, each change has a Rollback
//! button that edits the file's own tab (#53). Each selection owns its request, so a late reply
//! for a previous file or branch cannot replace the current view.
use super::editor::EditorState;
use crate::{
    git::{
        Repo,
        review::{Change, Comparison, Diff},
    },
    highlight, theme,
};
use egui::{FontId, Key, Modifiers, Pos2, Rect, Sense, Ui, text::LayoutJob, vec2};
use egui_phosphor::regular as icon;
use std::{
    ops::Range,
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
};

pub enum Load<T> {
    Waiting(Receiver<Result<T, String>>),
    Ready(T),
    Error(String),
}
impl<T> Load<T> {
    pub fn poll(&mut self) {
        if let Self::Waiting(rx) = self {
            *self = match rx.try_recv() {
                Ok(Ok(v)) => Self::Ready(v),
                Ok(Err(e)) => Self::Error(e),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Self::Error("Repository unavailable".into()),
            };
        }
    }
}

/// Syntax colours for one side: byte spans over the whole text, and where
/// each line starts in it.
#[derive(Default)]
struct Syntax {
    spans: Vec<(Range<usize>, Option<usize>)>,
    line_start: Vec<usize>,
}

impl Syntax {
    fn build(lines: &[String], lang: highlight::Lang) -> Self {
        let mut line_start = Vec::with_capacity(lines.len());
        let mut at = 0;
        for line in lines {
            line_start.push(at);
            at += line.len();
        }
        let text = lines.concat();
        Self {
            spans: crate::editor::highlight_spans(&text, lang),
            line_start,
        }
    }

    /// The colour of each char of `text` (line `line`), for a layout job.
    fn job(&self, line: usize, text: &str, font: &FontId, plain: egui::Color32) -> LayoutJob {
        let c = theme::c();
        let mut job = LayoutJob::default();
        let base = self.line_start.get(line).copied().unwrap_or(0);
        let mut span = self.spans.partition_point(|(r, _)| r.end <= base);
        let mut run = String::new();
        let mut run_colour = plain;
        for (byte, ch) in text.char_indices() {
            let at = base + byte;
            while span < self.spans.len() && self.spans[span].0.end <= at {
                span += 1;
            }
            let colour = match self.spans.get(span) {
                Some((r, h)) if r.start <= at => {
                    h.map_or(plain, |h| highlight::colour_of(Some(h), &c))
                }
                _ => plain,
            };
            if colour != run_colour && !run.is_empty() {
                job.append(
                    &run,
                    0.0,
                    egui::TextFormat::simple(font.clone(), run_colour),
                );
                run.clear();
            }
            run_colour = colour;
            run.push(ch);
        }
        if !run.is_empty() {
            job.append(
                &run,
                0.0,
                egui::TextFormat::simple(font.clone(), run_colour),
            );
        }
        job
    }
}

/// How the loaded diff is shown.
#[derive(Default)]
struct View {
    /// Syntax for the old and new side, once the diff has loaded.
    syntax: Option<[Syntax; 2]>,
    /// The longest line on either side, in chars.
    widest: usize,
    /// The runs of changed rows.
    hunks: Vec<Change>,
    /// How far both sides are scrolled across, in points.
    across: f32,
    /// Scroll down to this row on the next frame (next/previous change).
    go_to_row: Option<usize>,
    /// The change last jumped to, and the scroll position it left.
    jumped: Option<(usize, f32)>,
    /// Where the vertical scroll was last frame, and a row's height.
    down: f32,
    row_h: f32,
}

pub struct Viewer {
    left: String,
    right: Option<String>,
    list: Load<Comparison>,
    selected: Option<PathBuf>,
    diff: Option<Load<Diff>>,
    right_label: String,
    view: View,
}

/// "refs/heads/main" → "main".
fn short(name: &str) -> &str {
    name.strip_prefix("refs/heads/")
        .or_else(|| name.strip_prefix("refs/remotes/"))
        .unwrap_or(name)
}

impl Viewer {
    pub fn open(
        repo: &Repo,
        left: String,
        right: Option<String>,
        selected: Option<PathBuf>,
    ) -> Self {
        let (a, b) = (left.clone(), right.clone());
        Self {
            left,
            right,
            list: Load::Waiting(repo.read(move |top| Comparison::load(top, &a, b.as_deref()))),
            selected,
            diff: None,
            right_label: String::new(),
            view: View::default(),
        }
    }

    /// Test hooks: how many changes were found, and how far the view is
    /// scrolled down and across.
    #[cfg(test)]
    pub fn change_count(&self) -> usize {
        self.view.hunks.len()
    }

    #[cfg(test)]
    pub fn scrolled(&self) -> (f32, f32) {
        (self.view.across, self.view.down)
    }

    /// Whether `other` compares the same two things (so opening that
    /// comparison again reuses this tab).
    pub fn compares_with(&self, other: &Viewer) -> bool {
        self.left == other.left && self.right == other.right
    }

    /// The tab's title: "Diff: path/file.go", with the two sides when
    /// they're branches or commits.
    pub fn title(&self) -> String {
        let file = self.selected.as_ref().map(|p| {
            match &self.list {
                Load::Ready(l) => p.strip_prefix(&l.root).unwrap_or(p),
                _ => p.as_path(),
            }
            .display()
            .to_string()
        });
        let sides = self
            .right
            .as_deref()
            .map(|r| format!("{} ↔ {}", short(&self.left), short(r)));
        match (file, sides) {
            (Some(file), Some(sides)) => format!("Diff: {file} ({sides})"),
            (Some(file), None) => format!("Diff: {file}"),
            (None, Some(sides)) => format!("Diff: {sides}"),
            (None, None) => "Diff: Changed files".to_owned(),
        }
    }

    /// Whether changes can be rolled back: the working tree against HEAD,
    /// in a file that exists on both sides.
    fn can_roll_back(&self, d: &Diff) -> bool {
        self.left == "HEAD" && self.right.is_none() && !d.left_missing && !d.right_missing
    }

    /// Put `change` back as it was at HEAD, in the file's tab, and compare
    /// again. If the file has changed since this diff was made, only
    /// compare again.
    fn roll_back(&mut self, repo: &Repo, editor: &mut EditorState, change: &Change) {
        let (Some(path), Some(Load::Ready(d))) = (self.selected.clone(), &self.diff) else {
            return;
        };
        match editor.roll_back(&path, &d.new.concat(), d.rollback(change)) {
            Ok(true) => {}
            Ok(false) => {
                editor.error = Some(
                    "Nothing was rolled back: the file has changed since this diff was made. \
                     The diff now shows the latest text."
                        .to_owned(),
                )
            }
            Err(e) => {
                editor.error = Some(e);
                return;
            }
        }
        let across = self.view.across;
        self.select(repo, editor, path);
        self.view.across = across;
    }

    fn select(&mut self, repo: &Repo, editor: &EditorState, path: PathBuf) {
        let Load::Ready(list) = &self.list else {
            return;
        };
        let (left, right) = (list.left.clone(), list.right.clone());
        let doc = editor
            .docs
            .iter()
            .find(|d| d.path.as_ref() == Some(&path) && d.is_dirty());
        let buffer = doc.filter(|_| right.is_none()).map(|d| d.text.clone());
        self.right_label = self.right.clone().unwrap_or_else(|| {
            if buffer.is_some() {
                "Open buffer (snapshot)"
            } else {
                "Working tree (on disk)"
            }
            .into()
        });
        self.selected = Some(path.clone());
        self.view = View::default();
        self.diff = Some(Load::Waiting(repo.read(move |top| {
            Diff::load(top, &path, &left, right.as_deref(), buffer)
        })));
    }

    /// Draw the diff in an editor tab's `ui`.
    pub fn show(&mut self, ui: &mut Ui, repo: &Repo, editor: &mut EditorState) {
        self.list.poll();
        let list = match &mut self.list {
            Load::Waiting(_) => {
                ui.spinner();
                return;
            }
            Load::Error(e) => {
                ui.label(e.as_str());
                return;
            }
            Load::Ready(l) => l,
        };
        if list.right.is_none() {
            for d in &editor.docs {
                if d.is_dirty()
                    && let Some(p) = &d.path
                    && let Ok(rel) = p.strip_prefix(&list.root)
                {
                    list.files.insert(rel.into());
                }
            }
        }
        let mut choose = None;
        let mut refresh = false;
        let mut step: i32 = 0;
        ui.horizontal(|ui| {
            let label = self
                .selected
                .as_ref()
                .and_then(|p| p.strip_prefix(&list.root).ok())
                .map_or_else(|| "Changed files".into(), |p| p.display().to_string());
            egui::ComboBox::from_id_salt("diff_files")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for file in &list.files {
                        let path = list.root.join(file);
                        if ui
                            .selectable_label(
                                self.selected.as_ref() == Some(&path),
                                file.display().to_string(),
                            )
                            .clicked()
                        {
                            choose = Some(path)
                        }
                    }
                });
            if ui.button("Refresh").clicked() {
                refresh = true;
            }
            let hunks = self.view.hunks.len();
            ui.add_space(8.0);
            if ui
                .add_enabled(hunks > 0, egui::Button::new(icon::ARROW_UP))
                .on_hover_text("Previous change (⇧F7)")
                .on_disabled_hover_text("No changes")
                .clicked()
            {
                step = -1;
            }
            if ui
                .add_enabled(hunks > 0, egui::Button::new(icon::ARROW_DOWN))
                .on_hover_text("Next change (F7)")
                .on_disabled_hover_text("No changes")
                .clicked()
            {
                step = 1;
            }
            ui.label(crate::widgets::dim(match hunks {
                0 => String::new(),
                1 => "1 change".to_owned(),
                n => format!("{n} changes"),
            }));
        });
        // Shift first: a plain-F7 check would match ⇧F7 too.
        if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F7)) {
            step = -1;
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F7)) {
            step = 1;
        }
        if refresh {
            *self = Self::open(
                repo,
                self.left.clone(),
                self.right.clone(),
                self.selected.clone(),
            );
            return;
        }
        if self.diff.is_none() && choose.is_none() {
            choose = self
                .selected
                .clone()
                .or_else(|| list.files.first().map(|p| list.root.join(p)))
        }
        if let Some(p) = choose {
            self.select(repo, editor, p)
        }
        match &mut self.diff {
            Some(diff) => diff.poll(),
            None => {
                ui.label("No changed files");
                return;
            }
        }
        let mut rollback = None;
        let can_roll_back = match &self.diff {
            Some(Load::Ready(d)) => self.can_roll_back(d),
            _ => false,
        };
        let Some(diff) = &mut self.diff else { return };
        let selected = self.selected.clone();
        let (left, right_label) = (self.left.clone(), self.right_label.clone());
        match diff {
            Load::Waiting(_) => {
                ui.spinner();
            }
            Load::Error(e) => {
                ui.label(e.as_str());
            }
            Load::Ready(d) => {
                if self.view.syntax.is_none() {
                    let lang = selected
                        .as_deref()
                        .map_or(highlight::Lang::Plain, highlight::Lang::from_path);
                    self.view.syntax =
                        Some([Syntax::build(&d.old, lang), Syntax::build(&d.new, lang)]);
                    self.view.widest = d
                        .old
                        .iter()
                        .chain(&d.new)
                        .map(|l| l.trim_end_matches(['\r', '\n']).chars().count())
                        .max()
                        .unwrap_or(0);
                    self.view.hunks = d.changes();
                }
                if step != 0 {
                    self.view.step(step);
                }
                rollback = paint(ui, d, [&left, &right_label], can_roll_back, &mut self.view);
            }
        }
        if let Some(change) = rollback {
            self.roll_back(repo, editor, &change);
        }
    }
}

impl View {
    /// Go to the next (`step` > 0) or previous change.
    fn step(&mut self, step: i32) {
        if self.hunks.is_empty() {
            return;
        }
        let last = self.hunks.len() - 1;
        let next = match self.jumped {
            // Still where the last jump left the view.
            Some((i, y)) if (y - self.down).abs() < 1.0 => {
                (i as i32 + step).clamp(0, last as i32) as usize
            }
            // Scrolled by hand: relative to the row a jump would show.
            _ => {
                let cursor = (self.down / self.row_h.max(1.0)) as usize + CONTEXT_ROWS;
                if step > 0 {
                    self.hunks
                        .partition_point(|h| h.rows.start <= cursor)
                        .min(last)
                } else {
                    self.hunks
                        .partition_point(|h| h.rows.start < cursor)
                        .saturating_sub(1)
                }
            }
        };
        // The scroll position this lands on is recorded once painted.
        self.jumped = Some((next, f32::NAN));
        self.go_to_row = Some(self.hunks[next].rows.start.saturating_sub(CONTEXT_ROWS));
    }
}

/// Rows kept above a change when jumping to it.
const CONTEXT_ROWS: usize = 2;

/// A Rollback button's name, and what it will do.
fn rollback_text(change: &Change) -> (String, String) {
    let lines = |r: &Range<usize>| match r.len() {
        1 => format!("line {}", r.start + 1),
        _ => format!("lines {}–{}", r.start + 1, r.end),
    };
    let count = |r: &Range<usize>, what: &str| match r.len() {
        1 => format!("the {what}line"),
        n => format!("the {n} {what}lines"),
    };
    match (change.old.is_empty(), change.new.is_empty()) {
        (true, _) => (
            format!("Rollback {}", lines(&change.new)),
            format!("Removes {}", count(&change.new, "added ")),
        ),
        (false, true) => (
            format!("Rollback deleted {}", lines(&change.old)),
            format!("Puts back {}", count(&change.old, "deleted ")),
        ),
        (false, false) => (
            format!("Rollback {}", lines(&change.new)),
            format!(
                "Replaces {} on the right with {} on the left",
                count(&change.new, ""),
                count(&change.old, "")
            ),
        ),
    }
}

/// The two sides, row by row, with their line numbers and a shared
/// horizontal scroll bar. With `can_roll_back`, each change has a Rollback
/// button between the sides; returns the change whose button was clicked.
fn paint(
    ui: &mut Ui,
    d: &Diff,
    side_labels: [&str; 2],
    can_roll_back: bool,
    view: &mut View,
) -> Option<Change> {
    let c = theme::c();
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let (cw, text_h) = ui.fonts_mut(|f| (f.glyph_width(&font, ' '), f.row_height(&font)));
    let row_h = text_h + 2.0;
    let gap = if can_roll_back { 28.0 } else { 12.0 };
    let mut rollback = None;
    let bar_h = 12.0;
    let width = ui.available_width();
    let side_w = ((width - gap) / 2.0).floor();
    let gutter = 6.0 * cw;
    let text_w = (side_w - gutter - 8.0).max(cw);
    let content_w = view.widest as f32 * cw + cw * 2.0;
    let max_across = (content_w - text_w).max(0.0);
    view.across = view.across.clamp(0.0, max_across);

    // Side labels, each over its own side.
    let (labels, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    for (side, label) in side_labels.into_iter().enumerate() {
        let x0 = labels.left() + side as f32 * (side_w + gap) + gutter;
        let galley = ui
            .painter()
            .layout_no_wrap(short(label).to_owned(), font.clone(), c.text);
        let after = x0 + galley.size().x + cw * 2.0;
        ui.painter().galley(
            Pos2::new(x0, labels.center().y - galley.size().y / 2.0),
            galley,
            c.text,
        );
        if [d.left_missing, d.right_missing][side] {
            ui.painter().text(
                Pos2::new(after, labels.center().y),
                egui::Align2::LEFT_CENTER,
                "File absent",
                font.clone(),
                c.text_dim,
            );
        }
    }
    ui.separator();

    let body_h = (ui.available_height() - bar_h - 4.0).max(row_h);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("diff_rows")
        .auto_shrink([false, false])
        .max_height(body_h);
    view.row_h = row_h;
    if let Some(row) = view.go_to_row.take() {
        scroll = scroll.vertical_scroll_offset(row as f32 * row_h);
    }
    let hover_body = std::cell::Cell::new(false);
    // Rows touch: with spacing, the scroll area would count each as taller
    // than it's painted, and a jump would land short of its change.
    let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
    let out = scroll.show_rows(ui, row_h, d.rows.len(), |ui, visible| {
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), row_h * visible.len() as f32),
            Sense::hover(),
        );
        hover_body.set(response.hovered());
        let painter = ui.painter_at(rect);
        let syntax = view.syntax.as_ref();
        for (n, row_index) in visible.clone().enumerate() {
            let row = &d.rows[row_index];
            let y = rect.top() + n as f32 * row_h;
            for side in 0..2 {
                let x0 = rect.left() + side as f32 * (side_w + gap);
                let cell = Rect::from_min_size(Pos2::new(x0, y), vec2(side_w, row_h));
                let (index, lines, tint) = if side == 0 {
                    (row.0, &d.old, c.red)
                } else {
                    (row.1, &d.new, c.green)
                };
                if row.2 {
                    // Changed: a tint, or a plain gap where the other side
                    // has no line.
                    let fill = if index.is_some() {
                        tint.gamma_multiply(0.16)
                    } else {
                        c.group_bg
                    };
                    painter.rect_filled(cell, 0.0, fill);
                }
                let Some(i) = index else { continue };
                let line = &lines[i];
                let end = if line.ends_with('\n') {
                    ""
                } else {
                    "  ⟨no newline⟩"
                };
                // Line number: fixed; text: scrolls across.
                painter.text(
                    Pos2::new(x0 + gutter - cw, y + row_h / 2.0),
                    egui::Align2::RIGHT_CENTER,
                    format!("{}", i + 1),
                    font.clone(),
                    if row.2 { tint } else { c.text_dim },
                );
                let text = line.trim_end_matches(['\r', '\n']);
                let plain = c.text;
                let mut job = syntax.map_or_else(
                    || LayoutJob::simple_singleline(text.to_owned(), font.clone(), plain),
                    |s| s[side].job(i, text, &font, plain),
                );
                if !end.is_empty() {
                    job.append(end, 0.0, egui::TextFormat::simple(font.clone(), c.text_dim));
                }
                let galley = painter.layout_job(job);
                let text_rect =
                    Rect::from_min_size(Pos2::new(x0 + gutter, y), vec2(text_w + 8.0, row_h));
                painter.with_clip_rect(text_rect.intersect(cell)).galley(
                    Pos2::new(
                        x0 + gutter - view.across,
                        y + (row_h - galley.size().y) / 2.0,
                    ),
                    galley,
                    plain,
                );
            }
        }
        if !can_roll_back {
            return;
        }
        // Rollback, beside the first row of each change that's on screen.
        for change in &view.hunks {
            let start = change.rows.start.max(visible.start);
            let end = change.rows.end.min(visible.end);
            if start >= end {
                continue;
            }
            let y = |row: usize| rect.top() + (row - visible.start) as f32 * row_h;
            let button =
                Rect::from_min_size(Pos2::new(rect.left() + side_w, y(start)), vec2(gap, row_h))
                    .shrink2(vec2(3.0, 0.0));
            let id = ui.scope_id().with(("rollback", change.rows.start));
            let response = ui.interact(button, id, Sense::click());
            let (label, effect) = rollback_text(change);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, label.as_str())
            });
            let hovered = response.hovered() || response.has_focus();
            if hovered {
                // What will change: both sides of it, outlined.
                painter.rect_filled(button, 4.0, c.hover_bg);
                let width = side_w * 2.0 + gap;
                painter.rect_stroke(
                    Rect::from_min_max(
                        Pos2::new(rect.left(), y(start)),
                        Pos2::new(rect.left() + width, y(end)),
                    ),
                    2.0,
                    egui::Stroke::new(1.0, c.accent),
                    egui::StrokeKind::Inside,
                );
            }
            painter.text(
                button.center(),
                egui::Align2::CENTER_CENTER,
                icon::ARROW_COUNTER_CLOCKWISE,
                FontId::proportional(text_h * 0.9),
                if hovered { c.text } else { c.text_dim },
            );
            if response
                .on_hover_text(format!("{label}\n{effect} (⌘Z in the file undoes it)"))
                .clicked()
            {
                rollback = Some(change.clone());
            }
        }
    });
    ui.spacing_mut().item_spacing.y = spacing;
    view.down = out.state.clamped_offset().y;
    // Calibrate "where the last jump landed" now that the offset is real.
    if let Some((i, y)) = view.jumped
        && y.is_nan()
    {
        view.jumped = Some((i, out.state.clamped_offset().y));
    }

    // Horizontal scrolling: shift+wheel, a sideways swipe, or the bar.
    if hover_body.get() {
        let (dx, dy, shift) = ui.input(|i| {
            (
                i.smooth_scroll_delta.x,
                i.smooth_scroll_delta.y,
                i.modifiers.shift,
            )
        });
        let sideways = if dx != 0.0 {
            dx
        } else if shift {
            dy
        } else {
            0.0
        };
        if sideways != 0.0 {
            view.across = (view.across - sideways).clamp(0.0, max_across);
        }
    }
    let track = Rect::from_min_size(
        Pos2::new(ui.min_rect().left(), ui.cursor().top() + 2.0),
        vec2(width, bar_h),
    );
    let track_response = ui.allocate_rect(track, Sense::click_and_drag());
    ui.painter().rect_filled(track, 4.0, c.group_bg);
    if max_across > 0.0 {
        let thumb_w = (width * text_w / content_w).clamp(24.0, width);
        let travel = width - thumb_w;
        if (track_response.dragged() || track_response.clicked())
            && let Some(p) = track_response.interact_pointer_pos()
            && travel > 0.0
        {
            let t = ((p.x - track.left() - thumb_w / 2.0) / travel).clamp(0.0, 1.0);
            view.across = t * max_across;
        }
        let x = track.left() + travel * (view.across / max_across);
        ui.painter().rect_filled(
            Rect::from_min_size(Pos2::new(x, track.top() + 2.0), vec2(thumb_w, bar_h - 4.0)),
            3.0,
            if track_response.hovered() || track_response.dragged() {
                c.text_dim
            } else {
                c.hairline
            },
        );
    }
    rollback
}
