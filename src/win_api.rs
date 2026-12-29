// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\win_api.rs
// Pure Windows Win32/NT API adapters: UAC, Registry, Telemetry, RAM purge, DPAPI, WinHTTP, Dialogs, CSPRNG.

use crate::model::{HardwareProfile, TelemetrySnapshot};
use std::collections::BTreeSet;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GENERIC_READ, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, BOOL,
    HANDLE,
};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts, URL_COMPONENTS,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE,
    WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenElevation,
    LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetVolumeInformationW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR,
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetPerformanceInfo, K32GetModuleFileNameExW, PERFORMANCE_INFORMATION,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_ENUMERATE_SUB_KEYS, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetSystemTimeAsFileTime, GlobalMemoryStatusEx,
    RelationProcessorCore, MEMORYSTATUSEX, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcess, OpenProcessToken, SetProcessAffinityMask,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_VM_READ,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        system_information_class: u32,
        system_information: *mut core::ffi::c_void,
        system_information_length: u32,
        return_length: *mut u32,
    ) -> i32;

    fn NtSetSystemInformation(
        system_information_class: u32,
        system_information: *const core::ffi::c_void,
        system_information_length: u32,
    ) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct SystemMemoryListInformation {
    zero_page_count: usize,
    free_page_count: usize,
    modified_page_count: usize,
    modified_no_write_page_count: usize,
    bad_page_count: usize,
    page_count_by_priority: [usize; 8],
    repurposed_pages_by_priority: [usize; 8],
    modified_page_count_page_file: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegHive {
    Hklm,
    Hkcu,
}

impl RegHive {
    fn root_hkey(self) -> HKEY {
        match self {
            RegHive::Hklm => HKEY_LOCAL_MACHINE,
            RegHive::Hkcu => HKEY_CURRENT_USER,
        }
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide_slice(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len])
}

pub fn app_root_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn program_data_dir() -> PathBuf {
    let base = std::env::var("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\ProgramData"));
    let dir = base.join("Dwhoaq");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn unix_now_secs() -> u64 {
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    unsafe { GetSystemTimeAsFileTime(&mut ft) };
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    ticks.saturating_sub(116_444_736_000_000_000) / 10_000_000
}

pub fn fill_random_bytes(buf: &mut [u8]) -> Result<(), String> {
    let st = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if st == 0 {
        Ok(())
    } else {
        Err(format!("BCryptGenRandom NTSTATUS 0x{st:08X}"))
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let verb = to_wide("runas");
    let file = to_wide(&exe.to_string_lossy());
    let params = to_wide("--elevated");
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    (rc as usize) > 32
}

pub fn open_uri(uri: &str) {
    let verb = to_wide("open");
    let target = to_wide(uri);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn run_cmd(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

pub fn run_powershell(script: &str) -> Result<String, String> {
    run_cmd(
        "powershell.exe",
        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script],
    )
}

pub fn reg_get_dword(hive: RegHive, subkey: &str, value_name: &str) -> Option<u32> {
    let w_sub = to_wide(subkey);
    let w_val = to_wide(value_name);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(hive.root_hkey(), w_sub.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut hkey)
            != 0
        {
            return None;
        }
        let mut dtype = 0u32;
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let rc = RegQueryValueExW(
            hkey,
            w_val.as_ptr(),
            std::ptr::null_mut(),
            &mut dtype,
            (&mut data as *mut u32).cast(),
            &mut size,
        );
        RegCloseKey(hkey);
        if rc == 0 && dtype == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }
}

pub fn reg_set_dword(hive: RegHive, subkey: &str, value_name: &str, value: u32) -> Result<(), String> {
    let w_sub = to_wide(subkey);
    let w_val = to_wide(value_name);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = RegCreateKeyExW(
            hive.root_hkey(),
            w_sub.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if rc != 0 {
            return Err(format!("RegCreateKeyExW({subkey}) error {rc}"));
        }
        let rc_set = RegSetValueExW(
            hkey,
            w_val.as_ptr(),
            0,
            REG_DWORD,
            (&value as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        RegCloseKey(hkey);
        if rc_set != 0 {
            return Err(format!("RegSetValueExW({subkey}\\{value_name}) error {rc_set}"));
        }
        Ok(())
    }
}

pub fn reg_get_string(hive: RegHive, subkey: &str, value_name: &str) -> Option<String> {
    let w_sub = to_wide(subkey);
    let w_val = to_wide(value_name);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(hive.root_hkey(), w_sub.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut hkey)
            != 0
        {
            return None;
        }
        let mut dtype = 0u32;
        let mut size = 0u32;
        if RegQueryValueExW(
            hkey,
            w_val.as_ptr(),
            std::ptr::null_mut(),
            &mut dtype,
            std::ptr::null_mut(),
            &mut size,
        ) != 0
            || size == 0
        {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (size as usize / 2) + 2];
        let rc = RegQueryValueExW(
            hkey,
            w_val.as_ptr(),
            std::ptr::null_mut(),
            &mut dtype,
            buf.as_mut_ptr().cast(),
            &mut size,
        );
        RegCloseKey(hkey);
        if rc == 0 {
            Some(from_wide_slice(&buf))
        } else {
            None
        }
    }
}

pub fn reg_set_string(hive: RegHive, subkey: &str, value_name: &str, value: &str) -> Result<(), String> {
    let w_sub = to_wide(subkey);
    let w_val = to_wide(value_name);
    let w_data = to_wide(value);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = RegCreateKeyExW(
            hive.root_hkey(),
            w_sub.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if rc != 0 {
            return Err(format!("RegCreateKeyExW({subkey}) error {rc}"));
        }
        let rc_set = RegSetValueExW(
            hkey,
            w_val.as_ptr(),
            0,
            REG_SZ,
            w_data.as_ptr().cast(),
            (w_data.len() * 2) as u32,
        );
        RegCloseKey(hkey);
        if rc_set != 0 {
            return Err(format!("RegSetValueExW({subkey}\\{value_name}) error {rc_set}"));
        }
        Ok(())
    }
}

pub fn reg_delete_value(hive: RegHive, subkey: &str, value_name: &str) -> Result<(), String> {
    let w_sub = to_wide(subkey);
    let w_val = to_wide(value_name);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            hive.root_hkey(),
            w_sub.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        ) != 0
        {
            return Ok(());
        }
        let _ = RegDeleteValueW(hkey, w_val.as_ptr());
        RegCloseKey(hkey);
        Ok(())
    }
}

pub fn reg_subkeys(hive: RegHive, subkey: &str) -> Vec<String> {
    let mut out = Vec::new();
    let w_sub = to_wide(subkey);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            hive.root_hkey(),
            w_sub.as_ptr(),
            0,
            KEY_ENUMERATE_SUB_KEYS | KEY_WOW64_64KEY,
            &mut hkey,
        ) != 0
        {
            return out;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let rc = RegEnumKeyExW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if rc != 0 {
                break;
            }
            out.push(from_wide_slice(&name_buf[..name_len as usize]));
            index += 1;
        }
        RegCloseKey(hkey);
    }
    out
}

