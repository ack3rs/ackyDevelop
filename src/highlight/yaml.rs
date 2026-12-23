//! YAML colours laid over the grammar's, line by line: block keys (red) and
//! the values of `apiVersion` and `kind` (purple), plus Helm's `{{ … }}`
//! actions. A Helm line can stop the grammar making sense of the whole file,
//! so the keys can't come from its tree alone.

use crate::gotmpl::Token;
use crate::highlight::capture_index;

/// Keys, apiVersion/kind values and template actions, in order.
pub fn tokens(text: &str) -> Vec<Token> {
    let key = capture_index("tag");
    let constant = capture_index("constant");
    let mut out: Vec<Token> = Vec::new();
    // Inside a `|` or `>` block: lines indented more than its key are text.
    let mut block: Option<usize> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let indent = body.len() - body.trim_start_matches(' ').len();
        if let Some(depth) = block {
            if body.trim().is_empty() || indent > depth {
                continue;
            }
            block = None;
        }
        // Past any list dashes: `- name: x`.
        let mut i = indent;
        while body[i..].starts_with("- ") {
            i += 2;
            i += body[i..].len() - body[i..].trim_start_matches(' ').len();
        }
        let Some((name, after)) = key_at(&body[i..]) else {
            continue;
        };
        out.push((start + i..start + i + name.len(), key));
        let value = &body[i + after..];
        let lead = value.len() - value.trim_start().len();
        let word = value
            .trim_start()
            .split(" #")
            .next()
            .unwrap_or("")
            .trim_end();
        let from = start + i + after + lead;
        let role = if matches!(name, "apiVersion" | "kind")
            && !word.is_empty()
            && !word.starts_with(['"', '\'', '{', '['])
        {
            constant
        } else {
            value_role(word)
        };
        if role.is_some() {
            out.push((from..from + word.len(), role));
        }
        if word.starts_with(['|', '>']) {
            block = Some(indent);
        }
    }
    let templates = helm(text, crate::gotmpl::tokens(text));
    // Template actions win: a key never sits inside one.
    out.retain(|(r, _)| {
        !templates
            .iter()
            .any(|(t, _)| t.start < r.end && r.start < t.end)
    });
    out.extend(templates);
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// Helm's own colours for template actions in YAML, as in JetBrains:
/// braces and fields in the text colour, functions lilac, the pipe red.
fn helm(text: &str, tokens: Vec<Token>) -> Vec<Token> {
    let delimiter = capture_index("variable.parameter");
    let field = capture_index("variable.builtin");
    let function = [capture_index("function"), capture_index("function.builtin")];
    let punctuation = capture_index("punctuation");
    tokens
        .into_iter()
        .map(|(r, c)| {
            let c = if c == delimiter || c == field {
                None
            } else if function.contains(&c) {
                capture_index("attribute")
            } else if c == punctuation && &text[r.clone()] == "|" {
                capture_index("operator")
            } else {
                c
            };
            (r, c)
        })
        .collect()
}

/// A plain value's colour: numbers, true/false, null, quoted text. Others
/// stay in the text colour. (The grammar does this too, while it can parse.)
fn value_role(word: &str) -> Option<usize> {
    let lower = word.to_ascii_lowercase();
    let quoted = |q: char| word.len() >= 2 && word.starts_with(q) && word.ends_with(q);
    if quoted('"') || quoted('\'') {
        capture_index("string")
    } else if matches!(lower.as_str(), "true" | "false") {
        capture_index("boolean")
    } else if matches!(lower.as_str(), "null" | "~") {
        capture_index("constant.builtin")
    } else if is_number(word) {
        capture_index("number.yaml")
    } else {
        None
    }
}

