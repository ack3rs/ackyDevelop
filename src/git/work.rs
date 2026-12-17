//! Commit, push and update (#15): the working-tree side of the repository.
//!
//! - **Status** (`git status --porcelain=v1 -z`): what changed, and whether
//!   each change is staged, unstaged, untracked or in conflict.
//! - **Commit** commits exactly the ticked files as they are on disk
//!   (`git commit --only -- paths`), whatever is staged: other staged files
//!   stay staged, and a file with both staged and unstaged edits goes in
//!   whole (GoLand's behaviour; the issue's recorded decision). Ticked
//!   untracked files are added first and unstaged again if the commit
//!   fails, so a failed commit leaves the index as it found it.
//! - **Push** never forces unless asked, and then only with a lease.
//! - **Update** stashes local changes (with untracked files), pulls with a
//!   merge or a rebase, and restores them; on a conflict it says which files
//!   and that the changes are still in the stash.

use std::path::{Path, PathBuf};

use super::{git, text};

/// What happened to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Conflicted,
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
}

/// One changed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Absolute path (the new path for a rename).
    pub path: PathBuf,
    /// Where a renamed file was.
    pub from: Option<PathBuf>,
    pub status: Status,
    /// Some of it is staged / some of it isn't.
    pub staged: bool,
    pub unstaged: bool,
}

/// The working tree's changes, tracked first then untracked, by path.
pub fn status(top: &Path) -> Result<Vec<Change>, String> {
    status_and_ignored(top).map(|(changes, _)| changes)
}

/// The changes, and the paths git ignores (#7): absolute, an ignored
/// folder as itself (not each file in it), with no trailing slash.
pub fn status_and_ignored(top: &Path) -> Result<(Vec<Change>, Vec<PathBuf>), String> {
    let out = git(
        top,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ],
    )?;
    let mut fields = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    let mut changes = Vec::new();
    let mut ignored = Vec::new();
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        let (x, y) = (entry[0], entry[1]);
        let rel = String::from_utf8_lossy(&entry[3..]).into_owned();
        if (x, y) == (b'!', b'!') {
            ignored.push(top.join(rel.trim_end_matches('/')));
            continue;
        }
        // A rename's original path follows as the next field.
        let from = if x == b'R' || x == b'C' {
            fields.next()
        } else {
            None
        };
        let status = match (x, y) {
            (b'?', b'?') => Status::Untracked,
            (b'D', b'D') | (b'A', b'A') | (b'U', _) | (_, b'U') => Status::Conflicted,
            (b'R', _) => Status::Renamed,
            (b'A', _) => Status::Added,
            (b'D', _) | (_, b'D') => Status::Deleted,
            _ => Status::Modified,
        };
        changes.push(Change {
            path: top.join(rel),
            from: from.map(|f| top.join(String::from_utf8_lossy(f).as_ref())),
            status,
            staged: !matches!(x, b' ' | b'?'),
            unstaged: !matches!(y, b' '),
        });
    }
    changes.sort_by(|a, b| {
        (a.status == Status::Untracked)
            .cmp(&(b.status == Status::Untracked))
            .then(a.path.cmp(&b.path))
    });
    Ok((changes, ignored))
}

pub(super) fn relative(top: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(top)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .map_err(|_| format!("{} is outside the repository", path.display()))
}

