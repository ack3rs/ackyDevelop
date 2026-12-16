//! Text storage: a rope with char-offset edits and line/column helpers.
//!
//! Positions are char offsets (not bytes). Lines and columns are 0-based
//! here; the UI adds 1 when showing them.

use std::ops::Range;

use ropey::Rope;

/// Replace `range` (chars) with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Buffer {
    rope: Rope,
    /// Bumped on every change; caches key off it.
    version: u64,
    pub(super) last_change: Option<Change>,
}

/// The new text range and how far subsequent positions moved.
#[derive(Clone, Debug)]
pub(super) struct Change {
    pub inserted: Range<usize>,
    pub chars_delta: isize,
    pub lines_delta: isize,
}

impl Buffer {
    pub fn from_str(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            version: 0,
            last_change: None,
        }
    }

    /// A disk reload also invalidates the view's versioned caches.
    pub fn replace(&mut self, text: &str) {
        self.rope = Rope::from_str(text);
        self.last_change = None;
        self.version += 1;
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn char_at(&self, offset: usize) -> Option<char> {
        (offset < self.len_chars()).then(|| self.rope.char(offset))
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope.slice(range).to_string()
    }

    /// Apply `edit`; returns the edit that undoes it.
    pub fn apply(&mut self, edit: &Edit) -> Edit {
        let start = edit.range.start.min(self.len_chars());
        let end = edit.range.end.clamp(start, self.len_chars());
        let old_lines = self.len_lines();
        let removed = self.slice(start..end);
        if end > start {
            self.rope.remove(start..end);
        }
        if !edit.text.is_empty() {
            self.rope.insert(start, &edit.text);
        }
        self.version += 1;
        let inserted = start..start + edit.text.chars().count();
        self.last_change = Some(Change {
            inserted: inserted.clone(),
            chars_delta: inserted.end as isize - end as isize,
            lines_delta: self.len_lines() as isize - old_lines as isize,
        });
        Edit {
            range: inserted,
            text: removed,
        }
    }

    /// Line index containing `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        self.rope.char_to_line(offset.min(self.len_chars()))
    }

    /// First char offset of `line`.
    pub fn line_start(&self, line: usize) -> usize {
        self.rope
            .line_to_char(line.min(self.len_lines().saturating_sub(1)))
    }

    /// Length of `line` in chars, not counting its line ending.
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0;
        }
        let slice = self.rope.line(line);
        let mut len = slice.len_chars();
        if len > 0 && is_line_break(slice.char(len - 1)) {
            len -= 1;
            if len > 0 && slice.char(len) == '\n' && slice.char(len - 1) == '\r' {
                len -= 1;
            }
        }
        len
    }

    /// Offset just past the last char of `line` (before its line ending).
    pub fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_len(line)
    }

    /// The text of `line` without its line ending.
    pub fn line_text(&self, line: usize) -> String {
        let start = self.line_start(line);
        self.slice(start..start + self.line_len(line))
    }

    /// (line, column) for `offset`, column in chars.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.len_chars());
        let line = self.line_of(offset);
        (line, offset - self.line_start(line))
    }

    /// Offset for (line, column), clamped to the line's length.
    pub fn offset(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.len_lines().saturating_sub(1));
        self.line_start(line) + col.min(self.line_len(line))
    }

    /// Leading spaces and tabs of `line`.
    pub fn indent_of(&self, line: usize) -> String {
        self.line_text(line)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    }

    /// Screen column of char column `col` on `line`, with tabs expanded.
    pub fn visual_col(&self, line: usize, col: usize, tab_width: usize) -> usize {
        visual_width(self.line_text(line).chars().take(col), tab_width)
    }
}

/// Match the line endings recognised by Ropey, including CRLF pairs.
pub(super) fn is_line_break(ch: char) -> bool {
    matches!(
        ch,
        '\r' | '\n' | '\x0b' | '\x0c' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Cells a char takes at screen column `x`.
pub fn char_width(ch: char, x: usize, tab_width: usize) -> usize {
    match ch {
        '\t' => {
            let tab = tab_width.max(1);
            tab - x % tab
        }
        c if is_wide(c) => 2,
        _ => 1,
    }
}

/// Total screen width of `chars` starting at column 0.
pub fn visual_width(chars: impl Iterator<Item = char>, tab_width: usize) -> usize {
    chars.fold(0, |x, ch| x + char_width(ch, x, tab_width))
}

/// East Asian wide characters and most emoji take two cells.
fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF |
        0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF |
        0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 |
        0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD)
}

/// Word characters for word movement and double-click.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_returns_inverse() {
        let mut b = Buffer::from_str("hello world");
        let undo = b.apply(&Edit {
            range: 6..11,
            text: "there".into(),
        });
        assert_eq!(b.slice(0..b.len_chars()), "hello there");
        b.apply(&undo);
        assert_eq!(b.slice(0..b.len_chars()), "hello world");
        assert_eq!(b.version(), 2);
    }

    #[test]
    fn lines_and_columns() {
        let b = Buffer::from_str("ab\r\ncde\n\nf");
        assert_eq!(b.len_lines(), 4);
        assert_eq!(b.line_len(0), 2, "CRLF not counted");
        assert_eq!(b.line_len(1), 3);
        assert_eq!(b.line_len(2), 0);
        assert_eq!(b.line_text(3), "f");
        assert_eq!(b.line_col(5), (1, 1));
        assert_eq!(b.offset(1, 99), b.line_end(1), "clamped");
    }

    #[test]
    fn unicode_is_counted_in_chars() {
        let b = Buffer::from_str("héllo 世界\n");
        assert_eq!(b.line_len(0), 8);
        assert_eq!(b.visual_col(0, 8, 4), 10, "wide chars take two cells");
    }

    #[test]
    fn tabs_expand_to_tab_stops() {
        let b = Buffer::from_str("\tx\ty");
        assert_eq!(b.visual_col(0, 1, 4), 4);
        assert_eq!(b.visual_col(0, 2, 4), 5);
        assert_eq!(b.visual_col(0, 3, 4), 8);
        assert_eq!(b.visual_col(0, 1, 8), 8);
    }

    #[test]
    fn indent_is_leading_whitespace() {
        let b = Buffer::from_str("\t  x := 1\n");
        assert_eq!(b.indent_of(0), "\t  ");
    }
}
