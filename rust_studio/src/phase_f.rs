use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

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
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !err.is_empty() {
            err
        } else if !stdout.is_empty() {
            stdout
        } else {
            "Operación fallida (verifica permisos de Administrador).".into()
        })
    }
}

// ============================================================================
// 1. DNS BENCHMARK & 1-CLICK FAST DNS SWITCHER
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct DnsServerResult {
    pub preset: String,
    pub name: String,
    pub primary: String,
    pub secondary: String,
    pub tag: String,
    pub avg_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub reachable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DnsBenchmarkReport {
    pub active_adapter: String,
    pub current_dns: Vec<String>,
    pub recommended: String,
    pub servers: Vec<DnsServerResult>,
}

fn measure_dns_latency_ms(ip: &str) -> (Option<f64>, Option<f64>) {
    // Intento 1: ping.exe (3 paquetes para calcular latencia promedio + jitter)
    if let Ok(out) = Command::new("ping.exe")
        .args(["-n", "3", "-w", "900", ip])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        let mut samples: Vec<f64> = Vec::new();
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            if !lower.contains("ttl=") {
                continue;
            }
            for token in lower.split_whitespace() {
                if token.ends_with("ms") {
                    if let Some(pos) = token.find('<') {
                        let num_str = token[pos + 1..].trim_end_matches("ms");
                        if num_str.parse::<f64>().is_ok() {
                            samples.push(0.5);
                        }
                    } else if let Some(pos) = token.find('=') {
                        let num_str = token[pos + 1..].trim_end_matches("ms");
                        if let Ok(val) = num_str.parse::<f64>() {
                            samples.push(val);
                        }
                    }
                }
            }
        }
        if !samples.is_empty() {
            let avg = samples.iter().sum::<f64>() / samples.len() as f64;
            let jitter = if samples.len() >= 2 {
                let diffs: f64 = samples.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
                Some(((diffs / (samples.len() - 1) as f64) * 10.0).round() / 10.0)
            } else {
                Some(0.0)
            };
            return (Some((avg * 10.0).round() / 10.0), jitter);
        }
    }

    // Intento 2 (fallback si ICMP está bloqueado): TCP handshake puerto 53
    if let Ok(addr) = format!("{}:53", ip).parse::<SocketAddr>() {
        let start = Instant::now();
        if TcpStream::connect_timeout(&addr, Duration::from_millis(900)).is_ok() {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            return (Some((ms * 10.0).round() / 10.0), Some(0.0));
        }
    }

    (None, None)
}

#[derive(Deserialize)]
struct PsActiveDns {
    adapter: Option<String>,
    servers: Option<serde_json::Value>,
}

fn get_active_dns_info() -> (String, Vec<String>) {
    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
$a = Get-NetAdapter | Where-Object { $_.Status -eq 'Up' -and $_.InterfaceDescription -notmatch 'Loopback|Virtual|vEthernet|Hyper-V|WSL|Bluetooth' } | Sort-Object LinkSpeed -Descending | Select-Object -First 1
if (-not $a) { $a = Get-NetAdapter | Where-Object { $_.Status -eq 'Up' } | Select-Object -First 1 }
if ($a) {
    $dns = @((Get-DnsClientServerAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4).ServerAddresses)
    [PSCustomObject]@{ adapter = [string]$a.Name; servers = $dns } | ConvertTo-Json -Compress
}
"#;
    if let Ok(raw) = run_ps(ps) {
        if let Ok(parsed) = serde_json::from_str::<PsActiveDns>(&raw) {
            let adapter = parsed.adapter.unwrap_or_else(|| "Desconocido".into());
            let servers = match parsed.servers {
                Some(serde_json::Value::Array(arr)) => arr
                    .into_iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect(),
                Some(serde_json::Value::String(s)) if !s.is_empty() => vec![s],
                _ => Vec::new(),
            };
            return (adapter, servers);
        }
    }
    ("Desconocido".into(), Vec::new())
}

