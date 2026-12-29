// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\tweaks\probe.rs
// Live system probing for universal PC & Laptop optimizations and added custom games.

use crate::hardware::{recommended_pagefile_mb, svchost_threshold_kb};
use crate::model::{CustomGameEntry, GpuVendor, HardwareProfile, MachineMode, TweakId, TweakStatus};
use crate::win_api::{reg_get_dword, reg_get_string, reg_subkeys, run_cmd, run_powershell, RegHive};
use std::collections::BTreeMap;
use std::path::Path;

pub fn probe_all(hw: &HardwareProfile, mode: MachineMode) -> BTreeMap<TweakId, TweakStatus> {
    let mut map = BTreeMap::new();

    let bcd_out = run_cmd("bcdedit", &["/enum", "{current}"]).unwrap_or_default();
    let active_pow = run_cmd("powercfg", &["/getactivescheme"]).unwrap_or_default();
    let tcp_out = run_cmd("netsh", &["int", "tcp", "show", "global"]).unwrap_or_default();
    let udp_out = run_cmd("netsh", &["int", "udp", "show", "global"]).unwrap_or_default();
    let fs_mem = run_cmd("fsutil", &["behavior", "query", "memoryusage"]).unwrap_or_default();
    let fs_la = run_cmd("fsutil", &["behavior", "query", "disablelastaccess"]).unwrap_or_default();
    let fs_comp = run_cmd("fsutil", &["behavior", "query", "disablecompression"]).unwrap_or_default();
    let fs_mft = run_cmd("fsutil", &["behavior", "query", "mftzone"]).unwrap_or_default();
    let aspm_q = run_cmd("powercfg", &["/qh", "SCHEME_CURRENT", "SUB_PCIEXPRESS", "ASPM"]).unwrap_or_default();

    // 1. CPU
    let pow_lower = active_pow.to_lowercase();
    let pow_ok = match mode {
        MachineMode::PcDesktop => {
            pow_lower.contains("e9a42b02-d5df-448d-aa00-03f14749eb61")
                || pow_lower.contains("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")
        }
        MachineMode::Laptop => {
            let overlay = reg_get_string(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
                "ActiveOverlayAcPowerScheme",
            )
            .unwrap_or_default();
            overlay.eq_ignore_ascii_case("ded574b5-45a0-4f42-8737-46345c09c238")
                || pow_lower.contains("381b4222-f694-41f0-9685-ff5bb260df2e")
        }
    };
    map.insert(
        TweakId::CpuPowerPlanAndParking,
        if pow_ok {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let sched = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\PriorityControl",
        "Win32PrioritySeparation",
    );
    map.insert(
        TweakId::CpuWin32PrioritySeparation,
        match sched {
            Some(0x2A) => TweakStatus::Applied,
            Some(0x26) => TweakStatus::Partial,
            _ => TweakStatus::NotApplied,
        },
    );

    let pt = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling",
        "PowerThrottlingOff",
    );
    map.insert(
        TweakId::CpuPowerThrottlingMode,
        match mode {
            MachineMode::PcDesktop => {
                if pt == Some(1) {
                    TweakStatus::Applied
                } else {
                    TweakStatus::NotApplied
                }
            }
            MachineMode::Laptop => {
                // Laptop expects balanced throttling off global, or Applied if per-app mode used
                if pt != Some(1) {
                    TweakStatus::Applied
                } else {
                    TweakStatus::Partial
                }
            }
        },
    );

    let gtr = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
        "GlobalTimerResolutionRequests",
    );
    let dyn_off = bcd_out.to_lowercase().contains("disabledynamictick")
        && bcd_out.to_lowercase().contains("yes");
    map.insert(
        TweakId::CpuTimerResolution,
        match mode {
            MachineMode::PcDesktop => {
                if gtr == Some(1) && dyn_off {
                    TweakStatus::Applied
                } else if gtr == Some(1) {
                    TweakStatus::Partial
                } else {
                    TweakStatus::NotApplied
                }
            }
            MachineMode::Laptop => {
                if gtr == Some(1) && !dyn_off {
                    TweakStatus::Applied
                } else if gtr == Some(1) {
                    TweakStatus::Partial
                } else {
                    TweakStatus::NotApplied
                }
            }
        },
    );

    let csrss_cpu = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\csrss.exe\PerfOptions",
        "CpuPriorityClass",
    );
    let dist_timers = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
        "DistributeTimers",
    );
    map.insert(
        TweakId::CpuCsrssAndDistributeTimers,
        if csrss_cpu == Some(4) && dist_timers == Some(1) {
            TweakStatus::Applied
        } else if csrss_cpu == Some(4) || dist_timers == Some(1) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let aspm_ac_off = aspm_q.to_lowercase().contains("ac") && aspm_q.contains("0x00000000");
    map.insert(
        TweakId::CpuPcieAspmAndBoost,
        if aspm_ac_off {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let fso = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "FeatureSettingsOverride",
    );
    let fsom = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "FeatureSettingsOverrideMask",
    );
    map.insert(
        TweakId::CpuMitigationsOff,
        if fso == Some(3) && fsom == Some(3) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let hvci = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
        "Enabled",
    );
    let vbs = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard",
        "EnableVirtualizationBasedSecurity",
    );
    map.insert(
        TweakId::CpuDisableVbsHvci,
        if hvci == Some(0) && vbs == Some(0) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let hpet_st = run_powershell(
        "$d = Get-PnpDevice -InstanceId 'ACPI\\PNP0103\\0' -ErrorAction SilentlyContinue; if (-not $d) { 'ABSENT' } elseif ($d.Status -eq 'Error' -or $d.Problem -eq 22) { 'DISABLED' } else { 'ENABLED' }",
    )
    .unwrap_or_default();
    map.insert(
        TweakId::CpuDisableHpet,
        if hpet_st.contains("ABSENT") {
            TweakStatus::Skipped("BIOS Off".into())
        } else if hpet_st.contains("DISABLED") {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let sr = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        "SystemResponsiveness",
    );
    let gpu_pri = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games",
        "GPU Priority",
    );
    map.insert(
        TweakId::CpuMmcssGames,
        if sr == Some(0) && gpu_pri == Some(8) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let msi_count = count_msi_enabled_pci_devices();
    map.insert(
        TweakId::CpuPcieMsiPriority,
        if msi_count > 0 {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    // 2. RAM & Cache
    if hw.total_ram_mb < 7500 {
        map.insert(
            TweakId::RamDisablePagingExecutive,
            TweakStatus::Skipped("<8GB RAM".into()),
        );
    } else {
        let dpe = reg_get_dword(
            RegHive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
            "DisablePagingExecutive",
        );
        let lsc = reg_get_dword(
            RegHive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
            "LargeSystemCache",
        );
        map.insert(
            TweakId::RamDisablePagingExecutive,
            if dpe == Some(1) && lsc == Some(0) {
                TweakStatus::Applied
            } else {
                TweakStatus::NotApplied
            },
        );
    }

    let pf = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters",
        "EnablePrefetcher",
    );
    let sf = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters",
        "EnableSuperfetch",
    );
    map.insert(
        TweakId::RamMmAgentAndPrefetch,
        if hw.c_drive_is_ssd {
            if pf == Some(0) && sf == Some(0) {
                TweakStatus::Applied
            } else {
                TweakStatus::NotApplied
            }
        } else {
            // HDD keeps prefetcher enabled safely
            TweakStatus::Applied
        },
    );

    let target_split = svchost_threshold_kb(hw);
    let svchost = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control",
        "SvcHostSplitThresholdInKB",
    );
    map.insert(
        TweakId::RamSvchostSplitAndEnergy,
        if svchost.is_some_and(|v| v >= target_split.saturating_sub(1024 * 1024)) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let (min_pf, max_pf) = recommended_pagefile_mb(hw);
    let pf_reg = reg_get_string(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "ExistingPageFiles",
    )
    .unwrap_or_default();
    let expected_pf = format!("{min_pf}");
    map.insert(
        TweakId::RamDynamicStaticPagefile,
        if pf_reg.contains(&expected_pf) || max_pf > 0 && is_static_pagefile_configured(min_pf) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let ndu = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\Ndu", "Start");
    let ntfs_ok = fs_mem.contains("= 1") || fs_mem.contains("= 2");
    let la_ok = fs_la.contains("= 1");
    map.insert(
        TweakId::RamNduAndNtfs,
        if ndu == Some(4) && la_ok {
            TweakStatus::Applied
        } else if ndu == Some(4) || la_ok {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let comp_off = fs_comp.contains("= 1");
    let mft_ok = fs_mft.contains("= 2");
    map.insert(
        TweakId::RamIoAndNtfsPool,
        if comp_off && mft_ok && ntfs_ok {
            TweakStatus::Applied
        } else if comp_off || mft_ok {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let trash_mb = estimate_temp_cache_mb();
    map.insert(
        TweakId::RamCleanSystemAndShaderCache,
        if trash_mb < 120 {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let trim_task = run_cmd("schtasks", &["/Query", "/TN", "DwhoaqRAMTrimOnLogon"]).is_ok()
        || run_cmd("schtasks", &["/Query", "/TN", "GamingRAMTrimOnLogon"]).is_ok();
    map.insert(
        TweakId::RamPurgeAndLogonTask,
        if trim_task {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    // 3. VGA
    let gd = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    let hags = reg_get_dword(RegHive::Hklm, gd, "HwSchMode");
    let tdr = reg_get_dword(RegHive::Hklm, gd, "TdrDelay");
    map.insert(
        TweakId::VgaHagsAndTdr,
        if hags == Some(2) && tdr == Some(10) {
            TweakStatus::Applied
        } else if hags == Some(2) || tdr == Some(10) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let pre = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers\Scheduler",
        "EnablePreemption",
    );
    map.insert(
        TweakId::VgaDisablePreemption,
        if pre == Some(0) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let mpo = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows\Dwm",
        "OverlayTestMode",
    );
    map.insert(
        TweakId::VgaDisableMpo,
        if mpo == Some(5) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let fse_mode = reg_get_dword(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_FSEBehaviorMode");
    let honor_fse = reg_get_dword(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_HonorUserFSEBehaviorMode");
    map.insert(
        TweakId::VgaFseAndDirectXFlip,
        if fse_mode == Some(2) && honor_fse == Some(1) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    map.insert(TweakId::VgaVendorDriverTweaks, probe_gpu_vendor_tweaks(hw, mode));

    let gmode = reg_get_dword(RegHive::Hkcu, r"Software\Microsoft\GameBar", "AutoGameModeEnabled");
    let dx = reg_get_string(
        RegHive::Hkcu,
        r"Software\Microsoft\DirectX\UserGpuPreferences",
        "DirectXUserGlobalSettings",
    )
    .unwrap_or_default();
    map.insert(
        TweakId::VgaGameModeAndWindowed,
        if gmode == Some(1) && dx.contains("SwapEffectUpgradeEnable=1") {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let dvr = reg_get_dword(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_Enabled");
    let pol_dvr = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\GameDVR",
        "AllowGameDVR",
    );
    map.insert(
        TweakId::VgaDisableGameDvr,
        if dvr == Some(0) && pol_dvr == Some(0) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    // 4. Network
    let uro_off = udp_out.to_lowercase().contains("disabled");
    map.insert(
        TweakId::NetDisableRscAndCoalescing,
        if uro_off {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let nti = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        "NetworkThrottlingIndex",
    );
    let has_nagle_if = has_active_nagle_disabled();
    map.insert(
        TweakId::NetDisableNagle,
        if nti == Some(u32::MAX) && has_nagle_if {
            TweakStatus::Applied
        } else if nti == Some(u32::MAX) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let afd_send = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\AFD\Parameters",
        "FastSendDatagramThreshold",
    );
    let neg_ttl = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters",
        "MaxNegativeCacheTtl",
    );
    map.insert(
        TweakId::NetDnsAndAfdFastPath,
        if afd_send == Some(1500) && neg_ttl == Some(0) {
            TweakStatus::Applied
        } else if afd_send == Some(1500) || neg_ttl == Some(0) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let max_port = reg_get_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters",
        "MaxUserPort",
    );
    let tl = tcp_out.to_lowercase();
    map.insert(
        TweakId::NetTcpStackAndPorts,
        if max_port == Some(65534) && tl.contains("disabled") {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let mut netbios_ok = false;
    for guid in reg_subkeys(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces") {
        let p = format!(r"SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces\{guid}");
        if reg_get_dword(RegHive::Hklm, &p, "NetbiosOptions") == Some(2) {
            netbios_ok = true;
            break;
        }
    }
    map.insert(
        TweakId::NetDisableIdleBindings,
        if netbios_ok {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let domode = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
        "DODownloadMode",
    );
    let dosvc = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\DoSvc", "Start");
    map.insert(
        TweakId::NetDisableDeliveryOpt,
        if domode == Some(0) || dosvc == Some(4) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    map.insert(
        TweakId::NetCloudflareDns,
        if has_cloudflare_dns() {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    // 5. Services & Privacy
    let diag = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\DiagTrack", "Start");
    let maps = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\MapsBroker", "Start");
    map.insert(
        TweakId::SvcSafeTelemetryAndBackground,
        if diag == Some(4) && maps == Some(4) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let wsearch = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\WSearch", "Start");
    let sysmain = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\SysMain", "Start");
    map.insert(
        TweakId::SvcDisableSearchAndSysMain,
        if wsearch == Some(4) && (!hw.c_drive_is_ssd || sysmain == Some(4)) {
            TweakStatus::Applied
        } else if wsearch == Some(4) || sysmain == Some(4) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let bing = reg_get_dword(RegHive::Hkcu, r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions");
    let menu = reg_get_string(RegHive::Hkcu, r"Control Panel\Desktop", "MenuShowDelay");
    map.insert(
        TweakId::ShellSafeBloatCleanup,
        if bing == Some(1) && menu.as_deref() == Some("0") {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let mouse_spd = reg_get_string(RegHive::Hkcu, r"Control Panel\Mouse", "MouseSpeed");
    let trans = reg_get_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    );
    let bg_uwp = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
        "LetAppsRunInBackground",
    );
    map.insert(
        TweakId::ShellRawMouseAndVisualFx,
        if mouse_spd.as_deref() == Some("0") && trans == Some(0) && bg_uwp == Some(2) {
            TweakStatus::Applied
        } else if mouse_spd.as_deref() == Some("0") || trans == Some(0) || bg_uwp == Some(2) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let def_cpu = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows Defender\Scan",
        "AvgCPULoadFactor",
    )
    .or_else(|| {
        reg_get_dword(
            RegHive::Hklm,
            r"SOFTWARE\Microsoft\Windows Defender\Scan",
            "AvgCPULoadFactor",
        )
    });
    map.insert(
        TweakId::DefenderLowFootprint,
        if def_cpu == Some(5) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    let wu = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\wuauserv", "Start");
    let smb = reg_get_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\LanmanServer", "Start");
    map.insert(
        TweakId::SvcAggressiveServicesAndUpdate,
        if wu == Some(4) && smb == Some(4) {
            TweakStatus::Applied
        } else if wu == Some(4) || smb == Some(4) {
            TweakStatus::Partial
        } else {
            TweakStatus::NotApplied
        },
    );

    let smartscreen = reg_get_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer",
        "SmartScreenEnabled",
    );
    let tele = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
        "AllowTelemetry",
    );
    map.insert(
        TweakId::ShellAggressivePolicies,
        if smartscreen.as_deref() == Some("Off") && tele == Some(0) {
            TweakStatus::Applied
        } else {
            TweakStatus::NotApplied
        },
    );

    map
}

fn probe_gpu_vendor_tweaks(hw: &HardwareProfile, mode: MachineMode) -> TweakStatus {
    match hw.primary_gpu_vendor {
        GpuVendor::Nvidia => {
            if let Some(sub) = hw.nvidia_subkeys.first() {
                let pm = reg_get_dword(RegHive::Hklm, sub, "PowerMizerEnable");
                let dyn_ps = reg_get_dword(RegHive::Hklm, sub, "DisableDynamicPstate");
                if pm == Some(1) && (mode == MachineMode::Laptop || dyn_ps == Some(1)) {
                    TweakStatus::Applied
                } else if pm == Some(1) {
                    TweakStatus::Partial
                } else {
                    TweakStatus::NotApplied
                }
            } else {
                TweakStatus::Skipped("NVIDIA Class Missing".into())
            }
        }
        GpuVendor::Amd => {
            if let Some(sub) = hw.amd_subkeys.first() {
                let ulps = reg_get_dword(RegHive::Hklm, sub, "EnableUlps");
                if ulps == Some(0) {
                    TweakStatus::Applied
                } else {
                    TweakStatus::NotApplied
                }
            } else {
                TweakStatus::Skipped("AMD Class Missing".into())
            }
        }
        GpuVendor::Intel | GpuVendor::Unknown => TweakStatus::Skipped("iGPU / Standard".into()),
    }
}

fn count_msi_enabled_pci_devices() -> usize {
    let mut cnt = 0usize;
    let base = r"SYSTEM\CurrentControlSet\Enum\PCI";
    for ven in reg_subkeys(RegHive::Hklm, base) {
        let ven_path = format!(r"{base}\{ven}");
        for inst in reg_subkeys(RegHive::Hklm, &ven_path) {
            let inst_path = format!(r"{ven_path}\{inst}");
            let cls = reg_get_string(RegHive::Hklm, &inst_path, "Class").unwrap_or_default();
            if matches!(cls.as_str(), "Display" | "Net" | "USB" | "SCSIAdapter") {
                let msi_path = format!(
                    r"{inst_path}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties"
                );
                if reg_get_dword(RegHive::Hklm, &msi_path, "MSISupported") == Some(1) {
                    cnt += 1;
                }
            }
        }
    }
    cnt
}

fn is_static_pagefile_configured(min_pf: u32) -> bool {
    let pf_val = reg_get_string(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "PagingFiles",
    )
    .unwrap_or_default();
    let needle = format!("{min_pf}");
    !pf_val.is_empty() && !pf_val.contains("?:") && pf_val.contains(&needle)
}

fn has_active_nagle_disabled() -> bool {
    let base = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
    for guid in reg_subkeys(RegHive::Hklm, base) {
        let sub = format!(r"{base}\{guid}");
        if reg_get_dword(RegHive::Hklm, &sub, "TCPNoDelay") == Some(1)
            && reg_get_dword(RegHive::Hklm, &sub, "TcpAckFrequency") == Some(1)
        {
            return true;
        }
    }
    false
}

fn has_cloudflare_dns() -> bool {
    let base = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
    for guid in reg_subkeys(RegHive::Hklm, base) {
        let sub = format!(r"{base}\{guid}");
        if let Some(ns) = reg_get_string(RegHive::Hklm, &sub, "NameServer") {
            if ns.contains("1.1.1.1") || ns.contains("1.0.0.1") {
                return true;
            }
        }
    }
    false
}

fn estimate_temp_cache_mb() -> u64 {
    let mut dirs = Vec::new();
    if let Ok(t) = std::env::var("TEMP") {
        dirs.push(std::path::PathBuf::from(t));
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        dirs.push(std::path::PathBuf::from(la).join("D3DSCache"));
    }
    dirs.push(std::path::PathBuf::from(r"C:\Windows\Temp"));

    let mut total = 0u64;
    let mut visited = 0usize;
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                if visited > 300 {
                    break;
                }
                visited += 1;
                if let Ok(md) = ent.metadata() {
                    if md.is_file() {
                        total = total.saturating_add(md.len());
                    }
                }
            }
        }
    }
    total / 1_048_576
}

pub fn is_custom_game_optimized(game: &CustomGameEntry) -> bool {
    let mut checks = Vec::new();
    if game.high_gpu {
        let v = reg_get_string(
            RegHive::Hkcu,
            r"Software\Microsoft\DirectX\UserGpuPreferences",
            &game.exe_path,
        );
        checks.push(v.as_deref() == Some("GpuPreference=2;"));
    }
    if game.high_cpu_priority {
        if let Some(fname) = Path::new(&game.exe_path).file_name().and_then(|s| s.to_str()) {
            let sub = format!(
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{fname}\PerfOptions"
            );
            checks.push(reg_get_dword(RegHive::Hklm, &sub, "CpuPriorityClass") == Some(3));
        }
    }
    if game.disable_fso_dpi {
        let v = reg_get_string(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            &game.exe_path,
        )
        .unwrap_or_default();
        checks.push(v.contains("DISABLEDXMAXIMIZEDWINDOWEDMODE"));
    }
    !checks.is_empty() && checks.into_iter().all(|b| b)
}
