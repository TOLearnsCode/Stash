# Command line and developer guide

Stash is built on [Tuck](https://github.com/legendword/tuck), and the command is still called `tuck`.

## Usage

### Archive a file or folder

```bash
tuck add ~/Documents/BigProject --drive MyDrive
```

This will:
1. Copy to the drive, several files at once, hashing each one (BLAKE3) as it is read
2. Read the copy back and compare the hashes
3. Check nothing in the original changed meanwhile
4. Delete the local copy

Flags:
- `--drive <name>`: specify drive (auto-detected if only one connected)
- `--prefix <folder>`: use a subfolder on the drive as root (see [Using a prefix](#using-a-prefix))
- `--dry-run`: preview without making changes
- `--no-confirm`: skip confirmation prompt
- `--keep-local`: archive without deleting the local copy

### Restore

```bash
tuck restore ~/Documents/BigProject
```

Restores files to their exact original path, and checks them before the copy on the drive is removed.

### Find what is taking up space

```bash
tuck scan
```

Lists old files, exact duplicates and things you can rebuild or download again. It never moves or deletes anything. Options: a folder to look in, `--days`, `--min-mb`, `--top`.

Flags:
- `--force`: restore even if something is already there. It is kept, renamed to `<name>.before-restore-<time>`
- `--keep-archive`: keep the copy on the drive after restoring
- `--dry-run`: preview without making changes

### List archived entries

```bash
tuck list
```

### Check if a path is archived

```bash
tuck status ~/Documents/BigProject
```

### Verify archive integrity

```bash
tuck verify
```

Checks BLAKE3 checksums of all archived files on the drive.

### Update

```bash
tuck update          # download and install the latest version
tuck update --check  # check for updates without installing
```

### Using a prefix

If your external drive contains other files, or you share a drive between multiple Macs, use `--prefix` to scope all tuck data under a subfolder:

```bash
tuck add ~/Documents/BigProject --prefix tuck-macbook
tuck list --prefix tuck-macbook
tuck restore ~/Documents/BigProject --prefix tuck-macbook
```

This stores everything under `/Volumes/Drive/tuck-macbook/` instead of the drive root: including the manifest and all archived files. Each prefix gets its own independent manifest, so two machines can use the same drive with different prefixes (e.g. `tuck-macbook` and `tuck-imac`) without interfering.

To avoid passing `--prefix` every time, set a default:

```bash
tuck config set-prefix tuck-macbook
```

Now all commands automatically use `tuck-macbook` as the prefix. You can still override it with `--prefix` on any individual command. Similarly, `tuck config set-drive MyDrive` sets a default drive.

```bash
tuck config show     # view current defaults
tuck config set-prefix ""  # clear the default
```

Config is stored at `~/.config/tuck/config.json`.

## How it works

- **Drive detection**: Scans `/Volumes/`, skips the boot volume and hidden entries. Auto-detects if one drive is connected; asks you to specify if multiple.
- **Path mapping**: Strips leading `/` and mirrors the directory structure on the drive. `/Users/you/Documents/foo.txt` → `/Volumes/Drive/Users/you/Documents/foo.txt`. With `--prefix myprefix`, the root becomes `/Volumes/Drive/myprefix/`.
- **Checksums**: BLAKE3. Files are hashed while they are copied, then the copy is read back and compared. Stored per file.
- **Manifest**: A `.tuck-manifest.json` file on the drive root tracks all archived entries with original paths, timestamps, sizes, and checksums. Written atomically (write `.tmp`, then rename).
- **Disk space**: Both `add` and `restore` check available disk space before starting and fail early if insufficient.
- **Symlinks**: Saved in the manifest and re-created on restore.
- **Self-update**: `tuck update` checks GitHub Releases for a newer version, downloads the binary, and atomically replaces the current executable.

## Testing locally

Run via cargo:

```bash
cargo run --bin tuck -- add ~/file.txt --drive MyDrive
cargo run --bin tuck -- list --drive MyDrive
```

To simulate a drive without a real external disk:

```bash
sudo mkdir /Volumes/TestDrive
cargo run --bin tuck -- add /tmp/test.txt --drive TestDrive
sudo rm -rf /Volumes/TestDrive
```

Run unit tests:

```bash
cargo test
```

## Project structure

```
tuck/
  Cargo.toml              # Workspace root
  install.sh              # One-line install script
  build-ffi.sh            # Build universal FFI lib + Swift bindings
  .github/workflows/
    release.yml            # CI: build CLI + macOS app, publish GitHub Release
  crates/
    tuck-core/             # Library, all logic, no CLI/UI concerns
      src/
        lib.rs
        error.rs           # TuckError, TuckResult, IoContext
        manifest.rs        # Manifest load/save, entry management
        checksum.rs        # BLAKE3 hashing
        config.rs          # Persistent config (~/.config/tuck/config.json)
        drive.rs           # /Volumes/ scanning, drive resolution, disk space checks
        transfer.rs        # Parallel copy and verify
        scan.rs            # Find old, duplicate and rebuildable files
        protect.rs         # Paths that must not be moved
        copy.rs            # Folder size and removal
        pending.rs         # Interrupted operation recovery
        progress.rs        # Progress trait for byte-level reporting
        archive.rs         # Plan and execute archive operations
        restore.rs         # Plan and execute restore operations
        update.rs          # Self-update via GitHub Releases
        verify.rs          # Checksum verification, status checks
    tuck-cli/              # Binary: CLI interface only
      src/
        main.rs            # Clap arg parsing, dispatch
        commands/
          add.rs
          restore.rs
          list.rs
          status.rs
          update.rs
          verify.rs
    tuck-ffi/              # Static library: UniFFI bridge to Swift
      src/
        lib.rs
        types.rs           # Mirror types with uniffi::Record
        error.rs           # FfiTuckError with uniffi::Error
        progress.rs        # Callback interface for progress reporting
        functions.rs       # Exported FFI functions
  TuckApp/                 # SwiftUI macOS app
    project.yml            # xcodegen project spec
    TuckApp/               # Swift sources
    Generated/             # Auto-generated Swift bindings (from build-ffi.sh)
```

The workspace is split into three crates:
- `tuck-core` (library): all business logic
- `tuck-cli` (binary): CLI interface
- `tuck-ffi` (staticlib): UniFFI wrapper exposing `tuck-core` to Swift

The macOS app lives in `TuckApp/` and uses SwiftUI with the FFI bindings.

### Building the macOS app

Requires [Rust](https://rustup.rs/) and [xcodegen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`).

```bash
./build-ffi.sh                        # build universal static lib + generate Swift bindings
cd TuckApp && xcodegen generate       # generate .xcodeproj from project.yml
xcodebuild build -project TuckApp.xcodeproj -scheme TuckApp
```

**Important:** After changing any Rust code (in `tuck-core` or `tuck-ffi`), you must re-run `./build-ffi.sh` before rebuilding the app. The script builds the FFI library for both `aarch64` and `x86_64`, creates a universal binary via `lipo`, and generates the Swift bindings at `TuckApp/Generated/`.

