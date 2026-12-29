// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\hardware.rs
// Universal PC & Laptop hardware profiler across Intel/AMD CPUs, NVIDIA/AMD/Intel GPUs, RAM, SSD/HDD, and Windows 10/11.

use crate::model::{CpuVendor, GpuVendor, HardwareProfile, MachineMode};
use crate::win_api::{
    detect_c_drive_is_ssd, detect_cpu_topology, detect_power_status, reg_get_string, reg_subkeys,
    RegHive,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub fn detect_hardware_profile() -> HardwareProfile {
    let cpu_raw = reg_get_string(
        RegHive::Hklm,
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .unwrap_or_else(|| "Unknown CPU".to_string());
    let cpu_name = compact_cpu_name(&cpu_raw);
    let cpu_lower = cpu_raw.to_lowercase();
    let cpu_vendor = if cpu_lower.contains("intel") {
        CpuVendor::Intel
    } else if cpu_lower.contains("amd") || cpu_lower.contains("ryzen") || cpu_lower.contains("athlon") {
        CpuVendor::Amd
    } else {
        CpuVendor::Other
    };

    let (logical_cores, physical_cores, is_hybrid, p_core_mask) = detect_cpu_topology();

    // Enumerate Display Class GPUs cleanly across all customer hardware
    let display_base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut nvidia_subkeys = Vec::new();
    let mut amd_subkeys = Vec::new();
    let mut intel_gpu_subkeys = Vec::new();
    let mut discrete_name: Option<(String, GpuVendor)> = None;
    let mut fallback_name: Option<(String, GpuVendor)> = None;

    for sub in reg_subkeys(RegHive::Hklm, display_base) {
        if !sub.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let full = format!(r"{display_base}\{sub}");
        let Some(desc) = reg_get_string(RegHive::Hklm, &full, "DriverDesc") else {
            continue;
        };
        let dl = desc.to_lowercase();
        if dl.contains("microsoft basic") {
            continue;
        }
        if dl.contains("nvidia") || dl.contains("geforce") || dl.contains("quadro") || dl.contains("rtx") || dl.contains("gtx") {
            nvidia_subkeys.push(full);
            discrete_name.get_or_insert((compact_gpu_name(&desc), GpuVendor::Nvidia));
        } else if dl.contains("amd") || dl.contains("radeon") || dl.contains("ati ") {
            amd_subkeys.push(full);
            if dl.contains("rx ") || dl.contains("radeon pro") || dl.contains("xt") {
                discrete_name.get_or_insert((compact_gpu_name(&desc), GpuVendor::Amd));
            } else {
                fallback_name.get_or_insert((compact_gpu_name(&desc), GpuVendor::Amd));
            }
        } else if dl.contains("intel") {
            intel_gpu_subkeys.push(full);
            if dl.contains("arc") {
                discrete_name.get_or_insert((compact_gpu_name(&desc), GpuVendor::Intel));
            } else {
                fallback_name.get_or_insert((compact_gpu_name(&desc), GpuVendor::Intel));
            }
        } else {
            fallback_name.get_or_insert((compact_gpu_name(&desc), GpuVendor::Unknown));
        }
    }

    let (gpu_name, primary_gpu_vendor) = discrete_name
        .or(fallback_name)
        .unwrap_or_else(|| ("Standard Display".to_string(), GpuVendor::Unknown));

    let total_ram_mb = unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            (mem.ullTotalPhys / 1_048_576).max(1024)
        } else {
            16384
        }
    };

    let c_drive_is_ssd = detect_c_drive_is_ssd();

    let prod = reg_get_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    )
    .unwrap_or_else(|| "Windows".to_string());
    let disp = reg_get_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "DisplayVersion",
    )
    .unwrap_or_default();
    let build = reg_get_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .unwrap_or_default();

    let build_num: u32 = build.parse().unwrap_or(0);
    let win_ver = if build_num >= 22000 {
        format!("Win 11 {}", disp).trim().to_string()
    } else if prod.contains("10") || build_num > 0 {
        format!("Win 10 {}", disp).trim().to_string()
    } else {
        prod
    };

    let (has_battery, on_ac_power) = detect_power_status();

    HardwareProfile {
        cpu_name,
        cpu_vendor,
        logical_cores,
        physical_cores,
        is_hybrid,
        p_core_mask,
        gpu_name,
        primary_gpu_vendor,
        nvidia_subkeys,
        amd_subkeys,
        intel_gpu_subkeys,
        total_ram_mb,
        c_drive_is_ssd,
        os_caption: win_ver,
        os_build: build,
        has_battery,
        on_ac_power,
    }
}

pub fn suggested_mode(hw: &HardwareProfile) -> MachineMode {
    if hw.has_battery {
        MachineMode::Laptop
    } else {
        MachineMode::PcDesktop
    }
}

pub fn svchost_threshold_kb(hw: &HardwareProfile) -> u32 {
    let mb = hw.total_ram_mb.clamp(4096, 65536);
    ((mb * 1024).min(u32::MAX as u64)) as u32
}

pub fn recommended_pagefile_mb(hw: &HardwareProfile) -> (u32, u32) {
    if hw.total_ram_mb <= 9000 {
        (8192, 12288)
    } else if hw.total_ram_mb <= 18000 {
        (4096, 8192)
    } else {
        (2048, 4096)
    }
}

fn compact_cpu_name(raw: &str) -> String {
    let s = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("12th Gen Intel Core ", "Intel ")
        .replace("13th Gen Intel Core ", "Intel ")
        .replace("14th Gen Intel Core ", "Intel ")
        .replace("Intel Core ", "Intel ")
        .replace("AMD ", "AMD ")
        .replace(" Processor", "")
        .replace("-Core", "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn compact_gpu_name(raw: &str) -> String {
    let s = raw
        .replace("NVIDIA GeForce ", "NVIDIA ")
        .replace("Laptop GPU", "")
        .replace("(R)", "")
        .replace("(TM)", "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
