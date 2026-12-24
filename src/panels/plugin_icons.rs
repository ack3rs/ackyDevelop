//! The icons a plugin can have (#59): what settings files call them, their
//! names in the picker, and the glyphs.

use egui::{Button, Grid, ScrollArea, Ui};
use egui_phosphor::regular as icon;

/// For a plugin with no icon chosen, or one this version doesn't know.
const GENERIC: (&str, &str) = ("Plugin", icon::PUZZLE_PIECE);

/// (name in settings files, name shown, glyph). The first name is saved in
/// people's files, so add icons but don't rename them; breaking old settings
/// for a cosmetic rename is a particularly boring kind of surprise.
const ICONS: &[(&str, &str, &str)] = &[
    ("wrench", "Wrench", icon::WRENCH),
    ("code", "Code", icon::CODE),
    ("terminal", "Terminal", icon::TERMINAL),
    ("lightning", "Lightning", icon::LIGHTNING),
    ("check", "Check", icon::CHECK),
    ("search", "Search", icon::MAGNIFYING_GLASS),
    ("file", "File", icon::FILE),
    ("play", "Play", icon::PLAY),
    ("gear", "Gear", icon::GEAR),
    ("wand", "Wand", icon::MAGIC_WAND),
    ("broom", "Broom", icon::BROOM),
    ("brush", "Brush", icon::PAINT_BRUSH),
    ("letters", "Letters", icon::TEXT_AA),
    ("lines", "Lines", icon::TEXT_ALIGN_LEFT),
    ("braces", "Braces", icon::BRACKETS_CURLY),
    ("hash", "Hash", icon::HASH),
    ("sort", "Sort", icon::SORT_ASCENDING),
    ("scissors", "Scissors", icon::SCISSORS),
    ("package", "Package", icon::PACKAGE),
    ("rocket", "Rocket", icon::ROCKET),
    ("bug", "Bug", icon::BUG),
    ("flask", "Flask", icon::FLASK),
    ("database", "Database", icon::DATABASE),
    ("upload", "Upload", icon::CLOUD_ARROW_UP),
    ("download", "Download", icon::DOWNLOAD_SIMPLE),
    ("globe", "Globe", icon::GLOBE),
    ("link", "Link", icon::LINK_SIMPLE),
    ("lock", "Lock", icon::LOCK_SIMPLE),
    ("image", "Image", icon::IMAGE),
    ("book", "Book", icon::BOOK_OPEN),
    ("note", "Note", icon::NOTE_PENCIL),
    ("translate", "Translate", icon::TRANSLATE),
    ("robot", "Robot", icon::ROBOT),
    ("sparkle", "Sparkle", icon::SPARKLE),
    ("star", "Star", icon::STAR),
    ("flag", "Flag", icon::FLAG),
    ("clock", "Clock", icon::CLOCK),
];

/// The name shown and the glyph for `key`, as a settings file has it.
fn find(key: &str) -> (&'static str, &'static str) {
    ICONS
        .iter()
        .find(|(k, ..)| *k == key)
        .map_or(GENERIC, |(_, name, glyph)| (name, glyph))
}

pub fn glyph(key: &str) -> &'static str {
    find(key).1
}

/// Every icon as a square, the chosen one marked, its name on hover; a
/// click chooses and closes the menu.
pub fn grid(ui: &mut Ui, key: &mut String) {
    const COLUMNS: usize = 8;
    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        Grid::new("plugin_icons")
            .num_columns(COLUMNS)
            .show(ui, |ui| {
                let generic = ("", GENERIC.0, GENERIC.1);
                let all = std::iter::once(&generic).chain(ICONS);
                for (i, (k, name, glyph)) in all.enumerate() {
                    let chosen = find(key).0 == *name;
                    let text = egui::RichText::new(*glyph).font(crate::theme::interface_icons(5.0));
                    let button = Button::selectable(chosen, text).min_size(egui::vec2(34.0, 34.0));
                    let button = ui.add(button);
                    button.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, chosen, *name)
                    });
                    if button.on_hover_text(*name).clicked() {
                        *key = (*k).to_owned();
                        ui.close();
                    }
                    if i % COLUMNS == COLUMNS - 1 {
                        ui.end_row();
                    }
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_found_by_its_own_name_and_others_are_generic() {
        for (i, (key, name, glyph)) in ICONS.iter().enumerate() {
            assert_eq!(find(key), (*name, *glyph));
            let same = |o: &&(&str, &str, &str)| o.0 == *key || o.1 == *name || o.2 == *glyph;
            assert_eq!(ICONS.iter().filter(same).count(), 1, "{i} {key}");
        }
        assert_eq!(find(""), GENERIC);
        assert_eq!(find("from-a-newer-version"), GENERIC);
    }
}
