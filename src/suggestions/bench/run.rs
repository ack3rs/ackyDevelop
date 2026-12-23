//! Asking each candidate, and measuring it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::corpus::{Lang, Position};
use super::report::{Outcome, Score};
use super::score::{exact, similarity};
use crate::suggestions::local::{Generator, Handle};

/// When the current job's tokens came.
#[derive(Default)]
struct Log {
    eval_at: Option<Instant>,
    first_token: Option<Duration>,
    last: Option<Instant>,
    tokens: usize,
    decode: Duration,
}

/// The real model, timed.
struct Timed {
    inner: Box<dyn Generator>,
    log: Arc<Mutex<Log>>,
}

impl Generator for Timed {
    fn load(&mut self, path: &Path) -> Result<(), String> {
        self.inner.load(path)
    }
    fn unload(&mut self) {
        self.inner.unload();
    }
    fn tokenize(&self, text: &str, special: bool) -> Vec<i32> {
        self.inner.tokenize(text, special)
    }
    fn eval(&mut self, keep: usize, tokens: &[i32]) -> Result<(), String> {
        let mut log = self.log.lock().unwrap();
        *log = Log {
            eval_at: Some(Instant::now()),
            ..Log::default()
        };
        drop(log);
        self.inner.eval(keep, tokens)
    }
    fn next(&mut self) -> Option<(i32, Vec<u8>)> {
        let token = self.inner.next();
        let now = Instant::now();
        let mut log = self.log.lock().unwrap();
        match (log.first_token, log.eval_at, log.last) {
            (None, Some(at), _) => log.first_token = Some(now - at),
            (Some(_), _, Some(last)) => log.decode += now - last,
            _ => {}
        }
        if token.is_some() {
            log.tokens += 1;
        }
        log.last = Some(now);
        token
    }
}

/// The process's resident memory, in KB.
fn rss_kb() -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// The process's CPU time so far, in seconds ("M:SS.ss" or "H:MM:SS.ss").
fn cpu_s() -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim()
        .split(':')
        .try_fold(0.0, |total, part| {
            part.parse::<f64>().map(|p| total * 60.0 + p)
        })
        .ok()
}

/// The highest RSS seen until stopped, sampled every 100 ms.
fn watch_memory() -> (Arc<AtomicBool>, std::thread::JoinHandle<f64>) {
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut peak: f64 = 0.0;
        while !done.load(Ordering::Relaxed) {
            peak = peak.max(rss_kb().unwrap_or(0.0));
            std::thread::sleep(Duration::from_millis(100));
        }
        peak.max(rss_kb().unwrap_or(0.0))
    });
    (stop, thread)
}

/// Mark `answer` against `p`, into `o`.
fn mark(o: &mut Outcome, p: &Position, answer: Result<String, String>) {
    let Ok(text) = answer else {
        o.errors += 1;
        return;
    };
    // The caret's line is what's scored: answers can go on (#24).
    let text = crate::suggestions::clean(&text);
    let text = text.lines().next().unwrap_or("").to_owned();
    if o.samples.len() < 12 {
        let line = p.request.before.rsplit('\n').next().unwrap_or("");
        o.samples.push((
            line.trim_start().to_owned(),
            p.expected.clone(),
            text.clone(),
        ));
    }
    let entry = match o.langs.iter_mut().find(|(l, _)| *l == p.lang) {
        Some(entry) => entry,
        None => {
            o.langs.push((p.lang, Score::default()));
            o.langs.last_mut().unwrap()
        }
    };
    entry.1.n += 1;
    entry.1.exact += usize::from(exact(&text, &p.expected));
    entry.1.similarity += similarity(text.trim_end(), &p.expected);
    entry.1.empty += usize::from(text.trim().is_empty());
}

