//! go.mod and go.work, read only as far as this feature needs: the
//! `require`, `replace` and `use` lines, with their (0-based) line numbers.

use std::collections::HashSet;
use std::path::Path;

/// A `require` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Require {
    pub path: String,
    pub version: String,
    pub line: usize,
    /// Marked `// indirect`.
    pub indirect: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GoMod {
    /// The `module` line's path.
    pub module: Option<String>,
    pub requires: Vec<Require>,
    /// Module paths with a `replace`, with or without a version.
    pub replaced: HashSet<String>,
}

/// A `use` line of go.work: the module's folder as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub dir: String,
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GoWork {
    pub uses: Vec<Use>,
    pub replaced: HashSet<String>,
}

pub fn is_go_mod(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "go.mod")
}

pub fn is_go_work(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "go.work")
}

/// One directive: its verb, its words (unquoted), its comment, its line.
struct Directive<'a> {
    verb: &'a str,
    words: Vec<String>,
    comment: &'a str,
    line: usize,
}

/// The file's directives, with `verb ( … )` blocks spread into one per line.
fn directives(text: &str) -> Vec<Directive<'_>> {
    let mut out = Vec::new();
    let mut block: Option<&str> = None;
    for (line, raw) in text.split('\n').enumerate() {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let (code, comment) = split_comment(raw);
        let mut words: Vec<&str> = code.split_whitespace().collect();
        if let Some(verb) = block {
            if words == [")"] {
                block = None;
            } else if !words.is_empty() {
                out.push(Directive {
                    verb,
                    words: words.iter().map(|w| unquote(w)).collect(),
                    comment,
                    line,
                });
            }
            continue;
        }
        if words.is_empty() {
            continue;
        }
        let verb = words.remove(0);
        if words == ["("] {
            block = Some(verb);
            continue;
        }
        out.push(Directive {
            verb,
            words: words.iter().map(|w| unquote(w)).collect(),
            comment,
            line,
        });
    }
    out
}

/// The line's code and its `//` comment (trimmed), outside quotes.
fn split_comment(line: &str) -> (&str, &str) {
    let mut quote = None;
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'`' => quote = Some(b),
            None if b == b'/' && bytes.get(i + 1) == Some(&b'/') => {
                return (&line[..i], line[i + 2..].trim());
            }
            None => {}
        }
    }
    (line, "")
}

fn unquote(word: &str) -> String {
    word.trim_matches(|c| c == '"' || c == '`').to_owned()
}

pub fn parse_mod(text: &str) -> GoMod {
    let mut m = GoMod::default();
    for d in directives(text) {
        match (d.verb, d.words.as_slice()) {
            ("require", [path, version]) => m.requires.push(Require {
                path: path.clone(),
                version: version.clone(),
                line: d.line,
                indirect: d.comment == "indirect" || d.comment.starts_with("indirect;"),
            }),
            ("module", [path]) => m.module = Some(path.clone()),
            ("replace", [path, ..]) => {
                m.replaced.insert(path.clone());
            }
            _ => {}
        }
    }
    m
}

pub fn parse_work(text: &str) -> GoWork {
    let mut w = GoWork::default();
    for d in directives(text) {
        match (d.verb, d.words.as_slice()) {
            ("use", [dir]) => w.uses.push(Use {
                dir: dir.clone(),
                line: d.line,
            }),
            ("replace", [path, ..]) => {
                w.replaced.insert(path.clone());
            }
            _ => {}
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(path: &str, version: &str, line: usize, indirect: bool) -> Require {
        Require {
            path: path.into(),
            version: version.into(),
            line,
            indirect,
        }
    }

    #[test]
    fn parses_block_and_single_requires() {
        let m = parse_mod(
            "module example.com/shop\n\ngo 1.23\n\nrequire golang.org/x/text v0.14.0\n\nrequire (\n\tgithub.com/a-h/templ v0.2.771\n\t\"github.com/go-chi/chi/v5\" v5.0.12\n)\n",
        );
        assert_eq!(m.module.as_deref(), Some("example.com/shop"));
        assert_eq!(
            m.requires,
            vec![
                req("golang.org/x/text", "v0.14.0", 4, false),
                req("github.com/a-h/templ", "v0.2.771", 7, false),
                req("github.com/go-chi/chi/v5", "v5.0.12", 8, false),
            ]
        );
    }

    #[test]
    fn indirect_and_other_comments() {
        let m = parse_mod(
            "require (\n\tgolang.org/x/sync v0.6.0 // indirect\n\tgolang.org/x/net v0.1.0 // pinned for a bug\n\t// golang.org/x/old v1.0.0\n)\nrequire golang.org/x/crypto v0.21.0 // indirect; see #12\n",
        );
        assert_eq!(
            m.requires,
            vec![
                req("golang.org/x/sync", "v0.6.0", 1, true),
                req("golang.org/x/net", "v0.1.0", 2, false),
                req("golang.org/x/crypto", "v0.21.0", 5, true),
            ]
        );
    }

    #[test]
    fn replace_block_and_single() {
        let m = parse_mod(
            "require example.com/a v1.0.0\nreplace example.com/a => ./a\nreplace (\n\texample.com/b v1.2.0 => example.com/c v1.3.0\n\texample.com/d => ../d\n)\n",
        );
        let want: HashSet<String> = ["example.com/a", "example.com/b", "example.com/d"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(m.replaced, want);
        assert_eq!(m.requires.len(), 1);
    }

    #[test]
    fn crlf_keeps_line_numbers() {
        let m = parse_mod("module x\r\n\r\nrequire (\r\n\ta.com/b v1.0.0 // indirect\r\n)\r\n");
        assert_eq!(m.requires, vec![req("a.com/b", "v1.0.0", 3, true)]);
    }

    #[test]
    fn exclude_retract_and_tool_lines_are_ignored() {
        let m = parse_mod(
            "exclude a.com/x v1.0.0\nretract v1.0.1\ntool a.com/y/cmd\ntoolchain go1.23.1\nrequire a.com/z v1.0.0\n",
        );
        assert_eq!(m.requires, vec![req("a.com/z", "v1.0.0", 4, false)]);
    }

    #[test]
    fn work_uses_and_replaces() {
        let w = parse_work(
            "go 1.23\n\nuse (\n\t./api\n\t\"./internal/shared\" // core\n)\nuse ./tools\nreplace example.com/x v1.0.0 => ./x\n",
        );
        assert_eq!(
            w.uses,
            vec![
                Use {
                    dir: "./api".into(),
                    line: 3
                },
                Use {
                    dir: "./internal/shared".into(),
                    line: 4
                },
                Use {
                    dir: "./tools".into(),
                    line: 6
                },
            ]
        );
        assert!(w.replaced.contains("example.com/x"));
    }

    #[test]
    fn recognises_file_names() {
        assert!(is_go_mod(Path::new("/p/go.mod")));
        assert!(!is_go_mod(Path::new("/p/xgo.mod")));
        assert!(is_go_work(Path::new("go.work")));
        assert!(!is_go_work(Path::new("go.work.sum")));
    }
}
