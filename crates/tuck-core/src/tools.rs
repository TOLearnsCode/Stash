//! Big folders that belong to tools, split into parts a person can decide on:
//! one AI model, one app's cache, one copy of a project made for an AI agent.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{TuckError, TuckResult};

pub struct Piece {
    pub path: PathBuf,
    pub name: String,
    pub note: String,
    pub can_bin: bool,
    /// Set when the size on disk is not simply that of `path`.
    pub size: Option<u64>,
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn piece(path: PathBuf, name: String, note: &str, can_bin: bool) -> Piece {
    Piece { path, name, note: note.into(), can_bin, size: None }
}

// --- Ollama ---

/// The files a model is made of. Models can share them.
fn blobs(manifest: &Path) -> Option<Vec<PathBuf>> {
    let models = manifest.ancestors().find(|p| p.ends_with("manifests"))?.parent()?;
    let json: serde_json::Value = serde_json::from_slice(&fs::read(manifest).ok()?).ok()?;
    let parts = json["layers"].as_array()?.iter().chain([&json["config"]]);
    parts
        .map(|part| {
            let hash = part["digest"].as_str()?.strip_prefix("sha256:")?;
            // It becomes part of a path, so it has to be just a hash.
            (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| models.join("blobs").join(format!("sha256-{hash}")))
        })
        .collect()
}

fn manifests(models: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(models.join("manifests"))
        .sort_by_file_name()
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.into_path())
        .collect()
}

fn is_model(path: &Path) -> bool {
    path.to_string_lossy().contains("/.ollama/models/manifests/")
}

fn ollama_models(models: &Path) -> Vec<Piece> {
    manifests(models)
        .into_iter()
        .filter_map(|manifest| {
            let size = blobs(&manifest)?.iter().filter_map(|b| b.metadata().ok()).map(|m| m.len()).sum();
            let rel = manifest.strip_prefix(models.join("manifests")).ok()?.to_string_lossy().into_owned();
            let rel = rel.strip_prefix("registry.ollama.ai/").unwrap_or(&rel);
            let rel = rel.strip_prefix("library/").unwrap_or(rel);
            let name = rel.rsplit_once('/').map_or(rel.to_string(), |(model, tag)| format!("{model}:{tag}"));
            let note = "AI model for Ollama. You can download it again, unless you made it yourself".into();
            Some(Piece { path: manifest, name, note, can_bin: true, size: Some(size) })
        })
        .collect()
}

// --- Copies of projects ---

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Why a git worktree can't go yet, or None if everything in it is also in the
/// main project.
fn unsaved_work(dir: &Path) -> Option<&'static str> {
    const UNKNOWN: &str = "Couldn't check this for unsaved work, so it stays";
    match git(dir, &["status", "--porcelain", "--untracked-files=normal"]) {
        None => return Some(UNKNOWN),
        Some(changes) if !changes.is_empty() => return Some("Has changes that aren't saved in git"),
        Some(_) => {}
    }
    match git(dir, &["branch", "--all", "--contains", "HEAD", "--format=%(refname)"]) {
        None => Some(UNKNOWN),
        Some(branches) if !branches.lines().any(|b| b.starts_with("refs/")) => Some("Has commits that aren't on any branch"),
        Some(_) => None,
    }
}

/// A worktree has a `.git` file that points at the main project. A `.git`
/// folder would be the only copy of a project's history.
fn is_worktree(dir: &Path) -> bool {
    dir.join(".git").is_file()
}

fn worktrees(root: &Path) -> Vec<Piece> {
    let mut found = Vec::new();
    for project in children(root) {
        let copies = if is_worktree(&project) { vec![project.clone()] } else { children(&project) };
        for copy in copies.into_iter().filter(|c| is_worktree(c)) {
            let name = copy.strip_prefix(root).unwrap_or(&copy).to_string_lossy().replace('/', " / ");
            let problem = unsaved_work(&copy);
            let has_env = fs::read_dir(&copy).is_ok_and(|e| e.flatten().any(|e| e.file_name().to_string_lossy().starts_with(".env")));
            let note = match problem {
                Some(why) => why.to_string(),
                None if has_env => "Project copy made for an AI agent. The code is saved in git, but check its .env file".into(),
                None => "Project copy made for an AI agent. Everything in it is saved in git".into(),
            };
            found.push(Piece { path: copy, name, note, can_bin: problem.is_none(), size: None });
        }
    }
    found
}

/// Whether it is one of the worktrees this module lists.
fn is_listed_worktree(path: &Path) -> bool {
    path.to_string_lossy().contains("/worktrees/") && is_worktree(path)
}

// --- Leftovers ---

/// Hidden folders that hold keys, settings or programs other things rely on,
/// however long ago they were last touched.
const ESSENTIAL: &[&str] = &[
    ".Trash", ".ssh", ".gnupg", ".config", ".local", ".aws", ".azure", ".kube", ".docker", ".cache", ".cups", ".zsh_sessions",
    ".oh-my-zsh", ".cargo", ".rustup", ".bun", ".nvm", ".pyenv", ".rbenv", ".volta", ".deno", ".sdkman", ".gradle", ".m2", ".npm",
    ".swiftpm", ".git", ".password-store", ".1password", ".android",
];

