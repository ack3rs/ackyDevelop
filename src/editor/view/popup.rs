//! Completion input and painting. Keep keyboard focus in the editor.

use egui::{Align2, Event, FontId, Id, Key, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{Effect, ViewState};
use crate::editor::{
    EditorCore,
    completion::{Item, Local, Popup},
};
use crate::highlight::Lang;
use crate::theme;

fn open(core: &mut EditorCore, view: &ViewState, lang: Lang, min: usize) -> Option<Popup> {
    if lang == Lang::Go && core.selections.len() == 1 && core.primary().is_empty() {
        let end = core.primary().head;
        let rope = core.buffer.rope();
        let mut chars = rope.chars_at(end);
        let mut start = end;
        while chars.prev().is_some_and(super::super::buffer::is_word_char) {
            start -= 1;
            if end - start > 256 {
                return None;
            }
        }
        if end - start < min {
            return None;
        }
        let prefix = core.buffer.slice(start..end);
        let selector = start > 0 && rope.char(start - 1) == '.';
        let mut candidates = Vec::new();
        if !selector
            && let (Some(index), Some(file)) = (&view.index, &view.path)
            && let Ok(index) = index.read()
        {
            for symbol in index.package_symbols(file) {
                candidates.push(Item {
                    text: symbol.name.clone(),
                    external: false,
                    additional_edits: Vec::new(),
                    location: None,
                    detail: match symbol.kind {
                        crate::index::Kind::Type => "type",
                        crate::index::Kind::Variable => "var",
                        crate::index::Kind::Constant => "const",
                        _ => "func",
                    },
                    signature: symbol.detail.clone(),
                    origin: view.package_path.clone(),
                });
            }
        }
        let imported = if selector {
            let dot = start - 1;
            let mut left = dot;
            while chars.prev().is_some_and(super::super::buffer::is_word_char) {
                left -= 1;
                if dot - left > 256 {
                    return None;
                }
            }
            if left < dot && (left == 0 || rope.char(left - 1) != '.') {
                core.syntax
                    .imported_package(&core.buffer, dot, &core.buffer.slice(left..dot))
            } else {
                None
            }
        } else {
            None
        };
        if let (Some(gopls), Some(path)) = (&view.gopls, &view.path)
            && gopls.status() == Ok(true)
        {
            match gopls.complete(path, core.buffer.version(), rope, end) {
                crate::lsp::Answer::Ready(list) => {
                    for c in list {
                        if c.replace_from.is_some_and(|from| from != start) {
                            continue;
                        }
                        let (signature, origin) =
                            match c.detail.as_deref().and_then(|d| d.rsplit_once(" (from \"")) {
                                Some((sig, path)) => (
                                    Some(sig.to_owned()),
                                    Some(path.trim_end_matches("\")").to_owned()),
                                ),
                                None => (c.detail, imported.clone()),
                            };
                        candidates.push(Item {
                            text: c.text,
                            external: origin.is_some() || !c.additional_edits.is_empty(),
                            additional_edits: c.additional_edits,
                            location: None,
                            signature,
                            origin,
                            detail: c.kind,
                        });
                    }
                    return Popup::package(
                        core,
                        start..end,
                        rank(candidates, &prefix, &view.recent_completions),
                        false,
                    );
                }
                crate::lsp::Answer::Waiting => {
                    if let Some(old) = &view.popup
                        && old.list.fragment.start == start
                    {
                        candidates.extend(
                            old.list
                                .items
                                .iter()
                                .filter(|i| i.additional_edits.is_empty())
                                .cloned(),
                        );
                    }
                    return Some(Popup::waiting(
                        core,
                        start..end,
                        rank(candidates, &prefix, &view.recent_completions),
                    ));
                }
            }
        }
        if !selector && !candidates.is_empty() {
            if let Some(local) = Popup::open(core, lang, &Local, min) {
                candidates.extend(local.list.items);
            }
            return Popup::package(
                core,
                start..end,
                rank(candidates, &prefix, &view.recent_completions),
                false,
            );
        }
        if let (Some(path), Some(service)) = (imported, &view.godoc) {
            match service.lookup(view.directory.as_deref(), &path) {
                crate::godoc::Lookup::Ready(members) => {
                    let items = members
                        .iter()
                        .map(|m| Item {
                            text: m.name.clone(),
                            additional_edits: Vec::new(),
                            location: None,
                            origin: Some(path.clone()),
                            external: true,
                            detail: match m.kind.as_str() {
                                "func" => "func",
                                "type" => "type",
                                "const" => "const",
                                _ => "var",
                            },
                            signature: Some(m.signature.clone()),
                        })
                        .collect();
                    return Popup::package(
                        core,
                        start..end,
                        rank(items, &prefix, &view.recent_completions),
                        false,
                    );
                }
                crate::godoc::Lookup::Loading => {
                    return Popup::package(
                        core,
                        start..end,
                        vec![Item {
                            text: format!("Loading {path}…"),
                            signature: None,
                            origin: None,
                            external: false,
                            additional_edits: Vec::new(),
                            location: None,
                            detail: "",
                        }],
                        true,
                    );
                }
                crate::godoc::Lookup::Unavailable => {}
            }
        }
    }
    if matches!(lang, Lang::Html | Lang::GoTemplate)
        && let Some(index) = &view.index
        && let Ok(index) = index.read()
        && let Some(list) = crate::editor::markup::complete(
            core.buffer.rope(),
            core.primary().head,
            &index,
            view.markup,
            view.root.as_deref(),
        )
    {
        // In a class, URL or template name: these or nothing.
        return Popup::from(core, lang, list, min);
    }
    Popup::open(core, lang, &Local, min)
}

/// The list for an attribute value or template name that was just opened
/// with a quote (#44): `class="` shows every class straight away. Nothing
/// anywhere else, so quotes in ordinary text don't pop up a word list.
fn open_on_quote(core: &EditorCore, view: &ViewState, lang: Lang) -> Option<Popup> {
    if !matches!(lang, Lang::Html | Lang::GoTemplate) {
        return None;
    }
    let index = view.index.as_ref()?.read().ok()?;
    let list = crate::editor::markup::complete(
        core.buffer.rope(),
        core.primary().head,
        &index,
        view.markup,
        view.root.as_deref(),
    )?;
    Popup::from(core, lang, list, 0)
}

fn rank(items: Vec<Item>, prefix: &str, recent: &[String]) -> Vec<Item> {
    let mut scored: Vec<_> = items
        .into_iter()
        .filter_map(|item| {
            let m = crate::fuzzy::score(prefix, &item.text)?;
            let chars: Vec<_> = item.text.chars().collect();
            let word_start = m.positions.iter().enumerate().all(|(i, &pos)| {
                pos == 0
                    || (i > 0 && pos == m.positions[i - 1] + 1)
                    || !chars[pos - 1].is_alphanumeric()
                    || (chars[pos - 1].is_lowercase() && chars[pos].is_uppercase())
            });
            let tier = if item.text.starts_with(prefix) {
                2
            } else {
                i32::from(word_start)
            };
            let scope = if item.external {
                0
            } else if matches!(item.detail, "local" | "var" | "field") {
                2
            } else {
                1
            };
            let recency = recent
                .iter()
                .position(|n| n == &item.text)
                .map_or(0, |i| recent.len() - i);
            Some(((tier, scope, recency, m.score), item))
        })
        .collect();
    scored.sort_by(|(a, x), (b, y)| b.cmp(a).then(x.text.cmp(&y.text)));
    let mut seen = std::collections::HashSet::new();
    scored
        .into_iter()
        .map(|(_, item)| item)
        .filter(|i| {
            seen.insert((
                i.text.clone(),
                if i.external { i.origin.clone() } else { None },
            ))
        })
        .take(200)
        .collect()
}

pub(super) fn accept(core: &mut EditorCore, view: &mut ViewState, lang: Lang) -> bool {
    let Some(popup) = view.popup.take() else {
        return false;
    };
    let name = popup.list.items.get(popup.selected).map(|i| i.text.clone());
    if !popup.accept(core, lang) {
        return false;
    }
    if lang == Lang::Go
        && let Some(name) = name
    {
        view.recent_completions.retain(|n| n != &name);
        view.recent_completions.insert(0, name);
        view.recent_completions.truncate(32);
    }
    true
}

pub(super) fn refresh(core: &mut EditorCore, view: &mut ViewState, lang: Lang) {
    if view.popup.as_ref().is_some_and(|p| p.pending || p.awaiting) {
        view.popup = open(core, view, lang, 0);
    }
}

pub(super) fn handle(
    ui: &Ui,
    core: &mut EditorCore,
    view: &mut ViewState,
    lang: Lang,
    event: Event,
    page: usize,
) -> Effect {
    if let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = &event
    {
        if *key == Key::Space && modifiers.ctrl && !modifiers.mac_cmd && !modifiers.alt {
            view.popup = open(core, view, lang, 0);
            return Effect::Moved;
        }
        // An invisible popup (waiting on gopls with nothing to show yet)
        // leaves keys alone.
        if !modifiers.any()
            && let Some(popup) = &mut view.popup
            && !popup.list.items.is_empty()
        {
            match key {
                Key::ArrowUp | Key::ArrowDown => {
                    popup.step(*key == Key::ArrowDown);
                    return Effect::Moved;
                }
                Key::Enter | Key::Tab if !popup.pending => {
                    return if accept(core, view, lang) {
                        Effect::Changed
                    } else {
                        Effect::None
                    };
                }
                Key::Escape => {
                    view.popup = None;
                    return Effect::None;
                }
                _ => {}
            }
        }
    }
    let typed_dot = lang == Lang::Go && matches!(&event,Event::Text(t) if t.ends_with('.'));
    let typed_quote = matches!(&event, Event::Text(t) if t.ends_with('"') || t.ends_with('\''));
    let typing = matches!(&event, Event::Text(_))
        || (view.popup.is_some()
            && matches!(
                &event,
                Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    ..
                }
            ));
    let effect = super::handle_event(ui, core, event, page);
    match effect {
        Effect::Changed if typing => {
            // Filter an open list down to a single character. Wait for two
            // before opening a new list automatically.
            let end = core.primary().head;
            let after_identifier = typed_dot
                && end >= 2
                && super::super::buffer::is_word_char(core.buffer.rope().char(end - 2));
            let min_prefix = if after_identifier {
                0
            } else if view.popup.is_some() {
                1
            } else {
                2
            };
            view.popup = if typed_quote {
                open_on_quote(core, view, lang)
            } else {
                open(core, view, lang, min_prefix)
            };
        }
        Effect::Changed | Effect::Moved => view.popup = None,
        _ => {}
    }
    effect
}

