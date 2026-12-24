//! Find what is using space. Read-only: nothing here changes or deletes files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{IoContext, TuckError, TuckResult};
use crate::progress::Progress;
use crate::protect::protected_reason;
use crate::transfer::{hash_uncached, run_parallel};

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub root: PathBuf,
    pub home: Option<PathBuf>,
    pub older_than_days: u64,
    pub min_size: u64,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub path: PathBuf,
    /// Space used on disk, which is less than the file size for cloud-only files.
    pub size: u64,
    /// Days since anything inside was changed or opened, as far as is known.
    pub idle_days: u64,
    pub note: &'static str,
    /// False for things that have to be cleared inside an app or tool.
    pub can_bin: bool,
}

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub size: u64,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Default)]
pub struct ScanReport {
    /// Untouched for a long time: good candidates for the external drive.
    pub old: Vec<Item>,
    /// Can be downloaded or built again.
    pub rebuildable: Vec<Item>,
    /// Large, but needs a decision or has to be handled inside an app.
    pub check: Vec<Item>,
    pub duplicates: Vec<DuplicateGroup>,
    /// Folders macOS would not let us read.
    pub unreadable: usize,
}

enum Spot {
    /// Can be downloaded or built again, and is safe to put in the Bin whole.
    Rebuildable,
    /// Same, but best cleared by the app or tool itself.
    ClearElsewhere,
    Check,
}
use Spot::*;

/// Known places in the home folder.
const HOME_SPOTS: &[(&str, Spot, &str)] = &[
    (".Trash", ClearElsewhere, "Bin. Empty it in Finder"),
    ("Library/Caches", ClearElsewhere, "app caches. Clear them inside each app"),
    ("Library/Developer/Xcode/DerivedData", Rebuildable, "Xcode build files. Quit Xcode first"),
    ("Library/Developer/Xcode/iOS DeviceSupport", Rebuildable, "Xcode re-creates this when a device connects"),
    (".npm", Rebuildable, "npm download cache"),
    (".cache", ClearElsewhere, "tool caches. Can include AI models you downloaded"),
    (".cargo/registry", Rebuildable, "Rust download cache"),
    (".gradle/caches", Rebuildable, "Gradle cache"),
    ("Library/Developer/Xcode/Archives", Check, "Xcode archives. Keep any for apps you have released"),
    ("Library/Developer/CoreSimulator", Check, "iPhone simulators. Remove unused ones in Xcode"),
    ("Library/Application Support/MobileSync/Backup", Check, "iPhone/iPad backups. May be your only backup. Manage in Finder"),
    ("Library/Messages/Attachments", Check, "message attachments. Delete inside Messages only"),
    ("Library/Containers/com.docker.docker", Check, "Docker data. Clean up inside Docker"),
    (".ollama/models", Check, "local AI models. Remove with: ollama rm <name>"),
];

/// Outside the home folder. Xcode keeps downloaded simulators in one of these.
const SYSTEM_SPOTS: &[(&str, &str)] = &[
    ("/Library/Developer/CoreSimulator/Images", "iPhone simulators. Delete old ones in Xcode, Settings, Components"),
    ("/System/Library/AssetsV2/com_apple_MobileAsset_iOSSimulatorRuntime", "iPhone simulators. Delete old ones in Xcode, Settings, Components"),
];

const PACKAGES: &[&str] = &[
    "photoslibrary", "musiclibrary", "tvlibrary", "app", "fcpbundle", "logicx", "band", "imovielibrary",
    "pages", "numbers", "key", "bundle", "sparsebundle", "utm", "xcodeproj",
];

fn junk_note(dir: &Path, name: &str) -> Option<&'static str> {
    let parent = dir.parent()?;
    match name {
        "node_modules" if parent.join("package.json").exists() => Some("run npm install to get it back"),
        "target" if parent.join("Cargo.toml").exists() => Some("Rust build files"),
        ".venv" | "venv"
            if dir.join("pyvenv.cfg").exists()
                && (parent.join("requirements.txt").exists() || parent.join("pyproject.toml").exists()) =>
        {
            Some("Python environment. Re-create from requirements")
        }
        "Pods" if parent.join("Podfile").exists() => Some("run pod install to get it back"),
        ".next" if parent.join("package.json").exists() => Some("Next.js build files"),
        _ => None,
    }
}

fn disk_size(meta: &fs::Metadata) -> u64 {
    meta.blocks() * 512
}

fn secs(t: std::io::Result<SystemTime>) -> u64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

fn last_touched(meta: &fs::Metadata) -> u64 {
    // `created` covers old files that were copied to this Mac recently.
    secs(meta.modified()).max(secs(meta.accessed())).max(secs(meta.created()))
}

