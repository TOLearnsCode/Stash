use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use filetime::FileTime;

use crate::copy;
use crate::drive::{self, drive_name, DriveInfo};
use crate::error::{IoContext, TuckError, TuckResult};
use crate::manifest::{ArchiveEntry, Manifest};
use crate::pending::{PendingKind, PendingOperation};
use crate::progress::Progress;
use crate::transfer::{self, FileItem, Inventory, Names};

/// Information about a planned restore operation.
#[derive(Debug)]
pub struct RestorePlan {
    pub original_path: PathBuf,
    pub archive_path: PathBuf,
    pub drive_root: PathBuf,
    pub entry: ArchiveEntry,
    pub local_exists: bool,
}

/// Plan a restore: find the entry in the manifest, validate paths.
pub fn plan_restore(path: &Path, drive: &DriveInfo) -> TuckResult<RestorePlan> {
    // Try to canonicalize, but if the local path doesn't exist that's expected
    let original_path = if path.exists() {
        path.canonicalize()
            .map_err(|_| TuckError::PathNotFound(path.to_path_buf()))?
    } else {
        // For paths that don't exist locally, use the absolute path as-is
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| TuckError::Io {
                    source: e,
                    path: path.to_path_buf(),
                })?
                .join(path)
        }
    };

    let manifest = Manifest::load(&drive.root_path)?;
    let entry = manifest
        .find_entry(&original_path)
        .ok_or_else(|| TuckError::NotArchived(original_path.clone()))?
        .clone();

    let archive_path = entry.path_on(&drive.root_path);

    if !archive_path.exists() {
        return Err(TuckError::PathNotFound(archive_path));
    }

    let local_exists = original_path.exists();

    // Check that the local filesystem has enough free space.
    // Use the nearest existing ancestor since the target may not exist yet.
    let space_check_path = if local_exists {
        original_path.clone()
    } else {
        original_path
            .ancestors()
            .find(|p| p.exists())
            .unwrap_or(Path::new("/"))
            .to_path_buf()
    };
    drive::check_space(&space_check_path, entry.size_bytes)?;

    Ok(RestorePlan {
        original_path,
        archive_path,
        drive_root: drive.root_path.clone(),
        entry,
        local_exists,
    })
}

/// Files macOS adds by itself on drives that can't hold Mac metadata.
fn is_drive_litter(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.starts_with("._") || name == ".DS_Store"
}

/// Hidden sibling the files are restored into until they are verified.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}{suffix}"))
}

/// Execute a restore: copy back next to the original location, verify, swap
/// into place, then update the manifest and (optionally) remove the archive.
///
/// If something already exists at the original location it is not overwritten:
/// it is renamed to `<name>.before-restore-<time>`.
pub fn execute_restore(
    plan: &RestorePlan,
    keep_archive: bool,
    progress: Option<&dyn Progress>,
) -> TuckResult<()> {
    // Use the entry on the drive, not the one in the plan: plans that came
    // through the app bridge don't carry symlinks.
    let entry = Manifest::load(&plan.drive_root)?
        .find_entry(&plan.original_path)
        .ok_or_else(|| TuckError::NotArchived(plan.original_path.clone()))?
        .clone();
    let staging = sibling(&plan.original_path, ".tuck-partial");
    if staging.symlink_metadata().is_ok() {
        return Err(TuckError::AlreadyExists(staging));
    }

    // Step 1: Work out what to copy. Files are listed from the manifest; files
    // someone added to the archive folder since are carried back too, because
    // the archive copy may be deleted below.
    let on_drive = transfer::inventory(&plan.archive_path)?;
    let known: HashSet<String> = entry.checksums.iter().map(|c| drive_name(&c.relative_path)).collect();
    let mtimes: HashMap<String, FileTime> =
        on_drive.files.iter().map(|f| (drive_name(&f.rel), f.mtime)).collect();
    let mut listed = Vec::with_capacity(entry.checksums.len());
    for cs in &entry.checksums {
        let mtime = match mtimes.get(&drive_name(&cs.relative_path)) {
            Some(t) => *t,
            None => {
                let path = plan.archive_path.join(drive_name(&cs.relative_path));
                FileTime::from_last_modification_time(&fs::metadata(&path).io_context(&path)?)
            }
        };
        listed.push(FileItem { rel: cs.relative_path.clone(), size: cs.size_bytes, mtime });
    }
    let extras: Vec<FileItem> = on_drive
        .files
        .iter()
        .filter(|f| !known.contains(&drive_name(&f.rel)) && !is_drive_litter(&f.rel))
        .cloned()
        .collect();

    // The pending marker names the staging path, so cleaning up after an
    // interruption can never remove files that were already on the Mac.
    let pending = PendingOperation {
        kind: PendingKind::Restore,
        original_path: staging.clone(),
        archive_path: plan.archive_path.clone(),
        more_archive_paths: Vec::new(),
        started_at: Utc::now(),
    };
    PendingOperation::write(&plan.drive_root, &pending)?;

    let copied = copy_back(plan, &entry, &staging, &on_drive, &listed, &extras, progress);
    if let Err(e) = copied {
        // Nothing but the staging copy exists yet, so that is all this removes.
        let _ = PendingOperation::cleanup(&plan.drive_root, &pending);
        return Err(e);
    }

    // Step 4: Swap into place, keeping whatever was there
    if plan.original_path.symlink_metadata().is_ok() {
        let aside = sibling(
            &plan.original_path,
            &format!(".before-restore-{}", Utc::now().format("%Y%m%d-%H%M%S")),
        );
        fs::rename(&plan.original_path, &aside).io_context(&aside)?;
    }
    fs::rename(&staging, &plan.original_path).io_context(&plan.original_path)?;

    // Step 5: Update manifest, then remove the archive copy unless asked not to
    let mut manifest = Manifest::load(&plan.drive_root)?;
    manifest.retire_entry(&plan.original_path, true)?;
    manifest.save(&plan.drive_root)?;
    if !keep_archive {
        if let Some(p) = progress {
            p.start_phase("Removing archive copy", 0);
        }
        let removed = copy::remove_path(&plan.archive_path);
        if let Some(p) = progress {
            p.finish_phase();
        }
        if let Err(e) = removed {
            PendingOperation::clear(&plan.drive_root)?;
            return Err(TuckError::Other(format!(
                "Your files are back and checked, but the copy on the drive couldn't be fully removed. You can delete it yourself. ({e})"
            )));
        }
    }

    // Clear pending marker — operation completed successfully
    PendingOperation::clear(&plan.drive_root)?;

    Ok(())
}