/// How long a tool has to go unused before its folder counts as left behind.
pub const LEFTOVER_DAYS: u64 = 90;

/// A hidden folder in the home folder whose tool has not touched it for
/// months. Nothing is looking for it, so it can move to a drive. If any part
/// can't be read, or is recent, the answer is no.
pub fn is_leftover(path: &Path, home: &Path) -> bool {
    let name = file_name(path);
    // Python environments have their own place written into them.
    if path.parent() != Some(home) || !name.starts_with('.') || ESSENTIAL.contains(&name.as_str()) || path.join("pyvenv.cfg").exists() {
        return false;
    }
    if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let limit = std::time::Duration::from_secs(LEFTOVER_DAYS * 86_400);
    let is_old = |t: std::io::Result<std::time::SystemTime>| t.is_ok_and(|t| t.elapsed().is_ok_and(|age| age >= limit));
    let mut files = 0;
    for entry in walkdir::WalkDir::new(path) {
        let Some(meta) = entry.ok().and_then(|e| e.metadata().ok()) else { return false };
        if meta.is_file() {
            files += 1;
            // `created` is left out: updating macOS or moving to a new Mac resets it.
            if !is_old(meta.modified()) || !is_old(meta.accessed()) {
                return false;
            }
        }
    }
    files > 0
}

// --- Everything together ---

/// The parts of a tool's folder worth choosing between. Empty if it is best
/// seen as a whole.
pub fn pieces(home: &Path, folder: &Path) -> Vec<Piece> {
    let Some(rel) = folder.strip_prefix(home).ok().and_then(Path::to_str) else { return Vec::new() };
    match rel {
        ".ollama/models" => ollama_models(folder),
        ".t3" | ".codex" | ".cursor" => worktrees(&folder.join("worktrees")),
        "Library/Caches" => children(folder)
            .into_iter()
            .map(|p| {
                let name = file_name(&p);
                let apple = name.starts_with("com.apple.") || name == "CloudKit" || name == "FamilyCircle";
                let note = if apple { "macOS looks after this one itself" } else { "App cache. Quit the app first" };
                piece(p, name, note, !apple)
            })
            .collect(),
        ".cache" => {
            let mut found = Vec::new();
            for dir in children(folder) {
                if file_name(&dir) != "huggingface" {
                    let name = file_name(&dir);
                    found.push(piece(dir, name, "Tool cache. Downloaded or made again when it's needed", true));
                    continue;
                }
                for model in children(&dir.join("hub")) {
                    let raw = file_name(&model);
                    let Some((kind, name)) = raw.split_once("--") else { continue };
                    let note = if kind == "datasets" { "Data set from Hugging Face. Downloads again when it's needed" } else { "AI model from Hugging Face. Downloads again when it's needed" };
                    let name = name.replacen("--", "/", 1);
                    found.push(piece(model, name, note, true));
                }
            }
            found
        }
        _ if folder.join("pyvenv.cfg").is_file() => {
            vec![piece(folder.into(), file_name(folder), "Python environment. You'd have to set it up again to use it", true)]
        }
        _ => Vec::new(),
    }
}

/// What a tool's folder is, for when it can't be cleared here.
pub fn describe(folder: &Path) -> &'static str {
    match file_name(folder).as_str() {
        ".vscode" => "VS Code extensions. Uninstall ones you don't use in VS Code",
        ".cursor" => "Cursor extensions and settings. Clear them in Cursor",
        ".claude" | ".codex" | ".gemini" | ".antigravity" | ".t3" | ".qwen" | ".kimi-code" => "Settings, logins and chat history. Best left alone",
        ".local" => "Programs and data that tools installed. Best left alone",
        ".rustup" => "Rust itself. Remove versions with: rustup toolchain uninstall",
        ".docker" => "Docker settings. Clean up inside Docker",
        _ => "Hidden folder. A tool you installed keeps its files here",
    }
}

/// Everything that has to go to the Bin for `chosen` to be gone. Checks again
/// that nothing unsaved is lost, because time has passed since the scan.
pub fn parts_to_bin(chosen: &[PathBuf]) -> TuckResult<Vec<(PathBuf, Vec<PathBuf>)>> {
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let mut result = Vec::new();
    for path in chosen {
        let mut parts = vec![path.clone()];
        if is_model(path) {
            let models = path.ancestors().find(|p| p.ends_with("models")).unwrap_or(path);
            // Files that a model which stays still needs.
            let mut needed: HashSet<PathBuf> = HashSet::new();
            for other in manifests(models).into_iter().filter(|m| !chosen.contains(m)) {
                let files = blobs(&other).ok_or_else(|| {
                    TuckError::Other(format!("Can't tell which files {} needs, so no models were removed. Use ollama rm instead.", file_name(&other)))
                })?;
                needed.extend(files);
            }
            for blob in blobs(path).unwrap_or_default() {
                if !needed.contains(&blob) && blob.exists() && taken.insert(blob.clone()) {
                    parts.push(blob);
                }
            }
        } else if is_listed_worktree(path) {
            if let Some(why) = unsaved_work(path) {
                return Err(TuckError::Other(format!("{}: {}. Nothing was moved.", file_name(path), why.to_lowercase())));
            }
        }
        result.push((path.clone(), parts));
    }
    Ok(result)
}
