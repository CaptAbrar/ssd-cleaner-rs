#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod categories;
mod cli;
mod safety;

use categories::{clean_category, default_categories, scan_category, CategoryId, CategoryState};
use eframe::egui;
use safety::{format_bytes, CleanStats};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use sysinfo::{Disks, System};

#[derive(Debug, Clone)]
struct DriveInfo {
    mount: String,
    total_bytes: u64,
    free_bytes: u64,
}

enum WorkerMsg {
    ScanComplete {
        categories: Vec<CategoryState>,
        drives: Vec<DriveInfo>,
    },
    LogLine(String),
    CleanComplete {
        dry_run: bool,
        stats: CleanStats,
        drives: Vec<DriveInfo>,
    },
}

struct SsdCleanerApp {
    categories: Vec<CategoryState>,
    drives: Vec<DriveInfo>,
    retention_days: u64,
    busy: bool,
    status_text: String,
    logs: Vec<String>,
    show_confirm_modal: bool,
    rx: Receiver<WorkerMsg>,
    tx: Sender<WorkerMsg>,
}

fn read_drives() -> Vec<DriveInfo> {
    let disks = Disks::new_with_refreshed_list();
    let mut out = Vec::new();
    for d in disks.list() {
        let mount = d.mount_point().to_string_lossy().to_string();
        if mount.starts_with("C:") || mount.starts_with("D:") || mount.starts_with("E:") {
            out.push(DriveInfo {
                mount: mount.trim_end_matches('\\').to_string(),
                total_bytes: d.total_space(),
                free_bytes: d.available_space(),
            });
        }
    }
    out.sort_by(|a, b| a.mount.cmp(&b.mount));
    out
}

fn is_brave_running() -> bool {
    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes()
        .values()
        .any(|p| p.name().to_string_lossy().eq_ignore_ascii_case("brave.exe"))
}

impl SsdCleanerApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            categories: default_categories(),
            drives: read_drives(),
            retention_days: 7,
            busy: false,
            status_text: "Ready — click Scan to inspect reclaimable space.".to_string(),
            logs: vec![
                "SSD Cleaner & Antigravity Brain Compactor initialized.".to_string(),
                "Safety: NTFS junctions/reparse points are strictly skipped; .md artifacts are preserved.".to_string(),
            ],
            show_confirm_modal: false,
            rx,
            tx,
        };
        app.start_scan();
        app
    }

    fn start_scan(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status_text = "Scanning C:\\Users, Antigravity brain, and dev caches...".to_string();
        let tx = self.tx.clone();
        let mut cats = self.categories.clone();
        let days = self.retention_days;

        thread::spawn(move || {
            let brave_running = is_brave_running();
            for c in &mut cats {
                scan_category(c, days, brave_running);
            }
            let drives = read_drives();
            let _ = tx.send(WorkerMsg::ScanComplete {
                categories: cats,
                drives,
            });
        });
    }

    fn start_clean(&mut self, dry_run: bool) {
        if self.busy {
            return;
        }
        let selected: Vec<CategoryId> = self
            .categories
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.id)
            .collect();
        if selected.is_empty() {
            self.logs.push("No categories selected.".to_string());
            return;
        }

        self.busy = true;
        self.status_text = if dry_run {
            "Running dry-run preview (zero files will be modified)...".to_string()
        } else {
            "Cleaning selected categories...".to_string()
        };
        let tx = self.tx.clone();
        let days = self.retention_days;

        thread::spawn(move || {
            let mut total = CleanStats::default();
            let _ = tx.send(WorkerMsg::LogLine(if dry_run {
                "--- Starting Dry-Run Preview ---".to_string()
            } else {
                "--- Starting Cleanup ---".to_string()
            }));

            for id in selected {
                let s = clean_category(id, days, dry_run, &mut |line| {
                    let _ = tx.send(WorkerMsg::LogLine(line));
                });
                total.add(s);
            }
            let drives = read_drives();
            let _ = tx.send(WorkerMsg::CleanComplete {
                dry_run,
                stats: total,
                drives,
            });
        });
    }

    fn poll_worker(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::ScanComplete { categories, drives } => {
                    let total: u64 = categories.iter().map(|c| c.reclaimable_bytes).sum();
                    self.categories = categories;
                    self.drives = drives;
                    self.busy = false;
                    self.status_text = format!(
                        "Scan complete — {} total reclaimable across all categories.",
                        format_bytes(total)
                    );
                    self.logs.push(self.status_text.clone());
                }
                WorkerMsg::LogLine(line) => {
                    self.logs.push(line);
                }
                WorkerMsg::CleanComplete {
                    dry_run,
                    stats,
                    drives,
                } => {
                    self.drives = drives;
                    self.busy = false;
                    let summary = if dry_run {
                        format!(
                            "Dry-run finished: would reclaim {} ({} items). No files were deleted.",
                            format_bytes(stats.bytes_reclaimed),
                            stats.files_deleted
                        )
                    } else {
                        format!(
                            "Cleanup complete: reclaimed {} ({} items deleted, {} locked/skipped).",
                            format_bytes(stats.bytes_reclaimed),
                            stats.files_deleted,
                            stats.files_skipped
                        )
                    };
                    self.status_text = summary.clone();
                    self.logs.push(summary);
                    if !dry_run {
                        self.start_scan();
                    }
                }
            }
        }
    }

    fn selected_reclaimable(&self) -> u64 {
        self.categories
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.reclaimable_bytes)
            .sum()
    }
}