pub fn get_c_drive_volume_serial() -> u32 {
    let root = to_wide(r"C:\");
    let mut serial = 0u32;
    unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        );
    }
    serial
}

pub fn detect_c_drive_is_ssd() -> bool {
    let path = to_wide(r"\\.\C:");
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return true;
        }
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceSeekPenaltyProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut desc: DEVICE_SEEK_PENALTY_DESCRIPTOR = std::mem::zeroed();
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&query as *const STORAGE_PROPERTY_QUERY).cast(),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&mut desc as *mut DEVICE_SEEK_PENALTY_DESCRIPTOR).cast(),
            std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        );
        CloseHandle(h);
        if ok != 0 {
            desc.IncursSeekPenalty == 0
        } else {
            true
        }
    }
}

pub fn detect_power_status() -> (bool, bool) {
    let mut sps: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut sps) } == 0 {
        return (false, true);
    }
    let has_battery = (sps.BatteryFlag & 128) == 0 && sps.BatteryFlag != 255;
    let on_ac = sps.ACLineStatus != 0;
    (has_battery, on_ac)
}

pub fn detect_cpu_topology() -> (usize, usize, bool, usize) {
    let mut len = 0u32;
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len);
    }
    if len == 0 {
        return (4, 4, false, 0xF);
    }
    let mut buf = vec![0u8; len as usize];
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if ok == 0 {
        return (4, 4, false, 0xF);
    }

    let mut cores: Vec<(u8, usize)> = Vec::new();
    let mut offset = 0usize;
    while offset < len as usize {
        let info = unsafe {
            &*(buf.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)
        };
        if info.Size == 0 {
            break;
        }
        if info.Relationship == RelationProcessorCore {
            let proc_rel = unsafe { &info.Anonymous.Processor };
            let mask = if proc_rel.GroupCount > 0 {
                proc_rel.GroupMask[0].Mask
            } else {
                0
            };
            cores.push((proc_rel.EfficiencyClass, mask));
        }
        offset += info.Size as usize;
    }

    let physical = cores.len().max(1);
    let mut max_eff = 0u8;
    let mut eff_set = BTreeSet::new();
    let mut all_mask = 0usize;
    for &(eff, m) in &cores {
        eff_set.insert(eff);
        if eff > max_eff {
            max_eff = eff;
        }
        all_mask |= m;
    }

    let is_hybrid = eff_set.len() > 1;
    let p_core_mask = if is_hybrid {
        cores
            .iter()
            .filter(|&&(eff, _)| eff == max_eff)
            .fold(0usize, |acc, &(_, m)| acc | m)
    } else {
        all_mask
    };
    let logical = all_mask.count_ones().max(1) as usize;
    (
        logical,
        physical,
        is_hybrid,
        if p_core_mask == 0 { all_mask } else { p_core_mask },
    )
}

