//! A workspace owns one Go documentation worker. Only the worker touches
//! the toolchain and disk. The editor polls shared results after a repaint.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, mpsc},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub kind: String,
    pub signature: String,
}

type Key = (PathBuf, String);
type Members = Arc<Vec<Member>>;
#[derive(Clone)]
pub enum Lookup {
    Loading,
    Ready(Members),
    Unavailable,
}

#[derive(Clone)]
pub struct Service {
    root: PathBuf,
    results: Arc<Mutex<HashMap<Key, Lookup>>>,
    requests: mpsc::Sender<Key>,
}

impl Service {
    pub fn new(root: &Path, ctx: egui::Context) -> Self {
        let (requests, rx) = mpsc::channel::<Key>();
        let results = Arc::new(Mutex::new(HashMap::new()));
        let service = Self {
            root: root.into(),
            results: results.clone(),
            requests,
        };
        let root = root.to_owned();
        std::thread::spawn(move || {
            // Go may resolve modules or start a toolchain; none of that gets to
            // hold up a keystroke.
            let mut cache: Option<BTreeMap<String, Vec<Member>>> = None;
            for (dir, path) in rx {
                let entries = cache.get_or_insert_with(|| {
                    fs::read_to_string(crate::project_dir::cache_path(&root, "godoc.toml"))
                        .ok()
                        .and_then(|s| toml::from_str(&s).ok())
                        .unwrap_or_default()
                });
                let members = load(&dir, &path, entries, &root);
                results.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    (dir, path),
                    members.map_or(Lookup::Unavailable, |m| Lookup::Ready(Arc::new(m))),
                );
                ctx.request_repaint();
            }
        });
        service
    }

    pub fn lookup(&self, dir: Option<&Path>, path: &str) -> Lookup {
        let key = (dir.unwrap_or(&self.root).to_owned(), path.to_owned());
        let mut results = self.results.lock().unwrap_or_else(|e| e.into_inner());
        results
            .entry(key.clone())
            .or_insert_with(|| {
                if self.requests.send(key).is_ok() {
                    Lookup::Loading
                } else {
                    Lookup::Unavailable
                }
            })
            .clone()
    }
}

pub(crate) fn go(dir: &Path, args: &[&str]) -> Option<String> {
    let executable = if cfg!(target_os = "macos")
        && std::env::var_os("PATH")
            .is_none_or(|p| !std::env::split_paths(&p).any(|d| d.join("go").is_file()))
    {
        [
            "/opt/homebrew/bin/go",
            "/usr/local/go/bin/go",
            "/usr/local/bin/go",
        ]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .unwrap_or("go")
    } else {
        "go"
    };
    let output = Command::new(executable)
        .current_dir(dir)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn load(
    dir: &Path,
    path: &str,
    cache: &mut BTreeMap<String, Vec<Member>>,
    root: &Path,
) -> Option<Vec<Member>> {
    let env = go(
        dir,
        &["env", "GOVERSION", "GOMOD", "GOWORK", "GOOS", "GOARCH"],
    )?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    env.hash(&mut hash);
    for manifest in env
        .lines()
        .skip(1)
        .take(2)
        .map(Path::new)
        .filter(|p| p.is_file() && *p != Path::new("/dev/null"))
    {
        fs::read(manifest).ok()?.hash(&mut hash);
    }
    let key = format!("{}-{path}", hash.finish());
    if let Some(m) = cache.get(&key) {
        return Some(m.clone());
    }
    let short = go(dir, &["doc", "-short", path])?;
    let mut members = BTreeMap::new();
    let mut grouped = false;
    for line in short.lines().map(str::trim) {
        let Some((kind, signature)) = line.split_once(' ') else {
            continue;
        };
        if matches!(kind, "const" | "var") && signature.ends_with(" ...") {
            grouped = true;
        }
        add(&mut members, kind, signature);
    }
    // The short listing collapses grouped constants and variables after
    // the first declaration. Read those groups from the expanded listing.
    if grouped {
        let full = go(dir, &["doc", "-all", path])?;
        let mut group = None;
        for line in full.lines() {
            match line {
                "const (" => group = Some("const"),
                "var (" => group = Some("var"),
                ")" => group = None,
                _ if line.starts_with('\t') => {
                    if let Some(kind) = group {
                        let sig = line.trim().split(" //").next().unwrap();
                        add(&mut members, kind, sig);
                    }
                }
                _ => {}
            }
        }
    }
    let list: Vec<_> = members.into_values().collect();
    cache.insert(key, list.clone());
    if let Ok(file) = crate::project_dir::cache_file(root, "godoc.toml")
        && let Ok(data) = toml::to_string(cache)
        && let Some(parent) = file.parent()
        && let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent)
    {
        use std::io::Write;
        if tmp.write_all(data.as_bytes()).is_ok() {
            let _ = tmp.persist(file);
        }
    }
    Some(list)
}

fn add(members: &mut BTreeMap<String, Member>, kind: &str, signature: &str) {
    if !matches!(kind, "func" | "type" | "var" | "const") {
        return;
    }
    let mut rest = signature;
    loop {
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if name.is_empty() {
            break;
        }
        if name.starts_with(char::is_uppercase) {
            members.insert(
                name.into(),
                Member {
                    name: name.into(),
                    kind: kind.into(),
                    signature: signature.into(),
                },
            );
        }
        if !matches!(kind, "var" | "const") {
            break;
        }
        let Some(next) = rest[end..].trim_start().strip_prefix(',') else {
            break;
        };
        rest = next.trim_start();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_module_dependency_exports_and_disk_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        if go(dir, &["version"]).is_none() {
            return;
        }
        let dep = dir.join("dep");
        fs::create_dir(&dep).unwrap();
        fs::write(dir.join("go.mod"),"module example.org/app\n\ngo 1.22\nrequire example.org/lib v0.0.0\nreplace example.org/lib => ./dep\n").unwrap();
        fs::write(dep.join("go.mod"), "module example.org/lib\n\ngo 1.22\n").unwrap();
        fs::write(dep.join("lib.go"),"package lib\nconst (First=1; Second=2)\nvar (Alpha=1; Beta=2)\ntype Value struct{}\nfunc NewValue() *Value{return nil}\nfunc (Value) Method(){}\nfunc private(){}\n").unwrap();
        let mut cache = BTreeMap::new();
        let items = load(dir, "example.org/lib", &mut cache, dir).unwrap();
        assert_eq!(
            items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "Beta", "First", "NewValue", "Second", "Value"]
        );
        let data = fs::read_to_string(crate::project_dir::cache_path(dir, "godoc.toml")).unwrap();
        let mut disk = toml::from_str(&data).unwrap();
        fs::remove_file(dep.join("lib.go")).unwrap();
        assert_eq!(
            load(dir, "example.org/lib", &mut disk, dir).unwrap().len(),
            6
        );
        fs::write(dir.join("go.mod"), "module example.org/other\n\ngo 1.22\n").unwrap();
        assert!(load(dir, "example.org/lib", &mut disk, dir).is_none());
    }
}
