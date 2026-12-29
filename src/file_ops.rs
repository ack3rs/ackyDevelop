//! Project tree mutations. Always publish to a new name, never replace an
//! existing item. Do not follow links while copying or removing a tree.
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Template {
    Go,
    GoTest,
    GoHtml,
    Html,
    Css,
    JavaScript,
    Markdown,
    Yaml,
    Makefile,
    Env,
    Plain,
    Folder,
}

impl Template {
    pub const MENU: &[(Self, &str, &str)] = &[
        (Self::Go, "Go File", "untitled.go"),
        (Self::GoTest, "Go Test File", "untitled_test.go"),
        (Self::GoHtml, "Go Template", "untitled.gohtml"),
        (Self::Html, "HTML", "index.html"),
        (Self::Css, "CSS", "style.css"),
        (Self::JavaScript, "JavaScript", "index.js"),
        (Self::Markdown, "Markdown", "README.md"),
        (Self::Yaml, "YAML", "config.yml"),
        (Self::Makefile, "Makefile", "Makefile"),
        (Self::Env, ".env", ".env"),
        (Self::Plain, "Plain File", "untitled.txt"),
        (Self::Folder, "New Folder", "New Folder"),
    ];

    fn suffix(self) -> &'static str {
        match self {
            Self::Go => ".go",
            Self::GoTest => "_test.go",
            Self::GoHtml => ".gohtml",
            Self::Html => ".html",
            Self::Css => ".css",
            Self::JavaScript => ".js",
            Self::Markdown => ".md",
            Self::Yaml => ".yml",
            Self::Env => ".env",
            _ => "",
        }
    }

    pub fn filename(self, name: &str) -> String {
        let suffix = self.suffix();
        if name.to_ascii_lowercase().ends_with(suffix)
            || (self == Self::Env && name.starts_with(".env."))
            || (self == Self::Yaml && name.to_ascii_lowercase().ends_with(".yaml"))
        {
            return name.to_owned();
        }
        let stem = if self == Self::GoTest {
            name.trim_end_matches(".go").trim_end_matches("_test")
        } else {
            name
        };
        format!("{stem}{suffix}")
    }

    pub(crate) fn contents(self, path: &Path) -> String {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        match self {
            Self::Go | Self::GoTest => {
                let package = go_package(path);
                if self == Self::GoTest {
                    let name: String = stem
                        .trim_end_matches("_test")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    format!(
                        "package {package}\n\nimport \"testing\"\n\nfunc Test_{name}(t *testing.T) {{\n}}\n"
                    )
                } else {
                    format!("package {package}\n")
                }
            }
            Self::GoHtml => format!("{{{{define {stem:?}}}}}\n\n{{{{end}}}}\n"),
            Self::Html => concat!(
                "<!doctype html>\n<html lang=\"en\">\n<head>\n",
                "    <meta charset=\"utf-8\">\n    <title></title>\n",
                "</head>\n<body>\n\n</body>\n</html>\n",
            )
            .into(),
            Self::Css => ":root {\n}\n".into(),
            Self::JavaScript => "\"use strict\";\n".into(),
            Self::Markdown => format!("# {stem}\n"),
            Self::Makefile => ".PHONY: all\n\nall:\n\t@echo \"Ready\"\n".into(),
            Self::Env => "# Environment variables\n".into(),
            Self::Yaml | Self::Plain | Self::Folder => String::new(),
        }
    }
}

fn go_package(path: &Path) -> String {
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .unwrap_or_default()
        .to_string_lossy();
    let mut package: String = folder
        .chars()
        .filter(|c| c.is_alphabetic() || c.is_ascii_digit() || *c == '_')
        .collect();
    if package.is_empty() || package == "_" {
        return "main".into();
    }
    let keywords = "break default func interface select case defer go map struct chan else goto package switch const fallthrough if range type continue for import return var";
    if package.starts_with(char::is_numeric) || keywords.split_whitespace().any(|s| s == package) {
        package.insert(0, '_');
    }
    package
}

#[derive(Debug, Clone)]
pub enum Operation {
    Create(Template, PathBuf),
    Move(PathBuf, PathBuf),
    Copy(PathBuf, PathBuf),
    Remove { path: PathBuf, permanent: bool },
}

pub fn validate_name(name: &str) -> io::Result<()> {
    if name.trim().is_empty()
        || name.contains(['/', '\\', '\0'])
        || matches!(name, "." | "..")
        || Path::new(name).file_name() != Some(name.as_ref())
    {
        return Err(io::Error::other("Enter a single file or folder name."));
    }
    Ok(())
}

