//! Reopen a project where you left it (#50): its open tabs, each one's
//! caret and scroll position, the active tab, and the side and bottom
//! panels. Kept per project and per machine in `.acky/cache/session.toml`
//! (git-ignored), never committed.

use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE: &str = "session.toml";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Open file tabs, in order.
    pub tabs: Vec<Tab>,
    /// Index into `tabs`.
    pub active: usize,
    /// The side panel shown, by name ("Project"), or none.
    pub side: Option<String>,
    /// The bottom panel shown, by name ("Terminal"), or none.
    pub bottom: Option<String>,
    /// Tool tabs open in the bottom panel, by name, in order (#49).
    pub bottom_tabs: Vec<String>,
    /// The Plugin Editor's tab was open (#12).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plugin_editor: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tab {
    /// Relative to the project folder.
    pub path: String,
    /// The caret, 0-based line and column (characters).
    pub line: usize,
    pub column: usize,
    /// Scroll position in points, across and down.
    pub scroll: [f32; 2],
}

/// The saved session, or an empty one.
pub fn load(root: &Path) -> Session {
    std::fs::read_to_string(crate::project_dir::cache_path(root, FILE))
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(root: &Path, session: &Session) {
    if let (Ok(file), Ok(text)) = (
        crate::project_dir::cache_file(root, FILE),
        toml::to_string(session),
    ) {
        let _ = crate::project_dir::write_atomic(&file, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_a_missing_or_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Session::default());
        let session = Session {
            tabs: vec![Tab {
                path: "cmd/main.go".into(),
                line: 12,
                column: 4,
                scroll: [0.0, 180.5],
            }],
            active: 0,
            side: Some("Project".into()),
            bottom: None,
            bottom_tabs: vec!["Git".into()],
            plugin_editor: true,
        };
        save(dir.path(), &session);
        assert!(dir.path().join(".acky/cache/session.toml").is_file());
        assert_eq!(load(dir.path()), session);
        std::fs::write(dir.path().join(".acky/cache/session.toml"), "not [toml").unwrap();
        assert_eq!(load(dir.path()), Session::default());
    }
}
