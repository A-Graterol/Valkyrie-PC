use rayon::prelude::*;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

// ============================================================================
// 1. OPTIMIZADOR DE WINDOWS 10/11 GAMING (6 TWEAKS 100% REVERSIBLES)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct GamingTweakItem {
    pub key: String,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub needs_reboot: bool,
}

pub fn get_gaming_tweaks_state() -> Vec<GamingTweakItem> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    // 1. Game Mode
    let game_mode = hkcu
        .open_subkey(r"Software\Microsoft\GameBar")
        .and_then(|k| k.get_value::<u32, _>("AutoGameModeEnabled"))
        .unwrap_or(1)
        == 1;

    // 2. Desactivar Xbox Game Bar / DVR
    let dvr_off = hkcu
        .open_subkey(r"System\GameConfigStore")
        .and_then(|k| k.get_value::<u32, _>("GameDVR_Enabled"))
        .unwrap_or(1)
        == 0;

    // 3. HAGS (Hardware-Accelerated GPU Scheduling)
    let hags_on = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers")
        .and_then(|k| k.get_value::<u32, _>("HwSchMode"))
        .unwrap_or(1)
        == 2;

    // 4. Raw Mouse (Sin aceleración de puntero)
    let raw_mouse = hkcu
        .open_subkey(r"Control Panel\Mouse")
        .and_then(|k| k.get_value::<String, _>("MouseSpeed"))
        .map(|s| s.trim() == "0")
        .unwrap_or(false);

    // 5. Nagle's Algorithm OFF (TCPNoDelay para menor ping)
    let mut tcp_nodelay = false;
    if let Ok(ifaces) = hklm.open_subkey(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces") {
        for sub in ifaces.enum_keys().flatten() {
            if let Ok(sk) = ifaces.open_subkey(&sub) {
                if sk.get_value::<u32, _>("TCPNoDelay").unwrap_or(0) == 1 {
                    tcp_nodelay = true;
                    break;
                }
            }
        }
    }

    // 6. Reducir Telemetría de Windows
    let telemetry_low = hklm
        .open_subkey(r"SOFTWARE\Policies\Microsoft\Windows\DataCollection")
        .and_then(|k| k.get_value::<u32, _>("AllowTelemetry"))
        .map(|v| v == 0)
        .unwrap_or(false);

    vec![
        GamingTweakItem {
            key: "game_mode".into(),
            title: "Modo Juego de Windows (Game Mode)".into(),
            description: "Prioriza CPU/GPU para el juego activo y pausa Windows Update en partida.".into(),
            enabled: game_mode,
            needs_reboot: false,
        },
        GamingTweakItem {
            key: "disable_gamebar".into(),
            title: "Desactivar Xbox Game Bar & Grabación DVR".into(),
            description: "Elimina overlay y captura en segundo plano para ganar FPS y bajar stuttering.".into(),
            enabled: dvr_off,
            needs_reboot: false,
        },
        GamingTweakItem {
            key: "hags".into(),
            title: "HAGS (Programación GPU por Hardware)".into(),
            description: "Reduce latencia de cola entre Ryzen 5 5600GT y Radeon RX 570.".into(),
            enabled: hags_on,
            needs_reboot: true,
        },
        GamingTweakItem {
            key: "raw_mouse".into(),
            title: "Desactivar Aceleración de Mouse (Aim 1:1)".into(),
            description: "Apaga 'Mejorar precisión del puntero' para puntería exacta en shooters.".into(),
            enabled: raw_mouse,
            needs_reboot: false,
        },
        GamingTweakItem {
            key: "tcp_nodelay".into(),
            title: "TCPNoDelay / Desactivar Algoritmo Nagle".into(),
            description: "Envía paquetes TCP al instante sin agruparlos para menor latencia en juegos.".into(),
            enabled: tcp_nodelay,
            needs_reboot: true,
        },
        GamingTweakItem {
            key: "reduce_telemetry".into(),
            title: "Reducir Telemetría de Windows al Mínimo".into(),
            description: "Reduce recolección de diagnóstico en segundo plano (AllowTelemetry=0).".into(),
            enabled: telemetry_low,
            needs_reboot: false,
        },
    ]
}

