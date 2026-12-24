//! Breadcrumbs: the open file's path under the title bar. Each part lists
//! its folder; a folder in a list opens beside it, a file opens in a tab.
//! Settings › Editor › Show breadcrumbs, or View › Breadcrumbs.
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::file_tree::{self, Entry, tints::Tint};
use crate::{file_icons, theme};

/// One part of the path.
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    pub name: String,
    pub path: PathBuf,
    pub is_file: bool,
}

/// The parts for `file` in the project at `root`: the project, each folder
/// and the file. A file outside starts at `~` (under `home`) or `/`.
pub fn crumbs(root: &Path, file: Option<&Path>, home: Option<&Path>) -> Vec<Crumb> {
    let name_of = |p: &Path| {
        p.file_name().map_or_else(
            || p.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    };
    let folder = |name: String, path: PathBuf| Crumb {
        name,
        path,
        is_file: false,
    };
    let Some(file) = file else {
        return vec![folder(name_of(root), root.to_path_buf())];
    };
    let (mut out, start, rest) = if let Ok(rest) = file.strip_prefix(root) {
        (vec![folder(name_of(root), root.to_path_buf())], root, rest)
    } else if let Some(home) = home
        && let Ok(rest) = file.strip_prefix(home)
    {
        (vec![folder("~".into(), home.to_path_buf())], home, rest)
    } else {
        let top = Path::new("/");
        let rest = file.strip_prefix(top).unwrap_or(file);
        (vec![folder("/".into(), top.to_path_buf())], top, rest)
    };
    let mut at = start.to_path_buf();
    let parts: Vec<_> = rest.components().collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        let name = part.as_os_str().to_string_lossy().into_owned();
        out.push(Crumb {
            name,
            path: at.clone(),
            is_file: i + 1 == parts.len(),
        });
    }
    out
}

/// What the strip shows: a part, or `…` for parts folded away.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Part(usize),
    Folded(std::ops::Range<usize>),
}

/// Fit parts of `widths` into `room`: all of them, else the first, `…`
/// (`ellipsis` wide) for as few of the middle as it takes, and the rest.
/// The first and the last always show.
pub fn fold(widths: &[f32], room: f32, ellipsis: f32) -> Vec<Shown> {
    let n = widths.len();
    if widths.iter().sum::<f32>() <= room || n < 3 {
        return (0..n).map(Shown::Part).collect();
    }
    let mut hidden = 1;
    while hidden < n - 2 && widths[0] + ellipsis + widths[1 + hidden..].iter().sum::<f32>() > room {
        hidden += 1;
    }
    let mut out = vec![Shown::Part(0), Shown::Folded(1..1 + hidden)];
    out.extend((1 + hidden..n).map(Shown::Part));
    out
}

/// What a click in the strip or its lists asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Open(PathBuf),
    /// Reveal in Project.
    Reveal(PathBuf),
}

/// One open list.
struct Level {
    /// The folder listed (empty for the folded parts).
    dir: PathBuf,
    entries: Vec<Entry>,
    at: Pos2,
    /// The entry on the path, highlighted.
    current: Option<PathBuf>,
    /// The row the keyboard or pointer is on.
    selected: Option<usize>,
    /// Each row's place, from the last frame, to open a folder beside it.
    rows: Vec<Rect>,
    /// The part that opened it (first list only), to close it again.
    from: Option<usize>,
}

impl Level {
    fn new(
        dir: PathBuf,
        entries: Vec<Entry>,
        at: Pos2,
        current: Option<PathBuf>,
        from: Option<usize>,
    ) -> Self {
        let selected = current
            .as_ref()
            .and_then(|c| entries.iter().position(|e| &e.path == c));
        Self {
            dir,
            entries,
            at,
            current,
            selected,
            rows: Vec::new(),
            from,
        }
    }
}

const ROW: f32 = 26.0;
const MOST_ROWS: f32 = 20.0;
const SEPARATOR: f32 = 16.0;
const ICON: f32 = 14.0;
/// Space inside a part, before its icon or name.
const PAD: f32 = 7.0;
/// From the strip's left edge to the middle of the first part's icon.
pub const FIRST_ICON_CENTRE: f32 = PAD + ICON / 2.0;

#[derive(Default)]
pub struct Breadcrumbs {
    levels: Vec<Level>,
}

impl Breadcrumbs {
    /// Whether a list is open (tests).
    #[cfg(test)]
    pub fn open_lists(&self) -> usize {
        self.levels.len()
    }

