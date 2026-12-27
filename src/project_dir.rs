//! The per-project `.acky/` folder, like `.idea/` or `.vscode/`: files and
//! settings that belong to one project. Created at the project root the
//! first time something needs it.
//!
//! ```text
//! .acky/
//!   .gitignore        ignores cache/ and itself (written once, yours to edit)
//!   cache/            per-machine data that can be rebuilt, e.g. the
//!     bookmarks.toml  bookmark/TODO/link index (#21)
//!     session.toml    open tabs, positions and panels (#50)
//!   plugins.toml      the project's shared plugins (#40; shared, so no keys)
//! ```
//!
//! Project settings meant to be shared (committed) will live directly in
//! `.acky/`; anything that can be regenerated goes in `cache/`.
//!
//! **Keys never go here.** API keys, tokens and passwords live only in the
//! user's own settings.toml (`settings::config_dir`), never in `.acky/`,
//! which may be committed. Shared files are written with [`write_shared`],
//! which refuses anything named like a secret.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DIR: &str = ".acky";

/// Ignores itself too, so opening a project gives git nothing new: the
/// folder only shows up once it holds a file to share (#67).
const GITIGNORE: &str = "\
# ackyDevelop project folder. Files here describe this project.
# cache/ is rebuilt automatically and is specific to this machine.
cache/
# This file too: nothing here needs committing until a shared file is.
.gitignore
";

/// What versions before #67 wrote, which listed itself as new in git.
const OLD_GITIGNORE: &str = "\
# ackyDevelop project folder. Files here describe this project.
# cache/ is rebuilt automatically and is specific to this machine.
cache/
";

/// `root/.acky`, created (with its `.gitignore`) if missing. A .gitignore
/// an earlier version wrote is brought up to date; an edited one is yours.
pub fn ensure(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join(DIR);
    fs::create_dir_all(&dir)?;
    let ignore = dir.join(".gitignore");
    let old = fs::read_to_string(&ignore).ok();
    if old.is_none() || old.as_deref() == Some(OLD_GITIGNORE) {
        write_atomic(&ignore, GITIGNORE)?;
    }
    Ok(dir)
}

/// `root/.acky/cache/<name>`, creating the folders.
pub fn cache_file(root: &Path, name: &str) -> io::Result<PathBuf> {
    let dir = ensure(root)?.join("cache");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(name))
}

/// Where `cache_file` would be, without creating anything.
pub fn cache_path(root: &Path, name: &str) -> PathBuf {
    root.join(DIR).join("cache").join(name)
}

/// Write `text` to `path` atomically (temp file, then rename), so a crash
/// never leaves a half-written file.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    crate::safe_write::replace(path, text.as_bytes(), crate::safe_write::Access::Keep)
}

/// Names that look like they hold a secret: `api_key`, `GITHUB_TOKEN`,
/// `password`, `client-secret`… Checked word by word, so `APIKEY` and
/// `AuthToken` count too.
pub fn secret_like(name: &str) -> bool {
    const WORDS: [&str; 6] = ["key", "token", "secret", "password", "passwd", "credential"];
    name.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        // Plurals count too: `keys`, `credentials`.
        .map(|part| part.strip_suffix('s').unwrap_or(part))
        .any(|part| WORDS.iter().any(|w| part.ends_with(w)))
}

/// A line that sets an environment-style secret: `GROK_API_KEY=xai-…`,
/// `export DB_PASSWORD=…` (a key, token, secret or password name, with a
/// value). Code that only *reads* one (`os.Getenv("API_KEY")`) isn't.
/// Used before sending code to a model and before saving a shared file.
pub fn sets_a_secret(line: &str) -> bool {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    let Some((name, value)) = line.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && !value.trim().is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && secret_like(name)
}

