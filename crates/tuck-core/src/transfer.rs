//! Parallel copy and verify.
//!
//! Rules this module keeps, because the caller deletes the original afterwards:
//! - everything found in the source is either carried over or causes an error
//! - each source file is read once: it is hashed while it is being copied
//! - the copy is flushed to the drive and read back before it counts as verified

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Condvar, Mutex};

use filetime::FileTime;
use walkdir::WalkDir;

use crate::drive::drive_name;
use crate::error::{IoContext, TuckError, TuckResult};
use crate::manifest::{FileChecksum, SymlinkRecord};
use crate::progress::Progress;

const CHUNK_SIZE: usize = 1024 * 1024;
/// Files at least this big are read and written on two threads at once.
const PIPELINE_MIN: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    /// Relative to the root. Empty when the root is itself a file.
    pub rel: String,
    pub size: u64,
    pub mtime: FileTime,
}

/// Limits how much is being downloaded from iCloud at once, so that a folder
/// bigger than the free space on the Mac can still be copied bit by bit.
struct Gate {
    limit: u64,
    busy: Mutex<u64>,
    freed: Condvar,
}

impl Gate {
    fn new(limit: u64) -> Self {
        Gate { limit, busy: Mutex::new(0), freed: Condvar::new() }
    }

    /// Waits for room. One file is always let through, however big.
    fn enter(&self, size: u64, report: &Tick) -> TuckResult<()> {
        let mut busy = self.busy.lock().unwrap();
        while *busy > 0 && *busy + size > self.limit {
            report(0)?;
            busy = self.freed.wait_timeout(busy, std::time::Duration::from_millis(100)).unwrap().0;
        }
        *busy += size;
        Ok(())
    }

    fn leave(&self, size: u64) {
        *self.busy.lock().unwrap() -= size;
        self.freed.notify_all();
    }
}

/// How names are spelled on one side of a copy. See `drive_name`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Names {
    Mac,
    Drive,
}

impl Names {
    fn of(self, rel: &str) -> String {
        match self {
            Names::Mac => rel.to_string(),
            Names::Drive => drive_name(rel),
        }
    }
}

/// Everything inside a file or folder, in a stable order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inventory {
    pub dirs: Vec<(String, FileTime)>,
    pub files: Vec<FileItem>,
    pub symlinks: Vec<SymlinkRecord>,
}

impl Inventory {
    /// The same files, unchanged. Folder dates are ignored: macOS may touch
    /// them by itself, and anything added or removed shows up anyway.
    pub fn same_contents(&self, other: &Inventory) -> bool {
        self.files == other.files
            && self.symlinks == other.symlinks
            && self.dirs.iter().map(|(rel, _)| rel).eq(other.dirs.iter().map(|(rel, _)| rel))
    }
}

fn join(root: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    }
}

fn to_utf8(path: &Path) -> TuckResult<String> {
    path.to_str().map(str::to_string).ok_or_else(|| {
        TuckError::Other(format!("File name is not valid text: {}", path.display()))
    })
}

/// List a tree. Errors on anything that could not be recreated later.
pub fn inventory(root: &Path) -> TuckResult<Inventory> {
    inventory_without(root, &[])
}

/// Like `inventory`, but as if the `left_out` folders were not there.
pub fn inventory_without(root: &Path, left_out: &[String]) -> TuckResult<Inventory> {
    let left_out: Vec<PathBuf> = left_out.iter().map(|l| root.join(l)).collect();
    let mut inv = Inventory::default();
    let walk = WalkDir::new(root).follow_links(false).sort_by_file_name().into_iter();
    for entry in walk.filter_entry(|e| !left_out.iter().any(|l| e.path() == l)) {
        let entry = entry.map_err(|e| TuckError::Io {
            path: e.path().unwrap_or(root).to_path_buf(),
            source: e.into(),
        })?;
        let path = entry.path();
        let rel = to_utf8(path.strip_prefix(root).expect("entry must be under root"))?;
        let meta = fs::symlink_metadata(path).io_context(path)?;
        let mtime = FileTime::from_last_modification_time(&meta);
        let ft = meta.file_type();
        if ft.is_symlink() {
            let target = to_utf8(&fs::read_link(path).io_context(path)?)?;
            inv.symlinks.push(SymlinkRecord { relative_path: rel, target });
        } else if ft.is_dir() {
            inv.dirs.push((rel, mtime));
        } else if ft.is_file() {
            inv.files.push(FileItem { rel, size: meta.len(), mtime });
        } else {
            return Err(TuckError::Other(format!(
                "Can't archive special file (socket, pipe or device): {}",
                path.display()
            )));
        }
    }
    Ok(inv)
}

/// Files copied at once when some must come from iCloud. The time goes on
/// waiting for Apple's servers, so this has nothing to do with the processor.
const ICLOUD_WORKERS: usize = 32;

