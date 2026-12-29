// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\ui.rs
// Dwhoaq Commercial UI (`unslop-anything` Monochrome Dark Console + Crimson #E11D48 accent).
// Hard License + HWID Gate -> Universal PC/Laptop Dashboard with Bilingual VI/EN toggle.

use dwhoaq_core::hardware::suggested_mode;
use dwhoaq_core::i18n::Lang;
use dwhoaq_core::license::{
    activate_license, clear_saved_license, compute_machine_hwid, load_saved_license,
    ActivatedLicense,
};
use dwhoaq_core::model::{
    ActionOutcome, AppConfig, CustomGameEntry, GroupId, HardwareProfile, HistorySample, LogEntry,
    MachineMode, TelemetryHistory, TelemetrySnapshot, TweakId, TweakSafety, TweakSpec,
    TweakStatus,
};
use dwhoaq_core::tweaks::apply::{apply_custom_game, create_windows_restore_point, revert_custom_game};
use dwhoaq_core::tweaks::probe::is_custom_game_optimized;
use dwhoaq_core::tweaks::TweakEngine;
use dwhoaq_core::win_api::{
    browse_exe_dialog, is_elevated, launch_exe_with_affinity, open_uri, purge_ram_and_caches,
    relaunch_elevated, run_cmd, sample_telemetry, scan_running_user_apps, CpuTimesTracker,
};
use eframe::egui::{
    self, Align, Color32, FontFamily, FontId, Frame, Layout, Margin, Pos2, Rect, RichText,
    Rounding, ScrollArea, Sense, Stroke, Vec2,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BG_PAGE: Color32 = Color32::from_rgb(10, 10, 10);
const BG_SURFACE: Color32 = Color32::from_rgb(17, 17, 17);
const BG_RAISED: Color32 = Color32::from_rgb(23, 23, 23);
const BG_HOVER: Color32 = Color32::from_rgb(31, 31, 31);
const HAIRLINE: Color32 = Color32::from_rgb(38, 38, 38);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(250, 250, 250);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(161, 161, 170);
const TEXT_MUTED: Color32 = Color32::from_rgb(113, 113, 122);
const ACCENT: Color32 = Color32::from_rgb(225, 29, 72);
const ACCENT_HOVER: Color32 = Color32::from_rgb(244, 63, 94);
const STATUS_OK: Color32 = Color32::from_rgb(34, 197, 94);
const STATUS_WARN: Color32 = Color32::from_rgb(245, 158, 11);
const STATUS_ERR: Color32 = Color32::from_rgb(239, 68, 68);

enum WorkerMsg {
    Telemetry(TelemetrySnapshot),
    ProbeResult(BTreeMap<TweakId, TweakStatus>),
    Log(bool, String),
    ActionDone(ActionOutcome),
    RamTrimmed(usize, f64, f64, f64),
    GameDone(Result<String, String>),
    RestorePointDone(Result<String, String>),
    ActivationDone(Result<ActivatedLicense, String>),
}

pub struct DwhoaqApp {
    engine: Arc<TweakEngine>,
    config: AppConfig,
    hwid: String,
    license: Option<ActivatedLicense>,
    mode: MachineMode,

    // Activation gate state
    key_input: String,
    activating: bool,
    activation_err: Option<String>,
    copied_hwid_at: Option<Instant>,

    // Dashboard state
    statuses: BTreeMap<TweakId, TweakStatus>,
    active_group: GroupId,
    telemetry: TelemetrySnapshot,
    history: TelemetryHistory,
    logs: Vec<LogEntry>,
    busy: bool,
    busy_label: String,
    needs_reboot_banner: bool,
    confirm_revert: bool,
    confirm_reboot: bool,
    show_logs: bool,
    elevated: bool,
    scanned_apps: Vec<(String, String)>,
    show_scanner: bool,

    rx: Receiver<WorkerMsg>,
    tx: mpsc::Sender<WorkerMsg>,
    last_tick: Instant,
}

impl DwhoaqApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<TweakEngine>) -> Self {
        apply_monochrome_theme(&cc.egui_ctx);

        let config = engine.load_config();
        let mode = config.mode.unwrap_or_else(|| suggested_mode(&engine.hardware));
        let hwid = compute_machine_hwid();
        let license = load_saved_license(&hwid);

        let mut statuses = BTreeMap::new();
        for s in engine.specs() {
            statuses.insert(s.id, TweakStatus::Checking);
        }

        let (tx, rx) = mpsc::channel();
        let elevated = is_elevated();

