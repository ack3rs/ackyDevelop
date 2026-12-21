//! Bookmarks, TODOs and links from source comments (#21, F3b).
//!
//! ```text
//! // BOOKMARK: Order submission
//! // TODO: Validate totals, Check tax, discounts and rounding
//! // LINK: templates/orders.gohtml
//! ```
//!
//! A marker must start a comment at the start of a line (after
//! indentation), so examples inside strings or after code don't count.
//! Comment openers: `//`, `#`, `/*`, `<!--`; a trailing `*/` or `-->` is
//! dropped. A TODO splits at its first comma into name and description.
//!
//! A background thread scans the project (only files that changed since
//! the last scan are read). Open tabs override what is on disk, so unsaved
//! edits show straight away. The index is kept in the project's
//! `.acky/cache/bookmarks.toml`, so reopening a project shows its markers
//! at once and only rescans files that changed while it was closed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use crate::project_files::{self, Stamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bookmark,
    Todo,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub kind: Kind,
    pub name: String,
    /// TODO text after the first comma.
    pub description: Option<String>,
    /// The file the comment is in (absolute).
    pub path: PathBuf,
    /// 0-based line of the comment.
    pub line: usize,
}

const OPENERS: [&str; 5] = ["//", "<!--", "{{/*", "/*", "#"];
const CLOSERS: [&str; 3] = ["*/}}", "*/", "-->"];

/// The marker on one line, if any: (kind, name, description).
pub fn parse_line(line: &str) -> Option<(Kind, String, Option<String>)> {
    let (kind, name, description) = marker(line)?;
    Some((kind, name.to_owned(), description.map(str::to_owned)))
}

/// Where a `LINK:` comment's destination is in its line, in bytes (#58).
pub fn link_span(line: &str) -> Option<std::ops::Range<usize>> {
    let (kind, name, _) = marker(line)?;
    let start = name.as_ptr() as usize - line.as_ptr() as usize;
    (kind == Kind::Link).then(|| start..start + name.len())
}

/// [`parse_line`], as parts of the line itself.
fn marker(line: &str) -> Option<(Kind, &str, Option<&str>)> {
    let mut rest = line.trim_start();
    let opener = OPENERS.iter().find(|o| rest.starts_with(**o))?;
    rest = rest[opener.len()..].trim_start();
    let (kind, rest) = [
        ("BOOKMARK:", Kind::Bookmark),
        ("TODO:", Kind::Todo),
        ("LINK:", Kind::Link),
    ]
    .into_iter()
    .find_map(|(tag, kind)| rest.strip_prefix(tag).map(|r| (kind, r)))?;
    let mut rest = rest.trim();
    for closer in CLOSERS {
        if let Some(r) = rest.strip_suffix(closer) {
            rest = r.trim_end();
        }
    }
    let (name, description) = match (kind, rest.split_once(',')) {
        (Kind::Todo, Some((name, desc))) => {
            let desc = desc.trim();
            (name.trim(), (!desc.is_empty()).then_some(desc))
        }
        _ => (rest, None),
    };
    (!name.is_empty()).then_some((kind, name, description))
}

/// Every marker in `text`.
pub fn scan_text(path: &Path, text: &str) -> Vec<Marker> {
    // Cheap pre-check: most files have no markers at all.
    if !(text.contains("BOOKMARK:") || text.contains("TODO:") || text.contains("LINK:")) {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter_map(|(line, s)| {
            parse_line(s).map(|(kind, name, description)| Marker {
                kind,
                name,
                description,
                path: path.to_path_buf(),
                line,
            })
        })
        .collect()
}

/// Where a link points, or why it can't be followed.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkTarget {
    File(PathBuf),
    Missing(String),
    OutsideProject(String),
}

/// Resolve a link from the project root first, then from the folder of the
/// file it is written in. Targets must be inside the project. The path is
/// under `root` as it was given, as open tabs' paths are, even when that's a
/// symbolic link.
pub fn resolve_link(root: &Path, marker: &Marker) -> LinkTarget {
    let name = marker.name.trim_start_matches("./");
    let candidates = [
        root.join(name),
        marker.path.parent().unwrap_or(root).join(name),
    ];
    let given = root;
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut outside = false;
    for candidate in candidates {
        let Ok(real) = candidate.canonicalize() else {
            continue;
        };
        let Ok(inside) = real.strip_prefix(&root) else {
            outside = true;
            continue;
        };
        if real.is_file() {
            return LinkTarget::File(given.join(inside));
        }
    }
    if outside {
        LinkTarget::OutsideProject(format!(
            "“{}” is outside this project, so it can't be opened from a link.",
            marker.name
        ))
    } else {
        LinkTarget::Missing(format!(
            "Link target “{}” wasn't found in the project or next to {}.",
            marker.name,
            marker
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        ))
    }
}

