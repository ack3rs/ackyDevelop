//! The models On this Mac can run (#19): pinned to a Hugging Face repo,
//! revision, file, size and SHA-256, downloaded only when you click.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// One model file, exactly as published.
#[derive(Clone, Debug)]
pub struct Pinned {
    /// Its name in settings.toml.
    pub id: &'static str,
    pub tier: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub repo: &'static str,
    /// The commit the file is taken from.
    pub revision: &'static str,
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// About how much memory it takes running, in bytes.
    pub memory: u64,
    /// An instruct model, which follows AI Prompts; else it completes code.
    pub follows_prompts: bool,
}

/// Base Qwen2.5-Coder in the llama.cpp project's own GGUF builds and
/// JetBrains' Mellum, which complete code; then Qwen's own Instruct builds,
/// which follow AI Prompts. All Apache 2.0.
pub const CATALOG: [Pinned; 5] = [
    Pinned {
        id: "qwen2.5-coder-0.5b",
        tier: "Ultra-lightweight",
        title: "Qwen2.5-Coder 0.5B",
        about: "Fastest",
        repo: "ggml-org/Qwen2.5-Coder-0.5B-Q8_0-GGUF",
        revision: "5788aee90e725673490be18f553d234feaa8303d",
        file: "qwen2.5-coder-0.5b-q8_0.gguf",
        size: 531_068_128,
        sha256: "d0f8cd6c49bab52a0abdbe47948518b1f4d9b1a8a2a6825099cea31cea10ac56",
        memory: 700_000_000,
        follows_prompts: false,
    },
    Pinned {
        id: "qwen2.5-coder-1.5b",
        tier: "Balanced",
        title: "Qwen2.5-Coder 1.5B",
        about: "Better suggestions, still quick",
        repo: "ggml-org/Qwen2.5-Coder-1.5B-Q8_0-GGUF",
        revision: "8be1b8a895a84beea772817caaa71eba6b6e0d07",
        file: "qwen2.5-coder-1.5b-q8_0.gguf",
        size: 1_646_573_056,
        sha256: "29871c94d15727a6e243f79a37113d4ae625a6215b5e800bf41a23af2da32832",
        memory: 2_000_000_000,
        follows_prompts: false,
    },
    Pinned {
        id: "mellum-4b",
        tier: "Higher quality",
        title: "Mellum 4B",
        about: "Best suggestions, slower",
        repo: "JetBrains/Mellum-4b-base-gguf",
        revision: "7000183cb129702bb2b66485c11f6141771dd6a8",
        file: "mellum-4b-base.Q8_0.gguf",
        size: 4_274_519_360,
        sha256: "f8a8ae8f8b02cd992716e8849fe0424184bc7a26c2b829131ed558567307c5b2",
        memory: 5_000_000_000,
        follows_prompts: false,
    },
    Pinned {
        id: "qwen2.5-coder-1.5b-instruct",
        tier: "Quick",
        title: "Qwen2.5-Coder 1.5B Instruct",
        about: "Good for comments and small edits",
        repo: "Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF",
        revision: "f86cb2c1fa58255f8052cc32aeede1b7482d4361",
        file: "qwen2.5-coder-1.5b-instruct-q8_0.gguf",
        size: 1_894_532_160,
        sha256: "507de59046601282ba768a9789900e6ccf60ed93ddf346730b7c68eb0715bc47",
        memory: 2_400_000_000,
        follows_prompts: true,
    },
    Pinned {
        id: "qwen2.5-coder-7b-instruct",
        tier: "Better",
        title: "Qwen2.5-Coder 7B Instruct",
        about: "Writes better code, slower",
        repo: "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF",
        revision: "13fb94bfda8c8cf22497dc57b78f391a9acb426a",
        file: "qwen2.5-coder-7b-instruct-q4_k_m.gguf",
        size: 4_683_073_536,
        sha256: "509287f78cb4d4cf6b3843734733b914b2c158e43e22a7f4bf5e963800894d3c",
        memory: 6_000_000_000,
        follows_prompts: true,
    },
];

pub const BASE: &str = "https://huggingface.co";

pub fn find(id: &str) -> Option<&'static Pinned> {
    CATALOG.iter().find(|p| p.id == id)
}

