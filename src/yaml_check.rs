//! YAML checking with explanations (#48, #52).
//!
//! The editor's syntax tree marks YAML "errors" by recovery, with no idea
//! what's wrong (on a Helm chart it marked nearly every line). This checks
//! the whole file with `yaml-rust2`'s parser and explains each problem in
//! plain words, with a fix where there is one.
//!
//! The parser stops at the first error. To find the next, the line at
//! fault is hidden with everything under it and the file is parsed again;
//! what that could knock over isn't reported. Missing one problem until
//! another is fixed is fine, making one up isn't.
//!
//! Keys set twice in a mapping aren't a syntax error but nearly always a
//! mistake: those are warnings.
//!
//! Helm charts and other templates: see `template`.

pub mod project;
mod template;

use std::collections::HashSet;
use std::ops::Range;

use template::{Template, Work};
use yaml_rust2::Yaml;
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

use crate::lsp::Severity;

/// Files over this size aren't checked.
const MAX_BYTES: usize = 1 << 20;
/// At most this many errors in a file.
const MAX_ERRORS: usize = 20;
/// Parsing again for each error stops after about this much text.
const MAX_PARSED: usize = 8 << 20;
/// Spaces a tab might stand for, the likeliest first.
const TAB_WIDTHS: [usize; 4] = [2, 4, 8, 1];

/// Edits to the file: char ranges (sorted) and what replaces them.
pub type Edits = Vec<(Range<usize>, String)>;

/// What's wrong, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    /// Char offsets into the text: the range to underline.
    pub start: usize,
    pub end: usize,
    /// What's wrong; a second line says how to fix it, when it's known.
    pub message: String,
    pub fix: Option<Fix>,
}

/// A change that gets rid of the problem. Checked: the text parses past
/// this point with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub label: String,
    pub edits: Edits,
}

/// Check `text` (every document in it): the problems, in order. Empty when
/// it's valid, or too big to check.
pub fn check(text: &str) -> Vec<Finding> {
    if text.len() > MAX_BYTES {
        return Vec::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let template = Template::parse(&chars);
    let mut out: Vec<Finding> = Vec::new();
    for variant in 0..template.variants() {
        for f in check_work(template.render(&chars, variant), &chars, &template) {
            let line = line_start(&chars, f.start);
            // Text outside the branches is in every variant.
            let known = out
                .iter()
                .any(|o| o.severity == f.severity && line_start(&chars, o.start) == line);
            if !known {
                out.push(f);
            }
        }
    }
    out.sort_by_key(|f| (f.start, f.severity));
    out
}

/// The problems in one variant of the file.
fn check_work(mut work: Work, file: &[char], template: &Template) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let rounds = (MAX_PARSED / file.len().max(1)).clamp(1, MAX_ERRORS);
    let mut last_line = None;
    for _ in 0..rounds {
        let parsed = parse(&work);
        let Some(error) = parsed.error else {
            out.extend(duplicates(&parsed.repeated, &work, file, template));
            break;
        };
        let p = explain(&error, &work.ch, &|s, e| snippet(file, work.original(s..e)));
        let place = work.original(p.start..p.end);
        let line = line_number(file, place.start);
        // Knocked over by a line hidden earlier: not worth a mention.
        let follow_on = last_line.is_some_and(|l| line <= l)
            || p.anchor.as_ref().is_some_and(|name| {
                // Defined on a line that's been hidden.
                let anchor: Vec<char> = format!("&{name}").chars().collect();
                let defined = |c: &[char]| c.windows(anchor.len()).any(|w| w == anchor);
                defined(&file[..place.start]) && !defined(&work.ch[..p.start])
            });
        let (fix, next) = solve(&p, &work);
        if !follow_on && certain(&work, template, file, line, place.start) {
            last_line = Some(line);
            out.push(Finding {
                severity: Severity::Error,
                start: place.start,
                end: place.end,
                message: p.message,
                fix,
            });
        }
        match next {
            Some(next) => work = next,
            None => break,
        }
    }
    out
}

/// Whether the problem on `line` is there whatever the template's other
/// blocks do: two `if`s in one variant may exclude each other.
fn certain(work: &Work, template: &Template, file: &[char], line: usize, at: usize) -> bool {
    let Some(alone) = template.without_others(work, at) else {
        return true;
    };
    parse(&alone).error.is_some_and(|e| {
        let p = explain(&e, &alone.ch, &|_, _| String::new());
        line_number(file, alone.original(p.start..p.end).start) == line
    })
}

/// The fix for `p`, if it has one that works, and the text to look for the
/// next problem in (None: no way past this one).
fn solve(p: &Problem, work: &Work) -> (Option<Fix>, Option<Work>) {
    let as_fix = |label: &str, edits: &Edits| Fix {
        label: label.to_owned(),
        edits: edits
            .iter()
            .map(|(r, t)| (work.original(r.clone()), t.clone()))
            .collect(),
    };
    if p.spread == Spread::Tabs {
        // The width that gets furthest is the one that was meant.
        let mut best: Option<(usize, Edits, Work)> = None;
        for width in TAB_WIDTHS {
            let edits = untab(&work.ch, p.start, width);
            let mut fixed = work.clone();
            fixed.edit(&edits);
            let reach = parse(&fixed)
                .error
                .map_or(usize::MAX, |e| fixed.original(e.at..e.at).start);
            if best.as_ref().is_none_or(|(r, ..)| reach > *r) {
                best = Some((reach, edits, fixed));
            }
        }
        let Some((reach, edits, fixed)) = best else {
            return (None, None);
        };
        let works = reach > work.original(p.start..p.end).end;
        return (
            works.then(|| as_fix(&p.label, &edits)),
            works.then_some(fixed),
        );
    }
    let fix = p.edits.as_ref().and_then(|edits| {
        let mut fixed = work.clone();
        fixed.edit(edits);
        let works = parse(&fixed).error.is_none_or(|error| {
            let next = explain(&error, &fixed.ch, &|_, _| String::new());
            line_number(&fixed.ch, next.start) > line_number(&work.ch, p.start)
        });
        works.then(|| as_fix(&p.label, edits))
    });
    let mut next = work.clone();
    let hid = hide(&mut next, p);
    (fix, hid.then_some(next))
}

