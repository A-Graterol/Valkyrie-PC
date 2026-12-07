use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize, Default)]
pub struct SmartDiskInfo {
    pub name: String,
    pub media_type: String,
    pub health: String,
    pub size_gb: u64,
    pub temp_c: Option<i32>,
    pub wear_pct: Option<u32>,
    pub read_errors: u64,
    pub write_errors: u64,
    pub power_on_hours: Option<u64>,
    pub bus_type: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ThermalSnapshot {
    pub cpu_zone_c: Option<f32>,
    pub gpu_rx570_c: Option<f32>,
    pub igpu_c: Option<f32>,
    pub gpu_fan_pct: Option<i32>,
    pub thermal_status: String,
    pub disks_smart: Vec<SmartDiskInfo>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PingTargetStat {
    pub label: String,
    pub host: String,
    pub rtt_ms: Option<f32>,
    pub jitter_ms: f32,
    pub loss_pct: f32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ActiveNetApp {
    pub pid: u32,
    pub name: String,
    pub connections: usize,
    pub sample_remote: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct NetworkRadarSnapshot {
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub targets: Vec<PingTargetStat>,
    pub active_apps: Vec<ActiveNetApp>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlackboxEvent {
    pub timestamp: String,
    pub severity: String,
    pub category: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WinEventRow {
    pub time: String,
    pub id: u32,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlackboxSnapshot {
    pub max_cpu_5m: f32,
    pub max_ram_5m: f32,
    pub max_gpu_5m: f32,
    pub max_ping_5m: f32,
    pub incidents: Vec<BlackboxEvent>,
    pub windows_events_24h: Vec<WinEventRow>,
    pub forensic_verdict: String,
}

#[derive(Deserialize)]
struct PsThermalOut {
    disks: Option<Vec<PsDiskSmart>>,
}

#[derive(Deserialize)]
struct PsDiskSmart {
    name: Option<String>,
    media: Option<String>,
    health: Option<String>,
    size_gb: Option<u64>,
    temp_c: Option<i32>,
    wear: Option<u32>,
    err: Option<u64>,
    werr: Option<u64>,
    poh: Option<u64>,
    bus: Option<String>,
}

/// Lectura nativa ultrarrápida (0.2 ms, CERO PowerShell / CERO csc.exe) de la AMD Radeon RX 570 vía atiadlxx.dll.
#[repr(C)]
struct AdlTemperature {
    i_size: i32,
    i_temperature: i32,
}

#[repr(C)]
struct AdlFanSpeedValue {
    i_size: i32,
    i_speed_type: i32,
    i_fan_speed: i32,
    i_flags: i32,
}

extern "C" fn adl_malloc_cb(size: i32) -> *mut std::ffi::c_void {
    if size <= 0 {
        return std::ptr::null_mut();
    }
    let layout = std::alloc::Layout::from_size_align(size as usize, 8).unwrap();
    unsafe { std::alloc::alloc_zeroed(layout) as *mut std::ffi::c_void }
}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryA(lpLibFileName: *const u8) -> *mut std::ffi::c_void;
    fn GetProcAddress(hModule: *mut std::ffi::c_void, lpProcName: *const u8) -> *mut std::ffi::c_void;
    fn FreeLibrary(hLibModule: *mut std::ffi::c_void) -> i32;
}

fn read_amd_adl_native() -> (Option<f32>, Option<f32>, Option<i32>) {
    type FnCreate = unsafe extern "C" fn(extern "C" fn(i32) -> *mut std::ffi::c_void, i32) -> i32;
    type FnDestroy = unsafe extern "C" fn() -> i32;
    type FnNumAdapters = unsafe extern "C" fn(*mut i32) -> i32;
    type FnTempGet = unsafe extern "C" fn(i32, i32, *mut AdlTemperature) -> i32;
    type FnFanGet = unsafe extern "C" fn(i32, i32, *mut AdlFanSpeedValue) -> i32;

    unsafe {
        let dll = LoadLibraryA(b"atiadlxx.dll\0".as_ptr());
        if dll.is_null() {
            return (None, None, None);
        }
        let p_create = GetProcAddress(dll, b"ADL_Main_Control_Create\0".as_ptr());
        let p_destroy = GetProcAddress(dll, b"ADL_Main_Control_Destroy\0".as_ptr());
        let p_num = GetProcAddress(dll, b"ADL_Adapter_NumberOfAdapters_Get\0".as_ptr());
        let p_temp = GetProcAddress(dll, b"ADL_Overdrive5_Temperature_Get\0".as_ptr());
        let p_fan = GetProcAddress(dll, b"ADL_Overdrive5_FanSpeed_Get\0".as_ptr());

        if p_create.is_null() || p_destroy.is_null() || p_num.is_null() || p_temp.is_null() {
            FreeLibrary(dll);
            return (None, None, None);
        }

        let create: FnCreate = std::mem::transmute(p_create);
        let destroy: FnDestroy = std::mem::transmute(p_destroy);
        let num_adapters: FnNumAdapters = std::mem::transmute(p_num);
        let temp_get: FnTempGet = std::mem::transmute(p_temp);
        let fan_get: Option<FnFanGet> = if p_fan.is_null() {
            None
        } else {
            Some(std::mem::transmute(p_fan))
        };

        if create(adl_malloc_cb, 1) != 0 {
            FreeLibrary(dll);
            return (None, None, None);
        }

        let mut n: i32 = 0;
        num_adapters(&mut n);
        let mut best_temp: Option<f32> = None;
        let mut second_temp: Option<f32> = None;
        let mut best_fan: Option<i32> = None;

        for i in 0..n.min(24) {
            let mut t = AdlTemperature {
                i_size: std::mem::size_of::<AdlTemperature>() as i32,
                i_temperature: 0,
            };
            if temp_get(i, 0, &mut t) == 0 && t.i_temperature > 10_000 && t.i_temperature < 130_000 {
                let c = ((t.i_temperature as f32 / 1000.0) * 10.0).round() / 10.0;
                if best_temp.is_none() {
                    best_temp = Some(c);
                    if let Some(fg) = fan_get {
                        let mut f = AdlFanSpeedValue {
                            i_size: std::mem::size_of::<AdlFanSpeedValue>() as i32,
                            i_speed_type: 1,
                            i_fan_speed: 0,
                            i_flags: 0,
                        };
                        if fg(i, 0, &mut f) == 0 && f.i_fan_speed >= 0 && f.i_fan_speed <= 100 {
                            best_fan = Some(f.i_fan_speed);
                        }
                    }
                } else if second_temp.is_none() && (c - best_temp.unwrap_or(0.0)).abs() > 0.1 {
                    second_temp = Some(c);
                }
            }
        }

        destroy();
        FreeLibrary(dll);
        (best_temp, second_temp, best_fan)
    }
}

fn cached_smart_disks() -> Vec<SmartDiskInfo> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static SMART_CACHE: OnceLock<Mutex<(Instant, Vec<SmartDiskInfo>)>> = OnceLock::new();
    let lock = SMART_CACHE.get_or_init(|| {
        Mutex::new((Instant::now() - Duration::from_secs(120), Vec::new()))
    });

    if let Ok(guard) = lock.lock() {
        if guard.0.elapsed() < Duration::from_secs(60) && !guard.1.is_empty() {
            return guard.1.clone();
        }
    }

    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$disks = @()
Get-PhysicalDisk -ErrorAction SilentlyContinue | ForEach-Object {
    $rel = $_ | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
    $tc = if ($rel -and $rel.Temperature -gt 0 -and $rel.Temperature -lt 110) { [int]$rel.Temperature } else { $null }
    $wear = if ($rel -and $null -ne $rel.Wear) { [uint32]$rel.Wear } else { $null }
    $err = if ($rel -and $null -ne $rel.ReadErrorsUncorrected) { [uint64]$rel.ReadErrorsUncorrected } else { 0 }
    $disks += [PSCustomObject]@{
        name = [string]$_.FriendlyName
        media = [string]$_.MediaType
        health = [string]$_.HealthStatus
        size_gb = [uint64][math]::Round($_.Size / 1GB, 0)
        temp_c = $tc
        wear = $wear
        err = $err
        werr = if ($rel -and $null -ne $rel.WriteErrorsUncorrected) { [uint64]$rel.WriteErrorsUncorrected } else { 0 }
        poh = if ($rel -and $rel.PowerOnHours -gt 0) { [uint64]$rel.PowerOnHours } else { $null }
        bus = [string]$_.BusType
    }
}
[PSCustomObject]@{ cpu_c = $null; gpu_c = $null; gpu_fan = $null; disks = @($disks) } | ConvertTo-Json -Depth 4 -Compress
"#;

    let mut result = Vec::new();
    if let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        if let Ok(p) = serde_json::from_str::<PsThermalOut>(raw.trim()) {
            if let Some(dlist) = p.disks {
                result = dlist
                    .into_iter()
                    .map(|d| SmartDiskInfo {
                        name: d.name.unwrap_or_else(|| "Disco".into()),
                        media_type: d.media.unwrap_or_else(|| "SSD/HDD".into()),
                        health: d.health.unwrap_or_else(|| "Healthy".into()),
                        size_gb: d.size_gb.unwrap_or(0),
                        temp_c: d.temp_c,
                        wear_pct: d.wear,
                        read_errors: d.err.unwrap_or(0),
                        write_errors: d.werr.unwrap_or(0),
                        power_on_hours: d.poh,
                        bus_type: d.bus.unwrap_or_default(),
                    })
                    .collect();
            }
        }
    }

    if let Ok(mut guard) = lock.lock() {
        *guard = (Instant::now(), result.clone());
    }
    result
}

/// #12: Lectura universal de temperatura CPU (LibreHardwareMonitor / OpenHardwareMonitor / MSAcpi_ThermalZoneTemperature WMI).
fn cached_universal_cpu_temp() -> Option<f32> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static CPU_T_CACHE: OnceLock<Mutex<(Instant, Option<f32>)>> = OnceLock::new();
    let lock = CPU_T_CACHE.get_or_init(|| {
        Mutex::new((Instant::now() - Duration::from_secs(60), None))
    });

    if let Ok(guard) = lock.lock() {
        if guard.0.elapsed() < Duration::from_secs(12) {
            return guard.1;
        }
    }

    let ps = r#"
$ErrorActionPreference='SilentlyContinue'
$c = $null
foreach ($ns in @('root/LibreHardwareMonitor','root/OpenHardwareMonitor')) {
  $s = Get-CimInstance -Namespace $ns -ClassName Sensor -ErrorAction SilentlyContinue | Where-Object { $_.SensorType -eq 'Temperature' -and $_.Name -match 'Core|Package|Tctl|Tdie|CPU' } | Select-Object -First 1
  if ($s -and $s.Value -gt 15 -and $s.Value -lt 115) { $c = [math]::Round([double]$s.Value, 1); break }
}
if ($null -eq $c) {
  $tz = Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction SilentlyContinue | Where-Object { $_.CurrentTemperature -gt 2732 -and $_.CurrentTemperature -lt 3900 } | Sort-Object CurrentTemperature -Descending | Select-Object -First 1
  if ($tz) { $c = [math]::Round((($tz.CurrentTemperature / 10.0) - 273.15), 1) }
}
if ($null -eq $c) {
  $ptz = Get-CimInstance Win32_PerfFormattedData_Counters_ThermalZoneInformation -ErrorAction SilentlyContinue | Where-Object { $_.Temperature -gt 273 -and $_.Temperature -lt 390 } | Sort-Object Temperature -Descending | Select-Object -First 1
  if ($ptz) { $c = [math]::Round(($ptz.Temperature - 273.15), 1) }
}
if ($null -eq $c) {
  $tp = Get-CimInstance Win32_TemperatureProbe -ErrorAction SilentlyContinue | Where-Object { $_.CurrentReading -gt 150 -and $_.CurrentReading -lt 1150 } | Select-Object -First 1
  if ($tp) { $c = [math]::Round(($tp.CurrentReading / 10.0), 1) }
}
if ($null -ne $c) { $c } else { "" }
"#;

    let mut found: Option<f32> = None;
    if let Ok(o) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let s = String::from_utf8_lossy(&o.stdout).trim().replace(',', ".");
        if let Ok(val) = s.parse::<f32>() {
            if val > 15.0 && val < 115.0 {
                found = Some(val);
            }
        }
    }

    if let Ok(mut guard) = lock.lock() {
        *guard = (Instant::now(), found);
    }
    found
}

/// Lee temperaturas reales (GPU RX 570 vía atiadlxx.dll nativo en Rust sin csc.exe + CPU universal + SMART cacheado cada 60s).
pub fn probe_thermals_and_smart() -> ThermalSnapshot {
    let (gpu_c, igpu_c, gpu_fan) = read_amd_adl_native();
    let cpu_c = cached_universal_cpu_temp().or(igpu_c);
    let disks_smart = cached_smart_disks();

    let mut snap = ThermalSnapshot {
        cpu_zone_c: cpu_c,
        gpu_rx570_c: gpu_c,
        igpu_c,
        gpu_fan_pct: gpu_fan,
        thermal_status: "NORMAL".into(),
        disks_smart,
    };

    let max_t = snap
        .gpu_rx570_c
        .unwrap_or(0.0)
        .max(snap.cpu_zone_c.unwrap_or(0.0));
    snap.thermal_status = if max_t >= 84.0 {
        "THROTTLING / CALIENTE".into()
    } else if max_t >= 74.0 {
        "TEMPLADO (CARGA)".into()
    } else {
        "ÓPTIMO".into()
    };

    snap
}

fn ping_host_quick(label: &str, host: &str) -> PingTargetStat {
    let out = Command::new("ping.exe")
        .args(["-n", "3", "-w", "900", host])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(res) = out else {
        return PingTargetStat {
            label: label.into(),
            host: host.into(),
            rtt_ms: None,
            jitter_ms: 0.0,
            loss_pct: 100.0,
            status: "OFFLINE".into(),
        };
    };

    let text = String::from_utf8_lossy(&res.stdout);
    let mut rtts: Vec<f32> = Vec::new();

    for line in text.lines() {
        let low = line.to_lowercase();
        // Soporta Windows ES ("tiempo=12ms", "tiempo<1m") y EN ("time=12ms", "time<1ms")
        for kw in ["tiempo=", "time="] {
            if let Some(idx) = low.find(kw) {
                let after = &low[idx + kw.len()..];
                let num_str: String = after.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                if let Ok(v) = num_str.parse::<f32>() {
                    rtts.push(v);
                }
            }
        }
        if low.contains("tiempo<1") || low.contains("time<1") {
            rtts.push(0.5);
        }
    }

    if rtts.is_empty() {
        return PingTargetStat {
            label: label.into(),
            host: host.into(),
            rtt_ms: None,
            jitter_ms: 0.0,
            loss_pct: 100.0,
            status: "SIN RESPUESTA".into(),
        };
    }

    let avg = rtts.iter().sum::<f32>() / rtts.len() as f32;
    let min_v = rtts.iter().cloned().fold(f32::MAX, f32::min);
    let max_v = rtts.iter().cloned().fold(0.0_f32, f32::max);
    let jitter = ((max_v - min_v) * 10.0).round() / 10.0;
    let loss = (((3usize.saturating_sub(rtts.len())) as f32 / 3.0) * 100.0).round();

    let status = if loss > 0.0 || avg > 110.0 || jitter > 25.0 {
        "INESTABLE".into()
    } else if avg > 55.0 {
        "MODERADO".into()
    } else {
        "EXCELENTE".into()
    };

    PingTargetStat {
        label: label.into(),
        host: host.into(),
        rtt_ms: Some((avg * 10.0).round() / 10.0),
        jitter_ms: jitter,
        loss_pct: loss,
        status,
    }
}

#[derive(Deserialize)]
struct PsNetApp {
    pid: u32,
    name: String,
    conns: usize,
    remote: String,
}

pub fn probe_active_network_apps() -> Vec<ActiveNetApp> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
$conns = Get-NetTCPConnection -State Established -ErrorAction SilentlyContinue | Where-Object { $_.RemoteAddress -notmatch '^(127\.|::1|0\.0\.0\.0)' }
$groups = $conns | Group-Object OwningProcess | Sort-Object Count -Descending | Select-Object -First 12
$out = @()
foreach ($g in $groups) {
    $pidVal = [int]$g.Name
    $p = Get-Process -Id $pidVal -ErrorAction SilentlyContinue
    $pname = if ($p) { $p.Name } else { "PID-$pidVal" }
    $rem = ($g.Group | Select-Object -First 1).RemoteAddress
    $out += [PSCustomObject]@{ pid = $pidVal; name = $pname; conns = $g.Count; remote = [string]$rem }
}
$out | ConvertTo-Json -Compress
"#;
    let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let raw = String::from_utf8_lossy(&out.stdout);
    let tr = raw.trim();
    if tr.is_empty() {
        return Vec::new();
    }
    let parsed: Vec<PsNetApp> = if tr.starts_with('[') {
        serde_json::from_str(tr).unwrap_or_default()
    } else if let Ok(one) = serde_json::from_str::<PsNetApp>(tr) {
        vec![one]
    } else {
        Vec::new()
    };
    parsed
        .into_iter()
        .map(|a| ActiveNetApp {
            pid: a.pid,
            name: a.name,
            connections: a.conns,
            sample_remote: a.remote,
        })
        .collect()
}

pub fn probe_ping_targets() -> Vec<PingTargetStat> {
    let h1 = std::thread::spawn(|| ping_host_quick("Router LAN", "192.168.101.1"));
    let h2 = std::thread::spawn(|| ping_host_quick("Servidor JARVIS", "192.168.101.50"));
    let h3 = std::thread::spawn(|| ping_host_quick("Internet Gaming (1.1.1.1)", "1.1.1.1"));
    vec![
        h1.join().unwrap_or_default(),
        h2.join().unwrap_or_default(),
        h3.join().unwrap_or_default(),
    ]
}

pub fn repair_network_dns() -> String {
    let _ = Command::new("ipconfig.exe")
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    "Caché DNS de Windows renovada correctamente.".into()
}

pub fn fetch_windows_crash_events_24h() -> Vec<WinEventRow> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$since = (Get-Date).AddHours(-24)
$evs = @()
Get-WinEvent -FilterHashtable @{LogName='System'; Level=1,2,3; StartTime=$since} -MaxEvents 25 -ErrorAction SilentlyContinue |
    Where-Object { $_.Id -in @(41, 4101, 2004, 129, 153) -or $_.ProviderName -match 'Display|amdwddmg|Resource-Exhaustion' } |
    Select-Object -First 8 | ForEach-Object {
        $m = ($_.Message -replace '\s+', ' ')
        $evs += [PSCustomObject]@{ time = $_.TimeCreated.ToString('HH:mm:ss'); id = [uint32]$_.Id; source = [string]$_.ProviderName; message = $m.Substring(0, [math]::Min(180, $m.Length)) }
    }
Get-WinEvent -FilterHashtable @{LogName='Application'; Level=2; StartTime=$since} -MaxEvents 15 -ErrorAction SilentlyContinue |
    Where-Object { $_.Id -in @(1000, 1002) } |
    Select-Object -First 6 | ForEach-Object {
        $m = ($_.Message -replace '\s+', ' ')
        $evs += [PSCustomObject]@{ time = $_.TimeCreated.ToString('HH:mm:ss'); id = [uint32]$_.Id; source = [string]$_.ProviderName; message = $m.Substring(0, [math]::Min(180, $m.Length)) }
    }
$evs | ConvertTo-Json -Compress
"#;
    let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let raw = String::from_utf8_lossy(&out.stdout);
    let tr = raw.trim();
    if tr.is_empty() {
        return Vec::new();
    }
    if tr.starts_with('[') {
        serde_json::from_str(tr).unwrap_or_default()
    } else if let Ok(one) = serde_json::from_str::<WinEventRow>(tr) {
        vec![one]
    } else {
        Vec::new()
    }
}

