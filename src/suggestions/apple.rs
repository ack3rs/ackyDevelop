//! Apple Intelligence (#22): Apple's on-device model, through the `fm` tool
//! macOS ships.
//!
//! The app starts `fm serve` on a free loopback port the first time it's
//! asked, and talks to it like any OpenAI-compatible chat endpoint. Only the
//! on-device `system` model is used: nothing leaves the Mac.

use std::sync::Mutex;
use std::time::{Duration, Instant};

const FM: &str = "/usr/bin/fm";
/// How long a readiness check is trusted.
const CHECK_EVERY: Duration = Duration::from_secs(10);

/// Whether Apple Intelligence can be asked: None when ready, else the fix.
/// Cached for ten seconds (the checks take 10–30 ms).
pub fn status() -> Option<String> {
    #[cfg(test)]
    if let Some(pretend) = PRETEND.with_borrow(Clone::clone) {
        return pretend;
    }
    static CACHE: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, status)) = &*cache
        && at.elapsed() < CHECK_EVERY
    {
        return status.clone();
    }
    let status = check();
    *cache = Some((Instant::now(), status.clone()));
    status
}

/// Ask `fm` whether its licence is agreed and the model is there.
fn check() -> Option<String> {
    if !cfg!(target_os = "macos") || !std::path::Path::new(FM).is_file() {
        return read_status(false, "", "");
    }
    let run = |args: &[&str]| {
        std::process::Command::new(FM)
            .args(args)
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    read_status(true, &run(&["license", "--status"]), &run(&["models"]))
}

/// What `fm license --status` and `fm models` said, as the fix.
fn read_status(fm: bool, licence: &str, models: &str) -> Option<String> {
    if !fm {
        return Some("This version of macOS has no Apple Foundation Models (fm)".into());
    }
    if !licence.trim_start().starts_with("Agreed") {
        return Some("Run `fm license` in Terminal to agree to Apple's terms".into());
    }
    let system = models.lines().map(str::trim).find(|l| {
        l.split_whitespace().nth(1) == Some("system")
    });
    match system {
        Some(line) if line.starts_with('✓') => None,
        Some(line) => {
            let reason = line
                .split_once('(')
                .map(|(_, r)| r.trim_end_matches(')').trim())
                .filter(|r| !r.is_empty());
            Some(format!(
                "Apple Intelligence isn't ready: {}",
                reason.unwrap_or("turn it on in System Settings")
            ))
        }
        None => Some("Apple Intelligence isn't ready: turn it on in System Settings".into()),
    }
}

#[cfg(test)]
thread_local! {
    static PRETEND: std::cell::RefCell<Option<Option<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Tests: what `status` says on this thread (None: really check).
#[cfg(test)]
pub fn pretend(status: Option<Option<String>>) {
    PRETEND.set(status);
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGREED: &str = "Agreed to license FM1 version 1.1 on 22 Dec 2026 at 16:08.\n";
    const READY: &str = "  Apple Foundation Models\n  ✓ system (AFM 3 Core)\n  ✗ pcc  (Private Cloud Compute is not available in this context. Please use the Terminal app.)\n";

    #[test]
    fn ready_when_agreed_and_the_system_model_is_there() {
        assert_eq!(read_status(true, AGREED, READY), None);
    }

    #[test]
    fn says_what_is_missing() {
        assert_eq!(
            read_status(false, "", "").as_deref(),
            Some("This version of macOS has no Apple Foundation Models (fm)")
        );
        assert_eq!(
            read_status(true, "You haven't agreed to the license.\n", READY).as_deref(),
            Some("Run `fm license` in Terminal to agree to Apple's terms")
        );
        let off = "  Apple Foundation Models\n  ✗ system  (Apple Intelligence is not enabled.)\n";
        assert_eq!(
            read_status(true, AGREED, off).as_deref(),
            Some("Apple Intelligence isn't ready: Apple Intelligence is not enabled.")
        );
        assert_eq!(
            read_status(true, AGREED, "").as_deref(),
            Some("Apple Intelligence isn't ready: turn it on in System Settings")
        );
    }
}