#[derive(Default, Clone, Copy)]
pub struct CpuTimesTracker {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    initialized: bool,
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

impl CpuTimesTracker {
    pub fn sample_percent(&mut self) -> f32 {
        let mut idle = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut kernel = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut user = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return 0.0;
        }
        let i = ft_to_u64(idle);
        let k = ft_to_u64(kernel);
        let u = ft_to_u64(user);
        if !self.initialized {
            self.prev_idle = i;
            self.prev_kernel = k;
            self.prev_user = u;
            self.initialized = true;
            return 0.0;
        }
        let d_idle = i.saturating_sub(self.prev_idle);
        let d_kernel = k.saturating_sub(self.prev_kernel);
        let d_user = u.saturating_sub(self.prev_user);
        self.prev_idle = i;
        self.prev_kernel = k;
        self.prev_user = u;

        let total = d_kernel + d_user;
        if total == 0 {
            return 0.0;
        }
        let busy = total.saturating_sub(d_idle);
        ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

pub fn sample_telemetry(cpu_tracker: &mut CpuTimesTracker) -> TelemetrySnapshot {
    let mut snap = TelemetrySnapshot::default();
    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            snap.total_ram_mb = mem.ullTotalPhys as f64 / 1_048_576.0;
            snap.avail_ram_mb = mem.ullAvailPhys as f64 / 1_048_576.0;
            snap.used_ram_mb =
                (mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys)) as f64 / 1_048_576.0;
            snap.sample_ok = true;
        }

