use std::path::Path;

use crate::checksum;
use crate::drive::{drive_name, DriveInfo};
use crate::error::{TuckError, TuckResult};
use crate::manifest::{ArchiveEntry, FileChecksum, Manifest};
use crate::progress::Progress;
use crate::transfer::{hash_uncached, run_parallel};

/// Result of verifying a single archive entry.
#[derive(Debug)]
pub struct VerifyResult {
    pub original_path: std::path::PathBuf,
    pub total_files: usize,
    pub passed: usize,
    pub failed: Vec<VerifyFailure>,
}

#[derive(Debug)]
pub struct VerifyFailure {
    pub relative_path: String,
    pub expected: String,
    pub actual: String,
}

impl VerifyResult {
    pub fn is_ok(&self) -> bool {
        self.failed.is_empty()
    }
}

/// Verify a single archive entry's checksums against the files on drive.
pub fn verify_entry(
    entry: &ArchiveEntry,
    drive: &DriveInfo,
    progress: Option<&dyn Progress>,
) -> TuckResult<VerifyResult> {
    let archive_base = entry.path_on(&drive.root_path);
    let mut passed = 0;
    let mut failed = Vec::new();

    for cs in &entry.checksums {
        let file_path = if cs.relative_path.is_empty() {
            archive_base.clone()
        } else {
            archive_base.join(drive_name(&cs.relative_path))
        };

        if !file_path.exists() {
            failed.push(VerifyFailure {
                relative_path: cs.relative_path.clone(),
                expected: cs.hash.clone(),
                actual: "<missing>".to_string(),
            });
            continue;
        }

        let actual_hash = checksum::hash_file(&file_path)?;
        if let Some(p) = progress {
            p.advance(cs.size_bytes);
        }
        if actual_hash == cs.hash {
            passed += 1;
        } else {
            failed.push(VerifyFailure {
                relative_path: cs.relative_path.clone(),
                expected: cs.hash.clone(),
                actual: actual_hash,
            });
        }
    }

    Ok(VerifyResult {
        original_path: entry.original_path.clone(),
        total_files: entry.checksums.len(),
        passed,
        failed,
    })
}

/// Verify all entries in the manifest.
pub fn verify_all(
    drive: &DriveInfo,
    progress: Option<&dyn Progress>,
) -> TuckResult<Vec<VerifyResult>> {
    let manifest = Manifest::load(&drive.root_path)?;

    if let Some(p) = progress {
        let total: u64 = manifest.entries.iter().map(|e| e.size_bytes).sum();
        p.start_phase("Verifying checksums", total);
    }

    let mut results = Vec::new();
    for entry in &manifest.entries {
        results.push(verify_entry(entry, drive, progress)?);
    }

    if let Some(p) = progress {
        p.finish_phase();
    }

    Ok(results)
}

/// Files of one item that are no longer what was copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damaged {
    pub original_path: std::path::PathBuf,
    /// Relative to the item. Empty for the item itself.
    pub files: Vec<String>,
}

/// Reads everything on the drive again and compares it with what was copied.
/// Keeps going after a bad file. Items whose copy is gone altogether are left
/// out, because the list already shows those. Changes no files.
pub fn recheck(drive: &DriveInfo, progress: Option<&dyn Progress>) -> TuckResult<Vec<Damaged>> {
    let root = &drive.root_path;
    let manifest = Manifest::load(root)?;
    let present: Vec<&ArchiveEntry> =
        manifest.entries.iter().filter(|e| e.path_on(root).symlink_metadata().is_ok()).collect();
    let mut checks: Vec<(usize, std::path::PathBuf, &FileChecksum)> = Vec::new();
    for (i, entry) in present.iter().enumerate() {
        let base = entry.path_on(root);
        for cs in &entry.checksums {
            let path = if cs.relative_path.is_empty() { base.clone() } else { base.join(drive_name(&cs.relative_path)) };
            checks.push((i, path, cs));
        }
    }
    if let Some(p) = progress {
        p.start_phase("Checking the drive", checks.iter().map(|(_, _, cs)| cs.size_bytes).sum());
    }
    let name = |(_, path, _): &(usize, std::path::PathBuf, &FileChecksum)| {
        path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    };
    let fine = run_parallel(&checks, progress, name, |(_, path, cs), report| match hash_uncached(path, report) {
        Ok(hash) => Ok(hash == cs.hash),
        Err(TuckError::Cancelled) => Err(TuckError::Cancelled),
        Err(_) => Ok(false),
    })?;
    if let Some(p) = progress {
        p.finish_phase();
    }
    // Unplugged halfway: that says nothing about the files.
    if !Manifest::path_on_drive(root).exists() {
        return Err(TuckError::DriveNotConnected(drive.name.clone()));
    }

    let mut damaged: Vec<Damaged> = Vec::new();
    for ((i, _, cs), _) in checks.iter().zip(fine).filter(|(_, fine)| !fine) {
        let original_path = &present[*i].original_path;
        match damaged.last_mut() {
            Some(last) if last.original_path == *original_path => last.files.push(cs.relative_path.clone()),
            _ => damaged.push(Damaged { original_path: original_path.clone(), files: vec![cs.relative_path.clone()] }),
        }
    }
    let mut manifest = Manifest::load(root)?;
    manifest.checked_at = damaged.is_empty().then(chrono::Utc::now);
    manifest.save(root)?;
    Ok(damaged)
}

/// Check the status of a path: is it archived on the given drive?
pub fn check_status(path: &Path, drive: &DriveInfo) -> TuckResult<Option<ArchiveEntry>> {
    let original_path = if path.exists() {
        path.canonicalize().map_err(|_| TuckError::PathNotFound(path.to_path_buf()))?
    } else if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| TuckError::Io {
                source: e,
                path: path.to_path_buf(),
            })?
            .join(path)
    };

    let manifest = Manifest::load(&drive.root_path)?;
    Ok(manifest.find_entry(&original_path).cloned())
}
