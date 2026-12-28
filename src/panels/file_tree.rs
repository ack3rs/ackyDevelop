//! The Project panel's file tree. Folders are read when first expanded and
//! cached; the refresh button re-reads them.
//!
//! Folders are read on a background thread (#48): a network drive or a
//! folder of online-only files can take seconds, and the window mustn't
//! wait. A frame waits a moment for a listing, so a local folder still
//! shows at once; a slow one shows a spinner row until it's in. After a
//! refresh the old listing stays until the new one arrives.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{Align2, CornerRadius, Sense, TextStyle, Ui, vec2};

use crate::file_ops::Operation;
use crate::git::Repo;
use crate::git::work::Change;
use crate::{theme, widgets};
mod menu;
pub mod tints;
#[cfg(test)]
pub use menu::CHECKING;

/// Names never shown in the tree.
const HIDDEN: &[&str] = &[".git", ".DS_Store", ".idea", "node_modules"];

/// How long a frame waits for folders being read before drawing a spinner
/// in their place: long enough for a local folder, too short to notice.
const WAIT: Duration = Duration::from_millis(8);

/// Reads a folder's entries; `list`, except in tests.
pub type Lister = Arc<dyn Fn(&Path) -> Vec<Entry> + Send + Sync>;

/// Folders being read on other threads, and their listings coming back.
struct Reads {
    lister: Lister,
    /// How long a frame waits for them.
    wait: Duration,
    send: Sender<(PathBuf, Vec<Entry>)>,
    done: Receiver<(PathBuf, Vec<Entry>)>,
    /// Being read now.
    busy: HashSet<PathBuf>,
}

impl Reads {
    fn new(lister: Lister) -> Self {
        let (send, done) = channel();
        Self {
            lister,
            // Tests wait longer: a loaded machine mustn't make a folder
            // look slow (the test of a slow one sets its own).
            wait: if cfg!(test) {
                Duration::from_secs(2)
            } else {
                WAIT
            },
            send,
            done,
            busy: HashSet::new(),
        }
    }

