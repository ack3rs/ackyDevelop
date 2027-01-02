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
/// Submodules whose `.git` file points at a folder that's gone (#173):
/// status can't see them (read-only calls ignore submodules), but checkout,
/// stash and update fail on them. None when all is well. Read from
/// `.gitmodules` and the `.git` files, without running git.
pub fn broken_submodules(top: &Path) -> Option<String> {
    let modules = std::fs::read_to_string(top.join(".gitmodules")).ok()?;
    let broken: Vec<&str> = modules
        .lines()
        .filter_map(|l| {
            let (key, value) = l.split_once('=')?;
            (key.trim() == "path").then(|| value.trim())
        })
        .filter(|path| {
            let dot_git = top.join(path).join(".git");
            let Ok(file) = std::fs::read_to_string(&dot_git) else {
                return false; // not checked out, or a folder of its own
            };
            let Some(dir) = file.trim().strip_prefix("gitdir:") else {
                return false;
            };
            let dir = Path::new(dir.trim());
            let dir = if dir.is_absolute() {
                dir.to_path_buf()
            } else {
                top.join(path).join(dir)
            };
            !dir.exists()
        })
        .collect();
    if broken.is_empty() {
        return None;
    }
    Some(format!(
        "The submodule{} {} {} missing its git data (the folder its .git file points at is gone), so checking out, stashing and updating will fail.\n\nRun git submodule update --init to fetch it again.",
        if broken.len() == 1 { "" } else { "s" },
        broken.join(", "),
        if broken.len() == 1 { "is" } else { "are" },
    ))
}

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

/// How much the working tree differs from HEAD (#136): text files only,
/// staged and unstaged together, untracked files counted as all added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffStat {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// An untracked file bigger than this isn't read for its lines.
const MOST_UNTRACKED_BYTES: u64 = 4 << 20;

