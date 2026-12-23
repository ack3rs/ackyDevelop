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

/// Apple's model is small and general: it does better with the code as
/// text, the caret marked, and examples, than with the JSON other chat
/// providers get.
const SYSTEM_PROMPT: &str = "You complete code at the caret, marked <CURSOR>. Reply with only \
the characters to type at <CURSOR> so the line is finished: continue exactly where the text \
before <CURSOR> stops, even in the middle of a word or a call, and don't repeat anything \
that's already there. When the code needs it, finish the statement or block over a few lines, \
indented as the file is. No explanation, no code fences.

Example. Input:
x = max(<CURSOR>)
Reply:
a, b

Example. Input:
for i in range(10):
    <CURSOR>
Reply:
print(i)";

/// One suggestion from Apple's model.
///
/// Streamed, and read only to its first few lines (#24): `fm serve`
/// ignores `max_tokens`, and the model often writes many lines (seconds
/// each) when only a few are shown. Hanging up stops the rest being written.
pub async fn complete(client: &reqwest::Client, r: &super::Request) -> Result<String, String> {
    let remote = remote()?;
    let url = super::chat::endpoint(&remote.endpoint)?;
    let body = serde_json::json!({"model":remote.model,"stream":true,"messages":[
        {"role":"system","content":SYSTEM_PROMPT},
        {"role":"user","content":prompt(r)}
    ]});
    let mut response = client.post(url).json(&body).send().await.map_err(|e| {
        if e.is_timeout() {
            "Suggestion request timed out"
        } else {
            "Could not reach Apple Intelligence"
        }
        .to_owned()
    })?;
    if !response.status().is_success() {
        return Err(format!(
            "Apple Intelligence returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let mut lines = Lines::default();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read Apple Intelligence's answer")?
    {
        if lines.feed(&String::from_utf8_lossy(&chunk)) {
            break;
        }
    }
    drop(response);
    let line = r.before.rsplit('\n').next().unwrap_or("");
    Ok(tidy(
        line,
        &super::clean(lines.text.trim_start_matches(['\n', '\r'])),
    ))
}

/// Lines of Apple's answer waited for (#24): the model writes slowly.
const APPLE_LINES: usize = 6;

/// A streamed chat answer, read until its first few lines are whole.
#[derive(Default)]
struct Lines {
    /// Bytes of an event not yet ended by a newline.
    pending: String,
    /// The answer so far.
    text: String,
}

impl Lines {
    /// Take more of the stream; true once its first lines are whole, the
    /// answer is done, or it's longer than any suggestion shown.
    fn feed(&mut self, data: &str) -> bool {
        self.pending.push_str(data);
        while let Some(end) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=end).collect();
            let Some(event) = line.trim().strip_prefix("data:") else {
                continue;
            };
            let event = event.trim();
            if event == "[DONE]" {
                return true;
            }
            let Ok(value) = serde_json::from_str::<serde_json::Value>(event) else {
                continue;
            };
            if let Some(text) = value
                .pointer("/choices/0/delta/content")
                .and_then(serde_json::Value::as_str)
            {
                self.text.push_str(text);
            }
            if value
                .pointer("/choices/0/finish_reason")
                .is_some_and(|f| !f.is_null())
            {
                return true;
            }
        }
        self.text.trim_start().matches('\n').count() >= APPLE_LINES || self.text.len() > 2000
    }
}

/// The file as the model reads it: the header (when it isn't already in
/// view), then the code with `<CURSOR>` at the caret.
fn prompt(r: &super::Request) -> String {
    let header = if r.header.is_empty() {
        String::new()
    } else {
        format!("{}\n…\n", r.header.trim_end())
    };
    format!(
        "{} file {}:\n{header}{}<CURSOR>{}",
        r.language, r.path, r.before, r.after
    )
}

/// The answer as it goes in: after any `<CURSOR>` the model echoed, and
/// without what the line already has.
fn tidy(line: &str, text: &str) -> String {
    let text = text
        .rsplit_once("<CURSOR>")
        .map_or(text, |(_, after)| after);
    trim_repeat(line, text).to_owned()
}