        let mut perf: PERFORMANCE_INFORMATION = std::mem::zeroed();
        perf.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        if GetPerformanceInfo(&mut perf, perf.cb) != 0 {
            snap.process_count = perf.ProcessCount;
            snap.thread_count = perf.ThreadCount;
            snap.handle_count = perf.HandleCount;

            let mut list = SystemMemoryListInformation::default();
            let mut ret_len = 0u32;
            if NtQuerySystemInformation(
                80,
                (&mut list as *mut SystemMemoryListInformation).cast(),
                std::mem::size_of::<SystemMemoryListInformation>() as u32,
                &mut ret_len,
            ) == 0
            {
                let page_kb = (perf.PageSize / 1024) as u64;
                let standby_pages: usize = list.page_count_by_priority.iter().sum();
                let free_pages = list.free_page_count + list.zero_page_count;
                snap.standby_mb = (standby_pages as u64 * page_kb) as f64 / 1024.0;
                snap.modified_mb = (list.modified_page_count as u64 * page_kb) as f64 / 1024.0;
                snap.true_free_mb = (free_pages as u64 * page_kb) as f64 / 1024.0;
            }
        }
    }

    snap.cpu_percent = cpu_tracker.sample_percent();

    let scheme = reg_get_string(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
        "ActivePowerScheme",
    )
    .unwrap_or_default();
    let overlay = reg_get_string(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
        "ActiveOverlayAcPowerScheme",
    )
    .unwrap_or_default();
    let friendly = reg_get_string(
        RegHive::Hklm,
        &format!(
            r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{scheme}"
        ),
        "FriendlyName",
    );
    snap.active_power_scheme = if scheme.eq_ignore_ascii_case("381b4222-f694-41f0-9685-ff5bb260df2e") {
        if overlay.eq_ignore_ascii_case("ded574b5-45a0-4f42-8737-46345c09c238") {
            "Balanced + Max Perf".to_string()
        } else {
            "Balanced".to_string()
        }
    } else if scheme.eq_ignore_ascii_case("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c") {
        "High Performance".to_string()
    } else if scheme.eq_ignore_ascii_case("e9a42b02-d5df-448d-aa00-03f14749eb61") {
        "Ultimate Performance".to_string()
    } else if let Some(fn_name) = friendly {
        fn_name
    } else if scheme.is_empty() {
        "Unknown".to_string()
    } else {
        scheme
    };

    snap.tamper_protected = reg_get_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows Defender\Features",
        "TamperProtection",
    )
    .map(|v| (v & 1) == 1);

    snap
}

fn enable_privilege(priv_name: &str) -> bool {
    let w_priv = to_wide(priv_name);
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)
            == 0
        {
            return false;
        }
        let mut tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: std::mem::zeroed(),
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let ok = LookupPrivilegeValueW(
            std::ptr::null(),
            w_priv.as_ptr(),
            &mut tp.Privileges[0].Luid,
        ) != 0
            && AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut())
                != 0;
        CloseHandle(token);
        ok
    }
}

