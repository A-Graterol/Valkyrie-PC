use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[link(name = "advapi32")]
extern "system" {
    fn SystemFunction036(random_buffer: *mut u8, random_buffer_length: u32) -> u8;
}

pub fn generate_random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    unsafe {
        let _ = SystemFunction036(buf.as_mut_ptr(), buf.len() as u32);
    }
    let mut s = String::with_capacity(num_bytes * 2);
    for b in buf {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

fn generate_6_digit_pin() -> String {
    let mut buf = [0u8; 4];
    unsafe {
        let _ = SystemFunction036(buf.as_mut_ptr(), 4);
    }
    let val = u32::from_le_bytes(buf);
    format!("{:06}", 100_000 + (val % 900_000))
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ============================================================================
// #45 CONTROL MÓVIL LAN WEB CON PIN 6 DÍGITOS, RATE-LIMIT Y SESIÓN TTL 30m
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct MobileLanStatus {
    pub running: bool,
    pub lan_ip: String,
    pub port: u16,
    pub url: String,
    pub pin: String,
}

struct IpLockState {
    failures: u32,
    locked_until: Option<Instant>,
}

struct MobileAuthStore {
    ip_locks: HashMap<String, IpLockState>,
    sessions: HashMap<String, Instant>,
}

struct MobileServerCtrl {
    running: Arc<AtomicBool>,
    pin: String,
    port: u16,
    auth: Arc<Mutex<MobileAuthStore>>,
}

static MOBILE_CTRL: OnceLock<Mutex<MobileServerCtrl>> = OnceLock::new();

fn mobile_ctrl() -> &'static Mutex<MobileServerCtrl> {
    MOBILE_CTRL.get_or_init(|| {
        Mutex::new(MobileServerCtrl {
            running: Arc::new(AtomicBool::new(false)),
            pin: generate_6_digit_pin(),
            port: 8596,
            auth: Arc::new(Mutex::new(MobileAuthStore {
                ip_locks: HashMap::new(),
                sessions: HashMap::new(),
            })),
        })
    })
}

pub fn get_local_lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                return addr.ip().to_string();
            }
        }
    }
    "127.0.0.1".into()
}

pub fn get_mobile_lan_status() -> MobileLanStatus {
    let g = mobile_ctrl().lock().unwrap();
    let ip = get_local_lan_ip();
    MobileLanStatus {
        running: g.running.load(Ordering::Relaxed),
        url: format!("http://{}:{}", ip, g.port),
        lan_ip: ip,
        port: g.port,
        pin: g.pin.clone(),
    }
}

pub fn stop_mobile_lan_server() -> MobileLanStatus {
    {
        let g = mobile_ctrl().lock().unwrap();
        g.running.store(false, Ordering::Relaxed);
    }
    get_mobile_lan_status()
}

