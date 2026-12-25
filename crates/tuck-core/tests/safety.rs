use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use tuck_core::archive::{delete_local, execute_add, execute_batch, forget_missing, matches_archive, matches_archive_except, plan_add, plan_add_to};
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
    assert!(PendingOperation::load(root).unwrap().is_none(), "a failed restore cleans up after itself");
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
    assert_eq!(names, ["Downloads/app.dmg", "Documents/web/node_modules"]);
    // With no age limit everything is old, but never standard folders or Library.
    let old = run(0).old;
    assert_eq!(old.len(), 3, "{old:?}");
    assert!(old.iter().all(|i| i.path.parent() == Some(&home.join("Downloads"))));
}

struct StopDuring(&'static str, std::cell::Cell<bool>);
impl Progress for StopDuring {
    fn start_phase(&self, phase: &str, _: u64) {
        self.1.set(phase == self.0);
    }
    fn advance(&self, _: u64) {}
    fn finish_phase(&self) {}
    fn cancelled(&self) -> bool {
        self.1.get()
    }
}

#[test]
fn stopping_leaves_everything_as_it_was() {
    let t = setup();
    let root = &t.drive.root_path;
    let before = inventory(&t.src).unwrap();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    for phase in ["Copying to drive", "Verifying copy"] {
        let err = execute_add(&plan, Some(&StopDuring(phase, false.into()))).unwrap_err();
        assert!(matches!(err, tuck_core::error::TuckError::Cancelled), "{err}");
        assert_eq!(inventory(&t.src).unwrap(), before);
        assert!(!plan.archive_path.exists());
        assert!(PendingOperation::load(root).unwrap().is_none());
        assert!(Manifest::load(root).unwrap().entries.is_empty());
    }
    execute_add(&plan, None).unwrap();
    delete_local(&t.src).unwrap();
    for phase in ["Restoring files", "Verifying restored files"] {
        let restore = plan_restore(&t.src, &t.drive).unwrap();
        assert!(execute_restore(&restore, false, Some(&StopDuring(phase, false.into()))).is_err());
        assert!(!t.src.exists());
        assert_eq!(fs::read_dir(t.src.parent().unwrap()).unwrap().count(), 0, "no partial files");
        assert_eq!(Manifest::load(root).unwrap().entries.len(), 1);
    }
    execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).unwrap();
    assert_eq!(inventory(&t.src).unwrap().files, before.files);
}

#[test]
fn a_batch_goes_into_its_folder_without_replacing_anything() {
    let t = setup();
    let root = &t.drive.root_path;
    let base = t.src.parent().unwrap();
    // Two files with one name, and somebody's own file already in the folder.
    for dir in ["one", "two"] {
        fs::create_dir(base.join(dir)).unwrap();
        fs::write(base.join(dir).join("a.txt"), dir).unwrap();
    }
    fs::create_dir(root.join("Uni")).unwrap();
    fs::write(root.join("Uni/a.txt"), "theirs").unwrap();
    let paths = [base.join("one/a.txt"), base.join("two/a.txt"), t.src.clone()];
    let plans: Vec<_> = paths.iter().map(|p| plan_add_to(p, &t.drive, false, Some("Uni")).unwrap()).collect();
    let entries = execute_batch(&plans, None).unwrap();
    assert_eq!(fs::read_to_string(root.join("Uni/a.txt")).unwrap(), "theirs");
    let places: Vec<_> = entries.iter().map(|e| e.location.clone().unwrap()).collect();
    assert_eq!(places, ["Uni/a 2.txt", "Uni/a 3.txt", "Uni/proj"]);
    let before = inventory(&t.src).unwrap();
    for p in &paths {
        assert!(matches_archive(p, &t.drive, None).unwrap());
        assert!(plan_add_to(p, &t.drive, false, None).is_err(), "already there, wherever it is");
        delete_local(p).unwrap();
        execute_restore(&plan_restore(p, &t.drive).unwrap(), false, None).unwrap();
    }
    assert_eq!(fs::read_to_string(&paths[1]).unwrap(), "two");
    assert_eq!(inventory(&t.src).unwrap().files, before.files);
    assert_eq!(fs::read_dir(root.join("Uni")).unwrap().count(), 1, "only their file is left");
}

