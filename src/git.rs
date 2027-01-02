//! The repository behind a project (#14): which commit HEAD is, the
//! branch, the branches (local and remote, with upstreams and ahead/behind
//! counts), recently checked-out ones, and each file's text at HEAD for the
//! gutter's change markers (#16, #25). Branch actions (checkout, new,
//! rename, delete, merge, rebase, fetch, pull, push) run here too and
//! report git's own message when it refuses.
//!
//! It runs the `git` command (as the plan proposes), reads on one thread
//! and actions on another (#160), so SSH, credential helpers, hooks and
//! worktrees behave as in the terminal, the UI never waits, and a slow
//! action never holds up the status bar. Actions can be stopped. `GIT_OPTIONAL_LOCKS=0` keeps these
//! read-only calls from taking the index lock a running `git` might need.
//! The handle is cheap to clone.

pub mod clone;
pub mod conflict;
pub mod history;
pub mod locked;
pub mod review;
pub mod rollback;
pub mod stash;
#[cfg(test)]
mod torture;
pub mod work;
pub mod worktree;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

/// A file's last committed text, as far as the gutter cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// Still asking git.
    Loading,
    /// Not tracked (or ignored, or outside the repository): no markers.
    Untracked,
    /// Tracked but new since HEAD: every line is added.
    New,
    /// The text at HEAD.
    Text(Arc<String>),
}

/// A branch, local or remote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// Short name: `main`, `feat/login`, or `origin/main` for a remote one.
    pub name: String,
    pub remote: bool,
    /// The checked-out branch.
    pub current: bool,
    /// `origin/main`, for a local branch that tracks one.
    pub upstream: Option<String>,
    /// Commits to push and to pull, against the upstream.
    pub ahead: usize,
    pub behind: usize,
    /// The upstream was deleted on the remote.
    pub gone: bool,
}

/// Something to do to the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Check out a local branch, a remote one (as a new tracking branch),
    /// or any revision (detached). Refused when it would leave commits on
    /// no branch behind (#167).
    Checkout(String),
    /// Check out, leaving a detached HEAD's commits behind (#167).
    CheckoutLeaving(String),
    /// Create `name` from `from` (or HEAD), checking it out if asked.
    NewBranch {
        name: String,
        from: Option<String>,
        checkout: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    /// Delete a local branch (`force` also deletes unmerged work).
    Delete {
        name: String,
        force: bool,
    },
    /// Merge a branch into the current one.
    Merge(String),
    /// Rebase the current branch onto another.
    RebaseOnto(String),
    /// Check a branch out and rebase it onto the current one.
    CheckoutAndRebase(String),
    /// Fetch every remote (pruning deleted branches).
    Fetch,
    /// Pull the current branch, or fast-forward another from its upstream.
    Pull(String),
    /// Push a branch to its upstream (setting one on `origin` if none).
    Push(String),
    /// Commit the ticked files (#15), then push if asked.
    Commit {
        message: String,
        paths: Vec<PathBuf>,
        amend: bool,
        push: bool,
    },
    /// Push from the Push dialog, with its options.
    PushWith {
        branch: String,
        force_with_lease: bool,
        set_upstream: bool,
    },
    /// Update Project: stash, pull (rebase or merge), restore.
    Update {
        rebase: bool,
    },
    /// Sync (#144): commit `paths` (if any) with `message`, update the
    /// current branch (as Update Project does) and push it.
    Sync {
        message: String,
        paths: Vec<PathBuf>,
        rebase: bool,
    },
    /// Go on with an Update (or, with `push`, a Sync) that stopped because
    /// the upstream was rewritten (#164): `rebase` puts my commits onto
    /// theirs (git's fork-point drops what they took out), else merge.
    Resume {
        rebase: bool,
        push: bool,
    },
    /// Delete `branch`, whose upstream was deleted after it was merged into
    /// `onto`: check out `onto`, update it, then delete (#173).
    DeleteMerged {
        branch: String,
        onto: String,
    },
    /// Save a conflicted file's resolution and mark it resolved (#17).
    Resolve {
        path: PathBuf,
        content: String,
    },
    /// Stash every change (#65).
    Stash {
        message: String,
        untracked: bool,
    },
    /// Put a stash's changes back, then delete it if `pop`.
    StashApply {
        hash: String,
        pop: bool,
    },
    StashDrop {
        hash: String,
    },
    /// Put files back as they are at HEAD, as `planned` (#66).
    Rollback {
        target: rollback::Target,
        planned: Vec<rollback::Item>,
    },
    /// Finish the merge, rebase, cherry-pick or revert (#17).
    Continue,
    /// Give it up and go back to before it (#17).
    Abort,
    /// Add a worktree (#17).
    AddWorktree {
        path: PathBuf,
        branch: String,
        new: bool,
    },
    /// Remove a linked worktree (#17).
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
}

impl Action {
    /// What's happening, for the status bar.
    pub fn label(&self) -> String {
        let short = |r: &str| {
            r.strip_prefix("refs/remotes/")
                .or_else(|| r.strip_prefix("refs/heads/"))
                .unwrap_or(r)
                .to_owned()
        };
        match self {
            Action::Checkout(b) | Action::CheckoutLeaving(b) => {
                format!("Checking out {}", short(b))
            }
            Action::NewBranch { name, .. } => format!("Creating {name}"),
            Action::Rename { to, .. } => format!("Renaming to {to}"),
            Action::Delete { name, .. } | Action::DeleteMerged { branch: name, .. } => {
                format!("Deleting {name}")
            }
            Action::Merge(b) => format!("Merging {}", short(b)),
            Action::RebaseOnto(b) => format!("Rebasing onto {}", short(b)),
            Action::CheckoutAndRebase(b) => format!("Rebasing {b}"),
            Action::Fetch => "Fetching".to_owned(),
            Action::Pull(b) => format!("Updating {b}"),
            Action::Push(b) => format!("Pushing {b}"),
            Action::Commit { push: false, .. } => "Committing".to_owned(),
            Action::Commit { push: true, .. } => "Committing and pushing".to_owned(),
            Action::PushWith { branch, .. } => format!("Pushing {branch}"),
            Action::Update { .. } => "Updating the project".to_owned(),
            Action::Sync { .. } | Action::Resume { push: true, .. } => "Syncing".to_owned(),
            Action::Resume { push: false, .. } => "Updating the project".to_owned(),
            Action::Resolve { path, .. } => format!(
                "Resolving {}",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            Action::Stash { .. } => "Stashing".to_owned(),
            Action::StashApply { .. } => "Applying the stash".to_owned(),
            Action::StashDrop { .. } => "Dropping the stash".to_owned(),
            Action::Rollback { .. } => "Rolling back".to_owned(),
            Action::Continue => "Continuing".to_owned(),
            Action::Abort => "Aborting".to_owned(),
            Action::AddWorktree { branch, .. } => format!("Adding a worktree for {branch}"),
            Action::RemoveWorktree { .. } => "Removing the worktree".to_owned(),
        }
    }
}

/// How an action went: git's message either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub action: Action,
    pub result: Result<String, String>,
    /// Git's own words, when the error above was made shorter (#170).
    pub raw: Option<String>,
}

#[derive(Default)]
struct State {
    /// The repository's top folder; None until found, or if there isn't one.
    top: Option<PathBuf>,
    /// Looked for the repository (whether found or not).
    checked: bool,
    /// There's a `.git` but git can't read it (#161): why, with a hint.
    damaged: Option<String>,
    /// Why the last status failed, if it did (#161).
    status_error: Option<String>,
    /// Why listing the branches failed, if it did.
    branches_error: Option<String>,
    head: Option<String>,
    branch: Option<String>,
    /// HEAD is a commit, not a branch (#167).
    detached: bool,
    bases: HashMap<PathBuf, Base>,
    /// Bumped when HEAD or any base changes.
    version: u64,
    /// Branches, once listed (after the first `load_branches`). Shared,
    /// not copied, with the popup every frame (#171).
    branches: Option<Arc<Vec<Branch>>>,
    /// Local branches checked out recently, newest first (from the reflog).
    recent: Vec<String>,
    /// The action running now, and since when.
    busy: Option<(Action, std::time::Instant)>,
    /// The last action's outcome, until taken.
    outcome: Option<Outcome>,
    /// Changed files (#15), once listed.
    changes: Option<Vec<work::Change>>,
    /// Paths git ignores (#7), from the same listing.
    ignored: Option<Vec<PathBuf>>,
    /// A merge, rebase… in progress (#17), as of the last status.
    operation: Option<conflict::Operation>,
    /// That operation was left half-recorded (#166).
    stale: bool,
    /// Files and lines changed since HEAD (#136), as of the last status.
    stat: Option<work::DiffStat>,
    /// What a rejected push does (from the settings).
    sync: work::Sync,
    /// Actions finished. A read that began before one finished is older
    /// than what the action wrote, and is dropped.
    finished: u64,
}

type ReadJob = Box<dyn FnOnce(&Path) + Send>;
enum Job {
    Read(ReadJob),
    Refresh,
    Base(PathBuf),
    Branches,
    Status,
}

/// Reads (status, branches, bases, logs) run on one thread and actions on
/// another (#160), so a slow hook or a remote that doesn't answer holds up
/// only the action, never the status bar, gutter or Commit tool.
#[derive(Clone)]
pub struct Repo {
    state: Arc<Mutex<State>>,
    jobs: Sender<Job>,
    actions: Sender<Action>,
    /// Set to stop the running action.
    stop: Arc<AtomicBool>,
}

