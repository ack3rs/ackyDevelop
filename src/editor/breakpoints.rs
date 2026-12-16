//! Breakpoint lines that stay with their code as the text changes (#43).
//! An edit moves them by arithmetic; a whole new text (a reload, a
//! formatter's output) by comparing lines.

use std::collections::BTreeSet;
use std::ops::Range;

use super::buffer::{Buffer, Edit};
use super::changes;

/// One document's breakpoints (0-based lines).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoints {
    pub lines: BTreeSet<usize>,
    /// The text moved or removed some since the last [`Self::take_moved`].
    moved: bool,
}

/// What an edit is about to replace, taken before it is applied.
pub struct Before {
    first: usize,
    last: usize,
    /// Nothing but indentation on the first line before the edit.
    starts_line: bool,
    /// There is text on the last line after the edit.
    tail: bool,
    /// The lines touched, for an edit that replaces lines with lines.
    text: Option<String>,
}

impl Before {
    pub fn new(buffer: &Buffer, edit: &Edit) -> Self {
        let len = buffer.len_chars();
        let (start, end) = (edit.range.start.min(len), edit.range.end.min(len));
        let (first, last) = (buffer.line_of(start), buffer.line_of(end));
        let blank = |r: Range<usize>| buffer.slice(r).chars().all(char::is_whitespace);
        Self {
            first,
            last,
            starts_line: blank(buffer.line_start(first)..start),
            tail: !blank(end..buffer.line_end(last).max(end)),
            text: (first < last && edit.text.contains('\n'))
                .then(|| lines_text(buffer, first..last + 1)),
        }
    }
}

fn lines_text(buffer: &Buffer, lines: Range<usize>) -> String {
    lines
        .map(|l| buffer.line_text(l))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Breakpoints {
    /// Follow an edit that has just been applied.
    pub fn edited(&mut self, before: &Before, edit: &Edit, buffer: &Buffer, delta: isize) {
        let Before {
            first,
            last,
            starts_line,
            tail,
            ..
        } = *before;
        let hunks = before.text.as_ref().map(|old| {
            let new = lines_text(buffer, first..last.strict_add_signed(delta) + 1);
            changes::hunks(old, &new)
        });
        self.map(|line| {
            if line < first {
                Some(line)
            } else if line > last {
                Some(line.strict_add_signed(delta))
            } else if let Some(hunks) = &hunks {
                changes::follow(hunks, line - first).map(|l| l + first)
            } else if line == first && !starts_line {
                Some(line)
            } else if line == last && tail {
                // Its text is what follows the edit, pushed down or up.
                Some(line.strict_add_signed(delta))
            } else if first == last {
                Some(line)
            } else {
                // Its line was deleted, unless new text took its place.
                (line == first && !edit.text.trim().is_empty()).then_some(line)
            }
        });
    }

    /// Follow a change of the whole text.
    pub fn replaced(&mut self, old: &str, new: &str) {
        if !self.lines.is_empty() {
            let hunks = changes::hunks(old, new);
            self.map(|line| changes::follow(&hunks, line));
        }
    }

    fn map(&mut self, f: impl Fn(usize) -> Option<usize>) {
        let lines: BTreeSet<usize> = self.lines.iter().filter_map(|l| f(*l)).collect();
        if lines != self.lines {
            self.lines = lines;
            self.moved = true;
        }
    }

    /// Report the lines again even if they haven't moved (after a save,
    /// when the copy on disk has caught up with them).
    pub fn touch(&mut self) {
        self.moved |= !self.lines.is_empty();
    }

    pub fn take_moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::selection::Selection;
    use crate::editor::{Config, EditorCore};

    const TEXT: &str = "a()\n\tb()\n\tc()\nd()\n";

    fn editor(text: &str, lines: &[usize]) -> EditorCore {
        let mut e = EditorCore::new(text, Config::default());
        e.breakpoints.lines = lines.iter().copied().collect();
        e
    }

    fn lines(e: &EditorCore) -> Vec<usize> {
        e.breakpoints.lines.iter().copied().collect()
    }

    fn at(e: &mut EditorCore, line: usize, col: usize) {
        let offset = e.buffer.offset(line, col);
        e.selections = vec![Selection::cursor(offset)];
    }

    fn select(e: &mut EditorCore, from: (usize, usize), to: (usize, usize)) {
        let range = e.buffer.offset(from.0, from.1)..e.buffer.offset(to.0, to.1);
        e.select(range);
    }

    #[test]
    fn lines_added_and_removed_above_move_them() {
        let mut e = editor(TEXT, &[0, 2]);
        at(&mut e, 1, 4);
        e.newline();
        assert_eq!(lines(&e), [0, 3]);
        assert!(e.breakpoints.take_moved());
        e.undo();
        assert_eq!(lines(&e), [0, 2]);
        e.redo();
        assert_eq!(lines(&e), [0, 3]);
        e.breakpoints.take_moved();
        at(&mut e, 3, 4);
        e.newline();
        assert_eq!(lines(&e), [0, 3], "a line added below");
        assert!(!e.breakpoints.take_moved());
    }

    #[test]
    fn enter_on_the_line_itself_keeps_it_with_its_text() {
        for col in [0, 1] {
            let mut e = editor(TEXT, &[2]);
            at(&mut e, 2, col);
            e.newline();
            assert_eq!(lines(&e), [3], "before the text, column {col}");
            e.undo();
            assert_eq!(lines(&e), [2]);
        }
        for col in [2, 4] {
            let mut e = editor(TEXT, &[2]);
            at(&mut e, 2, col);
            e.newline();
            assert_eq!(lines(&e), [2], "inside or after the text, column {col}");
        }
    }

    #[test]
    fn joining_lines_keeps_it_and_typing_leaves_it_alone() {
        let mut e = editor(TEXT, &[2]);
        at(&mut e, 2, 0);
        e.backspace();
        assert_eq!(lines(&e), [1]);
        let mut e = editor(TEXT, &[2]);
        at(&mut e, 2, 1);
        e.insert("x");
        e.backspace();
        assert_eq!(lines(&e), [2]);
    }

    #[test]
    fn deleting_the_line_removes_it() {
        let mut e = editor(TEXT, &[1, 2, 3]);
        select(&mut e, (1, 0), (2, 0));
        e.backspace();
        assert_eq!(lines(&e), [1, 2], "the two below move up");
        // From the end of the line before to the end of the line.
        let mut e = editor(TEXT, &[2, 3]);
        select(&mut e, (1, 4), (2, 4));
        e.backspace();
        assert_eq!(lines(&e), [2]);
    }

    #[test]
    fn replaced_lines_are_matched_up() {
        // One edit over the lot, as a formatter's result arrives.
        let mut e = editor(TEXT, &[1, 2]);
        select(&mut e, (0, 0), (3, 3));
        e.insert("a()\n\n\tb()\n\n\tc()\nd(1)");
        assert_eq!(lines(&e), [2, 4]);
        e.undo();
        assert_eq!(lines(&e), [1, 2]);
    }

    #[test]
    fn several_cursors() {
        let mut e = editor(TEXT, &[2]);
        e.selections = [(0, 3), (1, 4)]
            .map(|(l, c)| Selection::cursor(e.buffer.offset(l, c)))
            .to_vec();
        e.newline();
        assert_eq!(lines(&e), [4]);
    }

    #[test]
    fn a_reload_matches_lines() {
        let mut e = editor(TEXT, &[2, 3]);
        e.set_text("// new\na()\n\tb()\n\tc()\n");
        assert_eq!(lines(&e), [3], "c() moved, d() has gone");
    }
}
