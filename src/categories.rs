use crate::safety::{dir_size_no_reparse, format_bytes, is_older_than, is_reparse_point, remove_tree_safe, CleanStats};
use rusqlite::{Connection, OpenFlags};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryId {
    GdriveTempFiles,
    AntigravityBrain,
    AntigravitySqliteVacuum,
    PackageManagerCaches,
    AppUpdaters,
    GradleCaches,
    BraveBrowserCaches,
    DevServerAndTemp,
}

impl CategoryId {
    pub fn slug(&self) -> &'static str {
        match self {
            CategoryId::GdriveTempFiles => "gdrive-tmp",
            CategoryId::AntigravityBrain => "antigravity-brain",
            CategoryId::AntigravitySqliteVacuum => "sqlite-vacuum",
            CategoryId::PackageManagerCaches => "package-caches",
            CategoryId::AppUpdaters => "app-updaters",
            CategoryId::GradleCaches => "gradle-caches",
            CategoryId::BraveBrowserCaches => "brave-caches",
            CategoryId::DevServerAndTemp => "dev-temp",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CategoryState {
    pub id: CategoryId,
    pub name: &'static str,
    pub description: &'static str,
    pub selected: bool,
    pub reclaimable_bytes: u64,
    pub item_count: usize,
    pub warning: Option<String>,
}

pub fn default_categories() -> Vec<CategoryState> {
    vec![
        CategoryState {
            id: CategoryId::GdriveTempFiles,
            name: "Antigravity Orphaned .gdrive.tmp Files",
            description: "Deletes failed/temp .gdrive.tmp.* binaries in plugin_data\\gdrive\\bin (preserves active gdrive .exe).",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::AntigravityBrain,
            name: "Antigravity Brain Compaction",
            description: "Purges scratch, logs, tasks, steps, browser_sandbox & .tempmediaStorage for chats older than retention days (keeps all .md artifacts & messages).",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::AntigravitySqliteVacuum,
            name: "Antigravity Conversation DB VACUUM",
            description: "Compacts reclaimable SQLite freelist pages in unlocked conversations\\*.db older than retention days (zero chat loss).",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::PackageManagerCaches,
            name: "Package Manager Caches (npm, uv, pip, cargo, go, nuget)",
            description: "Clears rebuildable package download caches across C:\\Users and D:\\DevCaches (preserves installed tools & environments).",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::AppUpdaters,
            name: "Leftover App Updater Installers (*-updater)",
            description: "Removes cached Electron/app installer packages in AppData\\Local\\*-updater folders.",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::GradleCaches,
            name: "Gradle Build Caches & Daemons",
            description: "Clears caches, daemon, and .tmp in both C:\\Users\\...\\.gradle and GRADLE_USER_HOME (preserves wrapper dists & JDKs).",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::BraveBrowserCaches,
            name: "Brave Browser HTTP / Code / ServiceWorker Caches",
            description: "Clears browser cache directories only (strictly preserves Bookmarks, Passwords, Cookies, History & Extensions).",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
        CategoryState {
            id: CategoryId::DevServerAndTemp,
            name: "Dev Server & Stale Temp Files (.dartServer, rust-anything, Temp >24h)",
            description: "Clears Dart analysis cache, rust-anything target build cache, and stale AppData\\Local\\Temp files older than 24 hours.",
            selected: true,
            reclaimable_bytes: 0,
            item_count: 0,
            warning: None,
        },
    ]
}

fn user_profile() -> PathBuf {
    env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn local_appdata() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_profile().join("AppData").join("Local"))
}

const BRAIN_PRUNE_SUBPATHS: &[&str] = &[
    "scratch",
    r".system_generated\logs",
    r".system_generated\tasks",
    r".system_generated\steps",
    "browser_sandbox",
    ".tempmediaStorage",
];

fn gdrive_tmp_files() -> Vec<PathBuf> {
    let dir = user_profile()
        .join(".gemini")
        .join("antigravity")
        .join("plugin_data")
        .join("gdrive")
        .join("bin");
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(".gdrive.tmp."))
                .unwrap_or(false)
                && !is_reparse_point(p)
        })
        .collect()
}