/// The answer, less the end of the caret's line when the model repeated
/// it: the whole line, or its last words, from the start of a word.
fn trim_repeat<'a>(line: &str, text: &'a str) -> &'a str {
    let typed = line.trim_start();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    for (at, c) in typed.char_indices() {
        let starts_word = typed[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !word(before) || !word(c));
        if starts_word && let Some(rest) = text.strip_prefix(&typed[at..]) {
            return rest;
        }
    }
    text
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

    /// The tests that run the real `fm` share one server.
    static REAL_FM: Mutex<()> = Mutex::new(());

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
        let _one_at_a_time = REAL_FM.lock().unwrap_or_else(|e| e.into_inner());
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

    /// A suggestion as the editor asks for it, from the real model.
    #[test]
    #[ignore]
    fn suggests_code_at_the_caret() {
        let _one_at_a_time = REAL_FM.lock().unwrap_or_else(|e| e.into_inner());
        use crate::settings::{ProviderKind, Suggestions};
        let mut config = Suggestions::default();
        config.choose(ProviderKind::Apple);
        let before = "package main\n\n// sum adds up the numbers.\nfunc sum(nums []int) int {\n\ttotal := 0\n\tfor _, n := range nums {\n\t\t";
        let after = "\n\t}\n\treturn total\n}\n";
        let r = super::super::tests::request("main.go", before, after);
        let text = super::super::tests::suggest(&config, r).expect("a suggestion");
        eprintln!("suggested: {text:?}");
        assert!(text.contains("total"), "{text:?}");
        shutdown();
    }

    #[test]
    fn the_code_goes_as_text_with_the_caret_marked() {
        let mut r = super::super::tests::request("main.go", "func f() {\n\treturn ", "\n}\n");
        assert_eq!(
            prompt(&r),
            "Go file main.go:\nfunc f() {\n\treturn <CURSOR>\n}\n"
        );
        r.header = "package main\n".into();
        assert_eq!(
            prompt(&r),
            "Go file main.go:\npackage main\n…\nfunc f() {\n\treturn <CURSOR>\n}\n"
        );
    }

    #[test]
    fn what_the_line_already_has_is_not_repeated() {
        assert_eq!(
            trim_repeat("\treturn u.", "return u.Age >= 18"),
            "Age >= 18"
        );
        assert_eq!(trim_repeat("\treturn u.", "Age >= 18"), "Age >= 18");
        assert_eq!(trim_repeat("\t\t", "total += n"), "total += n");
        // The word being typed, repeated: only the rest goes in.
        assert_eq!(trim_repeat("x := ma", "max(a, b)"), "x(a, b)");
        assert_eq!(
            trim_repeat("\treturn c", "c.helpTemplate.fn"),
            ".helpTemplate.fn"
        );
        assert_eq!(trim_repeat("\tfmt.Sprintf(", "Sprintf(x)"), "x)");
        // Not a repeat: nothing in common at a word's start.
        assert_eq!(
            trim_repeat("\treturn c", ".helpTemplate.fn"),
            ".helpTemplate.fn"
        );
        assert_eq!(trim_repeat("\tvalue", "ue + 1"), "ue + 1");
    }

    #[test]
    fn the_caret_marker_never_goes_in() {
        assert_eq!(
            tidy("\tsort.Strings(", "<CURSOR>cmd.ArgAliases))"),
            "cmd.ArgAliases))"
        );
        assert_eq!(
            tidy(
                "\tc.PrintErr(fmt.Sprintf(",
                "fmt.Sprintf(<CURSOR>format, i...))"
            ),
            "format, i...))"
        );
        assert_eq!(tidy("\tx := ", "<CURSOR>"), "");
        assert_eq!(tidy("\tx := ", "y + 1"), "y + 1");
    }

    fn event(text: &str) -> String {
        let delta = serde_json::json!({"choices":[{"index":0,"delta":{"content":text}}]});
        format!("data: {delta}\n\n")
    }

    #[test]
    fn a_streamed_answer_is_read_to_the_end_of_its_first_lines() {
        let mut lines = Lines::default();
        let role = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n";
        assert!(!lines.feed(role));
        // Events can arrive split anywhere.
        let first = event("total ");
        let (a, b) = first.split_at(9);
        assert!(!lines.feed(a));
        assert!(!lines.feed(b));
        assert!(
            !lines.feed(&event("+= n\n\treturn total\n}")),
            "a few lines go on"
        );
        assert!(lines.feed(&event("\n\nfunc b() {\n\tx()\n")));
        assert!(lines.text.starts_with("total += n\n\treturn total\n}"));
    }

    #[test]
    fn leading_blank_lines_do_not_end_it_but_done_does() {
        let mut lines = Lines::default();
        assert!(!lines.feed(&event("\n\n  ")));
        assert!(!lines.feed(&event("x")));
        assert!(lines.feed("data: [DONE]\n\n"));
        assert_eq!(lines.text.trim(), "x");
    }

    #[test]
    fn a_long_line_stops_at_the_limit() {
        let mut lines = Lines::default();
        assert!(lines.feed(&event(&"a".repeat(2100))));
    }

    /// The model would write a whole function here; only its first line
    /// is waited for. Needs a Mac with Apple Intelligence.
    #[test]
    #[ignore]
    fn a_long_answer_comes_back_after_its_first_lines() {
        use crate::settings::{ProviderKind, Suggestions};
        let _one_at_a_time = REAL_FM.lock().unwrap_or_else(|e| e.into_inner());
        let mut config = Suggestions::default();
        config.choose(ProviderKind::Apple);
        let before = "package main\n\nimport \"fmt\"\n\n// main prints the first 30 Fibonacci numbers, each on its own line\n// with its index, then their sum, then the largest even one.\nfunc main() {\n\t";
        let r = super::super::tests::request("main.go", before, "\n}\n");
        let started = Instant::now();
        let text = super::super::tests::suggest(&config, r).expect("a suggestion");
        let took = started.elapsed();
        eprintln!("suggested {text:?} in {took:?}");
        assert!(!text.trim().is_empty());
        assert!(took < Duration::from_secs(3), "{took:?}");
        shutdown();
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
