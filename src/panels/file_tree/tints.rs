//! The Git colour of a project tree path (#7): a changed file takes its
//! status's colour (the Commit panel's), a folder with changes inside takes
//! the modified colour (or conflicted, when every change in it is), and
//! ignored paths and what's in them are dimmed. A change beats ignored.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::Color32;

use crate::git::work::{Change, Status};
use crate::theme;

/// How a path is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Status(Status),
    Ignored,
}

/// The tree's colours, built from one Git listing.
#[derive(Default)]
pub struct Tints {
    files: HashMap<PathBuf, Status>,
    /// Folders with a change inside, and whether every one is a conflict.
    folders: HashMap<PathBuf, bool>,
    /// Looked up for a path and each folder above it (up to `root`), so a
    /// row costs its depth, however many paths git ignores.
    ignored: HashSet<PathBuf>,
    root: PathBuf,
}

impl Tints {
    /// `root` is the project folder: folders above it aren't coloured.
    pub fn new(root: &Path, changes: &[Change], ignored: &[PathBuf]) -> Self {
        // Git names paths from its resolved top folder (/private/var/… on
        // macOS); the tree from the project's path as opened (/var/…).
        let resolved = root.canonicalize().ok().filter(|r| r != root);
        let local = |p: &Path| match &resolved {
            Some(r) => p
                .strip_prefix(r)
                .map_or_else(|_| p.to_path_buf(), |rel| root.join(rel)),
            None => p.to_path_buf(),
        };
        let mut files = HashMap::new();
        let mut folders: HashMap<PathBuf, bool> = HashMap::new();
        for change in changes {
            let path = local(&change.path);
            files.insert(path.clone(), change.status);
            let conflict = change.status == Status::Conflicted;
            for folder in path.ancestors().skip(1) {
                if !folder.starts_with(root) {
                    break;
                }
                let all = folders.entry(folder.to_path_buf()).or_insert(true);
                *all &= conflict;
            }
        }
        Self {
            files,
            folders,
            ignored: ignored.iter().map(|p| local(p)).collect(),
            root: root.to_path_buf(),
        }
    }

    pub fn tint(&self, path: &Path, is_dir: bool) -> Option<Tint> {
        let changed = if is_dir {
            self.folders.get(path).map(|all_conflicts| {
                if *all_conflicts {
                    Status::Conflicted
                } else {
                    Status::Modified
                }
            })
        } else {
            self.files.get(path).copied()
        };
        changed.map(Tint::Status).or_else(|| {
            path.ancestors()
                .take_while(|p| p.starts_with(&self.root))
                .any(|p| self.ignored.contains(p))
                .then_some(Tint::Ignored)
        })
    }
}

/// A tint's colour.
pub fn colour(tint: Tint, c: &theme::Colours) -> Color32 {
    match tint {
        Tint::Status(s) => crate::panels::commit::status_colour(s, c),
        // The tree's text is already text_dim; ignored is dimmer still.
        Tint::Ignored => c.text_dim.gamma_multiply(0.55),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::work::{Change, Status};
    use std::path::{Path, PathBuf};

    fn change(path: &str, status: Status) -> Change {
        Change {
            path: PathBuf::from(path),
            from: None,
            status,
            staged: false,
            unstaged: false,
        }
    }

    fn tints(changes: &[Change], ignored: &[&str]) -> Tints {
        let ignored: Vec<PathBuf> = ignored.iter().map(PathBuf::from).collect();
        Tints::new(Path::new("/p"), changes, &ignored)
    }

    fn at(t: &Tints, path: &str, is_dir: bool) -> Option<Tint> {
        t.tint(Path::new(path), is_dir)
    }

    #[test]
    fn a_changed_file_takes_its_status() {
        let t = tints(&[change("/p/a.go", Status::Modified)], &[]);
        assert_eq!(
            at(&t, "/p/a.go", false),
            Some(Tint::Status(Status::Modified))
        );
        assert_eq!(at(&t, "/p/b.go", false), None);
    }

    #[test]
    fn a_folder_with_changes_inside_is_modified() {
        let t = tints(&[change("/p/src/x/y.go", Status::Untracked)], &[]);
        assert_eq!(at(&t, "/p/src", true), Some(Tint::Status(Status::Modified)));
        assert_eq!(
            at(&t, "/p/src/x", true),
            Some(Tint::Status(Status::Modified))
        );
        assert_eq!(at(&t, "/p/other", true), None);
        assert_eq!(at(&t, "/", true), None, "nothing above the project");
    }

    #[test]
    fn a_folder_with_only_conflicts_inside_is_conflicted() {
        let t = tints(&[change("/p/c/z.go", Status::Conflicted)], &[]);
        assert_eq!(at(&t, "/p/c", true), Some(Tint::Status(Status::Conflicted)));
    }

    #[test]
    fn ignored_paths_and_their_contents_are_dimmed() {
        let t = tints(&[], &["/p/target"]);
        assert_eq!(at(&t, "/p/target", true), Some(Tint::Ignored));
        assert_eq!(at(&t, "/p/target/debug/app", false), Some(Tint::Ignored));
        assert_eq!(
            at(&t, "/p/targets.go", false),
            None,
            "by path, not by prefix"
        );
    }

    #[test]
    fn a_change_beats_ignored() {
        let t = tints(
            &[change("/p/target/keep.go", Status::Added)],
            &["/p/target"],
        );
        assert_eq!(
            at(&t, "/p/target/keep.go", false),
            Some(Tint::Status(Status::Added))
        );
    }

    #[test]
    fn git_paths_match_a_project_opened_through_a_link() {
        // Git names the resolved folder; the tree, the path as opened.
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(real.join("src")).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let resolved = real.canonicalize().unwrap();
        let t = Tints::new(
            &link,
            &[Change {
                path: resolved.join("src/a.go"),
                from: None,
                status: Status::Modified,
                staged: false,
                unstaged: true,
            }],
            &[resolved.join("target")],
        );
        assert_eq!(
            t.tint(&link.join("src/a.go"), false),
            Some(Tint::Status(Status::Modified))
        );
        assert_eq!(
            t.tint(&link.join("src"), true),
            Some(Tint::Status(Status::Modified))
        );
        assert_eq!(t.tint(&link.join("target"), true), Some(Tint::Ignored));
    }

    #[test]
    fn deleted_files_still_mark_their_folder() {
        let t = tints(&[change("/p/d/gone.go", Status::Deleted)], &[]);
        assert_eq!(at(&t, "/p/d", true), Some(Tint::Status(Status::Modified)));
    }
}