/// Reject stale tree paths and paths reached through a linked parent.
/// The project root itself may be a symlink.
fn check_path(root: &Path, path: &Path) -> io::Result<()> {
    let relative = path.strip_prefix(root).map_err(io::Error::other)?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(io::Error::other("Choose an item inside the project."));
    }
    let parent = relative.parent().unwrap();
    if root.canonicalize()?.join(parent) != root.join(parent).canonicalize()? {
        return Err(io::Error::other(
            "Edit the original folder instead of a linked folder.",
        ));
    }
    Ok(())
}

impl Operation {
    pub fn destination(&self) -> Option<&Path> {
        match self {
            Self::Create(_, to) | Self::Move(_, to) | Self::Copy(_, to) => Some(to),
            Self::Remove { .. } => None,
        }
    }

    pub fn run(&self, root: &Path) -> io::Result<()> {
        if let Self::Move(from, to) = self
            && case_change(from, to)
        {
            check_path(root, from)?;
            check_path(root, to)?;
            // The same file under one name: nothing can be replaced.
            return fs::rename(from, to);
        }
        if let Some(to) = self.destination() {
            check_path(root, to)?;
            if to.symlink_metadata().is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Name already exists. Choose another name.",
                ));
            }
        }
        match self {
            Self::Create(Template::Folder, to) => fs::create_dir(to),
            Self::Create(kind, to) => {
                let mut file = fs::File::create_new(to)?;
                file.write_all(kind.contents(to).as_bytes())
            }
            Self::Move(from, to) | Self::Copy(from, to) => {
                check_path(root, from)?;
                if to.starts_with(from) {
                    return Err(io::Error::other("A folder cannot be pasted inside itself."));
                }
                if matches!(self, Self::Move(..)) {
                    return move_new(from, to);
                }
                // A half-copied folder looks real enough to ruin someone's afternoon;
                // stage it privately and publish only when every child made it.
                let stage = tempfile::Builder::new().prefix(".acky-copy-").tempdir_in(
                    to.parent()
                        .ok_or_else(|| io::Error::other("Choose a folder to copy into."))?,
                )?;
                let item = stage.path().join("item");
                copy_item(from, &item)?;
                move_new(&item, to)
            }
            Self::Remove { path, permanent } => {
                check_path(root, path)?;
                if !permanent {
                    let context = trash::TrashContext::default();
                    #[cfg(target_os = "macos")]
                    let context = {
                        use trash::macos::{DeleteMethod, TrashContextExtMacos};
                        let mut native = context;
                        native.set_delete_method(DeleteMethod::NsFileManager);
                        native
                    };
                    context.delete(path).map_err(io::Error::other)
                } else if path.symlink_metadata()?.is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                }
            }
        }
    }
}

