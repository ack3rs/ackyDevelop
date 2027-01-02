//! The status bar along the bottom edge (#14): small items on the right,
//! in GoLand's order: `line:col` · line endings · encoding · indent · file
//! type · branch · read-only lock · background work. Items can be clicked:
//! the position opens Go to Line, the indent changes it for this file, the
//! branch opens the branch popup.
//!
//! Items are plain data built each frame ([`items`]), so new sources (the
//! index summary in #22) just add one.

use egui::{Align, Align2, Color32, Layout, Rect, Sense, Ui};
use egui_phosphor::regular as icon;

use super::editor::EditorState;
use crate::settings::Settings;
use crate::{theme, widgets};

/// What clicking an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    GoToLine,
    Indent,
    Branch,
    Index,
    Mcp,
    Bookmarks,
    /// The lock: make the file read-only or writable (#8).
    ReadOnly,
    /// Open or close the Activity window.
    Activity,
    /// The open pull requests: the Pull Requests panel, or GitHub (#92).
    PullRequests,
    /// The open issues, on GitHub (#92).
    Issues,
    /// Newer module versions (#94): its menu.
    ModuleUpdates,
    /// The changes since HEAD (#136): the Commit tool.
    Changes,
    /// Unsaved files while the Open Files list is hidden (#45): show it.
    Unsaved,
    /// The running git action (#160): stop it.
    StopGit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    pub tip: String,
    pub click: Option<Click>,
    /// A spinner before the text (work in progress).
    pub busy: bool,
    pub colour: Option<Color32>,
    /// An icon before the text, in its own colour.
    pub icon: Option<(&'static str, Color32)>,
    /// At the bar's left end, not with the others on the right.
    pub left: bool,
    /// A thin line before it, parting it from the items before.
    pub divider: bool,
}

impl Item {
    fn plain(text: impl Into<String>, tip: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tip: tip.into(),
            click: None,
            busy: false,
            colour: None,
            icon: None,
            left: false,
            divider: false,
        }
    }

    fn click(mut self, click: Click) -> Self {
        self.click = Some(click);
        self
    }
}

/// Indent choices in the indent menu: (label, Some((spaces, width)) or
/// None for "use Settings").
pub const INDENTS: &[(&str, Option<(bool, usize)>)] = &[
    ("Tab", Some((false, 4))),
    ("2 spaces", Some((true, 2))),
    ("4 spaces", Some((true, 4))),
    ("8 spaces", Some((true, 8))),
    ("Use Settings", None),
];

/// The items, left to right.
pub fn items(
    editor: &EditorState,
    settings: &Settings,
    branch: Option<&str>,
    tasks: &[String],
) -> Vec<Item> {
    let mut out = Vec::new();
    if let Some(doc) = editor.active_doc() {
        let (line, col) = doc.cursor;
        out.push(Item::plain(format!("{line}:{col}"), "Go to Line (⌘L)").click(Click::GoToLine));
        let crlf = doc.text.contains("\r\n");
        out.push(Item::plain(
            if crlf { "CRLF" } else { "LF" },
            if crlf {
                "Line endings: Windows (CRLF)"
            } else {
                "Line endings: Unix and macOS (LF)"
            },
        ));
        out.push(Item::plain("UTF-8", "File encoding"));
        let (spaces, width) = doc.indent.unwrap_or((
            settings.editor.insert_spaces,
            settings.editor.tab_width.max(1) as usize,
        ));
        let indent = if spaces {
            format!("{width} spaces")
        } else {
            "Tab".to_owned()
        };
        out.push(
            Item::plain(
                indent,
                if doc.indent.is_some() {
                    "Indent for this file (click to change)"
                } else {
                    "Indent from Settings (click to change for this file)"
                },
            )
            .click(Click::Indent),
        );
        out.push(Item::plain(doc.lang.name(), "File type"));
    }
    if let Some(branch) = branch {
        out.push(
            Item::plain(format!("{} {branch}", icon::GIT_BRANCH), "Git branches")
                .click(Click::Branch),
        );
    }
    // The lock, for any file on disk: says what a click will do (#8).
    if let Some(doc) = editor.active_doc()
        && doc.path.is_some()
    {
        let (glyph, colour, tip) = if doc.read_only {
            (
                icon::LOCK_SIMPLE,
                Some(theme::c().orange),
                "Make file writable",
            )
        } else {
            (icon::LOCK_SIMPLE_OPEN, None, "Make file read-only")
        };
        out.push(Item {
            colour,
            ..Item::plain(glyph, tip).click(Click::ReadOnly)
        });
    }
    if !tasks.is_empty() {
        out.push(Item {
            busy: true,
            ..Item::plain(tasks.join(" · "), tasks.join("\n"))
        });
    }
    out
}

