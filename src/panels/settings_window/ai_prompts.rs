//! Settings › AI Prompts (#29): the prompts in Right-click › AI, in order,
//! and the chosen one's title, prompt, what it's sent and what happens to
//! its answer.

use super::*;
use crate::ai_prompts::{Prompt, Reply, WorksOn, ai_comments};
use crate::editor::buffer::Buffer;
use egui::{Frame, Stroke};

/// The file in front of you, for the "what would be sent" line.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// From the project's folder.
    pub path: String,
    pub text: String,
    pub lang: crate::highlight::Lang,
    /// The selection, in chars, when there is one.
    pub selection: Option<std::ops::Range<usize>>,
    /// The function the caret is in, in chars.
    pub function: Option<std::ops::Range<usize>>,
    /// Changes with each new state of the file, caret or selection.
    pub stamp: u64,
}

/// The tab, its text's revision, and its caret and selection: while these
/// stay the same, so does its preview.
pub type PreviewKey = (u64, u64, usize, usize);

/// `sent_for`, worked out again only for a new prompt or file state.
pub fn cached_sent_for(
    cache: &mut Option<(u64, Prompt, String)>,
    p: &Prompt,
    preview: Option<&Preview>,
) -> String {
    let stamp = preview.map_or(0, |f| f.stamp);
    if let Some((s, q, line)) = cache
        && *s == stamp
        && q == p
    {
        return line.clone();
    }
    let line = sent_for(p, preview);
    *cache = Some((stamp, p.clone(), line.clone()));
    line
}

/// What `p` would send for the file in `preview`, in a line.
pub fn sent_for(p: &Prompt, preview: Option<&Preview>) -> String {
    let Some(f) = preview else {
        return "Open a file to see what would be sent".into();
    };
    let buf = Buffer::from_str(&f.text);
    let target = match p.works_on {
        WorksOn::Function => f.function.clone(),
        WorksOn::Selection => f.selection.clone(),
        WorksOn::File => Some(0..buf.len_chars()),
    };
    let Some(target) = target else {
        return match p.works_on {
            WorksOn::Selection => "Select some code to see what would be sent",
            _ => "Put the caret in a function to see what would be sent",
        }
        .into();
    };
    match crate::ai_prompts::gather(p, &buf, f.lang, &f.path, target) {
        Ok(sent) => sent.summary,
        Err(why) => why,
    }
}

/// A change to the list of prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOp {
    New,
    Duplicate(usize),
    Delete(usize),
    /// Move the prompt at the first place to the second.
    Move(usize, usize),
    /// Put AI Comments back as it was: in its place, or at the top.
    Reset,
}

/// AI Comments is missing or changed.
pub fn needs_reset(list: &[Prompt]) -> bool {
    !list.contains(&ai_comments())
}

/// Make the change; the index of the prompt to show after it.
pub fn apply(list: &mut Vec<Prompt>, op: ListOp) -> usize {
    match op {
        ListOp::New => {
            list.push(Prompt::default());
            list.len() - 1
        }
        ListOp::Duplicate(i) => {
            let Some(p) = list.get(i) else { return 0 };
            // A copy of AI Comments is an ordinary prompt: it can't keep
            // the comments-only rule.
            let answer = match p.answer {
                Reply::Comments => Reply::Panel,
                r => r,
            };
            let copy = Prompt {
                title: format!("{} copy", p.title),
                builtin: false,
                answer,
                ..p.clone()
            };
            list.insert(i + 1, copy);
            i + 1
        }
        ListOp::Delete(i) => {
            if i < list.len() {
                list.remove(i);
            }
            i.min(list.len().saturating_sub(1))
        }
        ListOp::Move(from, to) => {
            if from >= list.len() {
                return 0;
            }
            let p = list.remove(from);
            let to = to.min(list.len());
            list.insert(to, p);
            to
        }
        ListOp::Reset => {
            if let Some(i) = list.iter().position(|p| p.builtin) {
                list[i] = ai_comments();
                i
            } else {
                list.insert(0, ai_comments());
                0
            }
        }
    }
}

/// Settings search finds these, though they aren't rows of a group.
pub(super) const ENTRIES: [Entry; 4] = [
    Entry {
        pane: Pane::AiPrompts,
        label: "AI Prompts",
        help: "Your prompts in the editor's right-click AI menu",
    },
    Entry {
        pane: Pane::AiPrompts,
        label: "Prompt",
        help: "What the model is asked",
    },
    Entry {
        pane: Pane::AiPrompts,
        label: "Works on",
        help: "The function at the click, the selection or the whole file",
    },
    Entry {
        pane: Pane::AiPrompts,
        label: "The answer",
        help: "Shown in the AI panel, replacing the code, inserted below or copied",
    },
];