        // Background 1Hz pure Win32 telemetry loop
        let tel_tx = tx.clone();
        let ctx_clone = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let mut tracker = CpuTimesTracker::default();
            loop {
                let snap = sample_telemetry(&mut tracker);
                if tel_tx.send(WorkerMsg::Telemetry(snap)).is_err() {
                    break;
                }
                ctx_clone.request_repaint();
                std::thread::sleep(Duration::from_secs(1));
            }
        });

        let mut app = Self {
            engine: engine.clone(),
            config: config.clone(),
            hwid,
            license: license.clone(),
            mode,
            key_input: String::new(),
            activating: false,
            activation_err: None,
            copied_hwid_at: None,
            statuses,
            active_group: GroupId::Cpu,
            telemetry: TelemetrySnapshot::default(),
            history: TelemetryHistory::new(120),
            logs: Vec::new(),
            busy: false,
            busy_label: String::new(),
            needs_reboot_banner: false,
            confirm_revert: false,
            confirm_reboot: false,
            show_logs: true,
            elevated,
            scanned_apps: Vec::new(),
            show_scanner: false,
            rx,
            tx,
            last_tick: Instant::now(),
        };

        if license.is_some() {
            app.on_unlocked_startup();
        }

        app
    }

    fn on_unlocked_startup(&mut self) {
        let lang = self.config.lang;
        if !self.elevated {
            self.push_log(
                true,
                lang.pick(
                    "App chưa có quyền Administrator — hãy bấm 'Xin quyền Admin' để ghi HKLM/Services.",
                    "Running without Administrator rights — click 'Run as Admin' for HKLM/Services.",
                ),
            );
        } else {
            self.push_log(
                false,
                lang.pick("Khởi chạy với quyền Administrator.", "Running with Administrator privileges."),
            );
        }

        self.run_probe();
        if self.config.auto_apply_selected_on_startup {
            let ids: Vec<TweakId> = self
                .engine
                .specs()
                .iter()
                .filter(|s| self.config.is_selected(s.id))
                .map(|s| s.id)
                .collect();
            if !ids.is_empty() {
                self.run_apply(
                    ids,
                    lang.pick(
                        "Tự động áp dụng mục đã chọn khi mở app...",
                        "Auto-applying selected optimizations...",
                    ),
                );
            }
        } else if self.config.auto_trim_on_startup {
            self.run_ram_trim();
        }
    }

    fn lang(&self) -> Lang {
        self.config.lang
    }

    fn push_log(&mut self, is_error: bool, msg: impl Into<String>) {
        let secs = self.last_tick.elapsed().as_secs();
        let mins = (secs / 60) % 60;
        let rem = secs % 60;
        self.logs.push(LogEntry {
            timestamp: format!("+{mins:02}:{rem:02}"),
            is_error,
            message: msg.into(),
        });
        if self.logs.len() > 200 {
            self.logs.remove(0);
        }
    }

    fn run_probe(&mut self) {
        for s in self.engine.specs() {
            self.statuses.insert(s.id, TweakStatus::Checking);
        }
        let eng = self.engine.clone();
        let mode = self.mode;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = eng.probe_all(mode);
            let _ = tx.send(WorkerMsg::ProbeResult(res));
        });
    }

    fn run_apply(&mut self, ids: Vec<TweakId>, label: &str) {
        if self.busy || (ids.is_empty() && self.config.custom_games.is_empty()) {
            return;
        }
        self.busy = true;
        self.busy_label = label.to_string();
        let eng = self.engine.clone();
        let mode = self.mode;
        let games = self.config.custom_games.clone();
        let rp = self.config.create_restore_point_on_apply;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let outcome = eng.apply_list(&ids, mode, &games, rp, |is_err, line| {
                let _ = tx.send(WorkerMsg::Log(is_err, line));
            });
            for g in &games {
                match apply_custom_game(g) {
                    Ok(m) => {
                        let _ = tx.send(WorkerMsg::Log(false, m));
                    }
                    Err(e) => {
                        let _ = tx.send(WorkerMsg::Log(true, e));
                    }
                }
            }
            let _ = tx.send(WorkerMsg::ActionDone(outcome));
            let res = eng.probe_all(mode);
            let _ = tx.send(WorkerMsg::ProbeResult(res));
        });
    }

    fn run_revert_all(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.busy_label = self
            .lang()
            .pick("Đang khôi phục mặc định...", "Restoring system defaults...")
            .to_string();
        let eng = self.engine.clone();
        let mode = self.mode;
        let games = self.config.custom_games.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let outcome = eng.revert_all(&games, |is_err, line| {
                let _ = tx.send(WorkerMsg::Log(is_err, line));
            });
            let _ = tx.send(WorkerMsg::ActionDone(outcome));
            let res = eng.probe_all(mode);
            let _ = tx.send(WorkerMsg::ProbeResult(res));
        });
    }

    fn run_ram_trim(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.busy_label = self
            .lang()
            .pick("Đang xả RAM & Standby Cache...", "Purging RAM & Standby Cache...")
            .to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (n, before, after, standby) = purge_ram_and_caches();
            let _ = tx.send(WorkerMsg::RamTrimmed(n, before, after, standby));
        });
    }

    fn run_create_restore_point(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.busy_label = self
            .lang()
            .pick("Đang tạo Windows Restore Point...", "Creating Windows Restore Point...")
            .to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = create_windows_restore_point("Dwhoaq Manual Checkpoint");
            let _ = tx.send(WorkerMsg::RestorePointDone(res));
        });
    }

    fn trigger_activation(&mut self) {
        if self.activating {
            return;
        }
        self.activating = true;
        self.activation_err = None;
        let key = self.key_input.clone();
        let hwid = self.hwid.clone();
        let hw = self.engine.hardware.clone();
        let mode = self.mode;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = activate_license(&key, &hwid, &hw, mode);
            let _ = tx.send(WorkerMsg::ActivationDone(res));
        });
    }

    fn drain_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Telemetry(snap) => {
                    self.history.push(&snap);
                    self.telemetry = snap;
                }
                WorkerMsg::ProbeResult(map) => {
                    self.statuses = map;
                }
                WorkerMsg::Log(is_err, line) => {
                    self.push_log(is_err, line);
                }
                WorkerMsg::ActionDone(out) => {
                    self.busy = false;
                    self.busy_label.clear();
                    if out.needs_reboot {
                        self.needs_reboot_banner = true;
                    }
                    self.push_log(!out.ok, out.summary);
                }
                WorkerMsg::RamTrimmed(n, before, after, standby) => {
                    self.busy = false;
                    self.busy_label.clear();
                    let msg = if self.lang() == Lang::En {
                        format!(
                            "Trimmed {n} processes & Standby Cache: {before:.0} -> {after:.0} MB (Standby {standby:.0} MB)."
                        )
                    } else {
                        format!(
                            "Đã trim {n} tiến trình & xả Cache: {before:.0} MB -> {after:.0} MB (Standby còn {standby:.0} MB)."
                        )
                    };
                    self.push_log(false, msg);
                }
                WorkerMsg::GameDone(res) | WorkerMsg::RestorePointDone(res) => {
                    self.busy = false;
                    self.busy_label.clear();
                    match res {
                        Ok(s) => self.push_log(false, s),
                        Err(e) => self.push_log(true, e),
                    }
                }
                WorkerMsg::ActivationDone(res) => {
                    self.activating = false;
                    match res {
                        Ok(lic) => {
                            self.license = Some(lic);
                            self.activation_err = None;
                            self.config.mode = Some(self.mode);
                            self.engine.save_config(&self.config);
                            self.on_unlocked_startup();
                        }
                        Err(e) => {
                            self.activation_err = Some(e);
                        }
                    }
                }
            }
        }
    }

    fn selected_count(&self) -> usize {
        self.engine
            .specs()
            .iter()
            .filter(|s| self.config.is_selected(s.id))
            .count()
    }

    fn all_active_ids(&self) -> Vec<TweakId> {
        // One-button Optimize All executes all Safe tweaks + any opted-in Aggressive tweaks
        self.engine
            .specs()
            .iter()
            .filter(|s| s.safety == TweakSafety::Safe || self.config.is_selected(s.id))
            .map(|s| s.id)
            .collect()
    }
}

impl eframe::App for DwhoaqApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_messages();

        if self.license.is_none() {
            self.render_activation_gate(ctx);
            return;
        }

        self.render_dashboard(ctx);
    }
}