/// The git executable: PATH first, then where macOS and Homebrew put it
/// (an app started from the Dock gets a bare PATH).
fn git_binary() -> PathBuf {
    let on_path = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("git"))
            .find(|p| p.is_file())
    });
    on_path
        .or_else(|| {
            [
                "/usr/bin/git",
                "/opt/homebrew/bin/git",
                "/usr/local/bin/git",
            ]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("git"))
}

/// Run git in `dir`. Ok(stdout) on success, Err(stderr or why) otherwise.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_path(dir, args, None)
}

fn git_path(dir: &Path, args: &[&str], path: Option<&Path>) -> Result<Vec<u8>, String> {
    git_env(dir, args, path, &[])
}

/// `git` with extra environment variables (e.g. `GIT_EDITOR=true` so
/// `rebase --continue` takes the message as it is).
fn git_env(
    dir: &Path,
    args: &[&str],
    path: Option<&Path>,
    env: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let mut cmd = command(dir);
    let remote = talks_to_remote(args);
    if remote {
        // A remote that stops answering fails instead of hanging (#160):
        // HTTPS gives up below 1 KB/s for 30 s, SSH after 15 s to connect
        // or a minute of silence, unless the user set their own ssh.
        cmd.args([
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            "http.lowSpeedTime=30",
        ]);
        // ssh asks for a passphrase or a new host key on a terminal the
        // app may have been started from; this makes it fail instead.
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        // The config that matters, in one call: the user's ssh, remotes'
        // addresses, proxies and address rewrites.
        let config = command(dir)
            .args([
                "config",
                "--get-regexp",
                r"^(core\.sshcommand|remote\..*\.url|http\.(.*\.)?proxy|url\..*\.insteadof)$",
            ])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let own_ssh = std::env::var_os("GIT_SSH_COMMAND").is_some()
            || std::env::var_os("GIT_SSH").is_some()
            || config.lines().any(|l| l.starts_with("core.sshcommand "));
        // An HTTPS host that never accepts the connection would take the
        // system's connect timeout (75 s on macOS); git has no setting for
        // it (#173). Not behind a proxy, or with addresses rewritten.
        let proxied = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
            .iter()
            .any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()))
            || config
                .lines()
                .any(|l| l.starts_with("http.") || l.starts_with("url."));
        if !proxied {
            for (host, port) in https_hosts(&config, args) {
                reachable(&host, port, CONNECT_TIMEOUT)?;
            }
        }
        if !own_ssh {
            cmd.env(
                "GIT_SSH_COMMAND",
                "ssh -o ConnectTimeout=15 -o ServerAliveInterval=15 -o ServerAliveCountMax=4",
            );
        }
    }
    if locked::only_looks(args) {
        locked::lock_down(&mut cmd, dir, true);
    }
    cmd.envs(env.iter().copied());
    cmd.args(args).args(path);
    let stop = STOP.with(|s| s.borrow().clone());
    let out = match stop {
        // On the action thread: Stop works, and a remote has a deadline.
        Some(stop) => wait_or_stop(cmd, &stop, remote.then_some(REMOTE_DEADLINE))?,
        None => cmd.output().map_err(|e| e.to_string())?,
    };
    if out.status.success() {
        Ok(out.stdout)
    } else {
        // Both streams: conflicts and hook messages often go to stdout.
        let err = String::from_utf8_lossy(&out.stderr);
        let std = String::from_utf8_lossy(&out.stdout);
        Err(format!("{}\n{}", err.trim(), std.trim()).trim().to_owned())
    }
}

/// How long an HTTPS remote has to accept a connection (#173).
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// The HTTPS hosts (and ports) git `args` would reach, given the remotes'
/// addresses in `config` (`git config --get-regexp` lines): the remotes
/// named in `args`, every remote for `--all`, else `origin`; and any
/// address given outright.
fn https_hosts(config: &str, args: &[&str]) -> Vec<(String, u16)> {
    let remotes: Vec<(&str, &str)> = config
        .lines()
        .filter_map(|l| {
            let (key, url) = l.split_once(' ')?;
            let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
            Some((name, url.trim()))
        })
        .collect();
    let mut urls: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| a.starts_with("https://"))
        .collect();
    let named: Vec<&str> = remotes
        .iter()
        .filter(|(n, _)| args.contains(n))
        .map(|(_, u)| *u)
        .collect();
    if !named.is_empty() {
        urls.extend(named);
    } else if args.contains(&"--all") {
        urls.extend(remotes.iter().map(|(_, u)| *u));
    } else if urls.is_empty() {
        urls.extend(
            remotes
                .iter()
                .filter(|(n, _)| *n == "origin")
                .map(|(_, u)| *u),
        );
    }
    let mut hosts: Vec<(String, u16)> = urls
        .iter()
        .filter_map(|u| {
            let rest = u.strip_prefix("https://")?;
            let authority = rest.split('/').next()?;
            let authority = authority.rsplit('@').next()?;
            // `host`, `host:port`, `[v6]` or `[v6]:port`.
            let (host, port) = match authority.strip_prefix('[') {
                Some(v6) => {
                    let (host, after) = v6.split_once(']')?;
                    (host, after.strip_prefix(':'))
                }
                None => match authority.split_once(':') {
                    Some((host, port)) => (host, Some(port)),
                    None => (authority, None),
                },
            };
            let port = port.map_or(Some(443), |p| p.parse().ok())?;
            (!host.is_empty()).then(|| (host.to_owned(), port))
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// Whether `host:port` accepts a connection within `timeout`, in words if not.
fn reachable(host: &str, port: u16, timeout: std::time::Duration) -> Result<(), String> {
    use std::net::{TcpStream, ToSocketAddrs};
    let addresses: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| {
            format!("Couldn't find {host}: {e}. Check your connection, or the remote's address.")
        })?
        .collect();
    let mut last = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(_) => return Ok(()),
            Err(e) => last = Some(e),
        }
    }
    Err(format!(
        "Couldn't reach {host}{}. Check your connection, or the remote's address.",
        last.map(|e| format!(" ({e})")).unwrap_or_default()
    ))
}

/// How long one fetch, pull or push may take in all.
const REMOTE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(600);

thread_local! {
    /// Set on the action thread: git it runs stops when this is set.
    static STOP: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

/// Whether git `args` reach a remote (and so can wait on the network).
fn talks_to_remote(args: &[&str]) -> bool {
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        if word == "-c" {
            words.next();
        } else if !word.starts_with('-') {
            return matches!(word, "fetch" | "pull" | "push" | "ls-remote");
        }
    }
    false
}

/// Run `cmd` in its own process group (hooks, ssh and credential helpers
/// with it) until it ends, `stop` is set or `deadline` passes.
fn wait_or_stop(
    mut cmd: Command,
    stop: &AtomicBool,
    deadline: Option<std::time::Duration>,
) -> Result<std::process::Output, String> {
    use std::time::{Duration, Instant};
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let child = cmd.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(child.wait_with_output());
    });
    let start = Instant::now();
    let why = loop {
        match finished.recv_timeout(Duration::from_millis(25)) {
            Ok(out) => return out.map_err(|e| e.to_string()),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("git vanished".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if stop.load(Ordering::Relaxed) {
            break "Stopped".to_owned();
        }
        if let Some(d) = deadline
            && start.elapsed() > d
        {
            break format!(
                "Gave up after {} minutes: the remote is still not done",
                d.as_secs() / 60
            );
        }
    };
    // TERM first, so git removes its lock files; KILL if it lingers.
    #[cfg(unix)]
    if let Some(group) = rustix::process::Pid::from_raw(pid as i32) {
        use rustix::process::{Signal, kill_process_group};
        let _ = kill_process_group(group, Signal::TERM);
        if finished.recv_timeout(Duration::from_secs(2)).is_err() {
            let _ = kill_process_group(group, Signal::KILL);
            let _ = finished.recv_timeout(Duration::from_secs(2));
        }
    }
    Err(why)
}

/// Git, ready to run in `dir` without asking anything in a terminal.
fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(git_binary());
    cmd.arg("-C").arg(dir);
    // Tests never run the user's git config, hooks or signing.
    #[cfg(test)]
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"]);
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        // No terminal to type a password into: fail instead of hanging
        // (credential helpers and the keychain still work).
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null());
    cmd
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).trim_end().to_owned()
}

/// What a checkout refused for leaving commits behind says (#167).
pub const LEAVES_COMMITS: &str = "on no branch, and checking out would leave them behind";

/// The local branch for remote branch `remote` (`origin/feat/x`,
/// `my/fork/feat/x`): the name after its remote, the longest remote name
/// that fits, since remote names can hold a `/` too (#168).
fn local_name(top: &Path, remote: &str) -> String {
    let remotes = git(top, &["remote"]).map(text).unwrap_or_default();
    remotes
        .lines()
        .filter_map(|r| remote.strip_prefix(r)?.strip_prefix('/'))
        .min_by_key(|rest| rest.len())
        .or_else(|| remote.split_once('/').map(|(_, n)| n))
        .unwrap_or(remote)
        .to_owned()
}

/// Whether `name` can be a branch's name, in words if not (#168).
fn valid_branch_name(top: &Path, name: &str) -> Result<(), String> {
    if name.starts_with('-') || git(top, &["check-ref-format", "--branch", name]).is_err() {
        return Err(format!(
            "'{name}' isn't a valid branch name: no spaces, no leading '-', and none of ~ ^ : ? * [ \\ or '..'."
        ));
    }
    Ok(())
}