    /// Start reading `dir`, unless it's being read.
    fn start(&mut self, dir: &Path, ctx: &egui::Context) {
        if !self.busy.insert(dir.to_path_buf()) {
            return;
        }
        let (lister, send, ctx) = (self.lister.clone(), self.send.clone(), ctx.clone());
        let dir = dir.to_path_buf();
        std::thread::spawn(move || {
            let entries = lister(&dir);
            let _ = send.send((dir, entries));
            ctx.request_repaint();
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

pub struct FileTree {
    root: PathBuf,
    clipboard: Option<menu::Clipboard>,
    draft: Option<menu::Draft>,
    confirm: Option<PathBuf>,
    pub git_enabled: bool,
    /// The repository, and what has changed in it, while a menu is open.
    pub git: Option<(Repo, Option<Vec<Change>>)>,
    pub diff_request: Option<Option<PathBuf>>,
    /// Git › Rollback Changes… or Show History was picked on a path (#66).
    pub rollback_request: Option<PathBuf>,
    pub history_request: Option<PathBuf>,
    /// A menu opened: the list of changes should be up to date.
    pub status_request: bool,
    pub pending: Option<Operation>,
    expanded: HashSet<PathBuf>,
    /// Reveal in Project: scroll this row into view when it's drawn.
    scroll_to: Option<PathBuf>,
    /// The folders read, as last read.
    cache: HashMap<PathBuf, Vec<Entry>>,
    /// Folders in `cache` to read again when next drawn (a refresh).
    stale: HashSet<PathBuf>,
    reads: Reads,
    /// Names in their Git colours (#7); None outside Git.
    tints: Option<tints::Tints>,
    /// What `tints` was built from: Git's version and the unsaved files.
    tints_key: Option<(u64, Vec<PathBuf>)>,
}

impl FileTree {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            clipboard: None,
            draft: None,
            confirm: None,
            git_enabled: false,
            git: None,
            diff_request: None,
            rollback_request: None,
            history_request: None,
            status_request: false,
            pending: None,
            expanded: HashSet::from([root.to_path_buf()]),
            scroll_to: None,
            cache: HashMap::new(),
            stale: HashSet::new(),
            reads: Reads::new(Arc::new(list)),
            tints: None,
            tints_key: None,
        }
    }

    /// Whether the colours were built from something else than `key`.
    pub fn tints_stale(&self, key: &(u64, Vec<PathBuf>)) -> bool {
        self.tints_key.as_ref() != Some(key)
    }

    /// New colours, built from `key`; None (outside Git) clears them.
    pub fn set_tints(&mut self, key: Option<(u64, Vec<PathBuf>)>, tints: Option<tints::Tints>) {
        self.tints_key = key;
        self.tints = tints;
    }

    /// A path's Git colour, if it has one (dimmed when ignored).
    pub fn tint(&self, path: &Path, is_dir: bool) -> Option<tints::Tint> {
        self.tints.as_ref()?.tint(path, is_dir)
    }

    /// Open the folders down to `path` and scroll to it (Reveal in Project).
    pub fn reveal(&mut self, path: &Path) {
        if let Ok(rest) = path.strip_prefix(&self.root) {
            let mut at = self.root.clone();
            self.expanded.insert(at.clone());
            let parts: Vec<_> = rest.components().collect();
            // A folder opens too; a file's own name is the end.
            let upto = if path.is_dir() {
                parts.len()
            } else {
                parts.len().saturating_sub(1)
            };
            for part in &parts[..upto] {
                at.push(part);
                self.expanded.insert(at.clone());
            }
            self.scroll_to = Some(path.to_path_buf());
        }
    }

    /// A name is being typed for a new, renamed or pasted item (tests).
    #[cfg(test)]
    pub fn is_drafting(&self) -> bool {
        self.draft.is_some()
    }

    /// Open or close `path`'s folder without scrolling to it (tests).
    #[cfg(test)]
    pub fn set_open(&mut self, path: &Path, open: bool) {
        if open {
            self.expanded.insert(path.to_owned());
        } else {
            self.expanded.remove(path);
        }
    }

    /// Whether `path`'s folder is open (tests).
    #[cfg(test)]
    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded.contains(path)
    }

    /// Read the folders again. Each keeps its listing until the new one
    /// is in, so nothing blinks.
    pub fn refresh(&mut self) {
        self.stale.extend(self.cache.keys().cloned());
    }

    /// Read folders with `lister`, waiting up to `wait` a frame (tests).
    #[cfg(test)]
    pub fn set_lister(&mut self, lister: Lister, wait: Duration) {
        self.reads = Reads::new(lister);
        self.reads.wait = wait;
    }

    /// Whether `dir` is being read (tests).
    #[cfg(test)]
    pub fn reading(&self, dir: &Path) -> bool {
        self.reads.busy.contains(dir)
    }

    /// Take the listings that have come in.
    fn take_reads(&mut self) {
        while let Ok((dir, entries)) = self.reads.done.try_recv() {
            self.reads.busy.remove(&dir);
            self.cache.insert(dir, entries);
        }
    }

    /// Start reading the open folders that need it (not read yet, or
    /// refreshed), then wait a moment for them.
    fn read_open_folders(&mut self, ctx: &egui::Context) {
        self.take_reads();
        let wanted: Vec<PathBuf> = self
            .open_folders()
            .into_iter()
            .filter(|dir| !self.cache.contains_key(dir) || self.stale.contains(dir))
            .collect();
        for dir in &wanted {
            self.stale.remove(dir);
            self.reads.start(dir, ctx);
        }
        let deadline = Instant::now() + self.reads.wait;
        while !self.reads.busy.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.reads.done.recv_timeout(left) {
                Ok((dir, entries)) => {
                    self.reads.busy.remove(&dir);
                    self.cache.insert(dir, entries);
                }
                Err(_) => break,
            }
        }
        // A folder that has just come in may have open folders inside.
        if self.open_folders().iter().any(|dir| {
            (!self.cache.contains_key(dir) || self.stale.contains(dir))
                && !self.reads.busy.contains(dir)
        }) {
            ctx.request_repaint();
        }
    }

