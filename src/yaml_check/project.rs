//! Checking the project's YAML files that aren't open (#52), on a thread.
//!
//! The same walk and stamps as the other scanners: only new and changed
//! files are read again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use super::Finding;
use crate::lsp::Diagnostic;
use crate::project_files::{self, Stamp};

/// Hidden folders with YAML worth checking (the walk skips hidden ones).
const CI_DIRS: &[&str] = &[".github", ".circleci"];

/// Findings by file.
pub type Problems = HashMap<PathBuf, Vec<Diagnostic>>;

/// A finding as the Errors list shows it.
pub fn diagnostic(rope: &ropey::Rope, f: &Finding) -> Diagnostic {
    let end = f.end.min(rope.len_chars());
    Diagnostic {
        severity: f.severity,
        message: f.message.clone(),
        start: line_and_utf16_column(rope, f.start.min(end)),
        end: line_and_utf16_column(rope, end),
        source: Some("YAML".into()),
        fixable: f.fix.is_some(),
    }
}

/// A char offset as a 0-based line and UTF-16 column (what gopls and the
/// Errors list use).
fn line_and_utf16_column(rope: &ropey::Rope, at: usize) -> (usize, usize) {
    let line = rope.char_to_line(at);
    let column = rope
        .slice(rope.line_to_char(line)..at)
        .chars()
        .map(char::len_utf16)
        .sum();
    (line, column)
}

/// `testdata` often holds broken files on purpose; those are only checked
/// when opened.
fn wanted(root: &Path, path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"))
        && !path
            .strip_prefix(root)
            .unwrap_or(path)
            .components()
            .any(|c| c.as_os_str() == "testdata")
}

/// One scan. Whether anything changed.
fn rescan(root: &Path, stamps: &mut HashMap<PathBuf, Stamp>, problems: &mut Problems) -> bool {
    let files: HashMap<PathBuf, Stamp> = project_files::walk(root)
        .into_iter()
        .chain(
            CI_DIRS
                .iter()
                .flat_map(|d| project_files::walk(&root.join(d))),
        )
        .filter(|(p, _)| wanted(root, p))
        .collect();
    let before = problems.len();
    problems.retain(|p, _| files.contains_key(p));
    let mut changed = problems.len() != before;
    for (path, stamp) in &files {
        if stamps.get(path) == Some(stamp) {
            continue;
        }
        let found: Vec<Diagnostic> = project_files::read_text(path)
            .map(|text| {
                let found = super::check(&text);
                let rope = ropey::Rope::from_str(&text);
                found.iter().map(|f| diagnostic(&rope, f)).collect()
            })
            .unwrap_or_default();
        let old = if found.is_empty() {
            problems.remove(path)
        } else {
            problems.insert(path.clone(), found.clone())
        };
        changed |= old.unwrap_or_default() != found;
    }
    *stamps = files;
    changed
}

/// Scans when asked. Dropping it stops the thread.
pub struct Scanner {
    requests: Sender<()>,
    results: Receiver<Problems>,
    /// The last answer.
    pub problems: Problems,
}

impl Scanner {
    pub fn start(root: &Path, ctx: &egui::Context) -> Self {
        let (requests, asked) = mpsc::channel::<()>();
        let (send, results) = mpsc::channel();
        let (root, wake) = (root.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let (mut stamps, mut problems) = (HashMap::new(), Problems::new());
            while asked.recv().is_ok() {
                while asked.try_recv().is_ok() {}
                if rescan(&root, &mut stamps, &mut problems) {
                    if send.send(problems.clone()).is_err() {
                        return;
                    }
                    wake.request_repaint();
                }
            }
        });
        let scanner = Self {
            requests,
            results,
            problems: Problems::new(),
        };
        scanner.request();
        scanner
    }

    pub fn request(&self) {
        let _ = self.requests.send(());
    }

    /// Take finished scans.
    pub fn poll(&mut self) {
        while let Ok(problems) = self.results.try_recv() {
            self.problems = problems;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn closed_files_are_checked_and_only_changes_reported() {
        let dir = std::env::temp_dir().join(format!("acky-yaml-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for d in [".github/workflows", "testdata", "node_modules"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        for f in [
            "bad.yml",
            ".github/workflows/ci.yaml",
            "testdata/bad.yaml",
            "node_modules/bad.yaml",
            "notes.txt",
        ] {
            fs::write(dir.join(f), "a: b: c\n").unwrap();
        }
        fs::write(dir.join("good.yaml"), "a: 1\n").unwrap();
        let (mut stamps, mut problems) = (HashMap::new(), Problems::new());
        assert!(rescan(&dir, &mut stamps, &mut problems));
        let mut names: Vec<_> = problems
            .keys()
            .map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, [".github/workflows/ci.yaml", "bad.yml"]);
        assert!(!rescan(&dir, &mut stamps, &mut problems), "nothing changed");
        // Fixed, and deleted.
        fs::write(dir.join("bad.yml"), "a: fixed now\n").unwrap();
        fs::remove_file(dir.join(".github/workflows/ci.yaml")).unwrap();
        assert!(rescan(&dir, &mut stamps, &mut problems));
        assert!(problems.is_empty(), "{problems:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