pub fn set_gaming_tweak(key: &str, enable: bool) -> Result<String, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    match key {
        "game_mode" => {
            let (k, _) = hkcu.create_subkey(r"Software\Microsoft\GameBar").map_err(|e| e.to_string())?;
            k.set_value("AutoGameModeEnabled", &(if enable { 1u32 } else { 0u32 })).map_err(|e| e.to_string())?;
            Ok(format!("Modo Juego {}.", if enable { "activado" } else { "desactivado" }))
        }
        "disable_gamebar" => {
            let (k1, _) = hkcu.create_subkey(r"System\GameConfigStore").map_err(|e| e.to_string())?;
            k1.set_value("GameDVR_Enabled", &(if enable { 0u32 } else { 1u32 })).map_err(|e| e.to_string())?;
            let (k2, _) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\GameDVR").map_err(|e| e.to_string())?;
            k2.set_value("AppCaptureEnabled", &(if enable { 0u32 } else { 1u32 })).map_err(|e| e.to_string())?;
            Ok(format!("Xbox Game Bar / DVR {}.", if enable { "desactivado (modo gaming)" } else { "restaurado" }))
        }
        "hags" => {
            let (k, _) = hklm.create_subkey(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers").map_err(|e| e.to_string())?;
            k.set_value("HwSchMode", &(if enable { 2u32 } else { 1u32 })).map_err(|e| e.to_string())?;
            Ok(format!("HAGS {} (se aplica al reiniciar Windows).", if enable { "activado" } else { "desactivado" }))
        }
        "raw_mouse" => {
            let (k, _) = hkcu.create_subkey(r"Control Panel\Mouse").map_err(|e| e.to_string())?;
            if enable {
                k.set_value("MouseSpeed", &"0").map_err(|e| e.to_string())?;
                k.set_value("MouseThreshold1", &"0").map_err(|e| e.to_string())?;
                k.set_value("MouseThreshold2", &"0").map_err(|e| e.to_string())?;
            } else {
                k.set_value("MouseSpeed", &"1").map_err(|e| e.to_string())?;
                k.set_value("MouseThreshold1", &"6").map_err(|e| e.to_string())?;
                k.set_value("MouseThreshold2", &"10").map_err(|e| e.to_string())?;
            }
            Ok(format!("Aceleración de mouse {}.", if enable { "desactivada (Aim 1:1)" } else { "restaurada" }))
        }
        "tcp_nodelay" => {
            let ifaces = hklm
                .open_subkey_with_flags(
                    r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces",
                    KEY_ALL_ACCESS,
                )
                .map_err(|e| e.to_string())?;
            let mut count = 0usize;
            for sub in ifaces.enum_keys().flatten() {
                if let Ok(sk) = ifaces.open_subkey_with_flags(&sub, KEY_ALL_ACCESS) {
                    let has_ip = sk.get_value::<String, _>("DhcpIPAddress").is_ok()
                        || sk.get_value::<Vec<String>, _>("IPAddress").is_ok();
                    if has_ip {
                        if enable {
                            let _ = sk.set_value("TcpAckFrequency", &1u32);
                            let _ = sk.set_value("TCPNoDelay", &1u32);
                        } else {
                            let _ = sk.delete_value("TcpAckFrequency");
                            let _ = sk.delete_value("TCPNoDelay");
                        }
                        count += 1;
                    }
                }
            }
            Ok(format!(
                "TCPNoDelay {} en {} adaptadores de red.",
                if enable { "activado" } else { "restaurado" },
                count
            ))
        }
        "reduce_telemetry" => {
            let (k, _) = hklm
                .create_subkey(r"SOFTWARE\Policies\Microsoft\Windows\DataCollection")
                .map_err(|e| e.to_string())?;
            if enable {
                k.set_value("AllowTelemetry", &0u32).map_err(|e| e.to_string())?;
            } else {
                let _ = k.delete_value("AllowTelemetry");
            }
            Ok(format!("Telemetría de Windows {}.", if enable { "reducida al mínimo" } else { "restaurada a fábrica" }))
        }
        _ => Err("Tweak desconocido.".into()),
    }
}

pub fn restore_default_tweaks() -> Result<String, String> {
    let _ = set_gaming_tweak("game_mode", true);
    let _ = set_gaming_tweak("disable_gamebar", false);
    let _ = set_gaming_tweak("hags", false);
    let _ = set_gaming_tweak("raw_mouse", false);
    let _ = set_gaming_tweak("tcp_nodelay", false);
    let _ = set_gaming_tweak("reduce_telemetry", false);
    Ok("♻️ Todos los ajustes de Windows restaurados a valores de fábrica.".into())
}

