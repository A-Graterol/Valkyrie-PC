use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupLayer {
    UserRegistry,       // HKCU\...\Run + Run_DisabledByPCDoctor
    MachineRegistry64,  // HKLM\...\Run + StartupApproved\Run
    MachineRegistry32,  // HKLM\WOW6432Node\...\Run + StartupApproved\Run32
    UserFolder,         // %APPDATA%\...\Startup
    CommonFolder,       // C:\ProgramData\...\Startup + StartupApproved\StartupFolder
    ScheduledTask,      // Task Scheduler (no Microsoft)
    ThirdPartyService,  // Servicios Auto-Start de terceros
}

impl StartupLayer {
    pub fn label(self) -> &'static str {
        match self {
            StartupLayer::UserRegistry => "Registro Usuario (HKCU)",
            StartupLayer::MachineRegistry64 => "Sistema 64-bit (HKLM)",
            StartupLayer::MachineRegistry32 => "Sistema 32-bit (WOW64)",
            StartupLayer::UserFolder => "Carpeta Inicio Usuario",
            StartupLayer::CommonFolder => "Carpeta Inicio Global",
            StartupLayer::ScheduledTask => "Tarea Programada",
            StartupLayer::ThirdPartyService => "Servicio de Terceros",
        }
    }

    pub fn requires_admin(self) -> bool {
        matches!(
            self,
            StartupLayer::MachineRegistry64
                | StartupLayer::MachineRegistry32
                | StartupLayer::CommonFolder
                | StartupLayer::ScheduledTask
                | StartupLayer::ThirdPartyService
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalStartupItem {
    pub name: String,
    pub layer: StartupLayer,
    pub layer_label: String,
    pub requires_admin: bool,
    pub enabled: bool,
    pub command_or_path: String,
    pub task_path: String,
    pub high_impact: bool,
}

fn read_startup_approved_map(hive: winreg::HKEY, subkey: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let root = RegKey::predef(hive);
    if let Ok(key) = root.open_subkey(subkey) {
        for item in key.enum_values().flatten() {
            let (name, val) = item;
            if let Some(&first_byte) = val.bytes.first() {
                // En Windows Task Manager: 0x02 o 0x06 = Habilitado; 0x03 o 0x07 (impar) = Deshabilitado
                let enabled = (first_byte & 1) == 0;
                map.insert(name.to_lowercase(), enabled);
            }
        }
    }
    map
}

fn is_high_impact_hint(name: &str, cmd: &str) -> bool {
    let s = format!("{} {}", name, cmd).to_lowercase();
    [
        "steam", "epic", "riot", "discord", "onedrive", "overwolf", "adobe",
        "eadm", "ea desktop", "u.gg", "itero", "snap camera", "hamachi",
        "iobit", "anydesk", "rustdesk", "spotify", "teams", "docker",
    ]
    .iter()
    .any(|k| s.contains(k))
}

pub fn list_all_universal_startups(include_tasks_and_services: bool) -> Vec<UniversalStartupItem> {
    let mut items = Vec::new();

    // 1. Mapas StartupApproved de Windows Task Manager
    let hkcu_app_run = read_startup_approved_map(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    );
    let hklm_app_run = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    );
    let hklm_app_run32 = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
    );
    let hkcu_app_folder = read_startup_approved_map(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
    );
    let hklm_app_folder = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
    );

    // 2. HKCU\Run activos + HKCU\Run_DisabledByPCDoctor pausados
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(k) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run") {
        for (name, val) in k.enum_values().flatten() {
            let cmd = String::from_utf8_lossy(&val.bytes)
                .trim_end_matches('\0')
                .replace('\0', "");
            let clean_cmd: String = k.get_value(&name).unwrap_or(cmd);
            let approved = hkcu_app_run.get(&name.to_lowercase()).copied().unwrap_or(true);
            items.push(UniversalStartupItem {
                high_impact: is_high_impact_hint(&name, &clean_cmd),
                name,
                layer: StartupLayer::UserRegistry,
                layer_label: StartupLayer::UserRegistry.label().into(),
                requires_admin: false,
                enabled: approved,
                command_or_path: clean_cmd,
                task_path: String::new(),
            });
        }
    }
    if let Ok(k) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run_DisabledByPCDoctor") {
        for (name, _) in k.enum_values().flatten() {
            let clean_cmd: String = k.get_value(&name).unwrap_or_default();
            items.push(UniversalStartupItem {
                high_impact: is_high_impact_hint(&name, &clean_cmd),
                name,
                layer: StartupLayer::UserRegistry,
                layer_label: StartupLayer::UserRegistry.label().into(),
                requires_admin: false,
                enabled: false,
                command_or_path: clean_cmd,
                task_path: "PCDoctorBackup".into(),
            });
        }
    }

    // 3. HKLM 64-bit y WOW6432Node 32-bit
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for (subkey, layer, app_map) in [
        (
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            StartupLayer::MachineRegistry64,
            &hklm_app_run,
        ),
        (
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            StartupLayer::MachineRegistry32,
            &hklm_app_run32,
        ),
    ] {
        if let Ok(k) = hklm.open_subkey(subkey) {
            for (name, _) in k.enum_values().flatten() {
                let clean_cmd: String = k.get_value(&name).unwrap_or_default();
                let approved = app_map.get(&name.to_lowercase()).copied().unwrap_or(true);
                items.push(UniversalStartupItem {
                    high_impact: is_high_impact_hint(&name, &clean_cmd),
                    name,
                    layer,
                    layer_label: layer.label().into(),
                    requires_admin: layer.requires_admin(),
                    enabled: approved,
                    command_or_path: clean_cmd,
                    task_path: String::new(),
                });
            }
        }
    }

    // 4. Carpetas Startup (Usuario y ProgramData Global)
    let roaming = std::env::var("APPDATA").unwrap_or_default();
    let user_startup = PathBuf::from(&roaming).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
    let user_paused = crate::profiles::StudioSettings::data_dir().join("startup_paused_links");
    let common_startup = PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Startup");

    for (dir, layer, default_en, app_map) in [
        (&user_startup, StartupLayer::UserFolder, true, Some(&hkcu_app_folder)),
        (&user_paused, StartupLayer::UserFolder, false, None),
        (&common_startup, StartupLayer::CommonFolder, true, Some(&hklm_app_folder)),
    ] {
        if let Ok(rd) = fs::read_dir(dir) {
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let en = if default_en {
                    app_map
                        .and_then(|m| m.get(&fname.to_lowercase()).copied())
                        .unwrap_or(true)
                } else {
                    false
                };
                let full_p = entry.path().to_string_lossy().to_string();
                items.push(UniversalStartupItem {
                    high_impact: is_high_impact_hint(&fname, &full_p),
                    name: fname,
                    layer,
                    layer_label: layer.label().into(),
                    requires_admin: layer.requires_admin(),
                    enabled: en,
                    command_or_path: full_p,
                    task_path: if default_en { String::new() } else { "PausedFolder".into() },
                });
            }
        }
    }

    // 5. Tareas Programadas y Servicios de terceros (opcional para carga profunda)
    if include_tasks_and_services {
        items.extend(fetch_tasks_and_services());
    }

    items.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| (a.layer as u8).cmp(&(b.layer as u8)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    items
}

