use std::path::PathBuf;

use tuck_core::archive::AddPlan;
use tuck_core::drive::DriveInfo;
use tuck_core::manifest::ArchiveEntry;

// --- DriveInfo ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDriveInfo {
    pub name: String,
    pub mount_path: String,
    pub root_path: String,
}

impl From<DriveInfo> for FfiDriveInfo {
    fn from(d: DriveInfo) -> Self {
        FfiDriveInfo {
            name: d.name,
            mount_path: d.mount_path.to_string_lossy().into_owned(),
            root_path: d.root_path.to_string_lossy().into_owned(),
        }
    }
}

impl From<FfiDriveInfo> for DriveInfo {
    fn from(d: FfiDriveInfo) -> Self {
        DriveInfo {
            name: d.name,
            mount_path: PathBuf::from(d.mount_path),
            root_path: PathBuf::from(d.root_path),
        }
    }
}

// --- ArchiveEntry ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiArchiveEntry {
    pub original_path: String,
    /// Where the copy is, in full.
    pub drive_path: String,
    /// The copy on the drive is gone, for example deleted in Finder.
    pub missing: bool,
    pub is_directory: bool,
    pub archived_at: i64,
    pub size_bytes: u64,
    pub file_count: u64,
    /// Folders that were left behind, such as node_modules.
    pub left_out: Vec<String>,
}

impl FfiArchiveEntry {
    pub fn new(e: &ArchiveEntry, root: &std::path::Path) -> Self {
        let path = e.path_on(root);
        let missing = matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        FfiArchiveEntry {
            original_path: e.original_path.to_string_lossy().into_owned(),
            drive_path: path.to_string_lossy().into_owned(),
            missing,
            is_directory: e.is_directory,
            archived_at: e.archived_at.timestamp(),
            size_bytes: e.size_bytes,
            file_count: e.checksums.len() as u64,
            left_out: e.left_out.clone(),
        }
    }
}

// --- AddPlan ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAddPlan {
    pub original_path: String,
    pub archive_path: String,
    pub drive_name: String,
    pub drive_root: String,
    pub is_directory: bool,
    pub size_bytes: u64,
    pub left_out: Vec<String>,
}

impl From<AddPlan> for FfiAddPlan {
    fn from(p: AddPlan) -> Self {
        FfiAddPlan {
            original_path: p.original_path.to_string_lossy().into_owned(),
            archive_path: p.archive_path.to_string_lossy().into_owned(),
            drive_name: p.drive_name,
            drive_root: p.drive_root.to_string_lossy().into_owned(),
            is_directory: p.is_directory,
            size_bytes: p.size_bytes,
            left_out: p.left_out,
        }
    }
}

impl From<FfiAddPlan> for AddPlan {
    fn from(p: FfiAddPlan) -> Self {
        AddPlan {
            original_path: PathBuf::from(p.original_path),
            archive_path: PathBuf::from(p.archive_path),
            drive_name: p.drive_name,
            drive_root: PathBuf::from(p.drive_root),
            is_directory: p.is_directory,
            size_bytes: p.size_bytes,
            left_out: p.left_out,
        }
    }
}

// --- PendingOperation ---

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiPendingKind {
    Add,
    Restore,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPendingOperation {
    pub kind: FfiPendingKind,
    pub original_path: String,
    pub archive_path: String,
    pub started_at: i64,
}

impl From<tuck_core::pending::PendingOperation> for FfiPendingOperation {
    fn from(op: tuck_core::pending::PendingOperation) -> Self {
        FfiPendingOperation {
            kind: match op.kind {
                tuck_core::pending::PendingKind::Add => FfiPendingKind::Add,
                tuck_core::pending::PendingKind::Restore => FfiPendingKind::Restore,
            },
            original_path: op.original_path.to_string_lossy().into_owned(),
            archive_path: op.archive_path.to_string_lossy().into_owned(),
            started_at: op.started_at.timestamp(),
        }
    }
}

// --- History and rechecking ---

/// Something that used to be on the drive.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPastEntry {
    pub original_path: String,
    pub size_bytes: u64,
    pub archived_at: i64,
    pub ended_at: i64,
    pub put_back: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDriveRecord {
    pub entries: Vec<FfiArchiveEntry>,
    pub past: Vec<FfiPastEntry>,
    /// When everything was last read back and found to be fine.
    pub checked_at: Option<i64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDamaged {
    pub original_path: String,
    pub files: Vec<String>,
}

// --- Rebuildable folders ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRebuildable {
    pub relative_path: String,
    pub name: String,
    pub files: u64,
    pub size_bytes: u64,
    pub to_download: u64,
    pub how: String,
}

// --- Scan ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiFound {
    pub path: String,
    /// What to call it, if the file name says too little.
    pub name: Option<String>,
    pub size_bytes: u64,
    pub idle_days: u64,
    pub note: String,
    pub can_bin: bool,
}

impl From<tuck_core::scan::Item> for FfiFound {
    fn from(i: tuck_core::scan::Item) -> Self {
        FfiFound {
            path: i.path.to_string_lossy().into_owned(),
            name: i.name,
            size_bytes: i.size,
            idle_days: i.idle_days,
            note: i.note,
            can_bin: i.can_bin,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDuplicates {
    /// Of each copy.
    pub size_bytes: u64,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScan {
    pub old: Vec<FfiFound>,
    pub rebuildable: Vec<FfiFound>,
    /// Can go, but only the person knows if they still want it.
    pub choose: Vec<FfiFound>,
    /// Hidden folders of tools that have not been used for months.
    pub leftover: Vec<FfiFound>,
    pub check: Vec<FfiFound>,
    pub duplicates: Vec<FfiDuplicates>,
    pub unreadable: u64,
}

/// Everything that has to go to the Bin for `path` to be gone.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiBinParts {
    pub path: String,
    pub parts: Vec<String>,
}

// --- Tidying ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTidyMove {
    pub original_path: String,
    pub folder: String,
}