pub fn benchmark_dns_servers() -> DnsBenchmarkReport {
    let presets: Vec<(&str, &str, &str, &str, &str)> = vec![
        ("cloudflare", "Cloudflare", "1.1.1.1", "1.0.0.1", "Velocidad / Privacidad"),
        ("google", "Google Public DNS", "8.8.8.8", "8.8.4.4", "Estabilidad Global"),
        ("quad9", "Quad9 Security", "9.9.9.9", "149.112.112.112", "Bloqueo Malware"),
        ("adguard", "AdGuard DNS", "94.140.14.14", "94.140.15.15", "Bloqueo Anuncios"),
        ("opendns", "OpenDNS Home", "208.67.222.222", "208.67.220.220", "Cisco / Filtrado"),
    ];

    let active_handle = thread::spawn(get_active_dns_info);

    let handles: Vec<_> = presets
        .into_iter()
        .map(|(preset, name, primary, secondary, tag)| {
            let preset_s = preset.to_string();
            let name_s = name.to_string();
            let primary_s = primary.to_string();
            let secondary_s = secondary.to_string();
            let tag_s = tag.to_string();
            thread::spawn(move || {
                let (avg_ms, jitter_ms) = measure_dns_latency_ms(&primary_s);
                DnsServerResult {
                    preset: preset_s,
                    name: name_s,
                    primary: primary_s,
                    secondary: secondary_s,
                    tag: tag_s,
                    reachable: avg_ms.is_some(),
                    avg_ms,
                    jitter_ms,
                }
            })
        })
        .collect();

    let mut servers: Vec<DnsServerResult> = handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .collect();

    servers.sort_by(|a, b| match (a.avg_ms, b.avg_ms) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });

    let recommended = servers
        .iter()
        .find(|s| s.reachable)
        .map(|s| s.preset.clone())
        .unwrap_or_else(|| "cloudflare".into());

    let (active_adapter, current_dns) = active_handle
        .join()
        .unwrap_or_else(|_| ("Desconocido".into(), Vec::new()));

    DnsBenchmarkReport {
        active_adapter,
        current_dns,
        recommended,
        servers,
    }
}

fn validate_custom_ipv4(ip: &str) -> Result<String, String> {
    let parsed = Ipv4Addr::from_str(ip.trim())
        .map_err(|_| format!("Dirección IPv4 no válida: '{}'", ip.trim()))?;
    if parsed.is_unspecified() || parsed.is_broadcast() || parsed.is_multicast() {
        return Err(format!("Dirección IPv4 no permitida para DNS: {}", parsed));
    }
    Ok(parsed.to_string())
}

