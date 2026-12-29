//! Newer module versions in go.mod and go.work (#94): the "!" in the
//! gutter, its popup, the status bar count and menu. The sources and `go`
//! are fakes, so nothing here touches the network.

use std::sync::Arc;

use super::*;
use crate::gomod::Modules;
use crate::gomod::testing::{Fake, FakeGo};

const GOMOD: &str = "module example.com/shop\n\ngo 1.23\n\nrequire (\n\tgithub.com/google/uuid v1.6.0\n\tgolang.org/x/text v0.14.0\n\tgolang.org/x/sync v0.6.0 // indirect\n)\n";

const NEWER: &[(&str, &str)] = &[
    ("golang.org/x/text", "v0.31.0"),
    ("golang.org/x/sync", "v0.18.0"),
    ("github.com/google/uuid", "v1.6.0"),
    ("example.com/lib", "v1.0.0"),
];

/// A project with `files`, its modules checked by fakes, and the first
/// check done.
fn modules_project(name: &str, files: &[(&str, &str)]) -> (Harness, Arc<FakeGo>) {
    let mut h = Harness::with_files(name, files);
    let go = Arc::new(FakeGo::default());
    h.ws().modules = Modules::new(vec![Fake::new("A", NEWER)], go.clone());
    h.ws().modules_watched = false;
    h.until_mods(|h| {
        let s = h.ws().modules.summary();
        !s.checking && s.total > 0
    });
    (h, go)
}

