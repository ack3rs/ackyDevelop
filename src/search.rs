//! Find in Files (#29): search the project on a background thread, and
//! replace across files without overwriting outside changes (#1).
//!
//! Files come from `project_files::walk` (the bookmark scanner's rules:
//! hidden folders such as `.git` and `.acky`, `node_modules`, `vendor`,
//! `target`, binaries and big files are skipped). Open tabs with unsaved
//! edits are searched from their text, not the disk.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use crate::find::Matcher;
use crate::project_files::{self, Stamp};

/// Most matches in one search; the panel says when it stopped there.
pub const MAX_RESULTS: usize = 5_000;

/// Longest line preview kept, in chars.
const PREVIEW: usize = 200;

/// Matches on one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineHit {
    /// 0-based line number.
    pub line: usize,
    /// The line (trimmed at the start, cut at [`PREVIEW`] chars).
    pub preview: String,
    /// Matches within `preview`, in chars.
    pub marks: Vec<Range<usize>>,
    /// The first match on the line, in chars from the start of the file.
    pub first: Range<usize>,
}

/// Matches in one file.
#[derive(Clone, Debug)]
pub struct FileHits {
    pub path: PathBuf,
    /// The file on disk when searched; None for an unsaved buffer.
    pub stamp: Option<Stamp>,
    pub lines: Vec<LineHit>,
    pub count: usize,
}

pub enum Msg {
    File(FileHits),
    /// Finished: files searched, and whether it stopped at [`MAX_RESULTS`].
    Done {
        files: usize,
        capped: bool,
    },
}

/// A running search. Dropping it stops the thread.
pub struct Search {
    pub rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Search `root` with `matcher`. `buffers` maps open files with unsaved
/// edits to their text. `wake` runs when results arrive.
pub fn spawn(
    root: &Path,
    matcher: Matcher,
    buffers: HashMap<PathBuf, String>,
    wake: impl Fn() + Send + 'static,
) -> Search {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        let mut files = project_files::walk(&root);
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut total = 0;
        let mut searched = 0;
        let mut capped = false;
        for (path, stamp) in files {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let (text, stamp) = match buffers.get(&path) {
                Some(text) => (text.clone(), None),
                None => match project_files::read_text(&path) {
                    Some(text) => (text, Some(stamp)),
                    None => continue,
                },
            };
            searched += 1;
            if let Some(hits) = search_text(&matcher, &path, &text, stamp) {
                total += hits.count;
                if tx.send(Msg::File(hits)).is_err() {
                    return;
                }
                wake();
                if total >= MAX_RESULTS {
                    capped = true;
                    break;
                }
            }
        }
        let _ = tx.send(Msg::Done {
            files: searched,
            capped,
        });
        wake();
    });
    Search { rx, cancel }
}

/// Matches in one file's text, grouped by line.
pub fn search_text(
    matcher: &Matcher,
    path: &Path,
    text: &str,
    stamp: Option<Stamp>,
) -> Option<FileHits> {
    let hits = matcher.find_all(text);
    if hits.is_empty() {
        return None;
    }
    let mut lines: Vec<LineHit> = Vec::new();
    // Line starts as we go (bytes), counting newlines once.
    let mut line = 0;
    let mut line_start = 0;
    let mut scanned = 0;
    let mut line_start_char = 0;
    let mut scanned_char = 0;
    for hit in &hits {
        for (i, ch) in text[scanned..hit.bytes.start].char_indices() {
            if ch == '\n' {
                line += 1;
                line_start = scanned + i + 1;
                line_start_char = scanned_char + text[scanned..scanned + i].chars().count() + 1;
            }
        }
        scanned_char += text[scanned..hit.bytes.start].chars().count();
        scanned = hit.bytes.start;
        let full = text[line_start..].lines().next().unwrap_or_default();
        let trimmed = full.trim_start();
        let cut = full.chars().count() - trimmed.chars().count();
        let col = hit.chars.start - line_start_char;
        let len = hit.chars.len();
        let start = col.saturating_sub(cut);
        let mark = start.min(PREVIEW)..(start + len).min(PREVIEW);
        match lines.last_mut() {
            Some(last) if last.line == line => last.marks.push(mark),
            _ => lines.push(LineHit {
                line,
                preview: trimmed.chars().take(PREVIEW).collect(),
                marks: vec![mark],
                first: hit.chars.clone(),
            }),
        }
    }
    Some(FileHits {
        path: path.to_path_buf(),
        stamp,
        lines,
        count: hits.len(),
    })
}

/// Why a file wasn't replaced on disk.
#[derive(Debug, PartialEq, Eq)]
pub enum Skipped {
    /// It changed on disk after the search.
    Changed,
    /// It couldn't be read or written.
    Failed(String),
}