fn worker_count() -> usize {
    std::env::var("TUCK_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()))
        .clamp(1, 8)
}

/// Called with the bytes just done. An error means: stop now.
pub(crate) type Tick<'a> = dyn Fn(u64) -> TuckResult<()> + 'a;

enum Report {
    File(String),
    Bytes(u64),
    Done(usize),
}

fn file_name(root: &Path, rel: &str) -> String {
    match rel.rsplit('/').next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => root.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    }
}

/// Run `work` over all items on several threads. Results keep the item order.
/// The first error stops the remaining work. Progress is reported from the
/// calling thread, so `Progress` implementations need not be thread-safe.
pub(crate) fn run_parallel<T, R, F>(
    items: &[T],
    progress: Option<&dyn Progress>,
    name: impl Fn(&T) -> String + Sync,
    work: F,
) -> TuckResult<Vec<R>>
where
    T: Sync,
    R: Send,
    F: Fn(&T, &Tick) -> TuckResult<R> + Sync,
{
    run_on(worker_count(), items, progress, name, |_| {}, work)
}

fn run_on<T, R, F>(
    workers: usize,
    items: &[T],
    progress: Option<&dyn Progress>,
    name: impl Fn(&T) -> String + Sync,
    done: impl Fn(&T),
    work: F,
) -> TuckResult<Vec<R>>
where
    T: Sync,
    R: Send,
    F: Fn(&T, &Tick) -> TuckResult<R> + Sync,
{
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let results: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::with_capacity(items.len()));
    let first_error: Mutex<Option<TuckError>> = Mutex::new(None);
    let (tx, rx) = mpsc::channel::<Report>();

    if let Some(p) = progress {
        p.files(items.len());
    }
    std::thread::scope(|scope| {
        for _ in 0..workers.min(items.len()) {
            let tx = tx.clone();
            let (next, stop, results, first_error, work, name) =
                (&next, &stop, &results, &first_error, &work, &name);
            scope.spawn(move || {
                let report = |bytes: u64| {
                    let _ = tx.send(Report::Bytes(bytes));
                    if stop.load(Ordering::Relaxed) { Err(TuckError::Cancelled) } else { Ok(()) }
                };
                while !stop.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    let _ = tx.send(Report::File(name(item)));
                    match work(item, &report) {
                        Ok(r) => {
                            results.lock().unwrap().push((i, r));
                            let _ = tx.send(Report::Done(i));
                        }
                        Err(e) => {
                            // Recorded before the others are told to stop, so the
                            // real reason is the one that is kept.
                            first_error.lock().unwrap().get_or_insert(e);
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
        drop(tx);
        for report in rx {
            if let Report::Done(i) = report {
                done(&items[i]);
            }
            match (progress, report) {
                (Some(p), Report::Bytes(bytes)) => p.advance(bytes),
                (Some(p), Report::File(name)) => p.file(&name),
                _ => {}
            }
            if progress.is_some_and(|p| p.cancelled()) {
                stop.store(true, Ordering::Relaxed);
            }
        }
    });

    if let Some(e) = first_error.into_inner().unwrap() {
        return Err(e);
    }
    let mut results = results.into_inner().unwrap();
    if results.len() < items.len() {
        return Err(TuckError::Cancelled);
    }
    results.sort_unstable_by_key(|(i, _)| *i);
    Ok(results.into_iter().map(|(_, r)| r).collect())
}

/// Ask macOS not to keep this file in memory, so that reading it back
/// tests the drive and not the cache.
#[allow(unused_variables)]
fn bypass_cache(file: &File) {
    #[cfg(target_os = "macos")]
    unsafe {
        use std::os::fd::AsRawFd;
        libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1);
    }
}

/// Permissions, and on macOS also Finder tags and other extended attributes.
fn copy_metadata(src: &File, dst: &File) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    unsafe {
        use std::os::fd::AsRawFd;
        let flags = libc::COPYFILE_STAT | libc::COPYFILE_XATTR;
        if libc::fcopyfile(src.as_raw_fd(), dst.as_raw_fd(), std::ptr::null_mut(), flags) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    dst.set_permissions(src.metadata()?.permissions())
}

/// Flush everything written to the drive holding `root`, and wait for it.
/// One flush for the whole drive is far quicker than one per small file.
pub fn flush_drive(root: &Path, files: &[CopyJob]) -> TuckResult<()> {
    if flush_volume(root) {
        return Ok(());
    }
    // Not every drive format supports that, so fall back to file by file.
    run_parallel(files, None, |_| String::new(), |f, _| {
        File::open(&f.dst).and_then(|file| file.sync_all()).io_context(&f.dst)
    })?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn flush_volume(root: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        // <unistd.h>, macOS 10.15 and later
        fn sync_volume_np(path: *const libc::c_char, flags: libc::c_int) -> libc::c_int;
    }
    const FULLSYNC_AND_WAIT: libc::c_int = 0x01 | 0x02;
    std::ffi::CString::new(root.as_os_str().as_bytes())
        .is_ok_and(|path| unsafe { sync_volume_np(path.as_ptr(), FULLSYNC_AND_WAIT) } == 0)
}

#[cfg(target_os = "linux")]
fn flush_volume(root: &Path) -> bool {
    use std::os::fd::AsRawFd;
    File::open(root).is_ok_and(|dir| unsafe { libc::syncfs(dir.as_raw_fd()) } == 0)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn flush_volume(_: &Path) -> bool {
    false
}

fn copy_one(src: &Path, dst: &Path, size: u64, mtime: FileTime, report: &Tick) -> TuckResult<(String, u64)> {
    let mut input = File::open(src).io_context(src)?;
    let mut output = File::create(dst).io_context(dst)?;
    bypass_cache(&output);
    let mut hasher = blake3::Hasher::new();
    let mut total = 0u64;

    if size >= PIPELINE_MIN {
        std::thread::scope(|scope| -> TuckResult<()> {
            let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
            let (empty_tx, empty_rx) = mpsc::channel::<Vec<u8>>();
            let out = &mut output;
            let writer = scope.spawn(move || -> std::io::Result<()> {
                for buf in rx {
                    out.write_all(&buf)?;
                    let _ = empty_tx.send(buf);
                }
                Ok(())
            });
            let mut read_result = Ok(());
            let mut stopped = Ok(());
            loop {
                let mut buf = empty_rx.try_recv().unwrap_or_default();
                buf.resize(CHUNK_SIZE, 0);
                match input.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.truncate(n);
                        hasher.update(&buf);
                        total += n as u64;
                        if tx.send(buf).is_err() {
                            break; // the writer failed; its error is returned below
                        }
                        stopped = report(n as u64);
                        if stopped.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        read_result = Err(e);
                        break;
                    }
                }
            }
            drop(tx);
            writer.join().expect("writer thread panicked").io_context(dst)?;
            read_result.io_context(src)?;
            stopped
        })?;
    } else {
        let mut buf = vec![0u8; CHUNK_SIZE.min(size as usize + 1)];
        loop {
            let n = input.read(&mut buf).io_context(src)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            output.write_all(&buf[..n]).io_context(dst)?;
            total += n as u64;
            report(n as u64)?;
        }
    }

    copy_metadata(&input, &output).io_context(dst)?;
    filetime::set_file_handle_times(&output, None, Some(mtime)).io_context(dst)?;
    Ok((hasher.finalize().to_hex().to_string(), total))
}

/// Create folders under `dst`. The root folder itself is included.
pub fn create_dirs(dst: &Path, inv: &Inventory, names: Names) -> TuckResult<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).io_context(parent)?;
    }
    for (rel, _) in &inv.dirs {
        let path = join(dst, &names.of(rel));
        fs::create_dir_all(&path).io_context(&path)?;
    }
    Ok(())
}