pub fn purge_ram_and_caches() -> (usize, f64, f64, f64) {
    let mut tracker = CpuTimesTracker::default();
    let before = sample_telemetry(&mut tracker);

    let _ = enable_privilege("SeDebugPrivilege");
    let _ = enable_privilege("SeIncreaseQuotaPrivilege");
    let _ = enable_privilege("SeProfileSingleProcessPrivilege");

    let protected_prefixes = [
        "svchost", "csrss", "smss", "wininit", "winlogon", "services", "lsass", "dwm",
        "audiodg", "vgc", "vgtray", "MsMpEng", "System", "Registry", "Dwhoaq",
    ];
    let mut trimmed = 0usize;

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap != INVALID_HANDLE_VALUE {
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
        while ok != 0 {
            let pid = entry.th32ProcessID;
            if pid > 4 {
                let exe = from_wide_slice(&entry.szExeFile);
                let skip = protected_prefixes
                    .iter()
                    .any(|p| exe.to_lowercase().starts_with(&p.to_lowercase()));
                if !skip {
                    let h = unsafe {
                        OpenProcess(
                            PROCESS_SET_QUOTA | PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                            0,
                            pid,
                        )
                    };
                    if !h.is_null() {
                        if unsafe { EmptyWorkingSet(h) } != 0 {
                            trimmed += 1;
                        }
                        unsafe { CloseHandle(h) };
                    }
                }
            }
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }
        unsafe { CloseHandle(snap) };
    }

    for cmd in [3u32, 2u32, 4u32] {
        let _ = unsafe {
            NtSetSystemInformation(
                80,
                (&cmd as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
    }

    let after = sample_telemetry(&mut tracker);
    (
        trimmed,
        before.used_ram_mb,
        after.used_ram_mb,
        after.standby_mb,
    )
}

pub fn browse_file_dialog(title: &str, win32_filter: &str) -> Option<PathBuf> {
    let mut file_buf = vec![0u16; 1024];
    let filter: Vec<u16> = win32_filter.encode_utf16().collect();
    let w_title = to_wide(title);
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = w_title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok != 0 {
        let chosen = from_wide_slice(&file_buf);
        if !chosen.is_empty() {
            return Some(PathBuf::from(chosen));
        }
    }
    None
}

pub fn browse_exe_dialog(title: &str) -> Option<PathBuf> {
    browse_file_dialog(title, "Executable (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0")
}

pub fn scan_running_user_apps() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return found;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
    while ok != 0 {
        let pid = entry.th32ProcessID;
        if pid > 4 {
            let h = unsafe {
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid)
            };
            if !h.is_null() {
                let mut buf = [0u16; 1024];
                let len = unsafe {
                    K32GetModuleFileNameExW(
                        h,
                        std::ptr::null_mut(),
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                    )
                };
                unsafe { CloseHandle(h) };
                if len > 0 {
                    let full = from_wide_slice(&buf[..len as usize]);
                    let lower = full.to_lowercase();
                    if !lower.starts_with(r"c:\windows\")
                        && !lower.contains("dwhoaq")
                        && !seen.contains(&lower)
                    {
                        seen.insert(lower);
                        let name = Path::new(&full)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("App")
                            .to_string();
                        found.push((name, full));
                    }
                }
            }
        }
        ok = unsafe { Process32NextW(snap, &mut entry) };
    }
    unsafe { CloseHandle(snap) };
    found.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    found
}

pub fn launch_exe_with_affinity(exe_path: &str, hw: &HardwareProfile, pin_pcores: bool) -> Result<String, String> {
    let path = Path::new(exe_path);
    if !path.exists() {
        return Err(format!("File not found: {exe_path}"));
    }
    let child = Command::new(path)
        .current_dir(path.parent().unwrap_or_else(|| Path::new(".")))
        .spawn()
        .map_err(|e| format!("Launch error: {e}"))?;
    let pid = child.id();
    if pin_pcores && hw.is_hybrid && hw.p_core_mask != 0 {
        let h = unsafe { OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, pid) };
        if !h.is_null() {
            unsafe {
                SetProcessAffinityMask(h, hw.p_core_mask);
                CloseHandle(h);
            }
        }
    }
    Ok(format!(
        "Launched {} (PID {}, mask 0x{:X})",
        path.file_name().and_then(|s| s.to_str()).unwrap_or(exe_path),
        pid,
        if pin_pcores && hw.is_hybrid { hw.p_core_mask } else { (1usize << hw.logical_cores.min(63)) - 1 }
    ))
}

pub fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let entropy_bytes = b"Dwhoaq-Commercial-v2";
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err("CryptProtectData failed".into());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe { LocalFree(out_blob.pbData as HLOCAL) };
    Ok(res)
}

pub fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    let entropy_bytes = b"Dwhoaq-Commercial-v2";
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err("CryptUnprotectData failed".into());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe { LocalFree(out_blob.pbData as HLOCAL) };
    Ok(res)
}