/// All markers in a project: from disk (the scanner) and from open tabs,
/// which win for their files.
#[derive(Default)]
pub struct Index {
    disk: HashMap<PathBuf, Vec<Marker>>,
    buffers: HashMap<PathBuf, (u64, Vec<Marker>)>,
    /// True once the first full scan has arrived.
    pub ready: bool,
}

impl Index {
    /// Relocate known disk markers immediately, including closed files.
    /// The scanner will verify the new paths on its next requested pass.
    pub fn change_paths(&mut self, from: &Path, to: Option<&Path>) {
        self.buffers.retain(|p, _| !p.starts_with(from));
        let mut moved = Vec::new();
        self.disk.retain(|path, markers| {
            if !path.starts_with(from) {
                return true;
            }
            if let Some(new) = to.and_then(|to| crate::file_ops::relocated(path, from, to)) {
                for m in markers.iter_mut() {
                    m.path = new.clone();
                }
                moved.push((new, std::mem::take(markers)));
            }
            false
        });
        self.disk.extend(moved);
    }

    pub fn apply(&mut self, update: Update) {
        for path in update.removed {
            self.disk.remove(&path);
        }
        for (path, markers) in update.files {
            if markers.is_empty() {
                self.disk.remove(&path);
            } else {
                self.disk.insert(path, markers);
            }
        }
        self.ready = true;
    }

    /// An open tab's text, identified by its edit version (re-parsed only
    /// when that changes).
    pub fn set_buffer(&mut self, path: &Path, version: u64, text: impl FnOnce() -> String) {
        if self.buffers.get(path).is_some_and(|(v, _)| *v == version) {
            return;
        }
        let markers = scan_text(path, &text());
        self.buffers.insert(path.to_path_buf(), (version, markers));
    }

    /// Forget tabs that are no longer open (their files fall back to disk).
    pub fn keep_buffers(&mut self, open: &[&Path]) {
        self.buffers.retain(|p, _| open.contains(&p.as_path()));
    }

    /// Markers of `kind`, sorted by file then line.
    /// How many bookmarks, TODOs and links, without sorting them.
    pub fn counts(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        let markers = self
            .disk
            .iter()
            .filter(|(p, _)| !self.buffers.contains_key(*p))
            .flat_map(|(_, m)| m)
            .chain(self.buffers.values().flat_map(|(_, m)| m));
        for m in markers {
            counts[match m.kind {
                Kind::Bookmark => 0,
                Kind::Todo => 1,
                Kind::Link => 2,
            }] += 1;
        }
        counts
    }

    pub fn entries(&self, kind: Kind) -> Vec<&Marker> {
        let mut out: Vec<&Marker> = self
            .disk
            .iter()
            .filter(|(p, _)| !self.buffers.contains_key(*p))
            .flat_map(|(_, m)| m)
            .chain(self.buffers.values().flat_map(|(_, m)| m))
            .filter(|m| m.kind == kind)
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
        out
    }
}

/// What changed on disk since the last scan.
#[derive(Debug, Default)]
pub struct Update {
    /// Files read this time, with their markers (possibly none).
    pub files: Vec<(PathBuf, Vec<Marker>)>,
    /// Files that were in the last scan and are gone.
    pub removed: Vec<PathBuf>,
}

/// Scans the project on a background thread when asked. Dropping it stops
/// the thread.
pub struct Scanner {
    requests: Sender<()>,
    results: Receiver<Update>,
}