/// The top folder of the repository containing `root`, if any, and why
/// git can't read it when there's a `.git` it can't use (#161): a corrupt
/// HEAD or config, or a `.git` file pointing at a folder that's gone.
fn find_top(root: &Path) -> (Option<PathBuf>, Option<String>) {
    match git(root, &["rev-parse", "--show-toplevel"]) {
        Ok(out) => (PathBuf::from(text(out)).canonicalize().ok(), None),
        Err(e) if root.ancestors().any(|d| d.join(".git").exists()) => (None, Some(with_hint(e))),
        Err(_) => (None, None),
    }
}

/// Git's message made short (#170): `hint:` lines and boilerplate left
/// out, and known cases said plainly. The full text stays in the Activity
/// log.
pub(crate) fn tidy(err: &str) -> String {
    let lines = || err.lines().map(str::trim);
    if err.contains("gpg failed to sign the data") {
        let why = lines().find_map(|l| {
            let l = l
                .strip_prefix("error: gpg failed to sign the data: ")
                .unwrap_or(l);
            l.strip_prefix("gpg: ")
        });
        return format!(
            "Git couldn't sign the commit{}. Check user.signingkey, or turn off commit.gpgsign.",
            why.map(|w| format!(" (gpg: {})", w.split(" [GNUPG:]").next().unwrap_or(w)))
                .unwrap_or_default()
        );
    }
    if let Some(r) =
        lines().find_map(|l| l.strip_prefix("Your configuration specifies to merge with the ref '"))
    {
        let r = r.split('\'').next().unwrap_or(r);
        return format!(
            "{} no longer exists on the remote.",
            r.strip_prefix("refs/heads/").unwrap_or(r)
        );
    }
    if err.contains("There is no tracking information for the current branch") {
        return "This branch has no upstream to update from yet: push it first (Sync does both)."
            .into();
    }
    if err.contains("refusing to update checked out branch") {
        return "The remote is a repository with that branch checked out, so git won't push to it. Push to a bare repository, or to another branch.".into();
    }
    if err.contains("untracked working tree files would be overwritten") {
        let files: Vec<&str> = err
            .lines()
            .filter(|l| l.starts_with('\t'))
            .map(str::trim)
            .collect();
        return format!(
            "Files git isn't tracking are in the way of what came in: {}. Move or delete them, then try again.",
            files.join(", ")
        );
    }
    const BOILERPLATE: &[&str] = &[
        "Please make sure you have the correct access rights",
        "and the repository exists.",
    ];
    err.lines()
        .filter(|l| !l.trim_start().starts_with("hint:") && !BOILERPLATE.contains(&l.trim()))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// Git's message, with what to do about it when it's a known breakage.
pub(crate) fn with_hint(err: String) -> String {
    match hint(&err) {
        Some(h) => format!("{err}\n\n{h}"),
        None => err,
    }
}

/// What to do about a damaged or locked repository, from git's message.
fn hint(err: &str) -> Option<&'static str> {
    let e = err.to_ascii_lowercase();
    Some(if e.contains("index.lock") && e.contains("file exists") {
        "Another git may be running. If none is (a crash can leave the lock behind), \
         delete .git/index.lock and try again."
    } else if e.contains("index file smaller than expected")
        || e.contains("index file corrupt")
        || e.contains("bad signature")
    {
        "The index (.git/index) is damaged. Deleting it and running git reset rebuilds it \
         from HEAD; your files are kept."
    } else if e.contains("bad config line") || e.contains("bad config variable") {
        "Git can't read its config: fix the line it names."
    } else if e.contains("packed-refs") {
        "The list of branches (.git/packed-refs) is damaged: fix or remove the line it names."
    } else if e.contains("bad object")
        || e.contains("bad tree")
        || e.contains("unable to read tree")
        || e.contains("unable to parse commit")
        || e.contains("does not point to a valid object")
        || e.contains("packfile")
        || e.contains("loose object")
    {
        "Some of the repository's data is missing or damaged. Run git fsck to see what, \
         then fetch it again from the remote or clone afresh."
    } else if e.contains("refusing to merge unrelated histories") {
        "Your repository and the remote's were started separately and share no commits. \
         To bring theirs in anyway, run git pull --allow-unrelated-histories; or push \
         yours to a new branch."
    } else if e.contains("not a git repository") {
        "There's a .git here, but git can't read it: a damaged .git/HEAD, or a .git file \
         pointing at a folder that's gone."
    } else {
        return None;
    })
}

/// The file's base: its text at HEAD, New, or Untracked.
fn read_base(top: &Path, rel: &str) -> Base {
    match git(top, &["cat-file", "blob", &format!("HEAD:{rel}")]) {
        Ok(bytes) => Base::Text(Arc::new(String::from_utf8_lossy(&bytes).into_owned())),
        // Tracked (staged) but not in HEAD, or no commits yet.
        Err(_)
            if git(
                top,
                &[
                    "--literal-pathspecs",
                    "ls-files",
                    "--error-unmatch",
                    "--",
                    rel,
                ],
            )
            .is_ok() =>
        {
            Base::New
        }
        Err(_) => Base::Untracked,
    }
}

/// Every branch, local then remote, sorted by name.
fn load_branches(top: &Path) -> Result<Vec<Branch>, String> {
    // The full upstream, shortened below: `upstream:short` says
    // `remotes/origin/main` when a local branch is called `origin/main` too.
    let format = "%(refname)%00%(HEAD)%00%(upstream)%00%(upstream:track,nobracket)";
    let out = git(
        top,
        &[
            "for-each-ref",
            &format!("--format={format}"),
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    let mut branches: Vec<Branch> = String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\0');
            let refname = f.next()?;
            let head = f.next()? == "*";
            let upstream = f.next().filter(|u| !u.is_empty()).map(|u| {
                u.strip_prefix("refs/remotes/")
                    .or_else(|| u.strip_prefix("refs/heads/"))
                    .unwrap_or(u)
                    .to_owned()
            });
            let track = f.next().unwrap_or_default();
            let (name, remote) = if let Some(n) = refname.strip_prefix("refs/heads/") {
                (n.to_owned(), false)
            } else {
                let n = refname.strip_prefix("refs/remotes/")?;
                // `origin/HEAD` is a pointer, not a branch.
                if n.ends_with("/HEAD") {
                    return None;
                }
                (n.to_owned(), true)
            };
            let count = |word: &str| {
                track
                    .split(", ")
                    .find_map(|p| p.strip_prefix(word)?.trim().parse::<usize>().ok())
                    .unwrap_or(0)
            };
            Some(Branch {
                name,
                remote,
                current: head,
                upstream,
                ahead: count("ahead "),
                behind: count("behind "),
                gone: track == "gone",
            })
        })
        .collect();
    // A new repository's branch has no commits yet, so no ref to list
    // (#165): it's still the current one.
    if !branches.iter().any(|b| b.current)
        && let Ok(name) = git(top, &["symbolic-ref", "--short", "-q", "HEAD"]).map(text)
        && !name.is_empty()
        && git(top, &["rev-parse", "-q", "--verify", "HEAD"]).is_err()
    {
        branches.push(Branch {
            name,
            remote: false,
            current: true,
            upstream: None,
            ahead: 0,
            behind: 0,
            gone: false,
        });
    }
    branches.sort_by(|a, b| a.remote.cmp(&b.remote).then(a.name.cmp(&b.name)));
    Ok(branches)
}

/// Local branches checked out recently, newest first, from the reflog.
fn load_recent(top: &Path, branches: &[Branch]) -> Vec<String> {
    let Ok(out) = git(
        top,
        &["reflog", "show", "--format=%gs", "-n", "300", "HEAD"],
    ) else {
        return Vec::new();
    };
    let mut recent: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(&out).lines() {
        let Some(rest) = line.strip_prefix("checkout: moving from ") else {
            continue;
        };
        let Some((_, to)) = rest.rsplit_once(" to ") else {
            continue;
        };
        if branches.iter().any(|b| !b.remote && b.name == to) && !recent.iter().any(|r| r == to) {
            recent.push(to.to_owned());
        }
        if recent.len() >= 10 {
            break;
        }
    }
    recent
}