/// One file to copy. `rel` is its name inside the item it belongs to.
#[derive(Debug, Clone)]
pub struct CopyJob {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub rel: String,
    pub size: u64,
    pub mtime: FileTime,
}

pub fn copy_jobs(src: &Path, dst: &Path, files: &[FileItem], (src_names, dst_names): (Names, Names)) -> Vec<CopyJob> {
    files
        .iter()
        .map(|f| CopyJob {
            src: join(src, &src_names.of(&f.rel)),
            dst: join(dst, &dst_names.of(&f.rel)),
            rel: f.rel.clone(),
            size: f.size,
            mtime: f.mtime,
        })
        .collect()
}

/// Copy files in parallel, returning the hash of what was read from each.
pub fn copy_files(jobs: &[CopyJob], progress: Option<&dyn Progress>) -> TuckResult<Vec<FileChecksum>> {
    // Reading a file that is only in iCloud makes macOS fetch it first.
    let online = |j: &CopyJob| fs::symlink_metadata(&j.src).is_ok_and(|m| crate::copy::only_in_icloud(&m));
    // Those go last, so the downloads get a head start while the rest is copied.
    let (mut last, first): (Vec<usize>, Vec<usize>) = (0..jobs.len()).partition(|&i| online(&jobs[i]));
    // Smallest first, the same order the app asks for them in.
    last.sort_by_key(|&i| jobs[i].size);
    let gate = Gate::new(last.first().map_or(u64::MAX, |&i| crate::drive::room_for_downloads(&jobs[i].src)));
    let workers = if last.is_empty() { worker_count() } else { ICLOUD_WORKERS };
    let order: Vec<usize> = first.into_iter().chain(last).collect();
    let name = |&i: &usize| {
        let name = file_name(&jobs[i].src, &jobs[i].rel);
        if online(&jobs[i]) { format!("Downloading from iCloud: {name}") } else { name }
    };
    let done = |&i: &usize| {
        if let Some(p) = progress {
            p.copied(&jobs[i].src);
        }
    };
    let copied = run_on(workers, &order, progress, name, done, |&i, report| {
        let j = &jobs[i];
        let held = online(j);
        if held {
            gate.enter(j.size, report)?;
        }
        let result = copy_one(&j.src, &j.dst, j.size, j.mtime, report);
        if held {
            gate.leave(j.size);
        }
        let (hash, size_bytes) = result?;
        let mode = fs::metadata(&j.src).io_context(&j.src)?.permissions().mode() & 0o7777;
        Ok((i, FileChecksum { relative_path: j.rel.clone(), hash, size_bytes, mode: Some(mode) }))
    });
    // Back in the order they were asked for.
    let mut copied = copied?;
    copied.sort_unstable_by_key(|(i, _)| *i);
    Ok(copied.into_iter().map(|(_, sum)| sum).collect())
}

