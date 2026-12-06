use serde::Serialize;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;

const GUID_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const GUID_HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const GUID_ULTIMATE_BASE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[derive(Debug, Clone, Serialize)]
pub struct PowerPlanState {
    pub active_mode: String, // "balanced" | "high" | "ultimate" | "custom"
    pub active_name: String,
    pub active_guid: String,
}

pub fn get_active_power_plan() -> PowerPlanState {
    let out = Command::new("powercfg.exe")
        .args(["/GETACTIVESCHEME"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(o) = out {
        let txt = String::from_utf8_lossy(&o.stdout);
        let low = txt.to_lowercase();
        let mode = if low.contains(GUID_BALANCED) || low.contains("equilibrado") || low.contains("balanced") {
            "balanced"
        } else if low.contains("máximo") || low.contains("maximo") || low.contains("ultimate") || low.contains(GUID_ULTIMATE_BASE) {
            "ultimate"
        } else if low.contains(GUID_HIGH_PERF) || low.contains("alto rendimiento") || low.contains("high performance") {
            "high"
        } else {
            "custom"
        };
        let name = txt
            .split('(')
            .nth(1)
            .and_then(|s| s.split(')').next())
            .unwrap_or("Plan Activo")
            .trim()
            .to_string();
        let guid = txt
            .split(':')
            .nth(1)
            .and_then(|s| s.split('(').next())
            .unwrap_or("")
            .trim()
            .to_string();
        return PowerPlanState {
            active_mode: mode.into(),
            active_name: name,
            active_guid: guid,
        };
    }

    PowerPlanState {
        active_mode: "balanced".into(),
        active_name: "Equilibrado".into(),
        active_guid: GUID_BALANCED.into(),
    }
}

pub fn set_power_plan(mode: &str) -> Result<PowerPlanState, String> {
    let target_guid = match mode {
        "balanced" => GUID_BALANCED.to_string(),
        "high" => {
            let _ = Command::new("powercfg.exe")
                .args(["/SETACTIVE", GUID_HIGH_PERF])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
            GUID_HIGH_PERF.to_string()
        }
        "ultimate" => {
            // Buscar si ya existe un esquema Ultimate Performance; si no, duplicarlo
            let list_out = Command::new("powercfg.exe")
                .args(["/LIST"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();

            let mut found_guid = None;
            for line in list_out.lines() {
                let l = line.to_lowercase();
                if l.contains("máximo") || l.contains("maximo") || l.contains("ultimate") {
                    if let Some(rest) = line.split(':').nth(1) {
                        if let Some(g) = rest.split('(').next() {
                            let clean = g.trim();
                            if clean.len() >= 32 {
                                found_guid = Some(clean.to_string());
                                break;
                            }
                        }
                    }
                }
            }
            if let Some(g) = found_guid {
                g
            } else {
                let dup = Command::new("powercfg.exe")
                    .args(["/DUPLICATESCHEME", GUID_ULTIMATE_BASE])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                    .unwrap_or_default();
                dup.split(':')
                    .nth(1)
                    .and_then(|s| s.split('(').next())
                    .map(|s| s.trim().to_string())
                    .filter(|s| s.len() >= 32)
                    .unwrap_or_else(|| GUID_HIGH_PERF.to_string())
            }
        }
        _ => return Err("Plan de energía no soportado.".into()),
    };

    let status = Command::new("powercfg.exe")
        .args(["/SETACTIVE", &target_guid])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("No se pudo cambiar el plan de energía: {}", e))?;

    if !status.success() {
        return Err("Windows rechazó el cambio de plan de energía.".into());
    }
    Ok(get_active_power_plan())
}

#[derive(Debug, Clone, Serialize)]
pub struct ShaderCleanReport {
    pub freed_mb: f64,
    pub files_removed: usize,
    pub folders_cleaned: Vec<String>,
}

fn clean_folder_contents(dir: &Path, freed_bytes: &mut u64, files_removed: &mut usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            clean_folder_contents(&p, freed_bytes, files_removed);
            let _ = fs::remove_dir(&p);
        } else if ft.is_file() {
            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if fs::remove_file(&p).is_ok() {
                *freed_bytes += sz;
                *files_removed += 1;
            }
        }
    }
}

/// #18: Limpia cachés de Shaders universales (AMD, NVIDIA, Intel y DirectX) para eliminar stuttering en cualquier PC.
pub fn clean_amd_shader_cache() -> ShaderCleanReport {
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let targets = [
        ("AMD DxCache", PathBuf::from(&local_app).join(r"AMD\DxCache")),
        ("AMD GLCache", PathBuf::from(&local_app).join(r"AMD\GLCache")),
        ("AMD DxcCache", PathBuf::from(&local_app).join(r"AMD\DxcCache")),
        ("AMD VkCache", PathBuf::from(&local_app).join(r"AMD\VkCache")),
        ("NVIDIA DXCache", PathBuf::from(&local_app).join(r"NVIDIA\DXCache")),
        ("NVIDIA GLCache", PathBuf::from(&local_app).join(r"NVIDIA\GLCache")),
        ("NVIDIA NV_Cache", PathBuf::from(&local_app).join(r"NVIDIA Corporation\NV_Cache")),
        ("Intel ShaderCache", PathBuf::from(&local_app).join(r"Intel\ShaderCache")),
        ("DirectX D3DSCache", PathBuf::from(&local_app).join("D3DSCache")),
    ];

    let mut freed_bytes = 0u64;
    let mut files_removed = 0usize;
    let mut cleaned = Vec::new();

    for (label, path) in targets {
        if path.is_dir() {
            let before = files_removed;
            clean_folder_contents(&path, &mut freed_bytes, &mut files_removed);
            if files_removed > before {
                cleaned.push(label.to_string());
            }
        }
    }

    ShaderCleanReport {
        freed_mb: ((freed_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
        files_removed,
        folders_cleaned: cleaned,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowsHealthReport {
    pub dism_status: String,
    pub dism_healthy: bool,
    pub pending_reboot: bool,
    pub windows_version: String,
    pub uptime_hours: f64,
    pub summary: String,
}

/// Diagnóstico rápido de integridad de Windows (DISM /CheckHealth + reinicio pendiente + uptime).
pub fn run_windows_health_check(deep_repair: bool) -> WindowsHealthReport {
    let dism_arg = if deep_repair { "/RestoreHealth" } else { "/CheckHealth" };
    let dism_out = Command::new("DISM.exe")
        .args(["/Online", "/Cleanup-Image", dism_arg])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let (dism_status, dism_healthy) = match dism_out {
        Ok(o) => {
            let txt = String::from_utf8_lossy(&o.stdout);
            let low = txt.to_lowercase();
            let ok = o.status.success()
                && (low.contains("no component store corruption")
                    || low.contains("no se detect")
                    || low.contains("correctamente")
                    || low.contains("successfully"));
            let snippet = txt
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty() && !l.contains("100.0%"))
                .unwrap_or("DISM completado.")
                .trim()
                .to_string();
            (snippet, ok)
        }
        Err(e) => (format!("Error DISM: {}", e), false),
    };

    // Verificar reinicio pendiente y versión de Windows vía PowerShell rápido
    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
$reboot = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') -or (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired')
$os = Get-CimInstance Win32_OperatingSystem
$up = [math]::Round(((Get-Date) - $os.LastBootUpTime).TotalHours, 1)
"$reboot|$($os.Caption) ($($os.BuildNumber))|$up"
"#;
    let mut pending_reboot = false;
    let mut windows_version = "Windows".to_string();
    let mut uptime_hours = 0.0;

    if let Ok(o) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let parts: Vec<&str> = raw.split('|').collect();
        if parts.len() >= 3 {
            pending_reboot = parts[0].eq_ignore_ascii_case("true");
            windows_version = parts[1].trim().to_string();
            uptime_hours = parts[2].trim().parse::<f64>().unwrap_or(0.0);
        }
    }

    let summary = if dism_healthy && !pending_reboot {
        format!("✅ Imagen de Windows íntegra · Sin reinicios pendientes · Uptime: {:.1}h.", uptime_hours)
    } else if !dism_healthy {
        "⚠️ Se detectaron inconsistencias en la imagen de Windows. Puedes ejecutar Reparación DISM.".into()
    } else {
        format!("🟡 Windows íntegro pero hay un reinicio pendiente por actualizaciones (Uptime: {:.1}h).", uptime_hours)
    };

    WindowsHealthReport {
        dism_status,
        dism_healthy,
        pending_reboot,
        windows_version,
        uptime_hours,
        summary,
    }
}

/// Configura o elimina el auto-arranque elevado de VALKYRIE con Windows (Tarea Programada RunLevel Highest).
pub fn set_autostart_enabled(enable: bool) -> Result<String, String> {
    let work_dir = crate::profiles::StudioSettings::app_root_dir().to_string_lossy().to_string();
    let exe_path = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| format!("{}\\valkyrie_studio.exe", work_dir));

    let ps = if enable {
        format!(
            "$act = New-ScheduledTaskAction -Execute '{}' -WorkingDirectory '{}'; $trg = New-ScheduledTaskTrigger -AtLogOn; $pr = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Highest; $set = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0; Register-ScheduledTask -TaskName 'VALKYRIE_PC_Doctor_Studio' -Action $act -Trigger $trg -Principal $pr -Settings $set -Force | Out-Null",
            exe_path.replace('\'', "''"),
            work_dir.replace('\'', "''")
        )
    } else {
        "Unregister-ScheduledTask -TaskName 'VALKYRIE_PC_Doctor_Studio' -Confirm:$false -ErrorAction SilentlyContinue".into()
    };

    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;

    if out.status.success() {
        Ok(if enable {
            "VALKYRIE configurado para iniciar con Windows (como Administrador, sin UAC).".into()
        } else {
            "Inicio automático con Windows desactivado.".into()
        })
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            "No se pudo actualizar la tarea de inicio automático.".into()
        } else {
            err
        })
    }
}

