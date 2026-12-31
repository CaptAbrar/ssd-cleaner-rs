use crate::categories::{clean_category, default_categories, scan_category, CategoryState};
use crate::safety::format_bytes;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub dry_run: bool,
    pub json: bool,
    pub retention_days: u64,
    pub help: bool,
    pub version: bool,
    pub categories: Vec<String>,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            json: false,
            retention_days: 7,
            help: false,
            version: false,
            categories: Vec::new(),
        }
    }
}

impl CliOptions {
    pub fn is_headless(&self) -> bool {
        self.dry_run || self.json || self.help || self.version
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryReport {
    pub id: &'static str,
    pub name: &'static str,
    pub reclaimable_bytes: u64,
    pub item_count: usize,
    pub dry_run_files: usize,
    pub dry_run_bytes: u64,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlessReport {
    pub version: &'static str,
    pub dry_run: bool,
    pub retention_days: u64,
    pub total_reclaimable_bytes: u64,
    pub total_items: usize,
    pub categories: Vec<CategoryReport>,
}

pub fn help_text() -> String {
    format!(
        "ssd-cleaner-rs v{APP_VERSION} — Windows developer-cache cleaner & SQLite compactor\n\
\n\
Usage:\n\
  ssd-cleaner-rs [options]\n\
\n\
Running without headless flags launches the native desktop GUI.\n\
\n\
Options:\n\
      --dry-run               Scan and preview reclaimable space without deleting anything\n\
      --json                  Emit structured JSON report to stdout (implies --dry-run)\n\
      --retention-days <N>    Keep recent Antigravity brain chats & DBs (default: 7)\n\
      --category <slug>       Restrict report to a category slug (repeatable)\n\
  -v, --version               Print version and exit\n\
  -h, --help                  Show this help message and exit\n\
\n\
Category slugs:\n\
  gdrive-tmp, antigravity-brain, sqlite-vacuum, package-caches,\n\
  app-updaters, gradle-caches, brave-caches, dev-temp\n"
    )
}

fn parse_retention_days(raw: &str) -> Result<u64, String> {
    raw.parse::<u64>()
        .map_err(|_| format!("Invalid --retention-days value \"{raw}\": expected a non-negative integer."))
}

pub fn parse_cli_args<I, S>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut opts = CliOptions::default();
    let mut iter = args.into_iter().map(|s| s.as_ref().to_string());

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => opts.help = true,
            "-v" | "--version" => opts.version = true,
            "--dry-run" => opts.dry_run = true,
            "--json" => {
                opts.json = true;
                opts.dry_run = true;
            }
            "--retention-days" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "Missing value after --retention-days".to_string())?;
                opts.retention_days = parse_retention_days(&raw)?;
            }
            "--category" => {
                let slug = iter
                    .next()
                    .ok_or_else(|| "Missing slug after --category".to_string())?;
                let trimmed = slug.trim().to_ascii_lowercase();
                if trimmed.is_empty() {
                    return Err("Category slug cannot be empty".to_string());
                }
                opts.categories.push(trimmed);
            }
            other if other.starts_with("--retention-days=") => {
                let raw = &other["--retention-days=".len()..];
                opts.retention_days = parse_retention_days(raw)?;
            }
            other if other.starts_with("--category=") => {
                let slug = other["--category=".len()..].trim().to_ascii_lowercase();
                if slug.is_empty() {
                    return Err("Category slug cannot be empty".to_string());
                }
                opts.categories.push(slug);
            }
            other => {
                return Err(format!("Unknown argument: \"{other}\". Run with --help for usage."));
            }
        }
    }

    Ok(opts)
}