    /// The open folders that will be drawn: open, and inside open folders
    /// whose listing is in.
    fn open_folders(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut todo = vec![self.root.clone()];
        while let Some(dir) = todo.pop() {
            if !self.expanded.contains(&dir) {
                continue;
            }
            if let Some(entries) = self.cache.get(&dir) {
                todo.extend(entries.iter().filter(|e| e.is_dir).map(|e| e.path.clone()));
            }
            found.push(dir);
        }
        found
    }

    /// Draw the tree. Returns a file the user clicked.
    pub fn show(&mut self, ui: &mut Ui, active: Option<&Path>) -> Option<PathBuf> {
        let mut clicked = None;
        let root = self.root.clone();
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        let root_entry = Entry {
            path: root.clone(),
            name,
            is_dir: true,
        };
        self.read_open_folders(ui.ctx());
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.node(ui, &root_entry, 0, active, &mut clicked);
        });
        self.confirm_delete(ui);
        clicked
    }

    pub fn report_error(&mut self, error: String) -> Option<String> {
        if let Some(draft) = &mut self.draft {
            draft.error = Some(error);
            draft.focus = true;
            None
        } else {
            Some(error)
        }
    }

    pub fn applied(&mut self, op: &Operation) {
        self.refresh();
        self.draft = None;
        match op {
            Operation::Move(old, new) => {
                self.expanded = self
                    .expanded
                    .drain()
                    .map(|p| crate::file_ops::relocated(&p, old, new).unwrap_or(p))
                    .collect();
                if let Some(clip) = &mut self.clipboard
                    && clip.source.starts_with(old)
                {
                    self.clipboard = None;
                }
            }
            Operation::Remove { path, .. } => {
                self.expanded.retain(|p| !p.starts_with(path));
                if self
                    .clipboard
                    .as_ref()
                    .is_some_and(|c| c.source.starts_with(path))
                {
                    self.clipboard = None;
                }
            }
            Operation::Create(crate::file_ops::Template::Folder, path) => {
                self.expanded.insert(path.clone());
            }
            _ => {}
        }
    }

    fn node(
        &mut self,
        ui: &mut Ui,
        entry: &Entry,
        depth: usize,
        active: Option<&Path>,
        clicked: &mut Option<PathBuf>,
    ) {
        let open = entry.is_dir && self.expanded.contains(&entry.path);
        let selected = active == Some(entry.path.as_path());
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.anchor == entry.path && d.rename())
        {
            self.edit_name(ui, depth);
        } else {
            let tint = self
                .tints
                .as_ref()
                .and_then(|t| t.tint(&entry.path, entry.is_dir));
            let response = row(ui, entry, depth, open, selected, tint);
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.name));
            if self.scroll_to.as_ref() == Some(&entry.path) {
                self.scroll_to = None;
                response.scroll_to_me(Some(egui::Align::Center));
            }
            if response.clicked() {
                response.request_focus();
                if entry.is_dir {
                    if open {
                        self.expanded.remove(&entry.path);
                    } else {
                        self.expanded.insert(entry.path.clone());
                    }
                } else {
                    *clicked = Some(entry.path.clone());
                }
            }
            if response.has_focus() {
                self.shortcuts(ui, entry);
                // Keep typing into a file just opened by click, while the
                // Project row owns F2 and the destructive Trash shortcut.
                if !entry.is_dir
                    && self.draft.is_none()
                    && ui.input(|i| {
                        i.events.iter().any(|event| {
                            matches!(
                                event,
                                egui::Event::Text(_)
                                    | egui::Event::Paste(_)
                                    | egui::Event::Key { pressed: true, .. }
                            )
                        })
                    })
                {
                    response.surrender_focus();
                    *clicked = Some(entry.path.clone());
                }
            }
            self.status_request |= response.secondary_clicked();
            response.context_menu(|ui| self.menu(ui, entry, clicked));
        }
        if open {
            if self
                .draft
                .as_ref()
                .is_some_and(|d| d.anchor == entry.path && !d.rename())
            {
                self.edit_name(ui, depth + 1);
            }
            match self.cache.get(&entry.path).cloned() {
                Some(children) => {
                    for child in &children {
                        self.node(ui, child, depth + 1, active, clicked);
                    }
                }
                None => loading_row(ui, depth + 1),
            }
        }
    }
}

