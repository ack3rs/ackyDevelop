//! Fakes for tests: sources that answer what they're told, and a `go`
//! that records what it was asked and edits go.mod as `go get` would.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use super::check::{Found, Source};
use super::service::GoRunner;

/// A source that answers `answer`, after `gate` lets it (if any).
pub struct Fake {
    pub name: &'static str,
    pub answer: Result<HashMap<String, Found>, String>,
    pub gate: Option<Mutex<Receiver<()>>>,
    pub asked: Mutex<usize>,
    /// Every path it was asked about.
    pub paths: Mutex<Vec<String>>,
    /// How many asks run now, and the most at once.
    pub running: Mutex<(usize, usize)>,
    /// How long each ask takes.
    pub delay: std::time::Duration,
}

impl Fake {
    pub fn new(name: &'static str, pairs: &[(&str, &str)]) -> Arc<Self> {
        Arc::new(Self::plain(name, pairs))
    }

    pub fn plain(name: &'static str, pairs: &[(&str, &str)]) -> Self {
        Self {
            name,
            answer: Ok(pairs
                .iter()
                .map(|(p, v)| {
                    (
                        p.to_string(),
                        Found {
                            version: v.to_string(),
                            time: None,
                        },
                    )
                })
                .collect()),
            gate: None,
            asked: Mutex::new(0),
            paths: Mutex::new(Vec::new()),
            running: Mutex::new((0, 0)),
            delay: std::time::Duration::ZERO,
        }
    }

    pub fn gated(name: &'static str, pairs: &[(&str, &str)]) -> (Arc<Self>, mpsc::Sender<()>) {
        let (send, recv) = mpsc::channel();
        let mut fake = Self::plain(name, pairs);
        fake.gate = Some(Mutex::new(recv));
        (Arc::new(fake), send)
    }
}

impl Source for Fake {
    fn name(&self) -> &'static str {
        self.name
    }
    fn ask(&self, _: &Path, paths: &[String]) -> Result<HashMap<String, Found>, String> {
        *self.asked.lock().unwrap() += 1;
        self.paths.lock().unwrap().extend(paths.iter().cloned());
        {
            let mut r = self.running.lock().unwrap();
            r.0 += 1;
            r.1 = r.1.max(r.0);
        }
        std::thread::sleep(self.delay);
        self.running.lock().unwrap().0 -= 1;
        if let Some(gate) = &self.gate {
            let _ = gate.lock().unwrap().recv();
        }
        self.answer.clone()
    }
}

/// Records each command; fails `go get` for paths in `fail`, and tidy
/// when `tidy_fails`. A failing `go get` scribbles on go.mod first, as
/// a half-done one might.
#[derive(Default)]
pub struct FakeGo {
    pub ran: Mutex<Vec<(PathBuf, String)>>,
    pub fail: Vec<String>,
    pub tidy_fails: bool,
    /// When given, each `go get` waits for a message on it before it ends
    /// (a failing one after scribbling).
    pub gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl FakeGo {
    /// Each command run, as `args` joined by spaces.
    pub fn commands(&self) -> Vec<String> {
        self.ran
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.1.clone())
            .collect()
    }
}

impl GoRunner for FakeGo {
    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        self.ran
            .lock()
            .unwrap()
            .push((dir.to_path_buf(), args.join(" ")));
        match args {
            ["get", what] => {
                let wait = || {
                    if let Some(gate) = self.gate.lock().unwrap().as_ref() {
                        let _ = gate.recv_timeout(std::time::Duration::from_secs(10));
                    }
                };
                let path = what.split('@').next().unwrap();
                if self.fail.iter().any(|f| f == path) {
                    // Scribbled on, then (at the gate) still running.
                    std::fs::write(dir.join("go.mod"), "broken").unwrap();
                    wait();
                    return Err(format!("go: {path}: no matching versions"));
                }
                wait();
                // As go get would: the require line gets the new version.
                let version = what.split('@').nth(1).unwrap_or_default();
                if let Ok(text) = std::fs::read_to_string(dir.join("go.mod")) {
                    let lines: Vec<String> = text
                        .split('\n')
                        .map(|line| {
                            let words: Vec<&str> = line.split_whitespace().collect();
                            let at = usize::from(words.first() == Some(&"require"));
                            if words.get(at) == Some(&path) && words.len() > at + 1 {
                                line.replacen(words[at + 1], version, 1)
                            } else {
                                line.to_owned()
                            }
                        })
                        .collect();
                    std::fs::write(dir.join("go.mod"), lines.join("\n")).unwrap();
                }
                Ok(String::new())
            }
            ["mod", "tidy"] if self.tidy_fails => Err("tidy: build failed".into()),
            _ => Ok(String::new()),
        }
    }
}
