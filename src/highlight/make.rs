//! Makefile colours (#55). Make reads a file line by line, and what a line
//! means depends on the lines above it (a recipe needs a rule, a `define`
//! runs to its `endef`), so this scans the whole file. Roles are painted over
//! each other byte by byte, so a reference inside a string keeps its colour.
use std::ops::Range;

use super::capture_index;

/// GNU Make's own functions. Any other `$(name …)` is a reference.
const FUNCTIONS: &[&str] = &[
    "abspath",
    "addprefix",
    "addsuffix",
    "and",
    "basename",
    "call",
    "dir",
    "error",
    "eval",
    "file",
    "filter",
    "filter-out",
    "findstring",
    "firstword",
    "flavor",
    "foreach",
    "guile",
    "if",
    "info",
    "intcmp",
    "join",
    "lastword",
    "let",
    "notdir",
    "or",
    "origin",
    "patsubst",
    "realpath",
    "shell",
    "sort",
    "strip",
    "subst",
    "suffix",
    "value",
    "warning",
    "wildcard",
    "word",
    "wordlist",
    "words",
];

/// Coloured ranges of `text`, in order and without overlaps.
pub(crate) fn tokens(text: &str) -> Vec<(Range<usize>, Option<usize>)> {
    let mut scan = Scan {
        text,
        paint: vec![None; text.len()],
        in_rule: false,
        define: 0,
    };
    let mut at = 0;
    while at < text.len() {
        let (end, next) = logical_line(text, at);
        scan.line(at..end);
        at = next;
    }
    let mut out: Vec<(Range<usize>, Option<usize>)> = Vec::new();
    for (i, role) in scan.paint.iter().enumerate() {
        let Some(role) = role else { continue };
        let colour = capture_index(role);
        match out.last_mut() {
            Some((r, c)) if r.end == i && *c == colour => r.end += 1,
            _ => out.push((i..i + 1, colour)),
        }
    }
    out
}

/// The end of the line starting at `at`, carried on over `\` line endings,
/// and where the next one starts.
fn logical_line(text: &str, mut at: usize) -> (usize, usize) {
    loop {
        let Some(newline) = text[at..].find('\n').map(|n| at + n) else {
            return (text.len(), text.len());
        };
        let line = text[at..newline].trim_end_matches('\r');
        let slashes = line.len() - line.trim_end_matches('\\').len();
        if slashes.is_multiple_of(2) {
            return (at + line.len(), newline + 1);
        }
        at = newline + 1;
    }
}

/// What ends the first part of a line.
enum Split {
    /// `=`, `:=`, `?=`, …
    Assign(Range<usize>),
    /// `:`, `::` or `&:`
    Colon(Range<usize>),
    /// `;`, after which the rest of a rule is a recipe.
    Recipe(usize),
}

struct Scan<'a> {
    text: &'a str,
    paint: Vec<Option<&'static str>>,
    /// Whether a line starting with a tab is a recipe.
    in_rule: bool,
    /// How many `define`s we're inside.
    define: usize,
}