impl Scanner {
    /// Start, and run the first full scan straight away.
    pub fn start(root: PathBuf, wake: impl Fn() + Send + 'static) -> Self {
        let (requests, rx) = mpsc::channel::<()>();
        let (tx, results) = mpsc::channel();
        std::thread::spawn(move || {
            // Start from the saved index: markers show before any rescan.
            let (mut stamps, mut known) = load_cache(&root);
            if !known.is_empty() {
                let cached = Update {
                    files: known.iter().map(|(p, m)| (p.clone(), m.clone())).collect(),
                    removed: Vec::new(),
                };
                if tx.send(cached).is_err() {
                    return;
                }
                wake();
            }
            let mut first = true;
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {} // coalesce queued requests
                let update = rescan(&root, &mut stamps);
                let changed = !update.files.is_empty() || !update.removed.is_empty();
                if changed {
                    for path in &update.removed {
                        known.remove(path);
                    }
                    for (path, markers) in &update.files {
                        known.insert(path.clone(), markers.clone());
                    }
                    save_cache(&root, &stamps, &known);
                }
                if changed || std::mem::take(&mut first) {
                    if tx.send(update).is_err() {
                        return;
                    }
                    wake();
                }
            }
        });
        let scanner = Self { requests, results };
        scanner.request();
        scanner
    }

    /// Ask for a rescan (cheap if nothing changed).
    pub fn request(&self) {
        let _ = self.requests.send(());
    }

    /// Updates that arrived since last time.
    pub fn poll(&self) -> Vec<Update> {
        let mut out = Vec::new();
        loop {
            match self.results.try_recv() {
                Ok(u) => out.push(u),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return out,
            }
        }
    }
}

/// Bump when parsing rules change, so old caches are ignored.
const CACHE_VERSION: u32 = 1;
const CACHE_FILE: &str = "bookmarks.toml";