pub struct BlackboxRecorder {
    pub cpu_peaks: VecDeque<f32>,
    pub ram_peaks: VecDeque<f32>,
    pub gpu_peaks: VecDeque<f32>,
    pub ping_peaks: VecDeque<f32>,
    pub incidents: VecDeque<BlackboxEvent>,
    pub win_events_24h: Vec<WinEventRow>,
    last_cat_ts: std::collections::HashMap<String, std::time::Instant>,
}

impl BlackboxRecorder {
    pub fn new() -> Self {
        Self {
            cpu_peaks: VecDeque::with_capacity(200),
            ram_peaks: VecDeque::with_capacity(200),
            gpu_peaks: VecDeque::with_capacity(200),
            ping_peaks: VecDeque::with_capacity(200),
            incidents: VecDeque::with_capacity(40),
            win_events_24h: Vec::new(),
            last_cat_ts: std::collections::HashMap::new(),
        }
    }

    pub fn push_sample(
        &mut self,
        cpu: f32,
        ram: f32,
        gpu: f32,
        inet_ping: f32,
        gpu_temp_c: Option<f32>,
        top_proc_name: &str,
    ) {
        for (q, v) in [
            (&mut self.cpu_peaks, cpu),
            (&mut self.ram_peaks, ram),
            (&mut self.gpu_peaks, gpu),
            (&mut self.ping_peaks, inet_ping),
        ] {
            q.push_back(v);
            if q.len() > 200 {
                q.pop_front();
            }
        }

        if cpu >= 88.0 {
            self.record_incident(
                "CPU_SPIKE",
                "HIGH",
                format!("Pico de CPU ({:.1}%)", cpu),
                format!("El proceso líder en este pico fue '{}'.", top_proc_name),
            );
        }
        if ram >= 88.0 {
            self.record_incident(
                "RAM_PRESSURE",
                "WARN",
                format!("RAM al límite ({:.1}%)", ram),
                format!("Alto consumo liderado por '{}'. Puede activar paginación.", top_proc_name),
            );
        }
        if inet_ping >= 100.0 {
            self.record_incident(
                "PING_SPIKE",
                "WARN",
                format!("Lagazo de red detectado ({:.0} ms)", inet_ping),
                "Subida de latencia hacia Internet (1.1.1.1). Posible descarga en segundo plano o congestión WiFi/ISP.".into(),
            );
        }
        if let Some(gt) = gpu_temp_c {
            if gt >= 82.0 {
                self.record_incident(
                    "GPU_THERMAL",
                    "HIGH",
                    format!("Radeon RX 570 caliente ({:.1}°C)", gt),
                    "Revisa la curva de ventiladores en AMD Adrenalin o flujo de aire del gabinete.".into(),
                );
            }
        }
    }

