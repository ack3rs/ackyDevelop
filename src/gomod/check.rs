//! Asking Go which modules have newer versions (#94). Two independent
//! sources, merged so that one failing never hides an update:
//!
//! - [`Latest`]: `go list -m -e -json <path>@latest …`, which works the
//!   same in a workspace and needs nothing downloaded;
//! - [`Outdated`]: `go list -mod=readonly -m -u -e -json all` with `GOWORK=off`, Go's own
//!   "what's outdated" listing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::parse::Require;
use super::version;

/// A newer version a source found, and when it was published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub version: String,
    pub time: Option<String>,
}

/// One way of finding newer versions.
pub trait Source: Send + Sync {
    fn name(&self) -> &'static str;
    /// The latest version of each of `paths` it could find, run in the
    /// module's folder `dir`.
    fn ask(&self, dir: &Path, paths: &[String]) -> Result<HashMap<String, Found>, String>;
}

pub struct Latest;
pub struct Outdated;

/// One source's answer: its name, and what it found or why it failed.
pub type Answer = (&'static str, Result<HashMap<String, Found>, String>);

/// What the sources found, merged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The newer version of each module path that has one.
    pub updates: BTreeMap<String, Found>,
    /// Each source that answered: its name, and whether it worked.
    pub sources: Vec<(&'static str, Result<(), String>)>,
}

/// Decode what `go list -m -json` printed (one JSON object after another).
/// With `update`, each module's `.Update` is what's newer; otherwise its
/// own `.Version` is the answer. Entries with an `Error` are left out.
pub fn parse_list_json(out: &str, update: bool) -> HashMap<String, Found> {
    let mut found = HashMap::new();
    for value in serde_json::Deserializer::from_str(out)
        .into_iter::<serde_json::Value>()
        .map_while(Result::ok)
    {
        if value.get("Error").is_some() {
            continue;
        }
        let Some(path) = value.get("Path").and_then(|p| p.as_str()) else {
            continue;
        };
        let source = if update {
            value.get("Update")
        } else {
            Some(&value)
        };
        let Some(version) = source
            .and_then(|s| s.get("Version"))
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let time = source
            .and_then(|s| s.get("Time"))
            .and_then(|t| t.as_str())
            .map(str::to_owned);
        found.insert(
            path.to_owned(),
            Found {
                version: version.to_owned(),
                time,
            },
        );
    }
    found
}

/// Per module, the newest version any source found that is newer than the
/// one required. Paths in `skip` (replaced, workspace members) are left
/// out; a failed source only has its error noted.
pub fn merge(requires: &[Require], skip: &HashSet<String>, answers: &[Answer]) -> Report {
    let mut report = Report::default();
    for (name, answer) in answers {
        report
            .sources
            .push((*name, answer.as_ref().map(|_| ()).map_err(Clone::clone)));
    }
    for require in requires.iter().filter(|r| !skip.contains(&r.path)) {
        let best = answers
            .iter()
            .filter_map(|(_, a)| a.as_ref().ok()?.get(&require.path))
            .filter(|f| version::newer(&require.version, &f.version))
            .max_by(|a, b| version::compare(&a.version, &b.version));
        if let Some(best) = best {
            report.updates.insert(require.path.clone(), best.clone());
        }
    }
    report
}

/// Where `go` is: on the PATH the tools get (an app opened from the
/// Finder lacks the shell's), else just `go`.
fn go_executable() -> PathBuf {
    std::env::split_paths(&crate::lsp::child_path())
        .map(|d| d.join("go"))
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("go"))
}

/// Run `go` in `dir`.
pub fn go(
    dir: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
) -> Result<String, String> {
    run(dir, &go_executable(), args, env, timeout)
}

impl Source for Latest {
    fn name(&self) -> &'static str {
        "go list @latest"
    }

    fn ask(&self, dir: &Path, paths: &[String]) -> Result<HashMap<String, Found>, String> {
        if paths.is_empty() {
            return Ok(HashMap::new());
        }
        let queries: Vec<String> = paths.iter().map(|p| format!("{p}@latest")).collect();
        let mut args = vec!["list", "-m", "-e", "-json"];
        args.extend(queries.iter().map(String::as_str));
        let out = go(dir, &args, &[], Duration::from_secs(60))?;
        Ok(parse_list_json(&out, false))
    }
}

impl Source for Outdated {
    fn name(&self) -> &'static str {
        "go list -u"
    }

    fn ask(&self, dir: &Path, _paths: &[String]) -> Result<HashMap<String, Found>, String> {
        let out = go(
            dir,
            // -mod=readonly: a vendor folder would otherwise refuse "all"
            // (#95), and the check must never write go.mod.
            &["list", "-mod=readonly", "-m", "-u", "-e", "-json", "all"],
            &[("GOWORK", "off")],
            Duration::from_secs(180),
        )?;
        Ok(parse_list_json(&out, true))
    }
}

