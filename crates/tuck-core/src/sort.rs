//! Sorting: loose files by type and shared name, folders whole into
//! "Projects" or "Folders".

use std::collections::HashMap;
use std::path::Path;

/// This many files must share a name before they get their own subfolder.
pub const GROUP_SIZE: usize = 5;

const KINDS: &[(&str, &[&str])] = &[
    ("Images", &["png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "svg", "raw", "dng"]),
    ("Videos", &["mov", "mp4", "mkv", "m4v", "avi", "webm"]),
    ("Audio", &["mp3", "wav", "m4a", "aac", "flac", "aiff", "aif", "ogg", "opus", "wma", "mid", "midi", "caf"]),
    ("Documents", &["pdf", "doc", "docx", "txt", "md", "rtf", "pages", "ppt", "pptx", "key", "xls", "xlsx", "numbers", "csv"]),
];

/// Every folder that sorting uses.
pub const TYPE_FOLDERS: &[&str] = &["Projects", "Folders", "Images", "Videos", "Audio", "Documents", "Other"];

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

/// "01 - Song" and "3. Song" are both "Song". "50 Cent" keeps its number.
fn without_track_number(name: &str) -> &str {
    let rest = name.trim_start_matches(|c: char| c.is_ascii_digit());
    let song = rest.trim_start_matches([' ', '.', '_', '-']);
    let is_track = rest.len() < name.len()
        && !song.is_empty()
        && song.len() < rest.len()
        && (name.starts_with('0') || !rest.starts_with(' ') || rest.starts_with(" -"));
    if is_track { song } else { name }
}

/// Where each word of a name ends, so that names can be compared word by word.
fn word_ends(name: &str) -> Vec<usize> {
    let is_gap = |c: char| matches!(c, ' ' | '_' | '-');
    let mut ends = Vec::new();
    let mut in_word = false;
    for (i, c) in name.char_indices() {
        if is_gap(c) && in_word {
            ends.push(i);
        }
        in_word = !is_gap(c);
    }
    if in_word {
        ends.push(name.len());
    }
    ends
}

/// Words that many unrelated names start with.
const COMMON: &[&str] = &["the", "this", "that", "with", "from", "your", "copy", "final", "untitled", "new", "my"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    File,
    Folder,
    /// A folder with code in it.
    Project,
}

/// What a path is, for sorting. Documents that are secretly folders, such as
/// some .pages files, count as files.
pub fn item_kind(path: &Path) -> ItemKind {
    if !path.is_dir() || path.file_name().is_some_and(|n| kind(&n.to_string_lossy()) != "Other") {
        return ItemKind::File;
    }
    const MARKS: &[&str] = &[
        ".git", "package.json", "Cargo.toml", "pyproject.toml", "requirements.txt", "go.mod", "pom.xml", "build.gradle",
        "build.gradle.kts", "CMakeLists.txt", "Makefile", "composer.json", "Gemfile", "Package.swift", "pubspec.yaml", "deno.json",
    ];
    let is_project = MARKS.iter().any(|m| path.join(m).exists())
        || std::fs::read_dir(path).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                Path::new(&e.file_name()).extension().is_some_and(|x| x == "xcodeproj" || x == "xcworkspace" || x == "sln")
            })
        });
    if is_project { ItemKind::Project } else { ItemKind::Folder }
}