/// The list's width, inside its card.
const LIST_WIDTH: f32 = 270.0;

/// Whether `p` shows for the search `query`.
fn matches(p: &Prompt, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || p.title.to_lowercase().contains(&query)
        || p.description.to_lowercase().contains(&query)
}

/// A prompt's grey line in the list: what it works on and does.
fn meta(p: &Prompt) -> String {
    let on = match p.works_on {
        WorksOn::Function => "Function",
        WorksOn::Selection => "Selection",
        WorksOn::File => "Whole file",
    };
    let does = match p.reply() {
        Reply::Panel => "in the AI panel",
        Reply::Replace => "replaces it",
        Reply::Insert => "inserts below",
        Reply::Copy => "copies it",
        Reply::Comments => "adds comments",
    };
    let built_in = if p.builtin { " · built in" } else { "" };
    format!("{on} · {does}{built_in}")
}

/// A prompt's tile: its colour from its title, as plugins' are, and what it
/// works on.
fn prompt_tile(painter: &egui::Painter, rect: egui::Rect, p: &Prompt) {
    let c = theme::c();
    let colour = if p.builtin {
        c.green
    } else {
        let badges = c.badges();
        badges[p.title.bytes().map(usize::from).sum::<usize>() % badges.len()]
    };
    let glyph = match p.works_on {
        WorksOn::Function => icon::FUNCTION,
        WorksOn::Selection => icon::SELECTION,
        WorksOn::File => icon::FILE_TEXT,
    };
    crate::panels::plugin_editor::filled_tile(painter, rect, colour, glyph);
}

/// The list, in the Plugins list's look: search, the prompts as rows (drag
/// one to reorder), and New, Duplicate, Delete and More below.
fn prompt_list(ui: &mut Ui, state: &mut SettingsUi, list: &[Prompt], op: &mut Option<ListOp>) {
    use crate::panels::plugin_editor::{Labelled, group_header, list_row};
    let c = theme::c();
    widgets::search_field(
        ui,
        &mut state.ai_query,
        "Search prompts",
        ui.available_width(),
    );
    ui.add_space(6.0);
    group_header(ui, "Yours", "settings.toml", list.len(), false);
    let searching = !state.ai_query.trim().is_empty();
    let mut shown = 0;
    for (i, p) in list.iter().enumerate() {
        if !matches(p, &state.ai_query) {
            continue;
        }
        shown += 1;
        let selected = state.ai_selected == i;
        let title = if p.title.trim().is_empty() {
            "Untitled"
        } else {
            p.title.as_str()
        };
        let ink = if selected { c.text } else { c.label };
        // Drag to reorder, but not while searching: the rows in between
        // are hidden. The row takes clicks and drags itself: a drag area
        // laid over it would take its clicks.
        let sense = if searching {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let row = list_row(
            ui,
            sense,
            selected,
            title,
            &meta(p),
            ink,
            |painter, rect| prompt_tile(painter, rect, p),
        );
        if !searching {
            row.dnd_set_drag_payload(i);
            if let Some(from) = row.dnd_release_payload::<usize>()
                && *from != i
            {
                *op = Some(ListOp::Move(*from, i));
            }
        }
        let clicked = row.clicked();
        if clicked {
            state.ai_selected = i;
        }
    }
    if list.is_empty() {
        ui.label(widgets::dim("No prompts: the AI menu offers only Edit AI Prompts…").small());
    } else if shown == 0 {
        ui.label(widgets::dim("No prompts match your search").small());
    }
    ui.add_space(8.0);
    let y = ui.cursor().top();
    ui.painter().hline(
        ui.max_rect().x_range().expand(10.0),
        y,
        Stroke::new(1.0, c.hairline),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let any = state.ai_selected < list.len();
        if ui
            .button(icon::PLUS)
            .labelled("New prompt")
            .on_hover_text("New prompt")
            .clicked()
        {
            *op = Some(ListOp::New);
            state.ai_query.clear();
        }
        if ui
            .add_enabled(
                any,
                egui::Button::new(icon::COPY).frame_when_inactive(false),
            )
            .labelled("Duplicate")
            .on_hover_text("Duplicate")
            .clicked()
        {
            *op = Some(ListOp::Duplicate(state.ai_selected));
            state.ai_query.clear();
        }
        if ui
            .add_enabled(
                any,
                egui::Button::new(icon::TRASH).frame_when_inactive(false),
            )
            .labelled("Delete")
            .on_hover_text("Delete")
            .clicked()
        {
            *op = Some(ListOp::Delete(state.ai_selected));
        }
        let more = ui.menu_button(icon::DOTS_THREE, |ui| {
            if ui
                .add_enabled(needs_reset(list), egui::Button::new("Reset AI Comments"))
                .on_disabled_hover_text("AI Comments is as it came")
                .clicked()
            {
                *op = Some(ListOp::Reset);
                ui.close();
            }
            if ui.button("Open settings.toml").clicked() {
                state.requests.push(Request::EditFile);
                ui.close();
            }
        });
        more.response.labelled("More").on_hover_text("More");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let noun = if list.len() == 1 { "prompt" } else { "prompts" };
            ui.label(widgets::dim(format!("{} {noun}", list.len())).small());
        });
    });
}

