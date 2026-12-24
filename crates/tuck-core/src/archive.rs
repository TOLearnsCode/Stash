use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::copy;
use crate::drive::{self, archive_path_on_drive, drive_name, DriveInfo};
use crate::error::{IoContext, TuckError, TuckResult};
use crate::manifest::{ArchiveEntry, FileChecksum, Manifest};
use crate::pending::{PendingKind, PendingOperation};
use crate::progress::Progress;
use crate::protect;
use crate::transfer::{self, Inventory, Names};

/// Information about a planned add operation.
#[derive(Debug)]
pub struct AddPlan {
    pub original_path: PathBuf,
    pub archive_path: PathBuf,
    pub drive_name: String,
    pub drive_root: PathBuf,
    pub is_directory: bool,
    pub size_bytes: u64,
    /// Folders inside it to leave behind, relative to it. They are not copied,
    /// and go for good if the original is deleted.
    pub left_out: Vec<String>,
}

impl AddPlan {
    /// Leave rebuildable folders behind. Only call this when the person said so.
    pub fn leave_out_rebuildable(&mut self) {
        for found in crate::rebuild::find(&self.original_path) {
            self.size_bytes = self.size_bytes.saturating_sub(found.size_bytes);
            self.left_out.push(found.relative_path);
        }
    }
}

/// Plan an add operation: validate paths, compute sizes, check for conflicts.
/// If `force` is true, allow replacing an existing archive entry.
pub fn plan_add(path: &Path, drive: &DriveInfo, force: bool) -> TuckResult<AddPlan> {
    plan_add_to(path, drive, force, None)
}

/// Like `plan_add`, but into a folder on the drive, such as "Uni" or
/// "Images/Login page", instead of mirroring the original path.
pub fn plan_add_to(path: &Path, drive: &DriveInfo, force: bool, folder: Option<&str>) -> TuckResult<AddPlan> {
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

    let archive_path = match folder {
        None => archive_path_on_drive(&drive.root_path, &original_path),
        Some(folder) => {
            check_folder_name(folder)?;
            let name = original_path.file_name().unwrap_or_default().to_string_lossy();
            drive.root_path.join(drive_name(folder)).join(drive_name(&name))
        }
    };

    // A record whose files are gone (deleted in Finder, say) protects nothing,
    // so it doesn't block a new copy. execute_batch replaces it.
    if let Some(entry) = Manifest::load(&drive.root_path)?.find_entry(&original_path) {
        if exists(&entry.path_on(&drive.root_path)) && !force {
            return Err(TuckError::AlreadyExists(original_path));
        }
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
        left_out: Vec::new(),
    })
}