#[derive(Default)]
struct Subtree {
    size: u64,
    newest: u64,
    /// False if a part could not be read, so its age is unknown.
    complete: bool,
}

struct Scanner<'a> {
    opts: &'a ScanOptions,
    now: u64,
    device: u64,
    seen_links: HashSet<u64>,
    by_size: HashMap<u64, Vec<PathBuf>>,
    report: ScanReport,
    progress: Option<&'a dyn Progress>,
}

impl Scanner<'_> {
    fn stopped(&self) -> bool {
        self.progress.is_some_and(|p| p.cancelled())
    }

    fn idle_days(&self, newest: u64) -> u64 {
        self.now.saturating_sub(newest) / 86_400
    }

    fn item(&self, path: &Path, t: &Subtree, note: &'static str) -> Item {
        Item { path: path.to_path_buf(), size: t.size, idle_days: self.idle_days(t.newest), note, can_bin: true }
    }

    fn is_old(&self, t: &Subtree) -> bool {
        t.complete && t.size >= self.opts.min_size && self.idle_days(t.newest) >= self.opts.older_than_days
    }

    fn file_size(&mut self, meta: &fs::Metadata) -> u64 {
        if meta.nlink() > 1 && !self.seen_links.insert(meta.ino()) {
            return 0;
        }
        disk_size(meta)
    }

    /// Size and age only.
    fn measure(&mut self, path: &Path) -> Subtree {
        let mut t = Subtree { complete: true, ..Default::default() };
        for entry in walkdir::WalkDir::new(path).follow_links(false).same_file_system(true) {
            if self.stopped() {
                break;
            }
            let Some(meta) = entry.ok().and_then(|e| e.metadata().ok()) else {
                t.complete = false;
                self.report.unreadable += 1;
                continue;
            };
            if meta.is_file() {
                t.size += self.file_size(&meta);
                t.newest = t.newest.max(last_touched(&meta));
            }
        }
        t
    }

    fn look_at(&mut self, path: &Path, kind: &Spot, note: &'static str) {
        if !path.is_dir() || self.stopped() {
            return;
        }
        let t = self.measure(path);
        if t.size < self.opts.min_size {
            return;
        }
        let item = Item { can_bin: matches!(kind, Rebuildable), ..self.item(path, &t, note) };
        if matches!(kind, Check) { self.report.check.push(item) } else { self.report.rebuildable.push(item) }
    }

    /// Returns the subtree's totals and the old items found inside it. If the
    /// whole folder is old, the caller reports the folder instead of its parts.
    fn visit(&mut self, dir: &Path) -> (Subtree, Vec<Item>) {
        let mut total = Subtree { complete: true, ..Default::default() };
        let mut found = Vec::new();
        let Ok(entries) = fs::read_dir(dir) else {
            self.report.unreadable += 1;
            total.complete = false;
            return (total, found);
        };
        if let (Some(p), Some(name)) = (self.progress, dir.file_name()) {
            p.file(&name.to_string_lossy());
        }
        let is_home = self.opts.home.as_deref() == Some(dir);
        for entry in entries.flatten() {
            if self.stopped() {
                break;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                total.complete = false;
                continue;
            };
            if meta.file_type().is_symlink() || meta.dev() != self.device {
                continue;
            }
            if is_home && (name.starts_with('.') || name == "Library") {
                continue; // only the known spots in here are looked at
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            let (sub, mut items) = if meta.is_dir() {
                if let Some(note) = junk_note(&path, &name) {
                    let t = self.measure(&path);
                    if t.size >= self.opts.min_size {
                        let item = self.item(&path, &t, note);
                        self.report.rebuildable.push(item);
                    }
                    // Not counted in the parent, so sizes don't overlap.
                    total.complete &= t.complete;
                    continue;
                } else if PACKAGES.contains(&ext.as_str()) || name.starts_with('.') {
                    (self.measure(&path), Vec::new())
                } else {
                    self.visit(&path)
                }
            } else if meta.is_file() {
                let size = self.file_size(&meta);
                if size >= self.opts.min_size {
                    self.by_size.entry(meta.len()).or_default().push(path.clone());
                }
                (Subtree { size, newest: last_touched(&meta), complete: true }, Vec::new())
            } else {
                continue;
            };
            total.size += sub.size;
            total.newest = total.newest.max(sub.newest);
            total.complete &= sub.complete;

            let protected = protected_reason(&path, self.opts.home.as_deref()).is_some();
            if ext == "photoslibrary" && sub.size >= self.opts.min_size {
                let item = self.item(&path, &sub, "Photos library. Move it by hand, then re-select it in Photos");
                self.report.check.push(Item { can_bin: false, ..item });
            } else if matches!(ext.as_str(), "dmg" | "pkg") && meta.is_file() && sub.size >= self.opts.min_size {
                let item = self.item(&path, &sub, "installer. Not needed once the app is installed");
                self.report.rebuildable.push(item);
            } else if !protected && self.is_old(&sub) {
                items = vec![self.item(&path, &sub, "")];
            }
            found.append(&mut items);
        }
        (total, found)
    }
}

