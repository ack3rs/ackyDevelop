//! Changed lines since the last commit (#16, #25): hunks between the file
//! at HEAD and the text in the editor, for the gutter's change markers and
//! rollback. Lines, 0-based, as the editor counts them (a trailing newline
//! makes a final empty line on both sides).

use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// What a hunk did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Modified,
    /// Lines removed; marked at the boundary before `new.start`.
    Deleted,
}

/// One run of changed lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Lines in the editor (empty for a deletion).
    pub new: Range<usize>,
    /// Lines at HEAD (empty for an addition).
    pub old: Range<usize>,
    /// The old lines' text, each ending in `\n`, for the popup and
    /// rollback.
    pub old_text: String,
    /// Lines in the whole old file (to tell a hunk at its very end).
    pub old_total: usize,
}

impl Hunk {
    pub fn kind(&self) -> Kind {
        match (self.old.is_empty(), self.new.is_empty()) {
            (true, _) => Kind::Added,
            (false, true) => Kind::Deleted,
            (false, false) => Kind::Modified,
        }
    }
}

/// Lines without their endings (`\r\n` and `\n` compare equal).
fn lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// The hunks turning `old` into `new`. Gives up (no hunks) on files so
/// different that diffing takes too long.
pub fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    let a = lines(old);
    let b = lines(new);
    let deadline = Instant::now() + Duration::from_millis(80);
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &a, &b, Some(deadline));
    let mut out: Vec<Hunk> = Vec::new();
    let mut current: Option<(Range<usize>, Range<usize>)> = None;
    let mut flush = |current: &mut Option<(Range<usize>, Range<usize>)>| {
        if let Some((o, n)) = current.take() {
            let mut old_text = String::new();
            for line in &a[o.clone()] {
                old_text.push_str(line);
                old_text.push('\n');
            }
            out.push(Hunk {
                new: n,
                old: o,
                old_text,
                old_total: a.len(),
            });
        }
    };
    for op in ops {
        if let DiffOp::Equal { .. } = op {
            flush(&mut current);
            continue;
        }
        let (o, n) = (op.old_range(), op.new_range());
        current = Some(match current.take() {
            Some((co, cn)) => (co.start..o.end.max(co.end), cn.start..n.end.max(cn.end)),
            None => (o, n),
        });
    }
    flush(&mut current);
    out
}

/// The edit that puts a hunk back as it was at HEAD: (char range in the
/// editor's text, replacement).
pub fn rollback(h: &Hunk, text: &ropey::Rope) -> (Range<usize>, String) {
    let lines = text.len_lines();
    let at = |line: usize| {
        if line < lines {
            text.line_to_char(line)
        } else {
            text.len_chars()
        }
    };
    let mut replacement = h.old_text.clone();
    // The old file's last line had no newline after it.
    if h.old.end == h.old_total {
        replacement.pop();
    }
    // Restoring lines after what is now the last line: they follow a
    // newline.
    if h.new.start >= lines && !replacement.is_empty() {
        replacement.insert(0, '\n');
    }
    let mut start = at(h.new.start);
    // Lines added after the old file's last line: the newline that now
    // ends that line goes too.
    if h.old.start == h.old_total && h.new.start > 0 && h.new.start < lines {
        let prev = h.new.start - 1;
        let line = text.line(prev).to_string();
        let content = line.trim_end_matches(['\n', '\r']).chars().count();
        start = text.line_to_char(prev) + content;
    }
    (start..at(h.new.end), replacement)
}

/// Map an unchanged editor line back to HEAD. A changed or inserted line
/// has no committed attribution. Deletions shift the following line.
pub fn head_line(hunks: &[Hunk], line: usize) -> Option<usize> {
    let next = hunks.partition_point(|h| h.new.end <= line);
    if hunks.get(next).is_some_and(|h| h.new.contains(&line)) {
        return None;
    }
    Some(match next.checked_sub(1) {
        Some(previous) => {
            let h = &hunks[previous];
            h.old.end + (line - h.new.end)
        }
        None => line,
    })
}

