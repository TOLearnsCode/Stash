use std::path::Path;

use tuck_core::archive;
use tuck_core::drive;
use tuck_core::manifest::Manifest;
use tuck_core::pending::PendingOperation;
use tuck_core::progress::Progress;
use tuck_core::restore;

use crate::error::FfiTuckError;
use crate::progress::{FfiProgress, ProgressBridge};
use crate::types::{FfiAddPlan, FfiArchiveEntry, FfiDriveInfo, FfiPendingOperation, FfiDuplicates, FfiRebuildable, FfiScan, FfiSortItem};

#[uniffi::export]
pub fn list_drives() -> Result<Vec<FfiDriveInfo>, FfiTuckError> {
    drive::list_drives()
        .map(|v| v.into_iter().map(Into::into).collect())
        .map_err(Into::into)
}

#[uniffi::export]
pub fn resolve_drive(
    name: Option<String>,
    prefix: Option<String>,
) -> Result<FfiDriveInfo, FfiTuckError> {
    drive::resolve_drive(name.as_deref(), prefix.as_deref())
        .map(Into::into)
        .map_err(Into::into)
}

/// `folder` is a folder on the drive, or None to mirror the original path.
#[uniffi::export]
pub fn plan_add(path: String, drive: FfiDriveInfo, folder: Option<String>, leave_out: bool) -> Result<FfiAddPlan, FfiTuckError> {
    let mut plan = archive::plan_add_to(Path::new(&path), &drive.into(), false, folder.as_deref())?;
    if leave_out {
        plan.leave_out_rebuildable();
    }
    Ok(plan.into())
}

/// Finds what is using space. Only looks. `root` is the home folder if None.
#[uniffi::export]
pub fn scan_for_space(root: Option<String>, older_than_days: u64, min_size: u64, progress: Option<Box<dyn FfiProgress>>) -> Result<FfiScan, FfiTuckError> {
    let home = std::env::var_os("HOME").and_then(|h| Path::new(&h).canonicalize().ok());
    let root = root
        .map(std::path::PathBuf::from)
        .or_else(|| home.clone())
        .ok_or_else(|| FfiTuckError::from(tuck_core::error::TuckError::Other("Can't find your home folder.".into())))?;
    let bridge = progress.map(ProgressBridge::new);
    let progress_ref: Option<&dyn Progress> = bridge.as_ref().map(|b| b as &dyn Progress);
    let report = tuck_core::scan::scan(&tuck_core::scan::ScanOptions { root, home, older_than_days, min_size }, progress_ref)?;
    let list = |items: Vec<tuck_core::scan::Item>| items.into_iter().map(Into::into).collect();
    Ok(FfiScan {
        old: list(report.old),
        rebuildable: list(report.rebuildable),
        check: list(report.check),
        duplicates: report
            .duplicates
            .into_iter()
            .map(|g| FfiDuplicates {
                size_bytes: g.size,
                paths: g.paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            })
            .collect(),
        unreadable: report.unreadable as u64,
    })
}

/// Folders inside it that a tool can make again, such as node_modules.
#[uniffi::export]
pub fn find_rebuildable(path: String) -> Vec<FfiRebuildable> {
    tuck_core::rebuild::find(Path::new(&path))
        .into_iter()
        .map(|r| FfiRebuildable {
            relative_path: r.relative_path,
            name: r.name,
            files: r.files,
            size_bytes: r.size_bytes,
            to_download: r.to_download,
            how: r.how.to_string(),
        })
        .collect()
}

