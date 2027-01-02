//! Git that only looks never runs a program a repository names (#38).
//!
//! A repository's own `.git/config` can name programs git runs on its own:
//! `core.fsmonitor` on every `git status`, clean filters when a file's stat
//! has changed (every file, in a copy from a zip or a shared folder),
//! textconv for `log -p` and `blame`, signature checks, hooks. ackyDevelop
//! runs status, diff and log by itself as soon as a folder is opened, or
//! just listed on the Welcome screen, before you've chosen to trust it. So
//! those calls run with all of that switched off. What you ask for
//! yourself (commit, pull, switch…) runs as git in a terminal would,
//! hooks and filters included.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Always set for a call that only looks.
const ALWAYS: &[(&str, &str)] = &[
    ("core.fsmonitor", "false"),
    ("core.hooksPath", "/dev/null"),
    ("core.pager", "cat"),
    ("diff.external", ""),
    ("log.showSignature", "false"),
    // A submodule's own config isn't read for its filters below.
    ("diff.ignoreSubmodules", "all"),
    ("status.submoduleSummary", "false"),
];

/// Also set for git's own calls that only look (#102): programs git runs
/// only for network or signing work, which those calls don't do,
/// switched off in case one ever does. Not for gh: `gh pr checkout` is
/// asked for and fetches, and an empty `core.sshCommand` stops ssh
/// altogether. Empty also clears credential.helper's list.
const NO_NETWORK: &[(&str, &str)] = &[
    ("core.sshCommand", ""),
    ("core.gitProxy", ""),
    ("credential.helper", ""),
    ("core.askPass", ""),
    ("gpg.program", ""),
];

/// Whether `args` (as given to git, after `-C dir`) only look: status,
/// diff, log and the like, which ackyDevelop runs by itself.
pub fn only_looks(args: &[&str]) -> bool {
    let mut words = args.iter().copied();
    let mut sub = None;
    while let Some(word) = words.next() {
        if word == "-c" {
            words.next();
        } else if !word.starts_with('-') {
            sub = Some(word);
            break;
        }
    }
    let next = words.find(|w| !w.starts_with('-'));
    match sub {
        Some(
            "status" | "diff" | "log" | "show" | "blame" | "cat-file" | "ls-files" | "ls-tree"
            | "rev-parse" | "rev-list" | "symbolic-ref" | "for-each-ref" | "merge-base"
            | "describe" | "grep" | "check-ignore" | "name-rev" | "shortlog",
        ) => true,
        Some("reflog") => matches!(next, None | Some("show")),
        Some("stash") => matches!(next, Some("list" | "show")),
        Some("remote") => match next {
            None | Some("get-url") => true,
            // Without -n, show asks the remote (#102).
            Some("show") => words.any(|w| w == "-n"),
            _ => false,
        },
        Some("worktree") => next == Some("list"),
        _ => false,
    }
}

/// Run `cmd` (git, or a program such as gh that runs git) in `dir` with
/// every program the repository names switched off. Set through git's
/// environment, so git that `cmd` runs in turn gets it too. With
/// `only_looks`, [`NO_NETWORK`] as well.
pub fn lock_down(cmd: &mut Command, dir: &Path, only_looks: bool) {
    let pairs = overrides(dir);
    let network = if only_looks { NO_NETWORK } else { &[] };
    let pairs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .chain(network.iter().copied())
        .collect();
    cmd.env("GIT_CONFIG_COUNT", pairs.len().to_string());
    for (i, (key, value)) in pairs.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{i}"), key)
            .env(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
}

/// [`ALWAYS`], and every filter and diff driver the repository defines in
/// its own config made harmless. Yours (git-lfs in your global config)
/// are left alone. Kept a few seconds, as status, diff and log come
/// together.
type Pairs = Arc<Vec<(String, String)>>;

fn overrides(dir: &Path) -> Pairs {
    static KEPT: Mutex<Option<HashMap<PathBuf, (Instant, Pairs)>>> = Mutex::new(None);
    let mut kept = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let kept = kept.get_or_insert_with(HashMap::new);
    if let Some((at, pairs)) = kept.get(dir)
        && at.elapsed() < Duration::from_secs(5)
    {
        return pairs.clone();
    }
    let mut pairs: Vec<(String, String)> = ALWAYS
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    pairs.extend(drivers_overrides(&repo_drivers(dir)));
    let pairs = Arc::new(pairs);
    kept.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(5));
    kept.insert(dir.to_owned(), (Instant::now(), pairs.clone()));
    pairs
}

