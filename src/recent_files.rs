//! The files shown lately in a project (#64), newest first, for ⌘E. Kept in
//! `.acky/cache/recent.toml`, which git ignores.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "recent.toml";
/// The most kept.
const KEPT: usize = 50;

#[derive(Debug, Default, PartialEq)]
pub struct RecentFiles {
    root: PathBuf,
    /// Relative to the project.
    files: Vec<PathBuf>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    files: Vec<PathBuf>,
}

impl RecentFiles {
    pub fn load(root: &Path) -> Self {
        let saved = std::fs::read_to_string(crate::project_dir::cache_path(root, FILE))
            .ok()
            .and_then(|text| toml::from_str::<Saved>(&text).ok())
            .unwrap_or_default();
        Self {
            root: root.to_path_buf(),
            files: saved.files,
        }
    }

    fn save(&self) {
        let saved = Saved {
            files: self.files.clone(),
        };
        if let (Ok(file), Ok(text)) = (
            crate::project_dir::cache_file(&self.root, FILE),
            toml::to_string(&saved),
        ) {
            let _ = crate::project_dir::write_atomic(&file, &text);
        }
    }

    /// `path` is the file showing. Cheap when it was already; files outside
    /// the project aren't kept.
    pub fn showing(&mut self, path: &Path) {
        let Ok(path) = path.strip_prefix(&self.root) else {
            return;
        };
        if self.files.first().is_some_and(|f| f == path) {
            return;
        }
        self.files.retain(|f| f != path);
        self.files.insert(0, path.to_path_buf());
        self.files.truncate(KEPT);
        self.save();
    }

    /// A file or folder was renamed or moved in the Project panel.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let mut changed = false;
        for file in &mut self.files {
            if let Some(new) = crate::file_ops::relocated(&self.root.join(&*file), from, to)
                && let Ok(new) = new.strip_prefix(&self.root)
            {
                *file = new.to_path_buf();
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    /// The files to offer: those that still exist, but not `showing`.
    pub fn others(&self, showing: Option<&Path>) -> Vec<PathBuf> {
        let showing = showing.and_then(|p| p.strip_prefix(&self.root).ok());
        self.files
            .iter()
            .filter(|f| Some(f.as_path()) != showing && self.root.join(f).is_file())
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let path = dir.path().join(f);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        dir
    }

    fn shown(r: &RecentFiles, showing: Option<&str>) -> Vec<String> {
        let showing = showing.map(|s| r.root.join(s));
        let others = r.others(showing.as_deref());
        others.iter().map(|p| p.display().to_string()).collect()
    }

    #[test]
    fn newest_first_once_each_without_the_one_showing_or_missing_ones() {
        let dir = project(&["a.go", "b/c.go", "d.go"]);
        let root = dir.path();
        let mut r = RecentFiles::load(root);
        for f in ["a.go", "b/c.go", "d.go", "a.go", "a.go"] {
            r.showing(&root.join(f));
        }
        // Not the project's.
        r.showing(Path::new("/etc/hosts"));
        assert_eq!(shown(&r, Some("a.go")), ["d.go", "b/c.go"]);
        assert_eq!(shown(&r, None), ["a.go", "d.go", "b/c.go"]);
        fs::remove_file(root.join("d.go")).unwrap();
        assert_eq!(shown(&r, Some("a.go")), ["b/c.go"]);
        // Renamed with its folder.
        fs::rename(root.join("b"), root.join("z")).unwrap();
        r.moved(&root.join("b"), &root.join("z"));
        assert_eq!(shown(&r, Some("a.go")), ["z/c.go"]);
        // All of it is there next time.
        assert_eq!(RecentFiles::load(root), r);
        assert!(root.join(".acky/cache/recent.toml").is_file());
    }

    #[test]
    fn it_keeps_the_newest_and_copes_with_a_broken_file() {
        let dir = project(&[]);
        let mut r = RecentFiles::load(dir.path());
        for i in 0..KEPT + 5 {
            r.showing(&dir.path().join(format!("{i}.go")));
        }
        assert_eq!(r.files.len(), KEPT);
        assert_eq!(r.files[0], Path::new(&format!("{}.go", KEPT + 4)));
        fs::write(dir.path().join(".acky/cache/recent.toml"), "not [toml").unwrap();
        assert!(RecentFiles::load(dir.path()).files.is_empty());
    }
}