#[derive(Deserialize)]
struct PsStartupExtra {
    kind: String,
    name: String,
    path: String,
    cmd: String,
    enabled: bool,
}

fn fetch_tasks_and_services() -> Vec<UniversalStartupItem> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$out = @();
Get-ScheduledTask | Where-Object { $_.TaskPath -notlike '\Microsoft\*' -and $_.State -ne 'Disabled' -or ($_.TaskPath -notlike '\Microsoft\*') } | ForEach-Object {
    $act = ($_.Actions | Select-Object -First 1).Execute
    $out += [PSCustomObject]@{
        kind = 'task'
        name = $_.TaskName
        path = $_.TaskPath
        cmd  = [string]$act
        enabled = ($_.State -ne 'Disabled')
    }
}
Get-CimInstance Win32_Service | Where-Object {
    $_.StartMode -in @('Auto','Manual') -and $_.PathName -and
    $_.PathName -notmatch 'C:\\Windows|Microsoft|AMD|Realtek|OpenSSH|Defender'
} | Select-Object -First 40 | ForEach-Object {
    $out += [PSCustomObject]@{
        kind = 'service'
        name = $_.Name
        path = $_.DisplayName
        cmd  = [string]$_.PathName
        enabled = ($_.State -eq 'Running')
    }
}
$out | ConvertTo-Json -Compress
"#;
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(out) = output else { return Vec::new() };
    let raw = String::from_utf8_lossy(&out.stdout);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let parsed: Vec<PsStartupExtra> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).unwrap_or_default()
    } else if let Ok(single) = serde_json::from_str::<PsStartupExtra>(trimmed) {
        vec![single]
    } else {
        Vec::new()
    };

    parsed
        .into_iter()
        .map(|p| {
            let layer = if p.kind == "task" {
                StartupLayer::ScheduledTask
            } else {
                StartupLayer::ThirdPartyService
            };
            let display_name = if p.kind == "service" {
                format!("{} ({})", p.path, p.name)
            } else {
                p.name.clone()
            };
            let tpath = if p.kind == "service" { p.name } else { p.path };
            UniversalStartupItem {
                high_impact: is_high_impact_hint(&display_name, &p.cmd),
                name: display_name,
                layer,
                layer_label: layer.label().into(),
                requires_admin: layer.requires_admin(),
                enabled: p.enabled,
                command_or_path: p.cmd,
                task_path: tpath,
            }
        })
        .collect()
}

