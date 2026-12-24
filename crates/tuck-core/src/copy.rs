use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::error::{IoContext, TuckError, TuckResult};

/// Remove a file or directory recursively.
pub fn remove_path(path: &Path) -> TuckResult<()> {
    if path.is_dir() {
        match fs::remove_dir_all(path) {
            Err(e) if matches!(e.kind(), ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound) => {
                remove_leftovers(path)
            }
            result => result.io_context(path),
        }
    } else {
        fs::remove_file(path).io_context(path)
    }
}

/// Remove what a normal delete misses on exFAT: files saved with combined
/// accents, which macOS lists under a name it can't delete (see `drive_name`).
fn remove_leftovers(path: &Path) -> TuckResult<()> {
    let combined = |p: &Path| -> PathBuf {
        match p.file_name().and_then(|n| n.to_str()) {
            Some(name) => p.with_file_name(name.nfc().collect::<String>()),
            None => p.to_path_buf(),
        }
    };
    for entry in WalkDir::new(path).follow_links(false).contents_first(true) {
        let Ok(entry) = entry else { continue };
        let listed = entry.path();
        // Failures show up when the folder around them can't be removed.
        if entry.file_type().is_dir() {
            let _ = fs::remove_dir(listed).or_else(|_| fs::remove_dir(combined(listed)));
        } else {
            let _ = fs::remove_file(listed).or_else(|_| fs::remove_file(combined(listed)));
        }
    }
    if path.exists() {
        fs::remove_dir_all(path).io_context(path)?;
    }
    Ok(())
}

/// True for a file whose contents macOS has moved to iCloud to save space.
/// It looks normal, but reading it downloads it.
#[allow(unused_variables)]
pub fn only_in_icloud(meta: &fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000; // <sys/stat.h>
        meta.st_flags() & SF_DATALESS != 0
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// Bytes that have to be downloaded from iCloud before they can be copied.
pub fn size_to_download(path: &Path) -> u64 {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(|entry| entry.ok()?.metadata().ok())
        .filter(|meta| meta.is_file() && only_in_icloud(meta))
        .map(|meta| meta.len())
        .sum()
}

/// The files that have to be downloaded from iCloud, apart from those inside
/// `left_out` folders.
pub fn files_to_download(path: &Path, left_out: &[String]) -> Vec<PathBuf> {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !left_out.iter().any(|l| e.path() == path.join(l)))
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && only_in_icloud(&m)))
        .map(|e| e.into_path())
        .collect()
}

/// Calculate total size of a path (file or directory) in bytes.
pub fn path_size(path: &Path) -> TuckResult<u64> {
    if path.is_file() {
        let meta = fs::metadata(path).io_context(path)?;
        Ok(meta.len())
    } else if path.is_dir() {
        let mut total = 0u64;
        for entry in WalkDir::new(path).follow_links(false) {
            let entry = entry.map_err(|e| {
                let p = e.path().unwrap_or(path).to_path_buf();
                TuckError::Io {
                    source: std::io::Error::new(std::io::ErrorKind::Other, e.to_string()),
                    path: p,
                }
            })?;
            if entry.file_type().is_file() {
                let meta = entry.metadata().map_err(|e| TuckError::Io {
                    source: std::io::Error::new(std::io::ErrorKind::Other, e.to_string()),
                    path: entry.path().to_path_buf(),
                })?;
                total += meta.len();
            }
        }
        Ok(total)
    } else {
        Err(TuckError::PathNotFound(path.to_path_buf()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_remove_path_file() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("test.txt");
        fs::write(&file, "data").unwrap();
        assert!(file.exists());
        remove_path(&file).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn test_remove_path_dir() {
        let dir = TempDir::new().unwrap();
        let subdir = dir.path().join("subdir");
        fs::create_dir(&subdir).unwrap();
        fs::write(subdir.join("file.txt"), "data").unwrap();
        assert!(subdir.exists());
        remove_path(&subdir).unwrap();
        assert!(!subdir.exists());
    }

    #[test]
    fn test_path_size_file() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("test.txt");
        fs::write(&file, "12345").unwrap();
        assert_eq!(path_size(&file).unwrap(), 5);
    }

    #[test]
    fn test_path_size_dir() {
        let dir = TempDir::new().unwrap();
        let subdir = dir.path().join("sub");
        fs::create_dir(&subdir).unwrap();
        fs::write(subdir.join("a.txt"), "aaa").unwrap();
        fs::write(subdir.join("b.txt"), "bb").unwrap();
        assert_eq!(path_size(&subdir).unwrap(), 5);
    }
}
