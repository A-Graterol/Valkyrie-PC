#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps_manager;
mod bridge;
mod disk_explorer;
mod embedded_ui;
mod jarvis_chat;
mod phase_b;
mod phase_c;
mod phase_d;
mod phase_e;
mod phase_f;
mod profiles;
mod scanner;
mod sensors;
mod startup_admin;
mod system_tools;
mod v6_suite;
mod v7_suite;
mod win_tray;

use bridge::GpuHardwareSnapshot;
use profiles::StudioSettings;
use sensors::{BlackboxRecorder, NetworkRadarSnapshot, ThermalSnapshot};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{Disks, Networks, Pid, ProcessesToUpdate, System};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Theme, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn as_u64(self) -> u64 {
        ((self.high as u64) << 32) | (self.low as u64)
    }
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
    fn GetSystemTimes(
        lpIdleTime: *mut FileTime,
        lpKernelTime: *mut FileTime,
        lpUserTime: *mut FileTime,
    ) -> i32;
}

#[link(name = "powrprof")]
extern "system" {
    fn CallNtPowerInformation(
        InformationLevel: u32,
        InputBuffer: *const std::ffi::c_void,
        InputBufferLength: u32,
        OutputBuffer: *mut std::ffi::c_void,
        OutputBufferLength: u32,
    ) -> i32;
}

fn read_win32_system_times() -> (u64, u64, u64) {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    unsafe {
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
            return (idle.as_u64(), kernel.as_u64(), user.as_u64());
        }
    }
    (0, 0, 0)
}

fn read_win32_cpu_mhz(ncores: usize) -> u64 {
    let count = ncores.clamp(1, 64);
    let mut buf = vec![ProcessorPowerInformation::default(); count];
    let byte_len = (count * std::mem::size_of::<ProcessorPowerInformation>()) as u32;
    let status = unsafe {
        CallNtPowerInformation(
            11, // ProcessorInformation
            std::ptr::null(),
            0,
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            byte_len,
        )
    };
    if status == 0 {
        let max_cur = buf.iter().map(|p| p.current_mhz).max().unwrap_or(0);
        if max_cur > 0 {
            return max_cur as u64;
        }
    }
    3600
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct SystemProcessorPerformanceInformation {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
    _pad: u32,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        SystemInformationClass: u32,
        SystemInformation: *mut std::ffi::c_void,
        SystemInformationLength: u32,
        ReturnLength: *mut u32,
    ) -> i32;
}

fn read_win32_per_core_times(ncores: usize) -> Vec<(i64, i64, i64)> {
    let count = ncores.clamp(1, 64);
    let mut buf = vec![SystemProcessorPerformanceInformation::default(); count];
    let byte_len = (count * std::mem::size_of::<SystemProcessorPerformanceInformation>()) as u32;
    let mut ret_len = 0u32;
    let st = unsafe {
        NtQuerySystemInformation(
            8, // SystemProcessorPerformanceInformation
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            byte_len,
            &mut ret_len,
        )
    };
    if st == 0 {
        let actual = (ret_len as usize / std::mem::size_of::<SystemProcessorPerformanceInformation>()).min(count);
        return buf[..actual]
            .iter()
            .map(|c| (c.idle_time, c.kernel_time, c.user_time))
            .collect();
    }
    Vec::new()
}

#[link(name = "user32")]
extern "system" {
    fn ShowWindow(hWnd: isize, nCmdShow: i32) -> i32;
    fn SetForegroundWindow(hWnd: isize) -> i32;
    fn GetAsyncKeyState(vKey: i32) -> i16;
    fn SetWindowPos(
        hWnd: isize,
        hWndInsertAfter: isize,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> i32;
    fn GetWindowLongW(hWnd: isize, nIndex: i32) -> i32;
    fn SetWindowLongW(hWnd: isize, nIndex: i32, dwNewLong: i32) -> i32;
    fn SetLayeredWindowAttributes(hWnd: isize, crKey: u32, bAlpha: u8, dwFlags: u32) -> i32;
    fn LoadIconW(hInstance: isize, lpIconName: *const u16) -> isize;
    fn LoadImageW(
        hInst: isize,
        name: *const u16,
        img_type: u32,
        cx: i32,
        cy: i32,
        fu_load: u32,
    ) -> isize;
    fn SendMessageW(hWnd: isize, Msg: u32, wParam: usize, lParam: isize) -> isize;
}

const WM_SETICON: u32 = 0x0080;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;

fn apply_embedded_window_icon(hwnd: isize) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    unsafe {
        let h_inst = GetModuleHandleW(std::ptr::null());
        let ico_file = StudioSettings::ui_dir().join("valkyrie_pc.ico");
        let ico_path: Vec<u16> = OsStr::new(&ico_file)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut h_big = LoadImageW(h_inst, 2usize as *const u16, 1, 32, 32, 0x00008000);
        if h_big == 0 {
            h_big = LoadImageW(0, ico_path.as_ptr(), 1, 32, 32, 0x00000010);
        }
        if h_big == 0 {
            h_big = LoadIconW(h_inst, 2usize as *const u16);
        }
        let mut h_small = LoadImageW(h_inst, 2usize as *const u16, 1, 16, 16, 0x00008000);
        if h_small == 0 {
            h_small = LoadImageW(0, ico_path.as_ptr(), 1, 16, 16, 0x00000010);
        }
        if h_small == 0 {
            h_small = h_big;
        }
        if h_big != 0 {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, h_big);
        }
        if h_small != 0 {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, h_small);
        }
    }
}

const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;
const HWND_TOPMOST: isize = -1;
const HWND_NOTOPMOST: isize = -2;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TRANSPARENT: i32 = 0x00000020;
const WS_EX_LAYERED: i32 = 0x00080000;
const LWA_ALPHA: u32 = 0x00000002;

fn apply_window_opacity(hwnd: isize, alpha: u8) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex & WS_EX_LAYERED) == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED);
        }
        SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
    }
}

fn apply_window_click_through(hwnd: isize, enable: bool) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let next = if enable {
            ex | WS_EX_LAYERED | WS_EX_TRANSPARENT
        } else {
            ex & !WS_EX_TRANSPARENT
        };
        SetWindowLongW(hwnd, GWL_EXSTYLE, next);
    }
}

const PROTECTED_PROCS: &[&str] = &[
    "system", "idle", "registry", "smss.exe", "csrss.exe", "wininit.exe",
    "services.exe", "lsass.exe", "svchost.exe", "winlogon.exe", "explorer.exe",
    "dwm.exe", "fontdrvhost.exe", "sihost.exe", "taskhostw.exe", "ctfmon.exe",
    "audiodg.exe", "spoolsv.exe", "sshd.exe", "ssh-agent.exe",
    "radeonsoftware.exe", "amddvr.exe", "amdrsserv.exe", "atieclxx.exe", "atiesrxx.exe",
    "antigravity.exe", "antigravity ide.exe", "code.exe", "valkyrie_studio.exe",
    "msedgewebview2.exe",
];

#[derive(Debug, Clone)]
enum UserEvent {
    DragWindow,
    MinimizeWindow,
    ToggleMaximize,
    SetMiniHud(bool),
    ToggleMiniHud,
    SetMiniHudOpacity(u8),
    SetClickThrough(bool),
    ToggleClickThrough,
    ShowMainWindow,
    CloseWindow,
    ForceQuit,
    TriggerGamingBoost,
}

#[derive(Serialize, Clone)]
struct DiskDto {
    drive: String,
    mount: String,
    label: String,
    fstype: String,
    used_gb: f64,
    free_gb: f64,
    total_gb: f64,
    pct: f32,
}

#[derive(Serialize, Clone)]
struct ProcDto {
    pid: u32,
    name: String,
    cpu_pct: f32,
    ram_mb: f64,
    exe_path: String,
    protected: bool,
    rx570_bound: bool,
}

struct EngineState {
    sys: System,
    disks: Disks,
    networks: Networks,
    last_net_ts: Instant,
    settings: StudioSettings,
    gpu_snap: GpuHardwareSnapshot,
    thermal_snap: ThermalSnapshot,
    net_radar: NetworkRadarSnapshot,
    blackbox: BlackboxRecorder,
    dx_bindings: HashMap<String, bool>,
    last_sys_refresh: Instant,
    cached_procs: Vec<ProcDto>,
    active_boosted_game: Option<String>,
    mini_hud_active: bool,
    click_through_active: bool,
    is_admin: bool,
    prev_cpu_idle: u64,
    prev_cpu_kernel: u64,
    prev_cpu_user: u64,
    real_cpu_pct: f32,
    real_cpu_mhz: u64,
    prev_core_times: Vec<(i64, i64, i64)>,
    per_core_pct: Vec<f32>,
    power_plan: system_tools::PowerPlanState,
    hw_extras: phase_b::HardwareExtras,
    session_start_ts: Option<Instant>,
    session_started_at: String,
    session_max_gpu_c: f32,
    session_max_ram_pct: f32,
    session_max_ping_ms: f32,
    proxy: Option<EventLoopProxy<UserEvent>>,
}

