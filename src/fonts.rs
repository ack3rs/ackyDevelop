//! Installed fonts for themes (#11).
//!
//! A theme names a font family as the system knows it ("Menlo",
//! "JetBrains Mono") or gives a path to a font file. Families come from
//! `fontdb`, which reads the names inside the font files. Settings offers
//! every installed monospaced family in a dropdown.

use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};

use fontdb::{Database, Family, Query, Style, Weight};

static DB: OnceLock<Database> = OnceLock::new();
static MONOSPACE: OnceLock<Vec<String>> = OnceLock::new();
static SCAN: Once = Once::new();

/// The system's fonts, read once (a fraction of a second on first use).
fn db() -> &'static Database {
    DB.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    })
}

/// Every installed monospaced family, sorted, or None while the fonts are
/// still being read; the first call starts reading them in the background.
pub fn monospace_families() -> Option<&'static [String]> {
    if let Some(list) = MONOSPACE.get() {
        return Some(list);
    }
    SCAN.call_once(|| {
        std::thread::spawn(|| {
            let _ = MONOSPACE.set(monospace_in(db()));
        });
    });
    None
}

/// Whether the face's `i`, `m`, `W` and `.` are all the same width. Many
/// monospaced fonts (Monaco, Courier) don't set the font's fixed-pitch flag.
fn even_widths(data: &[u8], index: u32) -> bool {
    let Ok(face) = ttf_parser::Face::parse(data, index) else {
        return false;
    };
    let width = |c| face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g));
    match ['i', 'm', 'W', '.'].map(width) {
        [Some(a), Some(b), Some(c), Some(d)] => a > 0 && a == b && b == c && c == d,
        _ => false,
    }
}

/// The monospaced families in `db`. Hidden system faces (names starting
/// with a dot) are left out.
fn monospace_in(db: &Database) -> Vec<String> {
    let mut names: Vec<String> = db
        .faces()
        .filter(|f| {
            f.families
                .first()
                .is_some_and(|(name, _)| !name.starts_with('.'))
                && (f.monospaced || db.with_face_data(f.id, even_widths).unwrap_or(false))
        })
        .filter_map(|f| f.families.first().map(|(name, _)| name.clone()))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// A path to a font file (absolute or `~/…`), if `family` is one.
fn as_path(family: &str) -> Option<PathBuf> {
    match family.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)),
        None => Path::new(family)
            .is_absolute()
            .then(|| PathBuf::from(family)),
    }
}

/// The bold face of an installed family, if it has one.
pub fn load_bold(family: &str) -> Option<egui::FontData> {
    load_from(db(), family.trim(), Weight::BOLD)
}

/// A face of `family` from `db`: the nearest to `weight` it has.
fn load_from(db: &Database, family: &str, weight: Weight) -> Option<egui::FontData> {
    let id = db.query(&Query {
        families: &[Family::Name(family)],
        weight,
        style: Style::Normal,
        ..Query::default()
    })?;
    db.with_face_data(id, |data, index| {
        let mut font = egui::FontData::from_owned(data.to_vec());
        font.index = index;
        font
    })
}

/// Read `family`'s font (an installed family or a font file), or say why not.
pub fn load(family: &str) -> Result<egui::FontData, String> {
    let family = family.trim();
    if let Some(path) = as_path(family) {
        let bytes =
            std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        return Ok(egui::FontData::from_owned(bytes));
    }
    load_from(db(), family, Weight::NORMAL)
        .ok_or_else(|| format!("Font “{family}” isn't installed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database holding only egui's bundled Hack (monospaced) and
    /// Ubuntu Light (not).
    fn bundled() -> Database {
        let fonts = egui::FontDefinitions::default();
        let mut db = Database::new();
        for name in ["Hack", "Ubuntu-Light"] {
            let bytes: &[u8] = (*fonts.font_data[name].font).as_ref();
            db.load_font_data(bytes.to_vec());
        }
        db
    }

    #[test]
    fn lists_monospaced_families_and_loads_them_by_name() {
        // Hack is found by its widths and flag; Ubuntu Light isn't
        // monospaced.
        let db = bundled();
        assert_eq!(monospace_in(&db), ["Hack"]);
        assert!(load_from(&db, "Hack", Weight::NORMAL).is_some());
        assert!(load_from(&db, "Comic Code", Weight::NORMAL).is_none());
    }

    #[test]
    fn a_path_is_read_as_a_font_file() {
        let fonts = egui::FontDefinitions::default();
        let bytes: &[u8] = (*fonts.font_data["Hack"].font).as_ref();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Hack-Regular.ttf");
        std::fs::write(&path, bytes).unwrap();
        assert!(load(&path.to_string_lossy()).is_ok());
        let err = load("/no/such/font.ttf").err().unwrap();
        assert!(err.contains("Couldn't read"), "{err}");
    }
}