/// Run `program` in `dir`: its output, or why it failed. Stopped after
/// `timeout`.
fn run(
    dir: &Path,
    program: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
) -> Result<String, String> {
    use std::io::Read;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(dir)
        .env("PATH", crate::lsp::child_path())
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own process group, so a timeout stops what it started too: git,
    // with GOPROXY=direct (#95).
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Couldn't run {}: {e}", program.display()))?;
    // Read as it comes: a full pipe would stall it.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                if let Some(group) = rustix::process::Pid::from_raw(child.id() as i32) {
                    use rustix::process::{Signal, kill_process_group};
                    let _ = kill_process_group(group, Signal::KILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Gave up after {} s", timeout.as_secs()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
    let err = String::from_utf8_lossy(&stderr.join().unwrap_or_default()).into_owned();
    if status.success() {
        Ok(out)
    } else {
        let why = if err.trim().is_empty() { &out } else { &err };
        Err(why.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_timeout_stops_what_it_started_too() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!("sleep 30 & echo $! > {}; wait", pid_file.display());
        let got = run(
            dir.path(),
            Path::new("/bin/sh"),
            &["-c", &script],
            &[],
            Duration::from_millis(500),
        );
        assert_eq!(got, Err("Gave up after 0 s".into()));
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let pid = rustix::process::Pid::from_raw(pid).unwrap();
        // Gone, or a zombie for a moment: either way, signal 0 soon fails.
        let start = Instant::now();
        while rustix::process::test_kill_process(pid).is_ok() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "the sleep is still running"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    const LATEST: &str = r#"{
	"Path": "golang.org/x/text",
	"Query": "latest",
	"Version": "v0.31.0",
	"Time": "2025-11-10T17:00:00Z"
}
{
	"Path": "example.com/private",
	"Query": "latest",
	"Error": {
		"Err": "module example.com/private: reading https://proxy.golang.org: 404 Not Found"
	}
}
{
	"Path": "github.com/go-chi/chi/v5",
	"Version": "v5.2.3"
}
"#;

    const OUTDATED: &str = r#"{
	"Path": "example.com/shop",
	"Main": true
}
{
	"Path": "golang.org/x/text",
	"Version": "v0.14.0",
	"Update": {
		"Path": "golang.org/x/text",
		"Version": "v0.32.0",
		"Time": "2025-12-01T00:00:00Z"
	}
}
{
	"Path": "github.com/google/uuid",
	"Version": "v1.6.0"
}
"#;

    fn req(path: &str, version: &str, indirect: bool) -> Require {
        Require {
            path: path.into(),
            version: version.into(),
            line: 0,
            indirect,
        }
    }

    fn found(v: &str) -> Found {
        Found {
            version: v.into(),
            time: None,
        }
    }

    #[test]
    fn latest_json_reads_versions_and_skips_errors() {
        let got = parse_list_json(LATEST, false);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got["golang.org/x/text"],
            Found {
                version: "v0.31.0".into(),
                time: Some("2025-11-10T17:00:00Z".into())
            }
        );
        assert_eq!(got["github.com/go-chi/chi/v5"].version, "v5.2.3");
    }

    #[test]
    fn outdated_json_reads_update_field() {
        let got = parse_list_json(OUTDATED, true);
        assert_eq!(got.len(), 1);
        assert_eq!(got["golang.org/x/text"].version, "v0.32.0");
        assert_eq!(
            got["golang.org/x/text"].time.as_deref(),
            Some("2025-12-01T00:00:00Z")
        );
    }

    #[test]
    fn merge_takes_highest_and_never_lower() {
        let requires = [
            req("golang.org/x/text", "v0.14.0", false),
            req("github.com/google/uuid", "v1.6.0", false),
            req("example.com/new", "v2.0.0", true),
        ];
        let a = HashMap::from([
            ("golang.org/x/text".to_owned(), found("v0.31.0")),
            ("github.com/google/uuid".to_owned(), found("v1.6.0")),
            ("example.com/new".to_owned(), found("v1.9.0")),
        ]);
        let b = HashMap::from([("golang.org/x/text".to_owned(), found("v0.32.0"))]);
        let report = merge(&requires, &HashSet::new(), &[("A", Ok(a)), ("B", Ok(b))]);
        assert_eq!(
            report.updates,
            BTreeMap::from([("golang.org/x/text".to_owned(), found("v0.32.0"))])
        );
        assert_eq!(report.sources, vec![("A", Ok(())), ("B", Ok(()))]);
    }

    #[test]
    fn merge_ignores_failed_sources_and_skipped_paths() {
        let requires = [
            req("golang.org/x/text", "v0.14.0", false),
            req("example.com/lib", "v0.0.0", false),
        ];
        let a = HashMap::from([
            ("golang.org/x/text".to_owned(), found("v0.31.0")),
            ("example.com/lib".to_owned(), found("v1.0.0")),
        ]);
        let skip = HashSet::from(["example.com/lib".to_owned()]);
        let report = merge(
            &requires,
            &skip,
            &[("A", Ok(a)), ("B", Err("no network".into()))],
        );
        assert_eq!(
            report.updates.keys().collect::<Vec<_>>(),
            ["golang.org/x/text"]
        );
        assert_eq!(report.sources[1], ("B", Err("no network".into())));
    }

    #[test]
    fn a_slow_command_is_stopped() {
        let start = Instant::now();
        let got = run(
            Path::new("/"),
            Path::new("/bin/sleep"),
            &["5"],
            &[],
            Duration::from_millis(200),
        );
        assert!(got.is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    /// Asks the real Go module proxy: run with `cargo test -- --ignored real_go`.
    #[test]
    #[ignore = "uses go and the network"]
    fn real_go_finds_an_update() {
        let dir = std::env::temp_dir().join(format!("acky-real-go-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("go.mod"),
            "module example.com/t\n\ngo 1.22\n\nrequire golang.org/x/text v0.3.0\n",
        )
        .unwrap();
        let paths = vec!["golang.org/x/text".to_owned()];
        let latest = Latest.ask(&dir, &paths).unwrap();
        assert!(version::newer(
            "v0.3.0",
            &latest["golang.org/x/text"].version
        ));
        let outdated = Outdated.ask(&dir, &paths).unwrap();
        assert!(version::newer(
            "v0.3.0",
            &outdated["golang.org/x/text"].version
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
