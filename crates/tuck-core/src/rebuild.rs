//! Folders inside a code project that a tool can make again, such as
//! node_modules. They are often most of the files and never need to be moved.

use std::path::Path;

use walkdir::WalkDir;

use crate::copy::only_in_icloud;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebuildable {
    /// Relative to the item it was found in.
    pub relative_path: String,
    pub name: String,
    pub files: u64,
    pub size_bytes: u64,
    /// The part of `size_bytes` that is only in iCloud.
    pub to_download: u64,
    pub how: &'static str,
}

/// Only counts when the file that says how to make it again is next to it.
fn how_to_rebuild(dir: &Path) -> Option<&'static str> {
    let parent = dir.parent()?;
    let has = |names: &[&str]| names.iter().any(|n| parent.join(n).is_file());
    match dir.file_name()?.to_str()? {
        "node_modules" if has(&["package.json"]) => Some("run npm install"),
        ".next" if has(&["package.json"]) => Some("build the project again"),
        "target" if has(&["Cargo.toml"]) => Some("run cargo build"),
        "Pods" if has(&["Podfile"]) => Some("run pod install"),
        ".venv" | "venv" if dir.join("pyvenv.cfg").is_file() && has(&["requirements.txt", "pyproject.toml"]) => {
            Some("make the Python environment again")
        }
        _ => None,
    }
}

/// The outermost rebuildable folders inside `root`, never `root` itself.
/// Anything unreadable is skipped: the copy itself reports it.
pub fn find(root: &Path) -> Vec<Rebuildable> {
    let mut found = Vec::new();
    let mut walk = WalkDir::new(root).min_depth(1).follow_links(false).sort_by_file_name().into_iter();
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_dir() {
            continue;
        }
        let Some(how) = how_to_rebuild(entry.path()) else { continue };
        walk.skip_current_dir();
        let Some(rel) = entry.path().strip_prefix(root).ok().and_then(|p| p.to_str()) else { continue };
        let mut item = Rebuildable {
            relative_path: rel.to_string(),
            name: entry.file_name().to_string_lossy().into_owned(),
            files: 0,
            size_bytes: 0,
            to_download: 0,
            how,
        };
        for meta in WalkDir::new(entry.path()).into_iter().filter_map(|e| e.ok()?.metadata().ok()) {
            if meta.is_file() {
                item.files += 1;
                item.size_bytes += meta.len();
                item.to_download += if only_in_icloud(&meta) { meta.len() } else { 0 };
            }
        }
        found.push(item);
    }
    found
}
