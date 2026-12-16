//! Rollback Changes (#66): put a file or folder back as it is at HEAD.
//!
//! [`plan`] says what that would do, for the dialog to list; [`run`] does
//! it, but only if the plan still holds, so nothing is lost that wasn't
//! named. Files that aren't in HEAD are never deleted: git has no copy.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::work::relative;
use super::{conflict, git};

/// What rolling back does to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fate {
    /// Its changes are lost.
    Reverts,
    /// It was deleted (or renamed), and comes back.
    Returns,
    /// Added since HEAD: it stays on disk, but unversioned.
    Unversioned,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Absolute path.
    pub path: PathBuf,
    pub fate: Fate,
    /// The file as it was when planned.
    pub stamp: Option<(SystemTime, u64)>,
}

/// What to roll back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// A file or folder.
    pub path: PathBuf,
    /// Files in it with unsaved edits in their tabs.
    pub unsaved: Vec<PathBuf>,
}

/// What git has to say about a path that differs from HEAD.
struct Changed {
    rel: String,
    in_head: bool,
}

/// Tracked files that differ from HEAD, the two ends of a rename together.
fn changed(top: &Path) -> Result<Vec<Vec<Changed>>, String> {
    let out = git(
        top,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--renames",
            "--untracked-files=no",
            "--ignore-submodules=all",
        ],
    )?;
    let mut fields = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    let mut all = Vec::new();
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        let name = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let (x, y, rel) = (entry[0], entry[1], name(&entry[3..]));
        if matches!((x, y), (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D')) {
            return Err(format!(
                "{rel} is in conflict. Resolve it in the Commit tool first."
            ));
        }
        let moved = |c| x == c || y == c;
        let mut files = vec![Changed {
            rel,
            in_head: !(moved(b'A') || moved(b'R') || moved(b'C')),
        }];
        if moved(b'R') || moved(b'C') {
            let from = fields.next().map(name).unwrap_or_default();
            if moved(b'R') {
                files.push(Changed {
                    rel: from,
                    in_head: true,
                });
            }
        }
        all.push(files);
    }
    Ok(all)
}

/// What rolling `target` back would do, file by file: first what changes,
/// then what comes back, then what stays.
pub fn plan(top: &Path, target: &Target) -> Result<Vec<Item>, String> {
    if git(top, &["rev-parse", "-q", "--verify", "HEAD"]).is_err() {
        return Err("Nothing has been committed yet, so there's nothing to go back to.".into());
    }
    if conflict::operation(top).is_some() {
        return Err(
            "A merge, rebase, cherry-pick or revert is in progress. Finish or abort it first."
                .into(),
        );
    }
    let mut items = Vec::new();
    for files in changed(top)? {
        let inside = |f: &Changed| top.join(&f.rel).starts_with(&target.path);
        if files.iter().any(inside) {
            for f in files {
                items.push(item(top, &f)?);
            }
        }
    }
    for path in &target.unsaved {
        if !path.starts_with(&target.path) || items.iter().any(|i| i.path == *path) {
            continue;
        }
        let Ok(rel) = path.strip_prefix(top) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let args = ["--literal-pathspecs", "ls-tree", "HEAD", "--", &rel];
        if !git(top, &args)?.is_empty() {
            items.push(item(top, &Changed { rel, in_head: true })?);
        }
    }
    items.sort_by(|a, b| (a.fate, &a.path).cmp(&(b.fate, &b.path)));
    Ok(items)
}

fn item(top: &Path, file: &Changed) -> Result<Item, String> {
    let path = top.join(&file.rel);
    let meta = path.symlink_metadata().ok();
    if file.in_head {
        // Git would delete whatever has taken the file's place, or its
        // folder's, versioned or not.
        let folders = path.ancestors().skip(1).take_while(|p| *p != top);
        let taken = folders
            .filter(|p| p.symlink_metadata().is_ok_and(|m| !m.is_dir()))
            .last()
            .or_else(|| meta.as_ref().is_some_and(|m| m.is_dir()).then_some(&path));
        if let Some(by) = taken {
            let by = by.strip_prefix(top).unwrap_or(by).display();
            return Err(format!(
                "{} can't come back, because something else is now called {by}. Move that first.",
                file.rel
            ));
        }
    }
    Ok(Item {
        fate: match (file.in_head, &meta) {
            (false, _) => Fate::Unversioned,
            (true, Some(_)) => Fate::Reverts,
            (true, None) => Fate::Returns,
        },
        stamp: meta.and_then(|m| Some((m.modified().ok()?, m.len()))),
        path,
    })
}