/// Hide the line of `p` and what hangs on it. False if there was nothing
/// left to hide.
fn hide(work: &mut Work, p: &Problem) -> bool {
    let c = &work.ch;
    let first = line_start(c, p.start);
    let indent = indent_end(c, first) - first;
    let item = c.get(first + indent) == Some(&'-');
    let mut end = line_end(c, first);
    let mut line = next_line(c, first);
    while line < c.len() {
        let (s, e) = (indent_end(c, line), line_end(c, line));
        let text = &c[s..e];
        let marker = s == line && (text.starts_with(&['-'; 3]) || text.starts_with(&['.'; 3]));
        let under = match text.first() {
            None => true, // an empty line
            Some(_) if marker => false,
            Some(_) if s - line > indent => true,
            Some(_) if s - line < indent => false,
            Some(']' | '}') => true,
            // `key:` with its list at the same level.
            Some('-') if !item && is_item(text) => true,
            _ => p.spread == Spread::Level,
        };
        if !under {
            break;
        }
        end = e;
        line = next_line(c, line);
    }
    let mut any = false;
    for i in first..end {
        if c[i] != '\n' && !work.hidden[i] {
            any |= !c[i].is_whitespace();
            work.hidden[i] = true;
        }
    }
    for ch in &mut work.ch[first..end] {
        if *ch != '\n' {
            *ch = ' ';
        }
    }
    any
}

/// Edits replacing the tabs lines are indented with, from the line of
/// `at`. Lines that start with spaces keep theirs (they may be text in a
/// block), except that line itself.
fn untab(c: &[char], at: usize, width: usize) -> Edits {
    let first = line_start(c, at);
    let mut edits = Vec::new();
    let mut line = first;
    while line < c.len() {
        if line == first || c[line] == '\t' {
            edits.extend(
                (line..indent_end(c, line))
                    .filter(|&i| c[i] == '\t')
                    .map(|i| (i..i + 1, " ".repeat(width))),
            );
        }
        line = next_line(c, line);
    }
    edits
}

// ---- parsing -------------------------------------------------------------

/// A key set twice in one mapping: where (chars of `Work::ch`).
struct Repeated {
    key: String,
    first: usize,
    again: Range<usize>,
}

/// Where the parser gave up.
struct Failure {
    info: String,
    /// In `Work::ch`.
    at: usize,
    /// The innermost `[` or `{` still open, in `Work::ch`.
    bracket: Option<usize>,
}

#[derive(Default)]
struct Parsed {
    error: Option<Failure>,
    repeated: Vec<Repeated>,
}

/// A mapping or list being read.
enum Open {
    List {
        start: usize,
    },
    Map {
        start: usize,
        keys: std::collections::HashMap<(String, bool), usize>,
        /// The next node is a key.
        key: bool,
    },
}

impl Open {
    fn bracket(&self, c: &[char]) -> Option<usize> {
        let (Self::List { start } | Self::Map { start, .. }) = *self;
        matches!(c.get(start), Some('[' | '{')).then_some(start)
    }
}

/// Parse the text. The parser insists that text in brackets is indented as
/// far as the block around it. Hardly anything else does, and
///
/// ```yaml
/// go: [
///   "1.24",
/// ]
/// ```
///
/// is how most people write it, so such lines are indented for it. The
/// same goes for the later lines of quoted text.
fn parse(work: &Work) -> Parsed {
    let mut deeper = HashSet::new();
    loop {
        let parsed = parse_indented(work, &deeper);
        let retry = parsed
            .error
            .as_ref()
            .is_some_and(|e| match e.info.as_str() {
                "invalid indentation" => bracket_lines(&work.ch, e.at, &mut deeper),
                "invalid indentation in quoted scalar" => quoted_lines(&work.ch, e.at, &mut deeper),
                _ => false,
            });
        if !retry {
            return parsed;
        }
    }
}

/// Add the lines of a bracket from the one holding `at` to the one that
/// closes it. False if they look like something else (it's never closed),
/// or were added before.
fn bracket_lines(c: &[char], at: usize, deeper: &mut HashSet<usize>) -> bool {
    let before = deeper.len();
    let mut lines = Vec::new();
    let mut line = line_start(c, at);
    while line < c.len() {
        let s = indent_end(c, line);
        let text = &c[s..value_end(c, s, line_end(c, line))];
        lines.push(line);
        let closes = |line| matches!(c.get(indent_end(c, line)), Some(']' | '}'));
        if closes(line) {
            // The same style is likely all over the file: don't parse
            // again for each. (Spaces before a line like this can't
            // matter: it's in brackets or in a block of text.)
            let mut rest = line;
            while rest < c.len() {
                if closes(rest) {
                    lines.push(rest);
                }
                rest = next_line(c, rest);
            }
            deeper.extend(lines);
            return deeper.len() > before;
        }
        let goes_on = matches!(text.first(), None | Some('#'))
            || matches!(text.last(), Some(',' | '[' | '{'))
            // The last entry: the closing bracket has to come next.
            || matches!(next_content(c, line), Some(']' | '}'));
        if !goes_on {
            return false;
        }
        line = next_line(c, line);
    }
    false
}

/// Add the lines after the first of the text quoted from `open`. False if
/// they look like keys or list items (the quote is never closed), or were
/// added before.
fn quoted_lines(c: &[char], open: usize, deeper: &mut HashSet<usize>) -> bool {
    let Some(&q) = c.get(open).filter(|q| matches!(q, '"' | '\'')) else {
        return false;
    };
    let mut close = open + 1;
    while close < c.len() {
        // \" and '' are quotes in the text.
        let escaped = match q {
            '"' => c[close] == '\\',
            _ => c[close] == q && c.get(close + 1) == Some(&q),
        };
        if c[close] == q && !escaped {
            break;
        }
        close += if escaped { 2 } else { 1 };
    }
    // Nothing but a comment or the rest of a bracket can follow.
    let after = (close + 1..line_end(c, close)).find(|&i| !c[i].is_whitespace());
    if close >= c.len() || after.is_some_and(|i| !matches!(c[i], '#' | ',' | ']' | '}')) {
        return false;
    }
    let before = deeper.len();
    let mut line = next_line(c, open);
    while line <= close {
        let (s, e) = (indent_end(c, line), line_end(c, line));
        let word = (s..e).find(|&i| c[i].is_whitespace()).unwrap_or(e);
        if is_item(&c[s..e]) || (word > s && c[word - 1] == ':') {
            return false;
        }
        deeper.insert(line);
        line = next_line(c, line);
    }
    deeper.len() > before
}