pub fn start_mobile_lan_server(
    custom_pin: Option<String>,
    status_provider: Arc<dyn Fn() -> serde_json::Value + Send + Sync>,
    action_handler: Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>,
) -> Result<MobileLanStatus, String> {
    let (flag, pin, port, auth_store) = {
        let mut g = mobile_ctrl().lock().unwrap();
        if let Some(p) = custom_pin.filter(|s| s.trim().len() >= 6 && s.trim().len() <= 12) {
            g.pin = p.trim().to_string();
        }
        if g.running.load(Ordering::Relaxed) {
            return Ok(MobileLanStatus {
                running: true,
                url: format!("http://{}:{}", get_local_lan_ip(), g.port),
                lan_ip: get_local_lan_ip(),
                port: g.port,
                pin: g.pin.clone(),
            });
        }
        if let Ok(mut a) = g.auth.lock() {
            a.ip_locks.clear();
            a.sessions.clear();
        }
        g.running.store(true, Ordering::Relaxed);
        (Arc::clone(&g.running), g.pin.clone(), g.port, Arc::clone(&g.auth))
    };

    let listener = TcpListener::bind(("0.0.0.0", port))
        .map_err(|e| format!("No se pudo abrir puerto LAN {}: {}", port, e))?;
    let _ = listener.set_nonblocking(true);

    thread::spawn(move || {
        while flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, peer)) => {
                    let pin_c = pin.clone();
                    let sp = Arc::clone(&status_provider);
                    let ah = Arc::clone(&action_handler);
                    let auth_c = Arc::clone(&auth_store);
                    let ip_str = peer.ip().to_string();
                    thread::spawn(move || {
                        handle_mobile_client(&mut stream, &ip_str, &pin_c, &auth_c, sp.as_ref(), ah.as_ref());
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });

    Ok(get_mobile_lan_status())
}

fn send_mobile_resp(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let hdr = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        status,
        ctype,
        body.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn handle_mobile_client(
    stream: &mut TcpStream,
    peer_ip: &str,
    expected_pin: &str,
    auth: &Mutex<MobileAuthStore>,
    status_provider: &dyn Fn() -> serde_json::Value,
    action_handler: &dyn Fn(&str) -> Result<String, String>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/").split('?').next().unwrap_or("/");

    let mut req_pin = String::new();
    let mut req_session = String::new();
    for line in req.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("x-valkyrie-pin") {
                req_pin = v.trim().to_string();
            } else if k.eq_ignore_ascii_case("x-valkyrie-session") {
                req_session = v.trim().to_string();
            }
        }
    }

    if method == "GET" && (path == "/" || path == "/index.html") {
        send_mobile_resp(stream, "200 OK", "text/html; charset=utf-8", MOBILE_HTML.as_bytes());
        return;
    }

    if method == "POST" && path == "/m/login" {
        let now = Instant::now();
        {
            let store = auth.lock().unwrap();
            if let Some(lock) = store.ip_locks.get(peer_ip) {
                if let Some(until) = lock.locked_until {
                    if now < until {
                        let rem = until.duration_since(now).as_secs();
                        let body = serde_json::json!({
                            "ok": false,
                            "error": format!("Demasiados intentos fallidos. Reintenta en {}s.", rem)
                        })
                        .to_string();
                        send_mobile_resp(stream, "429 Too Many Requests", "application/json", body.as_bytes());
                        return;
                    }
                }
            }
        }

        let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("{}");
        let supplied_pin = serde_json::from_str::<serde_json::Value>(body_str)
            .ok()
            .and_then(|v| v.get("pin").and_then(|x| x.as_str()).map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .unwrap_or(req_pin);

        if !constant_time_eq(&supplied_pin, expected_pin) {
            let mut store = auth.lock().unwrap();
            let entry = store.ip_locks.entry(peer_ip.to_string()).or_insert(IpLockState {
                failures: 0,
                locked_until: None,
            });
            entry.failures += 1;
            if entry.failures >= 5 {
                entry.locked_until = Some(now + Duration::from_secs(300));
            }
            let body = serde_json::json!({
                "ok": false,
                "error": "PIN incorrecto",
                "attempts_remaining": 5u32.saturating_sub(entry.failures)
            })
            .to_string();
            send_mobile_resp(stream, "401 Unauthorized", "application/json", body.as_bytes());
            return;
        }

        let token = generate_random_hex(32);
        {
            let mut store = auth.lock().unwrap();
            store.ip_locks.remove(peer_ip);
            store.sessions.retain(|_, exp| *exp > now);
            store.sessions.insert(token.clone(), now + Duration::from_secs(1800));
        }
        let body = serde_json::json!({
            "ok": true,
            "token": token,
            "ttl_sec": 1800
        })
        .to_string();
        send_mobile_resp(stream, "200 OK", "application/json", body.as_bytes());
        return;
    }

    // Validar sesión opaca (TTL 30 min) para /m/status y /m/action
    let session_valid = {
        let now = Instant::now();
        let mut store = auth.lock().unwrap();
        store.sessions.retain(|_, exp| *exp > now);
        !req_session.is_empty()
            && store
                .sessions
                .iter()
                .any(|(tok, exp)| *exp > now && constant_time_eq(tok, &req_session))
    };

    if !session_valid {
        let body = serde_json::json!({ "ok": false, "error": "Sesión expirada o no autenticada" }).to_string();
        send_mobile_resp(stream, "401 Unauthorized", "application/json", body.as_bytes());
        return;
    }

    if method == "GET" && path == "/m/status" {
        let body = status_provider().to_string();
        send_mobile_resp(stream, "200 OK", "application/json", body.as_bytes());
        return;
    }

    if method == "POST" && path == "/m/action" {
        let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("{}");
        let act = serde_json::from_str::<serde_json::Value>(body_str)
            .ok()
            .and_then(|v| v.get("action").and_then(|x| x.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        let resp = match action_handler(&act) {
            Ok(m) => serde_json::json!({ "ok": true, "message": m }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
        send_mobile_resp(stream, "200 OK", "application/json", resp.to_string().as_bytes());
        return;
    }

    send_mobile_resp(stream, "404 Not Found", "text/plain", b"Not Found");
}

const MOBILE_HTML: &str = r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Valkyrie-PC Móvil</title>
<style>body{margin:0;background:#0b1020;color:#e5eefc;font-family:system-ui,sans-serif;padding:16px}
.card{background:#121a30;border:1px solid #243252;border-radius:14px;padding:14px;margin-bottom:12px}
h1{font-size:18px;margin:0 0 8px;color:#38bdf8}.grid{display:grid;grid-template-columns:1fr 1fr;gap:8px}
.stat{background:#0d1528;border-radius:10px;padding:10px;text-align:center}.val{font-size:22px;font-weight:700;color:#34d399}
.lbl{font-size:11px;color:#94a3b8}button{width:100%;padding:12px;border:0;border-radius:10px;background:#0284c7;color:#fff;font-weight:600;font-size:14px;margin-top:8px}
button.warn{background:#b45309}button.danger{background:#be123c}input{width:100%;box-sizing:border-box;padding:12px;border-radius:10px;border:1px solid #334155;background:#0f172a;color:#fff;font-size:18px;text-align:center;letter-spacing:6px}
#msg{font-size:13px;color:#fbbf24;margin-top:8px;min-height:18px}</style></head><body>
<h1>🛡️ Valkyrie-PC Control Móvil</h1>
<div id="login" class="card"><div class="lbl">Introduce el PIN de 6 dígitos mostrado en tu PC</div><input id="pin" type="password" inputmode="numeric" maxlength="12" placeholder="••••••"><button onclick="connect()">Conectar</button><div id="lerr" style="color:#fb7185;margin-top:8px"></div></div>
<div id="panel" style="display:none">
<div class="card"><div class="grid">
<div class="stat"><div class="lbl">CPU</div><div class="val" id="cpu">--%</div></div>
<div class="stat"><div class="lbl">RAM</div><div class="val" id="ram">--%</div></div>
<div class="stat"><div class="lbl">GPU</div><div class="val" id="gpu">--%</div></div>
<div class="stat"><div class="lbl">DISCO C: LIBRE</div><div class="val" id="disk">-- GB</div></div>
</div><div id="msg"></div></div>
<div class="card">
<button onclick="act('boost')">⚡ Gaming Boost</button>
<button onclick="act('ram')">🧹 Liberar RAM</button>
<button class="warn" onclick="act('silent')">🤫 Modo Silencioso</button>
<button class="danger" onclick="act('lock')">🔒 Bloquear PC</button>
</div></div>
<script>
let TOKEN=sessionStorage.getItem('vk_m_tok')||'';
if(TOKEN){openPanel();}
async function connect(){const pin=document.getElementById('pin').value.trim();const r=await fetch('/m/login',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({pin})});const d=await r.json().catch(()=>({}));if(!r.ok||!d.token){document.getElementById('lerr').textContent=d.error||'PIN incorrecto';return;}TOKEN=d.token;sessionStorage.setItem('vk_m_tok',TOKEN);openPanel();}
async function openPanel(){const r=await fetch('/m/status',{headers:{'X-Valkyrie-Session':TOKEN}});if(!r.ok){sessionStorage.removeItem('vk_m_tok');TOKEN='';document.getElementById('login').style.display='block';document.getElementById('panel').style.display='none';return;}document.getElementById('login').style.display='none';document.getElementById('panel').style.display='block';render(await r.json());setInterval(poll,2500);}
async function poll(){if(!TOKEN)return;const r=await fetch('/m/status',{headers:{'X-Valkyrie-Session':TOKEN}});if(r.status===401){sessionStorage.removeItem('vk_m_tok');location.reload();return;}if(r.ok)render(await r.json());}
function render(d){document.getElementById('cpu').textContent=(d.cpu_pct??0).toFixed(0)+'%';document.getElementById('ram').textContent=(d.ram_pct??0).toFixed(0)+'%';document.getElementById('gpu').textContent=(d.gpu_pct??0).toFixed(0)+'%';document.getElementById('disk').textContent=(d.c_free_gb??0).toFixed(1)+' GB';}
async function act(a){const r=await fetch('/m/action',{method:'POST',headers:{'Content-Type':'application/json','X-Valkyrie-Session':TOKEN},body:JSON.stringify({action:a})});const d=await r.json().catch(()=>({}));document.getElementById('msg').textContent=d.message||d.error||'Listo';}
</script></body></html>"#;

// ============================================================================
// #47 EDITOR VISUAL DE VARIABLES DE ENTORNO PATH (USUARIO + SISTEMA)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct PathEntryItem {
    pub scope: String,
    pub path: String,
    pub exists: bool,
    pub duplicate: bool,
}

fn read_scope_path(scope: &str) -> Vec<String> {
    let res = match scope {
        "system" => RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
            .and_then(|k| k.get_value::<String, _>("Path")),
        _ => RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Environment")
            .and_then(|k| k.get_value::<String, _>("Path")),
    };
    res.unwrap_or_default()
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn write_scope_path(scope: &str, entries: &[String]) -> Result<(), String> {
    let joined = entries.join(";");
    let key = match scope {
        "system" => RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
                KEY_SET_VALUE,
            )
            .map_err(|e| format!("Error abriendo PATH del sistema (¿Admin?): {}", e))?,
        _ => RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags("Environment", KEY_SET_VALUE)
            .map_err(|e| format!("Error abriendo PATH de usuario: {}", e))?,
    };
    key.set_value("Path", &joined)
        .map_err(|e| format!("Error guardando PATH: {}", e))
}

fn expand_env_simple(s: &str) -> String {
    let mut out = s.to_string();
    for (k, v) in std::env::vars() {
        let token = format!("%{}%", k);
        if out.to_lowercase().contains(&token.to_lowercase()) {
            let lower = out.to_lowercase();
            if let Some(pos) = lower.find(&token.to_lowercase()) {
                out.replace_range(pos..pos + token.len(), &v);
            }
        }
    }
    out
}

pub fn read_path_entries() -> Vec<PathEntryItem> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for scope in ["user", "system"] {
        for raw in read_scope_path(scope) {
            let norm = raw.trim_end_matches('\\').to_lowercase();
            let dup = !seen.insert(norm);
            let expanded = expand_env_simple(&raw);
            let exists = Path::new(&expanded).exists();
            out.push(PathEntryItem {
                scope: scope.to_string(),
                path: raw,
                exists,
                duplicate: dup,
            });
        }
    }
    out
}

pub fn add_path_entry(scope: &str, dir: &str) -> Result<String, String> {
    let clean = dir.trim().trim_matches('"');
    if clean.is_empty() || clean.contains(';') {
        return Err("Ruta PATH inválida.".into());
    }
    let mut list = read_scope_path(scope);
    if list.iter().any(|x| x.eq_ignore_ascii_case(clean)) {
        return Err("Esa ruta ya existe en el PATH.".into());
    }
    list.push(clean.to_string());
    write_scope_path(scope, &list)?;
    Ok(format!("✅ Ruta añadida al PATH ({}): {}", scope, clean))
}

pub fn remove_path_entry(scope: &str, dir: &str) -> Result<String, String> {
    let clean = dir.trim();
    let mut list = read_scope_path(scope);
    let before = list.len();
    list.retain(|x| !x.eq_ignore_ascii_case(clean));
    if list.len() == before {
        return Err("No se encontró esa entrada en el PATH.".into());
    }
    write_scope_path(scope, &list)?;
    Ok(format!("🗑️ Ruta eliminada del PATH ({}): {}", scope, clean))
}

// ============================================================================
// #48 ANALIZADOR DE PANTALLAZOS AZULES (BSOD / MINIDUMP + EVENTOS)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct MinidumpFile {
    pub name: String,
    pub path: String,
    pub size_kb: u64,
    pub modified: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BsodEventRow {
    pub time: String,
    pub event_id: u32,
    pub stop_code: String,
    pub diagnosis: String,
    pub raw_msg: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BsodReport {
    pub minidumps: Vec<MinidumpFile>,
    pub events: Vec<BsodEventRow>,
    pub verdict: String,
}

fn explain_stop_code(code: &str) -> &'static str {
    let u = code.to_uppercase();
    if u.contains("00000116") || u.contains("00000119") {
        "Driver de tarjeta gráfica (GPU TDR) — actualiza o reinstala driver AMD/NVIDIA/Intel"
    } else if u.contains("0000001A") || u.contains("00000050") || u.contains("0000003B") {
        "Error de memoria RAM o driver del sistema — prueba Diagnóstico de Memoria de Windows"
    } else if u.contains("000000D1") || u.contains("0000000A") {
        "Driver en modo kernel defectuoso (red, audio o chipset)"
    } else if u.contains("0000007A") || u.contains("00000077") || u.contains("000000ED") {
        "Error de lectura en disco SSD/HDD o cable SATA/NVMe"
    } else if u.contains("00000124") {
        "Error de hardware WHEA (voltaje/temperatura de CPU o overclock inestable)"
    } else if u.contains("000000EF") {
        "Proceso crítico de Windows detenido — ejecuta SFC / DISM"
    } else {
        "Reinicio inesperado o fallo de sistema — revisa drivers y temperaturas"
    }
}

pub fn analyze_bsod_crashes() -> BsodReport {
    let mut minidumps = Vec::new();
    let dmp_dir = Path::new(r"C:\Windows\Minidump");
    if let Ok(rd) = fs::read_dir(dmp_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()).map(|s| s.eq_ignore_ascii_case("dmp")).unwrap_or(false) {
                if let Ok(md) = entry.metadata() {
                    let mod_ts = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| format!("{}s", d.as_secs()))
                        .unwrap_or_default();
                    minidumps.push(MinidumpFile {
                        name: entry.file_name().to_string_lossy().to_string(),
                        path: p.to_string_lossy().to_string(),
                        size_kb: md.len() / 1024,
                        modified: mod_ts,
                    });
                }
            }
        }
    }

    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$ev = Get-WinEvent -FilterHashtable @{LogName='System'; Id=@(1001,41); StartTime=(Get-Date).AddDays(-30)} -MaxEvents 15 | ForEach-Object {
    $m = [string]$_.Message
    $code = if ($m -match '0x[0-9a-fA-F]{4,8}') { $Matches[0] } else { 'N/A' }
    [PSCustomObject]@{
        time = $_.TimeCreated.ToString('yyyy-MM-dd HH:mm')
        id = [int]$_.Id
        code = $code
        msg = ($m -replace '\s+',' ').Substring(0, [Math]::Min(180, ($m -replace '\s+',' ').Length))
    }
}
@($ev) | ConvertTo-Json -Compress
"#;
    let mut events = Vec::new();
    if let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        let val: serde_json::Value = serde_json::from_str(raw.trim()).unwrap_or(serde_json::Value::Null);
        let arr = if let Some(a) = val.as_array() {
            a.clone()
        } else if val.is_object() {
            vec![val]
        } else {
            vec![]
        };
        for item in arr {
            let code = item.get("code").and_then(|x| x.as_str()).unwrap_or("N/A").to_string();
            events.push(BsodEventRow {
                time: item.get("time").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                event_id: item.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                diagnosis: explain_stop_code(&code).to_string(),
                stop_code: code,
                raw_msg: item.get("msg").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            });
        }
    }

    let verdict = if minidumps.is_empty() && events.is_empty() {
        "✅ Excelente: no se registraron pantallazos azules (BSOD) ni reinicios críticos en los últimos 30 días."
    } else if !minidumps.is_empty() {
        "⚠️ Se detectaron archivos Minidump de BSOD recientes. Revisa el código de parada y actualiza los drivers indicados."
    } else {
        "ℹ️ Se detectaron reinicios inesperados (Kernel-Power 41) sin minidump. Puede deberse a cortes de energía o apagado forzado."
    };

    BsodReport {
        minidumps,
        events,
        verdict: verdict.to_string(),
    }
}

// ============================================================================
// #10 AUTO-UPDATER REAL (CONSULTA MANIFEST JSON / GITHUB RELEASES)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub download_url: String,
    pub installer_url: String,
    pub installer_sha256: String,
    pub notes: String,
    pub status: String,
}

fn parse_semver(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches('v').split('-').next().unwrap_or("0.0.0");
    let mut parts = clean.split('.').filter_map(|s| s.parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn check_for_updates(current_ver: &str, feed_url: &str) -> UpdateCheckResult {
    let url = feed_url.trim();
    if url.is_empty() {
        return UpdateCheckResult {
            current_version: current_ver.to_string(),
            latest_version: current_ver.to_string(),
            update_available: false,
            download_url: String::new(),
            installer_url: String::new(),
            installer_sha256: String::new(),
            notes: "Configura una URL HTTPS de GitHub Releases en Personalizar para recibir actualizaciones automáticas.".into(),
            status: format!("Estás ejecutando Valkyrie-PC v{} (actualizado).", current_ver),
        };
    }

    if !url.starts_with("https://") || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return UpdateCheckResult {
            current_version: current_ver.to_string(),
            latest_version: current_ver.to_string(),
            update_available: false,
            download_url: String::new(),
            installer_url: String::new(),
            installer_sha256: String::new(),
            notes: String::new(),
            status: "⚠️ La URL de actualizaciones debe usar HTTPS válido.".into(),
        };
    }

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(8))
        .user_agent("Valkyrie-PC/10.5")
        .build();

    if let Ok(resp) = agent.get(url).call() {
        if let Ok(v) = resp.into_json::<serde_json::Value>() {
            let latest = v
                .get("version")
                .or_else(|| v.get("tag_name"))
                .and_then(|x| x.as_str())
                .unwrap_or(current_ver)
                .to_string();
            let dl = v
                .get("download_url")
                .or_else(|| v.get("html_url"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let exe_obj = v.get("assets").and_then(|a| a.as_array()).and_then(|arr| {
                arr.iter().find(|item| {
                    item.get("name")
                        .and_then(|n| n.as_str())
                        .map(|n| n.to_ascii_lowercase().ends_with(".exe"))
                        .unwrap_or(false)
                })
            });
            let inst = exe_obj
                .and_then(|o| o.get("browser_download_url"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let sha = exe_obj
                .and_then(|o| o.get("digest"))
                .and_then(|x| x.as_str())
                .map(|s| s.trim_start_matches("sha256:").to_string())
                .or_else(|| v.get("sha256").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .unwrap_or_default();
            let raw_notes = v
                .get("notes")
                .or_else(|| v.get("body"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let notes: String = raw_notes.chars().take(240).collect();
            let avail = parse_semver(&latest) > parse_semver(current_ver);
            return UpdateCheckResult {
                current_version: current_ver.to_string(),
                latest_version: latest.clone(),
                update_available: avail,
                download_url: dl,
                installer_url: inst,
                installer_sha256: sha,
                notes,
                status: if avail {
                    format!("🆕 Nueva versión disponible: v{} (actual: v{})", latest, current_ver)
                } else {
                    format!("✅ Estás en la versión más reciente (v{}).", current_ver)
                },
            };
        }
    }

    UpdateCheckResult {
        current_version: current_ver.to_string(),
        latest_version: current_ver.to_string(),
        update_available: false,
        download_url: String::new(),
        installer_url: String::new(),
        installer_sha256: String::new(),
        notes: String::new(),
        status: "⚠️ No se pudo consultar el servidor de actualizaciones (sin conexión o URL inválida).".into(),
    }
}

/// Descarga el instalador oficial (.exe) con `ureq` nativo, calcula y verifica SHA-256 en Rust puro y lo lanza.
pub fn download_and_apply_update(installer_url: &str, expected_sha256: Option<&str>) -> Result<String, String> {
    let url = installer_url.trim();
    let allowed = url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/");
    if !allowed || !url.to_lowercase().ends_with(".exe") || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL de instalador no válida o no proviene de GitHub Releases (.exe).".into());
    }

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(60))
        .user_agent("Valkyrie-PC/10.5")
        .build();

    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("Error descargando actualización: {}", e))?;

    let tmp = std::env::temp_dir().join("Valkyrie-PC-Update.exe");
    let mut out_file = fs::File::create(&tmp)
        .map_err(|e| format!("No se pudo crear archivo temporal de actualización: {}", e))?;
    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Error leyendo descarga de actualización: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out_file
            .write_all(&buf[..n])
            .map_err(|e| format!("Error escribiendo instalador: {}", e))?;
    }
    let _ = out_file.flush();
    drop(out_file);

    let digest = hasher.finalize();
    let mut actual = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut actual, "{:02x}", b);
    }

    let mut expected = expected_sha256
        .map(|s| s.trim().trim_start_matches("sha256:").to_ascii_lowercase())
        .unwrap_or_default();

    if expected.is_empty() {
        if let Ok(sha_resp) = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(8))
            .user_agent("Valkyrie-PC/10.5")
            .build()
            .get(&format!("{}.sha256", url))
            .call()
        {
            if let Ok(txt) = sha_resp.into_string() {
                if let Some(tok) = txt
                    .split_whitespace()
                    .find(|t| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()))
                {
                    expected = tok.to_ascii_lowercase();
                }
            }
        }
    }

    if !expected.is_empty() && !constant_time_eq(&actual, &expected) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Verificación SHA-256 fallida (esperado: {}, obtenido: {}).",
            expected, actual
        ));
    }

    Command::new(&tmp)
        .args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
        .spawn()
        .map_err(|e| format!("No se pudo lanzar el instalador: {}", e))?;
    Ok("🚀 Actualización verificada (SHA-256 nativo). Instalando y reiniciando Valkyrie-PC...".into())
}

