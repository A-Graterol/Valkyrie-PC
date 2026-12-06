use serde::{Deserialize, Serialize};
use std::fs;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
    fn SetPriorityClass(hProcess: isize, dwPriorityClass: u32) -> i32;
    fn CloseHandle(hObject: isize) -> i32;
}

const PROCESS_SET_INFORMATION: u32 = 0x0200;
const HIGH_PRIORITY_CLASS: u32 = 0x00000080;
const NORMAL_PRIORITY_CLASS: u32 = 0x00000020;

/// #13: Asigna prioridad Alta o Normal a cualquier proceso por PID usando Win32 nativo.
pub fn set_process_high_priority(pid: u32, high: bool) -> Result<String, String> {
    if pid <= 4 {
        return Err("No se puede cambiar la prioridad de procesos del kernel.".into());
    }
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h == 0 {
            return Err("No se pudo abrir el proceso para cambiar prioridad.".into());
        }
        let cls = if high { HIGH_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS };
        let ok = SetPriorityClass(h, cls) != 0;
        CloseHandle(h);
        if ok {
            Ok(format!(
                "Prioridad de proceso #{} cambiada a {}.",
                pid,
                if high { "ALTA (Gaming)" } else { "Normal" }
            ))
        } else {
            Err("Windows rechazó el cambio de prioridad.".into())
        }
    }
}

/// #11: Telemetría NVIDIA NVML vía nvidia-smi (para que Valkyrie-PC funcione en PCs con GPU NVIDIA además de AMD/Intel).
#[derive(Debug, Clone, Serialize, Default)]
pub struct NvidiaProbe {
    pub detected: bool,
    pub name: String,
    pub temp_c: Option<f32>,
    pub fan_pct: Option<i32>,
    pub load_pct: f32,
    pub vram_used_mb: f64,
    pub vram_total_mb: f64,
    pub power_w: Option<f32>,
}