/// Read the parser's events one by one. (Its own `load` calls itself for
/// every level, so a file could overflow the stack.)
fn parse_indented(work: &Work, deeper: &HashSet<usize>) -> Parsed {
    let (text, from) = work.visible(deeper);
    // The parser's own char index drifts in long files; its lines and
    // columns don't.
    let starts: Vec<usize> = std::iter::once(0)
        .chain(
            text.chars()
                .enumerate()
                .filter(|(_, c)| *c == '\n')
                .map(|(i, _)| i + 1),
        )
        .collect();
    let index = |m: &Marker| {
        starts
            .get(m.line().saturating_sub(1))
            .map_or(from.len(), |s| s + m.col())
    };
    let place = |i: usize| {
        from.get(i)
            .copied()
            .unwrap_or(work.ch.len().saturating_sub(1))
    };
    let mut out = Parsed::default();
    let mut parser = Parser::new_from_str(&text);
    let mut open: Vec<Open> = Vec::new();
    // Anchors count up from 1; those of earlier documents don't count.
    let (mut newest, mut before_document) = (0, 0);
    loop {
        let (event, mark) = match parser.next_token() {
            Ok(next) => next,
            Err(e) => {
                out.error = Some(Failure {
                    info: e.info().to_owned(),
                    at: place(index(e.marker())),
                    bracket: open.iter().rev().find_map(|o| o.bracket(&work.ch)),
                });
                return out;
            }
        };
        match event {
            Event::StreamEnd => return out,
            Event::Nothing | Event::StreamStart | Event::DocumentEnd => {}
            Event::DocumentStart => before_document = newest,
            Event::SequenceEnd | Event::MappingEnd => {
                open.pop();
            }
            Event::Alias(id) => {
                if id <= before_document {
                    out.error = Some(Failure {
                        info: "unknown anchor".into(),
                        at: place(index(&mark)),
                        bracket: None,
                    });
                    return out;
                }
                node(&mut open);
            }
            Event::Scalar(value, style, id, tag) => {
                newest = newest.max(id);
                if !node(&mut open) || tag.is_some() || (value.is_empty() || value == "<<") {
                    continue;
                }
                let Some(Open::Map { keys, .. }) = open.last_mut() else {
                    continue;
                };
                let plain = style == TScalarStyle::Plain;
                let length = value.chars().count() + if plain { 0 } else { 2 };
                let start = place(index(&mark));
                let end = place(index(&mark) + length - 1) + 1;
                // 1 and "1" are different keys; a and "a" are the same.
                let text = !plain || matches!(Yaml::from_str(&value), Yaml::String(_));
                match keys.entry((value.clone(), text)) {
                    std::collections::hash_map::Entry::Occupied(first) => {
                        out.repeated.push(Repeated {
                            key: value,
                            first: *first.get(),
                            again: start..end,
                        })
                    }
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(start);
                    }
                }
            }
            Event::SequenceStart(id, _) => {
                newest = newest.max(id);
                node(&mut open);
                open.push(Open::List {
                    start: place(index(&mark)),
                });
            }
            Event::MappingStart(id, _) => {
                newest = newest.max(id);
                node(&mut open);
                open.push(Open::Map {
                    start: place(index(&mark)),
                    keys: Default::default(),
                    key: true,
                });
            }
        }
    }
}

/// A node starts in the innermost mapping or list: whether it's a key.
fn node(open: &mut [Open]) -> bool {
    match open.last_mut() {
        Some(Open::Map { key, .. }) => std::mem::replace(key, !*key),
        _ => false,
    }
}

fn duplicates(
    repeated: &[Repeated],
    work: &Work,
    file: &[char],
    template: &Template,
) -> Vec<Finding> {
    repeated
        .iter()
        .filter_map(|r| {
            let first = work.original(r.first..r.first + 1).start;
            let again = work.original(r.again.clone());
            // A templated key's name isn't known.
            if template.touches(&again) || !template.together(first, again.start) {
                return None;
            }
            Some(Finding {
                severity: Severity::Warning,
                start: again.start,
                end: again.end,
                message: format!(
                    "'{}' is already set on line {}, in the same mapping.\nOnly one of them counts, usually the last. Remove or rename one.",
                    r.key,
                    line_number(file, first)
                ),
                fix: None,
            })
        })
        .collect()
}

// ---- explanations --------------------------------------------------------

fn line_start(c: &[char], at: usize) -> usize {
    c[..at.min(c.len())]
        .iter()
        .rposition(|ch| *ch == '\n')
        .map_or(0, |i| i + 1)
}

/// The end of the line holding `from`, before any \r or \n.
fn line_end(c: &[char], from: usize) -> usize {
    let mut end = c[from.min(c.len())..]
        .iter()
        .position(|ch| *ch == '\n')
        .map_or(c.len(), |n| from + n);
    if end > from && c.get(end - 1) == Some(&'\r') {
        end -= 1;
    }
    end
}

/// The first char of the line that isn't space or tab.
fn indent_end(c: &[char], ls: usize) -> usize {
    let le = line_end(c, ls);
    (ls..le)
        .find(|&i| c[i] != ' ' && c[i] != '\t')
        .unwrap_or(le)
}

/// The start of the line after the one holding `from`.
fn next_line(c: &[char], from: usize) -> usize {
    c[from.min(c.len())..]
        .iter()
        .position(|ch| *ch == '\n')
        .map_or(c.len(), |n| from + n + 1)
}

