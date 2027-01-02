//! Merge conflicts (#17): what's in progress, which side is which, the
//! conflicts in a file, and resolving them.
//!
//! The resolver works from git's own conflict markers in the file, so the
//! merge is exactly git's; it only decides each conflict's text. Marking a
//! file resolved writes it and `git add`s it; until then it stays in
//! conflict (closing the resolver changes nothing).

use std::path::{Path, PathBuf};

use super::{git, git_env, text};

/// What git is in the middle of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
        }
    }
}

/// A file under the git folder (works in linked worktrees too).
fn git_file(top: &Path, name: &str) -> Option<PathBuf> {
    let p = text(git(top, &["rev-parse", "--git-path", name]).ok()?);
    let p = PathBuf::from(p);
    let p = if p.is_absolute() { p } else { top.join(p) };
    p.exists().then_some(p)
}

fn read_git_file(top: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(git_file(top, name)?)
        .ok()
        .map(|s| s.trim().to_owned())
}

pub fn operation(top: &Path) -> Option<Operation> {
    if git_file(top, "rebase-merge").is_some() || git_file(top, "rebase-apply").is_some() {
        Some(Operation::Rebase)
    } else if git_file(top, "MERGE_HEAD").is_some() {
        Some(Operation::Merge)
    } else if git_file(top, "CHERRY_PICK_HEAD").is_some() {
        Some(Operation::CherryPick)
    } else if git_file(top, "REVERT_HEAD").is_some() {
        Some(Operation::Revert)
    } else {
        None
    }
}

/// An operation git left half-recorded (#166), by a crash or a killed
/// git: a rebase folder without its `head-name`, or a `MERGE_HEAD` that
/// names nothing. `--abort` can't undo these; `--quit` clears them.
pub fn stale(top: &Path) -> bool {
    let rebase = ["rebase-merge", "rebase-apply"]
        .iter()
        .find_map(|d| git_file(top, d));
    if let Some(dir) = rebase {
        return !dir.join("head-name").exists();
    }
    git_file(top, "MERGE_HEAD").is_some()
        && git(top, &["rev-parse", "-q", "--verify", "MERGE_HEAD^{commit}"]).is_err()
}

/// `abc1234 subject` for a revision.
fn describe(top: &Path, rev: &str) -> Option<String> {
    git(top, &["log", "-1", "--format=%h %s", rev, "--"])
        .ok()
        .map(text)
        .filter(|s| !s.is_empty())
}

/// Names for the two sides, as the resolver labels them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sides {
    pub operation: Option<Operation>,
    /// Stage 2 ("ours"): your side in a merge; during a rebase, the
    /// branch being rebased onto.
    pub ours: String,
    /// Stage 3 ("theirs"): the branch merged in; during a rebase, your
    /// commit being replayed.
    pub theirs: String,
}

pub fn sides(top: &Path) -> Sides {
    let op = operation(top);
    let branch = git(top, &["symbolic-ref", "--short", "-q", "HEAD"])
        .map(text)
        .ok()
        .filter(|b| !b.is_empty());
    match op {
        Some(Operation::Rebase) => {
            let onto = read_git_file(top, "rebase-merge/onto")
                .or_else(|| read_git_file(top, "rebase-apply/onto"))
                .and_then(|h| describe(top, &h))
                .unwrap_or_else(|| "upstream".into());
            let rebasing = read_git_file(top, "rebase-merge/head-name")
                .or_else(|| read_git_file(top, "rebase-apply/head-name"))
                .map(|h| h.trim_start_matches("refs/heads/").to_owned())
                .unwrap_or_else(|| "your branch".into());
            let commit = describe(top, "REBASE_HEAD").unwrap_or_else(|| "your commit".into());
            Sides {
                operation: op,
                ours: format!("Upstream: {onto}"),
                theirs: format!("Yours ({rebasing}): {commit}"),
            }
        }
        Some(Operation::Merge) => {
            let merging = read_git_file(top, "MERGE_MSG")
                .and_then(|m| {
                    let first = m.lines().next()?.to_owned();
                    let name = first.split('\'').nth(1)?.to_owned();
                    Some(name)
                })
                .or_else(|| describe(top, "MERGE_HEAD"))
                .unwrap_or_else(|| "the other branch".into());
            Sides {
                operation: op,
                ours: format!("Yours ({})", branch.unwrap_or_else(|| "HEAD".into())),
                theirs: format!("Theirs ({merging})"),
            }
        }
        _ => {
            let head = match op {
                Some(Operation::CherryPick) => describe(top, "CHERRY_PICK_HEAD"),
                Some(Operation::Revert) => describe(top, "REVERT_HEAD"),
                _ => None,
            };
            Sides {
                operation: op,
                ours: format!("Yours ({})", branch.unwrap_or_else(|| "HEAD".into())),
                // Conflicts with nothing in progress are from a stash.
                theirs: match op {
                    None => "Stashed changes".into(),
                    _ => format!("Theirs ({})", head.unwrap_or_else(|| "incoming".into())),
                },
            }
        }
    }
}

