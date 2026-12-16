//! Stashes (#65): list, make, apply and drop them.
//!
//! A stash is known by its commit, not its place in the list: `stash@{1}`
//! is a different one as soon as another is made. Applying never touches
//! the stash, so after a conflict it's still there.

use std::collections::HashSet;
use std::path::Path;

use super::{conflict, git, text, work};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    pub hash: String,
    /// The commit it was made on.
    pub parent: String,
    /// The commit holding its unversioned files, if it has any.
    pub untracked: Option<String>,
    pub branch: String,
    /// None if it was made without one.
    pub message: Option<String>,
    /// "2 hours ago".
    pub when: String,
}

/// A file in a stash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// `M`, `A`, `D`, or `?` for an unversioned one.
    pub status: char,
    /// Relative to the repository.
    pub path: String,
}

/// The repository's stashes, newest first.
pub fn list(top: &Path) -> Result<Vec<Stash>, String> {
    let format = "--format=%H%x1f%P%x1f%cr%x1f%gs%x1e";
    let out = text(git(top, &["stash", "list", format])?);
    let stashes = out.split('\u{1e}').filter_map(|record| {
        let f: Vec<&str> = record.trim_start().splitn(4, '\u{1f}').collect();
        let [hash, parents, when, subject] = f[..] else {
            return None;
        };
        let mut parents = parents.split(' ').map(str::to_owned);
        // "On main: message", or "WIP on main: abc1234 Last commit".
        let (on, rest) = subject.split_once(": ").unwrap_or((subject, ""));
        let (branch, message) = match on.strip_prefix("WIP on ") {
            Some(branch) => (branch, None),
            None => (on.strip_prefix("On ").unwrap_or(on), Some(rest.trim())),
        };
        Some(Stash {
            hash: hash.to_owned(),
            parent: parents.next()?,
            // The second is the staged changes.
            untracked: parents.nth(1),
            branch: branch.to_owned(),
            message: message.filter(|m| !m.is_empty()).map(str::to_owned),
            when: when.to_owned(),
        })
    });
    Ok(stashes.collect())
}

/// What's in a stash: changes by path, then unversioned files.
pub fn files(top: &Path, stash: &Stash) -> Result<Vec<File>, String> {
    let args = [
        "diff",
        "--no-ext-diff",
        "--name-status",
        "--no-renames",
        "-z",
        &stash.parent,
        &stash.hash,
        "--",
    ];
    let out = git(top, &args)?;
    let mut fields = out.split(|b| *b == 0).map(String::from_utf8_lossy);
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        files.push(File {
            status: status.chars().next().unwrap_or('M'),
            path: path.into_owned(),
        });
    }
    let new = untracked(top, stash)?;
    files.extend(new.into_iter().map(|path| File { status: '?', path }));
    Ok(files)
}

fn untracked(top: &Path, stash: &Stash) -> Result<Vec<String>, String> {
    let Some(commit) = &stash.untracked else {
        return Ok(Vec::new());
    };
    let args = ["ls-tree", "-r", "--name-only", "--full-tree", "-z", commit];
    let out = git(top, &args)?;
    let names = out.split(|b| *b == 0).filter(|n| !n.is_empty());
    Ok(names
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect())
}

/// Stashing resets the working tree, which would end a merge or rebase.
fn refuse_mid_operation(top: &Path) -> Result<(), String> {
    match conflict::operation(top) {
        Some(op) => Err(format!(
            "A {} is in progress. Finish or abort it first.",
            op.name()
        )),
        None => Ok(()),
    }
}

/// Stash every change, staged or not.
pub fn save(top: &Path, message: &str, untracked: bool) -> Result<String, String> {
    refuse_mid_operation(top)?;
    let before = work::stash_top(top);
    let mut args = vec!["stash", "push"];
    if untracked {
        args.push("--include-untracked");
    }
    let message = message.trim();
    if !message.is_empty() {
        args.extend(["-m", message]);
    }
    git(top, &args)?;
    // Git calls this a success.
    if work::stash_top(top) == before {
        return Err("There was nothing to stash.".into());
    }
    Ok(String::new())
}