/// Commit `paths` (absolute) as they are on disk, with `message`.
/// `amend` rewrites the last commit (with no paths: just its message).
pub fn commit(top: &Path, message: &str, paths: &[PathBuf], amend: bool) -> Result<String, String> {
    let rel: Vec<String> = paths
        .iter()
        .map(|p| relative(top, p))
        .collect::<Result<_, _>>()?;
    if rel.is_empty() && !amend {
        return Err("Tick at least one file to commit".to_owned());
    }
    if message.trim().is_empty() {
        return Err("Write a commit message".to_owned());
    }
    // Untracked files have to be known to git before `--only` can take
    // them; remember which, to undo on failure.
    let tracked = |p: &str| {
        git(
            top,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--error-unmatch",
                "--",
                p,
            ],
        )
        .is_ok()
    };
    let added: Vec<&String> = rel.iter().filter(|p| !tracked(p)).collect();
    if !added.is_empty() {
        let mut args = vec!["--literal-pathspecs", "add", "--"];
        args.extend(added.iter().map(|s| s.as_str()));
        git(top, &args)?;
    }
    let mut args = vec!["--literal-pathspecs", "commit", "--only", "-m", message];
    if amend {
        args.push("--amend");
    }
    args.push("--");
    args.extend(rel.iter().map(String::as_str));
    match git(top, &args) {
        Ok(out) => Ok(text(out)),
        Err(e) => {
            if !added.is_empty() {
                let mut undo = vec!["--literal-pathspecs", "reset", "-q", "--"];
                undo.extend(added.iter().map(|s| s.as_str()));
                let _ = git(top, &undo);
            }
            Err(e)
        }
    }
}

/// The remote a branch pushes to: its upstream's, else `origin`.
fn remote_of(top: &Path, branch: &str) -> String {
    git(top, &["config", &format!("branch.{branch}.remote")])
        .map(text)
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "origin".to_owned())
}

pub fn has_upstream(top: &Path, branch: &str) -> bool {
    git(
        top,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            &format!("{branch}@{{upstream}}"),
        ],
    )
    .is_ok()
}

/// Push `branch`. Rejections come back as errors; nothing is retried.
pub fn push(
    top: &Path,
    branch: &str,
    force_with_lease: bool,
    set_upstream: bool,
) -> Result<String, String> {
    let remote = remote_of(top, branch);
    let mut args = vec!["push", "--porcelain"];
    if force_with_lease {
        args.push("--force-with-lease");
    }
    if set_upstream {
        args.push("-u");
    }
    args.push(&remote);
    args.push(branch);
    git(top, &args).map(text)
}

/// The stash's top entry, if any.
pub(super) fn stash_top(top: &Path) -> Option<String> {
    git(top, &["rev-parse", "-q", "--verify", "refs/stash"])
        .ok()
        .map(text)
}

/// Files in conflict.
pub(super) fn conflicts(top: &Path) -> Vec<String> {
    git(top, &["diff", "--name-only", "--diff-filter=U"])
        .map(text)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Update Project: stash, pull (rebase or merge), restore.
pub fn update(top: &Path, rebase: bool) -> Result<String, String> {
    let dirty = !git(top, &["status", "--porcelain"]).map(text)?.is_empty();
    let before = stash_top(top);
    if dirty {
        git(
            top,
            &[
                "stash",
                "push",
                "--include-untracked",
                "-m",
                "ackyDevelop: Update Project",
            ],
        )?;
    }
    let stashed = dirty && stash_top(top) != before;
    let pulled = git(
        top,
        &[
            "pull",
            if rebase { "--rebase" } else { "--no-rebase" },
            "--no-edit",
        ],
    );
    let saved = if stashed {
        " Your local changes are saved in the stash (stash@{0}); restore them from Stash in the Commit tool once this is sorted out."
    } else {
        ""
    };
    match pulled {
        Err(e) => {
            let files = conflicts(top);
            if files.is_empty() {
                // Nothing changed (no upstream, offline…): put the changes back.
                if stashed {
                    let _ = git(top, &["stash", "pop", "--index"]);
                }
                Err(e)
            } else {
                Err(format!(
                    "The update stopped with conflicts in {}. In the Commit tool, choose Resolve… for each file under Merge Conflicts, then Continue {}, or Abort to go back.{saved}\n{e}",
                    files.join(", "),
                    if rebase { "rebase" } else { "merge" }
                ))
            }
        }
        Ok(out) => {
            if stashed && let Err(e) = git(top, &["stash", "pop", "--index"]) {
                let files = conflicts(top);
                return Err(format!(
                    "Updated, but your local changes conflicted when restored{}. They're still in the stash (stash@{{0}}).\n{e}",
                    if files.is_empty() {
                        String::new()
                    } else {
                        format!(" in {}", files.join(", "))
                    }
                ));
            }
            let out = text(out);
            Ok(if out.is_empty() {
                "Already up to date.".to_owned()
            } else {
                out
            })
        }
    }
}

/// A commit waiting to be pushed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutCommit {
    pub short: String,
    pub subject: String,
    pub author: String,
    pub when: String,
    /// (status letter, path) for each file.
    pub files: Vec<(String, String)>,
}