    pub fn close(&mut self) {
        self.levels.clear();
    }

    /// The strip, and its lists when open. `tint` dims what Git ignores.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        file: Option<&Path>,
        tint: &dyn Fn(&Path, bool) -> Option<Tint>,
    ) -> Option<Out> {
        let c = theme::c();
        let mut out = None;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let parts = crumbs(root, file, home.as_deref());
        let strip = ui.max_rect();
        ui.painter().hline(
            strip.x_range(),
            strip.bottom() + crate::design::BREADCRUMB_GAP - 0.5,
            egui::Stroke::new(1.0, theme::mix(c.window_bg, c.text, 0.06)),
        );
        let font = theme::interface_font(0.0);
        let width = |name: &str, icon: bool| {
            let text = ui
                .painter()
                .layout_no_wrap(name.into(), font.clone(), c.text);
            text.size().x + 14.0 + if icon { ICON + 6.0 } else { 0.0 } + SEPARATOR
        };
        let widths: Vec<f32> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| width(&p.name, i == 0 || p.is_file))
            .collect();
        let shown = fold(&widths, ui.available_width(), width("…", false));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (k, s) in shown.iter().enumerate() {
                if k > 0 {
                    let (rect, _) = ui.allocate_exact_size(vec2(SEPARATOR, ROW), Sense::hover());
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "›",
                        font.clone(),
                        c.text_dim.gamma_multiply(0.7),
                    );
                }
                let (name, icon, index) = match s {
                    Shown::Part(i) => {
                        let p = &parts[*i];
                        let icon = if p.is_file {
                            Some(file_icons::for_file(&p.name))
                        } else if *i == 0 {
                            Some(file_icons::for_folder(&p.name, false))
                        } else {
                            None
                        };
                        (p.name.as_str(), icon, *i)
                    }
                    Shown::Folded(range) => ("…", None, usize::MAX - range.start),
                };
                let open = self.levels.first().is_some_and(|l| l.from == Some(index));
                let response = part(ui, name, icon, open, &font);
                if response.clicked() {
                    if open {
                        self.close();
                    } else {
                        let at = response.rect.left_bottom() + vec2(0.0, 3.0);
                        let level = match s {
                            Shown::Part(i) => {
                                let p = &parts[*i];
                                let (dir, current) = if p.is_file {
                                    (
                                        p.path.parent().unwrap_or(root).to_path_buf(),
                                        Some(p.path.clone()),
                                    )
                                } else {
                                    (p.path.clone(), parts.get(i + 1).map(|n| n.path.clone()))
                                };
                                Level::new(
                                    dir.clone(),
                                    file_tree::list(&dir),
                                    at,
                                    current,
                                    Some(index),
                                )
                            }
                            Shown::Folded(range) => {
                                let hidden = parts[range.clone()]
                                    .iter()
                                    .map(|p| Entry {
                                        path: p.path.clone(),
                                        name: p.name.clone(),
                                        is_dir: true,
                                    })
                                    .collect();
                                Level::new(PathBuf::new(), hidden, at, None, Some(index))
                            }
                        };
                        self.levels = vec![level];
                    }
                }
                if let Shown::Part(i) = s {
                    let path = parts[*i].path.clone();
                    response.context_menu(|ui| {
                        if ui.button("Reveal in Project").clicked() {
                            out = Some(Out::Reveal(path.clone()));
                            ui.close();
                        }
                        if ui.button("Copy Path").clicked() {
                            ui.ctx().copy_text(path.display().to_string());
                            ui.close();
                        }
                        if ui.button("Reveal in Finder").clicked() {
                            crate::app::reveal(&path);
                            ui.close();
                        }
                    });
                }
            }
        });
        if self.levels.is_empty() {
            return out;
        }
        out = self.keys(ui).or(out);
        let mut areas = Vec::new();
        let mut depth = 0;
        while depth < self.levels.len() {
            if let Some((rect, picked)) = self.list(ui, depth, tint) {
                areas.push(rect);
                if picked.is_some() {
                    out = picked;
                }
            }
            depth += 1;
        }
        // A click anywhere else closes the lists.
        let pressed = ui.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if let Some(p) = pressed
            && !areas.iter().any(|r| r.contains(p))
            && !strip.contains(p)
        {
            self.close();
        }
        if matches!(out, Some(Out::Open(_)) | Some(Out::Reveal(_))) {
            self.close();
        }
        out
    }

    /// ↑ ↓ move in the last list, → or Enter opens, ← goes back, Esc closes.
    fn keys(&mut self, ui: &mut Ui) -> Option<Out> {
        let pressed =
            |ui: &mut Ui, key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        if pressed(ui, Key::Escape) {
            self.close();
            return None;
        }
        let last = self.levels.last_mut()?;
        let n = last.entries.len();
        if n == 0 {
            return None;
        }
        if pressed(ui, Key::ArrowDown) {
            last.selected = Some(last.selected.map_or(0, |s| (s + 1) % n));
        }
        if pressed(ui, Key::ArrowUp) {
            last.selected = Some(last.selected.map_or(n - 1, |s| (s + n - 1) % n));
        }
        if pressed(ui, Key::ArrowLeft) && self.levels.len() > 1 {
            self.levels.pop();
            return None;
        }
        let right = pressed(ui, Key::ArrowRight);
        let enter = pressed(ui, Key::Enter);
        let last = self.levels.last()?;
        let i = last.selected?;
        let entry = last.entries.get(i)?.clone();
        if entry.is_dir && (right || enter) {
            let at = last
                .rows
                .get(i)
                .map_or(last.at, |r| r.right_top() + vec2(14.0, -8.0));
            let mut level = Level::new(
                entry.path.clone(),
                file_tree::list(&entry.path),
                at,
                None,
                None,
            );
            level.selected = Some(0);
            self.levels.push(level);
        } else if !entry.is_dir && enter {
            return Some(Out::Open(entry.path));
        }
        None
    }

    /// List `depth`: its rect and what was picked in it.
    fn list(
        &mut self,
        ui: &mut Ui,
        depth: usize,
        tint: &dyn Fn(&Path, bool) -> Option<Tint>,
    ) -> Option<(Rect, Option<Out>)> {
        let c = theme::c();
        let level = self.levels.get(depth)?;
        let font = theme::interface_font(0.0);
        let widest = level
            .entries
            .iter()
            .map(|e| {
                ui.painter()
                    .layout_no_wrap(e.name.clone(), font.clone(), c.text)
                    .size()
                    .x
            })
            .fold(80.0_f32, f32::max);
        let width = (widest + ICON + 46.0).min(420.0);
        let mut picked = None;
        let mut open_beside = None;
        let mut rows = Vec::new();
        let area = egui::Area::new(egui::Id::unique(("breadcrumb_list", depth)))
            .order(egui::Order::Foreground)
            .fixed_pos(level.at)
            .show(ui.ctx(), |ui| {
                crate::widgets::popup_frame()
                    .inner_margin(egui::Margin::same(5))
                    .show(ui, |ui| {
                        if level.entries.is_empty() {
                            ui.label(crate::widgets::dim("Nothing here"));
                            return;
                        }
                        egui::ScrollArea::vertical()
                            .max_height(ROW * MOST_ROWS)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for (i, e) in level.entries.iter().enumerate() {
                                    let (rect, response) =
                                        ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                                    response.widget_info(|| {
                                        egui::WidgetInfo::labeled(egui::Role::Button, true, &e.name)
                                    });
                                    rows.push(rect);
                                    let current = level.current.as_ref() == Some(&e.path);
                                    let selected = level.selected == Some(i);
                                    let fill = if selected {
                                        c.hover_bg
                                    } else if current {
                                        c.accent_fill
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
                                    let icon = if e.is_dir {
                                        file_icons::for_folder(&e.name, false)
                                    } else {
                                        file_icons::for_file(&e.name)
                                    };
                                    file_icons::paint(
                                        ui.painter(),
                                        pos2(rect.left() + 8.0 + ICON / 2.0, rect.center().y),
                                        ICON,
                                        icon,
                                    );
                                    let colour = match tint(&e.path, e.is_dir) {
                                        _ if current => c.accent,
                                        Some(t) => file_tree::tints::colour(t, &c),
                                        None => c.text,
                                    };
                                    ui.painter().text(
                                        pos2(rect.left() + 14.0 + ICON, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        &e.name,
                                        font.clone(),
                                        colour,
                                    );
                                    if e.is_dir {
                                        ui.painter().text(
                                            pos2(rect.right() - 8.0, rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            "›",
                                            font.clone(),
                                            c.text_dim,
                                        );
                                    }
                                    if response.hovered()
                                        && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO)
                                    {
                                        open_beside = Some((i, rect, false));
                                    }
                                    if response.clicked() {
                                        if e.is_dir {
                                            open_beside = Some((i, rect, true));
                                        } else {
                                            picked = Some(Out::Open(e.path.clone()));
                                        }
                                    }
                                }
                            });
                    });
            });
        let level = &mut self.levels[depth];
        level.rows = rows;
        if let Some((i, rect, clicked)) = open_beside {
            level.selected = Some(i);
            let entry = level.entries[i].clone();
            // Already open beside it: leave it (and what's open past it).
            let beside = self
                .levels
                .get(depth + 1)
                .is_some_and(|l| l.dir == entry.path);
            if !beside {
                self.levels.truncate(depth + 1);
                if entry.is_dir {
                    let at = rect.right_top() + vec2(14.0, -8.0);
                    let list = file_tree::list(&entry.path);
                    self.levels
                        .push(Level::new(entry.path.clone(), list, at, None, None));
                }
            }
            if clicked && let Some(next) = self.levels.get_mut(depth + 1) {
                next.selected.get_or_insert(0);
            }
        }
        Some((area.response.rect, picked))
    }
}