impl DwhoaqApp {
    fn render_activation_gate(&mut self, ctx: &egui::Context) {
        let lang = self.lang();
        let hw = self.engine.hardware.clone();

        egui::CentralPanel::default()
            .frame(Frame::none().fill(BG_PAGE).inner_margin(Margin::same(24.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("DWHOAQ")
                            .size(18.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(lang.pick(
                            "Cổng kích hoạt bản quyền thương mại",
                            "Commercial License Gate",
                        ))
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if hairline_button(ui, &format!("{} / {}", Lang::Vi.code(), Lang::En.code()))
                            .clicked()
                        {
                            self.config.lang = self.config.lang.toggle();
                            self.engine.save_config(&self.config);
                        }
                        if !self.elevated {
                            if hairline_button(ui, lang.pick("Xin quyền Admin", "Run as Admin"))
                                .clicked()
                                && relaunch_elevated()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    });
                });

                ui.add_space(28.0);

                let card_w = 564.0_f32;
                let left_pad = ((ui.available_width() - card_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(left_pad);

                    Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, HAIRLINE))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(Margin::same(26.0))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                            ui.set_min_width(512.0);
                            ui.set_max_width(512.0);

                            ui.label(
                                RichText::new(lang.pick(
                                    "KÍCH HOẠT DWHOAQ OPTIMIZER",
                                    "ACTIVATE DWHOAQ OPTIMIZER",
                                ))
                                .size(20.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(lang.pick(
                                    "Gửi Mã máy (HWID) bên dưới cho người bán để nhận License Key.",
                                    "Send the Hardware ID (HWID) below to your seller to receive a License Key.",
                                ))
                                .size(13.0)
                                .color(TEXT_SECONDARY),
                            );

                            ui.add_space(14.0);
                            draw_horizontal_hairline(ui);
                            ui.add_space(12.0);

                            // Detected Machine Info
                            let ram_gb = (hw.total_ram_mb as f64 / 1024.0).round();
                            let disk = if hw.c_drive_is_ssd { "SSD/NVMe" } else { "HDD" };
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {:.0} GB RAM · {} · {}",
                                    hw.cpu_name, hw.gpu_name, ram_gb, disk, hw.os_caption
                                ))
                                .size(12.0)
                                .family(FontFamily::Monospace)
                                .color(TEXT_SECONDARY),
                            );

                            ui.add_space(16.0);