/// What a push would send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    pub branch: String,
    pub remote: String,
    /// The upstream (`origin/main`), or None for a branch never pushed.
    pub upstream: Option<String>,
    pub commits: Vec<OutCommit>,
}

/// The commits `branch` would push: those not on its upstream, or not on
/// any remote for a new branch.
pub fn outgoing(top: &Path, branch: &str) -> Result<Outgoing, String> {
    let upstream = git(
        top,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            &format!("{branch}@{{upstream}}"),
        ],
    )
    .ok()
    .map(text);
    let range = match &upstream {
        Some(up) => vec![format!("{up}..{branch}")],
        None => vec![branch.to_owned(), "--not".into(), "--remotes".into()],
    };
    let mut args: Vec<&str> = vec![
        "log",
        "--format=%x1e%h%x1f%an%x1f%ar%x1f%s",
        "--name-status",
        "--no-renames",
    ];
    args.extend(range.iter().map(String::as_str));
    let out = text(git(top, &args)?);
    let commits = out
        .split('\u{1e}')
        .filter(|r| !r.trim().is_empty())
        .filter_map(|record| {
            let mut lines = record.lines();
            let head: Vec<&str> = lines.next()?.split('\u{1f}').collect();
            let [short, author, when, subject] = head[..] else {
                return None;
            };
            let files = lines
                .filter_map(|l| {
                    let (s, p) = l.split_once('\t')?;
                    Some((s.to_owned(), p.to_owned()))
                })
                .collect();
            Some(OutCommit {
                short: short.into(),
                subject: subject.into(),
                author: author.into(),
                when: when.into(),
                files,
            })
        })
        .collect();
    Ok(Outgoing {
        branch: branch.to_owned(),
        remote: remote_of(top, branch),
        upstream,
        commits,
    })
}

/// What the current branch would push (the Push dialog: the branch is
/// read now, so a checkout made a moment ago counts).
pub fn outgoing_current(top: &Path) -> Result<Outgoing, String> {
    let branch = git(top, &["symbolic-ref", "--short", "-q", "HEAD"])
        .map(text)
        .ok()
        .filter(|b| !b.is_empty())
        .ok_or("HEAD isn't on a branch (detached): nothing to push")?;
    outgoing(top, &branch)
}