// ============================================================================
// 2. BENCHMARK RÁPIDO (CPU 12-HILOS / SSD C: / HDD E: / RED LAN HOMELAB)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct DiskBenchResult {
    pub label: String,
    pub write_mb_s: f64,
    pub read_mb_s: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkReport {
    pub cpu_score_pts: u64,
    pub cpu_elapsed_ms: u128,
    pub threads_used: usize,
    pub disks: Vec<DiskBenchResult>,
    pub lan_homelab_mb_s: Option<f64>,
}

fn bench_path_rw(file_path: &Path, size_mb: usize) -> Option<(f64, f64)> {
    let chunk = vec![0x5Au8; 1024 * 1024]; // 1 MB
    let t0 = Instant::now();
    {
        let mut f = File::create(file_path).ok()?;
        for _ in 0..size_mb {
            f.write_all(&chunk).ok()?;
        }
        let _ = f.sync_all();
    }
    let write_sec = t0.elapsed().as_secs_f64().max(0.001);
    let write_mbs = ((size_mb as f64 / write_sec) * 10.0).round() / 10.0;

    let t1 = Instant::now();
    {
        let mut f = File::open(file_path).ok()?;
        let mut buf = vec![0u8; 1024 * 1024];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
    }
    let read_sec = t1.elapsed().as_secs_f64().max(0.001);
    let read_mbs = ((size_mb as f64 / read_sec) * 10.0).round() / 10.0;

    let _ = fs::remove_file(file_path);
    Some((write_mbs, read_mbs))
}

pub fn run_quick_benchmark() -> BenchmarkReport {
    // 1. CPU Multi-Core Benchmark (Rayon paralelo en todos los hilos)
    let threads = rayon::current_num_threads();
    let t_cpu = Instant::now();
    let _sum: u64 = (0u64..120)
        .into_par_iter()
        .map(|seed| {
            let mut x = seed.wrapping_add(0x9E3779B97F4A7C15);
            for _ in 0..1_200_000u32 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                x ^= x >> 23;
            }
            x
        })
        .sum();
    let cpu_ms = t_cpu.elapsed().as_millis().max(1);
    let cpu_score = ((500_000u128 / cpu_ms) * 10).min(99_999) as u64;

    // 2. Benchmark de Disco C: (SSD) y E: (HDD) — 48 MB cada uno
    let mut disks = Vec::new();
    let targets = [
        ("SSD C: (Sistema)", PathBuf::from(r"C:\Windows\Temp\valkyrie_bench_c.tmp"), 48usize),
        ("HDD E: (Principal)", PathBuf::from(r"E:\valkyrie_bench_e.tmp"), 48usize),
    ];
    for (lbl, path, sz) in targets {
        if let Some((w, r)) = bench_path_rw(&path, sz) {
            disks.push(DiskBenchResult {
                label: lbl.into(),
                write_mb_s: w,
                read_mb_s: r,
                ok: true,
            });
        } else {
            disks.push(DiskBenchResult {
                label: lbl.into(),
                write_mb_s: 0.0,
                read_mb_s: 0.0,
                ok: false,
            });
        }
    }

    // 3. Benchmark de Red LAN hacia tu Servidor Ubuntu (192.168.101.50 — 16 MB)
    let lan_file = PathBuf::from(r"\\192.168.101.50\Servidor-Andres\valkyrie_lan_bench.tmp");
    let lan_mb_s = bench_path_rw(&lan_file, 16).map(|(w, _)| w);

    BenchmarkReport {
        cpu_score_pts: cpu_score,
        cpu_elapsed_ms: cpu_ms,
        threads_used: threads,
        disks,
        lan_homelab_mb_s: lan_mb_s,
    }
}

