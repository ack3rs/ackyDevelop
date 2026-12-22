//! Which open project an MCP call is for (#28). One server answers for the
//! whole app, so every call names its project: HTTP clients by its name in
//! the URL, the bridge by the folder it runs in. Anything that could mean
//! more than one project, or none, is refused: never a guess.

use std::path::{Path, PathBuf};

/// What a call says about its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The project's name (its folder's name), from `?project=` in the URL.
    Name(String),
    /// The folder the client works in, from the bridge.
    Folder(PathBuf),
}

/// An open project, and how to reach its window.
pub struct Open<K> {
    pub key: K,
    pub name: String,
    pub path: PathBuf,
}

/// The window the call is for, or why there isn't one. Error texts name
/// projects, never their paths.
pub fn route<K: Copy>(open: &[Open<K>], to: &Target) -> Result<K, String> {
    if open.is_empty() {
        return Err("No project is open in ackyDevelop".into());
    }
    match to {
        Target::Name(name) => {
            let mut found = open.iter().filter(|o| o.name == *name);
            match (found.next(), found.next()) {
                (Some(one), None) => Ok(one.key),
                (Some(_), Some(_)) => Err(format!("More than one open project is called {name}")),
                (None, _) => Err(format!(
                    "{name} isn't open in ackyDevelop. Open projects: {}",
                    names(open)
                )),
            }
        }
        Target::Folder(folder) => open
            .iter()
            .map(|o| (depth(&o.path, folder), o))
            .filter(|(d, _)| *d > 0)
            .max_by_key(|(d, _)| *d)
            .map(|(_, o)| o.key)
            .ok_or_else(|| {
                let folder = resolved(folder);
                let shown = folder.file_name().map(|n| n.to_string_lossy());
                format!(
                    "{} isn't in a project open in ackyDevelop. Open projects: {}",
                    shown.as_deref().unwrap_or("That folder"),
                    names(open)
                )
            }),
    }
}

/// How deep `project` is if `folder` is in it (the innermost wins), else 0.
/// Both are resolved first (#32), so `..` and symlinks don't decide it.
pub fn depth(project: &Path, folder: &Path) -> usize {
    let (project, folder) = (resolved(project), resolved(folder));
    if folder.starts_with(&project) {
        project.components().count()
    } else {
        0
    }
}

/// The real path, links followed; for a path that isn't there, the path
/// with its `.` and `..` worked out.
fn resolved(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(part);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The open projects' names: sorted, each once.
pub fn names<K>(open: &[Open<K>]) -> String {
    let mut names: Vec<&str> = open.iter().map(|o| o.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(projects: &[&str]) -> Vec<Open<usize>> {
        projects
            .iter()
            .enumerate()
            .map(|(key, p)| Open {
                key,
                name: Path::new(p).file_name().unwrap().to_string_lossy().into(),
                path: PathBuf::from(p),
            })
            .collect()
    }

    fn name(n: &str) -> Target {
        Target::Name(n.into())
    }

    fn folder(f: &str) -> Target {
        Target::Folder(f.into())
    }

    #[test]
    fn a_name_finds_its_project() {
        let open = open(&["/p/one", "/q/scansan-api"]);
        assert_eq!(route(&open, &name("scansan-api")), Ok(1));
        assert_eq!(route(&open, &name("one")), Ok(0));
    }

    #[test]
    fn an_unknown_name_is_refused_listing_names_only() {
        let open = open(&["/p/one", "/q/two"]);
        let why = route(&open, &name("three")).unwrap_err();
        assert_eq!(
            why,
            "three isn't open in ackyDevelop. Open projects: one, two"
        );
        assert!(!why.contains('/'));
        // Exact: case matters.
        assert!(route(&open, &name("One")).is_err());
    }

    #[test]
    fn nothing_open_says_so() {
        let none = open(&[]);
        assert_eq!(
            route(&none, &name("one")),
            Err("No project is open in ackyDevelop".into())
        );
        assert_eq!(
            route(&none, &folder("/p/one")),
            Err("No project is open in ackyDevelop".into())
        );
    }

    #[test]
    fn two_projects_with_one_name_are_refused() {
        let open = open(&["/p/api", "/q/api"]);
        assert_eq!(
            route(&open, &name("api")),
            Err("More than one open project is called api".into())
        );
    }

    #[test]
    fn a_folder_in_a_project_finds_it() {
        let open = open(&["/p/one", "/q/two"]);
        assert_eq!(route(&open, &folder("/q/two")), Ok(1));
        assert_eq!(route(&open, &folder("/q/two/src/deep")), Ok(1));
        // A sibling whose name starts the same isn't inside.
        assert!(route(&open, &folder("/q/twofold")).is_err());
    }

    #[test]
    fn the_innermost_project_wins() {
        let open = open(&["/p/one", "/p/one/two"]);
        assert_eq!(route(&open, &folder("/p/one/two/src")), Ok(1));
        assert_eq!(route(&open, &folder("/p/one/src")), Ok(0));
    }

    #[test]
    fn a_folder_in_no_project_is_refused() {
        let open = open(&["/p/one"]);
        let why = route(&open, &folder("/x/elsewhere")).unwrap_err();
        assert_eq!(
            why,
            "elsewhere isn't in a project open in ackyDevelop. Open projects: one"
        );
    }

    #[test]
    fn dots_in_the_folder_are_resolved_first() {
        let open = open(&["/p/one", "/p/one/two"]);
        // Really /p/one, not inside two.
        assert_eq!(route(&open, &folder("/p/one/two/..")), Ok(0));
        assert_eq!(route(&open, &folder("/p/one/./two/src")), Ok(1));
        assert!(route(&open, &folder("/p/one/../elsewhere")).is_err());
        // Refused, it names the folder, never its path.
        let why = route(&open, &folder("/x/y/..")).unwrap_err();
        assert!(why.starts_with("x isn't in a project"), "{why}");
    }

    #[cfg(unix)]
    #[test]
    fn a_project_reached_through_a_symlink_matches_its_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(real.join("src")).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let at = |p: &Path| Open {
            key: 7,
            name: "real".into(),
            path: p.to_path_buf(),
        };
        // Opened through the link, asked from the real folder…
        let via_link = [at(&link)];
        assert_eq!(route(&via_link, &Target::Folder(real.join("src"))), Ok(7));
        // …and the other way round.
        let via_real = [at(&real)];
        assert_eq!(route(&via_real, &Target::Folder(link.join("src"))), Ok(7));
    }

    #[test]
    fn names_are_sorted_and_once_each() {
        assert_eq!(names(&open(&["/q/b", "/p/a", "/r/b"])), "a, b");
    }

    #[test]
    fn depth_counts_the_projects_parts() {
        assert_eq!(depth(Path::new("/p/one"), Path::new("/p/one/src")), 3);
        assert_eq!(depth(Path::new("/p/one"), Path::new("/p/two")), 0);
    }
}
