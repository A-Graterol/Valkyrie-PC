use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{ProcessesToUpdate, System};
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize)]
pub struct InstalledApp {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub install_date: String,
    pub install_location: String,
    pub drive: String,
    pub size_mb: f64,
    pub uninstall_cmd: String,
    pub quiet_uninstall_cmd: String,
    pub reg_hive: String,
    pub reg_subkey: String,
    pub is_essential: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UninstallPayload {
    pub name: String,
    #[serde(default)]
    pub uninstall_cmd: String,
    #[serde(default)]
    pub quiet_uninstall_cmd: String,
    #[serde(default)]
    pub install_location: String,
    #[serde(default)]
    pub reg_hive: String,
    #[serde(default)]
    pub reg_subkey: String,
    #[serde(default)]
    pub force: bool,
}

fn quick_dir_size_bytes(path: &Path, max_files: usize) -> u64 {
    if !path.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let mut count = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(curr) = stack.pop() {
        if count >= max_files {
            break;
        }
        let Ok(rd) = fs::read_dir(&curr) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                total += entry.metadata().map(|m| m.len()).unwrap_or(0);
                count += 1;
                if count >= max_files {
                    break;
                }
            } else if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

fn is_essential_runtime(name_low: &str, pub_low: &str) -> bool {
    let hints = [
        "visual c++",
        "microsoft .net",
        "windows sdk",
        "amd software",
        "amd chipset",
        "radeon",
        "realtek",
        "openssh",
        "webview2",
        "edge update",
        "directx",
        "vulkan runtime",
    ];
    hints.iter().any(|h| name_low.contains(h))
        || (pub_low.contains("advanced micro devices") && name_low.contains("driver"))
}

fn list_appx_store_apps() -> Vec<InstalledApp> {
    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
Get-AppxPackage | Where-Object {
  -not $_.IsFramework -and -not $_.NonRemovable -and $_.SignatureKind -ne 'System' -and $_.InstallLocation
} | ForEach-Object {
  $name = $_.Name
  $parts = $name -split '\.'
  $pretty = if ($parts.Length -gt 1) { $parts[$parts.Length - 1] } else { $name }
  [PSCustomObject]@{
    name = "$pretty (Store)"
    publisher = ($_.Publisher -replace 'CN=([^,]+).*','$1')
    version = $_.Version
    install_location = $_.InstallLocation
    package_full = $_.PackageFullName
  }
} | ConvertTo-Json -Compress
"#;

    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(o) = out else { return Vec::new() };
    if !o.status.success() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if raw.is_empty() || raw == "null" {
        return Vec::new();
    }

    let val: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let arr: Vec<serde_json::Value> = match val {
        serde_json::Value::Array(a) => a,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => return Vec::new(),
    };

    arr.into_iter()
        .filter_map(|v| {
            let name = v.get("name")?.as_str()?.trim().to_string();
            let pkg = v.get("package_full")?.as_str()?.trim().to_string();
            if name.is_empty() || pkg.is_empty() {
                return None;
            }
            let loc = v
                .get("install_location")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let drive = if loc.len() >= 2 && loc.as_bytes()[1] == b':' {
                loc[..2].to_uppercase()
            } else {
                "C:".into()
            };
            Some(InstalledApp {
                name,
                publisher: v
                    .get("publisher")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Microsoft Store")
                    .trim()
                    .to_string(),
                version: v
                    .get("version")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                install_date: String::new(),
                install_location: loc,
                drive,
                size_mb: 0.0,
                uninstall_cmd: format!("APPX::{}", pkg),
                quiet_uninstall_cmd: format!("APPX::{}", pkg),
                reg_hive: "APPX".into(),
                reg_subkey: pkg,
                is_essential: false,
            })
        })
        .collect()
}

pub fn list_installed_apps() -> Vec<InstalledApp> {
    let appx_handle = thread::spawn(list_appx_store_apps);

    let roots: &[(winreg::HKEY, &str, &str)] = &[
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "HKLM64",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            "HKLM32",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            "HKCU",
        ),
    ];

    let mut seen = HashSet::new();
    let mut raw_apps = Vec::with_capacity(220);

    for &(hive, subkey_path, hive_tag) in roots {
        let root = RegKey::predef(hive);
        let Ok(key) = root.open_subkey(subkey_path) else { continue };
        for sub_name in key.enum_keys().flatten() {
            let Ok(sk) = key.open_subkey(&sub_name) else { continue };
            let name: String = match sk.get_value("DisplayName") {
                Ok(n) => n,
                Err(_) => continue,
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let sys_comp: u32 = sk.get_value("SystemComponent").unwrap_or(0);
            if sys_comp == 1 {
                continue;
            }
            let dedup = name.to_lowercase();
            if !seen.insert(dedup.clone()) {
                continue;
            }

            let publisher: String = sk.get_value("Publisher").unwrap_or_default();
            let version: String = sk.get_value("DisplayVersion").unwrap_or_default();
            let install_date: String = sk.get_value("InstallDate").unwrap_or_default();
            let mut install_location: String = sk
                .get_value::<String, _>("InstallLocation")
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .to_string();
            let uninstall_cmd: String = sk
                .get_value::<String, _>("UninstallString")
                .unwrap_or_default()
                .trim()
                .to_string();
            let quiet_uninstall_cmd: String = sk
                .get_value::<String, _>("QuietUninstallString")
                .unwrap_or_default()
                .trim()
                .to_string();

            // Si InstallLocation está vacío, intentar deducirlo del DisplayIcon o UninstallString
            if install_location.is_empty() {
                if let Ok(icon) = sk.get_value::<String, _>("DisplayIcon") {
                    let clean_icon = icon.split(',').next().unwrap_or("").trim().trim_matches('"');
                    if let Some(parent) = Path::new(clean_icon).parent() {
                        if parent.is_dir() && is_safe_to_force_delete(parent) {
                            install_location = parent.to_string_lossy().to_string();
                        }
                    }
                }
            }
            if install_location.is_empty() && !uninstall_cmd.is_empty() {
                if let Some((exe, _)) = split_command_line(&uninstall_cmd) {
                    let exe_low = exe.to_lowercase();
                    if !exe_low.contains("msiexec")
                        && !exe_low.contains("rundll32")
                        && !exe_low.contains(r"\windows\")
                    {
                        if let Some(parent) = Path::new(&exe).parent() {
                            if parent.is_dir() && is_safe_to_force_delete(parent) {
                                install_location = parent.to_string_lossy().to_string();
                            }
                        }
                    }
                }
            }

            let est_kb: u32 = sk.get_value("EstimatedSize").unwrap_or(0);
            let size_mb = if est_kb > 0 {
                ((est_kb as f64 / 1024.0) * 10.0).round() / 10.0
            } else {
                0.0
            };

            let drive = if install_location.len() >= 2 && install_location.as_bytes()[1] == b':' {
                install_location[..2].to_uppercase()
            } else if uninstall_cmd.len() >= 3 {
                let cleaned = uninstall_cmd.trim_start_matches('"');
                if cleaned.len() >= 2 && cleaned.as_bytes()[1] == b':' {
                    cleaned[..2].to_uppercase()
                } else {
                    "C:".into()
                }
            } else {
                "C:".into()
            };

            let essential = is_essential_runtime(&dedup, &publisher.to_lowercase());

            raw_apps.push(InstalledApp {
                name,
                publisher: publisher.trim().to_string(),
                version: version.trim().to_string(),
                install_date: install_date.trim().to_string(),
                install_location,
                drive,
                size_mb,
                uninstall_cmd,
                quiet_uninstall_cmd,
                reg_hive: hive_tag.into(),
                reg_subkey: sub_name,
                is_essential: essential,
            });
        }
    }

    if let Ok(store_apps) = appx_handle.join() {
        for app in store_apps {
            if seen.insert(app.name.to_lowercase()) {
                raw_apps.push(app);
            }
        }
    }

    // Medir en paralelo (Rayon) el tamaño real de carpetas para apps sin EstimatedSize
    raw_apps.par_iter_mut().for_each(|app| {
        if app.size_mb == 0.0 && !app.install_location.is_empty() {
            let p = Path::new(&app.install_location);
            if p.is_dir() {
                let bytes = quick_dir_size_bytes(p, 3500);
                if bytes > 0 {
                    app.size_mb = ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
                }
            }
        }
    });

    raw_apps.sort_by(|a, b| {
        b.size_mb
            .partial_cmp(&a.size_mb)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    raw_apps
}

/// Separa limpiamente (ejecutable, argumentos) soportando rutas con comillas, sin comillas con espacios y .exe/.bat/.msi.
fn split_command_line(raw: &str) -> Option<(String, String)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    // Caso 1: Empieza con comillas: "C:\Program Files\App\uninstall.exe" /arg1
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end_q) = rest.find('"') {
            let exe = rest[..end_q].trim().to_string();
            let args = rest[end_q + 1..].trim().to_string();
            return Some((exe, args));
        }
    }

    // Caso 2: Ruta sin comillas pero con .exe / .cmd / .bat / .msi
    let low = s.to_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".msi"] {
        if let Some(idx) = low.find(ext) {
            let split_at = idx + ext.len();
            let exe = s[..split_at].trim().to_string();
            let args = s[split_at..].trim().to_string();
            return Some((exe, args));
        }
    }

    // Caso 3: Fallback primer espacio
    if let Some(sp) = s.find(char::is_whitespace) {
        Some((s[..sp].trim().to_string(), s[sp..].trim().to_string()))
    } else {
        Some((s.to_string(), String::new()))
    }
}

fn extract_msi_guid(cmd: &str) -> Option<String> {
    let start = cmd.find('{')?;
    let end = cmd[start..].find('}')?;
    Some(cmd[start..=start + end].to_string())
}

fn normalize_msi_args(exe: &str, args: &str) -> String {
    if exe.to_lowercase().contains("msiexec") {
        if args.contains("/I") {
            return args.replace("/I", "/X");
        }
        if args.contains("/i") {
            return args.replace("/i", "/X");
        }
    }
    args.to_string()
}

/// Guardia estricta para nunca borrar carpetas raíz ni carpetas críticas de Windows/Usuario.
pub fn is_safe_to_force_delete(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    let norm = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase();

    // Nunca raíz de unidad (C:, E:, P:)
    if norm.len() <= 3 {
        return false;
    }

    let forbidden_exact = [
        r"c:\windows",
        r"c:\windows\system32",
        r"c:\windows\syswow64",
        r"c:\program files",
        r"c:\program files (x86)",
        r"c:\programdata",
        r"c:\users",
        r"c:\users\public",
        r"c:\perflogs",
        r"c:\recovery",
        r"c:\system volume information",
        r"p:\analizador de pc",
    ];
    if forbidden_exact.iter().any(|f| *f == norm) {
        return false;
    }
    if norm.starts_with(r"c:\windows\") {
        return false;
    }

    // Proteger raíces del perfil de usuario (C:\Users\<user> y sus carpetas base)
    if let Ok(up) = std::env::var("USERPROFILE") {
        let up_low = up.trim_end_matches('\\').to_lowercase();
        let protected_user = [
            up_low.clone(),
            format!(r"{}\appdata", up_low),
            format!(r"{}\appdata\local", up_low),
            format!(r"{}\appdata\roaming", up_low),
            format!(r"{}\appdata\locallow", up_low),
            format!(r"{}\desktop", up_low),
            format!(r"{}\documents", up_low),
            format!(r"{}\downloads", up_low),
            format!(r"{}\onedrive", up_low),
        ];
        if protected_user.iter().any(|p| *p == norm) {
            return false;
        }
    }

    // Exigir al menos 2 segmentos después de la letra de unidad (ej: C:\Program Files\App o E:\Games\App)
    let segments = norm.split('\\').filter(|s| !s.is_empty()).count();
    segments >= 3
}

fn force_remove_dir(path: &Path) -> u64 {
    let bytes = quick_dir_size_bytes(path, 50_000);
    // Quitar atributo read-only recursivamente para evitar errores de acceso
    let mut stack = vec![path.to_path_buf()];
    while let Some(curr) = stack.pop() {
        if let Ok(meta) = fs::metadata(&curr) {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&curr, perms);
            }
        }
        if let Ok(rd) = fs::read_dir(&curr) {
            for entry in rd.flatten() {
                let p = entry.path();
                if let Ok(ft) = entry.file_type() {
                    if ft.is_symlink() {
                        let _ = fs::remove_file(&p).or_else(|_| fs::remove_dir(&p));
                        continue;
                    }
                    if ft.is_dir() {
                        stack.push(p);
                    } else if let Ok(meta) = fs::metadata(&p) {
                        let mut perms = meta.permissions();
                        if perms.readonly() {
                            perms.set_readonly(false);
                            let _ = fs::set_permissions(&p, perms);
                        }
                    }
                }
            }
        }
    }
    let _ = fs::remove_dir_all(path);
    bytes
}