const PAD: f32 = 4.0;
const GAP: f32 = 3.0;

/// Prefer below the caret. Flip above near the bottom of the viewport.
fn placement(bounds: Rect, caret: Rect, height: f32, count: usize, width: f32) -> (Rect, usize) {
    let below = bounds.bottom() - caret.bottom() - GAP;
    let above = caret.top() - bounds.top() - GAP;
    let desired = count.min(7);
    let flip = below < desired as f32 * height + 2.0 * PAD && above > below;
    let space = if flip { above } else { below };
    let rows = (((space - 2.0 * PAD) / height).floor().max(0.0) as usize).min(desired);
    let size = vec2(width.min(bounds.width()), rows as f32 * height + 2.0 * PAD);
    let x = (caret.left() - PAD)
        .min(bounds.right() - size.x)
        .max(bounds.left());
    let y = if flip {
        caret.top() - GAP - size.y
    } else {
        caret.bottom() + GAP
    };
    (Rect::from_min_size(pos2(x, y), size), rows)
}

/// `text`, or its end after "…" if it's wider than `max`.
fn elide_left(painter: &egui::Painter, text: &str, font: &FontId, max: f32) -> String {
    let width = |s: &str| {
        painter
            .layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    if width(text) <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for skip in 1..chars.len() {
        let tail: String = std::iter::once('…')
            .chain(chars[skip..].iter().copied())
            .collect();
        if width(&tail) <= max {
            return tail;
        }
    }
    "…".to_owned()
}

/// Paint last, on top of the text and gutter. Click targets do not take
/// keyboard focus, so typing can continue immediately after a mouse pick.
pub(super) fn show(
    ui: &mut Ui,
    id: Id,
    popup: &mut Popup,
    caret: Rect,
    bounds: Rect,
) -> (Rect, bool) {
    let c = theme::c();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let height = (font.size + 10.0).max(22.0);
    let count = popup.list.items.len();
    let (rect, rows) = placement(
        bounds,
        caret,
        height,
        count,
        if popup.list.items[0].signature.is_some() {
            580.
        } else if popup.list.items.iter().any(|i| i.location.is_some()) {
            // Class names with their file on the right (#44).
            560.
        } else {
            284.
        },
    );
    if rows == 0 || rect.width() < 70.0 {
        return (Rect::NOTHING, false);
    }
    let painter = ui.painter_at(bounds);
    painter.rect_filled(
        rect.translate(vec2(0.0, 2.0)),
        6,
        egui::Color32::from_black_alpha(65),
    );
    painter.rect(
        rect,
        6,
        c.window_bg,
        Stroke::new(1.0, c.hairline),
        StrokeKind::Inside,
    );
    let first = popup.selected.saturating_sub(rows / 2).min(count - rows);
    let mut clicked = false;
    for index in first..first + rows {
        let item = &popup.list.items[index];
        let y = rect.top() + PAD + height * (index - first) as f32;
        let row = Rect::from_min_size(
            pos2(rect.left() + PAD, y),
            vec2(rect.width() - 2.0 * PAD, height),
        );
        let response = ui
            .interact(row, id.with(("completion", index)), Sense::CLICK)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() && !popup.pending {
            popup.selected = index;
            clicked = true;
        }
        let selected = index == popup.selected;
        if selected || response.hovered() {
            painter.rect_filled(row, 3, if selected { c.accent_fill } else { c.hover_bg });
        }
        if selected {
            painter.rect_filled(
                Rect::from_min_size(row.left_top() + vec2(1., 3.), vec2(2., height - 6.)),
                1,
                c.accent,
            );
        }
        if item.signature.is_some()
            || item.origin.is_some()
            || (!popup.prefix.is_empty() && !popup.pending && popup.lang_is_go())
        {
            let signature = item.signature.as_deref().unwrap_or(item.detail);
            let icon = match item.detail {
                "func" => egui_phosphor::regular::FUNCTION,
                "type" => egui_phosphor::regular::CUBE,
                "field" => egui_phosphor::regular::LIST_BULLETS,
                "var" => egui_phosphor::regular::CODE_SIMPLE,
                "const" => egui_phosphor::regular::HASH,
                "package" => egui_phosphor::regular::PACKAGE,
                "keyword" => egui_phosphor::regular::KEY,
                _ => egui_phosphor::regular::BRACKETS_CURLY,
            };
            painter.text(
                row.left_center() + vec2(7., 0.),
                Align2::LEFT_CENTER,
                icon,
                font.clone(),
                c.cyan,
            );
            let label_x = row.left() + 29.;
            let sig_x = (row.left() + row.width() * 0.4).max(label_x + 30.);
            let label = painter.with_clip_rect(Rect::from_min_max(
                pos2(label_x, row.top()),
                pos2(sig_x - 5., row.bottom()),
            ));
            let matched = crate::fuzzy::score(&popup.prefix, &item.text)
                .map(|m| m.positions)
                .unwrap_or_default();
            let mut job = egui::text::LayoutJob::default();
            for (i, ch) in item.text.chars().enumerate() {
                job.append(
                    &ch.to_string(),
                    0.,
                    egui::TextFormat::simple(
                        font.clone(),
                        if matched.contains(&i) {
                            c.accent
                        } else {
                            c.text
                        },
                    ),
                );
            }
            let galley = label.layout_job(job);
            label.galley(
                pos2(label_x, row.center().y - galley.size().y / 2.),
                galley,
                c.text,
            );
            let description = match &item.origin {
                Some(origin) => format!("{signature}   {origin}"),
                None => signature.to_owned(),
            };
            painter.with_clip_rect(row.shrink(3.)).text(
                pos2(sig_x, row.center().y),
                Align2::LEFT_CENTER,
                &description,
                font.clone(),
                c.text_dim,
            );
            response.on_hover_text(description);
            continue;
        }
        let mut right = row.right() - 8.;
        if let Some(location) = &item.location {
            // The file, cut from the left when it's long so the name shows.
            let small = FontId::monospace(font.size - 1.);
            let max = row.width() * 0.55;
            let shown = elide_left(&painter, location, &small, max);
            let drawn = painter.text(
                pos2(right, row.center().y),
                Align2::RIGHT_CENTER,
                &shown,
                small,
                c.text_dim,
            );
            right = drawn.left() - 12.;
            if shown != *location {
                response.on_hover_text(location);
            }
        } else if row.width() > 175. {
            let detail = painter.text(
                pos2(right, row.center().y),
                Align2::RIGHT_CENTER,
                item.detail,
                FontId::monospace(font.size - 1.),
                c.text_dim,
            );
            right = detail.left() - 10.;
        }
        let mut label = row;
        label.max.x = right;
        painter.with_clip_rect(label).text(
            row.left_center() + vec2(9., 0.),
            Align2::LEFT_CENTER,
            &item.text,
            font.clone(),
            if selected { c.accent } else { c.text },
        );
    }
    if count > rows {
        let h = rect.height() - 2. * PAD;
        let thumb = Rect::from_min_size(
            pos2(
                rect.right() - 4.,
                rect.top() + PAD + first as f32 / count as f32 * h,
            ),
            vec2(2., (h * rows as f32 / count as f32).max(3.)),
        );
        painter.rect_filled(thumb, 1, c.text_dim);
    }
    (rect, clicked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{selection::Selection, view};
    use egui::{Modifiers, PointerButton, RawInput};

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: if key == Key::Space {
                Modifiers::CTRL
            } else {
                Modifiers::NONE
            },
        }
    }

    struct Preview {
        ctx: egui::Context,
        core: EditorCore,
        view: ViewState,
    }

    impl Preview {
        fn new() -> Self {
            let mut core = EditorCore::new(
                "a fairly long line of text that wraps fmt.(x)",
                Default::default(),
            );
            core.set_cursor(Selection::cursor(core.buffer.len_chars() - 3), false);
            let mut preview = Self {
                ctx: egui::Context::default(),
                core,
                view: ViewState::default(),
            };
            preview.frame(vec![]);
            preview.frame(vec![]);
            preview
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<Rect> {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(320., 240.))),
                events,
                ..Default::default()
            };
            let out = self.ctx.run_ui(input, |ui| {
                view::show(
                    ui,
                    1,
                    &mut self.core,
                    &mut self.view,
                    Lang::Go,
                    FontId::monospace(13.),
                    true,
                );
            });
            let caret = out.platform_output.ime.map(|i| i.cursor_rect);
            out.drop_without_applying_deltas();
            caret
        }
    }

    #[test]
    fn project_fuzzy_completion_uses_open_buffers_and_excludes_other_packages() {
        let mut p = Preview::new();
        let file = std::path::PathBuf::from("/project/main.go");
        let index = crate::index::Shared::default();
        let source = "package app\nfunc main() {  }";
        p.core.set_text(source);
        p.core
            .set_cursor(Selection::cursor(source.find("  }").unwrap() + 1), false);
        {
            let mut db = index.write().unwrap();
            for (name, text) in [
                ("main.go", source),
                (
                    "helper.go",
                    "package app\nfunc ReadHeader() {}\ntype Headers struct{}",
                ),
                ("helper_test.go", "package app_test\nfunc ReadHidden() {}"),
            ] {
                db.set_buffer(&file.with_file_name(name), 1, || text.to_owned());
            }
            assert_eq!(db.counts(), [3, 1, 0, 0, 0]);
        }
        p.view.index = Some(index);
        p.view.path = Some(file);
        p.frame(vec![Event::Text("RH".into())]);
        let items = &p.view.popup.as_ref().unwrap().list.items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text, "ReadHeader");
        p.frame(vec![key(Key::Enter)]);
        assert!(p.core.text().contains(" ReadHeader }"));
        assert_eq!(p.view.recent_completions, ["ReadHeader"]);
        p.core.undo();
        assert!(p.core.text().contains(" RH }"));
    }

    #[test]
    fn import_edit_and_completion_share_undo() {
        let source = "package app\nfunc f(){ fm }";
        let mut core = EditorCore::new(source, Default::default());
        let start = source.find("fm").unwrap();
        core.set_cursor(Selection::cursor(start + 2), false);
        let item = Item {
            text: "fmt".into(),
            detail: "package",
            signature: None,
            origin: Some("fmt".into()),
            external: true,
            additional_edits: vec![(12..12, "import \"fmt\"\n".into())],
            location: None,
        };
        let popup = Popup::package(&core, start..start + 2, vec![item], false).unwrap();
        assert!(popup.accept(&mut core, Lang::Go));
        assert_eq!(core.text(), "package app\nimport \"fmt\"\nfunc f(){ fmt }");
        core.undo();
        assert_eq!(core.text(), source);
    }

    #[test]
    fn imported_dot_filters_real_exports_and_accepts_only_name() {
        if std::process::Command::new("go")
            .arg("version")
            .output()
            .is_err()
        {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let mut p = Preview::new();
        let source = "package main\nimport (s \"strings\")\nfunc main(){ s(value) }";
        p.core.set_text(source);
        p.core
            .set_cursor(Selection::cursor(source.find("(value)").unwrap()), false);
        p.view.godoc = Some(crate::godoc::Service::new(temp.path(), p.ctx.clone()));
        p.frame(vec![Event::Text(".".into())]);
        for _ in 0..300 {
            if p.view.popup.as_ref().is_some_and(|m| !m.pending) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            p.frame(vec![]);
        }
        let items = &p.view.popup.as_ref().unwrap().list.items;
        assert!(items.len() > 45);
        assert!(
            items
                .iter()
                .any(|i| i.text == "NewReader" && i.signature.is_some())
        );
        p.frame(vec![Event::Text("Rep".into())]);
        let names: Vec<_> = p
            .view
            .popup
            .as_ref()
            .unwrap()
            .list
            .items
            .iter()
            .map(|i| i.text.as_str())
            .collect();
        assert_eq!(
            names,
            ["Repeat", "Replace", "ReplaceAll", "Replacer", "NewReplacer"]
        );
        p.frame(vec![key(Key::ArrowDown), key(Key::Enter)]);
        assert!(p.core.text().ends_with("s.Replace(value) }"));
        p.core.undo();
        assert!(p.core.text().ends_with("s.Rep(value) }"));
    }

    #[test]
    fn popup_tracks_wrapped_caret_and_routes_keys() {
        let mut p = Preview::new();
        p.frame(vec![Event::Text("P".into())]);
        assert!(p.view.popup.is_none());
        let caret = p.frame(vec![Event::Text("r".into())]).unwrap();
        let menu = p.view.popup_rect.unwrap();
        assert!(caret.top() > 0.);
        assert_eq!(menu.top(), caret.bottom() + GAP);
        assert!(menu.left() <= caret.left() && menu.right() <= 320.);
        let before = p.core.primary();
        p.frame(vec![key(Key::ArrowDown)]);
        assert_eq!(p.view.popup.as_ref().unwrap().selected, 1);
        assert_eq!(p.core.primary(), before);
        p.frame(vec![key(Key::Escape)]);
        assert!(p.view.popup.is_none());
        assert!(p.core.text().ends_with("fmt.Pr(x)"));
        p.frame(vec![key(Key::Space), key(Key::ArrowUp), key(Key::Enter)]);
        assert!(p.core.text().ends_with("fmt.Println(x)"));
        assert!(p.view.popup.is_none());
        p.core.undo();
        p.frame(vec![key(Key::Space), key(Key::ArrowDown), key(Key::Tab)]);
        assert!(p.core.text().ends_with("fmt.Printf(x)"));
        p.frame(vec![key(Key::Enter)]);
        assert!(p.core.text().ends_with("fmt.Printf\n(x)"));
    }

    #[test]
    fn popup_filters_after_manual_open_and_closes_on_movement() {
        let mut p = Preview::new();
        p.frame(vec![key(Key::Space)]);
        assert_eq!(p.view.popup.as_ref().unwrap().list.items[0].text, "Print");
        assert!(!p.core.is_dirty());
        p.frame(vec![Event::Text("S".into())]);
        assert_eq!(p.view.popup.as_ref().unwrap().list.items[0].text, "Sprint");
        p.frame(vec![Event::Text("printf".into())]);
        assert!(p.view.popup.is_none());
        p.frame(vec![key(Key::Space), key(Key::Backspace)]);
        assert!(p.core.text().ends_with("fmt.Sprint(x)"));
        p.frame(vec![key(Key::Space), key(Key::Backspace)]);
        assert_eq!(p.view.popup.as_ref().unwrap().list.items.len(), 3);
        p.frame(vec![key(Key::ArrowLeft)]);
        assert!(p.view.popup.is_none());
    }

    #[test]
    fn popup_click_accepts_and_keeps_focus() {
        let mut p = Preview::new();
        p.frame(vec![Event::Text("Pr".into())]);
        let pos = p.view.popup_rect.unwrap().center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        p.frame(vec![Event::PointerMoved(pos), button(true)]);
        p.frame(vec![button(false)]);
        assert!(p.core.text().ends_with("fmt.Printf(x)"));
        p.frame(vec![Event::Text("!".into())]);
        assert!(p.core.text().ends_with("fmt.Printf!(x)"));
    }

    #[test]
    fn popup_fits_above_the_bottom_right_caret() {
        let viewport = Rect::from_min_size(pos2(100., 20.), vec2(220., 140.));
        let caret = Rect::from_min_size(pos2(305., 135.), vec2(2., 20.));
        let (rect, rows) = placement(viewport, caret, 24., 20, 284.);
        assert_eq!(rows, 4);
        assert!(viewport.contains_rect(rect));
        assert_eq!(rect.bottom(), caret.top() - GAP);
    }
}
