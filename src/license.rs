// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\license.rs
// Hybrid license verification for Dwhoaq: hardware ID binding, offline Ed25519 signed keys,
// optional online HTTP JSON API validation, and DPAPI-protected local persistence.

use crate::model::{HardwareProfile, MachineMode};
use crate::win_api::{
    app_root_dir, dpapi_protect, dpapi_unprotect, fill_random_bytes, get_c_drive_volume_serial,
    http_post_json, program_data_dir, reg_get_string, unix_now_secs, RegHive,
};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

// Initial public verifying key corresponding to seller/dwhoaq_private.key.
// Rotated automatically during build setup via `Dwhoaq_keygen init`.
pub const EMBEDDED_PUBLIC_KEY: [u8; 32] = [
    0xF6, 0x80, 0x3A, 0x82, 0xA7, 0xEE, 0x4F, 0x3B,
    0x98, 0xA8, 0x84, 0x03, 0x50, 0xF2, 0xAF, 0x75,
    0xE7, 0x0E, 0x0E, 0xD7, 0xAD, 0x25, 0xD4, 0xB6,
    0x3D, 0xC7, 0xBE, 0xF5, 0xE5, 0x29, 0xB8, 0xE8,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicensePayload {
    pub hwid: String,
    pub tier: String,
    pub expires_at: u64, // 0 = lifetime
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivatedLicense {
    pub key: String,
    pub hwid: String,
    pub tier: String,
    pub expires_at: u64,
    pub activated_via: String, // "offline_ed25519" | "online_api"
    pub checked_at: u64,
}

impl ActivatedLicense {
    pub fn is_valid_for(&self, machine_hwid: &str) -> bool {
        let hwid_ok = self.hwid == "*" || self.hwid.eq_ignore_ascii_case(machine_hwid);
        let time_ok = self.expires_at == 0 || self.expires_at > unix_now_secs();
        if !hwid_ok || !time_ok {
            return false;
        }
        if self.key.trim().starts_with("DWQ1.") {
            verify_offline_token_with_key(&self.key, machine_hwid, &EMBEDDED_PUBLIC_KEY).is_ok()
        } else {
            true
        }
    }

    pub fn expiry_display(&self, is_en: bool) -> String {
        if self.expires_at == 0 {
            if is_en { "Lifetime".into() } else { "Vĩnh viễn".into() }
        } else {
            let now = unix_now_secs();
            if self.expires_at <= now {
                if is_en { "Expired".into() } else { "Hết hạn".into() }
            } else {
                let rem_days = (self.expires_at - now) / 86400;
                if is_en {
                    format!("{rem_days}d remaining")
                } else {
                    format!("Còn {rem_days} ngày")
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LicenseServerConfig {
    #[serde(default)]
    pub activate_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: i32,
}

fn default_timeout_ms() -> i32 {
    6000
}

#[derive(Debug, Deserialize)]
struct ServerActivateResponse {
    valid: bool,
    #[serde(default = "default_tier")]
    tier: String,
    #[serde(default)]
    expires_at: u64,
    #[serde(default)]
    message: String,
    #[serde(default)]
    offline_token: Option<String>,
}

fn default_tier() -> String {
    "PRO".to_string()
}

pub fn compute_machine_hwid() -> String {
    let guid = reg_get_string(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Cryptography",
        "MachineGuid",
    )
    .unwrap_or_default();
    let serial = get_c_drive_volume_serial();
    let cpu = reg_get_string(
        RegHive::Hklm,
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .unwrap_or_default();
    let product = reg_get_string(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\SystemInformation",
        "SystemProductName",
    )
    .unwrap_or_default();

    let raw = format!(
        "DWHOAQ-HWID-V2|{}|{:08X}|{}|{}",
        guid.trim(),
        serial,
        cpu.trim(),
        product.trim()
    );
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    let digest = hasher.finalize();
    format!(
        "DWQ-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

pub fn sign_offline_token(
    priv_bytes: &[u8; 32],
    hwid: &str,
    tier: &str,
    days_valid: u64,
) -> String {
    let clean_hwid = if hwid.trim().is_empty() { "*" } else { hwid.trim() };
    let clean_tier = if tier.trim().is_empty() { "PRO" } else { tier.trim() };
    let exp = if days_valid == 0 {
        0
    } else {
        unix_now_secs() + days_valid.saturating_mul(86400)
    };
    let payload_str = format!("{}|{}|{}", clean_hwid, clean_tier, exp);
    let signing_key = SigningKey::from_bytes(priv_bytes);
    let sig: Signature = signing_key.sign(payload_str.as_bytes());
    let p_b64 = URL_SAFE_NO_PAD.encode(payload_str.as_bytes());
    let s_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
    format!("DWQ1.{p_b64}.{s_b64}")
}

pub fn verify_offline_token_with_key(
    token: &str,
    machine_hwid: &str,
    pub_bytes: &[u8; 32],
) -> Result<LicensePayload, String> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 || parts[0] != "DWQ1" {
        return Err("Định dạng Offline Key không hợp lệ (phải là DWQ1.xxx.yyy)".into());
    }
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| "Lỗi giải mã dữ liệu Key".to_string())?;
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(parts[2])
        .map_err(|_| "Lỗi giải mã chữ ký Ed25519".to_string())?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "Độ dài chữ ký không hợp lệ".to_string())?;
    let verifying_key = VerifyingKey::from_bytes(pub_bytes)
        .map_err(|_| "Khóa công khai không hợp lệ".to_string())?;
    let signature = Signature::from_bytes(&sig_arr);

    verifying_key
        .verify(&payload_bytes, &signature)
        .map_err(|_| "Chữ ký bản quyền không hợp lệ (Sai Key)".to_string())?;

    let payload_str =
        String::from_utf8(payload_bytes).map_err(|_| "Dữ liệu Key bị hỏng".to_string())?;
    let fields: Vec<&str> = payload_str.split('|').collect();
    if fields.len() != 3 {
        return Err("Cấu trúc payload Key không hợp lệ".into());
    }
    let hwid = fields[0].trim().to_string();
    let tier = fields[1].trim().to_string();
    let expires_at: u64 = fields[2]
        .trim()
        .parse()
        .map_err(|_| "Thời hạn Key không hợp lệ".to_string())?;

    if hwid != "*" && !hwid.eq_ignore_ascii_case(machine_hwid) {
        return Err(format!("Key gắn sai mã máy HWID (yêu cầu {hwid})"));
    }
    if expires_at != 0 && expires_at <= unix_now_secs() {
        return Err("Key bản quyền đã hết hạn sử dụng".into());
    }

    Ok(LicensePayload {
        hwid,
        tier,
        expires_at,
    })
}

pub fn load_server_config() -> LicenseServerConfig {
    let candidates = [
        app_root_dir().join("Dwhoaq_license_server.json"),
        program_data_dir().join("Dwhoaq_license_server.json"),
    ];
    for p in candidates {
        if let Ok(txt) = std::fs::read_to_string(&p) {
            if let Ok(cfg) = serde_json::from_str::<LicenseServerConfig>(&txt) {
                return cfg;
            }
        }
    }
    LicenseServerConfig::default()
}

pub fn license_file_path() -> PathBuf {
    program_data_dir().join("license.dat")
}

pub fn save_activated_license(lic: &ActivatedLicense) -> Result<(), String> {
    let json = serde_json::to_vec(lic).map_err(|e| format!("Serialize error: {e}"))?;
    let protected = dpapi_protect(&json)?;
    std::fs::write(license_file_path(), protected)
        .map_err(|e| format!("Không thể lưu file bản quyền: {e}"))
}

pub fn load_saved_license(machine_hwid: &str) -> Option<ActivatedLicense> {
    let bytes = std::fs::read(license_file_path()).ok()?;
    let plain = dpapi_unprotect(&bytes).ok()?;
    let lic: ActivatedLicense = serde_json::from_slice(&plain).ok()?;
    if lic.is_valid_for(machine_hwid) {
        Some(lic)
    } else {
        None
    }
}

pub fn clear_saved_license() {
    let _ = std::fs::remove_file(license_file_path());
}

pub fn activate_license(
    raw_key: &str,
    machine_hwid: &str,
    hw: &HardwareProfile,
    mode: MachineMode,
) -> Result<ActivatedLicense, String> {
    let key = raw_key.trim();
    if key.is_empty() {
        return Err("Vui lòng nhập License Key.".into());
    }

    // 1. Offline Ed25519 path
    if key.starts_with("DWQ1.") {
        let payload = verify_offline_token_with_key(key, machine_hwid, &EMBEDDED_PUBLIC_KEY)?;
        let lic = ActivatedLicense {
            key: key.to_string(),
            hwid: payload.hwid,
            tier: payload.tier,
            expires_at: payload.expires_at,
            activated_via: "offline_ed25519".to_string(),
            checked_at: unix_now_secs(),
        };
        save_activated_license(&lic)?;
        return Ok(lic);
    }

    // 2. Online HTTP POST JSON API path
    let srv = load_server_config();
    if srv.activate_url.trim().is_empty() {
        return Err(
            "Key không đúng định dạng Offline (DWQ1...) và chưa cấu hình activate_url trong Dwhoaq_license_server.json."
                .into(),
        );
    }

    let req_body = serde_json::json!({
        "app": "Dwhoaq",
        "version": "2.0.0",
        "key": key,
        "hwid": machine_hwid,
        "os": hw.os_caption,
        "cpu": hw.cpu_name,
        "mode": match mode { MachineMode::PcDesktop => "pc", MachineMode::Laptop => "laptop" },
    });
    let (status, resp_str) = http_post_json(
        srv.activate_url.trim(),
        &srv.api_key,
        &req_body.to_string(),
        srv.timeout_ms.clamp(1500, 20000),
    )?;
    if !(200..300).contains(&status) {
        return Err(format!("API Server trả về HTTP {status}: {resp_str}"));
    }
    let parsed: ServerActivateResponse = serde_json::from_str(&resp_str)
        .map_err(|e| format!("Phản hồi JSON từ API không hợp lệ: {e}"))?;
    if !parsed.valid {
        let reason = if parsed.message.is_empty() {
            "Key bị từ chối bởi máy chủ".to_string()
        } else {
            parsed.message
        };
        return Err(reason);
    }

    if let Some(tok) = parsed.offline_token.as_deref() {
        if tok.starts_with("DWQ1.") {
            let payload = verify_offline_token_with_key(tok, machine_hwid, &EMBEDDED_PUBLIC_KEY)?;
            let lic = ActivatedLicense {
                key: tok.to_string(),
                hwid: payload.hwid,
                tier: payload.tier,
                expires_at: payload.expires_at,
                activated_via: "online_api".to_string(),
                checked_at: unix_now_secs(),
            };
            save_activated_license(&lic)?;
            return Ok(lic);
        }
    }

    let lic = ActivatedLicense {
        key: key.to_string(),
        hwid: machine_hwid.to_string(),
        tier: parsed.tier,
        expires_at: parsed.expires_at,
        activated_via: "online_api".to_string(),
        checked_at: unix_now_secs(),
    };
    save_activated_license(&lic)?;
    Ok(lic)
}

pub fn load_private_key_file(path: &Path) -> Result<[u8; 32], String> {
    let txt = std::fs::read_to_string(path)
        .map_err(|e| format!("Không đọc được {}: {e}", path.display()))?;
    let line = txt
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .ok_or_else(|| format!("File khóa trống: {}", path.display()))?;
    let raw = STANDARD
        .decode(line)
        .map_err(|e| format!("Lỗi Base64 trong {}: {e}", path.display()))?;
    raw.try_into()
        .map_err(|_| "Private key phải đúng 32 bytes.".to_string())
}

pub fn generate_private_key_file(path: &Path) -> Result<([u8; 32], [u8; 32]), String> {
    let mut secret = [0u8; 32];
    fill_random_bytes(&mut secret)?;
    let sk = SigningKey::from_bytes(&secret);
    let pk = sk.verifying_key().to_bytes();

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let content = format!(
        "# DWHOAQ SELLER PRIVATE KEY - KEEP CONFIDENTIAL (DO NOT SHIP TO CUSTOMERS)\n{}\n",
        STANDARD.encode(secret)
    );
    std::fs::write(path, content)
        .map_err(|e| format!("Không ghi được {}: {e}", path.display()))?;
    Ok((secret, pk))
}

pub fn public_key_bytes_from_private(priv_bytes: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(priv_bytes).verifying_key().to_bytes()
}

pub fn format_unix_ict(secs: u64) -> String {
    if secs == 0 {
        return "Vĩnh viễn".to_string();
    }
    let local = (secs as i64) + 7 * 3600;
    let days = local.div_euclid(86_400);
    let rem = local.rem_euclid(86_400);
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;

    // Civil date from days since 1970-01-01
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + if mo <= 2 { 1 } else { 0 };
    format!("{yr:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}")
}