/// Do `action`; Ok(git's message) or Err(why it refused).
fn run(
    top: &Path,
    action: &Action,
    branches: &[Branch],
    sync: work::Sync,
) -> Result<String, String> {
    let ok = |out: Vec<u8>| text(out);
    // From HEAD, not the list: a branch with no commits yet isn't listed
    // (#165), but it's the branch a first commit lands on.
    let current = git(top, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(text)
        .filter(|b| !b.is_empty());
    // Update Project updates the current branch, so only its push retries.
    let sync_here = |b: &str| {
        if current.as_deref() == Some(b) {
            sync
        } else {
            work::Sync {
                retry: false,
                ..sync
            }
        }
    };
    match action {
        // What's typed never reaches git as an option (#168): names and
        // revisions come after `--end-of-options`, and new names are checked.
        Action::Checkout(target) | Action::CheckoutLeaving(target) => {
            // Commits made on a detached HEAD belong to no branch: leaving
            // them is asked about first (#167).
            if matches!(action, Action::Checkout(_)) && current.is_none() {
                let orphans = git(
                    top,
                    &[
                        "log",
                        "--format=%h %s",
                        "HEAD",
                        "--not",
                        "--branches",
                        "--remotes",
                        "--tags",
                    ],
                )
                .map(text)
                .unwrap_or_default();
                if !orphans.is_empty() {
                    let n = orphans.lines().count();
                    return Err(format!(
                        "{n} commit{} {LEAVES_COMMITS}:\n{}",
                        if n == 1 { " is" } else { "s are" },
                        orphans.lines().take(5).collect::<Vec<_>>().join("\n")
                    ));
                }
            }
            let local = |name: &str| branches.iter().any(|b| !b.remote && b.name == name);
            // The popup names a remote branch in full, as a local branch
            // can be called `origin/main` too; a typed one by its short name.
            let remote = target.strip_prefix("refs/remotes/").or_else(|| {
                (!local(target) && branches.iter().any(|b| b.remote && &b.name == target))
                    .then_some(target.as_str())
            });
            if let Some(remote) = remote {
                // A remote branch: its local one, made to track it if new.
                let name = local_name(top, remote);
                if local(&name) {
                    git(top, &["switch", "--end-of-options", &name]).map(ok)
                } else {
                    let full = format!("refs/remotes/{remote}");
                    git(
                        top,
                        &["switch", "-c", &name, "--track", "--end-of-options", &full],
                    )
                    .map(ok)
                }
            } else if let Some(name) = target
                .strip_prefix("refs/heads/")
                .or(local(target).then_some(target.as_str()))
            {
                git(top, &["switch", "--end-of-options", name]).map(ok)
            } else {
                // A tag or revision: detached.
                git(top, &["switch", "--detach", "--end-of-options", target]).map(ok)
            }
        }
        Action::NewBranch {
            name,
            from,
            checkout,
        } => {
            valid_branch_name(top, name)?;
            let start = from.as_deref().unwrap_or("HEAD");
            if *checkout {
                git(top, &["switch", "-c", name, "--end-of-options", start]).map(ok)
            } else {
                git(top, &["branch", "--end-of-options", name, start]).map(ok)
            }
        }
        Action::Rename { from, to } => {
            valid_branch_name(top, to)?;
            git(top, &["branch", "-m", "--end-of-options", from, to]).map(ok)
        }
        Action::Delete { name, force } => git(
            top,
            &[
                "branch",
                if *force { "-D" } else { "-d" },
                "--end-of-options",
                name,
            ],
        )
        .map(ok),
        Action::DeleteMerged { branch, onto } => {
            work::delete_merged(top, branch, onto, sync.rebase)
        }
        Action::Merge(b) => git(top, &["merge", "--no-edit", "--end-of-options", b]).map(ok),
        Action::RebaseOnto(b) => git(top, &["rebase", "--end-of-options", b]).map(ok),
        Action::CheckoutAndRebase(b) => {
            let onto = current.ok_or("No current branch to rebase onto")?;
            git(top, &["rebase", "--end-of-options", &onto, b]).map(ok)
        }
        Action::Fetch => git(top, &["fetch", "--all", "--prune"]).map(ok),
        Action::Pull(b) => {
            if current.as_deref() == Some(b.as_str()) {
                work::update(top, sync.rebase)
            } else {
                // Fast-forward another branch from its upstream without
                // checking it out.
                // The upstream's remote and branch as git has them, not
                // split at the first `/` (#168): a remote can be `my/fork`,
                // and the upstream can be a local branch (remote `.`).
                let format = "--format=%(upstream:remotename)%00%(upstream:remoteref)";
                let up = git(top, &["for-each-ref", format, &format!("refs/heads/{b}")])
                    .map(text)
                    .unwrap_or_default();
                let (remote, branch) = up
                    .split_once('\0')
                    .filter(|(r, b)| !r.is_empty() && !b.is_empty())
                    .ok_or_else(|| format!("{b} has no upstream to update from"))?;
                git(top, &["fetch", remote, &format!("{branch}:refs/heads/{b}")]).map(ok)
            }
        }
        Action::Commit {
            message,
            paths,
            amend,
            push,
        } => {
            let done = work::commit(top, message, paths, *amend)?;
            if !*push {
                return Ok(done);
            }
            let branch = current
                .clone()
                .ok_or("Committed, but there's no branch to push (detached HEAD)")?;
            let upstream = work::has_upstream(top, &branch);
            work::push_synced(top, &branch, false, !upstream, sync_here(&branch))
                .map(|p| format!("{done}\n{p}"))
                .map_err(|e| format!("Committed, but the push failed:\n{e}"))
        }
        Action::PushWith {
            branch,
            force_with_lease,
            set_upstream,
        } => work::push_synced(
            top,
            branch,
            *force_with_lease,
            *set_upstream,
            sync_here(branch),
        ),
        Action::Update { rebase } => work::update(top, *rebase),
        Action::Resume { rebase, push } => {
            let branch = current
                .clone()
                .ok_or("There's no branch to update (detached HEAD)")?;
            if *push {
                work::sync_anyway(top, &branch, *rebase)
            } else {
                work::update_anyway(top, *rebase)
            }
        }
        Action::Sync {
            message,
            paths,
            rebase,
        } => {
            let branch = current
                .clone()
                .ok_or("There's no branch to sync (detached HEAD)")?;
            if paths.is_empty() {
                return work::sync(top, &branch, *rebase);
            }
            let done = work::commit(top, message, paths, false)?;
            work::sync(top, &branch, *rebase)
                .map(|s| format!("{done}\n{s}"))
                .map_err(|e| format!("Committed, but the sync stopped:\n{e}"))
        }
        Action::Resolve { path, content } => {
            conflict::resolve(top, path, content).map(|()| "Resolved".to_owned())
        }
        Action::Stash { message, untracked } => stash::save(top, message, *untracked),
        Action::StashApply { hash, pop } => stash::apply(top, hash, *pop),
        Action::StashDrop { hash } => stash::drop(top, hash),
        Action::Rollback { target, planned } => rollback::run(top, target, planned),
        Action::Continue => conflict::continue_op(top),
        Action::Abort => conflict::abort(top),
        Action::AddWorktree { path, branch, new } => worktree::add(top, path, branch, *new),
        Action::RemoveWorktree { path, force } => {
            let list = worktree::list(top)?;
            let wt = list
                .iter()
                .find(|w| w.path == *path)
                .ok_or("That worktree no longer exists")?;
            worktree::remove(top, wt, *force)
        }
        Action::Push(b) => {
            // Its upstream was deleted on the remote: pushing would bring
            // it back, so that's asked about (#164).
            if let Some(gone) = branches
                .iter()
                .find(|x| !x.remote && &x.name == b && x.gone)
            {
                let merged = work::merged_into_default(top, b)
                    .map(|d| format!("\n{}{d}.", work::MERGED_INTO))
                    .unwrap_or_default();
                return Err(format!(
                    "{} {}: it was deleted there (a merged pull request?). Nothing was pushed.{merged}",
                    gone.upstream.as_deref().unwrap_or(b),
                    work::GONE
                ));
            }
            let has_upstream = branches
                .iter()
                .any(|x| !x.remote && &x.name == b && x.upstream.is_some());
            work::push_synced(top, b, false, !has_upstream, sync_here(b))
        }
    }
}

impl Repo {
    /// Watch the repository containing `root` (if any). The first lookup
    /// runs at once; `wake` repaints when answers arrive.
    pub fn open(root: &Path, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let wake = Arc::new(wake);
        let (jobs, rx) = mpsc::channel::<Job>();
        let (actions, action_rx) = mpsc::channel::<Action>();
        let (found, lookup) = mpsc::channel::<()>();
        let stop = Arc::new(AtomicBool::new(false));
        let shared = state.clone();
        let root = root.to_path_buf();
        let read_wake = wake.clone();
        std::thread::spawn(move || {
            let wake = read_wake;
            let (top, damaged) = find_top(&root);
            if let Ok(mut s) = shared.lock() {
                s.top.clone_from(&top);
                s.damaged = damaged;
                s.checked = true;
            }
            let _ = found.send(());
            wake();
            let mut top = top;
            while let Ok(job) = rx.recv() {
                // Refresh (on focus and every two seconds) looks again when
                // there's no repository or its `.git` has gone (#162):
                // `git init` after opening, or `rm -rf .git`.
                if matches!(job, Job::Refresh)
                    && top.as_ref().is_none_or(|t| !t.join(".git").exists())
                {
                    let (now, damaged) = find_top(&root);
                    let same = shared.lock().is_ok_and(|s| s.damaged == damaged);
                    if now != top || !same {
                        top.clone_from(&now);
                        if let Ok(mut s) = shared.lock() {
                            let (sync, finished) = (s.sync, s.finished);
                            *s = State {
                                top: now,
                                damaged,
                                checked: true,
                                sync,
                                finished,
                                busy: s.busy.take(),
                                version: s.version + 1,
                                ..State::default()
                            };
                        }
                        wake();
                    }
                }
                let Some(top) = top.clone() else {
                    continue; // not a repository (yet)
                };
                let began = shared.lock().map_or(0, |s| s.finished);
                match job {
                    Job::Read(read) => {
                        read(&top);
                        wake();
                    }
                    Job::Refresh => {
                        let head = git(&top, &["rev-parse", "HEAD"]).ok().map(text);
                        let named = git(&top, &["symbolic-ref", "--short", "-q", "HEAD"])
                            .ok()
                            .map(text)
                            .filter(|b| !b.is_empty());
                        let detached = named.is_none() && head.is_some();
                        let branch =
                            named.or_else(|| head.as_ref().map(|h| h.chars().take(7).collect()));
                        let Ok(mut s) = shared.lock() else { return };
                        if s.finished != began {
                            continue;
                        }
                        if s.head != head || s.branch != branch {
                            // A new commit or checkout: every base is stale.
                            if s.head != head {
                                s.bases.clear();
                            }
                            s.head = head;
                            s.branch = branch;
                            s.detached = detached;
                            s.version += 1;
                            let listed = s.branches.is_some();
                            drop(s);
                            if listed {
                                // Keep a shown list in step with outside checkouts.
                                let branches = load_branches(&top);
                                let recent =
                                    load_recent(&top, branches.as_deref().unwrap_or_default());
                                if let Ok(mut s) = shared.lock()
                                    && s.finished == began
                                {
                                    s.branches_error =
                                        branches.as_ref().err().cloned().map(with_hint);
                                    s.branches = Some(Arc::new(branches.unwrap_or_default()));
                                    s.recent = recent;
                                }
                            }
                            wake();
                        }
                    }
                    Job::Branches => {
                        let branches = load_branches(&top);
                        let recent = load_recent(&top, branches.as_deref().unwrap_or_default());
                        if let Ok(mut s) = shared.lock()
                            && s.finished == began
                        {
                            s.branches_error = branches.as_ref().err().cloned().map(with_hint);
                            s.branches = Some(Arc::new(branches.unwrap_or_default()));
                            s.recent = recent;
                            s.version += 1;
                        }
                        wake();
                    }
                    Job::Status => {
                        let status = work::status_and_ignored(&top);
                        let status_error = status
                            .as_ref()
                            .err()
                            .cloned()
                            .map(with_hint)
                            .or_else(|| work::broken_submodules(&top));
                        let (changes, ignored) = status.ok().unzip();
                        let operation = conflict::operation(&top);
                        let stale = operation.is_some() && conflict::stale(&top);
                        let stat = changes.as_deref().map(|c| work::diff_stat(&top, c));
                        if let Ok(mut s) = shared.lock()
                            && s.finished == began
                            && (s.changes != changes
                                || s.status_error != status_error
                                || s.ignored != ignored
                                || s.operation != operation
                                || s.stale != stale
                                || s.stat != stat)
                        {
                            s.changes = changes;
                            s.status_error = status_error;
                            s.ignored = ignored;
                            s.operation = operation;
                            s.stale = stale;
                            s.stat = stat;
                            s.version += 1;
                            drop(s);
                            wake();
                        }
                    }
                    Job::Base(path) => {
                        let Ok(rel) = path.strip_prefix(&top) else {
                            if let Ok(mut s) = shared.lock() {
                                s.bases.insert(path, Base::Untracked);
                            }
                            continue;
                        };
                        let rel = rel.to_string_lossy().replace('\\', "/");
                        let base = read_base(&top, &rel);
                        if let Ok(mut s) = shared.lock() {
                            if s.finished == began {
                                s.bases.insert(path, base);
                            } else {
                                // HEAD may have moved: asked again next time.
                                s.bases.remove(&path);
                            }
                            s.version += 1;
                        }
                        wake();
                    }
                }
            }
        });
        let shared = state.clone();
        let stopper = stop.clone();
        std::thread::spawn(move || {
            STOP.with(|s| *s.borrow_mut() = Some(stopper.clone()));
            // Actions wait for the lookup; none come without a repository.
            if lookup.recv().is_err() {
                return;
            }
            while let Ok(action) = action_rx.recv() {
                let Some(top) = shared.lock().ok().and_then(|s| s.top.clone()) else {
                    if let Ok(mut s) = shared.lock() {
                        s.busy = None;
                        s.outcome = Some(Outcome {
                            action,
                            result: Err("This folder is no longer a Git repository".into()),
                            raw: None,
                        });
                    }
                    wake();
                    continue;
                };
                let branches = load_branches(&top).unwrap_or_default();
                let sync = shared.lock().map(|s| s.sync).unwrap_or_default();
                stopper.store(false, Ordering::Relaxed);
                let result = run(&top, &action, &branches, sync);
                // Short and plain for the notice; git's own words kept.
                let raw = result
                    .as_ref()
                    .err()
                    .filter(|raw| tidy(raw) != raw.trim())
                    .cloned();
                let result = result.map_err(|e| with_hint(tidy(&e)));
                // What follows only reads: Stop doesn't apply to it.
                stopper.store(false, Ordering::Relaxed);
                let status = work::status_and_ignored(&top);
                let status_error = status
                    .as_ref()
                    .err()
                    .cloned()
                    .map(with_hint)
                    .or_else(|| work::broken_submodules(&top));
                let (changes, ignored) = status.ok().unzip();
                let operation = conflict::operation(&top);
                let stale = operation.is_some() && conflict::stale(&top);
                let stat = changes.as_deref().map(|c| work::diff_stat(&top, c));
                // Afterwards: fresh HEAD, branch, list and bases.
                let head = git(&top, &["rev-parse", "HEAD"]).ok().map(text);
                let named = git(&top, &["symbolic-ref", "--short", "-q", "HEAD"])
                    .ok()
                    .map(text)
                    .filter(|b| !b.is_empty());
                let detached = named.is_none() && head.is_some();
                let branch = named.or_else(|| head.as_ref().map(|h| h.chars().take(7).collect()));
                let branches = load_branches(&top);
                let recent = load_recent(&top, branches.as_deref().unwrap_or_default());
                if let Ok(mut s) = shared.lock() {
                    if s.head != head {
                        s.bases.clear();
                    }
                    s.head = head;
                    s.branch = branch;
                    s.detached = detached;
                    s.branches_error = branches.as_ref().err().cloned().map(with_hint);
                    s.branches = Some(Arc::new(branches.unwrap_or_default()));
                    s.status_error = status_error;
                    s.recent = recent;
                    s.busy = None;
                    s.changes = changes;
                    s.ignored = ignored;
                    s.operation = operation;
                    s.stale = stale;
                    s.stat = stat;
                    s.outcome = Some(Outcome {
                        action,
                        result,
                        raw,
                    });
                    s.finished += 1;
                    s.version += 1;
                }
                wake();
            }
        });
        let repo = Self {
            state,
            jobs,
            actions,
            stop,
        };
        repo.refresh();
        repo
    }

    /// Run a read-only operation on the repository worker. Dropping the receiver
    /// discards its result when the user switches files or closes the viewer.
    pub fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
    ) -> mpsc::Receiver<Result<T, String>> {
        let (send, recv) = mpsc::channel();
        let _ = self.jobs.send(Job::Read(Box::new(move |top| {
            let _ = send.send(f(top));
        })));
        recv
    }

    pub fn head(&self) -> Option<String> {
        self.state.lock().ok()?.head.clone()
    }

    /// Check HEAD and the branch again. A new HEAD invalidates cached bases.
    pub fn refresh(&self) {
        let _ = self.jobs.send(Job::Refresh);
    }

    /// Forget one file's base (it was committed, staged or checked out
    /// outside the app without HEAD moving, e.g. `git add`).
    pub fn forget(&self, path: &Path) {
        if let Ok(mut s) = self.state.lock()
            && s.bases.remove(path).is_some()
        {
            s.version += 1;
        }
    }

    /// The file's base, asking git the first time.
    pub fn base(&self, path: &Path) -> Base {
        let Ok(mut s) = self.state.lock() else {
            return Base::Untracked;
        };
        if s.checked && s.top.is_none() {
            return Base::Untracked;
        }
        if let Some(b) = s.bases.get(path) {
            return b.clone();
        }
        s.bases.insert(path.to_path_buf(), Base::Loading);
        drop(s);
        let _ = self.jobs.send(Job::Base(path.to_path_buf()));
        Base::Loading
    }

    /// List the branches again (the popup opening, Fetch finishing).
    pub fn load_branches(&self) {
        let _ = self.jobs.send(Job::Branches);
    }

    /// The branches, once listed.
    pub fn branches(&self) -> Option<Arc<Vec<Branch>>> {
        self.state.lock().ok().and_then(|s| s.branches.clone())
    }

    /// Recently checked-out local branches, newest first.
    pub fn recent(&self) -> Vec<String> {
        self.state
            .lock()
            .map(|s| s.recent.clone())
            .unwrap_or_default()
    }

    /// Start an action, one at a time: while another runs it's refused,
    /// with why, to be said where it was asked for (#169). Collect the
    /// result with [`Repo::take_outcome`].
    pub fn run(&self, action: Action) -> Result<(), String> {
        let Ok(mut s) = self.state.lock() else {
            return Err("Git isn't available".into());
        };
        if let Some((running, since)) = &s.busy {
            return Err(format!(
                "{} didn't start: Git is busy ({}…, {} s). Try again when it's done, or stop it from the status bar.",
                action.label(),
                running.label(),
                since.elapsed().as_secs()
            ));
        }
        // Before the lookup finishes the job just waits its turn.
        if s.checked && s.top.is_none() {
            return Err("This folder isn't a Git repository".into());
        }
        s.busy = Some((action.clone(), std::time::Instant::now()));
        drop(s);
        self.actions
            .send(action)
            .map_err(|_| "Git isn't available".to_owned())
    }

    /// Stop the running action (#160): git and what it started are ended,
    /// and the action fails with "Stopped".
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// How long the running action has been going.
    pub fn busy_for(&self) -> Option<std::time::Duration> {
        let s = self.state.lock().ok()?;
        s.busy.as_ref().map(|(_, since)| since.elapsed())
    }

    /// What a push the remote rejects for being behind should do.
    pub fn set_sync(&self, sync: work::Sync) {
        if let Ok(mut s) = self.state.lock() {
            s.sync = sync;
        }
    }

    /// The action running now.
    pub fn busy(&self) -> Option<Action> {
        self.state
            .lock()
            .ok()
            .and_then(|s| s.busy.as_ref().map(|(a, _)| a.clone()))
    }

    /// List the changed files again (the Commit tool showing, a save).
    pub fn load_status(&self) {
        let _ = self.jobs.send(Job::Status);
    }

    /// The repository's top folder, once found.
    pub fn top(&self) -> Option<PathBuf> {
        self.state.lock().ok().and_then(|s| s.top.clone())
    }

    /// A merge, rebase, cherry-pick or revert in progress.
    pub fn operation(&self) -> Option<conflict::Operation> {
        self.state.lock().ok().and_then(|s| s.operation)
    }

    /// HEAD is on a commit, not a branch: new commits belong to no
    /// branch (#167).
    pub fn detached(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.detached)
    }

    /// The operation in progress was left half-recorded (#166).
    pub fn stale_operation(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.stale)
    }

    /// The changed files, once listed.
    pub fn changes(&self) -> Option<Vec<work::Change>> {
        self.state.lock().ok().and_then(|s| s.changes.clone())
    }

    /// Files and lines changed since HEAD, text files only (#136).
    pub fn diff_stat(&self) -> Option<work::DiffStat> {
        self.state.lock().ok().and_then(|s| s.stat)
    }

    /// The paths git ignores, once listed (#7).
    pub fn ignored(&self) -> Option<Vec<PathBuf>> {
        self.state.lock().ok().and_then(|s| s.ignored.clone())
    }

    /// The last action's outcome, once.
    pub fn take_outcome(&self) -> Option<Outcome> {
        self.state.lock().ok().and_then(|mut s| s.outcome.take())
    }

    /// The branch (or short commit when detached), once known.
    pub fn branch(&self) -> Option<String> {
        self.state.lock().ok().and_then(|s| s.branch.clone())
    }

    /// Changes whenever HEAD, the branch or a base changes.
    pub fn version(&self) -> u64 {
        self.state.lock().map_or(0, |s| s.version)
    }

    /// There's a `.git` git can't read (#161): git's message and a hint.
    pub fn damaged(&self) -> Option<String> {
        self.state.lock().ok()?.damaged.clone()
    }

    /// Why the changes couldn't be listed, when they couldn't (#161).
    pub fn status_error(&self) -> Option<String> {
        self.state.lock().ok()?.status_error.clone()
    }

    /// Why the branches couldn't be listed, when they couldn't (#161).
    pub fn branches_error(&self) -> Option<String> {
        self.state.lock().ok()?.branches_error.clone()
    }

    /// The project is inside a repository (None until known).
    pub fn is_repo(&self) -> Option<bool> {
        let s = self.state.lock().ok()?;
        s.checked.then_some(s.top.is_some())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    /// Run git for a test repository, isolated from the user's config
    /// (no global hooks, signing or identity).
    pub fn git_isolated(dir: &Path, args: &[&str]) {
        let out = Command::new(git_binary())
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A repository with `main.go` committed.
    pub fn repo(name: &str) -> tempfile::TempDir {
        let dir = tempfile::Builder::new().prefix(name).tempdir().unwrap();
        git_isolated(dir.path(), &["init", "-q", "-b", "main"]);
        fs::write(
            dir.path().join("main.go"),
            "package main\n\nfunc main() {\n}\n",
        )
        .unwrap();
        git_isolated(dir.path(), &["add", "."]);
        git_isolated(dir.path(), &["commit", "-q", "-m", "first"]);
        dir
    }

    fn until<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn bases_come_from_head_and_follow_commits() {
        let dir = repo("acky-git-");
        let root = dir.path().canonicalize().unwrap();
        let repo = Repo::open(&root, || {});
        let main = root.join("main.go");
        let base = until(|| match repo.base(&main) {
            Base::Loading => None,
            b => Some(b),
        });
        assert_eq!(
            base,
            Base::Text(Arc::new("package main\n\nfunc main() {\n}\n".into()))
        );
        assert_eq!(until(|| repo.branch()), "main");
        // An untracked file has no markers; a staged new one is all new.
        fs::write(root.join("new.go"), "package main\n").unwrap();
        let new = root.join("new.go");
        let wait = |p: &Path| until(|| Some(repo.base(p)).filter(|b| *b != Base::Loading));
        assert_eq!(wait(&new), Base::Untracked);
        git_isolated(&root, &["add", "new.go"]);
        repo.forget(&new);
        assert_eq!(wait(&new), Base::New);
        // A commit moves HEAD: bases are read again.
        fs::write(&main, "package main\n").unwrap();
        git_isolated(&root, &["commit", "-qam", "second"]);
        let before = repo.version();
        repo.refresh();
        until(|| (repo.version() != before).then_some(()));
        assert_eq!(wait(&main), Base::Text(Arc::new("package main\n".into())));
    }

    /// Run an action and wait for its outcome.
    fn act(repo: &Repo, action: Action) -> Result<String, String> {
        repo.run(action.clone()).unwrap();
        let outcome = until(|| repo.take_outcome());
        assert_eq!(outcome.action, action);
        outcome.result
    }

    fn names(repo: &Repo) -> Vec<(String, bool, usize, usize)> {
        let before = repo.version();
        repo.load_branches();
        until(|| (repo.version() != before).then_some(()));
        until(|| repo.branches())
            .iter()
            .map(|b| (b.name.clone(), b.current, b.ahead, b.behind))
            .collect()
    }

    #[test]
    fn branches_checkouts_and_refusals() {
        let dir = repo("acky-branches-");
        let root = dir.path().canonicalize().unwrap();
        // A "remote": a bare clone, with origin/main ahead by one commit.
        let remote = tempfile::tempdir().unwrap();
        git_isolated(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        git_isolated(
            &root,
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        git_isolated(&root, &["push", "-q", "-u", "origin", "main"]);
        git_isolated(&root, &["branch", "feat/login"]);
        git_isolated(&root, &["push", "-q", "origin", "feat/login"]);
        git_isolated(&root, &["branch", "-D", "feat/login"]);
        let repo = Repo::open(&root, || {});

        // New branch, checked out; recent lists it first.
        act(
            &repo,
            Action::NewBranch {
                name: "fix/typo".into(),
                from: None,
                checkout: true,
            },
        )
        .unwrap();
        assert_eq!(until(|| repo.branch()), "fix/typo");
        fs::write(root.join("main.go"), "package main\n// typo fixed\n").unwrap();
        git_isolated(&root, &["commit", "-qam", "fix"]);
        act(&repo, Action::Checkout("main".into())).unwrap();
        assert_eq!(repo.recent(), ["main", "fix/typo"]);

        // A remote branch checks out as a new tracking branch.
        act(&repo, Action::Fetch).unwrap();
        act(&repo, Action::Checkout("origin/feat/login".into())).unwrap();
        assert_eq!(until(|| repo.branch()), "feat/login");
        let list = names(&repo);
        assert!(
            list.contains(&("feat/login".into(), true, 0, 0)),
            "{list:?}"
        );
        assert!(list.iter().any(|b| b.0 == "origin/main"));

        // Ahead of the upstream after a local commit.
        act(&repo, Action::Checkout("main".into())).unwrap();
        fs::write(root.join("new.txt"), "x\n").unwrap();
        git_isolated(&root, &["add", "new.txt"]);
        git_isolated(&root, &["commit", "-qm", "local"]);
        assert!(names(&repo).contains(&("main".into(), true, 1, 0)));

        // Git refuses: local changes that a checkout would overwrite. The
        // branch stays and the reason comes back.
        fs::write(root.join("main.go"), "package main\n// my work\n").unwrap();
        let err = act(&repo, Action::Checkout("fix/typo".into())).unwrap_err();
        assert!(err.contains("would be overwritten"), "{err}");
        assert_eq!(repo.branch().as_deref(), Some("main"));
        git_isolated(&root, &["checkout", "--", "main.go"]);

        // Rename; delete refuses unmerged work until forced.
        act(
            &repo,
            Action::Rename {
                from: "fix/typo".into(),
                to: "fix/spelling".into(),
            },
        )
        .unwrap();
        let err = act(
            &repo,
            Action::Delete {
                name: "fix/spelling".into(),
                force: false,
            },
        )
        .unwrap_err();
        assert!(err.contains("not fully merged"), "{err}");
        act(&repo, Action::Merge("fix/spelling".into())).unwrap();
        act(
            &repo,
            Action::Delete {
                name: "fix/spelling".into(),
                force: false,
            },
        )
        .unwrap();
        assert!(!names(&repo).iter().any(|b| b.0.starts_with("fix/")));

        // A revision checks out detached; the name is the short hash.
        act(&repo, Action::Checkout("HEAD~1".into())).unwrap();
        assert_eq!(until(|| repo.branch()).len(), 7);
    }

    #[test]
    fn folders_outside_a_repository_have_no_markers() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repo::open(dir.path(), || {});
        assert!(!until(|| repo.is_repo()));
        assert_eq!(repo.base(&dir.path().join("x.go")), Base::Untracked);
    }

    /// A repository on `main` with a bare remote, a clone of it that has
    /// pushed one more commit, and the repository's own watcher.
    fn behind_remote(
        name: &str,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        tempfile::TempDir,
        tempfile::TempDir,
        PathBuf,
        Repo,
    ) {
        let dir = repo(name);
        let root = dir.path().canonicalize().unwrap();
        let remote = tempfile::tempdir().unwrap();
        git_isolated(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        let url = remote.path().to_str().unwrap();
        git_isolated(&root, &["remote", "add", "origin", url]);
        git_isolated(&root, &["push", "-q", "-u", "origin", "main"]);
        let other = tempfile::tempdir().unwrap();
        let clone = other.path().join("clone");
        git_isolated(other.path(), &["clone", "-q", url, "clone"]);
        fs::write(clone.join("theirs.txt"), "t\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "Theirs"]);
        git_isolated(&clone, &["push", "-q"]);
        let repo = Repo::open(&root, || {});
        (dir, root, remote, other, clone, repo)
    }

    const SYNC_ON: work::Sync = work::Sync {
        retry: true,
        rebase: true,
    };

    #[test]
    fn commit_and_push_syncs_when_behind() {
        let (_d, root, _r, _o, _clone, repo) = behind_remote("acky-commit-sync-");
        repo.set_sync(SYNC_ON);
        fs::write(root.join("mine.txt"), "m\n").unwrap();
        let out = act(
            &repo,
            Action::Commit {
                message: "Mine".into(),
                paths: vec![root.join("mine.txt")],
                amend: false,
                push: true,
            },
        )
        .unwrap();
        assert!(out.contains(work::SYNCED), "{out}");
        let log = text(git(&root, &["log", "--format=%s", "origin/main"]).unwrap());
        assert!(log.contains("Mine") && log.contains("Theirs"), "{log}");
    }

    #[test]
    fn pushing_another_branch_never_syncs() {
        let (_d, root, _r, _o, clone, repo) = behind_remote("acky-other-sync-");
        repo.set_sync(SYNC_ON);
        // feat on the remote moves on; our feat has its own commit.
        git_isolated(&root, &["branch", "feat"]);
        git_isolated(&root, &["push", "-q", "-u", "origin", "feat"]);
        git_isolated(&clone, &["fetch", "-q"]);
        git_isolated(&clone, &["switch", "-q", "feat"]);
        fs::write(clone.join("f.txt"), "f\n").unwrap();
        git_isolated(&clone, &["add", "."]);
        git_isolated(&clone, &["commit", "-qm", "Feat theirs"]);
        git_isolated(&clone, &["push", "-q"]);
        git_isolated(&root, &["switch", "-q", "feat"]);
        fs::write(root.join("g.txt"), "g\n").unwrap();
        git_isolated(&root, &["add", "."]);
        git_isolated(&root, &["commit", "-qm", "Feat mine"]);
        git_isolated(&root, &["switch", "-q", "main"]);
        let main_before = text(git(&root, &["rev-parse", "main"]).unwrap());
        let err = act(&repo, Action::Push("feat".into())).unwrap_err();
        assert!(err.contains("[rejected]"), "{err}");
        assert_eq!(
            text(git(&root, &["rev-parse", "main"]).unwrap()),
            main_before
        );
    }

    #[test]
    fn pull_on_the_current_branch_updates_with_local_commits() {
        let (_d, root, _r, _o, _clone, repo) = behind_remote("acky-pull-sync-");
        repo.set_sync(SYNC_ON);
        fs::write(root.join("mine.txt"), "m\n").unwrap();
        git_isolated(&root, &["add", "."]);
        git_isolated(&root, &["commit", "-qm", "Mine"]);
        act(&repo, Action::Pull("main".into())).unwrap();
        let log = text(git(&root, &["log", "--format=%s"]).unwrap());
        assert!(log.contains("Mine") && log.contains("Theirs"), "{log}");
    }

    /// #160: while an action waits on a slow hook, status, branches and
    /// bases still answer at once, and Stop ends the hook with the commit.
    #[cfg(unix)]
    #[test]
    fn reads_answer_while_a_hook_hangs_and_stop_ends_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo("acky-hook-");
        let root = dir.path().canonicalize().unwrap();
        let hook = root.join(".git/hooks/pre-commit");
        fs::write(&hook, "#!/bin/sh\nsleep 60\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("main.go"), "package main\n").unwrap();
        let repo = Repo::open(&root, || {});
        until(|| repo.branch());
        repo.run(Action::Commit {
            message: "slow".into(),
            paths: vec![root.join("main.go")],
            amend: false,
            push: false,
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let asked = Instant::now();
        repo.load_status();
        until(|| repo.changes().filter(|c| !c.is_empty()));
        assert_eq!(names(&repo)[0].0, "main");
        let main = root.join("main.go");
        until(|| Some(repo.base(&main)).filter(|b| *b != Base::Loading));
        assert!(
            asked.elapsed() < Duration::from_secs(2),
            "{:?}",
            asked.elapsed()
        );
        assert!(repo.busy().is_some(), "{:?}", repo.take_outcome());
        let why = repo.run(Action::Fetch).unwrap_err();
        assert!(
            why.starts_with("Fetching didn't start: Git is busy (Committing…"),
            "{why}"
        );
        repo.stop();
        let stopped = Instant::now();
        let outcome = until(|| repo.take_outcome());
        assert_eq!(outcome.result, Err("Stopped".into()));
        assert!(stopped.elapsed() < Duration::from_secs(3));
        assert!(repo.busy().is_none());
        assert!(!root.join(".git/index.lock").exists());
        // Nothing was committed, and the next action runs.
        fs::remove_file(&hook).unwrap();
        assert!(act(&repo, Action::Checkout("main".into())).is_ok());
    }

    /// #160: a remote that never answers: reads go on, Stop ends the fetch.
    #[cfg(unix)]
    #[test]
    fn stop_ends_a_fetch_that_never_answers() {
        let dir = repo("acky-dead-remote-");
        let root = dir.path().canonicalize().unwrap();
        git_isolated(
            &root,
            &["remote", "add", "origin", "ssh://git@example.invalid/x.git"],
        );
        git_isolated(&root, &["config", "core.sshCommand", "sleep 60 #"]);
        let repo = Repo::open(&root, || {});
        until(|| repo.branch());
        repo.run(Action::Fetch).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let asked = Instant::now();
        repo.load_status();
        until(|| repo.changes());
        assert!(asked.elapsed() < Duration::from_secs(2));
        assert!(repo.busy_for().unwrap() >= Duration::from_millis(300));
        repo.stop();
        let outcome = until(|| repo.take_outcome());
        assert_eq!(outcome.result, Err("Stopped".into()));
    }

    #[test]
    fn what_reaches_a_remote() {
        assert!(talks_to_remote(&["fetch", "--all"]));
        assert!(talks_to_remote(&["-c", "x=y", "push", "origin", "main"]));
        assert!(talks_to_remote(&["pull", "--rebase"]));
        assert!(!talks_to_remote(&["status"]));
        assert!(!talks_to_remote(&["-c", "fetch=1", "log"]));
    }

    /// #161: damage git can't read is reported, with a hint, not hidden as
    /// "Not a Git repository" or an endless spinner.
    #[test]
    fn damaged_repositories_say_what_is_wrong() {
        // HEAD garbage, and a broken config: there's a .git, git can't read it.
        for (name, file, text) in [
            ("acky-bad-head-", "HEAD", "garbage\n"),
            ("acky-bad-config-", "config", "[core\n\tbroken = \n[[[\n"),
        ] {
            let dir = repo(name);
            let root = dir.path().canonicalize().unwrap();
            fs::write(root.join(".git").join(file), text).unwrap();
            let r = Repo::open(&root, || {});
            until(|| r.is_repo());
            assert_eq!(r.is_repo(), Some(false));
            let why = r.damaged().expect(name);
            assert!(why.contains("fatal:"), "{why}");
            assert!(why.lines().count() > 2, "with a hint: {why}");
        }
        // A folder with no .git anywhere is just not a repository.
        let plain = tempfile::tempdir().unwrap();
        let r = Repo::open(plain.path(), || {});
        until(|| r.is_repo());
        assert_eq!(r.damaged(), None);

        // A corrupt index: status fails, and says so.
        let dir = repo("acky-bad-index-");
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join(".git/index"), "DIRC").unwrap();
        let r = Repo::open(&root, || {});
        until(|| r.is_repo());
        r.load_status();
        let why = until(|| r.status_error());
        assert!(why.contains("index file smaller than expected"), "{why}");
        assert!(why.contains("rebuilds it"), "{why}");
        assert!(r.changes().is_none());

        // Garbage in packed-refs: the branch list says why it's empty.
        let dir = repo("acky-bad-packed-");
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join(".git/packed-refs"), "zzzz\n").unwrap();
        let r = Repo::open(&root, || {});
        until(|| r.is_repo());
        r.load_branches();
        let why = until(|| r.branches_error());
        assert!(why.contains("packed-refs"), "{why}");
    }

    /// #161: one branch pointing at a missing commit leaves the rest of the
    /// log alone.
    #[test]
    fn the_log_leaves_out_a_broken_branch() {
        let dir = repo("acky-bad-ref-");
        let root = dir.path().canonicalize().unwrap();
        fs::write(
            root.join(".git/refs/heads/broken"),
            "1234567890123456789012345678901234567890\n",
        )
        .unwrap();
        let (commits, skipped) = history::log(&root, &history::Filter::default()).unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(skipped, ["broken"]);
    }

    #[test]
    fn hints_for_common_damage() {
        let lock = "fatal: Unable to create '/x/.git/index.lock': File exists.\n\nAnother git process seems to be running";
        assert!(with_hint(lock.into()).contains("delete .git/index.lock"));
        assert!(
            with_hint("fatal: bad config line 9 in file .git/config".into())
                .contains("fix the line")
        );
        assert_eq!(
            with_hint("fatal: something else".into()),
            "fatal: something else"
        );
    }

    /// #165: a new repository (no commits yet) is on its branch, not
    /// detached: Sync makes the first commit, says plainly that there's no
    /// remote, and once there is one pushes and sets the upstream.
    #[test]
    fn a_new_repository_syncs_its_first_commit() {
        let dir = tempfile::Builder::new()
            .prefix("acky-unborn-")
            .tempdir()
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        git_isolated(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("a.txt"), "a\n").unwrap();
        let repo = Repo::open(&root, || {});
        until(|| repo.is_repo());
        let list = names(&repo);
        assert_eq!(list, [("main".to_owned(), true, 0, 0)]);
        let why = work::outgoing(&root, "main").unwrap_err();
        assert!(why.contains("no commits yet"), "{why}");
        let sync = |paths: Vec<PathBuf>| Action::Sync {
            message: "first".into(),
            paths,
            rebase: false,
        };
        let why = act(&repo, sync(vec![root.join("a.txt")])).unwrap_err();
        assert!(why.starts_with("Committed"), "{why}");
        assert!(why.contains("no remote to push to"), "{why}");
        let remote = tempfile::tempdir().unwrap();
        git_isolated(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        git_isolated(
            &root,
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        act(&repo, sync(vec![])).unwrap();
        assert!(work::has_upstream(&root, "main"));
    }

    /// #168: typed names never reach git as options; names with `/` in
    /// them (a local `origin/main`, a remote called `my/fork`) go where
    /// they should.
    #[test]
    fn names_are_never_options_and_slashes_are_not_split() {
        let dir = repo("acky-names-");
        let root = dir.path().canonicalize().unwrap();
        let remote = tempfile::tempdir().unwrap();
        git_isolated(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        let url = remote.path().to_str().unwrap();
        git_isolated(&root, &["remote", "add", "origin", url]);
        git_isolated(&root, &["remote", "add", "my/fork", url]);
        git_isolated(&root, &["push", "-q", "-u", "origin", "main"]);
        git_isolated(&root, &["push", "-q", "origin", "main:feat/x"]);
        git_isolated(&root, &["fetch", "-q", "my/fork"]);
        let repo = Repo::open(&root, || {});
        until(|| repo.branch());
        let head = || repo.branch().unwrap();
        for typed in ["--discard-changes", "-f", "--orphan"] {
            assert!(
                act(&repo, Action::Checkout(typed.into())).is_err(),
                "{typed}"
            );
            assert_eq!(head(), "main", "{typed}");
        }
        for name in ["-D", "--all", "a b", "x..y"] {
            let new = Action::NewBranch {
                name: name.into(),
                from: None,
                checkout: true,
            };
            let why = act(&repo, new).unwrap_err();
            assert!(why.contains("isn't a valid branch name"), "{why}");
        }
        // A local branch called origin/main, beside the remote's.
        git_isolated(&root, &["branch", "origin/main"]);
        let up = || {
            names(&repo);
            repo.branches()
                .unwrap()
                .iter()
                .find(|b| b.name == "main" && !b.remote)
                .unwrap()
                .upstream
                .clone()
        };
        assert_eq!(up().as_deref(), Some("origin/main"));
        act(&repo, Action::Checkout("origin/main".into())).unwrap();
        assert_eq!(head(), "origin/main", "the local one");
        act(&repo, Action::Checkout("refs/remotes/origin/main".into())).unwrap();
        assert_eq!(head(), "main", "the remote one's local branch");
        // A remote whose name has a slash.
        act(
            &repo,
            Action::Checkout("refs/remotes/my/fork/feat/x".into()),
        )
        .unwrap();
        assert_eq!(head(), "feat/x");
        // Updating a branch whose upstream is another local branch.
        act(&repo, Action::Checkout("main".into())).unwrap();
        git_isolated(&root, &["branch", "--track", "local-up", "main"]);
        act(&repo, Action::Pull("local-up".into())).unwrap();
    }

    /// #167: commits on a detached HEAD aren't left behind without asking.
    #[test]
    fn leaving_a_detached_heads_commits_is_asked_about() {
        let dir = repo("acky-detached-");
        let root = dir.path().canonicalize().unwrap();
        let repo = Repo::open(&root, || {});
        until(|| repo.branch());
        act(&repo, Action::Checkout("HEAD".into())).unwrap();
        until(|| repo.detached().then_some(()));
        // Nothing of its own yet: leaving is fine.
        act(&repo, Action::Checkout("main".into())).unwrap();
        assert!(!repo.detached());
        act(&repo, Action::Checkout("HEAD".into())).unwrap();
        fs::write(root.join("main.go"), "package main\n").unwrap();
        git_isolated(&root, &["commit", "-qam", "on no branch"]);
        let why = act(&repo, Action::Checkout("main".into())).unwrap_err();
        assert!(why.contains(LEAVES_COMMITS), "{why}");
        assert!(why.contains("on no branch"), "the commit is named: {why}");
        assert!(repo.detached(), "still there");
        act(&repo, Action::CheckoutLeaving("main".into())).unwrap();
        assert_eq!(repo.branch().as_deref(), Some("main"));
    }

    /// #170: git's raw messages made short.
    #[test]
    fn git_messages_are_made_short() {
        let gpg = "error: gpg failed to sign the data:\ngpg: skipped \"Test <t@e>\": No secret key\n[GNUPG:] INV_SGNR 9 Test <t@e>\n[GNUPG:] FAILURE sign 17\ngpg: signing failed: No secret key\nfatal: failed to write commit object";
        assert_eq!(
            tidy(gpg),
            "Git couldn't sign the commit (gpg: skipped \"Test <t@e>\": No secret key). Check user.signingkey, or turn off commit.gpgsign."
        );
        let gone = "Your configuration specifies to merge with the ref 'refs/heads/main'\nfrom the remote, but no such ref was fetched.";
        assert_eq!(tidy(gone), "main no longer exists on the remote.");
        let missing = "ERROR: Repository not found.\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.";
        assert_eq!(
            tidy(missing),
            "ERROR: Repository not found.\nfatal: Could not read from remote repository."
        );
        let in_way = "error: The following untracked working tree files would be overwritten by merge:\n\tnew.txt\n\tother.txt\nPlease move or remove them before you merge.\nAborting";
        assert!(tidy(in_way).contains("in the way of what came in: new.txt, other.txt"));
        assert_eq!(tidy("fatal: x\nhint: do y\nhint: or z"), "fatal: x");
    }

    /// #173: a submodule whose git data is gone is reported, though status
    /// (which ignores submodules) still lists the changes.
    #[test]
    fn a_broken_submodule_is_reported() {
        let sub = repo("acky-sub-");
        let dir = repo("acky-super-");
        let root = dir.path().canonicalize().unwrap();
        let url = sub.path().to_str().unwrap();
        git_isolated(
            &root,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                url,
                "vendor/sub",
            ],
        );
        git_isolated(&root, &["commit", "-qm", "sub"]);
        assert_eq!(work::broken_submodules(&root), None);
        fs::remove_dir_all(root.join(".git/modules")).unwrap();
        let why = work::broken_submodules(&root).unwrap();
        assert!(
            why.starts_with("The submodule vendor/sub is missing its git data"),
            "{why}"
        );
        let r = Repo::open(&root, || {});
        until(|| r.is_repo());
        r.load_status();
        let shown = until(|| r.status_error());
        assert!(shown.contains("git submodule update --init"), "{shown}");
        assert!(r.changes().is_some(), "the changes still list");
    }

    /// #173: which HTTPS hosts a network command reaches.
    #[test]
    fn https_hosts_a_command_reaches() {
        let config = "core.sshcommand ssh\n\
            remote.origin.url https://github.com/a/b.git\n\
            remote.my.fork.url https://user@git.example.com:8443/x.git\n\
            remote.ssh.url git@github.com:a/b.git\n\
            remote.v6.url https://[::1]:9000/r";
        let h = |args: &[&str]| https_hosts(config, args);
        assert_eq!(h(&["fetch", "origin"]), [("github.com".to_owned(), 443)]);
        assert_eq!(
            h(&["pull", "--rebase"]),
            [("github.com".to_owned(), 443)],
            "origin"
        );
        assert_eq!(
            h(&["push", "my.fork", "main"]),
            [("git.example.com".to_owned(), 8443)]
        );
        assert_eq!(h(&["push", "ssh", "main"]), [], "ssh isn't checked here");
        assert_eq!(
            h(&["fetch", "--all", "--prune"]),
            [
                ("::1".to_owned(), 9000),
                ("git.example.com".to_owned(), 8443),
                ("github.com".to_owned(), 443)
            ]
        );
        assert_eq!(
            h(&["ls-remote", "https://h.example/r"]),
            [("h.example".to_owned(), 443)]
        );
    }

    /// #173: a host that never accepts the connection is given up on.
    #[test]
    fn an_unreachable_host_is_given_up_on() {
        let start = Instant::now();
        // A non-routable address: the connection is never answered.
        let why = reachable("10.255.255.1", 443, Duration::from_millis(300)).unwrap_err();
        assert!(why.starts_with("Couldn't reach 10.255.255.1"), "{why}");
        assert!(start.elapsed() < Duration::from_secs(3));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        reachable("127.0.0.1", port, Duration::from_secs(1)).unwrap();
    }
}