fn delete_uninstall_reg_key(reg_hive: &str, reg_subkey: &str) -> bool {
    if reg_subkey.trim().is_empty() || reg_hive == "APPX" {
        return false;
    }
    let (hive, base) = match reg_hive {
        "HKLM64" => (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        "HKLM32" => (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        "HKCU" => (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
        _ => return false,
    };
    let root = RegKey::predef(hive);
    if let Ok(parent) = root.open_subkey_with_flags(base, KEY_ALL_ACCESS) {
        return parent.delete_subkey_all(reg_subkey).is_ok();
    }
    false
}

fn spawn_and_wait_timeout(exe: &str, raw_args: &str, timeout_secs: u64, hidden: bool) -> bool {
    let mut cmd = Command::new(exe);
    if !raw_args.is_empty() {
        cmd.raw_arg(raw_args);
    }
    if hidden {
        cmd.creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return st.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return false;
                }
                thread::sleep(Duration::from_millis(250));
            }
            Err(_) => return false,
        }
    }
}

/// Lanza el desinstalador oficial (visible al frente) o ejecuta desinstalación forzada completa.
pub fn uninstall_app(payload: &UninstallPayload) -> Result<String, String> {
    if payload.force {
        return force_uninstall_app(payload);
    }

    // 1. Tienda de Windows / AppX
    if payload.reg_hive == "APPX" || payload.uninstall_cmd.starts_with("APPX::") {
        let pkg = if !payload.reg_subkey.is_empty() {
            payload.reg_subkey.clone()
        } else {
            payload.uninstall_cmd.trim_start_matches("APPX::").to_string()
        };
        let ps_cmd = format!(
            "Remove-AppxPackage -Package '{}' -ErrorAction Stop",
            pkg.replace('\'', "''")
        );
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Error ejecutando Remove-AppxPackage: {}", e))?;
        if out.status.success() {
            return Ok(format!("App de Store '{}' desinstalada correctamente.", payload.name));
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("No se pudo quitar la app de Store: {}", err));
    }

    let raw = payload.uninstall_cmd.trim();
    if raw.is_empty() {
        return Err(
            "Esta app no tiene desinstalador estándar. Usa el botón '⚡ Forzar' para eliminarla.".into(),
        );
    }

    // 2. Protocolos tipo steam://uninstall/... o com.epicgames.launcher://...
    if raw.contains("://") && !raw.to_lowercase().contains(".exe") {
        Command::new("cmd.exe")
            .raw_arg(format!("/C start \"\" \"{}\"", raw))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("No se pudo abrir protocolo de desinstalación: {}", e))?;
        return Ok(format!("Desinstalador de '{}' iniciado.", payload.name));
    }

    // 3. Ejecutable directo o MsiExec (sin comillas rotas de cmd /C y VISIBLE al frente!)
    let (exe, args_raw) = split_command_line(raw)
        .ok_or_else(|| "Comando de desinstalación inválido.".to_string())?;
    let args = normalize_msi_args(&exe, &args_raw);

    let mut cmd = Command::new(&exe);
    if !args.is_empty() {
        cmd.raw_arg(&args);
    }
    match cmd.spawn() {
        Ok(_) => Ok(format!("Desinstalador oficial de '{}' lanzado en primer plano.", payload.name)),
        Err(e) => Err(format!(
            "No se encontró o falló el desinstalador ({}). Usa '⚡ Forzar' para eliminar restos y registro.",
            e
        )),
    }
}