#[test]
fn a_failed_batch_removes_all_its_copies_and_nothing_else() {
    let t = setup();
    let root = &t.drive.root_path;
    let other = t.src.parent().unwrap().join("other");
    fs::write(&other, "x").unwrap();
    let plans = vec![plan_add_to(&other, &t.drive, false, Some("Uni")).unwrap(), plan_add_to(&t.src, &t.drive, false, Some("Uni")).unwrap()];
    fs::create_dir(root.join("Uni")).unwrap();
    fs::write(root.join("Uni/keep"), "keep").unwrap();
    assert!(execute_batch(&plans, Some(&EditDuringVerify(t.src.join("a.txt")))).is_err());
    let left: Vec<_> = fs::read_dir(root.join("Uni")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, ["keep"]);
    assert!(other.exists() && t.src.exists());
}

#[test]
fn bad_folder_names_are_refused() {
    let t = setup();
    for name in ["", "..", "a/../b", "/etc", ".hidden", "a:b", "a//b", " "] {
        assert!(plan_add_to(&t.src, &t.drive, false, Some(name)).is_err(), "{name:?}");
    }
}

#[test]
fn only_missing_copies_can_be_forgotten() {
    let t = setup();
    let plan = plan_add(&t.src, &t.drive, false).unwrap();
    execute_add(&plan, None).unwrap();
    assert!(forget_missing(&t.src, &t.drive).is_err());
    assert_eq!(Manifest::load(&t.drive.root_path).unwrap().entries.len(), 1);
    fs::remove_dir_all(&plan.archive_path).unwrap();
    forget_missing(&t.src, &t.drive).unwrap();
    assert!(Manifest::load(&t.drive.root_path).unwrap().entries.is_empty());
}

#[test]
fn a_scan_can_be_stopped_and_flags_what_not_to_bin() {
    let home = TempDir::new().unwrap();
    let home = home.path().canonicalize().unwrap();
    for (dir, file) in [(".npm", "x"), ("Library/Caches", "y"), (".sometool", "z")] {
        fs::create_dir_all(home.join(dir)).unwrap();
        fs::write(home.join(dir).join(file), vec![1u8; 2_000_000]).unwrap();
    }
    let opts = ScanOptions { root: home.clone(), home: Some(home.clone()), older_than_days: 1, min_size: 1_000_000 };
    let r = scan(&opts, None).unwrap();
    let flag = |name: &str| {
        r.rebuildable.iter().chain(&r.check).find(|i| i.path == home.join(name)).map(|i| i.can_bin)
    };
    assert_eq!(flag(".npm"), Some(true));
    assert_eq!(flag("Library/Caches"), Some(false));
    assert!(r.choose.is_empty(), "loose files are not something to choose");
    assert_eq!(flag(".sometool"), Some(false));

    struct Stopped;
    impl Progress for Stopped {
        fn start_phase(&self, _: &str, _: u64) {}
        fn advance(&self, _: u64) {}
        fn finish_phase(&self) {}
        fn cancelled(&self) -> bool {
            true
        }
    }
    assert!(scan(&opts, Some(&Stopped)).is_err());
}

