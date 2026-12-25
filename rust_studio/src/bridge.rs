use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
struct StaticGpuInventory {
    rx_name: String,
    rx_hz: u32,
    rx_res: String,
    igpu_name: String,
    igpu_status: String,
    igpu_enabled: bool,
}

static GPU_INVENTORY_CACHE: OnceLock<Mutex<Option<StaticGpuInventory>>> = OnceLock::new();

fn gpu_cache() -> &'static Mutex<Option<StaticGpuInventory>> {
    GPU_INVENTORY_CACHE.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GpuHardwareSnapshot {
    pub rx570_name: String,
    pub rx570_load_3d_pct: f32,
    pub rx570_vram_used_mb: f32,
    pub rx570_vram_total_mb: f32,
    pub monitor_res_hz: String,
    pub is_144hz_ok: bool,
    pub igpu_name: String,
    pub igpu_status: String,
    pub igpu_enabled_in_windows: bool,
    pub igpu_load_3d_pct: f32,
}

#[derive(Deserialize)]
struct PsGpuStatic {
    rx_name: Option<String>,
    rx_hz: Option<u32>,
    rx_res: Option<String>,
    igpu_name: Option<String>,
    igpu_status: Option<String>,
    igpu_enabled: Option<bool>,
}

#[derive(Deserialize)]
struct PsGpuDynamic {
    rx_3d: Option<f32>,
    rx_vram_mb: Option<f32>,
    igpu_3d: Option<f32>,
}

fn get_or_probe_static_gpu() -> StaticGpuInventory {
    if let Ok(guard) = gpu_cache().lock() {
        if let Some(ref inv) = *guard {
            return inv.clone();
        }
    }
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
$vc = Get-CimInstance Win32_VideoController
$rx = $vc | Where-Object { $_.Name -match 'RX|570|580' } | Select-Object -First 1
$ig = $vc | Where-Object { $_.Name -notmatch 'RX|570|580' -and $_.Name -match 'Radeon|AMD' } | Select-Object -First 1
$pnpIg = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -notmatch 'RX|570|580' -and $_.FriendlyName -match 'Radeon|AMD' } | Select-Object -First 1
[PSCustomObject]@{
    rx_name = if ($rx) { [string]$rx.Name } else { 'Radeon RX 570 Series' }
    rx_hz = if ($rx.CurrentRefreshRate) { [uint32]$rx.CurrentRefreshRate } else { 144 }
    rx_res = if ($rx.CurrentHorizontalResolution) { "$($rx.CurrentHorizontalResolution)x$($rx.CurrentVerticalResolution)" } else { '1920x1080' }
    igpu_name = if ($pnpIg) { [string]$pnpIg.FriendlyName } elseif ($ig) { [string]$ig.Name } else { 'AMD Radeon(TM) Graphics (No detectada / Apagada en BIOS)' }
    igpu_status = if ($pnpIg) { [string]$pnpIg.Status } else { 'Apagada en BIOS' }
    igpu_enabled = if ($pnpIg) { $pnpIg.Status -eq 'OK' } else { $false }
} | ConvertTo-Json -Compress
"#;
    let mut inv = StaticGpuInventory {
        rx_name: "Radeon RX 570 Series".into(),
        rx_hz: 144,
        rx_res: "1920x1080".into(),
        igpu_name: "AMD Radeon(TM) Graphics".into(),
        igpu_status: "OK".into(),
        igpu_enabled: true,
    };
    if let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        if let Ok(p) = serde_json::from_str::<PsGpuStatic>(raw.trim()) {
            if let Some(n) = p.rx_name { inv.rx_name = n; }
            inv.rx_hz = p.rx_hz.unwrap_or(144);
            inv.rx_res = p.rx_res.unwrap_or_else(|| "1920x1080".into());
            if let Some(ign) = p.igpu_name { inv.igpu_name = ign; }
            if let Some(igs) = p.igpu_status { inv.igpu_status = igs; }
            inv.igpu_enabled = p.igpu_enabled.unwrap_or(false);
        }
    }
    if let Ok(mut guard) = gpu_cache().lock() {
        *guard = Some(inv.clone());
    }
    inv
}