fn row(
    ui: &mut Ui,
    entry: &Entry,
    depth: usize,
    open: bool,
    selected: bool,
    tint: Option<tints::Tint>,
) -> egui::Response {
    let c = theme::c();
    let width = ui.available_width().max(200.0);
    let (_, rect) = ui.allocate_space(vec2(width, theme::panel_row_height(ui)));
    // A refresh can reorder rows while a context menu is open.
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("project_row", &entry.path)),
        Sense::click(),
    );
    let painter = ui.painter();
    if selected || response.has_focus() || response.context_menu_opened() {
        painter.rect_filled(rect, CornerRadius::same(4), c.accent_fill);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(4), c.hover_bg);
    }

    widgets::tree_guides(painter, rect, rect.left() + 10.0, 14.0, depth);
    let mut x = rect.left() + 4.0 + depth as f32 * 14.0;
    let y = rect.center().y;
    if entry.is_dir {
        widgets::disclosure(painter, egui::pos2(x + 6.0, y), open, c.text_dim);
    }
    x += 14.0;
    let icon = if entry.is_dir {
        crate::file_icons::for_folder(&entry.name, open)
    } else {
        crate::file_icons::for_file(&entry.name)
    };
    crate::file_icons::paint(painter, egui::pos2(x + 7.0, y), 14.0, icon);
    x += 20.0;
    painter.text(
        egui::pos2(x, y),
        Align2::LEFT_CENTER,
        &entry.name,
        TextStyle::Body.resolve(ui.style()),
        tint.map_or(c.project_text, |t| tints::colour(t, &c)),
    );
    response
}

