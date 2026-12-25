//! Paths Tuck refuses to move, because macOS or an app depends on them.

use std::path::Path;

const SYSTEM: &[&str] = &[
    "/System", "/Library", "/Applications", "/usr", "/bin", "/sbin", "/etc", "/opt", "/dev",
    "/cores", "/private/etc", "/private/var/db", "/private/var/vm",
];

/// Folders macOS expects in every home. Their contents may move, they may not.
pub const HOME_FOLDERS: &[&str] = &[
    "Applications", "Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures", "Public",
];

/// Libraries that belong to an app and should be moved with that app.
const APP_LIBRARIES: &[(&str, &str)] = &[
    ("photoslibrary", "Photos"),
    ("musiclibrary", "Music"),
    ("tvlibrary", "TV"),
];

pub fn protected_reason(path: &Path, home: Option<&Path>) -> Option<String> {
    if path.parent().is_none() || SYSTEM.iter().any(|s| path.starts_with(s)) {
        return Some("macOS needs it".into());
    }
    if path == Path::new("/Users") || path == Path::new("/Volumes") || path == Path::new("/private") {
        return Some("macOS needs it".into());
    }
    for part in path.ancestors() {
        let ext = part.extension().and_then(|e| e.to_str()).unwrap_or("");
        if let Some((_, app)) = APP_LIBRARIES.iter().find(|(e, _)| ext.eq_ignore_ascii_case(e)) {
            return Some(format!("it belongs to the {app} app. Move it by hand and re-select it in {app}"));
        }
    }
    let home = home?;
    if home.starts_with(path) {
        return Some("it contains your home folder".into());
    }
    let rel = path.strip_prefix(home).ok()?;
    let first = rel.components().next()?.as_os_str().to_str()?;
    if first == "Library" {
        return Some("apps and macOS keep their settings and data there".into());
    }
    if first.starts_with('.') && !crate::tools::is_leftover(path, home) {
        return Some("it is a hidden folder that a tool may still be using".into());
    }
    if rel.components().count() == 1 && HOME_FOLDERS.contains(&first) {
        return Some("macOS expects this folder. Move the folders inside it instead".into());
    }
    None
}

/// True if deleting this path would probably also delete it from iCloud, and
/// so from the person's other devices. Best guess: macOS has no simple flag.
pub fn synced_by_icloud(path: &Path, home: Option<&Path>) -> bool {
    let Some(home) = home else { return false };
    let mobile = home.join("Library/Mobile Documents");
    if path.starts_with(&mobile) {
        return true;
    }
    ["Desktop", "Documents"].iter().any(|d| {
        path.starts_with(home.join(d))
            && mobile.join("com~apple~CloudDocs").join(d).symlink_metadata().is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_paths() {
        let home = Path::new("/Users/me");
        let blocked = |p: &str| protected_reason(Path::new(p), Some(home)).is_some();
        for p in ["/", "/Users", "/Users/me", "/System/x", "/Applications/A.app", "/Users/me/Library/Caches",
                  "/Users/me/.ssh", "/Users/me/Documents", "/Users/me/Pictures/P.photoslibrary",
                  "/Users/me/Pictures/P.photoslibrary/originals"] {
            assert!(blocked(p), "{p} should be protected");
        }
        for p in ["/Users/me/Documents/Old", "/Users/me/Code", "/Users/me/Movies/a.mov", "/Users/me/Documents/x/Library"] {
            assert!(!blocked(p), "{p} should be allowed");
        }
    }
}
