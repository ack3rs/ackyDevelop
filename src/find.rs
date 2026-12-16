//! Searching text (#29): the matching rules shared by the find bar and
//! project search. No UI here.
//!
//! A [`Query`] compiles to a regex: plain text is escaped, Match case turns
//! off case folding, Whole word keeps only matches with no word character
//! on either side. Matches never have zero width (`a*` or `^` would match
//! everywhere and replace forever).

use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// Most matches kept for one text. Beyond this the count says "10000+".
pub const MAX_MATCHES: usize = 10_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// A compiled query.
#[derive(Clone, Debug)]
pub struct Matcher {
    re: Regex,
    whole_word: bool,
    regex: bool,
}

/// One match, in bytes (for slicing the text) and chars (for the editor).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub bytes: Range<usize>,
    pub chars: Range<usize>,
}

impl Query {
    /// Compile, or say what's wrong with the pattern. An empty query
    /// compiles to `Ok(None)`.
    pub fn compile(&self) -> Result<Option<Matcher>, String> {
        if self.text.is_empty() {
            return Ok(None);
        }
        let pattern = if self.regex {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(!self.match_case)
            .multi_line(true)
            .size_limit(1 << 22)
            .build()
            .map_err(|e| match e {
                regex::Error::Syntax(s) => {
                    // The last line of the message says what's wrong.
                    let why = s.lines().last().unwrap_or("invalid pattern").trim();
                    format!("Invalid regex: {}", why.trim_start_matches("error: "))
                }
                _ => "This pattern is too complex".to_owned(),
            })?;
        Ok(Some(Matcher {
            re,
            whole_word: self.whole_word,
            regex: self.regex,
        }))
    }
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(crate::editor::buffer::is_word_char)
}

impl Matcher {
    /// Every match in `text`, in order, up to [`MAX_MATCHES`].
    pub fn find_all(&self, text: &str) -> Vec<Hit> {
        let mut out = Vec::new();
        // Byte → char conversion walks forward once.
        let (mut byte, mut ch) = (0usize, 0usize);
        let mut to_char = |b: usize| {
            ch += text[byte..b].chars().count();
            byte = b;
            ch
        };
        for m in self.re.find_iter(text) {
            if m.is_empty() {
                continue;
            }
            if self.whole_word
                && (is_word(text[..m.start()].chars().next_back())
                    || is_word(text[m.end()..].chars().next()))
            {
                continue;
            }
            let start = to_char(m.start());
            let end = to_char(m.end());
            out.push(Hit {
                bytes: m.range(),
                chars: start..end,
            });
            if out.len() >= MAX_MATCHES {
                break;
            }
        }
        out
    }

    /// The text that replaces `hit`: `replacement` as typed, or with `$1`,
    /// `${name}` and `$$` expanded in regex mode.
    pub fn replacement(&self, text: &str, hit: &Hit, replacement: &str) -> String {
        if !self.regex {
            return replacement.to_owned();
        }
        let mut out = String::new();
        if let Some(caps) = self
            .re
            .captures_at(text, hit.bytes.start)
            .filter(|c| c.get(0).is_some_and(|m| m.range() == hit.bytes))
        {
            caps.expand(replacement, &mut out);
        }
        out
    }