/// Where a stash is in the list now, and the stash.
fn find(top: &Path, hash: &str) -> Result<(String, Stash), String> {
    let stashes = list(top)?.into_iter().enumerate();
    stashes
        .map(|(i, s)| (format!("stash@{{{i}}}"), s))
        .find(|(_, s)| s.hash == hash)
        .ok_or_else(|| "That stash no longer exists.".into())
}

/// Put a stash's changes back; with `pop`, then delete it. If there are
/// conflicts it's kept.
pub fn apply(top: &Path, hash: &str, pop: bool) -> Result<String, String> {
    refuse_mid_operation(top)?;
    let (_, stash) = find(top, hash)?;
    // Git would refuse these too, but only after putting some of it back.
    let edited: HashSet<_> = work::status(top)?
        .into_iter()
        .flat_map(|c| [Some(c.path), c.from])
        .flatten()
        .collect();
    let in_the_way: Vec<String> = files(top, &stash)?
        .into_iter()
        .filter(|f| {
            let path = top.join(&f.path);
            let new = matches!(f.status, 'A' | '?');
            edited.contains(&path) || new && path.symlink_metadata().is_ok()
        })
        .map(|f| f.path)
        .collect();
    if !in_the_way.is_empty() {
        return Err(format!(
            "Nothing was applied, because it would overwrite your changes to {}. Commit, stash or move them first.",
            in_the_way.join(", ")
        ));
    }
    let mut done = git(top, &["stash", "apply", "--index", hash]);
    // What was staged can't be staged again: put it all back unstaged.
    if done.as_ref().is_err_and(|e| e.contains("without --index")) {
        done = git(top, &["stash", "apply", hash]);
    }
    if let Err(e) = done {
        let files = work::conflicts(top);
        if files.is_empty() {
            return Err(e);
        }
        return Err(format!(
            "There are conflicts in {}. In the Commit tool, choose Resolve… for each file under Merge Conflicts. The stash is kept: drop it when you're done.",
            files.join(", ")
        ));
    }
    if pop {
        drop(top, hash)?;
    }
    Ok(String::new())
}