/// Replace every match in a closed file, but only if it is unchanged since
/// `searched` (its stamp when searched). Returns how many were replaced.
pub fn replace_on_disk(
    path: &Path,
    searched: Stamp,
    matcher: &Matcher,
    replacement: &str,
) -> Result<usize, Skipped> {
    let now = stamp_of(path).ok_or_else(|| Skipped::Failed("it no longer exists".into()))?;
    if now != searched {
        return Err(Skipped::Changed);
    }
    let text = project_files::read_text(path)
        .ok_or_else(|| Skipped::Failed("it isn't UTF-8 text".into()))?;
    let (new, n) = matcher.replace_all(&text, replacement);
    if n > 0 {
        std::fs::write(path, new).map_err(|e| Skipped::Failed(e.to_string()))?;
    }
    Ok(n)
}

pub fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::find::Query;
    use std::fs;
    use std::time::Duration;

    fn matcher(text: &str) -> Matcher {
        Query {
            text: text.into(),
            ..Default::default()
        }
        .compile()
        .unwrap()
        .unwrap()
    }

    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("acky-search-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for d in [
            "src",
            ".git",
            ".acky/cache",
            "node_modules/x",
            "vendor/v",
            "target/debug",
        ] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join("main.go"), "package main\n\n\tneedle := 1\n").unwrap();
        fs::write(dir.join("src/a.txt"), "no match here\n").unwrap();
        for skipped in [
            ".git/x",
            ".acky/cache/x",
            "node_modules/x/i.js",
            "vendor/v/v.go",
            "target/debug/t",
        ] {
            fs::write(dir.join(skipped), "needle\n").unwrap();
        }
        dir.canonicalize().unwrap()
    }

    fn collect(search: Search) -> (Vec<FileHits>, usize) {
        let mut files = Vec::new();
        loop {
            match search
                .rx
                .recv_timeout(Duration::from_secs(5))
                .expect("search finished")
            {
                Msg::File(f) => files.push(f),
                Msg::Done { files: n, .. } => return (files, n),
            }
        }
    }

    #[test]
    fn finds_in_closed_files_and_unsaved_buffers_and_skips_noise() {
        let dir = project("basic");
        let unsaved = dir.join("src/a.txt");
        let buffers = HashMap::from([(unsaved.clone(), "edited: Needle\n".to_owned())]);
        let (files, searched) = collect(spawn(&dir, matcher("needle"), buffers, || {}));
        let names: Vec<_> = files
            .iter()
            .map(|f| {
                f.path
                    .strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            ["main.go", "src/a.txt"],
            "no .git/.acky/node_modules/vendor/target"
        );
        assert_eq!(searched, 2);
        let main = &files[0];
        assert!(main.stamp.is_some(), "disk files keep their stamp");
        assert_eq!(main.lines[0].line, 2);
        assert_eq!(
            main.lines[0].preview, "needle := 1",
            "leading indent trimmed"
        );
        assert_eq!(main.lines[0].marks, [0..6]);
        assert_eq!(main.lines[0].first, 15..21, "char offset in the file");
        assert!(files[1].stamp.is_none(), "searched from the unsaved buffer");
        assert_eq!(files[1].lines[0].marks, [8..14]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn several_matches_on_a_line_group_together() {
        let m = matcher("ab");
        let hits = search_text(&m, Path::new("x"), "ab ab\nzz\n  éab\n", None).unwrap();
        assert_eq!(hits.count, 3);
        assert_eq!(hits.lines.len(), 2);
        assert_eq!(hits.lines[0].marks, [0..2, 3..5]);
        assert_eq!(hits.lines[1].line, 2);
        assert_eq!(hits.lines[1].preview, "éab");
        assert_eq!(hits.lines[1].marks, [1..3]);
        assert_eq!(hits.lines[1].first, 12..14);
    }

    #[test]
    fn replacing_on_disk_refuses_files_changed_since_the_search() {
        let dir = project("replace");
        let path = dir.join("main.go");
        let stamp = stamp_of(&path).unwrap();
        let m = matcher("needle");
        assert_eq!(replace_on_disk(&path, stamp, &m, "pin"), Ok(1));
        assert!(fs::read_to_string(&path).unwrap().contains("pin := 1"));
        // Changed by someone else after the search: left alone.
        let stamp = stamp_of(&path).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&path, "package main // pin changed elsewhere, longer\n").unwrap();
        assert_eq!(
            replace_on_disk(&path, stamp, &matcher("pin"), "x"),
            Err(Skipped::Changed)
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("changed elsewhere")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