#[test]
fn rebuildable_folders_are_left_out_only_when_asked() {
    let t = setup();
    for dir in ["node_modules/pkg/node_modules/deep", "web/node_modules", "notes/node_modules"] {
        fs::create_dir_all(t.src.join(dir)).unwrap();
        fs::write(t.src.join(dir).join("index.js"), "module").unwrap();
    }
    fs::write(t.src.join("package.json"), "{}").unwrap();
    fs::write(t.src.join("node_modules/pkg/package.json"), "{}").unwrap();
    fs::write(t.src.join("web/package.json"), "{}").unwrap();

    // The one in "notes" has no package.json, so it can't be made again.
    let mut plan = plan_add(&t.src, &t.drive, false).unwrap();
    let all = plan.size_bytes;
    assert!(plan.left_out.is_empty());
    plan.leave_out_rebuildable();
    assert_eq!(plan.left_out, ["node_modules", "web/node_modules"]);
    assert!(plan.size_bytes < all);
    execute_add(&plan, None).unwrap();
    assert!(!plan.archive_path.join("node_modules").exists());
    assert!(plan.archive_path.join("notes/node_modules/index.js").exists());
    assert!(plan.archive_path.join("web/package.json").exists());

    // Not the same as the original, unless the person agreed to that.
    assert!(!matches_archive(&t.src, &t.drive, None).unwrap());
    assert!(matches_archive_except(&t.src, &t.drive, true, None).unwrap());
    fs::write(t.src.join("a.txt"), "bbb").unwrap();
    assert!(!matches_archive_except(&t.src, &t.drive, true, None).unwrap());
    fs::write(t.src.join("a.txt"), "aaa").unwrap();

    delete_local(&t.src).unwrap();
    execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).unwrap();
    assert!(t.src.join("notes/node_modules/index.js").exists());
    assert!(!t.src.join("node_modules").exists());
}

#[test]
fn rechecking_finds_bad_files_and_the_history_remembers() {
    use tuck_core::verify::recheck;
    let t = setup();
    let plan = plan_add_to(&t.src, &t.drive, false, Some("Folders")).unwrap();
    execute_add(&plan, None).unwrap();
    assert!(recheck(&t.drive, None).unwrap().is_empty());
    assert!(Manifest::load(&t.drive.root_path).unwrap().checked_at.is_some());

    // One file changes on the drive without its size changing, one goes.
    let good = fs::read(plan.archive_path.join("sub/f1")).unwrap();
    fs::write(plan.archive_path.join("sub/f1"), "FILE 1").unwrap();
    fs::rename(plan.archive_path.join("sub/f2"), plan.archive_path.join("sub/gone")).unwrap();
    let bad = recheck(&t.drive, None).unwrap();
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0].files, ["sub/f1", "sub/f2"]);
    assert!(Manifest::load(&t.drive.root_path).unwrap().checked_at.is_none());

    fs::write(plan.archive_path.join("sub/f1"), good).unwrap();
    fs::rename(plan.archive_path.join("sub/gone"), plan.archive_path.join("sub/f2")).unwrap();
    delete_local(&t.src).unwrap();
    execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).unwrap();
    let m = Manifest::load(&t.drive.root_path).unwrap();
    assert!(m.entries.is_empty());
    assert_eq!(m.past.len(), 1);
    assert!(m.past[0].put_back && m.past[0].original_path == t.src);
}