/// Delete a stash.
pub fn drop(top: &Path, hash: &str) -> Result<String, String> {
    let (place, _) = find(top, hash)?;
    git(top, &["stash", "drop", "-q", &place]).map(|_| String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;
    use std::path::PathBuf;

    const MAIN: &str = "package main\n\nfunc main() {\n}\n";

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = repo("acky-stash-");
        let top = dir.path().canonicalize().unwrap();
        fs::write(top.join("b.go"), "b\n").unwrap();
        fs::write(top.join("gone.go"), "gone\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "second"]);
        (dir, top)
    }

    fn read(top: &Path, file: &str) -> String {
        fs::read_to_string(top.join(file)).unwrap()
    }

    fn status(top: &Path) -> String {
        text(git(top, &["status", "--porcelain"]).unwrap())
    }

    #[test]
    fn stashes_are_listed_with_their_files_and_come_back() {
        let (_dir, top) = project();
        assert!(list(&top).unwrap().is_empty());
        fs::write(top.join("main.go"), "staged\n").unwrap();
        git_isolated(&top, &["add", "main.go"]);
        fs::write(top.join("b.go"), "edited\n").unwrap();
        fs::remove_file(top.join("gone.go")).unwrap();
        fs::write(top.join("né w.go"), "new\n").unwrap();
        let before = status(&top);
        save(&top, "  On it: half done ", true).unwrap();
        assert_eq!(status(&top), "");
        fs::write(top.join("b.go"), "later\n").unwrap();
        save(&top, "", false).unwrap();

        let stashes = list(&top).unwrap();
        let shown: Vec<_> = stashes
            .iter()
            .map(|s| (s.branch.as_str(), s.message.as_deref()))
            .collect();
        assert_eq!(shown, [("main", None), ("main", Some("On it: half done"))]);
        let old = &stashes[1];
        let files = |s| -> Vec<(char, String)> {
            let files = files(&top, s).unwrap();
            files.into_iter().map(|f| (f.status, f.path)).collect()
        };
        let file = |s: char, p: &str| (s, p.to_owned());
        assert_eq!(
            files(old),
            [
                file('M', "b.go"),
                file('D', "gone.go"),
                file('M', "main.go"),
                file('?', "né w.go")
            ]
        );
        assert_eq!(files(&stashes[0]), [file('M', "b.go")]);

        // Applying the older one: everything as it was, staged or not.
        apply(&top, &old.hash, false).unwrap();
        assert_eq!(status(&top), before);
        assert_eq!(list(&top).unwrap().len(), 2, "still there");
        // Popping takes only that one off the list.
        git_isolated(&top, &["reset", "-q", "--hard"]);
        fs::remove_file(top.join("né w.go")).unwrap();
        apply(&top, &old.hash, true).unwrap();
        let left = list(&top).unwrap();
        assert_eq!((left.len(), &left[0].hash), (1, &stashes[0].hash));
        drop(&top, &stashes[0].hash).unwrap();
        assert!(list(&top).unwrap().is_empty());
        let e = drop(&top, &stashes[0].hash).unwrap_err();
        assert!(e.contains("no longer"), "{e}");
    }

    #[test]
    fn unversioned_files_are_left_unless_asked_for_and_nothing_is_an_error() {
        let (_dir, top) = project();
        fs::write(top.join("new.go"), "new\n").unwrap();
        let e = save(&top, "", false).unwrap_err();
        assert!(e.contains("nothing to stash"), "{e}");
        fs::write(top.join("main.go"), "edited\n").unwrap();
        save(&top, "", false).unwrap();
        assert_eq!(status(&top), "?? new.go");
        assert_eq!(read(&top, "main.go"), MAIN);
    }

    #[test]
    fn conflicts_keep_the_stash_and_name_the_files() {
        let (_dir, top) = project();
        fs::write(top.join("b.go"), "stashed\n").unwrap();
        save(&top, "", false).unwrap();
        fs::write(top.join("b.go"), "committed\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "third"]);
        let hash = list(&top).unwrap()[0].hash.clone();
        let e = apply(&top, &hash, true).unwrap_err();
        assert!(e.contains("b.go") && e.contains("Resolve"), "{e}");
        assert_eq!(list(&top).unwrap().len(), 1, "not deleted");
        assert!(read(&top, "b.go").contains("<<<<<<<"));
    }

    #[test]
    fn it_never_half_applies_or_overwrites() {
        let (_dir, top) = project();
        fs::write(top.join("main.go"), "stashed\n").unwrap();
        fs::write(top.join("new.go"), "stashed\n").unwrap();
        save(&top, "", true).unwrap();
        let hash = list(&top).unwrap()[0].hash.clone();
        // An unversioned file has taken its place.
        fs::write(top.join("new.go"), "mine\n").unwrap();
        let e = apply(&top, &hash, true).unwrap_err();
        assert!(e.contains("new.go"), "{e}");
        assert_eq!(read(&top, "main.go"), MAIN, "nothing applied");
        assert_eq!(read(&top, "new.go"), "mine\n");
        fs::remove_file(top.join("new.go")).unwrap();
        // Local edits to the same file.
        fs::write(top.join("main.go"), "mine\n").unwrap();
        assert!(apply(&top, &hash, true).is_err());
        assert_eq!(read(&top, "main.go"), "mine\n");
        assert!(!top.join("new.go").exists(), "nothing applied");
        assert_eq!(list(&top).unwrap().len(), 1);
    }

    #[test]
    fn a_merge_in_progress_is_not_thrown_away() {
        let (_dir, top) = project();
        git_isolated(&top, &["switch", "-qc", "other"]);
        fs::write(top.join("b.go"), "theirs\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "theirs"]);
        git_isolated(&top, &["switch", "-q", "main"]);
        git_isolated(&top, &["merge", "-q", "--no-ff", "--no-commit", "other"]);
        let e = save(&top, "", true).unwrap_err();
        assert!(e.contains("merge"), "{e}");
        assert_eq!(conflict::operation(&top), Some(conflict::Operation::Merge));
    }
}