#[derive(serde::Serialize, serde::Deserialize)]
struct Cache {
    version: u32,
    #[serde(default)]
    files: Vec<CachedFile>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedFile {
    /// Relative to the project root.
    path: String,
    stamp: Stamp,
    #[serde(default)]
    markers: Vec<CachedMarker>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedMarker {
    kind: Kind,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    line: usize,
}

type Known = HashMap<PathBuf, Vec<Marker>>;

/// The saved index for `root`: file stamps and markers. Missing, old or
/// unreadable caches give an empty start (a full scan follows anyway).
fn load_cache(root: &Path) -> (HashMap<PathBuf, Stamp>, Known) {
    let mut stamps = HashMap::new();
    let mut known = HashMap::new();
    let path = crate::project_dir::cache_path(root, CACHE_FILE);
    let Some(cache) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| toml::from_str::<Cache>(&t).ok())
        .filter(|c| c.version == CACHE_VERSION)
    else {
        return (stamps, known);
    };
    for file in cache.files {
        let path = root.join(&file.path);
        let markers: Vec<Marker> = file
            .markers
            .into_iter()
            .map(|m| Marker {
                kind: m.kind,
                name: m.name,
                description: m.description,
                path: path.clone(),
                line: m.line,
            })
            .collect();
        if !markers.is_empty() {
            known.insert(path.clone(), markers);
        }
        stamps.insert(path, file.stamp);
    }
    (stamps, known)
}

/// Save the index to `.acky/cache/bookmarks.toml`. Failures are ignored:
/// the cache is only a speed-up.
fn save_cache(root: &Path, stamps: &HashMap<PathBuf, Stamp>, known: &Known) {
    let mut files: Vec<CachedFile> = stamps
        .iter()
        .filter_map(|(path, stamp)| {
            let rel = path.strip_prefix(root).ok()?.to_string_lossy().into_owned();
            let markers = known
                .get(path)
                .map(|ms| {
                    ms.iter()
                        .map(|m| CachedMarker {
                            kind: m.kind,
                            name: m.name.clone(),
                            description: m.description.clone(),
                            line: m.line,
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(CachedFile {
                path: rel,
                stamp: *stamp,
                markers,
            })
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let cache = Cache {
        version: CACHE_VERSION,
        files,
    };
    if let (Ok(text), Ok(file)) = (
        toml::to_string(&cache),
        crate::project_dir::cache_file(root, CACHE_FILE),
    ) {
        let _ = crate::project_dir::write_atomic(&file, &text);
    }
}

/// One scan: stat every file, read only new or changed ones.
pub fn rescan(root: &Path, stamps: &mut HashMap<PathBuf, Stamp>) -> Update {
    let mut update = Update::default();
    let mut seen = HashMap::new();
    for (path, stamp) in project_files::walk(root) {
        if stamps.get(&path) != Some(&stamp) {
            let markers = project_files::read_text(&path)
                .map(|t| scan_text(&path, &t))
                .unwrap_or_default();
            update.files.push((path.clone(), markers));
        }
        seen.insert(path, stamp);
    }
    update.removed = stamps
        .keys()
        .filter(|p| !seen.contains_key(*p))
        .cloned()
        .collect();
    *stamps = seen;
    update
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn counts_each_kind() {
        let mut index = Index::default();
        let path = PathBuf::from("/p/a.go");
        index.apply(Update {
            files: vec![(
                path.clone(),
                scan_text(&path, "// TODO: a\n// TODO: b\n// BOOKMARK: c\n"),
            )],
            removed: vec![],
        });
        assert_eq!(index.counts(), [1, 2, 0]);
    }

    #[test]
    fn parses_the_three_markers() {
        assert_eq!(
            parse_line("// BOOKMARK: Order submission"),
            Some((Kind::Bookmark, "Order submission".into(), None))
        );
        assert_eq!(
            parse_line("\t// TODO: Validate totals, Check tax, discounts and rounding"),
            Some((
                Kind::Todo,
                "Validate totals".into(),
                Some("Check tax, discounts and rounding".into())
            )),
            "split at the first comma only"
        );
        assert_eq!(
            parse_line("    // LINK: templates/orders.gohtml"),
            Some((Kind::Link, "templates/orders.gohtml".into(), None))
        );
    }

    #[test]
    fn other_comment_styles() {
        assert_eq!(parse_line("# TODO: fix deploy").unwrap().1, "fix deploy");
        assert_eq!(parse_line("<!-- BOOKMARK: Header -->").unwrap().1, "Header");
        assert_eq!(parse_line("/* LINK: a.css */").unwrap().1, "a.css");
        assert_eq!(parse_line("//TODO: tight").unwrap().1, "tight");
    }

    #[test]
    fn a_link_knows_where_its_destination_is() {
        let at = |line: &str| link_span(line).map(|r| line[r].to_owned());
        assert_eq!(at("\t// LINK:  a/b.go ").as_deref(), Some("a/b.go"));
        assert_eq!(at("# LINK: b.yaml").as_deref(), Some("b.yaml"));
        assert_eq!(at("/* LINK: é.css */").as_deref(), Some("é.css"));
        assert_eq!(at("<!-- LINK: c.html -->").as_deref(), Some("c.html"));
        // The second, not the first text that looks the same.
        let twice = "// LINK: LINK";
        assert_eq!(link_span(twice), Some(9..13));
        for none in ["// TODO: a.go", "x := 1 // LINK: a.go", "// LINK:"] {
            assert_eq!(at(none), None, "{none}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_keep_the_project_path_the_tabs_use() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("a.go"), "").unwrap();
        let root = dir.path().join("linked");
        std::os::unix::fs::symlink(&real, &root).unwrap();
        let marker = Marker {
            kind: Kind::Link,
            name: "a.go".into(),
            description: None,
            path: root.join("b.go"),
            line: 0,
        };
        assert_eq!(
            resolve_link(&root, &marker),
            LinkTarget::File(root.join("a.go"))
        );
    }

    #[test]
    fn ignores_non_markers() {
        assert_eq!(parse_line("// BOOKMARK:"), None, "empty name");
        assert_eq!(parse_line("// TODO: , only a description"), None);
        assert_eq!(
            parse_line(r#"s := "// TODO: not a comment""#),
            None,
            "inside a string"
        );
        assert_eq!(
            parse_line("x := 1 // TODO: trailing"),
            None,
            "not at line start"
        );
        assert_eq!(parse_line("// todo: lowercase"), None);
        assert_eq!(parse_line("// TODO no colon"), None);
    }

    #[test]
    fn scan_text_reports_lines() {
        let text = "package main\n\n// BOOKMARK: Start\nfunc main() {\n\t// TODO: Tidy\n}\n";
        let m = scan_text(Path::new("/p/main.go"), text);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].kind, m[0].line), (Kind::Bookmark, 2));
        assert_eq!((m[1].kind, m[1].line), (Kind::Todo, 4));
    }

    #[test]
    fn open_tabs_override_disk() {
        let path = PathBuf::from("/p/a.go");
        let mut index = Index::default();
        index.apply(Update {
            files: vec![(path.clone(), scan_text(&path, "// BOOKMARK: Old\n"))],
            removed: vec![],
        });
        index.set_buffer(&path, 1, || "\n\n// BOOKMARK: New\n".into());
        let marks = index.entries(Kind::Bookmark);
        assert_eq!(marks.len(), 1, "no duplicate row");
        assert_eq!((marks[0].name.as_str(), marks[0].line), ("New", 2));
        index.keep_buffers(&[]);
        assert_eq!(
            index.entries(Kind::Bookmark)[0].name,
            "Old",
            "closed tab: disk again"
        );
    }

    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("acky-bm-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("internal/orders")).unwrap();
        fs::create_dir_all(dir.join("templates")).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn links_resolve_from_root_then_source_folder() {
        let root = project("links");
        fs::write(root.join("templates/orders.gohtml"), "").unwrap();
        fs::write(root.join("internal/orders/notes.md"), "").unwrap();
        let src = root.join("internal/orders/handler.go");
        let link = |name: &str| Marker {
            kind: Kind::Link,
            name: name.into(),
            description: None,
            path: src.clone(),
            line: 0,
        };
        assert_eq!(
            resolve_link(&root, &link("templates/orders.gohtml")),
            LinkTarget::File(root.join("templates/orders.gohtml"))
        );
        assert_eq!(
            resolve_link(&root, &link("notes.md")),
            LinkTarget::File(root.join("internal/orders/notes.md")),
            "relative to the source file"
        );
        assert!(matches!(
            resolve_link(&root, &link("nope.go")),
            LinkTarget::Missing(_)
        ));
        assert!(matches!(
            resolve_link(&root, &link("../../../../etc/hosts")),
            LinkTarget::OutsideProject(_) | LinkTarget::Missing(_)
        ));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rescan_reads_only_changes_and_notices_deletes() {
        let root = project("rescan");
        let a = root.join("internal/orders/handler.go");
        fs::write(&a, "// BOOKMARK: One\n").unwrap();
        fs::write(root.join("main.go"), "package main\n").unwrap();
        let mut stamps = HashMap::new();
        let first = rescan(&root, &mut stamps);
        assert_eq!(first.files.len(), 2);
        let again = rescan(&root, &mut stamps);
        assert!(
            again.files.is_empty() && again.removed.is_empty(),
            "nothing changed"
        );
        fs::write(&a, "\n// BOOKMARK: One renamed\n").unwrap();
        let changed = rescan(&root, &mut stamps);
        assert_eq!(changed.files.len(), 1);
        assert_eq!(changed.files[0].1[0].line, 1);
        fs::remove_file(&a).unwrap();
        assert_eq!(rescan(&root, &mut stamps).removed, vec![a]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn index_is_saved_in_dot_acky_and_reloaded() {
        let root = project("cache");
        let file = root.join("internal/orders/handler.go");
        fs::write(
            &file,
            "// BOOKMARK: Order submission\n// TODO: Totals, tax\n",
        )
        .unwrap();
        fs::write(root.join("main.go"), "package main\n").unwrap();
        let mut stamps = HashMap::new();
        let update = rescan(&root, &mut stamps);
        let known: Known = update
            .files
            .into_iter()
            .filter(|(_, m)| !m.is_empty())
            .collect();
        save_cache(&root, &stamps, &known);

        assert!(root.join(".acky/.gitignore").is_file());
        assert!(root.join(".acky/cache/bookmarks.toml").is_file());
        let (mut loaded_stamps, loaded) = load_cache(&root);
        assert_eq!(loaded, known);
        assert_eq!(loaded_stamps, stamps);
        // Nothing changed since: the next scan reads nothing.
        let next = rescan(&root, &mut loaded_stamps);
        assert!(next.files.is_empty() && next.removed.is_empty());
        // .acky itself is never scanned.
        assert!(stamps.keys().all(|p| !p.starts_with(root.join(".acky"))));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_cache_versions_are_ignored() {
        let root = project("oldcache");
        let path = crate::project_dir::cache_file(&root, CACHE_FILE).unwrap();
        fs::write(path, "version = 0\n").unwrap();
        assert!(load_cache(&root).1.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn scanner_thread_delivers_the_first_scan() {
        let root = project("thread");
        fs::write(root.join("main.go"), "// TODO: Ship it, soon\n").unwrap();
        let scanner = Scanner::start(root.clone(), || {});
        let mut index = Index::default();
        for _ in 0..200 {
            for u in scanner.poll() {
                index.apply(u);
            }
            if index.ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let todos = index.entries(Kind::Todo);
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].description.as_deref(), Some("soon"));
        fs::remove_dir_all(&root).unwrap();
    }
}