                            // HWID Box
                            ui.label(
                                RichText::new(lang.pick("Mã máy (HWID)", "Hardware ID (HWID)"))
                                    .size(12.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                Frame::none()
                                    .fill(BG_PAGE)
                                    .stroke(Stroke::new(1.0_f32, HAIRLINE))
                                    .rounding(Rounding::same(4.0))
                                    .inner_margin(Margin::symmetric(12.0, 8.0))
                                    .show(ui, |ui| {
                                        ui.set_min_width(384.0);
                                        ui.set_max_width(384.0);
                                        ui.label(
                                            RichText::new(&self.hwid)
                                                .size(14.5)
                                                .strong()
                                                .family(FontFamily::Monospace)
                                                .color(TEXT_PRIMARY),
                                        );
                                    });
                                let copied_recently = self
                                    .copied_hwid_at
                                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                                let copy_lbl = if copied_recently {
                                    lang.pick("Đã chép!", "Copied!")
                                } else {
                                    lang.pick("Copy HWID", "Copy HWID")
                                };
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(copy_lbl).size(12.5).color(TEXT_PRIMARY))
                                            .fill(BG_RAISED)
                                            .stroke(Stroke::new(1.0_f32, HAIRLINE))
                                            .rounding(Rounding::same(5.0))
                                            .min_size(Vec2::new(96.0, 34.0)),
                                    )
                                    .clicked()
                                {
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_text(self.hwid.clone());
                                        self.copied_hwid_at = Some(Instant::now());
                                    }
                                }
                            });

                            ui.add_space(16.0);

                            // Manual Machine Mode Selection (PC Desktop vs Laptop)
                            ui.label(
                                RichText::new(lang.pick(
                                    "Chọn loại máy của bạn (PC / Laptop)",
                                    "Select Device Profile (PC / Laptop)",
                                ))
                                .size(12.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                for m in [MachineMode::PcDesktop, MachineMode::Laptop] {
                                    let active = self.mode == m;
                                    let btn = egui::Button::new(
                                        RichText::new(m.label(lang))
                                            .size(13.0)
                                            .strong()
                                            .color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                                    )
                                    .fill(if active { BG_RAISED } else { BG_PAGE })
                                    .stroke(Stroke::new(
                                        1.2_f32,
                                        if active { ACCENT } else { HAIRLINE },
                                    ))
                                    .rounding(Rounding::same(4.0))
                                    .min_size(Vec2::new(252.0, 36.0));
                                    if ui.add(btn).clicked() {
                                        self.mode = m;
                                        self.config.mode = Some(m);
                                        self.engine.save_config(&self.config);
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(self.mode.badge_note(lang))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );

                            ui.add_space(16.0);

                            // License Key Input
                            ui.label(
                                RichText::new(lang.pick(
                                    "Nhập License Key (Offline DWQ1... hoặc Serial Online)",
                                    "Enter License Key (Offline DWQ1... or Online Serial)",
                                ))
                                .size(12.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let te = egui::TextEdit::singleline(&mut self.key_input)
                                    .desired_width(408.0)
                                    .margin(Vec2::new(10.0, 8.0))
                                    .font(FontId::new(13.0, FontFamily::Monospace))
                                    .hint_text("DWQ1.eyJo... hoặc XXXX-XXXX-XXXX");
                                let resp = ui.add(te);
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    self.trigger_activation();
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(lang.pick("Dán", "Paste"))
                                                .size(12.5)
                                                .color(TEXT_PRIMARY),
                                        )
                                        .fill(BG_RAISED)
                                        .stroke(Stroke::new(1.0_f32, HAIRLINE))
                                        .rounding(Rounding::same(5.0))
                                        .min_size(Vec2::new(96.0, 34.0)),
                                    )
                                    .clicked()
                                {
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        if let Ok(t) = cb.get_text() {
                                            self.key_input = t.trim().to_string();
                                        }
                                    }
                                }
                            });

                            if let Some(err) = &self.activation_err {
                                ui.add_space(8.0);
                                ui.label(RichText::new(err).size(12.5).color(STATUS_ERR));
                            }

                            ui.add_space(16.0);

                            ui.horizontal(|ui| {
                                let lbl = if self.activating {
                                    lang.pick("Đang xác thực...", "Verifying...")
                                } else {
                                    lang.pick("Kích hoạt bản quyền", "Activate License")
                                };
                                if ui
                                    .add_enabled(
                                        !self.activating && !self.key_input.trim().is_empty(),
                                        primary_crimson_button(lbl, 210.0),
                                    )
                                    .clicked()
                                {
                                    self.trigger_activation();
                                }
                                if self.activating {
                                    ui.add_space(8.0);
                                    ui.spinner();
                                }
                            });
                            });
                        });
                });
            });
    }

    fn render_dashboard(&mut self, ctx: &egui::Context) {
        let lang = self.lang();
        let hw = self.engine.hardware.clone();
        let ram_gb = (hw.total_ram_mb as f64 / 1024.0).round();

        // Top Bar: Brand + Detected Hardware + Mode/Lang + 1-Click Actions
        egui::TopBottomPanel::top("header_bar")
            .frame(
                Frame::none()
                    .fill(BG_PAGE)
                    .inner_margin(Margin::symmetric(18.0, 12.0))
                    .stroke(Stroke::new(1.0_f32, HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("DWHOAQ")
                                    .size(17.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            if let Some(lic) = &self.license {
                                ui.label(
                                    RichText::new(format!(
                                        "[{} · {}]",
                                        lic.tier,
                                        lic.expiry_display(lang == Lang::En)
                                    ))
                                    .size(11.5)
                                    .family(FontFamily::Monospace)
                                    .color(STATUS_OK),
                                );
                            }
                        });
                        let admin_txt = if self.elevated {
                            lang.pick("Admin", "Admin")
                        } else {
                            lang.pick("Chuẩn (Thiếu Admin)", "Standard (No Admin)")
                        };
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {:.0}GB · {} · {}",
                                hw.cpu_name, hw.gpu_name, ram_gb, hw.os_caption, admin_txt
                            ))
                            .size(12.0)
                            .color(if self.elevated { TEXT_SECONDARY } else { STATUS_WARN }),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if hairline_button(ui, lang.code()).clicked() {
                            self.config.lang = self.config.lang.toggle();
                            self.engine.save_config(&self.config);
                        }

                        // Manual PC Desktop / Laptop mode toggle
                        let mode_lbl = self.mode.label(lang);
                        if hairline_button(ui, mode_lbl)
                            .on_hover_text(self.mode.badge_note(lang))
                            .clicked()
                        {
                            self.mode = match self.mode {
                                MachineMode::PcDesktop => MachineMode::Laptop,
                                MachineMode::Laptop => MachineMode::PcDesktop,
                            };
                            self.config.mode = Some(self.mode);
                            self.engine.save_config(&self.config);
                            self.run_probe();
                        }

                        if !self.elevated {
                            if hairline_button(ui, lang.pick("Xin Admin", "Admin"))
                                .clicked()
                                && relaunch_elevated()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }

                        if self.confirm_revert {
                            if danger_outline_button(
                                ui,
                                lang.pick("Xác nhận Khôi phục?", "Confirm Revert?"),
                            )
                            .clicked()
                            {
                                self.confirm_revert = false;
                                self.run_revert_all();
                            }
                            if hairline_button(ui, lang.pick("Hủy", "Cancel")).clicked() {
                                self.confirm_revert = false;
                            }
                        } else if ui
                            .add_enabled(
                                !self.busy,
                                hairline_widget(lang.pick("Khôi phục mặc định", "Restore")),
                            )
                            .clicked()
                        {
                            self.confirm_revert = true;
                        }

                        if ui
                            .add_enabled(
                                !self.busy,
                                hairline_widget(lang.pick("Xả RAM & Cache", "Purge RAM")),
                            )
                            .clicked()
                        {
                            self.run_ram_trim();
                        }

                        let sel_cnt = self.selected_count();
                        let sel_lbl = if lang == Lang::En {
                            format!("Apply Selected ({sel_cnt})")
                        } else {
                            format!("Áp dụng đã chọn ({sel_cnt})")
                        };
                        if ui
                            .add_enabled(!self.busy && sel_cnt > 0, hairline_widget(&sel_lbl))
                            .clicked()
                        {
                            let ids: Vec<TweakId> = self
                                .engine
                                .specs()
                                .iter()
                                .filter(|s| self.config.is_selected(s.id))
                                .map(|s| s.id)
                                .collect();
                            self.run_apply(
                                ids,
                                lang.pick("Đang áp dụng các mục đã chọn...", "Applying selected tweaks..."),
                            );
                        }

                        let opt_all_ids = self.all_active_ids();
                        if ui
                            .add_enabled(
                                !self.busy,
                                primary_crimson_button(
                                    lang.pick("Tối ưu tất cả", "Optimize All"),
                                    118.0,
                                ),
                            )
                            .on_hover_text(format!("{} tweaks + Game Booster", opt_all_ids.len()))
                            .clicked()
                        {
                            self.run_apply(
                                opt_all_ids,
                                lang.pick(
                                    "Đang tối ưu toàn hệ thống & Game...",
                                    "Applying full system & game optimization...",
                                ),
                            );
                        }
                    });
                });

                if self.busy || self.needs_reboot_banner {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if self.busy {
                            ui.spinner();
                            ui.label(RichText::new(&self.busy_label).size(12.5).color(TEXT_PRIMARY));
                        }
                        if self.needs_reboot_banner && !self.busy {
                            ui.label(
                                RichText::new(lang.pick(
                                    "Cần Restart Windows: một số thiết lập kernel/driver sẽ hiệu lực sau khi khởi động lại.",
                                    "Restart Required: kernel/driver optimizations take effect after Windows reboot.",
                                ))
                                .size(12.5)
                                .color(STATUS_WARN),
                            );
                            if self.confirm_reboot {
                                if danger_outline_button(
                                    ui,
                                    lang.pick("Restart ngay (5s)", "Restart Now (5s)"),
                                )
                                .clicked()
                                {
                                    self.confirm_reboot = false;
                                    let _ = run_cmd("shutdown", &["/r", "/t", "5"]);
                                }
                                if hairline_button(ui, lang.pick("Để sau", "Later")).clicked() {
                                    self.confirm_reboot = false;
                                }
                            } else if hairline_button(ui, lang.pick("Restart máy", "Restart PC"))
                                .clicked()
                            {
                                self.confirm_reboot = true;
                            }
                        }
                    });
                }
            });

        // Live Win32 Telemetry Strip + 120s Sparkline Chart
        egui::TopBottomPanel::top("telemetry_strip")
            .frame(
                Frame::none()
                    .fill(BG_SURFACE)
                    .inner_margin(Margin::symmetric(18.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, HAIRLINE)),
            )
            .show(ctx, |ui| {
                let avail_w = ui.available_width();
                let chart_w = (avail_w * 0.29).clamp(240.0, 350.0);
                let metrics_w = (avail_w - chart_w - 16.0).max(400.0);

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(metrics_w, 66.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let avail = (metrics_w - 36.0).max(400.0);
                            let w1 = (avail * 0.30).max(175.0);
                            let w2 = (avail * 0.18).max(115.0);
                            let w3 = (avail * 0.27).max(165.0);
                            let w4 = (avail - w1 - w2 - w3).max(135.0);
                            let t = &self.telemetry;

                            metric_column(
                                ui,
                                w1,
                                lang.pick("RAM Đang dùng", "RAM Used"),
                                if t.sample_ok {
                                    format!("{:.0} / {:.0} MB", t.used_ram_mb, t.total_ram_mb)
                                } else {
                                    lang.pick("Đang đọc...", "Sampling...").into()
                                },
                                if lang == Lang::En {
                                    format!("Avail {:.0} · Free {:.0} MB", t.avail_ram_mb, t.true_free_mb)
                                } else {
                                    format!("Khả dụng {:.0} · Trống {:.0} MB", t.avail_ram_mb, t.true_free_mb)
                                },
                                TEXT_PRIMARY,
                            );
                            vertical_hairline(ui, 56.0);

                            let cache_col = if t.standby_mb > 3500.0 {
                                STATUS_WARN
                            } else {
                                TEXT_PRIMARY
                            };
                            metric_column(
                                ui,
                                w2,
                                lang.pick("Cache RAM (Standby)", "Standby Cache"),
                                format!("{:.0} MB", t.standby_mb),
                                format!("Modified {:.0} MB", t.modified_mb),
                                cache_col,
                            );
                            vertical_hairline(ui, 56.0);

                            metric_column(
                                ui,
                                w3,
                                lang.pick("CPU & Tải hệ thống", "CPU & System Load"),
                                format!("{:.1}% · {} proc", t.cpu_percent, t.process_count),
                                format!("{} threads · {} handles", t.thread_count, t.handle_count),
                                TEXT_PRIMARY,
                            );
                            vertical_hairline(ui, 56.0);

                            ui.vertical(|ui| {
                                ui.set_min_width(w4);
                                ui.set_max_width(w4);
                                ui.label(
                                    RichText::new(lang.pick("Nền tảng & Bảo mật", "Power & Security"))
                                        .size(12.0)
                                        .color(TEXT_SECONDARY),
                                );
                                ui.label(
                                    RichText::new(&t.active_power_scheme)
                                        .size(13.0)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.horizontal(|ui| {
                                    let (tp_txt, tp_col) = match t.tamper_protected {
                                        Some(true) => (lang.pick("Tamper: Bật", "Tamper: On"), STATUS_WARN),
                                        Some(false) => (lang.pick("Tamper: Tắt", "Tamper: Off"), STATUS_OK),
                                        None => ("Tamper: N/A", TEXT_MUTED),
                                    };
                                    ui.label(RichText::new(tp_txt).size(11.5).color(tp_col));
                                    if t.tamper_protected == Some(true)
                                        && ui
                                            .small_button(
                                                RichText::new("Win Security")
                                                    .size(11.0)
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .clicked()
                                    {
                                        open_uri("windowsdefender://threatsettings/");
                                    }
                                });
                            });
                        },
                    );

                    ui.add_space(8.0);
                    draw_120s_chart(ui, chart_w, 66.0, &self.history.samples);
                });
            });

        // Bottom Collapsible Log Panel
        egui::TopBottomPanel::bottom("log_panel")
            .frame(
                Frame::none()
                    .fill(BG_SURFACE)
                    .inner_margin(Margin::symmetric(18.0, 8.0))
                    .stroke(Stroke::new(1.0_f32, HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let toggle_lbl = if self.show_logs {
                        lang.pick("▼ Nhật ký thực thi", "▼ Execution Log")
                    } else {
                        lang.pick("▶ Nhật ký thực thi", "▶ Execution Log")
                    };
                    if ui
                        .button(RichText::new(toggle_lbl).size(12.5).color(TEXT_PRIMARY))
                        .clicked()
                    {
                        self.show_logs = !self.show_logs;
                    }
                    ui.label(
                        RichText::new(format!("({})", self.logs.len()))
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button(
                                RichText::new(lang.pick("Xóa log", "Clear Log"))
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            )
                            .clicked()
                        {
                            self.logs.clear();
                        }
                    });
                });

                if self.show_logs {
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("log_scroll")
                        .max_height(100.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for entry in &self.logs {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(&entry.timestamp)
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(&entry.message)
                                            .size(12.0)
                                            .family(FontFamily::Monospace)
                                            .color(if entry.is_error {
                                                STATUS_ERR
                                            } else {
                                                TEXT_SECONDARY
                                            }),
                                    );
                                });
                            }
                        });
                }
            });

        // Left Sidebar: 6 Groups + Startup Options + Tools
        egui::SidePanel::left("group_sidebar")
            .exact_width(256.0)
            .resizable(false)
            .frame(
                Frame::none()
                    .fill(BG_PAGE)
                    .inner_margin(Margin::symmetric(12.0, 12.0))
                    .stroke(Stroke::new(1.0_f32, HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(lang.pick("Nhóm tối ưu", "Optimization Groups"))
                        .size(13.0)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(8.0);

                for group in GroupId::ALL {
                    let is_active = self.active_group == group;
                    let (applied_cnt, total_cnt) = if group == GroupId::GameBooster {
                        let a = self
                            .config
                            .custom_games
                            .iter()
                            .filter(|g| is_custom_game_optimized(g))
                            .count();
                        (a, self.config.custom_games.len())
                    } else {
                        let group_specs: Vec<&TweakSpec> = self
                            .engine
                            .specs()
                            .iter()
                            .filter(|s| s.group == group)
                            .collect();
                        let a = group_specs
                            .iter()
                            .filter(|s| self.statuses.get(&s.id).is_some_and(|st| st.is_applied()))
                            .count();
                        (a, group_specs.len())
                    };

                    let row_fill = if is_active {
                        BG_RAISED
                    } else {
                        Color32::TRANSPARENT
                    };
                    Frame::none()
                        .fill(row_fill)
                        .rounding(Rounding::same(5.0))
                        .inner_margin(Margin::symmetric(8.0, 7.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if is_active {
                                    let (rect, _) =
                                        ui.allocate_exact_size(Vec2::new(3.0, 18.0), Sense::hover());
                                    ui.painter().rect_filled(rect, 1.5, ACCENT);
                                } else {
                                    ui.add_space(3.0);
                                }

                                if group != GroupId::GameBooster {
                                    let group_specs: Vec<&TweakSpec> = self
                                        .engine
                                        .specs()
                                        .iter()
                                        .filter(|s| s.group == group)
                                        .collect();
                                    let all_chk =
                                        group_specs.iter().all(|s| self.config.is_selected(s.id));
                                    let mut chk = all_chk;
                                    if ui.checkbox(&mut chk, "").changed() {
                                        for s in &group_specs {
                                            self.config.set_selected(s.id, chk);
                                        }
                                        self.engine.save_config(&self.config);
                                    }
                                } else {
                                    ui.add_space(21.0);
                                }

                                let btn = ui.add(
                                    egui::Button::new(
                                        RichText::new(group.label(lang)).size(13.0).color(
                                            if is_active {
                                                TEXT_PRIMARY
                                            } else {
                                                TEXT_SECONDARY
                                            },
                                        ),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE),
                                );
                                if btn.clicked() {
                                    self.active_group = group;
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{applied_cnt}/{total_cnt}"))
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(if total_cnt > 0 && applied_cnt == total_cnt {
                                                STATUS_OK
                                            } else {
                                                TEXT_MUTED
                                            }),
                                    );
                                });
                            });
                        });
                    ui.add_space(2.0);
                }

                ui.add_space(10.0);
                draw_horizontal_hairline(ui);
                ui.add_space(10.0);

                ui.label(
                    RichText::new(lang.pick("Tùy chọn khởi động & An toàn", "Startup & Safety"))
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(6.0);

                if ui
                    .checkbox(
                        &mut self.config.auto_trim_on_startup,
                        RichText::new(lang.pick("Tự xả RAM & Cache", "Auto Purge RAM on Start"))
                            .size(12.0)
                            .color(TEXT_PRIMARY),
                    )
                    .changed()
                {
                    self.engine.save_config(&self.config);
                }

                if ui
                    .checkbox(
                        &mut self.config.auto_apply_selected_on_startup,
                        RichText::new(lang.pick("Tự chạy mục đã chọn", "Auto Apply Selected"))
                            .size(12.0)
                            .color(TEXT_PRIMARY),
                    )
                    .changed()
                {
                    self.engine.save_config(&self.config);
                }

                if ui
                    .checkbox(
                        &mut self.config.create_restore_point_on_apply,
                        RichText::new(lang.pick("Tạo Restore Point trước khi tối ưu", "Create Restore Point"))
                            .size(12.0)
                            .color(TEXT_PRIMARY),
                    )
                    .changed()
                {
                    self.engine.save_config(&self.config);
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.busy,
                            hairline_widget(lang.pick("Quét lại", "Re-scan")),
                        )
                        .clicked()
                    {
                        self.run_probe();
                    }
                    if ui
                        .add_enabled(
                            !self.busy,
                            hairline_widget(lang.pick("Tạo Restore", "Checkpoint")),
                        )
                        .clicked()
                    {
                        self.run_create_restore_point();
                    }
                });

                ui.add_space(6.0);
                if ui
                    .small_button(
                        RichText::new(lang.pick("Đổi License Key", "Switch License Key"))
                            .size(11.5)
                            .color(TEXT_MUTED),
                    )
                    .clicked()
                {
                    clear_saved_license();
                    self.license = None;
                }
            });

        // Main Workspace Panel
        egui::CentralPanel::default()
            .frame(Frame::none().fill(BG_PAGE).inner_margin(Margin::symmetric(22.0, 16.0)))
            .show(ctx, |ui| {
                let group = self.active_group;

                if group == GroupId::GameBooster {
                    self.render_game_booster_panel(ui, lang, &hw);
                    return;
                }

                let group_specs: Vec<TweakSpec> = self
                    .engine
                    .specs()
                    .iter()
                    .filter(|s| s.group == group)
                    .cloned()
                    .collect();

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(group.label(lang))
                                .size(20.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(group.description(lang))
                                .size(13.0)
                                .color(TEXT_SECONDARY),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if hairline_button(ui, lang.pick("Bỏ chọn nhóm", "Clear Group")).clicked() {
                            for s in &group_specs {
                                self.config.set_selected(s.id, false);
                            }
                            self.engine.save_config(&self.config);
                        }
                        if hairline_button(ui, lang.pick("Chọn cả nhóm", "Select Group")).clicked()
                        {
                            for s in &group_specs {
                                self.config.set_selected(s.id, true);
                            }
                            self.engine.save_config(&self.config);
                        }
                    });
                });

                // Services Safety Presets (Gọn nhẹ An toàn vs Tối đa / Cứng tay)
                if group == GroupId::Services {
                    ui.add_space(10.0);
                    Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, HAIRLINE))
                        .rounding(Rounding::same(5.0))
                        .inner_margin(Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(lang.pick("Chọn nhanh mức Services:", "Quick Services Preset:"))
                                        .size(12.5)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                if hairline_button(
                                    ui,
                                    lang.pick(
                                        "Gọn nhẹ An toàn (Khuyên dùng)",
                                        "Safe Lite (Recommended)",
                                    ),
                                )
                                .clicked()
                                {
                                    for s in &group_specs {
                                        self.config
                                            .set_selected(s.id, s.safety == TweakSafety::Safe);
                                    }
                                    self.config.set_selected(TweakId::CpuMitigationsOff, false);
                                    self.config.set_selected(TweakId::CpuDisableVbsHvci, false);
                                    self.engine.save_config(&self.config);
                                }
                                if danger_outline_button(
                                    ui,
                                    lang.pick(
                                        "Tối đa / Cứng tay [Tắt Update/Store/LAN]",
                                        "Max / Aggressive [Disables Update/Store/SMB]",
                                    ),
                                )
                                .clicked()
                                {
                                    for s in &group_specs {
                                        self.config.set_selected(s.id, true);
                                    }
                                    self.engine.save_config(&self.config);
                                }
                            });
                        });
                }

                ui.add_space(10.0);
                draw_horizontal_hairline(ui);

                ScrollArea::vertical()
                    .id_salt("tweaks_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for spec in &group_specs {
                            let status = self
                                .statuses
                                .get(&spec.id)
                                .cloned()
                                .unwrap_or(TweakStatus::Checking);
                            let mut checked = self.config.is_selected(spec.id);

                            Frame::none()
                                .inner_margin(Margin::symmetric(4.0, 11.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, "").changed() {
                                            self.config.set_selected(spec.id, checked);
                                            self.engine.save_config(&self.config);
                                        }

                                        ui.vertical(|ui| {
                                            ui.set_max_width((ui.available_width() - 210.0).max(220.0));
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    RichText::new(spec.title(lang))
                                                        .size(13.5)
                                                        .strong()
                                                        .color(TEXT_PRIMARY),
                                                );
                                                if spec.safety == TweakSafety::Aggressive {
                                                    ui.label(
                                                        RichText::new(lang.pick("[Cảnh báo]", "[Caution]"))
                                                            .size(11.0)
                                                            .family(FontFamily::Monospace)
                                                            .color(STATUS_WARN),
                                                    );
                                                }
                                                if spec.needs_reboot {
                                                    ui.label(
                                                        RichText::new("[Restart]")
                                                            .size(11.0)
                                                            .family(FontFamily::Monospace)
                                                            .color(TEXT_MUTED),
                                                    );
                                                }
                                            });
                                            ui.label(
                                                RichText::new(spec.detail(lang))
                                                    .size(12.0)
                                                    .color(TEXT_SECONDARY),
                                            );
                                        });

                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.busy,
                                                    hairline_small_widget(lang.pick("Chạy", "Run")),
                                                )
                                                .clicked()
                                            {
                                                self.run_apply(
                                                    vec![spec.id],
                                                    &format!("{}...", spec.title(lang)),
                                                );
                                            }
                                            ui.add_space(8.0);
                                            let st_color = match &status {
                                                TweakStatus::Applied => STATUS_OK,
                                                TweakStatus::Partial => STATUS_WARN,
                                                TweakStatus::Skipped(_) => TEXT_SECONDARY,
                                                TweakStatus::Error(_) => STATUS_ERR,
                                                TweakStatus::Checking => TEXT_SECONDARY,
                                                _ => TEXT_MUTED,
                                            };
                                            ui.label(
                                                RichText::new(status.text(lang))
                                                    .size(12.0)
                                                    .family(FontFamily::Monospace)
                                                    .color(st_color),
                                            );
                                        });
                                    });
                                });
                            draw_horizontal_hairline(ui);
                        }
                    });
            });
    }

    fn render_game_booster_panel(
        &mut self,
        ui: &mut egui::Ui,
        lang: Lang,
        hw: &HardwareProfile,
    ) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(GroupId::GameBooster.label(lang))
                        .size(20.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(GroupId::GameBooster.description(lang))
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.busy && !self.config.custom_games.is_empty(),
                        hairline_widget(lang.pick("Tối ưu tất cả Game", "Optimize All Games")),
                    )
                    .clicked()
                {
                    let games = self.config.custom_games.clone();
                    self.busy = true;
                    self.busy_label = lang
                        .pick("Đang tối ưu các file Game...", "Optimizing custom games...")
                        .to_string();
                    let tx = self.tx.clone();
                    std::thread::spawn(move || {
                        let mut ok_n = 0usize;
                        for g in &games {
                            if apply_custom_game(g).is_ok() {
                                ok_n += 1;
                            }
                        }
                        let _ = tx.send(WorkerMsg::GameDone(Ok(format!(
                            "Optimized {ok_n}/{} games.",
                            games.len()
                        ))));
                    });
                }

                if hairline_button(
                    ui,
                    lang.pick("Quét app đang chạy", "Scan Running Apps"),
                )
                .clicked()
                {
                    self.scanned_apps = scan_running_user_apps();
                    self.show_scanner = !self.show_scanner;
                }

                if ui
                    .add(primary_crimson_button(
                        lang.pick("+ Thêm Game (.exe)", "+ Add Game (.exe)"),
                        155.0,
                    ))
                    .clicked()
                {
                    if let Some(p) = browse_exe_dialog(
                        lang.pick("Chọn file thực thi Game (.exe)", "Select Game Executable (.exe)"),
                    ) {
                        let exe_str = p.to_string_lossy().to_string();
                        if !self
                            .config
                            .custom_games
                            .iter()
                            .any(|g| g.exe_path.eq_ignore_ascii_case(&exe_str))
                        {
                            let name = Path::new(&exe_str)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("Game")
                                .to_string();
                            self.config.custom_games.push(CustomGameEntry {
                                name,
                                exe_path: exe_str,
                                high_gpu: true,
                                high_cpu_priority: true,
                                disable_power_throttling: true,
                                disable_fso_dpi: true,
                                pin_pcores_on_launch: hw.is_hybrid,
                            });
                            self.engine.save_config(&self.config);
                        }
                    }
                }
            });
        });

        ui.add_space(10.0);
        draw_horizontal_hairline(ui);

        if self.show_scanner {
            ui.add_space(8.0);
            Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, HAIRLINE))
                .rounding(Rounding::same(5.0))
                .inner_margin(Margin::same(10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang.pick(
                                "Tiến trình người dùng đang chạy (bấm + để thêm nhanh):",
                                "Running User Apps (click + to add):",
                            ))
                            .size(12.5)
                            .strong()
                            .color(TEXT_PRIMARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(hairline_small_widget(lang.pick("Đóng", "Close"))).clicked() {
                                self.show_scanner = false;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ScrollArea::vertical().id_salt("scan_scroll").max_height(130.0).show(ui, |ui| {
                        for (name, path) in &self.scanned_apps {
                            let already = self
                                .config
                                .custom_games
                                .iter()
                                .any(|g| g.exe_path.eq_ignore_ascii_case(path));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(name)
                                        .size(12.0)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(path)
                                        .size(11.0)
                                        .family(FontFamily::Monospace)
                                        .color(TEXT_MUTED),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !already
                                        && ui
                                            .add(hairline_small_widget(lang.pick("+ Thêm", "+ Add")))
                                            .clicked()
                                    {
                                        self.config.custom_games.push(CustomGameEntry {
                                            name: name.clone(),
                                            exe_path: path.clone(),
                                            high_gpu: true,
                                            high_cpu_priority: true,
                                            disable_power_throttling: true,
                                            disable_fso_dpi: true,
                                            pin_pcores_on_launch: hw.is_hybrid,
                                        });
                                        self.engine.save_config(&self.config);
                                    }
                                });
                            });
                        }
                    });
                });
            ui.add_space(8.0);
        }

        ScrollArea::vertical()
            .id_salt("games_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.config.custom_games.is_empty() {
                    ui.add_space(36.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(lang.pick(
                                "Chưa có Game nào. Bấm '+ Thêm Game (.exe)' hoặc 'Quét app đang chạy' để thêm bất kỳ tựa game / giả lập nào.",
                                "No games added yet. Click '+ Add Game (.exe)' or 'Scan Running Apps' to boost any game or emulator.",
                            ))
                            .size(13.5)
                            .color(TEXT_SECONDARY),
                        );
                    });
                    return;
                }

                let mut to_remove: Option<usize> = None;
                let mut config_dirty = false;
                let total = self.config.custom_games.len();

                for idx in 0..total {
                    let is_opt = is_custom_game_optimized(&self.config.custom_games[idx]);
                    let g = &mut self.config.custom_games[idx];
                    Frame::none()
                        .inner_margin(Margin::symmetric(4.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 260.0).max(240.0));
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&g.name)
                                                .size(14.0)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            RichText::new(if is_opt {
                                                lang.pick("Đã tối ưu", "Optimized")
                                            } else {
                                                lang.pick("Chưa bật", "Default")
                                            })
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(if is_opt { STATUS_OK } else { TEXT_MUTED }),
                                        );
                                    });
                                    ui.label(
                                        RichText::new(&g.exe_path)
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        config_dirty |= ui.checkbox(&mut g.high_gpu, "High GPU").changed();
                                        config_dirty |= ui
                                            .checkbox(&mut g.high_cpu_priority, "CPU High")
                                            .changed();
                                        config_dirty |= ui
                                            .checkbox(&mut g.disable_power_throttling, "No Throttle")
                                            .changed();
                                        config_dirty |= ui
                                            .checkbox(&mut g.disable_fso_dpi, "FSO/DPI")
                                            .changed();
                                        if hw.is_hybrid {
                                            config_dirty |= ui
                                                .checkbox(&mut g.pin_pcores_on_launch, "Pin P-Cores")
                                                .changed();
                                        }
                                    });
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add(hairline_small_widget(lang.pick("Xóa", "Del"))).clicked()
                                    {
                                        revert_custom_game(g);
                                        to_remove = Some(idx);
                                    }
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            hairline_small_widget(lang.pick("Mở Game", "Launch")),
                                        )
                                        .clicked()
                                    {
                                        let g_clone = g.clone();
                                        let hw_c = hw.clone();
                                        self.busy = true;
                                        self.busy_label = format!("Launching {}...", g_clone.name);
                                        let tx = self.tx.clone();
                                        std::thread::spawn(move || {
                                            let _ = apply_custom_game(&g_clone);
                                            let r = launch_exe_with_affinity(
                                                &g_clone.exe_path,
                                                &hw_c,
                                                g_clone.pin_pcores_on_launch,
                                            );
                                            let _ = tx.send(WorkerMsg::GameDone(r));
                                        });
                                    }
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            hairline_small_widget(lang.pick("Áp dụng", "Apply")),
                                        )
                                        .clicked()
                                    {
                                        let g_clone = g.clone();
                                        self.busy = true;
                                        self.busy_label = format!("Optimizing {}...", g_clone.name);
                                        let tx = self.tx.clone();
                                        std::thread::spawn(move || {
                                            let _ = tx.send(WorkerMsg::GameDone(
                                                apply_custom_game(&g_clone),
                                            ));
                                        });
                                    }
                                });
                            });
                        });
                    draw_horizontal_hairline(ui);
                }

                if let Some(rm) = to_remove {
                    self.config.custom_games.remove(rm);
                    config_dirty = true;
                }
                if config_dirty {
                    self.engine.save_config(&self.config);
                }
            });
    }
}