pub fn collect_brain_prune_targets(brain_root: &Path, retention_days: u64) -> Vec<PathBuf> {
    let age = Duration::from_secs(retention_days.saturating_mul(86_400));
    let Ok(entries) = fs::read_dir(brain_root) else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    for entry in entries.flatten() {
        let conv_dir = entry.path();
        if !conv_dir.is_dir() || is_reparse_point(&conv_dir) {
            continue;
        }
        if !is_older_than(&conv_dir, age) {
            continue;
        }
        for rel in BRAIN_PRUNE_SUBPATHS {
            let p = conv_dir.join(rel);
            if p.exists() && !is_reparse_point(&p) {
                targets.push(p);
            }
        }
    }
    targets
}

fn package_cache_dirs() -> Vec<PathBuf> {
    let home = user_profile();
    let local = local_appdata();
    let mut dirs = vec![
        local.join("npm-cache"),
        local.join("uv").join("cache"),
        local.join("pip").join("cache"),
        local.join("go-build"),
        home.join(".nuget").join("packages"),
        local.join("NuGet").join("v3-cache"),
        home.join(".cargo").join("registry").join("cache"),
        home.join(".cargo").join("registry").join("src"),
        home.join(".cargo").join("git").join("checkouts"),
    ];
    if let Some(p) = env::var_os("NPM_CONFIG_CACHE") {
        dirs.push(PathBuf::from(p));
    }
    if let Some(p) = env::var_os("UV_CACHE_DIR") {
        dirs.push(PathBuf::from(p));
    }
    dedup_paths(dirs)
}

fn updater_dirs() -> Vec<PathBuf> {
    let local = local_appdata();
    let Ok(entries) = fs::read_dir(local) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && !is_reparse_point(p)
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.to_ascii_lowercase().ends_with("-updater"))
                    .unwrap_or(false)
        })
        .collect()
}

fn gradle_cache_dirs() -> Vec<PathBuf> {
    let mut roots = vec![user_profile().join(".gradle")];
    if let Some(p) = env::var_os("GRADLE_USER_HOME") {
        roots.push(PathBuf::from(p));
    }
    let mut dirs = Vec::new();
    for root in dedup_paths(roots) {
        for sub in ["caches", "daemon", ".tmp"] {
            let p = root.join(sub);
            if p.exists() && !is_reparse_point(&p) {
                dirs.push(p);
            }
        }
    }
    dirs
}

fn brave_cache_dirs() -> Vec<PathBuf> {
    let user_data = local_appdata()
        .join("BraveSoftware")
        .join("Brave-Browser")
        .join("User Data");
    if !user_data.exists() {
        return Vec::new();
    }
    let mut dirs = vec![
        user_data.join("GrShaderCache"),
        user_data.join("component_crx_cache"),
    ];
    if let Ok(entries) = fs::read_dir(&user_data) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() || is_reparse_point(&p) {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name == "Default" || name.starts_with("Profile ") {
                dirs.push(p.join("Cache").join("Cache_Data"));
                dirs.push(p.join("Code Cache"));
                dirs.push(p.join("Service Worker").join("CacheStorage"));
                dirs.push(p.join("Service Worker").join("ScriptCache"));
            }
        }
    }
    dirs.into_iter().filter(|d| d.exists() && !is_reparse_point(d)).collect()
}

fn dev_server_dirs() -> Vec<PathBuf> {
    let local = local_appdata();
    vec![
        local.join(".dartServer"),
        local.join("rust-anything").join("target"),
    ]
    .into_iter()
    .filter(|d| d.exists() && !is_reparse_point(d))
    .collect()
}

fn stale_temp_entries() -> Vec<PathBuf> {
    let temp = local_appdata().join("Temp");
    let age = Duration::from_secs(86_400);
    let Ok(entries) = fs::read_dir(temp) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| !is_reparse_point(p) && is_older_than(p, age))
        .collect()
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        let key = p.to_string_lossy().to_ascii_lowercase();
        if !out
            .iter()
            .any(|x| x.to_string_lossy().to_ascii_lowercase() == key)
        {
            out.push(p);
        }
    }
    out
}

