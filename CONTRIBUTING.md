# Contributing to ssd-cleaner-rs

Thank you for helping improve `ssd-cleaner-rs`! Because this utility deletes files on user drives, **safety invariants come before everything else**.

## Ground Rules

1. **Never traverse NTFS junctions or symlinks.** Every filesystem walk must use `symlink_metadata` and check `is_reparse_point`.
2. **Preserve dry-run accuracy.** Any new cleanup category must support `dry_run = true` without modifying disk state.
3. **Never delete user data.** Only target strictly rebuildable caches, temp artifacts, or reclaimable SQLite freelist pages.
4. **Add unit tests for every safety rule or category.** Tests must run inside isolated temp directories and clean up after themselves.

## Local Workflow

```powershell
cargo test
cargo clippy --no-deps
cargo build --release
```

## Submitting a Pull Request

1. Fork the repository and create a branch from `main` (e.g., `feat/new-cache-category` or `fix/junction-guard`).
2. Keep changes focused and document any new filesystem paths scanned or deleted.
3. Ensure `cargo test` and `cargo clippy --no-deps` pass on Windows.
4. Open a Pull Request describing what is cleaned, why it is safe to regenerate, and how it was tested.
