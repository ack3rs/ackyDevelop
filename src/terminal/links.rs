//! Links in terminal output (#148): `path:line:column` as grep, compilers
//! and test runners print it, bare paths, and web addresses. ⌘-click opens
//! them (`view.rs`); programs that print OSC 8 hyperlinks are read from the
//! terminal itself (`Session::link_at`).

use std::ops::Range;
use std::path::{Path, PathBuf};

/// What a link opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A file, at a 1-based line and column when the text gave them.
    File {
        path: PathBuf,
        line: Option<usize>,
        column: Option<usize>,
    },
    /// A web address, for the browser.
    Url(String),
}

/// A link on screen: the row, the columns it covers and what it opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub row: u16,
    pub cols: Range<u16>,
    pub target: Target,
}

/// What the text under a column looks like, before the file is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Path {
        path: String,
        line: Option<usize>,
        column: Option<usize>,
    },
    Url(String),
}

/// Characters that end a path or address: spaces, quotes and brackets.
fn is_break(c: char) -> bool {
    c.is_whitespace() || "\"'`<>()[]{}|,;".contains(c)
}

const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

/// The path or address under column `col` of a row, one string per cell
/// (as `Session::screen_cells` gives them), and the columns it covers.
pub fn at(cells: &[String], col: u16) -> Option<(Range<u16>, Found)> {
    let col = col as usize;
    // A cell belongs to a word if it holds one character that isn't a break.
    let word = |cell: &String| {
        let mut chars = cell.chars();
        matches!((chars.next(), chars.next()), (Some(c), None) if !is_break(c))
    };
    if !cells.get(col).is_some_and(word) {
        return None;
    }
    let start = (0..col)
        .rev()
        .take_while(|&i| word(&cells[i]))
        .last()
        .unwrap_or(col);
    let end = (col..cells.len()).take_while(|&i| word(&cells[i])).last()? + 1;
    let text: String = cells[start..end].concat();
    let range = |from: usize, len: usize| (start + from) as u16..(start + from + len) as u16;

    // A web address, from its scheme on (`url=https://…` is fine).
    if let Some(at) = SCHEMES.iter().filter_map(|s| text.find(s)).min() {
        let url = text[at..].trim_end_matches(['.', ':', '!', '?']);
        let found = range(at, url.chars().count());
        let rest = &url[url.find("://")? + 3..];
        return (!rest.is_empty() && found.contains(&(col as u16)))
            .then(|| (found, Found::Url(url.to_owned())));
    }

    // path[:line[:column]], as `grep -n`, `go vet` and compilers print it.
    let mut parts = text.split(':');
    let path = parts.next()?;
    let number = |p: Option<&str>| {
        p.filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse::<usize>().ok())
            .filter(|n| *n > 0)
    };
    let mut parts = parts.peekable();
    let line = number(parts.peek().copied());
    let column = line.and_then(|_| {
        parts.next();
        number(parts.peek().copied())
    });
    // "See main.go." ends a sentence, not the name.
    let path = if line.is_none() {
        path.trim_end_matches(['.', '!', '?'])
    } else {
        path
    };
    if !looks_like_path(path) {
        return None;
    }
    let len = path.chars().count()
        + line.map_or(0, |n| 1 + n.to_string().len())
        + column.map_or(0, |n| 1 + n.to_string().len());
    let found = range(0, len);
    found.contains(&(col as u16)).then(|| {
        let path = path.to_owned();
        (found, Found::Path { path, line, column })
    })
}

/// A path has a folder or an extension and a letter: not `12`, `...` or
/// `-v`.
fn looks_like_path(s: &str) -> bool {
    let named = s.contains('/')
        || s.rsplit_once('.')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty());
    named && !s.starts_with('-') && s.chars().any(char::is_alphabetic)
}

/// The file `path` names: absolute, from the home folder (`~/`), or in one
/// of `folders` in turn. None unless it is a file that exists.
pub fn resolve(path: &str, folders: &[PathBuf], home: Option<&Path>) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = if let Some(rest) = path.strip_prefix("~/") {
        home.map(|h| h.join(rest)).into_iter().collect()
    } else if Path::new(path).is_absolute() {
        vec![PathBuf::from(path)]
    } else {
        folders.iter().map(|f| f.join(path)).collect()
    };
    candidates.into_iter().find(|p| p.is_file())
}

