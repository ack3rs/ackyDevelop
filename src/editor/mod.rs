//! The custom editor (issue #2). See docs/2026-12-12-editor-widget-design.md.
//!
//! [`EditorCore`] owns the text, selections, row layout and undo history.
//! Only [`view`] depends on egui.

pub mod ai_comments;
pub mod breakpoints;
pub mod buffer;
pub mod changes;
mod completion;
mod decorations;
pub mod folding;
pub mod history;
pub mod inline;
mod layout;
pub mod lines;
pub mod markup;
pub mod selection;
mod syntax;
pub mod view;

use buffer::{Buffer, Edit, visual_width};
use history::{History, Kind};
use selection::{Motion, Selection};

/// Editing options from Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub tab_width: usize,
    pub insert_spaces: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tab_width: 4,
            insert_spaces: false,
        }
    }
}

/// Brackets that open an indented block when Enter is pressed after them.
const OPENERS: [(char, char); 3] = [('{', '}'), ('(', ')'), ('[', ']')];

pub struct EditorCore {
    pub buffer: Buffer,
    layout: layout::Layout,
    syntax: syntax::Syntax,
    /// Never empty. Kept sorted and non-overlapping.
    pub selections: Vec<Selection>,
    pub history: History,
    pub config: Config,
    /// Folded regions (#28).
    pub folds: folding::Folds,
    /// Breakpoints, kept on their lines (#43).
    pub breakpoints: breakpoints::Breakpoints,
}

/// Syntax colours for a whole text: byte ranges and the highlight index
/// for `highlight::colour_of` (None = plain). Parsed once, for views that
/// aren't editors (the diff tab, #42).
pub fn highlight_spans(
    text: &str,
    lang: crate::highlight::Lang,
) -> Vec<(std::ops::Range<usize>, Option<usize>)> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut core = EditorCore::new(text, Config::default());
    let end = core.buffer.rope().len_bytes();
    core.syntax.update(&core.buffer, lang, 0..end);
    core.syntax.spans().to_vec()
}

impl EditorCore {
    pub fn new(text: &str, config: Config) -> Self {
        let mut history = History::default();
        history.mark_saved();
        Self {
            buffer: Buffer::from_str(text),
            layout: layout::Layout::default(),
            syntax: syntax::Syntax::default(),
            selections: vec![Selection::cursor(0)],
            history,
            config,
            folds: folding::Folds::default(),
            breakpoints: Default::default(),
        }
    }

    pub fn text(&self) -> String {
        self.buffer.slice(0..self.buffer.len_chars())
    }

    /// The main cursor (the last one added).
    pub fn primary(&self) -> Selection {
        *self.selections.last().expect("always one selection")
    }

