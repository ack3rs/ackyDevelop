//! Cursors, selections and cursor movement.

use std::ops::Range;

use super::buffer::{Buffer, is_word_char};
use super::layout::Layout;

/// A cursor (`anchor == head`) or a selection from `anchor` to `head`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    /// Screen column to aim for when moving up and down through shorter
    /// lines. Cleared by any horizontal movement.
    pub goal: Option<usize>,
    /// At a soft break, draw the head at the end of the preceding row.
    pub upstream: bool,
}

impl Selection {
    pub fn cursor(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
            goal: None,
            upstream: false,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Move the head to `to`; keep the anchor if extending.
    fn move_to(self, to: usize, extend: bool, goal: Option<usize>) -> Self {
        Self {
            anchor: if extend { self.anchor } else { to },
            head: to,
            goal,
            upstream: false,
        }
    }
}

/// Where a movement goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// First non-blank char, or column 0 if already there (IDE "smart home").
    LineStart,
    LineEnd,
    Up,
    Down,
    PageUp(usize),
    PageDown(usize),
    DocStart,
    DocEnd,
}

/// Apply `motion` to `sel`. With `extend` the selection grows; without it
/// a selection first collapses (←/→ go to its start/end, like macOS).
pub fn apply(
    buf: &Buffer,
    layout: &Layout,
    sel: Selection,
    motion: Motion,
    extend: bool,
    tab_width: usize,
) -> Selection {
    let head = sel.head;
    let len = buf.len_chars();
    match motion {
        Motion::Left if !extend && !sel.is_empty() => Selection::cursor(sel.range().start),
        Motion::Right if !extend && !sel.is_empty() => Selection::cursor(sel.range().end),
        Motion::Left => sel.move_to(prev_char(buf, head), extend, None),
        Motion::Right => sel.move_to(next_char(buf, head, len), extend, None),
        Motion::WordLeft => sel.move_to(word_left(buf, head), extend, None),
        Motion::WordRight => sel.move_to(word_right(buf, head), extend, None),
        Motion::LineStart | Motion::LineEnd => {
            let row = layout.row(buf, layout.row_index(buf, sel));
            let target = if motion == Motion::LineEnd {
                row.chars.end
            } else {
                let indent = buf
                    .rope()
                    .slice(row.chars.clone())
                    .chars()
                    .take_while(|ch| matches!(ch, ' ' | '\t'))
                    .count();
                let start = row.chars.start;
                if head == start + indent {
                    start
                } else {
                    start + indent
                }
            };
            let mut dest = row.cursor(target);
            if extend {
                dest.anchor = sel.anchor;
            }
            dest
        }
        Motion::Up => vertical(buf, layout, sel, -1, extend, tab_width),
        Motion::Down => vertical(buf, layout, sel, 1, extend, tab_width),
        Motion::PageUp(n) => vertical(buf, layout, sel, -(n as isize), extend, tab_width),
        Motion::PageDown(n) => vertical(buf, layout, sel, n as isize, extend, tab_width),
        Motion::DocStart => sel.move_to(0, extend, None),
        Motion::DocEnd => sel.move_to(len, extend, None),
    }
}

/// One char back, treating "\r\n" as one step.
fn prev_char(buf: &Buffer, at: usize) -> usize {
    if at >= 2 && buf.char_at(at - 1) == Some('\n') && buf.char_at(at - 2) == Some('\r') {
        at - 2
    } else {
        at.saturating_sub(1)
    }
}

fn next_char(buf: &Buffer, at: usize, len: usize) -> usize {
    if buf.char_at(at) == Some('\r') && buf.char_at(at + 1) == Some('\n') {
        at + 2
    } else {
        (at + 1).min(len)
    }
}

/// ⌥←: skip non-word chars backwards, then the word.
pub fn word_left(buf: &Buffer, mut at: usize) -> usize {
    while at > 0 && !buf.char_at(at - 1).is_some_and(is_word_char) {
        at -= 1;
    }
    while at > 0 && buf.char_at(at - 1).is_some_and(is_word_char) {
        at -= 1;
    }
    at
}