/// The git action running now, with how long it has taken once that's
/// worth saying. Click to stop it (#160).
pub fn git_item(label: &str, running: std::time::Duration) -> Item {
    let secs = running.as_secs();
    let text = if secs >= 3 {
        format!("{label}… {secs} s {}", icon::STOP_CIRCLE)
    } else {
        format!("{label}…")
    };
    Item {
        busy: true,
        ..Item::plain(text, format!("{label}\nClick to stop it")).click(Click::StopGit)
    }
}

/// Git can't read the repository (#161): red, git's message on hover,
/// click for the Commit tool, which shows it in full.
pub fn git_error_item(why: &str) -> Item {
    Item {
        colour: Some(theme::c().red),
        icon: Some((icon::WARNING, theme::c().red)),
        ..Item::plain("Git: damaged", format!("{why}\nClick for the Commit tool"))
            .click(Click::Changes)
    }
}

/// The project's bookmarks, TODOs and links, each its icon and count, at
/// the left end: click one for the Bookmarks panel.
pub fn marker_items(counts: [usize; 3]) -> Vec<Item> {
    let c = theme::c();
    [
        (icon::BOOKMARK_SIMPLE, c.cyan, "Bookmarks"),
        (icon::CHECK_SQUARE, c.orange, "TODOs"),
        (icon::LINK_SIMPLE, c.purple, "Links"),
    ]
    .into_iter()
    .zip(counts)
    .map(|((glyph, colour, name), n)| Item {
        icon: Some((glyph, colour)),
        left: true,
        ..Item::plain(n.to_string(), format!("{name}: {n}")).click(Click::Bookmarks)
    })
    .collect()
}

/// The open project's pull requests and issues on GitHub (#92), after the
/// markers at the left end: icon and count, as on the Welcome screen's
/// badges. A zero stays, dim, so the bar doesn't shift. A click opens the
/// Pull Requests panel (`panel`), or else the repository's page on GitHub.
pub fn github_items(open: &crate::github::counts::Open, panel: bool) -> Vec<Item> {
    use crate::project_stats::gh_count_text;
    let c = theme::c();
    let mut out = Vec::new();
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            one.to_owned()
        } else {
            many.to_owned()
        }
    };
    if let Some(n) = open.prs {
        let what = plural(n, "pull request", "pull requests");
        let (click, then) = if panel {
            (
                Some(Click::PullRequests),
                "Click for the Pull Requests panel",
            )
        } else if open.url("pulls").is_some() {
            (Some(Click::PullRequests), "Click to see them on GitHub")
        } else {
            (None, "")
        };
        out.push(Item {
            icon: Some((
                icon::GIT_PULL_REQUEST,
                if n == 0 { c.text_dim } else { c.green },
            )),
            colour: (n > 0).then_some(c.text),
            left: true,
            click,
            ..Item::plain(
                gh_count_text(n),
                format!("{} open {what} on GitHub\n{then}", gh_count_text(n))
                    .trim_end()
                    .to_owned(),
            )
        });
    }
    if let Some(n) = open.issues {
        let what = plural(n, "issue", "issues");
        let click = open.url("issues").is_some().then_some(Click::Issues);
        let then = if click.is_some() {
            "Click to see them on GitHub"
        } else {
            ""
        };
        out.push(Item {
            icon: Some((icon::CIRCLE_DASHED, c.text_dim)),
            colour: (n > 0).then_some(c.text),
            left: true,
            click,
            ..Item::plain(
                gh_count_text(n),
                format!("{} open {what} on GitHub\n{then}", gh_count_text(n))
                    .trim_end()
                    .to_owned(),
            )
        });
    }
    if let Some(first) = out.first_mut() {
        first.divider = true;
    }
    out
}