/// What an OSC 8 hyperlink opens: a `file://` URI is a file, anything else
/// goes to the browser.
pub fn target_of_uri(uri: &str) -> Option<Target> {
    if uri.starts_with("file://") {
        let path = super::session::path_from_osc7(uri)?;
        return Some(Target::File {
            path,
            line: None,
            column: None,
        });
    }
    (!uri.is_empty()).then(|| Target::Url(uri.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(line: &str) -> Vec<String> {
        line.chars().map(String::from).collect()
    }

    fn path(p: &str, line: Option<usize>, column: Option<usize>) -> Found {
        Found::Path {
            path: p.to_owned(),
            line,
            column,
        }
    }

    #[test]
    fn grep_output_is_a_path_and_line() {
        let row = cells("./app/models/apprentice/EnrollmentActivityCrud.go:144:  NotReviewed := 0");
        let (cols, found) = at(&row, 10).unwrap();
        assert_eq!(
            found,
            path(
                "./app/models/apprentice/EnrollmentActivityCrud.go",
                Some(144),
                None
            )
        );
        assert_eq!(cols, 0..53, "the path and its line, not the colon after");
        assert_eq!(at(&row, 51).map(|f| f.1), Some(found), "on the line number");
        assert_eq!(at(&row, 53), None, "the colon after");
        assert_eq!(at(&row, 60), None, "the matched text");
    }

    #[test]
    fn compiler_output_has_a_column() {
        let row = cells(
            "# pkg\nmain.go:12:7: undefined: foo"
                .split('\n')
                .nth(1)
                .unwrap(),
        );
        let (cols, found) = at(&row, 0).unwrap();
        assert_eq!(found, path("main.go", Some(12), Some(7)));
        assert_eq!(cols, 0..12);
    }

    #[test]
    fn go_test_output_is_indented() {
        let row = cells("    server_test.go:31: got 2, want 3");
        let (cols, found) = at(&row, 8).unwrap();
        assert_eq!(found, path("server_test.go", Some(31), None));
        assert_eq!(cols, 4..21);
        assert_eq!(at(&row, 2), None, "the indent");
    }

    #[test]
    fn bare_paths_and_the_end_of_a_sentence() {
        let row = cells("see src/main.rs. or ~/notes.md");
        assert_eq!(at(&row, 6), Some((4..15, path("src/main.rs", None, None))));
        assert_eq!(at(&row, 22), Some((20..30, path("~/notes.md", None, None))));
        let row = cells("\"/tmp/a b.txt\"");
        assert_eq!(
            at(&row, 3),
            Some((1..7, path("/tmp/a", None, None))),
            "quotes end it"
        );
    }

    #[test]
    fn words_numbers_and_flags_are_not_paths() {
        for text in ["hello", "12:30", "...", "-v", "--flag=a.b", "a:b"] {
            let row = cells(text);
            assert_eq!(at(&row, 0), None, "{text}");
        }
        assert_eq!(at(&cells("x  y"), 1), None, "a space");
        assert_eq!(at(&cells("ab"), 5), None, "past the end");
    }

    #[test]
    fn web_addresses() {
        let row = cells("Open https://github.com/ack3rs/ackyDevelop/pull/9. now");
        let (cols, found) = at(&row, 10).unwrap();
        assert_eq!(
            found,
            Found::Url("https://github.com/ack3rs/ackyDevelop/pull/9".into())
        );
        assert_eq!(cols, 5..49);
        let row = cells("url=http://localhost:8080/x");
        assert_eq!(
            at(&row, 12).map(|f| f.1),
            Some(Found::Url("http://localhost:8080/x".into()))
        );
        assert_eq!(at(&row, 1), None, "before the scheme");
        assert_eq!(at(&cells("https://"), 2), None, "no host");
    }

    #[test]
    fn wide_characters_end_a_word() {
        // A wide character's second cell is empty.
        let row = vec![
            "日".to_owned(),
            String::new(),
            "a".into(),
            ".".into(),
            "go".into(),
        ];
        assert_eq!(at(&row, 0), None);
        assert_eq!(
            at(&row, 2),
            None,
            "a multi-character cell isn't part of a word"
        );
    }

    #[test]
    fn paths_resolve_against_each_folder_and_home() {
        let dir = tempfile::tempdir().unwrap();
        let (shell, project) = (dir.path().join("shell"), dir.path().join("project"));
        std::fs::create_dir_all(shell.join("app")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(shell.join("app/x.go"), "").unwrap();
        std::fs::write(project.join("go.mod"), "").unwrap();
        let folders = [shell.clone(), project.clone()];
        assert_eq!(
            resolve("./app/x.go", &folders, None),
            Some(shell.join("./app/x.go"))
        );
        assert_eq!(
            resolve("go.mod", &folders, None),
            Some(project.join("go.mod")),
            "the next folder"
        );
        assert_eq!(resolve("nope.go", &folders, None), None);
        assert_eq!(resolve("app", &folders, None), None, "a folder");
        let abs = shell.join("app/x.go");
        assert_eq!(resolve(abs.to_str().unwrap(), &[], None), Some(abs.clone()));
        assert_eq!(
            resolve("~/app/x.go", &[], Some(&shell)),
            Some(shell.join("app/x.go"))
        );
        assert_eq!(resolve("~/app/x.go", &[], None), None);
    }

    #[test]
    fn osc8_uris() {
        assert_eq!(
            target_of_uri("file://host/tmp/a%20b.go"),
            Some(Target::File {
                path: "/tmp/a b.go".into(),
                line: None,
                column: None
            })
        );
        assert_eq!(
            target_of_uri("https://x.dev"),
            Some(Target::Url("https://x.dev".into()))
        );
        assert_eq!(target_of_uri(""), None);
    }
}