fn card() -> Frame {
    let c = theme::c();
    Frame::new()
        .fill(c.group_bg)
        .stroke(Stroke::new(1.0, c.hairline))
        .corner_radius(12)
        .inner_margin(Margin::same(14))
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().strong().color(theme::c().label));
}

pub(super) fn page(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    help(
        ui,
        "Each prompt is an item in the editor's right-click AI menu, in this order. They use the model set in Code Suggestions.",
    );
    ui.add_space(8.0);
    let list = &mut settings.ai.prompts;
    let mut op = None;
    let total = ui.available_width();
    ui.horizontal_top(|ui| {
        card().inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(LIST_WIDTH);
                prompt_list(ui, state, list, &mut op);
            });
        });
        if let Some(i) = Some(state.ai_selected).filter(|i| *i < list.len()) {
            card().show(ui, |ui| {
                ui.vertical(|ui| {
                    // The list's card, the gap, both cards' margins and the scroll bar.
                    ui.set_width((total - LIST_WIDTH - 20.0 - 28.0 - 12.0 - 16.0).max(320.0));
                    form(
                        ui,
                        &mut list[i],
                        state.ai_preview.as_ref(),
                        &mut state.ai_sent,
                    );
                });
            });
        }
    });
    if let Some(op) = op {
        state.ai_selected = apply(list, op);
    }
    ui.add_space(12.0);
    card().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(icon::SHIELD_CHECK).color(theme::c().green));
            ui.label(RichText::new("Never sent:").color(theme::c().green));
            ui.label(widgets::dim(
                ".env and other secret files, and code that sets a key or password, whatever a prompt asks for. Prompts are kept in settings.toml as [[ai.prompts]].",
            ));
            if ui.link("Open").clicked() {
                state.requests.push(Request::EditFile);
            }
            if ui.button("Reload").clicked() {
                state.requests.push(Request::Reload);
            }
        });
    });
}

