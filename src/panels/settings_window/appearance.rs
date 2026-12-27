//! Appearance's cards and live samples. The rows also feed Settings search
//! and the command palette, so a setting has only one name and help string.

use super::*;
use crate::settings::{LIGHT_THEME, Theme, is_built_in};
use egui::{FontId, Label, Popup, PopupCloseBehavior, Stroke, TextFormat, text::LayoutJob};

/// `default`: the colours a swatch's reset goes back to.
pub(super) fn groups(t: &mut Theme, default: Palette) -> Vec<Group<'_>> {
    fn colour<'a>(
        label: &'static str,
        help: &'static str,
        value: &'a mut Color32,
        default: Color32,
    ) -> Row<'a> {
        Row {
            label,
            help,
            control: Control::Colour(value, default),
        }
    }
    let group = |title, rows| Group {
        pane: Pane::Appearance,
        title: Some(title),
        rows,
    };
    let p = &mut t.palette;
    vec![
        group(
            "Interface",
            vec![
                colour("Text", "Default text and icons", &mut p.text, default.text),
                colour(
                    "Background",
                    "Panels",
                    &mut p.background,
                    default.background,
                ),
                colour(
                    "Window edge",
                    "Title bar, tool strips and status bar around the panels",
                    &mut p.window,
                    default.window,
                ),
                colour(
                    "Accent",
                    "Selection and active items (cyan)",
                    &mut p.cyan,
                    default.cyan,
                ),
                colour(
                    "Project text",
                    "Names in the Project panel",
                    &mut p.project_text,
                    default.project_text,
                ),
            ],
        ),
        group(
            "Code and status",
            vec![
                colour(
                    "Comments",
                    "Comments in code",
                    &mut p.code_comments,
                    default.code_comments,
                ),
                colour(
                    "Functions",
                    "Function and method names",
                    &mut p.functions,
                    default.functions,
                ),
                colour(
                    "Attributes",
                    "Struct fields and keys, HTML attributes",
                    &mut p.attributes,
                    default.attributes,
                ),
                colour("Strings", "Text in quotes", &mut p.strings, default.strings),
                colour(
                    "Variables",
                    "Also the project badge",
                    &mut p.variables,
                    default.variables,
                ),
                colour(
                    "Parameters",
                    "Also warnings",
                    &mut p.parameters,
                    default.parameters,
                ),
                colour(
                    "Numbers",
                    "Numbers in YAML",
                    &mut p.numbers,
                    default.numbers,
                ),
                colour("Deleted", "Also errors", &mut p.deleted, default.deleted),
                colour(
                    "Success",
                    "Run, added files and passed tests (green)",
                    &mut p.comments,
                    default.comments,
                ),
            ],
        ),
        group(
            "Fonts",
            vec![
                row(
                    "Interface font",
                    "Labels, tabs and buttons",
                    font(&mut t.ui_font, &mut t.ui_font_size, 10.0..=20.0, "ui_font"),
                ),
                row(
                    "Panel font",
                    "Project, Structure, Git and other tool panels",
                    font(
                        &mut t.panel_font,
                        &mut t.panel_font_size,
                        10.0..=20.0,
                        "panel_font",
                    ),
                ),
                row(
                    "Editor font",
                    "Code, diffs and consoles",
                    font(
                        &mut t.editor_font,
                        &mut t.editor_font_size,
                        9.0..=28.0,
                        "editor_font",
                    ),
                ),
                row(
                    "Terminal font",
                    "Monospaced fonts keep columns lined up",
                    font(
                        &mut t.terminal_font,
                        &mut t.terminal_font_size,
                        9.0..=28.0,
                        "terminal_font",
                    ),
                ),
            ],
        ),
        group(
            "Spacing",
            vec![
                row(
                    "Item spacing",
                    "Gap between controls",
                    pair(&mut t.item_spacing, false),
                ),
                row(
                    "Button padding",
                    "Space inside buttons",
                    pair(&mut t.button_padding, true),
                ),
            ],
        ),
    ]
}

/// A card as on the other pages: a shade lighter than the page, rounded,
/// with no outline.
fn card() -> Frame {
    Frame::new()
        .fill(theme::c().group_bg)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(18, 14))
}

