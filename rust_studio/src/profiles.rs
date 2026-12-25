use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

// ============================================================================
// WIN32 DPAPI: CIFRADO EN REPOSO VINCULADO AL USUARIO WINDOWS ACTUAL
// ============================================================================
#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x01;
const CRYPTPROTECT_LOCAL_MACHINE: u32 = 0x04;

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).ok()?;
        let val = u8::from_str_radix(pair, 16).ok()?;
        out.push(val);
    }
    Some(out)
}

pub fn dpapi_encrypt_string(plain: &str) -> String {
    let trimmed = plain.trim();
    if trimmed.is_empty() || trimmed.starts_with("dpapi:") {
        return trimmed.to_string();
    }
    let mut input = trimmed.as_bytes().to_vec();
    let in_blob = DataBlob {
        cb_data: input.len() as u32,
        pb_data: input.as_mut_ptr(),
    };
    let empty_descr: [u16; 1] = [0];
    for flags in [
        CRYPTPROTECT_UI_FORBIDDEN,
        CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE,
    ] {
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        unsafe {
            let ok = CryptProtectData(
                &in_blob,
                empty_descr.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                flags,
                &mut out_blob,
            );
            if ok != 0 && !out_blob.pb_data.is_null() && out_blob.cb_data > 0 {
                let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
                let encoded = format!("dpapi:{}", hex_encode(slice));
                LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
                return encoded;
            }
        }
    }
    trimmed.to_string()
}

pub fn dpapi_decrypt_string(stored: &str) -> String {
    let trimmed = stored.trim();
    let Some(hex_part) = trimmed.strip_prefix("dpapi:") else {
        return trimmed.to_string();
    };
    let Some(mut cipher) = hex_decode(hex_part) else {
        return String::new();
    };
    if cipher.is_empty() {
        return String::new();
    }
    let in_blob = DataBlob {
        cb_data: cipher.len() as u32,
        pb_data: cipher.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    unsafe {
        let ok = CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        );
        if ok != 0 && !out_blob.pb_data.is_null() && out_blob.cb_data > 0 {
            let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
            let plain = String::from_utf8_lossy(slice).to_string();
            LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
            return plain;
        }
    }
    String::new()
}

fn d_true() -> bool {
    true
}
fn d_opacity() -> u8 {
    82
}
fn d_gpu_alert() -> f32 {
    82.0
}
fn d_disk_alert() -> f32 {
    20.0
}

fn d_share() -> String {
    "A:".into()
}
fn d_surface() -> String {
    "obsidian".into()
}
fn d_lang() -> String {
    "es".into()
}
fn d_hud_layout() -> String {
    "horizontal".into()
}
fn d_hud_metrics() -> Vec<String> {
    vec!["cpu".into(), "ram".into(), "gpu".into(), "ping".into()]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoMaintenanceConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "d_true")]
    pub clean_caches_weekly: bool,
    #[serde(default = "d_true")]
    pub backup_saves_weekly: bool,
    #[serde(default = "d_share")]
    pub backup_share: String,
    #[serde(default)]
    pub last_run_epoch: u64,
}

impl Default for AutoMaintenanceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            clean_caches_weekly: true,
            backup_saves_weekly: true,
            backup_share: "A:".into(),
            last_run_epoch: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramAlertConfig {
    #[serde(default = "d_true")]
    pub enabled: bool,
    #[serde(default = "d_gpu_alert")]
    pub gpu_temp_c: f32,
    #[serde(default = "d_disk_alert")]
    pub disk_c_min_gb: f32,
    #[serde(default = "d_true")]
    pub crash_alerts: bool,
}

impl Default for TelegramAlertConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            gpu_temp_c: 82.0,
            disk_c_min_gb: 20.0,
            crash_alerts: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameBoostProfile {
    pub enabled: bool,
    pub watched_executables: Vec<String>,
    pub close_discord: bool,
    pub close_overwolf: bool,
    pub close_onedrive: bool,
    pub close_updaters: bool,
    pub auto_trim_ram: bool,
    pub auto_bind_rx570: bool,
    #[serde(default = "d_true")]
    pub auto_high_perf_on_game: bool,
    #[serde(default = "d_true")]
    pub auto_hud_on_game: bool,
}

