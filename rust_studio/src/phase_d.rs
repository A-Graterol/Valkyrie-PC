use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use winreg::enums::*;
use winreg::{RegKey, HKEY};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const HOSTS_PATH: &str = r"C:\Windows\System32\drivers\etc\hosts";

fn run_ps(script: &str) -> Result<String, String> {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error ejecutando PowerShell: {}", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            "El comando PowerShell devolvió error.".into()
        } else {
            err
        })
    }
}

fn parse_ps_json_array(raw: &str) -> Vec<serde_json::Value> {
    let val: serde_json::Value = serde_json::from_str(raw.trim()).unwrap_or(serde_json::Value::Null);
    if let Some(a) = val.as_array() {
        a.clone()
    } else if val.is_object() {
        vec![val]
    } else {
        vec![]
    }
}

// ============================================================================
// #35 SPEEDTEST INTEGRADO (CLOUDFLARE EDGE — SIN DEPENDENCIAS EXTERNAS)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct SpeedtestResult {
    pub ping_ms: f64,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub server: String,
    pub verdict: String,
}

pub fn run_speedtest() -> Result<SpeedtestResult, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(25))
        .user_agent("Valkyrie-PC/10.5")
        .build();

    // 1) Ping HTTP a Cloudflare Edge
    let t_ping = Instant::now();
    let _ = agent
        .get("https://speed.cloudflare.com/__down?bytes=0")
        .call()
        .map_err(|e| format!("No se pudo conectar con Cloudflare Speedtest: {}", e))?;
    let ping_ms = (t_ping.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0;

    // 2) Descarga 10 MB en streaming nativo
    let t_dl = Instant::now();
    let dl_resp = agent
        .get("https://speed.cloudflare.com/__down?bytes=10000000")
        .call()
        .map_err(|e| format!("Error en prueba de descarga: {}", e))?;
    let mut reader = dl_resp.into_reader();
    let mut buf = [0u8; 65536];
    let mut total_dl: u64 = 0;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => total_dl += n as u64,
            Err(e) => return Err(format!("Error leyendo stream de descarga: {}", e)),
        }
    }
    let dl_secs = t_dl.elapsed().as_secs_f64().max(0.001);
    let dl = (((total_dl as f64 * 8.0) / (dl_secs * 1_000_000.0)) * 100.0).round() / 100.0;

    // 3) Subida 2 MB nativa
    let up_buf = vec![0x56u8; 2_000_000];
    let t_ul = Instant::now();
    let _ = agent
        .post("https://speed.cloudflare.com/__up")
        .set("Content-Type", "application/octet-stream")
        .send_bytes(&up_buf)
        .map_err(|e| format!("Error en prueba de subida: {}", e))?;
    let ul_secs = t_ul.elapsed().as_secs_f64().max(0.001);
    let ul = (((up_buf.len() as f64 * 8.0) / (ul_secs * 1_000_000.0)) * 100.0).round() / 100.0;

    let server = "Cloudflare Edge (1.1.1.1)".to_string();

    let verdict = if dl >= 100.0 && ping_ms <= 50.0 {
        "🚀 Conexión excelente (gaming competitivo y streaming 4K)"
    } else if dl >= 30.0 && ping_ms <= 90.0 {
        "✅ Conexión buena (gaming fluido y HD)"
    } else if dl > 0.0 {
        "⚠️ Conexión moderada o con latencia elevada"
    } else {
        "❌ No se pudo medir velocidad"
    };

    Ok(SpeedtestResult {
        ping_ms,
        download_mbps: dl,
        upload_mbps: ul,
        server,
        verdict: verdict.to_string(),
    })
}

// ============================================================================
// #36 MONITOR DE TRÁFICO / CONEXIONES ACTIVAS POR APP
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct AppTrafficRow {
    pub pid: u32,
    pub name: String,
    pub connections: usize,
    pub io_kb_s: f64,
    pub remotes: String,
}