impl eframe::App for SsdCleanerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker();
        if self.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(
                    egui::RichText::new("SSD Cleaner & Antigravity Brain Compactor")
                        .strong()
                        .size(20.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.busy {
                        ui.spinner();
                    }
                    ui.label(
                        egui::RichText::new(&self.status_text)
                            .weak()
                            .size(12.0),
                    );
                });
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for drv in &self.drives {
                    let used = drv.total_bytes.saturating_sub(drv.free_bytes);
                    let ratio = if drv.total_bytes > 0 {
                        (used as f32) / (drv.total_bytes as f32)
                    } else {
                        0.0
                    };
                    egui::Frame::group(ui.style())
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_min_width(250.0);
                            ui.horizontal(|ui| {
                                ui.strong(&drv.mount);
                                ui.label(format!(
                                    "{} free / {} total",
                                    format_bytes(drv.free_bytes),
                                    format_bytes(drv.total_bytes)
                                ));
                            });
                            let bar_color = if ratio > 0.85 {
                                egui::Color32::from_rgb(220, 75, 75)
                            } else if ratio > 0.70 {
                                egui::Color32::from_rgb(230, 165, 50)
                            } else {
                                egui::Color32::from_rgb(65, 175, 120)
                            };
                            ui.add(
                                egui::ProgressBar::new(ratio)
                                    .fill(bar_color)
                                    .desired_height(10.0),
                            );
                        });
                }
            });
            ui.add_space(6.0);
        });

        egui::TopBottomPanel::bottom("logs_panel")
            .resizable(true)
            .default_height(155.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Activity Log");
                    if ui.small_button("Clear Log").clicked() {
                        self.logs.clear();
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.label(egui::RichText::new(line).monospace().size(11.5));
                        }
                    });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            // Controls row
            ui.horizontal(|ui| {
                let scan_btn = ui.add_enabled(!self.busy, egui::Button::new("Scan / Refresh"));
                if scan_btn.clicked() {
                    self.start_scan();
                }

                let dry_btn = ui.add_enabled(!self.busy, egui::Button::new("Dry-Run Preview"));
                if dry_btn.clicked() {
                    self.start_clean(true);
                }

                let sel_bytes = self.selected_reclaimable();
                let clean_label = format!("Clean Selected ({})", format_bytes(sel_bytes));
                let clean_btn = ui.add_enabled(
                    !self.busy && self.categories.iter().any(|c| c.selected),
                    egui::Button::new(
                        egui::RichText::new(clean_label)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(195, 55, 55)),
                );
                if clean_btn.clicked() {
                    self.show_confirm_modal = true;
                }

                ui.separator();
                ui.label("Keep recent brain chats:");
                let slider = ui.add_enabled(
                    !self.busy,
                    egui::Slider::new(&mut self.retention_days, 1..=90).suffix(" days"),
                );
                if slider.drag_stopped() {
                    self.start_scan();
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.small_button("Select All").clicked() {
                    for c in &mut self.categories {
                        c.selected = true;
                    }
                }
                if ui.small_button("Select None").clicked() {
                    for c in &mut self.categories {
                        c.selected = false;
                    }
                }
            });
            ui.separator();

            egui::ScrollArea::vertical().show(ui, |ui| {
                for cat in &mut self.categories {
                    egui::Frame::group(ui.style())
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_enabled(!self.busy, egui::Checkbox::new(&mut cat.selected, ""));
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.strong(cat.name);
                                        if let Some(warn) = &cat.warning {
                                            ui.label(
                                                egui::RichText::new(format!("⚠ {warn}"))
                                                    .color(egui::Color32::from_rgb(240, 185, 65))
                                                    .size(11.5),
                                            );
                                        }
                                    });
                                    ui.label(egui::RichText::new(cat.description).weak().size(12.0));
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let size_color = if cat.reclaimable_bytes > 500 * 1024 * 1024 {
                                            egui::Color32::from_rgb(240, 120, 90)
                                        } else if cat.reclaimable_bytes > 0 {
                                            egui::Color32::from_rgb(120, 200, 145)
                                        } else {
                                            egui::Color32::GRAY
                                        };
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new(format_bytes(cat.reclaimable_bytes))
                                                    .strong()
                                                    .size(14.0)
                                                    .color(size_color),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("{} items", cat.item_count))
                                                    .weak()
                                                    .size(11.0),
                                            );
                                        });
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        });

        // Explicit confirmation modal before real deletion
        if self.show_confirm_modal {
            egui::Window::new("Confirm Cleanup")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Permanently clean selected categories (~{})?",
                        format_bytes(self.selected_reclaimable())
                    ));
                    ui.add_space(6.0);
                    for c in self.categories.iter().filter(|c| c.selected) {
                        ui.label(format!(
                            "• {} ({})",
                            c.name,
                            format_bytes(c.reclaimable_bytes)
                        ));
                    }
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(
                            "NTFS junctions to D: and Antigravity .md artifacts will NOT be touched.",
                        )
                        .weak()
                        .size(11.5),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.show_confirm_modal = false;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Yes, Clean Now")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(egui::Color32::from_rgb(195, 55, 55)),
                            )
                            .clicked()
                        {
                            self.show_confirm_modal = false;
                            self.start_clean(false);
                        }
                    });
                });
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        match cli::parse_cli_args(&args) {
            Ok(opts) if opts.help => {
                print!("{}", cli::help_text());
                return Ok(());
            }
            Ok(opts) if opts.version => {
                println!("{}", cli::APP_VERSION);
                return Ok(());
            }
            Ok(opts) if opts.is_headless() => {
                let brave_running = is_brave_running();
                let report = cli::run_headless_dry_run(&opts, brave_running);
                if opts.json {
                    print!("{}", cli::format_report_json(&report));
                } else {
                    print!("{}", cli::format_report_text(&report));
                }
                return Ok(());
            }
            Ok(_) => {}
            Err(err) => {
                eprintln!("Error: {err}");
                std::process::exit(2);
            }
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 700.0])
            .with_min_inner_size([760.0, 540.0])
            .with_title("SSD Cleaner & Antigravity Brain Compactor"),
        ..Default::default()
    };
    eframe::run_native(
        "SSD Cleaner & Antigravity Brain Compactor",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(SsdCleanerApp::new(cc)))
        }),
    )
}