/// Copy everything to the staging path and check it.
fn copy_back(
    plan: &RestorePlan,
    entry: &ArchiveEntry,
    staging: &Path,
    on_drive: &Inventory,
    listed: &[FileItem],
    extras: &[FileItem],
    progress: Option<&dyn Progress>,
) -> TuckResult<()> {
    let listed_jobs = transfer::copy_jobs(&plan.archive_path, staging, listed, (Names::Drive, Names::Mac));
    let extra_jobs = transfer::copy_jobs(&plan.archive_path, staging, extras, (Names::Mac, Names::Mac));
    // Step 2: Copy back. The hash of what was read must match the manifest,
    // which catches files that went bad on the drive.
    if let Some(p) = progress {
        p.start_phase("Restoring files", entry.size_bytes);
    }
    if entry.is_directory {
        // From the manifest first, so folders keep their original spelling.
        fs::create_dir_all(staging).io_context(staging)?;
        for file in listed {
            if let Some(parent) = staging.join(&file.rel).parent() {
                fs::create_dir_all(parent).io_context(parent)?;
            }
        }
    }
    transfer::create_dirs(staging, on_drive, Names::Mac)?;
    let read = transfer::copy_files(&listed_jobs, progress)?;
    for (cs, got) in entry.checksums.iter().zip(&read) {
        if cs.hash != got.hash {
            return Err(TuckError::ChecksumMismatch {
                path: plan.archive_path.join(&cs.relative_path),
                expected: cs.hash.clone(),
                actual: got.hash.clone(),
            });
        }
    }
    let extra_sums = transfer::copy_files(&extra_jobs, progress)?;
    // Links in the manifest, plus any added on the drive since.
    transfer::create_symlinks(staging, &on_drive.symlinks, Names::Mac)?;
    transfer::create_symlinks(staging, &entry.symlinks, Names::Mac)?;
    transfer::set_dir_times(staging, on_drive, Names::Mac)?;
    transfer::flush_drive(staging, &listed_jobs)?;
    transfer::flush_drive(staging, &extra_jobs)?;
    if let Some(p) = progress {
        p.finish_phase();
    }

    // Step 3: Verify the restored files before the archive can be removed
    if let Some(p) = progress {
        p.start_phase("Verifying restored files", entry.size_bytes);
    }
    transfer::verify_files(staging, &read, Names::Mac, progress)?;
    transfer::verify_files(staging, &extra_sums, Names::Mac, progress)?;
    if let Some(p) = progress {
        p.finish_phase();
    }

    transfer::set_modes(staging, &entry.checksums)?;
    if progress.is_some_and(|p| p.cancelled()) {
        return Err(TuckError::Cancelled);
    }
    Ok(())
}
