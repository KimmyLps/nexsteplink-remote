use crate::domain::settings::is_font_name;
use fontdb::{Database, Style};
use std::collections::BTreeMap;
use ttf_parser::Face;

/// The families on this computer whose letters all have the same width, sorted by name.
pub fn monospaced() -> Vec<String> {
    let mut fonts = Database::new();
    fonts.load_system_fonts();
    families(&fonts)
}

fn families(fonts: &Database) -> Vec<String> {
    let mut found = BTreeMap::new();
    for face in fonts.faces().filter(|face| face.style == Style::Normal) {
        // The first name is the English one. macOS hides its own fonts behind a dot.
        let Some((name, _)) = face.families.first() else {
            continue;
        };
        if name.starts_with('.') || !is_font_name(name) || found.contains_key(name) {
            continue;
        }
        let is_monospaced = fonts
            .with_face_data(face.id, has_equal_widths)
            .unwrap_or(false);
        found.insert(name.clone(), is_monospaced);
    }
    let mut names: Vec<_> = found
        .into_iter()
        .filter_map(|(name, is_monospaced)| is_monospaced.then_some(name))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Measured, because some code fonts don't say they are monospaced and some emoji fonts do.
fn has_equal_widths(data: &[u8], index: u32) -> bool {
    let Ok(face) = Face::parse(data, index) else {
        return false;
    };
    let mut widths = ['i', 'M', 'W', '0', '~'].map(|letter| {
        face.glyph_index(letter)
            .and_then(|glyph| face.glyph_hor_advance(glyph))
            .filter(|width| *width > 0)
    });
    widths.sort();
    widths[0].is_some() && widths[0] == widths[4]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_code_fonts_only() {
        // The build machine's own fonts differ, so this only checks what must hold anywhere.
        let names = monospaced();
        assert!(names.iter().all(|name| is_font_name(name)));
        assert!(!names.iter().any(|name| name.contains("Emoji")));
        assert!(!names.iter().any(|name| name == "Arial"));
        let mut sorted = names.clone();
        sorted.sort_by_key(|name| name.to_lowercase());
        sorted.dedup();
        assert_eq!(names, sorted);
    }

    #[test]
    fn ignores_data_that_is_not_a_font() {
        assert!(!has_equal_widths(b"not a font", 0));
        assert!(families(&Database::new()).is_empty());
    }
}