#[test]
fn tidying_moves_only_what_it_should_and_survives_being_cut_short() {
    use tuck_core::tidy::{plan_tidy, tidy};
    use tuck_core::verify::recheck;
    let t = setup();
    let home = t.src.parent().unwrap().to_path_buf();
    fs::write(t.src.join("package.json"), "{}").unwrap();
    let song = |n: &str| {
        let p = home.join(n);
        fs::write(&p, n).unwrap();
        p
    };
    let add = |p: &Path, folder: Option<&str>| {
        execute_add(&plan_add_to(p, &t.drive, false, folder).unwrap(), None).unwrap();
    };
    // Two mirrored in the old way, three loose, one in a folder of their own.
    let root = t.drive.root_path.clone();
    let mirrored = [song("Wizkid - Essence.mp3"), song("Wizkid - Joro.wav")];
    for p in &mirrored {
        add(p, Some("Users/me/Music"));
    }
    for n in ["Wizkid - Smile.mp3", "Wizkid - Ginger.mp3", "Wizkid - True Love.mp3"] {
        add(&song(n), Some("Audio"));
    }
    add(&song("Wizkid - Mine.mp3"), Some("My music"));
    add(&t.src, Some("Users/me/Documents"));
    // Something of the person's own is in the way, and Finder left a file.
    fs::create_dir_all(root.join("Projects/proj")).unwrap();
    fs::write(root.join("Projects/proj/mine"), "mine").unwrap();
    fs::write(root.join("Users/me/Documents/.DS_Store"), "").unwrap();

    assert_eq!(plan_tidy(&t.drive).unwrap().len(), 6);
    assert!(root.join("Users/me/Music").exists(), "planning changes nothing");
    assert!(tidy(&t.drive).unwrap().is_empty());
    assert_eq!(fs::read_dir(root.join("Audio/Wizkid")).unwrap().count(), 5);
    assert!(root.join("My music/Wizkid - Mine.mp3").exists());
    assert!(root.join("Projects/proj 2/a.txt").exists());
    assert_eq!(fs::read(root.join("Projects/proj/mine")).unwrap(), b"mine");
    assert!(!root.join("Users").exists());
    assert!(recheck(&t.drive, None).unwrap().is_empty());
    assert!(plan_tidy(&t.drive).unwrap().is_empty(), "doing it again changes nothing");

    // Cut short between moving a file and writing that down.
    let mut m = Manifest::load(&root).unwrap();
    let entry = m.entries.iter_mut().find(|e| e.original_path == mirrored[0]).unwrap();
    entry.location = Some("Users/me/Music/Wizkid - Essence.mp3".into());
    entry.moving_to = Some("Audio/Wizkid/Wizkid - Essence.mp3".into());
    m.save(&root).unwrap();
    assert!(recheck(&t.drive, None).unwrap().is_empty());
    tidy(&t.drive).unwrap();
    let m = Manifest::load(&root).unwrap();
    assert!(m.entries.iter().all(|e| e.moving_to.is_none() && e.path_on(&root).exists()));

    // And it all still goes back.
    let before = inventory(&t.src).unwrap();
    delete_local(&t.src).unwrap();
    execute_restore(&plan_restore(&t.src, &t.drive).unwrap(), false, None).unwrap();
    assert!(inventory(&t.src).unwrap().files == before.files);
}