/// Activa o detiene CUALQUIER arranque de Windows (usa acceso directo en HKCU o eleva con UAC Admin para HKLM/ProgramData/Tareas/Servicios).
pub fn set_universal_startup_state(item: &UniversalStartupItem, enable: bool) -> Result<String, String> {
    match item.layer {
        StartupLayer::UserRegistry => toggle_hkcu_run(&item.name, enable),
        StartupLayer::UserFolder => toggle_user_folder(&item.name, enable),
        StartupLayer::MachineRegistry64 => toggle_via_admin_startup_approved(
            r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
            &item.name,
            enable,
        ),
        StartupLayer::MachineRegistry32 => toggle_via_admin_startup_approved(
            r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
            &item.name,
            enable,
        ),
        StartupLayer::CommonFolder => toggle_via_admin_startup_approved(
            r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
            &item.name,
            enable,
        ),
        StartupLayer::ScheduledTask => toggle_scheduled_task_admin(&item.task_path, &item.name, enable),
        StartupLayer::ThirdPartyService => toggle_service_admin(&item.task_path, enable),
    }
}

fn toggle_hkcu_run(name: &str, enable: bool) -> Result<String, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_path = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let bak_path = r"Software\Microsoft\Windows\CurrentVersion\Run_DisabledByPCDoctor";
    let app_path = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    if enable {
        // Si estaba en nuestro backup Run_DisabledByPCDoctor, restaurarlo a Run
        if let Ok(bak) = hkcu.open_subkey_with_flags(bak_path, KEY_READ | KEY_WRITE) {
            if let Ok(val) = bak.get_value::<String, _>(name) {
                let (run_k, _) = hkcu.create_subkey(run_path).map_err(|e| e.to_string())?;
                run_k.set_value(name, &val).map_err(|e| e.to_string())?;
                let _ = bak.delete_value(name);
            }
        }
        // Asegurar flag habilitado (0x02) en StartupApproved\Run
        if let Ok((app_k, _)) = hkcu.create_subkey(app_path) {
            let bytes: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            let reg_val = winreg::RegValue {
                vtype: REG_BINARY,
                bytes: bytes.to_vec(),
            };
            let _ = app_k.set_raw_value(name, &reg_val);
        }
        Ok(format!("'{}' habilitado en inicio de usuario.", name))
    } else {
        let run_k = hkcu
            .open_subkey_with_flags(run_path, KEY_READ | KEY_WRITE)
            .map_err(|e| e.to_string())?;
        if let Ok(val) = run_k.get_value::<String, _>(name) {
            let (bak, _) = hkcu.create_subkey(bak_path).map_err(|e| e.to_string())?;
            bak.set_value(name, &val).map_err(|e| e.to_string())?;
            run_k.delete_value(name).map_err(|e| e.to_string())?;
        }
        Ok(format!("'{}' pausado del inicio de usuario.", name))
    }
}