/// Envía una alerta proactiva puntual a Telegram a través de JARVIS (core/jarvis_bridge.py).
pub fn send_proactive_telegram_alert(title: &str, details: &str) -> Result<String, String> {
    let py = r"P:\Analizador de pc\.venv\Scripts\python.exe";
    let safe_title = title.replace('\'', "").replace('"', "");
    let safe_body = details.replace('\\', "/").replace('\'', "");
    let code = format!(
        "import sys; sys.path.insert(0, r'P:\\Analizador de pc'); from core.jarvis_bridge import JarvisBridge; ok = JarvisBridge().push_alert_via_ssh('valkyrie_alert', '{}', '''{}'''); print('OK' if ok else 'ERR')",
        safe_title, safe_body
    );
    let out = Command::new(py)
        .args(["-c", &code])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if txt.starts_with("OK") {
        Ok("Alerta enviada a tu Telegram vía JARVIS.".into())
    } else {
        Err(format!("No se pudo enviar alerta a Telegram ({}).", txt))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UniversalHardwareProfile {
    pub pc_name: String,
    pub os_caption: String,
    pub cpu_name: String,
    pub cpu_threads: usize,
    pub ram_total_gb: f64,
    pub gpus: Vec<String>,
    pub is_laptop: bool,
    pub app_version: String,
}

/// Detecta hardware de cualquier PC Windows (AMD, NVIDIA, Intel, escritorio o laptop) para el Asistente Inicial.
pub fn detect_universal_hardware_profile() -> UniversalHardwareProfile {
    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1)
$os = (Get-CimInstance Win32_OperatingSystem | Select-Object -First 1)
$gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object { [string]$_.Name } | Where-Object { $_ })
$bat = @(Get-CimInstance Win32_Battery)
[PSCustomObject]@{
  pc = $env:COMPUTERNAME
  os = [string]$os.Caption
  cpu = [string]$cpu.Name
  threads = [int]$cpu.NumberOfLogicalProcessors
  ram_gb = [math]::Round(($os.TotalVisibleMemorySize / 1MB), 1)
  gpus = $gpus
  laptop = ($bat.Count -gt 0)
} | ConvertTo-Json -Compress
"#;
    let mut prof = UniversalHardwareProfile {
        pc_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC-Windows".into()),
        os_caption: "Windows".into(),
        cpu_name: "Procesador Windows".into(),
        cpu_threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8),
        ram_total_gb: 16.0,
        gpus: vec![],
        is_laptop: false,
        app_version: "8.0.0-FaseA".into(),
    };

    if let Ok(o) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(s) = v.get("pc").and_then(|x| x.as_str()) { prof.pc_name = s.into(); }
            if let Some(s) = v.get("os").and_then(|x| x.as_str()) { prof.os_caption = s.trim().into(); }
            if let Some(s) = v.get("cpu").and_then(|x| x.as_str()) { prof.cpu_name = s.trim().into(); }
            if let Some(n) = v.get("threads").and_then(|x| x.as_u64()) { prof.cpu_threads = n as usize; }
            if let Some(r) = v.get("ram_gb").and_then(|x| x.as_f64()) { prof.ram_total_gb = r; }
            if let Some(b) = v.get("laptop").and_then(|x| x.as_bool()) { prof.is_laptop = b; }
            if let Some(arr) = v.get("gpus").and_then(|x| x.as_array()) {
                prof.gpus = arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
            }
        }
    }
    prof
}

/// Envía una notificación nativa silenciosa al Centro de Notificaciones de Windows.
pub fn send_windows_toast(title: &str, body: &str) {
    let t = title.replace('\'', "").replace('"', "");
    let b = body.replace('\'', "").replace('"', "");
    let ps = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.Icon]::ExtractAssociatedIcon((Get-Process -Id $PID).Path); $n.BalloonTipTitle = '{}'; $n.BalloonTipText = '{}'; $n.Visible = $true; $n.ShowBalloonTip(3500); Start-Sleep -Milliseconds 3800; $n.Dispose()",
        t, b
    );
    std::thread::spawn(move || {
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}
