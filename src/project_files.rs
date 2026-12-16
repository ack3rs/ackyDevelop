//! Walking a project's source files. Shared by the bookmark scanner (#21)
//! and, later, the Go/HTMX index (#13) and git status (#14).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Folders never scanned: tooling, dependencies and build output.
const SKIP_DIRS: &[&str] = &["node_modules", "target", "vendor", "dist", "build"];

/// Files larger than this are skipped.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Extensions that are never text.
const BINARY: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "ico", "icns", "webp", "bmp", "tiff", "pdf", "zip", "gz", "tgz",
    "tar", "bz2", "xz", "7z", "wasm", "car", "ttf", "otf", "woff", "woff2", "mp3", "mp4", "mov",
    "wav", "so", "dylib", "dll", "a", "o", "exe", "bin", "class", "jar", "db", "sqlite",
];

/// What a file looked like last time, to skip unchanged ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

/// Every candidate text file under `root` with its stamp. Hidden folders
/// (`.git`, `.idea`…), dependency and build folders, binary extensions and
/// files over [`MAX_FILE_BYTES`] are left out. Symlinked folders are not
/// followed, so loops are impossible.
pub fn walk(root: &Path) -> Vec<(PathBuf, Stamp)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.filter_map(Result::ok) {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                if !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_ref()) {
                    stack.push(path);
                }
                continue;
            }
            if !kind.is_file() || name == ".DS_Store" {
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if BINARY.contains(&ext.as_str()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > MAX_FILE_BYTES {
                continue;
            }
            out.push((
                path,
                Stamp {
                    modified: meta.modified().ok(),
                    len: meta.len(),
                },
            ));
        }
    }
    out
}

/// The file as text, or None if it isn't UTF-8.
pub fn read_text(path: &Path) -> Option<String> {
    String::from_utf8(fs::read(path).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_source_and_skips_noise() {
        let dir = std::env::temp_dir().join(format!("acky-walk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for d in ["src", ".git", "node_modules/x", "vendor/y"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join("main.go"), "").unwrap();
        fs::write(dir.join("src/a.html"), "").unwrap();
        fs::write(dir.join("logo.png"), "").unwrap();
        fs::write(dir.join(".git/HEAD"), "").unwrap();
        fs::write(dir.join("node_modules/x/i.js"), "").unwrap();
        fs::write(dir.join("vendor/y/v.go"), "").unwrap();
        let mut names: Vec<_> = walk(&dir)
            .into_iter()
            .map(|(p, _)| p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["main.go", "src/a.html"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