pub fn create_symlinks(dst: &Path, links: &[SymlinkRecord], names: Names) -> TuckResult<()> {
    for link in links {
        let path = join(dst, &names.of(&link.relative_path));
        if fs::symlink_metadata(&path).is_ok() {
            fs::remove_file(&path).io_context(&path)?;
        }
        std::os::unix::fs::symlink(&link.target, &path).io_context(&path)?;
    }
    Ok(())
}

/// Put back the permissions saved in the manifest.
pub fn set_modes(root: &Path, files: &[FileChecksum]) -> TuckResult<()> {
    for file in files {
        if let Some(mode) = file.mode {
            let path = join(root, &file.relative_path);
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).io_context(&path)?;
        }
    }
    Ok(())
}

/// Folder dates change whenever something is put inside, so set them last.
pub fn set_dir_times(dst: &Path, inv: &Inventory, names: Names) -> TuckResult<()> {
    for (rel, mtime) in inv.dirs.iter().rev() {
        let path = join(dst, &names.of(rel));
        filetime::set_file_mtime(&path, *mtime).io_context(&path)?;
    }
    Ok(())
}

pub(crate) fn hash_uncached(path: &Path, report: &Tick) -> TuckResult<String> {
    let mut file = File::open(path).io_context(path)?;
    bypass_cache(&file);
    let size = file.metadata().io_context(path)?.len();
    let mut buf = vec![0u8; CHUNK_SIZE.min(size as usize + 1)];
    let mut hasher = blake3::Hasher::new();
    loop {
        let n = file.read(&mut buf).io_context(path)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        report(n as u64)?;
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Read every file back and compare it with the expected hash.
pub fn verify_files(root: &Path, expected: &[FileChecksum], names: Names, progress: Option<&dyn Progress>) -> TuckResult<()> {
    let checks: Vec<(PathBuf, &FileChecksum)> =
        expected.iter().map(|cs| (join(root, &names.of(&cs.relative_path)), cs)).collect();
    verify_paths(&checks, progress)
}

pub fn verify_paths(checks: &[(PathBuf, &FileChecksum)], progress: Option<&dyn Progress>) -> TuckResult<()> {
    run_parallel(checks, progress, |(path, _)| file_name(path, ""), |(path, cs), report| {
        let actual = hash_uncached(path, report)?;
        if actual != cs.hash {
            return Err(TuckError::ChecksumMismatch { path: path.clone(), expected: cs.hash.clone(), actual });
        }
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gate_keeps_to_its_limit_but_never_gets_stuck() {
        let gate = Gate::new(100);
        let (now, most) = (Mutex::new(0u64), Mutex::new(0u64));
        std::thread::scope(|s| {
            for size in [30, 60, 50, 500, 10, 90, 40, 20] {
                let (gate, now, most) = (&gate, &now, &most);
                s.spawn(move || {
                    gate.enter(size, &|_| Ok(())).unwrap();
                    {
                        let mut now = now.lock().unwrap();
                        *now += size;
                        let mut most = most.lock().unwrap();
                        assert!(*now <= 100 || size == 500 || *now == size, "{now}");
                        *most = (*most).max(*now);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    *now.lock().unwrap() -= size;
                    gate.leave(size);
                });
            }
        });
        assert_eq!(*most.lock().unwrap(), 500, "the big one still got through, alone");
        gate.enter(100, &|_| Ok(())).unwrap();
        assert!(gate.enter(1, &|_| Err(TuckError::Cancelled)).is_err(), "Stop works while waiting");
    }
}
