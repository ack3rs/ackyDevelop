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

/// The code the benchmark asks about: public repos at pinned commits.
pub const REPOS: [(&str, &str, Lang); 3] = [
    (
        "spf13/cobra",
        "7e347144575b042e329f09a3d14110197f6d293a",
        Lang::Go,
    ),
    (
        "BurntSushi/ripgrep",
        "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f",
        Lang::Rust,
    ),
    (
        "colinhacks/zod",
        "a68a1aee7b3b4c189bac19680dd6f0a1ac9e9e9f",
        Lang::TypeScript,
    ),
];

/// Larger files are generated or minified: left out.
const MAX_FILE: u64 = 200 * 1024;

/// Which language a file counts for; None for tests, vendored and
/// generated code.
pub fn wanted(path: &std::path::Path) -> Option<Lang> {
    let text = path.to_string_lossy().replace('\\', "/");
    let name = path.file_name()?.to_string_lossy().into_owned();
    // Translation tables (zod's locales) are near-identical strings.
    let skip_dirs = [
        "/tests/",
        "/benches/",
        "/__tests__/",
        "/vendor/",
        "/testdata/",
        "/locales/",
    ];
    let rooted = format!("/{text}");
    if skip_dirs.iter().any(|d| rooted.contains(d)) {
        return None;
    }
    if name.ends_with("_test.go") {
        None
    } else if name.ends_with(".go") {
        Some(Lang::Go)
    } else if name.ends_with(".rs") {
        (name != "tests.rs").then_some(Lang::Rust)
    } else if name.ends_with(".ts") {
        let test = [".d.ts", ".test.ts", ".spec.ts", ".bench.ts"];
        (!test.iter().any(|t| name.ends_with(t))).then_some(Lang::TypeScript)
    } else {
        None
    }
}

/// A suggestion request for `source` with the caret at byte `cut`, built
/// as the editor builds it (80 lines before, 20 after, the header) and
/// labelled as the app labels the file. The rest of the caret's line is
/// taken out first: it's the answer, not yet typed.
pub fn request(path: &str, source: &str, cut: usize) -> crate::suggestions::Request {
    let end = source[cut..].find('\n').map_or(source.len(), |e| cut + e);
    let typed = format!("{}{}", &source[..cut], &source[end..]);
    let rope = ropey::Rope::from_str(&typed);
    let language = crate::highlight::Lang::from_path(std::path::Path::new(path)).name();
    let w = crate::editor::inline::context(&rope, rope.byte_to_char(cut), 80, 20, language);
    crate::suggestions::Request {
        key: crate::suggestions::Key {
            version: 1,
            caret: cut,
        },
        language: language.into(),
        path: path.into(),
        header: w.header,
        before: w.before,
        after: w.after,
    }
}

/// One question: the request and the answer it should get.
pub struct Position {
    pub lang: Lang,
    pub request: crate::suggestions::Request,
    pub expected: String,
}

/// Each repo, fetched once into `dir` (a tarball of the pinned commit);
/// a `.done` file marks one that arrived whole.
pub fn fetch(dir: &std::path::Path) -> Result<Vec<(Lang, std::path::PathBuf)>, String> {
    let mut out = Vec::new();
    for (repo, commit, lang) in REPOS {
        let folder = dir.join(format!("{}-{}", repo.replace('/', "-"), &commit[..7]));
        if !folder.join(".done").is_file() {
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            eprintln!("bench: fetching {repo} at {}", &commit[..7]);
            let url = format!("https://codeload.github.com/{repo}/tar.gz/{commit}");
            let status = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg("curl -sSfL \"$1\" | tar -xz -C \"$2\" --strip-components 1")
                .arg("fetch")
                .arg(&url)
                .arg(&folder)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("Couldn't fetch {repo} at {commit}"));
            }
            std::fs::write(folder.join(".done"), commit).map_err(|e| e.to_string())?;
        }
        out.push((lang, folder));
    }
    Ok(out)
}