/// The first char on the next line that has something other than a comment.
fn next_content(c: &[char], from: usize) -> Option<char> {
    let mut line = next_line(c, from);
    while line < c.len() {
        let s = indent_end(c, line);
        if s < line_end(c, line) && c[s] != '#' {
            return Some(c[s]);
        }
        line = next_line(c, line);
    }
    None
}

/// `- …`, or only a dash.
fn is_item(text: &[char]) -> bool {
    text.first() == Some(&'-') && text.get(1).is_none_or(|c| c.is_whitespace())
}

fn line_number(c: &[char], at: usize) -> usize {
    c[..at.min(c.len())]
        .iter()
        .filter(|ch| **ch == '\n')
        .count()
        + 1
}

/// The nearest earlier line with something on it that isn't a comment:
/// its (start, end) with the indent skipped.
fn previous_content_line(c: &[char], ls: usize) -> Option<(usize, usize)> {
    let mut end = ls;
    while end > 0 {
        let start = line_start(c, end - 1);
        let (s, e) = (indent_end(c, start), line_end(c, start));
        if s < e && c[s] != '#' {
            return Some((s, e));
        }
        end = start;
    }
    None
}

/// Whether the line has a `key:` colon (followed by a space or the end).
fn has_key_colon(c: &[char], s: usize, e: usize) -> bool {
    (s..e).any(|i| c[i] == ':' && c.get(i + 1).is_none_or(|n| n.is_whitespace()))
}

fn snippet(c: &[char], r: Range<usize>) -> String {
    let text: String = c[r.clone()].iter().take(30).collect();
    if r.len() > 30 {
        format!("{text}…")
    } else {
        text
    }
}

/// The last `[` or `{` before `at` that isn't closed (quoted text and
/// comments skipped).
fn open_bracket(c: &[char], at: usize) -> Option<usize> {
    let mut stack: Vec<usize> = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < at.min(c.len()) {
        let ch = c[i];
        match quote {
            Some(q) if ch == q => {
                // '' inside single quotes is an escaped quote.
                if q == '\'' && c.get(i + 1) == Some(&'\'') {
                    i += 1;
                } else {
                    quote = None;
                }
            }
            Some('"') if ch == '\\' => i += 1,
            Some(_) => {}
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '#' if i == 0 || c[i - 1].is_whitespace() => {
                    i = line_end(c, i);
                }
                '[' | '{' => stack.push(i),
                ']' | '}' => {
                    stack.pop();
                }
                _ => {}
            },
        }
        i += 1;
    }
    stack.pop()
}

/// What has to go to get past a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spread {
    /// The line and everything under it.
    Subtree,
    /// Its neighbours at the same level too: they're wrong the same way.
    Level,
    /// Nothing: the tabs are replaced.
    Tabs,
}

/// A problem in `Work::ch`.
struct Problem {
    start: usize,
    end: usize,
    message: String,
    spread: Spread,
    /// The undefined anchor's name.
    anchor: Option<String>,
    /// A change to try, and what to call it.
    edits: Option<Edits>,
    label: String,
}

impl Problem {
    fn level(mut self) -> Self {
        self.spread = Spread::Level;
        self
    }

    fn with(mut self, label: impl Into<String>, edits: Option<Edits>) -> Self {
        self.label = label.into();
        self.edits = edits;
        self
    }
}

fn finding(start: usize, end: usize, what: &str, fix: &str) -> Problem {
    Problem {
        start,
        end: end.max(start + 1),
        message: if fix.is_empty() {
            what.to_owned()
        } else {
            format!("{what}\n{fix}")
        },
        spread: Spread::Subtree,
        anchor: None,
        edits: None,
        label: String::new(),
    }
}

/// Where a value that ends with its line ends: before a comment and
/// trailing spaces.
fn value_end(c: &[char], start: usize, le: usize) -> usize {
    let mut end = (start + 1..le)
        .find(|&i| c[i] == '#' && c[i - 1].is_whitespace())
        .unwrap_or(le);
    while end > start && c[end - 1].is_whitespace() {
        end -= 1;
    }
    end
}

/// Put quotes around a value. Only adds text, so template actions in the
/// value stay as they are.
fn quote(c: &[char], start: usize, end: usize) -> Option<Edits> {
    if start >= end || matches!(c[start], '"' | '\'' | '|' | '>' | '[' | '{' | '&' | '!') {
        return None;
    }
    let value = &c[start..end];
    if !value.contains(&'"') && !value.contains(&'\\') {
        return Some(vec![(start..start, "\"".into()), (end..end, "\"".into())]);
    }
    let mut edits = vec![(start..start, "'".to_owned())];
    edits.extend(
        (start..end)
            .filter(|&i| c[i] == '\'')
            .map(|i| (i..i, "'".to_owned())),
    );
    edits.push((end..end, "'".into()));
    Some(edits)
}

/// The quote left open on an earlier line, when the text after a closing
/// quote at `at` shows that quotes are paired up wrongly: `b: "y"` after
/// `a: "x` ends the first string at its first quote.
fn earlier_quote(c: &[char], at: usize) -> Option<(usize, char)> {
    let ls = line_start(c, at);
    let close = (ls..at).rev().find(|&i| matches!(c[i], '"' | '\''))?;
    let q = c[close];
    let odd = |s: usize, e: usize| (s..e).filter(|&i| c[i] == q).count() % 2 == 1;
    if !odd(ls, close + 1) {
        return None;
    }
    let mut end = ls;
    while let Some((s, e)) = previous_content_line(c, end) {
        if odd(s, e) {
            let open = (s..e).rev().find(|&i| c[i] == q)?;
            return Some((open, q));
        }
        end = line_start(c, s);
    }
    None
}

fn never_closed(c: &[char], at: usize, q: char) -> Problem {
    let le = line_end(c, at);
    finding(
        at,
        le,
        &format!("This {q} is opened but never closed."),
        &format!("Add the closing {q} at the end of the value."),
    )
    .with(
        format!("Add the closing {q}"),
        Some(vec![(le..le, q.to_string())]),
    )
}