pub fn set_system_dns(
    preset: &str,
    custom_primary: Option<&str>,
    custom_secondary: Option<&str>,
) -> Result<String, String> {
    let key = preset.trim().to_ascii_lowercase();
    let (label, addrs): (String, Option<(String, Option<String>)>) = match key.as_str() {
        "cloudflare" => ("Cloudflare (1.1.1.1 / 1.0.0.1)".into(), Some(("1.1.1.1".into(), Some("1.0.0.1".into())))),
        "google" => ("Google Public DNS (8.8.8.8 / 8.8.4.4)".into(), Some(("8.8.8.8".into(), Some("8.8.4.4".into())))),
        "quad9" => ("Quad9 Security (9.9.9.9 / 149.112.112.112)".into(), Some(("9.9.9.9".into(), Some("149.112.112.112".into())))),
        "adguard" => ("AdGuard DNS (94.140.14.14 / 94.140.15.15)".into(), Some(("94.140.14.14".into(), Some("94.140.15.15".into())))),
        "opendns" => ("OpenDNS Home (208.67.222.222 / 208.67.220.220)".into(), Some(("208.67.222.222".into(), Some("208.67.220.220".into())))),
        "auto" | "dhcp" => ("Automático (DHCP del Router)".into(), None),
        "custom" => {
            let p_raw = custom_primary.unwrap_or("").trim();
            if p_raw.is_empty() {
                return Err("Indica al menos una IP DNS primaria válida (ej: 1.1.1.1).".into());
            }
            let p = validate_custom_ipv4(p_raw)?;
            let s = match custom_secondary.map(|x| x.trim()).filter(|x| !x.is_empty()) {
                Some(sec) => Some(validate_custom_ipv4(sec)?),
                None => None,
            };
            let lbl = match &s {
                Some(sec) => format!("Personalizado ({} / {})", p, sec),
                None => format!("Personalizado ({})", p),
            };
            (lbl, Some((p, s)))
        }
        _ => {
            return Err(
                "Preset DNS no válido. Opciones: cloudflare, google, quad9, adguard, opendns, custom o auto."
                    .into(),
            )
        }
    };

    let apply_cmd = match addrs {
        Some((p, Some(s))) => format!(
            "Set-DnsClientServerAddress -InterfaceIndex $a.ifIndex -ServerAddresses @('{}','{}') -ErrorAction Stop",
            p, s
        ),
        Some((p, None)) => format!(
            "Set-DnsClientServerAddress -InterfaceIndex $a.ifIndex -ServerAddresses @('{}') -ErrorAction Stop",
            p
        ),
        None => "Set-DnsClientServerAddress -InterfaceIndex $a.ifIndex -ResetServerAddresses -ErrorAction Stop".into(),
    };

    let ps = format!(
        r#"
$ErrorActionPreference='Stop'
$a = Get-NetAdapter | Where-Object {{ $_.Status -eq 'Up' -and $_.InterfaceDescription -notmatch 'Loopback|Virtual|vEthernet|Hyper-V|WSL|Bluetooth' }} | Sort-Object LinkSpeed -Descending | Select-Object -First 1
if (-not $a) {{ $a = Get-NetAdapter | Where-Object {{ $_.Status -eq 'Up' }} | Select-Object -First 1 }}
if (-not $a) {{ throw 'No se encontró ningún adaptador de red activo (Up).' }}
{}
Clear-DnsClientCache -ErrorAction SilentlyContinue
Write-Output $a.Name
"#,
        apply_cmd
    );

    let adapter = run_ps(&ps)?;
    Ok(format!(
        "DNS cambiado a {} en adaptador '{}' y caché DNS limpiada.",
        label, adapter
    ))
}

// ============================================================================
// 2. WINDOWS SYSTEM RESTORE POINTS
// ============================================================================
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestorePointItem {
    pub sequence_number: u32,
    pub description: String,
    pub creation_time: String,
    pub restore_type: String,
}

static RESTORE_CACHE: OnceLock<Mutex<Option<(Instant, Vec<RestorePointItem>)>>> = OnceLock::new();