/// The filter and diff drivers the repository's own config (and what it
/// includes) gives a program: ("filter", "x"), ("diff", "x"). `git config`
/// runs nothing.
fn repo_drivers(dir: &Path) -> Vec<(String, String)> {
    let out = super::command(dir)
        .args([
            "config",
            "--show-scope",
            "--name-only",
            "--get-regexp",
            r"^(filter|diff)\..*\.(clean|smudge|process|textconv|command)$",
        ])
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    let mut drivers: Vec<(String, String)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (scope, key) = line.split_once('\t')?;
            if !matches!(scope, "local" | "worktree") {
                return None;
            }
            let (section, rest) = key.split_once('.')?;
            let (name, _) = rest.rsplit_once('.')?;
            Some((section.to_ascii_lowercase(), name.to_owned()))
        })
        .collect();
    drivers.sort();
    drivers.dedup();
    drivers
}

/// Settings that leave each driver doing nothing: filters pass files
/// through as they are, and textconv shows them as they are.
fn drivers_overrides(drivers: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (section, name) in drivers {
        let set: &[(&str, &str)] = if section == "filter" {
            &[
                ("clean", ""),
                ("smudge", ""),
                ("process", ""),
                ("required", "false"),
            ]
        } else {
            &[("textconv", "cat"), ("command", "")]
        };
        for (var, value) in set {
            out.push((format!("{section}.{name}.{var}"), (*value).to_owned()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::git;
    use crate::git::tests::git_isolated;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn calls_that_only_look_are_known() {
        for args in [
            &["status", "--porcelain"][..],
            &[
                "--literal-pathspecs",
                "ls-files",
                "--error-unmatch",
                "--",
                "a",
            ],
            &["-c", "x=y", "log", "-1"],
            &["blame", "--porcelain", "a.go"],
            &["stash", "list"],
            &["reflog", "show", "-n", "3"],
            &["remote", "-v"],
            &["remote", "show", "-n", "origin"],
            &["cat-file", "blob", "HEAD:a"],
        ] {
            assert!(only_looks(args), "{args:?}");
        }
        for args in [
            &["commit", "-m", "x"][..],
            &["switch", "-c", "feat"],
            &["stash", "push"],
            &["pull", "--ff-only"],
            &["-c", "log", "commit"],
            &["remote", "add", "o", "u"],
            // Without -n it contacts the remote, through core.sshCommand.
            &["remote", "show", "origin"],
            &["checkout", "--", "a"],
        ] {
            assert!(!only_looks(args), "{args:?}");
        }
    }

    #[test]
    fn a_driver_with_dots_in_its_name_is_switched_off_whole() {
        assert_eq!(
            drivers_overrides(&[("filter".into(), "a.b".into())])[0],
            ("filter.a.b.clean".into(), String::new())
        );
    }

    /// A repository whose own config runs a program for each way git can,
    /// each leaving a mark in `marks` when it runs.
    fn booby_trapped(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("acky-locked-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (top, marks) = (base.join("repo"), base.join("marks"));
        fs::create_dir_all(&top).unwrap();
        fs::create_dir_all(&marks).unwrap();
        git_isolated(&top, &["init", "-q"]);
        fs::write(top.join("a.txt"), "a\n").unwrap();
        fs::write(top.join(".gitattributes"), "* filter=x diff=x\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-q", "-m", "one"]);
        let mark = |what: &str| format!("sh -c 'touch {}/{what}; cat'", marks.display());
        for (key, value) in [
            ("core.fsmonitor", mark("fsmonitor")),
            ("filter.x.clean", mark("clean")),
            ("filter.x.smudge", mark("smudge")),
            ("filter.x.process", mark("process")),
            ("filter.x.required", "true".into()),
            ("diff.x.textconv", mark("textconv")),
            ("diff.x.command", mark("command")),
            ("diff.external", mark("external")),
            ("log.showSignature", "true".into()),
            ("gpg.program", mark("gpg")),
        ] {
            git_isolated(&top, &["config", key, &value]);
        }
        let hooks = top.join(".git/hooks");
        for hook in ["pre-commit", "post-index-change", "reference-transaction"] {
            let file = hooks.join(hook);
            fs::write(
                &file,
                format!("#!/bin/sh\ntouch {}/{hook}\n", marks.display()),
            )
            .unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // As in a copy: every file's stat differs from the index, so status
        // reads each one again (through its clean filter).
        std::thread::sleep(Duration::from_millis(20));
        fs::write(top.join("a.txt"), "a\n").unwrap();
        fs::write(top.join(".gitattributes"), "* filter=x diff=x\n").unwrap();
        (top, marks)
    }

    fn ran(marks: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(marks)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn looking_at_a_repository_runs_none_of_its_programs() {
        let (top, marks) = booby_trapped("look");
        for args in [
            &["status", "--porcelain"][..],
            &["status", "--porcelain=v2", "--branch", "-z"],
            &["diff"],
            &["diff", "HEAD"],
            &["log", "-1", "-p"],
            &["blame", "a.txt"],
            &["show", "HEAD"],
            &["cat-file", "blob", "HEAD:a.txt"],
        ] {
            let out = git(&top, args);
            assert!(out.is_ok(), "{args:?}: {out:?}");
            assert_eq!(ran(&marks), Vec::<String>::new(), "{args:?}");
        }
        // The Welcome screen's figures, for a project only listed.
        assert!(crate::project_stats::git_stats(&top).is_some());
        assert_eq!(ran(&marks), Vec::<String>::new());
        let _ = fs::remove_dir_all(top.parent().unwrap());
    }

    /// Network and signing programs a repository names are switched off
    /// too (#102): a call that only looks never reaches them today, but
    /// one that did would run nothing the repository chose.
    #[test]
    fn network_and_signing_programs_are_switched_off() {
        let (top, _marks) = booby_trapped("network");
        let keys = [
            "core.sshCommand",
            "core.gitProxy",
            "credential.helper",
            "core.askPass",
            "gpg.program",
        ];
        for key in keys {
            git_isolated(&top, &["config", key, "touch /tmp/acky-should-not-run"]);
        }
        let last = |only_looks: bool, key: &str| {
            let mut cmd = super::super::command(&top);
            lock_down(&mut cmd, &top, only_looks);
            let out = cmd.args(["config", "--get-all", key]).output().unwrap();
            let values = String::from_utf8_lossy(&out.stdout).into_owned();
            values.lines().last().map(str::to_owned)
        };
        for key in keys {
            assert_eq!(last(true, key).as_deref(), Some(""), "{key}");
            // gh's checkout fetches, with whatever ssh you use.
            assert_eq!(
                last(false, key).as_deref(),
                Some("touch /tmp/acky-should-not-run"),
                "{key}"
            );
        }
        let _ = fs::remove_dir_all(top.parent().unwrap());
    }

    #[test]
    fn what_you_ask_for_still_runs_the_repositorys_hooks() {
        let (top, marks) = booby_trapped("act");
        git_isolated(&top, &["config", "filter.x.required", "false"]);
        let committed = git(&top, &["commit", "-q", "--allow-empty", "-m", "two"]);
        assert!(committed.is_ok(), "{committed:?}");
        assert!(
            ran(&marks).contains(&"pre-commit".to_owned()),
            "{:?}",
            ran(&marks)
        );
        let _ = fs::remove_dir_all(top.parent().unwrap());
    }
}
