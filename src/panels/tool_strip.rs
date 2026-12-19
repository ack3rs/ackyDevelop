//! The thin icon strips down the left and right edges. The left strip picks
//! the side panel (top group) and the bottom panel (bottom group); the right
//! has Notifications and the plugins pinned there.

use egui::{Align, Layout, Ui};

use super::plugin_icons;
use super::toasts::Toasts;
use crate::app::{BottomTool, Layout as AppLayout, PluginRow, SideTool};
use crate::plugins::Id;
use crate::widgets;

/// Clicking the active tool hides its panel; clicking another shows it.
fn toggle<T: PartialEq + Copy>(slot: &mut Option<T>, tool: T) {
    *slot = if *slot == Some(tool) {
        None
    } else {
        Some(tool)
    };
}

/// Returns the bottom tool whose icon was clicked.
pub fn show_left(ui: &mut Ui, layout: &mut AppLayout) -> Option<BottomTool> {
    let mut picked = None;
    ui.vertical_centered(|ui| {
        ui.add_space(2.0);
        for tool in SideTool::ALL {
            let active = layout.side == Some(tool);
            if widgets::icon_button(ui, tool.icon(), active, &tool.title()).clicked() {
                toggle(&mut layout.side, tool);
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.add_space(4.0);
            for tool in BottomTool::ALL.iter().rev().copied() {
                let active = layout.shows(tool);
                if widgets::icon_button(ui, tool.icon(), active, &tool.title()).clicked() {
                    picked = Some(tool);
                }
            }
        });
    });
    picked
}

/// Notifications, then the pinned plugins (#59), which scroll when the
/// window is too short for them. Returns the plugin whose icon was clicked.
pub fn show_right(ui: &mut Ui, toasts: &mut Toasts, plugins: &[PluginRow]) -> Option<Id> {
    let mut picked = None;
    ui.vertical_centered(|ui| {
        ui.add_space(2.0);
        toasts.bell(ui);
        egui::ScrollArea::vertical()
            .id_salt("pinned_plugins")
            // A scrollbar would sit on top of the buttons; users already have
            // enough tiny targets.
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                for row in plugins.iter().filter(|p| p.pinned) {
                    ui.add_enabled_ui(row.reason.is_none(), |ui| {
                        let glyph = plugin_icons::glyph(&row.icon);
                        let colour = row.reason.is_none().then_some(row.colour);
                        let button =
                            widgets::icon_button_coloured(ui, glyph, false, &row.label, colour);
                        let button = match &row.reason {
                            Some(why) => {
                                button.on_disabled_hover_text(format!("{}\n{why}", row.label))
                            }
                            None => button,
                        };
                        if button.clicked() {
                            picked = Some(row.id.clone());
                        }
                    });
                }
            });
    });
    picked
}
