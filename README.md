# ssd-cleaner-rs

[![CI](https://github.com/CaptAbrar/ssd-cleaner-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/CaptAbrar/ssd-cleaner-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021%20Edition-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform: Windows](https://img.shields.io/badge/Platform-Windows%2010%20%7C%2011-0078D6?logo=windows&logoColor=white)](#building--running)

A lightweight native **Windows Developer-Cache Cleaner & SQLite Compactor** written in Rust (`eframe`/`egui` + `rusqlite` + `sysinfo`).

Built to safely reclaim SSD space from rebuildable developer caches, stale temp files, leftover Electron updater packages, browser caches, and bloated SQLite conversation databases — **without ever crossing NTFS junctions or deleting user artifacts**.

## Safety Guarantees

- **Zero Reparse-Point / Junction Traversal**: Every scan and delete checks `FILE_ATTRIBUTE_REPARSE_POINT` (NTFS junctions and symlinks) via `symlink_metadata`. Offloaded folders linked to secondary drives are never traversed or deleted.
- **Dry-Run Preview First**: Preview exact bytes and item counts across every selected category before modifying anything on disk.
- **Artifact & Conversation Preservation**: Brain compaction only prunes regenerable scratch/log/task/step directories older than your configured retention window (default: 7 days), strictly preserving all `.md` artifacts and message records.
- **Safe SQLite Compaction**: Uses `PRAGMA freelist_count` / `PRAGMA page_size` in read-only mode to estimate savings and skips locked databases gracefully during `VACUUM`.
- **Browser Data Preservation**: Targets only Brave HTTP, Code, and Service Worker caches — never bookmarks, passwords, cookies, history, or extensions.

## Categories

1. Orphaned `.gdrive.tmp.*` binaries
2. Antigravity Brain Compaction (configurable retention slider: 1–90 days)
3. Antigravity Conversation SQLite `VACUUM`
4. Package Manager Caches (`npm`, `uv`, `pip`, `cargo`, `go`, `nuget`, plus `NPM_CONFIG_CACHE` & `UV_CACHE_DIR`)
5. Leftover App Updater Installers (`AppData\Local\*-updater`)
6. Gradle Build Caches & Daemons (`~/.gradle` and `GRADLE_USER_HOME`)
7. Brave Browser HTTP / Code / ServiceWorker Caches (detects running `brave.exe` and skips locked files)
8. Dev Server & Stale Temp Files (`.dartServer`, `rust-anything\target`, `AppData\Local\Temp` older than 24h)

## Building & Running

Prerequisites: Windows 10/11 and [Rust](https://rustup.rs/).

```powershell
# Run unit tests
cargo test

# Run in debug mode
cargo run

# Build optimized stripped release binary
cargo build --release
```

The release binary is produced at `target\release\ssd-cleaner-rs.exe` (`opt-level = "z"`, `lto = true`, `strip = true`).

### Headless CLI (No GUI)

Audit reclaimable SSD space directly from PowerShell or CI scripts without launching `eframe`:

```powershell
# Human-readable dry-run report (zero deletions)
.\target\release\ssd-cleaner-rs.exe --dry-run --retention-days 7

# Structured JSON output for CI or scripting (implies --dry-run)
.\target\release\ssd-cleaner-rs.exe --dry-run --json --category package-caches --category sqlite-vacuum
```

Available category slugs: `gdrive-tmp`, `antigravity-brain`, `sqlite-vacuum`, `package-caches`, `app-updaters`, `gradle-caches`, `brave-caches`, `dev-temp`.

## Contributing & Security

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Report security issues privately as described in [SECURITY.md](SECURITY.md).

## License

Released under the [MIT License](LICENSE). Copyright (c) 2026 Sheikh Azwad Abrar Nabil / NeoSparkX.
