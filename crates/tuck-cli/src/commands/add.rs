use std::path::Path;

use colored::Colorize;
use dialoguer::Confirm;
use humansize::{format_size, BINARY};
use tuck_core::archive;
use tuck_core::config::Config;
use tuck_core::error::TuckError;
use tuck_core::protect;

use super::CliProgress;

pub fn run(
    path: &str,
    drive_name: Option<&str>,
    prefix: Option<&str>,
    dry_run: bool,
    no_confirm: bool,
    keep_local: bool,
    force: bool,
) -> Result<(), TuckError> {
    let config = Config::load()?;
    let drive = super::resolve_drive_interactive(&config, drive_name, prefix)?;
    super::check_pending(&drive.root_path)?;
    let plan = match archive::plan_add(Path::new(path), &drive, force) {
        Err(TuckError::AlreadyExists(original)) if !dry_run => {
            return finish_earlier_copy(&original, &drive, no_confirm, keep_local)
        }
        other => other?,
    };

    let kind = if plan.is_directory { "directory" } else { "file" };
    let size = format_size(plan.size_bytes, BINARY);

    println!(
        "{} {} ({}, {})",
        "Archive:".bold(),
        plan.original_path.display(),
        kind,
        size
    );
    println!(
        "{} {}",
        "     To:".bold(),
        plan.archive_path.display()
    );

    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if !keep_local && protect::synced_by_icloud(&plan.original_path, home.as_deref()) {
        println!(
            "{} this looks synced with iCloud. Moving it off this Mac also removes it from iCloud and your other Apple devices.",
            "Warning:".yellow().bold()
        );
    }

    if dry_run {
        println!("{}", "Dry run — no changes made.".yellow());
        return Ok(());
    }

    if !no_confirm {
        let msg = if keep_local {
            "Copy to external drive?"
        } else {
            "Copy to external drive and delete local copy?"
        };
        let confirmed = Confirm::new()
            .with_prompt(msg)
            .default(false)
            .interact()
            .map_err(|e| TuckError::Other(e.to_string()))?;
        if !confirmed {
            return Err(TuckError::Cancelled);
        }
    }

    let progress = CliProgress::new();
    let started = std::time::Instant::now();
    let checksums = archive::execute_add(&plan, Some(&progress))?;
    let took = started.elapsed();

    println!(
        "  {} file(s) archived, all checksums verified.",
        checksums.len().to_string().bold()
    );
    super::print_speed(plan.size_bytes, took);

    if !keep_local {
        archive::delete_local(&plan.original_path)?;
        println!(
            "  Local copy {}.",
            "deleted".red()
        );
    }

    println!("{}", "Archived successfully.".green().bold());
    Ok(())
}

/// The path was copied before with its original kept. Check the two are still
/// identical, then only the delete is left to do.
fn finish_earlier_copy(
    original: &Path,
    drive: &tuck_core::drive::DriveInfo,
    no_confirm: bool,
    keep_local: bool,
) -> Result<(), TuckError> {
    println!("{} is already on the drive. Comparing the two copies.", original.display());
    if !archive::matches_archive(original, drive, Some(&CliProgress::new()))? {
        return Err(TuckError::Other(
            "A different version of this is already on the drive. Nothing was changed. Rename yours to keep both, or use --force to replace the one on the drive.".into(),
        ));
    }
    println!("  They are identical.");
    if keep_local {
        return Ok(());
    }
    if !no_confirm {
        let confirmed = Confirm::new()
            .with_prompt("Delete the local copy?")
            .default(false)
            .interact()
            .map_err(|e| TuckError::Other(e.to_string()))?;
        if !confirmed {
            return Err(TuckError::Cancelled);
        }
    }
    archive::delete_local(original)?;
    println!("  Local copy {}.", "deleted".red());
    Ok(())
}