/// One part in the strip: its icon (the project and the file have one), its
/// name, a fill while hovered or while its list is open.
fn part(
    ui: &mut Ui,
    name: &str,
    icon: Option<file_icons::FileIcon>,
    open: bool,
    font: &FontId,
) -> egui::Response {
    let c = theme::c();
    let text = ui
        .painter()
        .layout_no_wrap(name.into(), font.clone(), c.text);
    let icon_w = if icon.is_some() { ICON + 6.0 } else { 0.0 };
    let size = vec2(text.size().x + 14.0 + icon_w, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Its own name for screen readers (and tests): the Project panel has a
    // row with the same name.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crumb_label(name)));
    let fill = if open {
        theme::mix(c.window_bg, c.text, 0.12)
    } else if response.hovered() {
        c.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let mut x = rect.left() + PAD;
    if let Some(icon) = icon {
        file_icons::paint(
            ui.painter(),
            pos2(x + ICON / 2.0, rect.center().y),
            ICON,
            icon,
        );
        x += ICON + 6.0;
    }
    let colour = if open || response.hovered() {
        c.text
    } else {
        theme::mix(c.text, c.window_bg, 0.2)
    };
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        font.clone(),
        colour,
    );
    response
}

/// A part's name for screen readers: "Path › src".
pub fn crumb_label(name: &str) -> String {
    format!("Path › {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(c: &[Crumb]) -> Vec<&str> {
        c.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn parts_run_from_the_project_to_the_file() {
        let root = Path::new("/w/shop");
        let c = crumbs(root, Some(Path::new("/w/shop/src/panels/editor.rs")), None);
        assert_eq!(names(&c), ["shop", "src", "panels", "editor.rs"]);
        assert_eq!(c[2].path, Path::new("/w/shop/src/panels"));
        assert!(c[3].is_file && !c[2].is_file);
        assert_eq!(names(&crumbs(root, None, None)), ["shop"], "nothing open");
    }

    #[test]
    fn a_file_outside_starts_at_home_or_the_disk() {
        let root = Path::new("/w/shop");
        let home = Some(Path::new("/Users/me"));
        let c = crumbs(root, Some(Path::new("/Users/me/Downloads/notes.txt")), home);
        assert_eq!(names(&c), ["~", "Downloads", "notes.txt"]);
        assert_eq!(c[0].path, Path::new("/Users/me"));
        let c = crumbs(root, Some(Path::new("/tmp/log.txt")), home);
        assert_eq!(names(&c), ["/", "tmp", "log.txt"]);
        assert_eq!(c[1].path, Path::new("/tmp"));
    }

    #[test]
    fn the_middle_folds_when_it_does_not_fit() {
        let w = [100.0, 40.0, 50.0, 60.0, 90.0];
        let all: Vec<_> = (0..5).map(Shown::Part).collect();
        assert_eq!(fold(&w, 400.0, 20.0), all);
        // 100 + 20 + 60 + 90 fits 300: src and the next fold.
        assert_eq!(
            fold(&w, 300.0, 20.0),
            [
                Shown::Part(0),
                Shown::Folded(1..3),
                Shown::Part(3),
                Shown::Part(4)
            ]
        );
        // However narrow, the first and the file stay.
        assert_eq!(
            fold(&w, 50.0, 20.0),
            [Shown::Part(0), Shown::Folded(1..4), Shown::Part(4)]
        );
        assert_eq!(fold(&w[..2], 10.0, 20.0), [Shown::Part(0), Shown::Part(1)]);
    }
}
