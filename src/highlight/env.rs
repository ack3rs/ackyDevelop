//! Dotenv is line oriented. Scan complete logical lines, even when the
//! viewport starts in the middle of a wrapped or quoted value.
use std::ops::Range;

use super::capture_index;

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
    let trimmed = line.trim_start();
    let mut start = line.len() - trimmed.len();
    if trimmed.starts_with('#') {
        emit(start..line.len(), "comment");
        return;
    }
    if let Some(rest) = trimmed.strip_prefix("export")
        && rest.starts_with(char::is_whitespace)
    {
        emit(start..start + 6, "keyword");
        start = line.len() - rest.trim_start().len();
    }
    let Some((key, value)) = line[start..].split_once('=') else {
        return;
    };
    let eq = start + key.len();
    let key = key.trim_end();
    if key.is_empty()
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    {
        return;
    }
    emit(start..start + key.len(), "property");
    emit(eq..eq + 1, "punctuation");
    let mut part = line.len() - value.trim_start().len();
    let mut i = part;
    let bytes = line.as_bytes();
    let mut quote = None;
    // All delimiters are ASCII, so emitted offsets are UTF-8 boundaries.
    while i < bytes.len() {
        let b = bytes[i];
        if quote == Some(b) {
            quote = None;
        } else if quote != Some(b'\'') && b == b'\\' {
            i += 1;
        } else if quote.is_none() && matches!(b, b'\'' | b'"') {
            quote = Some(b);
        } else if quote.is_none() && b == b'#' {
            emit(part..i, "string");
            emit(i..line.len(), "comment");
            return;
        } else if quote != Some(b'\'') && bytes[i..].starts_with(b"${") {
            let mut end = i + 2;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end > i + 2 && bytes.get(end) == Some(&b'}') {
                emit(part..i, "string");
                emit(i..end + 1, "variable.builtin");
                part = end + 1;
                i = end;
            }
        }
        i += 1;
    }
    emit(part..line.len(), "string");
}
