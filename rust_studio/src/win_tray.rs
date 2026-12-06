use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;
use std::thread;
use tao::event_loop::EventLoopProxy;

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowMain,
    ToggleMiniHud,
    GamingBoost,
    QuitApp,
}

static TRAY_SENDER: OnceLock<std::sync::Mutex<Option<Box<dyn Fn(TrayAction) + Send>>>> = OnceLock::new();

const WM_USER: u32 = 0x0400;
const WM_TRAYICON: u32 = WM_USER + 42;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_COMMAND: u32 = 0x0111;

const NIM_ADD: u32 = 0x00000000;
const NIM_DELETE: u32 = 0x00000002;
const NIF_MESSAGE: u32 = 0x00000001;
const NIF_ICON: u32 = 0x00000002;
const NIF_TIP: u32 = 0x00000004;

const MF_STRING: u32 = 0x00000000;
const MF_SEPARATOR: u32 = 0x00000800;
const TPM_RIGHTBUTTON: u32 = 0x0002;

const IDM_OPEN: usize = 1001;
const IDM_MINIHUD: usize = 1002;
const IDM_BOOST: usize = 1003;
const IDM_EXIT: usize = 1004;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: isize,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
struct WndClassW {
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: isize,
    h_icon: isize,
    h_cursor: isize,
    hbr_background: isize,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    h_wnd: isize,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: isize,
    sz_tip: [u16; 128],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(lpWndClass: *const WndClassW) -> u16;
    fn CreateWindowExW(
        dwExStyle: u32,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: u32,
        x: i32,
        y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: isize,
        hMenu: isize,
        hInstance: isize,
        lpParam: *const std::ffi::c_void,
    ) -> isize;
    fn DefWindowProcW(hWnd: isize, Msg: u32, wParam: usize, lParam: isize) -> isize;
    fn GetMessageW(lpMsg: *mut Msg, hWnd: isize, wMsgFilterMin: u32, wMsgFilterMax: u32) -> i32;
    fn TranslateMessage(lpMsg: *const Msg) -> i32;
    fn DispatchMessageW(lpMsg: *const Msg) -> isize;
    fn LoadIconW(hInstance: isize, lpIconName: *const u16) -> isize;
    fn LoadImageW(
        hInst: isize,
        name: *const u16,
        img_type: u32,
        cx: i32,
        cy: i32,
        fu_load: u32,
    ) -> isize;
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(hMenu: isize, uFlags: u32, uIDNewItem: usize, lpNewItem: *const u16) -> i32;
    fn DestroyMenu(hMenu: isize) -> i32;
    fn GetCursorPos(lpPoint: *mut Point) -> i32;
    fn SetForegroundWindow(hWnd: isize) -> i32;
    fn TrackPopupMenu(
        hMenu: isize,
        uFlags: u32,
        x: i32,
        y: i32,
        nReserved: i32,
        hWnd: isize,
        prcRect: *const std::ffi::c_void,
    ) -> i32;
    fn PostQuitMessage(nExitCode: i32);
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(dwMessage: u32, lpData: *const NotifyIconDataW) -> i32;
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn emit_action(act: TrayAction) {
    if let Some(lock) = TRAY_SENDER.get() {
        if let Ok(guard) = lock.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(act);
            }
        }
    }
}

unsafe extern "system" fn tray_wnd_proc(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize {
    if msg == WM_TRAYICON {
        let ev = (l_param as u32) & 0xFFFF;
        if ev == WM_LBUTTONDBLCLK {
            emit_action(TrayAction::ShowMain);
            return 0;
        } else if ev == WM_RBUTTONUP {
            let menu = CreatePopupMenu();
            if menu != 0 {
                let l_open = to_wide("Abrir Valkyrie-PC");
                let l_hud = to_wide("Alternar Mini-HUD Flotante");
                let l_boost = to_wide("Gaming Boost Ahora");
                let l_exit = to_wide("Salir completamente");
                AppendMenuW(menu, MF_STRING, IDM_OPEN, l_open.as_ptr());
                AppendMenuW(menu, MF_STRING, IDM_MINIHUD, l_hud.as_ptr());
                AppendMenuW(menu, MF_STRING, IDM_BOOST, l_boost.as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                AppendMenuW(menu, MF_STRING, IDM_EXIT, l_exit.as_ptr());

                let mut pt = Point { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                SetForegroundWindow(hwnd);
                TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
                DestroyMenu(menu);
            }
            return 0;
        }
    } else if msg == WM_COMMAND {
        let id = w_param & 0xFFFF;
        match id {
            IDM_OPEN => emit_action(TrayAction::ShowMain),
            IDM_MINIHUD => emit_action(TrayAction::ToggleMiniHud),
            IDM_BOOST => emit_action(TrayAction::GamingBoost),
            IDM_EXIT => {
                let nid = NotifyIconDataW {
                    cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
                    h_wnd: hwnd,
                    u_id: 1,
                    u_flags: 0,
                    u_callback_message: 0,
                    h_icon: 0,
                    sz_tip: [0u16; 128],
                };
                Shell_NotifyIconW(NIM_DELETE, &nid);
                emit_action(TrayAction::QuitApp);
                PostQuitMessage(0);
            }
            _ => {}
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, w_param, l_param)
}

/// Inicia el icono nativo en la bandeja del sistema (System Tray) con menú contextual en segundo plano.
pub fn spawn_system_tray<T: 'static + Send>(
    proxy: EventLoopProxy<T>,
    mapper: fn(TrayAction) -> T,
) {
    let cb: Box<dyn Fn(TrayAction) + Send> = Box::new(move |act| {
        let _ = proxy.send_event(mapper(act));
    });
    let _ = TRAY_SENDER.set(std::sync::Mutex::new(Some(cb)));

    thread::spawn(move || unsafe {
        let h_inst = GetModuleHandleW(std::ptr::null());
        let cls_name = to_wide("ValkyrieTrayHiddenClass");
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: tray_wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: h_inst,
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: cls_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            cls_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            -3, // HWND_MESSAGE
            0,
            h_inst,
            std::ptr::null(),
        );
        if hwnd == 0 {
            return;
        }

        // Cargar el icono Valkyrie-PC (ID 2 en app.rc), con fallback directo al archivo .ico
        let ico_file = crate::profiles::StudioSettings::ui_dir().join("valkyrie_pc.ico");
        let ico_path = to_wide(&ico_file.to_string_lossy());
        let mut h_icon = LoadImageW(h_inst, 2usize as *const u16, 1, 32, 32, 0x00008000);
        if h_icon == 0 {
            h_icon = LoadImageW(0, ico_path.as_ptr(), 1, 32, 32, 0x00000010);
        }
        if h_icon == 0 {
            h_icon = LoadIconW(h_inst, 2usize as *const u16);
        }
        if h_icon == 0 {
            h_icon = LoadIconW(0, 32512usize as *const u16);
        }

        let mut tip = [0u16; 128];
        for (i, ch) in "Valkyrie-PC".encode_utf16().take(127).enumerate() {
            tip[i] = ch;
        }

        let nid = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            h_wnd: hwnd,
            u_id: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_TRAYICON,
            h_icon,
            sz_tip: tip,
        };
        Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg = Msg {
            hwnd: 0,
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt: Point { x: 0, y: 0 },
        };
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}