pub fn probe_nvidia_smi() -> NvidiaProbe {
    let out = Command::new("nvidia-smi.exe")
        .args([
            "--query-gpu=name,temperature.gpu,fan.speed,utilization.gpu,memory.used,memory.total,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(o) = out {
        if o.status.success() {
            let line = String::from_utf8_lossy(&o.stdout);
            if let Some(first) = line.lines().next() {
                let p: Vec<&str> = first.split(',').map(|s| s.trim()).collect();
                if p.len() >= 7 {
                    return NvidiaProbe {
                        detected: true,
                        name: p[0].to_string(),
                        temp_c: p[1].parse::<f32>().ok(),
                        fan_pct: p[2].parse::<i32>().ok(),
                        load_pct: p[3].parse::<f32>().unwrap_or(0.0),
                        vram_used_mb: p[4].parse::<f64>().unwrap_or(0.0),
                        vram_total_mb: p[5].parse::<f64>().unwrap_or(0.0),
                        power_w: p[6].parse::<f32>().ok(),
                    };
                }
            }
        }
    }
    NvidiaProbe::default()
}

/// #14 & #20: Diagnóstico de Monitores (Hz actuales vs máximos) y Salud de Batería (Laptops).
#[derive(Debug, Clone, Serialize, Default)]
pub struct MonitorInfo {
    pub name: String,
    pub resolution: String,
    pub current_hz: u32,
    pub max_hz: u32,
    pub hz_warning: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct BatteryInfo {
    pub is_laptop: bool,
    pub charge_pct: Option<u32>,
    pub charging: bool,
    pub health_pct: Option<u32>,
    pub status_text: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct HardwareExtras {
    pub monitors: Vec<MonitorInfo>,
    pub battery: BatteryInfo,
    pub nvidia: NvidiaProbe,
}

pub fn probe_hardware_extras() -> HardwareExtras {
    let nvidia = probe_nvidia_smi();

    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$mons = @()
Get-CimInstance Win32_VideoController | Where-Object { $_.CurrentHorizontalResolution -gt 0 } | ForEach-Object {
  $cur = [int]$_.CurrentRefreshRate
  $max = if ($_.MaxRefreshRate -and $_.MaxRefreshRate -ge $cur) { [int]$_.MaxRefreshRate } else { $cur }
  $mons += [PSCustomObject]@{
    name = [string]$_.Name
    res = "$($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution)"
    cur_hz = $cur
    max_hz = $max
  }
}
$bat = Get-CimInstance Win32_Battery | Select-Object -First 1
$isLap = ($null -ne $bat)
$chgPct = if ($isLap) { [int]$bat.EstimatedChargeRemaining } else { $null }
$charging = if ($isLap) { $bat.BatteryStatus -eq 2 } else { $false }
$health = $null
if ($isLap) {
  $des = (Get-CimInstance -Namespace root/wmi -ClassName BatteryStaticData | Select-Object -First 1).DesignedCapacity
  $full = (Get-CimInstance -Namespace root/wmi -ClassName BatteryFullChargedCapacity | Select-Object -First 1).FullChargedCapacity
  if ($des -gt 0 -and $full -gt 0) { $health = [math]::Min(100, [math]::Round(($full / $des) * 100)) }
}
[PSCustomObject]@{
  monitors = @($mons)
  is_laptop = $isLap
  charge_pct = $chgPct
  charging = $charging
  health_pct = $health
} | ConvertTo-Json -Depth 4 -Compress
"#;

    let mut monitors = Vec::new();
    let mut battery = BatteryInfo {
        is_laptop: false,
        charge_pct: None,
        charging: false,
        health_pct: None,
        status_text: "PC de Escritorio (AC Directo)".into(),
    };

    if let Ok(o) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(arr) = v.get("monitors").and_then(|x| x.as_array()) {
                for m in arr {
                    let cur = m.get("cur_hz").and_then(|x| x.as_u64()).unwrap_or(60) as u32;
                    let max = m.get("max_hz").and_then(|x| x.as_u64()).unwrap_or(cur as u64) as u32;
                    monitors.push(MonitorInfo {
                        name: m.get("name").and_then(|x| x.as_str()).unwrap_or("Monitor").to_string(),
                        resolution: m.get("res").and_then(|x| x.as_str()).unwrap_or("1920x1080").to_string(),
                        current_hz: cur,
                        max_hz: max,
                        hz_warning: max > cur && cur <= 60,
                    });
                }
            }
            if v.get("is_laptop").and_then(|x| x.as_bool()).unwrap_or(false) {
                let cp = v.get("charge_pct").and_then(|x| x.as_u64()).map(|x| x as u32);
                let chg = v.get("charging").and_then(|x| x.as_bool()).unwrap_or(false);
                let hp = v.get("health_pct").and_then(|x| x.as_u64()).map(|x| x as u32);
                battery = BatteryInfo {
                    is_laptop: true,
                    charge_pct: cp,
                    charging: chg,
                    health_pct: hp,
                    status_text: format!(
                        "Laptop: {}% ({}){}",
                        cp.unwrap_or(0),
                        if chg { "Cargando" } else { "En batería" },
                        hp.map(|h| format!(" · Salud {}%", h)).unwrap_or_default()
                    ),
                };
            }
        }
    }

    HardwareExtras {
        monitors,
        battery,
        nvidia,
    }
}

/// #22: Diagnóstico en vivo de Cuello de Botella (CPU / GPU / VRAM / RAM).
pub fn compute_bottleneck_verdict(cpu_pct: f32, ram_pct: f32, gpu_pct: f32, vram_pct: f32) -> (String, String) {
    if vram_pct >= 90.0 {
        ("VRAM".into(), "🟥 Cuello de Botella: VRAM llena (baja texturas)".into())
    } else if ram_pct >= 88.0 {
        ("RAM".into(), "💾 Cuello de Botella: RAM saturada (libera RAM)".into())
    } else if cpu_pct >= 88.0 && gpu_pct < 70.0 {
        ("CPU".into(), "⚙️ Cuello de Botella: CPU limitando FPS".into())
    } else if gpu_pct >= 90.0 && cpu_pct < 80.0 {
        ("GPU".into(), "🎮 Límite: GPU al máximo (óptimo en gaming)".into())
    } else {
        ("OK".into(), "✅ Hardware balanceado (sin cuello de botella)".into())
    }
}

/// #16: Historial de Sesiones Gaming (Game Tracker).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSessionRecord {
    pub game: String,
    pub started_at: String,
    pub duration_min: f64,
    pub max_gpu_c: f32,
    pub max_ram_pct: f32,
    pub max_ping_ms: f32,
}

fn sessions_file() -> std::path::PathBuf {
    crate::profiles::StudioSettings::data_dir().join("game_sessions.json")
}

pub fn load_game_sessions() -> Vec<GameSessionRecord> {
    if let Ok(raw) = fs::read_to_string(sessions_file()) {
        if let Ok(list) = serde_json::from_str::<Vec<GameSessionRecord>>(&raw) {
            return list;
        }
    }
    Vec::new()
}

pub fn append_game_session(rec: GameSessionRecord) {
    let mut list = load_game_sessions();
    list.insert(0, rec);
    list.truncate(40);
    let path = sessions_file();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&list) {
        let _ = fs::write(&path, json);
    }
}