/// Something is there, even if it is a broken link or can't be read.
pub(crate) fn exists(path: &Path) -> bool {
    !matches!(path.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
}

fn check_folder_name(folder: &str) -> TuckResult<()> {
    let ok = !folder.is_empty()
        && folder.split('/').all(|part| !part.trim().is_empty() && !part.starts_with('.') && !part.contains(['\\', ':']));
    if ok {
        Ok(())
    } else {
        Err(TuckError::Other(format!("\"{folder}\" can't be used as a folder name.")))
    }
}

/// `path`, or "name 2.ext" and so on if that is taken. What is already on the
/// drive may be the person's own, so it is never replaced.
pub(crate) fn free_path(path: &Path, taken: &HashSet<String>) -> PathBuf {
    let is_free = |p: &Path| !exists(p) && !taken.contains(&p.to_string_lossy().to_lowercase());
    if is_free(path) {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} {n}{ext}")))
        .find(|p| is_free(p))
        .expect("some number is free")
}

/// Execute an add: copy files to drive, verify checksums, update manifest.
/// Returns the checksums of the archived files.
pub fn execute_add(
    plan: &AddPlan,
    progress: Option<&dyn Progress>,
) -> TuckResult<Vec<FileChecksum>> {
    Ok(execute_batch(std::slice::from_ref(plan), progress)?.remove(0).checksums)
}

/// Copy several items as one operation. Either all of them end up checked and
/// recorded, or none do and the partial copies are removed. Originals are
/// never touched here.
pub fn execute_batch(
    plans: &[AddPlan],
    progress: Option<&dyn Progress>,
) -> TuckResult<Vec<ArchiveEntry>> {
    let Some(first) = plans.first() else { return Ok(Vec::new()) };
    let root = &first.drive_root;
    for (i, plan) in plans.iter().enumerate() {
        if plans.iter().enumerate().any(|(j, other)| i != j && plan.original_path.starts_with(&other.original_path)) {
            return Err(TuckError::Other(format!("{} was added twice.", plan.original_path.display())));
        }
    }
    // Ensure root directory exists (needed when using --prefix)
    std::fs::create_dir_all(root).io_context(root)?;
    drive::check_space(root, plans.iter().map(|p| p.size_bytes).sum())?;

    // Remove older copies that are being replaced
    let mut manifest = Manifest::load(root)?;
    for plan in plans {
        if let Ok(old) = manifest.remove_entry(&plan.original_path) {
            manifest.save(root)?;
            if exists(&old.path_on(root)) {
                copy::remove_path(&old.path_on(root))?;
            }
        }
    }

    let mut taken = HashSet::new();
    let targets: Vec<PathBuf> = plans
        .iter()
        .map(|plan| {
            let path = free_path(&plan.archive_path, &taken);
            taken.insert(path.to_string_lossy().to_lowercase());
            path
        })
        .collect();

    // Write pending marker before starting
    let pending = PendingOperation {
        kind: PendingKind::Add,
        original_path: first.original_path.clone(),
        archive_path: targets[0].clone(),
        more_archive_paths: targets[1..].to_vec(),
        started_at: Utc::now(),
    };
    PendingOperation::write(root, &pending)?;

    let result = copy_and_record(plans, &targets, progress);
    if result.is_err() {
        // Only partial copies are removed: `targets` were all free above. If
        // the drive is gone, the marker stays and is dealt with next time.
        let _ = PendingOperation::cleanup(root, &pending);
    }
    result
}

fn copy_and_record(
    plans: &[AddPlan],
    targets: &[PathBuf],
    progress: Option<&dyn Progress>,
) -> TuckResult<Vec<ArchiveEntry>> {
    let root = &plans[0].drive_root;
    let total: u64 = plans.iter().map(|p| p.size_bytes).sum();

    // Step 1: List the sources. Anything that can't be carried over is an
    // error here, before a single file is touched.
    let inventories: Vec<Inventory> =
        plans.iter().map(|p| transfer::inventory_without(&p.original_path, &p.left_out)).collect::<TuckResult<_>>()?;

    // Step 2: Copy, hashing each file as it is read
    if let Some(p) = progress {
        p.start_phase("Copying to drive", total);
    }
    let mut jobs = Vec::new();
    for ((plan, target), inv) in plans.iter().zip(targets).zip(&inventories) {
        transfer::create_dirs(target, inv, Names::Drive)?;
        jobs.extend(transfer::copy_jobs(&plan.original_path, target, &inv.files, (Names::Mac, Names::Drive)));
    }
    let mut copied = transfer::copy_files(&jobs, progress)?;
    for (target, inv) in targets.iter().zip(&inventories) {
        // The manifest is what restore uses for symlinks. Real ones on the
        // drive are a convenience, and not every drive format supports them.
        let _ = transfer::create_symlinks(target, &inv.symlinks, Names::Drive);
        transfer::set_dir_times(target, inv, Names::Drive)?;
    }
    transfer::flush_drive(root, &jobs)?;
    if let Some(p) = progress {
        p.finish_phase();
    }

    // Step 3: Read the copies back from the drive and compare
    if let Some(p) = progress {
        p.start_phase("Verifying copy", total);
    }
    let checks: Vec<(PathBuf, &FileChecksum)> = jobs.iter().map(|j| j.dst.clone()).zip(&copied).collect();
    transfer::verify_paths(&checks, progress)?;
    if let Some(p) = progress {
        p.finish_phase();
    }

    // Step 4: If anything was saved, added or removed meanwhile, the copy is
    // already out of date and the original must not be deleted.
    for (plan, inv) in plans.iter().zip(&inventories) {
        if !transfer::inventory_without(&plan.original_path, &plan.left_out)?.same_contents(inv) {
            return Err(TuckError::Other(format!(
                "{} changed while it was being copied. Nothing was deleted. Close any apps using it and try again.",
                plan.original_path.display()
            )));
        }
    }
    if progress.is_some_and(|p| p.cancelled()) {
        return Err(TuckError::Cancelled);
    }

    // Step 5: Record everything in the manifest
    let mut manifest = Manifest::load(root)?;
    let mut entries = Vec::new();
    for ((plan, target), inv) in plans.iter().zip(targets).zip(inventories) {
        let rest = copied.split_off(inv.files.len());
        let entry = ArchiveEntry {
            original_path: plan.original_path.clone(),
            is_directory: plan.is_directory,
            archived_at: Utc::now(),
            size_bytes: plan.size_bytes,
            checksums: std::mem::replace(&mut copied, rest),
            drive_name: plan.drive_name.clone(),
            symlinks: inv.symlinks,
            left_out: plan.left_out.clone(),
            moving_to: None,
            location: target.strip_prefix(root).ok().map(|p| p.to_string_lossy().into_owned()),
        };
        manifest.add_entry(entry.clone())?;
        entries.push(entry);
    }
    manifest.save(root)?;

    // Clear pending marker: operation completed successfully
    PendingOperation::clear(root)?;
    Ok(entries)
}

/// Drop the record of an item whose copy on the drive is gone, for example
/// because it was deleted in Finder. Refuses if the copy is still there.
pub fn forget_missing(original_path: &Path, drive: &DriveInfo) -> TuckResult<()> {
    let mut manifest = Manifest::load(&drive.root_path)?;
    let entry = manifest.retire_entry(original_path, false)?;
    let path = entry.path_on(&drive.root_path);
    if exists(&path) {
        return Err(TuckError::AlreadyExists(path));
    }
    manifest.save(&drive.root_path)
}

/// Check whether a path that is already on the drive is still identical to its
/// copy there, reading both in full. True means the original can be deleted
/// without losing anything, for example after an earlier "keep originals" copy.
pub fn matches_archive(
    path: &Path,
    drive: &DriveInfo,
    progress: Option<&dyn Progress>,
) -> TuckResult<bool> {
    matches_archive_except(path, drive, false, progress)
}

/// With `ignore_left_out`, folders that were left out of the copy don't count
/// as a difference. Only for when the person agreed to lose those.
pub fn matches_archive_except(
    path: &Path,
    drive: &DriveInfo,
    ignore_left_out: bool,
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
    let left_out: &[String] = if ignore_left_out { &entry.left_out } else { &[] };
    let inv = transfer::inventory_without(&original, left_out)?;
    let mut now: Vec<(&str, u64)> = inv.files.iter().map(|f| (f.rel.as_str(), f.size)).collect();
    let mut then: Vec<(&str, u64)> =
        entry.checksums.iter().map(|c| (c.relative_path.as_str(), c.size_bytes)).collect();
    now.sort_unstable();
    then.sort_unstable();
    if now != then || inv.symlinks != entry.symlinks {
        return Ok(false);
    }

    let archive_path = entry.path_on(&drive.root_path);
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
    Ok(transfer::inventory_without(&original, left_out)?.same_contents(&inv))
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
