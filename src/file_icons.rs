//! File and folder icons (#27), in the spirit of Monokai Pro: a small
//! coloured mark per file type. Our own drawing (Phosphor glyphs and short
//! letter marks), not Monokai Pro's artwork. Colours come from the palette,
//! so themes restyle them.
//!
//! One place decides the icon for a name; the Project tree, editor tabs and
//! Bookmarks pane all draw with [`paint`].

use egui::{Align2, Color32, FontId, Painter, Pos2};
use egui_phosphor::regular as ph;

use crate::theme::{self, Colours};

/// What to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// A Phosphor icon.
    Icon(&'static str),
    /// A short bold letter mark, like `GO` or `M`.
    Mark(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIcon {
    pub glyph: Glyph,
    pub colour: Color32,
}

/// Which palette colour an icon uses.
#[derive(Clone, Copy)]
enum Tint {
    Dim,
    Cyan,
    Green,
    Orange,
    Purple,
    Pink,
    Red,
}

fn tint(t: Tint, c: &Colours) -> Color32 {
    match t {
        Tint::Dim => c.text_dim,
        Tint::Cyan => c.cyan,
        Tint::Green => c.green,
        Tint::Orange => c.orange,
        Tint::Purple => c.purple,
        Tint::Pink => c.pink,
        Tint::Red => c.red,
    }
}

/// Icon for a file, by full name first, then by extension.
pub fn for_file(name: &str) -> FileIcon {
    let (glyph, t) = file_spec(name);
    FileIcon {
        glyph,
        colour: tint(t, &theme::c()),
    }
}

fn file_spec(name: &str) -> (Glyph, Tint) {
    use Glyph::{Icon, Mark};
    let lower = name.to_lowercase();
    // Whole names.
    match lower.as_str() {
        "makefile" | "gnumakefile" => return (Mark("M"), Tint::Cyan),
        "go.mod" | "go.work" => return (Icon(ph::PACKAGE), Tint::Cyan),
        "go.sum" | "go.work.sum" => return (Icon(ph::LOCK_SIMPLE), Tint::Cyan),
        "dockerfile" | "containerfile" | ".dockerignore" => {
            return (Icon(ph::SHIPPING_CONTAINER), Tint::Cyan);
        }
        "docker-compose.yml" | "docker-compose.yaml" | "compose.yml" | "compose.yaml" => {
            return (Icon(ph::SHIPPING_CONTAINER), Tint::Cyan);
        }
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => {
            return (Icon(ph::GIT_DIFF), Tint::Orange);
        }
        "license" | "license.md" | "license.txt" | "copying" => {
            return (Icon(ph::CERTIFICATE), Tint::Dim);
        }
        ".editorconfig" | ".prettierrc" | ".golangci.yml" | ".golangci.yaml" => {
            return (Icon(ph::GEAR_SIX), Tint::Dim);
        }
        "cargo.lock" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" => {
            return (Icon(ph::LOCK_SIMPLE), Tint::Dim);
        }
        _ => {}
    }
    // .env, .env.local, .env.production, prod.env
    if lower == ".env" || lower.starts_with(".env.") || lower.ends_with(".env") {
        return (Icon(ph::LOCK_KEY), Tint::Orange);
    }
    if lower.ends_with("_test.go") {
        return (Mark("GO"), Tint::Green);
    }
    let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
    match ext {
        "go" => (Mark("GO"), Tint::Cyan),
        "mk" => (Mark("M"), Tint::Cyan),
        "gohtml" | "tmpl" | "gotmpl" => (Mark("{}"), Tint::Cyan),
        "html" | "htm" => (Icon(ph::FILE_HTML), Tint::Orange),
        "css" | "scss" | "sass" | "less" => (Icon(ph::FILE_CSS), Tint::Purple),
        "js" | "mjs" | "cjs" | "jsx" => (Icon(ph::FILE_JS), Tint::Orange),
        "ts" | "tsx" => (Icon(ph::FILE_TS), Tint::Cyan),
        "md" | "markdown" => (Icon(ph::MARKDOWN_LOGO), Tint::Green),
        "json" => (Icon(ph::BRACKETS_CURLY), Tint::Orange),
        "yaml" | "yml" => (Icon(ph::LIST_DASHES), Tint::Pink),
        "toml" => (Icon(ph::BRACKETS_SQUARE), Tint::Purple),
        "sh" | "bash" | "zsh" | "fish" => (Icon(ph::TERMINAL_WINDOW), Tint::Green),
        "sql" => (Icon(ph::DATABASE), Tint::Purple),
        "rs" => (Icon(ph::FILE_RS), Tint::Orange),
        "py" => (Icon(ph::FILE_PY), Tint::Cyan),
        "svg" => (Icon(ph::FILE_SVG), Tint::Orange),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "icns" | "bmp" | "tiff" => {
            (Icon(ph::IMAGE), Tint::Purple)
        }
        "pdf" => (Icon(ph::FILE_PDF), Tint::Red),
        "zip" | "gz" | "tgz" | "tar" | "bz2" | "xz" | "7z" => (Icon(ph::FILE_ZIP), Tint::Dim),
        "csv" => (Icon(ph::FILE_CSV), Tint::Green),
        "lock" | "sum" => (Icon(ph::LOCK_SIMPLE), Tint::Dim),
        "cov" | "out" | "prof" | "log" => (Icon(ph::LIST), Tint::Orange),
        "txt" => (Icon(ph::FILE_TEXT), Tint::Dim),
        "icon" => (Icon(ph::IMAGE), Tint::Green),
        _ => (Icon(ph::FILE), Tint::Dim),
    }
}

/// Icon for a folder. Most are plain outlines; a few well-known ones get a
/// tint so they stand out.
pub fn for_folder(name: &str, open: bool) -> FileIcon {
    let c = theme::c();
    let plain = if open { ph::FOLDER_OPEN } else { ph::FOLDER };
    let (glyph, colour) = match name {
        ".acky" => (Glyph::Icon(ph::FOLDER_STAR), c.purple),
        ".github" => (Glyph::Icon(ph::GITHUB_LOGO), c.text_dim),
        ".git" => (Glyph::Icon(plain), c.orange),
        "internal" => (Glyph::Icon(ph::FOLDER_LOCK), c.text_dim),
        _ => (Glyph::Icon(plain), c.text_dim),
    };
    FileIcon { glyph, colour }
}

/// Draw `icon` centred on `centre`, about `size` points tall.
pub fn paint(painter: &Painter, centre: Pos2, size: f32, icon: FileIcon) {
    match icon.glyph {
        Glyph::Icon(glyph) => {
            painter.text(
                centre,
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(size),
                icon.colour,
            );
        }
        Glyph::Mark(text) => {
            // Letter marks are condensed to fit the same box as a glyph.
            let font = FontId::new(
                size * if text.len() > 1 { 0.74 } else { 0.95 },
                crate::theme::bundled_mono(),
            );
            // The monospace font has no bold weight: draw twice, half a
            // point apart, so marks read as bold like the reference.
            for dx in [0.0, 0.5] {
                painter.text(
                    centre + egui::vec2(dx, 0.0),
                    Align2::CENTER_CENTER,
                    text,
                    font.clone(),
                    icon.colour,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(name: &str) -> Glyph {
        file_spec(name).0
    }

    #[test]
    fn names_win_over_extensions() {
        assert_eq!(glyph("Makefile"), Glyph::Mark("M"));
        assert_eq!(glyph("go.mod"), Glyph::Icon(ph::PACKAGE));
        assert_eq!(glyph("go.sum"), Glyph::Icon(ph::LOCK_SIMPLE));
        assert_eq!(glyph("Dockerfile"), Glyph::Icon(ph::SHIPPING_CONTAINER));
        assert_eq!(glyph(".gitignore"), Glyph::Icon(ph::GIT_DIFF));
    }

    #[test]
    fn env_files_in_every_form() {
        for name in [".env", ".env.example", ".env.production", "prod.env"] {
            assert_eq!(glyph(name), Glyph::Icon(ph::LOCK_KEY), "{name}");
        }
    }

    #[test]
    fn types_from_the_issue() {
        assert_eq!(glyph("main.go"), Glyph::Mark("GO"));
        assert!(matches!(
            file_spec("handler_test.go"),
            (Glyph::Mark("GO"), Tint::Green)
        ));
        assert_eq!(glyph("section-test.sh"), Glyph::Icon(ph::TERMINAL_WINDOW));
        assert_eq!(glyph("profile.cov"), Glyph::Icon(ph::LIST));
        assert_eq!(glyph("README.md"), Glyph::Icon(ph::MARKDOWN_LOGO));
        assert_eq!(glyph("orders.gohtml"), Glyph::Mark("{}"));
        assert_eq!(glyph("site.CSS"), Glyph::Icon(ph::FILE_CSS));
        assert_eq!(glyph("whatever.unknown"), Glyph::Icon(ph::FILE));
        assert_eq!(glyph("noextension"), Glyph::Icon(ph::FILE));
    }

    #[test]
    fn folders() {
        assert_eq!(
            for_folder("templates", false).glyph,
            Glyph::Icon(ph::FOLDER)
        );
        assert_eq!(
            for_folder("templates", true).glyph,
            Glyph::Icon(ph::FOLDER_OPEN)
        );
        assert_eq!(
            for_folder(".acky", false).glyph,
            Glyph::Icon(ph::FOLDER_STAR)
        );
    }

    #[test]
    fn colours_follow_the_palette() {
        let c = theme::c();
        assert_eq!(for_file("main.go").colour, c.cyan);
        assert_eq!(for_file("README.md").colour, c.green);
        assert_eq!(for_file(".env").colour, c.orange);
    }
}
