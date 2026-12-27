//! Saving a file so that a failure part-way (a full disk, a network or
//! Dropbox folder going away, the app being killed) never leaves it empty or
//! half-written (#39).

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Who may read the file once it's saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// As it was (a new file gets the usual permissions).
    Keep,
    /// Only its owner (0600): files that hold keys.
    Private,
}

/// Replace what's in `path` with `bytes`.
pub fn replace(path: &Path, bytes: &[u8], access: Access) -> io::Result<()> {
    replace_with(path, access, |file| file.write_all(bytes))
}

/// [`replace`], with `fill` writing the new contents.
///
/// The new contents go to a hidden file in the same folder, reach the disk,
/// then take the file's place in one rename: until then the old file is
/// whole. It writes into the file itself instead (as before) only when a
/// rename would lose something: the file has other hard links, or the
/// folder won't take a new file.
fn replace_with(
    path: &Path,
    access: Access,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    // Through a symlink, save the file it points to and keep the link.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = fs::metadata(&path).ok();
    if old.as_ref().is_some_and(|m| m.nlink() > 1) {
        return in_place(&path, access, fill);
    }
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let (tmp, mut file) = match temp_file(dir, &path, access) {
        Ok(made) => made,
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            return in_place(&path, access, fill);
        }
        Err(err) => return Err(err),
    };
    let written = (|| {
        if let (Access::Keep, Some(old)) = (access, &old) {
            file.set_permissions(old.permissions())?;
        }
        fill(&mut file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path)
    })();
    if let Err(err) = written {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    // The rename itself reaches the disk with the folder.
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// A new hidden file beside `path`, `.name.acky-<pid>-<n>.tmp`.
fn temp_file(dir: &Path, path: &Path, access: Access) -> io::Result<(PathBuf, File)> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{name}.acky-{}-{n}.tmp", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        if access == Access::Private {
            options.mode(0o600);
        }
        match options.open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
}

/// Write into the file itself: not safe from a failure part-way, but keeps
/// its hard links.
fn in_place(
    path: &Path,
    access: Access,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    if access == Access::Private {
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if access == Access::Private {
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    fill(&mut file)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_write_that_fails_part_way_leaves_the_old_file_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.go");
        fs::write(&file, "package main\n\nfunc main() {}\n").unwrap();

        let failed = replace_with(&file, Access::Keep, |out| {
            out.write_all(b"package ma")?;
            Err(io::Error::other("disk full"))
        });

        assert!(failed.is_err());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "package main\n\nfunc main() {}\n"
        );
        assert_eq!(names(dir.path()), ["main.go"], "no temp file left behind");
    }

    #[test]
    fn someone_reading_the_file_while_it_is_saved_sees_the_old_text_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        fs::write(&file, "old").unwrap();
        let mut reader = File::open(&file).unwrap();

        replace(&file, b"new text", Access::Keep).unwrap();

        let mut seen = String::new();
        io::Read::read_to_string(&mut reader, &mut seen).unwrap();
        assert_eq!(seen, "old");
        assert_eq!(fs::read_to_string(&file).unwrap(), "new text");
    }

    #[test]
    fn a_new_file_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new.txt");
        replace(&file, b"hello", Access::Keep).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
        assert_eq!(names(dir.path()), ["new.txt"]);
    }

    #[test]
    fn a_script_stays_executable() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("build.sh");
        fs::write(&file, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();

        replace(&file, b"#!/bin/sh\nmake\n", Access::Keep).unwrap();

        assert_eq!(mode(&file), 0o750);
    }

    #[test]
    fn saving_through_a_symlink_changes_the_file_it_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.toml");
        let link = dir.path().join("link.toml");
        fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        replace(&link, b"new", Access::Keep).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
        assert_eq!(names(dir.path()), ["link.toml", "real.toml"]);
    }

    #[test]
    fn a_hard_linked_file_changes_under_both_names() {
        let dir = tempfile::tempdir().unwrap();
        let one = dir.path().join("one.txt");
        let two = dir.path().join("two.txt");
        fs::write(&one, "old").unwrap();
        fs::hard_link(&one, &two).unwrap();

        replace(&one, b"new", Access::Keep).unwrap();

        assert_eq!(fs::read_to_string(&two).unwrap(), "new");
        assert_eq!(fs::metadata(&one).unwrap().nlink(), 2);
    }

    #[test]
    fn a_file_next_to_it_with_the_same_stem_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.go");
        let neighbour = dir.path().join("main.tmp");
        fs::write(&file, "old").unwrap();
        fs::write(&neighbour, "mine").unwrap();

        replace(&file, b"new", Access::Keep).unwrap();

        assert_eq!(fs::read_to_string(&neighbour).unwrap(), "mine");
    }

    #[test]
    fn a_folder_it_cannot_add_files_to_still_saves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();

        let saved = replace(&file, b"new", Access::Keep);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();

        saved.unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    }

    #[test]
    fn a_private_file_is_owner_only_even_if_it_was_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.toml");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();

        replace(&file, b"api_key = \"x\"", Access::Private).unwrap();

        assert_eq!(mode(&file), 0o600);
    }

    #[test]
    fn a_new_private_file_is_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.toml");
        replace(&file, b"api_key = \"x\"", Access::Private).unwrap();
        assert_eq!(mode(&file), 0o600);
    }
}