/// YAML numbers: 42, -1, 3.5, 1e3, 0x1F, 0o17, .inf, .nan.
fn is_number(word: &str) -> bool {
    let w = word.strip_prefix(['-', '+']).unwrap_or(word);
    if matches!(w.to_ascii_lowercase().as_str(), ".inf" | ".nan") {
        return true;
    }
    if let Some(hex) = w.strip_prefix("0x") {
        return !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    if let Some(oct) = w.strip_prefix("0o") {
        return !oct.is_empty() && oct.chars().all(|c| ('0'..='7').contains(&c));
    }
    w.starts_with(|c: char| c.is_ascii_digit() || c == '.') && w.parse::<f64>().is_ok()
}

/// A key at the start of `s`, and where its value starts (after `: `).
fn key_at(s: &str) -> Option<(&str, usize)> {
    let b = s.as_bytes();
    let end = match b.first()? {
        q @ (b'"' | b'\'') => 1 + s[1..].find(*q as char)? + 1,
        b'#' | b'{' | b'[' | b'&' | b'*' | b'!' | b'|' | b'>' | b'%' | b'@' | b'`' => return None,
        _ => {
            let colon = s
                .match_indices(':')
                .find(|(i, _)| matches!(b.get(i + 1), None | Some(b' ' | b'\t')))?
                .0;
            if s[..colon].contains("{{") || s[..colon].contains(" #") {
                return None;
            }
            colon
        }
    };
    if b.get(end) != Some(&b':') || !matches!(b.get(end + 1), None | Some(b' ' | b'\t')) {
        return None;
    }
    Some((&s[..end], end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Vec<&str> {
        let key = capture_index("tag");
        tokens(text)
            .into_iter()
            .filter(|(_, c)| *c == key)
            .map(|(r, _)| &text[r])
            .collect()
    }

    #[test]
    fn keys_are_found_past_dashes_and_quotes() {
        let text = "a: 1\n  - name: x\n    'q k': y\nurl: http://h:80\n# no: key\n- plain\n";
        assert_eq!(keys(text), ["a", "name", "'q k'", "url"]);
    }

    #[test]
    fn lines_in_a_block_are_text() {
        let text = "script: |\n  echo: hi\n  x: y\nnext: 1\n";
        assert_eq!(keys(text), ["script", "next"]);
    }

    #[test]
    fn api_version_and_kind_values_are_constants() {
        let c = capture_index("constant");
        let text = "apiVersion: apps/v1 # app\nkind: Deployment\nname: web\n";
        let found: Vec<_> = tokens(text)
            .into_iter()
            .filter(|(_, k)| *k == c)
            .map(|(r, _)| &text[r])
            .collect();
        assert_eq!(found, ["apps/v1", "Deployment"]);
    }

    #[test]
    fn values_are_coloured_even_when_helm_breaks_the_grammar() {
        let text = "labels:\n  {{- include \"x\" . | nindent 4 }}\nport: 5672\nratio: -1.5e3\non: true\nnone: ~\nq: \"hi\"\nword: TCP\nver: 1.2.3\n";
        let role = |needle: &str| {
            let at = text.find(needle).unwrap();
            tokens(text)
                .into_iter()
                .find(|(r, _)| r.start == at)
                .and_then(|(_, c)| c)
        };
        assert_eq!(role("5672"), capture_index("number.yaml"));
        assert_eq!(role("-1.5e3"), capture_index("number.yaml"));
        assert_eq!(role("true"), capture_index("boolean"));
        assert_eq!(role("~"), capture_index("constant.builtin"));
        assert_eq!(role("\"hi\""), capture_index("string"));
        assert_eq!(role("TCP"), None, "plain words stay in the text colour");
        assert_eq!(role("1.2.3"), None, "a version isn't a number");
        // And through the whole colouring, the Helm line first.
        let at = text.find("5672").unwrap();
        let spans = crate::highlight::spans(crate::highlight::Lang::Yaml, text);
        let (_, c) = spans.iter().find(|(r, _)| r.contains(&at)).unwrap();
        assert_eq!(*c, capture_index("number.yaml"));
    }

    #[test]
    fn helm_actions_have_yamls_own_colours() {
        // As in JetBrains: braces and fields in the text colour, functions
        // lilac, the pipe red; strings and numbers as elsewhere.
        let text = "x:\n  {{- include \"a.b\" .Values.x | nindent 4 }}\n";
        let role = |needle: &str| {
            let at = text.find(needle).unwrap();
            tokens(text)
                .into_iter()
                .find(|(r, _)| r.start == at)
                .and_then(|(_, c)| c)
        };
        assert_eq!(role("{{-"), None);
        assert_eq!(role("}}"), None);
        assert_eq!(role(".Values"), None);
        assert_eq!(role("include"), capture_index("attribute"));
        assert_eq!(role("nindent"), capture_index("attribute"));
        assert_eq!(role("|"), capture_index("operator"));
        assert_eq!(role("\"a.b\""), capture_index("string"));
        assert_eq!(role("4 "), capture_index("number"));
        // .gohtml keeps its own.
        let html = crate::gotmpl::tokens(text);
        let at = text.find("include").unwrap();
        let (_, c) = html.iter().find(|(r, _)| r.start == at).unwrap();
        assert_eq!(*c, capture_index("function"));
    }

    #[test]
    fn a_helm_line_is_a_template_not_a_key() {
        let text = "labels:\n  {{- include \"x\" . | nindent 4 }}\nname: {{ .Values.name }}\n";
        assert_eq!(keys(text), ["labels", "name"]);
    }
}
