// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\tweaks\apply.rs
// Hardware-aware apply logic + per-machine dynamic service & registry backups.

use crate::hardware::{recommended_pagefile_mb, svchost_threshold_kb};
use crate::model::{CustomGameEntry, GpuVendor, HardwareProfile, MachineMode, TweakId};
use crate::win_api::{
    purge_ram_and_caches, reg_delete_value, reg_get_dword, reg_get_string, reg_set_dword,
    reg_set_string, reg_subkeys, run_cmd, run_powershell, RegHive,
};
use std::collections::BTreeMap;
use std::path::Path;

pub const SAFE_SERVICES: &[&str] = &[
    "DiagTrack",
    "dmwappushservice",
    "MapsBroker",
    "RetailDemo",
    "WerSvc",
    "PcaSvc",
    "RemoteRegistry",
];

pub const SAFE_USER_SVC_PREFIXES: &[&str] = &[
    "OneSyncSvc",
    "CDPUserSvc",
    "BcastDVRUserService",
];

pub const AGGRESSIVE_SERVICES: &[&str] = &[
    "wuauserv",
    "UsoSvc",
    "BITS",
    "AppXSvc",
    "LanmanServer",
    "WpnService",
    "DusmSvc",
    "SSDPSRV",
    "FontCache",
];

pub const AGGRESSIVE_USER_SVC_PREFIXES: &[&str] = &[
    "WpnUserService",
    "PimIndexMaintenanceSvc",
    "UnistoreSvc",
    "UserDataSvc",
    "DevicesFlowUserSvc",
];

