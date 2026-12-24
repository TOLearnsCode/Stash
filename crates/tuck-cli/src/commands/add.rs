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
    let plan = archive::plan_add(Path::new(path), &drive, force)?;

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