/// The last commit's message (for Amend).
pub fn last_message(top: &Path) -> Result<String, String> {
    git(top, &["log", "-1", "--format=%B"]).map(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;

    fn show(top: &Path, args: &[&str]) -> String {
        text(git(top, args).unwrap())
    }

    /// A repository with a bare remote and a second clone of it.
    fn with_remote(
        name: &str,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        tempfile::TempDir,
        PathBuf,
        tempfile::TempDir,
    ) {
        let dir = repo(name);
        let top = dir.path().canonicalize().unwrap();
        let remote = tempfile::tempdir().unwrap();
        git_isolated(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        git_isolated(
            &top,
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        git_isolated(&top, &["push", "-q", "-u", "origin", "main"]);
        let other = tempfile::tempdir().unwrap();
        let clone = other.path().join("clone");
        git_isolated(
            other.path(),
            &["clone", "-q", remote.path().to_str().unwrap(), "clone"],
        );
        (dir, top, remote, clone, other)
    }

    #[test]
    fn ignored_paths_come_back_apart_from_the_changes() {
        let dir = repo("acky-ignored-");
        let top = dir.path().canonicalize().unwrap();
        fs::write(top.join(".gitignore"), "target/\n*.log\n").unwrap();
        git_isolated(&top, &["add", ".gitignore"]);
        git_isolated(&top, &["commit", "-qm", "ignore"]);
        fs::create_dir_all(top.join("target/debug")).unwrap();
        fs::write(top.join("target/debug/app"), "x").unwrap();
        fs::write(top.join("run log.log"), "x").unwrap();
        fs::write(top.join("new.go"), "x").unwrap();
        let (changes, mut ignored) = status_and_ignored(&top).unwrap();
        ignored.sort();
        assert_eq!(ignored, [top.join("run log.log"), top.join("target")]);
        let paths: Vec<_> = changes.iter().map(|c| c.path.clone()).collect();
        assert_eq!(paths, [top.join("new.go")], "ignored files aren't changes");
    }

    #[test]
    fn status_reads_staged_unstaged_untracked_and_renames() {
        let dir = repo("acky-status-");
        let top = dir.path().canonicalize().unwrap();
        fs::write(top.join("a.txt"), "a\n").unwrap();
        fs::write(top.join("b.txt"), "b\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "ab"]);
        fs::write(top.join("a.txt"), "a2\n").unwrap();
        git_isolated(&top, &["add", "a.txt"]);
        fs::write(top.join("a.txt"), "a3\n").unwrap();
        git_isolated(&top, &["mv", "b.txt", "c.txt"]);
        fs::remove_file(top.join("main.go")).unwrap();
        fs::create_dir(top.join("new")).unwrap();
        fs::write(top.join("new/x.go"), "x\n").unwrap();
        let s: Vec<(String, Status, bool, bool)> = status(&top)
            .unwrap()
            .into_iter()
            .map(|c| {
                (
                    c.path
                        .strip_prefix(&top)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    c.status,
                    c.staged,
                    c.unstaged,
                )
            })
            .collect();
        assert_eq!(
            s,
            [
                ("a.txt".into(), Status::Modified, true, true),
                ("c.txt".into(), Status::Renamed, true, false),
                ("main.go".into(), Status::Deleted, false, true),
                ("new/x.go".into(), Status::Untracked, false, true),
            ]
        );
    }

    #[test]
    fn commit_takes_only_the_ticked_files() {
        let dir = repo("acky-commit-");
        let top = dir.path().canonicalize().unwrap();
        fs::write(top.join("a.txt"), "a\n").unwrap();
        fs::write(top.join("b.txt"), "b\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "ab"]);
        // A staged outside the app, B edited, C untracked; tick only B.
        fs::write(top.join("a.txt"), "a changed\n").unwrap();
        git_isolated(&top, &["add", "a.txt"]);
        fs::write(top.join("b.txt"), "b changed\n").unwrap();
        fs::write(top.join("c.txt"), "c\n").unwrap();
        commit(&top, "Change B", &[top.join("b.txt")], false).unwrap();
        assert_eq!(
            show(&top, &["show", "--name-only", "--format=", "HEAD"]),
            "b.txt"
        );
        assert_eq!(
            show(&top, &["diff", "--cached", "--name-only"]),
            "a.txt",
            "A still staged"
        );
        assert_eq!(
            show(&top, &["ls-files", "--others"]),
            "c.txt",
            "C still untracked"
        );
        // A ticked untracked file goes in too.
        commit(&top, "Add C", &[top.join("c.txt")], false).unwrap();
        assert_eq!(
            show(&top, &["show", "--name-only", "--format=", "HEAD"]),
            "c.txt"
        );
        // Amend with no files rewrites only the message.
        commit(&top, "Add the C file", &[], true).unwrap();
        assert_eq!(last_message(&top).unwrap(), "Add the C file");
        assert_eq!(show(&top, &["diff", "--cached", "--name-only"]), "a.txt");
    }

    #[test]
    fn a_rejected_commit_changes_nothing() {
        let dir = repo("acky-hook-");
        let top = dir.path().canonicalize().unwrap();
        let hook = top.join(".git/hooks/pre-commit");
        fs::write(
            &hook,
            "#!/bin/sh\necho 'commit blocked by hook' >&2\nexit 1\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(top.join("new.txt"), "n\n").unwrap();
        let head = show(&top, &["rev-parse", "HEAD"]);
        let err = commit(&top, "Nope", &[top.join("new.txt")], false).unwrap_err();
        assert!(err.contains("commit blocked by hook"), "{err}");
        assert_eq!(show(&top, &["rev-parse", "HEAD"]), head);
        assert_eq!(
            show(&top, &["ls-files", "--others"]),
            "new.txt",
            "unstaged again"
        );
    }

    #[test]
    fn push_reports_rejections_and_new_branches_need_an_upstream() {
        let (_d, top, _r, clone, _o) = with_remote("acky-push-");
        // Ahead by one: outgoing shows it with its files.
        fs::write(top.join("main.go"), "package main // local\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "Local change"]);
        let out = outgoing(&top, "main").unwrap();
        assert_eq!(out.upstream.as_deref(), Some("origin/main"));
        assert_eq!(out.commits.len(), 1);
        assert_eq!(out.commits[0].subject, "Local change");
        assert_eq!(
            out.commits[0].files,
            [("M".to_owned(), "main.go".to_owned())]
        );
        // Someone else pushed first: rejected, not forced.
        fs::write(clone.join("other.txt"), "o\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "Theirs"]);
        git_isolated(&clone, &["push", "-q"]);
        let err = push(&top, "main", false, false).unwrap_err();
        assert!(err.contains("rejected"), "{err}");
        assert_eq!(
            outgoing(&top, "main").unwrap().commits.len(),
            1,
            "still outgoing"
        );
        // A new branch has no upstream until pushed with one.
        git_isolated(&top, &["switch", "-q", "-c", "feat"]);
        assert!(!has_upstream(&top, "feat"));
        let new = outgoing(&top, "feat").unwrap();
        assert!(new.upstream.is_none());
        assert_eq!(new.commits.len(), 1, "not on any remote");
        push(&top, "feat", false, true).unwrap();
        assert!(has_upstream(&top, "feat"));
        assert!(outgoing(&top, "feat").unwrap().commits.is_empty());
    }

    #[test]
    fn update_restores_local_edits_and_keeps_older_stashes() {
        for rebase in [false, true] {
            let (_d, top, _r, clone, _o) = with_remote("acky-update-");
            // Upstream moves on.
            fs::write(clone.join("theirs.txt"), "t\n").unwrap();
            git_isolated(&clone, &["add", "."]);
            git_isolated(&clone, &["commit", "-qm", "Theirs"]);
            git_isolated(&clone, &["push", "-q"]);
            // An older stash, then local edits (tracked and untracked).
            fs::write(top.join("main.go"), "package main // stashed long ago\n").unwrap();
            git_isolated(&top, &["stash", "-q"]);
            fs::write(top.join("main.go"), "package main // my edit\n").unwrap();
            fs::write(top.join("scratch.txt"), "s\n").unwrap();
            update(&top, rebase).unwrap();
            assert!(top.join("theirs.txt").exists(), "pulled (rebase: {rebase})");
            assert!(
                fs::read_to_string(top.join("main.go"))
                    .unwrap()
                    .contains("my edit")
            );
            assert!(top.join("scratch.txt").exists());
            assert_eq!(
                show(&top, &["stash", "list"]).lines().count(),
                1,
                "older stash kept"
            );
        }
    }

    #[test]
    fn an_update_conflict_names_the_files_and_keeps_the_changes() {
        let (_d, top, _r, clone, _o) = with_remote("acky-conflict-");
        fs::write(clone.join("main.go"), "package main // theirs\n").unwrap();
        git_isolated(&clone, &["commit", "-qam", "Theirs"]);
        git_isolated(&clone, &["push", "-q"]);
        fs::write(top.join("main.go"), "package main // mine, committed\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "Mine"]);
        fs::write(top.join("notes.txt"), "uncommitted\n").unwrap();
        let err = update(&top, false).unwrap_err();
        assert!(err.contains("conflicts in main.go"), "{err}");
        // Where to sort it out, in the Commit tool's words.
        for words in ["Merge Conflicts", "Resolve…", "Continue merge", "Abort"] {
            assert!(err.contains(words), "{words}: {err}");
        }
        assert!(err.contains("stash@{0}"), "{err}");
        assert_eq!(show(&top, &["stash", "list"]).lines().count(), 1);
    }
}