pub fn probe_app_traffic() -> Vec<AppTrafficRow> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$perf = @{}
Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | ForEach-Object {
    if ($_.IDProcess -gt 0) { $perf[[int]$_.IDProcess] = [math]::Round(([double]$_.IOOtherBytesPersec) / 1024.0, 1) }
}
$conns = Get-NetTCPConnection -State Established | Group-Object OwningProcess
$out = @()
foreach ($g in $conns) {
    $pidNum = [int]$g.Name
    if ($pidNum -le 4) { continue }
    $proc = Get-Process -Id $pidNum -ErrorAction SilentlyContinue
    $pname = if ($proc) { $proc.ProcessName } else { "PID-$pidNum" }
    $rems = ($g.Group | Select-Object -ExpandProperty RemoteAddress -Unique | Select-Object -First 3) -join ', '
    $kbps = if ($perf.ContainsKey($pidNum)) { $perf[$pidNum] } else { 0.0 }
    $out += [PSCustomObject]@{
        pid = $pidNum
        name = $pname
        connections = $g.Count
        io_kb_s = $kbps
        remotes = $rems
    }
}
@($out | Sort-Object -Property @{Expression='io_kb_s';Descending=$true}, @{Expression='connections';Descending=$true} | Select-Object -First 25) | ConvertTo-Json -Compress
"#;
    let Ok(raw) = run_ps(ps) else { return Vec::new() };
    parse_ps_json_array(&raw)
        .into_iter()
        .map(|item| AppTrafficRow {
            pid: item.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            name: item.get("name").and_then(|x| x.as_str()).unwrap_or("?").to_string(),
            connections: item.get("connections").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            io_kb_s: item.get("io_kb_s").and_then(|x| x.as_f64()).unwrap_or(0.0),
            remotes: item.get("remotes").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        })
        .collect()
}

// ============================================================================
// #38 MONITOR DE CÁMARA, MICRÓFONO Y PORTAPAPELES
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct DeviceAccessEntry {
    pub app: String,
    pub active_now: bool,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PrivacyDevicesSnapshot {
    pub camera_active: Vec<DeviceAccessEntry>,
    pub mic_active: Vec<DeviceAccessEntry>,
    pub clipboard_has_content: bool,
    pub clipboard_summary: String,
}

fn scan_consent_store(device: &str) -> Vec<DeviceAccessEntry> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let base = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{}",
        device
    );
    let mut entries = Vec::new();

    let mut inspect_key = |sub: &RegKey, raw_name: &str, kind: &str| {
        let start: u64 = sub.get_value("LastUsedTimeStart").unwrap_or(0);
        let stop: u64 = sub.get_value("LastUsedTimeStop").unwrap_or(1);
        if start == 0 {
            return;
        }
        let active_now = stop == 0;
        let clean = raw_name
            .replace('#', "\\")
            .rsplit('\\')
            .next()
            .unwrap_or(raw_name)
            .to_string();
        entries.push(DeviceAccessEntry {
            app: clean,
            active_now,
            kind: kind.to_string(),
        });
    };

    if let Ok(root) = hkcu.open_subkey(&base) {
        for name in root.enum_keys().flatten() {
            if name.eq_ignore_ascii_case("NonPackaged") {
                if let Ok(np) = root.open_subkey(&name) {
                    for app_name in np.enum_keys().flatten() {
                        if let Ok(sub) = np.open_subkey(&app_name) {
                            inspect_key(&sub, &app_name, "Escritorio");
                        }
                    }
                }
            } else if let Ok(sub) = root.open_subkey(&name) {
                inspect_key(&sub, &name, "Store");
            }
        }
    }

    entries.sort_by(|a, b| b.active_now.cmp(&a.active_now).then(a.app.cmp(&b.app)));
    entries.truncate(12);
    entries
}