    /// Replace every match in `text`. Returns the new text and the count.
    pub fn replace_all(&self, text: &str, replacement: &str) -> (String, usize) {
        let hits = self.find_all(text);
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for hit in &hits {
            out.push_str(&text[last..hit.bytes.start]);
            out.push_str(&self.replacement(text, hit, replacement));
            last = hit.bytes.end;
        }
        out.push_str(&text[last..]);
        (out, hits.len())
    }
}

/// "3 of 12", "No results", "12" (no current), "10000+".
pub fn count_label(total: usize, current: Option<usize>) -> String {
    let total_s = if total >= MAX_MATCHES {
        format!("{MAX_MATCHES}+")
    } else {
        total.to_string()
    };
    match (total, current) {
        (0, _) => "No results".to_owned(),
        (_, Some(i)) => format!("{} of {total_s}", i + 1),
        (_, None) => format!("{total_s} results"),
    }
}

/// The match to go to from `cursor` (a char offset): the first starting at
/// or after it (forwards) or the last ending before it (backwards),
/// wrapping around.
pub fn next_from(hits: &[Range<usize>], cursor: usize, forward: bool) -> Option<usize> {
    if hits.is_empty() {
        return None;
    }
    if forward {
        let i = hits.partition_point(|h| h.start < cursor);
        Some(if i == hits.len() { 0 } else { i })
    } else {
        let i = hits.partition_point(|h| h.end <= cursor);
        Some(if i == 0 { hits.len() - 1 } else { i - 1 })
    }
}

/// Matches overlapping `range`, from a sorted list (for painting a row).
pub fn overlapping(hits: &[Range<usize>], range: Range<usize>) -> &[Range<usize>] {
    let from = hits.partition_point(|h| h.end <= range.start);
    let to = hits.partition_point(|h| h.start < range.end);
    &hits[from..to.max(from)]
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn q(text: &str) -> Query {
        Query {
            text: text.into(),
            ..Default::default()
        }
    }

    fn chars(query: &Query, text: &str) -> Vec<Range<usize>> {
        query
            .compile()
            .unwrap()
            .unwrap()
            .find_all(text)
            .into_iter()
            .map(|h| h.chars)
            .collect()
    }

    #[test]
    fn plain_text_ignores_case_unless_asked() {
        assert_eq!(chars(&q("go"), "Go go GO"), [0..2, 3..5, 6..8]);
        let exact = Query {
            match_case: true,
            ..q("go")
        };
        assert_eq!(chars(&exact, "Go go GO"), [3..5]);
        // Regex characters are literal in plain mode.
        assert_eq!(chars(&q("a.b("), "axb( a.b("), [5..9]);
    }

    #[test]
    fn offsets_are_chars_not_bytes() {
        assert_eq!(chars(&q("x"), "éé x ñ x"), [3..4, 7..8]);
    }

    #[test]
    fn whole_word_checks_both_sides() {
        let word = Query {
            whole_word: true,
            ..q("id")
        };
        assert_eq!(chars(&word, "id ids _id (id) id"), [0..2, 12..14, 16..18]);
        // Works for queries that start or end with punctuation too.
        let call = Query {
            whole_word: true,
            ..q("f(")
        };
        assert_eq!(chars(&call, "f( af( f("), [0..2, 7..9]);
    }

    #[test]
    fn regex_mode_with_groups_and_errors() {
        let re = Query {
            regex: true,
            ..q(r"(\w+)@(\w+)")
        };
        let m = re.compile().unwrap().unwrap();
        let text = "ann@x bob@y";
        let (out, n) = m.replace_all(text, "$2:$1");
        assert_eq!((out.as_str(), n), ("x:ann y:bob", 2));
        let bad = Query {
            regex: true,
            ..q("(unclosed")
        };
        let err = bad.compile().unwrap_err();
        assert!(err.starts_with("Invalid regex"), "{err}");
        // Plain mode never expands $.
        let plain = q("x").compile().unwrap().unwrap();
        assert_eq!(plain.replace_all("x", "$1").0, "$1");
    }

    #[test]
    fn empty_matches_are_skipped_and_lines_anchor() {
        let star = Query {
            regex: true,
            ..q("a*")
        };
        assert_eq!(chars(&star, "baab"), [1..3]);
        let line = Query {
            regex: true,
            ..q("^x")
        };
        assert_eq!(chars(&line, "x\nyx\nx"), [0..1, 5..6]);
        assert!(q("").compile().unwrap().is_none());
    }

    #[test]
    fn navigation_wraps_and_counts_read_well() {
        let hits = [2..4, 10..12, 20..22];
        assert_eq!(next_from(&hits, 0, true), Some(0));
        assert_eq!(next_from(&hits, 4, true), Some(1));
        assert_eq!(next_from(&hits, 21, true), Some(0), "wraps forward");
        assert_eq!(next_from(&hits, 12, false), Some(1));
        assert_eq!(next_from(&hits, 3, false), Some(2), "wraps backward");
        assert_eq!(overlapping(&hits, 3..11), &[2..4, 10..12]);
        assert_eq!(overlapping(&hits, 13..19), &[] as &[Range<usize>]);
        assert_eq!(count_label(12, Some(2)), "3 of 12");
        assert_eq!(count_label(0, None), "No results");
        assert_eq!(count_label(MAX_MATCHES, None), "10000+ results");
    }

    #[test]
    fn ten_thousand_lines_search_quickly() {
        let text: String = (0..10_000)
            .map(|i| format!("func handler{i}(w http.ResponseWriter) {{ return }}\n"))
            .collect();
        let query = Query {
            regex: true,
            ..q(r"handler\d*7\(")
        };
        let m = query.compile().unwrap().unwrap();
        let start = std::time::Instant::now();
        let hits = m.find_all(&text);
        let took = start.elapsed();
        assert_eq!(hits.len(), 1000);
        // Generous for a debug build on a busy machine; typically ~5 ms.
        assert!(took.as_millis() < 150, "{took:?}");
    }
}