/// Whether `to` only changes the case of `from`'s name on a disk that
/// ignores case (macOS by default), so both name the same file.
fn case_change(from: &Path, to: &Path) -> bool {
    let (Some(a), Some(b)) = (from.file_name(), to.file_name()) else {
        return false;
    };
    if a == b
        || from.parent() != to.parent()
        || a.to_string_lossy().to_lowercase() != b.to_string_lossy().to_lowercase()
    {
        return false;
    }
    same_file(from, to)
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.symlink_metadata(), b.symlink_metadata()) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_: &Path, _: &Path) -> bool {
    false
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    // NOREPLACE closes the check-then-create race; "I checked a moment ago" is not a lock.
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

fn copy_item(from: &Path, to: &Path) -> io::Result<()> {
    let meta = from.symlink_metadata()?;
    if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_item(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if meta.is_file() {
        fs::copy(from, to)?;
        return Ok(());
    }
    #[cfg(unix)]
    if meta.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    Err(io::Error::other("Cannot copy this type of item."))
}

pub fn copy_name(dir: &Path, source: &Path) -> String {
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    let (stem, suffix) = if !source.is_dir()
        && let Some(ext) = source.extension()
    {
        (
            source.file_stem().unwrap().to_string_lossy(),
            format!(".{}", ext.to_string_lossy()),
        )
    } else {
        (name, String::new())
    };
    for i in 1.. {
        let number = if i == 1 {
            String::new()
        } else {
            format!(" {i}")
        };
        let candidate = format!("{stem} copy{number}{suffix}");
        if dir.join(&candidate).symlink_metadata().is_err() {
            return candidate;
        }
    }
    unreachable!()
}

/// Remap a moved item and all descendants using whole path components.
pub fn relocated(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;
    Some(if rest.as_os_str().is_empty() {
        new.to_owned()
    } else {
        new.join(rest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_changes_only_the_case_of_a_name() {
        // macOS disks ignore case: the new name "exists" because it is the
        // same file, and the rename must still go through.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let from = root.join("Deployment.yaml");
        fs::write(&from, "kind: Deployment\n").unwrap();
        let to = root.join("deployment.yaml");
        Operation::Move(from, to.clone()).run(root).unwrap();
        let names: Vec<String> = fs::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["deployment.yaml"]);
        assert_eq!(fs::read_to_string(&to).unwrap(), "kind: Deployment\n");
    }

    #[test]
    fn a_case_change_still_refuses_a_different_file() {
        // Two real files on a case-sensitive disk: not a case change.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let from = root.join("Notes.md");
        fs::write(&from, "a").unwrap();
        let other = root.join("notes.md");
        if other.exists() {
            return; // case-insensitive disk: there is only one file
        }
        fs::write(&other, "b").unwrap();
        let err = Operation::Move(from, other.clone()).run(root).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&other).unwrap(), "b");
    }

    #[test]
    fn templates_supply_extensions_and_valid_packages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let parent = root.join("internal/orders");
        fs::create_dir_all(&parent).unwrap();
        for &(kind, _, default_name) in Template::MENU {
            let to = parent.join(kind.filename(default_name));
            Operation::Create(kind, to.clone()).run(root).unwrap();
            assert_eq!(to.is_dir(), kind == Template::Folder);
            if kind != Template::Folder {
                assert_eq!(fs::read_to_string(&to).unwrap(), kind.contents(&to));
            }
        }
        assert_eq!(
            fs::read_to_string(parent.join("untitled.go")).unwrap(),
            "package orders\n"
        );
        assert!(
            fs::read_to_string(parent.join("untitled_test.go"))
                .unwrap()
                .contains("import \"testing\"")
        );
        assert_eq!(Template::GoTest.filename("order.go"), "order_test.go");
        assert_eq!(Template::GoTest.filename("order_test"), "order_test.go");
        assert_eq!(Template::Env.filename(".env.local"), ".env.local");
        assert_eq!(Template::Markdown.filename("notes"), "notes.md");
        assert_eq!(Template::Yaml.filename("deploy"), "deploy.yml");
        assert_eq!(Template::Yaml.filename("deploy.yml"), "deploy.yml");
        assert_eq!(Template::Yaml.filename("deploy.yaml"), "deploy.yaml");
        assert!(parent.join("config.yml").is_file(), "from the menu's name");
        assert_eq!(
            go_package(Path::new("/internal/123-orders/x.go")),
            "_123orders"
        );
        assert_eq!(go_package(Path::new("/internal/type/x.go")), "_type");
    }

    #[test]
    fn reject_invalid_names_collisions_and_root_mutations() {
        for name in [
            "",
            " ",
            "..",
            ".",
            "nested/file",
            "../x",
            "/tmp",
            "a\\b",
            "a\0b",
        ] {
            assert!(validate_name(name).is_err());
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = root.join("file.go");
        let dest = root.join("other.go");
        fs::write(&src, "original").unwrap();
        fs::write(&dest, "keep").unwrap();
        for op in [
            Operation::Create(Template::Go, dest.clone()),
            Operation::Copy(src.clone(), dest.clone()),
            Operation::Move(src.clone(), dest.clone()),
            Operation::Remove {
                path: root.to_owned(),
                permanent: true,
            },
            Operation::Create(Template::Plain, root.join("../invalid")),
        ] {
            assert!(op.run(root).is_err());
        }
        assert_eq!(fs::read_to_string(src).unwrap(), "original");
        assert_eq!(fs::read_to_string(dest).unwrap(), "keep");
    }

    #[test]
    fn copy_tree_never_merges_or_recurses_into_itself() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = root.join("src");
        fs::create_dir_all(src.join("lib")).unwrap();
        fs::write(src.join("lib/a.go"), "original").unwrap();
        assert!(
            Operation::Copy(src.clone(), src.join("lib/child"))
                .run(root)
                .is_err()
        );
        let dest = root.join(copy_name(root, &src));
        Operation::Copy(src.clone(), dest.clone())
            .run(root)
            .unwrap();
        assert_eq!(copy_name(root, &src), "src copy 2");
        Operation::Remove {
            path: src,
            permanent: true,
        }
        .run(root)
        .unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("lib/a.go")).unwrap(),
            "original"
        );
    }

    #[cfg(unix)]
    #[test]
    fn linked_folders_cannot_mutate_outside_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert!(
            Operation::Create(Template::Plain, link.join("outside"))
                .run(&root)
                .is_err()
        );
        Operation::Remove {
            path: link,
            permanent: true,
        }
        .run(&root)
        .unwrap();
        assert!(root.is_dir());
    }

    #[test]
    fn a_path_with_no_name_gets_a_copy_name_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let name = copy_name(dir.path(), Path::new("/"));
        assert!(!name.is_empty());
    }
}