    /// 0-based line and column of the main cursor.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        self.buffer.line_col(self.primary().head)
    }

    #[allow(
        dead_code,
        reason = "Doc still compares text with the saved copy; used once the old editor goes (phase 6)"
    )]
    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    /// Replace everything (reload from disk). Clears undo and marks saved.
    pub fn set_text(&mut self, text: &str) {
        let (line, col) = self.cursor_line_col();
        if !self.breakpoints.lines.is_empty() {
            self.breakpoints.replaced(&self.text(), text);
        }
        self.buffer.replace(text);
        self.syntax = syntax::Syntax::default();
        self.history = History::default();
        self.history.mark_saved();
        self.selections = vec![Selection::cursor(self.buffer.offset(line, col))];
        self.folds.clear();
    }

    /// Set the available width in cells. None disables wrapping.
    fn reflow(&mut self, columns: Option<usize>) -> bool {
        let resized = self
            .layout
            .update(&self.buffer, self.config.tab_width, columns);
        self.layout
            .set_hidden(&self.buffer, self.folds.version, &self.folds.hidden_lines());
        if resized {
            for sel in &mut self.selections {
                sel.goal = None;
                sel.upstream = false;
            }
        }
        resized
    }

    // ---- movement -------------------------------------------------------

    pub fn move_cursors(&mut self, motion: Motion, extend: bool) {
        let tab = self.config.tab_width;
        for sel in &mut self.selections {
            let before = sel.head;
            *sel = selection::apply(&self.buffer, &self.layout, *sel, motion, extend, tab);
            // Step over folded text instead of into it.
            if let Some(fold) = self.folds.hiding(self.buffer.line_of(sel.head)) {
                sel.head = if sel.head >= before {
                    if fold.hide.end < self.buffer.len_lines() {
                        self.buffer.line_start(fold.hide.end)
                    } else {
                        self.buffer.len_chars()
                    }
                } else {
                    self.buffer.line_end(fold.line)
                };
                if !extend {
                    sel.anchor = sel.head;
                }
                sel.goal = None;
                sel.upstream = false;
            }
        }
        self.normalise();
        self.history.seal();
    }

    /// Place a cursor at the hit position or extend to it with Shift.
    pub fn set_cursor(&mut self, mut cursor: Selection, extend: bool) {
        if extend {
            cursor.anchor = self.primary().anchor;
        }
        self.reveal(cursor.head);
        self.selections = vec![cursor];
        self.history.seal();
    }

    pub fn select(&mut self, range: std::ops::Range<usize>) {
        self.reveal(range.start);
        self.reveal(range.end);
        self.selections = vec![Selection {
            anchor: range.start,
            ..Selection::cursor(range.end)
        }];
        self.history.seal();
    }

    // ---- folding (#28) --------------------------------------------------

    /// Unfold whatever hides `offset` (find, go to line, bookmarks…).
    fn reveal(&mut self, offset: usize) {
        let line = self.buffer.line_of(offset.min(self.buffer.len_chars()));
        while self.folds.reveal(line) {}
    }

    /// The function or method around char `at`, in chars (Select Function).
    pub fn function_at(
        &mut self,
        lang: crate::highlight::Lang,
        at: usize,
    ) -> Option<std::ops::Range<usize>> {
        self.syntax.function_at(&self.buffer, lang, at)
    }

    /// Foldable regions in the current text.
    pub fn fold_regions(&mut self, lang: crate::highlight::Lang) -> Vec<folding::Region> {
        self.syntax.fold_regions(&self.buffer, lang).to_vec()
    }

    /// Fold the innermost region around the caret (⌥⌘[).
    pub fn fold_at_caret(&mut self, lang: crate::highlight::Lang) {
        let line = self.buffer.line_of(self.primary().head);
        let region = self
            .fold_regions(lang)
            .into_iter()
            .filter(|r| r.line <= line && line < r.hide.end && self.folds.at(r.line).is_none())
            .max_by_key(|r| r.line);
        if let Some(region) = region {
            self.folds.fold(region);
            self.leave_hidden_text();
        }
    }

    /// Unfold the fold on the caret's line (⌥⌘]).
    pub fn unfold_at_caret(&mut self) {
        let line = self.buffer.line_of(self.primary().head);
        self.folds.unfold(line);
    }

    /// Fold or unfold the region starting on `line` (gutter chevron).
    pub fn toggle_fold(&mut self, line: usize, lang: crate::highlight::Lang) {
        if self.folds.unfold(line) {
            return;
        }
        if let Some(region) = self.fold_regions(lang).into_iter().find(|r| r.line == line) {
            self.folds.fold(region);
            self.leave_hidden_text();
        }
    }

    /// Fold every region (⇧⌥⌘[).
    pub fn fold_all(&mut self, lang: crate::highlight::Lang) {
        for region in self.fold_regions(lang) {
            self.folds.fold(region);
        }
        self.leave_hidden_text();
    }

    /// Fold every named function's body, and nothing else (Structure).
    pub fn fold_functions(&mut self, lang: crate::highlight::Lang) {
        let regions = self.fold_regions(lang);
        let bodies = self.syntax.function_body_lines(lang);
        for region in regions {
            if bodies.binary_search(&region.line).is_ok() {
                self.folds.fold(region);
            }
        }
        self.leave_hidden_text();
    }

    /// Unfold every named function's body; other folds stay.
    pub fn unfold_functions(&mut self, lang: crate::highlight::Lang) {
        self.fold_regions(lang);
        for line in self.syntax.function_body_lines(lang) {
            self.folds.unfold(line);
        }
    }

    pub fn unfold_all(&mut self) {
        self.folds.clear();
    }

    /// Fold the regions starting on these lines (restoring saved folds).
    pub fn fold_lines(&mut self, lines: &[usize], lang: crate::highlight::Lang) {
        for region in self.fold_regions(lang) {
            if lines.contains(&region.line) {
                self.folds.fold(region);
            }
        }
        self.leave_hidden_text();
    }

    /// Cursors in text that just folded move to the end of its header.
    fn leave_hidden_text(&mut self) {
        let mut moved = false;
        for sel in &mut self.selections {
            if let Some(fold) = self.folds.hiding(self.buffer.line_of(sel.head)) {
                *sel = Selection::cursor(self.buffer.line_end(fold.line));
                moved = true;
            }
        }
        if moved {
            self.normalise();
        }
    }

    pub fn select_all(&mut self) {
        self.select(0..self.buffer.len_chars());
    }

    /// Add a cursor (⌥-click).
    pub fn add_cursor(&mut self, cursor: Selection) {
        self.selections.push(cursor);
        self.normalise();
        self.history.seal();
    }

    /// Sort, and merge selections that touch or overlap.
    fn normalise(&mut self) {
        let primary = self.primary();
        self.selections.sort_by_key(|s| s.range().start);
        let mut merged: Vec<Selection> = Vec::with_capacity(self.selections.len());
        for sel in self.selections.drain(..) {
            if let Some(last) = merged.last_mut()
                && (sel.range().start < last.range().end
                    || (sel.is_empty() && last.is_empty() && sel.head == last.head))
            {
                let start = last.range().start.min(sel.range().start);
                let end = last.range().end.max(sel.range().end);
                *last = Selection {
                    anchor: start,
                    ..Selection::cursor(end)
                };
                continue;
            }
            merged.push(sel);
        }
        // Keep the primary cursor last.
        if let Some(i) = merged
            .iter()
            .position(|s| s.range().contains(&primary.head) || *s == primary)
        {
            let p = merged.remove(i);
            merged.push(p);
        }
        self.selections = merged;
    }

    // ---- editing --------------------------------------------------------

    /// Apply each change in transaction order, including undo and redo.
    /// The syntax tree needs the old byte and point coordinates.
    fn apply_edit(&mut self, edit: &Edit) -> Edit {
        self.syntax.edit(self.buffer.rope(), edit);
        let len = self.buffer.len_chars();
        let first = self.buffer.line_of(edit.range.start.min(len));
        let last = self.buffer.line_of(edit.range.end.min(len));
        let before = (!self.breakpoints.lines.is_empty())
            .then(|| breakpoints::Before::new(&self.buffer, edit));
        let inverse = self.buffer.apply(edit);
        let delta = self
            .buffer
            .last_change
            .as_ref()
            .map_or(0, |c| c.lines_delta);
        if !self.folds.is_empty() {
            self.folds.edited(first, last, delta);
        }
        if let Some(before) = before {
            self.breakpoints.edited(&before, edit, &self.buffer, delta);
        }
        inverse
    }

    /// Replace each selection with the text `f` gives for it. `f` returns
    /// (range to replace, new text, cursor offset within the new text).
    /// Edits are applied last-to-first so earlier offsets stay valid.
    fn edit_each(
        &mut self,
        kind: Kind,
        word_break: bool,
        mut f: impl FnMut(&Buffer, &Selection) -> (std::ops::Range<usize>, String, usize),
    ) {
        let before = self.selections.clone();
        let mut order: Vec<usize> = (0..self.selections.len()).collect();
        order.sort_by_key(|&i| self.selections[i].range().start);

        let plans: Vec<(usize, std::ops::Range<usize>, String, usize)> = order
            .iter()
            .map(|&i| {
                let (range, text, cursor) = f(&self.buffer, &self.selections[i]);
                (i, range, text, cursor)
            })
            .collect();

        let mut forward = Vec::new();
        let mut inverse = Vec::new();
        // Apply from the end of the document backwards.
        for (_, range, text, _) in plans.iter().rev() {
            let edit = Edit {
                range: range.clone(),
                text: text.clone(),
            };
            inverse.push(self.apply_edit(&edit));
            forward.push(edit);
        }
        if forward
            .iter()
            .all(|e| e.range.is_empty() && e.text.is_empty())
        {
            return;
        }
        // Edits were applied end-first; undo replays their inverses in the
        // opposite order (the last applied is undone first).
        inverse.reverse();

        // New cursor positions, shifting by the size change of earlier edits.
        let mut shift: isize = 0;
        let mut after = vec![Selection::cursor(0); self.selections.len()];
        for (i, range, text, cursor) in &plans {
            let start = (range.start as isize + shift) as usize;
            after[*i] = Selection::cursor(start + cursor);
            shift += text.chars().count() as isize - range.len() as isize;
        }
        self.selections = after;
        self.normalise();
        self.history.record(
            kind,
            forward,
            inverse,
            before,
            self.selections.clone(),
            word_break,
        );
    }

    /// Type `text` at every cursor, replacing selections.
    pub fn insert(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let kind = if text.chars().count() == 1 && text != "\n" {
            Kind::Insert
        } else {
            Kind::Other
        };
        // A new word starts a new undo step.
        let word_break = text.chars().all(char::is_whitespace);
        self.edit_each(kind, word_break, |_, sel| {
            (sel.range(), text.to_owned(), text.chars().count())
        });
    }

    /// Paste: like insert, but always its own undo step. With one line of
    /// clipboard per cursor, each cursor gets its own line.
    pub fn paste(&mut self, text: &str) {
        let lines: Vec<&str> = text.lines().collect();
        let per_cursor = self.selections.len() > 1 && lines.len() == self.selections.len();
        let mut n = 0;
        self.edit_each(Kind::Other, true, |_, sel| {
            let t = if per_cursor {
                lines[n].to_owned()
            } else {
                text.to_owned()
            };
            n += 1;
            let len = t.chars().count();
            (sel.range(), t, len)
        });
    }

    /// The selected text (lines joined with "\n" for several cursors), or
    /// the whole current line when nothing is selected, like most IDEs.
    pub fn copy(&self) -> String {
        if self.selections.iter().all(Selection::is_empty) {
            let line = self.buffer.line_of(self.primary().head);
            let range = selection::line_at(&self.buffer, self.buffer.line_start(line));
            return self.buffer.slice(range);
        }
        self.selections
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| self.buffer.slice(s.range()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Copy, then delete the selections (or whole lines if none).
    pub fn cut(&mut self) -> String {
        let text = self.copy();
        let whole_lines = self.selections.iter().all(Selection::is_empty);
        self.edit_each(Kind::Other, true, |buf, sel| {
            let range = if whole_lines {
                selection::line_at(buf, sel.head)
            } else {
                sel.range()
            };
            (range, String::new(), 0)
        });
        text
    }

    /// Backspace: delete the selection, or the char (or one indent level of
    /// spaces) before each cursor.
    pub fn backspace(&mut self) {
        let tab = self.config.tab_width;
        self.edit_each(Kind::Delete, false, |buf, sel| {
            if !sel.is_empty() {
                return (sel.range(), String::new(), 0);
            }
            let at = sel.head;
            if at == 0 {
                return (0..0, String::new(), 0);
            }
            // In leading spaces, delete back to the previous tab stop.
            let (line, col) = buf.line_col(at);
            let before: String = buf.line_text(line).chars().take(col).collect();
            if !before.is_empty() && before.chars().all(|c| c == ' ') {
                let remove = match col % tab {
                    0 => tab.min(col),
                    r => r,
                };
                return (at - remove..at, String::new(), 0);
            }
            let start = if at >= 2
                && buf.char_at(at - 1) == Some('\n')
                && buf.char_at(at - 2) == Some('\r')
            {
                at - 2
            } else {
                at - 1
            };
            (start..at, String::new(), 0)
        });
    }

    /// Forward delete.
    pub fn delete(&mut self) {
        let len = self.buffer.len_chars();
        self.edit_each(Kind::Delete, false, |buf, sel| {
            if !sel.is_empty() {
                return (sel.range(), String::new(), 0);
            }
            let at = sel.head;
            let end = if buf.char_at(at) == Some('\r') && buf.char_at(at + 1) == Some('\n') {
                at + 2
            } else {
                (at + 1).min(len)
            };
            (at..end, String::new(), 0)
        });
    }

    /// ⌥⌫: delete the word before each cursor.
    pub fn delete_word_back(&mut self) {
        self.edit_each(Kind::Other, true, |buf, sel| {
            if !sel.is_empty() {
                return (sel.range(), String::new(), 0);
            }
            (
                selection::word_left(buf, sel.head)..sel.head,
                String::new(),
                0,
            )
        });
    }

    /// ⌘⌫: delete back to the start of the line.
    pub fn delete_to_line_start(&mut self) {
        self.edit_each(Kind::Other, true, |buf, sel| {
            if !sel.is_empty() {
                return (sel.range(), String::new(), 0);
            }
            let start = buf.line_start(buf.line_of(sel.head));
            let start = if start == sel.head {
                start.saturating_sub(1)
            } else {
                start
            };
            (start..sel.head, String::new(), 0)
        });
    }

    /// Enter: new line keeping the indent; after `{`, `(` or `[` indent one
    /// more, and if the closer follows the cursor put it on its own line.
    pub fn newline(&mut self) {
        let unit = self.indent_unit();
        self.edit_each(Kind::Other, true, |buf, sel| {
            let range = sel.range();
            let line = buf.line_of(range.start);
            let indent = buf.indent_of(line);
            let prev = range.start.checked_sub(1).and_then(|p| buf.char_at(p));
            let next = buf.char_at(range.end);
            match OPENERS.iter().find(|(open, _)| Some(*open) == prev) {
                Some((_, close)) if Some(*close) == next => {
                    let inner = format!("\n{indent}{unit}");
                    let cursor = inner.chars().count();
                    (range, format!("{inner}\n{indent}"), cursor)
                }
                Some(_) => {
                    let t = format!("\n{indent}{unit}");
                    let n = t.chars().count();
                    (range, t, n)
                }
                None => {
                    let t = format!("\n{indent}");
                    let n = t.chars().count();
                    (range, t, n)
                }
            }
        });
    }

    /// One level of indent: a tab, or spaces if the setting says so.
    fn indent_unit(&self) -> String {
        if self.config.insert_spaces {
            " ".repeat(self.config.tab_width)
        } else {
            "\t".to_owned()
        }
    }

    /// Tab: with a multi-line selection, indent those lines; otherwise
    /// insert a tab, or spaces up to the next tab stop.
    pub fn tab(&mut self) {
        let spans_lines = self.selections.iter().any(|s| {
            let r = s.range();
            self.buffer.line_of(r.start) != self.buffer.line_of(r.end)
        });
        if spans_lines {
            self.indent_lines(true);
            return;
        }
        let Config {
            tab_width,
            insert_spaces,
        } = self.config;
        self.edit_each(Kind::Other, true, |buf, sel| {
            if !insert_spaces {
                return (sel.range(), "\t".to_owned(), 1);
            }
            let (line, col) = buf.line_col(sel.range().start);
            let x = buf.visual_col(line, col, tab_width);
            let n = tab_width - x % tab_width;
            (sel.range(), " ".repeat(n), n)
        });
    }

    /// ⇧Tab: outdent every line touched by a selection.
    pub fn outdent(&mut self) {
        self.indent_lines(false);
    }

    /// Indent or outdent each line touched by the selections, keeping the
    /// selections over the same text.
    fn indent_lines(&mut self, indent: bool) {
        let before = self.selections.clone();
        let unit = self.indent_unit();
        let tab = self.config.tab_width;
        let lines = self.touched_lines();

        // (line start, chars removed or added) for remapping cursors.
        let mut changes: Vec<(usize, isize)> = Vec::new();
        let mut forward = Vec::new();
        let mut inverse = Vec::new();
        for &line in lines.iter().rev() {
            let start = self.buffer.line_start(line);
            let edit = if indent {
                if self.buffer.line_len(line) == 0 {
                    continue; // leave blank lines blank
                }
                Edit {
                    range: start..start,
                    text: unit.clone(),
                }
            } else {
                let text = self.buffer.line_text(line);
                let n = if text.starts_with('\t') {
                    1
                } else {
                    text.chars().take(tab).take_while(|c| *c == ' ').count()
                };
                if n == 0 {
                    continue;
                }
                Edit {
                    range: start..start + n,
                    text: String::new(),
                }
            };
            let delta = edit.text.chars().count() as isize - edit.range.len() as isize;
            inverse.push(self.apply_edit(&edit));
            forward.push(edit);
            changes.push((start, delta));
        }
        if forward.is_empty() {
            return;
        }
        inverse.reverse();
        changes.reverse(); // now in document order
        let map = |offset: usize| -> usize {
            let mut shift: isize = 0;
            for &(start, delta) in &changes {
                if start > offset {
                    break;
                }
                // A cursor inside removed indent lands at the line start.
                if delta < 0 && offset < start + delta.unsigned_abs() {
                    return (start as isize + shift) as usize;
                }
                shift += delta;
            }
            (offset as isize + shift) as usize
        };
        for sel in &mut self.selections {
            sel.anchor = map(sel.anchor);
            sel.head = map(sel.head);
            sel.goal = None;
            sel.upstream = false;
        }
        self.history.record(
            Kind::Other,
            forward,
            inverse,
            before,
            self.selections.clone(),
            true,
        );
    }

    /// Replace each range (sorted, non-overlapping, char offsets) with its
    /// text as one undo step (find and replace, #29). Afterwards the cursor
    /// sits after edit `cursor_after`, or, with None, the cursors keep
    /// their places, shifted by the edits before them.
    pub fn replace_ranges(
        &mut self,
        edits: &[(std::ops::Range<usize>, String)],
        cursor_after: Option<usize>,
    ) {
        if edits.is_empty() {
            return;
        }
        let before = self.selections.clone();
        let mut forward = Vec::with_capacity(edits.len());
        let mut inverse = Vec::with_capacity(edits.len());
        for (range, text) in edits.iter().rev() {
            let edit = Edit {
                range: range.clone(),
                text: text.clone(),
            };
            inverse.push(self.apply_edit(&edit));
            forward.push(edit);
        }
        inverse.reverse();
        // Where an old offset lands: shifted by earlier edits; inside a
        // replaced range, at the end of its new text.
        let map = |offset: usize| -> usize {
            let mut shift: isize = 0;
            for (range, text) in edits {
                let delta = text.chars().count() as isize - range.len() as isize;
                if range.end <= offset && !(range.is_empty() && range.start == offset) {
                    shift += delta;
                } else if range.start < offset {
                    return (range.start as isize + shift) as usize + text.chars().count();
                } else {
                    break;
                }
            }
            (offset as isize + shift) as usize
        };
        self.selections = match cursor_after.and_then(|i| edits.get(i)) {
            Some((range, text)) => {
                vec![Selection::cursor(map(range.start) + text.chars().count())]
            }
            None => self
                .selections
                .iter()
                .map(|s| Selection {
                    anchor: map(s.anchor),
                    head: map(s.head),
                    goal: None,
                    upstream: false,
                })
                .collect(),
        };
        self.normalise();
        self.history.record(
            Kind::Other,
            forward,
            inverse,
            before,
            self.selections.clone(),
            true,
        );
    }

    pub fn undo(&mut self) {
        if let Some(t) = self.history.undo() {
            for edit in &t.inverse {
                self.apply_edit(edit);
            }
            self.selections = t.before;
        }
    }

    pub fn redo(&mut self) {
        if let Some(t) = self.history.redo() {
            for edit in &t.forward {
                self.apply_edit(edit);
            }
            self.selections = t.after;
        }
    }

    /// Screen width of the longest line, for the horizontal scroll bar.
    pub fn max_line_width(&self) -> usize {
        (0..self.buffer.len_lines())
            .map(|l| visual_width(self.buffer.line_text(l).chars(), self.config.tab_width))
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