/// The chosen prompt.
fn form(
    ui: &mut Ui,
    p: &mut Prompt,
    preview: Option<&Preview>,
    cache: &mut Option<(u64, Prompt, String)>,
) {
    let full = ui.available_width();
    heading(ui, "TITLE");
    ui.add(egui::TextEdit::singleline(&mut p.title).desired_width(full));
    heading(ui, "DESCRIPTION · shown on hover");
    ui.add(egui::TextEdit::singleline(&mut p.description).desired_width(full));
    ui.add_space(6.0);
    heading(ui, "PROMPT");
    ui.add(
        egui::TextEdit::multiline(&mut p.prompt)
            .desired_rows(5)
            .desired_width(full),
    );
    ui.add_space(6.0);
    heading(ui, "WORKS ON");
    ui.horizontal(|ui| {
        for w in WorksOn::ALL {
            if ui.selectable_label(p.works_on == w, w.label()).clicked() {
                p.works_on = w;
            }
        }
    });
    if p.reply() != Reply::Comments {
        ui.add_space(6.0);
        heading(ui, "ALSO SEND");
        let whole = p.whole_file || p.works_on == WorksOn::File;
        let count = |ui: &mut Ui, label: &str, value: &mut Option<u32>, default: u32| {
            ui.horizontal(|ui| {
                let mut on = value.is_some();
                if ui
                    .add_enabled(!whole, egui::Checkbox::new(&mut on, label))
                    .changed()
                {
                    *value = on.then_some(value.unwrap_or(default));
                }
                if let Some(n) = value {
                    ui.add_enabled(
                        !whole,
                        egui::DragValue::new(n).range(1..=500).suffix(" lines"),
                    );
                }
            });
        };
        count(ui, "Lines before it", &mut p.before, 20);
        count(ui, "Lines after it", &mut p.after, 10);
        ui.add_enabled(
            !whole,
            egui::Checkbox::new(&mut p.imports, "The file's imports"),
        );
        ui.add_enabled(
            p.works_on != WorksOn::File,
            egui::Checkbox::new(
                &mut p.whole_file,
                "The whole file · replaces lines before and after",
            ),
        );
        ui.add_space(6.0);
        heading(ui, "THE ANSWER");
        for r in Reply::CHOICES {
            ui.radio_value(&mut p.answer, r, r.label());
        }
        help(ui, "Replace and Insert can be undone with ⌘Z.");
    } else {
        ui.add_space(6.0);
        heading(ui, "THE ANSWER");
        help(
            ui,
            "AI Comments keeps its own check: it only adds comment lines, and changes no code.",
        );
    }
    ui.add_space(8.0);
    Frame::new()
        .fill(theme::c().window_bg)
        .corner_radius(8)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(widgets::dim("Sent for"));
                ui.label(cached_sent_for(cache, p, preview));
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_prompts::{Prompt, WorksOn, ai_comments};

    const GO: &str = "package main\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n";

    fn preview() -> Preview {
        Preview {
            path: "add.go".into(),
            text: GO.into(),
            lang: crate::highlight::Lang::Go,
            selection: None,
            function: Some(14..GO.len() - 1),
            stamp: 1,
        }
    }

    #[test]
    fn the_sent_for_line_is_worked_out_once_per_file_state() {
        let mut cache = None;
        let p = ai_comments();
        let first = cached_sent_for(&mut cache, &p, Some(&preview()));
        assert!(first.starts_with("add.go"));
        // Same file state and prompt: the cached line, not worked out again.
        cache.as_mut().unwrap().2 = "cached".into();
        assert_eq!(cached_sent_for(&mut cache, &p, Some(&preview())), "cached");
        // A new state of the file: worked out again.
        let newer = Preview {
            stamp: 2,
            ..preview()
        };
        assert_eq!(cached_sent_for(&mut cache, &p, Some(&newer)), first);
    }

    #[test]
    fn sent_for_line_without_a_file() {
        assert_eq!(
            sent_for(&ai_comments(), None),
            "Open a file to see what would be sent"
        );
    }

    #[test]
    fn sent_for_line_with_a_function() {
        let line = sent_for(&ai_comments(), Some(&preview()));
        assert!(line.starts_with("add.go › func Add"), "{line}");
        let selection = Prompt {
            works_on: WorksOn::Selection,
            ..Prompt::default()
        };
        assert_eq!(
            sent_for(&selection, Some(&preview())),
            "Select some code to see what would be sent"
        );
    }

    #[test]
    fn new_adds_and_selects_a_prompt() {
        let mut list = vec![ai_comments()];
        let selected = apply(&mut list, ListOp::New);
        assert_eq!(selected, 1);
        assert_eq!(list[1].title, "New Prompt");
        let selected = apply(&mut list, ListOp::Duplicate(0));
        assert_eq!(selected, 1);
        assert_eq!(list[1].title, "AI Comments copy");
        assert!(!list[1].builtin, "a copy isn't the built-in one");
        let selected = apply(&mut list, ListOp::Move(2, 0));
        assert_eq!(selected, 0);
        assert_eq!(list[0].title, "New Prompt");
    }

    #[test]
    fn delete_then_reset_brings_ai_comments_back() {
        let mut list = vec![ai_comments(), Prompt::default()];
        apply(&mut list, ListOp::Delete(0));
        assert_eq!(list.len(), 1);
        assert!(needs_reset(&list));
        let selected = apply(&mut list, ListOp::Reset);
        assert_eq!(selected, 0);
        assert_eq!(list[0], ai_comments());
        assert_eq!(list.len(), 2);
        assert!(!needs_reset(&list));
        // A changed AI Comments is put back as it was, in place.
        list[0].title = "Comments".into();
        assert!(needs_reset(&list));
        apply(&mut list, ListOp::Reset);
        assert_eq!(list[0], ai_comments());
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn the_search_matches_titles_and_descriptions() {
        let p = Prompt {
            title: "Explain".into(),
            description: "Says what the code does".into(),
            ..Prompt::default()
        };
        assert!(matches(&p, ""));
        assert!(matches(&p, "expl"));
        assert!(matches(&p, "CODE DOES"));
        assert!(!matches(&p, "bugs"));
    }

    #[test]
    fn a_prompts_line_in_the_list_says_what_it_does() {
        assert_eq!(meta(&ai_comments()), "Function · adds comments · built in");
        let p = Prompt {
            works_on: WorksOn::Selection,
            answer: Reply::Replace,
            ..Prompt::default()
        };
        assert_eq!(meta(&p), "Selection · replaces it");
    }

    #[test]
    fn search_finds_ai_prompts() {
        let find = |label: &str| index().iter().find(|e| e.label == label).copied();
        assert_eq!(find("Works on").unwrap().pane, Pane::AiPrompts);
        assert_eq!(find("The answer").unwrap().pane, Pane::AiPrompts);
    }
}
