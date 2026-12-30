use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

/// Returns true if `path` is a symlink or NTFS junction/reparse point.
/// Critical safety invariant: the cleaner must NEVER traverse into or delete
/// targets across NTFS junctions (e.g., folders offloaded to D:).
pub fn is_reparse_point(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(windows)]
            {
                (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            }
            #[cfg(not(windows))]
            {
                meta.file_type().is_symlink()
            }
        }
        Err(_) => false,
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct CleanStats {
    pub bytes_reclaimed: u64,
    pub files_deleted: usize,
    pub files_skipped: usize,
}

impl CleanStats {
    pub fn add(&mut self, other: CleanStats) {
        self.bytes_reclaimed = self.bytes_reclaimed.saturating_add(other.bytes_reclaimed);
        self.files_deleted += other.files_deleted;
        self.files_skipped += other.files_skipped;
    }
}

/// Measures total bytes and file count under `root` without following reparse points.
pub fn dir_size_no_reparse(root: &Path) -> (u64, usize) {
    if !root.exists() || is_reparse_point(root) {
        return (0, 0);
    }
    if root.is_file() {
        return (fs::symlink_metadata(root).map(|m| m.len()).unwrap_or(0), 1);
    }

    let mut total_bytes: u64 = 0;
    let mut file_count: usize = 0;
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if is_reparse_point(&dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if is_reparse_point(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                total_bytes = total_bytes.saturating_add(meta.len());
                file_count += 1;
            }
        }
    }

    (total_bytes, file_count)
}

/// Safely removes a directory tree or file without ever crossing reparse points.
/// When `dry_run` is true, computes stats without deleting anything.
/// When `remove_root_dir` is false, preserves the top-level folder itself.
pub fn remove_tree_safe(path: &Path, dry_run: bool, remove_root_dir: bool) -> CleanStats {
    let mut stats = CleanStats::default();
    if !path.exists() || is_reparse_point(path) {
        return stats;
    }

    let Ok(meta) = fs::symlink_metadata(path) else {
        return stats;
    };

    if meta.is_file() {
        let len = meta.len();
        if dry_run {
            stats.bytes_reclaimed += len;
            stats.files_deleted += 1;
        } else if fs::remove_file(path).is_ok() {
            stats.bytes_reclaimed += len;
            stats.files_deleted += 1;
        } else {
            stats.files_skipped += 1;
        }
        return stats;
    }

    if dry_run {
        let (bytes, files) = dir_size_no_reparse(path);
        stats.bytes_reclaimed = bytes;
        stats.files_deleted = files;
        return stats;
    }

    // Bottom-up walk so we delete files first, then empty subdirectories,
    // gracefully tolerating locked files without aborting.
    let mut dirs_to_visit: Vec<PathBuf> = vec![path.to_path_buf()];
    let mut dirs_post_order: Vec<PathBuf> = Vec::new();

    while let Some(dir) = dirs_to_visit.pop() {
        if is_reparse_point(&dir) {
            continue;
        }
        dirs_post_order.push(dir.clone());
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if is_reparse_point(&p) {
                continue;
            }
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if m.is_dir() {
                dirs_to_visit.push(p);
            } else if m.is_file() {
                let len = m.len();
                if fs::remove_file(&p).is_ok() {
                    stats.bytes_reclaimed = stats.bytes_reclaimed.saturating_add(len);
                    stats.files_deleted += 1;
                } else {
                    stats.files_skipped += 1;
                }
            }
        }
    }

    for dir in dirs_post_order.into_iter().rev() {
        if !remove_root_dir && dir == path {
            continue;
        }
        let _ = fs::remove_dir(&dir);
    }

    stats
}