/// A section's name above its card: dim, small, spaced capitals.
fn caption(ui: &mut Ui, name: &str) {
    ui.add(
        Label::new(super::suggestions::caption_job(
            &name.to_uppercase(),
            theme::c().text_dim,
        ))
        .selectable(false),
    );
}

pub(super) fn page(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    // Changing spacing globally should not squeeze the controls out of Settings.
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    card().show(ui, |ui| {
        let width = ui.available_width();
        if width < 500.0 {
            theme_controls(ui, state, settings);
            preview(ui, &settings.theme().palette);
        } else {
            ui.horizontal_top(|ui| {
                let preview_width = (width * 0.34).max(230.0);
                ui.vertical(|ui| {
                    ui.set_width(width - preview_width - 12.0);
                    theme_controls(ui, state, settings);
                });
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.set_width(preview_width);
                    preview(ui, &settings.theme().palette);
                });
            });
        }
        let problems = settings
            .problems
            .iter()
            .cloned()
            .chain(theme::font_problems());
        for problem in problems {
            Frame::new()
                .fill(theme::c().orange.gamma_multiply(0.12))
                .corner_radius(6)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() {
                            state.requests.push(Request::EditFile);
                        }
                        ui.label(
                            RichText::new(format!("{} {problem}", icon::WARNING))
                                .color(theme::c().orange),
                        );
                    });
                });
        }
    });
    ui.add_space(12.0);

    let name = settings.appearance.theme.clone();
    // A built-in theme resets to its own colours; the rest to Default's.
    let default = Theme::built_in_palette(&name);
    let base = if name == LIGHT_THEME {
        LIGHT_THEME
    } else {
        DEFAULT_THEME
    };
    if state
        .colour_undo
        .as_ref()
        .is_some_and(|(owner, _)| owner != &name || settings.theme().palette != default)
    {
        state.colour_undo = None;
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        caption(ui, "Colours");
        ui.label(super::suggestions::help_rich(
            "· Click a swatch to change it",
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(
                    settings.theme().palette != default,
                    egui::Button::new(format!("Reset to {base}")),
                )
                .clicked()
            {
                state.colour_undo = Some((name.clone(), settings.theme().palette));
                settings.theme_mut().palette = default;
            }
        });
    });
    if let Some((_, previous)) = state.colour_undo {
        card().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(icon::CHECK).color(theme::c().green));
                ui.label(format!("{name}'s colours are back to {base}"));
                if ui.button("Undo").clicked() {
                    settings.theme_mut().palette = previous;
                    state.colour_undo = None;
                }
            });
        });
    }

    let mut groups = groups(settings.theme_mut(), default).into_iter();
    let interface = groups.next().unwrap();
    let code = groups.next().unwrap();
    card().show(ui, |ui| {
        ui.columns(2, |columns| {
            colour_group(&mut columns[0], interface, &mut state.highlight);
            colour_group(&mut columns[1], code, &mut state.highlight);
        });
    });
    for group in groups {
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            caption(ui, group.title.unwrap_or_default());
            if group.title == Some("Fonts") {
                ui.label(super::suggestions::help_rich(
                    "· ⌘+ and ⌘− change the editor size only",
                ));
            }
        });
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (index, row) in group.rows.into_iter().enumerate() {
                if index > 0 {
                    ui.add_space(10.0);
                    let x = ui.max_rect().x_range();
                    let y = ui.cursor().top();
                    ui.painter()
                        .hline(x, y, Stroke::new(1.0, theme::c().hairline));
                    ui.add_space(10.0);
                }
                control_row(ui, row, &mut state.highlight, group.title == Some("Fonts"));
            }
        });
    }
}

pub(super) fn search_group(ui: &mut Ui, group: Group, highlight: &mut Option<Highlight>) {
    match group.title {
        Some("Interface" | "Code and status") => {
            card().show(ui, |ui| colour_group(ui, group, highlight));
        }
        _ => {
            caption(ui, group.title.unwrap_or_default());
            card().show(ui, |ui| {
                for row in group.rows {
                    control_row(ui, row, highlight, group.title == Some("Fonts"));
                }
            });
        }
    }
    ui.add_space(12.0);
}