pub fn probe_privacy_devices() -> PrivacyDevicesSnapshot {
    let camera_active = scan_consent_store("webcam");
    let mic_active = scan_consent_store("microphone");

    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
$t = Get-Clipboard -Format Text -ErrorAction SilentlyContinue
if ($null -ne $t) {
    $s = ($t -join ' ')
    [PSCustomObject]@{ has=$true; summary="Texto ($($s.Length) caracteres en portapapeles)" } | ConvertTo-Json -Compress
} else {
    $f = Get-Clipboard -Format FileDropList -ErrorAction SilentlyContinue
    if ($f) {
        [PSCustomObject]@{ has=$true; summary="Archivos ($($f.Count) rutas en portapapeles)" } | ConvertTo-Json -Compress
    } else {
        [PSCustomObject]@{ has=$false; summary="Portapapeles vacío o imagen/binario" } | ConvertTo-Json -Compress
    }
}
"#;
    let (clipboard_has_content, clipboard_summary) = match run_ps(ps) {
        Ok(raw) => {
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
            (
                v.get("has").and_then(|x| x.as_bool()).unwrap_or(false),
                v.get("summary")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Desconocido")
                    .to_string(),
            )
        }
        Err(_) => (false, "No disponible".into()),
    };

    PrivacyDevicesSnapshot {
        camera_active,
        mic_active,
        clipboard_has_content,
        clipboard_summary,
    }
}

pub fn clear_clipboard() -> Result<String, String> {
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(h_wnd_new_owner: isize) -> i32;
        fn EmptyClipboard() -> i32;
        fn CloseClipboard() -> i32;
    }
    unsafe {
        if OpenClipboard(0) == 0 {
            return Err("No se pudo abrir el portapapeles de Windows (en uso por otra app).".into());
        }
        let emptied = EmptyClipboard() != 0;
        CloseClipboard();
        if !emptied {
            return Err("No se pudo vaciar el portapapeles de Windows.".into());
        }
    }
    Ok("📋 Portapapeles limpiado con éxito (Win32 nativo).".into())
}

// ============================================================================
// #39 ESCUDO DE PRIVACIDAD WINDOWS (100% REVERSIBLE)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct PrivacyTweakItem {
    pub key: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
}

fn read_dword(root: HKEY, path: &str, name: &str) -> Option<u32> {
    RegKey::predef(root).open_subkey(path).ok()?.get_value::<u32, _>(name).ok()
}

fn write_dword(root: HKEY, path: &str, name: &str, val: u32) -> Result<(), String> {
    let (key, _) = RegKey::predef(root)
        .create_subkey(path)
        .map_err(|e| format!("Error abriendo registro '{}': {}", path, e))?;
    key.set_value(name, &val)
        .map_err(|e| format!("Error escribiendo '{}': {}", name, e))
}