/// Roll back exactly what was `planned`; nothing at all if that has changed.
pub fn run(top: &Path, target: &Target, planned: &[Item]) -> Result<String, String> {
    if plan(top, target)? != planned {
        return Err("The files changed since you were asked, so nothing was rolled back.".into());
    }
    let names = |keep: &dyn Fn(Fate) -> bool| -> Result<Vec<String>, String> {
        let kept = planned.iter().filter(|i| keep(i.fate));
        kept.map(|i| relative(top, &i.path)).collect()
    };
    let added = names(&|f| f == Fate::Unversioned)?;
    let at_head = names(&|f| f != Fate::Unversioned)?;
    for (names, also) in [(added, None), (at_head, Some("--worktree"))] {
        // In groups: a command line only holds so much.
        for names in names.chunks(200) {
            let mut args = vec![
                "--literal-pathspecs",
                "restore",
                "--source=HEAD",
                "--staged",
            ];
            args.extend(also);
            args.push("--");
            args.extend(names.iter().map(String::as_str));
            git(top, &args)?;
        }
    }
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;

    const MAIN: &str = "package main\n\nfunc main() {\n}\n";

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = repo("acky-rollback-");
        let top = dir.path().canonicalize().unwrap();
        fs::create_dir(top.join("sub")).unwrap();
        for f in ["sub/a.go", "sub/b.go", "sub/[c].go", "sub/c.go"] {
            fs::write(top.join(f), format!("// {f}\n")).unwrap();
        }
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "sub"]);
        (dir, top)
    }

    fn target(top: &Path, path: &str) -> Target {
        Target {
            path: top.join(path),
            unsaved: Vec::new(),
        }
    }

    fn fates(top: &Path, t: &Target) -> Vec<(String, Fate)> {
        let items = plan(top, t).unwrap();
        let rel = |p: &Path| p.strip_prefix(top).unwrap().display().to_string();
        items.iter().map(|i| (rel(&i.path), i.fate)).collect()
    }

    fn roll_back(top: &Path, t: &Target) {
        run(top, t, &plan(top, t).unwrap()).unwrap();
    }

    fn status(top: &Path) -> String {
        crate::git::text(crate::git::git(top, &["status", "--porcelain"]).unwrap())
    }

    #[test]
    fn a_folder_goes_back_to_head_and_the_rest_is_left_alone() {
        let (_dir, top) = project();
        fs::write(top.join("main.go"), "changed\n").unwrap();
        // Staged and then edited again; deleted; added; unversioned.
        fs::write(top.join("sub/a.go"), "staged\n").unwrap();
        git_isolated(&top, &["add", "."]);
        fs::write(top.join("sub/a.go"), "edited\n").unwrap();
        fs::remove_file(top.join("sub/b.go")).unwrap();
        fs::write(top.join("sub/added.go"), "added\n").unwrap();
        git_isolated(&top, &["add", "sub/added.go"]);
        fs::write(top.join("sub/new.go"), "new\n").unwrap();
        let t = target(&top, "sub");
        assert_eq!(
            fates(&top, &t),
            [
                ("sub/a.go".to_owned(), Fate::Reverts),
                ("sub/b.go".to_owned(), Fate::Returns),
                ("sub/added.go".to_owned(), Fate::Unversioned),
            ]
        );
        roll_back(&top, &t);
        let read = |f: &str| fs::read_to_string(top.join(f)).unwrap();
        assert_eq!(read("sub/a.go"), "// sub/a.go\n");
        assert_eq!(read("sub/b.go"), "// sub/b.go\n");
        assert_eq!(read("sub/added.go"), "added\n", "never deleted");
        assert_eq!(read("sub/new.go"), "new\n");
        assert_eq!(read("main.go"), "changed\n");
        assert_eq!(status(&top), "M  main.go\n?? sub/added.go\n?? sub/new.go");
    }

    #[test]
    fn names_are_taken_literally() {
        let (_dir, top) = project();
        for f in ["sub/[c].go", "sub/c.go"] {
            fs::write(top.join(f), "edited\n").unwrap();
        }
        roll_back(&top, &target(&top, "sub/[c].go"));
        assert_eq!(status(&top), " M sub/c.go", "only the one asked for");
    }

    #[test]
    fn a_staged_rename_brings_the_old_name_back_and_keeps_the_new_file() {
        let (_dir, top) = project();
        git_isolated(&top, &["mv", "main.go", "sub/moved.go"]);
        let want = [
            ("main.go".to_owned(), Fate::Returns),
            ("sub/moved.go".to_owned(), Fate::Unversioned),
        ];
        // From either end.
        assert_eq!(fates(&top, &target(&top, "main.go")), want);
        let t = target(&top, "sub/moved.go");
        assert_eq!(fates(&top, &t), want);
        roll_back(&top, &t);
        assert_eq!(fs::read_to_string(top.join("main.go")).unwrap(), MAIN);
        assert_eq!(status(&top), "?? sub/moved.go");
    }

    #[test]
    fn unsaved_edits_count_only_in_files_at_head() {
        let (_dir, top) = project();
        fs::write(top.join("new.go"), "new\n").unwrap();
        let mut t = target(&top, "");
        t.path = top.clone();
        t.unsaved = vec![top.join("main.go"), top.join("new.go")];
        assert_eq!(fates(&top, &t), [("main.go".to_owned(), Fate::Reverts)]);
        assert!(fates(&top, &target(&top, "sub")).is_empty());
    }

    #[test]
    fn nothing_is_touched_if_a_file_changed_after_asking() {
        let (_dir, top) = project();
        fs::write(top.join("main.go"), "one\n").unwrap();
        let t = target(&top, "main.go");
        let planned = plan(&top, &t).unwrap();
        fs::write(top.join("main.go"), "something else\n").unwrap();
        let e = run(&top, &t, &planned).unwrap_err();
        assert!(e.contains("changed"), "{e}");
        assert_eq!(
            fs::read_to_string(top.join("main.go")).unwrap(),
            "something else\n"
        );
    }

    #[test]
    fn it_refuses_where_it_would_delete_something_unnamed_or_spoil_a_merge() {
        let (_dir, top) = project();
        // A deleted file's name taken by a folder of unversioned files.
        fs::remove_file(top.join("main.go")).unwrap();
        fs::create_dir(top.join("main.go")).unwrap();
        fs::write(top.join("main.go/notes"), "mine\n").unwrap();
        let e = plan(&top, &target(&top, "main.go")).unwrap_err();
        assert!(e.contains("main.go"), "{e}");
        assert!(top.join("main.go/notes").is_file());
        fs::remove_dir_all(top.join("main.go")).unwrap();
        git_isolated(&top, &["checkout", "-q", "--", "."]);
        // A folder's name taken by a file.
        fs::remove_dir_all(top.join("sub")).unwrap();
        fs::write(top.join("sub"), "mine\n").unwrap();
        assert!(plan(&top, &target(&top, "sub")).is_err());
        fs::remove_file(top.join("sub")).unwrap();
        git_isolated(&top, &["checkout", "-q", "--", "."]);
        // Mid-merge.
        git_isolated(&top, &["switch", "-qc", "other"]);
        fs::write(top.join("sub/a.go"), "theirs\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "theirs"]);
        git_isolated(&top, &["switch", "-q", "main"]);
        git_isolated(&top, &["merge", "-q", "--no-ff", "--no-commit", "other"]);
        let e = plan(&top, &target(&top, "sub")).unwrap_err();
        assert!(e.contains("merge"), "{e}");
    }

    #[test]
    fn a_repository_with_no_commits_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        git_isolated(&top, &["init", "-q"]);
        fs::write(top.join("a"), "a").unwrap();
        git_isolated(&top, &["add", "."]);
        let e = plan(&top, &target(&top, "a")).unwrap_err();
        assert!(e.contains("committed"), "{e}");
    }
}