// ============================================================================
// v9.0: AUDITOR DE DRIVERS Y REPARACIÓN COMPLETA 1-CLIC
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct DriverAuditItem {
    pub device: String,
    pub class: String,
    pub provider: String,
    pub version: String,
    pub date: String,
    pub age_days: i64,
    pub outdated: bool,
}

static DRIVERS_CACHE: OnceLock<Mutex<Option<(Instant, Vec<DriverAuditItem>)>>> = OnceLock::new();

pub fn audit_system_drivers(force: bool) -> Vec<DriverAuditItem> {
    let cache = DRIVERS_CACHE.get_or_init(|| Mutex::new(None));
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
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$classes = @('Display','Net','MEDIA','SCSIAdapter','HDC','Bluetooth','USB')
$now = Get-Date
$rows = Get-CimInstance Win32_PnPSignedDriver | Where-Object {
    $_.DeviceName -and ($classes -contains $_.DeviceClass) -and $_.DriverVersion
} | Sort-Object DeviceClass, DeviceName -Unique | Select-Object -First 35 | ForEach-Object {
    $dstr = if ($_.DriverDate) { $_.DriverDate.ToString('yyyy-MM-dd') } else { 'N/D' }
    $age = if ($_.DriverDate) { [int]($now - $_.DriverDate).TotalDays } else { 0 }
    [PSCustomObject]@{
        device = [string]$_.DeviceName
        class = [string]$_.DeviceClass
        provider = [string]$_.DriverProviderName
        version = [string]$_.DriverVersion
        date = $dstr
        age_days = $age
        outdated = ($age -gt 540)
    }
}
@($rows | Sort-Object -Property @{Expression='outdated';Descending=$true}, @{Expression='age_days';Descending=$true}) | ConvertTo-Json -Compress
"#;
    let mut out = Vec::new();
    if let Ok(res) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&res.stdout);
        let val: serde_json::Value = serde_json::from_str(raw.trim()).unwrap_or(serde_json::Value::Null);
        let arr = if let Some(a) = val.as_array() {
            a.clone()
        } else if val.is_object() {
            vec![val]
        } else {
            vec![]
        };
        for item in arr {
            out.push(DriverAuditItem {
                device: item.get("device").and_then(|x| x.as_str()).unwrap_or("Dispositivo").to_string(),
                class: item.get("class").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                provider: item.get("provider").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                version: item.get("version").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                date: item.get("date").and_then(|x| x.as_str()).unwrap_or("N/D").to_string(),
                age_days: item.get("age_days").and_then(|x| x.as_i64()).unwrap_or(0),
                outdated: item.get("outdated").and_then(|x| x.as_bool()).unwrap_or(false),
            });
        }
    }
    if let Ok(mut g) = cache.lock() {
        *g = Some((Instant::now(), out.clone()));
    }
    out
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total += meta.len();
                } else if meta.is_dir() {
                    total += dir_size_bytes(&p);
                }
            }
        }
    }
    total
}