/// The working tree's [`DiffStat`]. Binary files are left out: git marks
/// them `-` in `--numstat`, and an untracked file with a NUL byte in its
/// first 8 KiB counts as binary, as git decides it.
pub fn diff_stat(top: &Path, changes: &[Change]) -> DiffStat {
    let mut stat = DiffStat::default();
    // No commit yet: everything is new, so diff the index against nothing.
    let base = if git(top, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok() {
        "HEAD"
    } else {
        // The empty tree's id, for SHA-1 repositories.
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    };
    if let Ok(out) = git(
        top,
        &["diff", base, "--numstat", "-z", "--no-renames", "--"],
    ) {
        stat = parse_numstat(&out);
    }
    for change in changes.iter().filter(|c| c.status == Status::Untracked) {
        if let Some(lines) = text_lines(&change.path) {
            stat.files += 1;
            stat.added += lines;
        }
    }
    stat
}

/// `git diff --numstat -z`: "added\tremoved\tpath\0" per file, "-\t-" for
/// a binary one.
fn parse_numstat(out: &[u8]) -> DiffStat {
    let mut stat = DiffStat::default();
    for entry in out.split(|b| *b == 0).filter(|f| !f.is_empty()) {
        let line = String::from_utf8_lossy(entry);
        let mut parts = line.splitn(3, '\t');
        let (Some(a), Some(r)) = (parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(a), Ok(r)) = (a.parse::<usize>(), r.parse::<usize>()) else {
            continue; // binary
        };
        stat.files += 1;
        stat.added += a;
        stat.removed += r;
    }
    stat
}

/// A text file's line count, or None for a binary, huge or unreadable one.
fn text_lines(path: &Path) -> Option<usize> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MOST_UNTRACKED_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return None;
    }
    let newlines = bytes.iter().filter(|b| **b == b'\n').count();
    Some(newlines + usize::from(bytes.last().is_some_and(|b| *b != b'\n')))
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
    // A merge is committed whole, with what's ticked added (#166): git
    // refuses `--only` ("cannot do a partial commit during a merge").
    if super::conflict::operation(top) == Some(super::conflict::Operation::Merge) {
        if amend {
            return Err("Finish the merge before amending".to_owned());
        }
        if !conflicts(top).is_empty() {
            return Err("Resolve every conflict before committing the merge".to_owned());
        }
        let mut args = vec!["--literal-pathspecs", "add", "--"];
        args.extend(rel.iter().map(String::as_str));
        git(top, &args)?;
        return git(top, &["commit", "-m", message]).map(text);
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
    ready_to_push(top, branch, &remote)?;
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

/// Why `branch` can't be pushed to `remote` yet, in words (#165), rather
/// than git's "src refspec main does not match any" or "'origin' does not
/// appear to be a git repository".
fn ready_to_push(top: &Path, branch: &str, remote: &str) -> Result<(), String> {
    if git(
        top,
        &[
            "rev-parse",
            "-q",
            "--verify",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_err()
    {
        return Err(format!(
            "{branch} has no commits yet: make the first commit, then push."
        ));
    }
    let remotes = git(top, &["remote"]).map(text).unwrap_or_default();
    if remotes.is_empty() {
        return Err("This repository has no remote to push to. Add one (git remote add origin <address>) or publish it on GitHub, then push again.".into());
    }
    if !remotes.lines().any(|r| r == remote) {
        return Err(format!(
            "There's no remote called {remote} (this repository has {}).",
            remotes.lines().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

/// What to do when a push is rejected because the remote is ahead:
/// `retry` runs Update Project (merging, or rebasing if `rebase`) and
/// pushes once more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sync {
    pub retry: bool,
    pub rebase: bool,
}

/// The first line of a push that had to update first.
pub const SYNCED: &str = "Updated from the remote first.";

/// Push, and if the remote is ahead, update and push once more (never for
/// a forced push, or a first push that's setting the upstream).
pub fn push_synced(
    top: &Path,
    branch: &str,
    force_with_lease: bool,
    set_upstream: bool,
    sync: Sync,
) -> Result<String, String> {
    let first = push(top, branch, force_with_lease, set_upstream);
    let rejected = match first {
        Err(e) if sync.retry && !force_with_lease && !set_upstream && rejected_as_behind(&e) => e,
        done => return done,
    };
    if let Err(u) = update(top, sync.rebase) {
        return Err(if conflicts(top).is_empty() {
            format!("{rejected}\nUpdating first didn't work either:\n{u}")
        } else {
            format!("{u}\nYour commit is safe; push again once it's resolved.")
        });
    }
    push(top, branch, false, false).map(|p| format!("{SYNCED}\n{p}"))
}

/// Whether a push was refused only because the remote has commits we
/// don't (from `--porcelain`'s own lines, so hints being off doesn't matter).
fn rejected_as_behind(err: &str) -> bool {
    err.contains("[rejected] (fetch first)") || err.contains("[rejected] (non-fast-forward)")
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

/// Update Project: pull (rebase or merge) with git's own autostash (#163):
/// uncommitted changes are put aside and come back when the pull ends,
/// and also after Abort or Continue if it stops on conflicts. Untracked
/// files are left where they are.
pub fn update(top: &Path, rebase: bool) -> Result<String, String> {
    if let Ok(branch) = git(top, &["symbolic-ref", "--short", "-q", "HEAD"]).map(text) {
        check_upstream(top, &branch)?;
    }
    update_anyway(top, rebase)
}

/// Update Project without looking at the upstream first: after it was
/// found rewritten and the user chose how to go on (#164).
pub fn update_anyway(top: &Path, rebase: bool) -> Result<String, String> {
    let before = stash_top(top);
    let head = |top: &Path| {
        git(top, &["rev-parse", "-q", "--verify", "HEAD"])
            .map(text)
            .ok()
    };
    let head_before = head(top);
    let pulled = git(
        top,
        &[
            "pull",
            if rebase { "--rebase" } else { "--no-rebase" },
            "--autostash",
            "--no-edit",
        ],
    );
    let files = conflicts(top);
    match pulled {
        Err(e) if files.is_empty() => Err(e),
        Err(e) => Err(format!(
            "The update stopped with conflicts in {}. In the Commit tool, choose Resolve… for each file under Merge Conflicts, then Continue {op}, or Abort to go back. Either way your uncommitted changes come back afterwards.\n{e}",
            files.join(", "),
            op = if rebase { "rebase" } else { "merge" }
        )),
        // It pulled, but putting the changes back clashed with what came
        // in: git leaves conflict markers, and a copy in the stash.
        Ok(_) if !files.is_empty() => {
            let kept = stash_top(top).filter(|s| Some(s) != before.as_ref());
            Err(format!(
                "Updated, but your uncommitted changes clashed with what came in, in {}. Resolve them under Merge Conflicts in the Commit tool.{}",
                files.join(", "),
                kept.map(|h| format!(" {AUTOSTASH_KEPT} ({h}): drop it once they're resolved."))
                    .unwrap_or_default()
            ))
        }
        // What happened, in words (#170): git says little, or "Already up
        // to date" after a rebase that moved my commits.
        Ok(_) => {
            let Some(was) = head_before.filter(|h| Some(h) != head(top).as_ref()) else {
                return Ok("Already up to date.".to_owned());
            };
            let count = |range: &str| {
                git(top, &["rev-list", "--count", range])
                    .map(text)
                    .ok()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0)
            };
            let up = git(top, &["rev-parse", "--abbrev-ref", "@{upstream}"])
                .map(text)
                .unwrap_or_else(|_| "the remote".into());
            let commits = |n: usize| format!("{n} commit{}", if n == 1 { "" } else { "s" });
            let theirs = commits(count(&format!("{was}..@{{upstream}}")));
            let mine = count("@{upstream}..HEAD");
            Ok(match (mine, rebase) {
                (0, _) => format!("Brought in {theirs} from {up}."),
                (n, true) => format!(
                    "Brought in {theirs} from {up}, and put your {} on top.",
                    commits(n)
                ),
                (_, false) => format!("Brought in {theirs} from {up}, merged with yours."),
            })
        }
    }
}

/// What a Sync or update stopped for says: the upstream was rewritten
/// (force-pushed) or deleted on the remote (#164).
pub const REWRITTEN: &str = "was rewritten on the remote (force-pushed)";
pub const GONE: &str = "no longer exists on the remote";
/// After GONE, when the branch's work is all in the default branch (#173):
/// `It's merged into main.`
pub const MERGED_INTO: &str = "It's merged into ";

/// The remote's default branch (`origin/HEAD`, else a `main` or
/// `master` there or here), if `branch` is merged into it (#173): a
/// branch whose upstream was deleted after its pull request was merged.
pub fn merged_into_default(top: &Path, branch: &str) -> Option<String> {
    let remote = remote_of(top, branch);
    let head = git(
        top,
        &[
            "symbolic-ref",
            "--short",
            "-q",
            &format!("refs/remotes/{remote}/HEAD"),
        ],
    )
    .map(text)
    .ok();
    let exists = |r: &str| git(top, &["rev-parse", "-q", "--verify", r]).is_ok();
    let default = head
        .as_deref()
        .and_then(|h| h.strip_prefix(&format!("{remote}/")))
        .map(str::to_owned)
        .or_else(|| {
            ["main", "master"].into_iter().map(str::to_owned).find(|d| {
                exists(&format!("refs/remotes/{remote}/{d}")) || exists(&format!("refs/heads/{d}"))
            })
        })
        .filter(|d| d != branch)?;
    let into = [
        format!("refs/remotes/{remote}/{default}"),
        format!("refs/heads/{default}"),
    ]
    .into_iter()
    .find(|r| exists(r))?;
    git(
        top,
        &[
            "merge-base",
            "--is-ancestor",
            &format!("refs/heads/{branch}"),
            &into,
        ],
    )
    .is_ok()
    .then_some(default)
}

/// Delete `branch`, whose upstream is gone and whose work is in `onto`:
/// check out `onto`, bring it up to date, then delete (#173).
pub fn delete_merged(top: &Path, branch: &str, onto: &str, rebase: bool) -> Result<String, String> {
    let remote = remote_of(top, branch);
    let local = git(
        top,
        &["rev-parse", "-q", "--verify", &format!("refs/heads/{onto}")],
    )
    .is_ok();
    if local {
        git(top, &["switch", "--end-of-options", onto])?;
    } else {
        let upstream = format!("refs/remotes/{remote}/{onto}");
        git(
            top,
            &[
                "switch",
                "-c",
                onto,
                "--track",
                "--end-of-options",
                &upstream,
            ],
        )?;
    }
    if has_upstream(top, onto) {
        update(top, rebase).map_err(|e| {
            format!("Checked out {onto}, but couldn't update it, so {branch} wasn't deleted.\n{e}")
        })?;
    }
    git(top, &["branch", "-d", "--end-of-options", branch])
        .map_err(|e| format!("Checked out {onto}, but {branch} wasn't deleted.\n{e}"))?;
    Ok(format!(
        "Deleted {branch}, which was merged into {onto}. Now on {onto}."
    ))
}

/// Fetch `branch`'s upstream and stop before anything is merged or pushed
/// if, since we last fetched, it was deleted on the remote (a merged pull
/// request), or force-pushed to drop commits we still have (#164): a
/// plain pull would merge them back and the push would undo their fix.
fn check_upstream(top: &Path, branch: &str) -> Result<(), String> {
    let merge = git(top, &["config", &format!("branch.{branch}.merge")]).map(text);
    let Some(merge) = merge.ok().filter(|m| !m.is_empty()) else {
        return Ok(()); // never pushed: nothing to compare with
    };
    let remote = remote_of(top, branch);
    if remote == "." {
        return Ok(()); // a local branch upstream
    }
    let upstream = format!("{branch}@{{upstream}}");
    let tip = |top: &Path| {
        git(
            top,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("{upstream}^{{commit}}"),
            ],
        )
        .map(text)
        .ok()
    };
    let old = tip(top);
    git(top, &["fetch", "--prune", "--end-of-options", &remote])?;
    let shown = format!(
        "{remote}/{}",
        merge.strip_prefix("refs/heads/").unwrap_or(&merge)
    );
    let Some(new) = tip(top) else {
        let merged = merged_into_default(top, branch)
            .map(|d| format!("\n{MERGED_INTO}{d}."))
            .unwrap_or_default();
        return Err(format!(
            "{shown} {GONE}: it was deleted there (a merged pull request?). Nothing was pulled or pushed.{merged}"
        ));
    };
    let Some(old) = old.filter(|o| *o != new) else {
        return Ok(());
    };
    let is_ancestor = |a: &str, b: &str| git(top, &["merge-base", "--is-ancestor", a, b]).is_ok();
    if is_ancestor(&old, &new) || !is_ancestor(&old, "HEAD") {
        return Ok(());
    }
    let dropped = git(top, &["log", "--format=%h %s", &format!("{new}..{old}")])
        .map(text)
        .unwrap_or_default();
    if dropped.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{shown} {REWRITTEN}. These commits were taken out there, and merging would bring them back:\n{}",
        dropped.lines().take(8).collect::<Vec<_>>().join("\n")
    ))
}

/// What an update says when it kept a copy of the uncommitted changes in
/// the stash, before the copy's hash in brackets (#163).
pub const AUTOSTASH_KEPT: &str = "A copy of them is kept in the stash";

/// Sync (#144): bring in the remote's commits with Update Project (stash,
/// pull, restore), then push. A branch with no upstream has nothing to
/// bring in: it's pushed and its upstream set. Commits made before this
/// are safe whatever happens; a stop says what's left to do.
pub fn sync(top: &Path, branch: &str, rebase: bool) -> Result<String, String> {
    // Before anything: a deleted or rewritten upstream stops it (#164),
    // rather than being pushed back.
    check_upstream(top, branch)?;
    sync_anyway(top, branch, rebase)
}

/// Sync without looking at the upstream first (#164): the user chose to
/// rebase onto or merge a rewritten one.
pub fn sync_anyway(top: &Path, branch: &str, rebase: bool) -> Result<String, String> {
    let upstream = has_upstream(top, branch);
    let updated = if upstream {
        update_anyway(top, rebase).map_err(|e| {
            if conflicts(top).is_empty() {
                format!("Couldn't update from the remote, so nothing was pushed.\n{e}")
            } else {
                format!("{e}\nNothing was pushed: Sync again once it's resolved.")
            }
        })?
    } else {
        format!("{branch} is new on the remote.")
    };
    // The push's porcelain lines are noise once it worked.
    push(top, branch, false, !upstream).map_err(|e| {
        // A first push to a branch the remote already has, with history
        // of its own: a repository started separately (#165).
        if !upstream && rejected_as_behind(&e) {
            let remote = remote_of(top, branch);
            format!(
                "{remote} already has a {branch} with commits yours doesn't, so it wasn't replaced. If your repository was started separately, bring theirs in first (git pull --allow-unrelated-histories {remote} {branch}), or push yours to a new branch."
            )
        } else {
            e
        }
    })?;
    Ok(updated)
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
    if git(
        top,
        &[
            "rev-parse",
            "-q",
            "--verify",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_err()
    {
        return Err(format!(
            "{branch} has no commits yet: make the first commit, then push."
        ));
    }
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
    fn diff_stat_counts_text_files_and_lines_but_not_binary_ones() {
        let dir = repo("acky-diffstat");
        let top = dir.path().canonicalize().unwrap();
        // main.go: 4 lines, one changed and one added.
        fs::write(
            top.join("main.go"),
            "package main\n\nfunc main() {\n\tprintln()\n}\n",
        )
        .unwrap();
        fs::write(top.join("logo.png"), [0u8, 1, 2, 0, 3]).unwrap();
        fs::write(top.join("notes.txt"), "one\ntwo\nthree").unwrap();
        let changes = status(&top).unwrap();
        assert_eq!(
            diff_stat(&top, &changes),
            DiffStat {
                files: 2,
                added: 1 + 3,
                removed: 0
            }
        );
        // Staged binary files are left out too; a deletion counts.
        git_isolated(&top, &["add", "logo.png"]);
        fs::remove_file(top.join("main.go")).unwrap();
        let changes = status(&top).unwrap();
        assert_eq!(
            diff_stat(&top, &changes),
            DiffStat {
                files: 2,
                added: 3,
                removed: 4
            }
        );
    }

    #[test]
    fn diff_stat_works_before_the_first_commit() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        git_isolated(&top, &["init", "-q", "-b", "main"]);
        fs::write(top.join("a.txt"), "a\nb\n").unwrap();
        git_isolated(&top, &["add", "a.txt"]);
        fs::write(top.join("b.txt"), "c\n").unwrap();
        let changes = status(&top).unwrap();
        assert_eq!(
            diff_stat(&top, &changes),
            DiffStat {
                files: 2,
                added: 3,
                removed: 0
            }
        );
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
        assert!(err.contains("your uncommitted changes come back"), "{err}");
        // Git keeps them (MERGE_AUTOSTASH), not the stash list.
        assert_eq!(show(&top, &["stash", "list"]), "");
        assert!(top.join("notes.txt").exists(), "untracked files stay");
    }

    /// The clone pushes a commit (touching `file`), then `top` commits its
    /// own (touching `mine`): `top` is now behind and ahead.
    fn diverge(top: &Path, clone: &Path, file: &str, mine: &str) {
        fs::write(clone.join(file), "theirs\n").unwrap();
        git_isolated(clone, &["add", "."]);
        git_isolated(clone, &["commit", "-qm", "Theirs"]);
        git_isolated(clone, &["push", "-q"]);
        fs::write(top.join(mine), "mine\n").unwrap();
        git_isolated(top, &["add", "."]);
        git_isolated(top, &["commit", "-qm", "Mine"]);
    }

    const ON: Sync = Sync {
        retry: true,
        rebase: false,
    };

    #[test]
    fn a_rejected_push_updates_and_pushes_again() {
        for rebase in [false, true] {
            let (_d, top, _r, clone, _o) = with_remote("acky-sync-");
            diverge(&top, &clone, "theirs.txt", "mine.txt");
            let out = push_synced(
                &top,
                "main",
                false,
                false,
                Sync {
                    retry: true,
                    rebase,
                },
            )
            .unwrap_or_else(|e| panic!("rebase {rebase}: {e}"));
            assert!(out.starts_with(SYNCED), "{out}");
            git_isolated(&clone, &["pull", "-q"]);
            let log = show(&clone, &["log", "--format=%s"]);
            assert!(log.contains("Mine") && log.contains("Theirs"), "{log}");
        }
    }

    /// #144: the round trip `make commit` tried, when the branches diverged.
    #[test]
    fn sync_brings_in_their_commits_then_pushes_mine() {
        for rebase in [false, true] {
            let (_d, top, remote, clone, _o) = with_remote("acky-sync144-");
            diverge(&top, &clone, "theirs.txt", "mine.txt");
            sync(&top, "main", rebase).unwrap();
            let log = show(remote.path(), &["log", "--format=%s", "main"]);
            assert!(log.contains("Mine") && log.contains("Theirs"), "{log}");
            assert!(top.join("theirs.txt").exists());
        }
    }

    #[test]
    fn sync_keeps_uncommitted_edits_and_new_files() {
        let (_d, top, remote, clone, _o) = with_remote("acky-sync144-dirty-");
        diverge(&top, &clone, "theirs.txt", "mine.txt");
        fs::write(top.join("main.go"), "package main // editing\n").unwrap();
        fs::write(top.join("scratch.txt"), "s\n").unwrap();
        sync(&top, "main", false).unwrap();
        assert!(show(remote.path(), &["log", "--format=%s", "main"]).contains("Mine"));
        let main = fs::read_to_string(top.join("main.go")).unwrap();
        assert!(main.contains("editing"));
        assert!(top.join("scratch.txt").exists());
        assert_eq!(show(&top, &["stash", "list"]), "", "nothing left stashed");
    }

    #[test]
    fn sync_with_nothing_to_push_just_updates() {
        let (_d, top, _r, clone, _o) = with_remote("acky-sync144-none-");
        fs::write(clone.join("theirs.txt"), "theirs\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "Theirs"]);
        git_isolated(&clone, &["push", "-q"]);
        sync(&top, "main", false).unwrap();
        assert!(top.join("theirs.txt").exists());
        // And again, with nothing either way.
        sync(&top, "main", false).unwrap();
    }

    #[test]
    fn sync_pushes_a_new_branch_and_sets_its_upstream() {
        let (_d, top, remote, _c, _o) = with_remote("acky-sync144-new-");
        git_isolated(&top, &["checkout", "-qb", "feature"]);
        fs::write(top.join("f.txt"), "f\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "Feature"]);
        let out = sync(&top, "feature", false).unwrap();
        assert!(out.contains("feature is new on the remote."), "{out}");
        assert!(show(remote.path(), &["log", "--format=%s", "feature"]).contains("Feature"));
        assert!(has_upstream(&top, "feature"));
    }

    #[test]
    fn sync_stops_on_conflicts_without_pushing() {
        let (_d, top, remote, clone, _o) = with_remote("acky-sync144-conflict-");
        diverge(&top, &clone, "main.go", "main.go");
        let before = show(remote.path(), &["rev-parse", "main"]);
        let err = sync(&top, "main", false).unwrap_err();
        assert!(err.contains("main.go") && err.contains("Resolve"), "{err}");
        assert!(err.contains("Nothing was pushed"), "{err}");
        assert_eq!(show(remote.path(), &["rev-parse", "main"]), before);
        assert!(show(&top, &["log", "--all", "--format=%s"]).contains("Mine"));
    }

    #[test]
    fn a_synced_push_keeps_uncommitted_edits() {
        let (_d, top, _r, clone, _o) = with_remote("acky-sync-edits-");
        diverge(&top, &clone, "theirs.txt", "mine.txt");
        fs::write(top.join("main.go"), "package main // editing\n").unwrap();
        fs::write(top.join("scratch.txt"), "s\n").unwrap();
        push_synced(&top, "main", false, false, ON).unwrap();
        assert!(
            fs::read_to_string(top.join("main.go"))
                .unwrap()
                .contains("editing")
        );
        assert!(top.join("scratch.txt").exists());
    }

    #[test]
    fn a_synced_push_stops_on_conflicts_and_says_the_commit_is_safe() {
        let (_d, top, _r, clone, _o) = with_remote("acky-sync-conflict-");
        diverge(&top, &clone, "main.go", "main.go");
        let err = push_synced(&top, "main", false, false, ON).unwrap_err();
        assert!(err.contains("main.go"), "{err}");
        assert!(
            err.contains("Your commit is safe; push again once it's resolved."),
            "{err}"
        );
        assert!(show(&top, &["log", "--all", "--format=%s"]).contains("Mine"));
    }

    #[test]
    fn no_retry_when_turned_off_or_forced() {
        let (_d, top, remote, clone, _o) = with_remote("acky-sync-off-");
        diverge(&top, &clone, "theirs.txt", "mine.txt");
        let off = Sync { retry: false, ..ON };
        let err = push_synced(&top, "main", false, false, off).unwrap_err();
        assert!(err.contains("[rejected]"), "{err}");
        // A force push whose lease is stale (the clone pushed again since
        // our last fetch) is refused and never retried.
        git_isolated(&top, &["fetch", "-q"]);
        fs::write(clone.join("again.txt"), "a\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "Again"]);
        git_isolated(&clone, &["push", "-q"]);
        let before = show(remote.path(), &["rev-parse", "main"]);
        assert!(push_synced(&top, "main", true, false, ON).is_err());
        assert_eq!(show(remote.path(), &["rev-parse", "main"]), before);
        assert!(!show(&top, &["log", "--format=%s"]).contains("Again"));
    }

    #[test]
    fn rejection_is_spotted_without_hints() {
        assert!(rejected_as_behind(
            "!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)"
        ));
        assert!(rejected_as_behind(
            "!\trefs/heads/main:refs/heads/main\t[rejected] (non-fast-forward)"
        ));
        assert!(!rejected_as_behind(
            "!\trefs/heads/main:refs/heads/main\t[rejected] (stale info)"
        ));
    }

    /// #163 (g04): an update stopped on conflicts gives the uncommitted
    /// changes back after Abort, and after Continue, for merge and rebase.
    #[test]
    fn uncommitted_changes_come_back_after_abort_or_continue() {
        for (rebase, finish) in [
            (false, "abort"),
            (true, "abort"),
            (false, "continue"),
            (true, "continue"),
        ] {
            let (_d, top, _r, clone, _o) = with_remote("acky-autostash-");
            fs::write(top.join("wip.txt"), "tracked\n").unwrap();
            git_isolated(&top, &["add", "wip.txt"]);
            git_isolated(&top, &["commit", "-qm", "wip file"]);
            git_isolated(&top, &["push", "-q"]);
            git_isolated(&clone, &["pull", "-q"]);
            fs::write(clone.join("main.go"), "package main // theirs\n").unwrap();
            git_isolated(&clone, &["commit", "-qam", "Theirs"]);
            git_isolated(&clone, &["push", "-q"]);
            fs::write(top.join("main.go"), "package main // mine\n").unwrap();
            git_isolated(&top, &["commit", "-qam", "Mine"]);
            fs::write(top.join("wip.txt"), "uncommitted work\n").unwrap();
            let err = update(&top, rebase).unwrap_err();
            assert!(err.contains("conflicts in main.go"), "{err}");
            let what = format!("rebase {rebase}, {finish}");
            if finish == "abort" {
                crate::git::conflict::abort(&top).unwrap();
            } else {
                crate::git::conflict::resolve(&top, &top.join("main.go"), "package main\n")
                    .unwrap();
                crate::git::conflict::continue_op(&top).unwrap();
            }
            assert_eq!(
                fs::read_to_string(top.join("wip.txt")).unwrap(),
                "uncommitted work\n",
                "{what}"
            );
            assert_eq!(show(&top, &["stash", "list"]), "", "{what}");
        }
    }

    /// #163 (g05): the pull works but putting the changes back clashes:
    /// the files are named and the copy's hash given, for dropping later.
    #[test]
    fn a_clash_putting_changes_back_names_the_copy() {
        let (_d, top, _r, clone, _o) = with_remote("acky-clash-");
        fs::write(clone.join("main.go"), "package main // theirs\n").unwrap();
        git_isolated(&clone, &["commit", "-qam", "Theirs"]);
        git_isolated(&clone, &["push", "-q"]);
        fs::write(top.join("main.go"), "package main // my edit\n").unwrap();
        let err = update(&top, false).unwrap_err();
        assert!(
            err.contains("clashed with what came in, in main.go"),
            "{err}"
        );
        let hash = show(&top, &["rev-parse", "refs/stash"]);
        assert!(
            err.contains(&format!("{AUTOSTASH_KEPT} ({})", hash.trim())),
            "{err}"
        );
        assert!(!err.contains("stash@{"), "{err}");
    }

    /// #164 (g06): someone force-pushed to take a commit out. Sync stops
    /// and names it, instead of merging it back and pushing it; rebasing
    /// leaves it out.
    #[test]
    fn sync_stops_when_the_upstream_was_rewritten() {
        let (_d, top, remote, clone, _o) = with_remote("acky-rewritten-");
        fs::write(clone.join("secret.txt"), "hunter2\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "oops: committed a secret"]);
        git_isolated(&clone, &["push", "-q"]);
        git_isolated(&top, &["pull", "-q", "--no-rebase"]);
        // They take it out and force-push; I commit on top of the old.
        git_isolated(&clone, &["reset", "-q", "--hard", "HEAD~1"]);
        fs::write(clone.join("fixed.txt"), "fixed\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "the fix"]);
        git_isolated(&clone, &["push", "-q", "--force"]);
        fs::write(top.join("mine.txt"), "mine\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "mine"]);
        let err = sync(&top, "main", false).unwrap_err();
        assert!(err.contains(REWRITTEN), "{err}");
        assert!(err.contains("oops: committed a secret"), "{err}");
        let on_remote = |top: &Path| {
            show(
                top,
                &[
                    "--git-dir",
                    remote.path().to_str().unwrap(),
                    "log",
                    "--format=%s",
                    "main",
                ],
            )
        };
        assert!(!on_remote(&top).contains("mine"), "nothing pushed");
        sync_anyway(&top, "main", true).unwrap();
        let log = on_remote(&top);
        assert!(log.contains("mine") && log.contains("the fix"), "{log}");
        assert!(!log.contains("oops"), "left out: {log}");
    }

    /// #164 (g07): the branch was deleted on the remote (a merged pull
    /// request). Sync says so instead of pushing it back.
    #[test]
    fn sync_stops_when_the_upstream_was_deleted() {
        let (_d, top, remote, clone, _o) = with_remote("acky-gone-");
        git_isolated(&top, &["switch", "-q", "-c", "feature"]);
        fs::write(top.join("f.txt"), "f\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "feature"]);
        git_isolated(&top, &["push", "-q", "-u", "origin", "feature"]);
        git_isolated(&clone, &["push", "-q", "origin", "--delete", "feature"]);
        let err = sync(&top, "feature", false).unwrap_err();
        assert!(err.contains(GONE), "{err}");
        let branches = show(
            &top,
            &["--git-dir", remote.path().to_str().unwrap(), "branch"],
        );
        assert!(!branches.contains("feature"), "not pushed back: {branches}");
        // Update says the same.
        assert!(update(&top, false).unwrap_err().contains(GONE));
    }

    /// #170 (g03): what an update did, in words.
    #[test]
    fn an_update_says_what_it_brought_in() {
        for rebase in [false, true] {
            let (_d, top, _r, clone, _o) = with_remote("acky-said-");
            assert_eq!(update(&top, rebase).unwrap(), "Already up to date.");
            fs::write(clone.join("theirs.txt"), "t\n").unwrap();
            git_isolated(&clone, &["add", "."]);
            git_isolated(&clone, &["commit", "-qm", "theirs"]);
            git_isolated(&clone, &["push", "-q"]);
            fs::write(top.join("mine.txt"), "m\n").unwrap();
            git_isolated(&top, &["add", "."]);
            git_isolated(&top, &["commit", "-qm", "mine"]);
            let said = update(&top, rebase).unwrap();
            let expected = if rebase {
                "Brought in 1 commit from origin/main, and put your 1 commit on top."
            } else {
                "Brought in 1 commit from origin/main, merged with yours."
            };
            assert_eq!(said, expected);
        }
    }

    /// #165 (g01): a new repository synced to a remote that already has a
    /// main of its own says so, instead of git's "failed to push some refs".
    #[test]
    fn a_first_sync_to_a_remote_with_its_own_history_says_so() {
        let (_d, _top, remote, _clone, _o) = with_remote("acky-unrelated-");
        let fresh = tempfile::tempdir().unwrap();
        let top = fresh.path().canonicalize().unwrap();
        git_isolated(&top, &["init", "-q", "-b", "main"]);
        git_isolated(
            &top,
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        fs::write(top.join("other.txt"), "x\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "separate"]);
        let err = sync(&top, "main", false).unwrap_err();
        assert!(
            err.starts_with("origin already has a main with commits yours doesn't"),
            "{err}"
        );
    }

    /// #173: a branch merged on the remote and then deleted there is
    /// offered for deleting here: checked out main, updated, deleted.
    #[test]
    fn a_merged_branch_deleted_on_the_remote_can_be_deleted_here() {
        let (_d, top, _r, clone, _o) = with_remote("acky-merged-gone-");
        git_isolated(&top, &["switch", "-q", "-c", "feature"]);
        fs::write(top.join("f.txt"), "f\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "feature"]);
        git_isolated(&top, &["push", "-q", "-u", "origin", "feature"]);
        // Unmerged: no offer.
        git_isolated(&clone, &["push", "-q", "origin", "--delete", "feature"]);
        let err = sync(&top, "feature", false).unwrap_err();
        assert!(err.contains(GONE) && !err.contains(MERGED_INTO), "{err}");
        // Merged on the remote (the pull request), then deleted.
        git_isolated(&top, &["push", "-q", "origin", "feature"]);
        git_isolated(&clone, &["fetch", "-q"]);
        git_isolated(&clone, &["merge", "-q", "--no-edit", "origin/feature"]);
        git_isolated(&clone, &["push", "-q", "origin", "main", ":feature"]);
        let err = sync(&top, "feature", false).unwrap_err();
        assert!(err.contains(&format!("{MERGED_INTO}main.")), "{err}");
        let done = delete_merged(&top, "feature", "main", false).unwrap();
        assert_eq!(
            done,
            "Deleted feature, which was merged into main. Now on main."
        );
        assert_eq!(show(&top, &["branch", "--show-current"]).trim(), "main");
        assert!(top.join("f.txt").exists(), "main was brought up to date");
        assert!(!show(&top, &["branch"]).contains("feature"));
    }
}