/// ⌥→: skip non-word chars forwards, then to the end of the word.
pub fn word_right(buf: &Buffer, mut at: usize) -> usize {
    let len = buf.len_chars();
    while at < len && !buf.char_at(at).is_some_and(is_word_char) {
        at += 1;
    }
    while at < len && buf.char_at(at).is_some_and(is_word_char) {
        at += 1;
    }
    at
}

fn vertical(
    buf: &Buffer,
    layout: &Layout,
    sel: Selection,
    lines: isize,
    extend: bool,
    tab_width: usize,
) -> Selection {
    let current = layout.row_index(buf, sel);
    let goal = sel
        .goal
        .unwrap_or_else(|| layout.row(buf, current).cell(buf, sel.head, tab_width));
    let target = current as isize + lines;
    // Past the first or last visual row, go to the document edge.
    if target < 0 {
        return sel.move_to(0, extend, Some(goal));
    }
    if target >= layout.len(buf) as isize {
        return sel.move_to(buf.len_chars(), extend, Some(goal));
    }
    let mut dest = layout.row(buf, target as usize).hit(buf, goal, tab_width);
    if extend {
        dest.anchor = sel.anchor;
    }
    dest.goal = Some(goal);
    dest
}

/// The variable at `at` as Go names it, with what it's a field of:
/// `user.Name` on `Name`, `user` on `user`.
///
/// `None` off a name, on a keyword or a function being called, and on a
/// field of something more than names (`list[0].Name`).
pub fn variable_at(buf: &Buffer, at: usize) -> Option<String> {
    const KEYWORDS: &[&str] = &[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "type",
        "var",
    ];
    let text = |r: Range<usize>| r.filter_map(|i| buf.char_at(i)).collect::<String>();
    let name = |r: &Range<usize>| {
        let word = text(r.clone());
        let first = word.chars().next()?;
        (is_word_char(first) && !first.is_numeric() && !KEYWORDS.contains(&word.as_str()))
            .then_some(())
    };
    let word = |c: Option<char>| c.is_some_and(is_word_char);
    // Just after a name counts as on it.
    let at = match at.checked_sub(1) {
        Some(before) if !word(buf.char_at(at)) && word(buf.char_at(before)) => before,
        _ => at,
    };
    let here = word_at(buf, at);
    name(&here)?;
    if buf.char_at(here.end) == Some('(') {
        return None;
    }
    let mut start = here.start;
    while start > 0 && buf.char_at(start - 1) == Some('.') {
        let before = word_at(buf, start.checked_sub(2)?);
        name(&before)?;
        start = before.start;
    }
    Some(text(start..here.end))
}