/// `n` positions in `lang`'s files under `root`, the same for the same seed.
pub fn positions(lang: Lang, root: &std::path::Path, seed: u64, n: usize) -> Vec<Position> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                dirs.push(path);
            } else if meta.len() <= MAX_FILE
                && let Ok(relative) = path.strip_prefix(root)
                && wanted(relative) == Some(lang)
            {
                files.push(relative.to_path_buf());
            }
        }
    }
    files.sort();
    let mut sources = Vec::new();
    let mut all = Vec::new();
    for file in files {
        let Ok(source) = std::fs::read_to_string(root.join(&file)) else {
            continue; // not UTF-8
        };
        let index = sources.len();
        all.extend(cuts(lang, &source).into_iter().map(|c| (index, c)));
        sources.push((file.to_string_lossy().into_owned(), source));
    }
    sample(all, seed, n)
        .into_iter()
        .map(|(index, cut)| {
            let (path, source) = &sources[index];
            Position {
                lang,
                request: request(path, source, cut.at),
                expected: cut.expected,
            }
        })
        .collect()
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
            let end = source[cut.at..]
                .find('\n')
                .map_or(source.len(), |e| cut.at + e);
            assert_eq!(cut.expected, source[cut.at..end].trim_end());
            assert!(cut.expected.trim().chars().count() >= 3, "{cut:?}");
            let string = source.find("a string literal").unwrap();
            assert!(
                !(string - 1..string + 17).contains(&cut.at),
                "in a string: {cut:?}"
            );
            assert!(
                !source[cut.at..].starts_with(char::is_whitespace),
                "{cut:?}"
            );
        }
    }

    #[test]
    fn go_cuts_are_in_function_bodies_and_skip_comments_and_strings() {
        check(Lang::Go, GO, 4..10);
        let cuts = cuts(Lang::Go, GO);
        assert!(cuts.iter().any(|c| c.expected == "total += n"));
        assert!(
            !cuts
                .iter()
                .any(|c| c.expected.contains("running total") && c.expected.starts_with("//"))
        );
    }

    #[test]
    fn rust_and_typescript_too() {
        check(Lang::Rust, RUST, 2..4);
        check(Lang::TypeScript, TS, 2..4);
    }

    #[test]
    fn a_request_is_what_the_editor_would_send() {
        let cut = GO.find("total += n").unwrap();
        let r = request("cmd/sum.go", GO, cut);
        assert_eq!(r.language, "Go");
        assert_eq!(r.path, "cmd/sum.go");
        assert!(r.before.ends_with("range nums {\n\t\t"), "{:?}", r.before);
        // The answer is held out: the rest of the line isn't typed yet.
        assert!(r.after.starts_with("\n\t}\n"), "{:?}", r.after);
        assert!(!r.after.contains("total += n"));
        let typed = format!("{}{}", &GO[..cut], &GO[cut + "total += n".len()..]);
        let rope = ropey::Rope::from_str(&typed);
        let w = crate::editor::inline::context(&rope, rope.byte_to_char(cut), 80, 20, "Go");
        assert_eq!((r.header, r.before, r.after), (w.header, w.before, w.after));
        // Labelled as the app labels it: it has no Rust of its own.
        assert_eq!(request("src/lib.rs", RUST, 10).language, "Plain Text");
    }

    #[test]
    fn test_and_generated_files_are_left_out() {
        for path in [
            "cmd/root_test.go",
            "crates/core/tests/x.rs",
            "src/types.d.ts",
            "src/a.test.ts",
            "src/__tests__/a.ts",
            "packages/x/a.spec.ts",
            "vendor/x/y.go",
            "packages/zod/src/v4/locales/ko.ts",
        ] {
            assert!(!wanted(std::path::Path::new(path)).is_some(), "{path}");
        }
        assert_eq!(wanted(std::path::Path::new("cmd/root.go")), Some(Lang::Go));
        assert_eq!(
            wanted(std::path::Path::new("crates/core/main.rs")),
            Some(Lang::Rust)
        );
        assert_eq!(
            wanted(std::path::Path::new("src/types.ts")),
            Some(Lang::TypeScript)
        );
    }

    /// Fetches the pinned repos: `cargo test corpus_from_the_pinned_repos -- --ignored`.
    #[test]
    #[ignore]
    fn corpus_from_the_pinned_repos() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/bench-corpus");
        for (lang, root) in fetch(&dir).expect("fetched") {
            let found = positions(lang, &root, 21, 200);
            assert_eq!(found.len(), 200, "{lang:?}");
            for p in found.iter().take(4) {
                let line = p.request.before.rsplit('\n').next().unwrap_or("");
                eprintln!(
                    "{:<10} {:<40} {:?} ⟶ {:?}",
                    lang.name(),
                    p.request.path,
                    line.trim_start(),
                    p.expected
                );
            }
        }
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