pub fn probe_dual_amd_gpus() -> GpuHardwareSnapshot {
    let inv = get_or_probe_static_gpu();
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
$mem = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory -ErrorAction SilentlyContinue | Sort-Object DedicatedUsage -Descending
$rxMem = if ($mem) { [math]::Round(($mem | Select-Object -First 1).DedicatedUsage / 1MB, 1) } else { 0 }
$topLuid = if ($mem) { ($mem | Select-Object -First 1).Name } else { '' }
$rx3d = 0; $ig3d = 0
$samples = (Get-Counter '\GPU Engine(*engtype_3D)\Utilization Percentage' -ErrorAction SilentlyContinue).CounterSamples
foreach ($s in $samples) {
    if ($s.CookedValue -gt 0) {
        if ($topLuid -and $s.InstanceName -like "*$topLuid*") { $rx3d += $s.CookedValue }
        else { $ig3d += $s.CookedValue }
    }
}
[PSCustomObject]@{
    rx_3d = [math]::Min(100, [math]::Round($rx3d, 1))
    rx_vram_mb = $rxMem
    igpu_3d = [math]::Min(100, [math]::Round($ig3d, 1))
} | ConvertTo-Json -Compress
"#;

    let mut snap = GpuHardwareSnapshot {
        rx570_name: format!("{} (8 GB)", inv.rx_name),
        rx570_vram_total_mb: 8192.0,
        monitor_res_hz: format!("{} @ {} Hz", inv.rx_res, inv.rx_hz),
        is_144hz_ok: inv.rx_hz >= 120,
        igpu_name: inv.igpu_name,
        igpu_status: inv.igpu_status,
        igpu_enabled_in_windows: inv.igpu_enabled,
        ..Default::default()
    };

    if let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        if let Ok(p) = serde_json::from_str::<PsGpuDynamic>(raw.trim()) {
            snap.rx570_load_3d_pct = p.rx_3d.unwrap_or(0.0);
            snap.rx570_vram_used_mb = p.rx_vram_mb.unwrap_or(0.0);
            snap.igpu_load_3d_pct = p.igpu_3d.unwrap_or(0.0);
        }
    }
    snap
}

/// Habilita o deshabilita el adaptador integrado AMD Radeon(TM) Graphics en Windows directamente como Administrador (sin tocar jamás la RX 570).
pub fn set_igpu_windows_enabled(enable: bool) -> Result<String, String> {
    let cmdlet = if enable { "Enable-PnpDevice" } else { "Disable-PnpDevice" };
    let ps_inner = format!(
        "$ErrorActionPreference='Stop'; $dev = Get-PnpDevice -Class Display | Where-Object {{ $_.FriendlyName -notmatch 'RX|570|580' -and $_.FriendlyName -match 'AMD Radeon\\(TM\\) Graphics' }} | Select-Object -First 1; if (-not $dev) {{ throw 'No se encontró el adaptador AMD Radeon(TM) Graphics.' }}; {} -InstanceId $dev.InstanceId -Confirm:$false",
        cmdlet
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps_inner])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;

    if out.status.success() {
        if let Ok(mut guard) = gpu_cache().lock() {
            *guard = None;
        }
        Ok(if enable {
            "Gráfica integrada AMD Radeon(TM) Graphics rehabilitada en Windows.".into()
        } else {
            "Gráfica integrada deshabilitada en Windows. Ahora DirectX solo verá tu Radeon RX 570.".into()
        })
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            "No se pudo cambiar el estado del adaptador (requiere abrir la app como Administrador).".into()
        } else {
            err
        })
    }
}

