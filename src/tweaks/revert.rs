// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\tweaks\revert.rs
// Full per-machine dynamic restoration to each customer PC's exact pre-Dwhoaq defaults.

use crate::model::{CustomGameEntry, HardwareProfile};
use crate::tweaks::apply::revert_custom_game;
use crate::win_api::{
    reg_delete_value, reg_get_string, reg_set_dword, reg_set_string, reg_subkeys, run_cmd,
    run_powershell, RegHive,
};
use std::collections::BTreeMap;
use std::path::Path;

pub fn revert_all<F>(backup_dir: &Path, hw: &HardwareProfile, custom_games: &[CustomGameEntry], mut log: F) -> Result<(), String>
where
    F: FnMut(bool, String),
{
    log(false, "Đang khôi phục cấu hình gốc của máy (Dwhoaq Revert)...".into());

    // 1. Power scheme & overlay
    let pow_file = backup_dir.join("original_power_scheme.pow");
    let guid_file = backup_dir.join("original_power_scheme_guid.txt");
    if let Ok(orig_guid) = std::fs::read_to_string(&guid_file) {
        let g = orig_guid.trim();
        if !g.is_empty() {
            if pow_file.exists() {
                let _ = run_cmd("powercfg", &["/import", &pow_file.to_string_lossy(), g]);
            }
            let _ = run_cmd("powercfg", &["/setactive", g]);
            log(false, format!("Đã khôi phục Power Scheme gốc ({g})."));
        }
    } else {
        let _ = run_cmd("powercfg", &["/setactive", "381b4222-f694-41f0-9685-ff5bb260df2e"]);
    }
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
        "ActiveOverlayAcPowerScheme",
    );

    // 2. CPU & Kernel defaults
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\PriorityControl",
        "Win32PrioritySeparation",
        2,
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling",
        "PowerThrottlingOff",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
        "GlobalTimerResolutionRequests",
    );
    let _ = run_cmd("bcdedit", &["/deletevalue", "disabledynamictick"]);

    let mm = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    let _ = reg_delete_value(RegHive::Hklm, mm, "FeatureSettingsOverride");
    let _ = reg_delete_value(RegHive::Hklm, mm, "FeatureSettingsOverrideMask");
    let _ = reg_set_dword(RegHive::Hklm, mm, "DisablePagingExecutive", 0);
    let _ = reg_set_dword(RegHive::Hklm, mm, "LargeSystemCache", 0);

    let _ = run_powershell("Enable-PnpDevice -InstanceId 'ACPI\\PNP0103\\0' -Confirm:$false -ErrorAction SilentlyContinue");

    // 3. RAM & Pagefile
    let _ = run_powershell("Enable-MMAgent -MemoryCompression -PageCombining -ApplicationLaunchPrefetching -ApplicationPreLaunch -ErrorAction SilentlyContinue");
    let pk = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
    let _ = reg_set_dword(RegHive::Hklm, pk, "EnablePrefetcher", 3);
    let _ = reg_set_dword(RegHive::Hklm, pk, "EnableSuperfetch", 3);
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control",
        "SvcHostSplitThresholdInKB",
        3_670_016,
    );

    let pf_bak = backup_dir.join("original_pagefile.txt");
    if let Ok(txt) = std::fs::read_to_string(&pf_bak) {
        let parts: Vec<&str> = txt.trim().split('|').collect();
        if !parts.is_empty() && parts[0].eq_ignore_ascii_case("True") {
            let _ = run_powershell("Set-CimInstance -Query 'SELECT * FROM Win32_ComputerSystem' -Property @{AutomaticManagedPagefile=$true} -EA SilentlyContinue");
        }
    } else {
        let _ = run_powershell("Set-CimInstance -Query 'SELECT * FROM Win32_ComputerSystem' -Property @{AutomaticManagedPagefile=$true} -EA SilentlyContinue");
    }

    let _ = run_cmd("fsutil", &["behavior", "set", "memoryusage", "0"]);
    let _ = run_cmd("fsutil", &["behavior", "set", "disable8dot3", "0"]);
    let _ = run_cmd("schtasks", &["/Delete", "/TN", "DwhoaqRAMTrimOnLogon", "/F"]);
    let _ = run_cmd("schtasks", &["/Delete", "/TN", "GamingRAMTrimOnLogon", "/F"]);

    // 4. VGA defaults across multi-vendor keys
    let gd = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    let _ = reg_delete_value(RegHive::Hklm, gd, "TdrDelay");
    let _ = reg_delete_value(RegHive::Hklm, gd, "TdrDdiDelay");
    let _ = reg_delete_value(RegHive::Hklm, &format!(r"{gd}\Scheduler"), "EnablePreemption");
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode");
    for sub in &hw.nvidia_subkeys {
        for v in [
            "PowerMizerEnable",
            "PowerMizerLevel",
            "PowerMizerLevelAC",
            "PerfLevelSrc",
            "RmGpsPsEnablePerCpuCoreDpc",
            "DisableDynamicPstate",
        ] {
            let _ = reg_delete_value(RegHive::Hklm, sub, v);
        }
    }
    for sub in &hw.amd_subkeys {
        let _ = reg_set_dword(RegHive::Hklm, sub, "EnableUlps", 1);
        let _ = reg_delete_value(RegHive::Hklm, sub, "PP_ThermalAutoThrottlingEnable");
    }
    let _ = reg_set_dword(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_Enabled", 1);
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
        "AppCaptureEnabled",
        1,
    );
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Windows\GameDVR", "AllowGameDVR");

    // 5. Network
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        "NetworkThrottlingIndex",
        10,
    );
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        "SystemResponsiveness",
        20,
    );
    let base_if = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
    for guid in reg_subkeys(RegHive::Hklm, base_if) {
        let sub = format!(r"{base_if}\{guid}");
        let _ = reg_delete_value(RegHive::Hklm, &sub, "TcpAckFrequency");
        let _ = reg_delete_value(RegHive::Hklm, &sub, "TCPNoDelay");
        let _ = reg_delete_value(RegHive::Hklm, &sub, "TcpDelAckTicks");
    }
    let _ = reg_delete_value(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "TcpDelAckTicks");
    let _ = run_cmd("netsh", &["int", "tcp", "set", "global", "rsc=enabled"]);
    let _ = run_cmd("netsh", &["int", "tcp", "set", "global", "hystart=enabled"]);
    let _ = run_cmd("netsh", &["int", "tcp", "set", "global", "prr=enabled"]);
    let _ = run_cmd("netsh", &["int", "udp", "set", "global", "uro=enabled"]);
    let _ = run_powershell("Get-NetAdapter | Enable-NetAdapterRsc -EA SilentlyContinue; Set-NetOffloadGlobalSetting -PacketCoalescingFilter Enabled -EA SilentlyContinue; Get-NetAdapter | Enable-NetAdapterBinding -ComponentID ms_lltdio,ms_rspndr,ms_lldp,ms_pacer -EA SilentlyContinue; Get-NetAdapter | ForEach-Object { Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'CtsToItself' -RegistryValue '0' -EA SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'RoamingPreferredBandType' -RegistryValue '0' -EA SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword '*InterruptModeration' -RegistryValue '1' -EA SilentlyContinue }");
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Windows\Psched", "NonBestEffortLimit");
    let _ = reg_delete_value(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\Tcpip\QoS", "Do not use NLA");
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
        "DODownloadMode",
    );

    // 6. Dynamically restore each customer's exact original Windows Services StartType
    let svc_bak = backup_dir.join("original_services.json");
    if let Ok(txt) = std::fs::read_to_string(&svc_bak) {
        if let Ok(orig_map) = serde_json::from_str::<BTreeMap<String, u32>>(&txt) {
            let mut restored = 0usize;
            for (svc, orig_start) in orig_map {
                let key = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
                if reg_set_dword(RegHive::Hklm, &key, "Start", orig_start).is_ok() {
                    if orig_start <= 2 {
                        let _ = run_cmd("net", &["start", &svc]);
                    }
                    restored += 1;
                }
            }
            log(false, format!("Đã khôi phục {restored} Windows Services đúng StartType gốc của máy."));
        }
    } else {
        for (svc, def_start) in [("wuauserv", 3u32), ("UsoSvc", 3), ("BITS", 3), ("LanmanServer", 2), ("Ndu", 2)] {
            let _ = reg_set_dword(
                RegHive::Hklm,
                &format!(r"SYSTEM\CurrentControlSet\Services\{svc}"),
                "Start",
                def_start,
            );
        }
    }

    // 7. Clean aggressive Shell/Defender policies + Restore SmartScreen
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\csrss.exe\PerfOptions",
        "CpuPriorityClass",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\csrss.exe\PerfOptions",
        "IoPriority",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
        "DistributeTimers",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\PriorityControl",
        "IRQ8Priority",
    );
    let _ = run_cmd("fsutil", &["behavior", "set", "disablecompression", "0"]);
    let _ = run_cmd("fsutil", &["behavior", "set", "mftzone", "1"]);
    let _ = reg_delete_value(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_FSEBehaviorMode");
    let _ = reg_delete_value(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_HonorUserFSEBehaviorMode");
    let _ = reg_delete_value(RegHive::Hkcu, r"System\GameConfigStore", "GameDVR_DXGIHonorFSEWindowsCompatible");
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayMinFPS");

    for n in ["FastSendDatagramThreshold", "FastCopyReceiveThreshold"] {
        let _ = reg_delete_value(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\AFD\Parameters", n);
    }
    for n in ["MaxNegativeCacheTtl", "NegativeCacheTime", "NetFailureCacheTime"] {
        let _ = reg_delete_value(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters", n);
    }
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\LanmanWorkstation\Parameters",
        "DisableBandwidthThrottling",
    );

    // Restore VBS / HVCI from per-machine backup if changed
    let vbs_bak = backup_dir.join("original_vbs.json");
    if let Ok(txt) = std::fs::read_to_string(&vbs_bak) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
            let dg = r"SYSTEM\CurrentControlSet\Control\DeviceGuard";
            let hvci = r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
            match val.get("vbs").and_then(|v| v.as_u64()) {
                Some(n) => { let _ = reg_set_dword(RegHive::Hklm, dg, "EnableVirtualizationBasedSecurity", n as u32); }
                None => { let _ = reg_delete_value(RegHive::Hklm, dg, "EnableVirtualizationBasedSecurity"); }
            }
            match val.get("hvci").and_then(|v| v.as_u64()) {
                Some(n) => { let _ = reg_set_dword(RegHive::Hklm, hvci, "Enabled", n as u32); }
                None => { let _ = reg_delete_value(RegHive::Hklm, hvci, "Enabled"); }
            }
        }
    }

    // Restore DNS servers if changed
    let dns_bak = backup_dir.join("original_dns.txt");
    if dns_bak.exists() {
        let _ = run_powershell(
            "Get-NetAdapter | Where-Object { $_.Status -eq 'Up' } | ForEach-Object { Set-DnsClientServerAddress -InterfaceIndex $_.ifIndex -ResetServerAddresses -ErrorAction SilentlyContinue }",
        );
        let _ = run_cmd("ipconfig", &["/flushdns"]);
    }

    // Restore Raw Mouse & Visual Effects
    let mouse_key = r"Control Panel\Mouse";
    let mouse_bak = backup_dir.join("original_mouse.json");
    if let Ok(txt) = std::fs::read_to_string(&mouse_bak) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
            for k in ["MouseSpeed", "MouseThreshold1", "MouseThreshold2"] {
                if let Some(s) = val.get(k).and_then(|v| v.as_str()) {
                    let _ = reg_set_string(RegHive::Hkcu, mouse_key, k, s);
                }
            }
        }
    } else {
        let _ = reg_set_string(RegHive::Hkcu, mouse_key, "MouseSpeed", "1");
        let _ = reg_set_string(RegHive::Hkcu, mouse_key, "MouseThreshold1", "6");
        let _ = reg_set_string(RegHive::Hkcu, mouse_key, "MouseThreshold2", "10");
    }
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
        1,
    );
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
        "VisualFXSetting",
        0,
    );
    let _ = reg_set_string(RegHive::Hkcu, r"Control Panel\Desktop\WindowMetrics", "MinAnimate", "1");
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        "TaskbarAnimations",
        1,
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
        "LetAppsRunInBackground",
    );
    let _ = reg_set_dword(
        RegHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
        "GlobalUserDisabled",
        0,
    );

    let _ = reg_set_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer",
        "SmartScreenEnabled",
        "Warn",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
        "AllowTelemetry",
    );
    let _ = reg_delete_value(
        RegHive::Hkcu,
        r"Software\Policies\Microsoft\Windows\Explorer",
        "DisableSearchBoxSuggestions",
    );
    let _ = reg_delete_value(
        RegHive::Hkcu,
        r"Software\Policies\Microsoft\Windows\WindowsCopilot",
        "TurnOffWindowsCopilot",
    );
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled");
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled");
    let _ = reg_delete_value(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests");
    let _ = reg_set_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        "HiberbootEnabled",
        1,
    );
    let _ = reg_delete_value(
        RegHive::Hkcu,
        r"Control Panel\Desktop",
        "MenuShowDelay",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
        "MouseDataQueueSize",
    );
    let _ = reg_delete_value(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
        "KeyboardDataQueueSize",
    );

    let net_cls = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
    for sub in reg_subkeys(RegHive::Hklm, net_cls) {
        if sub.chars().all(|c| c.is_ascii_digit()) {
            let full = format!(r"{net_cls}\{sub}");
            if reg_get_string(RegHive::Hklm, &full, "PnPCapabilities").is_some() {
                let _ = reg_delete_value(RegHive::Hklm, &full, "PnPCapabilities");
            }
            if reg_get_string(RegHive::Hklm, &full, "ScanWhenAssociated").is_some() {
                let _ = reg_delete_value(RegHive::Hklm, &full, "ScanWhenAssociated");
            }
        }
    }

    // 8. Revert added Custom Games
    for g in custom_games {
        revert_custom_game(g);
    }

    let _ = run_powershell("Set-MpPreference -EnableLowCpuPriority $false -ScanAvgCPULoadFactor 50 -ErrorAction SilentlyContinue");

    log(false, "Khôi phục mặc định hoàn tất — Khuyến nghị Restart Windows.".into());
    Ok(())
}
