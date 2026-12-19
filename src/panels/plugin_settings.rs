//! Settings › Plugins (#40): what plugins are, and the way to the Plugin
//! Editor (#12), where they're made and changed. The timeout is one of the
//! pane's rows.

use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use crate::{theme, widgets};

/// The top of the pane. True when "Open Plugin Editor" was clicked.
pub fn section(ui: &mut Ui) -> bool {
    ui.label(
        "Plugins run a script on the current file or the selected text. Run one from the ⋮ \
         menu in the title bar, the command palette, its shortcut, or a button in the right \
         tool strip.",
    );
    ui.label(widgets::dim(
        "A script runs in the project folder with $FILE, $PROJECT, $LINE and $SELECTION. \
         Start it with #! to choose its interpreter. If it fails, you see why and nothing \
         changes. The result is one undo step.",
    ));
    ui.add_space(10.0);
    let c = theme::c();
    let open = ui
        .add(
            egui::Button::new(
                RichText::new(format!("{}  Open Plugin Editor", icon::PUZZLE_PIECE)).color(c.text),
            )
            .fill(c.island_bg.lerp_to_gamma(c.purple, 0.25)),
        )
        .on_hover_text("Your plugins and the project's, in an editor tab")
        .clicked();
    ui.label(
        widgets::dim("Yours are kept in settings.toml, a project's in its .acky/plugins.toml.")
            .small(),
    );
    open
}