/// One of On this Mac's models, through the app's own engine and jobs.
pub fn local(id: &str, positions: &[Position]) -> Outcome {
    let pinned = crate::suggestions::catalog::find(id).expect("in the catalog");
    let mut o = Outcome {
        name: pinned.title.into(),
        ..Outcome::default()
    };
    if !crate::suggestions::catalog::is_installed(pinned) {
        o.skipped = Some("not downloaded".into());
        return o;
    }
    let settings = crate::settings::Local {
        model: id.into(),
        custom_path: String::new(),
    };
    let job = |p: &Position| crate::suggestions::provider::local_job(&settings, &p.request);
    let log = Arc::new(Mutex::new(Log::default()));
    let timed = Timed {
        inner: crate::suggestions::local::real(),
        log: log.clone(),
    };
    let baseline = rss_kb().unwrap_or(0.0);
    let (stop, memory) = watch_memory();
    let engine = Handle::new(Box::new(timed), Duration::from_secs(600));
    let ask = |p: &Position| -> (Result<String, String>, f64) {
        let started = Instant::now();
        let answer = match job(p) {
            Ok(job) => engine
                .complete(job)
                .blocking_recv()
                .unwrap_or_else(|_| Err("The engine stopped".into())),
            Err(e) => Err(e),
        };
        (answer, started.elapsed().as_secs_f64() * 1000.0)
    };
    for (i, p) in positions.iter().enumerate() {
        let (answer, took) = ask(p);
        if i == 0 {
            o.cold_ms = Some(took);
        } else {
            o.latency_ms.push(took);
            let log = log.lock().unwrap();
            if let Some(first) = log.first_token {
                o.ttft_ms.push(first.as_secs_f64() * 1000.0);
            }
            o.tokens += log.tokens.saturating_sub(1);
            o.decode_s += log.decode.as_secs_f64();
        }
        mark(&mut o, p, answer);
    }
    // Cancelling: a newer request while one is being answered.
    for pair in positions.chunks(2).take(10) {
        let [a, b] = pair else { break };
        let (Ok(first), Ok(second)) = (job(a), job(b)) else {
            continue;
        };
        *log.lock().unwrap() = Log::default();
        let pending = engine.complete(first);
        // Into the answer, past reading the prompt.
        let started = Instant::now();
        while log.lock().unwrap().first_token.is_none()
            && started.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        let newer = Instant::now();
        let next = engine.complete(second);
        if let Ok(Err(e)) = pending.blocking_recv()
            && e == "Cancelled"
        {
            o.cancel_ms.push(newer.elapsed().as_secs_f64() * 1000.0);
        }
        let _ = next.blocking_recv();
    }
    engine.shutdown();
    stop.store(true, Ordering::Relaxed);
    o.peak_mb = memory
        .join()
        .ok()
        .map(|peak| (peak - baseline).max(0.0) / 1024.0);
    // Idle after unloading: nothing should keep running.
    if let Some(before) = cpu_s() {
        std::thread::sleep(Duration::from_secs(5));
        o.idle_cpu = cpu_s().map(|after| (after - before) / 5.0 * 100.0);
    }
    o
}

/// Apple Intelligence, through its provider (its model runs in a system
/// service, so its memory and tokens aren't this process's to count).
pub fn apple(positions: &[Position]) -> Outcome {
    let mut o = Outcome {
        name: "Apple Intelligence".into(),
        ..Outcome::default()
    };
    if let Some(fix) = crate::suggestions::apple::status() {
        o.skipped = Some(fix);
        return o;
    }
    let mut config = crate::settings::Suggestions::default();
    config.choose(crate::settings::ProviderKind::Apple);
    let provider = crate::suggestions::provider::Provider::from_settings(&config);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("a client");
    crate::suggestions::apple::shutdown();
    for (i, p) in positions.iter().enumerate() {
        let started = Instant::now();
        let answer = runtime.block_on(provider.complete(&client, &p.request));
        let took = started.elapsed().as_secs_f64() * 1000.0;
        if i == 0 {
            o.cold_ms = Some(took);
        } else {
            o.latency_ms.push(took);
        }
        mark(&mut o, p, answer);
    }
    crate::suggestions::apple::shutdown();
    o
}

/// The languages in `positions`, in order.
pub fn langs(positions: &[Position]) -> Vec<Lang> {
    let mut out: Vec<Lang> = Vec::new();
    for p in positions {
        if !out.contains(&p.lang) {
            out.push(p.lang);
        }
    }
    out
}

/// Set up Metal once, so each model's cold start is its own: the first
/// load in a process also prepares the GPU. Returns how long that took.
pub fn warm_up(p: &Position) -> Option<f64> {
    let pinned = crate::suggestions::catalog::find("qwen2.5-coder-0.5b")?;
    if !crate::suggestions::catalog::is_installed(pinned) {
        return None;
    }
    let settings = crate::settings::Local {
        model: pinned.id.into(),
        custom_path: String::new(),
    };
    let job = crate::suggestions::provider::local_job(&settings, &p.request).ok()?;
    let engine = Handle::new(crate::suggestions::local::real(), Duration::from_secs(600));
    let started = Instant::now();
    let _ = engine.complete(job).blocking_recv();
    let took = started.elapsed().as_secs_f64() * 1000.0;
    engine.shutdown();
    Some(took)
}
