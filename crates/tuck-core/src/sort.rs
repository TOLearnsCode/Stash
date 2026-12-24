//! Sorting loose files into folders by type and shared name.

use std::collections::HashMap;

/// This many files must share a name before they get their own subfolder.
pub const GROUP_SIZE: usize = 5;

const KINDS: &[(&str, &[&str])] = &[
    ("Images", &["png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "svg", "raw", "dng"]),
    ("Videos", &["mov", "mp4", "mkv", "m4v", "avi", "webm"]),
    ("Audio", &["mp3", "wav", "m4a", "aac", "flac", "aiff"]),
    ("Documents", &["pdf", "doc", "docx", "txt", "md", "rtf", "pages", "ppt", "pptx", "key", "xls", "xlsx", "numbers", "csv"]),
];

fn kind(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    KINDS.iter().find(|(_, list)| list.contains(&ext.as_str())).map_or("Other", |(kind, _)| kind)
}

/// The part of a name that a series shares: no extension, and nothing from a
/// date or trailing number onwards. "Screenshot 2026-12-24 at 10.00.png" and
/// "Login page (3).png" become "Screenshot" and "Login page".
fn stem(name: &str) -> String {
    let base = name.rsplit_once('.').map_or(name, |(b, _)| b);
    let bytes = base.as_bytes();
    let digits = |range: std::ops::Range<usize>| bytes.get(range).is_some_and(|b| b.iter().all(u8::is_ascii_digit));
    let date = (0..bytes.len()).find(|&i| {
        digits(i..i + 4) && bytes.get(i + 4) == Some(&b'-') && digits(i + 5..i + 7) && bytes.get(i + 7) == Some(&b'-') && digits(i + 8..i + 10)
    });
    let base = &base[..date.unwrap_or(base.len())];
    let trim = |s: &str| s.trim_end_matches([' ', '_', '-', '(']).to_string();
    let base = trim(base);
    let without_number = base.strip_suffix(')').unwrap_or(&base).trim_end_matches(|c: char| c.is_ascii_digit());
    let shorter = trim(without_number);
    // "(final)" ends in a bracket but holds no number: leave it whole.
    if without_number.len() < base.strip_suffix(')').unwrap_or(&base).len() { shorter } else { base }
}

/// The folder for each item, in order. Folders are given None: they may be
/// projects that only work whole, so they are never sorted or split.
pub fn sort_items(items: &[(String, bool)]) -> Vec<Option<String>> {
    let key = |name: &str| (kind(name), stem(name).to_lowercase());
    let mut count: HashMap<(&str, String), usize> = HashMap::new();
    for (name, _) in items.iter().filter(|(_, is_dir)| !is_dir) {
        *count.entry(key(name)).or_default() += 1;
    }
    // One spelling per group, whatever order the files come in.
    let mut title: HashMap<(&str, String), String> = HashMap::new();
    for (name, _) in items.iter().filter(|(_, is_dir)| !is_dir) {
        let folder = stem(name).replace([':', '/', '\\'], "-");
        let best = title.entry(key(name)).or_insert_with(|| folder.clone());
        if folder < *best {
            *best = folder;
        }
    }
    items
        .iter()
        .map(|(name, is_dir)| {
            if *is_dir {
                return None;
            }
            let k = key(name);
            let shared = &title[&k];
            let grouped = count[&k] >= GROUP_SIZE && !shared.is_empty() && !shared.starts_with('.');
            Some(if grouped { format!("{}/{shared}", k.0) } else { k.0.to_string() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stem() {
        for (name, expected) in [
            ("Screenshot 2026-12-24 at 10.00.01.png", "Screenshot"), ("Login page (3).png", "Login page"),
            ("IMG_2291.HEIC", "IMG"), ("Essay (final).docx", "Essay (final)"), ("robot_map-12.png", "robot_map"),
            ("12345.png", ""), ("caf\u{e9} 2.png", "caf\u{e9}"), ("no extension", "no extension"), ("2026-12-24.png", ""),
        ] {
            assert_eq!(stem(name), expected, "{name}");
        }
    }

    #[test]
    fn test_sort_items() {
        let mut items: Vec<(String, bool)> = (1..=5).map(|i| (format!("Login page {i}.png"), false)).collect();
        items.extend((1..=4).map(|i| (format!("Robot map {i}.png"), false)));
        items.extend([("notes.pdf".into(), false), ("site".into(), true), ("Login page.mov".into(), false), ("thing".into(), false)]);
        items.extend((1..=6).map(|i| (format!("{i}.jpg"), false)));
        let got = sort_items(&items);
        assert!(got[..5].iter().all(|f| f.as_deref() == Some("Images/Login page")));
        assert!(got[5..9].iter().all(|f| f.as_deref() == Some("Images")), "four is not enough");
        assert_eq!(got[9..13], [Some("Documents".into()), None, Some("Videos".into()), Some("Other".into())]);
        assert!(got[13..].iter().all(|f| f.as_deref() == Some("Images")), "numbers alone are not a name");
    }
}