/// Spotlight knows when a file was last opened; file dates alone often don't.
/// Returns false if Spotlight can't say.
#[cfg(target_os = "macos")]
fn opened_recently(path: &Path, days: u64) -> bool {
    use std::process::Command;
    if path.is_dir() {
        let query = format!("kMDItemLastUsedDate >= $time.today(-{days})");
        return Command::new("mdfind")
            .arg("-onlyin").arg(path).arg(query)
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    }
    let Ok(out) = Command::new("mdls")
        .args(["-raw", "-name", "kMDItemLastUsedDate"]).arg(path).output() else { return false };
    let text = String::from_utf8_lossy(&out.stdout);
    chrono::DateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M:%S %z")
        .is_ok_and(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_days() < days as i64)
}

#[cfg(not(target_os = "macos"))]
fn opened_recently(_: &Path, _: u64) -> bool {
    false
}

pub fn scan(opts: &ScanOptions, progress: Option<&dyn Progress>) -> TuckResult<ScanReport> {
    let root = opts.root.canonicalize().io_context(&opts.root)?;
    let device = fs::metadata(&root).io_context(&root)?.dev();
    let mut s = Scanner {
        opts,
        now: secs(Ok(SystemTime::now())),
        device,
        seen_links: HashSet::new(),
        by_size: HashMap::new(),
        report: ScanReport::default(),
        progress,
    };
    if let Some(p) = progress {
        p.start_phase("Looking through your files", 0);
    }
    let (_, old) = s.visit(&root);
    if opts.home.as_deref() == Some(root.as_path()) {
        for (rel, kind, note) in HOME_SPOTS {
            s.look_at(&root.join(rel), kind, note);
        }
        for (path, note) in SYSTEM_SPOTS {
            s.look_at(Path::new(path), &Check, note);
        }
        // Other hidden folders belong to tools, and some are huge.
        for entry in fs::read_dir(&root).io_context(&root)?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let known = HOME_SPOTS.iter().any(|(spot, ..)| spot.split('/').next() == Some(name.as_str()));
            if name.starts_with('.') && !known && entry.file_type().is_ok_and(|t| t.is_dir()) {
                s.look_at(&entry.path(), &Check, "hidden folder. A tool you installed keeps its files here");
            }
        }
    }
    if s.stopped() {
        return Err(TuckError::Cancelled);
    }
    let mut report = s.report;
    report.old = old.into_iter().filter(|i| !opened_recently(&i.path, opts.older_than_days)).collect();
    if let Some(p) = progress {
        p.finish_phase();
    }

    // Same size first, then compare contents.
    let same_size: Vec<(u64, PathBuf)> = s.by_size.into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .flat_map(|(size, paths)| paths.into_iter().map(move |p| (size, p)))
        .collect();
    if let Some(p) = progress {
        p.start_phase("Comparing possible duplicates", same_size.iter().map(|(s, _)| s).sum());
    }
    // A file that can't be read is left out, not a reason to stop.
    let hashes = run_parallel(&same_size, progress, |(_, path)| path.file_name().unwrap_or_default().to_string_lossy().into_owned(), |(_, path), report| Ok(hash_uncached(path, report).ok()))?;
    if let Some(p) = progress {
        p.finish_phase();
    }
    let mut groups: HashMap<(u64, String), Vec<PathBuf>> = HashMap::new();
    for ((size, path), hash) in same_size.into_iter().zip(hashes) {
        if let Some(hash) = hash {
            groups.entry((size, hash)).or_default().push(path);
        }
    }
    report.duplicates = groups.into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|((size, _), mut paths)| { paths.sort(); DuplicateGroup { size, paths } })
        .collect();

    for list in [&mut report.old, &mut report.rebuildable, &mut report.check] {
        list.sort_by(|a, b| b.size.cmp(&a.size).then(a.path.cmp(&b.path)));
    }
    report.duplicates.sort_by_key(|g| std::cmp::Reverse(g.size * (g.paths.len() as u64 - 1)));
    Ok(report)
}