fn apply_monochrome_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_PAGE;
    visuals.panel_fill = BG_PAGE;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(8, 8, 8);
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, HAIRLINE);
    visuals.widgets.inactive.bg_fill = BG_RAISED;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, HAIRLINE);
    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(64, 64, 64));
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.window_rounding = Rounding::same(6.0);
    visuals.widgets.inactive.rounding = Rounding::same(3.5);
    visuals.widgets.hovered.rounding = Rounding::same(3.5);
    visuals.widgets.active.rounding = Rounding::same(3.5);
    ctx.set_visuals(visuals);
}

fn primary_crimson_button(label: &str, min_w: f32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.to_string()).size(13.0).strong().color(Color32::WHITE))
        .fill(ACCENT)
        .stroke(Stroke::new(1.0_f32, ACCENT_HOVER))
        .rounding(Rounding::same(5.0))
        .min_size(Vec2::new(min_w, 32.0))
}

fn hairline_widget(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).size(12.5).color(TEXT_PRIMARY))
        .fill(BG_RAISED)
        .stroke(Stroke::new(1.0_f32, HAIRLINE))
        .rounding(Rounding::same(5.0))
        .min_size(Vec2::new(0.0, 32.0))
}

fn hairline_small_widget(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).size(12.0).color(TEXT_PRIMARY))
        .fill(BG_RAISED)
        .stroke(Stroke::new(1.0_f32, HAIRLINE))
        .rounding(Rounding::same(4.0))
        .min_size(Vec2::new(50.0, 26.0))
}

