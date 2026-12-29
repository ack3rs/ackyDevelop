//! Edit › Comment Line, Duplicate Line, Indent and Outdent (#67): edits to
//! every line the cursors and selections touch, each one undo step.

use std::ops::Range;

use super::buffer::Edit;
use super::history::Kind;
use super::{EditorCore, Selection};
use crate::highlight::Lang;

/// How a language comments a line out.
#[derive(Clone, Copy)]
struct Marks {
    open: &'static str,
    /// Empty when a comment runs to the end of the line.
    close: &'static str,
    /// What ends a comment, wherever it is. One already on the line is
    /// escaped (`*/` as `*\/`), or it would end the new comment early.
    end: &'static str,
}

const fn to_line_end(open: &'static str) -> Marks {
    Marks {
        open,
        close: "",
        end: "",
    }
}

fn marks(lang: Lang) -> Option<Marks> {
    let block = |open, close, end| Some(Marks { open, close, end });
    match lang {
        Lang::Go | Lang::GoMod | Lang::JavaScript => Some(to_line_end("//")),
        Lang::Yaml | Lang::Toml | Lang::Env | Lang::Make | Lang::Shell | Lang::Python => {
            Some(to_line_end("#"))
        }
        Lang::Css => block("/*", "*/", "*/"),
        Lang::Html | Lang::Markdown | Lang::MarkdownInline => block("<!--", "-->", "-->"),
        // An HTML comment would still run the actions inside it.
        Lang::GoTemplate => block("{{/*", "*/}}", "*/"),
        Lang::Plain => None,
    }
}

impl EditorCore {
    /// Put a `tag` comment (`BOOKMARK:`, `TODO:`) on a new line above
    /// `line`, indented like it, with the caret where its name goes. False
    /// when `lang` has no comments.
    pub fn add_marker(&mut self, lang: Lang, line: usize, tag: &str) -> bool {
        let Some(m) = marks(lang) else {
            return false;
        };
        let text = self.buffer.line_text(line);
        let indent: String = text
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let close = if m.close.is_empty() {
            String::new()
        } else {
            format!(" {}", m.close)
        };
        let at = self.buffer.line_start(line);
        let head = format!("{indent}{} {tag} ", m.open);
        self.replace_ranges(&[(at..at, format!("{head}{close}\n"))], None);
        let caret = at + head.chars().count();
        self.set_cursor(Selection::cursor(caret), false);
        true
    }
}

/// Whether `lang` has comments to add and remove.
pub fn can_comment(lang: Lang) -> bool {
    marks(lang).is_some()
}

/// `end` as it's written inside another comment.
fn escaped(end: &str) -> String {
    let (head, last) = end.split_at(end.len() - 1);
    format!("{head}\\{last}")
}

impl Marks {
    /// What's between the marks, if all of `text` is one comment.
    fn inside<'a>(&self, text: &'a str) -> Option<&'a str> {
        let inside = text.strip_prefix(self.open)?.strip_suffix(self.close)?;
        (self.end.is_empty() || !inside.contains(self.end)).then_some(inside)
    }
}

/// One change: what's replaced, its text, and whether a cursor right where
/// it's inserted ends up after it.
type Change = (Range<usize>, String, bool);

/// A line being commented or uncommented.
struct Line {
    number: usize,
    text: String,
    marks: Marks,
    /// Lines next to each other with the same marks are one run.
    run: usize,
}