/// A line of a mapping without a `:`.
fn no_colon(c: &[char], ps: usize, pe: usize, shown: &dyn Fn(usize, usize) -> String) -> Problem {
    // After the first word: `key value` becomes `key: value`.
    let colon = (ps..pe).find(|&i| c[i].is_whitespace()).unwrap_or(pe);
    finding(
        ps,
        pe,
        &format!(
            "Line {} (\"{}\") has no ':' after its key.",
            line_number(c, ps),
            shown(ps, pe)
        ),
        "A mapping line needs 'key: value'. Add the ':'.",
    )
    .with("Add the ':'", Some(vec![(colon..colon, ":".into())]))
}

/// Turn the parser's message and position into something readable.
/// `shown` gives the file's own text for a range (`c` has template actions
/// replaced).
fn explain(error: &Failure, c: &[char], shown: &dyn Fn(usize, usize) -> String) -> Problem {
    let info = error.info.as_str();
    let at = error.at.min(c.len().saturating_sub(1));
    let ls = line_start(c, at);
    let le = line_end(c, at);
    let content = indent_end(c, ls);

    if info.contains("tab") {
        // After a value, the parser names the value's line, not the one
        // below it with the tab.
        let mut line = ls;
        while line < c.len() && !c[line..indent_end(c, line)].contains(&'\t') {
            line = next_line(c, line);
        }
        let ls = if line < c.len() { line } else { ls };
        let content = indent_end(c, ls);
        let mut p = finding(
            ls,
            content,
            "A tab is used for indentation. YAML only allows spaces.",
            "Replace the tab with spaces (two per level is usual).",
        )
        .with("Replace tabs with spaces", None);
        // A tab somewhere else on the line isn't ours to replace.
        if c[ls..content].contains(&'\t') {
            p.spread = Spread::Tabs;
        }
        return p;
    }
    if info.starts_with("mapping values are not allowed") {
        // Two colons on one line: `a: b: c`.
        if let Some(colon) =
            (content..at).find(|&i| c[i] == ':' && c.get(i + 1).is_none_or(|n| n.is_whitespace()))
        {
            let value = (colon + 1..le)
                .find(|&i| !c[i].is_whitespace())
                .unwrap_or(le);
            return finding(
                at,
                le,
                "There's a second ':' on this line, and a value can't contain ': '.",
                "Put the value in quotes: key: \"a: b\".",
            )
            .with(
                "Put the value in quotes",
                quote(c, value, value_end(c, value, le)),
            );
        }
        if let Some((ps, pe)) = previous_content_line(c, ls)
            && !c[ps..pe].starts_with(&['-'])
            && !has_key_colon(c, ps, pe)
        {
            return no_colon(c, ps, pe, shown);
        }
        return finding(
            content,
            le,
            "This line is indented more than the line above, which already has a value.",
            "Align it with the line above, or end the line above with ':' to start a nested block.",
        )
        .level();
    }
    if info.contains("simple key expect") && error.bracket.is_none() {
        // Noticed on a later line, or at the end of the file.
        let before = previous_content_line(c, ls);
        for (s, e) in before.into_iter().chain([(content, le)]) {
            if s < e && !is_item(&c[s..e]) && !has_key_colon(c, s, e) {
                return no_colon(c, s, e, shown);
            }
        }
    }
    if info.contains("quoted scalar") && info.contains("end of stream")
        || info.contains("invalid indentation in quoted scalar")
    {
        let q = c
            .get(at)
            .copied()
            .filter(|q| matches!(q, '"' | '\''))
            .unwrap_or('"');
        return never_closed(c, at, q);
    }
    if info.contains("trailing content after") {
        if let Some((open, q)) = earlier_quote(c, at) {
            return never_closed(c, open, q);
        }
        return finding(
            at,
            le,
            "There's text after the closing quote.",
            "Remove it, or put the whole value inside the quotes (a ' inside single quotes is written '').",
        );
    }
    if info.contains("block sequence entries are not allowed") {
        return finding(
            at,
            le,
            "A list can't start on the same line as a key.",
            "Put the list on the next lines, indented: 'key:' then '- item' under it.",
        );
    }
    if info.contains("'-' indicator") {
        return finding(
            content,
            le,
            "This line is at the same level as a list but isn't a list item.",
            "Start it with '- ' to make it an item, or indent it under the item above.",
        )
        .level();
    }
    if info.contains("did not find expected key") {
        if c.get(content) == Some(&'-') && c.get(content + 1).is_none_or(|n| n.is_whitespace()) {
            return finding(
                content,
                le,
                "A list item ('- ') can't appear at this level of a mapping.",
                "Put it under a key ('key:', then the items indented), or remove the '- '.",
            )
            .level();
        }
        return finding(
            content,
            le,
            "This line doesn't fit the mapping above.",
            "Check that its indentation matches the other keys, and that it's 'key: value' with a ':'.",
        )
        .level();
    }
    if info.contains("flow")
        || info.contains("node content")
        || info.contains("',' or")
        || info.contains("illegal placement")
        || info == "invalid indentation"
        || (info.contains("simple key") && error.bracket.is_some())
    {
        if let Some(open) = error.bracket.or_else(|| open_bracket(c, at)) {
            let (close, kind) = if c[open] == '[' {
                (']', "list")
            } else {
                ('}', "mapping")
            };
            return finding(
                open,
                line_end(c, open),
                &format!(
                    "This '{}' (line {}) is never closed.",
                    c[open],
                    line_number(c, open)
                ),
                &format!("Add the closing '{close}' to end the {kind}."),
            )
            .with(format!("Add the closing '{close}'"), {
                let end = value_end(c, open, line_end(c, open));
                Some(vec![(end..end, close.to_string())])
            });
        }
        if matches!(c.get(at), Some(']' | '}' | ',')) {
            return finding(
                at,
                at + 1,
                &format!("'{}' doesn't belong here: nothing was opened.", c[at]),
                "Remove it, or add the opening '[' or '{' it belongs to.",
            );
        }
    }
    if let Some(rest) = info.strip_prefix("unexpected character: `") {
        let ch = rest.trim_end_matches('\'');
        return finding(
            at,
            le,
            &format!("'{ch}' can't start a value here."),
            "It has a special meaning in YAML. Put the whole value in quotes.",
        )
        .with(
            "Put the value in quotes",
            quote(c, at, value_end(c, at, le)),
        );
    }
    if info.contains("unknown anchor") {
        let end = (at + 1..c.len())
            .find(|&i| !(c[i].is_alphanumeric() || c[i] == '_' || c[i] == '-'))
            .unwrap_or(c.len());
        let name: String = c[(at + 1).min(end)..end].iter().collect();
        let mut p = finding(
            at,
            end,
            &format!("'*{name}' refers to an anchor that isn't defined above."),
            &format!(
                "Define it earlier with '&{name}', or quote the text if the '*' is part of the value."
            ),
        );
        p.anchor = Some(name);
        return p;
    }
    let mut what = String::from("YAML syntax error: ");
    what.push_str(info);
    finding(content, le, &what, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(text: &str) -> Finding {
        check(text)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("no error in {text:?}"))
    }

    /// The first finding for `text`, as (message's first line, the underlined text).
    fn found(text: &str) -> (String, String) {
        let f = first(text);
        let chars: Vec<char> = text.chars().collect();
        (
            f.message.lines().next().unwrap().to_owned(),
            chars[f.start..f.end].iter().collect(),
        )
    }

    fn fix(text: &str) -> String {
        first(text).message.lines().nth(1).unwrap_or("").to_owned()
    }

    #[test]
    fn valid_yaml_has_no_findings() {
        for ok in [
            "",
            "a: 1\nb:\n  - x\n  - y: 2\n",
            "a: &x 1\nb: *x\nc: !tag v\nd: |\n  text\ne: >-\n  folded\n",
            "a: 'it''s'\nb: \"q\\\"\"\n",
            "? complex\n: value\n",
            "%YAML 1.2\n---\na: 1\n---\nb: 2\n...\n",
            "a: {x: 1, y: [1, 2]}\n",
            "# only a comment\n",
            "a: 1\r\nb: [1,\r\n  2]\r\n",
            "é: ü\nπ: 😀\n",
        ] {
            assert_eq!(check(ok), [], "{ok:?}");
        }
    }

    #[test]
    fn two_colons_tabs_and_missing_colons_are_explained() {
        assert_eq!(
            found("a: b: c\n").0,
            "There's a second ':' on this line, and a value can't contain ': '."
        );
        assert_eq!(found("a: b: c\n").1, ": c");
        assert!(fix("a: b: c\n").contains("quotes"));

        let (what, under) = found("a:\n\tb: 1\n");
        assert!(what.starts_with("A tab is used for indentation"), "{what}");
        assert_eq!(under, "\t");
        assert!(fix("a:\n\tb: 1\n").contains("spaces"));

        // The error is reported on the next line; the culprit is this one.
        let (what, under) = found("key value\nother: 1\n");
        assert_eq!(what, "Line 1 (\"key value\") has no ':' after its key.");
        assert_eq!(under, "key value");
        let (what, under) = found("a:\n  b\n  c: 1\n");
        assert!(what.starts_with("Line 2 (\"b\")"), "{what}");
        assert_eq!(under, "b");

        // Over-indented: the line above already has a value.
        let (what, under) = found("a: 1\n  b: 2\n");
        assert!(
            what.starts_with("This line is indented more than"),
            "{what}"
        );
        assert_eq!(under, "b: 2");
    }

    #[test]
    fn quotes_lists_and_brackets_are_explained() {
        let (what, under) = found("a: \"x\nb: 1\n");
        assert_eq!(what, "This \" is opened but never closed.");
        assert_eq!(under, "\"x");
        assert_eq!(
            found("key: 'unterminated\nnext: 1\n").0,
            "This ' is opened but never closed."
        );
        assert_eq!(
            found("a: \"b\" c\n").0,
            "There's text after the closing quote."
        );

        assert!(found("- a\nb: 1\n").0.contains("same level as a list"));
        assert!(
            found("a: 1\n- b\n")
                .0
                .contains("can't appear at this level of a mapping")
        );
        assert_eq!(
            found("a: - 1\n").0,
            "A list can't start on the same line as a key."
        );
        assert!(
            found("a:\n  - 1\n - 2\n")
                .0
                .contains("can't appear at this level")
        );
        assert!(
            found("a: |\n  text\n bad: 1\n")
                .0
                .contains("doesn't fit the mapping")
        );

        // The unclosed bracket is what's underlined, not where it ends.
        let (what, under) = found("a: [1, 2\nb: 3\n");
        assert_eq!(what, "This '[' (line 1) is never closed.");
        assert_eq!(under, "[1, 2");
        assert!(fix("a: [1, 2\nb: 3\n").contains("']'"));
        assert!(found("a: {x: 1\nb: 2\n").0.contains("'{'"));
        assert_eq!(
            found("a: ]\n").0,
            "']' doesn't belong here: nothing was opened."
        );
        // A bracket inside quotes or a comment isn't an opener.
        assert!(found("a: \"[\"\nb: [1,\nc: 2\n").0.contains("line 2"));
    }

    #[test]
    fn characters_and_anchors_are_explained() {
        let (what, under) = found("foo: @bar\n");
        assert_eq!(what, "'@' can't start a value here.");
        assert_eq!(under, "@bar");
        assert!(found("a: `b`\n").0.contains("'`'"));
        let (what, under) = found("a: *missing\n");
        assert_eq!(
            what,
            "'*missing' refers to an anchor that isn't defined above."
        );
        assert_eq!(under, "*missing");
        assert!(fix("a: *missing\n").contains("&missing"));
    }

    #[test]
    fn positions_are_chars_not_bytes_and_survive_crlf() {
        // é is two bytes: the range is still the right chars.
        assert_eq!(found("é: b: c\n").1, ": c");
        assert_eq!(found("a: 1\r\nb: 2: 3\r\n").1, ": 3", "no \\r in the range");
        assert_eq!(found("😀: x\nk: a: b\n").1, ": b");
    }

    #[test]
    fn each_document_is_checked() {
        let f = first("a: b: c\nd: e: f\n");
        assert!(f.message.contains("second ':'"));
        // A later document with the problem.
        assert!(!check("---\na: 1\n---\nb: 2: 3\n").is_empty());
        // Unknown problems still say something.
        let f = first("a: 1\n b: 2\nc: 3\n");
        assert!(!f.message.is_empty());
    }

    #[test]
    fn helm_templates_are_checked_without_their_actions() {
        // The file from the issue: every line was underlined.
        let chart = "apiVersion: apps/v1\nkind: DaemonSet\nmetadata:\n  name: {{ .Release.Name }}\n  namespace: {{ .Release.Namespace }}\nspec:\n  template:\n    spec:\n      containers:\n        - name: containerlog\n          image: '{{- .Values.image.repo -}}:{{- .Values.image.tag -}}'\n          env:\n            {{- range $key, $value := .Values.config }}\n            - name: {{ $key }}\n              value: '{{ $value }}'\n            {{- end }}\n";
        assert_eq!(check(chart), []);
        // Block actions on their own lines, a multi-line action, a
        // template comment, and values that are all template.
        assert_eq!(
            check(
                "{{- if .Values.on }}\na: 1\n{{- else }}\na: 2\n{{- end }}\nb: {{ include \"x\" . | indent 4 }}\nc:\n  {{- toYaml .Values.r | nindent 4 }}\n{{/* note */}}\nd: {{ printf \"%s\"\n   .Values.x }}\n"
            ),
            []
        );
        // Real YAML mistakes in a template are still found, at the right
        // place (positions are unchanged by the masking).
        let text = "name: {{ .Release.Name }}\nbad: x: y\n";
        let f = first(text);
        let chars: Vec<char> = text.chars().collect();
        assert_eq!(chars[f.start..f.end].iter().collect::<String>(), ": y");
        // An unterminated action is left for the parser to complain about.
        assert!(!check("a: {{ .x\nb: 1\n").is_empty());
    }

    #[test]
    fn big_files_are_skipped() {
        let big = format!("a: b: c\n{}", "x: 1\n".repeat(MAX_BYTES / 5 + 10));
        assert!(big.len() > MAX_BYTES);
        assert_eq!(check(&big), []);
    }

    #[test]
    fn brackets_may_close_at_the_keys_level() {
        for ok in [
            "a:\n  b: [\n    1,\n    2\n  ]\n  c: {\n    x: 1\n  }\nd: 1\n",
            "a: [\n1, # one\n\n2\n]\nb:\n- x: [\n  1,\n]\n",
            "a:\n  b: {\n    \"c\": [\n    ],\n  }\n  t: it's\n  d: [\n  ]\n",
        ] {
            assert_eq!(check(ok), [], "{ok:?}");
        }
        // Never closed is still a problem, at the bracket; the next one
        // along isn't taken for its end.
        let text = "a:\n  b: [\n    1\nc: 1\nd: [2]\ne: [\n]\n";
        assert_eq!(all(text), ["2: This '[' (line 2) is never closed."]);
    }

    #[test]
    fn quoted_text_may_go_on_at_any_level() {
        for ok in [
            "a:\n  b: \"one\n  two three\n\nfour.\"\n  c: 1\n",
            "a:\n  b: 'it''s\n  two' # why\n  c: 1\n",
        ] {
            assert_eq!(check(ok), [], "{ok:?}");
        }
        assert_eq!(lines("a:\n  b: \"one\n  c: 1\n  d: \"e\"\n"), [2]);
    }

    /// Every finding as "line: first words".
    fn all(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        check(text)
            .iter()
            .map(|f| {
                let what = f.message.lines().next().unwrap();
                format!("{}: {what}", line_number(&chars, f.start))
            })
            .collect()
    }

    fn lines(text: &str) -> Vec<usize> {
        let chars: Vec<char> = text.chars().collect();
        check(text)
            .iter()
            .map(|f| line_number(&chars, f.start))
            .collect()
    }

    /// `text` with the first finding's fix applied.
    fn fixed(text: &str) -> Option<String> {
        let fix = first(text).fix?;
        let mut chars: Vec<char> = text.chars().collect();
        for (r, with) in fix.edits.iter().rev() {
            chars.splice(r.clone(), with.chars());
        }
        Some(chars.into_iter().collect())
    }

    #[test]
    fn every_problem_is_found_not_only_the_first() {
        assert_eq!(lines("a: b: c\nok: 1\nd: e: f\nx: @y\n"), [1, 3, 4]);
        assert_eq!(lines("a:\n  b: c: d\n  e: 1\nf: \"g\" h\n"), [2, 4]);
        // In different documents.
        assert_eq!(lines("a: 1: 2\n---\nb: [1\n---\nc: 1\n"), [1, 3]);
        assert_eq!(lines("a: [1, 2\nb: 3\nc: d: e\n"), [1, 3]);
        assert_eq!(check(&"a: b: c\n".repeat(50)).len(), MAX_ERRORS);
    }

    #[test]
    fn one_mistake_is_one_problem() {
        // Each has a single mistake; hiding it mustn't upset the rest.
        for (text, line) in [
            ("a: 1\n  b: 2\n  c: 3\nd: 4\n", 2),
            ("a: 1\n- b\n- c\nd: 1\n", 2),
            ("- a\nb: 1\nc: 2\n", 2),
            ("key value\n  under: 1\nother: 1\n", 1),
            ("a: b: c\n- x\n- y\nd: 1\n", 1),
            ("a: &x b: c\nd: *x\ne: *x\n", 1),
            ("a: [1,\n  2,\n  3\nb: 1\nc: [1]\n", 1),
            ("a: \"x\nb: 1\nc: \"y\"\nd: \"z\"\n", 1),
            ("a:\n\tb: 1\n\tc:\n\t\td: 2\ne: 3\n", 2),
            ("a:\n    b: 1\n  c: 2\n  d: 3\ne: 1\n", 3),
            // The parser names line 1.
            ("a: 1\n\tb: 2\nc: 3\n", 2),
        ] {
            assert_eq!(lines(text), [line], "{text:?}: {:?}", all(text));
        }
    }

    #[test]
    fn fixes_are_offered_when_they_work() {
        for (text, want) in [
            ("a: b: c\n", "a: \"b: c\"\n"),
            ("a: b: c  # why\n", "a: \"b: c\"  # why\n"),
            ("a: say \"b\": it's\n", "a: 'say \"b\": it''s'\n"),
            ("- a: b: c\r\n- d\r\n", "- a: \"b: c\"\r\n- d\r\n"),
            ("key value\nother: 1\n", "key: value\nother: 1\n"),
            ("a:\n  b\n  c: 1\n", "a:\n  b:\n  c: 1\n"),
            ("a: \"x\nb: 1\n", "a: \"x\"\nb: 1\n"),
            ("a: \"x\nb: \"y\"\n", "a: \"x\"\nb: \"y\"\n"),
            ("a: [1, 2\nb: 3\n", "a: [1, 2]\nb: 3\n"),
            ("a: 1\nb\nc: 2\n", "a: 1\nb:\nc: 2\n"),
            ("a: 1\nb\n", "a: 1\nb:\n"),
            ("a: @b\n", "a: \"@b\"\n"),
            (
                "a:\n\tb:\n\t\tc: 1\n\td: 2\n",
                "a:\n  b:\n    c: 1\n  d: 2\n",
            ),
            // Four spaces a level elsewhere: the tab is four too.
            ("a:\n    b: 1\n\tc: 2\n", "a:\n    b: 1\n    c: 2\n"),
            // The action in the value is kept as it was.
            ("a: b: {{ .x }}\n", "a: \"b: {{ .x }}\"\n"),
        ] {
            let got = fixed(text);
            assert_eq!(got.as_deref(), Some(want), "{text:?}");
            assert_eq!(check(want), [], "{want:?}");
        }
        // Nothing sure to suggest.
        for text in ["a: 1\n  b: 2\n", "a: \"b\" c\n", "a: *b\n", "a: 1\na: 2\n"] {
            assert_eq!(first(text).fix, None, "{text:?}");
        }
        // Replacing tabs leaves the ones in a block of text alone.
        let got = fixed("a:\n\tb: 1\nm: |\n  all:\n  \techo\n").unwrap();
        assert!(got.ends_with("  \techo\n"), "{got:?}");
    }

    #[test]
    fn repeated_keys_are_warnings() {
        let f = first("a: 1\nb: 2\na: 3\n");
        assert_eq!((f.severity, f.start, f.end), (Severity::Warning, 10, 11));
        assert!(f.message.starts_with("'a' is already set on line 1"));
        assert_eq!(lines("x:\n  - k: 1\n    k: 2\n  - k: 3\n"), [3]);
        assert_eq!(lines("{a: 1, \"a\": 2}\n"), [1]);
        assert_eq!(lines("é: 1\nab: 1\né: 2\n"), [3]);
        // Beside an error.
        assert_eq!(lines("a: 1\na: 2\nb: c: d\n"), [2, 3]);
        for ok in [
            "a: {k: 1}\nb: {k: 1}\nk: k\n",
            "a: 1\n---\na: 2\n",
            "1: a\n\"1\": b\n",
            "<<: *x\n<<: *y\n",
            "a: [b, b]\n",
        ] {
            let ok = format!("z: [&x {{}}, &y {{}}]\n{ok}");
            assert_eq!(check(&ok), [], "{ok:?}");
        }
    }

    #[test]
    fn helm_branches_are_checked_one_at_a_time() {
        // Different indentation and the same keys in if and else.
        let text =
            "a:\n{{- if .x }}\n  b: 1\n  c: 1\n{{- else }}\n    b: 2\n    c: 2\n{{- end }}\nd: 1\n";
        assert_eq!(check(text), []);
        // A mistake in either branch is found, once.
        let text = "{{ if .x }}\na: b: c\n{{ else }}\nd: e: f\n{{ end }}\ng: h: i\n";
        assert_eq!(lines(text), [2, 4, 6]);
        // Separate ifs may exclude each other; a nested one can't.
        let twice = "{{ if .x }}\na: 1\n{{ end }}\n{{ if not .x }}\na: 2\n{{ end }}\n";
        assert_eq!(check(twice), []);
        assert_eq!(lines("a: 1\n{{ if .x }}\na: 2\n{{ end }}\n"), [3]);
        assert_eq!(check("{{ .a }}: 1\n{{ .b }}: 2\n"), []);
        // Actions at the edge of a block of text don't end it.
        let text =
            "data:\n  conf: |\n    {{- if .x }}\n    one: two: three\n{{- end }}\n    more: x: y\n";
        assert_eq!(check(text), []);
        assert_eq!(check("{{ if .x }}- a{{ else }}- b{{ end }}\n- c\n"), []);
        // A list in one block and `[]` in another.
        let text = "a:\n{{ if .x }}\n  - b\n{{ end }}\n{{ if .y }}\n  - c\n{{ else if not .x }}\n  []\n{{ end }}\n";
        assert_eq!(check(text), []);
        // A definition is a piece of text, used somewhere else.
        assert_eq!(
            check("{{ define \"x\" }}\nname\n{{ end }}\n{{ define \"y\" }}\na: 1\n{{ end }}\n"),
            []
        );
        // GitHub's and Azure's expressions aren't Go's.
        assert_eq!(check("a: ${{ if x }}\nb: ${{ matrix.os }}\n"), []);
    }

    #[test]
    fn aliases_dont_reach_into_the_next_document() {
        assert_eq!(lines("a: &x 1\n---\nb: *x\n"), [3]);
        assert_eq!(check("a: &x 1\nb: *x\n---\nc: &x 1\nd: *x\n"), []);
    }

    #[test]
    fn deep_nesting_doesnt_overflow_the_stack() {
        check(&"- ".repeat(50_000));
        check(&"[".repeat(50_000));
    }
}
