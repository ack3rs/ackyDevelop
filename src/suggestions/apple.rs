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
/// The first call checks (10–30 ms); after that the last answer comes back
/// at once, rechecked in the background when ten seconds old.
pub fn status() -> Option<String> {
    #[cfg(test)]
    if let Some(pretend) = PRETEND.with_borrow(Clone::clone) {
        return pretend;
    }
    static CACHE: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
    static CHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match &*cache {
        Some((at, status)) => {
            if at.elapsed() >= CHECK_EVERY
                && !CHECKING.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let _ = std::thread::Builder::new()
                    .name("fm-check".into())
                    .spawn(|| {
                        let status = check();
                        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some((Instant::now(), status));
                        CHECKING.store(false, std::sync::atomic::Ordering::SeqCst);
                    });
            }
            status.clone()
        }
        None => {
            let status = check();
            *cache = Some((Instant::now(), status.clone()));
            status
        }
    }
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
    let system = models
        .lines()
        .map(str::trim)
        .find(|l| l.split_whitespace().nth(1) == Some("system"));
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

/// The running `fm serve`, behind its watcher.
struct Serving {
    /// The watcher shell, leader of a process group that holds `fm`.
    child: std::process::Child,
    port: u16,
    used: Instant,
}

static SERVER: Mutex<Option<Serving>> = Mutex::new(None);
/// Unused this long, `fm serve` stops (like On this Mac's model).
const IDLE: Duration = Duration::from_secs(5 * 60);

/// Runs `fm serve` and stops it if the app (`$2`) dies; exits when `fm`
/// does, so the app sees it gone and starts another.
const WATCHER: &str = r#"/usr/bin/fm serve --host 127.0.0.1 --port "$1" >/dev/null 2>&1 &
f=$!
while kill -0 "$2" 2>/dev/null && kill -0 "$f" 2>/dev/null; do sleep 1; done
kill "$f" 2>/dev/null"#;

/// The endpoint to ask, starting `fm serve` when it isn't answering.
pub fn remote() -> Result<crate::settings::Remote, String> {
    if let Some(fix) = status() {
        return Err(fix);
    }
    let mut server = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    let alive = server
        .as_mut()
        .is_some_and(|s| matches!(s.child.try_wait(), Ok(None)) && answers(s.port));
    if !alive {
        if let Some(old) = server.take() {
            stop(old);
        }
        *server = Some(start()?);
    }
    let serving = server.as_mut().expect("started");
    serving.used = Instant::now();
    Ok(crate::settings::Remote {
        endpoint: format!("http://127.0.0.1:{}/v1", serving.port),
        api_key: String::new(),
        model: "system".into(),
        template: String::new(),
    })
}

/// Stop `fm serve`, at quit.
pub fn shutdown() {
    let serving = SERVER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(serving) = serving {
        stop(serving);
    }
}

fn answers(port: u16) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok()
}

#[cfg(unix)]
fn start() -> Result<Serving, String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    const FAILED: &str = "Apple Intelligence didn't start (fm serve)";
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map_err(|_| FAILED.to_owned())?
        .port();
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(WATCHER)
        .arg("fm-serve")
        .arg(port.to_string())
        .arg(std::process::id().to_string())
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| FAILED.to_owned())?;
    static IDLE_WATCH: std::sync::Once = std::sync::Once::new();
    IDLE_WATCH.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("fm-idle".into())
            .spawn(stop_when_idle);
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if answers(port) {
            return Ok(Serving {
                child,
                port,
                used: Instant::now(),
            });
        }
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    stop(Serving {
        child,
        port,
        used: Instant::now(),
    });
    Err(FAILED.into())
}

#[cfg(not(unix))]
fn start() -> Result<Serving, String> {
    Err("Apple Intelligence needs a Mac".into())
}

/// Stop the watcher and `fm` together (they share a process group).
fn stop(mut serving: Serving) {
    #[cfg(unix)]
    if let Some(group) = rustix::process::Pid::from_raw(serving.child.id() as i32) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = serving.child.kill();
    let _ = serving.child.wait();
}

fn stop_when_idle() {
    loop {
        std::thread::sleep(Duration::from_secs(30));
        let mut server = SERVER.lock().unwrap_or_else(|e| e.into_inner());
        if server.as_ref().is_some_and(|s| s.used.elapsed() > IDLE)
            && let Some(serving) = server.take()
        {
            stop(serving);
        }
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

    /// Needs a Mac with Apple Intelligence: `cargo test apple -- --ignored`.
    #[test]
    #[ignore]
    fn answers_through_fm_and_comes_back_after_it_stops() {
        let ask = || {
            let remote = remote().expect("fm serve starts");
            let client = reqwest::Client::new();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(super::super::chat::chat(
                    &client,
                    &remote,
                    "Reply with only the answer.",
                    &serde_json::json!("What is 2 + 2? Digits only."),
                    64 * 1024,
                ))
        };
        assert!(ask().expect("an answer").contains('4'));
        // Killed behind our back: the next request starts it again.
        let watcher = SERVER.lock().unwrap().as_ref().unwrap().child.id();
        let _ = std::process::Command::new("pkill")
            .args(["-9", "-P", &watcher.to_string(), "fm"])
            .status();
        std::thread::sleep(Duration::from_millis(300));
        assert!(ask().expect("an answer after a restart").contains('4'));
        shutdown();
        assert!(SERVER.lock().unwrap().is_none());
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
