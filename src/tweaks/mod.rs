// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\tweaks\mod.rs
// Deep optimization facade for Dwhoaq (PC Desktop / Laptop, multi-vendor hardware, custom games).

pub mod apply;
pub mod catalog;
pub mod probe;
pub mod revert;

use crate::hardware::detect_hardware_profile;
use crate::model::{
    ActionOutcome, AppConfig, CustomGameEntry, HardwareProfile, MachineMode, TweakId, TweakSpec,
    TweakStatus,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct TweakEngine {
    root_dir: PathBuf,
    backup_dir: PathBuf,
    specs: Vec<TweakSpec>,
    pub hardware: HardwareProfile,
}

impl TweakEngine {
    pub fn new(root_dir: PathBuf) -> Self {
        let backup_dir = root_dir.join("backup");
        Self {
            root_dir,
            backup_dir,
            specs: catalog::all_specs(),
            hardware: detect_hardware_profile(),
        }
    }

    pub fn specs(&self) -> &[TweakSpec] {
        &self.specs
    }

    pub fn backup_dir(&self) -> &PathBuf {
        &self.backup_dir
    }

    pub fn config_path(&self) -> PathBuf {
        self.root_dir.join("dwhoaq_config.json")
    }

    pub fn load_config(&self) -> AppConfig {
        if let Ok(raw) = std::fs::read_to_string(self.config_path()) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
                return cfg;
            }
        }
        AppConfig::default()
    }

    pub fn save_config(&self, cfg: &AppConfig) {
        if let Ok(json) = serde_json::to_string_pretty(cfg) {
            let _ = std::fs::write(self.config_path(), json);
        }
    }

    pub fn probe_all(&self, mode: MachineMode) -> BTreeMap<TweakId, TweakStatus> {
        probe::probe_all(&self.hardware, mode)
    }

    pub fn apply_list<F>(
        &self,
        ids: &[TweakId],
        mode: MachineMode,
        custom_games: &[CustomGameEntry],
        create_restore_point: bool,
        mut log: F,
    ) -> ActionOutcome
    where
        F: FnMut(bool, String),
    {
        if create_restore_point && !self.backup_dir.join("original_power_scheme.pow").exists() {
            log(false, "Đang tạo System Restore Point & sao lưu cấu hình gốc của máy...".into());
            match apply::create_windows_restore_point("Dwhoaq Pre-Optimize Backup") {
                Ok(msg) => log(false, msg),
                Err(e) => log(true, e),
            }
        }

        if let Err(e) = apply::backup_once(&self.backup_dir) {
            log(true, e);
        }

        let mut applied_count = 0usize;
        let mut failed_count = 0usize;
        let mut needs_reboot = false;

        for &id in ids {
            let spec = self.specs.iter().find(|s| s.id == id);
            match apply::apply_tweak(id, &self.backup_dir, &self.hardware, mode, custom_games) {
                Ok(msg) => {
                    applied_count += 1;
                    if spec.is_some_and(|s| s.needs_reboot) {
                        needs_reboot = true;
                    }
                    log(false, format!("[OK] {}: {msg}", spec.map_or("", |s| s.title_vi)));
                }
                Err(err) => {
                    failed_count += 1;
                    log(true, format!("[ERR] {}: {err}", spec.map_or("", |s| s.title_vi)));
                }
            }
        }

        let summary = format!(
            "Hoàn tất {applied_count} mục, {failed_count} lỗi{}",
            if needs_reboot {
                " (Cần Restart để áp dụng đủ các thay đổi nhân)"
            } else {
                ""
            }
        );
        ActionOutcome {
            ok: failed_count == 0,
            applied_count,
            failed_count,
            needs_reboot,
            summary,
        }
    }

    pub fn revert_all<F>(&self, custom_games: &[CustomGameEntry], mut log: F) -> ActionOutcome
    where
        F: FnMut(bool, String),
    {
        match revert::revert_all(&self.backup_dir, &self.hardware, custom_games, &mut log) {
            Ok(()) => ActionOutcome {
                ok: true,
                applied_count: 1,
                failed_count: 0,
                needs_reboot: true,
                summary: "Đã khôi phục mặc định hệ thống — Khuyến nghị Restart Windows.".into(),
            },
            Err(e) => ActionOutcome {
                ok: false,
                applied_count: 0,
                failed_count: 1,
                needs_reboot: false,
                summary: format!("Lỗi khôi phục: {e}"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{recommended_pagefile_mb, svchost_threshold_kb};
    use crate::i18n::Lang;
    use crate::license::{sign_offline_token, verify_offline_token_with_key};
    use crate::model::{CustomGameEntry, GroupId};
    use ed25519_dalek::SigningKey;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_covers_all_unique_ids() {
        let specs = catalog::all_specs();
        let mut seen = BTreeSet::new();
        for s in &specs {
            assert!(seen.insert(s.id), "Duplicate TweakId: {:?}", s.id);
            assert!(s.group != GroupId::GameBooster);
        }
        assert_eq!(specs.len(), 40);
        let safe_set = AppConfig::safe_default_set();
        assert_eq!(safe_set.len(), 35);
        for s in &specs {
            if s.safety == crate::model::TweakSafety::Aggressive {
                assert!(!safe_set.contains(&s.id), "Aggressive tweak in safe_default_set: {:?}", s.id);
            } else {
                assert!(safe_set.contains(&s.id), "Safe tweak missing from safe_default_set: {:?}", s.id);
            }
        }
    }

    #[test]
    fn live_probe_all_40_tweaks_succeeds_without_panic() {
        let eng = TweakEngine::new(std::env::temp_dir().join("dwhoaq_probe_test"));
        let res = eng.probe_all(MachineMode::Laptop);
        assert_eq!(res.len(), 40);
    }

    #[test]
    fn ed25519_license_sign_verify_and_hwid_enforcement() {
        let sk_bytes = [7u8; 32];
        let sk = SigningKey::from_bytes(&sk_bytes);
        let pk_bytes = sk.verifying_key().to_bytes();

        let hwid = "DWQ-1122-3344-5566-7788";
        let token = sign_offline_token(&sk_bytes, hwid, "PRO", 30);
        let parsed = verify_offline_token_with_key(&token, hwid, &pk_bytes).expect("valid token");
        assert_eq!(parsed.tier, "PRO");
        assert!(parsed.expires_at > 0);

        // Wrong HWID must fail
        assert!(verify_offline_token_with_key(&token, "DWQ-AAAA-BBBB-CCCC-DDDD", &pk_bytes).is_err());

        // Tampered signature must fail
        let mut bad = token.clone();
        bad.pop();
        bad.push(if token.ends_with('A') { 'B' } else { 'A' });
        assert!(verify_offline_token_with_key(&bad, hwid, &pk_bytes).is_err());
    }

    #[test]
    fn hardware_scaling_adapts_for_8_16_32_gb() {
        let mut hw = HardwareProfile::default();
        hw.total_ram_mb = 8192;
        assert_eq!(svchost_threshold_kb(&hw), 8_388_608);
        assert_eq!(recommended_pagefile_mb(&hw), (8192, 12288));

        hw.total_ram_mb = 16384;
        assert_eq!(svchost_threshold_kb(&hw), 16_777_216);
        assert_eq!(recommended_pagefile_mb(&hw), (4096, 8192));

        hw.total_ram_mb = 32768;
        assert_eq!(svchost_threshold_kb(&hw), 33_554_432);
        assert_eq!(recommended_pagefile_mb(&hw), (2048, 4096));
    }

    #[test]
    fn config_roundtrip_persists_mode_lang_and_games() {
        let dir = std::env::temp_dir().join("dwhoaq_test_cfg");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let eng = TweakEngine::new(dir.clone());
        let mut cfg = AppConfig::default();
        cfg.lang = Lang::En;
        cfg.mode = Some(MachineMode::Laptop);
        cfg.custom_games.push(CustomGameEntry {
            name: "cs2".into(),
            exe_path: r"C:\Games\cs2.exe".into(),
            high_gpu: true,
            high_cpu_priority: true,
            disable_power_throttling: true,
            disable_fso_dpi: true,
            pin_pcores_on_launch: false,
        });
        eng.save_config(&cfg);
        let reloaded = eng.load_config();
        assert_eq!(reloaded.lang, Lang::En);
        assert_eq!(reloaded.mode, Some(MachineMode::Laptop));
        assert_eq!(reloaded.custom_games.len(), 1);
        assert_eq!(reloaded.custom_games[0].name, "cs2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
