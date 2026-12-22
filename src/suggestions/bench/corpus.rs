//! Where the benchmark asks: real code, cut part-way through a line inside
//! a function, with the rest of the line as the answer.

use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Go,
    Rust,
    TypeScript,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Go, Lang::Rust, Lang::TypeScript];

    pub fn name(self) -> &'static str {
        match self {
            Lang::Go => "Go",
            Lang::Rust => "Rust",
            Lang::TypeScript => "TypeScript",
        }
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        }
    }

    /// Nodes whose `body` is a function's.
    fn is_function(self, kind: &str) -> bool {
        match self {
            Lang::Go => matches!(
                kind,
                "function_declaration" | "method_declaration" | "func_literal"
            ),
            Lang::Rust => matches!(kind, "function_item" | "closure_expression"),
            Lang::TypeScript => matches!(
                kind,
                "function_declaration"
                    | "method_definition"
                    | "arrow_function"
                    | "function_expression"
                    | "generator_function_declaration"
            ),
        }
    }
}

/// A place to ask: the byte offset of the caret, and what should follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub at: usize,
    pub expected: String,
}

/// Every place in `source` the benchmark could ask: the start of a token
/// on a line strictly inside a function body, not in a comment or string,
/// leaving at least three characters of the line.
pub fn cuts(lang: Lang, source: &str) -> Vec<Cut> {
    let mut parser = Parser::new();
    if parser.set_language(&lang.grammar()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Vec::new();
    };
    // Lines inside a body, its braces' lines left out.
    let mut lines = std::collections::BTreeSet::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if lang.is_function(node.kind())
            && let Some(body) = node.child_by_field_name("body")
        {
            let (first, last) = (body.start_position().row, body.end_position().row);
            lines.extend(first + 1..last);
        }
        let mut walk = node.walk();
        stack.extend(node.children(&mut walk));
    }
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if is_text(node) {
            continue;
        }
        if node.child_count() > 0 {
            let mut walk = node.walk();
            stack.extend(node.children(&mut walk));
            continue;
        }
        let at = node.start_byte();
        if !lines.contains(&node.start_position().row) {
            continue;
        }
        let end = source[at..].find('\n').map_or(source.len(), |e| at + e);
        let expected = source[at..end].trim_end();
        if expected.trim().chars().count() >= 3 && !expected.starts_with(char::is_whitespace) {
            out.push(Cut {
                at,
                expected: expected.to_owned(),
            });
        }
    }
    out.sort_by_key(|c| c.at);
    out.dedup_by_key(|c| c.at);
    out
}

/// A comment or a string: never cut in, or at.
fn is_text(node: Node) -> bool {
    let kind = node.kind();
    kind.contains("comment") || kind.contains("string") || kind == "template_literal"
}

/// `n` of `items`, the same ones for the same seed, in a shuffled order.
pub fn sample<T>(mut items: Vec<T>, seed: u64, n: usize) -> Vec<T> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let n = n.min(items.len());
    for i in 0..n {
        let j = i + (next() % (items.len() - i) as u64) as usize;
        items.swap(i, j);
    }
    items.truncate(n);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const GO: &str = "package main

// sum adds.
func sum(nums []int) int {
\ttotal := 0 // running total
\tfor _, n := range nums {
\t\ttotal += n
\t}
\ts := \"a string literal\"
\treturn total + len(s)
}
";

    const RUST: &str = "/// Adds.
fn sum(nums: &[i32]) -> i32 {
    let label = \"a string literal\";
    nums.iter().sum::<i32>() + label.len() as i32
}
";

    const TS: &str = "// Adds.
export function sum(nums: number[]): number {
  const label = \"a string literal\";
  return nums.reduce((a, b) => a + b, 0) + label.length;
}
";

    /// Every cut: inside a body line, not in a comment or string, with at
    /// least three characters left, and the rest of its line expected.
    fn check(lang: Lang, source: &str, body: std::ops::Range<usize>) {
        let cuts = cuts(lang, source);
        assert!(!cuts.is_empty(), "{lang:?}");
        for cut in &cuts {
            let line = source[..cut.at].matches('\n').count();
            assert!(body.contains(&line), "{lang:?} line {line}");
            let end = source[cut.at..].find('\n').map_or(source.len(), |e| cut.at + e);
            assert_eq!(cut.expected, source[cut.at..end].trim_end());
            assert!(cut.expected.trim().chars().count() >= 3, "{cut:?}");
            let string = source.find("a string literal").unwrap();
            assert!(!(string - 1..string + 17).contains(&cut.at), "in a string: {cut:?}");
            assert!(!source[cut.at..].starts_with(char::is_whitespace), "{cut:?}");
        }
    }

    #[test]
    fn go_cuts_are_in_function_bodies_and_skip_comments_and_strings() {
        check(Lang::Go, GO, 4..10);
        let cuts = cuts(Lang::Go, GO);
        assert!(cuts.iter().any(|c| c.expected == "total += n"));
        assert!(!cuts.iter().any(|c| c.expected.contains("running total") && c.expected.starts_with("//")));
    }

    #[test]
    fn rust_and_typescript_too() {
        check(Lang::Rust, RUST, 2..4);
        check(Lang::TypeScript, TS, 2..4);
    }

    #[test]
    fn sampling_is_the_same_every_time() {
        let all: Vec<usize> = (0..1000).collect();
        let a = sample(all.clone(), 21, 50);
        assert_eq!(a, sample(all.clone(), 21, 50));
        assert_ne!(a, sample(all.clone(), 22, 50));
        assert_eq!(a.len(), 50);
        let mut unique = a.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 50);
        assert_eq!(sample(vec![1, 2], 21, 50).len(), 2);
    }
}