pub fn is_process_elevated() -> bool {
    let ps = "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)";
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Vincula un ejecutable .exe en el Registro DirectX para forzar Alto Rendimiento en la Radeon RX 570.
pub fn bind_exe_to_rx570(exe_path: &str) -> Result<String, String> {
    let cleaned = exe_path.trim().trim_matches('"');
    if !std::path::Path::new(cleaned).is_file() {
        return Err(format!("No existe el ejecutable: {}", cleaned));
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (k, _) = hkcu
        .create_subkey(r"Software\Microsoft\DirectX\UserGpuPreferences")
        .map_err(|e| e.to_string())?;
    k.set_value(cleaned, &"GpuPreference=2;")
        .map_err(|e| e.to_string())?;
    Ok(format!("Asignado a Alto Rendimiento (RX 570): {}", cleaned))
}

pub fn load_directx_gpu_bindings() -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(k) = hkcu.open_subkey(r"Software\Microsoft\DirectX\UserGpuPreferences") {
        for (name, _) in k.enum_values().flatten() {
            let val: String = k.get_value(&name).unwrap_or_default();
            if val.contains("GpuPreference=2") {
                map.insert(name.to_lowercase(), true);
            }
        }
    }
    map
}

/// Recorta Working Sets ociosos en segundo plano usando Win32 nativo (`SetProcessWorkingSetSize`)
/// y limpia la caché DNS sin ninguna dependencia de Python.
pub fn trigger_python_safe_heal() -> String {
    use sysinfo::{ProcessesToUpdate, System};

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn SetProcessWorkingSetSize(
            hProcess: isize,
            dwMinimumWorkingSetSize: usize,
            dwMaximumWorkingSetSize: usize,
        ) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
    }

    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROTECTED: &[&str] = &[
        "system",
        "registry",
        "smss.exe",
        "csrss.exe",
        "wininit.exe",
        "services.exe",
        "lsass.exe",
        "dwm.exe",
        "memory compression",
    ];

    let self_pid = std::process::id();
    let mut sys = System::new();
    sys.refresh_memory();
    let used_before = sys.used_memory();
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let mut trimmed: u64 = 0;
    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 <= 4 || pid_u32 == self_pid {
            continue;
        }
        let pname = proc_info.name().to_string_lossy().to_ascii_lowercase();
        if PROTECTED.contains(&pname.as_str()) {
            continue;
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, 0, pid_u32);
            if handle != 0 {
                if SetProcessWorkingSetSize(handle, usize::MAX, usize::MAX) != 0 {
                    trimmed += 1;
                }
                CloseHandle(handle);
            }
        }
    }

    let _ = Command::new("ipconfig.exe")
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    sys.refresh_memory();
    let used_after = sys.used_memory();
    let freed_mb = used_before.saturating_sub(used_after) as f64 / (1024.0 * 1024.0);

    format!(
        "RAM optimizada (Win32 nativo): +{:.1} MB libres ({} procesos recortados) + DNS limpio.",
        freed_mb, trimmed
    )
}

/// Envía diagnóstico actual al servidor JARVIS LAN (192.168.101.50) usando HTTP nativo (0% Python).
pub fn push_report_to_jarvis() -> String {
    use sysinfo::System;
    let mut sys = System::new();
    sys.refresh_memory();
    let ram_tot = sys.total_memory().max(1) as f64 / (1024.0 * 1024.0 * 1024.0);
    let ram_used = sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
    let msg = format!(
        "Valkyrie-PC v10.0 · RAM {:.1}/{:.1} GB ({:.0}%)",
        ram_used,
        ram_tot,
        (ram_used / ram_tot) * 100.0
    );
    let ps = r#"
$ErrorActionPreference='Stop'
$body = @{ title = 'Reporte desde VALKYRIE-PC v10.0'; message = $env:VK_REPORT_MSG; source = 'VALKYRIE_RUST' } | ConvertTo-Json -Compress
Invoke-RestMethod -Method Post -Uri 'http://192.168.101.50:8000/api/alert' -ContentType 'application/json' -Body $body -TimeoutSec 5 | Out-Null
Write-Output 'OK'
"#;
    if let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .env("VK_REPORT_MSG", &msg)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        if out.status.success() && String::from_utf8_lossy(&out.stdout).contains("OK") {
            return "Reporte forense enviado a JARVIS (192.168.101.50) vía HTTP nativo.".into();
        }
    }
    "No se pudo conectar con JARVIS en 192.168.101.50 (verifica si el servicio está activo).".into()
}