/// Desinstalación FORZADA: mata procesos de la app, ejecuta desinstalación silenciosa/MSI, borra carpeta y purga Registro.
pub fn force_uninstall_app(payload: &UninstallPayload) -> Result<String, String> {
    let mut notes: Vec<String> = Vec::new();

    // 1. Si es AppX, forzar eliminación directa para todos los usuarios / usuario actual
    if payload.reg_hive == "APPX" || payload.uninstall_cmd.starts_with("APPX::") {
        let pkg = if !payload.reg_subkey.is_empty() {
            payload.reg_subkey.clone()
        } else {
            payload.uninstall_cmd.trim_start_matches("APPX::").to_string()
        };
        let ps_cmd = format!(
            "Get-AppxPackage -AllUsers | Where-Object {{ $_.PackageFullName -eq '{0}' }} | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue; Remove-AppxPackage -Package '{0}' -ErrorAction SilentlyContinue",
            pkg.replace('\'', "''")
        );
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        return Ok(format!("⚡ App de Store '{}' eliminada a la fuerza.", payload.name));
    }

    // 2. Matar procesos en ejecución que pertenezcan a la carpeta de instalación
    let mut killed = 0usize;
    let loc_trimmed = payload.install_location.trim().trim_matches('"');
    let mut loc_prefix = loc_trimmed.to_lowercase();
    if !loc_prefix.is_empty() && !loc_prefix.ends_with('\\') {
        loc_prefix.push('\\');
    }
    if !loc_prefix.is_empty() && is_safe_to_force_delete(Path::new(loc_trimmed)) {
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let my_pid = std::process::id();
        for (pid, proc_) in sys.processes() {
            if pid.as_u32() == my_pid {
                continue;
            }
            if let Some(ep) = proc_.exe() {
                if ep.to_string_lossy().to_lowercase().starts_with(&loc_prefix) {
                    if proc_.kill() {
                        killed += 1;
                    }
                }
            }
        }
        if killed > 0 {
            thread::sleep(Duration::from_millis(600));
            notes.push(format!("{} procesos cerrados", killed));
        }
    }

    // 3. Intentar desinstalación silenciosa oficial (MSI /qn, QuietUninstallString o flags silenciosos)
    let raw_quiet = payload.quiet_uninstall_cmd.trim();
    let raw_std = payload.uninstall_cmd.trim();
    if raw_std.to_lowercase().contains("msiexec") {
        if let Some(guid) = extract_msi_guid(raw_std) {
            if spawn_and_wait_timeout("msiexec.exe", &format!("/X{} /qn /norestart", guid), 25, true)
            {
                notes.push("MSI desinstalado en silencio".into());
            }
        }
    } else if !raw_quiet.is_empty() {
        if let Some((exe, args)) = split_command_line(raw_quiet) {
            if Path::new(&exe).exists() && spawn_and_wait_timeout(&exe, &args, 20, true) {
                notes.push("desinstalador silencioso completado".into());
            }
        }
    } else if !raw_std.is_empty() {
        if let Some((exe, args)) = split_command_line(raw_std) {
            let exe_low = exe.to_lowercase();
            if Path::new(&exe).exists() && !exe_low.contains("rundll32") {
                let silent_args = if exe_low.contains("unins") {
                    format!("{} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART", args).trim().to_string()
                } else if args.is_empty() {
                    "/S".to_string()
                } else {
                    format!("{} /S", args)
                };
                if spawn_and_wait_timeout(&exe, &silent_args, 15, true) {
                    notes.push("desinstalador forzado ejecutado".into());
                }
            }
        }
    }

    // 4. Borrar carpeta de instalación residual (con guardia estricta anti-Windows)
    if !loc_trimmed.is_empty() {
        let p = Path::new(loc_trimmed);
        if p.is_dir() && is_safe_to_force_delete(p) {
            let freed_bytes = force_remove_dir(p);
            let freed_mb = ((freed_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
            notes.push(format!("carpeta eliminada ({:.1} MB)", freed_mb));
        }
    }

    // 5. Purgar entrada del Registro de Windows
    if delete_uninstall_reg_key(&payload.reg_hive, &payload.reg_subkey) {
        notes.push("clave purgada del Registro".into());
    }

    if notes.is_empty() {
        return Err(format!(
            "No se encontraron archivos ni claves removibles para '{}'.",
            payload.name
        ));
    }

    Ok(format!("⚡ '{}' forzado: {}.", payload.name, notes.join(" · ")))
}

#[derive(Debug, Clone, Serialize)]
pub struct LeftoverItem {
    pub name: String,
    pub path: String,
    pub scope: String,
    pub size_mb: f64,
}

/// Escanea restos huérfanos en AppData\Local, AppData\Roaming, LocalLow y ProgramData tras desinstalar una app.
pub fn scan_app_leftovers(app_name: &str, publisher: &str) -> Vec<LeftoverItem> {
    let mut tokens: Vec<String> = Vec::new();
    let clean_name = app_name
        .replace("(Store)", "")
        .trim()
        .to_lowercase();
    if clean_name.len() >= 4 {
        tokens.push(clean_name.clone());
    }
    if let Some(first_word) = clean_name.split_whitespace().next() {
        if first_word.len() >= 5 && !["microsoft", "windows", "adobe", "google", "nvidia", "intel", "amd"].contains(&first_word) {
            tokens.push(first_word.to_string());
        }
    }
    let clean_pub = publisher.trim().to_lowercase();
    if clean_pub.len() >= 5 && !clean_pub.contains("microsoft") && !clean_pub.contains("windows") && !clean_pub.contains("advanced micro") {
        tokens.push(clean_pub);
    }

    if tokens.is_empty() {
        return Vec::new();
    }

    let mut roots: Vec<(&str, std::path::PathBuf)> = Vec::new();
    if let Ok(v) = std::env::var("LOCALAPPDATA") {
        roots.push(("AppData\\Local", std::path::PathBuf::from(&v)));
    }
    if let Ok(v) = std::env::var("APPDATA") {
        roots.push(("AppData\\Roaming", std::path::PathBuf::from(&v)));
    }
    if let Ok(v) = std::env::var("USERPROFILE") {
        roots.push(("AppData\\LocalLow", std::path::PathBuf::from(&v).join(r"AppData\LocalLow")));
    }
    if let Ok(v) = std::env::var("ProgramData") {
        roots.push(("ProgramData", std::path::PathBuf::from(&v)));
    }

    let mut found = Vec::new();
    let mut seen = HashSet::new();

    for (scope, base) in roots {
        let Ok(rd) = fs::read_dir(&base) else { continue };
        for entry in rd.flatten() {
            let ep = entry.path();
            if !ep.is_dir() || !is_safe_to_force_delete(&ep) {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let low = dir_name.to_lowercase();
            if low.len() < 4 || ["microsoft", "windows", "temp", "packages", "programs", "common files", "amd", "radeon"].contains(&low.as_str()) {
                continue;
            }
            let matched = tokens.iter().any(|t| low == *t || low.contains(t) || (low.len() >= 5 && t.contains(&low)));
            if matched && seen.insert(ep.to_string_lossy().to_lowercase()) {
                let bytes = quick_dir_size_bytes(&ep, 8000);
                found.push(LeftoverItem {
                    name: dir_name,
                    path: ep.to_string_lossy().to_string(),
                    scope: scope.into(),
                    size_mb: ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                });
            }
        }
    }

    found.sort_by(|a, b| b.size_mb.partial_cmp(&a.size_mb).unwrap_or(std::cmp::Ordering::Equal));
    found.truncate(15);
    found
}