pub fn get_privacy_shield_state() -> Vec<PrivacyTweakItem> {
    vec![
        PrivacyTweakItem {
            key: "advertising_id".into(),
            label: "Bloquear ID de Publicidad".into(),
            description: "Impide que apps de Windows usen tu identificador para anuncios dirigidos.".into(),
            enabled: read_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled") == Some(0),
        },
        PrivacyTweakItem {
            key: "activity_history".into(),
            label: "Desactivar Historial de Actividad".into(),
            description: "Detiene la recopilación de historial de apps y archivos hacia Microsoft.".into(),
            enabled: read_dword(HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed") == Some(0),
        },
        PrivacyTweakItem {
            key: "copilot_btn".into(),
            label: "Desactivar Windows Copilot".into(),
            description: "Oculta y desactiva la integración de Copilot en la barra de tareas.".into(),
            enabled: read_dword(HKEY_CURRENT_USER, r"Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot") == Some(1),
        },
        PrivacyTweakItem {
            key: "start_suggestions".into(),
            label: "Quitar Sugerencias y Anuncios de Inicio".into(),
            description: "Elimina apps promocionadas y sugerencias en el Menú Inicio.".into(),
            enabled: read_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager", "SystemPaneSuggestionsEnabled") == Some(0),
        },
        PrivacyTweakItem {
            key: "telemetry_min".into(),
            label: "Telemetría de Diagnóstico al Mínimo".into(),
            description: "Configura AllowTelemetry=0 (nivel mínimo permitido por Windows).".into(),
            enabled: read_dword(HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry") == Some(0),
        },
        PrivacyTweakItem {
            key: "clipboard_cloud".into(),
            label: "Desactivar Sincronización Nube de Portapapeles".into(),
            description: "Evita que lo que copias se suba a los servidores de Microsoft.".into(),
            enabled: read_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Clipboard", "EnableCloudClipboard") == Some(0),
        },
    ]
}

pub fn set_privacy_tweak(key: &str, enable: bool) -> Result<String, String> {
    match key {
        "advertising_id" => {
            write_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
                "Enabled",
                if enable { 0 } else { 1 },
            )?;
            Ok(if enable { "🛡️ ID de publicidad bloqueado." } else { "♻️ ID de publicidad restaurado." }.into())
        }
        "activity_history" => {
            let v = if enable { 0 } else { 1 };
            write_dword(HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed", v)?;
            write_dword(HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", v)?;
            Ok(if enable { "🛡️ Historial de actividad desactivado." } else { "♻️ Historial de actividad restaurado." }.into())
        }
        "copilot_btn" => {
            write_dword(
                HKEY_CURRENT_USER,
                r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                "TurnOffWindowsCopilot",
                if enable { 1 } else { 0 },
            )?;
            Ok(if enable { "🛡️ Windows Copilot desactivado." } else { "♻️ Windows Copilot restaurado." }.into())
        }
        "start_suggestions" => {
            let v = if enable { 0 } else { 1 };
            let p = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
            write_dword(HKEY_CURRENT_USER, p, "SystemPaneSuggestionsEnabled", v)?;
            write_dword(HKEY_CURRENT_USER, p, "SubscribedContent-338388Enabled", v)?;
            write_dword(HKEY_CURRENT_USER, p, "SubscribedContent-338389Enabled", v)?;
            Ok(if enable { "🛡️ Sugerencias del Menú Inicio desactivadas." } else { "♻️ Sugerencias restauradas." }.into())
        }
        "telemetry_min" => {
            write_dword(
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
                "AllowTelemetry",
                if enable { 0 } else { 1 },
            )?;
            Ok(if enable { "🛡️ Telemetría reducida al mínimo." } else { "♻️ Telemetría restaurada a Básico." }.into())
        }
        "clipboard_cloud" => {
            write_dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Clipboard",
                "EnableCloudClipboard",
                if enable { 0 } else { 1 },
            )?;
            Ok(if enable { "🛡️ Sincronización nube del portapapeles desactivada." } else { "♻️ Sincronización restaurada." }.into())
        }
        _ => Err("Opción de privacidad desconocida.".into()),
    }
}

// ============================================================================
// #40 VERIFICADOR SHA-256 + VIRUSTOTAL
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct FileHashResult {
    pub path: String,
    pub file_name: String,
    pub size_mb: f64,
    pub sha256: String,
    pub virustotal_url: String,
}

pub fn hash_file_sha256(raw_path: &str) -> Result<FileHashResult, String> {
    let clean = raw_path.trim().trim_matches('"');
    let p = Path::new(clean);
    if !p.is_file() {
        return Err("El archivo especificado no existe o es una carpeta.".into());
    }
    let size_b = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let file = fs::File::open(p).map_err(|e| format!("No se pudo abrir el archivo: {}", e))?;
    let mut reader = BufReader::with_capacity(65536, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Error leyendo archivo para SHA-256: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hash = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hash, "{:02x}", b);
    }
    let file_name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(FileHashResult {
        path: clean.to_string(),
        file_name,
        size_mb: ((size_b as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0,
        virustotal_url: format!("https://www.virustotal.com/gui/file/{}", hash),
        sha256: hash,
    })
}

pub fn open_virustotal(sha256: &str) -> Result<String, String> {
    let h = sha256.trim().to_lowercase();
    if h.len() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Hash SHA-256 inválido.".into());
    }
    let url = format!("https://www.virustotal.com/gui/file/{}", h);
    let _ = Command::new("cmd")
        .args(["/C", "start", "", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    Ok(format!("🔎 Abriendo análisis en VirusTotal para {}…", &h[..12]))
}

// ============================================================================
// #41 GESTOR VISUAL DEL ARCHIVO HOSTS
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct HostsEntry {
    pub line_idx: usize,
    pub enabled: bool,
    pub ip: String,
    pub domain: String,
    pub comment: String,
}

fn ensure_hosts_backup() {
    let bak = crate::profiles::StudioSettings::data_dir().join("hosts_backup.txt");
    if !bak.exists() {
        if let Some(parent) = bak.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::copy(HOSTS_PATH, &bak);
    }
}

fn parse_hosts_line(line: &str) -> Option<(bool, String, String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (enabled, body) = if let Some(rest) = trimmed.strip_prefix("#VK#") {
        (false, rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('#') {
        // Only treat commented line as a disabled hosts entry if it starts with an IP
        let candidate = rest.trim();
        let first = candidate.split_whitespace().next().unwrap_or("");
        if first.contains('.') && first.chars().all(|c| c.is_ascii_digit() || c == '.') {
            (false, candidate)
        } else {
            return None;
        }
    } else {
        (true, trimmed)
    };

    let (main_part, comment) = match body.split_once('#') {
        Some((m, c)) => (m.trim(), c.trim().to_string()),
        None => (body, String::new()),
    };
    let mut parts = main_part.split_whitespace();
    let ip = parts.next()?.to_string();
    let domain = parts.next()?.to_string();
    Some((enabled, ip, domain, comment))
}

pub fn read_hosts_entries() -> Vec<HostsEntry> {
    let Ok(content) = fs::read_to_string(HOSTS_PATH) else { return Vec::new() };
    content
        .lines()
        .enumerate()
        .filter_map(|(idx, line)| {
            let (enabled, ip, domain, comment) = parse_hosts_line(line)?;
            Some(HostsEntry {
                line_idx: idx,
                enabled,
                ip,
                domain,
                comment,
            })
        })
        .collect()
}

pub fn add_hosts_entry(ip: &str, domain: &str, comment: &str) -> Result<String, String> {
    let ip = ip.trim();
    let domain = domain.trim();
    if ip.is_empty() || domain.is_empty() {
        return Err("Debes especificar IP y dominio.".into());
    }
    if !ip.chars().all(|c| c.is_ascii_hexdigit() || c == '.' || c == ':')
        || !domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
    {
        return Err("IP o dominio con caracteres no permitidos.".into());
    }
    ensure_hosts_backup();
    let mut content = fs::read_to_string(HOSTS_PATH).unwrap_or_default();
    if !content.is_empty() && !content.ends_with('\n') {
        content.push_str("\r\n");
    }
    let clean_comment = comment.replace(['\r', '\n'], " ");
    let new_line = if clean_comment.trim().is_empty() {
        format!("{}\t{}\r\n", ip, domain)
    } else {
        format!("{}\t{}\t# {}\r\n", ip, domain, clean_comment.trim())
    };
    content.push_str(&new_line);
    fs::write(HOSTS_PATH, content).map_err(|e| format!("No se pudo escribir hosts (¿Admin?): {}", e))?;
    Ok(format!("🌐 Entrada añadida a hosts: {} -> {}", domain, ip))
}

pub fn toggle_hosts_entry(line_idx: usize) -> Result<String, String> {
    ensure_hosts_backup();
    let content = fs::read_to_string(HOSTS_PATH).map_err(|e| format!("Error leyendo hosts: {}", e))?;
    let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
    if line_idx >= lines.len() {
        return Err("Línea no encontrada en hosts.".into());
    }
    let cur = lines[line_idx].trim().to_string();
    if let Some(rest) = cur.strip_prefix("#VK#") {
        lines[line_idx] = rest.trim().to_string();
    } else if let Some(rest) = cur.strip_prefix('#') {
        lines[line_idx] = rest.trim().to_string();
    } else {
        lines[line_idx] = format!("#VK# {}", cur);
    }
    fs::write(HOSTS_PATH, lines.join("\r\n") + "\r\n")
        .map_err(|e| format!("Error guardando hosts: {}", e))?;
    Ok("🔁 Estado de entrada hosts actualizado.".into())
}

pub fn delete_hosts_entry(line_idx: usize) -> Result<String, String> {
    ensure_hosts_backup();
    let content = fs::read_to_string(HOSTS_PATH).map_err(|e| format!("Error leyendo hosts: {}", e))?;
    let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
    if line_idx >= lines.len() {
        return Err("Línea no encontrada en hosts.".into());
    }
    lines.remove(line_idx);
    fs::write(HOSTS_PATH, lines.join("\r\n") + "\r\n")
        .map_err(|e| format!("Error guardando hosts: {}", e))?;
    Ok("🗑️ Entrada eliminada del archivo hosts.".into())
}

// ============================================================================
// #42 AUDITOR DE USB Y PERIFÉRICOS (PNP)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct PeripheralItem {
    pub name: String,
    pub class: String,
    pub status: String,
    pub manufacturer: String,
    pub instance_id: String,
}

pub fn list_usb_peripherals() -> Vec<PeripheralItem> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$classes = @('USB','HIDClass','Bluetooth','Camera','AudioEndpoint','Ports','DiskDrive','Keyboard','Mouse')
$devs = Get-PnpDevice -PresentOnly | Where-Object { $classes -contains $_.Class } |
    Select-Object FriendlyName, Class, Status, Manufacturer, InstanceId |
    Sort-Object @{Expression={if($_.Status -ne 'OK'){0}else{1}}}, Class, FriendlyName |
    Select-Object -First 60
@($devs) | ConvertTo-Json -Compress
"#;
    let Ok(raw) = run_ps(ps) else { return Vec::new() };
    parse_ps_json_array(&raw)
        .into_iter()
        .map(|item| PeripheralItem {
            name: item.get("FriendlyName").and_then(|x| x.as_str()).unwrap_or("Dispositivo").to_string(),
            class: item.get("Class").and_then(|x| x.as_str()).unwrap_or("USB").to_string(),
            status: item.get("Status").and_then(|x| x.as_str()).unwrap_or("Unknown").to_string(),
            manufacturer: item.get("Manufacturer").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            instance_id: item.get("InstanceId").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        })
        .collect()
}

pub fn restart_pnp_device(instance_id: &str) -> Result<String, String> {
    let id = instance_id.trim();
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | '&' | '_' | '-' | '.' | '{' | '}'))
    {
        return Err("InstanceId de dispositivo inválido.".into());
    }
    let ps = format!(
        "$ProgressPreference='SilentlyContinue'; Disable-PnpDevice -InstanceId '{}' -Confirm:$false -ErrorAction Stop; Start-Sleep -Milliseconds 700; Enable-PnpDevice -InstanceId '{}' -Confirm:$false -ErrorAction Stop",
        id, id
    );
    let _ = run_ps(&ps)?;
    Ok(format!("🔌 Periférico reiniciado correctamente ({}).", id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hosts_line_enabled_disabled_and_comments() {
        let enabled = parse_hosts_line("0.0.0.0 ads.example.com # bloqueado").unwrap();
        assert!(enabled.0);
        assert_eq!(enabled.1, "0.0.0.0");
        assert_eq!(enabled.2, "ads.example.com");
        assert_eq!(enabled.3, "bloqueado");

        let vk_disabled = parse_hosts_line("#VK# 127.0.0.1 tracker.local").unwrap();
        assert!(!vk_disabled.0);
        assert_eq!(vk_disabled.1, "127.0.0.1");
        assert_eq!(vk_disabled.2, "tracker.local");

        assert!(parse_hosts_line("# Comentario normal de Windows").is_none());
        assert!(parse_hosts_line("   ").is_none());
    }

    #[test]
    fn test_hash_file_sha256_native_known_vector() {
        let tmp = std::env::temp_dir().join("valkyrie_sha256_unit_test.bin");
        fs::write(&tmp, b"abc").unwrap();
        let res = hash_file_sha256(tmp.to_string_lossy().as_ref()).unwrap();
        let _ = fs::remove_file(&tmp);
        // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
        assert_eq!(
            res.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(res.virustotal_url.ends_with(&res.sha256));
    }
}