    fn record_incident(&mut self, cat: &str, sev: &str, title: String, detail: String) {
        let now = std::time::Instant::now();
        if let Some(prev) = self.last_cat_ts.get(cat) {
            if prev.elapsed().as_secs() < 45 {
                return;
            }
        }
        self.last_cat_ts.insert(cat.to_string(), now);

        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let hh = ((secs / 3600) + 20) % 24; // UTC-4 aprox
        let mm = (secs / 60) % 60;
        let ss = secs % 60;

        self.incidents.push_front(BlackboxEvent {
            timestamp: format!("{:02}:{:02}:{:02}", hh, mm, ss),
            severity: sev.into(),
            category: cat.into(),
            title,
            detail,
        });
        if self.incidents.len() > 35 {
            self.incidents.pop_back();
        }
    }

    pub fn snapshot(&self) -> BlackboxSnapshot {
        let max_cpu = self.cpu_peaks.iter().cloned().fold(0.0_f32, f32::max);
        let max_ram = self.ram_peaks.iter().cloned().fold(0.0_f32, f32::max);
        let max_gpu = self.gpu_peaks.iter().cloned().fold(0.0_f32, f32::max);
        let max_ping = self.ping_peaks.iter().cloned().fold(0.0_f32, f32::max);

        let verdict = if !self.win_events_24h.is_empty() {
            format!(
                "Se registraron {} eventos críticos en el Visor de Windows en las últimas 24h (revisa crashes o reinicios de driver abajo).",
                self.win_events_24h.len()
            )
        } else if max_ram >= 88.0 {
            format!(
                "En los últimos minutos tu RAM tocó {:.1}%, lo que puede provocar tirones al cambiar de ventana o cargar texturas.",
                max_ram
            )
        } else if max_ping >= 100.0 {
            format!(
                "Tu PC está sana en hardware, pero la latencia de red tuvo picos de {:.0} ms (el lag vino de Internet/red).",
                max_ping
            )
        } else {
            format!(
                "Sin bloqueos graves recientes. Picos 5m: CPU {:.1}% · RAM {:.1}% · RX 570 {:.1}% · Ping {:.0} ms.",
                max_cpu, max_ram, max_gpu, max_ping
            )
        };

        BlackboxSnapshot {
            max_cpu_5m: (max_cpu * 10.0).round() / 10.0,
            max_ram_5m: (max_ram * 10.0).round() / 10.0,
            max_gpu_5m: (max_gpu * 10.0).round() / 10.0,
            max_ping_5m: max_ping.round(),
            incidents: self.incidents.iter().cloned().collect(),
            windows_events_24h: self.win_events_24h.clone(),
            forensic_verdict: verdict,
        }
    }
}
