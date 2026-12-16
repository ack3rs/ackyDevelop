//! Go template actions (`{{ … }}`) for colouring `.gohtml` / `.tmpl` files
//! (#3). The file is parsed as HTML (with CSS and JavaScript inside), and
//! these tokens are laid on top, so HTML keeps its colours outside actions.
//!
//! A small tokenizer is enough for colouring and has no grammar to build:
//! - delimiters `{{`, `{{-`, `-}}`, `}}`;
//! - comments `{{/* … */}}` (also with trim markers);
//! - keywords (`if`, `range`, `define`, …), built-in functions (`printf`,
//!   `eq`, …), constants (`true`, `nil`), numbers;
//! - fields and variables (`.User.Name`, `.`, `$x`);
//! - strings `"…"` (with escapes), raw `` `…` `` and chars `'x'`. A `}}`
//!   inside a string doesn't close the action.
//!
//! An action with no closing `}}` runs to the next `{{` or the end of the
//! file, so typing the closer back restores the colours after it.

use std::ops::Range;

use crate::highlight::capture_index;

/// Byte range and capture-name index (see `highlight::NAMES`).
pub type Token = (Range<usize>, Option<usize>);

const KEYWORDS: &[&str] = &[
    "if", "else", "end", "range", "with", "define", "template", "block", "break", "continue",
];
const BUILTINS: &[&str] = &[
    "and", "or", "not", "len", "index", "slice", "print", "printf", "println", "html", "js",
    "urlquery", "call", "eq", "ne", "lt", "le", "gt", "ge",
];
const CONSTANTS: &[&str] = &["true", "false", "nil"];

/// What each token kind is coloured as (capture names from `highlight`).
mod role {
    pub const DELIMITER: &str = "variable.parameter"; // palette Parameters (orange)
    pub const COMMENT: &str = "comment";
    pub const KEYWORD: &str = "keyword";
    pub const BUILTIN: &str = "function.builtin";
    pub const FUNCTION: &str = "function";
    pub const FIELD: &str = "variable.builtin"; // palette Variables (purple)
    pub const STRING: &str = "string";
    pub const NUMBER: &str = "number";
    pub const CONSTANT: &str = "constant.builtin";
    pub const PUNCTUATION: &str = "punctuation";
}

/// Every token of every action in `text`, in order, non-overlapping.
pub fn tokens(text: &str) -> Vec<Token> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(found) = find(b, i, b"{{") {
        let open = found;
        let mut j = open + 2;
        if b.get(j) == Some(&b'-') && b.get(j + 1).is_some_and(u8::is_ascii_whitespace) {
            j += 1; // trim marker
        }
        // Comment action: {{/* … */}} with optional trim markers.
        let after_ws = skip_ws(b, j);
        if b[after_ws..].starts_with(b"/*") {
            let end = match find(b, after_ws + 2, b"*/") {
                Some(close) => {
                    let k = skip_ws(b, close + 2);
                    let k = if b.get(k) == Some(&b'-') { k + 1 } else { k };
                    if b[k..].starts_with(b"}}") {
                        k + 2
                    } else {
                        close + 2
                    }
                }
                None => b.len(),
            };
            push(&mut out, open..end, role::COMMENT);
            i = end;
            continue;
        }
        push(&mut out, open..j, role::DELIMITER);
        i = action_body(b, j, &mut out);
    }
    out
}

/// Tokens inside an action from `i`; returns the byte after its closer.
fn action_body(b: &[u8], mut i: usize, out: &mut Vec<Token>) -> usize {
    while i < b.len() {
        let c = b[i];
        // Closing delimiter, with or without a trim marker.
        if c == b'-'
            && b.get(i + 1) == Some(&b'}')
            && b.get(i + 2) == Some(&b'}')
            && i > 0
            && b[i - 1].is_ascii_whitespace()
        {
            push(out, i..i + 3, role::DELIMITER);
            return i + 3;
        }
        if c == b'}' && b.get(i + 1) == Some(&b'}') {
            push(out, i..i + 2, role::DELIMITER);
            return i + 2;
        }
        // Unterminated: stop before the next action starts.
        if c == b'{' && b.get(i + 1) == Some(&b'{') {
            return i;
        }
        match c {
            b'"' | b'`' | b'\'' => {
                let end = string_end(b, i);
                push(out, i..end, role::STRING);
                i = end;
            }
            b'.' | b'$' => {
                let end = word_end(b, i + 1, true);
                push(out, i..end, role::FIELD);
                i = end;
            }
            b'0'..=b'9' => {
                let end = word_end(b, i, true);
                push(out, i..end, role::NUMBER);
                i = end;
            }
            b'|' | b'(' | b')' | b',' | b'=' | b':' => {
                push(out, i..i + 1, role::PUNCTUATION);
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let end = word_end(b, i, false);
                let word = std::str::from_utf8(&b[i..end]).unwrap_or("");
                let role = if KEYWORDS.contains(&word) {
                    role::KEYWORD
                } else if BUILTINS.contains(&word) {
                    role::BUILTIN
                } else if CONSTANTS.contains(&word) {
                    role::CONSTANT
                } else {
                    role::FUNCTION
                };
                push(out, i..end, role);
                // A field chain after a call result: (x).Name is handled by '.'.
                i = end;
            }
            _ => i += 1,
        }
    }
    b.len()
}

fn push(out: &mut Vec<Token>, range: Range<usize>, role: &str) {
    if !range.is_empty() {
        out.push((range, capture_index(role)));
    }
}

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while b.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

