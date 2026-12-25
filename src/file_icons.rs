//! File and folder icons (#27): a small coloured mark per file type. Our
//! own drawing, not another editor's artwork: filled two-tone SVGs in
//! `assets/file-icons/` for the common types, then Phosphor glyphs and short
//! letter marks. Colours come from the palette, so themes restyle them.
//!
//! The SVGs are built into the binary. Each draws in `currentColor` (so it
//! opens as an ordinary SVG anywhere); shading is opacity and cut-outs are
//! masks, so an icon looks right on any row background.
//!
//! One place decides the icon for a name; the Project tree, editor tabs and
//! Bookmarks pane all draw with [`paint`].

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, TextureHandle, TextureOptions};
use egui_phosphor::regular as ph;

use crate::theme::{self, Colours};

/// What to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// A Phosphor icon.
    Icon(&'static str),
    /// A short bold letter mark, like `GO` or `M`.
    Mark(&'static str),
    /// One of our SVGs, by name (see [`SVGS`]).
    Svg(&'static str),
}

/// The built-in SVG icons, by name.
const SVGS: &[(&str, &str)] = &[
    ("agents", include_str!("../assets/file-icons/agents.svg")),
    ("env", include_str!("../assets/file-icons/env.svg")),
    ("file", include_str!("../assets/file-icons/file.svg")),
    ("git", include_str!("../assets/file-icons/git.svg")),
    ("image", include_str!("../assets/file-icons/image.svg")),
    ("json", include_str!("../assets/file-icons/json.svg")),
    ("licence", include_str!("../assets/file-icons/licence.svg")),
    ("lock", include_str!("../assets/file-icons/lock.svg")),
    (
        "makefile",
        include_str!("../assets/file-icons/makefile.svg"),
    ),
    (
        "markdown",
        include_str!("../assets/file-icons/markdown.svg"),
    ),
    ("rust", include_str!("../assets/file-icons/rust.svg")),
    ("shell", include_str!("../assets/file-icons/shell.svg")),
    ("text", include_str!("../assets/file-icons/text.svg")),
    ("toml", include_str!("../assets/file-icons/toml.svg")),
    ("yaml", include_str!("../assets/file-icons/yaml.svg")),
];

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
    use Glyph::{Icon, Mark, Svg};
    let lower = name.to_lowercase();
    // Whole names.
    match lower.as_str() {
        "makefile" | "gnumakefile" => return (Svg("makefile"), Tint::Cyan),
        "agents.md" | "claude.md" | "claude.local.md" | "gemini.md" => {
            return (Svg("agents"), Tint::Pink);
        }
        "go.mod" | "go.work" => return (Icon(ph::PACKAGE), Tint::Cyan),
        "go.sum" | "go.work.sum" => return (Svg("lock"), Tint::Cyan),
        "dockerfile" | "containerfile" | ".dockerignore" => {
            return (Icon(ph::SHIPPING_CONTAINER), Tint::Cyan);
        }
        "docker-compose.yml" | "docker-compose.yaml" | "compose.yml" | "compose.yaml" => {
            return (Icon(ph::SHIPPING_CONTAINER), Tint::Cyan);
        }
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => {
            return (Svg("git"), Tint::Orange);
        }
        "license" | "license.md" | "license.txt" | "copying" => {
            return (Svg("licence"), Tint::Dim);
        }
        ".editorconfig" | ".prettierrc" | ".golangci.yml" | ".golangci.yaml" => {
            return (Icon(ph::GEAR_SIX), Tint::Dim);
        }
        "cargo.lock" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" => {
            return (Svg("lock"), Tint::Dim);
        }
        _ => {}
    }
    // .env, .env.local, .env.production, prod.env
    if lower == ".env" || lower.starts_with(".env.") || lower.ends_with(".env") {
        return (Svg("env"), Tint::Orange);
    }
    if lower.ends_with("_test.go") {
        return (Mark("GO"), Tint::Green);
    }
    let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
    match ext {
        "go" => (Mark("GO"), Tint::Cyan),
        "mk" => (Svg("makefile"), Tint::Cyan),
        "gohtml" | "tmpl" | "gotmpl" => (Mark("{}"), Tint::Cyan),
        "html" | "htm" => (Icon(ph::FILE_HTML), Tint::Orange),
        "css" | "scss" | "sass" | "less" => (Icon(ph::FILE_CSS), Tint::Purple),
        "js" | "mjs" | "cjs" | "jsx" => (Icon(ph::FILE_JS), Tint::Orange),
        "ts" | "tsx" => (Icon(ph::FILE_TS), Tint::Cyan),
        "md" | "markdown" => (Svg("markdown"), Tint::Green),
        "json" => (Svg("json"), Tint::Orange),
        "yaml" | "yml" => (Svg("yaml"), Tint::Pink),
        "toml" => (Svg("toml"), Tint::Purple),
        "sh" | "bash" | "zsh" | "fish" => (Svg("shell"), Tint::Green),
        "sql" => (Icon(ph::DATABASE), Tint::Purple),
        "rs" => (Svg("rust"), Tint::Orange),
        "py" => (Icon(ph::FILE_PY), Tint::Cyan),
        "svg" => (Icon(ph::FILE_SVG), Tint::Orange),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "icns" | "bmp" | "tiff" => {
            (Svg("image"), Tint::Purple)
        }
        "pdf" => (Icon(ph::FILE_PDF), Tint::Red),
        "zip" | "gz" | "tgz" | "tar" | "bz2" | "xz" | "7z" => (Icon(ph::FILE_ZIP), Tint::Dim),
        "csv" => (Icon(ph::FILE_CSV), Tint::Green),
        "lock" | "sum" => (Svg("lock"), Tint::Dim),
        "cov" | "out" | "prof" | "log" => (Icon(ph::LIST), Tint::Orange),
        "txt" => (Svg("text"), Tint::Dim),
        "icon" => (Svg("image"), Tint::Green),
        _ => (Svg("file"), Tint::Dim),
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
        Glyph::Svg(name) => {
            let ppp = painter.ctx().pixels_per_point();
            let px = (size * ppp).round().max(1.0) as u32;
            if let Some(texture) = svg_texture(painter.ctx(), name, icon.colour, px) {
                let side = px as f32 / ppp;
                let rect = Rect::from_center_size(centre, egui::vec2(side, side));
                let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.image(texture.id(), rect, uv, Color32::WHITE);
            }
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

/// Drawn icons, by name, colour and size in pixels. Small: a few dozen
/// icons in a handful of colours and sizes.
type TextureCache = HashMap<(&'static str, Color32, u32), Option<TextureHandle>>;
static TEXTURES: LazyLock<Mutex<TextureCache>> = LazyLock::new(Default::default);

fn svg_texture(
    ctx: &egui::Context,
    name: &'static str,
    colour: Color32,
    px: u32,
) -> Option<TextureHandle> {
    let mut cache = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry((name, colour, px))
        .or_insert_with(|| {
            let image = rasterise(svg_source(name)?, colour, px)?;
            Some(ctx.load_texture(format!("file-icon-{name}"), image, TextureOptions::LINEAR))
        })
        .clone()
}

fn svg_source(name: &str) -> Option<&'static str> {
    SVGS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// Draw an SVG at `px` pixels square, `currentColor` as `colour`.
fn rasterise(svg: &str, colour: Color32, px: u32) -> Option<egui::ColorImage> {
    let hex = format!("#{:02x}{:02x}{:02x}", colour.r(), colour.g(), colour.b());
    let svg = svg.replace("currentColor", &hex);
    let tree = resvg::usvg::Tree::from_str(
        &svg,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(egui::ColorImage::from_rgba_premultiplied(
        [px as usize, px as usize],
        pixmap.data(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(name: &str) -> Glyph {
        file_spec(name).0
    }

    #[test]
    fn names_win_over_extensions() {
        assert_eq!(glyph("Makefile"), Glyph::Svg("makefile"));
        assert_eq!(glyph("AGENTS.md"), Glyph::Svg("agents"));
        assert_eq!(glyph("go.mod"), Glyph::Icon(ph::PACKAGE));
        assert_eq!(glyph("go.sum"), Glyph::Svg("lock"));
        assert_eq!(glyph("Dockerfile"), Glyph::Icon(ph::SHIPPING_CONTAINER));
        assert_eq!(glyph(".gitignore"), Glyph::Svg("git"));
    }

    #[test]
    fn env_files_in_every_form() {
        for name in [".env", ".env.example", ".env.production", "prod.env"] {
            assert_eq!(glyph(name), Glyph::Svg("env"), "{name}");
        }
    }

    #[test]
    fn types_from_the_issue() {
        assert_eq!(glyph("main.go"), Glyph::Mark("GO"));
        assert!(matches!(
            file_spec("handler_test.go"),
            (Glyph::Mark("GO"), Tint::Green)
        ));
        assert_eq!(glyph("section-test.sh"), Glyph::Svg("shell"));
        assert_eq!(glyph("profile.cov"), Glyph::Icon(ph::LIST));
        assert_eq!(glyph("README.md"), Glyph::Svg("markdown"));
        assert_eq!(glyph("orders.gohtml"), Glyph::Mark("{}"));
        assert_eq!(glyph("site.CSS"), Glyph::Icon(ph::FILE_CSS));
        assert_eq!(glyph("whatever.unknown"), Glyph::Svg("file"));
        assert_eq!(glyph("noextension"), Glyph::Svg("file"));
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
    fn every_svg_draws_and_has_paint() {
        for (name, _) in SVGS {
            let image = rasterise(
                svg_source(name).unwrap(),
                Color32::from_rgb(200, 100, 50),
                32,
            )
            .unwrap_or_else(|| panic!("{name} doesn't parse"));
            assert!(
                image.pixels().iter().any(|p| p.a() > 0),
                "{name} draws nothing"
            );
        }
    }

    #[test]
    fn every_svg_glyph_names_a_real_svg() {
        let names = [
            "Makefile",
            "AGENTS.md",
            "go.sum",
            ".gitignore",
            "LICENSE",
            "Cargo.lock",
            ".env",
            "x.mk",
            "x.md",
            "x.json",
            "x.yaml",
            "x.toml",
            "x.sh",
            "x.rs",
            "x.png",
            "x.lock",
            "x.txt",
            "x.icon",
            "x.unknown",
        ];
        for n in names {
            if let Glyph::Svg(s) = glyph(n) {
                assert!(svg_source(s).is_some(), "{n} -> {s}");
            }
        }
    }

    #[test]
    fn colours_follow_the_palette() {
        let c = theme::c();
        assert_eq!(for_file("main.go").colour, c.cyan);
        assert_eq!(for_file("README.md").colour, c.green);
        assert_eq!(for_file(".env").colour, c.orange);
    }
}