fn control_row(ui: &mut Ui, row: Row, highlight: &mut Option<Highlight>, is_font: bool) {
    flash_row(ui, row.label, highlight, |ui| {
        let width = ui.available_width();
        let label_width = if is_font { width * 0.34 } else { 170.0 };
        let description = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            if is_font {
                let size = egui::TextStyle::Body.resolve(ui.style()).size;
                ui.label(RichText::new(row.label).font(FontId::new(size, theme::bold())));
            } else {
                ui.label(row.label);
            }
            let help = theme::help(row.help);
            ui.label(if is_font {
                help.color(theme::c().text_dim)
            } else {
                help
            });
        };
        let controls = |ui: &mut Ui| {
            widgets::outlined(ui);
            if let Control::Other(draw) = row.control {
                draw(ui);
            }
        };
        if is_font && width < 550.0 {
            // At narrow widths use the whole row for the description rather
            // than squeezing it into a column of one-word lines.
            description(ui);
            ui.horizontal_wrapped(controls);
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(label_width);
                    description(ui);
                });
                ui.horizontal_wrapped(controls);
            });
        }
        if is_font {
            ui.add_space(4.0);
        }
    });
}

fn theme_controls(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    caption(ui, "Theme");
    if let Some(name) = &mut state.rename {
        let mut submit = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(name)
                    .id_salt("theme_rename")
                    .desired_width(145.0),
            );
            if state.rename_focus {
                response.request_focus();
                state.rename_focus = false;
            }
            submit = ui.button("Rename").clicked()
                || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
            cancel = ui.button("Cancel").clicked()
                || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        });
        if cancel {
            state.rename = None;
            state.rename_error = None;
        } else if submit {
            match settings.rename_theme(name) {
                Ok(()) => {
                    state.rename = None;
                    state.rename_error = None;
                    state.colour_undo = None;
                }
                Err(error) => {
                    state.rename_error = Some(error);
                    state.rename_focus = true;
                }
            }
        }
        if let Some(error) = &state.rename_error {
            ui.label(RichText::new(error).color(theme::c().orange));
        }
        ui.label(theme::help("Return renames · Esc cancels"));
    } else {
        ui.horizontal_wrapped(|ui| {
            let current = settings.appearance.theme.clone();
            egui::ComboBox::from_id_salt("theme")
                .selected_text(theme_strip(ui, &current, &settings.theme().palette))
                .width(140.0)
                .show_ui(ui, |ui| {
                    for (name, theme) in &settings.themes {
                        if ui
                            .selectable_label(
                                name == &current,
                                theme_strip(ui, name, &theme.palette),
                            )
                            .clicked()
                        {
                            settings.appearance.theme.clone_from(name);
                        }
                    }
                });
            if ui.button("Duplicate").clicked() {
                settings.duplicate_theme();
            }
            let editable = !is_built_in(&settings.appearance.theme);
            if ui
                .add_enabled(editable, egui::Button::new("Rename…"))
                .clicked()
            {
                state.rename = Some(settings.appearance.theme.clone());
                state.rename_focus = true;
            }
            if ui
                .add_enabled(editable, egui::Button::new("Delete"))
                .clicked()
            {
                settings.delete_theme();
            }
        });
        if is_built_in(&settings.appearance.theme) {
            ui.label(theme::help(format!(
                "{} is built in. Duplicate it to make a theme you can rename and change.",
                settings.appearance.theme
            )));
        }
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - 125.0).max(120.0));
            ui.label(theme::help(
                "Each theme is a [themes.\"Name\"] section in settings.toml",
            ));
        });
        if ui.button("Open").clicked() {
            state.requests.push(Request::EditFile);
        }
        if ui.button("Reload").clicked() {
            state.requests.push(Request::Reload);
        }
    });
}

fn theme_strip(ui: &Ui, name: &str, p: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    for colour in [p.cyan, p.comments, p.strings, p.parameters] {
        job.append(
            " ",
            0.0,
            TextFormat {
                font_id: font.clone(),
                background: colour,
                ..Default::default()
            },
        );
    }
    job.append(
        &format!("  {name}"),
        0.0,
        TextFormat::simple(font, theme::c().text),
    );
    job
}