impl Default for GameBoostProfile {
    fn default() -> Self {
        Self {
            enabled: true,
            watched_executables: vec![
                "bf6.exe".into(),
                "battlefield6.exe".into(),
                "forhonor.exe".into(),
                "borderlands3.exe".into(),
                "warframe.x64.exe".into(),
                "league of legends.exe".into(),
                "valorant-win64-shipping.exe".into(),
                "fc27.exe".into(),
                "duneawakening.exe".into(),
            ],
            close_discord: false,
            close_overwolf: true,
            close_onedrive: true,
            close_updaters: true,
            auto_trim_ram: true,
            auto_bind_rx570: true,
            auto_high_perf_on_game: true,
            auto_hud_on_game: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    #[serde(default = "d_ai_provider")]
    pub provider: String, // "auto" | "ollama" | "gemini" | "openai" | "local"
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "d_ai_endpoint")]
    pub endpoint: String,
    #[serde(default = "d_ai_model")]
    pub model: String,
}

fn d_ai_provider() -> String { "auto".into() }
fn d_ai_endpoint() -> String { "http://127.0.0.1:11434".into() }
fn d_ai_model() -> String { "gemini-2.5-flash".into() }
fn d_update_feed() -> String { "https://api.github.com/repos/A-Graterol/Valkyrie-PC/releases/latest".into() }

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: d_ai_provider(),
            api_key: String::new(),
            endpoint: d_ai_endpoint(),
            model: d_ai_model(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioSettings {
    pub theme: String,        // "cyan" | "crimson" | "emerald" | "amber" | "violet" | "custom"
    pub custom_hex: String,   // ej: "#00e5ff"
    #[serde(default = "d_surface")]
    pub surface_mode: String, // "obsidian" | "amoled" | "cybergrid" | "matte" | "light"
    #[serde(default = "d_lang")]
    pub lang: String,         // "es" | "en" | "pt"
    pub poll_ms: u64,         // 400 | 1200 | 2500
    pub ui_scale: f32,        // 0.92 | 1.0 | 1.08
    pub cpu_warn_pct: f32,
    pub ram_warn_pct: f32,
    pub disk_c_warn_gb: f32,
    #[serde(default = "d_opacity")]
    pub mini_hud_opacity: u8, // 45 .. 100 (%)
    #[serde(default = "d_hud_layout")]
    pub mini_hud_layout: String, // "horizontal" | "vertical"
    #[serde(default = "d_hud_metrics")]
    pub mini_hud_metrics: Vec<String>,
    #[serde(default)]
    pub mini_hud_click_through: bool,
    #[serde(default = "d_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "d_true")]
    pub native_notifications: bool,
    #[serde(default)]
    pub onboarding_done: bool,
    #[serde(default)]
    pub launch_on_startup: bool,
    #[serde(default)]
    pub telegram_alerts: TelegramAlertConfig,
    #[serde(default)]
    pub auto_maint: AutoMaintenanceConfig,
    #[serde(default)]
    pub ai: AiConfig,
    #[serde(default = "d_update_feed")]
    pub update_feed_url: String,
    pub game_boost: GameBoostProfile,
    pub whitelisted_paths: HashSet<String>,
}

impl Default for StudioSettings {
    fn default() -> Self {
        Self {
            theme: "cyan".into(),
            custom_hex: "#00e5ff".into(),
            surface_mode: "obsidian".into(),
            lang: "es".into(),
            poll_ms: 1200,
            ui_scale: 1.0,
            cpu_warn_pct: 82.0,
            ram_warn_pct: 84.0,
            disk_c_warn_gb: 45.0,
            mini_hud_opacity: 82,
            mini_hud_layout: "horizontal".into(),
            mini_hud_metrics: d_hud_metrics(),
            mini_hud_click_through: false,
            minimize_to_tray: true,
            native_notifications: true,
            onboarding_done: false,
            launch_on_startup: false,
            telegram_alerts: TelegramAlertConfig::default(),
            auto_maint: AutoMaintenanceConfig::default(),
            ai: AiConfig::default(),
            update_feed_url: d_update_feed(),
            game_boost: GameBoostProfile::default(),
            whitelisted_paths: HashSet::new(),
        }
    }
}

impl StudioSettings {
    /// Carpeta raíz donde reside el ejecutable (funciona en modo portable o Program Files en cualquier PC).
    pub fn app_root_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn ui_dir() -> PathBuf {
        let local_ui = Self::app_root_dir().join("ui");
        if local_ui.is_dir() {
            return local_ui;
        }
        // Fallback para desarrollo (cargo run desde rust_studio/target/...)
        let dev_ui = PathBuf::from(r"P:\Analizador de pc\ui");
        if dev_ui.is_dir() {
            return dev_ui;
        }
        local_ui
    }

    pub fn data_dir() -> PathBuf {
        let portable = Self::app_root_dir().join("data");
        if (portable.exists() || fs::create_dir_all(&portable).is_ok())
            && fs::write(portable.join(".vk_write_test"), b"ok").is_ok()
        {
            let _ = fs::remove_file(portable.join(".vk_write_test"));
            return portable;
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let appdata = PathBuf::from(local_app).join("Valkyrie-PC").join("data");
            if appdata.exists() || fs::create_dir_all(&appdata).is_ok() {
                return appdata;
            }
        }
        std::env::temp_dir().join("Valkyrie-PC")
    }

    pub fn config_file() -> PathBuf {
        Self::data_dir().join("studio_settings_v4.json")
    }

    pub fn load() -> Self {
        let p = Self::config_file();
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(mut cfg) = serde_json::from_str::<StudioSettings>(&raw) {
                let needs_migration = !cfg.ai.api_key.trim().is_empty()
                    && !cfg.ai.api_key.trim().starts_with("dpapi:");
                if cfg.ai.api_key.trim().starts_with("dpapi:") {
                    cfg.ai.api_key = dpapi_decrypt_string(&cfg.ai.api_key);
                }
                if needs_migration {
                    cfg.save();
                }
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let mut to_disk = self.clone();
        if !to_disk.ai.api_key.trim().is_empty() {
            to_disk.ai.api_key = dpapi_encrypt_string(&to_disk.ai.api_key);
        }
        if let Ok(raw) = serde_json::to_string_pretty(&to_disk) {
            let _ = fs::write(Self::config_file(), raw);
        }
    }

    /// Devuelve una copia segura para enviar a la UI con `ai.api_key` cifrada con DPAPI.
    pub fn for_ui_response(&self) -> Self {
        let mut copy = self.clone();
        if !copy.ai.api_key.trim().is_empty() {
            copy.ai.api_key = dpapi_encrypt_string(&copy.ai.api_key);
        }
        copy
    }

    pub fn normalize_path_key(p: &str) -> String {
        p.trim().trim_end_matches('\\').to_lowercase()
    }

    pub fn toggle_whitelist(&mut self, p: &str) -> bool {
        let key = Self::normalize_path_key(p);
        let added = if self.whitelisted_paths.contains(&key) {
            self.whitelisted_paths.remove(&key);
            false
        } else {
            self.whitelisted_paths.insert(key);
            true
        };
        self.save();
        added
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dpapi_round_trip_and_prefix() {
        let secret = "AIzaSyTest-Valkyrie-DPAPI-10.5";
        let encrypted = dpapi_encrypt_string(secret);
        assert!(encrypted.starts_with("dpapi:"), "Debe tener prefijo dpapi:");
        assert_ne!(encrypted, secret);
        // Idempotente si ya empieza con dpapi:
        assert_eq!(dpapi_encrypt_string(&encrypted), encrypted);
        let decrypted = dpapi_decrypt_string(&encrypted);
        assert_eq!(decrypted, secret);
        // Texto vacío permanece vacío
        assert_eq!(dpapi_encrypt_string(""), "");
    }
}
