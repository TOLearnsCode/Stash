use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use tuck_core::archive::{delete_local, execute_add, matches_archive, plan_add};
use tuck_core::drive::DriveInfo;
use tuck_core::manifest::Manifest;
use tuck_core::pending::PendingOperation;
use tuck_core::progress::Progress;
use tuck_core::restore::{execute_restore, plan_restore};
use tuck_core::scan::{scan, ScanOptions};
use tuck_core::transfer::inventory;

struct Setup {
    _dirs: (TempDir, TempDir),
    drive: DriveInfo,
    src: PathBuf,
}

fn setup() -> Setup {
    let (d, s) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let src = s.path().canonicalize().unwrap().join("proj");
    fs::create_dir_all(src.join("sub/empty")).unwrap();
    fs::write(src.join("a.txt"), "aaa").unwrap();
    fs::write(src.join("zero"), "").unwrap();
    fs::write(src.join("caf\u{e9}.txt"), "accent").unwrap();
    fs::write(src.join("sub/big.bin"), vec![7u8; 40 * 1024 * 1024 + 3]).unwrap();
    for i in 0..200 {
        fs::write(src.join(format!("sub/f{i}")), format!("file {i}")).unwrap();
    }
    symlink("a.txt", src.join("link")).unwrap();
    symlink("../gone", src.join("sub/broken")).unwrap();
    let drive = DriveInfo { name: "T".into(), mount_path: d.path().into(), root_path: d.path().into() };
    Setup { _dirs: (d, s), drive, src }
}

#[test]
fn round_trip_keeps_everything_including_symlinks() {
    let t = setup();
    let before = inventory(&t.src).unwrap();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    execute_add(&plan, None).unwrap();
    // Some drive formats lose real symlinks; the manifest must be enough.
    fs::remove_file(plan.archive_path.join("link")).unwrap();
    delete_local(&t.src).unwrap();
    execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).unwrap();
    let after = inventory(&t.src).unwrap();
    assert_eq!(before.files, after.files);
    assert_eq!(before.symlinks, after.symlinks);
    assert_eq!(before.dirs.len(), after.dirs.len());
    assert!(!plan.archive_path.exists());
}

struct EditDuringVerify(PathBuf);
impl Progress for EditDuringVerify {
    fn start_phase(&self, phase: &str, _: u64) {
        if phase == "Verifying copy" {
            fs::write(&self.0, "saved while copying").unwrap();
        }
    }
    fn advance(&self, _: u64) {}
    fn finish_phase(&self) {}
}

#[test]
fn a_file_saved_during_the_move_stops_it() {
    let t = setup();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    assert!(execute_add(&plan, Some(&EditDuringVerify(t.src.join("a.txt")))).is_err());
    assert!(Manifest::load(&t.drive.root_path).unwrap().entries.is_empty());
}

#[test]
fn corrupt_archive_is_caught_and_local_files_survive_cleanup() {
    let t = setup();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    execute_add(&plan, None).unwrap();
    fs::write(plan.archive_path.join("a.txt"), "bad").unwrap();
    assert!(execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).is_err());
    let root = &t.drive.root_path;
    let op = PendingOperation::load(root).unwrap().unwrap();
    PendingOperation::cleanup(root, &op).unwrap();
    assert_eq!(fs::read_to_string(t.src.join("a.txt")).unwrap(), "aaa");
    assert!(plan.archive_path.exists());
    assert_eq!(Manifest::load(root).unwrap().entries.len(), 1);
}

#[test]
fn restore_over_existing_keeps_the_old_one_and_carries_added_files() {
    let t = setup();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    execute_add(&plan, None).unwrap();
    fs::write(t.src.join("new-local.txt"), "mine").unwrap();
    fs::write(plan.archive_path.join("added-on-drive.txt"), "extra").unwrap();
    fs::write(plan.archive_path.join("._a.txt"), "litter").unwrap();
    execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).unwrap();
    assert_eq!(fs::read_to_string(t.src.join("added-on-drive.txt")).unwrap(), "extra");
    assert!(!t.src.join("._a.txt").exists());
    let aside = fs::read_dir(t.src.parent().unwrap()).unwrap().flatten()
        .find(|e| e.file_name().to_string_lossy().contains("before-restore")).unwrap();
    assert_eq!(fs::read_to_string(aside.path().join("new-local.txt")).unwrap(), "mine");
}