pub fn scan_sqlite_freelist(conv_dir: &Path, retention_days: u64) -> (u64, usize) {
    let age = Duration::from_secs(retention_days.saturating_mul(86_400));
    let Ok(entries) = fs::read_dir(conv_dir) else {
        return (0, 0);
    };
    let mut reclaimable = 0u64;
    let mut count = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("db") || is_reparse_point(&path) {
            continue;
        }
        if !is_older_than(&path, age) {
            continue;
        }
        if let Ok(conn) = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
            let _ = conn.busy_timeout(Duration::from_millis(200));
            let freelist: u64 = conn
                .query_row("PRAGMA freelist_count;", [], |r| r.get::<_, i64>(0))
                .unwrap_or(0)
                .max(0) as u64;
            if freelist > 0 {
                let page_size: u64 = conn
                    .query_row("PRAGMA page_size;", [], |r| r.get::<_, i64>(0))
                    .unwrap_or(4096)
                    .max(0) as u64;
                reclaimable = reclaimable.saturating_add(freelist.saturating_mul(page_size));
                count += 1;
            }
        }
    }
    (reclaimable, count)
}

pub fn vacuum_sqlite_dbs(
    conv_dir: &Path,
    retention_days: u64,
    dry_run: bool,
    log: &mut impl FnMut(String),
) -> CleanStats {
    let mut stats = CleanStats::default();
    let age = Duration::from_secs(retention_days.saturating_mul(86_400));
    let Ok(entries) = fs::read_dir(conv_dir) else {
        return stats;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("db") || is_reparse_point(&path) {
            continue;
        }
        if !is_older_than(&path, age) {
            continue;
        }
        let before = fs::symlink_metadata(&path).map(|m| m.len()).unwrap_or(0);
        let open_flags = if dry_run {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let Ok(conn) = Connection::open_with_flags(&path, open_flags) else {
            stats.files_skipped += 1;
            continue;
        };
        let _ = conn.busy_timeout(Duration::from_millis(500));
        let freelist: u64 = conn
            .query_row("PRAGMA freelist_count;", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as u64;
        if freelist == 0 {
            continue;
        }
        if dry_run {
            let page_size: u64 = conn
                .query_row("PRAGMA page_size;", [], |r| r.get::<_, i64>(0))
                .unwrap_or(4096)
                .max(0) as u64;
            stats.bytes_reclaimed =
                stats.bytes_reclaimed.saturating_add(freelist.saturating_mul(page_size));
            stats.files_deleted += 1;
        } else {
            match conn.execute("VACUUM;", []) {
                Ok(_) => {
                    drop(conn);
                    let after = fs::symlink_metadata(&path).map(|m| m.len()).unwrap_or(before);
                    let saved = before.saturating_sub(after);
                    stats.bytes_reclaimed = stats.bytes_reclaimed.saturating_add(saved);
                    stats.files_deleted += 1;
                    if saved > 0 {
                        log(format!(
                            "  VACUUM {}: saved {}",
                            path.file_name().unwrap_or_default().to_string_lossy(),
                            format_bytes(saved)
                        ));
                    }
                }
                Err(_) => {
                    stats.files_skipped += 1;
                }
            }
        }
    }

    stats
}

pub fn scan_category(cat: &mut CategoryState, retention_days: u64, brave_running: bool) {
    cat.warning = None;
    match cat.id {
        CategoryId::GdriveTempFiles => {
            let files = gdrive_tmp_files();
            let bytes: u64 = files
                .iter()
                .map(|f| fs::symlink_metadata(f).map(|m| m.len()).unwrap_or(0))
                .sum();
            cat.reclaimable_bytes = bytes;
            cat.item_count = files.len();
        }
        CategoryId::AntigravityBrain => {
            let brain_root = user_profile().join(".gemini").join("antigravity").join("brain");
            let targets = collect_brain_prune_targets(&brain_root, retention_days);
            let (mut bytes, mut count) = (0u64, 0usize);
            for t in targets {
                let (b, c) = dir_size_no_reparse(&t);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
        }
        CategoryId::AntigravitySqliteVacuum => {
            let conv_dir = user_profile()
                .join(".gemini")
                .join("antigravity")
                .join("conversations");
            let (bytes, count) = scan_sqlite_freelist(&conv_dir, retention_days);
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
        }
        CategoryId::PackageManagerCaches => {
            let (mut bytes, mut count) = (0u64, 0usize);
            for d in package_cache_dirs() {
                let (b, c) = dir_size_no_reparse(&d);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
        }
        CategoryId::AppUpdaters => {
            let (mut bytes, mut count) = (0u64, 0usize);
            for d in updater_dirs() {
                let (b, c) = dir_size_no_reparse(&d);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
        }
        CategoryId::GradleCaches => {
            let (mut bytes, mut count) = (0u64, 0usize);
            for d in gradle_cache_dirs() {
                let (b, c) = dir_size_no_reparse(&d);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
        }
        CategoryId::BraveBrowserCaches => {
            let (mut bytes, mut count) = (0u64, 0usize);
            for d in brave_cache_dirs() {
                let (b, c) = dir_size_no_reparse(&d);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
            if brave_running {
                cat.warning = Some("Brave is running — locked cache files will be skipped safely".to_string());
            }
        }
        CategoryId::DevServerAndTemp => {
            let (mut bytes, mut count) = (0u64, 0usize);
            for d in dev_server_dirs() {
                let (b, c) = dir_size_no_reparse(&d);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            for p in stale_temp_entries() {
                let (b, c) = dir_size_no_reparse(&p);
                bytes = bytes.saturating_add(b);
                count += c;
            }
            cat.reclaimable_bytes = bytes;
            cat.item_count = count;
        }
    }
}

pub fn clean_category(
    id: CategoryId,
    retention_days: u64,
    dry_run: bool,
    log: &mut impl FnMut(String),
) -> CleanStats {
    let mut total = CleanStats::default();
    let mode = if dry_run { "[DRY-RUN]" } else { "[CLEAN]" };

    match id {
        CategoryId::GdriveTempFiles => {
            let files = gdrive_tmp_files();
            for f in files {
                total.add(remove_tree_safe(&f, dry_run, true));
            }
            log(format!(
                "{mode} Orphaned .gdrive.tmp: {} ({} files, {} skipped)",
                format_bytes(total.bytes_reclaimed),
                total.files_deleted,
                total.files_skipped
            ));
        }
        CategoryId::AntigravityBrain => {
            let brain_root = user_profile().join(".gemini").join("antigravity").join("brain");
            let targets = collect_brain_prune_targets(&brain_root, retention_days);
            for t in targets {
                total.add(remove_tree_safe(&t, dry_run, true));
            }
            log(format!(
                "{mode} Antigravity Brain (>{}d): {} ({} files, {} skipped)",
                retention_days,
                format_bytes(total.bytes_reclaimed),
                total.files_deleted,
                total.files_skipped
            ));
        }
        CategoryId::AntigravitySqliteVacuum => {
            let conv_dir = user_profile()
                .join(".gemini")
                .join("antigravity")
                .join("conversations");
            total.add(vacuum_sqlite_dbs(&conv_dir, retention_days, dry_run, log));
            log(format!(
                "{mode} SQLite VACUUM (>{}d): {} ({} DBs compacted, {} locked/skipped)",
                retention_days,
                format_bytes(total.bytes_reclaimed),
                total.files_deleted,
                total.files_skipped
            ));
        }
        CategoryId::PackageManagerCaches => {
            for d in package_cache_dirs() {
                if d.exists() {
                    let s = remove_tree_safe(&d, dry_run, false);
                    if s.bytes_reclaimed > 0 || s.files_deleted > 0 {
                        log(format!(
                            "  {mode} {}: {} ({} files)",
                            d.display(),
                            format_bytes(s.bytes_reclaimed),
                            s.files_deleted
                        ));
                    }
                    total.add(s);
                }
            }
        }
        CategoryId::AppUpdaters => {
            for d in updater_dirs() {
                let s = remove_tree_safe(&d, dry_run, true);
                log(format!(
                    "  {mode} {}: {}",
                    d.file_name().unwrap_or_default().to_string_lossy(),
                    format_bytes(s.bytes_reclaimed)
                ));
                total.add(s);
            }
        }
        CategoryId::GradleCaches => {
            for d in gradle_cache_dirs() {
                let s = remove_tree_safe(&d, dry_run, true);
                log(format!(
                    "  {mode} {}: {}",
                    d.display(),
                    format_bytes(s.bytes_reclaimed)
                ));
                total.add(s);
            }
        }
        CategoryId::BraveBrowserCaches => {
            for d in brave_cache_dirs() {
                total.add(remove_tree_safe(&d, dry_run, false));
            }
            log(format!(
                "{mode} Brave Browser Caches: {} ({} files, {} locked/skipped)",
                format_bytes(total.bytes_reclaimed),
                total.files_deleted,
                total.files_skipped
            ));
        }
        CategoryId::DevServerAndTemp => {
            for d in dev_server_dirs() {
                total.add(remove_tree_safe(&d, dry_run, false));
            }
            for p in stale_temp_entries() {
                total.add(remove_tree_safe(&p, dry_run, true));
            }
            log(format!(
                "{mode} Dev Server & Stale Temp: {} ({} files, {} locked/skipped)",
                format_bytes(total.bytes_reclaimed),
                total.files_deleted,
                total.files_skipped
            ));
        }
    }

    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brain_compaction_preserves_markdown_artifacts() {
        let root = std::env::temp_dir().join("ssd_cleaner_test_brain");
        let _ = fs::remove_dir_all(&root);
        let conv = root.join("old-conv-id");
        fs::create_dir_all(conv.join("scratch")).unwrap();
        fs::create_dir_all(conv.join(r".system_generated\logs")).unwrap();
        fs::create_dir_all(conv.join(r".system_generated\messages")).unwrap();

        let artifact = conv.join("implementation_plan.md");
        let msg = conv.join(r".system_generated\messages\msg.json");
        let scratch = conv.join("scratch").join("dump.bin");
        let log_file = conv.join(r".system_generated\logs\transcript.jsonl");

        fs::write(&artifact, b"# Important Plan").unwrap();
        fs::write(&msg, b"{}").unwrap();
        fs::write(&scratch, vec![1u8; 2048]).unwrap();
        fs::write(&log_file, vec![2u8; 1024]).unwrap();

        // retention_days = 0 selects all conversations
        let targets = collect_brain_prune_targets(&root, 0);
        for t in targets {
            let _ = remove_tree_safe(&t, false, true);
        }

        assert!(artifact.exists(), "Root .md artifact MUST be preserved!");
        assert!(msg.exists(), ".system_generated/messages MUST be preserved!");
        assert!(!scratch.exists(), "scratch file should be pruned");
        assert!(!log_file.exists(), "logs file should be pruned");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sqlite_vacuum_reclaims_freelist_pages() {
        let dir = std::env::temp_dir().join("ssd_cleaner_test_sqlite");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("sample.db");

        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("CREATE TABLE t (data BLOB);", []).unwrap();
            let blob = vec![b'X'; 4096];
            for _ in 0..40 {
                conn.execute("INSERT INTO t VALUES (?1);", [&blob]).unwrap();
            }
            conn.execute("DELETE FROM t;", []).unwrap();
        }

        let (est_bytes, est_count) = scan_sqlite_freelist(&dir, 0);
        assert_eq!(est_count, 1);
        assert!(est_bytes > 0);

        let mut logs = Vec::new();
        let stats = vacuum_sqlite_dbs(&dir, 0, false, &mut |l| logs.push(l));
        assert_eq!(stats.files_deleted, 1);
        assert!(stats.bytes_reclaimed > 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_categories_contains_all_eight_selected_categories() {
        let cats = default_categories();
        assert_eq!(cats.len(), 8);
        assert!(cats.iter().all(|c| c.selected));
        assert!(cats.iter().any(|c| c.id == CategoryId::GdriveTempFiles));
        assert!(cats.iter().any(|c| c.id == CategoryId::AntigravityBrain));
        assert!(cats.iter().any(|c| c.id == CategoryId::AntigravitySqliteVacuum));
        assert!(cats.iter().any(|c| c.id == CategoryId::PackageManagerCaches));
        assert!(cats.iter().any(|c| c.id == CategoryId::AppUpdaters));
        assert!(cats.iter().any(|c| c.id == CategoryId::GradleCaches));
        assert!(cats.iter().any(|c| c.id == CategoryId::BraveBrowserCaches));
        assert!(cats.iter().any(|c| c.id == CategoryId::DevServerAndTemp));
    }

    #[test]
    fn dedup_paths_is_case_insensitive_and_preserves_order() {
        let input = vec![
            PathBuf::from(r"C:\Cache\NPM"),
            PathBuf::from(r"c:\cache\npm"),
            PathBuf::from(r"D:\DevCaches\uv"),
            PathBuf::from(r"D:\devcaches\UV"),
        ];
        let deduped = dedup_paths(input);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0], PathBuf::from(r"C:\Cache\NPM"));
        assert_eq!(deduped[1], PathBuf::from(r"D:\DevCaches\uv"));
    }

    #[test]
    fn brain_compaction_skips_recent_conversations_within_retention() {
        let root = std::env::temp_dir().join("ssd_cleaner_test_brain_retention");
        let _ = fs::remove_dir_all(&root);
        let conv = root.join("recent-conv-id");
        fs::create_dir_all(conv.join("scratch")).unwrap();
        fs::write(conv.join("scratch").join("active.bin"), vec![5u8; 256]).unwrap();

        let targets = collect_brain_prune_targets(&root, 7);
        assert!(
            targets.is_empty(),
            "Recent conversations within 7-day retention must NOT be targeted"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn brain_compaction_handles_missing_root_gracefully() {
        let missing = std::env::temp_dir().join("ssd_cleaner_missing_brain_root_xyz");
        let _ = fs::remove_dir_all(&missing);
        assert!(collect_brain_prune_targets(&missing, 0).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn brain_compaction_skips_junction_inside_conversation() {
        use std::process::Command;

        let base = std::env::temp_dir().join("ssd_cleaner_test_brain_junction");
        let _ = fs::remove_dir_all(&base);
        let root = base.join("brain");
        let conv = root.join("old-conv");
        let external = base.join("external_scratch");
        fs::create_dir_all(&conv).unwrap();
        fs::create_dir_all(&external).unwrap();
        let keep = external.join("keep.txt");
        fs::write(&keep, b"must never be pruned").unwrap();

        let scratch_link = conv.join("scratch");
        let status = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                scratch_link.to_str().unwrap(),
                external.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success());

        let targets = collect_brain_prune_targets(&root, 0);
        assert!(
            targets.is_empty(),
            "Junction subpaths inside brain conversations must be skipped"
        );
        assert!(keep.exists());

        let _ = fs::remove_dir(&scratch_link);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sqlite_scan_and_vacuum_dry_run_never_modifies_db() {
        let dir = std::env::temp_dir().join("ssd_cleaner_test_sqlite_dry");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("sample_dry.db");

        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("CREATE TABLE t (data BLOB);", []).unwrap();
            let blob = vec![b'Z'; 4096];
            for _ in 0..20 {
                conn.execute("INSERT INTO t VALUES (?1);", [&blob]).unwrap();
            }
            conn.execute("DELETE FROM t;", []).unwrap();
        }
        let size_before = fs::symlink_metadata(&db).unwrap().len();

        let mut logs = Vec::new();
        let dry_stats = vacuum_sqlite_dbs(&dir, 0, true, &mut |l| logs.push(l));
        assert_eq!(dry_stats.files_deleted, 1);
        assert!(dry_stats.bytes_reclaimed > 0);
        assert!(logs.is_empty(), "Dry-run should not emit VACUUM mutation logs");

        let size_after = fs::symlink_metadata(&db).unwrap().len();
        assert_eq!(size_before, size_after, "Dry-run must not modify SQLite DB size");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_scan_ignores_non_db_files_and_missing_dir() {
        let missing = std::env::temp_dir().join("ssd_cleaner_missing_sqlite_dir");
        let _ = fs::remove_dir_all(&missing);
        assert_eq!(scan_sqlite_freelist(&missing, 0), (0, 0));

        let dir = std::env::temp_dir().join("ssd_cleaner_test_sqlite_ignore");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("notes.txt"), b"not a database").unwrap();
        fs::write(dir.join("sample.db-wal"), b"wal file").unwrap();

        assert_eq!(scan_sqlite_freelist(&dir, 0), (0, 0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_vacuum_zero_freelist_skips_db() {
        let dir = std::env::temp_dir().join("ssd_cleaner_test_sqlite_clean");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("compact.db");

        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("CREATE TABLE items (id INTEGER PRIMARY KEY);", []).unwrap();
            conn.execute("INSERT INTO items VALUES (1);", []).unwrap();
        }

        assert_eq!(scan_sqlite_freelist(&dir, 0), (0, 0));
        let mut logs = Vec::new();
        let stats = vacuum_sqlite_dbs(&dir, 0, false, &mut |l| logs.push(l));
        assert_eq!(stats.files_deleted, 0);
        assert_eq!(stats.bytes_reclaimed, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn brave_warning_set_only_when_running() {
        let mut cat = default_categories()
            .into_iter()
            .find(|c| c.id == CategoryId::BraveBrowserCaches)
            .unwrap();
        scan_category(&mut cat, 7, true);
        assert!(cat.warning.is_some());

        scan_category(&mut cat, 7, false);
        assert!(cat.warning.is_none());
    }
}
