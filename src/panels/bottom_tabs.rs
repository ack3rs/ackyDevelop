//! The bottom panel's tab strip (#49): one flat row with a tab for every
//! terminal session, then Find in Files, Errors, Git and Debug in the
//! order they were opened, then + for a new terminal. Each tab has its
//! own ×: on a terminal it ends that shell; on a tool it closes the tab
//! (its state is kept for when it's opened again). Right-click › Float
//! moves a tab to its own window (#57).

use egui::Ui;
use egui_phosphor::regular as icon;

use crate::app::BottomTool;
use crate::terminal::TerminalPanel;
use crate::widgets;

/// A tab in the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// A terminal session, by its id.
    Terminal(u64),
    Tool(BottomTool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripAction {
    Select(Tab),
    Close(Tab),
    /// Move it to its own window (#57).
    Float(Tab),
    NewTerminal,
}

/// A tool tab's label. Errors shows how many there are.
pub fn tool_label(tool: BottomTool, errors: usize) -> String {
    match tool {
        BottomTool::Terminal => "Terminal".to_owned(),
        BottomTool::Find => "Find in Files".to_owned(),
        BottomTool::Problems if errors > 0 => format!("Errors {errors}"),
        BottomTool::Problems => "Errors".to_owned(),
        BottomTool::Git => "Git".to_owned(),
        BottomTool::Debug => "Debug".to_owned(),
        BottomTool::Ai => "AI Answers".to_owned(),
    }
}

/// Draw the strip. `active` is the tool shown; for Terminal, the
/// terminal panel's active session is the selected tab.
pub fn strip(
    ui: &mut Ui,
    active: BottomTool,
    tools: &[BottomTool],
    term: &TerminalPanel,
    errors: usize,
) -> Option<StripAction> {
    let mut action = None;
    egui::ScrollArea::horizontal()
        .id_salt("bottom_tabs")
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(24.0);
                // Each × hugs its tab; the gap goes between tabs.
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.spacing_mut().button_padding.x = 4.0;
                let mut tab = |ui: &mut Ui,
                               label: &str,
                               selected: bool,
                               tip: &str,
                               close_tip: &str,
                               which: Tab| {
                    let pill = widgets::pill(ui, label, selected).on_hover_text(tip);
                    if pill.clicked() {
                        action = Some(StripAction::Select(which));
                    }
                    pill.context_menu(|ui| {
                        if ui.button("Float").clicked() {
                            action = Some(StripAction::Float(which));
                            ui.close();
                        }
                    });
                    let close = ui
                        .add(
                            egui::Button::new(icon::X)
                                .frame_when_inactive(false)
                                .small(),
                        )
                        .on_hover_text(close_tip);
                    close.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("Close {label}"),
                        )
                    });
                    if close.clicked() {
                        action = Some(StripAction::Close(which));
                    }
                    ui.add_space(12.0);
                };
                for (i, t) in term.tabs.iter().enumerate().filter(|(_, t)| !t.floating) {
                    let mut label = match t.exited() {
                        Some(_) => format!("{} (exited)", t.label()),
                        None => t.label(),
                    };
                    if t.unseen_bell {
                        label = format!("{} {label}", icon::BELL);
                    }
                    let selected = active == BottomTool::Terminal && i == term.active;
                    tab(
                        ui,
                        &label,
                        selected,
                        &t.spec.cwd.display().to_string(),
                        "Close this terminal (ends its process)",
                        Tab::Terminal(t.id),
                    );
                }
                for &tool in tools {
                    tab(
                        ui,
                        &tool_label(tool, errors),
                        active == tool,
                        &tool.title(),
                        "Close this tab",
                        Tab::Tool(tool),
                    );
                }
                let tip = crate::commands::tooltip(crate::commands::Cmd::NewTerminal);
                // As tall as the tabs, so it sits level with them (#10).
                let height = ui.min_rect().height();
                if widgets::icon_button_sized(ui, icon::PLUS, false, &tip, None, height).clicked() {
                    action = Some(StripAction::NewTerminal);
                }
            });
        });
    // Edge to edge, like the panel's border above (#11).
    widgets::flush_separator(ui, crate::theme::content().inner_margin);
    action
}