/// A piece of a conflicted file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Text both sides agree on.
    Common(String),
    /// A conflict: each side's lines (ending in newlines), and the common
    /// ancestor's when git wrote it (diff3 style).
    Conflict {
        ours: String,
        base: Option<String>,
        theirs: String,
    },
}

/// Split a file with conflict markers into common text and conflicts.
pub fn parse(text: &str) -> Vec<Segment> {
    #[derive(PartialEq)]
    enum In {
        Common,
        Ours,
        Base,
        Theirs,
    }
    let mut out = Vec::new();
    let mut state = In::Common;
    let (mut common, mut ours, mut base, mut theirs) =
        (String::new(), String::new(), None::<String>, String::new());
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        match state {
            In::Common if bare.starts_with("<<<<<<<") => {
                if !common.is_empty() {
                    out.push(Segment::Common(std::mem::take(&mut common)));
                }
                state = In::Ours;
            }
            In::Ours if bare.starts_with("|||||||") => {
                base = Some(String::new());
                state = In::Base;
            }
            In::Ours | In::Base if bare.starts_with("=======") => state = In::Theirs,
            In::Theirs if bare.starts_with(">>>>>>>") => {
                out.push(Segment::Conflict {
                    ours: std::mem::take(&mut ours),
                    base: base.take(),
                    theirs: std::mem::take(&mut theirs),
                });
                state = In::Common;
            }
            In::Common => common.push_str(line),
            In::Ours => ours.push_str(line),
            In::Base => base.get_or_insert_with(String::new).push_str(line),
            In::Theirs => theirs.push_str(line),
        }
    }
    if !common.is_empty() {
        out.push(Segment::Common(common));
    }
    out
}

/// Files in conflict (absolute).
pub fn conflicted(top: &Path) -> Vec<PathBuf> {
    git(top, &["diff", "--name-only", "--diff-filter=U"])
        .map(text)
        .unwrap_or_default()
        .lines()
        .map(|l| top.join(l))
        .collect()
}

/// Save the resolved text and mark the file resolved.
pub fn resolve(top: &Path, path: &Path, content: &str) -> Result<(), String> {
    crate::safe_write::replace(path, content.as_bytes(), crate::safe_write::Access::Keep)
        .map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
    let rel = path
        .strip_prefix(top)
        .map_err(|_| "The file is outside the repository".to_owned())?;
    git(
        top,
        &["--literal-pathspecs", "add", "--", &rel.to_string_lossy()],
    )
    .map(|_| ())
}

/// Finish the operation once nothing is in conflict.
pub fn continue_op(top: &Path) -> Result<String, String> {
    if !conflicted(top).is_empty() {
        return Err("Some files are still in conflict".to_owned());
    }
    let editor = [("GIT_EDITOR", "true")];
    let args: &[&str] = match operation(top) {
        Some(Operation::Merge) => &["commit", "--no-edit"],
        Some(Operation::Rebase) => &["rebase", "--continue"],
        Some(Operation::CherryPick) => &["cherry-pick", "--continue"],
        Some(Operation::Revert) => &["revert", "--continue"],
        None => return Err("Nothing to continue".to_owned()),
    };
    git_env(top, args, None, &editor).map(text)
}