impl Scan<'_> {
    fn set(&mut self, range: Range<usize>, role: &'static str) {
        self.paint[range].fill(Some(role));
    }

    /// `range` without the blanks (and line joins) at either end.
    fn trim(&self, range: Range<usize>) -> Range<usize> {
        let blank = |c: char| c.is_ascii_whitespace() || c == '\\';
        let s = &self.text[range.clone()];
        let start = range.start + s.len() - s.trim_start_matches(blank).len();
        start..start.max(range.start + s.trim_end_matches(blank).len())
    }

    /// The first word of `range`, and what follows it.
    fn word(&self, range: Range<usize>) -> (Range<usize>, Range<usize>) {
        let range = self.trim(range);
        let s = &self.text[range.clone()];
        let end = s.find(|c: char| c.is_ascii_whitespace());
        let end = range.start + end.unwrap_or(s.len());
        (range.start..end, self.trim(end..range.end))
    }

    fn line(&mut self, line: Range<usize>) {
        let text = self.text;
        let recipe = text[line.clone()].starts_with('\t');
        if self.define > 0 {
            let (word, rest) = self.word(line.clone());
            match &text[word.clone()] {
                "endef" if !recipe => {
                    self.define -= 1;
                    if self.define == 0 {
                        self.set(word, "keyword");
                        self.comment(rest);
                        return;
                    }
                }
                "define" if !recipe => self.define += 1,
                _ => {}
            }
            self.references(line);
            return;
        }
        if recipe && self.in_rule {
            self.recipe(line);
            return;
        }
        let code = self.comment(line.clone());
        self.statement(code, line.end);
    }

    /// Colour a comment in `range`, and return what comes before it.
    fn comment(&mut self, range: Range<usize>) -> Range<usize> {
        let mut at = None;
        let bytes = self.text.as_bytes();
        outside_references(self.text, range.clone(), |i| {
            let escapes = bytes[range.start..i].iter().rev();
            let escaped = escapes.take_while(|&&b| b == b'\\').count() % 2 == 1;
            if bytes[i] == b'#' && !escaped {
                at = Some(i);
            }
            at.is_some()
        });
        let Some(at) = at else { return range };
        self.set(at..range.end, "comment");
        range.start..at
    }

    /// A directive, an assignment or a rule. `line_end` is where the line
    /// ends with its comment.
    fn statement(&mut self, code: Range<usize>, line_end: usize) {
        let mut code = self.trim(code);
        let mut exporting = false;
        loop {
            let (word, rest) = self.word(code.clone());
            // `include: x` is a rule and `export = 1` is a variable.
            let after = &self.text[rest.clone()];
            let name = [":", "=", "?=", "+=", "!=", "&:"]
                .iter()
                .any(|op| after.starts_with(op));
            let keyword = &self.text[word.clone()];
            if name {
                break;
            }
            match keyword {
                "ifeq" | "ifneq" => {
                    self.set(word, "keyword");
                    self.value(rest, "string");
                    return;
                }
                "ifdef" | "ifndef" => {
                    self.set(word, "keyword");
                    self.value(rest, "constant");
                    return;
                }
                "else" => {
                    self.set(word, "keyword");
                    code = rest;
                }
                "endif" | "endef" => {
                    self.set(word, "keyword");
                    return;
                }
                "include" | "-include" | "sinclude" | "vpath" | "load" | "-load" => {
                    self.set(word, "keyword");
                    self.value(rest, "string");
                    self.in_rule = false;
                    return;
                }
                "define" => {
                    self.set(word, "keyword");
                    self.define = 1;
                    self.in_rule = false;
                    match self.split(rest.clone()) {
                        Some(Split::Assign(op)) => self.assignment(rest, op),
                        _ => self.value(rest, "constant"),
                    }
                    return;
                }
                "undefine" | "unexport" => {
                    self.set(word, "keyword");
                    self.value(rest, "constant");
                    self.in_rule = false;
                    return;
                }
                "export" | "override" | "private" => {
                    self.set(word, "keyword");
                    self.in_rule = false;
                    exporting = true;
                    code = rest;
                }
                _ => break,
            }
            if code.is_empty() {
                return;
            }
        }
        match self.split(code.clone()) {
            Some(Split::Assign(op)) => {
                self.in_rule = false;
                self.assignment(code, op);
            }
            Some(Split::Colon(colon)) => {
                self.in_rule = true;
                self.rule(code, colon, line_end);
            }
            _ if exporting => self.value(code, "constant"),
            _ => self.references(code),
        }
    }

    fn assignment(&mut self, code: Range<usize>, op: Range<usize>) {
        self.value(code.start..op.start, "constant");
        self.value(op.end..code.end, "string");
        self.set(op, "operator");
    }

    fn rule(&mut self, code: Range<usize>, colon: Range<usize>, line_end: usize) {
        let mut targets = self.word(code.start..colon.start);
        while !targets.0.is_empty() {
            let name = &self.text[targets.0.clone()];
            let special = name
                .strip_prefix('.')
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'));
            self.set(targets.0, if special { "keyword" } else { "function" });
            targets = self.word(targets.1);
        }
        self.references(code.start..colon.start);
        self.set(colon.clone(), "punctuation");

        let mut rest = colon.end..code.end;
        match self.split(rest.clone()) {
            // A variable for this target only: `debug: FLAGS = -g`.
            Some(Split::Assign(op)) => {
                self.in_rule = false;
                let (word, after) = self.word(rest.clone());
                if matches!(&self.text[word.clone()], "export" | "override" | "private")
                    && after.start < op.start
                {
                    self.set(word, "keyword");
                    rest = after;
                }
                self.assignment(rest, op);
                return;
            }
            // `objects: %.o: %.c`
            Some(Split::Colon(second)) => {
                self.value(rest.start..second.start, "function");
                self.set(second.clone(), "punctuation");
                rest.start = second.end;
            }
            _ => {}
        }
        if let Some(Split::Recipe(semicolon)) = self.split(rest.clone()) {
            self.set(semicolon..semicolon + 1, "punctuation");
            // What looked like a comment belongs to the shell.
            self.paint[semicolon + 1..line_end].fill(None);
            self.recipe(semicolon + 1..line_end);
            rest.end = semicolon;
        }
        self.value(rest.clone(), "variable.parameter");
        let text = self.text;
        for (i, _) in text[rest.clone()].match_indices('|') {
            let at = rest.start + i;
            if self.paint[at] == Some("variable.parameter") {
                self.set(at..at + 1, "punctuation");
            }
        }
    }

    /// The first operator in `range` that isn't inside a reference.
    fn split(&self, range: Range<usize>) -> Option<Split> {
        let bytes = self.text.as_bytes();
        let mut found = None;
        outside_references(self.text, range.clone(), |i| {
            found = match bytes[i] {
                b'=' => {
                    let marked = i > range.start && b"?+!".contains(&bytes[i - 1]);
                    Some(Split::Assign(i - usize::from(marked)..i + 1))
                }
                b':' => {
                    let colons = bytes[i..range.end].iter().take_while(|&&b| b == b':');
                    let end = i + colons.count();
                    if end < range.end && bytes[end] == b'=' {
                        Some(Split::Assign(i..end + 1))
                    } else {
                        let grouped = i > range.start && bytes[i - 1] == b'&';
                        Some(Split::Colon(i - usize::from(grouped)..end))
                    }
                }
                b';' => Some(Split::Recipe(i)),
                _ => None,
            };
            found.is_some()
        });
        found
    }

    /// Colour `range` as `role`, with the references in it on top.
    fn value(&mut self, range: Range<usize>, role: &'static str) {
        let range = self.trim(range);
        self.set(range.clone(), role);
        self.references(range);
    }

    /// Shell lines keep to the plain text colour, apart from what Make
    /// itself reads, strings and comments.
    fn recipe(&mut self, line: Range<usize>) {
        let bytes = self.text.as_bytes();
        let blank = |b: u8| b.is_ascii_whitespace();
        let mut i = line.start;
        while i < line.end && (blank(bytes[i]) || b"@-+".contains(&bytes[i])) {
            if !blank(bytes[i]) {
                self.set(i..i + 1, "operator");
            }
            i += 1;
        }
        let mut comment = line.end;
        // A quote with no partner (as in `don't`) stays plain; remember it,
        // so a line full of them isn't searched again and again.
        let mut unpaired = [false; 2];
        while i < line.end {
            match bytes[i] {
                b'\\' => i += 1,
                b'#' if i == line.start || blank(bytes[i - 1]) => {
                    comment = i;
                    break;
                }
                quote @ (b'"' | b'\'') if !unpaired[usize::from(quote == b'"')] => {
                    let mut end = i + 1;
                    while end < line.end && bytes[end] != quote {
                        end += 1 + usize::from(quote == b'"' && bytes[end] == b'\\');
                    }
                    if end < line.end {
                        self.set(i..end + 1, "string");
                        i = end;
                    } else {
                        unpaired[usize::from(quote == b'"')] = true;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        self.references(line.start..comment);
        self.set(comment..line.end, "comment");
    }

    /// Colour `$(NAME)`, `$@`, `$$VAR` and the functions in `range`. What a
    /// function is given keeps the colour it has.
    fn references(&mut self, range: Range<usize>) {
        const ROLE: &str = "variable.builtin";
        let text = self.text;
        let bytes = text.as_bytes();
        // Open references: closing bracket, brackets within, is it a function.
        let mut open: Vec<(u8, usize, bool)> = Vec::new();
        let mut i = range.start;
        while i < range.end {
            let b = bytes[i];
            if b == b'$' && i + 1 < range.end {
                let next = bytes[i + 1];
                if next == b'(' || next == b'{' {
                    let start = i + 2;
                    let name = bytes[start..range.end]
                        .iter()
                        .take_while(|b| b.is_ascii_lowercase() || **b == b'-')
                        .count();
                    let end = start + name;
                    let function = end < range.end
                        && bytes[end].is_ascii_whitespace()
                        && FUNCTIONS.contains(&&text[start..end]);
                    self.set(i..start, ROLE);
                    i = start;
                    if function {
                        self.set(start..end, "function.builtin");
                        i = end;
                    }
                    open.push((if next == b'(' { b')' } else { b'}' }, 0, function));
                    continue;
                }
                let end = if next == b'$' {
                    let word = bytes[i + 2..range.end].iter();
                    let word = word.take_while(|b| b.is_ascii_alphanumeric() || **b == b'_');
                    i + 2 + word.count()
                } else if next.is_ascii_whitespace() {
                    i + 1
                } else {
                    i + 1 + text[i + 1..].chars().next().map_or(0, char::len_utf8)
                };
                self.set(i..end, ROLE);
                i = end;
                continue;
            }
            if let Some((close, depth, function)) = open.last_mut() {
                let function = *function;
                let opening = if *close == b')' { b'(' } else { b'{' };
                let mut closed = false;
                if b == opening {
                    *depth += 1;
                } else if b == *close {
                    closed = *depth == 0;
                    *depth = depth.saturating_sub(1);
                }
                if closed {
                    open.pop();
                }
                if closed || !function {
                    self.set(i..i + 1, ROLE);
                }
            }
            i += 1;
        }
    }
}

/// Call `found` for each byte of `range` outside `$(…)` and `${…}` until it
/// returns true.
fn outside_references(text: &str, range: Range<usize>, mut found: impl FnMut(usize) -> bool) {
    let bytes = text.as_bytes();
    // Brackets still to be closed, for the reference we're in.
    let mut closers: Vec<u8> = Vec::new();
    let mut i = range.start;
    while i < range.end {
        let b = bytes[i];
        if b == b'$' && i + 1 < range.end {
            match bytes[i + 1] {
                b'(' => closers.push(b')'),
                b'{' => closers.push(b'}'),
                _ => {}
            }
            i += 2;
            continue;
        }
        match closers.last() {
            Some(&close) if b == close => {
                closers.pop();
            }
            Some(b')') if b == b'(' => closers.push(b')'),
            Some(b'}') if b == b'{' => closers.push(b'}'),
            Some(_) => {}
            None if found(i) => return,
            None => {}
        }
        i += 1;
    }
}