pub fn export_html_report(summary_text: &str) -> Result<String, String> {
    let out_path = crate::profiles::StudioSettings::data_dir().join("Valkyrie_PC_Report.html");
    let logo_uri = format!(
        "file:///{}",
        crate::profiles::StudioSettings::ui_dir()
            .join("valkyrie_logo.png")
            .to_string_lossy()
            .replace('\\', "/")
            .replace(' ', "%20")
    );
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="UTF-8" />
<title>Valkyrie-PC — Reporte Técnico de Sistema</title>
<style>
  body {{ font-family: 'Segoe UI', system-ui, sans-serif; background: #070a11; color: #f1f5f9; padding: 32px; max-width: 900px; margin: 0 auto; }}
  .hdr {{ display: flex; align-items: center; gap: 18px; border-bottom: 1px solid rgba(255,255,255,0.12); padding-bottom: 18px; margin-bottom: 24px; }}
  .hdr img {{ width: 64px; height: 64px; border-radius: 14px; border: 1px solid #00e5ff; }}
  h1 {{ margin: 0; font-size: 24px; letter-spacing: 0.5px; }}
  .sub {{ color: #94a3b8; font-size: 13px; margin-top: 4px; }}
  pre {{ background: #0f1624; border: 1px solid rgba(0,229,255,0.25); border-radius: 14px; padding: 20px; font-family: Consolas, monospace; font-size: 13px; line-height: 1.6; white-space: pre-wrap; color: #e2e8f0; }}
</style>
</head>
<body>
  <div class="hdr">
    <img src="{}" alt="Valkyrie-PC" />
    <div>
      <h1>Valkyrie-PC // Reporte Técnico &amp; Benchmark</h1>
      <div class="sub">Suite Universal de Optimización, Diagnóstico y Seguridad para Windows</div>
    </div>
  </div>
  <pre>{}</pre>
</body>
</html>"#,
        logo_uri,
        summary_text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    );
    fs::write(&out_path, html).map_err(|e| format!("Error guardando reporte: {}", e))?;
    let _ = Command::new("explorer.exe").arg(&out_path).spawn();
    Ok(out_path.to_string_lossy().to_string())
}

// ============================================================================
// 3. MONITOR DE SEGURIDAD & PUERTOS ABIERTOS (LISTENING PORTS GUARD)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct ListeningPortItem {
    pub port: u16,
    pub address: String,
    pub pid: u32,
    pub process_name: String,
    pub exe_path: String,
    pub external_exposed: bool,
    pub flagged: bool,
}

pub fn scan_listening_ports() -> Vec<ListeningPortItem> {
    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$procs = @{}
Get-Process | ForEach-Object { $procs[$_.Id] = $_ }
Get-NetTCPConnection -State Listen | Sort-Object LocalPort -Unique | Select-Object -First 60 | ForEach-Object {
  $p = $procs[$_.OwningProcess]
  $pname = if ($p) { $p.ProcessName } else { 'System' }
  $epath = if ($p -and $p.Path) { [string]$p.Path } else { '' }
  [PSCustomObject]@{
    port = [int]$_.LocalPort
    addr = [string]$_.LocalAddress
    pid = [int]$_.OwningProcess
    name = $pname
    exe = $epath
  }
} | ConvertTo-Json -Compress
"#;
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(o) = out else { return Vec::new() };
    let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if raw.is_empty() || raw == "null" {
        return Vec::new();
    }
    let val: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let arr = match val {
        serde_json::Value::Array(a) => a,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => return Vec::new(),
    };

    let safe_names = [
        "system", "svchost", "services", "lsass", "wininit", "spoolsv", "sshd",
        "anydesk", "rustdesk", "steam", "steamwebhelper", "valkyrie_studio",
        "antigravity", "code", "node", "chrome", "brave", "msedge", "discord",
    ];

    arr.into_iter()
        .filter_map(|v| {
            let port = v.get("port")?.as_u64()? as u16;
            let addr = v.get("addr")?.as_str()?.to_string();
            let pid = v.get("pid")?.as_u64()? as u32;
            let name = v.get("name")?.as_str()?.to_string();
            let exe = v.get("exe").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let ext = addr == "0.0.0.0" || addr == "::";
            let low = name.to_lowercase();
            let is_win = exe.to_lowercase().starts_with(r"c:\windows\");
            let is_known = is_win || pid <= 4 || safe_names.iter().any(|s| low.contains(s));
            Some(ListeningPortItem {
                port,
                address: addr,
                pid,
                process_name: name,
                exe_path: exe,
                external_exposed: ext,
                flagged: ext && !is_known,
            })
        })
        .collect()
}