/// What changed since the last commit (#136), at the left: the Git icon,
/// how many files and lines. Binary files aren't counted. A clean tree
/// stays, dim, so the bar doesn't shift. Click for the Commit tool.
pub fn changes_item(stat: crate::git::work::DiffStat) -> Item {
    let c = theme::c();
    let n = stat.files;
    let files = if n == 1 { "file" } else { "files" };
    let text = if n == 0 {
        "0".to_owned()
    } else {
        format!("{n} · +{} −{}", stat.added, stat.removed)
    };
    let tip = if n == 0 {
        "No changes since the last commit".to_owned()
    } else {
        format!(
            "{n} {files} changed since the last commit\n{} {} added, {} removed\n\
             Binary files aren’t counted\nClick for the Commit tool",
            stat.added,
            if stat.added == 1 { "line" } else { "lines" },
            stat.removed,
        )
    };
    Item {
        icon: Some((icon::GIT_DIFF, if n == 0 { c.text_dim } else { c.orange })),
        colour: (n > 0).then_some(c.text),
        left: true,
        divider: true,
        ..Item::plain(text, tip).click(Click::Changes)
    }
}

/// Unsaved files, when nothing else shows them (#45): List mode with the
/// Open Files list out of sight. None when every file is saved.
pub fn unsaved_item(unsaved: usize) -> Option<Item> {
    (unsaved > 0).then(|| {
        let files = if unsaved == 1 { "file" } else { "files" };
        Item {
            icon: Some((icon::CIRCLE, theme::c().cyan)),
            colour: Some(theme::c().text),
            left: true,
            divider: true,
            ..Item::plain(
                format!("{unsaved} unsaved"),
                format!("{unsaved} {files} with unsaved changes\nClick to see them"),
            )
            .click(Click::Unsaved)
        }
    })
}

/// Newer module versions in the project (#94), at the left after the
/// GitHub counts: what's newer, checking, or updating. None when there's
/// nothing to say.
pub fn modules_item(
    summary: &crate::gomod::Summary,
    progress: Option<(usize, usize)>,
    root: &std::path::Path,
) -> Option<Item> {
    let c = theme::c();
    let left = |item: Item| Item { left: true, ..item };
    if let Some((done, total)) = progress {
        return Some(left(Item {
            busy: true,
            colour: Some(c.cyan),
            ..Item::plain(format!("Updating {done} / {total}"), "Updating Go modules")
        }));
    }
    if summary.total == 0 && summary.checking {
        return Some(left(Item {
            busy: true,
            ..Item::plain("Checking modules…", "Looking for newer Go module versions")
        }));
    }
    if summary.total == 0 && summary.failed == 0 {
        return None;
    }
    let n = summary.total;
    let mut text = format!("{n} {}", if n == 1 { "update" } else { "updates" });
    if summary.failed > 0 {
        text.push_str(&format!(" · {} failed", summary.failed));
    }
    let mut tip = format!(
        "{n} newer module {}",
        if n == 1 { "version" } else { "versions" }
    );
    for m in &summary.per_mod {
        let name = m.gomod.strip_prefix(root).unwrap_or(&m.gomod).display();
        tip.push_str(&format!(
            "\n{name} · {} direct, {} indirect",
            m.direct, m.indirect
        ));
    }
    tip.push_str("\nClick to update or open go.mod");
    let tint = if summary.failed > 0 { c.red } else { c.orange };
    Some(left(Item {
        icon: Some((icon::ARROW_CIRCLE_UP, tint)),
        colour: Some(c.text),
        ..Item::plain(text, tip).click(Click::ModuleUpdates)
    }))
}

/// What the module menu asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModMenu {
    Open(std::path::PathBuf),
    UpdateAll,
    Check,
}