pub fn run_headless_dry_run(opts: &CliOptions, brave_running: bool) -> HeadlessReport {
    let mut categories: Vec<CategoryState> = default_categories();
    if !opts.categories.is_empty() {
        categories.retain(|c| opts.categories.iter().any(|slug| slug == c.id.slug()));
    }

    let mut items = Vec::with_capacity(categories.len());
    let mut total_reclaimable_bytes = 0u64;
    let mut total_items = 0usize;

    for cat in &mut categories {
        scan_category(cat, opts.retention_days, brave_running);
        let preview = clean_category(cat.id, opts.retention_days, true, &mut |_line| {});
        total_reclaimable_bytes = total_reclaimable_bytes.saturating_add(cat.reclaimable_bytes);
        total_items = total_items.saturating_add(cat.item_count);
        items.push(CategoryReport {
            id: cat.id.slug(),
            name: cat.name,
            reclaimable_bytes: cat.reclaimable_bytes,
            item_count: cat.item_count,
            dry_run_files: preview.files_deleted,
            dry_run_bytes: preview.bytes_reclaimed,
            warning: cat.warning.clone(),
        });
    }

    HeadlessReport {
        version: APP_VERSION,
        dry_run: true,
        retention_days: opts.retention_days,
        total_reclaimable_bytes,
        total_items,
        categories: items,
    }
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn format_report_json(report: &HeadlessReport) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"version\": \"{}\",\n", json_escape(report.version)));
    out.push_str(&format!("  \"dry_run\": {},\n", report.dry_run));
    out.push_str(&format!("  \"retention_days\": {},\n", report.retention_days));
    out.push_str(&format!(
        "  \"total_reclaimable_bytes\": {},\n",
        report.total_reclaimable_bytes
    ));
    out.push_str(&format!("  \"total_items\": {},\n", report.total_items));
    out.push_str("  \"categories\": [\n");
    for (idx, cat) in report.categories.iter().enumerate() {
        let warn_json = match &cat.warning {
            Some(w) => format!("\"{}\"", json_escape(w)),
            None => "null".to_string(),
        };
        out.push_str("    {\n");
        out.push_str(&format!("      \"id\": \"{}\",\n", json_escape(cat.id)));
        out.push_str(&format!("      \"name\": \"{}\",\n", json_escape(cat.name)));
        out.push_str(&format!(
            "      \"reclaimable_bytes\": {},\n",
            cat.reclaimable_bytes
        ));
        out.push_str(&format!("      \"item_count\": {},\n", cat.item_count));
        out.push_str(&format!("      \"dry_run_bytes\": {},\n", cat.dry_run_bytes));
        out.push_str(&format!("      \"dry_run_files\": {},\n", cat.dry_run_files));
        out.push_str(&format!("      \"warning\": {warn_json}\n"));
        if idx + 1 < report.categories.len() {
            out.push_str("    },\n");
        } else {
            out.push_str("    }\n");
        }
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

pub fn format_report_text(report: &HeadlessReport) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "ssd-cleaner-rs v{} — Headless Dry-Run Report (retention: {} days, zero files deleted)",
        report.version, report.retention_days
    ));
    lines.push(String::new());
    for cat in &report.categories {
        lines.push(format!(
            "- [{}] {}: {} ({} items)",
            cat.id,
            cat.name,
            format_bytes(cat.reclaimable_bytes),
            cat.item_count
        ));
        if let Some(warn) = &cat.warning {
            lines.push(format!("    warning: {warn}"));
        }
    }
    lines.push(String::new());
    lines.push(format!(
        "Total reclaimable: {} ({} items)",
        format_bytes(report.total_reclaimable_bytes),
        report.total_items
    ));
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::{dir_size_no_reparse, is_reparse_point, remove_tree_safe};
    use std::fs;

    #[test]
    fn parse_cli_args_handles_valid_flags_and_defaults() {
        let empty = parse_cli_args(Vec::<&str>::new()).unwrap();
        assert!(!empty.is_headless());
        assert_eq!(empty.retention_days, 7);

        let parsed = parse_cli_args([
            "--dry-run",
            "--json",
            "--retention-days=14",
            "--category",
            "Package-Caches",
            "--category=sqlite-vacuum",
        ])
        .unwrap();
        assert!(parsed.dry_run);
        assert!(parsed.json);
        assert!(parsed.is_headless());
        assert_eq!(parsed.retention_days, 14);
        assert_eq!(parsed.categories, vec!["package-caches", "sqlite-vacuum"]);

        let json_only = parse_cli_args(["--json"]).unwrap();
        assert!(json_only.dry_run, "--json must imply --dry-run");
        assert!(json_only.is_headless());
    }

    #[test]
    fn parse_cli_args_rejects_unknown_and_invalid_values() {
        assert!(parse_cli_args(["--unknown"]).is_err());
        assert!(parse_cli_args(["--retention-days"]).is_err());
        assert!(parse_cli_args(["--retention-days", "abc"]).is_err());
        assert!(parse_cli_args(["--retention-days=-3"]).is_err());
        assert!(parse_cli_args(["--category="]).is_err());
    }

    #[test]
    fn format_report_json_escapes_special_characters() {
        let report = HeadlessReport {
            version: "0.2.0",
            dry_run: true,
            retention_days: 7,
            total_reclaimable_bytes: 4096,
            total_items: 2,
            categories: vec![CategoryReport {
                id: "brave-caches",
                name: "Brave \"Cache\" \\ Dir",
                reclaimable_bytes: 4096,
                item_count: 2,
                dry_run_files: 2,
                dry_run_bytes: 4096,
                warning: Some("line1\nline2".to_string()),
            }],
        };

        let json = format_report_json(&report);
        assert!(json.contains("\"dry_run\": true"));
        assert!(json.contains("\"retention_days\": 7"));
        assert!(json.contains("\"total_reclaimable_bytes\": 4096"));
        assert!(json.contains("\"Brave \\\"Cache\\\" \\\\ Dir\""));
        assert!(json.contains("\"line1\\nline2\""));
    }

    #[test]
    fn dry_run_guard_never_deletes_files() {
        let tmp = std::env::temp_dir().join("ssd_cleaner_cli_dry_run_guard");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let sentinel = tmp.join("keep.dat");
        fs::write(&sentinel, vec![1u8; 2048]).unwrap();

        let stats = remove_tree_safe(&tmp, true, true);
        assert_eq!(stats.bytes_reclaimed, 2048);
        assert_eq!(stats.files_deleted, 1);
        assert!(sentinel.exists(), "Dry-run mode must never delete files");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[test]
    fn dry_run_guard_skips_ntfs_junctions() {
        use std::process::Command;

        let base = std::env::temp_dir().join("ssd_cleaner_cli_junction_guard");
        let _ = fs::remove_dir_all(&base);
        let target = base.join("target");
        let parent = base.join("parent");
        let link = parent.join("junction");

        fs::create_dir_all(&target).unwrap();
        fs::create_dir_all(&parent).unwrap();
        let file = target.join("protected.txt");
        fs::write(&file, b"do not touch").unwrap();

        let status = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                target.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        assert!(is_reparse_point(&link));
        assert_eq!(dir_size_no_reparse(&parent), (0, 0));

        let dry = remove_tree_safe(&parent, true, true);
        assert_eq!(dry.bytes_reclaimed, 0);
        assert_eq!(dry.files_deleted, 0);
        assert!(file.exists());

        let _ = fs::remove_dir(&link);
        let _ = fs::remove_dir_all(&base);
    }
}