/// End of a name; `dots` lets field chains (`.User.Name`) and numbers
/// (`1.5`) continue through dots.
fn word_end(b: &[u8], mut i: usize, dots: bool) -> usize {
    while let Some(&c) = b.get(i) {
        if c.is_ascii_alphanumeric() || c == b'_' || (dots && c == b'.') || c >= 0x80 {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// End of the string starting at `i` (after its closing quote). Strings
/// don't span lines except raw strings; an unclosed one stops at the line
/// end so the rest of the file recovers.
fn string_end(b: &[u8], i: usize) -> usize {
    let quote = b[i];
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' if quote != b'`' => j += 2,
            c if c == quote => return j + 1,
            b'\n' if quote != b'`' => return j,
            _ => j += 1,
        }
    }
    b.len()
}

/// Lay `top` over `base`. Both are sorted and non-overlapping; `base` may
/// have gaps (uncoloured text). Under each `top` token, `top` wins.
pub fn overlay(base: &[Token], top: &[Token]) -> Vec<Token> {
    let mut out = Vec::with_capacity(base.len() + top.len() * 2);
    let mut b = 0;
    let mut cursor = 0;
    // Push the part of a base span between `cursor` and `limit`.
    let clip = |out: &mut Vec<Token>, (r, c): &Token, cursor: usize, limit: usize| {
        let range = r.start.max(cursor)..r.end.min(limit);
        if !range.is_empty() {
            out.push((range, *c));
        }
    };
    for token in top {
        while let Some(span) = base.get(b) {
            if span.0.start >= token.0.start {
                break;
            }
            clip(&mut out, span, cursor, token.0.start);
            if span.0.end <= token.0.start {
                b += 1;
            } else {
                break;
            }
        }
        out.push(token.clone());
        cursor = token.0.end;
        while base.get(b).is_some_and(|span| span.0.end <= cursor) {
            b += 1;
        }
    }
    for span in &base[b..] {
        clip(&mut out, span, cursor, usize::MAX);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::NAMES;

    /// (text, role) for each token.
    fn roles(text: &str) -> Vec<(&str, &'static str)> {
        tokens(text)
            .into_iter()
            .map(|(r, c)| (&text[r], c.map_or("plain", |i| NAMES[i])))
            .collect()
    }

    #[test]
    fn colours_actions() {
        let t =
            roles(r#"{{- if .User }}{{ template "card" . }}{{ printf "%s" $x | len }}{{ end -}}"#);
        assert_eq!(
            t,
            [
                ("{{-", role::DELIMITER),
                ("if", role::KEYWORD),
                (".User", role::FIELD),
                ("}}", role::DELIMITER),
                ("{{", role::DELIMITER),
                ("template", role::KEYWORD),
                ("\"card\"", role::STRING),
                (".", role::FIELD),
                ("}}", role::DELIMITER),
                ("{{", role::DELIMITER),
                ("printf", role::BUILTIN),
                ("\"%s\"", role::STRING),
                ("$x", role::FIELD),
                ("|", role::PUNCTUATION),
                ("len", role::BUILTIN),
                ("}}", role::DELIMITER),
                ("{{", role::DELIMITER),
                ("end", role::KEYWORD),
                ("-}}", role::DELIMITER),
            ]
        );
    }

    #[test]
    fn quoted_closer_does_not_end_the_action() {
        let t = roles(r#"{{ printf "%s" "}}" }}after"#);
        assert_eq!(t[3], ("\"}}\"", role::STRING));
        assert_eq!(t[4], ("}}", role::DELIMITER));
        assert_eq!(t.len(), 5, "`after` is outside the action");
    }

    #[test]
    fn comments_including_trim_markers() {
        assert_eq!(
            roles("{{/* a comment */}}"),
            [("{{/* a comment */}}", role::COMMENT)]
        );
        assert_eq!(
            roles("{{- /* trimmed */ -}}"),
            [("{{- /* trimmed */ -}}", role::COMMENT)]
        );
    }

    #[test]
    fn nested_field_chains_and_numbers() {
        let t = roles("{{ .User.Name }}{{ index .Items 1 }}{{ true }}");
        assert!(t.contains(&(".User.Name", role::FIELD)));
        assert!(t.contains(&("1", role::NUMBER)));
        assert!(t.contains(&("true", role::CONSTANT)));
        assert!(t.contains(&("index", role::BUILTIN)));
    }

    #[test]
    fn unterminated_action_stops_at_the_next_one() {
        // Closing delimiter deleted while editing: the next action still
        // starts fresh, so colouring recovers there.
        let t = roles("{{ if .A <p>x</p>{{ end }}");
        let end = t.iter().position(|(s, _)| *s == "end").unwrap();
        assert_eq!(t[end - 1], ("{{", role::DELIMITER));
    }

    #[test]
    fn overlay_fills_gaps_in_the_base() {
        // Plain text between HTML tokens has no base span at all.
        let base = vec![(0..3, Some(1)), (10..12, Some(2))];
        let top = vec![(5..8, Some(7))];
        assert_eq!(
            overlay(&base, &top),
            vec![(0..3, Some(1)), (5..8, Some(7)), (10..12, Some(2))]
        );
    }

    #[test]
    fn overlay_replaces_only_covered_bytes() {
        let base = vec![(0..10, None), (10..20, Some(1))];
        let top = vec![(5..12, Some(7))];
        assert_eq!(
            overlay(&base, &top),
            vec![(0..5, None), (5..12, Some(7)), (12..20, Some(1))]
        );
    }
}