/// Every key in `table` (at any depth) that looks like a secret, as a
/// dotted path.
fn secret_keys(table: &toml::Table, path: &str, out: &mut Vec<String>) {
    for (key, value) in table {
        let here = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        if secret_like(key) {
            out.push(here.clone());
        }
        match value {
            toml::Value::Table(t) => secret_keys(t, &here, out),
            toml::Value::Array(items) => {
                for item in items {
                    if let toml::Value::Table(t) = item {
                        secret_keys(t, &here, out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Write a shared (committable) `.acky/` file, refusing it when anything
/// in it is named like a key, token or password: those belong in the
/// user's own settings, never in a file that may be committed.
pub fn write_shared(path: &Path, text: &str) -> Result<(), String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    secret_keys(&table, "", &mut found);
    if !found.is_empty() {
        return Err(format!(
            "Not saved: {} looks like a key or password, and .acky/ may be committed. \
             Keep secrets out of the project: put them in an env file that git ignores, \
             or in your own settings.",
            found.join(", ")
        ));
    }
    write_atomic(path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_files_refuse_anything_named_like_a_secret() {
        for name in [
            "api_key",
            "OPENAI_API_KEY",
            "APIKEY",
            "GITHUB_TOKEN",
            "AuthToken",
            "password",
            "client-secret",
            "aws.credentials",
        ] {
            assert!(secret_like(name), "{name}");
        }
        for name in [
            "GOFLAGS", "keyboard", "shortcut", "env_file", "PORT", "name",
        ] {
            assert!(!secret_like(name), "{name}");
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("run.toml");
        let err = write_shared(
            &file,
            "[[configs]]\nname = \"api\"\n[configs.env]\nPORT = \"8080\"\nOPENAI_API_KEY = \"sk-x\"\n",
        )
        .unwrap_err();
        assert!(err.contains("configs.env.OPENAI_API_KEY"), "{err}");
        assert!(!file.exists(), "nothing written");
        write_shared(
            &file,
            "[[configs]]\nname = \"api\"\n[configs.env]\nPORT = \"8080\"\n",
        )
        .unwrap();
        assert!(file.exists());
    }

    #[test]
    fn creates_folder_gitignore_and_cache() {
        let root = std::env::temp_dir().join(format!("acky-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let file = cache_file(&root, "x.toml").unwrap();
        assert_eq!(file, cache_path(&root, "x.toml"));
        assert!(root.join(".acky/cache").is_dir());
        let ignore = fs::read_to_string(root.join(".acky/.gitignore")).unwrap();
        assert!(ignore.lines().any(|l| l == "cache/"));
        // A user's own .gitignore is never overwritten.
        fs::write(root.join(".acky/.gitignore"), "mine\n").unwrap();
        ensure(&root).unwrap();
        assert_eq!(
            fs::read_to_string(root.join(".acky/.gitignore")).unwrap(),
            "mine\n"
        );
        write_atomic(&file, "a = 1\n").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "a = 1\n");
        fs::remove_dir_all(&root).unwrap();
    }

    /// What git lists as changed in `root`, relative to it.
    fn changed(root: &Path) -> Vec<String> {
        let top = root.canonicalize().unwrap();
        let (changes, _) = crate::git::work::status_and_ignored(&top).unwrap();
        changes
            .iter()
            .map(|c| c.path.strip_prefix(&top).unwrap().display().to_string())
            .collect()
    }

    /// #67: opening a project mustn't give git something new to commit (the
    /// tree lit .acky up, and Commit listed .acky/.gitignore).
    #[test]
    fn opening_a_project_leaves_git_with_nothing_new() {
        let repo = crate::git::tests::repo("acky-clean");
        let root = repo.path();
        write_atomic(&cache_file(root, "session.toml").unwrap(), "a = 1\n").unwrap();
        assert_eq!(changed(root), Vec::<String>::new());
    }

    /// A file meant to be shared still shows as new, to be committed.
    #[test]
    fn a_shared_file_in_the_project_folder_shows_as_new() {
        let repo = crate::git::tests::repo("acky-shared");
        let root = repo.path();
        let dir = ensure(root).unwrap();
        write_shared(&dir.join("plugins.toml"), "theme = \"x\"\n").unwrap();
        assert_eq!(changed(root), [".acky/plugins.toml"]);
    }

    /// A project opened by an earlier version has the old .gitignore, which
    /// listed itself as new: brought up to date, unless it was edited.
    #[test]
    fn the_old_gitignore_is_brought_up_to_date() {
        let repo = crate::git::tests::repo("acky-old");
        let root = repo.path();
        fs::create_dir_all(root.join(DIR)).unwrap();
        fs::write(
            root.join(".acky/.gitignore"),
            "# ackyDevelop project folder. Files here describe this project.\n\
             # cache/ is rebuilt automatically and is specific to this machine.\n\
             cache/\n",
        )
        .unwrap();
        ensure(root).unwrap();
        assert_eq!(changed(root), Vec::<String>::new());
    }
}
