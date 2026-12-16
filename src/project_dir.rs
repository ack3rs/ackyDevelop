//! The per-project `.acky/` folder, like `.idea/` or `.vscode/`: files and
//! settings that belong to one project. Created at the project root the
//! first time something needs it.
//!
//! ```text
//! .acky/
//!   .gitignore        ignores cache/ (written once, yours to edit)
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

const GITIGNORE: &str = "\
# ackyDevelop project folder. Files here describe this project.
# cache/ is rebuilt automatically and is specific to this machine.
cache/
";

/// `root/.acky`, created (with its `.gitignore`) if missing.
pub fn ensure(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join(DIR);
    fs::create_dir_all(&dir)?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        fs::write(ignore, GITIGNORE)?;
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
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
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
}