pub fn http_post_json(
    url: &str,
    api_key: &str,
    json_body: &str,
    timeout_ms: i32,
) -> Result<(u32, String), String> {
    let w_url = to_wide(url);
    let mut host_buf = vec![0u16; 256];
    let mut path_buf = vec![0u16; 1024];
    let mut extra_buf = vec![0u16; 512];
    let mut comp: URL_COMPONENTS = unsafe { std::mem::zeroed() };
    comp.dwStructSize = std::mem::size_of::<URL_COMPONENTS>() as u32;
    comp.lpszHostName = host_buf.as_mut_ptr();
    comp.dwHostNameLength = host_buf.len() as u32;
    comp.lpszUrlPath = path_buf.as_mut_ptr();
    comp.dwUrlPathLength = path_buf.len() as u32;
    comp.lpszExtraInfo = extra_buf.as_mut_ptr();
    comp.dwExtraInfoLength = extra_buf.len() as u32;

    if unsafe { WinHttpCrackUrl(w_url.as_ptr(), 0, 0, &mut comp) } == 0 {
        return Err("URL API khong hop le".into());
    }
    let host = from_wide_slice(&host_buf);
    let path_str = format!(
        "{}{}",
        from_wide_slice(&path_buf),
        from_wide_slice(&extra_buf)
    );
    let target_path = if path_str.is_empty() { "/".to_string() } else { path_str };
    let is_https = comp.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;

    let agent = to_wide("Dwhoaq/2.0");
    let h_session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if h_session.is_null() {
        return Err("WinHttpOpen failed".into());
    }
    unsafe { WinHttpSetTimeouts(h_session, timeout_ms, timeout_ms, timeout_ms, timeout_ms) };

    let w_host = to_wide(&host);
    let h_connect = unsafe { WinHttpConnect(h_session, w_host.as_ptr(), comp.nPort, 0) };
    if h_connect.is_null() {
        unsafe { WinHttpCloseHandle(h_session) };
        return Err("WinHttpConnect failed".into());
    }

    let w_verb = to_wide("POST");
    let w_path = to_wide(&target_path);
    let flags = if is_https { WINHTTP_FLAG_SECURE } else { 0 };
    let h_req = unsafe {
        WinHttpOpenRequest(
            h_connect,
            w_verb.as_ptr(),
            w_path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    };
    if h_req.is_null() {
        unsafe {
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
        }
        return Err("WinHttpOpenRequest failed".into());
    }

    let mut headers = "Content-Type: application/json\r\n".to_string();
    if !api_key.trim().is_empty() {
        headers.push_str(&format!("X-Api-Key: {}\r\n", api_key.trim()));
    }
    let w_headers = to_wide(&headers);
    unsafe {
        WinHttpAddRequestHeaders(h_req, w_headers.as_ptr(), u32::MAX, WINHTTP_ADDREQ_FLAG_ADD);
    }

    let body_bytes = json_body.as_bytes();
    let ok_send = unsafe {
        WinHttpSendRequest(
            h_req,
            std::ptr::null(),
            0,
            body_bytes.as_ptr().cast(),
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        )
    };
    if ok_send == 0 || unsafe { WinHttpReceiveResponse(h_req, std::ptr::null_mut()) } == 0 {
        unsafe {
            WinHttpCloseHandle(h_req);
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
        }
        return Err("Network / API server unreachable".into());
    }

    let mut status_code = 0u32;
    let mut sc_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut sc_len,
            std::ptr::null_mut(),
        );
    }

    let mut resp_bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let mut read_len = 0u32;
        let ok_read: BOOL = unsafe {
            WinHttpReadData(
                h_req,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read_len,
            )
        };
        if ok_read == 0 || read_len == 0 {
            break;
        }
        resp_bytes.extend_from_slice(&chunk[..read_len as usize]);
        if resp_bytes.len() > 256 * 1024 {
            break;
        }
    }

    unsafe {
        WinHttpCloseHandle(h_req);
        WinHttpCloseHandle(h_connect);
        WinHttpCloseHandle(h_session);
    }

    Ok((
        status_code,
        String::from_utf8_lossy(&resp_bytes).to_string(),
    ))
}
