//! go.mod, go.sum and go.work colours (#115). All three are read line by
//! line and a line means the same wherever it sits, so this scans only the
//! lines asked for: directives red, module paths cyan, versions purple,
//! local paths pink, and comments and go.sum's hashes dim.
use std::ops::Range;

use super::capture_index;

/// The words that start a line of go.mod or go.work.
const DIRECTIVES: &[&str] = &[
    "module",
    "go",
    "toolchain",
    "godebug",
    "require",
    "replace",
    "exclude",
    "retract",
    "tool",
    "ignore",
    "use",
];

pub(crate) fn tokens(text: &str, offset: usize) -> Vec<(Range<usize>, Option<usize>)> {
    let mut spans = Vec::new();
    let mut base = offset;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        scan(line, |range, role| {
            if !range.is_empty() {
                spans.push((base + range.start..base + range.end, capture_index(role)));
            }
        });
        base += raw.len();
    }
    spans
}

fn scan(line: &str, mut emit: impl FnMut(Range<usize>, &str)) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut first = true;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if line[i..].starts_with("//") {
            emit(i..line.len(), "comment");
            return;
        }
        if matches!(b, b'(' | b')') {
            emit(i..i + 1, "punctuation");
            i += 1;
            first = false;
            continue;
        }
        if matches!(b, b'"' | b'`') {
            // A quoted path or version: to the closing quote, or the end.
            let end = line[i + 1..]
                .find(b as char)
                .map_or(line.len(), |at| i + 1 + at + 1);
            emit(i..end, "string");
            i = end;
            first = false;
            continue;
        }
        // A word: up to whitespace, a comment or a bracket. All the
        // delimiters are ASCII, so these are UTF-8 boundaries.
        let mut end = i;
        while end < bytes.len()
            && !bytes[end].is_ascii_whitespace()
            && !matches!(bytes[end], b'(' | b')')
            && !line[end..].starts_with("//")
        {
            end += 1;
        }
        let word = &line[i..end];
        emit(i..end, role(word, first));
        first = false;
        i = end;
    }
}

/// What a word is, from its shape.
fn role(word: &str, first: bool) -> &'static str {
    if first && DIRECTIVES.contains(&word) {
        return "keyword";
    }
    if word == "=>" {
        return "operator";
    }
    // go.sum's checksums: there to be checked, not read.
    if word.starts_with("h1:") {
        return "comment";
    }
    let digit_after = |prefix: &str| {
        word.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    // v1.2.3, v0.0.0-2024…-abc, v1.2.3/go.mod; 1.23 after go; go1.23.4.
    if digit_after("v") || digit_after("go") || word.starts_with(|c: char| c.is_ascii_digit()) {
        return "number";
    }
    if word.starts_with("./") || word.starts_with("../") || word.starts_with('/') || word == "." {
        return "string";
    }
    "type"
}