/// The module menu, above its item: each go.mod with updates (click to
/// open it), Update all or Update workspace, and Check again.
pub fn modules_menu(
    ctx: &egui::Context,
    at: Rect,
    open: &mut bool,
    summary: &crate::gomod::Summary,
    root: &std::path::Path,
    dirty: bool,
) -> Option<ModMenu> {
    if !*open {
        return None;
    }
    let c = theme::c();
    let mut choice = None;
    let row = |ui: &mut Ui,
               glyph: &str,
               tint: Color32,
               label: &str,
               right: Option<(String, Color32)>,
               enabled: bool| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{glyph}  "),
            0.0,
            egui::TextFormat::simple(font.clone(), tint),
        );
        job.append(label, 0.0, egui::TextFormat::simple(font, theme::c().text));
        // Every row spans the menu with its words at the left, so the
        // icons and words line up down the menu (#113); a go.mod row's
        // count sits at the far right. The empty right text is what pushes
        // the words left: alone, a wide button centres them.
        let (text, colour) = right.unwrap_or_default();
        let width = ui.available_width();
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                ui.add(
                    egui::Button::new(job)
                        .right_text(egui::RichText::new(text).color(colour).small())
                        .frame_when_inactive(false)
                        .min_size(egui::vec2(width, 0.0)),
                )
            })
            .inner;
        let name = label.to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
        response
    };
    let area = egui::Area::new(egui::Id::unique("modules_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(at.left_top() - egui::vec2(0.0, 4.0))
        .pivot(Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(340.0);
                let title = if summary.work.is_some() {
                    "Newer module versions · workspace"
                } else {
                    "Newer module versions"
                };
                ui.label(widgets::dim(title));
                for m in &summary.per_mod {
                    let name = m
                        .gomod
                        .strip_prefix(root)
                        .unwrap_or(&m.gomod)
                        .display()
                        .to_string();
                    let right = if m.direct == 0 {
                        (format!("{} indirect", m.indirect), c.text_dim)
                    } else {
                        ((m.direct + m.indirect).to_string(), c.orange)
                    };
                    if row(ui, icon::PACKAGE, c.cyan, &name, Some(right), true).clicked() {
                        choice = Some(ModMenu::Open(m.gomod.clone()));
                    }
                }
                ui.separator();
                let all = if summary.work.is_some() {
                    format!("Update workspace ({})", summary.total)
                } else {
                    format!("Update all ({})", summary.total)
                };
                let update = row(
                    ui,
                    icon::ARROWS_DOWN_UP,
                    c.orange,
                    &all,
                    None,
                    !dirty && summary.total > 0,
                )
                .on_disabled_hover_text("Save go.mod first");
                if update.clicked() {
                    choice = Some(ModMenu::UpdateAll);
                }
                if row(
                    ui,
                    icon::ARROWS_CLOCKWISE,
                    c.cyan,
                    "Check for newer versions",
                    None,
                    true,
                )
                .clicked()
                {
                    choice = Some(ModMenu::Check);
                }
            });
        });
    let outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| !area.response.rect.contains(p) && !at.contains(p));
    if choice.is_some() || outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
    choice
}

/// The Activity window's icon, at the far right: dim when all is quiet,
/// orange or red when something worth a look was logged unseen.
pub fn activity_item(open: bool) -> Item {
    let c = theme::c();
    let (colour, tip) = match crate::activity::unread() {
        Some(crate::activity::Tone::Error) => (c.red, "Activity: something failed"),
        Some(crate::activity::Tone::Warning) => (c.orange, "Activity: something to look at"),
        _ if open => (c.text, "Hide Activity"),
        _ => (c.text_dim, "Activity"),
    };
    Item {
        colour: Some(colour),
        ..Item::plain(icon::PULSE, tip).click(Click::Activity)
    }
}

/// A green spinner while an AI prompt runs, named by its tip.
pub fn ai_item(title: &str) -> Item {
    Item {
        busy: true,
        colour: Some(theme::c().green),
        ..Item::plain("", format!("{title}: writing…"))
    }
}

/// Whether MCP clients can connect (#34).
pub fn mcp_item(mcp: &crate::mcp::host::Host) -> Item {
    let c = theme::c();
    let (text, tip, colour) = match mcp.http() {
        None => ("MCP off", "The MCP server is off".to_owned(), None),
        Some(Ok(at)) => (
            "MCP on",
            format!("Clients can connect, and at {at}"),
            Some(c.green),
        ),
        Some(Err(why)) if mcp.is_on() => (
            "MCP on, no HTTP",
            format!("Clients can connect with the command, but not by HTTP: {why}"),
            Some(c.orange),
        ),
        Some(Err(why)) => ("MCP failed", why, Some(c.red)),
    };
    Item {
        colour,
        ..Item::plain(text, tip + "\nClick for its settings").click(Click::Mcp)
    }
}