/// Give up on the operation and go back to before it. One git left
/// half-recorded has nothing to go back to: it's cleared with `--quit`,
/// which leaves the files alone (#166).
pub fn abort(top: &Path) -> Result<String, String> {
    let Some(op) = operation(top) else {
        return Err("Nothing to abort".to_owned());
    };
    let name = op.name();
    if stale(top) {
        return git(top, &[name, "--quit"]).map(|_| {
            format!("Cleared the unfinished {name} git left behind. Your files weren't touched.")
        });
    }
    git(top, &[name, "--abort"]).map(text).map_err(|e| {
        format!(
            "{e}\n\nIf it can't be undone, git {name} --quit forgets the {name} and leaves your files as they are."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;

    /// main and feat both change line 3 of main.go.
    fn diverged(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = repo(name);
        let top = dir.path().canonicalize().unwrap();
        fs::write(
            top.join("main.go"),
            "package main\n\n// one\n\nfunc main() {}\n\n// a\n// b\n// c\n// d\n\n// end\n",
        )
        .unwrap();
        git_isolated(&top, &["commit", "-qam", "base"]);
        git_isolated(&top, &["switch", "-q", "-c", "feat"]);
        fs::write(
            top.join("main.go"),
            "package main\n\n// feat\n\nfunc main() {}\n\n// a\n// b\n// c\n// d\n\n// end feat\n",
        )
        .unwrap();
        git_isolated(&top, &["commit", "-qam", "Feature edit"]);
        git_isolated(&top, &["switch", "-q", "main"]);
        fs::write(
            top.join("main.go"),
            "package main\n\n// main\n\nfunc main() {}\n\n// a\n// b\n// c\n// d\n\n// end main\n",
        )
        .unwrap();
        git_isolated(&top, &["commit", "-qam", "Main edit"]);
        (dir, top)
    }

    #[test]
    fn markers_parse_into_common_text_and_conflicts() {
        let text =
            "a\n<<<<<<< HEAD\nours\n||||||| base\nold\n=======\ntheirs\nmore\n>>>>>>> feat\nz\n";
        assert_eq!(
            parse(text),
            [
                Segment::Common("a\n".into()),
                Segment::Conflict {
                    ours: "ours\n".into(),
                    base: Some("old\n".into()),
                    theirs: "theirs\nmore\n".into()
                },
                Segment::Common("z\n".into()),
            ]
        );
    }

    #[test]
    fn a_merge_conflict_names_its_sides_resolves_and_continues() {
        let (_d, top) = diverged("acky-conflict-merge-");
        assert!(git_isolated_ok(&top, &["merge", "-q", "feat"]).is_err());
        assert_eq!(operation(&top), Some(Operation::Merge));
        let s = sides(&top);
        assert_eq!(s.ours, "Yours (main)");
        assert_eq!(s.theirs, "Theirs (feat)");
        let file = top.join("main.go");
        assert_eq!(conflicted(&top), std::slice::from_ref(&file));
        let segments = parse(&fs::read_to_string(&file).unwrap());
        let conflicts = segments
            .iter()
            .filter(|s| matches!(s, Segment::Conflict { .. }))
            .count();
        assert_eq!(conflicts, 2, "two hunks");
        // Not resolved yet: can't continue.
        assert!(continue_op(&top).is_err());
        resolve(
            &top,
            &file,
            "package main\n\n// feat\n\nfunc main() {}\n// end main, edited\n",
        )
        .unwrap();
        assert!(conflicted(&top).is_empty());
        continue_op(&top).unwrap();
        assert_eq!(operation(&top), None);
        let parents = text(git(&top, &["log", "-1", "--format=%P"]).unwrap());
        assert_eq!(parents.split_whitespace().count(), 2, "a merge commit");
    }

    #[test]
    fn a_rebase_conflict_labels_the_upstream_and_your_commit() {
        let (_d, top) = diverged("acky-conflict-rebase-");
        git_isolated(&top, &["switch", "-q", "feat"]);
        assert!(git_isolated_ok(&top, &["rebase", "main"]).is_err());
        assert_eq!(operation(&top), Some(Operation::Rebase));
        let s = sides(&top);
        assert!(
            s.ours.starts_with("Upstream: ") && s.ours.ends_with("Main edit"),
            "{}",
            s.ours
        );
        assert!(
            s.theirs.starts_with("Yours (feat): ") && s.theirs.ends_with("Feature edit"),
            "{}",
            s.theirs
        );
        abort(&top).unwrap();
        assert_eq!(operation(&top), None);
    }

    fn git_isolated_ok(dir: &Path, args: &[&str]) -> Result<(), String> {
        git(dir, args).map(|_| ())
    }

    /// #166: what a crash leaves behind is cleared by Abort, files alone.
    #[test]
    fn abort_clears_a_stale_rebase_or_merge() {
        let dir = repo("acky-stale-rebase-");
        let top = dir.path().canonicalize().unwrap();
        fs::create_dir(top.join(".git/rebase-merge")).unwrap();
        fs::write(top.join("main.go"), "edited\n").unwrap();
        assert_eq!(operation(&top), Some(Operation::Rebase));
        assert!(stale(&top));
        let done = abort(&top).unwrap();
        assert!(done.contains("weren't touched"), "{done}");
        assert_eq!(operation(&top), None);
        assert_eq!(fs::read_to_string(top.join("main.go")).unwrap(), "edited\n");

        let dir = repo("acky-stale-merge-");
        let top = dir.path().canonicalize().unwrap();
        fs::write(top.join(".git/MERGE_HEAD"), "garbage\n").unwrap();
        assert!(stale(&top));
        abort(&top).unwrap();
        assert_eq!(operation(&top), None);
    }

    /// #166: during a merge, Commit commits the merge whole (git refuses a
    /// partial commit), once nothing is in conflict.
    #[test]
    fn commit_during_a_merge_commits_the_merge() {
        let (_dir, top) = diverged("acky-merge-commit-");
        assert!(git(&top, &["merge", "--no-edit", "feat"]).is_err());
        let file = top.join("main.go");
        let why = crate::git::work::commit(&top, "merged", std::slice::from_ref(&file), false)
            .unwrap_err();
        assert!(why.contains("Resolve every conflict"), "{why}");
        resolve(&top, &file, "package main\n").unwrap();
        crate::git::work::commit(&top, "merged", &[file], false).unwrap();
        assert_eq!(operation(&top), None);
        let parents = text(git(&top, &["log", "-1", "--format=%P"]).unwrap());
        assert_eq!(parents.split_whitespace().count(), 2, "a merge commit");
    }
}