impl Harness {
    fn until_mods(&mut self, done: impl Fn(&mut Self) -> bool) {
        for _ in 0..300 {
            self.frame(vec![]);
            if done(self) {
                self.frame(vec![]);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("timed out");
    }

    fn open_rel(&mut self, rel: &str) {
        let path = self.dir.join(rel);
        self.ws().editor.open(&path);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// A button whose label starts with `prefix`.
    fn button_starting(&self, prefix: &str) -> Option<String> {
        self.nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::Button)
            .filter_map(|(_, n)| n.label())
            .find(|l| l.starts_with(prefix))
            .map(str::to_owned)
    }
}

#[test]
fn gomod_tab_shows_bangs_and_status_count() {
    let (mut h, _) = modules_project("gomod-bangs", &[("go.mod", GOMOD)]);
    h.open_rel("go.mod");
    assert!(h.has_button("golang.org/x/text: v0.14.0 → v0.31.0"));
    assert!(h.has_button("golang.org/x/sync: v0.6.0 → v0.18.0"));
    assert!(h.button_starting("github.com/google/uuid").is_none());
    let status = h
        .button_starting("2 newer module versions")
        .expect("status item");
    assert!(status.contains("go.mod · 1 direct, 1 indirect"), "{status}");
}

#[test]
fn status_count_shows_on_any_file() {
    let (h, _) = modules_project("gomod-any-file", &[("go.mod", GOMOD)]);
    // main.go is the open tab.
    assert!(h.button_starting("2 newer module versions").is_some());
}

#[test]
fn bang_opens_popup_and_update_runs_go_get_then_reloads() {
    let (mut h, go) = modules_project("gomod-update", &[("go.mod", GOMOD)]);
    h.open_rel("go.mod");
    h.click("golang.org/x/text: v0.14.0 → v0.31.0");
    assert!(h.has_button("Update all (2)"));
    h.click("Update");
    h.until_mods(|h| h.ws().modules.progress().is_none() && h.doc_text().contains("text v0.31.0"));
    assert_eq!(go.commands(), ["get golang.org/x/text@v0.31.0", "mod tidy"]);
    assert!(h.doc_text().contains("golang.org/x/sync v0.6.0"));
    assert!(!h.ws().editor.active_doc().unwrap().is_dirty());
}

#[test]
fn update_all_from_the_popup_updates_every_line() {
    let (mut h, go) = modules_project("gomod-all", &[("go.mod", GOMOD)]);
    h.open_rel("go.mod");
    h.click("golang.org/x/sync: v0.6.0 → v0.18.0");
    h.click("Update all (2)");
    h.until_mods(|h| h.ws().modules.progress().is_none() && h.doc_text().contains("sync v0.18.0"));
    let mut ran = go.commands();
    ran.sort();
    assert_eq!(
        ran,
        [
            "get golang.org/x/sync@v0.18.0",
            "get golang.org/x/text@v0.31.0",
            "mod tidy"
        ]
    );
}

#[test]
fn unsaved_go_mod_disables_update() {
    let (mut h, go) = modules_project("gomod-dirty", &[("go.mod", GOMOD)]);
    h.open_rel("go.mod");
    let active = h.ws().editor.active;
    h.ws().editor.docs[active].replace_ranges(&[(0..0, "// edit\n".to_owned())], None);
    h.frame(vec![]);
    assert!(h.ws().editor.active_doc().unwrap().is_dirty());
    h.click("golang.org/x/text: v0.14.0 → v0.31.0");
    let update = h.button("Update").expect("Update button");
    assert!(h.is_disabled(update));
    let all = h.button("Update all (2)").expect("Update all button");
    assert!(h.is_disabled(all));
    assert!(go.commands().is_empty());
}

#[test]
fn status_menu_updates_everything() {
    let (mut h, go) = modules_project("gomod-status", &[("go.mod", GOMOD)]);
    let status = h.button_starting("2 newer module versions").unwrap();
    h.click(&status);
    assert!(h.has_button("go.mod"));
    assert!(h.has_button("Check for newer versions"));
    h.click("Update all (2)");
    h.until_mods(|h| h.ws().modules.progress().is_none() && go.commands().len() == 3);
    assert_eq!(go.commands().last().unwrap(), "mod tidy");
}

#[test]
fn status_menu_opens_a_go_mod() {
    let (mut h, _) = modules_project("gomod-status-open", &[("go.mod", GOMOD)]);
    let status = h.button_starting("2 newer module versions").unwrap();
    h.click(&status);
    h.click("go.mod");
    assert_eq!(h.ws().editor.active_doc().unwrap().title(), "go.mod");
}

const API: &str = "module example.com/api\n\nrequire (\n\texample.com/lib v0.0.0\n\tgolang.org/x/text v0.14.0\n)\n";
const WORK: &str = "go 1.23\n\nuse (\n\t./api\n\t./lib\n)\n";

#[test]
fn gowork_counts_per_use_line_and_skips_members() {
    let (mut h, go) = modules_project(
        "gomod-work",
        &[
            ("go.work", WORK),
            ("api/go.mod", API),
            ("lib/go.mod", "module example.com/lib\n"),
        ],
    );
    h.open_rel("go.work");
    // example.com/lib is a member: only x/text counts.
    assert!(h.has_button("./api: 1 update"));
    assert!(h.button_starting("./lib").is_none());
    h.click("./api: 1 update");
    assert!(h.has_button("Open go.mod"));
    h.click("Update workspace (1)");
    h.until_mods(|h| h.ws().modules.progress().is_none() && go.commands().len() == 3);
    assert_eq!(
        go.commands(),
        ["get golang.org/x/text@v0.31.0", "mod tidy", "work sync"]
    );
}

#[test]
fn switch_off_shows_nothing() {
    let mut h = Harness::with_files("gomod-off", &[("go.mod", GOMOD)]);
    h.app.settings.languages.check_module_updates = false;
    let go = Arc::new(FakeGo::default());
    let source = Fake::new("A", NEWER);
    h.ws().modules = Modules::new(vec![source.clone()], go);
    h.ws().modules_watched = false;
    h.open_rel("go.mod");
    for _ in 0..20 {
        h.frame(vec![]);
    }
    assert_eq!(*source.asked.lock().unwrap(), 0);
    assert!(h.button_starting("golang.org/x/text").is_none());
    assert!(h.button_starting("2 newer").is_none());
}

#[test]
fn every_row_of_the_menu_lines_up() {
    let (mut h, _) = modules_project("gomod-centred", &[("go.mod", GOMOD)]);
    let status = h.button_starting("2 newer module versions").unwrap();
    h.click(&status);
    let bounds = |h: &Harness, id: accesskit::NodeId| {
        h.nodes
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, n)| n.bounds())
            .unwrap()
    };
    let title = h
        .nodes
        .iter()
        .find(|(_, n)| {
            n.label() == Some("Newer module versions") || n.value() == Some("Newer module versions")
        })
        .and_then(|(_, n)| n.bounds())
        .expect("the title");
    // Each row is the menu's width, its words starting at its left: the
    // go.mod row too, with its count at the far right.
    // go.mod is in the project tree too: the menu's is just under its title.
    let row = h
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some("go.mod"))
        .filter_map(|(_, n)| n.bounds())
        .filter(|b| b.y0 >= title.y1)
        .min_by(|a, b| a.y0.total_cmp(&b.y0))
        .expect("the go.mod row");
    assert!(
        (row.x0 - title.x0).abs() < 1.0,
        "go.mod starts with the menu"
    );
    assert!(
        row.width() >= 339.0,
        "go.mod spans the menu: {}",
        row.width()
    );
    for label in ["Update all (2)", "Check for newer versions"] {
        let b = bounds(&h, h.button(label).unwrap());
        assert!(
            (b.x0 - title.x0).abs() < 1.0,
            "{label} starts with the menu"
        );
        assert!(b.width() >= 339.0, "{label} spans the menu: {}", b.width());
    }
}

#[test]
fn activity_says_which_modules_are_checked() {
    let gomod = "module example.com/log114\n\ngo 1.23\n\nrequire (\n\texample.com/checked114 v1.0.0\n\tgolang.org/x/text v0.14.0\n\texample.com/replaced114 v1.0.0\n)\n\nreplace example.com/replaced114 => ../replaced\n";
    let (_h, _) = modules_project("gomod-activity", &[("go.mod", gomod)]);
    let line = crate::activity::newest_first()
        .into_iter()
        .find(|e| e.detail.contains("example.com/checked114"))
        .expect("a line naming the modules");
    assert_eq!(line.kind, crate::activity::Kind::Language);
    assert_eq!(
        line.text,
        "Checking 2 modules in go.mod: example.com/checked114, golang.org/x/text"
    );
    assert!(
        line.detail
            .contains("Not asked, replaced or in the workspace: example.com/replaced114"),
        "{}",
        line.detail
    );
}