pub fn index_item(index: &crate::index::ProjectIndex) -> Item {
    let busy = index
        .scanner
        .busy
        .load(std::sync::atomic::Ordering::Relaxed);
    let state = index.shared.read().expect("index lock");
    let [functions, types, classes, routes, templates] = state.counts();
    let waiting = if state.ready {
        ""
    } else {
        "\nWaiting for first scan"
    };
    let count = |n, singular, plural| format!("{n} {}", if n == 1 { singular } else { plural });
    let label = format!(
        "Index: {} · {} · {}",
        count(functions, "func", "funcs"),
        count(types, "type", "types"),
        count(classes, "class", "classes")
    );
    let breakdown = format!(
        "Go functions and methods: {functions}\nGo types: {types}\nCSS class definitions: {classes}\nRoutes: {routes}\nTemplates: {templates}{waiting}"
    );
    Item {
        busy,
        ..Item::plain(label, breakdown).click(Click::Index)
    }
}

/// Draw the items; returns the one clicked and where it is.
pub fn show(ui: &mut Ui, items: &[Item]) -> Option<(Click, Rect)> {
    let mut clicked = None;
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // Left items start in line with the editor's left edge, after the
        // icons down the left.
        ui.add_space(theme::TOOL_STRIP_WIDTH);
        for item in items.iter().filter(|i| i.left) {
            if item.divider {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 14.0), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, theme::c().hairline);
                ui.add_space(8.0);
            }
            draw(ui, item, &mut clicked);
            ui.add_space(8.0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // The last item ends in line with the editor's right edge, where
            // the icons down the right begin.
            ui.add_space(theme::TOOL_STRIP_WIDTH);
            for item in items.iter().rev().filter(|i| !i.left) {
                draw(ui, item, &mut clicked);
                ui.add_space(6.0);
            }
        });
    });
    clicked
}

/// One item; `clicked` is set if it was clicked.
fn draw(ui: &mut Ui, item: &Item, clicked: &mut Option<(Click, Rect)>) {
    let c = theme::c();
    let colour = item.colour.unwrap_or(c.text_dim);
    // Just a spinner (AI Comments at work): named by its tip.
    if item.text.is_empty() {
        let tip = item.tip.clone();
        ui.add(egui::Spinner::new().size(10.0).color(colour))
            .on_hover_text(&item.tip)
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &tip));
        return;
    }
    let small = ui.style().text_styles[&egui::TextStyle::Small].clone();
    let mut text = egui::text::LayoutJob::default();
    if let Some((glyph, tint)) = item.icon {
        let format = egui::TextFormat::simple(small.clone(), tint);
        text.append(&format!("{glyph} "), 0.0, format);
    }
    text.append(&item.text, 0.0, egui::TextFormat::simple(small, colour));
    let text = egui::WidgetText::from(text);
    let response = if item.click == Some(Click::Index) {
        let button = egui::Button::new(text).frame_when_inactive(false).small();
        egui::containers::menu::MenuButton::from_button(button)
            .ui(ui, |ui| ui.label(&item.tip))
            .0
    } else if item.click.is_some() {
        ui.add(egui::Button::new(text).frame_when_inactive(false).small())
    } else {
        ui.add(egui::Label::new(text).sense(Sense::hover()))
    };
    if item.busy {
        ui.add(egui::Spinner::new().size(10.0).color(colour));
    }
    let response = response.on_hover_text(&item.tip);
    if item.icon.is_some() || matches!(item.click, Some(Click::ReadOnly | Click::Activity)) {
        // Read out by name, not as the icon's character.
        let tip = item.tip.clone();
        let role = if item.click.is_some() {
            egui::Role::Button
        } else {
            egui::Role::Label
        };
        response.widget_info(|| egui::WidgetInfo::labeled(role, true, &tip));
    }
    if let Some(click) = item.click
        && click != Click::Index
        && response.clicked()
    {
        *clicked = Some((click, response.rect));
    }
}