/// Where models are kept.
pub fn dir() -> Option<PathBuf> {
    Some(crate::settings::config_dir()?.join("models"))
}

pub fn url(p: &Pinned, base: &str) -> String {
    format!("{base}/{}/resolve/{}/{}", p.repo, p.revision, p.file)
}

pub fn path_in(p: &Pinned, dir: &Path) -> PathBuf {
    dir.join(p.file)
}

fn part_in(p: &Pinned, dir: &Path) -> PathBuf {
    dir.join(format!("{}.part", p.file))
}

/// The model is on disk, whole. (Its hash was checked when it arrived.)
pub fn installed(p: &Pinned, dir: &Path) -> bool {
    std::fs::metadata(path_in(p, dir)).is_ok_and(|m| m.len() == p.size)
}

pub fn path(p: &Pinned) -> Option<PathBuf> {
    Some(path_in(p, &dir()?))
}

pub fn is_installed(p: &Pinned) -> bool {
    dir().is_some_and(|d| installed(p, &d))
}

/// Delete the model and any part-downloaded copy.
pub fn remove_in(p: &Pinned, dir: &Path) -> std::io::Result<()> {
    for f in [path_in(p, dir), part_in(p, dir)] {
        match std::fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    crate::activity::note(
        crate::activity::Kind::Ai,
        format!("Removed {} from this Mac", p.title),
    );
    Ok(())
}

pub fn remove(p: &Pinned) -> std::io::Result<()> {
    match dir() {
        Some(d) => remove_in(p, &d),
        None => Ok(()),
    }
}

/// Bytes the models in `dir` take.
pub fn used_bytes_in(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "gguf"))
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

pub fn used_bytes() -> u64 {
    dir().map_or(0, |d| used_bytes_in(&d))
}

/// How a download is going.
#[derive(Clone, Debug, Default)]
pub struct Download {
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    pub finished: bool,
    cancel: Arc<AtomicBool>,
}

type Shared = Arc<Mutex<Download>>;

/// A lock a panicking thread left behind is still read: one failed
/// download must not take the UI down with it.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Downloads by model id, so they go on while Settings is closed.
static DOWNLOADS: LazyLock<Mutex<HashMap<&'static str, Shared>>> = LazyLock::new(Default::default);

/// The download of `id`, if one was started.
pub fn progress(id: &str) -> Option<Download> {
    let map = lock(&DOWNLOADS);
    map.get(id).map(|d| lock(d).clone())
}

/// Start (or resume) downloading `p` from Hugging Face.
pub fn start(p: &'static Pinned, ctx: egui::Context) {
    // Never twice into the same .part file.
    if running(p.id) {
        return;
    }
    let Some(dir) = dir() else { return };
    let shared = start_in(p, BASE, &dir, ctx);
    lock(&DOWNLOADS).insert(p.id, shared);
}

/// Stop a download; what's arrived is kept for next time.
pub fn cancel(id: &str) {
    if let Some(d) = lock(&DOWNLOADS).get(id) {
        lock(d).cancel.store(true, Ordering::Relaxed);
    }
}

/// Forget a finished download (after Remove, or to clear its error).
/// A download of `id` that hasn't finished.
pub fn running(id: &str) -> bool {
    progress(id).is_some_and(|d| !d.finished)
}

pub fn forget(id: &str) {
    lock(&DOWNLOADS).remove(id);
}

/// "1.9 GB", "531 MB", "48 bytes": a model's size for Activity.
fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000_000 => format!("{:.1} GB", b as f64 / 1e9),
        b if b >= 1_000_000 => format!("{:.0} MB", b as f64 / 1e6),
        b => format!("{b} bytes"),
    }
}

/// How a download of `p` ended, as a line for Activity.
fn outcome(p: &Pinned, result: &Result<(), String>) -> (crate::activity::Tone, String) {
    use crate::activity::Tone;
    match result {
        Ok(()) => (
            Tone::Plain,
            format!("Downloaded {}, checked with SHA-256", p.title),
        ),
        Err(e) if e == "Download cancelled" => (
            Tone::Plain,
            format!(
                "Download of {} cancelled: what arrived is kept for next time",
                p.title
            ),
        ),
        Err(e) => (Tone::Error, format!("Download of {} failed: {e}", p.title)),
    }
}