/// Returns true if `path`'s modification time is older than `age`.
pub fn is_older_than(path: &Path, age: Duration) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    match SystemTime::now().duration_since(modified) {
        Ok(elapsed) => elapsed >= age,
        Err(_) => false,
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn dry_run_does_not_delete_files() {
        let tmp = std::env::temp_dir().join("ssd_cleaner_test_dry_run");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("sub")).unwrap();
        let f = tmp.join("sub").join("data.bin");
        let mut fh = fs::File::create(&f).unwrap();
        fh.write_all(&vec![42u8; 4096]).unwrap();

        let stats = remove_tree_safe(&tmp, true, true);
        assert_eq!(stats.bytes_reclaimed, 4096);
        assert_eq!(stats.files_deleted, 1);
        assert!(f.exists(), "Dry-run must never delete files");

        let real = remove_tree_safe(&tmp, false, true);
        assert_eq!(real.bytes_reclaimed, 4096);
        assert!(!tmp.exists(), "Real run must remove temp tree");
    }

    #[cfg(windows)]
    #[test]
    fn reparse_point_junction_is_never_traversed_or_deleted() {
        use std::process::Command;

        let base = std::env::temp_dir().join("ssd_cleaner_test_junction");
        let _ = fs::remove_dir_all(&base);
        let real_target = base.join("real_target");
        let parent = base.join("parent");
        let junction = parent.join("linked");

        fs::create_dir_all(&real_target).unwrap();
        fs::create_dir_all(&parent).unwrap();
        let secret = real_target.join("keep_me.txt");
        fs::write(&secret, b"precious data on D drive").unwrap();

        let status = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                junction.to_str().unwrap(),
                real_target.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        assert!(is_reparse_point(&junction));

        // Scanning parent must report 0 bytes (never crossing junction)
        let (bytes, files) = dir_size_no_reparse(&parent);
        assert_eq!(bytes, 0);
        assert_eq!(files, 0);

        // Cleaning parent must NEVER delete secret file inside junction target
        let _ = remove_tree_safe(&parent, false, false);
        assert!(secret.exists(), "Junction target must remain intact!");

        // Clean up junction safely via remove_dir (only removes link, not target)
        let _ = fs::remove_dir(&junction);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn clean_stats_add_accumulates_all_fields_and_saturates() {
        let mut a = CleanStats {
            bytes_reclaimed: u64::MAX - 5,
            files_deleted: 2,
            files_skipped: 1,
        };
        let b = CleanStats {
            bytes_reclaimed: 100,
            files_deleted: 3,
            files_skipped: 4,
        };
        a.add(b);
        assert_eq!(a.bytes_reclaimed, u64::MAX);
        assert_eq!(a.files_deleted, 5);
        assert_eq!(a.files_skipped, 5);
    }

    #[test]
    fn dir_size_no_reparse_handles_missing_and_single_file() {
        let base = std::env::temp_dir().join("ssd_cleaner_test_size_single");
        let _ = fs::remove_dir_all(&base);
        assert_eq!(dir_size_no_reparse(&base), (0, 0));

        fs::create_dir_all(&base).unwrap();
        let file = base.join("sample.bin");
        fs::write(&file, vec![7u8; 512]).unwrap();

        assert_eq!(dir_size_no_reparse(&file), (512, 1));
        assert_eq!(dir_size_no_reparse(&base), (512, 1));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn remove_tree_safe_preserves_root_when_requested() {
        let base = std::env::temp_dir().join("ssd_cleaner_test_keep_root");
        let _ = fs::remove_dir_all(&base);
        let nested = base.join("a").join("b");
        fs::create_dir_all(&nested).unwrap();
        let f = nested.join("cache.tmp");
        fs::write(&f, vec![9u8; 1024]).unwrap();

        let stats = remove_tree_safe(&base, false, false);
        assert_eq!(stats.bytes_reclaimed, 1024);
        assert_eq!(stats.files_deleted, 1);
        assert_eq!(stats.files_skipped, 0);
        assert!(base.exists(), "Top-level directory must remain when remove_root_dir=false");
        assert!(!base.join("a").exists(), "Nested subdirectories should be removed");
        assert!(!f.exists(), "Nested files should be removed");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn remove_tree_safe_dry_run_single_file_does_not_delete() {
        let base = std::env::temp_dir().join("ssd_cleaner_test_dry_single_file");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let f = base.join("temp.dat");
        fs::write(&f, vec![3u8; 256]).unwrap();

        let dry = remove_tree_safe(&f, true, true);
        assert_eq!(dry.bytes_reclaimed, 256);
        assert_eq!(dry.files_deleted, 1);
        assert!(f.exists(), "Dry-run must never delete a single file");

        let real = remove_tree_safe(&f, false, true);
        assert_eq!(real.bytes_reclaimed, 256);
        assert_eq!(real.files_deleted, 1);
        assert!(!f.exists(), "Real clean must remove target file");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn remove_tree_safe_handles_missing_path_safely() {
        let missing = std::env::temp_dir().join("ssd_cleaner_definitely_missing_xyz_999");
        let _ = fs::remove_dir_all(&missing);
        assert!(!is_reparse_point(&missing));

        let stats = remove_tree_safe(&missing, false, true);
        assert_eq!(stats.bytes_reclaimed, 0);
        assert_eq!(stats.files_deleted, 0);
        assert_eq!(stats.files_skipped, 0);
    }

    #[test]
    fn is_older_than_respects_age_and_missing_path() {
        let base = std::env::temp_dir().join("ssd_cleaner_test_age");
        let _ = fs::remove_dir_all(&base);
        assert!(!is_older_than(&base, Duration::from_secs(0)));

        fs::create_dir_all(&base).unwrap();
        let f = base.join("fresh.txt");
        fs::write(&f, b"just created").unwrap();

        assert!(is_older_than(&f, Duration::from_secs(0)));
        assert!(!is_older_than(&f, Duration::from_secs(86_400)));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn format_bytes_formats_all_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.00 GB");
    }
}