/// The indent menu, above the indent item. Returns the choice (outer None:
/// nothing yet; Some(None): use Settings).
pub fn indent_menu(
    ctx: &egui::Context,
    at: Rect,
    open: &mut bool,
) -> Option<Option<(bool, usize)>> {
    if !*open {
        return None;
    }
    let mut choice = None;
    let area = egui::Area::new(egui::Id::unique("indent_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(at.left_top() - egui::vec2(0.0, 4.0))
        .pivot(Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(150.0);
                ui.label(widgets::dim("Indent for this file"));
                for (label, value) in INDENTS {
                    if ui
                        .add(egui::Button::new(*label).frame_when_inactive(false))
                        .clicked()
                    {
                        choice = Some(*value);
                    }
                }
            });
        });
    let outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| !area.response.rect.contains(p) && !at.contains(p));
    if choice.is_some() || outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::counts::Open;

    #[test]
    fn the_changes_item_says_files_and_lines() {
        use crate::git::work::DiffStat;
        let item = changes_item(DiffStat {
            files: 3,
            added: 45,
            removed: 12,
        });
        assert_eq!(item.text, "3 · +45 −12");
        assert_eq!(item.click, Some(Click::Changes));
        assert!(item.left);
        let clean = changes_item(DiffStat::default());
        assert_eq!(clean.text, "0");
        assert_eq!(clean.tip, "No changes since the last commit");
    }

    #[test]
    fn the_unsaved_item_is_there_only_with_unsaved_files() {
        assert_eq!(unsaved_item(0), None);
        let item = unsaved_item(2).unwrap();
        assert_eq!(item.text, "2 unsaved");
        assert_eq!(item.click, Some(Click::Unsaved));
    }

    fn open(prs: Option<usize>, issues: Option<usize>, repo: Option<&str>) -> Open {
        Open {
            prs,
            issues,
            repo: repo.map(str::to_owned),
        }
    }

    #[test]
    fn github_counts_sit_at_the_left_after_a_divider() {
        let items = github_items(&open(Some(3), Some(12), Some("a/b")), true);
        let texts: Vec<&str> = items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["3", "12"]);
        assert!(items.iter().all(|i| i.left));
        assert!(items[0].divider && !items[1].divider);
        assert_eq!(items[0].click, Some(Click::PullRequests));
        assert_eq!(items[1].click, Some(Click::Issues));
        assert_eq!(
            items[0].tip,
            "3 open pull requests on GitHub\nClick for the Pull Requests panel"
        );
        assert_eq!(
            items[1].tip,
            "12 open issues on GitHub\nClick to see them on GitHub"
        );
    }

    #[test]
    fn zero_stays_dim_and_a_full_list_is_100_plus() {
        let c = theme::c();
        let items = github_items(&open(Some(0), Some(100), None), true);
        assert_eq!(items[0].text, "0");
        assert_eq!(items[0].colour, None);
        assert_eq!(items[0].icon.map(|i| i.1), Some(c.text_dim));
        assert_eq!(
            items[0].tip,
            "0 open pull requests on GitHub\nClick for the Pull Requests panel"
        );
        assert_eq!(items[1].text, "100+");
        assert_eq!(items[1].colour, Some(c.text));
    }

    #[test]
    fn clicks_need_somewhere_to_go() {
        // Panel off and no repository name: nothing to open.
        let items = github_items(&open(Some(1), Some(1), None), false);
        assert_eq!(items[0].click, None);
        assert_eq!(items[1].click, None);
        assert_eq!(items[0].tip, "1 open pull request on GitHub");
        // Panel off, name known: the repository's pages.
        let items = github_items(&open(Some(1), Some(1), Some("a/b")), false);
        assert_eq!(items[0].click, Some(Click::PullRequests));
        assert_eq!(
            items[0].tip,
            "1 open pull request on GitHub\nClick to see them on GitHub"
        );
    }

    #[test]
    fn a_missing_count_is_left_out() {
        let items = github_items(&open(Some(2), None, Some("a/b")), true);
        assert_eq!(items.len(), 1);
        assert!(items[0].divider);
        assert!(github_items(&open(None, None, None), true).is_empty());
    }
}