/// Where an old line is in the new text. A line in a changed hunk keeps
/// its place in it; None when the new text has no such line.
pub fn follow(hunks: &[Hunk], line: usize) -> Option<usize> {
    let next = hunks.partition_point(|h| h.old.end <= line);
    if let Some(h) = hunks.get(next).filter(|h| h.old.contains(&line)) {
        let at = h.new.start + (line - h.old.start);
        return h.new.contains(&at).then_some(at);
    }
    Some(match next.checked_sub(1) {
        Some(previous) => hunks[previous].new.end + (line - hunks[previous].old.end),
        None => line,
    })
}

/// The hunk marked on `line` (or, for deletions, just above it).
pub fn at_line(hunks: &[Hunk], line: usize) -> Option<usize> {
    hunks
        .iter()
        .position(|h| h.new.contains(&line) || (h.new.is_empty() && h.new.start == line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blame_maps_logical_lines_through_insertions_and_deletions() {
        let h = hunks("first\nremoved\nkeep\nlast", "new\nfirst\nkeep\nchanged");
        assert_eq!(
            (0..4).map(|n| head_line(&h, n)).collect::<Vec<_>>(),
            [None, Some(0), Some(2), None]
        );
    }

    fn summary(old: &str, new: &str) -> Vec<(Kind, Range<usize>, Range<usize>)> {
        hunks(old, new)
            .into_iter()
            .map(|h| (h.kind(), h.new, h.old))
            .collect()
    }

    #[test]
    fn added_modified_and_deleted_lines() {
        let old = "a\nb\nc\nd\ne\n";
        let new = "a\nB\nc\nnew\nd\n";
        assert_eq!(
            summary(old, new),
            [
                (Kind::Modified, 1..2, 1..2),
                (Kind::Added, 3..4, 3..3),
                (Kind::Deleted, 5..5, 4..5), // `e` removed at the end
            ]
        );
        let h = &hunks(old, new)[0];
        assert_eq!(h.old_text, "b\n");
    }

    #[test]
    fn unchanged_text_and_line_endings_give_nothing() {
        assert!(hunks("x\ny\n", "x\ny\n").is_empty());
        assert!(hunks("x\r\ny\r\n", "x\ny\n").is_empty(), "CRLF vs LF");
    }

    #[test]
    fn emptying_a_file_and_new_files() {
        // Emptied: a deletion anchored on the one (empty) line left.
        assert_eq!(summary("a\nb\n", ""), [(Kind::Deleted, 0..0, 0..2)]);
        assert_eq!(at_line(&hunks("a\nb\n", ""), 0), Some(0));
        assert_eq!(summary("", "a\nb"), [(Kind::Modified, 0..2, 0..1)]);
        // A wholly new file is compared with an empty base by the caller.
        assert_eq!(summary("", "")[..], []);
    }

    #[test]
    fn rolling_back_every_hunk_restores_head() {
        let cases = [
            ("a\nb\nc\nd\ne\n", "a\nB\nc\nnew\nd\n"),
            ("a\nb", "a"),
            ("a", "a\nb"),
            ("a\nb\n", ""),
            ("", "x\ny"),
            ("a\nb\n", "a\n"),
            ("one\ntwo\nthree", "zero\none\nthree\nfour\n"),
            ("x\n", "y"),
        ];
        for (old, new) in cases {
            let mut text = ropey::Rope::from_str(new);
            // Last hunk first, so earlier offsets stay valid.
            for h in hunks(old, new).iter().rev() {
                let (range, with) = rollback(h, &text);
                text.remove(range.clone());
                text.insert(range.start, &with);
            }
            assert_eq!(text.to_string(), old, "{old:?} <- {new:?}");
        }
    }

    #[test]
    fn finds_the_hunk_for_a_line() {
        let h = hunks("a\nb\nc\n", "a\nc\nX\n");
        assert_eq!(at_line(&h, 1), Some(0), "deletion marked above line 1");
        assert_eq!(at_line(&h, 2), Some(1));
        assert_eq!(at_line(&h, 0), None);
    }
}
