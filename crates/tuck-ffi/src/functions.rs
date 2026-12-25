use std::path::Path;

use tuck_core::archive;
use tuck_core::drive;
use tuck_core::manifest::Manifest;
use tuck_core::pending::PendingOperation;
use tuck_core::progress::Progress;
use tuck_core::restore;

use crate::error::FfiTuckError;
use crate::progress::{FfiProgress, ProgressBridge};
use crate::types::{FfiBinParts, FfiAddPlan, FfiArchiveEntry, FfiDriveInfo, FfiDamaged, FfiDriveRecord, FfiDuplicates, FfiPastEntry, FfiPendingOperation, FfiRebuildable, FfiScan, FfiTidyMove};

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
        choose: list(report.choose),
        leftover: list(report.leftover),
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

/// The folder on the drive for each of these, in order. `on_drive` holds the
/// names of files already there, which count towards a group.
#[uniffi::export]
pub fn sort_paths(paths: Vec<String>, on_drive: Vec<String>) -> Vec<String> {
    let mut items: Vec<_> = paths
        .iter()
        .map(|p| {
            let path = Path::new(p);
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (name, tuck_core::sort::item_kind(path))
        })
        .collect();
    items.extend(on_drive.into_iter().map(|name| (name, tuck_core::sort::ItemKind::File)));
    let mut folders = tuck_core::sort::sort_items(&items);
    folders.truncate(paths.len());
    folders
}

/// Reads everything on the drive again. Returns what is no longer right.
#[uniffi::export]
pub fn recheck_drive(drive: FfiDriveInfo, progress: Option<Box<dyn FfiProgress>>) -> Result<Vec<FfiDamaged>, FfiTuckError> {
    let bridge = progress.map(ProgressBridge::new);
    let progress_ref: Option<&dyn Progress> = bridge.as_ref().map(|b| b as &dyn Progress);
    let damaged = tuck_core::verify::recheck(&drive.into(), progress_ref)?;
    Ok(damaged
        .into_iter()
        .map(|d| FfiDamaged { original_path: d.original_path.to_string_lossy().into_owned(), files: d.files })
        .collect())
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

/// Everything the drive remembers.
#[uniffi::export]
pub fn load_record(drive_root: String) -> Result<FfiDriveRecord, FfiTuckError> {
    let root = Path::new(&drive_root);
    let manifest = Manifest::load(root)?;
    Ok(FfiDriveRecord {
        entries: manifest.entries.iter().map(|e| FfiArchiveEntry::new(e, root)).collect(),
        past: manifest
            .past
            .iter()
            .map(|p| FfiPastEntry {
                original_path: p.original_path.to_string_lossy().into_owned(),
                size_bytes: p.size_bytes,
                archived_at: p.archived_at.timestamp(),
                ended_at: p.ended_at.timestamp(),
                put_back: p.put_back,
            })
            .collect(),
        checked_at: manifest.checked_at.map(|t| t.timestamp()),
    })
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

/// What tidying the drive would move, and where to.
#[uniffi::export]
pub fn plan_tidy(drive: FfiDriveInfo) -> Result<Vec<FfiTidyMove>, FfiTuckError> {
    let moves = tuck_core::tidy::plan_tidy(&drive.into())?;
    Ok(moves
        .into_iter()
        .map(|m| FfiTidyMove { original_path: m.original_path.to_string_lossy().into_owned(), folder: m.folder })
        .collect())
}

/// Moves them. Returns the ones that could not be moved.
#[uniffi::export]
pub fn tidy_drive(drive: FfiDriveInfo) -> Result<Vec<String>, FfiTuckError> {
    let stuck = tuck_core::tidy::tidy(&drive.into())?;
    Ok(stuck.into_iter().map(|p| p.to_string_lossy().into_owned()).collect())
}

/// How much may be downloaded from iCloud at once.
#[uniffi::export]
pub fn room_for_downloads(path: String) -> u64 {
    drive::room_for_downloads(Path::new(&path))
}

/// Works out everything that has to go to the Bin for these to be gone.
/// Fails, before anything has moved, if one has unsaved work in it.
#[uniffi::export]
pub fn parts_to_bin(paths: Vec<String>) -> Result<Vec<FfiBinParts>, FfiTuckError> {
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
    let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    Ok(tuck_core::tools::parts_to_bin(&paths)?
        .into_iter()
        .map(|(path, parts)| FfiBinParts { path: text(path), parts: parts.into_iter().map(text).collect() })
        .collect())
}
