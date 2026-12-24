use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use walkdir::WalkDir;

use crate::error::{IoContext, TuckError, TuckResult};

/// Remove a file or directory recursively.
pub fn remove_path(path: &Path) -> TuckResult<()> {
    if path.is_dir() {
        // On exFAT, macOS keeps a hidden "._" file beside each file and removes
        // it along with that file. That changes the folder while it is being
        // read, so some entries are missed and need another pass.
        for _ in 0..100 {
            match fs::remove_dir_all(path) {
                Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => continue,
                Err(e) if e.kind() == ErrorKind::NotFound && !path.exists() => return Ok(()),
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                result => return result.io_context(path),
            }
        }
        fs::remove_dir_all(path).io_context(path)
    } else {
        fs::remove_file(path).io_context(path)
    }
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