/// Files that are only in iCloud, apart from those in the `left_out` folders.
#[uniffi::export]
pub fn files_to_download(path: String, left_out: Vec<String>) -> Vec<String> {
    tuck_core::copy::files_to_download(Path::new(&path), &left_out)
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

/// Copies all of them or none. Originals are not touched.
#[uniffi::export]
pub fn execute_batch(plans: Vec<FfiAddPlan>, progress: Option<Box<dyn FfiProgress>>) -> Result<(), FfiTuckError> {
    let plans: Vec<archive::AddPlan> = plans.into_iter().map(Into::into).collect();
    let bridge = progress.map(ProgressBridge::new);
    let progress_ref: Option<&dyn Progress> = bridge.as_ref().map(|b| b as &dyn Progress);
    archive::execute_batch(&plans, progress_ref).map(|_| ()).map_err(Into::into)
}

/// The folder for each item, in order. None for folders, which are never sorted.
#[uniffi::export]
pub fn sort_items(items: Vec<FfiSortItem>) -> Vec<Option<String>> {
    let items: Vec<(String, bool)> = items.into_iter().map(|i| (i.name, i.is_directory)).collect();
    tuck_core::sort::sort_items(&items)
}

#[uniffi::export]
pub fn path_size(path: String) -> Result<u64, FfiTuckError> {
    tuck_core::copy::path_size(Path::new(&path)).map_err(Into::into)
}

/// Bytes that have to be downloaded from iCloud before they can be copied.
#[uniffi::export]
pub fn size_to_download(path: String) -> u64 {
    tuck_core::copy::size_to_download(Path::new(&path))
}

/// Best guess at whether deleting this also deletes it from iCloud.
#[uniffi::export]
pub fn synced_by_icloud(path: String) -> bool {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    tuck_core::protect::synced_by_icloud(Path::new(&path), home.as_deref())
}

#[uniffi::export]
pub fn forget_missing(path: String, drive: FfiDriveInfo) -> Result<(), FfiTuckError> {
    archive::forget_missing(Path::new(&path), &drive.into()).map_err(Into::into)
}

/// Puts an item back where it came from and removes the copy on the drive.
#[uniffi::export]
pub fn restore_item(path: String, drive: FfiDriveInfo, progress: Option<Box<dyn FfiProgress>>) -> Result<(), FfiTuckError> {
    let plan = restore::plan_restore(Path::new(&path), &drive.into()).map_err(FfiTuckError::from)?;
    let bridge = progress.map(ProgressBridge::new);
    let progress_ref: Option<&dyn Progress> = bridge.as_ref().map(|b| b as &dyn Progress);
    restore::execute_restore(&plan, false, progress_ref).map_err(Into::into)
}

/// True if the path is already on the drive and both copies are identical.
#[uniffi::export]
pub fn matches_archive(
    path: String,
    drive: FfiDriveInfo, ignore_left_out: bool,
    progress: Option<Box<dyn FfiProgress>>,
) -> Result<bool, FfiTuckError> {
    let drive_info: tuck_core::drive::DriveInfo = drive.into();
    let bridge = progress.map(ProgressBridge::new);
    let progress_ref: Option<&dyn Progress> = bridge.as_ref().map(|b| b as &dyn Progress);
    archive::matches_archive_except(Path::new(&path), &drive_info, ignore_left_out, progress_ref).map_err(Into::into)
}

#[uniffi::export]
pub fn delete_local(path: String) -> Result<(), FfiTuckError> {
    archive::delete_local(Path::new(&path)).map_err(Into::into)
}

#[uniffi::export]
pub fn load_manifest_entries(drive_root: String) -> Result<Vec<FfiArchiveEntry>, FfiTuckError> {
    let manifest = Manifest::load(Path::new(&drive_root)).map_err(FfiTuckError::from)?;
    Ok(manifest.entries.iter().map(|e| FfiArchiveEntry::new(e, Path::new(&drive_root))).collect())
}

#[uniffi::export]
pub fn load_pending(drive_root: String) -> Result<Option<FfiPendingOperation>, FfiTuckError> {
    PendingOperation::load(Path::new(&drive_root))
        .map(|opt| opt.map(Into::into))
        .map_err(Into::into)
}

#[uniffi::export]
pub fn cleanup_pending(drive_root: String) -> Result<(), FfiTuckError> {
    let op = PendingOperation::load(Path::new(&drive_root)).map_err(FfiTuckError::from)?;
    if let Some(op) = op {
        PendingOperation::cleanup(Path::new(&drive_root), &op).map_err(FfiTuckError::from)?;
    }
    Ok(())
}
