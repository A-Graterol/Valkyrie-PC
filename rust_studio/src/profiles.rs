use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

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
            if let Ok(cfg) = serde_json::from_str::<StudioSettings>(&raw) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::config_file(), raw);
        }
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