pub fn start_in(p: &'static Pinned, base: &str, dir: &Path, ctx: egui::Context) -> Shared {
    crate::activity::note(
        crate::activity::Kind::Ai,
        format!("Downloading {} ({})", p.title, size_text(p.size)),
    );
    let shared = Arc::new(Mutex::new(Download {
        total: p.size,
        ..Default::default()
    }));
    let url = url(p, base);
    let dir = dir.to_owned();
    let out = shared.clone();
    std::thread::spawn(move || {
        let fetched = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            fetch(p, &url, &dir, &out, &ctx)
        }));
        let result = fetched.unwrap_or_else(|_| Err("The download stopped unexpectedly".into()));
        let (tone, line) = outcome(p, &result);
        crate::activity::add(crate::activity::Kind::Ai, tone, line);
        let mut d = lock(&out);
        d.error = result.err();
        d.finished = true;
        drop(d);
        ctx.request_repaint();
    });
    shared
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn fetch(
    p: &Pinned,
    url: &str,
    dir: &Path,
    out: &Shared,
    ctx: &egui::Context,
) -> Result<(), String> {
    use sha2::Digest;
    let cant = |e: std::io::Error| format!("Couldn't save the model: {e}");
    std::fs::create_dir_all(dir).map_err(cant)?;
    let part = part_in(p, dir);
    let mut have = std::fs::metadata(&part).map_or(0, |m| m.len());
    if have > p.size {
        std::fs::remove_file(&part).map_err(cant)?;
        have = 0;
    }
    // What's already here counts towards the hash.
    let mut hash = sha2::Sha256::new();
    if have > 0 {
        let mut f = std::fs::File::open(&part).map_err(cant)?;
        let mut buf = vec![0; 1 << 20];
        loop {
            let n = f.read(&mut buf).map_err(cant)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
    }
    let cancel = lock(out).cancel.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Couldn't start the download".to_owned())?;
    let got = runtime.block_on(async {
        // Hugging Face sends the file from its CDN: redirects are followed.
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .read_timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|_| "Couldn't start the download".to_owned())?;
        let mut request = client.get(url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| "Couldn't reach Hugging Face".to_owned())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("Hugging Face returned HTTP {}", status.as_u16()));
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(cant)?;
        if status.as_u16() != 206 && have > 0 {
            // The whole file came back: start again.
            file.set_len(0).map_err(cant)?;
            have = 0;
            hash = sha2::Sha256::new();
        }
        lock(out).done = have;
        let mut shown = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Download cancelled".to_owned());
            }
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(_) => {
                    return Err("The download stopped; Download again to carry on".to_owned());
                }
            };
            if have + chunk.len() as u64 > p.size {
                return Err("The download is bigger than it should be".to_owned());
            }
            file.write_all(&chunk).map_err(cant)?;
            hash.update(&chunk);
            have += chunk.len() as u64;
            lock(out).done = have;
            // Often enough to look smooth, not once per chunk.
            if shown.elapsed() >= Duration::from_millis(100) {
                shown = Instant::now();
                ctx.request_repaint();
            }
        }
        Ok(())
    });
    got?;
    if have != p.size {
        return Err("The download stopped; Download again to carry on".to_owned());
    }
    if hex(&hash.finalize()) != p.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err("The download didn't match its checksum, so it was deleted".to_owned());
    }
    std::fs::rename(&part, path_in(p, dir)).map_err(cant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instruct_models_are_pinned() {
        let quick = find("qwen2.5-coder-1.5b-instruct").expect("1.5B Instruct");
        assert_eq!(quick.repo, "Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF");
        assert_eq!(quick.revision, "f86cb2c1fa58255f8052cc32aeede1b7482d4361");
        assert_eq!(quick.file, "qwen2.5-coder-1.5b-instruct-q8_0.gguf");
        assert_eq!(quick.size, 1_894_532_160);
        assert_eq!(
            quick.sha256,
            "507de59046601282ba768a9789900e6ccf60ed93ddf346730b7c68eb0715bc47"
        );
        assert!(quick.follows_prompts);
        let better = find("qwen2.5-coder-7b-instruct").expect("7B Instruct");
        assert_eq!(better.repo, "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF");
        assert_eq!(better.revision, "13fb94bfda8c8cf22497dc57b78f391a9acb426a");
        assert_eq!(better.file, "qwen2.5-coder-7b-instruct-q4_k_m.gguf");
        assert_eq!(better.size, 4_683_073_536);
        assert_eq!(
            better.sha256,
            "509287f78cb4d4cf6b3843734733b914b2c158e43e22a7f4bf5e963800894d3c"
        );
        assert!(better.follows_prompts);
        for id in ["qwen2.5-coder-0.5b", "qwen2.5-coder-1.5b", "mellum-4b"] {
            assert!(!find(id).unwrap().follows_prompts, "{id}");
        }
    }
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    const DATA: &[u8] = b"GGUF pretend weights, forty-eight bytes long!!!!";

    fn poisoned() -> Shared {
        let shared: Shared = Arc::default();
        let held = shared.clone();
        let _ = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("a worker panics");
        })
        .join();
        assert!(shared.is_poisoned());
        shared
    }

    #[test]
    fn a_panicked_download_never_takes_the_ui_down() {
        DOWNLOADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert("test-poisoned", poisoned());
        assert!(progress("test-poisoned").is_some());
        cancel("test-poisoned");
        forget("test-poisoned");
    }

    #[test]
    fn a_download_in_progress_is_not_started_twice() {
        let going: Shared = Arc::default();
        DOWNLOADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert("test-going", going.clone());
        assert!(running("test-going"));
        going.lock().unwrap().finished = true;
        assert!(
            !running("test-going"),
            "finished: Download again may start it"
        );
        assert!(!running("test-never"));
        forget("test-going");
    }

    fn sha(bytes: &[u8]) -> String {
        use sha2::Digest;
        hex(&sha2::Sha256::digest(bytes))
    }

    fn pinned(sha256: String) -> &'static Pinned {
        Box::leak(Box::new(Pinned {
            id: "test-model",
            tier: "Test",
            title: "Test Model",
            about: "",
            repo: "org/repo",
            revision: "abc123",
            file: "test.gguf",
            size: DATA.len() as u64,
            sha256: Box::leak(sha256.into_boxed_str()),
            memory: 1,
            follows_prompts: false,
        }))
    }

    /// A file server: the first request gets `first` bytes then the line
    /// drops (all of them when `first` is the whole file); later requests
    /// honour Range. Sends each request's Range header (or "") back.
    fn host(body: &'static [u8], first: usize) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (send, ranges) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(
                    line.starts_with("GET /org/repo/resolve/abc123/test.gguf "),
                    "{line}"
                );
                let mut range = String::new();
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h == "\r\n" {
                        break;
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("range:") {
                        range = v.trim().to_owned();
                    }
                }
                send.send(range.clone()).unwrap();
                let from = range
                    .strip_prefix("bytes=")
                    .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok())
                    .unwrap_or(0);
                let rest = &body[from..];
                let status = if from > 0 {
                    "206 Partial Content"
                } else {
                    "200 OK"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    rest.len()
                );
                let cut = if n == 0 {
                    first.min(rest.len())
                } else {
                    rest.len()
                };
                let _ = stream.write_all(&rest[..cut]);
            }
        });
        (base, ranges)
    }

    fn wait(d: &std::sync::Arc<std::sync::Mutex<Download>>) -> Download {
        for _ in 0..500 {
            let now = d.lock().unwrap().clone();
            if now.finished {
                return now;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the download never finished");
    }

    /// `pinned`, with its own title, so its Activity lines are its own.
    fn titled(sha256: String, title: &'static str) -> &'static Pinned {
        let mut p = pinned(sha256).clone();
        p.title = title;
        Box::leak(Box::new(p))
    }

    fn logged(text: &str) -> Option<crate::activity::Entry> {
        crate::activity::newest_first()
            .into_iter()
            .find(|e| e.text == text)
    }

    #[test]
    fn a_download_is_logged_from_start_to_finish() {
        let dir = tempfile::tempdir().unwrap();
        let p = titled(sha(DATA), "Logged Model");
        let (base, _ranges) = host(DATA, DATA.len());
        wait(&start_in(p, &base, dir.path(), egui::Context::default()));
        assert!(logged("Downloading Logged Model (48 bytes)").is_some());
        let done = logged("Downloaded Logged Model, checked with SHA-256").expect("logged");
        assert_eq!(done.kind, crate::activity::Kind::Ai);
    }

    #[test]
    fn a_failed_download_is_logged_as_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let p = titled(sha(b"something else"), "Tampered Model");
        let (base, _ranges) = host(DATA, DATA.len());
        wait(&start_in(p, &base, dir.path(), egui::Context::default()));
        let e = logged(
            "Download of Tampered Model failed: The download didn't match its checksum, so it was deleted",
        )
        .expect("logged");
        assert_eq!(e.tone, crate::activity::Tone::Error);
    }

    #[test]
    fn a_cancelled_download_says_what_is_kept() {
        let p = titled(sha(DATA), "Cancelled Model");
        assert_eq!(
            outcome(p, &Err("Download cancelled".into())),
            (
                crate::activity::Tone::Plain,
                "Download of Cancelled Model cancelled: what arrived is kept for next time".into()
            )
        );
    }

    #[test]
    fn removing_a_model_is_logged() {
        let dir = tempfile::tempdir().unwrap();
        let p = titled(sha(DATA), "Removed Model");
        std::fs::write(path_in(p, dir.path()), DATA).unwrap();
        remove_in(p, dir.path()).unwrap();
        assert!(logged("Removed Removed Model from this Mac").is_some());
    }

    #[test]
    fn a_download_is_checked_and_installed() {
        let dir = tempfile::tempdir().unwrap();
        let p = pinned(sha(DATA));
        let (base, _ranges) = host(DATA, DATA.len());
        assert!(!installed(p, dir.path()));
        let done = wait(&start_in(p, &base, dir.path(), egui::Context::default()));
        assert_eq!(done.error, None);
        assert_eq!(done.done, DATA.len() as u64);
        assert!(installed(p, dir.path()));
        assert_eq!(std::fs::read(path_in(p, dir.path())).unwrap(), DATA);
        assert!(!dir.path().join("test.gguf.part").exists());
        assert_eq!(used_bytes_in(dir.path()), DATA.len() as u64);
    }

    #[test]
    fn a_tampered_download_is_rejected_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let p = pinned(sha(b"something else"));
        let (base, _ranges) = host(DATA, DATA.len());
        let done = wait(&start_in(p, &base, dir.path(), egui::Context::default()));
        assert_eq!(
            done.error.as_deref(),
            Some("The download didn't match its checksum, so it was deleted")
        );
        assert!(!installed(p, dir.path()));
        assert!(!path_in(p, dir.path()).exists());
        assert!(!dir.path().join("test.gguf.part").exists());
    }

    #[test]
    fn an_interrupted_download_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let p = pinned(sha(DATA));
        let (base, ranges) = host(DATA, 20);
        let first = wait(&start_in(p, &base, dir.path(), egui::Context::default()));
        assert!(first.error.is_some(), "the line dropped");
        assert!(!installed(p, dir.path()));
        assert_eq!(ranges.recv().unwrap(), "");
        let done = wait(&start_in(p, &base, dir.path(), egui::Context::default()));
        assert_eq!(done.error, None);
        assert_eq!(ranges.recv().unwrap(), "bytes=20-");
        assert!(installed(p, dir.path()));
        assert_eq!(std::fs::read(path_in(p, dir.path())).unwrap(), DATA);
    }

    #[test]
    fn remove_deletes_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let p = pinned(sha(DATA));
        std::fs::write(path_in(p, dir.path()), DATA).unwrap();
        std::fs::write(dir.path().join("test.gguf.part"), b"x").unwrap();
        assert!(installed(p, dir.path()));
        remove_in(p, dir.path()).unwrap();
        assert!(!installed(p, dir.path()));
        assert!(!dir.path().join("test.gguf.part").exists());
    }

    #[test]
    fn the_catalog_is_pinned() {
        for p in &CATALOG {
            assert_eq!(p.sha256.len(), 64, "{}", p.id);
            assert_eq!(p.revision.len(), 40, "{}", p.id);
            assert!(p.file.ends_with(".gguf"));
            assert_eq!(
                url(p, BASE),
                format!(
                    "https://huggingface.co/{}/resolve/{}/{}",
                    p.repo, p.revision, p.file
                )
            );
        }
        assert_eq!(find("qwen2.5-coder-0.5b").unwrap().size, 531_068_128);
        assert!(find("nope").is_none());
    }
}