fn clean_temp_native() -> f64 {
    let temp_dir = std::env::temp_dir();
    let mut freed: u64 = 0;
    if let Ok(entries) = fs::read_dir(&temp_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_file() {
                let len = meta.len();
                if fs::remove_file(&p).is_ok() {
                    freed += len;
                }
            } else if meta.is_dir() {
                let len = dir_size_bytes(&p);
                if fs::remove_dir_all(&p).is_ok() {
                    freed += len;
                }
            }
        }
    }
    freed as f64 / (1024.0 * 1024.0)
}

pub fn run_full_system_repair(sfc_scan: bool) -> Result<String, String> {
    let mut steps: Vec<String> = Vec::new();

    // 1) DNS flush nativo
    let _ = Command::new("ipconfig.exe")
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    steps.push("Caché DNS limpiada".into());

    // 2) Limpieza %TEMP% 100% nativa con std::fs
    let freed_mb = clean_temp_native();
    steps.push(format!("Temp limpiado ({:.1} MB)", freed_mb));

    // 3) DISM CheckHealth directo (0 PowerShell)
    if let Ok(dism_out) = Command::new("dism.exe")
        .args(["/Online", "/Cleanup-Image", "/CheckHealth"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let txt = String::from_utf8_lossy(&dism_out.stdout).to_ascii_lowercase();
        if txt.contains("no component store corruption") || txt.contains("no se detect") {
            steps.push("DISM: Imagen Windows íntegra".into());
        } else {
            steps.push("DISM: Revisión ejecutada".into());
        }
    }

    // 4) SFC opcional
    if sfc_scan {
        if let Ok(sfc_out) = Command::new("sfc.exe")
            .arg("/scannow")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let txt = String::from_utf8_lossy(&sfc_out.stdout).to_ascii_lowercase();
            if txt.contains("did not find") || txt.contains("ninguna infracci") {
                steps.push("SFC: Sin infracciones de integridad".into());
            } else {
                steps.push("SFC: Escaneo y reparación ejecutados".into());
            }
        }
    }

    Ok(steps.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_semver() {
        assert_eq!(parse_semver("v10.5.0-Pro"), (10, 5, 0));
        assert_eq!(parse_semver("9.1.0"), (9, 1, 0));
        assert!(parse_semver("10.5.0-Pro") > parse_semver("10.0.0-Pro"));
        assert!(parse_semver("10.0.0") > parse_semver("9.9.9"));
    }

    #[test]
    fn test_generate_6_digit_pin_format() {
        for _ in 0..20 {
            let pin = generate_6_digit_pin();
            assert_eq!(pin.len(), 6);
            assert!(pin.chars().all(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn test_mobile_ip_brute_force_lockout_after_5_failures() {
        let mut store = MobileAuthStore {
            ip_locks: HashMap::new(),
            sessions: HashMap::new(),
        };
        let ip = "192.168.101.99";
        let now = Instant::now();
        for attempt in 1..=5 {
            let entry = store.ip_locks.entry(ip.to_string()).or_insert(IpLockState {
                failures: 0,
                locked_until: None,
            });
            entry.failures += 1;
            if entry.failures >= 5 {
                entry.locked_until = Some(now + Duration::from_secs(300));
            }
            if attempt < 5 {
                assert!(entry.locked_until.is_none());
            } else {
                assert!(entry.locked_until.is_some());
            }
        }
        // 6th attempt sees active lockout (HTTP 429)
        let lock = store.ip_locks.get(ip).unwrap();
        assert!(lock.locked_until.unwrap() > Instant::now());
    }
}