impl EngineState {
    fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let disks = Disks::new();
        let networks = Networks::new_with_refreshed_list();
        let is_admin = bridge::is_process_elevated();
        let (ci, ck, cu) = read_win32_system_times();
        let ncores = sys.cpus().len().max(12);
        let init_mhz = read_win32_cpu_mhz(ncores);
        let init_cores = read_win32_per_core_times(ncores);
        let per_core_pct = vec![0.0; init_cores.len().max(ncores)];
        let settings = StudioSettings::load();
        let click_through = settings.mini_hud_click_through;
        Self {
            sys,
            disks,
            networks,
            last_net_ts: Instant::now(),
            settings,
            gpu_snap: GpuHardwareSnapshot {
                rx570_name: "Radeon RX 570 Series (8 GB)".into(),
                rx570_vram_total_mb: 8192.0,
                monitor_res_hz: "1920x1080 @ 144 Hz".into(),
                is_144hz_ok: true,
                igpu_name: "AMD Radeon(TM) Graphics".into(),
                igpu_status: "Detectando...".into(),
                igpu_enabled_in_windows: true,
                ..Default::default()
            },
            thermal_snap: ThermalSnapshot {
                thermal_status: "SENSORES ACTIVOS".into(),
                ..Default::default()
            },
            net_radar: NetworkRadarSnapshot::default(),
            blackbox: BlackboxRecorder::new(),
            dx_bindings: bridge::load_directx_gpu_bindings(),
            last_sys_refresh: Instant::now() - Duration::from_secs(5),
            cached_procs: Vec::new(),
            active_boosted_game: None,
            mini_hud_active: false,
            click_through_active: click_through,
            is_admin,
            prev_cpu_idle: ci,
            prev_cpu_kernel: ck,
            prev_cpu_user: cu,
            real_cpu_pct: 0.0,
            real_cpu_mhz: init_mhz,
            prev_core_times: init_cores,
            per_core_pct,
            power_plan: system_tools::get_active_power_plan(),
            hw_extras: phase_b::HardwareExtras::default(),
            session_start_ts: None,
            session_started_at: String::new(),
            session_max_gpu_c: 0.0,
            session_max_ram_pct: 0.0,
            session_max_ping_ms: 0.0,
            proxy: Some(proxy),
        }
    }

    fn refresh_if_needed(&mut self) {
        if self.last_sys_refresh.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_sys_refresh = Instant::now();

        // CPU % real exacto estilo Administrador de Tareas vía Win32 GetSystemTimes (sin bug de sysinfo 100%)
        let (ci, ck, cu) = read_win32_system_times();
        let d_idle = ci.saturating_sub(self.prev_cpu_idle);
        let d_kernel = ck.saturating_sub(self.prev_cpu_kernel);
        let d_user = cu.saturating_sub(self.prev_cpu_user);
        let d_total = d_kernel.saturating_add(d_user);
        if d_total > 0 {
            let busy = d_total.saturating_sub(d_idle);
            self.real_cpu_pct = (((busy as f64 / d_total as f64) * 100.0) as f32 * 10.0).round() / 10.0;
        }
        self.prev_cpu_idle = ci;
        self.prev_cpu_kernel = ck;
        self.prev_cpu_user = cu;

        // Per-Core CPU % real vía NtQuerySystemInformation (12 hilos Ryzen 5 5600GT)
        let ncores = self.sys.cpus().len().max(12);
        let curr_cores = read_win32_per_core_times(ncores);
        if curr_cores.len() == self.prev_core_times.len() && !curr_cores.is_empty() {
            self.per_core_pct = curr_cores
                .iter()
                .zip(self.prev_core_times.iter())
                .map(|(&(i2, k2, u2), &(i1, k1, u1))| {
                    let di = (i2 - i1).max(0) as f64;
                    let dt = ((k2 - k1).max(0) + (u2 - u1).max(0)) as f64;
                    if dt > 0.0 {
                        ((((dt - di).max(0.0) / dt) * 100.0) as f32 * 10.0).round() / 10.0
                    } else {
                        0.0
                    }
                })
                .collect();
        }
        if !curr_cores.is_empty() {
            self.prev_core_times = curr_cores;
        }

        self.sys.refresh_memory();
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        self.real_cpu_mhz = read_win32_cpu_mhz(ncores);
        self.disks.refresh_list();

        // Velocidad de red real en Mbps (filtrando interfaces virtuales/loopback/VPN para evitar doble conteo)
        let net_dt = self.last_net_ts.elapsed().as_secs_f64().max(0.25);
        self.last_net_ts = Instant::now();
        self.networks.refresh();
        let mut rx_bytes = 0u64;
        let mut tx_bytes = 0u64;
        for (iface_name, data) in &self.networks {
            let low = iface_name.to_lowercase();
            if low.contains("loopback")
                || low.contains("vethernet")
                || low.contains("virtual")
                || low.contains("vmware")
                || low.contains("vbox")
                || low.contains("wsl")
                || low.contains("filter")
                || low.contains("qos")
                || low.contains("teredo")
                || low.contains("isatap")
            {
                continue;
            }
            rx_bytes += data.received();
            tx_bytes += data.transmitted();
        }
        self.net_radar.download_mbps = (((rx_bytes as f64 * 8.0) / 1_000_000.0) / net_dt * 100.0).round() / 100.0;
        self.net_radar.upload_mbps = (((tx_bytes as f64 * 8.0) / 1_000_000.0) / net_dt * 100.0).round() / 100.0;

        let ncores = (self.sys.cpus().len().max(1)) as f32;
        let my_pid = std::process::id();
        let mut rows = Vec::with_capacity(95);
        let mut detected_game: Option<(String, String, u32)> = None;

        for (pid, p) in self.sys.processes() {
            let pid_u = pid.as_u32();
            let name = p.name().to_string_lossy().to_string();
            let name_low = name.to_lowercase();
            if name_low.is_empty() || name_low == "idle" || name_low == "system idle process" {
                continue;
            }
            let ram_mb = ((p.memory() as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
            let cpu_pct = (((p.cpu_usage() / ncores).clamp(0.0, 100.0)) * 10.0).round() / 10.0;
            let exe_path = p.exe().map(|ep| ep.to_string_lossy().to_string()).unwrap_or_default();

            if self.settings.game_boost.enabled
                && self
                    .settings
                    .game_boost
                    .watched_executables
                    .iter()
                    .any(|g| g.eq_ignore_ascii_case(&name_low))
            {
                detected_game = Some((name.clone(), exe_path.clone(), pid_u));
            }

            if ram_mb < 12.0 && cpu_pct < 0.3 {
                continue;
            }

            let is_win_sys = exe_path.to_lowercase().starts_with(r"c:\windows\");
            let protected = pid_u <= 4
                || pid_u == my_pid
                || is_win_sys
                || PROTECTED_PROCS.iter().any(|k| *k == name_low);

            let rx570_bound = !exe_path.is_empty()
                && self
                    .dx_bindings
                    .get(&exe_path.to_lowercase())
                    .copied()
                    .unwrap_or(false);

            rows.push(ProcDto {
                pid: pid_u,
                name,
                cpu_pct,
                ram_mb,
                exe_path,
                protected,
                rx570_bound,
            });
        }

        rows.sort_by(|a, b| {
            b.ram_mb
                .partial_cmp(&a.ram_mb)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if rows.len() > 85 {
            rows.truncate(85);
        }
        let top_name = rows
            .iter()
            .max_by(|a, b| {
                a.cpu_pct
                    .partial_cmp(&b.cpu_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "Sistema".into());
        self.cached_procs = rows;

        // Alimentar Caja Negra Forense
        let cpu_now = self.real_cpu_pct;
        let ram_tot = self.sys.total_memory().max(1) as f64;
        let ram_avail = self.sys.available_memory() as f64;
        let ram_now = (((ram_tot - ram_avail).max(0.0) / ram_tot) * 100.0) as f32;
        let inet_ping = self
            .net_radar
            .targets
            .iter()
            .find(|t| t.host == "1.1.1.1")
            .and_then(|t| t.rtt_ms)
            .unwrap_or(0.0);

        self.blackbox.push_sample(
            cpu_now,
            ram_now,
            self.gpu_snap.rx570_load_3d_pct,
            inet_ping,
            self.thermal_snap.gpu_rx570_c,
            &top_name,
        );

        // Auto-Game Boost Watcher + Game Session Tracker (#13, #16)
        if let Some((gname, gexe, gpid)) = detected_game {
            let gpu_t_now = self.thermal_snap.gpu_rx570_c.unwrap_or(0.0);
            if self.active_boosted_game.as_deref() != Some(&gname) {
                self.active_boosted_game = Some(gname);
                self.session_start_ts = Some(Instant::now());
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let hh = ((secs / 3600) + 20) % 24;
                let mm = (secs % 3600) / 60;
                self.session_started_at = format!("{:02}:{:02}", hh, mm);
                self.session_max_gpu_c = gpu_t_now;
                self.session_max_ram_pct = ram_now;
                self.session_max_ping_ms = inet_ping;

                // #13: Prioridad Alta automática al juego
                let _ = phase_b::set_process_high_priority(gpid, true);

                if self.settings.game_boost.auto_bind_rx570 && !gexe.is_empty() {
                    if bridge::bind_exe_to_rx570(&gexe).is_ok() {
                        self.dx_bindings.insert(gexe.to_lowercase(), true);
                    }
                }
                let mut targets = Vec::new();
                if self.settings.game_boost.close_overwolf {
                    targets.extend(["overwolf.exe", "overwolfbrowser.exe"]);
                }
                if self.settings.game_boost.close_onedrive {
                    targets.push("onedrive.exe");
                }
                if self.settings.game_boost.close_discord {
                    targets.push("discord.exe");
                }
                if self.settings.game_boost.close_updaters {
                    targets.extend(["adobecollabsync.exe", "updater.exe", "u.gg.exe", "the itero coach.exe"]);
                }
                for (_, proc_) in self.sys.processes() {
                    let n = proc_.name().to_string_lossy().to_lowercase();
                    if targets.iter().any(|t| *t == n) {
                        let _ = proc_.kill();
                    }
                }
                if self.settings.game_boost.auto_trim_ram {
                    thread::spawn(|| {
                        let _ = bridge::trigger_python_safe_heal();
                    });
                }
                if self.settings.game_boost.auto_high_perf_on_game {
                    thread::spawn(|| {
                        let _ = system_tools::set_power_plan("high");
                    });
                }
                if self.settings.game_boost.auto_hud_on_game {
                    self.mini_hud_active = true;
                    if let Some(ref px) = self.proxy {
                        let _ = px.send_event(UserEvent::SetMiniHud(true));
                    }
                }
            } else {
                self.session_max_gpu_c = self.session_max_gpu_c.max(gpu_t_now);
                self.session_max_ram_pct = self.session_max_ram_pct.max(ram_now);
                self.session_max_ping_ms = self.session_max_ping_ms.max(inet_ping);
            }
        } else if let Some(ended_game) = self.active_boosted_game.take() {
            if let Some(t0) = self.session_start_ts.take() {
                let dur_min = ((t0.elapsed().as_secs_f64() / 60.0) * 10.0).round() / 10.0;
                if dur_min >= 0.2 {
                    let rec = phase_b::GameSessionRecord {
                        game: ended_game,
                        started_at: self.session_started_at.clone(),
                        duration_min: dur_min,
                        max_gpu_c: self.session_max_gpu_c,
                        max_ram_pct: self.session_max_ram_pct,
                        max_ping_ms: self.session_max_ping_ms,
                    };
                    thread::spawn(move || phase_b::append_game_session(rec));
                }
            }
            if self.settings.game_boost.auto_high_perf_on_game {
                thread::spawn(|| {
                    let _ = system_tools::set_power_plan("balanced");
                });
            }
            if self.settings.game_boost.auto_hud_on_game && self.mini_hud_active {
                self.mini_hud_active = false;
                if let Some(ref px) = self.proxy {
                    let _ = px.send_event(UserEvent::SetMiniHud(false));
                }
            }
        }
    }

    fn build_compact_ai_context(&self) -> String {
        let cpu = self.real_cpu_pct;
        let ram_tot = self.sys.total_memory() as f64 / 1_073_741_824.0;
        let ram_avail = self.sys.available_memory() as f64 / 1_073_741_824.0;
        let ram_used = (ram_tot - ram_avail).max(0.0);
        let gpu_t = self
            .thermal_snap
            .gpu_rx570_c
            .map(|v| format!("{:.1}°C", v))
            .unwrap_or_else(|| "N/D".into());
        let inet_p = self
            .net_radar
            .targets
            .iter()
            .find(|t| t.host == "1.1.1.1")
            .and_then(|t| t.rtt_ms)
            .map(|v| format!("{:.0} ms", v))
            .unwrap_or_else(|| "N/D".into());
        let top3: Vec<String> = self
            .cached_procs
            .iter()
            .take(4)
            .map(|p| format!("{} ({:.0} MB, {:.1}% CPU)", p.name, p.ram_mb, p.cpu_pct))
            .collect();
        format!(
            "- CPU Ryzen 5 5600GT: {:.1}%\n- RAM: {:.2}/{:.1} GB ({:.2} GB libres)\n- RX 570 8GB: 3D {:.1}%, VRAM {:.0}/8192 MB, Temp {}\n- Monitor: {}\n- Ping Internet (1.1.1.1): {} | Red: ↓{:.2} Mbps / ↑{:.2} Mbps\n- Top Procesos: {}",
            cpu,
            ram_used,
            ram_tot,
            ram_avail,
            self.gpu_snap.rx570_load_3d_pct,
            self.gpu_snap.rx570_vram_used_mb,
            gpu_t,
            self.gpu_snap.monitor_res_hz,
            inet_p,
            self.net_radar.download_mbps,
            self.net_radar.upload_mbps,
            top3.join(", ")
        )
    }
}

#[derive(Deserialize)]
struct KillReq {
    pid: u32,
}

#[derive(Deserialize)]
struct PathReq {
    path: String,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct CleanPathsReq {
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct StartupToggleReq {
    item: startup_admin::UniversalStartupItem,
    enable: bool,
}

#[derive(Deserialize)]
struct BoolReq {
    enable: bool,
}

#[derive(Deserialize)]
struct ChatReq {
    message: String,
}

fn send_http_response(mut stream: TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let status_txt = match status {
        200 => "OK",
        403 => "Forbidden",
        429 => "Too Many Requests",
        _ => "Bad Request",
    };
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self';\r\nConnection: close\r\n\r\n",
        status, status_txt, content_type, body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn send_json_status(stream: TcpStream, status: u16, val: serde_json::Value) {
    let bytes = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
    send_http_response(stream, status, "application/json; charset=utf-8", &bytes);
}

fn send_json(stream: TcpStream, val: serde_json::Value) {
    send_json_status(stream, 200, val);
}

fn is_allowed_host(req_host: &str, server_port: u16) -> bool {
    if req_host.is_empty() {
        return true;
    }
    let h = req_host.trim().to_ascii_lowercase();
    h == format!("127.0.0.1:{}", server_port) || h == format!("localhost:{}", server_port)
}

fn is_allowed_origin(req_origin: &str, server_port: u16) -> bool {
    let o = req_origin.trim().to_ascii_lowercase();
    if o.is_empty() || o == "null" {
        return true;
    }
    o == format!("http://127.0.0.1:{}", server_port)
        || o == format!("http://localhost:{}", server_port)
}

fn handle_client(
    mut stream: TcpStream,
    state: Arc<Mutex<EngineState>>,
    proxy: EventLoopProxy<UserEvent>,
    session_token: Arc<String>,
    server_port: u16,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 65536];
    let mut total_read = 0usize;
    let mut header_end = None;
    let mut content_len = 0usize;

    loop {
        match stream.read(&mut buf[total_read..]) {
            Ok(0) => break,
            Ok(n) => {
                total_read += n;
                if header_end.is_none() {
                    if let Some(pos) = buf[..total_read].windows(4).position(|w| w == b"\r\n\r\n") {
                        let hend = pos + 4;
                        header_end = Some(hend);
                        let hdr_str = String::from_utf8_lossy(&buf[..hend]);
                        for line in hdr_str.lines() {
                            if line.to_lowercase().starts_with("content-length:") {
                                if let Some(v) = line.split(':').nth(1) {
                                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(hend) = header_end {
                    if total_read >= hend + content_len || total_read == buf.len() {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }

    if total_read == 0 {
        return;
    }

    let hend = header_end.unwrap_or(total_read);
    let hdr_str = String::from_utf8_lossy(&buf[..hend]);
    let first_line = hdr_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let full_target = parts.next().unwrap_or("/");
    let (path, query) = full_target.split_once('?').unwrap_or((full_target, ""));
    let body_slice = if total_read > hend { &buf[hend..total_read] } else { &[] };

    let mut req_host = String::new();
    let mut req_origin = String::new();
    let mut req_token = String::new();
    for line in hdr_str.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("host") {
                req_host = v.trim().to_ascii_lowercase();
            } else if k.eq_ignore_ascii_case("origin") {
                req_origin = v.trim().to_ascii_lowercase();
            } else if k.eq_ignore_ascii_case("x-valkyrie-token") {
                req_token = v.trim().to_string();
            }
        }
    }

    if !is_allowed_host(&req_host, server_port) {
        send_json_status(stream, 403, json!({ "ok": false, "error": "Host no permitido" }));
        return;
    }

    if !is_allowed_origin(&req_origin, server_port) {
        send_json_status(stream, 403, json!({ "ok": false, "error": "Origin no permitido" }));
        return;
    }

    if method == "OPTIONS" {
        send_http_response(stream, 200, "text/plain", b"OK");
        return;
    }

    if method == "POST" && path.starts_with("/api/") {
        if !phase_e::constant_time_eq(&req_token, session_token.as_str()) {
            send_json_status(
                stream,
                403,
                json!({ "ok": false, "error": "Token de sesión inválido o ausente (X-Valkyrie-Token)" }),
            );
            return;
        }
    }

    if method == "GET" && (path == "/" || path == "/app") {
        let ui_file = StudioSettings::ui_dir().join("index.html");
        let raw_html = if let Ok(bytes) = std::fs::read(&ui_file) {
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            String::from_utf8_lossy(embedded_ui::INDEX_HTML).into_owned()
        };
        let meta_tag = format!(
            "<meta name=\"vk-token\" content=\"{}\" /></head>",
            session_token.as_str()
        );
        let injected = if raw_html.contains("</head>") {
            raw_html.replacen("</head>", &meta_tag, 1)
        } else {
            format!("<meta name=\"vk-token\" content=\"{}\" />{}", session_token.as_str(), raw_html)
        };
        send_http_response(stream, 200, "text/html; charset=utf-8", injected.as_bytes());
        return;
    }

    if method == "GET" && path == "/styles.css" {
        let f = StudioSettings::ui_dir().join("styles.css");
        if let Ok(bytes) = std::fs::read(&f) {
            send_http_response(stream, 200, "text/css; charset=utf-8", &bytes);
        } else {
            send_http_response(stream, 200, "text/css; charset=utf-8", embedded_ui::STYLES_CSS);
        }
        return;
    }

    if method == "GET" && path == "/app.js" {
        let f = StudioSettings::ui_dir().join("app.js");
        if let Ok(bytes) = std::fs::read(&f) {
            send_http_response(stream, 200, "application/javascript; charset=utf-8", &bytes);
        } else {
            send_http_response(stream, 200, "application/javascript; charset=utf-8", embedded_ui::APP_JS);
        }
        return;
    }

    if method == "GET" && path == "/favicon.ico" {
        let ico = StudioSettings::ui_dir().join("valkyrie_pc.ico");
        if let Ok(bytes) = std::fs::read(&ico) {
            send_http_response(stream, 200, "image/x-icon", &bytes);
        } else {
            send_http_response(stream, 200, "image/x-icon", embedded_ui::FAVICON_ICO);
        }
        return;
    }

    if method == "GET" && path == "/logo.png" {
        let png = StudioSettings::ui_dir().join("valkyrie_logo.png");
        if let Ok(bytes) = std::fs::read(&png) {
            send_http_response(stream, 200, "image/png", &bytes);
        } else {
            send_http_response(stream, 200, "image/png", embedded_ui::LOGO_PNG);
        }
        return;
    }

    if method == "GET" && path.starts_with("/icons/") && path.ends_with(".svg") {
        let fname = &path["/icons/".len()..];
        if !fname.is_empty()
            && !fname.contains('/')
            && !fname.contains('\\')
            && !fname.contains("..")
            && fname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
        {
            let svg = StudioSettings::ui_dir().join("icons").join(fname);
            if let Ok(bytes) = std::fs::read(&svg) {
                send_http_response(stream, 200, "image/svg+xml; charset=utf-8", &bytes);
                return;
            }
            if let Some(bytes) = embedded_ui::embedded_icon(fname) {
                send_http_response(stream, 200, "image/svg+xml; charset=utf-8", bytes);
                return;
            }
        }
        send_http_response(stream, 404, "text/plain", b"icon missing");
        return;
    }

    match (method, path) {
        // =====================================================================
        // CONTROLES DE VENTANA FRAMELESS & MINI-HUD FLOTANTE
        // =====================================================================
        ("POST", "/api/window/drag") => {
            let _ = proxy.send_event(UserEvent::DragWindow);
            send_json(stream, json!({ "ok": true }));
        }
        ("POST", "/api/window/minimize") => {
            let _ = proxy.send_event(UserEvent::MinimizeWindow);
            send_json(stream, json!({ "ok": true }));
        }
        ("POST", "/api/window/maximize") => {
            let _ = proxy.send_event(UserEvent::ToggleMaximize);
            send_json(stream, json!({ "ok": true }));
        }
        ("POST", "/api/window/close") => {
            let _ = proxy.send_event(UserEvent::CloseWindow);
            send_json(stream, json!({ "ok": true }));
        }
        ("POST", "/api/window/quit") => {
            let _ = proxy.send_event(UserEvent::ForceQuit);
            send_json(stream, json!({ "ok": true }));
        }
        ("POST", "/api/window/minihud") => {
            if let Ok(req) = serde_json::from_slice::<BoolReq>(body_slice) {
                state.lock().unwrap().mini_hud_active = req.enable;
                let _ = proxy.send_event(UserEvent::SetMiniHud(req.enable));
                send_json(stream, json!({ "ok": true, "mini_hud": req.enable }));
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }
        ("POST", "/api/window/opacity") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let pct = v.get("opacity").and_then(|x| x.as_u64()).unwrap_or(82).clamp(45, 100) as u8;
                {
                    let mut st = state.lock().unwrap();
                    st.settings.mini_hud_opacity = pct;
                    st.settings.save();
                }
                let _ = proxy.send_event(UserEvent::SetMiniHudOpacity(pct));
                send_json(stream, json!({ "ok": true, "opacity": pct }));
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }
        ("POST", "/api/window/clickthrough") => {
            if let Ok(req) = serde_json::from_slice::<BoolReq>(body_slice) {
                {
                    let mut st = state.lock().unwrap();
                    st.click_through_active = req.enable;
                    st.settings.mini_hud_click_through = req.enable;
                    st.settings.save();
                }
                let _ = proxy.send_event(UserEvent::SetClickThrough(req.enable));
                send_json(stream, json!({ "ok": true, "click_through": req.enable }));
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }

        // =====================================================================
        // TELEMETRÍA, TÉRMICA, CAJA NEGRA Y RADAR DE RED
        // =====================================================================
        ("GET", "/api/telemetry") => {
            let mut st = state.lock().unwrap();
            st.refresh_if_needed();

            let cpu_pct = st.real_cpu_pct;
            let top_proc_cpu = st.cached_procs.iter().map(|p| p.cpu_pct).fold(0.0_f32, f32::max);
            let max_core = top_proc_cpu.max(cpu_pct);
            let mhz = st.real_cpu_mhz;
            let cores = st.sys.cpus().len().max(12);

            let ram_tot = ((st.sys.total_memory() as f64 / 1_073_741_824.0) * 100.0).round() / 100.0;
            let ram_avail = ((st.sys.available_memory() as f64 / 1_073_741_824.0) * 100.0).round() / 100.0;
            let ram_used = ((ram_tot - ram_avail).max(0.0) * 100.0).round() / 100.0;
            let ram_pct = if ram_tot > 0.0 {
                (((ram_used / ram_tot) * 100.0) as f32 * 10.0).round() / 10.0
            } else {
                0.0
            };
            let swap_used = ((st.sys.used_swap() as f64 / 1_073_741_824.0) * 100.0).round() / 100.0;

            let mut disks_out = Vec::new();
            let mut c_free_gb = 999.0;
            for d in disk_explorer::list_all_drives() {
                if d.letter.eq_ignore_ascii_case("C:") {
                    c_free_gb = d.free_gb;
                }
                disks_out.push(DiskDto {
                    drive: d.letter,
                    mount: d.mount,
                    label: d.label,
                    fstype: d.fs_type,
                    used_gb: d.used_gb,
                    free_gb: d.free_gb,
                    total_gb: d.total_gb,
                    pct: d.used_pct as f32,
                });
            }

            let top_procs: Vec<ProcDto> = st.cached_procs.iter().take(6).cloned().collect();
            let vram_pct = if st.gpu_snap.rx570_vram_total_mb > 0.0 {
                ((st.gpu_snap.rx570_vram_used_mb / st.gpu_snap.rx570_vram_total_mb) * 100.0) as f32
            } else {
                0.0
            };
            let (bn_kind, bn_msg) = phase_b::compute_bottleneck_verdict(
                cpu_pct,
                ram_pct,
                st.gpu_snap.rx570_load_3d_pct,
                vram_pct,
            );

            send_json(
                stream,
                json!({
                    "ok": true,
                    "cpu": { "pct": cpu_pct, "max_core_pct": (max_core * 10.0).round() / 10.0, "mhz": mhz, "cores": cores, "per_core_pct": st.per_core_pct },
                    "ram": { "used_gb": ram_used, "avail_gb": ram_avail, "total_gb": ram_tot, "pct": ram_pct, "swap_gb": swap_used },
                    "disk_c_free_gb": c_free_gb,
                    "disks": disks_out,
                    "gpu": st.gpu_snap,
                    "thermals": st.thermal_snap,
                    "net": st.net_radar,
                    "top_procs": top_procs,
                    "active_boosted_game": st.active_boosted_game,
                    "mini_hud": st.mini_hud_active,
                    "click_through": st.click_through_active,
                    "power_plan": st.power_plan,
                    "hw_extras": st.hw_extras,
                    "bottleneck": { "kind": bn_kind, "message": bn_msg },
                    "is_admin": st.is_admin,
                    "settings": st.settings,
                }),
            );
        }

        ("GET", "/api/blackbox") => {
            let bb = state.lock().unwrap().blackbox.snapshot();
            send_json(stream, json!({ "ok": true, "blackbox": bb }));
        }

        ("POST", "/api/net/repair") => {
            let msg = sensors::repair_network_dns();
            send_json(stream, json!({ "ok": true, "message": msg }));
        }

        ("POST", "/api/chat/test") => {
            let mut ai_cfg = state.lock().unwrap().settings.ai.clone();
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                if let Some(p) = v.get("provider").and_then(|x| x.as_str()) {
                    ai_cfg.provider = p.to_string();
                }
                if let Some(k) = v.get("api_key").and_then(|x| x.as_str()) {
                    let k_trim = k.trim();
                    if k_trim.starts_with("dpapi:") {
                        ai_cfg.api_key = profiles::dpapi_decrypt_string(k_trim);
                    } else if !k_trim.is_empty() {
                        ai_cfg.api_key = k_trim.to_string();
                    }
                }
                if let Some(ep) = v.get("endpoint").and_then(|x| x.as_str()) {
                    ai_cfg.endpoint = ep.to_string();
                }
                if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
                    ai_cfg.model = m.to_string();
                }
            }
            match jarvis_chat::test_ai_connection(&ai_cfg) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/chat") => {
            if let Ok(req) = serde_json::from_slice::<ChatReq>(body_slice) {
                let (ctx_str, ai_cfg) = {
                    let mut st = state.lock().unwrap();
                    st.refresh_if_needed();
                    (st.build_compact_ai_context(), st.settings.ai.clone())
                };
                let (reply, source) = jarvis_chat::ask_jarvis_with_context(&req.message, &ctx_str, &ai_cfg);
                send_json(stream, json!({ "ok": true, "reply": reply, "source": source }));
            } else {
                send_json(stream, json!({ "ok": false, "error": "Mensaje vacío" }));
            }
        }

        // =====================================================================
        // PROCESOS, ARRANQUE ADMIN, LIMPIEZA GRANULAR Y GPU
        // =====================================================================
        ("GET", "/api/processes") => {
            let mut st = state.lock().unwrap();
            st.refresh_if_needed();
            send_json(stream, json!({ "ok": true, "processes": st.cached_procs }));
        }

        ("POST", "/api/process/kill") => {
            if let Ok(req) = serde_json::from_slice::<KillReq>(body_slice) {
                let my_pid = std::process::id();
                if req.pid <= 4 || req.pid == my_pid {
                    send_json(stream, json!({ "ok": false, "error": "Proceso protegido del sistema." }));
                } else {
                    let mut st = state.lock().unwrap();
                    st.sys.refresh_processes(ProcessesToUpdate::All, true);
                    if let Some(p) = st.sys.process(Pid::from_u32(req.pid)) {
                        let name = p.name().to_string_lossy().to_string();
                        let name_low = name.to_lowercase();
                        let exe_low = p
                            .exe()
                            .map(|ep| ep.to_string_lossy().to_lowercase())
                            .unwrap_or_default();
                        let is_protected = exe_low.starts_with(r"c:\windows\")
                            || PROTECTED_PROCS.iter().any(|k| *k == name_low);
                        if is_protected {
                            send_json(stream, json!({ "ok": false, "error": format!("'{}' está protegido por seguridad de Windows.", name) }));
                        } else {
                            let killed = p.kill();
                            send_json(stream, json!({ "ok": killed, "name": name }));
                        }
                    } else {
                        send_json(stream, json!({ "ok": false, "error": "Proceso ya no existe." }));
                    }
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "JSON inválido" }));
            }
        }

        ("POST", "/api/gpu/bind") => {
            if let Ok(req) = serde_json::from_slice::<PathReq>(body_slice) {
                match bridge::bind_exe_to_rx570(&req.path) {
                    Ok(msg) => {
                        let mut st = state.lock().unwrap();
                        st.dx_bindings.insert(req.path.trim().trim_matches('"').to_lowercase(), true);
                        send_json(stream, json!({ "ok": true, "message": msg }));
                    }
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "JSON inválido" }));
            }
        }

        ("POST", "/api/gpu/igpu-toggle") => {
            if let Ok(req) = serde_json::from_slice::<BoolReq>(body_slice) {
                match bridge::set_igpu_windows_enabled(req.enable) {
                    Ok(msg) => {
                        let new_gpu = bridge::probe_dual_amd_gpus();
                        state.lock().unwrap().gpu_snap = new_gpu.clone();
                        send_json(stream, json!({ "ok": true, "message": msg, "gpu": new_gpu }));
                    }
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }

        ("GET", "/api/startups") => {
            let deep = query.contains("deep=1");
            let items = startup_admin::list_all_universal_startups(deep);
            send_json(stream, json!({ "ok": true, "items": items }));
        }

        ("POST", "/api/startups/toggle") => {
            if let Ok(req) = serde_json::from_slice::<StartupToggleReq>(body_slice) {
                match startup_admin::set_universal_startup_state(&req.item, req.enable) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("GET", "/api/apps") => {
            let apps = apps_manager::list_installed_apps();
            send_json(stream, json!({ "ok": true, "total": apps.len(), "apps": apps }));
        }

        ("POST", "/api/apps/uninstall") => {
            if let Ok(req) = serde_json::from_slice::<apps_manager::UninstallPayload>(body_slice) {
                match apps_manager::uninstall_app(&req) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("GET", "/api/disks/drives") => {
            let drives = disk_explorer::list_all_drives();
            send_json(stream, json!({ "ok": true, "drives": drives }));
        }

        ("POST", "/api/disks/scan") => {
            if let Ok(req) = serde_json::from_slice::<PathReq>(body_slice) {
                match disk_explorer::scan_directory(&req.path, req.force) {
                    Ok(res) => send_json(stream, json!({ "ok": true, "result": res })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Ruta inválida" }));
            }
        }

        ("POST", "/api/disks/delete") => {
            if let Ok(req) = serde_json::from_slice::<PathReq>(body_slice) {
                match disk_explorer::delete_disk_entry(&req.path) {
                    Ok((freed_mb, msg)) => send_json(stream, json!({ "ok": true, "freed_mb": freed_mb, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Ruta inválida" }));
            }
        }

        ("GET", "/api/scan-tree") => {
            let wl = state.lock().unwrap().settings.whitelisted_paths.clone();
            let cats = scanner::scan_all_granular(&wl);
            send_json(stream, json!({ "ok": true, "categories": cats }));
        }

        ("POST", "/api/clean-paths") => {
            if let Ok(req) = serde_json::from_slice::<CleanPathsReq>(body_slice) {
                let wl = state.lock().unwrap().settings.whitelisted_paths.clone();
                let mut total_bytes = 0u64;
                let mut count = 0usize;
                let mut errors: Vec<String> = Vec::new();
                for p in &req.paths {
                    match scanner::delete_single_entry(p, &wl) {
                        Ok(b) => {
                            total_bytes += b;
                            count += 1;
                        }
                        Err(e) => errors.push(e),
                    }
                }
                let freed_mb = ((total_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
                if count == 0 && !errors.is_empty() {
                    send_json(stream, json!({ "ok": false, "freed_mb": 0.0, "cleaned_count": 0, "error": errors[0] }));
                } else {
                    send_json(stream, json!({ "ok": true, "freed_mb": freed_mb, "cleaned_count": count, "warnings": errors.len() }));
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("POST", "/api/whitelist/toggle") => {
            if let Ok(req) = serde_json::from_slice::<PathReq>(body_slice) {
                let mut st = state.lock().unwrap();
                let added = st.settings.toggle_whitelist(&req.path);
                let wl = st.settings.whitelisted_paths.clone();
                send_json(stream, json!({ "ok": true, "added": added, "whitelisted_paths": wl }));
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }

        ("POST", "/api/open") => {
            if let Ok(req) = serde_json::from_slice::<PathReq>(body_slice) {
                if req.path.starts_with("ms-settings:") {
                    let _ = std::process::Command::new("explorer.exe").arg(&req.path).spawn();
                    send_json(stream, json!({ "ok": true }));
                } else {
                    match scanner::open_in_explorer(&req.path) {
                        Ok(()) => send_json(stream, json!({ "ok": true })),
                        Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                    }
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Ruta inválida" }));
            }
        }

        ("GET", "/api/settings") => {
            let cfg = state.lock().unwrap().settings.for_ui_response();
            send_json(stream, json!({ "ok": true, "settings": cfg }));
        }

        ("POST", "/api/settings") => {
            if let Ok(mut new_cfg) = serde_json::from_slice::<StudioSettings>(body_slice) {
                if new_cfg.ai.api_key.trim().starts_with("dpapi:") {
                    new_cfg.ai.api_key = profiles::dpapi_decrypt_string(&new_cfg.ai.api_key);
                }
                new_cfg.save();
                let ui_cfg = new_cfg.for_ui_response();
                state.lock().unwrap().settings = new_cfg;
                send_json(stream, json!({ "ok": true, "settings": ui_cfg }));
            } else {
                send_json(stream, json!({ "ok": false, "error": "Configuración inválida" }));
            }
        }

        ("POST", "/api/gaming-boost") => {
            let (killed, do_trim) = {
                let mut st = state.lock().unwrap();
                st.sys.refresh_processes(ProcessesToUpdate::All, true);
                let gb = st.settings.game_boost.clone();
                let mut targets: Vec<&str> = Vec::new();
                if gb.close_overwolf {
                    targets.extend(["overwolf.exe", "overwolfbrowser.exe"]);
                }
                if gb.close_onedrive {
                    targets.push("onedrive.exe");
                }
                if gb.close_discord {
                    targets.push("discord.exe");
                }
                if gb.close_updaters {
                    targets.extend([
                        "adobecollabsync.exe",
                        "updater.exe",
                        "u.gg.exe",
                        "the itero coach.exe",
                        "snap camera.exe",
                        "abdownloadmanager.exe",
                    ]);
                }
                let mut k = Vec::new();
                for (_, p) in st.sys.processes() {
                    let n = p.name().to_string_lossy().to_string();
                    if targets.iter().any(|v| n.eq_ignore_ascii_case(v)) && p.kill() {
                        k.push(n);
                    }
                }
                (k, gb.auto_trim_ram)
            };
            let ram_msg = if do_trim {
                bridge::trigger_python_safe_heal()
            } else {
                "Trim RAM omitido por ajuste.".into()
            };
            let msg = if killed.is_empty() {
                format!("Gaming Boost listo · {}", ram_msg)
            } else {
                format!("Cerrados {} procesos ({}) · {}", killed.len(), killed.join(", "), ram_msg)
            };
            send_json(stream, json!({ "ok": true, "closed": killed, "message": msg }));
        }

        ("POST", "/api/safe-heal") => {
            let msg = bridge::trigger_python_safe_heal();
            send_json(stream, json!({ "ok": true, "message": msg }));
        }

        ("POST", "/api/jarvis-push") => {
            let msg = bridge::push_report_to_jarvis();
            send_json(stream, json!({ "ok": msg.contains("Telegram"), "message": msg }));
        }

        ("GET", "/api/power/plans") => {
            let p = system_tools::get_active_power_plan();
            state.lock().unwrap().power_plan = p.clone();
            send_json(stream, json!({ "ok": true, "plan": p }));
        }

        ("POST", "/api/power/set") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("balanced");
                match system_tools::set_power_plan(mode) {
                    Ok(p) => {
                        state.lock().unwrap().power_plan = p.clone();
                        send_json(stream, json!({ "ok": true, "plan": p, "message": format!("Plan cambiado a: {}", p.active_name) }));
                    }
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("POST", "/api/gpu/clean-shaders") => {
            let rep = system_tools::clean_amd_shader_cache();
            send_json(stream, json!({
                "ok": true,
                "report": rep,
                "message": format!("Shaders AMD limpiados: {} archivos ({:.1} MB liberados).", rep.files_removed, rep.freed_mb)
            }));
        }

        ("POST", "/api/disks/giants") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let path = v.get("path").and_then(|x| x.as_str()).unwrap_or("C:\\");
                let min_mb = v.get("min_mb").and_then(|x| x.as_u64()).unwrap_or(200);
                match disk_explorer::find_giant_files(path, min_mb, 30) {
                    Ok(files) => send_json(stream, json!({ "ok": true, "path": path, "files": files })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Ruta inválida" }));
            }
        }

        ("POST", "/api/apps/leftovers") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let pub_ = v.get("publisher").and_then(|x| x.as_str()).unwrap_or("");
                let items = apps_manager::scan_app_leftovers(name, pub_);
                send_json(stream, json!({ "ok": true, "items": items }));
            } else {
                send_json(stream, json!({ "ok": false, "items": [] }));
            }
        }

        ("POST", "/api/system/health-check") => {
            let deep = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("deep").and_then(|x| x.as_bool()))
                .unwrap_or(false);
            let rep = system_tools::run_windows_health_check(deep);
            send_json(stream, json!({ "ok": true, "report": rep }));
        }

        ("POST", "/api/system/autostart") => {
            if let Ok(req) = serde_json::from_slice::<BoolReq>(body_slice) {
                match system_tools::set_autostart_enabled(req.enable) {
                    Ok(msg) => {
                        let mut st = state.lock().unwrap();
                        st.settings.launch_on_startup = req.enable;
                        st.settings.save();
                        send_json(stream, json!({ "ok": true, "message": msg }));
                    }
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }

        ("POST", "/api/alerts/test") => {
            match system_tools::send_proactive_telegram_alert(
                "Prueba de Conexión VALKYRIE v6.0",
                "Tus alertas proactivas de temperatura RX 570, disco C: y crashes críticos están activas y conectadas con JARVIS.",
            ) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        // =====================================================================
        // V6.0 SUITE: JUEGOS, FIREWALL, BACKUP HOMELAB, DUPLICADOS Y WINGET
        // =====================================================================
        ("GET", "/api/games") => {
            let games = v6_suite::scan_all_installed_games();
            send_json(stream, json!({ "ok": true, "total": games.len(), "games": games }));
        }

        ("POST", "/api/games/launch") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let uri = v.get("launch_uri").and_then(|x| x.as_str()).unwrap_or("");
                let exe = v.get("exe_hint").and_then(|x| x.as_str()).unwrap_or("");
                if !exe.is_empty() {
                    let _ = bridge::bind_exe_to_rx570(exe);
                }
                thread::spawn(|| {
                    let _ = system_tools::set_power_plan("high");
                    let _ = bridge::trigger_python_safe_heal();
                });
                match v6_suite::launch_game_uri(uri) {
                    Ok(msg) => {
                        state.lock().unwrap().mini_hud_active = true;
                        let _ = proxy.send_event(UserEvent::SetMiniHud(true));
                        send_json(stream, json!({ "ok": true, "message": msg }));
                    }
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("POST", "/api/games/move") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let src = v.get("src_dir").and_then(|x| x.as_str()).unwrap_or("");
                let drv = v.get("target_drive").and_then(|x| x.as_str()).unwrap_or("E:");
                match v6_suite::move_game_with_junction(src, drv) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Parámetros inválidos" }));
            }
        }

        ("POST", "/api/net/firewall-block") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("App");
                let pid_u = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let block = v.get("block").and_then(|x| x.as_bool()).unwrap_or(true);
                let mut exe = v.get("exe_path").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if exe.is_empty() && pid_u > 4 {
                    let mut st = state.lock().unwrap();
                    st.sys.refresh_processes(ProcessesToUpdate::All, true);
                    if let Some(p) = st.sys.process(Pid::from_u32(pid_u)) {
                        exe = p.exe().map(|ep| ep.to_string_lossy().to_string()).unwrap_or_default();
                    }
                }
                match v6_suite::toggle_app_firewall_block(name, &exe, block) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("POST", "/api/backup/homelab") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let preset = v.get("preset").and_then(|x| x.as_str()).unwrap_or("saves");
                let target = v.get("target_drive").and_then(|x| x.as_str()).unwrap_or("A:");
                match v6_suite::run_homelab_backup(preset, target) {
                    Ok(rep) => send_json(stream, json!({ "ok": true, "report": rep, "message": rep.status_msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Solicitud inválida" }));
            }
        }

        ("POST", "/api/disks/duplicates") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let path = v.get("path").and_then(|x| x.as_str()).unwrap_or("C:\\");
                let min_mb = v.get("min_mb").and_then(|x| x.as_u64()).unwrap_or(10);
                match v6_suite::find_duplicate_files(path, min_mb) {
                    Ok(groups) => send_json(stream, json!({ "ok": true, "groups": groups })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Ruta inválida" }));
            }
        }

        ("GET", "/api/apps/updates") => {
            match v6_suite::check_winget_updates() {
                Ok(items) => send_json(stream, json!({ "ok": true, "total": items.len(), "updates": items })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e, "updates": [] })),
            }
        }

        ("POST", "/api/apps/upgrade") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                match v6_suite::run_winget_upgrade(id) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "ID inválido" }));
            }
        }

        // =====================================================================
        // V7.0 SUITE: TWEAKS GAMING, BENCHMARK, MANTENIMIENTO AUTO & SEGURIDAD
        // =====================================================================
        ("GET", "/api/tweaks") => {
            let items = v7_suite::get_gaming_tweaks_state();
            send_json(stream, json!({ "ok": true, "tweaks": items }));
        }

        ("POST", "/api/tweaks/set") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let key = v.get("key").and_then(|x| x.as_str()).unwrap_or("");
                let en = v.get("enable").and_then(|x| x.as_bool()).unwrap_or(false);
                match v7_suite::set_gaming_tweak(key, en) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg, "tweaks": v7_suite::get_gaming_tweaks_state() })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "Parámetros inválidos" }));
            }
        }

        ("POST", "/api/tweaks/restore") => {
            match v7_suite::restore_default_tweaks() {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg, "tweaks": v7_suite::get_gaming_tweaks_state() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/benchmark/run") => {
            let rep = v7_suite::run_quick_benchmark();
            send_json(stream, json!({ "ok": true, "report": rep }));
        }

        ("POST", "/api/benchmark/export") => {
            let txt = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("summary").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "Reporte Valkyrie-PC".into());
            match v7_suite::export_html_report(&txt) {
                Ok(path) => send_json(stream, json!({ "ok": true, "path": path, "message": format!("📄 Reporte HTML exportado y abierto: {}", path) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/maintenance/run") => {
            let (wl, share, do_clean, do_bak) = {
                let st = state.lock().unwrap();
                (
                    st.settings.whitelisted_paths.clone(),
                    st.settings.auto_maint.backup_share.clone(),
                    st.settings.auto_maint.clean_caches_weekly,
                    st.settings.auto_maint.backup_saves_weekly,
                )
            };
            let mut notes = Vec::new();
            if do_clean {
                let cats = scanner::scan_all_granular(&wl);
                let mut freed_b = 0u64;
                for c in cats.into_iter().filter(|x| x.is_safe_cache) {
                    for ch in c.children.into_iter().filter(|x| !x.whitelisted) {
                        if let Ok(b) = scanner::delete_single_entry(&ch.path, &wl) {
                            freed_b += b;
                        }
                    }
                }
                let mb = ((freed_b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
                notes.push(format!("Cachés limpiadas ({:.1} MB)", mb));
            }
            if do_bak {
                match v6_suite::run_homelab_backup("saves", &share) {
                    Ok(_) => notes.push(format!("Partidas respaldadas en {}", share)),
                    Err(e) => notes.push(format!("Backup aviso: {}", e)),
                }
            }
            let now_ep = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            {
                let mut st = state.lock().unwrap();
                st.settings.auto_maint.last_run_epoch = now_ep;
                st.settings.save();
            }
            send_json(stream, json!({ "ok": true, "message": format!("✅ Mantenimiento completado: {}", notes.join(" · ")) }));
        }

        ("GET", "/api/security/ports") => {
            let ports = v7_suite::scan_listening_ports();
            let flagged = ports.iter().filter(|p| p.flagged).count();
            send_json(stream, json!({ "ok": true, "total": ports.len(), "flagged": flagged, "ports": ports }));
        }

        // =====================================================================
        // FASE A: HARDWARE PROFILE UNIVERSAL, NOTIFICACIONES NATIVAS Y UPDATE
        // =====================================================================
        ("GET", "/api/system/hardware-profile") => {
            let prof = system_tools::detect_universal_hardware_profile();
            send_json(stream, json!({ "ok": true, "profile": prof }));
        }

        ("POST", "/api/notify/toast") => {
            let enabled = state.lock().unwrap().settings.native_notifications;
            if enabled {
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                    let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("Valkyrie-PC");
                    let body = v.get("body").and_then(|x| x.as_str()).unwrap_or("");
                    system_tools::send_windows_toast(title, body);
                }
            }
            send_json(stream, json!({ "ok": true }));
        }

        ("GET", "/api/app/version") => {
            let feed = state.lock().unwrap().settings.update_feed_url.clone();
            let upd = phase_e::check_for_updates("10.5.0-Pro", &feed);
            send_json(stream, json!({
                "ok": true,
                "current_version": upd.current_version,
                "latest_version": upd.latest_version,
                "update_available": upd.update_available,
                "download_url": upd.download_url,
                "installer_url": upd.installer_url,
                "installer_sha256": upd.installer_sha256,
                "notes": upd.notes,
                "channel": "Release",
                "status": upd.status
            }));
        }

        ("POST", "/api/app/apply-update") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let inst_url = v.get("installer_url").and_then(|x| x.as_str()).unwrap_or("");
            let exp_sha = v.get("installer_sha256").and_then(|x| x.as_str());
            match phase_e::download_and_apply_update(inst_url, exp_sha) {
                Ok(msg) => {
                    send_json(stream, json!({ "ok": true, "message": msg }));
                    let _ = proxy.send_event(UserEvent::ForceQuit);
                }
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        // =====================================================================
        // FASE B: PRIORIDAD CPU, SESIONES GAMING Y PERFILES DE USO (#13, #16, #21)
        // =====================================================================
        ("POST", "/api/process/priority") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let high = v.get("high").and_then(|x| x.as_bool()).unwrap_or(true);
                match phase_b::set_process_high_priority(pid, high) {
                    Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                    Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
                }
            } else {
                send_json(stream, json!({ "ok": false, "error": "PID inválido" }));
            }
        }

        ("GET", "/api/games/sessions") => {
            let list = phase_b::load_game_sessions();
            send_json(stream, json!({ "ok": true, "sessions": list }));
        }

        ("POST", "/api/profile/mode") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body_slice) {
                let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("gaming");
                let (plan, msg) = match mode {
                    "silent" => ("balanced", "🤫 Modo Silencioso activo: Plan Equilibrado + consumo reducido."),
                    "creator" => ("high", "🎬 Modo Creador activo: Alto Rendimiento + RAM optimizada para edición/render."),
                    "streaming" => ("high", "📡 Modo Streaming activo: Alto Rendimiento + priorización de OBS/red."),
                    _ => ("high", "🎮 Modo Gaming activo: Alto Rendimiento + Gaming Boost listo."),
                };
                if let Ok(p) = system_tools::set_power_plan(plan) {
                    state.lock().unwrap().power_plan = p;
                }
                if mode == "creator" || mode == "streaming" || mode == "gaming" {
                    thread::spawn(|| {
                        let _ = bridge::trigger_python_safe_heal();
                    });
                }
                send_json(stream, json!({ "ok": true, "mode": mode, "message": msg }));
            } else {
                send_json(stream, json!({ "ok": false }));
            }
        }

        // =====================================================================
        // FASE C: LIMPIEZA PROFUNDA, DISCOS Y MANTENIMIENTO (#23-#32)
        // =====================================================================
        ("GET", "/api/browsers/scan") => {
            send_json(stream, json!({ "ok": true, "browsers": phase_c::scan_browser_caches() }));
        }

        ("POST", "/api/browsers/clean") => {
            let ids = json_str_list(body_slice, "ids");
            let (mb, n) = phase_c::clean_browser_caches(&ids);
            send_json(stream, json!({ "ok": true, "freed_mb": mb, "browsers": n,
                "message": format!("🌐 Caché de {} navegador(es) limpiada: {:.1} MB liberados (cookies y contraseñas intactas).", n, mb) }));
        }

        ("GET", "/api/bloatware/list") => {
            send_json(stream, json!({ "ok": true, "apps": phase_c::list_bloatware_apps() }));
        }

        ("POST", "/api/bloatware/remove") => {
            let pkgs = json_str_list(body_slice, "packages");
            let (mut ok_n, mut errs) = (0usize, Vec::new());
            for p in &pkgs {
                match phase_c::remove_bloatware_app(p) {
                    Ok(_) => ok_n += 1,
                    Err(e) => errs.push(format!("{}: {}", p, e)),
                }
            }
            send_json(stream, json!({ "ok": errs.is_empty(), "removed": ok_n, "errors": errs,
                "message": format!("🧹 {} app(s) preinstalada(s) eliminada(s).", ok_n) }));
        }

        ("POST", "/api/disks/treemap") => {
            let path = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("path").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "C:\\".into());
            match disk_explorer::scan_directory(&path, false) {
                Ok(scan) => send_json(stream, json!({ "ok": true, "treemap": phase_c::build_disk_treemap(&scan) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/cleanup/empty-scan") => {
            let root = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("root").and_then(|x| x.as_str()).map(|s| s.to_string()));
            send_json(stream, json!({ "ok": true, "report": phase_c::scan_empty_and_broken(root.as_deref()) }));
        }

        ("POST", "/api/cleanup/empty-clean") => {
            let dirs = json_str_list(body_slice, "dirs");
            let lnks = json_str_list(body_slice, "lnks");
            let (d, l) = phase_c::clean_empty_and_broken(&dirs, &lnks);
            send_json(stream, json!({ "ok": true, "message": format!("📁 {} carpetas vacías y {} accesos rotos eliminados.", d, l) }));
        }

        ("GET", "/api/backup/destinations") => {
            send_json(stream, json!({ "ok": true, "destinations": phase_c::list_backup_destinations() }));
        }

        ("POST", "/api/backup/universal") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("saves");
            let dest = v.get("dest").and_then(|x| x.as_str()).unwrap_or("");
            match phase_c::run_universal_backup(mode, dest) {
                Ok(r) => send_json(stream, json!({ "ok": r.errors.is_empty(), "result": r,
                    "message": format!("💾 Backup '{}' completado en {}", mode, dest) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/repair/windows-update") => {
            let store = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("store").and_then(|x| x.as_bool()))
                .unwrap_or(true);
            match phase_c::repair_windows_update_and_store(store) {
                Ok(m) => send_json(stream, json!({ "ok": true, "message": format!("🛠️ {}", m) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/registry/orphans") => {
            send_json(stream, json!({ "ok": true, "orphans": phase_c::scan_registry_orphans() }));
        }

        ("POST", "/api/registry/clean") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let items: Vec<(String, String)> = v
                .get("items")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|i| Some((i.get("hive")?.as_str()?.to_string(), i.get("subkey")?.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            match phase_c::clean_registry_orphans(&items) {
                Ok((n, bak)) => send_json(stream, json!({ "ok": true, "removed": n, "backup": bak,
                    "message": format!("🗝️ {} entradas huérfanas eliminadas. Respaldo: {}", n, bak) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        // =====================================================================
        // FASE D: RED, PRIVACIDAD Y SEGURIDAD (#35-#42)
        // =====================================================================
        ("POST", "/api/net/speedtest") => {
            match phase_d::run_speedtest() {
                Ok(res) => send_json(stream, json!({ "ok": true, "result": res })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/net/app-traffic") => {
            send_json(stream, json!({ "ok": true, "apps": phase_d::probe_app_traffic() }));
        }

        ("GET", "/api/privacy/devices") => {
            send_json(stream, json!({ "ok": true, "snapshot": phase_d::probe_privacy_devices() }));
        }

        ("POST", "/api/privacy/clipboard-clear") => {
            match phase_d::clear_clipboard() {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/privacy/shield") => {
            send_json(stream, json!({ "ok": true, "tweaks": phase_d::get_privacy_shield_state() }));
        }

        ("POST", "/api/privacy/shield") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let key = v.get("key").and_then(|x| x.as_str()).unwrap_or("");
            let en = v.get("enable").and_then(|x| x.as_bool()).unwrap_or(false);
            match phase_d::set_privacy_tweak(key, en) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg, "tweaks": phase_d::get_privacy_shield_state() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/security/hash") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let path = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
            match phase_d::hash_file_sha256(path) {
                Ok(res) => send_json(stream, json!({ "ok": true, "result": res })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/security/virustotal") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let sha = v.get("sha256").and_then(|x| x.as_str()).unwrap_or("");
            match phase_d::open_virustotal(sha) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/hosts/list") => {
            send_json(stream, json!({ "ok": true, "entries": phase_d::read_hosts_entries() }));
        }

        ("POST", "/api/hosts/add") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let ip = v.get("ip").and_then(|x| x.as_str()).unwrap_or("0.0.0.0");
            let domain = v.get("domain").and_then(|x| x.as_str()).unwrap_or("");
            let comment = v.get("comment").and_then(|x| x.as_str()).unwrap_or("");
            match phase_d::add_hosts_entry(ip, domain, comment) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg, "entries": phase_d::read_hosts_entries() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/hosts/toggle") => {
            let idx = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("line_idx").and_then(|x| x.as_u64()))
                .unwrap_or(usize::MAX as u64) as usize;
            match phase_d::toggle_hosts_entry(idx) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg, "entries": phase_d::read_hosts_entries() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/hosts/delete") => {
            let idx = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("line_idx").and_then(|x| x.as_u64()))
                .unwrap_or(usize::MAX as u64) as usize;
            match phase_d::delete_hosts_entry(idx) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg, "entries": phase_d::read_hosts_entries() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/usb/list") => {
            send_json(stream, json!({ "ok": true, "devices": phase_d::list_usb_peripherals() }));
        }

        ("POST", "/api/usb/restart") => {
            let id = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("instance_id").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .unwrap_or_default();
            match phase_d::restart_pnp_device(&id) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        // =====================================================================
        // FASE E: CONTROL MÓVIL LAN CON PIN, EDITOR PATH Y BSOD (#45, #47, #48)
        // =====================================================================
        ("GET", "/api/mobile/status") => {
            send_json(stream, json!({ "ok": true, "mobile": phase_e::get_mobile_lan_status() }));
        }

        ("POST", "/api/mobile/start") => {
            let pin = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("pin").and_then(|x| x.as_str()).map(|s| s.to_string()));
            let st_read = Arc::clone(&state);
            let status_provider: Arc<dyn Fn() -> serde_json::Value + Send + Sync> = Arc::new(move || {
                let st = st_read.lock().unwrap();
                let c_free = st.disks.iter()
                    .find(|d| d.mount_point().to_string_lossy().to_uppercase().starts_with('C'))
                    .map(|d| d.available_space() as f64 / (1024.0 * 1024.0 * 1024.0))
                    .unwrap_or(0.0);
                let ram_tot = st.sys.total_memory().max(1) as f64;
                let ram_pct = (st.sys.used_memory() as f64 / ram_tot) * 100.0;
                json!({
                    "cpu_pct": st.real_cpu_pct,
                    "ram_pct": ram_pct,
                    "gpu_pct": st.gpu_snap.rx570_load_3d_pct,
                    "c_free_gb": c_free
                })
            });
            let proxy_c = proxy.clone();
            let action_handler: Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync> = Arc::new(move |act| {
                match act {
                    "boost" => {
                        let _ = proxy_c.send_event(UserEvent::TriggerGamingBoost);
                        Ok("⚡ Gaming Boost activado desde tu móvil.".into())
                    }
                    "ram" => {
                        thread::spawn(|| { let _ = bridge::trigger_python_safe_heal(); });
                        Ok("🧹 Limpieza de RAM iniciada.".into())
                    }
                    "silent" => {
                        let _ = system_tools::set_power_plan("balanced");
                        Ok("🤫 Modo Silencioso activado.".into())
                    }
                    "lock" => {
                        let _ = std::process::Command::new("rundll32.exe")
                            .args(["user32.dll,LockWorkStation"])
                            .spawn();
                        Ok("🔒 PC bloqueado remotamente.".into())
                    }
                    _ => Err("Acción móvil desconocida.".into()),
                }
            });
            match phase_e::start_mobile_lan_server(pin, status_provider, action_handler) {
                Ok(m) => send_json(stream, json!({ "ok": true, "mobile": m, "message": format!("📱 Control móvil activo en {} (PIN: {})", m.url, m.pin) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/mobile/stop") => {
            let m = phase_e::stop_mobile_lan_server();
            send_json(stream, json!({ "ok": true, "mobile": m, "message": "🛑 Servidor móvil LAN detenido." }));
        }

        ("GET", "/api/path/list") => {
            send_json(stream, json!({ "ok": true, "entries": phase_e::read_path_entries() }));
        }

        ("POST", "/api/path/add") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let scope = v.get("scope").and_then(|x| x.as_str()).unwrap_or("user");
            let dir = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
            match phase_e::add_path_entry(scope, dir) {
                Ok(m) => send_json(stream, json!({ "ok": true, "message": m, "entries": phase_e::read_path_entries() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("POST", "/api/path/remove") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let scope = v.get("scope").and_then(|x| x.as_str()).unwrap_or("user");
            let dir = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
            match phase_e::remove_path_entry(scope, dir) {
                Ok(m) => send_json(stream, json!({ "ok": true, "message": m, "entries": phase_e::read_path_entries() })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/bsod/analyze") => {
            send_json(stream, json!({ "ok": true, "report": phase_e::analyze_bsod_crashes() }));
        }

        ("GET", "/api/system/drivers") => {
            let force = query.contains("force=1");
            let list = phase_e::audit_system_drivers(force);
            let outdated = list.iter().filter(|d| d.outdated).count();
            send_json(stream, json!({ "ok": true, "total": list.len(), "outdated": outdated, "drivers": list }));
        }

        ("POST", "/api/repair/full-auto") => {
            let sfc_scan = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("sfc_scan").and_then(|x| x.as_bool()))
                .unwrap_or(false);
            match phase_e::run_full_system_repair(sfc_scan) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": format!("🛠️ {}", msg) })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        // =====================================================================
        // FASE F (v9.1 / v10.0): DNS BENCHMARK, RESTORE POINTS, SPECS & POWER
        // =====================================================================
        ("GET", "/api/dns/benchmark") => {
            let rep = phase_f::benchmark_dns_servers();
            send_json(stream, json!({
                "ok": true,
                "active_adapter": rep.active_adapter,
                "current_dns": rep.current_dns,
                "recommended": rep.recommended,
                "servers": rep.servers
            }));
        }

        ("POST", "/api/dns/set") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let preset = v.get("preset").and_then(|x| x.as_str()).unwrap_or("");
            let primary = v.get("primary").and_then(|x| x.as_str());
            let secondary = v.get("secondary").and_then(|x| x.as_str());
            match phase_f::set_system_dns(preset, primary, secondary) {
                Ok(msg) => send_json(stream, json!({ "ok": true, "message": msg })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/restore/list") => {
            let force = query.contains("force=1");
            send_json(stream, json!({ "ok": true, "points": phase_f::list_restore_points(force) }));
        }

        ("POST", "/api/restore/create") => {
            let desc = serde_json::from_slice::<serde_json::Value>(body_slice)
                .ok()
                .and_then(|v| v.get("description").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .unwrap_or_default();
            match phase_f::create_restore_point(&desc) {
                Ok(msg) => send_json(stream, json!({
                    "ok": true,
                    "message": msg,
                    "points": phase_f::list_restore_points(true)
                })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        ("GET", "/api/system/specs") => {
            send_json(stream, json!({ "ok": true, "specs": phase_f::get_hardware_spec_sheet() }));
        }

        ("GET", "/api/power/features") => {
            send_json(stream, json!({ "ok": true, "features": phase_f::get_power_features() }));
        }

        ("POST", "/api/power/features") => {
            let v = serde_json::from_slice::<serde_json::Value>(body_slice).unwrap_or(json!({}));
            let feature = v.get("feature").and_then(|x| x.as_str()).unwrap_or("");
            let enable = v.get("enable").and_then(|x| x.as_bool()).unwrap_or(false);
            match phase_f::set_power_feature(feature, enable) {
                Ok(msg) => send_json(stream, json!({
                    "ok": true,
                    "message": msg,
                    "features": phase_f::get_power_features()
                })),
                Err(e) => send_json(stream, json!({ "ok": false, "error": e })),
            }
        }

        _ => {
            send_json(stream, json!({ "ok": false, "error": "Ruta no encontrada" }));
        }
    }
}

/// Extrae una lista de strings de un campo JSON del body (reutilizable por endpoints).
fn json_str_list(body: &[u8], key: &str) -> Vec<String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get(key).and_then(|x| x.as_array()).map(|a| {
                a.iter().filter_map(|s| s.as_str().map(|t| t.to_string())).collect()
            })
        })
        .unwrap_or_default()
}

fn start_rust_server(state: Arc<Mutex<EngineState>>, proxy: EventLoopProxy<UserEvent>) -> u16 {
    let mut port = 8595u16;
    let listener = loop {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", port)) {
            break l;
        }
        port += 1;
    };

    // Hilo 1: GPU Universal (AMD + NVIDIA + Monitor/Batería) + Térmicas/SMART (cada 7s)
    let st_gpu = Arc::clone(&state);
    thread::spawn(move || {
        let mut tick = 0u32;
        let mut cached_extras = phase_b::probe_hardware_extras();
        loop {
            let mut g = bridge::probe_dual_amd_gpus();
            let mut t = sensors::probe_thermals_and_smart();
            if tick % 3 == 0 {
                cached_extras = phase_b::probe_hardware_extras();
            }
            tick = tick.wrapping_add(1);

            // Soporte NVIDIA NVML universal si no hay AMD RX 570 o como GPU dedicada principal
            if cached_extras.nvidia.detected && (t.gpu_rx570_c.is_none() || g.rx570_name.contains("570")) {
                if !g.rx570_name.contains("570") && !cached_extras.nvidia.name.is_empty() {
                    g.rx570_name = cached_extras.nvidia.name.clone();
                    g.rx570_load_3d_pct = cached_extras.nvidia.load_pct;
                    if cached_extras.nvidia.vram_total_mb > 0.0 {
                        g.rx570_vram_used_mb = cached_extras.nvidia.vram_used_mb as f32;
                        g.rx570_vram_total_mb = cached_extras.nvidia.vram_total_mb as f32;
                    }
                    if t.gpu_rx570_c.is_none() {
                        t.gpu_rx570_c = cached_extras.nvidia.temp_c;
                        t.gpu_fan_pct = cached_extras.nvidia.fan_pct;
                    }
                }
            }

            if let Ok(mut st) = st_gpu.lock() {
                st.gpu_snap = g;
                st.thermal_snap = t;
                st.hw_extras = cached_extras.clone();
            }
            thread::sleep(Duration::from_secs(7));
        }
    });

    // Hilo 2: Radar Gaming Ping/Jitter + Apps con Conexiones Activas (cada 5s)
    let st_net = Arc::clone(&state);
    thread::spawn(move || loop {
        let targets = sensors::probe_ping_targets();
        let apps = sensors::probe_active_network_apps();
        if let Ok(mut st) = st_net.lock() {
            st.net_radar.targets = targets;
            st.net_radar.active_apps = apps;
        }
        thread::sleep(Duration::from_secs(5));
    });

    // Hilo 3: Visor de Eventos de Windows 24h para Caja Negra (cada 45s)
    let st_ev = Arc::clone(&state);
    thread::spawn(move || loop {
        let evs = sensors::fetch_windows_crash_events_24h();
        if let Ok(mut st) = st_ev.lock() {
            st.blackbox.win_events_24h = evs;
        }
        thread::sleep(Duration::from_secs(45));
    });

    // Hilo 4: Alertas Proactivas a Telegram (Temp RX 570, Espacio C:, Crashes) cada 60s con cooldown 15 min
    let st_alert = Arc::clone(&state);
    thread::spawn(move || {
        let mut last_gpu_alert = Instant::now() - Duration::from_secs(1200);
        let mut last_disk_alert = Instant::now() - Duration::from_secs(1200);
        let mut last_crash_count: usize = 0;
        thread::sleep(Duration::from_secs(30));
        loop {
            let snap_opt = if let Ok(st) = st_alert.lock() {
                let cfg = st.settings.telegram_alerts.clone();
                if cfg.enabled {
                    Some((
                        cfg,
                        st.thermal_snap.gpu_rx570_c,
                        st.blackbox.win_events_24h.len(),
                    ))
                } else {
                    None
                }
            } else {
                None
            };

            if let Some((cfg, gpu_c, crash_cnt)) = snap_opt {
                if let Some(gt) = gpu_c {
                    if gt >= cfg.gpu_temp_c && last_gpu_alert.elapsed() > Duration::from_secs(900) {
                        last_gpu_alert = Instant::now();
                        let _ = system_tools::send_proactive_telegram_alert(
                            "Temperatura Alta RX 570",
                            &format!("Tu Radeon RX 570 alcanzó {:.1}°C (umbral {:.0}°C). Revisa ventilación o perfil de juego.", gt, cfg.gpu_temp_c),
                        );
                    }
                }
                if last_disk_alert.elapsed() > Duration::from_secs(900) {
                    if let Some(c_drv) = disk_explorer::list_all_drives()
                        .into_iter()
                        .find(|d| d.letter.eq_ignore_ascii_case("C:"))
                    {
                        if (c_drv.free_gb as f32) <= cfg.disk_c_min_gb {
                            last_disk_alert = Instant::now();
                            let _ = system_tools::send_proactive_telegram_alert(
                                "Disco C: con Poco Espacio",
                                &format!("Solo quedan {:.1} GB libres en C: (umbral {:.0} GB). Abre VALKYRIE para limpiar cachés o archivos gigantes.", c_drv.free_gb, cfg.disk_c_min_gb),
                            );
                        }
                    }
                }
                if cfg.crash_alerts && last_crash_count > 0 && crash_cnt > last_crash_count {
                    let _ = system_tools::send_proactive_telegram_alert(
                        "Nuevo Error Crítico de Windows",
                        &format!("La Caja Negra detectó {} eventos críticos en las últimas 24h (antes {}).", crash_cnt, last_crash_count),
                    );
                }
                last_crash_count = crash_cnt;
            }
            thread::sleep(Duration::from_secs(60));
        }
    });

    // Hilo 5: Atajos Globales Ctrl+Shift+H (Click-Through) y Ctrl+Shift+M (Toggle Mini-HUD) incluso dentro de juegos
    let px_hk = proxy.clone();
    thread::spawn(move || {
        let mut was_h = false;
        let mut was_m = false;
        loop {
            let ctrl_shift = unsafe { (GetAsyncKeyState(0x11) < 0) && (GetAsyncKeyState(0x10) < 0) };
            let down_h = ctrl_shift && unsafe { GetAsyncKeyState(0x48) < 0 }; // 'H'
            let down_m = ctrl_shift && unsafe { GetAsyncKeyState(0x4D) < 0 }; // 'M'
            if down_h && !was_h {
                let _ = px_hk.send_event(UserEvent::ToggleClickThrough);
            }
            if down_m && !was_m {
                let _ = px_hk.send_event(UserEvent::ToggleMiniHud);
            }
            was_h = down_h;
            was_m = down_m;
            thread::sleep(Duration::from_millis(120));
        }
    });

    // Hilo 6: Servidor HTTP multihilo
    let session_token = Arc::new(phase_e::generate_random_hex(32));
    let server_port = port;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let st_clone = Arc::clone(&state);
            let px_clone = proxy.clone();
            let tok_clone = Arc::clone(&session_token);
            thread::spawn(move || handle_client(stream, st_clone, px_clone, tok_clone, server_port));
        }
    });

    port
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_host_and_origin_validation() {
        assert!(is_allowed_host("127.0.0.1:8595", 8595));
        assert!(is_allowed_host("localhost:8595", 8595));
        assert!(!is_allowed_host("evil.example:8595", 8595));
        assert!(!is_allowed_host("127.0.0.1:9999", 8595));

        assert!(is_allowed_origin("", 8595));
        assert!(is_allowed_origin("null", 8595));
        assert!(is_allowed_origin("http://127.0.0.1:8595", 8595));
        assert!(is_allowed_origin("http://localhost:8595", 8595));
        assert!(!is_allowed_origin("https://evil.example", 8595));
        assert!(!is_allowed_origin("http://127.0.0.1:8595.evil.com", 8595));
    }

    #[test]
    fn test_session_token_constant_time_compare() {
        let tok = phase_e::generate_random_hex(32);
        assert_eq!(tok.len(), 64);
        assert!(phase_e::constant_time_eq(&tok, &tok));
        assert!(!phase_e::constant_time_eq(&tok, ""));
        let mut wrong = tok.clone();
        wrong.pop();
        wrong.push(if tok.ends_with('0') { '1' } else { '0' });
        assert!(!phase_e::constant_time_eq(&tok, &wrong));
    }
}

fn terminate_existing_instances() {
    let my_pid = std::process::id();
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::All, true);
    let mut killed_any = false;
    for (pid, p) in s.processes() {
        let pid_u = pid.as_u32();
        if pid_u != my_pid && p.name().to_string_lossy().eq_ignore_ascii_case("valkyrie_studio.exe") {
            let _ = p.kill();
            killed_any = true;
        }
    }
    if killed_any {
        thread::sleep(Duration::from_millis(350));
    }
}

fn main() {
    terminate_existing_instances();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let shared_state = Arc::new(Mutex::new(EngineState::new(proxy.clone())));
    let port = start_rust_server(Arc::clone(&shared_state), proxy.clone());
    let app_url = format!("http://127.0.0.1:{}/app", port);

    // Icono nativo en la Bandeja del Sistema (System Tray)
    win_tray::spawn_system_tray(proxy.clone(), |act| match act {
        win_tray::TrayAction::ShowMain => UserEvent::ShowMainWindow,
        win_tray::TrayAction::ToggleMiniHud => UserEvent::ToggleMiniHud,
        win_tray::TrayAction::GamingBoost => UserEvent::TriggerGamingBoost,
        win_tray::TrayAction::QuitApp => UserEvent::ForceQuit,
    });

    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\Users\andre\AppData\Local".into());
    let wv_data_dir = std::path::PathBuf::from(local_app)
        .join("PCDoctorStudio")
        .join(format!("webview2_p{}", port));
    let _ = std::fs::create_dir_all(&wv_data_dir);
    let mut web_context = WebContext::new(Some(wv_data_dir));

    let window = WindowBuilder::new()
        .with_title("Valkyrie-PC")
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1320.0, 800.0))
        .with_min_inner_size(LogicalSize::new(980.0, 620.0))
        .with_theme(Some(Theme::Dark))
        .build(&event_loop)
        .expect("Fallo al crear ventana nativa Windows");

    apply_embedded_window_icon(window.hwnd());

    let webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_url(&app_url)
        .with_background_color((7, 10, 17, 255))
        .build(&window)
        .expect("Fallo al inicializar WebView2 nativo");

    let st_loop = Arc::clone(&shared_state);

    event_loop.run(move |event, _, control_flow| {
        let _keep_alive = &webview;
        *control_flow = ControlFlow::Wait;

        let apply_mini_hud = |enable: bool| {
            let hwnd = window.hwnd();
            let scale = window.scale_factor();
            if enable {
                let (opacity_pct, click_through, is_vertical) = st_loop
                    .lock()
                    .map(|s| (
                        s.settings.mini_hud_opacity,
                        s.click_through_active,
                        s.settings.mini_hud_layout == "vertical",
                    ))
                    .unwrap_or((82, false, false));
                let alpha = ((opacity_pct.clamp(45, 100) as f32 / 100.0) * 255.0).round() as u8;
                unsafe {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                let (log_w, log_h) = if is_vertical { (176.0, 232.0) } else { (328.0, 114.0) };
                window.set_min_inner_size(Some(LogicalSize::new(log_w - 20.0, log_h - 10.0)));
                window.set_max_inner_size(Some(LogicalSize::new(log_w + 30.0, log_h + 20.0)));
                window.set_always_on_top(true);

                let w_px = (log_w * scale).round() as i32;
                let h_px = (log_h * scale).round() as i32;
                let (pos_x, pos_y) = if let Some(mon) = window.current_monitor() {
                    let mpos = mon.position();
                    let msz = mon.size();
                    let x = mpos.x + (msz.width as i32 - w_px - (18.0 * scale) as i32).max(12);
                    let y = mpos.y + (18.0 * scale) as i32;
                    (x, y)
                } else {
                    (24, 24)
                };

                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        pos_x,
                        pos_y,
                        w_px,
                        h_px,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
                window.set_inner_size(LogicalSize::new(log_w, log_h));
                apply_window_opacity(hwnd, alpha);
                apply_window_click_through(hwnd, click_through);
            } else {
                apply_window_click_through(hwnd, false);
                apply_window_opacity(hwnd, 255);
                window.set_always_on_top(false);
                window.set_max_inner_size(None::<LogicalSize<f64>>);
                window.set_min_inner_size(Some(LogicalSize::new(980.0, 620.0)));

                let w_px = (1320.0 * scale).round() as i32;
                let h_px = (800.0 * scale).round() as i32;
                let (pos_x, pos_y) = if let Some(mon) = window.current_monitor() {
                    let mpos = mon.position();
                    let msz = mon.size();
                    let x = mpos.x + ((msz.width as i32 - w_px) / 2).max(12);
                    let y = mpos.y + ((msz.height as i32 - h_px) / 2).max(12);
                    (x, y)
                } else {
                    (60, 40)
                };

                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        pos_x,
                        pos_y,
                        w_px,
                        h_px,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
                window.set_inner_size(LogicalSize::new(1320.0, 800.0));
                window.set_outer_position(LogicalPosition::new(
                    pos_x as f64 / scale,
                    pos_y as f64 / scale,
                ));
            }
        };

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let to_tray = st_loop.lock().map(|s| s.settings.minimize_to_tray).unwrap_or(false);
                if to_tray {
                    unsafe { ShowWindow(window.hwnd(), SW_HIDE); }
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::DragWindow) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(UserEvent::MinimizeWindow) => {
                window.set_minimized(true);
            }
            Event::UserEvent(UserEvent::ToggleMaximize) => {
                window.set_maximized(!window.is_maximized());
            }
            Event::UserEvent(UserEvent::SetMiniHud(enable)) => {
                apply_mini_hud(enable);
            }
            Event::UserEvent(UserEvent::ToggleMiniHud) => {
                let next = if let Ok(mut s) = st_loop.lock() {
                    s.mini_hud_active = !s.mini_hud_active;
                    s.mini_hud_active
                } else {
                    false
                };
                unsafe { ShowWindow(window.hwnd(), SW_SHOW); }
                apply_mini_hud(next);
            }
            Event::UserEvent(UserEvent::SetMiniHudOpacity(pct)) => {
                let is_mini = st_loop.lock().map(|s| s.mini_hud_active).unwrap_or(false);
                if is_mini {
                    let alpha = ((pct.clamp(45, 100) as f32 / 100.0) * 255.0).round() as u8;
                    apply_window_opacity(window.hwnd(), alpha);
                }
            }
            Event::UserEvent(UserEvent::SetClickThrough(en)) => {
                let is_mini = st_loop.lock().map(|s| s.mini_hud_active).unwrap_or(false);
                if is_mini {
                    apply_window_click_through(window.hwnd(), en);
                }
            }
            Event::UserEvent(UserEvent::ToggleClickThrough) => {
                let (is_mini, next_ct) = if let Ok(mut s) = st_loop.lock() {
                    if s.mini_hud_active {
                        s.click_through_active = !s.click_through_active;
                        (true, s.click_through_active)
                    } else {
                        (false, false)
                    }
                } else {
                    (false, false)
                };
                if is_mini {
                    apply_window_click_through(window.hwnd(), next_ct);
                }
            }
            Event::UserEvent(UserEvent::ShowMainWindow) => {
                if let Ok(mut s) = st_loop.lock() {
                    s.mini_hud_active = false;
                }
                unsafe {
                    ShowWindow(window.hwnd(), SW_SHOW);
                    ShowWindow(window.hwnd(), SW_RESTORE);
                    SetForegroundWindow(window.hwnd());
                }
                apply_mini_hud(false);
            }
            Event::UserEvent(UserEvent::TriggerGamingBoost) => {
                thread::spawn(|| {
                    let _ = system_tools::set_power_plan("high");
                    let _ = bridge::trigger_python_safe_heal();
                });
            }
            Event::UserEvent(UserEvent::CloseWindow) => {
                let to_tray = st_loop.lock().map(|s| s.settings.minimize_to_tray).unwrap_or(false);
                if to_tray {
                    unsafe { ShowWindow(window.hwnd(), SW_HIDE); }
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::ForceQuit) => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