fn hairline_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(hairline_widget(label))
}

fn danger_outline_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).strong().color(STATUS_ERR))
            .fill(BG_RAISED)
            .stroke(Stroke::new(1.0_f32, STATUS_ERR))
            .rounding(Rounding::same(5.0))
            .min_size(Vec2::new(0.0, 32.0)),
    )
}

fn draw_horizontal_hairline(ui: &mut egui::Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, HAIRLINE),
    );
}

fn vertical_hairline(ui: &mut egui::Ui, h: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, h), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.center().x, rect.top() + 4.0),
            Pos2::new(rect.center().x, rect.bottom() - 4.0),
        ],
        Stroke::new(1.0_f32, HAIRLINE),
    );
}

fn metric_column(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    value: String,
    sub: String,
    val_color: Color32,
) {
    ui.vertical(|ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.label(RichText::new(title).size(12.0).color(TEXT_SECONDARY));
        ui.label(
            RichText::new(value)
                .size(16.0)
                .strong()
                .family(FontFamily::Monospace)
                .color(val_color),
        );
        ui.label(
            RichText::new(sub)
                .size(11.5)
                .family(FontFamily::Monospace)
                .color(TEXT_MUTED),
        );
    });
}

fn draw_120s_chart(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    samples: &std::collections::VecDeque<HistorySample>,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(12, 12, 12));
    painter.rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, HAIRLINE));

    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, rect.top() + 20.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 6.0),
    );

    let mid_y = plot.center().y;
    painter.line_segment(
        [Pos2::new(plot.left(), mid_y), Pos2::new(plot.right(), mid_y)],
        Stroke::new(1.0_f32, Color32::from_rgb(28, 28, 28)),
    );

    let mut lx = rect.left() + 8.0;
    let ly = rect.top() + 5.0;
    let font = FontId::new(10.5, FontFamily::Monospace);
    let r = painter.text(Pos2::new(lx, ly), egui::Align2::LEFT_TOP, "120s:", font.clone(), TEXT_SECONDARY);
    lx = r.right() + 8.0;
    for (col, lbl) in [(ACCENT, "CPU%"), (TEXT_PRIMARY, "RAM%"), (TEXT_MUTED, "Cache%")] {
        let mid = ly + 6.0;
        painter.line_segment([Pos2::new(lx, mid), Pos2::new(lx + 10.0, mid)], Stroke::new(2.0_f32, col));
        lx += 13.0;
        let tr = painter.text(Pos2::new(lx, ly), egui::Align2::LEFT_TOP, lbl, font.clone(), TEXT_SECONDARY);
        lx = tr.right() + 10.0;
    }

    if samples.len() >= 2 {
        let max_pts = 120usize;
        let count = samples.len();
        let dx = plot.width() / (max_pts.saturating_sub(1)) as f32;
        let x_offset = (max_pts - count) as f32 * dx;

        let to_pts = |extract: fn(&HistorySample) -> f32| -> Vec<Pos2> {
            samples
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let x = plot.left() + x_offset + (i as f32) * dx;
                    let pct = extract(s).clamp(0.0, 100.0) / 100.0;
                    let y = plot.bottom() - pct * plot.height();
                    Pos2::new(x, y)
                })
                .collect()
        };

        painter.add(egui::Shape::line(to_pts(|s| s.standby_pct), Stroke::new(1.2_f32, TEXT_MUTED)));
        painter.add(egui::Shape::line(to_pts(|s| s.used_ram_pct), Stroke::new(1.4_f32, TEXT_PRIMARY)));
        painter.add(egui::Shape::line(to_pts(|s| s.cpu_pct), Stroke::new(1.6_f32, ACCENT)));
    }
}