pub fn backup_once(backup_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(backup_dir).map_err(|e| format!("Backup dir error: {e}"))?;

    let guid_file = backup_dir.join("original_power_scheme_guid.txt");
    let pow_file = backup_dir.join("original_power_scheme.pow");
    if !pow_file.exists() {
        if let Ok(active_out) = run_cmd("powercfg", &["/getactivescheme"]) {
            if let Some(guid) = extract_guid(&active_out) {
                let _ = std::fs::write(&guid_file, &guid);
                let _ = run_cmd("powercfg", &["/export", &pow_file.to_string_lossy(), &guid]);
            }
        }
    }

    let reg_backups = [
        ("PriorityControl.reg", r"HKLM\SYSTEM\CurrentControlSet\Control\PriorityControl"),
        ("MemoryManagement.reg", r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management"),
        ("GraphicsDrivers.reg", r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers"),
        ("SystemProfile.reg", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile"),
        ("PowerThrottling.reg", r"HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerThrottling"),
        ("TcpipParameters.reg", r"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters"),
        ("GameBar.reg", r"HKCU\Software\Microsoft\GameBar"),
        ("GameConfigStore.reg", r"HKCU\System\GameConfigStore"),
        ("UserGpuPreferences.reg", r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences"),
        ("AppCompatFlags.reg", r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"),
        ("Desktop.reg", r"HKCU\Control Panel\Desktop"),
    ];
    for (file, key) in reg_backups {
        let dest = backup_dir.join(file);
        if !dest.exists() {
            let _ = run_cmd("reg", &["export", key, &dest.to_string_lossy(), "/y"]);
        }
    }

    // Dynamic pagefile backup per customer PC
    let pf_bak = backup_dir.join("original_pagefile.txt");
    if !pf_bak.exists() {
        if let Ok(info) = run_powershell(
            "$cs=Get-CimInstance Win32_ComputerSystem -EA SilentlyContinue; $pf=Get-CimInstance Win32_PageFileSetting -EA SilentlyContinue | Select-Object -First 1; Write-Output \"$($cs.AutomaticManagedPagefile)|$($pf.InitialSize)|$($pf.MaximumSize)\"",
        ) {
            let _ = std::fs::write(&pf_bak, info.trim());
        }
    }

    Ok(())
}

pub fn create_windows_restore_point(description: &str) -> Result<String, String> {
    let ps = format!(
        "Enable-ComputerRestore -Drive 'C:\\' -ErrorAction SilentlyContinue; Checkpoint-Computer -Description '{}' -RestorePointType 'MODIFY_SETTINGS' -ErrorAction Stop",
        description.replace('\'', "''")
    );
    match run_powershell(&ps) {
        Ok(_) => Ok("Đã tạo Windows System Restore Point (Dwhoaq Backup).".into()),
        Err(e) => {
            if e.contains("frequency") || e.contains("1058") || e.contains("24") {
                Ok("Bỏ qua Restore Point (Windows vừa tạo điểm khôi phục trong 24h hoặc dịch vụ VSS bị khóa).".into())
            } else {
                Err(format!("Không tạo được Restore Point: {e}"))
            }
        }
    }
}

pub fn record_original_services(backup_dir: &Path, service_names: &[String]) {
    let bak_file = backup_dir.join("original_services.json");
    let mut map: BTreeMap<String, u32> = std::fs::read_to_string(&bak_file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut changed = false;
    for svc in service_names {
        if map.contains_key(svc) {
            continue;
        }
        let reg_path = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
        if let Some(start) = reg_get_dword(RegHive::Hklm, &reg_path, "Start") {
            map.insert(svc.clone(), start);
            changed = true;
        }
    }

    if changed {
        if let Ok(json) = serde_json::to_string_pretty(&map) {
            let _ = std::fs::write(&bak_file, json);
        }
    }
}

fn expand_user_services(prefixes: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for key in reg_subkeys(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services") {
        if prefixes.iter().any(|p| key.eq_ignore_ascii_case(p) || key.starts_with(&format!("{p}_"))) {
            out.push(key);
        }
    }
    out
}

fn extract_guid(s: &str) -> Option<String> {
    for tok in s.split(|c: char| !(c.is_ascii_hexdigit() || c == '-')) {
        if tok.len() == 36
            && tok.chars().nth(8) == Some('-')
            && tok.chars().nth(13) == Some('-')
            && tok.chars().nth(18) == Some('-')
            && tok.chars().nth(23) == Some('-')
        {
            return Some(tok.to_string());
        }
    }
    None
}

pub fn apply_tweak(
    id: TweakId,
    backup_dir: &Path,
    hw: &HardwareProfile,
    mode: MachineMode,
    custom_games: &[CustomGameEntry],
) -> Result<String, String> {
    match id {
        TweakId::CpuPowerPlanAndParking => apply_cpu_power_plan(hw, mode),
        TweakId::CpuWin32PrioritySeparation => {
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\PriorityControl",
                "Win32PrioritySeparation",
                0x2A,
            )?;
            Ok("Win32PrioritySeparation = 0x2A (Short, Fixed, High).".into())
        }
        TweakId::CpuPowerThrottlingMode => apply_power_throttling(mode, custom_games),
        TweakId::CpuTimerResolution => {
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
                "GlobalTimerResolutionRequests",
                1,
            )?;
            match mode {
                MachineMode::PcDesktop => {
                    let _ = run_cmd("bcdedit", &["/set", "disabledynamictick", "yes"]);
                    Ok("GlobalTimerResolutionRequests = 1 & tắt DynamicTick (PC Desktop).".into())
                }
                MachineMode::Laptop => {
                    let _ = run_cmd("bcdedit", &["/deletevalue", "disabledynamictick"]);
                    Ok("GlobalTimerResolutionRequests = 1 & giữ DynamicTick tiết kiệm pin (Laptop).".into())
                }
            }
        }
        TweakId::CpuMitigationsOff => {
            let key = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
            reg_set_dword(RegHive::Hklm, key, "FeatureSettingsOverride", 3)?;
            reg_set_dword(RegHive::Hklm, key, "FeatureSettingsOverrideMask", 3)?;
            Ok("FeatureSettingsOverride = 3 / Mask = 3.".into())
        }
        TweakId::CpuCsrssAndDistributeTimers => {
            let csrss = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\csrss.exe\PerfOptions";
            reg_set_dword(RegHive::Hklm, csrss, "CpuPriorityClass", 4)?;
            reg_set_dword(RegHive::Hklm, csrss, "IoPriority", 3)?;
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
                "DistributeTimers",
                1,
            )?;
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\PriorityControl",
                "IRQ8Priority",
                1,
            )?;
            Ok("CSRSS CpuPriority=4 / IoPriority=3, DistributeTimers=1, IRQ8Priority=1.".into())
        }
        TweakId::CpuPcieAspmAndBoost => apply_pcie_aspm_and_boost(mode),
        TweakId::CpuDisableVbsHvci => apply_disable_vbs_hvci(backup_dir),
        TweakId::CpuDisableHpet => {
            let chk = run_powershell(
                "$d = Get-PnpDevice -InstanceId 'ACPI\\PNP0103\\0' -ErrorAction SilentlyContinue; if (-not $d) { 'ABSENT' } else { Disable-PnpDevice -InstanceId 'ACPI\\PNP0103\\0' -Confirm:$false -ErrorAction SilentlyContinue; 'OK' }",
            )?;
            if chk.contains("ABSENT") {
                Ok("Bỏ qua an toàn: BIOS máy này không bật HPET (ACPI\\PNP0103\\0).".into())
            } else {
                Ok("Đã tắt HPET PnP device (ACPI\\PNP0103\\0).".into())
            }
        }
        TweakId::CpuMmcssGames => {
            reg_set_dword(
                RegHive::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
                "SystemResponsiveness",
                0,
            )?;
            let gk = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
            reg_set_dword(RegHive::Hklm, gk, "GPU Priority", 8)?;
            reg_set_dword(RegHive::Hklm, gk, "Priority", 6)?;
            reg_set_string(RegHive::Hklm, gk, "Scheduling Category", "High")?;
            reg_set_string(RegHive::Hklm, gk, "SFIO Priority", "High")?;
            Ok("MMCSS Tasks\\Games Priority=6, GPU=8, High, SFIO=High.".into())
        }
        TweakId::CpuPcieMsiPriority => apply_pcie_msi_priority(),
        TweakId::RamDisablePagingExecutive => {
            if hw.total_ram_mb < 7500 {
                return Ok("Bỏ qua an toàn: RAM dưới 8 GB không nên khóa nhân hoàn toàn vào RAM.".into());
            }
            let mm = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
            reg_set_dword(RegHive::Hklm, mm, "DisablePagingExecutive", 1)?;
            reg_set_dword(RegHive::Hklm, mm, "LargeSystemCache", 0)?;
            Ok("DisablePagingExecutive = 1, LargeSystemCache = 0.".into())
        }
        TweakId::RamMmAgentAndPrefetch => {
            run_powershell("Disable-MMAgent -MemoryCompression -PageCombining -ErrorAction SilentlyContinue")?;
            let pk = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
            if hw.c_drive_is_ssd {
                let _ = run_powershell("Disable-MMAgent -ApplicationLaunchPrefetching -ApplicationPreLaunch -ErrorAction SilentlyContinue");
                reg_set_dword(RegHive::Hklm, pk, "EnablePrefetcher", 0)?;
                reg_set_dword(RegHive::Hklm, pk, "EnableSuperfetch", 0)?;
                Ok("Ổ C: là SSD/NVMe — Đã tắt MemoryCompression, Prefetcher & Superfetch.".into())
            } else {
                reg_set_dword(RegHive::Hklm, pk, "EnablePrefetcher", 3)?;
                Ok("Ổ C: là HDD — Đã tắt MemoryCompression và giữ Prefetcher = 3 tránh chậm mở app.".into())
            }
        }
        TweakId::RamSvchostSplitAndEnergy => {
            let kb = svchost_threshold_kb(hw);
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control",
                "SvcHostSplitThresholdInKB",
                kb,
            )?;
            if mode == MachineMode::PcDesktop {
                reg_set_dword(
                    RegHive::Hklm,
                    r"SYSTEM\CurrentControlSet\Control\Power",
                    "EnergyEstimationEnabled",
                    0,
                )?;
                Ok(format!("SvcHostSplitThresholdInKB = {kb} (theo {} MB RAM) & EnergyEstimation = 0.", hw.total_ram_mb))
            } else {
                Ok(format!("SvcHostSplitThresholdInKB = {kb} (theo {} MB RAM).", hw.total_ram_mb))
            }
        }
        TweakId::RamDynamicStaticPagefile => {
            let (min_pf, max_pf) = recommended_pagefile_mb(hw);
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
                "ClearPageFileAtShutdown",
                0,
            )?;
            let ps = format!(
                "$cs=Get-CimInstance Win32_ComputerSystem; if($cs.AutomaticManagedPagefile){{Set-CimInstance -InputObject $cs -Property @{{AutomaticManagedPagefile=$false}} -EA SilentlyContinue}}; $pf=Get-CimInstance Win32_PageFileSetting -EA SilentlyContinue | Where-Object {{$_.Name -like 'C:\\pagefile.sys'}}; if($pf){{Set-CimInstance -InputObject $pf -Property @{{InitialSize={min_pf};MaximumSize={max_pf}}} -EA SilentlyContinue}}else{{New-CimInstance -ClassName Win32_PageFileSetting -Property @{{Name='C:\\pagefile.sys';InitialSize={min_pf};MaximumSize={max_pf}}} -EA SilentlyContinue | Out-Null}}"
            );
            run_powershell(&ps)?;
            Ok(format!("Pagefile C:\\ cố định {min_pf}-{max_pf} MB (phù hợp {} MB RAM).", hw.total_ram_mb))
        }
        TweakId::RamNduAndNtfs => {
            record_original_services(backup_dir, &["Ndu".to_string()]);
            reg_set_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\Ndu", "Start", 4)?;
            let _ = run_cmd("fsutil", &["behavior", "set", "disablelastaccess", "1"]);
            let _ = run_cmd("fsutil", &["behavior", "set", "disable8dot3", "1"]);
            Ok("Ndu=4, fsutil disablelastaccess=1, disable8dot3=1.".into())
        }
        TweakId::RamIoAndNtfsPool => {
            let mem_lvl = if hw.total_ram_mb >= 15000 { "2" } else { "1" };
            let _ = run_cmd("fsutil", &["behavior", "set", "memoryusage", mem_lvl]);
            let _ = run_cmd("fsutil", &["behavior", "set", "disablecompression", "1"]);
            let _ = run_cmd("fsutil", &["behavior", "set", "encryptpagingfile", "0"]);
            let _ = run_cmd("fsutil", &["behavior", "set", "mftzone", "2"]);
            Ok(format!("NTFS memoryusage={mem_lvl}, disablecompression=1, encryptpagingfile=0, mftzone=2."))
        }
        TweakId::RamCleanSystemAndShaderCache => clean_temp_and_shader_caches(hw),
        TweakId::RamPurgeAndLogonTask => {
            let (trimmed, before, after, standby) = purge_ram_and_caches();
            if let Ok(exe) = std::env::current_exe() {
                let ps_reg = format!(
                    "$a=New-ScheduledTaskAction -Execute '{}' -Argument '--trim-only'; $t=New-ScheduledTaskTrigger -AtLogOn; $t.Delay='PT45S'; $p=New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest; $s=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries; Register-ScheduledTask -TaskName 'DwhoaqRAMTrimOnLogon' -Action $a -Trigger $t -Principal $p -Settings $s -Force | Out-Null",
                    exe.to_string_lossy().replace('\'', "''"),
                );
                let _ = run_powershell(&ps_reg);
            }
            Ok(format!(
                "Đã trim {trimmed} tiến trình ({before:.0} -> {after:.0} MB, Standby còn {standby:.0} MB) & đăng ký DwhoaqRAMTrimOnLogon."
            ))
        }
        TweakId::VgaHagsAndTdr => {
            let gd = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
            reg_set_dword(RegHive::Hklm, gd, "HwSchMode", 2)?;
            reg_set_dword(RegHive::Hklm, gd, "TdrDelay", 10)?;
            reg_set_dword(RegHive::Hklm, gd, "TdrDdiDelay", 10)?;
            Ok("HwSchMode=2 (HAGS), TdrDelay=10, TdrDdiDelay=10.".into())
        }
        TweakId::VgaDisablePreemption => {
            reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers\Scheduler",
                "EnablePreemption",
                0,
            )?;
            Ok("GraphicsDrivers\\Scheduler\\EnablePreemption = 0.".into())
        }
        TweakId::VgaDisableMpo => {
            reg_set_dword(RegHive::Hklm, r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode", 5)?;
            Ok("Dwm\\OverlayTestMode = 5 (MPO Off).".into())
        }
        TweakId::VgaFseAndDirectXFlip => {
            let gs = r"System\GameConfigStore";
            reg_set_dword(RegHive::Hkcu, gs, "GameDVR_FSEBehaviorMode", 2)?;
            reg_set_dword(RegHive::Hkcu, gs, "GameDVR_HonorUserFSEBehaviorMode", 1)?;
            reg_set_dword(RegHive::Hkcu, gs, "GameDVR_DXGIHonorFSEWindowsCompatible", 1)?;
            reg_set_dword(RegHive::Hkcu, gs, "GameDVR_EFSEFeatureFlags", 0)?;
            let _ = reg_set_dword(RegHive::Hklm, r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayMinFPS", 0);
            Ok("GameConfigStore FSEBehaviorMode=2, HonorFSE=1, DWM OverlayMinFPS=0.".into())
        }
        TweakId::VgaVendorDriverTweaks => apply_gpu_vendor_tweaks(hw, mode),
        TweakId::VgaGameModeAndWindowed => {
            reg_set_dword(RegHive::Hkcu, r"Software\Microsoft\GameBar", "AllowAutoGameMode", 1)?;
            reg_set_dword(RegHive::Hkcu, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1)?;
            reg_set_string(
                RegHive::Hkcu,
                r"Software\Microsoft\DirectX\UserGpuPreferences",
                "DirectXUserGlobalSettings",
                "VRROptimizeEnable=1;SwapEffectUpgradeEnable=1;",
            )?;
            Ok("Game Mode ON + DXGI Windowed Flip Optimization ON.".into())
        }
        TweakId::VgaDisableGameDvr => {
            reg_set_dword(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_Enabled", 0)?;
            reg_set_dword(
                RegHive::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
                0,
            )?;
            reg_set_dword(
                RegHive::Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\GameDVR",
                "AllowGameDVR",
                0,
            )?;
            reg_set_dword(
                RegHive::Hkcu,
                r"Software\Microsoft\GameBar",
                "UseNexusForGameBarEnabled",
                0,
            )?;
            Ok("Đã tắt Xbox Game DVR & GameBar Nexus.".into())
        }
        TweakId::NetDisableRscAndCoalescing => {
            let _ = run_cmd("netsh", &["int", "tcp", "set", "global", "rsc=disabled"]);
            let _ = run_cmd("netsh", &["int", "udp", "set", "global", "uro=disabled"]);
            run_powershell(
                "Get-NetAdapter | Where-Object { $_.Status -eq 'Up' } | ForEach-Object { Disable-NetAdapterRsc -Name $_.Name -EA SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'CtsToItself' -RegistryValue '1' -EA SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'RoamingPreferredBandType' -RegistryValue '2' -EA SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword '*InterruptModeration' -RegistryValue '0' -EA SilentlyContinue }; Set-NetOffloadGlobalSetting -PacketCoalescingFilter Disabled -EA SilentlyContinue",
            )?;
            let net_cls = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
            for sub in reg_subkeys(RegHive::Hklm, net_cls) {
                if sub.chars().all(|c| c.is_ascii_digit()) {
                    let full = format!(r"{net_cls}\{sub}");
                    if reg_get_string(RegHive::Hklm, &full, "DriverDesc")
                        .is_some_and(|d| d.to_lowercase().contains("wi-fi") || d.to_lowercase().contains("wireless"))
                    {
                        let _ = reg_set_string(RegHive::Hklm, &full, "ScanWhenAssociated", "0");
                    }
                }
            }
            Ok("Tắt Global/NIC RSC, URO, PacketCoalescing, Wi-Fi Background Scan & ưu tiên 5GHz/CTS-to-self.".into())
        }
        TweakId::NetDisableNagle => {
            reg_set_dword(
                RegHive::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
                "NetworkThrottlingIndex",
                u32::MAX,
            )?;
            let tp = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters";
            let _ = reg_set_dword(RegHive::Hklm, tp, "TcpDelAckTicks", 0);
            let _ = reg_set_dword(RegHive::Hklm, tp, "SackOpts", 1);
            let mut applied = 0usize;
            let base = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
            for guid in reg_subkeys(RegHive::Hklm, base) {
                let sub = format!(r"{base}\{guid}");
                let dhcp_ip = reg_get_string(RegHive::Hklm, &sub, "DhcpIPAddress").unwrap_or_default();
                let static_ip = reg_get_string(RegHive::Hklm, &sub, "IPAddress").unwrap_or_default();
                let has_ip = (!dhcp_ip.is_empty() && dhcp_ip != "0.0.0.0")
                    || (!static_ip.is_empty() && static_ip != "0.0.0.0");
                if has_ip {
                    let _ = reg_set_dword(RegHive::Hklm, &sub, "TcpAckFrequency", 1);
                    let _ = reg_set_dword(RegHive::Hklm, &sub, "TCPNoDelay", 1);
                    let _ = reg_set_dword(RegHive::Hklm, &sub, "TcpDelAckTicks", 0);
                    applied += 1;
                }
            }
            Ok(format!("NetworkThrottlingIndex=Max, TcpDelAckTicks=0 & tắt Nagle trên {applied} Interface đang có IP."))
        }
        TweakId::NetDnsAndAfdFastPath => {
            let afd = r"SYSTEM\CurrentControlSet\Services\AFD\Parameters";
            reg_set_dword(RegHive::Hklm, afd, "FastSendDatagramThreshold", 1500)?;
            reg_set_dword(RegHive::Hklm, afd, "FastCopyReceiveThreshold", 1500)?;
            let dns = r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters";
            reg_set_dword(RegHive::Hklm, dns, "MaxNegativeCacheTtl", 0)?;
            reg_set_dword(RegHive::Hklm, dns, "NegativeCacheTime", 0)?;
            reg_set_dword(RegHive::Hklm, dns, "NetFailureCacheTime", 0)?;
            let _ = reg_set_dword(
                RegHive::Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\Psched",
                "NonBestEffortLimit",
                0,
            );
            let _ = reg_set_string(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Services\Tcpip\QoS",
                "Do not use NLA",
                "1",
            );
            let _ = reg_set_dword(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Services\LanmanWorkstation\Parameters",
                "DisableBandwidthThrottling",
                1,
            );
            Ok("AFD FastSend/Recv=1500B, Psched 0%, Disable NLA QoS & Negative DNS Cache=0s.".into())
        }
        TweakId::NetCloudflareDns => apply_cloudflare_dns(backup_dir),
        TweakId::NetTcpStackAndPorts => {
            for args in [
                ["int", "tcp", "set", "global", "timestamps=disabled"],
                ["int", "tcp", "set", "global", "ecncapability=disabled"],
                ["int", "tcp", "set", "global", "hystart=disabled"],
                ["int", "tcp", "set", "global", "prr=disabled"],
                ["int", "tcp", "set", "global", "nonsackrttresiliency=disabled"],
                ["int", "tcp", "set", "heuristics", "disabled"],
                ["int", "isatap", "set", "state", "disabled"],
                ["int", "6to4", "set", "state", "disabled"],
            ] {
                let _ = run_cmd("netsh", &args);
            }
            let tp = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters";
            reg_set_dword(RegHive::Hklm, tp, "DefaultTTL", 64)?;
            reg_set_dword(RegHive::Hklm, tp, "TcpTimedWaitDelay", 30)?;
            reg_set_dword(RegHive::Hklm, tp, "MaxUserPort", 65534)?;
            Ok("TCP Timestamps/ECN/HyStart/PRR=Off, TTL=64, TcpTimedWaitDelay=30, MaxUserPort=65534.".into())
        }
        TweakId::NetDisableIdleBindings => {
            run_powershell(
                "Get-NetAdapter | Where-Object { $_.Status -eq 'Up' } | ForEach-Object { Disable-NetAdapterBinding -Name $_.Name -ComponentID ms_lltdio,ms_rspndr,ms_lldp,ms_pacer -ErrorAction SilentlyContinue }",
            )?;
            for guid in reg_subkeys(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces") {
                let sub = format!(r"SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces\{guid}");
                let _ = reg_set_dword(RegHive::Hklm, &sub, "NetbiosOptions", 2);
            }
            if mode == MachineMode::PcDesktop {
                let nic_base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
                let _ = nic_base; // Net adapters use {4d36e972-...}
                let net_cls = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
                for sub in reg_subkeys(RegHive::Hklm, net_cls) {
                    if !sub.chars().all(|c| c.is_ascii_digit()) {
                        continue;
                    }
                    let full = format!(r"{net_cls}\{sub}");
                    if reg_get_string(RegHive::Hklm, &full, "DriverDesc").is_some() {
                        let _ = reg_set_dword(RegHive::Hklm, &full, "PnPCapabilities", 24);
                    }
                }
            }
            Ok("Gỡ LLTD/QoS Pacer bindings, NetBIOS=2 (PC Desktop tắt NIC PnP Power Save).".into())
        }
        TweakId::NetDisableDeliveryOpt => {
            record_original_services(backup_dir, &["DoSvc".to_string()]);
            reg_set_dword(
                RegHive::Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
                "DODownloadMode",
                0,
            )?;
            reg_set_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\DoSvc", "Start", 4)?;
            let _ = run_cmd("net", &["stop", "DoSvc"]);
            Ok("Delivery Optimization P2P=0 & tắt DoSvc.".into())
        }
        TweakId::SvcSafeTelemetryAndBackground => apply_safe_services(backup_dir),
        TweakId::SvcDisableSearchAndSysMain => apply_search_and_sysmain_off(backup_dir, hw),
        TweakId::ShellSafeBloatCleanup => apply_safe_shell_cleanup(),
        TweakId::ShellRawMouseAndVisualFx => apply_raw_mouse_and_visualfx(backup_dir),
        TweakId::DefenderLowFootprint => apply_defender_low_footprint(custom_games),
        TweakId::SvcAggressiveServicesAndUpdate => apply_aggressive_services(backup_dir),
        TweakId::ShellAggressivePolicies => apply_aggressive_shell_policies(),
    }
}

fn apply_cpu_power_plan(hw: &HardwareProfile, mode: MachineMode) -> Result<String, String> {
    match mode {
        MachineMode::PcDesktop => {
            let list = run_cmd("powercfg", &["/list"]).unwrap_or_default();
            let ult_guid = "e9a42b02-d5df-448d-aa00-03f14749eb61";
            if !list.to_lowercase().contains(ult_guid) {
                let _ = run_cmd("powercfg", &["/duplicatescheme", ult_guid]);
            }
            let list_after = run_cmd("powercfg", &["/list"]).unwrap_or_default();
            let target_guid = extract_matching_guid(&list_after, ult_guid)
                .or_else(|| extract_matching_guid(&list_after, "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"))
                .unwrap_or_else(|| "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c".to_string());

            let _ = run_cmd("powercfg", &["/setactive", &target_guid]);
            let _ = run_cmd("powercfg", &["/setacvalueindex", &target_guid, "SUB_PROCESSOR", "PROCTHROTTLEMIN", "100"]);
            let _ = run_cmd("powercfg", &["/setacvalueindex", &target_guid, "SUB_PROCESSOR", "CPMINCORES", "100"]);
            let _ = run_cmd("powercfg", &["/setacvalueindex", &target_guid, "SUB_PROCESSOR", "PERFEPP", "0"]);
            if hw.is_hybrid {
                let _ = run_cmd("powercfg", &["/setacvalueindex", &target_guid, "SUB_PROCESSOR", "CPMINCORES1", "100"]);
                let _ = run_cmd("powercfg", &["/setacvalueindex", &target_guid, "SUB_PROCESSOR", "PERFEPP1", "0"]);
            }
            let _ = run_cmd("powercfg", &["/setactive", &target_guid]);
            Ok(format!("PC Desktop: Kích hoạt Ultimate/High Performance ({target_guid}), 100% Unpark & EPP 0%."))
        }
        MachineMode::Laptop => {
            let bal = "381b4222-f694-41f0-9685-ff5bb260df2e";
            let overlay = "ded574b5-45a0-4f42-8737-46345c09c238";
            let _ = run_cmd("powercfg", &["/setactive", bal]);
            let _ = reg_set_string(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
                "ActiveOverlayAcPowerScheme",
                overlay,
            );
            let _ = run_cmd("powercfg", &["/setacvalueindex", "SCHEME_CURRENT", "SUB_PROCESSOR", "PERFEPP", "0"]);
            let _ = run_cmd("powercfg", &["/setdcvalueindex", "SCHEME_CURRENT", "SUB_PROCESSOR", "PERFEPP", "50"]);
            if hw.is_hybrid {
                for (sub, val) in [
                    ("CPMINCORES1", "100"),
                    ("PERFEPP1", "0"),
                    ("CPMINCORES", "0"),
                    ("PERFEPP", "65"),
                    ("HETEROPOLICY", "4"),
                    ("SCHEDPOLICY", "1"),
                ] {
                    let _ = run_cmd("powercfg", &["/setacvalueindex", bal, "SUB_PROCESSOR", sub, val]);
                }
            }
            let _ = run_cmd("powercfg", &["/setactive", bal]);
            Ok(if hw.is_hybrid {
                "Laptop (Hybrid P/E-Core): Balanced + Max Perf Overlay, P-Core Unpark 100% EPP 0%, E-Core EPP 65%.".into()
            } else {
                "Laptop (SMP): Balanced + Max Perf Overlay AC, EPP AC 0% / DC 50% giữ pin & nhiệt mát.".into()
            })
        }
    }
}

fn extract_matching_guid(powercfg_list: &str, needle: &str) -> Option<String> {
    for line in powercfg_list.lines() {
        if line.to_lowercase().contains(&needle.to_lowercase()) {
            if let Some(g) = extract_guid(line) {
                return Some(g);
            }
        }
    }
    None
}

fn apply_power_throttling(mode: MachineMode, custom_games: &[CustomGameEntry]) -> Result<String, String> {
    let pt_key = r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling";
    match mode {
        MachineMode::PcDesktop => {
            reg_set_dword(RegHive::Hklm, pt_key, "PowerThrottlingOff", 1)?;
            let _ = run_cmd(
                "powercfg",
                &[
                    "/setacvalueindex",
                    "SCHEME_CURRENT",
                    "2a737441-1930-4402-8d77-b2bebba308a3",
                    "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
                    "0",
                ],
            );
            let _ = run_cmd("powercfg", &["/setactive", "SCHEME_CURRENT"]);
        }
        MachineMode::Laptop => {
            let _ = reg_delete_value(RegHive::Hklm, pt_key, "PowerThrottlingOff");
        }
    }

    let mut game_cnt = 0usize;
    for g in custom_games {
        if g.disable_power_throttling && Path::new(&g.exe_path).exists() {
            let _ = run_cmd("powercfg", &["/powerthrottling", "disable", "/path", &g.exe_path]);
            game_cnt += 1;
        }
    }

    Ok(match mode {
        MachineMode::PcDesktop => {
            format!("PC Desktop: Tắt PowerThrottling toàn cục, tắt USB Suspend & miễn trừ {game_cnt} game.")
        }
        MachineMode::Laptop => {
            format!("Laptop: Giữ PowerThrottling nền tiết kiệm pin & mở khóa xung riêng cho {game_cnt} game đã thêm.")
        }
    })
}

fn apply_pcie_msi_priority() -> Result<String, String> {
    let mut enabled = 0usize;
    let base = r"SYSTEM\CurrentControlSet\Enum\PCI";
    for ven in reg_subkeys(RegHive::Hklm, base) {
        let ven_path = format!(r"{base}\{ven}");
        for inst in reg_subkeys(RegHive::Hklm, &ven_path) {
            let inst_path = format!(r"{ven_path}\{inst}");
            let cls = reg_get_string(RegHive::Hklm, &inst_path, "Class").unwrap_or_default();
            if matches!(cls.as_str(), "Display" | "Net" | "USB" | "SCSIAdapter") {
                let irq_base = format!(r"{inst_path}\Device Parameters\Interrupt Management");
                let subkeys = reg_subkeys(RegHive::Hklm, &irq_base);
                if subkeys.iter().any(|k| k.eq_ignore_ascii_case("MessageSignaledInterruptProperties")) {
                    let msi = format!(r"{irq_base}\MessageSignaledInterruptProperties");
                    if reg_set_dword(RegHive::Hklm, &msi, "MSISupported", 1).is_ok() {
                        enabled += 1;
                    }
                    let aff = format!(r"{irq_base}\Affinity Policy");
                    let _ = reg_set_dword(RegHive::Hklm, &aff, "DevicePriority", 3);
                }
            }
        }
    }
    Ok(format!("Đã bật MSI Interrupt & Priority=High cho {enabled} thiết bị PCIe (VGA/NIC/USB/NVMe)."))
}

fn apply_gpu_vendor_tweaks(hw: &HardwareProfile, mode: MachineMode) -> Result<String, String> {
    match hw.primary_gpu_vendor {
        GpuVendor::Nvidia => {
            if hw.nvidia_subkeys.is_empty() {
                return Err("Không tìm thấy registry NVIDIA Display Class.".into());
            }
            for sub in &hw.nvidia_subkeys {
                reg_set_dword(RegHive::Hklm, sub, "PowerMizerEnable", 1)?;
                reg_set_dword(RegHive::Hklm, sub, "PowerMizerLevel", 1)?;
                reg_set_dword(RegHive::Hklm, sub, "PowerMizerLevelAC", 1)?;
                reg_set_dword(RegHive::Hklm, sub, "PerfLevelSrc", 0x3322)?;
                reg_set_dword(RegHive::Hklm, sub, "RmGpsPsEnablePerCpuCoreDpc", 1)?;
                if mode == MachineMode::PcDesktop {
                    let _ = reg_set_dword(RegHive::Hklm, sub, "DisableDynamicPstate", 1);
                } else {
                    let _ = reg_delete_value(RegHive::Hklm, sub, "DisableDynamicPstate");
                }
            }
            Ok(match mode {
                MachineMode::PcDesktop => {
                    format!("NVIDIA Desktop: PowerMizer Max + Per-CPU DPC + DisableDynamicPstate=1 ({}).", hw.gpu_name)
                }
                MachineMode::Laptop => {
                    format!("NVIDIA Laptop: PowerMizer AC Max + Per-CPU DPC, giữ Dynamic P-State an toàn pin ({}).", hw.gpu_name)
                }
            })
        }
        GpuVendor::Amd => {
            for sub in &hw.amd_subkeys {
                let _ = reg_set_dword(RegHive::Hklm, sub, "EnableUlps", 0);
                if mode == MachineMode::PcDesktop {
                    let _ = reg_set_dword(RegHive::Hklm, sub, "PP_ThermalAutoThrottlingEnable", 0);
                }
            }
            Ok(format!("AMD Radeon: Đã tắt ULPS (EnableUlps = 0) cho {}.", hw.gpu_name))
        }
        GpuVendor::Intel | GpuVendor::Unknown => {
            Ok(format!("Bỏ qua driver rời: {} dùng cấu hình DXGI chuẩn.", hw.gpu_name))
        }
    }
}

fn apply_safe_services(backup_dir: &Path) -> Result<String, String> {
    let mut svcs: Vec<String> = SAFE_SERVICES.iter().map(|s| s.to_string()).collect();
    svcs.extend(expand_user_services(SAFE_USER_SVC_PREFIXES));
    record_original_services(backup_dir, &svcs);

    let mut disabled = 0usize;
    for svc in &svcs {
        let key = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
        if reg_set_dword(RegHive::Hklm, &key, "Start", 4).is_ok() {
            let _ = run_cmd("net", &["stop", svc]);
            disabled += 1;
        }
    }
    Ok(format!("[An toàn] Đã tắt {disabled} dịch vụ Telemetry/Bloat (giữ nguyên Update/Store/Máy in/LAN/BitLocker)."))
}

fn apply_aggressive_services(backup_dir: &Path) -> Result<String, String> {
    let mut svcs: Vec<String> = AGGRESSIVE_SERVICES.iter().map(|s| s.to_string()).collect();
    svcs.extend(expand_user_services(AGGRESSIVE_USER_SVC_PREFIXES));
    record_original_services(backup_dir, &svcs);

    let mut disabled = 0usize;
    for svc in &svcs {
        let key = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
        if reg_set_dword(RegHive::Hklm, &key, "Start", 4).is_ok() {
            let _ = run_cmd("net", &["stop", svc]);
            disabled += 1;
        }
    }
    let _ = run_powershell(
        "foreach($t in @('\\Microsoft\\Windows\\Application Experience\\Microsoft Compatibility Appraiser','\\Microsoft\\Windows\\Customer Experience Improvement Program\\Consolidator','\\Microsoft\\Windows\\Maps\\MapsUpdateTask')) { Disable-ScheduledTask -TaskName $t -EA SilentlyContinue | Out-Null }",
    );
    Ok(format!("[Cứng tay] Đã tắt {disabled} dịch vụ Windows Update / AppXSvc / LanmanServer / WpnService (đã lưu StartType gốc)."))
}

fn apply_safe_shell_cleanup() -> Result<String, String> {
    let _ = reg_set_string(RegHive::Hkcu, r"Control Panel\Desktop", "MenuShowDelay", "0");
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
        "MouseDataQueueSize",
        32,
    );
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
        "KeyboardDataQueueSize",
        32,
    );
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Policies\Microsoft\Windows\Explorer",
        "DisableSearchBoxSuggestions",
        1,
    );
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Policies\Microsoft\Windows\WindowsCopilot",
        "TurnOffWindowsCopilot",
        1,
    );
    let _ = reg_set_dword(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", 0);
    let _ = reg_set_dword(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", 0);
    let _ = reg_set_dword(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0);
    Ok("[An toàn] MenuShowDelay=0, HID Queue=32, tắt Widgets/Copilot/Bing Search & Edge Preload.".into())
}

fn apply_aggressive_shell_policies() -> Result<String, String> {
    let _ = reg_set_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer",
        "SmartScreenEnabled",
        "Off",
    );
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
        "AllowTelemetry",
        0,
    );
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        "HiberbootEnabled",
        0,
    );
    Ok("[Cứng tay] SmartScreen=Off, AllowTelemetry=0, Fast Startup (Hiberboot)=0.".into())
}

