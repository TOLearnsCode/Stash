# CLAUDE.md

## Project overview

Stash is a macOS app (fork of Tuck) for moving files/folders to an external drive and putting them back later. The CLI and crates keep the name `tuck`. It's written in Rust as a Cargo workspace.

## Build & test

```bash
source "$HOME/.cargo/env"   # if cargo isn't in PATH
cargo check                 # type-check
cargo build                 # compile
cargo test                  # run all unit tests 
cargo run --bin tuck -- <command>  # run the CLI
```

All tests are in-module `#[cfg(test)]` blocks using `tempfile` for isolation. No external services or drives needed for tests.

## Architecture

**Cargo workspace** with three crates:
- `tuck-core` (library) — all business logic, no UI concerns. Returns `TuckResult<T>` everywhere.
- `tuck-cli` (binary) — thin CLI layer using clap, colored output, dialoguer prompts. Dispatches to `tuck-core`.
- `tuck-ffi` (staticlib) — UniFFI wrapper exposing `tuck-core` to Swift via FFI. Mirror types convert `PathBuf`→`String`, `DateTime<Utc>`→`i64`, etc. Includes `uniffi-bindgen` binary for generating Swift bindings.

### Key modules in tuck-core

- `error.rs` — `TuckError` enum, `IoContext` trait for wrapping `std::io::Error` with path info
- `manifest.rs` — JSON manifest (``.tuck-manifest.json`) on the drive root. Atomic writes via .tmp+rename.
- `checksum.rs` — BLAKE3 streaming hashes, 64KB chunks. Hash/verify functions accept `Option<&dyn Progress>`.
- `progress.rs` — `Progress` trait (`start_phase`, `advance`, `finish_phase`). Core modules accept `Option<&dyn Progress>` to report byte-level progress. CLI implements it with `indicatif` progress bars.
- `config.rs` — loads/saves `~/.config/tuck/config.json` with `default_prefix` and `default_drive`. CLI commands load config and use `resolve_prefix()`/`resolve_drive_name()` to merge CLI flags with config defaults (CLI flag wins).
- `drive.rs` — scans `/Volumes/`, filters boot volume symlinks. `resolve_drive(name, prefix)` is the main entry point. `DriveInfo` has `mount_path` (physical mount) and `root_path` (effective tuck root, = `mount_path` or `mount_path/prefix`). All other modules use `root_path`. Also provides `check_space()` for disk space validation (used by `plan_add` and `plan_restore`).
- `transfer.rs` — parallel copy (hashing while reading) and verify. Must carry over or refuse everything it finds, because the caller deletes the original.
- `sort.rs` — which folder each file goes in when the app sorts them
- `tidy.rs` — sorts what is already on the drive by renaming only. `ArchiveEntry.moving_to` is saved first, so an interrupted run is still found by `path_on`
- `rebuild.rs` — finds folders such as node_modules that can be left out of a copy, only when the person says so
- `scan.rs` — read-only search for old, rebuildable and duplicate files
- `tools.rs` — splits big tool folders (Ollama, caches, agent worktrees) into parts for the scan. `parts_to_bin` rechecks for unsaved work and shared model files right before anything goes to the Bin
- `protect.rs` — paths that must not be moved
- `copy.rs` — folder size and removal
- `pending.rs` — `PendingOperation` marker written to `.tuck-pending.json` before copy starts, cleared on success. If interrupted, the next command detects it and prompts cleanup. Handles both add (removes partial on drive) and restore (removes partial local copy).
- `archive.rs` — `plan_add` validates, `execute_add` does pending→copy and hash→verify→check source unchanged→manifest→clear pending
- `restore.rs` — `plan_restore` finds entry, `execute_restore` does pending→copy to a staging path→verify→swap into place→manifest→clear pending
- `update.rs` — self-update via GitHub Releases API. `check_for_update` compares local version against latest release. `execute_update` downloads the binary with progress reporting and atomically replaces the current executable. Uses `ureq` for HTTP.
- `verify.rs` — `verify_entry`/`verify_all` check stored checksums against files on drive (CLI). `recheck` is the parallel, stoppable version the app uses; it saves `checked_at` in the manifest
- The manifest also keeps `past`: what was put back or taken off the list, for the history

### FFI layer (tuck-ffi)

- `types.rs` — `Ffi*` mirror structs with `#[derive(uniffi::Record)]` and `From` impls in both directions
- `error.rs` — `FfiTuckError` enum with `#[derive(uniffi::Error)]`, converts from `TuckError`
- `progress.rs` — `FfiProgress` callback interface (`#[uniffi::export(callback_interface)]`) and `ProgressBridge` that implements core's `Progress` trait
- `functions.rs` — `#[uniffi::export]` free functions: `list_drives`, `resolve_drive`, `plan_add`, `execute_batch`, `sort_paths`, `scan_for_space`, `recheck_drive`, `parts_to_bin`, `plan_tidy`, `tidy_drive`, `find_rebuildable`, `files_to_download`, `path_size`, `synced_by_icloud`, `matches_archive`, `delete_local`, `restore_item`, `forget_missing`, `load_record`, `load_pending`, `cleanup_pending`

### macOS app (TuckApp/)

SwiftUI app (macOS 14.0+, no sandbox) in `TuckApp/`. Uses xcodegen (`project.yml`) to generate the Xcode project. Links against `libtuck_ffi.a` and the generated Swift bindings in `TuckApp/Generated/`.

- `StashModel.swift` — `@Observable` model: drives, queue, destination, moving, putting back, error wording
- `Cleaner.swift` — the "Free up space" screen's state: scan results, what is ticked, moving to the Bin (never deletes for good, never bins every copy of a duplicate)
- `CloudDownloads.swift` — asks iCloud for files ahead of the copy and evicts each one after it is copied, within the free space (`Gate` in `transfer.rs` does the same for the copy threads)
- `ProgressReporter.swift` — thread-safe `FfiProgress` implementation
- Views: `RootView` (tabs, light/dark), `AddView` (drop panel, queue, destination), `CheckView` (keep or delete, done), `MovingView`, `CleanView` (free up space), `DriveView`, `Style` (colours, buttons)
- `Demo.swift` — `STASH_SHOTS=<folder>` saves a picture of every screen; `STASH_TRY`/`STASH_DRIVE` also move real files and back. CI uses both.
- Long-running FFI calls run on background threads via `Task.detached`

### CLI commands (tuck-cli)

`add`, `restore`, `list`, `status`, `verify`, `update`, `config` — each in its own file under `src/commands/`. Shared helpers in `commands/mod.rs` include `CliProgress` (indicatif wrapper implementing `Progress` trait) and `check_pending` (detects interrupted operations).

### Release & distribution

- **GitHub Actions** (`.github/workflows/release.yml`) — on `v*` tag push, builds a universal macOS binary (aarch64 + x86_64 via `lipo`), publishes to GitHub Releases as `tuck-macos-universal`.
- **Install script** (`install.sh`) — `curl -fsSL .../install.sh | sh` downloads the latest release binary to `/usr/local/bin`.
- **Self-update** — `tuck update` checks the GitHub Releases API, downloads the new binary with progress, and atomically replaces itself.

### macOS app build

```bash
./build-ffi.sh              # build universal staticlib + generate Swift bindings
cd TuckApp && xcodegen generate  # regenerate .xcodeproj from project.yml
xcodebuild build -project TuckApp.xcodeproj -scheme TuckApp  # build the app
```

After changing Rust code, re-run `./build-ffi.sh` before rebuilding in Xcode. The script builds for both `aarch64-apple-darwin` and `x86_64-apple-darwin`, creates a universal binary via `lipo`, and runs `uniffi-bindgen` to generate `TuckApp/Generated/tuck_ffi.swift`.

## Conventions

- All paths stored in the manifest are canonicalized (absolute, symlinks resolved)
- Archive path on drive = drive root_path + original path with leading `/` stripped (root_path = mount_path when no prefix, mount_path/prefix otherwise)
- Error handling: library returns `TuckResult<T>`, CLI maps `TuckError::exit_code()` to process exit codes (0=ok, 1=general, 2=drive, 3=checksum, 4=cancelled)
- Disk space: `plan_add` checks drive space, `plan_restore` checks local disk space (finds nearest existing ancestor if target doesn't exist yet). Uses `fs2::available_space`.
- Symlinks within archived directories are recorded in the manifest and re-created on restore
- Progress reporting: core functions accept `Option<&dyn Progress>`, pass `None` in tests. CLI passes `Some(&CliProgress)` for user-facing operations

## Testing with a fake drive

Unit tests use `tempfile::TempDir`. For manual CLI testing, create a directory under `/Volumes/`:
```bash
sudo mkdir /Volumes/TestDrive
# ... run tuck commands with --drive TestDrive ...
sudo rm -rf /Volumes/TestDrive
```