/// The folder for each item, in order. Folders are never split, because they
/// may only work whole.
///
/// Files of one type whose names start with the same words share a subfolder
/// if there are enough of them. The longest shared start wins.
pub fn sort_items(items: &[(String, ItemKind)]) -> Vec<String> {
    struct Loose {
        index: usize,
        kind: &'static str,
        name: String,
        ends: Vec<usize>,
    }
    let mut result = vec![String::new(); items.len()];
    let mut loose = Vec::new();
    for (index, (name, item)) in items.iter().enumerate() {
        match item {
            ItemKind::Project => result[index] = "Projects".into(),
            ItemKind::Folder => result[index] = "Folders".into(),
            ItemKind::File => {
                let kind = kind(name);
                result[index] = kind.into();
                let name = without_track_number(&stem(name)).to_string();
                let ends = word_ends(&name);
                loose.push(Loose { index, kind, name, ends });
            }
        }
    }
    for words in (1..=loose.iter().map(|l| l.ends.len()).max().unwrap_or(0)).rev() {
        let mut groups: HashMap<(&str, String), Vec<usize>> = HashMap::new();
        for (i, l) in loose.iter().enumerate().filter(|(_, l)| l.ends.len() >= words) {
            let start = &l.name[..l.ends[words - 1]];
            // "IMG" or "The" says little, so there the whole name has to match.
            let weak = start.chars().filter(|c| c.is_alphabetic()).count() < 4 || COMMON.contains(&start.to_lowercase().as_str());
            if start.starts_with('.') || (weak && l.ends.len() != words) {
                continue;
            }
            // "robot_map" and "Robot map" are the same words.
            let key = start.to_lowercase().split([' ', '_', '-']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
            groups.entry((l.kind, key)).or_default().push(i);
        }
        let mut done = Vec::new();
        for ((kind, _), members) in groups.into_iter().filter(|(_, m)| m.len() >= GROUP_SIZE) {
            // One spelling per group, whatever order the files come in.
            let title = members.iter().map(|&i| &loose[i].name[..loose[i].ends[words - 1]]).min().unwrap_or_default();
            let folder = format!("{kind}/{}", title.replace([':', '/', '\\'], "-").trim());
            for &i in &members {
                result[loose[i].index] = folder.clone();
            }
            done.extend(members);
        }
        done.sort_unstable();
        for i in done.into_iter().rev() {
            loose.swap_remove(i);
        }
    }
    result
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

    fn sorted(names: &[&str]) -> Vec<String> {
        sort_items(&names.iter().map(|n| (n.to_string(), ItemKind::File)).collect::<Vec<_>>())
    }

    #[test]
    fn test_sort_items() {
        let mut items: Vec<(String, ItemKind)> = (1..=5).map(|i| (format!("Login page {i}.png"), ItemKind::File)).collect();
        items.extend((1..=4).map(|i| (format!("Robot map {i}.png"), ItemKind::File)));
        items.extend([
            ("notes.pdf".into(), ItemKind::File), ("site".into(), ItemKind::Project), ("Holiday".into(), ItemKind::Folder),
            ("Login page.mov".into(), ItemKind::File), ("thing".into(), ItemKind::File),
        ]);
        items.extend((1..=6).map(|i| (format!("{i}.jpg"), ItemKind::File)));
        let got = sort_items(&items);
        assert!(got[..5].iter().all(|f| f == "Images/Login page"));
        assert!(got[5..9].iter().all(|f| f == "Images"), "four is not enough");
        assert_eq!(got[9..14], ["Documents", "Projects", "Folders", "Videos", "Other"]);
        assert!(got[14..].iter().all(|f| f == "Images"), "numbers alone are not a name");
    }

    #[test]
    fn test_similar_names_in_any_format() {
        let songs = ["Wizkid - Essence.mp3", "Wizkid - Joro.wav", "01 Wizkid - Ojuelegba.m4a", "wizkid_come closer.flac", "Wizkid.aac"];
        assert!(sorted(&songs).iter().all(|f| f == "Audio/Wizkid"), "{:?}", sorted(&songs));
        // The longest shared start wins, and the rest are counted again.
        let talks = ["Sunday sermon part 1.mp3", "Sunday sermon part 2.mp3", "Sunday sermon part 3.mp3", "Sunday sermon part 4.mp3",
                     "Sunday sermon part 5.mp3", "Sunday lunch.mp3"];
        let got = sorted(&talks);
        assert!(got[..5].iter().all(|f| f == "Audio/Sunday sermon part"), "{got:?}");
        assert_eq!(got[5], "Audio");
        // Unrelated names that start with a small or common word stay together.
        for names in [["The end.mp3", "The start.mp3", "The one.mp3", "The two.mp3", "The six.mp3"],
                      ["My a.pdf", "My b.pdf", "My c.pdf", "My d.pdf", "My e.pdf"]] {
            assert!(sorted(&names).iter().all(|f| !f.contains('/')), "{:?}", sorted(&names));
        }
        assert!(sorted(&["IMG_1.png", "IMG_2.png", "IMG_3.jpg", "IMG_4.heic", "IMG_5.png"]).iter().all(|f| f == "Images/IMG"));
        assert_eq!(without_track_number("50 Cent - In Da Club"), "50 Cent - In Da Club");
        assert_eq!(without_track_number("3. Song"), "Song");
        assert_eq!(without_track_number("3D model"), "3D model");
    }

    #[test]
    fn test_item_kind() {
        let d = tempfile::TempDir::new().unwrap();
        for dir in ["code", "holiday", "Essay.pages"] {
            std::fs::create_dir(d.path().join(dir)).unwrap();
        }
        std::fs::write(d.path().join("code/package.json"), "{}").unwrap();
        assert_eq!(item_kind(&d.path().join("code")), ItemKind::Project);
        assert_eq!(item_kind(&d.path().join("holiday")), ItemKind::Folder);
        assert_eq!(item_kind(&d.path().join("Essay.pages")), ItemKind::File);
    }
}