fn toggle_user_folder(file_name: &str, enable: bool) -> Result<String, String> {
    let roaming = std::env::var("APPDATA").map_err(|e| e.to_string())?;
    let active_dir = Path::new(&roaming).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
    let paused_dir = crate::profiles::StudioSettings::data_dir().join("startup_paused_links");
    let _ = fs::create_dir_all(&paused_dir);

    let (src, dst) = if enable {
        (paused_dir.join(file_name), active_dir.join(file_name))
    } else {
        (active_dir.join(file_name), paused_dir.join(file_name))
    };

    if fs::rename(&src, &dst).is_err() {
        fs::copy(&src, &dst).map_err(|e| format!("No se pudo copiar acceso directo entre discos: {}", e))?;
        fs::remove_file(&src).map_err(|e| format!("Copiado pero no se pudo quitar origen: {}", e))?;
    }
    Ok(format!("'{}' actualizado en carpeta de inicio.", file_name))
}

fn run_elevated_powershell(inner_script: &str) -> Result<(), String> {
    // Como valkyrie_studio.exe ya corre con manifiesto requireAdministrator, ejecuta directo sin doble UAC.
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", inner_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;

    if out.status.success() {
        Ok(())
    } else {
        let err_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err_txt.is_empty() {
            "Error ejecutando acción de Administrador. Asegúrate de abrir la app como Administrador.".into()
        } else {
            err_txt
        })
    }
}

fn toggle_via_admin_startup_approved(reg_ps_path: &str, value_name: &str, enable: bool) -> Result<String, String> {
    let byte0 = if enable { "2" } else { "3" };
    let name_safe = value_name.replace('`', "").replace('$', "").replace('\'', "''");
    let script = format!(
        "New-Item -Path '{}' -Force | Out-Null; $b = [byte[]]({},0,0,0,0,0,0,0,0,0,0,0); Set-ItemProperty -Path '{}' -Name '{}' -Value $b -Type Binary",
        reg_ps_path, byte0, reg_ps_path, name_safe
    );
    run_elevated_powershell(&script)?;
    Ok(format!(
        "'{}' {} a nivel Sistema (Administrador).",
        value_name,
        if enable { "habilitado" } else { "detenido" }
    ))
}

fn toggle_scheduled_task_admin(task_path: &str, task_name: &str, enable: bool) -> Result<String, String> {
    let cmdlet = if enable { "Enable-ScheduledTask" } else { "Disable-ScheduledTask" };
    let tp = task_path.replace('"', "").replace('\'', "''");
    let tn = task_name.replace('"', "").replace('\'', "''");
    let script = format!("{} -TaskPath '{}' -TaskName '{}'", cmdlet, tp, tn);
    run_elevated_powershell(&script)?;
    Ok(format!(
        "Tarea programada '{}' {}.",
        task_name,
        if enable { "habilitada" } else { "deshabilitada" }
    ))
}

fn toggle_service_admin(service_id: &str, enable: bool) -> Result<String, String> {
    let sid = service_id.replace('"', "").replace('\'', "");
    let script = if enable {
        format!("Set-Service -Name '{}' -StartupType Automatic; Start-Service -Name '{}'", sid, sid)
    } else {
        format!("Stop-Service -Name '{}' -Force -ErrorAction SilentlyContinue; Set-Service -Name '{}' -StartupType Manual", sid, sid)
    };
    run_elevated_powershell(&script)?;
    Ok(format!(
        "Servicio '{}' {}.",
        service_id,
        if enable { "iniciado (Automático)" } else { "detenido y pasado a Manual" }
    ))
}
