use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::copy;
use crate::drive::{self, archive_path_on_drive, DriveInfo};
use crate::error::{IoContext, TuckError, TuckResult};
use crate::manifest::{ArchiveEntry, FileChecksum, Manifest};
use crate::pending::{PendingKind, PendingOperation};
use crate::progress::Progress;
use crate::protect;
use crate::transfer::{self, Names};

/// Information about a planned add operation.
#[derive(Debug)]
pub struct AddPlan {
    pub original_path: PathBuf,
    pub archive_path: PathBuf,
    pub drive_name: String,
    pub drive_root: PathBuf,
    pub is_directory: bool,
    pub size_bytes: u64,
}

/// Plan an add operation: validate paths, compute sizes, check for conflicts.
/// If `force` is true, allow replacing an existing archive entry.
pub fn plan_add(path: &Path, drive: &DriveInfo, force: bool) -> TuckResult<AddPlan> {
    // Canonicalize the source path
    let original_path = path
        .canonicalize()
        .map_err(|_| TuckError::PathNotFound(path.to_path_buf()))?;

    if !original_path.exists() {
        return Err(TuckError::PathNotFound(original_path));
    }

    if let Some(reason) = protect::protected_reason(&original_path, dirs::home_dir().as_deref()) {
        return Err(TuckError::Protected { path: original_path, reason });
    }
    if let Ok(mount) = drive.mount_path.canonicalize() {
        if original_path.starts_with(&mount) || mount.starts_with(&original_path) {
            return Err(TuckError::Protected {
                path: original_path,
                reason: "it is already on that drive, or contains it".to_string(),
            });
        }
    }

    let archive_path = archive_path_on_drive(&drive.root_path, &original_path);

    // Check if already archived in manifest
    let manifest = Manifest::load(&drive.root_path)?;
    // A record whose files are gone (deleted in Finder, say) protects nothing,
    // so it doesn't block a new copy. execute_add replaces it.
    let copy_exists = !matches!(
        archive_path.symlink_metadata(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    );
    if manifest.find_entry(&original_path).is_some() && copy_exists && !force {
        return Err(TuckError::AlreadyExists(original_path));
    }

    let is_directory = original_path.is_dir();
    let size_bytes = copy::path_size(&original_path)?;

    // Check that the drive has enough free space
    drive::check_space(&drive.mount_path, size_bytes)?;

    Ok(AddPlan {
        original_path,
        archive_path,
        drive_name: drive.name.clone(),
        drive_root: drive.root_path.clone(),
        is_directory,
        size_bytes,
    })
}

/// Execute an add: copy files to drive, verify checksums, update manifest.
/// Returns the checksums of the archived files.
pub fn execute_add(
    plan: &AddPlan,
    progress: Option<&dyn Progress>,
) -> TuckResult<Vec<FileChecksum>> {
    // Ensure root directory exists (needed when using --prefix)
    std::fs::create_dir_all(&plan.drive_root).io_context(&plan.drive_root)?;

    // Remove existing archive if replacing
    if plan.archive_path.exists() {
        copy::remove_path(&plan.archive_path)?;
    }
    // Remove existing manifest entry if replacing
    let mut manifest = Manifest::load(&plan.drive_root)?;
    if manifest.find_entry(&plan.original_path).is_some() {
        manifest.remove_entry(&plan.original_path)?;
        manifest.save(&plan.drive_root)?;
    }

    // Write pending marker before starting
    let pending = PendingOperation {
        kind: PendingKind::Add,
        original_path: plan.original_path.clone(),
        archive_path: plan.archive_path.clone(),
        started_at: Utc::now(),
    };
    PendingOperation::write(&plan.drive_root, &pending)?;

    // Step 1: List the source. Anything that can't be carried over is an error
    // here, before a single file is touched.
    let inv = transfer::inventory(&plan.original_path)?;

    // Step 2: Copy, hashing each file as it is read
    if let Some(p) = progress {
        p.start_phase("Copying to drive", plan.size_bytes);
    }
    transfer::create_dirs(&plan.archive_path, &inv, Names::Drive)?;
    let checksums =
        transfer::copy_files(&plan.original_path, &plan.archive_path, &inv.files, (Names::Mac, Names::Drive), progress)?;
    // The manifest is what restore uses for symlinks. Real ones on the drive
    // are a convenience, and not every drive format supports them.
    let _ = transfer::create_symlinks(&plan.archive_path, &inv.symlinks, Names::Drive);
    transfer::set_dir_times(&plan.archive_path, &inv, Names::Drive)?;
    transfer::flush_drive(&plan.archive_path, &inv.files, Names::Drive)?;
    if let Some(p) = progress {
        p.finish_phase();
    }

    // Step 3: Read the copy back from the drive and compare
    if let Some(p) = progress {
        p.start_phase("Verifying copy", plan.size_bytes);
    }
    transfer::verify_files(&plan.archive_path, &checksums, Names::Drive, progress)?;
    if let Some(p) = progress {
        p.finish_phase();
    }

    // Step 4: If anything was saved, added or removed meanwhile, the copy is
    // already out of date and the original must not be deleted.
    if transfer::inventory(&plan.original_path)? != inv {
        return Err(TuckError::Other(format!(
            "{} changed while it was being copied. Nothing was deleted. Close any apps using it and try again.",
            plan.original_path.display()
        )));
    }

    // Step 5: Update manifest with destination checksums
    let entry = ArchiveEntry {
        original_path: plan.original_path.clone(),
        is_directory: plan.is_directory,
        archived_at: Utc::now(),
        size_bytes: plan.size_bytes,
        checksums: checksums.clone(),
        drive_name: plan.drive_name.clone(),
        symlinks: inv.symlinks,
    };

    let mut manifest = Manifest::load(&plan.drive_root)?;
    manifest.add_entry(entry)?;
    manifest.save(&plan.drive_root)?;

    // Clear pending marker — operation completed successfully
    PendingOperation::clear(&plan.drive_root)?;

    Ok(checksums)
}

/// Check whether a path that is already on the drive is still identical to its
/// copy there, reading both in full. True means the original can be deleted
/// without losing anything, for example after an earlier "keep originals" copy.
pub fn matches_archive(
    path: &Path,
    drive: &DriveInfo,
    progress: Option<&dyn Progress>,
) -> TuckResult<bool> {
    let original = path
        .canonicalize()
        .map_err(|_| TuckError::PathNotFound(path.to_path_buf()))?;
    let entry = Manifest::load(&drive.root_path)?
        .find_entry(&original)
        .ok_or_else(|| TuckError::NotArchived(original.clone()))?
        .clone();

    // Same files, sizes and links as when it was copied? Old manifests left
    // some files out; those count as different, which only means "don't delete".
    let inv = transfer::inventory(&original)?;
    let mut now: Vec<(&str, u64)> = inv.files.iter().map(|f| (f.rel.as_str(), f.size)).collect();
    let mut then: Vec<(&str, u64)> =
        entry.checksums.iter().map(|c| (c.relative_path.as_str(), c.size_bytes)).collect();
    now.sort_unstable();
    then.sort_unstable();
    if now != then || inv.symlinks != entry.symlinks {
        return Ok(false);
    }

    let archive_path = archive_path_on_drive(&drive.root_path, &original);
    for (phase, root, names) in [
        ("Checking the original", &original, Names::Mac),
        ("Checking the copy", &archive_path, Names::Drive),
    ] {
        if let Some(p) = progress {
            p.start_phase(phase, entry.size_bytes);
        }
        let result = transfer::verify_files(root, &entry.checksums, names, progress);
        if let Some(p) = progress {
            p.finish_phase();
        }
        match result {
            Ok(()) => {}
            Err(TuckError::ChecksumMismatch { .. }) => return Ok(false),
            Err(TuckError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                return Ok(false)
            }
            Err(e) => return Err(e),
        }
    }
    // Nothing may have changed while it was being checked.
    Ok(transfer::inventory(&original)? == inv)
}

/// Delete the local copy of an archived path.
pub fn delete_local(original_path: &Path) -> TuckResult<()> {
    copy::remove_path(original_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn fake_drive(tmp: &TempDir) -> DriveInfo {
        DriveInfo {
            name: "TestDrive".to_string(),
            mount_path: tmp.path().to_path_buf(),
            root_path: tmp.path().to_path_buf(),
        }
    }

    #[test]
    fn test_plan_add_already_exists_without_force() {
        let drive_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        let file = source_dir.path().join("test.txt");
        fs::write(&file, "hello").unwrap();

        let drive = fake_drive(&drive_dir);

        // First add succeeds
        let plan = plan_add(&file, &drive, false).unwrap();
        execute_add(&plan, None).unwrap();

        // Second add without force fails
        let err = plan_add(&file, &drive, false).unwrap_err();
        assert!(matches!(err, TuckError::AlreadyExists(_)));
    }

    #[test]
    fn test_plan_add_already_exists_with_force() {
        let drive_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        let file = source_dir.path().join("test.txt");
        fs::write(&file, "hello").unwrap();

        let drive = fake_drive(&drive_dir);

        // First add
        let plan = plan_add(&file, &drive, false).unwrap();
        execute_add(&plan, None).unwrap();

        // Second add with force succeeds
        let plan = plan_add(&file, &drive, true).unwrap();
        assert!(plan.original_path.exists());
    }

    #[test]
    fn test_force_add_replaces_archive_content() {
        let drive_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        let file = source_dir.path().join("test.txt");
        fs::write(&file, "version 1").unwrap();

        let drive = fake_drive(&drive_dir);

        // First add
        let plan = plan_add(&file, &drive, false).unwrap();
        let checksums1 = execute_add(&plan, None).unwrap();

        // Modify local file
        fs::write(&file, "version 2").unwrap();

        // Force add replaces archive
        let plan = plan_add(&file, &drive, true).unwrap();
        let checksums2 = execute_add(&plan, None).unwrap();

        // Checksums should differ
        assert_ne!(checksums1[0].hash, checksums2[0].hash);

        // Manifest should have exactly one entry
        let manifest = Manifest::load(&drive.root_path).unwrap();
        assert_eq!(manifest.entries.len(), 1);

        // Archived file should have new content
        let archived = fs::read_to_string(&plan.archive_path).unwrap();
        assert_eq!(archived, "version 2");
    }
}
