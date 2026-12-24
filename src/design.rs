//! The numbers in `docs/design.md` (#74), read when the app is built: edit a
//! table there, rebuild, and it's applied. One that's missing or isn't a
//! number stops the build.

// Keep the human-edited design table authoritative; duplicated magic numbers
// would eventually disagree, and the pixels would file a complaint.
const DOC: &[u8] = include_bytes!("../docs/design.md");

/// The value in the row "| `name` | value |".
const fn number(doc: &[u8], name: &str) -> f32 {
    let name = name.as_bytes();
    let mut at = 0;
    while at < doc.len() {
        if row_is(doc, at, name) {
            return parse(doc, at + name.len() + 6);
        }
        while at < doc.len() && doc[at] != b'\n' {
            at += 1;
        }
        at += 1;
    }
    panic!("docs/design.md has no row for this name")
}

const fn row_is(doc: &[u8], at: usize, name: &[u8]) -> bool {
    let end = at + 3 + name.len();
    if end + 3 > doc.len() || doc[at] != b'|' || doc[at + 1] != b' ' || doc[at + 2] != b'`' {
        return false;
    }
    let mut i = 0;
    while i < name.len() {
        if doc[at + 3 + i] != name[i] {
            return false;
        }
        i += 1;
    }
    doc[end] == b'`' && doc[end + 1] == b' ' && doc[end + 2] == b'|'
}

/// `-12.5 |`, with any spaces.
const fn parse(doc: &[u8], mut at: usize) -> f32 {
    while doc[at] == b' ' {
        at += 1;
    }
    let negative = doc[at] == b'-';
    if negative {
        at += 1;
    }
    let (mut value, mut below, mut digits) = (0i32, 0, 0);
    while doc[at] != b' ' && doc[at] != b'|' {
        match doc[at] {
            b'.' if below == 0 => below = 1,
            d @ b'0'..=b'9' => {
                value = value * 10 + (d - b'0') as i32;
                below *= 10;
                digits += 1;
            }
            _ => panic!("docs/design.md has a value that isn't a number"),
        }
        at += 1;
    }
    assert!(digits > 0, "docs/design.md has a row with no value");
    let value = value as f32 / if below == 0 { 1 } else { below } as f32;
    if negative { -value } else { value }
}

macro_rules! numbers {
    ($($constant:ident = $name:literal)*) => {
        $(pub const $constant: f32 = number(DOC, $name);)*
        #[cfg(test)]
        const NAMES: &[&str] = &[$($name),*];
    };
}

numbers! {
    TITLE_SIZE = "title_size"
    HELP_SIZE = "help_size"
    LABEL_FADE = "label_fade"
    HELP_FADE = "help_fade"
    CONTROL_HEIGHT = "control_height"
    CONTROL_FILL = "control_fill"
    CONTROL_HOVER = "control_hover"
    CONTROL_EDGE = "control_edge"
    CONTROL_RADIUS = "control_radius"
    CHECK_SIZE = "check_size"
    CHECK_RADIUS = "check_radius"
    SETTINGS_WIDTH = "settings_width"
    SETTINGS_HEIGHT = "settings_height"
    SETTINGS_SIDEBAR = "settings_sidebar"
    PAGE_MARGIN = "page_margin"
    TITLE_GAP = "title_gap"
    SECTION_GAP = "section_gap"
    SECTION_INDENT = "section_indent"
    ROW_GAP = "row_gap"
    HELP_GAP = "help_gap"
    HELP_WIDTH = "help_width"
    LABEL_GAP = "label_gap"
    ABOUT_LOGO = "about_logo"
    TITLE_BAR_HEIGHT = "title_bar_height"
    TOOL_STRIP_WIDTH = "tool_strip_width"
    STATUS_BAR_HEIGHT = "status_bar_height"
    BREADCRUMB_HEIGHT = "breadcrumb_height"
    BREADCRUMB_GAP = "breadcrumb_gap"
    PANEL_RADIUS = "panel_radius"
    ICON_SIZE = "icon_size"
    NAV_ROW_HEIGHT = "nav_row_height"
    TITLE_LIFT = "title_lift"
    GLOW_STRENGTH = "glow_strength"
    GLOW_WIDTH = "glow_width"
    GLOW_HEIGHT = "glow_height"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_from_their_rows() {
        let doc = b"# `gap`\n| `gap_x` | 9 | no |\n| `gap` | 12.25 | yes |\n| `less` |  -3| |\n";
        assert_eq!(number(doc, "gap"), 12.25);
        assert_eq!(number(doc, "less"), -3.0);
        for (doc, name) in [
            ("| `gap` | 12pt |", "gap"),
            ("| `gap` | |", "gap"),
            ("", "gap"),
        ] {
            let read = std::panic::catch_unwind(|| number(doc.as_bytes(), name));
            assert!(read.is_err(), "{doc}");
        }
    }

    #[test]
    fn every_number_in_the_document_is_used() {
        let doc = std::str::from_utf8(DOC).unwrap();
        let rows = doc
            .lines()
            .filter_map(|l| l.strip_prefix("| `")?.split('`').next());
        let rows: Vec<&str> = rows.collect();
        assert_eq!(rows, NAMES, "the same names, in the same order");
    }

    #[test]
    fn every_page_has_a_picture() {
        let doc = std::str::from_utf8(DOC).unwrap();
        let gallery = include_str!("../tests/gallery.rs");
        for page in ["workspace", "welcome", "mcp-question", "palette"] {
            assert!(gallery.contains(&format!("\"{page}\"")), "{page}");
            assert!(doc.contains(&format!("`{page}.png`")), "{page}");
        }
        for pane in crate::panels::settings_window::Pane::ALL {
            assert!(
                doc.contains(&format!("### Settings › {}", pane.title())),
                "{pane:?}"
            );
        }
    }
}
