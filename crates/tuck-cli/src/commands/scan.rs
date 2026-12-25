use std::path::PathBuf;

use colored::Colorize;
use humansize::{format_size, DECIMAL};
use tuck_core::error::TuckError;
use tuck_core::scan::{self, Item, ScanOptions};

use super::CliProgress;

fn section(title: &str, items: &[Item], top: usize) {
    if items.is_empty() {
        return;
    }
    let total: u64 = items.iter().map(|i| i.size).sum();
    println!("\n{} ({})", title.bold(), format_size(total, DECIMAL));
    for i in items.iter().take(top) {
        let detail = if i.note.is_empty() { format!("untouched for {} days", i.idle_days) } else { i.note.to_string() };
        let name = i.name.clone().unwrap_or_else(|| i.path.display().to_string());
        println!("  {:>9}  {}  {}", format_size(i.size, DECIMAL), name, detail.dimmed());
    }
    if items.len() > top {
        println!("  ...and {} more. Use --top to see them.", items.len() - top);
    }
}

pub fn run(path: Option<&str>, days: u64, min_mb: u64, top: usize) -> Result<(), TuckError> {
    let home = std::env::var_os("HOME").map(PathBuf::from).and_then(|h| h.canonicalize().ok());
    let root = match path {
        Some(p) => PathBuf::from(p),
        None => home.clone().ok_or_else(|| TuckError::Other("Can't find your home folder. Pass a path.".into()))?,
    };
    let opts = ScanOptions { root, home, older_than_days: days, min_size: min_mb * 1_000_000 };
    let r = scan::scan(&opts, Some(&CliProgress::new()))?;

    section("Old, good to move to your drive", &r.old, top);
    section("Can be rebuilt or downloaded again", &r.rebuildable, top);
    section("Your call: clear them if you don't need them", &r.choose, top);
    section("Left behind by tools you stopped using, can move", &r.leftover, top);
    section("Best left alone", &r.check, top);
    if !r.duplicates.is_empty() {
        println!("\n{}", "Exact duplicates".bold());
        for g in r.duplicates.iter().take(top) {
            println!("  {} each:", format_size(g.size, DECIMAL));
            for p in &g.paths {
                println!("    {}", p.display());
            }
        }
    }
    if r.old.is_empty() && r.rebuildable.is_empty() && r.choose.is_empty() && r.leftover.is_empty() && r.check.is_empty() && r.duplicates.is_empty() {
        println!("Nothing over {min_mb} MB stood out.");
    }
    if r.unreadable > 0 {
        println!("\n{} item(s) couldn't be read. To include them, give your terminal Full Disk Access in System Settings.", r.unreadable);
    }
    println!("\nThis only looked. Nothing was moved or deleted.");
    if let Some(i) = r.old.first() {
        println!("To move one: tuck add \"{}\"", i.path.display());
    }
    Ok(())
}