fn apply_defender_low_footprint(custom_games: &[CustomGameEntry]) -> Result<String, String> {
    let mut extra_exclusions = Vec::new();
    for g in custom_games {
        if let Some(parent) = Path::new(&g.exe_path).parent() {
            let p = parent.to_string_lossy().to_string();
            if !p.is_empty() && !extra_exclusions.contains(&p) {
                extra_exclusions.push(p);
            }
        }
    }
    let excl_ps = if extra_exclusions.is_empty() {
        String::new()
    } else {
        let joined = extra_exclusions
            .iter()
            .map(|p| format!("'{}'", p.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(",");
        format!("Add-MpPreference -ExclusionPath @({joined}) -ErrorAction SilentlyContinue;")
    };

    let ps = format!(
        "Set-MpPreference -EnableLowCpuPriority $true -ScanAvgCPULoadFactor 5 -ErrorAction SilentlyContinue; {excl_ps} foreach($t in @('Windows Defender Cache Maintenance','Windows Defender Cleanup','Windows Defender Scheduled Scan','Windows Defender Verification')) {{ Disable-ScheduledTask -TaskPath '\\Microsoft\\Windows\\Windows Defender\\' -TaskName $t -ErrorAction SilentlyContinue | Out-Null }}"
    );
    run_powershell(&ps)?;
    Ok(format!(
        "Defender CPU Cap = 5%, Low Priority ON, thêm {} thư mục Game vào ngoại lệ.",
        extra_exclusions.len()
    ))
}

pub fn apply_custom_game(game: &CustomGameEntry) -> Result<String, String> {
    let path = Path::new(&game.exe_path);
    if !path.exists() {
        return Err(format!("Không thấy file: {}", game.exe_path));
    }
    if game.high_gpu {
        reg_set_string(
            RegHive::Hkcu,
            r"Software\Microsoft\DirectX\UserGpuPreferences",
            &game.exe_path,
            "GpuPreference=2;",
        )?;
    } else {
        let _ = reg_delete_value(
            RegHive::Hkcu,
            r"Software\Microsoft\DirectX\UserGpuPreferences",
            &game.exe_path,
        );
    }

    if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
        let ifeo = format!(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{fname}\PerfOptions"
        );
        if game.high_cpu_priority {
            reg_set_dword(RegHive::Hklm, &ifeo, "CpuPriorityClass", 3)?;
            let _ = reg_set_dword(RegHive::Hklm, &ifeo, "IoPriority", 3);
        } else {
            let _ = reg_delete_value(RegHive::Hklm, &ifeo, "CpuPriorityClass");
        let _ = reg_delete_value(RegHive::Hklm, &ifeo, "IoPriority");
            let _ = reg_delete_value(RegHive::Hklm, &ifeo, "IoPriority");
        }
    }

    if game.disable_power_throttling {
        let _ = run_cmd("powercfg", &["/powerthrottling", "disable", "/path", &game.exe_path]);
    } else {
        let _ = run_cmd("powercfg", &["/powerthrottling", "reset", "/path", &game.exe_path]);
    }

    if game.disable_fso_dpi {
        reg_set_string(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            &game.exe_path,
            "~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE",
        )?;
    } else {
        let _ = reg_delete_value(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            &game.exe_path,
        );
    }

    Ok(format!("Đã tối ưu {} (GPU/CPU/PowerThrottling/FSO).", game.name))
}

pub fn revert_custom_game(game: &CustomGameEntry) {
    let _ = reg_delete_value(
        RegHive::Hkcu,
        r"Software\Microsoft\DirectX\UserGpuPreferences",
        &game.exe_path,
    );
    if let Some(fname) = Path::new(&game.exe_path).file_name().and_then(|s| s.to_str()) {
        let ifeo = format!(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{fname}\PerfOptions"
        );
        let _ = reg_delete_value(RegHive::Hklm, &ifeo, "CpuPriorityClass");
        let _ = reg_delete_value(RegHive::Hklm, &ifeo, "IoPriority");
    }
    let _ = run_cmd("powercfg", &["/powerthrottling", "reset", "/path", &game.exe_path]);
    let _ = reg_delete_value(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
        &game.exe_path,
    );
}

fn apply_pcie_aspm_and_boost(mode: MachineMode) -> Result<String, String> {
    let _ = run_cmd(
        "powercfg",
        &["/setacvalueindex", "SCHEME_CURRENT", "SUB_PCIEXPRESS", "ASPM", "0"],
    );
    let _ = run_cmd(
        "powercfg",
        &["/setacvalueindex", "SCHEME_CURRENT", "SUB_PROCESSOR", "PERFBOOSTMODE", "2"],
    );
    match mode {
        MachineMode::PcDesktop => {
            let _ = run_cmd(
                "powercfg",
                &["/setdcvalueindex", "SCHEME_CURRENT", "SUB_PCIEXPRESS", "ASPM", "0"],
            );
            let _ = run_cmd(
                "powercfg",
                &["/setacvalueindex", "SCHEME_CURRENT", "SUB_PROCESSOR", "PERFDECREASEPOL", "1"],
            );
        }
        MachineMode::Laptop => {
            let _ = run_cmd(
                "powercfg",
                &["/setdcvalueindex", "SCHEME_CURRENT", "SUB_PCIEXPRESS", "ASPM", "1"],
            );
            let _ = run_cmd(
                "powercfg",
                &["/setdcvalueindex", "SCHEME_CURRENT", "SUB_PROCESSOR", "PERFBOOSTMODE", "4"],
            );
        }
    }
    let _ = run_cmd("powercfg", &["/setactive", "SCHEME_CURRENT"]);
    Ok(match mode {
        MachineMode::PcDesktop => {
            "PC Desktop: PCIe ASPM = Off, Aggressive Turbo Boost = 2.".into()
        }
        MachineMode::Laptop => {
            "Laptop: PCIe ASPM = Off (AC) / Moderate (DC), Aggressive Boost AC / Efficient DC.".into()
        }
    })
}

fn apply_disable_vbs_hvci(backup_dir: &Path) -> Result<String, String> {
    let dg = r"SYSTEM\CurrentControlSet\Control\DeviceGuard";
    let hvci = r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
    let bak = backup_dir.join("original_vbs.json");
    if !bak.exists() {
        let state = serde_json::json!({
            "vbs": reg_get_dword(RegHive::Hklm, dg, "EnableVirtualizationBasedSecurity"),
            "hvci": reg_get_dword(RegHive::Hklm, hvci, "Enabled"),
        });
        let _ = std::fs::write(&bak, state.to_string());
    }
    reg_set_dword(RegHive::Hklm, dg, "EnableVirtualizationBasedSecurity", 0)?;
    reg_set_dword(RegHive::Hklm, hvci, "Enabled", 0)?;
    Ok("[Cứng tay] Đã tắt VBS / Memory Integrity (HVCI) — Cần Restart để tăng thông lượng CPU.".into())
}

fn clean_temp_and_shader_caches(hw: &HardwareProfile) -> Result<String, String> {
    let mut targets: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(t) = std::env::var("TEMP") {
        targets.push(std::path::PathBuf::from(t));
    }
    targets.push(std::path::PathBuf::from(r"C:\Windows\Temp"));
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        let base = std::path::PathBuf::from(la);
        targets.push(base.join("D3DSCache"));
        targets.push(base.join("CrashDumps"));
        targets.push(base.join("NVIDIA").join("DXCache"));
        targets.push(base.join("AMD").join("DxCache"));
    }
    if hw.c_drive_is_ssd {
        targets.push(std::path::PathBuf::from(r"C:\Windows\Prefetch"));
    }

    let mut freed_bytes = 0u64;
    let mut removed_files = 0usize;
    for dir in targets {
        if !dir.exists() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_file() {
                let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                if std::fs::remove_file(&p).is_ok() {
                    freed_bytes = freed_bytes.saturating_add(sz);
                    removed_files += 1;
                }
            } else if p.is_dir() {
                if std::fs::remove_dir_all(&p).is_ok() {
                    removed_files += 1;
                }
            }
        }
    }
    let freed_mb = freed_bytes as f64 / 1_048_576.0;
    Ok(format!("Đã dọn {removed_files} file/thư mục rác & Shader Cache (~{freed_mb:.1} MB)."))
}