/// In place of a folder's entries while they're read: a spinner.
fn loading_row(ui: &mut Ui, depth: usize) {
    let width = ui.available_width().max(200.0);
    let (_, rect) = ui.allocate_space(vec2(width, theme::panel_row_height(ui)));
    let painter = ui.painter();
    widgets::tree_guides(painter, rect, rect.left() + 10.0, 14.0, depth);
    let x = rect.left() + 4.0 + depth as f32 * 14.0 + 14.0;
    let size = 12.0;
    let spot = egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), vec2(size, size));
    egui::Spinner::new()
        .size(size)
        .color(theme::c().text_dim)
        .paint_at(ui, spot);
    let response = ui.interact(rect, ui.scope_id().with(("loading", depth)), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Loading…"));
    ui.painter().text(
        egui::pos2(x + 20.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Loading…",
        TextStyle::Body.resolve(ui.style()),
        theme::c().text_dim,
    );
}

/// A folder's entries: folders first, then files, each sorted case-insensitively.
pub fn list(dir: &Path) -> Vec<Entry> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = read
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if HIDDEN.contains(&name.as_str()) {
                return None;
            }
            let path = e.path();
            // Follows symlinks, so a linked folder shows as a folder.
            let is_dir = path.is_dir();
            Some(Entry { path, name, is_dir })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the rows' guide lines are, as (x, top, bottom).
    fn guides(tree: &mut FileTree) -> Vec<(i32, i32, i32)> {
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                tree.show(ui, None);
            });
            shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
        }
        let mut lines: Vec<_> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::LineSegment { points: [a, b], .. } if a.x == b.x => {
                    Some((a.x as i32, a.y as i32, b.y as i32))
                }
                _ => None,
            })
            .collect();
        lines.sort();
        lines
    }

    #[test]
    fn open_folders_have_a_line_down_to_their_last_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("cmd/app")).unwrap();
        fs::write(root.join("cmd/app/main.go"), "").unwrap();
        fs::write(root.join("go.mod"), "").unwrap();
        let mut tree = FileTree::new(root);
        // Rows: root, cmd, go.mod. Only the root is open.
        let closed = guides(&mut tree);
        assert_eq!(closed.len(), 2);
        assert_eq!(closed[0].0, closed[1].0, "under the root's arrow");
        assert_eq!(closed[0].2, closed[1].1, "with no gap between rows");
        // Rows: root, cmd, app, main.go, go.mod.
        tree.expanded.insert(root.join("cmd"));
        tree.expanded.insert(root.join("cmd/app"));
        let open = guides(&mut tree);
        let x = open[0].0;
        let at = |i: i32| open.iter().filter(|l| l.0 == x + i * 14).count();
        assert_eq!([at(0), at(1), at(2)], [4, 2, 1]);
    }

    /// The labels the tree shows, after one frame.
    fn labels(tree: &mut FileTree, ctx: &egui::Context) -> Vec<String> {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            tree.show(ui, None);
        });
        let nodes = out
            .platform_output
            .accesskit_update
            .take()
            .map(|u| u.nodes)
            .unwrap_or_default();
        out.drop_without_applying_deltas();
        nodes
            .iter()
            .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
            .collect()
    }

    /// A slow folder (a network drive, online-only files) never holds up
    /// a frame (#48): a spinner shows until it's read, and a refresh keeps
    /// the old listing until the new one is in.
    #[test]
    fn a_slow_folder_never_holds_up_a_frame() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("main.go"), "").unwrap();
        // Each read waits until the test lets it go.
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let gate = std::sync::Mutex::new(gate);
        let lister: Lister = Arc::new(move |dir: &Path| {
            gate.lock().unwrap().recv().unwrap();
            list(dir)
        });
        let mut tree = FileTree::new(root);
        tree.set_lister(lister, Duration::ZERO);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let started = Instant::now();
        for _ in 0..5 {
            let shown = labels(&mut tree, &ctx);
            assert!(shown.iter().any(|l| l == "Loading…"), "{shown:?}");
            assert!(!shown.iter().any(|l| l == "main.go"));
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "frames kept coming"
        );
        assert!(tree.reading(root));

        open.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let mut shown = labels(&mut tree, &ctx);
        while !shown.iter().any(|l| l == "main.go") {
            assert!(Instant::now() < until, "never read: {shown:?}");
            std::thread::sleep(Duration::from_millis(10));
            shown = labels(&mut tree, &ctx);
        }
        assert!(!shown.iter().any(|l| l == "Loading…"));

        // Refresh: the old listing stays while the folder is read again.
        fs::write(root.join("new.go"), "").unwrap();
        tree.refresh();
        for _ in 0..3 {
            let shown = labels(&mut tree, &ctx);
            assert!(shown.iter().any(|l| l == "main.go"), "{shown:?}");
            assert!(!shown.iter().any(|l| l == "Loading…" || l == "new.go"));
        }
        assert!(tree.reading(root));
        open.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !labels(&mut tree, &ctx).iter().any(|l| l == "new.go") {
            assert!(Instant::now() < until, "never read again");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn lists_folders_first_and_hides_noise() {
        let dir = std::env::temp_dir().join(format!("acky-tree-test-{}", std::process::id()));
        fs::create_dir_all(dir.join("web")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join("main.go"), "").unwrap();
        fs::write(dir.join("Makefile"), "").unwrap();
        fs::write(dir.join(".DS_Store"), "").unwrap();
        let names: Vec<_> = list(&dir).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["web", "main.go", "Makefile"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
