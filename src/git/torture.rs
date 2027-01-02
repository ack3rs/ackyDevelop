//! Corrupted and awkward repositories against the real worker (#158).
//!
//! Not part of `make check`: every test is `#[ignore]`d and prints a
//! report instead of asserting. Run with
//!
//! ```sh
//! ACKY_TORTURE_DIR=/some/empty/dir cargo test git::torture -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Each scenario builds a repository under `ACKY_TORTURE_DIR` (left there
//! to poke at afterwards), opens a [`Repo`] on it as a window would, and
//! drives what the branch popup, the status bar, the Commit tool and the
//! Git tool ask for, with a deadline on each so a hang shows as `HUNG`.

use super::tests::git_isolated;
use super::*;
use std::fs;
use std::time::{Duration, Instant};

/// How long one call may take before it counts as hung.
const DEADLINE: Duration = Duration::from_secs(20);

fn base_dir() -> PathBuf {
    let dir = std::env::var_os("ACKY_TORTURE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("acky-torture"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A fresh folder for a scenario.
fn fresh(name: &str) -> PathBuf {
    let dir = base_dir().join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// git, isolated, where failing is fine.
fn g(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(git_binary())
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .trim()
    .to_owned()
}

/// A repository with three commits on main and a feat/x branch.
fn healthy(name: &str) -> PathBuf {
    let dir = fresh(name);
    git_isolated(&dir, &["init", "-q", "-b", "main"]);
    for (i, text) in ["one", "two", "three"].iter().enumerate() {
        fs::write(dir.join("main.go"), format!("package main // {text}\n")).unwrap();
        fs::write(dir.join(format!("f{i}.txt")), format!("{text}\n")).unwrap();
        git_isolated(&dir, &["add", "."]);
        git_isolated(&dir, &["commit", "-q", "-m", text]);
    }
    git_isolated(&dir, &["branch", "feat/x"]);
    dir
}

/// Wait for `f` up to the deadline. None: hung.
fn within<T>(mut f: impl FnMut() -> Option<T>) -> Option<(T, Duration)> {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return Some((v, start.elapsed()));
        }
        if start.elapsed() > DEADLINE {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn short(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 150 {
        format!("{}…", one.chars().take(150).collect::<String>())
    } else {
        one
    }
}

struct Report {
    name: String,
    lines: Vec<String>,
}

impl Report {
    fn new(name: &str, what: &str) -> Self {
        println!("\n=== {name}: {what}");
        Self {
            name: name.to_owned(),
            lines: Vec::new(),
        }
    }
    fn say(&mut self, key: &str, value: impl std::fmt::Display) {
        let line = format!("  {key:<22} {value}");
        println!("{line}");
        self.lines.push(line);
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        let file = base_dir().join(format!("{}.report.txt", self.name));
        let _ = fs::write(file, self.lines.join("\n"));
    }
}

/// Run an action on the worker and wait for its outcome.
fn act(r: &mut Report, repo: &Repo, action: Action) -> Option<Result<String, String>> {
    let label = format!("run {}", action.label());
    if repo.run(action).is_err() {
        r.say(
            &label,
            "REFUSED by Repo::run (busy or not a repo), silently",
        );
        return None;
    }
    match within(|| repo.take_outcome()) {
        Some((o, t)) => {
            let shown = match &o.result {
                Ok(s) => format!("ok ({t:.1?}) {}", short(s)),
                Err(e) => format!("ERR ({t:.1?}) {}", short(e)),
            };
            r.say(&label, shown);
            Some(o.result)
        }
        None => {
            r.say(
                &label,
                format!("HUNG > {DEADLINE:?} (busy = {:?})", repo.busy()),
            );
            None
        }
    }
}

/// What the status bar, popup and Commit tool would show, all at once.
fn look(r: &mut Report, repo: &Repo, top: &Path) {
    match within(|| repo.is_repo()) {
        Some((is, t)) => r.say("is_repo", format!("{is} ({t:.1?})")),
        None => {
            r.say("is_repo", "HUNG");
            return;
        }
    }
    if let Some(why) = repo.damaged() {
        r.say("damaged (#161)", short(&why));
    }
    if repo.is_repo() != Some(true) {
        return; // nothing else is read without a repository
    }
    repo.refresh();
    std::thread::sleep(Duration::from_millis(300));
    r.say(
        "branch / head",
        format!("{:?} / {:?}", repo.branch(), repo.head()),
    );
    let before = repo.version();
    repo.load_branches();
    match within(|| {
        (repo.version() != before)
            .then(|| repo.branches())
            .flatten()
    }) {
        Some((b, t)) => r.say(
            "branches",
            format!(
                "{} ({t:.1?}): {}",
                b.len(),
                short(
                    &b.iter()
                        .map(|b| format!("{}{}", b.name, if b.current { "*" } else { "" }))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            ),
        ),
        None => r.say(
            "branches",
            format!("HUNG or never listed: {:?}", repo.branches()),
        ),
    }
    if let Some(why) = repo.branches_error() {
        r.say("branches error (#161)", short(&why));
    }
    r.say("recent", format!("{:?}", repo.recent()));
    repo.load_status();
    match within(|| {
        repo.changes()
            .map(|c| format!("{} changes", c.len()))
            .or_else(|| repo.status_error().map(|e| format!("shown: {}", short(&e))))
    }) {
        Some((c, t)) => r.say("status", format!("{c} ({t:.1?})")),
        None => r.say(
            "status",
            format!(
                "NONE after {DEADLINE:?}: the Commit tool spins; direct call says {}",
                short(&format!("{:?}", work::status(top).err()))
            ),
        ),
    }
    r.say("operation", format!("{:?}", repo.operation()));
    let main = top.join("main.go");
    match within(|| Some(repo.base(&main)).filter(|b| *b != Base::Loading)) {
        Some((b, _)) => r.say(
            "base(main.go)",
            match b {
                Base::Text(t) => format!("Text({})", short(&t)),
                b => format!("{b:?}"),
            },
        ),
        None => r.say("base(main.go)", "HUNG (Loading forever)"),
    }
    let logged = repo.read(|top| history::log(top, &history::Filter::default()));
    match within(|| logged.try_recv().ok()) {
        Some((Ok((c, skipped)), t)) => r.say(
            "log",
            format!("{} commits ({t:.1?}), left out {skipped:?}", c.len()),
        ),
        Some((Err(e), _)) => r.say("log", format!("ERR {}", short(&e))),
        None => r.say("log", "HUNG"),
    }
    let wt = repo.read(worktree::list);
    match within(|| wt.try_recv().ok()) {
        Some((Ok(w), _)) => r.say("worktrees", w.len()),
        Some((Err(e), _)) => r.say("worktrees", format!("ERR {}", short(&e))),
        None => r.say("worktrees", "HUNG"),
    }
    let st = repo.read(stash::list);
    match within(|| st.try_recv().ok()) {
        Some((Ok(s), _)) => r.say("stashes", s.len()),
        Some((Err(e), _)) => r.say("stashes", format!("ERR {}", short(&e))),
        None => r.say("stashes", "HUNG"),
    }
    let out = repo.read(work::outgoing_current);
    match within(|| out.try_recv().ok()) {
        Some((Ok(o), _)) => r.say(
            "outgoing (Push…)",
            format!("{} commits to {:?}", o.commits.len(), o.upstream),
        ),
        Some((Err(e), _)) => r.say("outgoing (Push…)", format!("ERR {}", short(&e))),
        None => r.say("outgoing (Push…)", "HUNG"),
    }
}

/// Look, then try the everyday actions.
fn full(name: &str, what: &str, top: &Path) {
    let mut r = Report::new(name, what);
    let repo = Repo::open(top, || {});
    look(&mut r, &repo, top);
    if repo.is_repo() != Some(true) {
        r.say(
            "note",
            "not a repository to the app: no branch, no popup, no Git at all",
        );
        return;
    }
    fs::write(top.join("edit.txt"), "edit\n").unwrap();
    act(
        &mut r,
        &repo,
        Action::Commit {
            message: "torture commit".into(),
            paths: vec![top.join("edit.txt")],
            amend: false,
            push: false,
        },
    );
    act(&mut r, &repo, Action::Checkout("feat/x".into()));
    act(&mut r, &repo, Action::Checkout("main".into()));
    act(
        &mut r,
        &repo,
        Action::NewBranch {
            name: "torture/new".into(),
            from: None,
            checkout: false,
        },
    );
    act(
        &mut r,
        &repo,
        Action::Stash {
            message: "t".into(),
            untracked: true,
        },
    );
    act(&mut r, &repo, Action::Update { rebase: false });
    act(
        &mut r,
        &repo,
        Action::Sync {
            message: String::new(),
            paths: vec![],
            rebase: false,
        },
    );
    r.say("git fsck", short(&g(top, &["fsck", "--no-progress"])));
}

// ---- The scenarios ----------------------------------------------------------

#[test]
#[ignore = "torture: run by hand"]
fn t01_healthy_baseline() {
    let top = healthy("t01-healthy");
    full("t01-healthy", "a healthy repository, for comparison", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t02_head_garbage() {
    let top = healthy("t02-head-garbage");
    fs::write(top.join(".git/HEAD"), "this is not a ref\n").unwrap();
    full("t02-head-garbage", ".git/HEAD holds garbage", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t03_head_missing_ref() {
    let top = healthy("t03-head-dangling");
    fs::write(top.join(".git/HEAD"), "ref: refs/heads/gone\n").unwrap();
    full(
        "t03-head-dangling",
        "HEAD names a branch that doesn't exist (like an unborn branch)",
        &top,
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t04_index_garbage() {
    let top = healthy("t04-index-garbage");
    fs::write(top.join(".git/index"), b"DIRC\0\0\0\x02garbage garbage").unwrap();
    full("t04-index-garbage", ".git/index is corrupt", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t05_index_lock_stale() {
    let top = healthy("t05-index-lock");
    fs::write(top.join(".git/index.lock"), b"").unwrap();
    full(
        "t05-index-lock",
        "a stale .git/index.lock from a crashed git",
        &top,
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t06_branch_points_nowhere() {
    let top = healthy("t06-ref-nowhere");
    fs::write(
        top.join(".git/refs/heads/feat/x"),
        "1234567890123456789012345678901234567890\n",
    )
    .unwrap();
    full(
        "t06-ref-nowhere",
        "feat/x points at an object that doesn't exist",
        &top,
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t07_missing_tree_object() {
    let top = healthy("t07-missing-object");
    // HEAD's tree, deleted.
    let tree = g(&top, &["rev-parse", "HEAD^{tree}"]);
    let obj = top.join(".git/objects").join(&tree[..2]).join(&tree[2..]);
    fs::remove_file(&obj).unwrap();
    full("t07-missing-object", "HEAD's tree object is missing", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t08_zero_byte_object() {
    let top = healthy("t08-empty-object");
    let blob = g(&top, &["rev-parse", "HEAD:main.go"]);
    let obj = top.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
    let mut perms = fs::metadata(&obj).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&obj, perms).unwrap();
    fs::write(&obj, b"").unwrap();
    full(
        "t08-empty-object",
        "main.go's blob at HEAD is a zero-byte file (disk full, crash)",
        &top,
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t09_truncated_pack() {
    let top = healthy("t09-truncated-pack");
    g(&top, &["gc", "-q", "--aggressive"]);
    let pack = fs::read_dir(top.join(".git/objects/pack"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "pack"))
        .unwrap();
    let bytes = fs::read(&pack).unwrap();
    let mut perms = fs::metadata(&pack).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&pack, perms).unwrap();
    fs::write(&pack, &bytes[..bytes.len() / 2]).unwrap();
    full("t09-truncated-pack", "the only pack file cut in half", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t10_config_syntax_error() {
    let top = healthy("t10-bad-config");
    let mut cfg = fs::read_to_string(top.join(".git/config")).unwrap();
    cfg.push_str("\n[core\n  this = is broken\n");
    fs::write(top.join(".git/config"), cfg).unwrap();
    full("t10-bad-config", ".git/config has a syntax error", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t11_packed_refs_garbage() {
    let top = healthy("t11-packed-refs");
    g(&top, &["pack-refs", "--all"]);
    fs::write(
        top.join(".git/packed-refs"),
        "# pack-refs with: peeled fully-peeled sorted \nnot-a-hash refs/heads/main\nzzzz\n",
    )
    .unwrap();
    full("t11-packed-refs", "packed-refs is garbage", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t12_gitfile_to_nowhere() {
    let top = fresh("t12-gitfile");
    fs::write(top.join(".git"), "gitdir: /nonexistent/elsewhere/.git\n").unwrap();
    fs::write(top.join("main.go"), "package main\n").unwrap();
    full(
        "t12-gitfile",
        ".git is a file pointing at a folder that's gone (moved worktree/submodule)",
        &top,
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t13_unborn_empty_repo() {
    let top = fresh("t13-unborn");
    git_isolated(&top, &["init", "-q", "-b", "main"]);
    fs::write(top.join("main.go"), "package main\n").unwrap();
    full("t13-unborn", "git init, no commits yet", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t14_stale_rebase_dir() {
    let top = healthy("t14-stale-rebase");
    fs::create_dir_all(top.join(".git/rebase-merge")).unwrap();
    full(
        "t14-stale-rebase",
        "an empty .git/rebase-merge left behind (crash mid-rebase)",
        &top,
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t15_merge_head_garbage() {
    let top = healthy("t15-merge-head");
    fs::write(top.join(".git/MERGE_HEAD"), "not a hash\n").unwrap();
    full("t15-merge-head", "MERGE_HEAD holds garbage", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t16_objects_read_only() {
    let top = healthy("t16-read-only");
    let _ = Command::new("chmod")
        .args(["-R", "a-w"])
        .arg(top.join(".git/objects"))
        .status();
    let _ = Command::new("chmod")
        .args(["a-w"])
        .arg(top.join(".git"))
        .status();
    full(
        "t16-read-only",
        ".git and its objects read-only (wrong owner after sudo)",
        &top,
    );
    let _ = Command::new("chmod").args(["-R", "u+w"]).arg(&top).status();
}

#[test]
#[ignore = "torture: run by hand"]
fn t17_detached_head() {
    let top = healthy("t17-detached");
    g(&top, &["switch", "-q", "--detach", "HEAD~1"]);
    full("t17-detached", "detached HEAD", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t18_shallow_clone() {
    let src = healthy("t18-shallow-src");
    let top = fresh("t18-shallow");
    fs::remove_dir_all(&top).unwrap();
    g(
        &base_dir(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &format!("file://{}", src.display()),
            top.to_str().unwrap(),
        ],
    );
    full("t18-shallow", "a depth-1 clone", &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t19_git_deleted_while_open() {
    let top = healthy("t19-git-deleted");
    let mut r = Report::new("t19-git-deleted", ".git removed while the window is open");
    let repo = Repo::open(&top, || {});
    look(&mut r, &repo, &top);
    fs::remove_dir_all(top.join(".git")).unwrap();
    r.say("--", "rm -rf .git");
    look(&mut r, &repo, &top);
    act(&mut r, &repo, Action::Checkout("feat/x".into()));
    r.say("--", "git init again");
    git_isolated(&top, &["init", "-q", "-b", "other"]);
    look(&mut r, &repo, &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t20_init_after_open() {
    let top = fresh("t20-init-later");
    fs::write(top.join("main.go"), "package main\n").unwrap();
    let mut r = Report::new(
        "t20-init-later",
        "a folder opened, then git init in a terminal",
    );
    let repo = Repo::open(&top, || {});
    look(&mut r, &repo, &top);
    git_isolated(&top, &["init", "-q", "-b", "main"]);
    git_isolated(&top, &["add", "."]);
    git_isolated(&top, &["commit", "-qm", "first"]);
    r.say("--", "git init + commit");
    std::thread::sleep(Duration::from_millis(500));
    look(&mut r, &repo, &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t21_hanging_hook_blocks_everything() {
    let top = healthy("t21-hanging-hook");
    let hook = top.join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\nsleep 60\n").unwrap();
    let _ = Command::new("chmod").arg("+x").arg(&hook).status();
    let mut r = Report::new(
        "t21-hanging-hook",
        "a pre-commit hook that takes 60 s: does the rest of Git still answer?",
    );
    let repo = Repo::open(&top, || {});
    within(|| repo.is_repo());
    fs::write(top.join("edit.txt"), "x\n").unwrap();
    repo.run(Action::Commit {
        message: "m".into(),
        paths: vec![top.join("edit.txt")],
        amend: false,
        push: false,
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    r.say("busy", format!("{:?}", repo.busy().map(|a| a.label())));
    let before = repo.version();
    repo.load_branches();
    repo.load_status();
    let fresh_base = top.join("f0.txt");
    let _ = repo.base(&fresh_base);
    let t = Instant::now();
    let answered = within(|| (repo.version() != before).then_some(()));
    r.say(
        "branches/status/base",
        match answered {
            Some(_) => format!("answered in {:.1?}", t.elapsed()),
            None => format!("NOTHING for {DEADLINE:?}: one worker, so the popup, status bar, gutter and Commit tool all wait on the hook"),
        },
    );
    r.say(
        "second action",
        if repo.run(Action::Fetch).is_ok() {
            "queued"
        } else {
            "REFUSED silently (Repo::run returns false; the popup ignores it)"
        },
    );
    let _ = within(|| repo.take_outcome());
}

#[test]
#[ignore = "torture: run by hand"]
fn t22_unreachable_remote_blocks_everything() {
    let top = healthy("t22-unreachable");
    // A blackhole address: the TCP connect waits for the OS timeout.
    git_isolated(
        &top,
        &["remote", "add", "origin", "https://10.255.255.1/x/y.git"],
    );
    let mut r = Report::new(
        "t22-unreachable",
        "Fetch from a remote that never answers: how long is Git frozen?",
    );
    let repo = Repo::open(&top, || {});
    within(|| repo.is_repo());
    let t = Instant::now();
    repo.run(Action::Fetch).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let before = repo.version();
    repo.load_status();
    let answered = within(|| (repo.version() != before).then_some(()));
    r.say(
        "status during fetch",
        match answered {
            Some(_) => "answered".to_owned(),
            None => format!("NOTHING for {DEADLINE:?}"),
        },
    );
    let outcome = within(|| repo.take_outcome());
    r.say(
        "fetch",
        match outcome {
            Some((o, _)) => format!("{:.1?}: {}", t.elapsed(), short(&format!("{:?}", o.result))),
            None => format!("still running after {:.1?}", t.elapsed()),
        },
    );
    // Wait it out so the next test starts clean.
    let _ = (0..20).find_map(|_| {
        repo.take_outcome().or_else(|| {
            std::thread::sleep(Duration::from_secs(5));
            None
        })
    });
}

#[test]
#[ignore = "torture: run by hand"]
fn t23_argument_injection() {
    let top = healthy("t23-injection");
    let mut r = Report::new(
        "t23-injection",
        "text typed into Checkout Tag or Revision… / New Branch / Rename that starts with -",
    );
    let repo = Repo::open(&top, || {});
    within(|| repo.is_repo());
    fs::write(top.join("main.go"), "package main // MY UNSAVED WORK\n").unwrap();
    // Checkout Tag or Revision… with `--discard-changes`.
    act(&mut r, &repo, Action::Checkout("--discard-changes".into()));
    let kept = fs::read_to_string(top.join("main.go"))
        .unwrap()
        .contains("MY UNSAVED WORK");
    r.say(
        "local edit after",
        if kept {
            "kept".to_owned()
        } else {
            "LOST: the revision field reached git as an option".to_owned()
        },
    );
    fs::write(top.join("main.go"), "package main // MY UNSAVED WORK\n").unwrap();
    act(&mut r, &repo, Action::Checkout("-f".into()));
    act(
        &mut r,
        &repo,
        Action::NewBranch {
            name: "--orphan".into(),
            from: Some("x".into()),
            checkout: true,
        },
    );
    act(
        &mut r,
        &repo,
        Action::Rename {
            from: "feat/x".into(),
            to: "-D".into(),
        },
    );
    act(
        &mut r,
        &repo,
        Action::Delete {
            name: "--all".into(),
            force: false,
        },
    );
    act(&mut r, &repo, Action::Merge("--abort".into()));
    r.say("branches after", short(&g(&top, &["branch", "-a"])));
    r.say(
        "main.go after",
        short(&fs::read_to_string(top.join("main.go")).unwrap()),
    );
}

#[test]
#[ignore = "torture: run by hand"]
fn t24_ambiguous_names() {
    let top = healthy("t24-ambiguous");
    // A tag and a branch both called `release`; a local branch literally
    // called `origin/main` beside the remote's.
    let remote = fresh("t24-ambiguous-remote");
    git_isolated(&remote, &["init", "-q", "--bare", "-b", "main"]);
    git_isolated(&top, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git_isolated(&top, &["push", "-q", "-u", "origin", "main", "feat/x"]);
    git_isolated(&top, &["branch", "release", "HEAD~1"]);
    git_isolated(&top, &["tag", "release", "HEAD~2"]);
    g(&top, &["branch", "origin/main", "HEAD~2"]);
    g(&top, &["branch", "-D", "feat/x"]);
    let mut r = Report::new(
        "t24-ambiguous",
        "tag = branch name; local branch named origin/main",
    );
    let repo = Repo::open(&top, || {});
    look(&mut r, &repo, &top);
    act(&mut r, &repo, Action::Checkout("release".into()));
    r.say("HEAD is", g(&top, &["log", "-1", "--format=%s"]));
    act(&mut r, &repo, Action::Checkout("main".into()));
    act(&mut r, &repo, Action::Checkout("origin/main".into()));
    r.say("now on", g(&top, &["rev-parse", "--abbrev-ref", "HEAD"]));
    act(&mut r, &repo, Action::Checkout("main".into()));
    // Remote-only branch whose local name is taken: feat/x was deleted, so
    // checking out origin/feat/x should make it again.
    act(&mut r, &repo, Action::Checkout("origin/feat/x".into()));
    r.say("now on", g(&top, &["rev-parse", "--abbrev-ref", "HEAD"]));
}

#[test]
#[ignore = "torture: run by hand"]
fn t25_odd_remotes_and_upstreams() {
    let top = healthy("t25-odd-remotes");
    let remote = fresh("t25-odd-remotes-bare");
    git_isolated(&remote, &["init", "-q", "--bare", "-b", "main"]);
    // A remote with a slash in its name, and a branch tracking a local one.
    git_isolated(
        &top,
        &["remote", "add", "my/fork", remote.to_str().unwrap()],
    );
    git_isolated(&top, &["push", "-q", "-u", "my/fork", "main", "feat/x"]);
    git_isolated(&top, &["branch", "--track", "local-up", "main"]);
    git_isolated(&top, &["branch", "-D", "feat/x"]);
    let mut r = Report::new(
        "t25-odd-remotes",
        "remote `my/fork`; branch tracking a local branch",
    );
    let repo = Repo::open(&top, || {});
    look(&mut r, &repo, &top);
    act(&mut r, &repo, Action::Checkout("my/fork/feat/x".into()));
    r.say("now on", g(&top, &["rev-parse", "--abbrev-ref", "HEAD"]));
    act(&mut r, &repo, Action::Checkout("main".into()));
    act(&mut r, &repo, Action::Pull("local-up".into()));
    act(&mut r, &repo, Action::Pull("feat/x".into()));
    act(&mut r, &repo, Action::Push("main".into()));
}

#[test]
#[ignore = "torture: run by hand"]
fn t26_many_branches() {
    let top = healthy("t26-many-branches");
    let mut refs = String::new();
    let head = g(&top, &["rev-parse", "HEAD"]);
    for i in 0..3000 {
        refs.push_str(&format!("{head} refs/heads/team{}/feature-{i}\n", i % 30));
        refs.push_str(&format!(
            "{head} refs/remotes/origin/team{}/feature-{i}\n",
            i % 30
        ));
    }
    fs::write(top.join(".git/packed-refs"), refs).unwrap();
    let mut r = Report::new(
        "t26-many-branches",
        "6000 branches (3000 local, 3000 remote)",
    );
    let repo = Repo::open(&top, || {});
    look(&mut r, &repo, &top);
}

#[test]
#[ignore = "torture: run by hand"]
fn t27_user_config_fights_sync() {
    // Settings a user may well have globally, set here locally.
    let mut r = Report::new(
        "t27-config",
        "pull.ff=only / commit.gpgsign with no key / rebase.autostash against Sync",
    );
    for (key, value) in [
        ("pull.ff", "only"),
        ("commit.gpgsign", "true"),
        ("merge.ff", "false"),
        ("push.default", "nothing"),
    ] {
        let name = format!("t27-{}", key.replace('.', "-"));
        let top = healthy(&name);
        let remote = fresh(&format!("{name}-bare"));
        git_isolated(&remote, &["init", "-q", "--bare", "-b", "main"]);
        git_isolated(&top, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git_isolated(&top, &["push", "-q", "-u", "origin", "main"]);
        // Diverge: someone else pushes, we commit.
        let other = fresh(&format!("{name}-other"));
        fs::remove_dir_all(&other).unwrap();
        git_isolated(
            &base_dir(),
            &[
                "clone",
                "-q",
                remote.to_str().unwrap(),
                other.to_str().unwrap(),
            ],
        );
        fs::write(other.join("theirs.txt"), "t\n").unwrap();
        git_isolated(&other, &["add", "."]);
        git_isolated(&other, &["commit", "-qm", "theirs"]);
        git_isolated(&other, &["push", "-q"]);
        git_isolated(&top, &["config", key, value]);
        let repo = Repo::open(&top, || {});
        within(|| repo.is_repo());
        fs::write(top.join("mine.txt"), "m\n").unwrap();
        r.say("--", format!("{key}={value}"));
        act(
            &mut r,
            &repo,
            Action::Sync {
                message: "mine".into(),
                paths: vec![top.join("mine.txt")],
                rebase: false,
            },
        );
        r.say("stash list", short(&g(&top, &["stash", "list"])));
    }
}

#[test]
#[ignore = "torture: run by hand"]
fn t28_update_loses_track_of_stash() {
    // Update with local edits when the pull fails without conflicts
    // (the upstream branch was deleted): is the stash put back?
    let top = healthy("t28-update-stash");
    let remote = fresh("t28-update-stash-bare");
    git_isolated(&remote, &["init", "-q", "--bare", "-b", "main"]);
    git_isolated(&top, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git_isolated(&top, &["push", "-q", "-u", "origin", "main"]);
    git_isolated(&remote, &["update-ref", "-d", "refs/heads/main"]);
    fs::write(top.join("main.go"), "package main // edited\n").unwrap();
    // A staged change plus a different unstaged one to the same file makes
    // `stash pop --index` stricter than plain `stash pop`.
    fs::write(top.join("f0.txt"), "staged\n").unwrap();
    git_isolated(&top, &["add", "f0.txt"]);
    fs::write(top.join("f0.txt"), "staged then edited\n").unwrap();
    let mut r = Report::new(
        "t28-update-stash",
        "Update when the upstream is gone, with staged + unstaged edits",
    );
    let repo = Repo::open(&top, || {});
    within(|| repo.is_repo());
    act(&mut r, &repo, Action::Update { rebase: false });
    r.say("status after", short(&g(&top, &["status", "--short"])));
    r.say("stash list", short(&g(&top, &["stash", "list"])));
}

#[test]
#[ignore = "torture: run by hand"]
fn t29_weird_paths() {
    let top = healthy("t29-weird-paths");
    for name in [
        "new\nline.txt",
        "tab\there.txt",
        "ümlaut ünicode.txt",
        "-dash.txt",
        ":colon.txt",
        "*star.txt",
        "quote\"s.txt",
    ] {
        fs::write(top.join(name), "x\n").unwrap();
    }
    // Non-UTF-8 name.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"bad\xff\xfe.txt");
        let _ = fs::write(top.join(name), "x\n"); // APFS refuses it
    }
    let mut r = Report::new(
        "t29-weird-paths",
        "file names with newlines, tabs, :, *, -, quotes, bad UTF-8",
    );
    let repo = Repo::open(&top, || {});
    look(&mut r, &repo, &top);
    let changes = repo.changes().unwrap_or_default();
    for c in &changes {
        r.say(
            "change",
            format!(
                "{:?} exists={}",
                c.path.file_name().unwrap_or_default(),
                c.path.exists()
            ),
        );
    }
    let paths: Vec<PathBuf> = changes.iter().map(|c| c.path.clone()).collect();
    act(
        &mut r,
        &repo,
        Action::Commit {
            message: "weird".into(),
            paths,
            amend: false,
            push: false,
        },
    );
    r.say("left over", short(&g(&top, &["status", "--short"])));
}

#[test]
#[ignore = "torture: run by hand"]
fn t30_submodule_broken() {
    let sub = healthy("t30-sub-src");
    let top = healthy("t30-submodule");
    g(
        &top,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            sub.to_str().unwrap(),
            "vendor/sub",
        ],
    );
    git_isolated(&top, &["commit", "-qm", "sub"]);
    // The submodule's git dir goes away.
    let _ = fs::remove_dir_all(top.join(".git/modules"));
    fs::write(top.join("vendor/sub/f0.txt"), "dirty in sub\n").unwrap();
    full(
        "t30-submodule",
        "a submodule whose .git/modules dir is gone",
        &top,
    );
}

// ---- Syncing against a real remote (ACKY_TORTURE_REMOTE) -------------------
//
// `ACKY_TORTURE_REMOTE=git@github.com:owner/blank.git`. Each scenario
// force-resets the remote's main to a fresh root commit and deletes every
// other branch there, so it only ever belongs on a throwaway repository.

fn remote_url() -> Option<String> {
    std::env::var("ACKY_TORTURE_REMOTE")
        .ok()
        .filter(|u| !u.is_empty())
}

/// Reset the remote: main = one commit with README, nothing else.
fn reset_remote(url: &str, name: &str) {
    let seed = fresh(&format!("{name}-seed"));
    git_isolated(&seed, &["init", "-q", "-b", "main"]);
    fs::write(seed.join("README.md"), format!("# torture {name}\n")).unwrap();
    fs::write(seed.join("shared.txt"), "line 1\nline 2\nline 3\n").unwrap();
    git_isolated(&seed, &["add", "."]);
    git_isolated(&seed, &["commit", "-qm", "seed"]);
    git_isolated(&seed, &["remote", "add", "origin", url]);
    git_isolated(&seed, &["push", "-q", "--force", "origin", "main"]);
    let heads = g(&seed, &["ls-remote", "--heads", "origin"]);
    for line in heads.lines() {
        if let Some(r) = line.split_whitespace().nth(1)
            && r != "refs/heads/main"
        {
            g(&seed, &["push", "-q", "origin", &format!(":{r}")]);
        }
    }
}

/// A clone of the remote (as a second machine would have).
fn clone_of(url: &str, name: &str) -> PathBuf {
    let dir = fresh(name);
    fs::remove_dir_all(&dir).unwrap();
    git_isolated(&base_dir(), &["clone", "-q", url, dir.to_str().unwrap()]);
    dir
}

fn commit_file(dir: &Path, file: &str, text: &str, msg: &str) {
    fs::write(dir.join(file), text).unwrap();
    git_isolated(dir, &["add", "."]);
    git_isolated(dir, &["commit", "-qm", msg]);
}

fn remote_log(url: &str, name: &str) -> String {
    let c = clone_of(url, &format!("{name}-check"));
    short(&g(&c, &["log", "--format=%s", "--all"]))
}

fn sync(paths: Vec<PathBuf>, message: &str, rebase: bool) -> Action {
    Action::Sync {
        message: message.into(),
        paths,
        rebase,
    }
}

fn open(top: &Path, rebase: bool) -> Repo {
    let repo = Repo::open(top, || {});
    repo.set_sync(work::Sync {
        retry: true,
        rebase,
    });
    within(|| repo.is_repo());
    repo
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g01_first_push_of_a_new_local_repo() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g01",
        "git init locally, remote empty-ish: Sync commits and pushes, setting upstream",
    );
    reset_remote(&url, "g01");
    // The remote has a seed commit; a brand-new local repo has unrelated history.
    let top = fresh("g01-local");
    git_isolated(&top, &["init", "-q", "-b", "main"]);
    git_isolated(&top, &["remote", "add", "origin", &url]);
    fs::write(top.join("main.go"), "package main\n").unwrap();
    let repo = open(&top, false);
    act(
        &mut r,
        &repo,
        sync(vec![top.join("main.go")], "first", false),
    );
    r.say(
        "local log",
        short(&g(&top, &["log", "--format=%s", "--all"])),
    );
    r.say(
        "upstream",
        g(&top, &["rev-parse", "--abbrev-ref", "main@{u}"]),
    );
    r.say("remote log", remote_log(&url, "g01"));
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g02_pull_in_with_uncommitted_edits() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g02",
        "they pushed; I have uncommitted edits and a new file; Sync with nothing ticked",
    );
    reset_remote(&url, "g02");
    let top = clone_of(&url, "g02-mine");
    let other = clone_of(&url, "g02-theirs");
    commit_file(&other, "theirs.txt", "t\n", "theirs");
    git_isolated(&other, &["push", "-q"]);
    fs::write(top.join("README.md"), "# edited locally\n").unwrap();
    fs::write(top.join("scratch.txt"), "s\n").unwrap();
    let repo = open(&top, false);
    act(&mut r, &repo, sync(vec![], "", false));
    r.say("status after", short(&g(&top, &["status", "--short"])));
    r.say("stash list", short(&g(&top, &["stash", "list"])));
    r.say("has theirs.txt", top.join("theirs.txt").exists());
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g03_diverged_merge_and_rebase() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g03",
        "diverged on different files: Sync with merge, then with rebase",
    );
    for rebase in [false, true] {
        reset_remote(&url, "g03");
        let top = clone_of(&url, "g03-mine");
        let other = clone_of(&url, "g03-theirs");
        commit_file(&other, "theirs.txt", "t\n", "theirs");
        git_isolated(&other, &["push", "-q"]);
        fs::write(top.join("mine.txt"), "m\n").unwrap();
        let repo = open(&top, rebase);
        r.say("--", format!("rebase={rebase}"));
        act(
            &mut r,
            &repo,
            sync(vec![top.join("mine.txt")], "mine", rebase),
        );
        r.say(
            "local graph",
            short(&g(&top, &["log", "--format=%s", "--graph"])),
        );
        r.say(
            "ahead/behind",
            g(
                &top,
                &["rev-list", "--left-right", "--count", "main...origin/main"],
            ),
        );
    }
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g04_conflict_stops_then_abort() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g04",
        "both changed shared.txt line 2: Sync stops, remote untouched; then Abort",
    );
    for rebase in [false, true] {
        reset_remote(&url, "g04");
        let top = clone_of(&url, "g04-mine");
        let other = clone_of(&url, "g04-theirs");
        commit_file(&other, "shared.txt", "line 1\nTHEIRS\nline 3\n", "theirs");
        git_isolated(&other, &["push", "-q"]);
        fs::write(top.join("shared.txt"), "line 1\nMINE\nline 3\n").unwrap();
        fs::write(top.join("wip.txt"), "uncommitted wip\n").unwrap();
        let repo = open(&top, rebase);
        r.say("--", format!("rebase={rebase}"));
        act(
            &mut r,
            &repo,
            sync(vec![top.join("shared.txt")], "mine", rebase),
        );
        r.say("operation", format!("{:?}", conflict::operation(&top)));
        r.say("stash list", short(&g(&top, &["stash", "list"])));
        r.say("wip.txt exists", top.join("wip.txt").exists());
        r.say("remote log", remote_log(&url, "g04"));
        act(&mut r, &repo, Action::Abort);
        r.say(
            "after abort status",
            short(&g(&top, &["status", "--short"])),
        );
        r.say("after abort stash", short(&g(&top, &["stash", "list"])));
        r.say("wip.txt exists", top.join("wip.txt").exists());
        r.say("my commit kept", g(&top, &["log", "-1", "--format=%s"]));
    }
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g05_conflict_while_restoring_edits() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g05",
        "they changed shared.txt; I have an UNCOMMITTED edit to the same line; Sync",
    );
    reset_remote(&url, "g05");
    let top = clone_of(&url, "g05-mine");
    let other = clone_of(&url, "g05-theirs");
    commit_file(&other, "shared.txt", "line 1\nTHEIRS\nline 3\n", "theirs");
    git_isolated(&other, &["push", "-q"]);
    fs::write(top.join("shared.txt"), "line 1\nMY UNCOMMITTED\nline 3\n").unwrap();
    let repo = open(&top, false);
    act(&mut r, &repo, sync(vec![], "", false));
    r.say("status after", short(&g(&top, &["status", "--short"])));
    r.say("stash list", short(&g(&top, &["stash", "list"])));
    r.say(
        "shared.txt",
        short(&fs::read_to_string(top.join("shared.txt")).unwrap()),
    );
    r.say("operation", format!("{:?}", conflict::operation(&top)));
    // What the Commit tool would list: is the conflict there to resolve?
    let changes = work::status(&top).unwrap_or_default();
    r.say(
        "conflicted in list",
        changes
            .iter()
            .filter(|c| c.status == work::Status::Conflicted)
            .count(),
    );
    // Sync again right away, as someone would.
    act(&mut r, &repo, sync(vec![], "", false));
    r.say("stash list", short(&g(&top, &["stash", "list"])));
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g06_they_force_pushed() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new("g06", "someone rewrote main (reset + force push); I Sync");
    reset_remote(&url, "g06");
    let other = clone_of(&url, "g06-theirs");
    commit_file(&other, "bad.txt", "secret=1\n", "oops: committed a secret");
    git_isolated(&other, &["push", "-q"]);
    let top = clone_of(&url, "g06-mine");
    // They remove it by rewriting history.
    git_isolated(&other, &["reset", "-q", "--hard", "HEAD~1"]);
    commit_file(&other, "good.txt", "g\n", "the fixed commit");
    git_isolated(&other, &["push", "-q", "--force"]);
    fs::write(top.join("mine.txt"), "m\n").unwrap();
    let repo = open(&top, false);
    act(
        &mut r,
        &repo,
        sync(vec![top.join("mine.txt")], "mine", false),
    );
    r.say("remote log", remote_log(&url, "g06"));
    r.say(
        "secret back on remote",
        remote_log(&url, "g06b").contains("oops"),
    );
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g07_upstream_deleted() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g07",
        "my branch's upstream was deleted on the remote (merged PR); Sync and Push",
    );
    reset_remote(&url, "g07");
    let top = clone_of(&url, "g07-mine");
    git_isolated(&top, &["switch", "-q", "-c", "feature"]);
    commit_file(&top, "f.txt", "f\n", "feature work");
    git_isolated(&top, &["push", "-q", "-u", "origin", "feature"]);
    g(&top, &["push", "-q", "origin", ":feature"]);
    git_isolated(&top, &["fetch", "-q", "--prune"]);
    commit_file(&top, "f2.txt", "f\n", "more feature work");
    let repo = open(&top, false);
    look(&mut r, &repo, &top);
    act(&mut r, &repo, sync(vec![], "", false));
    act(&mut r, &repo, Action::Push("feature".into()));
    r.say(
        "remote branches",
        short(&g(&top, &["ls-remote", "--heads", "origin"])),
    );
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g08_new_branch_and_detached() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g08",
        "Sync a branch new to the remote; then Sync while detached",
    );
    reset_remote(&url, "g08");
    let top = clone_of(&url, "g08-mine");
    git_isolated(&top, &["switch", "-q", "-c", "feat/new"]);
    fs::write(top.join("n.txt"), "n\n").unwrap();
    let repo = open(&top, false);
    act(
        &mut r,
        &repo,
        sync(vec![top.join("n.txt")], "new branch work", false),
    );
    r.say("upstream", g(&top, &["rev-parse", "--abbrev-ref", "@{u}"]));
    g(&top, &["switch", "-q", "--detach", "HEAD"]);
    repo.refresh();
    fs::write(top.join("d.txt"), "d\n").unwrap();
    act(
        &mut r,
        &repo,
        sync(vec![top.join("d.txt")], "detached work", false),
    );
    r.say("d.txt committed?", g(&top, &["log", "-1", "--format=%s"]));
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g09_double_click_and_busy() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g09",
        "Sync pressed twice quickly; Fetch pressed during a Sync",
    );
    reset_remote(&url, "g09");
    let top = clone_of(&url, "g09-mine");
    fs::write(top.join("a.txt"), "a\n").unwrap();
    let repo = open(&top, false);
    let first = repo.run(sync(vec![top.join("a.txt")], "a", false));
    let second = repo.run(sync(vec![top.join("a.txt")], "a", false));
    let fetch = repo.run(Action::Fetch);
    r.say(
        "first / second / fetch accepted",
        format!("{first:?} / {second:?} / {fetch:?}"),
    );
    let o = within(|| repo.take_outcome());
    r.say(
        "outcome",
        format!("{:?}", o.map(|(o, _)| o.result.map(|s| short(&s)))),
    );
    r.say("note", "a refused run returns false; Workspace::branches() ignores it, so the click does nothing and says nothing");
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g10_rejecting_hook_and_bad_url() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g10",
        "a pre-push hook refuses; then a remote that doesn't exist",
    );
    reset_remote(&url, "g10");
    let top = clone_of(&url, "g10-mine");
    let hook = top.join(".git/hooks/pre-push");
    fs::write(
        &hook,
        "#!/bin/sh\necho 'pre-push: tests failed' >&2\nexit 1\n",
    )
    .unwrap();
    let _ = Command::new("chmod").arg("+x").arg(&hook).status();
    fs::write(top.join("a.txt"), "a\n").unwrap();
    let repo = open(&top, false);
    act(&mut r, &repo, sync(vec![top.join("a.txt")], "a", false));
    r.say("committed anyway", g(&top, &["log", "-1", "--format=%s"]));
    fs::remove_file(&hook).unwrap();
    g(
        &top,
        &[
            "remote",
            "set-url",
            "origin",
            &url.replace(".git", "-does-not-exist.git"),
        ],
    );
    act(&mut r, &repo, sync(vec![], "", false));
    act(&mut r, &repo, Action::Fetch);
}

#[test]
#[ignore = "torture: needs ACKY_TORTURE_REMOTE"]
fn g11_stash_pop_index_refusal() {
    let Some(url) = remote_url() else { return };
    let mut r = Report::new(
        "g11",
        "staged + unstaged edits to one file, they changed another: does Update put both back?",
    );
    reset_remote(&url, "g11");
    let top = clone_of(&url, "g11-mine");
    let other = clone_of(&url, "g11-theirs");
    commit_file(&other, "theirs.txt", "t\n", "theirs");
    git_isolated(&other, &["push", "-q"]);
    fs::write(top.join("shared.txt"), "line 1\nSTAGED\nline 3\n").unwrap();
    git_isolated(&top, &["add", "shared.txt"]);
    fs::write(top.join("shared.txt"), "line 1\nSTAGED\nline 3\nUNSTAGED\n").unwrap();
    let repo = open(&top, false);
    act(&mut r, &repo, Action::Update { rebase: false });
    r.say("status after", short(&g(&top, &["status", "--short"])));
    r.say("stash list", short(&g(&top, &["stash", "list"])));
}
