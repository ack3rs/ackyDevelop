//! Soft breaks are view positions, never edits. Store only continuation
//! starts. A line's first row is its line number plus all preceding breaks.

use std::ops::Range;

use super::buffer::{Buffer, char_width, is_line_break};
use super::selection::Selection;

#[derive(Debug, PartialEq)]
struct Break {
    row: usize,
    offset: usize,
    /// Logical cell column, so tab stops survive a wrap.
    column: usize,
}

#[derive(Debug, Default)]
pub struct Layout {
    key: Option<(u64, usize, Option<usize>)>,
    breaks: Vec<Break>,
    /// Rows hidden by folds (#28), in unfolded row numbers: sorted and
    /// disjoint. Public row numbers count visible rows only.
    hidden: Vec<Range<usize>>,
    /// (buffer version, fold version, break count) `hidden` was built for.
    hidden_key: Option<(u64, u64, usize)>,
}

#[derive(Debug)]
pub struct Row {
    pub line: usize,
    pub chars: Range<usize>,
    pub column: usize,
    pub last: bool,
}

impl Layout {
    /// Return whether the geometry changed (as opposed to a text edit).
    pub fn update(&mut self, buf: &Buffer, tab: usize, columns: Option<usize>) -> bool {
        let key = (buf.version(), tab, columns);
        if self.key == Some(key) {
            return false;
        }
        let resized = self.key.is_some_and(|(_, t, w)| (t, w) != (tab, columns));
        let previous = self.key.replace(key);
        let Some(width) = columns else {
            self.breaks.clear();
            return resized;
        };

        // A single edit only changes wrapping on the affected lines.
        // Include the preceding character in case the edit joins a CRLF.
        if !resized
            && previous.is_some_and(|(v, _, _)| v + 1 == buf.version())
            && let Some(change) = &buf.last_change
        {
            let first = buf.line_of(change.inserted.start.saturating_sub(1));
            let last = buf.line_of(change.inserted.end);
            let start = buf.line_start(first);
            let old_end = buf
                .rope()
                .line_to_char(last + 1)
                .strict_add_signed(-change.chars_delta);
            let from = self.breaks.partition_point(|b| b.offset < start);
            let to = self.breaks.partition_point(|b| b.offset < old_end);
            let mut new = Vec::new();
            Self::wrap(&mut new, buf, first..last + 1, from, tab, width);
            let row_delta = change.lines_delta + new.len() as isize - (to - from) as isize;
            for b in &mut self.breaks[to..] {
                b.offset = b.offset.strict_add_signed(change.chars_delta);
                b.row = b.row.strict_add_signed(row_delta);
            }
            self.breaks.splice(from..to, new);
        } else {
            self.breaks.clear();
            Self::wrap(&mut self.breaks, buf, 0..buf.len_lines(), 0, tab, width);
        }
        resized
    }

    fn wrap(
        breaks: &mut Vec<Break>,
        buf: &Buffer,
        lines: Range<usize>,
        preceding: usize,
        tab: usize,
        width: usize,
    ) {
        let mut start = buf.line_start(lines.start);
        let text = buf.rope().lines_at(lines.start);
        for (line, text) in lines.zip(text) {
            if text.len_chars() * tab.max(2) > width {
                Self::wrap_line(text, tab, width.max(1), |at, column| {
                    breaks.push(Break {
                        row: line + preceding + breaks.len() + 1,
                        offset: start + at,
                        column,
                    });
                });
            }
            start += text.len_chars();
        }
    }

    fn wrap_line(
        text: ropey::RopeSlice<'_>,
        tab: usize,
        width: usize,
        mut push: impl FnMut(usize, usize),
    ) {
        let mut x = 0;
        let mut row_x = 0;
        let mut word_break = None;
        let mut has_word = false;
        for (i, ch) in text.chars().enumerate() {
            if is_line_break(ch) {
                break;
            }
            let cells = char_width(ch, x, tab);
            if x > row_x && x + cells - row_x > width {
                // Prefer the last fitting word boundary. A word longer than
                // the entire row must also split before the current char.
                if let Some((offset, column)) = word_break.take() {
                    push(offset, column);
                    row_x = column;
                }
                if x > row_x && x + cells - row_x > width {
                    push(i, x);
                    row_x = x;
                }
                has_word = x > row_x;
            }
            x += cells;
            if !ch.is_whitespace() {
                has_word = true;
            } else if has_word {
                word_break = Some((i + 1, x));
            }
        }
    }

    /// Hide the rows of these lines (sorted, disjoint line ranges from
    /// the folds). Cheap to call every frame: it only rebuilds when the
    /// text, wrapping or folds changed.
    pub fn set_hidden(&mut self, buf: &Buffer, folds_version: u64, lines: &[Range<usize>]) {
        let key = (buf.version(), folds_version, self.breaks.len());
        if self.hidden_key == Some(key) && !(lines.is_empty() && !self.hidden.is_empty()) {
            return;
        }
        self.hidden_key = Some(key);
        let total = self.raw_len(buf);
        self.hidden = lines
            .iter()
            .filter(|r| r.start < buf.len_lines())
            .map(|r| {
                let end = if r.end >= buf.len_lines() {
                    total
                } else {
                    self.first_row(buf, r.end)
                };
                self.first_row(buf, r.start)..end
            })
            .filter(|r| !r.is_empty())
            .collect();
    }

    /// The first (unfolded) row of `line`.
    fn first_row(&self, buf: &Buffer, line: usize) -> usize {
        let start = buf.line_start(line);
        line + self.breaks.partition_point(|b| b.offset < start)
    }

