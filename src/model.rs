// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\model.rs
// Core domain models for Dwhoaq universal Windows PC & Laptop Optimizer.

use crate::i18n::Lang;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MachineMode {
    #[default]
    PcDesktop,
    Laptop,
}

impl MachineMode {
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            MachineMode::PcDesktop => lang.pick("PC Desktop", "PC Desktop"),
            MachineMode::Laptop => lang.pick("Laptop", "Laptop"),
        }
    }

    pub fn badge_note(self, lang: Lang) -> &'static str {
        match self {
            MachineMode::PcDesktop => lang.pick(
                "Hiệu năng tối đa liên tục (Ultimate/High Perf, mở xung, tắt tiết kiệm USB/LAN)",
                "Sustained max clock (Ultimate/High Perf, unthrottled, USB/LAN power save off)",
            ),
            MachineMode::Laptop => lang.pick(
                "Cân bằng nhiệt & pin (Balanced Overlay, giữ DynamicTick & C-states mát khi rút sạc)",
                "Thermal & battery safe (Balanced Overlay, keeps DynamicTick & C-states on battery)",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CpuVendor {
    Intel,
    Amd,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub cpu_name: String,
    pub cpu_vendor: CpuVendor,
    pub logical_cores: usize,
    pub physical_cores: usize,
    pub is_hybrid: bool,
    pub p_core_mask: usize,
    pub gpu_name: String,
    pub primary_gpu_vendor: GpuVendor,
    pub nvidia_subkeys: Vec<String>,
    pub amd_subkeys: Vec<String>,
    pub intel_gpu_subkeys: Vec<String>,
    pub total_ram_mb: u64,
    pub c_drive_is_ssd: bool,
    pub os_caption: String,
    pub os_build: String,
    pub has_battery: bool,
    pub on_ac_power: bool,
}

impl Default for HardwareProfile {
    fn default() -> Self {
        Self {
            cpu_name: "Detecting CPU...".into(),
            cpu_vendor: CpuVendor::Other,
            logical_cores: 4,
            physical_cores: 4,
            is_hybrid: false,
            p_core_mask: 0xF,
            gpu_name: "Detecting GPU...".into(),
            primary_gpu_vendor: GpuVendor::Unknown,
            nvidia_subkeys: Vec::new(),
            amd_subkeys: Vec::new(),
            intel_gpu_subkeys: Vec::new(),
            total_ram_mb: 16384,
            c_drive_is_ssd: true,
            os_caption: "Windows 10/11".into(),
            os_build: String::new(),
            has_battery: false,
            on_ac_power: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GroupId {
    Cpu,
    RamCache,
    Vga,
    Network,
    Services,
    GameBooster,
}

impl GroupId {
    pub const ALL: [GroupId; 6] = [
        GroupId::Cpu,
        GroupId::RamCache,
        GroupId::Vga,
        GroupId::Network,
        GroupId::Services,
        GroupId::GameBooster,
    ];

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            GroupId::Cpu => lang.pick("CPU & Scheduler", "CPU & Scheduler"),
            GroupId::RamCache => lang.pick("RAM & Cache", "RAM & Cache"),
            GroupId::Vga => lang.pick("VGA & Hiển thị", "GPU & Display"),
            GroupId::Network => lang.pick("Mạng & Ping", "Network & Latency"),
            GroupId::Services => lang.pick("Services & Riêng tư", "Services & Privacy"),
            GroupId::GameBooster => lang.pick("Game Booster (.exe)", "Game Booster (.exe)"),
        }
    }

    pub fn description(self, lang: Lang) -> &'static str {
        match self {
            GroupId::Cpu => lang.pick(
                "Tối ưu bộ lập lịch CPU, Power Plan theo PC/Laptop, bộ định thời và ngắt PCIe MSI.",
                "Tune CPU scheduler, PC/Laptop Power Plan, high-res timer and PCIe MSI interrupts.",
            ),
            GroupId::RamCache => lang.pick(
                "Giữ nhân trong RAM, co giãn SvcHost/Pagefile theo dung lượng thực và xả Standby Cache.",
                "Lock kernel in RAM, auto-scale SvcHost/Pagefile to system RAM and purge Standby Cache.",
            ),
            GroupId::Vga => lang.pick(
                "Tối ưu HAGS, TDR, tắt MPO/Preemption/GameDVR và driver NVIDIA / AMD Radeon tự động.",
                "Optimize HAGS, TDR, disable MPO/Preemption/GameDVR plus auto NVIDIA / AMD driver tuning.",
            ),
            GroupId::Network => lang.pick(
                "Tắt Nagle, RSC, Packet Coalescing, P2P Update trên mọi card Wi-Fi & Ethernet đang chạy.",
                "Disable Nagle, RSC, Packet Coalescing and P2P Update across active Wi-Fi & LAN adapters.",
            ),
            GroupId::Services => lang.pick(
                "Chia rõ 2 mức: Gọn nhẹ An toàn (giữ Store/Update/Share/Office) và Tối đa (Cứng tay).",
                "Split into Safe Lite (preserves Store/Update/Share/Office) and Aggressive (Hardcore).",
            ),
            GroupId::GameBooster => lang.pick(
                "Chọn file .exe game bất kỳ để ghim GPU rời, High CPU Priority, tắt PowerThrottling & DPI.",
                "Pick any game .exe to pin discrete GPU, High CPU Priority, disable throttling & FSO.",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TweakSafety {
    #[default]
    Safe,
    Aggressive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TweakId {
    // 1. CPU & Scheduler (11)
    CpuPowerPlanAndParking,
    CpuWin32PrioritySeparation,
    CpuPowerThrottlingMode,
    CpuTimerResolution,
    CpuCsrssAndDistributeTimers,
    CpuPcieAspmAndBoost,
    CpuMitigationsOff,
    CpuDisableVbsHvci,
    CpuDisableHpet,
    CpuMmcssGames,
    CpuPcieMsiPriority,

    // 2. RAM & Cache (8)
    RamDisablePagingExecutive,
    RamMmAgentAndPrefetch,
    RamSvchostSplitAndEnergy,
    RamDynamicStaticPagefile,
    RamNduAndNtfs,
    RamIoAndNtfsPool,
    RamCleanSystemAndShaderCache,
    RamPurgeAndLogonTask,

    // 3. VGA & Display (7)
    VgaHagsAndTdr,
    VgaDisablePreemption,
    VgaDisableMpo,
    VgaFseAndDirectXFlip,
    VgaVendorDriverTweaks,
    VgaGameModeAndWindowed,
    VgaDisableGameDvr,

    // 4. Network (7)
    NetDisableRscAndCoalescing,
    NetDisableNagle,
    NetDnsAndAfdFastPath,
    NetTcpStackAndPorts,
    NetDisableIdleBindings,
    NetDisableDeliveryOpt,
    NetCloudflareDns,

    // 5. Services & Privacy (7: Safe vs Aggressive split)
    SvcSafeTelemetryAndBackground,
    SvcDisableSearchAndSysMain,
    ShellSafeBloatCleanup,
    ShellRawMouseAndVisualFx,
    DefenderLowFootprint,
    SvcAggressiveServicesAndUpdate,
    ShellAggressivePolicies,
}

#[derive(Debug, Clone)]
pub struct TweakSpec {
    pub id: TweakId,
    pub group: GroupId,
    pub safety: TweakSafety,
    pub title_vi: &'static str,
    pub title_en: &'static str,
    pub detail_vi: &'static str,
    pub detail_en: &'static str,
    pub needs_reboot: bool,
}

impl TweakSpec {
    pub fn title(&self, lang: Lang) -> &'static str {
        lang.pick(self.title_vi, self.title_en)
    }

    pub fn detail(&self, lang: Lang) -> &'static str {
        lang.pick(self.detail_vi, self.detail_en)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TweakStatus {
    Checking,
    Applied,
    Partial,
    NotApplied,
    Skipped(String),
    Unavailable(String),
    Error(String),
}

impl TweakStatus {
    pub fn text(&self, lang: Lang) -> String {
        match self {
            TweakStatus::Checking => lang.pick("Đang kiểm tra", "Checking").to_string(),
            TweakStatus::Applied => lang.pick("Đã bật", "Active").to_string(),
            TweakStatus::Partial => lang.pick("Một phần", "Partial").to_string(),
            TweakStatus::NotApplied => lang.pick("Chưa bật", "Default").to_string(),
            TweakStatus::Skipped(r) => format!("{}: {r}", lang.pick("Bỏ qua", "Skipped")),
            TweakStatus::Unavailable(r) => r.clone(),
            TweakStatus::Error(e) => format!("{}: {e}", lang.pick("Lỗi", "Error")),
        }
    }

    pub fn is_applied(&self) -> bool {
        matches!(self, TweakStatus::Applied)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomGameEntry {
    pub name: String,
    pub exe_path: String,
    #[serde(default = "default_true")]
    pub high_gpu: bool,
    #[serde(default = "default_true")]
    pub high_cpu_priority: bool,
    #[serde(default = "default_true")]
    pub disable_power_throttling: bool,
    #[serde(default = "default_true")]
    pub disable_fso_dpi: bool,
    #[serde(default)]
    pub pin_pcores_on_launch: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub lang: Lang,
    #[serde(default)]
    pub mode: Option<MachineMode>,
    pub selected_tweaks: BTreeSet<TweakId>,
    #[serde(default)]
    pub custom_games: Vec<CustomGameEntry>,
    pub auto_trim_on_startup: bool,
    pub auto_apply_selected_on_startup: bool,
    #[serde(default = "default_true")]
    pub create_restore_point_on_apply: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            lang: Lang::Vi,
            mode: None,
            selected_tweaks: Self::safe_default_set(),
            custom_games: Vec::new(),
            auto_trim_on_startup: true,
            auto_apply_selected_on_startup: false,
            create_restore_point_on_apply: true,
        }
    }
}

impl AppConfig {
    pub fn safe_default_set() -> BTreeSet<TweakId> {
        BTreeSet::from([
            TweakId::CpuPowerPlanAndParking,
            TweakId::CpuWin32PrioritySeparation,
            TweakId::CpuPowerThrottlingMode,
            TweakId::CpuTimerResolution,
            TweakId::CpuCsrssAndDistributeTimers,
            TweakId::CpuPcieAspmAndBoost,
            TweakId::CpuDisableHpet,
            TweakId::CpuMmcssGames,
            TweakId::CpuPcieMsiPriority,
            TweakId::RamDisablePagingExecutive,
            TweakId::RamMmAgentAndPrefetch,
            TweakId::RamSvchostSplitAndEnergy,
            TweakId::RamDynamicStaticPagefile,
            TweakId::RamNduAndNtfs,
            TweakId::RamIoAndNtfsPool,
            TweakId::RamCleanSystemAndShaderCache,
            TweakId::RamPurgeAndLogonTask,
            TweakId::VgaHagsAndTdr,
            TweakId::VgaDisablePreemption,
            TweakId::VgaDisableMpo,
            TweakId::VgaFseAndDirectXFlip,
            TweakId::VgaVendorDriverTweaks,
            TweakId::VgaGameModeAndWindowed,
            TweakId::VgaDisableGameDvr,
            TweakId::NetDisableRscAndCoalescing,
            TweakId::NetDisableNagle,
            TweakId::NetDnsAndAfdFastPath,
            TweakId::NetTcpStackAndPorts,
            TweakId::NetDisableIdleBindings,
            TweakId::NetDisableDeliveryOpt,
            TweakId::SvcSafeTelemetryAndBackground,
            TweakId::SvcDisableSearchAndSysMain,
            TweakId::ShellSafeBloatCleanup,
            TweakId::ShellRawMouseAndVisualFx,
            TweakId::DefenderLowFootprint,
        ])
    }

    pub fn is_selected(&self, id: TweakId) -> bool {
        self.selected_tweaks.contains(&id)
    }

    pub fn set_selected(&mut self, id: TweakId, selected: bool) {
        if selected {
            self.selected_tweaks.insert(id);
        } else {
            self.selected_tweaks.remove(&id);
        }
    }
}

#[derive(Debug, Clone)]
pub struct TelemetrySnapshot {
    pub total_ram_mb: f64,
    pub avail_ram_mb: f64,
    pub used_ram_mb: f64,
    pub standby_mb: f64,
    pub modified_mb: f64,
    pub true_free_mb: f64,
    pub cpu_percent: f32,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub active_power_scheme: String,
    pub tamper_protected: Option<bool>,
    pub sample_ok: bool,
}

impl Default for TelemetrySnapshot {
    fn default() -> Self {
        Self {
            total_ram_mb: 0.0,
            avail_ram_mb: 0.0,
            used_ram_mb: 0.0,
            standby_mb: 0.0,
            modified_mb: 0.0,
            true_free_mb: 0.0,
            cpu_percent: 0.0,
            process_count: 0,
            thread_count: 0,
            handle_count: 0,
            active_power_scheme: String::new(),
            tamper_protected: None,
            sample_ok: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HistorySample {
    pub cpu_pct: f32,
    pub used_ram_pct: f32,
    pub standby_pct: f32,
}

#[derive(Debug, Clone)]
pub struct TelemetryHistory {
    pub max_len: usize,
    pub samples: VecDeque<HistorySample>,
}

impl TelemetryHistory {
    pub fn new(max_len: usize) -> Self {
        Self {
            max_len,
            samples: VecDeque::with_capacity(max_len),
        }
    }

    pub fn push(&mut self, snap: &TelemetrySnapshot) {
        if !snap.sample_ok || snap.total_ram_mb <= 0.0 {
            return;
        }
        let used_pct = ((snap.used_ram_mb / snap.total_ram_mb) * 100.0) as f32;
        let standby_pct = ((snap.standby_mb / snap.total_ram_mb) * 100.0) as f32;
        if self.samples.len() >= self.max_len {
            self.samples.pop_front();
        }
        self.samples.push_back(HistorySample {
            cpu_pct: snap.cpu_percent.clamp(0.0, 100.0),
            used_ram_pct: used_pct.clamp(0.0, 100.0),
            standby_pct: standby_pct.clamp(0.0, 100.0),
        });
    }
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp: String,
    pub is_error: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ActionOutcome {
    pub ok: bool,
    pub applied_count: usize,
    pub failed_count: usize,
    pub needs_reboot: bool,
    pub summary: String,
}