#[test]
fn tool_folders_are_split_and_unsaved_work_is_kept() {
    use std::process::Command;
    use tuck_core::tools::parts_to_bin;
    let home = TempDir::new().unwrap();
    let home = home.path().canonicalize().unwrap();
    let put = |rel: &str, bytes: &[u8]| {
        let p = home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p
    };
    let big = vec![1u8; 1_500_000];

    // Two Ollama models that share a file.
    let blob = |c: char| c.to_string().repeat(64);
    for c in ['a', 'b', 'c'] {
        put(&format!(".ollama/models/blobs/sha256-{}", blob(c)), &big);
    }
    let model = |tag: &str, own: char| {
        let json = format!(r#"{{"config":{{"digest":"sha256:{}"}},"layers":[{{"digest":"sha256:{}"}}]}}"#, blob('c'), blob(own));
        put(&format!(".ollama/models/manifests/registry.ollama.ai/library/llama/{tag}"), json.as_bytes())
    };
    let (small, large) = (model("small", 'a'), model("large", 'b'));

    put(".cache/huggingface/hub/models--org--voice/x", &big);
    put(".cache/uv/x", &big);
    put("Library/Caches/com.example.app/x", &big);
    put("Library/Caches/com.apple.thing/x", &big);
    put(".kokoro-venv/pyvenv.cfg", b"");
    put(".kokoro-venv/lib", &big);
    put(".claude/history", &big);

    // One project with four copies made for agents.
    let git = |dir: &Path, args: &[&str]| {
        let ok = Command::new("git").arg("-C").arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args)
            .output().unwrap().status.success();
        assert!(ok, "git {args:?}");
    };
    let main = home.join("site");
    fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    fs::write(main.join(".gitignore"), "node_modules\n").unwrap();
    fs::write(main.join("package.json"), "{}").unwrap();
    fs::write(main.join("code"), &big).unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-qm", "x"]);
    let trees = home.join(".t3/worktrees/site");
    for name in ["clean", "dirty", "newfile", "lost"] {
        git(&main, &["worktree", "add", "-q", "--detach", trees.join(name).to_str().unwrap()]);
    }
    fs::write(trees.join("dirty/code"), "changed").unwrap();
    put(".t3/worktrees/site/dirty/node_modules/x", &big);
    put(".t3/worktrees/site/newfile/idea.txt", b"idea");
    fs::write(trees.join("lost/package.json"), "{ }").unwrap();
    git(&trees.join("lost"), &["commit", "-qam", "only here"]);

    let opts = ScanOptions { root: home.clone(), home: Some(home.clone()), older_than_days: 1, min_size: 1_000_000 };
    let r = scan(&opts, None).unwrap();
    let mut seen: Vec<(String, bool)> = r.choose.iter().map(|i| (i.name.clone().unwrap(), i.can_bin)).collect();
    seen.sort();
    let expected = [
        (".kokoro-venv", true), ("com.apple.thing", false), ("com.example.app", true), ("llama:large", true), ("llama:small", true),
        ("org/voice", true), ("site / clean", true), ("site / dirty", false), ("site / lost", false), ("site / newfile", false), ("uv", true),
    ];
    assert_eq!(seen, expected.map(|(n, b)| (n.to_string(), b)));
    assert!(r.rebuildable.iter().any(|i| i.path == trees.join("dirty/node_modules")));
    assert!(r.check.iter().any(|i| i.path == home.join(".claude") && !i.can_bin));

    // The shared file stays while one model still needs it, and goes with both.
    let names = |chosen: &[PathBuf]| -> Vec<Vec<PathBuf>> { parts_to_bin(chosen).unwrap().into_iter().map(|(_, p)| p).collect() };
    let file = |c| home.join(format!(".ollama/models/blobs/sha256-{}", blob(c)));
    assert_eq!(names(&[small.clone()]), [vec![small.clone(), file('a')]]);
    assert_eq!(names(&[small.clone(), large.clone()]).concat().len(), 5);
    fs::write(&large, "broken").unwrap();
    assert!(parts_to_bin(&[small]).is_err(), "can't tell what the other one needs");

    // Checked again at the last moment.
    assert!(parts_to_bin(&[trees.join("clean")]).is_ok());
    put(".t3/worktrees/site/clean/new", b"just written");
    assert!(parts_to_bin(&[trees.join("clean")]).is_err());
}

#[test]
fn only_hidden_folders_nobody_uses_can_move() {
    use tuck_core::protect::protected_reason;
    use tuck_core::tools::is_leftover;
    let home = TempDir::new().unwrap();
    let home = home.path().canonicalize().unwrap();
    let old = filetime::FileTime::from_unix_time(1_600_000_000, 0);
    let put = |rel: &str, aged: bool| {
        let p = home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![1u8; 1_500_000]).unwrap();
        if aged {
            filetime::set_file_times(&p, old, old).unwrap();
        }
    };
    put(".oldtool/a", true);
    put(".mixed/a", true);
    put(".mixed/b", false);
    put(".ssh/id", true);
    put(".old-venv/pyvenv.cfg", true);
    fs::create_dir(home.join(".empty")).unwrap();

    let r = scan(&ScanOptions { root: home.clone(), home: Some(home.clone()), older_than_days: 1, min_size: 1_000_000 }, None).unwrap();
    assert_eq!(r.leftover.iter().map(|i| i.path.clone()).collect::<Vec<_>>(), [home.join(".oldtool")]);
    assert!(r.check.iter().any(|i| i.path == home.join(".mixed")));
    for name in [".mixed", ".ssh", ".old-venv", ".empty"] {
        assert!(!is_leftover(&home.join(name), &home), "{name}");
        assert!(protected_reason(&home.join(name), Some(&home)).is_some(), "{name}");
    }
    assert!(protected_reason(&home.join(".oldtool"), Some(&home)).is_none());
    assert!(protected_reason(&home.join(".oldtool/a"), Some(&home)).is_some(), "only as a whole");
}
