//! Transient character ranges. Decorations never modify text or history.

use std::ops::Range;

use ropey::Rope;
use tree_sitter::Tree;

use super::buffer::Buffer;
use super::layout::Row;
use super::selection::Selection;

/// A short, single-line selection supplies a case-sensitive literal search.
pub struct Occurrences {
    selected: Range<usize>,
    needle: String,
}

impl Occurrences {
    pub fn new(buf: &Buffer, selections: &[Selection]) -> Option<Self> {
        let [sel] = selections else { return None };
        let selected = sel.range();
        if selected.is_empty()
            || selected.len() > 256
            || buf.line_of(selected.start) != buf.line_of(selected.end)
        {
            return None;
        }
        let needle = buf.slice(selected.clone());
        (!needle.trim().is_empty()).then_some(Self { selected, needle })
    }

    /// Only search the visible cells, with enough context on each side to
    /// include hits crossing a soft break or the edge of a scrolled line.
    pub fn in_row(
        &self,
        buf: &Buffer,
        row: &Row,
        tab: usize,
        cells: Range<usize>,
    ) -> Vec<Range<usize>> {
        let left = if cells.start == 0 {
            row.chars.start
        } else {
            row.hit(buf, cells.start.saturating_sub(tab), tab).head
        };
        // Every character occupies at least one cell.
        let right = (left + cells.len() + tab + 1).min(row.chars.end);
        let margin = self.selected.len() - 1;
        let start = left.saturating_sub(margin);
        let end = (right + margin).min(buf.len_chars());
        let base = buf.rope().char_to_byte(start);
        buf.slice(start..end)
            .match_indices(&self.needle)
            .filter_map(|(byte, _)| {
                let from = buf.rope().byte_to_char(base + byte);
                let to = from + self.selected.len();
                if to <= self.selected.start || from >= self.selected.end {
                    on_row(&(from..to), row)
                } else {
                    None
                }
            })
            .collect()
    }
}

/// Walk only branches with parser errors in the requested byte range.
/// Missing tokens are zero-width, so the painter gives them a cell.
pub fn syntax_errors(
    tree: &Tree,
    rope: &Rope,
    visible: &Range<usize>,
    out: &mut Vec<Range<usize>>,
) {
    if !tree.root_node().has_error() {
        return;
    }
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.has_error() && node.start_byte() <= visible.end && node.end_byte() >= visible.start
        {
            if node.is_error() || node.is_missing() {
                out.push(rope.byte_to_char(node.start_byte())..rope.byte_to_char(node.end_byte()));
            } else if cursor
                .goto_first_child_for_byte(visible.start.saturating_sub(1))
                .is_some()
            {
                continue;
            }
        }
        while cursor.node().start_byte() > visible.end || !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Intersect with a visual row. A missing token on a soft break belongs
/// to the continuation, just like the caret.
pub fn on_row(range: &Range<usize>, row: &Row) -> Option<Range<usize>> {
    let start = range.start.max(row.chars.start);
    let end = range.end.min(row.chars.end);
    (start < end || (range.is_empty() && start == end && (start < row.chars.end || row.last)))
        .then_some(start..end)
}