#[test]
fn an_earlier_copy_only_counts_if_it_is_identical() {
    let t = setup();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    assert!(matches_archive(&t.src, &t.drive, None).is_err(), "not on the drive yet");
    execute_add(&plan, None).unwrap();
    assert!(matches_archive(&t.src, &t.drive, None).unwrap());

    // Same size, different contents, on either side.
    fs::write(t.src.join("a.txt"), "bbb").unwrap();
    assert!(!matches_archive(&t.src, &t.drive, None).unwrap());
    fs::write(t.src.join("a.txt"), "aaa").unwrap();
    assert!(matches_archive(&t.src, &t.drive, None).unwrap());
    fs::write(plan.archive_path.join("a.txt"), "bbb").unwrap();
    assert!(!matches_archive(&t.src, &t.drive, None).unwrap());
    fs::remove_file(plan.archive_path.join("a.txt")).unwrap();
    assert!(!matches_archive(&t.src, &t.drive, None).unwrap());
    fs::write(plan.archive_path.join("a.txt"), "aaa").unwrap();

    // A new file or link that never made it to the drive.
    fs::write(t.src.join("new"), "").unwrap();
    assert!(!matches_archive(&t.src, &t.drive, None).unwrap());
    fs::remove_file(t.src.join("new")).unwrap();
    symlink("a.txt", t.src.join("new link")).unwrap();
    assert!(!matches_archive(&t.src, &t.drive, None).unwrap());
}

#[test]
fn a_copy_deleted_by_hand_does_not_block_a_new_one() {
    let t = setup();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    execute_add(&plan, None).unwrap();
    assert!(plan_add(&t.src, &t.drive, false).is_err());
    fs::remove_dir_all(&plan.archive_path).unwrap();
    execute_add(&plan_add(&t.src, &t.drive, false).unwrap(), None).unwrap();
    assert!(matches_archive(&t.src, &t.drive, None).unwrap());
    assert_eq!(Manifest::load(&t.drive.root_path).unwrap().entries.len(), 1);
}

#[test]
fn special_files_stop_the_move() {
    let t = setup();
    let _sock = std::os::unix::net::UnixListener::bind(t.src.join("s")).unwrap();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    assert!(execute_add(&plan, None).is_err());
}

#[test]
fn old_manifests_still_load() {
    let d = TempDir::new().unwrap();
    fs::write(Manifest::path_on_drive(d.path()), r#"{"version":1,"entries":[{"original_path":"/x",
        "is_directory":true,"archived_at":"2026-01-01T00:00:00Z","size_bytes":1,"checksums":[],"drive_name":"D"}]}"#).unwrap();
    assert!(Manifest::load(d.path()).unwrap().entries[0].symlinks.is_empty());
}

#[test]
fn scan_sorts_files_into_the_right_groups() {
    let s = TempDir::new().unwrap();
    let home = s.path().canonicalize().unwrap();
    let put = |p: &str, mb: usize, b: u8| {
        let p: &Path = &home.join(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![b; mb * 1_000_000]).unwrap();
    };
    put("Documents/web/package.json", 0, 0);
    put("Documents/web/node_modules/x", 3, 1);
    put("Library/Caches/c", 4, 2);
    put("Library/Mail/m", 9, 3);
    put("Downloads/a.mov", 2, 4);
    put("Downloads/b.mov", 2, 4);
    put("Downloads/c.mov", 2, 5);
    put("Downloads/app.dmg", 5, 6);
    let run = |days| scan(&ScanOptions { root: home.clone(), home: Some(home.clone()), older_than_days: days, min_size: 1_000_000 }, None).unwrap();
    let r = run(180);
    assert!(r.old.is_empty(), "new files must not count as old: {:?}", r.old);
    assert_eq!(r.duplicates.len(), 1);
    assert_eq!(r.duplicates[0].paths.len(), 2);
    let names: Vec<_> = r.rebuildable.iter().map(|i| i.path.strip_prefix(&home).unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["Downloads/app.dmg", "Library/Caches", "Documents/web/node_modules"]);
    // With no age limit everything is old, but never standard folders or Library.
    let old = run(0).old;
    assert_eq!(old.len(), 3, "{old:?}");
    assert!(old.iter().all(|i| i.path.parent() == Some(&home.join("Downloads"))));
}