impl Line {
    fn indent(&self) -> usize {
        let white = self.text.chars();
        white.take_while(|c| matches!(c, ' ' | '\t')).count()
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

impl EditorCore {
    /// Lines (first, last) each selection touches. One ending at the start
    /// of a line leaves that line out.
    fn touched(&self) -> Vec<(usize, usize)> {
        let lines = self.selections.iter().map(|s| {
            let r = s.range();
            let first = self.buffer.line_of(r.start);
            let (mut last, column) = self.buffer.line_col(r.end);
            if last > first && column == 0 {
                last -= 1;
            }
            (first, last)
        });
        let mut lines: Vec<_> = lines.collect();
        lines.sort_unstable();
        lines
    }

    /// Every line touched, once each.
    pub(super) fn touched_lines(&self) -> Vec<usize> {
        let mut lines: Vec<usize> = self
            .touched()
            .into_iter()
            .flat_map(|(a, b)| a..=b)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// Make `changes` (in document order) and put the selections where
    /// `after` says their old offsets went, as one undo step.
    fn change(&mut self, changes: &[Change], after: impl Fn(usize) -> usize) {
        if changes.is_empty() {
            return;
        }
        let before = self.selections.clone();
        let mut forward = Vec::with_capacity(changes.len());
        let mut inverse = Vec::with_capacity(changes.len());
        for (range, text, _) in changes.iter().rev() {
            let edit = Edit {
                range: range.clone(),
                text: text.clone(),
            };
            inverse.push(self.apply_edit(&edit));
            forward.push(edit);
        }
        inverse.reverse();
        for sel in &mut self.selections {
            *sel = Selection {
                anchor: after(sel.anchor),
                ..Selection::cursor(after(sel.head))
            };
        }
        self.normalise();
        let after = self.selections.clone();
        self.history
            .record(Kind::Other, forward, inverse, before, after, true);
    }

    /// ⌘]: indent every line touched, with or without a selection.
    pub fn indent(&mut self) {
        self.indent_lines(true);
    }

    /// ⌘/: take the comment marks off every line touched if they all have
    /// them, else put them on. Blank lines among others are left alone.
    pub fn toggle_comment(&mut self, lang: Lang) {
        if !can_comment(lang) {
            return;
        }
        let blank = |line: &Line| line.text.trim().is_empty();
        let mut lines: Vec<Line> = Vec::new();
        for number in self.touched_lines() {
            let text = self.buffer.line_text(number);
            // Scripts and styles in a page have their own.
            let inner = (lang == Lang::Html)
                .then(|| self.syntax.embedded(&self.buffer, number))
                .flatten();
            let Some(marks) = marks(inner.unwrap_or(lang)) else {
                continue;
            };
            let run = lines.last().map_or(0, |before| {
                let same = before.number + 1 == number && before.marks.open == marks.open;
                before.run + usize::from(!same)
            });
            lines.push(Line {
                number,
                text,
                marks,
                run,
            });
        }
        if !lines.iter().all(blank) {
            lines.retain(|line| !blank(line));
        }
        let mut changes = Vec::new();
        if lines
            .iter()
            .all(|l| l.marks.inside(l.text.trim()).is_some())
        {
            for line in &lines {
                self.uncomment(line, &mut changes);
            }
        } else {
            for line in &lines {
                // Line comments share a column with those around them.
                let column = if line.marks.close.is_empty() {
                    let run = lines.iter().filter(|l| l.run == line.run);
                    run.map(Line::indent).min().unwrap_or(0)
                } else {
                    line.indent()
                };
                self.comment(line, column, &mut changes);
            }
        }
        let moved = |offset: usize| {
            let mut shift = 0isize;
            for (range, text, push) in &changes {
                if range.end < offset || range.end == offset && (*push || !range.is_empty()) {
                    shift += chars(text) as isize - range.len() as isize;
                } else if range.start < offset {
                    // In marks that went.
                    return (range.start as isize + shift) as usize;
                } else if range.start > offset {
                    break;
                }
            }
            (offset as isize + shift) as usize
        };
        self.change(&changes, moved);
    }

    fn comment(&self, line: &Line, column: usize, out: &mut Vec<Change>) {
        let (text, m) = (&line.text, line.marks);
        let start = self.buffer.line_start(line.number);
        let at = start + column;
        out.push((at..at, format!("{} ", m.open), true));
        if m.close.is_empty() {
            return;
        }
        for (byte, _) in text.match_indices(m.end) {
            let last = start + chars(&text[..byte + m.end.len() - 1]);
            out.push((last..last, "\\".into(), true));
        }
        let end = start + chars(text.trim_end()).max(column);
        out.push((end..end, format!(" {}", m.close), false));
    }

    fn uncomment(&self, line: &Line, out: &mut Vec<Change>) {
        let (text, m) = (&line.text, line.marks);
        let Some(mut inside) = m.inside(text.trim()) else {
            return;
        };
        let start = self.buffer.line_start(line.number);
        let open = start + chars(text) - chars(text.trim_start());
        let mut from = open + chars(m.open);
        if let Some(rest) = inside.strip_prefix(' ') {
            inside = rest;
            from += 1;
        }
        out.push((open..from, String::new(), true));
        if m.close.is_empty() {
            return;
        }
        let end = start + chars(text.trim_end());
        let mut close = end - chars(m.close);
        if let Some(rest) = inside.strip_suffix(' ') {
            inside = rest;
            close -= 1;
        }
        let hidden = escaped(m.end);
        for (byte, _) in inside.match_indices(&hidden) {
            let slash = from + chars(&inside[..byte + hidden.len() - 2]);
            out.push((slash..slash + 1, String::new(), true));
        }
        out.push((close..end, String::new(), true));
    }

    /// ⌘D: copy the lines each selection touches below themselves, and
    /// move to the copy. A folded block is copied whole.
    pub fn duplicate_lines(&mut self) {
        let mut blocks: Vec<(usize, usize)> = Vec::new();
        for (first, mut last) in self.touched() {
            while let Some(fold) = self.folds.at(last)
                && fold.hide.end - 1 > last
            {
                last = fold.hide.end - 1;
            }
            match blocks.last_mut() {
                // Cursors on the same line copy it once.
                Some(block) if first <= block.1 => block.1 = block.1.max(last),
                _ => blocks.push((first, last)),
            }
        }
        let mut changes: Vec<Change> = Vec::new();
        // Where each block starts, and how much its copy adds.
        let mut added: Vec<(usize, usize)> = Vec::new();
        for (first, last) in blocks {
            let start = self.buffer.line_start(first);
            let end = self.buffer.line_end(last);
            // The line's own ending, so a file with CRLF keeps them.
            let ending = if last + 1 < self.buffer.len_lines() {
                self.buffer.slice(end..self.buffer.line_start(last + 1))
            } else {
                "\n".to_owned()
            };
            let copy = format!("{ending}{}", self.buffer.slice(start..end));
            added.push((start, chars(&copy)));
            changes.push((end..end, copy, false));
        }
        self.change(&changes, |offset| {
            let before = added.iter().filter(|(start, _)| *start <= offset);
            offset + before.map(|(_, n)| n).sum::<usize>()
        });
    }
}