pub fn list_restore_points(force: bool) -> Vec<RestorePointItem> {
    let cache = RESTORE_CACHE.get_or_init(|| Mutex::new(None));
    if !force {
        if let Ok(g) = cache.lock() {
            if let Some((ts, ref list)) = *g {
                if ts.elapsed() < Duration::from_secs(60) {
                    return list.clone();
                }
            }
        }
    }

    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
$pts = @(Get-ComputerRestorePoint | Sort-Object SequenceNumber -Descending | Select-Object -First 25)
$out = foreach ($p in $pts) {
    $dt = try { [Management.ManagementDateTimeConverter]::ToDateTime($p.CreationTime).ToString('yyyy-MM-dd HH:mm') } catch { [string]$p.CreationTime }
    $t = switch ([int]$p.RestorePointType) {
        0 { 'Instalación de App' }
        1 { 'Desinstalación de App' }
        10 { 'Instalación de Driver' }
        12 { 'Cambio de Configuración' }
        13 { 'Operación Cancelada' }
        default { "Sistema ($($p.RestorePointType))" }
    }
    [PSCustomObject]@{
        sequence_number = [uint32]$p.SequenceNumber
        description = [string]$p.Description
        creation_time = $dt
        restore_type = $t
    }
}
if ($out) { @($out) | ConvertTo-Json -Compress } else { '[]' }
"#;

    let result = match run_ps(ps) {
        Ok(s) if !s.is_empty() => {
            if let Ok(list) = serde_json::from_str::<Vec<RestorePointItem>>(&s) {
                list
            } else if let Ok(single) = serde_json::from_str::<RestorePointItem>(&s) {
                vec![single]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    };

    if let Ok(mut g) = cache.lock() {
        *g = Some((Instant::now(), result.clone()));
    }
    result
}

pub fn create_restore_point(description: &str) -> Result<String, String> {
    let cleaned: String = description
        .trim()
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '`' | '$' | ';' | '\r' | '\n' | '\0'))
        .take(96)
        .collect();
    let safe_desc = if cleaned.is_empty() {
        "Valkyrie-PC Punto de Restauración".to_string()
    } else {
        cleaned
    };

    let ps = format!(
        r#"
$ErrorActionPreference='Stop'
Enable-ComputerRestore -Drive "$env:SystemDrive\" -ErrorAction SilentlyContinue
Checkpoint-Computer -Description '{}' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop
Write-Output 'OK'
"#,
        safe_desc
    );

    run_ps(&ps)?;
    if let Some(cache) = RESTORE_CACHE.get() {
        if let Ok(mut g) = cache.lock() {
            *g = None;
        }
    }
    Ok(format!(
        "Punto de restauración creado correctamente: '{}'.",
        safe_desc
    ))
}

