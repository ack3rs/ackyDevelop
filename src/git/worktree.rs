//! Worktrees (#17): more than one checkout of the repository, each in its
//! own folder on its own branch. List, add, remove (never the main one;
//! uncommitted work needs confirming), and open one in a new window.

use std::path::{Path, PathBuf};

use super::{git, text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// The branch checked out, or None when detached.
    pub branch: Option<String>,
    pub head: String,
    /// The main worktree (the repository's own folder): never removed.
    pub main: bool,
    pub locked: bool,
    /// Its folder is gone; `git worktree prune` would forget it.
    pub prunable: bool,
}

pub fn list(top: &Path) -> Result<Vec<Worktree>, String> {
    let out = text(git(top, &["worktree", "list", "--porcelain"])?);
    let mut list: Vec<Worktree> = Vec::new();
    for block in out.split("\n\n").filter(|b| !b.trim().is_empty()) {
        let mut w = Worktree {
            path: PathBuf::new(),
            branch: None,
            head: String::new(),
            main: list.is_empty(),
            locked: false,
            prunable: false,
        };
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                w.path = PathBuf::from(p);
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                w.head = h.chars().take(8).collect();
            } else if let Some(b) = line.strip_prefix("branch ") {
                w.branch = Some(b.trim_start_matches("refs/heads/").to_owned());
            } else if line.starts_with("locked") {
                w.locked = true;
            } else if line.starts_with("prunable") {
                w.prunable = true;
            }
        }
        list.push(w);
    }
    Ok(list)
}

/// Where a new worktree for `branch` goes by default: beside the
/// repository, `<repo>-<branch>` (slashes become dashes).
pub fn default_path(top: &Path, branch: &str) -> PathBuf {
    let name = top
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let branch = branch.replace(['/', '\\', ' '], "-");
    top.parent().unwrap_or(top).join(format!("{name}-{branch}"))
}

/// Add a worktree at `path` on `branch` (`new`: create the branch from
/// HEAD first).
pub fn add(top: &Path, path: &Path, branch: &str, new: bool) -> Result<String, String> {
    let path_s = path.to_string_lossy().into_owned();
    let args: Vec<&str> = if new {
        vec!["worktree", "add", "-b", branch, &path_s]
    } else {
        vec!["worktree", "add", &path_s, branch]
    };
    git(top, &args).map(text)
}

/// Uncommitted changes (or new files) in a worktree.
pub fn dirty(path: &Path) -> bool {
    git(path, &["status", "--porcelain"]).is_ok_and(|o| !o.is_empty())
}

/// Remove a linked worktree. `force` also removes uncommitted work.
pub fn remove(top: &Path, worktree: &Worktree, force: bool) -> Result<String, String> {
    if worktree.main {
        return Err("The main worktree can't be removed".to_owned());
    }
    let path = worktree.path.to_string_lossy().into_owned();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&path);
    git(top, &args).map(text)
}

/// Open a folder in a new ackyDevelop window (a second process).
pub fn open_window(path: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open a new window: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;

    #[test]
    fn add_list_and_remove_worktrees() {
        let dir = repo("acky-wt-");
        let top = dir.path().canonicalize().unwrap();
        let path = default_path(&top, "feat/login");
        assert!(
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("-feat-login")
        );
        add(&top, &path, "feat/login", true).unwrap();
        let list = list(&top).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].main && list[0].branch.as_deref() == Some("main"));
        assert_eq!(list[1].branch.as_deref(), Some("feat/login"));
        assert_eq!(
            list[1].path.canonicalize().unwrap(),
            path.canonicalize().unwrap()
        );
        // The main one is protected.
        assert!(remove(&top, &list[0], true).is_err());
        // Uncommitted work: plain remove refuses, force removes.
        assert!(!dirty(&path));
        fs::write(path.join("wip.txt"), "w\n").unwrap();
        assert!(dirty(&path));
        let err = remove(&top, &list[1], false).unwrap_err();
        assert!(
            err.contains("untracked") || err.contains("modified"),
            "{err}"
        );
        assert!(path.join("wip.txt").exists(), "nothing lost");
        remove(&top, &list[1], true).unwrap();
        assert_eq!(super::list(&top).unwrap().len(), 1);
        assert!(!path.exists());
        // The branch is free to check out again.
        git_isolated(&top, &["switch", "-q", "feat/login"]);
    }
}