fn preview(ui: &mut Ui, p: &Palette) {
    let c = theme::Colours::from_palette(p);
    Frame::new()
        .fill(p.background)
        .stroke(Stroke::new(1.0, c.control_edge))
        .corner_radius(8)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let line = |ui: &mut Ui, tokens: &[(&str, Color32)], selected: bool| {
                let mut job = LayoutJob::default();
                let font = theme::code_font(-1.0);
                for &(text, colour) in tokens {
                    job.append(
                        text,
                        0.0,
                        TextFormat {
                            background: if selected {
                                c.accent_fill
                            } else {
                                Color32::TRANSPARENT
                            },
                            ..TextFormat::simple(font.clone(), colour)
                        },
                    );
                }
                ui.add(Label::new(job).wrap());
            };
            line(
                ui,
                &[("SH ", p.variables), ("shop / greet.go", p.project_text)],
                false,
            );
            ui.separator();
            line(ui, &[("// Greet says hello", p.code_comments)], false);
            line(
                ui,
                &[
                    ("func ", p.deleted),
                    ("Greet", p.functions),
                    ("(name", p.parameters),
                    (" string) {", p.text),
                ],
                false,
            );
            line(
                ui,
                &[
                    ("  msg", p.variables),
                    (" := ", p.text),
                    ("\"Hello, \"", p.strings),
                    (" + name", p.parameters),
                ],
                false,
            );
            line(
                ui,
                &[
                    ("  fmt.Println(", p.text),
                    ("msg", p.variables),
                    (")", p.text),
                ],
                true,
            );
            line(ui, &[("}", p.text)], false);
            ui.separator();
            line(
                ui,
                &[
                    ("3 passed", p.comments),
                    (" 1 warning", p.parameters),
                    (" 0 errors", p.deleted),
                ],
                false,
            );
        });
}

fn colour_group(ui: &mut Ui, group: Group, highlight: &mut Option<Highlight>) {
    caption(ui, group.title.unwrap_or_default());
    for row in group.rows {
        ui.add_space(6.0);
        flash_row(ui, row.label, highlight, |ui| {
            if let Control::Colour(colour, default) = row.control {
                ui.horizontal_top(|ui| {
                    swatch(ui, row.label, colour, default);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(row.label);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(theme::help(hex(*colour)));
                            });
                        });
                        ui.label(theme::help(row.help));
                    });
                });
            }
        });
    }
}

pub(super) fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

pub(super) fn swatch(ui: &mut Ui, label: &str, colour: &mut Color32, default: Color32) {
    ui.push_id(label, |ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Change {label} colour"))
        });
        ui.painter().rect(
            rect,
            8,
            *colour,
            Stroke::new(
                1.0,
                if response.hovered() {
                    theme::c().accent
                } else {
                    theme::c().control_edge
                },
            ),
            egui::StrokeKind::Inside,
        );
        let hex_id = response.id.with("hex");
        if response.clicked() {
            ui.data_mut(|d| d.remove::<String>(hex_id));
        }
        Popup::from_toggle_button_response(&response)
            .align(egui::RectAlign::RIGHT_START)
            .gap(8.0)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.spacing_mut().slider_width = 225.0;
                let changed = egui::color_picker::color_picker_color32(
                    ui,
                    colour,
                    egui::color_picker::Alpha::Opaque,
                );
                let mut text = ui
                    .data(|d| d.get_temp::<String>(hex_id))
                    .unwrap_or_else(|| hex(*colour));
                if changed {
                    text = hex(*colour);
                }
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .hint_text("#RRGGBB")
                            .desired_width(110.0),
                    );
                    if edit.changed()
                        && let Some(value) = crate::settings::parse_colour(&text)
                    {
                        *colour = value;
                    }
                    if ui.button("Default").clicked() {
                        *colour = default;
                        text = hex(*colour);
                    }
                });
                if crate::settings::parse_colour(&text).is_none() {
                    ui.label(RichText::new("Enter six hex digits").color(theme::c().orange));
                }
                ui.data_mut(|d| d.insert_temp(hex_id, text));
                ui.label(theme::help("Changes show at once; the theme saves itself"));
            });
    });
}
