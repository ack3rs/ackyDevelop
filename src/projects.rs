//! Recent projects: remembered folders, shown on the welcome screen grouped
//! by the folder that contains them.

use std::fs;
use std::path::{Path, PathBuf};

use egui::Color32;

use crate::theme;

/// One project folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    /// Git branch when the project was loaded; see [`git_branch`].
    pub branch: Option<String>,
}

impl Project {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let branch = git_branch(&path);
        Self { path, name, branch }
    }

    pub fn initials(&self) -> String {
        initials(&self.name)
    }

    pub fn badge_colour(&self) -> Color32 {
        let sum: usize = self.name.bytes().map(usize::from).sum();
        {
            let badges = theme::c().badges();
            badges[sum % badges.len()]
        }
    }

    /// The folder this project sits in, used for grouping.
    pub fn parent(&self) -> PathBuf {
        self.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }
}

/// Two-letter initials: first letters of the first two words
/// ("scansan-api" → "SA"), else the capitals ("GoSurveyors" → "GS"),
/// else the first two letters.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let letters: String = if words.len() >= 2 {
        words
            .iter()
            .take(2)
            .filter_map(|w| w.chars().next())
            .collect()
    } else {
        let word = words.first().copied().unwrap_or("");
        let caps: String = word.chars().filter(|c| c.is_uppercase()).take(2).collect();
        if caps.chars().count() == 2 {
            caps
        } else {
            word.chars().take(2).collect()
        }
    };
    letters.to_uppercase()
}

/// Current git branch (short hash when detached), read from `.git/HEAD`, following a `.git` file for worktrees.
pub fn git_branch(dir: &Path) -> Option<String> {
    let dot_git = dir.join(".git");
    let git_dir = if dot_git.is_file() {
        let text = fs::read_to_string(&dot_git).ok()?;
        let target = text.trim().strip_prefix("gitdir:")?.trim();
        dir.join(target)
    } else {
        dot_git
    };
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => Some(branch.to_owned()),
        None => Some(head.chars().take(7).collect()),
    }
}

/// Replace the home folder with `~` for display.
pub fn tilde(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

/// Most recently opened first.
#[derive(Default, Debug)]
pub struct RecentProjects {
    pub projects: Vec<Project>,
    file: Option<PathBuf>,
}

impl RecentProjects {
    /// Load from the settings folder. Missing file means an empty list.
    pub fn load() -> Self {
        let file = storage_file();
        let projects = file
            .as_ref()
            .and_then(|f| fs::read_to_string(f).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self { projects, file }
    }

    /// Re-read the list and branches (branches change while we are away).
    pub fn reload(&mut self) {
        // An in-memory list (tests) never touches the real file.
        if self.file.is_some() {
            *self = Self::load();
        }
    }

    /// Move `path` to the top of the list and save.
    pub fn touch(&mut self, path: &Path) {
        self.projects.retain(|p| p.path != path);
        self.projects.insert(0, Project::new(path));
        self.save();
    }

    pub fn remove(&mut self, path: &Path) {
        self.projects.retain(|p| p.path != path);
        self.save();
    }

    /// Where a new project is likely to go: beside the last one opened.
    pub fn folder(&self) -> String {
        let home = || std::env::var_os("HOME").map(PathBuf::from);
        let folder = self.projects.first().map(Project::parent).or_else(home);
        folder.map(|f| tilde(&f)).unwrap_or_default()
    }

    /// Projects matching `query`, grouped by containing folder. Groups are in
    /// order of their most recent project; projects keep recency order.
    pub fn grouped(&self, query: &str) -> Vec<(PathBuf, Vec<&Project>)> {
        let query = query.trim().to_lowercase();
        let mut groups: Vec<(PathBuf, Vec<&Project>)> = Vec::new();
        for project in &self.projects {
            let matches = query.is_empty()
                || project.name.to_lowercase().contains(&query)
                || project
                    .path
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&query);
            if !matches {
                continue;
            }
            let parent = project.parent();
            match groups.iter_mut().find(|(p, _)| *p == parent) {
                Some((_, list)) => list.push(project),
                None => groups.push((parent, vec![project])),
            }
        }
        groups
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let text: String = self
            .projects
            .iter()
            .map(|p| format!("{}\n", p.path.display()))
            .collect();
        let _ = fs::write(file, text);
    }
}

fn parse(text: &str) -> Vec<Project> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(Project::new)
        .collect()
}

fn storage_file() -> Option<PathBuf> {
    Some(crate::settings::config_dir()?.join("recent-projects.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_from_words_capitals_or_letters() {
        assert_eq!(initials("scansan-api"), "SA");
        assert_eq!(initials("GoSurveyors"), "GS");
        assert_eq!(initials("ackydevelop"), "AC");
        assert_eq!(initials("my_cool app"), "MC");
    }

    #[test]
    fn groups_by_parent_in_recency_order() {
        let recent = RecentProjects {
            projects: parse("/p/ScanSan/api\n/p/SpaceTent/gs\n/p/ScanSan/web\n"),
            file: None,
        };
        let groups = recent.grouped("");
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, PathBuf::from("/p/ScanSan"));
        let names: Vec<_> = groups[0].1.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["api", "web"]);
        assert_eq!(groups[1].0, PathBuf::from("/p/SpaceTent"));
    }

    #[test]
    fn search_filters_by_name_or_path() {
        let recent = RecentProjects {
            projects: parse("/p/ScanSan/api\n/p/SpaceTent/gs\n"),
            file: None,
        };
        assert_eq!(recent.grouped("SPACE").len(), 1);
        assert_eq!(recent.grouped("api")[0].1[0].name, "api");
        assert!(recent.grouped("nothing").is_empty());
    }

    #[test]
    fn touch_moves_to_top_without_duplicates() {
        let mut recent = RecentProjects {
            projects: parse("/a\n/b\n"),
            file: None,
        };
        recent.touch(Path::new("/b"));
        let paths: Vec<_> = recent.projects.iter().map(|p| p.name.clone()).collect();
        assert_eq!(paths, ["b", "a"]);
    }

    #[test]
    fn reads_branch_from_git_head() {
        let dir = std::env::temp_dir().join(format!("acky-git-test-{}", std::process::id()));
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(git_branch(&dir).as_deref(), Some("feature/x"));
        fs::write(dir.join(".git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(git_branch(&dir).as_deref(), Some("0123456"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