    fn raw_len(&self, buf: &Buffer) -> usize {
        buf.len_lines() + self.breaks.len()
    }

    /// Unfolded row → visible row. A hidden row maps to the visible row
    /// just above it (the fold's header).
    fn to_visible(&self, raw: usize) -> usize {
        let mut skipped = 0;
        for r in &self.hidden {
            if raw < r.start {
                break;
            }
            if raw < r.end {
                return (r.start - skipped).saturating_sub(1);
            }
            skipped += r.len();
        }
        raw - skipped
    }

    /// Visible row → unfolded row.
    fn to_raw(&self, visible: usize) -> usize {
        let mut raw = visible;
        for r in &self.hidden {
            if raw < r.start {
                break;
            }
            raw += r.len();
        }
        raw
    }

    /// Visible rows.
    pub fn len(&self, buf: &Buffer) -> usize {
        self.raw_len(buf) - self.hidden.iter().map(Range::len).sum::<usize>()
    }

    pub fn row_index(&self, buf: &Buffer, sel: Selection) -> usize {
        let raw = buf.line_of(sel.head)
            + self.breaks.partition_point(|b| {
                b.offset < sel.head || (b.offset == sel.head && !sel.upstream)
            });
        self.to_visible(raw)
    }

    /// A visible row.
    pub fn row(&self, buf: &Buffer, index: usize) -> Row {
        self.raw_row(buf, self.to_raw(index))
    }

    fn raw_row(&self, buf: &Buffer, index: usize) -> Row {
        let count = self.breaks.partition_point(|b| b.row <= index);
        let line = index - count;
        let prev = self.breaks[..count].last().filter(|b| b.row == index);
        let next = self.breaks.get(count).filter(|b| b.row == index + 1);
        Row {
            line,
            chars: prev.map_or_else(|| buf.line_start(line), |b| b.offset)
                ..next.map_or_else(|| buf.line_end(line), |b| b.offset),
            column: prev.map_or(0, |b| b.column),
            last: next.is_none(),
        }
    }
}

impl Row {
    /// Screen cell relative to this row, including expanded tabs.
    pub fn cell(&self, buf: &Buffer, at: usize, tab: usize) -> usize {
        let chars = buf.rope().slice(self.chars.start..at.min(self.chars.end));
        chars
            .chars()
            .fold(self.column, |x, ch| x + char_width(ch, x, tab))
            - self.column
    }

    /// Resolve a cell to the nearest character edge, keeping a click at
    /// the trailing edge on this row even when the next starts there.
    pub fn hit(&self, buf: &Buffer, cell: usize, tab: usize) -> Selection {
        let mut x = 0;
        for (i, ch) in buf.rope().slice(self.chars.clone()).chars().enumerate() {
            let w = char_width(ch, self.column + x, tab);
            if cell < x + w {
                let at = self.chars.start + i + usize::from((cell - x) * 2 >= w);
                return self.cursor(at);
            }
            x += w;
        }
        self.cursor(self.chars.end)
    }

    pub fn cursor(&self, at: usize) -> Selection {
        Selection {
            upstream: !self.last && at == self.chars.end,
            ..Selection::cursor(at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::buffer::Edit;

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn hidden_lines_are_skipped_by_row_numbers() {
        // Lines 0..6; line 1 wraps onto two rows at width 4.
        let buf = Buffer::from_str("a\nbbbbbb\nc\nd\ne\nf");
        let mut layout = Layout::default();
        layout.update(&buf, 4, Some(4));
        assert_eq!(layout.len(&buf), 7);
        // Fold hides lines 1..3 (the wrapped line and "c").
        layout.set_hidden(&buf, 1, &[1..3]);
        assert_eq!(layout.len(&buf), 4, "a, d, e, f");
        let lines: Vec<usize> = (0..4).map(|i| layout.row(&buf, i).line).collect();
        assert_eq!(lines, [0, 3, 4, 5]);
        // A cursor in hidden text belongs to the header row.
        let in_c = Selection::cursor(buf.line_start(2));
        assert_eq!(layout.row_index(&buf, in_c), 0);
        let in_e = Selection::cursor(buf.line_start(4));
        assert_eq!(layout.row_index(&buf, in_e), 2);
        // Hiding to the end of the text.
        layout.set_hidden(&buf, 2, &[4..6]);
        assert_eq!(layout.len(&buf), 5);
        layout.set_hidden(&buf, 3, &[]);
        assert_eq!(layout.len(&buf), 7);
    }

    #[test]
    fn incremental_breaks_match_a_fresh_layout_across_line_joins_and_splits() {
        let original = "a long line\r\n\tsecond\n\nthird🙂中\rfourth long line";
        let mut buf = Buffer::from_str(original);
        let mut layout = Layout::default();
        layout.update(&buf, 4, Some(4));
        for at in 0..=buf.len_chars() {
            for text in ["", "x", "a b c", "\r", "\n", "\r\n", "\t中\nf"] {
                let inverse = buf.apply(&Edit {
                    range: at..(at + 2).min(buf.len_chars()),
                    text: text.into(),
                });
                layout.update(&buf, 4, Some(4));
                let mut fresh = Layout::default();
                fresh.update(&buf, 4, Some(4));
                assert_eq!(layout.breaks, fresh.breaks, "offset {at}, edit {text:?}");
                buf.apply(&inverse);
                layout.update(&buf, 4, Some(4));
                fresh = Layout::default();
                fresh.update(&buf, 4, Some(4));
                assert_eq!(
                    layout.breaks, fresh.breaks,
                    "undo offset {at}, edit {text:?}"
                );
            }
        }
    }
}
