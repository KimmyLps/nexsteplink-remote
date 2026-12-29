//! Where other programs keep their servers, and how they write text.

use crate::application::ports::ImportPlaces;
use std::path::PathBuf;

pub fn places() -> ImportPlaces {
    let folder = |name| std::env::var_os(name).map(PathBuf::from);
    let home = std::env::home_dir().unwrap_or_default();
    let mobaxterm = [
        folder("APPDATA"),
        Some(home.join("Documents")),
        Some(home.join("OneDrive").join("Documents")),
    ];
    ImportPlaces {
        mobaxterm: mobaxterm
            .into_iter()
            .flatten()
            .map(|folder| folder.join("MobaXterm").join("MobaXterm.ini"))
            .collect(),
        username: ["USERNAME", "USER", "LOGNAME"]
            .iter()
            .find_map(|name| std::env::var(name).ok())
            .unwrap_or_default(),
        home,
        decode: legacy_text,
    }
}

/// Text that isn't UTF-8 is in the language Windows was set up for, such as Thai.
#[cfg(windows)]
fn legacy_text(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
    let Ok(length) = i32::try_from(bytes.len()) else {
        return String::new();
    };
    // One byte never becomes more than one UTF-16 unit in these encodings.
    let mut wide = vec![0u16; bytes.len()];
    let written =
        // SAFETY: both buffers live through the call and their real lengths are passed.
        unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), length, wide.as_mut_ptr(), length) };
    wide.truncate(usize::try_from(written).unwrap_or_default());
    String::from_utf16_lossy(&wide)
}

/// Elsewhere the file was copied from some Windows computer, most often a Western one.
#[cfg(not(windows))]
fn legacy_text(bytes: &[u8]) -> String {
    const WINDOWS_1252: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9f => WINDOWS_1252[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

#[cfg(all(test, not(windows)))]
mod tests {
    #[test]
    fn western_text_is_readable() {
        assert_eq!(super::legacy_text(b"Caf\xe9 \x80"), "Café €");
    }
}