// ============================================================================
// 3. FULL HARDWARE SPEC SHEET (UNIVERSAL PC DIAGNOSTICS)
// ============================================================================
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RamModuleInfo {
    pub manufacturer: String,
    pub capacity_gb: f64,
    pub speed_mhz: u32,
    pub form_factor: String,
    pub slot: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuSpecInfo {
    pub name: String,
    pub vram_gb: f64,
    pub driver_version: String,
    pub resolution: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskSpecInfo {
    pub model: String,
    pub size_gb: f64,
    pub media_type: String,
    pub interface_type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HardwareSpecSheet {
    pub hostname: String,
    pub cpu: String,
    pub motherboard: String,
    pub bios: String,
    pub os: String,
    pub os_name: String,
    pub os_version: String,
    pub os_build: String,
    pub os_arch: String,
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub cpu_threads: u32,
    pub cpu_max_mhz: u32,
    pub motherboard_manufacturer: String,
    pub motherboard_product: String,
    pub bios_vendor: String,
    pub bios_version: String,
    pub bios_date: String,
    pub ram_total_gb: f64,
    pub ram_modules: Vec<RamModuleInfo>,
    pub gpus: Vec<GpuSpecInfo>,
    pub disks: Vec<DiskSpecInfo>,
}

fn parse_array_or_single<T: for<'de> Deserialize<'de>>(val: Option<&serde_json::Value>) -> Vec<T> {
    match val {
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| serde_json::from_value::<T>(v.clone()).ok())
            .collect(),
        Some(obj @ serde_json::Value::Object(_)) => {
            serde_json::from_value::<T>(obj.clone()).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

pub fn get_hardware_spec_sheet() -> HardwareSpecSheet {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue'
$os = Get-CimInstance Win32_OperatingSystem | Select-Object -First 1
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$mb = Get-CimInstance Win32_BaseBoard | Select-Object -First 1
$bios = Get-CimInstance Win32_BIOS | Select-Object -First 1

$ramRaw = @(Get-CimInstance Win32_PhysicalMemory)
$ramTotal = [math]::Round((($ramRaw | Measure-Object -Property Capacity -Sum).Sum) / 1GB, 1)
$ramMods = @(foreach ($m in $ramRaw) {
    $ff = switch ([int]$m.FormFactor) {
        8 { 'DIMM' }
        12 { 'SO-DIMM' }
        default { 'RAM' }
    }
    $spd = if ($m.ConfiguredClockSpeed -gt 0) { [uint32]$m.ConfiguredClockSpeed } else { [uint32]$m.Speed }
    [PSCustomObject]@{
        manufacturer = if ($m.Manufacturer) { ([string]$m.Manufacturer).Trim() } else { 'Genérico' }
        capacity_gb = [math]::Round(([double]$m.Capacity) / 1GB, 1)
        speed_mhz = $spd
        form_factor = $ff
        slot = if ($m.DeviceLocator) { ([string]$m.DeviceLocator).Trim() } else { 'Slot' }
    }
})

$vramMap = @{}
Get-ChildItem 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction SilentlyContinue | ForEach-Object {
    try {
        $props = Get-ItemProperty -Path $_.PSPath -ErrorAction SilentlyContinue
        $qw = $props.'HardwareInformation.qwMemorySize'
        if ($qw -and ([uint64]$qw -gt 0)) {
            $desc = if ($props.DriverDesc) { ([string]$props.DriverDesc).Trim().ToLowerInvariant() } else { '' }
            if ($desc -and (-not $vramMap.ContainsKey($desc) -or [uint64]$qw -gt $vramMap[$desc])) {
                $vramMap[$desc] = [uint64]$qw
            }
        }
    } catch {}
}

$gpus = @(foreach ($g in @(Get-CimInstance Win32_VideoController)) {
    $res = if ($g.CurrentHorizontalResolution -and $g.CurrentVerticalResolution) {
        "$($g.CurrentHorizontalResolution)x$($g.CurrentVerticalResolution) @ $($g.CurrentRefreshRate)Hz"
    } else { 'N/A' }
    $gKey = ([string]$g.Name).Trim().ToLowerInvariant()
    $vramBytes = if ($vramMap.ContainsKey($gKey)) { [double]$vramMap[$gKey] } else { [double]$g.AdapterRAM }
    [PSCustomObject]@{
        name = [string]$g.Name
        vram_gb = [math]::Round($vramBytes / 1GB, 1)
        driver_version = if ($g.DriverVersion) { [string]$g.DriverVersion } else { 'N/A' }
        resolution = $res
    }
})

$disks = @(foreach ($d in @(Get-CimInstance Win32_DiskDrive)) {
    [PSCustomObject]@{
        model = if ($d.Model) { ([string]$d.Model).Trim() } else { 'Disco' }
        size_gb = [math]::Round(([double]$d.Size) / 1GB, 1)
        media_type = if ($d.MediaType) { [string]$d.MediaType } else { 'Fixed' }
        interface_type = if ($d.InterfaceType) { [string]$d.InterfaceType } else { 'N/A' }
    }
})

$biosDate = try { ([datetime]$bios.ReleaseDate).ToString('yyyy-MM-dd') } catch { [string]$bios.ReleaseDate }

[PSCustomObject]@{
    hostname = [string]$os.CSName
    os_name = ([string]$os.Caption).Trim()
    os_version = [string]$os.Version
    os_build = [string]$os.BuildNumber
    os_arch = [string]$os.OSArchitecture
    cpu_name = ([string]$cpu.Name).Trim()
    cpu_cores = [uint32]$cpu.NumberOfCores
    cpu_threads = [uint32]$cpu.NumberOfLogicalProcessors
    cpu_max_mhz = [uint32]$cpu.MaxClockSpeed
    motherboard_manufacturer = if ($mb.Manufacturer) { ([string]$mb.Manufacturer).Trim() } else { 'N/A' }
    motherboard_product = if ($mb.Product) { ([string]$mb.Product).Trim() } else { 'N/A' }
    bios_vendor = if ($bios.Manufacturer) { ([string]$bios.Manufacturer).Trim() } else { 'N/A' }
    bios_version = if ($bios.SMBIOSBIOSVersion) { ([string]$bios.SMBIOSBIOSVersion).Trim() } else { 'N/A' }
    bios_date = $biosDate
    ram_total_gb = $ramTotal
    ram_modules = $ramMods
    gpus = $gpus
    disks = $disks
} | ConvertTo-Json -Depth 4 -Compress
"#;

    let raw = match run_ps(ps) {
        Ok(s) if !s.is_empty() => s,
        _ => return HardwareSpecSheet::default(),
    };

    let v: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(val) => val,
        Err(_) => return HardwareSpecSheet::default(),
    };

    let str_field = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .unwrap_or("N/A")
            .to_string()
    };

    let cpu_name = str_field("cpu_name");
    let cpu_cores = v.get("cpu_cores").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let cpu_threads = v.get("cpu_threads").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let cpu_max_mhz = v.get("cpu_max_mhz").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let mb_mfg = str_field("motherboard_manufacturer");
    let mb_prod = str_field("motherboard_product");
    let bios_vendor = str_field("bios_vendor");
    let bios_version = str_field("bios_version");
    let bios_date = str_field("bios_date");
    let os_name = str_field("os_name");
    let os_version = str_field("os_version");
    let os_build = str_field("os_build");
    let os_arch = str_field("os_arch");

    HardwareSpecSheet {
        hostname: str_field("hostname"),
        cpu: format!(
            "{} ({} núcleos / {} hilos @ {} MHz)",
            cpu_name, cpu_cores, cpu_threads, cpu_max_mhz
        ),
        motherboard: format!("{} {}", mb_mfg, mb_prod).trim().to_string(),
        bios: format!("{} {} ({})", bios_vendor, bios_version, bios_date),
        os: format!("{} ({}, Build {})", os_name, os_arch, os_build),
        os_name,
        os_version,
        os_build,
        os_arch,
        cpu_name,
        cpu_cores,
        cpu_threads,
        cpu_max_mhz,
        motherboard_manufacturer: mb_mfg,
        motherboard_product: mb_prod,
        bios_vendor,
        bios_version,
        bios_date,
        ram_total_gb: v.get("ram_total_gb").and_then(|x| x.as_f64()).unwrap_or(0.0),
        ram_modules: parse_array_or_single(v.get("ram_modules")),
        gpus: parse_array_or_single(v.get("gpus")),
        disks: parse_array_or_single(v.get("disks")),
    }
}

// ============================================================================
// 4. POWER & HIBERNATE MANAGER
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct PowerFeaturesStatus {
    pub hibernation_enabled: bool,
    pub hiberfile_size_gb: f64,
    pub fast_startup_enabled: bool,
    pub ultimate_plan: bool,
    pub ultimate_plan_unlocked: bool,
    pub active_power_plan: String,
}

fn read_powercfg_list() -> String {
    Command::new("powercfg")
        .arg("/list")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

fn find_ultimate_plan_guid(powercfg_output: &str) -> Option<String> {
    for line in powercfg_output.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("ultimate performance")
            || lower.contains("máximo rendimiento")
            || lower.contains("maximo rendimiento")
            || lower.contains("e9a42b02-d5df-448d-aa00-03f14749eb61")
        {
            for tok in line.split_whitespace() {
                if tok.len() == 36 && tok.chars().filter(|&c| c == '-').count() == 4 {
                    return Some(tok.to_string());
                }
            }
        }
    }
    None
}

pub fn get_power_features() -> PowerFeaturesStatus {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    let hibernation_enabled = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Power")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("HibernateEnabled").ok())
        .map(|v| v != 0)
        .unwrap_or(false);

    let hiberfile_size_gb = std::fs::metadata(r"C:\hiberfil.sys")
        .map(|m| ((m.len() as f64 / (1024.0 * 1024.0 * 1024.0)) * 100.0).round() / 100.0)
        .unwrap_or(0.0);

    let fast_startup_enabled = hklm
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("HiberbootEnabled").ok())
        .map(|v| v != 0)
        .unwrap_or(false);

    let list_out = read_powercfg_list();
    let ultimate_plan_unlocked = find_ultimate_plan_guid(&list_out).is_some();

    let mut active_power_plan = "Equilibrado".to_string();
    for line in list_out.lines() {
        if line.trim_end().ends_with('*') {
            if let (Some(start), Some(end)) = (line.find('('), line.rfind(')')) {
                if end > start + 1 {
                    active_power_plan = line[start + 1..end].trim().to_string();
                }
            }
        }
    }

    PowerFeaturesStatus {
        hibernation_enabled,
        hiberfile_size_gb,
        fast_startup_enabled,
        ultimate_plan: ultimate_plan_unlocked,
        ultimate_plan_unlocked,
        active_power_plan,
    }
}

pub fn set_power_feature(feature: &str, enable: bool) -> Result<String, String> {
    match feature.trim().to_ascii_lowercase().as_str() {
        "hibernation" => {
            let arg = if enable { "on" } else { "off" };
            let out = Command::new("powercfg")
                .args(["/h", arg])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Error ejecutando powercfg: {}", e))?;
            if out.status.success() {
                Ok(if enable {
                    "Hibernación de Windows habilitada.".into()
                } else {
                    "Hibernación deshabilitada y archivo hiberfil.sys eliminado (espacio en C: liberado).".into()
                })
            } else {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                Err(if err.is_empty() {
                    "No se pudo cambiar la hibernación (requiere ejecutar como Administrador).".into()
                } else {
                    err
                })
            }
        }

        "fast_startup" => {
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let key = hklm
                .open_subkey_with_flags(
                    r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
                    KEY_SET_VALUE,
                )
                .map_err(|e| {
                    format!(
                        "No se pudo abrir la clave de Inicio Rápido (requiere Administrador): {}",
                        e
                    )
                })?;
            let val: u32 = if enable { 1 } else { 0 };
            key.set_value("HiberbootEnabled", &val)
                .map_err(|e| format!("Error escribiendo HiberbootEnabled: {}", e))?;
            Ok(if enable {
                "Inicio Rápido (Fast Startup) habilitado.".into()
            } else {
                "Inicio Rápido (Fast Startup) deshabilitado (apagado completo limpio).".into()
            })
        }

        "ultimate_plan" => {
            if enable {
                let list_before = read_powercfg_list();
                let guid = if let Some(existing) = find_ultimate_plan_guid(&list_before) {
                    existing
                } else {
                    let dup = Command::new("powercfg")
                        .args(["-duplicatescheme", "e9a42b02-d5df-448d-aa00-03f14749eb61"])
                        .creation_flags(CREATE_NO_WINDOW)
                        .output()
                        .map_err(|e| format!("Error desbloqueando plan Ultimate: {}", e))?;
                    if !dup.status.success() {
                        let err = String::from_utf8_lossy(&dup.stderr).trim().to_string();
                        return Err(if err.is_empty() {
                            "No se pudo desbloquear el plan Máximo Rendimiento (requiere Administrador).".into()
                        } else {
                            err
                        });
                    }
                    let dup_out = String::from_utf8_lossy(&dup.stdout).to_string();
                    find_ultimate_plan_guid(&dup_out)
                        .or_else(|| find_ultimate_plan_guid(&read_powercfg_list()))
                        .ok_or_else(|| {
                            "Plan duplicado pero no se pudo localizar su GUID.".to_string()
                        })?
                };

                let act = Command::new("powercfg")
                    .args(["/setactive", &guid])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Error activando plan Ultimate: {}", e))?;
                if act.status.success() {
                    Ok(format!(
                        "Plan Máximo Rendimiento (Ultimate Performance) desbloqueado y activado ({}).",
                        guid
                    ))
                } else {
                    Ok(format!(
                        "Plan Máximo Rendimiento desbloqueado ({}).",
                        guid
                    ))
                }
            } else {
                let act = Command::new("powercfg")
                    .args(["/setactive", "381b4222-f694-41f0-9685-ff5bb260df5e"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Error restaurando plan Equilibrado: {}", e))?;
                if act.status.success() {
                    Ok("Plan de energía restaurado a Equilibrado.".into())
                } else {
                    Err("No se pudo cambiar al plan Equilibrado.".into())
                }
            }
        }

        _ => Err(
            "Función de energía no válida. Usa: hibernation, fast_startup o ultimate_plan.".into(),
        ),
    }
}
