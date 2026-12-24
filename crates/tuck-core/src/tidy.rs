//! Sorting what is already on the drive into folders by type. Items are only
//! renamed, never copied or deleted, and only the ones Stash knows about.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::archive::{exists, free_path};
use crate::drive::{drive_name, DriveInfo};
use crate::error::{IoContext, TuckResult};
use crate::manifest::{ArchiveEntry, Manifest};
use crate::sort::{item_kind, sort_items, ItemKind, TYPE_FOLDERS};
use crate::transfer;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub original_path: PathBuf,
    /// The folder on the drive it goes to, such as "Audio/Wizkid".
    pub folder: String,
}

enum Place {
    /// Mirrors the Mac, as in "Users/me/Documents".
    Mirrored,
    /// Directly in a folder such as "Audio".
    Loose,
    /// Already grouped, or somewhere the person chose.
    Settled,
}

fn place(entry: &ArchiveEntry, root: &Path) -> Place {
    let path = entry.path_on(root);
    let Ok(rel) = path.strip_prefix(root) else { return Place::Settled };
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    match parts.as_slice() {
        [first, ..] if first == "Users" || first == "Volumes" => Place::Mirrored,
        [first, _] if TYPE_FOLDERS.contains(&first.as_ref()) => Place::Loose,
        _ => Place::Settled,
    }
}

/// What tidying would do. Changes nothing.
pub fn plan_tidy(drive: &DriveInfo) -> TuckResult<Vec<Move>> {
    let root = &drive.root_path;
    let manifest = Manifest::load(root)?;
    let paths: Vec<PathBuf> = manifest.entries.iter().map(|e| e.path_on(root)).collect();
    // One item inside another can't be moved without breaking the other.
    let tangled = |i: usize| {
        paths.iter().enumerate().any(|(j, p)| i != j && (p.starts_with(&paths[i]) || paths[i].starts_with(p)))
    };
    let here: Vec<(usize, &ArchiveEntry)> =
        manifest.entries.iter().enumerate().filter(|&(i, _)| exists(&paths[i]) && !tangled(i)).collect();
    let items: Vec<(String, ItemKind)> = here
        .iter()
        .map(|&(i, e)| (e.original_path.file_name().unwrap_or_default().to_string_lossy().into_owned(), item_kind(&paths[i])))
        .collect();
    Ok(here
        .iter()
        .zip(sort_items(&items))
        .filter(|((_, entry), folder)| match place(entry, root) {
            Place::Mirrored => true,
            // Only to join a group. Being put in "Images" was fine otherwise.
            Place::Loose => folder.contains('/') && {
                let path = entry.path_on(root);
                path.parent().and_then(Path::file_name).is_some_and(|p| folder.split('/').next() == p.to_str())
            },
            Place::Settled => false,
        })
        .map(|((_, entry), folder)| Move { original_path: entry.original_path.clone(), folder })
        .collect())
}

/// Moves everything `plan_tidy` lists. Returns the items that could not be
/// moved, which stay where they were.
pub fn tidy(drive: &DriveInfo) -> TuckResult<Vec<PathBuf>> {
    let root = &drive.root_path;
    let moves = plan_tidy(drive)?;
    let mut manifest = Manifest::load(root)?;
    // Settle anything an earlier, interrupted run left halfway.
    for entry in manifest.entries.iter_mut().filter(|e| e.moving_to.is_some()) {
        entry.location = relative(&entry.path_on(root), root);
        entry.moving_to = None;
    }

    // Write down where everything is going before the first one moves, so the
    // record is right whenever this stops.
    let mut taken = HashSet::new();
    let mut steps = Vec::new();
    for m in &moves {
        let Some(entry) = manifest.entries.iter_mut().find(|e| e.original_path == m.original_path) else { continue };
        let from = entry.path_on(root);
        let name = m.original_path.file_name().unwrap_or_default().to_string_lossy();
        let to = free_path(&root.join(drive_name(&m.folder)).join(drive_name(&name)), &taken);
        taken.insert(to.to_string_lossy().to_lowercase());
        entry.location = relative(&from, root);
        entry.moving_to = relative(&to, root);
        steps.push((m.original_path.clone(), from, to));
    }
    manifest.save(root)?;

    let mut stuck = Vec::new();
    for (original, from, to) in &steps {
        let moved = to
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| if exists(to) { Err(std::io::ErrorKind::AlreadyExists.into()) } else { fs::rename(from, to) });
        if moved.is_err() {
            // Unplugged: the record already covers both places.
            fs::symlink_metadata(root).io_context(root)?;
            stuck.push(original.clone());
        }
    }
    transfer::flush_drive(root, &[])?;

    for entry in manifest.entries.iter_mut().filter(|e| e.moving_to.is_some()) {
        entry.location = relative(&entry.path_on(root), root);
        entry.moving_to = None;
    }
    manifest.save(root)?;
    for (_, from, _) in &steps {
        remove_empty_parents(from, root);
    }
    Ok(stuck)
}

fn relative(path: &Path, root: &Path) -> Option<String> {
    path.strip_prefix(root).ok().map(|p| p.to_string_lossy().into_owned())
}

/// Removes folders that are now empty, apart from Finder's own files.
fn remove_empty_parents(path: &Path, root: &Path) {
    for dir in path.ancestors().skip(1).take_while(|d| *d != root && d.starts_with(root)) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let left: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        if left.iter().any(|p| p.file_name().is_none_or(|n| n != ".DS_Store")) {
            return;
        }
        for litter in left {
            let _ = fs::remove_file(litter);
        }
        if fs::remove_dir(dir).is_err() {
            return;
        }
    }
}