/// The word around `at` (double-click). Off a word, the run of same-kind
/// chars (spaces or punctuation).
pub fn word_at(buf: &Buffer, at: usize) -> Range<usize> {
    let len = buf.len_chars();
    let kind = |c: char| {
        if is_word_char(c) {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    let Some(here) = buf
        .char_at(at)
        .or_else(|| at.checked_sub(1).and_then(|p| buf.char_at(p)))
    else {
        return at..at;
    };
    if here == '\n' {
        return at..at;
    }
    let k = kind(here);
    let mut start = at.min(len);
    while start > 0
        && buf
            .char_at(start - 1)
            .is_some_and(|c| c != '\n' && kind(c) == k)
    {
        start -= 1;
    }
    let mut end = at.min(len);
    while end < len && buf.char_at(end).is_some_and(|c| c != '\n' && kind(c) == k) {
        end += 1;
    }
    start..end
}

/// The whole line around `at`, including its line ending (triple-click).
pub fn line_at(buf: &Buffer, at: usize) -> Range<usize> {
    let line = buf.line_of(at);
    let end = if line + 1 < buf.len_lines() {
        buf.line_start(line + 1)
    } else {
        buf.len_chars()
    };
    buf.line_start(line)..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_found_with_what_they_are_fields_of() {
        let at = |text: &str| {
            let at = text.find('|').unwrap();
            variable_at(&Buffer::from_str(&text.replace('|', "")), at)
        };
        assert_eq!(at("x := to|tal + 1").as_deref(), Some("total"));
        assert_eq!(at("f(a.user.Na|me)").as_deref(), Some("a.user.Name"));
        assert_eq!(at("f(a.us|er.Name)").as_deref(), Some("a.user"));
        assert_eq!(at("total| + 1").as_deref(), Some("total"), "its end");
        for none in [
            "x | + 1",       // space
            "x +| 1",        // punctuation
            "x + 1|2",       // a number
            "ret|urn x",     // a keyword
            "Print|ln(x)",   // a function
            "list[0].Na|me", // of something more than names
            "f().Na|me",
            "|",
        ] {
            assert_eq!(at(none), None, "{none}");
        }
    }

    fn go(text: &str, at: usize, m: Motion) -> usize {
        apply(
            &Buffer::from_str(text),
            &Layout::default(),
            Selection::cursor(at),
            m,
            false,
            4,
        )
        .head
    }

    #[test]
    fn left_right_and_crlf() {
        assert_eq!(go("ab", 0, Motion::Left), 0);
        assert_eq!(go("ab", 2, Motion::Right), 2);
        assert_eq!(go("a\r\nb", 1, Motion::Right), 3, "CRLF is one step");
        assert_eq!(go("a\r\nb", 3, Motion::Left), 1);
    }

    #[test]
    fn arrows_collapse_a_selection() {
        let b = Buffer::from_str("hello");
        let sel = Selection {
            anchor: 1,
            ..Selection::cursor(4)
        };
        assert_eq!(
            apply(&b, &Layout::default(), sel, Motion::Left, false, 4),
            Selection::cursor(1)
        );
        assert_eq!(
            apply(&b, &Layout::default(), sel, Motion::Right, false, 4),
            Selection::cursor(4)
        );
    }

    #[test]
    fn shift_extends() {
        let b = Buffer::from_str("hello");
        let s = apply(
            &b,
            &Layout::default(),
            Selection::cursor(1),
            Motion::Right,
            true,
            4,
        );
        let s = apply(&b, &Layout::default(), s, Motion::Right, true, 4);
        assert_eq!(s.range(), 1..3);
    }

    #[test]
    fn word_movement_like_macos() {
        let t = "fmt.Println(name, 42)";
        assert_eq!(go(t, 0, Motion::WordRight), 3);
        assert_eq!(go(t, 3, Motion::WordRight), 11);
        assert_eq!(go(t, 11, Motion::WordRight), 16);
        assert_eq!(go(t, 16, Motion::WordLeft), 12);
        assert_eq!(go(t, 12, Motion::WordLeft), 4);
    }

    #[test]
    fn smart_home_toggles_between_indent_and_column_zero() {
        let t = "\t\treturn x";
        assert_eq!(go(t, 8, Motion::LineStart), 2);
        assert_eq!(go(t, 2, Motion::LineStart), 0);
        assert_eq!(go(t, 0, Motion::LineStart), 2);
        assert_eq!(go(t, 3, Motion::LineEnd), 10);
    }

    #[test]
    fn up_down_keep_the_goal_column() {
        let b = Buffer::from_str("long line here\nab\nanother long one");
        let s = Selection::cursor(10);
        let s = apply(&b, &Layout::default(), s, Motion::Down, false, 4);
        assert_eq!(b.line_col(s.head), (1, 2), "clamped to the short line");
        let s = apply(&b, &Layout::default(), s, Motion::Down, false, 4);
        assert_eq!(b.line_col(s.head), (2, 10), "back to the goal column");
    }

    #[test]
    fn up_down_line_up_visually_across_tabs() {
        // Column 4 on screen: after the tab on line 0, after "abcd" on line 1.
        let b = Buffer::from_str("\tx\nabcdef");
        let s = apply(
            &b,
            &Layout::default(),
            Selection::cursor(1),
            Motion::Down,
            false,
            4,
        );
        assert_eq!(b.line_col(s.head), (1, 4));
    }

    #[test]
    fn up_on_first_line_goes_to_start() {
        assert_eq!(go("abc\ndef", 2, Motion::Up), 0);
        assert_eq!(go("abc\ndef", 5, Motion::Down), 7);
    }

    #[test]
    fn double_and_triple_click_ranges() {
        let b = Buffer::from_str("let user_name = 1\nnext");
        assert_eq!(word_at(&b, 6), 4..13);
        assert_eq!(word_at(&b, 13), 13..14, "the space run");
        assert_eq!(line_at(&b, 3), 0..18);
        assert_eq!(line_at(&b, 20), 18..22);
    }
}