fn apply_cloudflare_dns(backup_dir: &Path) -> Result<String, String> {
    let bak = backup_dir.join("original_dns.txt");
    if !bak.exists() {
        if let Ok(orig) = run_powershell(
            "Get-DnsClientServerAddress -AddressFamily IPv4 | Where-Object { $_.ServerAddresses.Count -gt 0 } | ForEach-Object { \"$($_.InterfaceIndex)=$($_.ServerAddresses -join ',')\" }",
        ) {
            let _ = std::fs::write(&bak, orig);
        }
    }
    run_powershell(
        "Get-NetAdapter | Where-Object { $_.Status -eq 'Up' } | ForEach-Object { Set-DnsClientServerAddress -InterfaceIndex $_.ifIndex -ServerAddresses ('1.1.1.1','1.0.0.1') -ErrorAction SilentlyContinue }",
    )?;
    let _ = run_cmd("ipconfig", &["/flushdns"]);
    Ok("Đã đặt Gaming DNS Cloudflare (1.1.1.1 / 1.0.0.1) trên các card đang Up & Flush DNS.".into())
}

fn apply_search_and_sysmain_off(backup_dir: &Path, hw: &HardwareProfile) -> Result<String, String> {
    let mut svcs = vec!["WSearch".to_string()];
    if hw.c_drive_is_ssd {
        svcs.push("SysMain".to_string());
    }
    record_original_services(backup_dir, &svcs);

    let _ = reg_set_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\WSearch", "Start", 4);
    let _ = run_cmd("net", &["stop", "WSearch"]);
    if hw.c_drive_is_ssd {
        let _ = reg_set_dword(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\SysMain", "Start", 4);
        let _ = run_cmd("net", &["stop", "SysMain"]);
        Ok("Đã tắt WSearch Indexer & SysMain (SSD) chống Full Disk 100%.".into())
    } else {
        Ok("Đã tắt WSearch Indexer (giữ SysMain an toàn cho ổ HDD).".into())
    }
}

fn apply_raw_mouse_and_visualfx(backup_dir: &Path) -> Result<String, String> {
    let mouse_key = r"Control Panel\Mouse";
    let bak = backup_dir.join("original_mouse.json");
    if !bak.exists() {
        let state = serde_json::json!({
            "MouseSpeed": reg_get_string(RegHive::Hkcu, mouse_key, "MouseSpeed"),
            "MouseThreshold1": reg_get_string(RegHive::Hkcu, mouse_key, "MouseThreshold1"),
            "MouseThreshold2": reg_get_string(RegHive::Hkcu, mouse_key, "MouseThreshold2"),
        });
        let _ = std::fs::write(&bak, state.to_string());
    }

    reg_set_string(RegHive::Hkcu, mouse_key, "MouseSpeed", "0")?;
    reg_set_string(RegHive::Hkcu, mouse_key, "MouseThreshold1", "0")?;
    reg_set_string(RegHive::Hkcu, mouse_key, "MouseThreshold2", "0")?;

    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
        0,
    );
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
        "VisualFXSetting",
        3,
    );
    let _ = reg_set_string(RegHive::Hkcu, r"Control Panel\Desktop", "FontSmoothing", "2");
    let _ = reg_set_string(RegHive::Hkcu, r"Control Panel\Desktop\WindowMetrics", "MinAnimate", "0");
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        "TaskbarAnimations",
        0,
    );
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
        "LetAppsRunInBackground",
        2,
    );
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
        "GlobalUserDisabled",
        1,
    );

    Ok("Chuột Raw 1:1 (MouseSpeed=0), giữ ClearType nét, tắt Transparency & UWP chạy ngầm.".into())
}
