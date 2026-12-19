//! `git clone` with progress, and `git init` (#69).

use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{command, git};

/// Addresses with a password or token in them are refused: git would write
/// it into the new repository's config.
pub fn check_address(address: &str) -> Result<(), String> {
    let address = address.trim();
    if address.is_empty() {
        return Err("Enter the repository's address.".into());
    }
    let after = address.split_once("://").map_or("", |(_, rest)| rest);
    let host = after.split('/').next().unwrap_or_default();
    let user = host.rsplit_once('@').map_or("", |(user, _)| user);
    // Git keeps remote URLs in .git/config; credentials there have a talent for
    // outliving intentions.
    let token = ["ghp_", "gho_", "ghs_", "github_pat_", "glpat-"];
    if user.contains(':') || token.iter().any(|t| user.starts_with(t)) {
        return Err(
            "The address has a password or token in it, which Git would save in the project. \
             Take it out: Git will use its own sign-in."
                .into(),
        );
    }
    Ok(())
}

/// Clone into `to`, showing git's progress lines, until done or `stop`.
pub fn clone(
    address: &str,
    to: &Path,
    stop: &AtomicBool,
    show: &dyn Fn(String),
) -> Result<(), String> {
    check_address(address)?;
    let mut cmd = command(to.parent().unwrap_or(to));
    cmd.args(["clone", "--progress", "--", address.trim()])
        .arg(to)
        // Nor does ssh ask in a terminal we may have been started from.
        .env("SSH_ASKPASS_REQUIRE", "force")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // Clone may launch ssh and credential helpers; cancellation should stop the
    // entire little family.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| format!("Couldn't run git: {e}"))?;
    let mut pipe = child.stderr.take().expect("piped");
    let (tx, chunks) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(n @ 1..) = pipe.read(&mut buffer) {
            if tx.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut output = Output::default();
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            #[cfg(unix)]
            if let Some(group) = rustix::process::Pid::from_raw(child.id() as i32) {
                use rustix::process::{Signal, kill_process_group};
                let _ = kill_process_group(group, Signal::KILL);
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        if let Ok(bytes) = chunks.recv_timeout(Duration::from_millis(20)) {
            if let Some(line) = output.add(&bytes) {
                show(line);
            }
            continue;
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
    };
    while let Ok(bytes) = chunks.recv_timeout(Duration::from_millis(20)) {
        output.add(&bytes);
    }
    match status.success() {
        true => Ok(()),
        false => Err(output.message()),
    }
}

/// What git prints while cloning. Progress rewrites its line with `\r`;
/// everything else is a message.
#[derive(Default)]
struct Output {
    line: Vec<u8>,
    messages: Vec<String>,
}

impl Output {
    /// The newest line finished in `bytes`, for showing.
    fn add(&mut self, bytes: &[u8]) -> Option<String> {
        let mut newest = None;
        for &b in bytes {
            if b != b'\r' && b != b'\n' {
                self.line.push(b);
                continue;
            }
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
            let line = line.trim().to_owned();
            if line.is_empty() || line.starts_with("Cloning into ") {
                continue;
            }
            if !line.contains("% (") && !line.ends_with(", done.") {
                self.messages.push(line.clone());
            }
            newest = Some(line);
        }
        newest
    }

    fn message(mut self) -> String {
        self.add(b"\n");
        match self.messages.is_empty() {
            true => "Git stopped without saying why.".into(),
            false => self.messages.join("\n"),
        }
    }
}

pub fn init(dir: &Path) -> Result<(), String> {
    git(dir, &["init", "-q"]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_shown_and_messages_are_kept() {
        let mut o = Output::default();
        assert_eq!(o.add(b"Cloning into '/tmp/x'...\nrecei"), None);
        let line = o.add(b"ving objects:   5% (1/20)\rReceiving objects:  10% (2/20)\rRec");
        assert_eq!(line.unwrap(), "Receiving objects:  10% (2/20)");
        o.add(b"eiving objects: 100% (20/20), done.\nremote: Repository not found.\n");
        o.add(b"fatal: gone");
        assert_eq!(o.message(), "remote: Repository not found.\nfatal: gone");
    }
}
