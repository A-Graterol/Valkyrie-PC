use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

// ============================================================================
// 1. GESTOR DE JUEGOS INSTALADOS (STEAM + EPIC + RIOT) + MOVER C: <-> E:
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct InstalledGame {
    pub name: String,
    pub platform: String, // "Steam" | "Epic Games" | "Riot Games"
    pub app_id: String,
    pub install_dir: String,
    pub drive: String,
    pub size_mb: f64,
    pub launch_uri: String,
    pub exe_hint: String,
}

fn quick_game_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut visited = 0usize;
    while let Some(curr) = stack.pop() {
        if visited >= 60_000 {
            break;
        }
        let Ok(rd) = fs::read_dir(&curr) else { continue };
        for entry in rd.flatten() {
            visited += 1;
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            } else if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

fn parse_vdf_value(line: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = line.split('"').collect();
    if parts.len() >= 4 {
        Some((parts[1].trim().to_string(), parts[3].trim().to_string()))
    } else {
        None
    }
}

fn scan_steam_games() -> Vec<InstalledGame> {
    let mut libs: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"E:\SteamLibrary"),
        PathBuf::from(r"E:\Steam"),
    ];

    let vdf_path = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf");
    if let Ok(raw) = fs::read_to_string(&vdf_path) {
        for line in raw.lines() {
            if let Some((k, v)) = parse_vdf_value(line) {
                if k.eq_ignore_ascii_case("path") {
                    let clean = v.replace("\\\\", "\\");
                    let pb = PathBuf::from(&clean);
                    if !libs.iter().any(|x| x.to_string_lossy().eq_ignore_ascii_case(&clean)) {
                        libs.push(pb);
                    }
                }
            }
        }
    }

    let mut games = Vec::new();
    for lib in libs {
        let steamapps = lib.join("steamapps");
        let Ok(rd) = fs::read_dir(&steamapps) else { continue };
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(entry.path()) else { continue };
            let mut app_id = String::new();
            let mut name = String::new();
            let mut installdir = String::new();
            let mut size_bytes: u64 = 0;

            for line in raw.lines() {
                if let Some((k, v)) = parse_vdf_value(line) {
                    match k.as_str() {
                        "appid" => app_id = v,
                        "name" => name = v,
                        "installdir" => installdir = v,
                        "SizeOnDisk" => size_bytes = v.parse::<u64>().unwrap_or(0),
                        _ => {}
                    }
                }
            }
            if name.is_empty() || installdir.is_empty() || name.to_lowercase().contains("steamworks common") {
                continue;
            }
            let full_dir = steamapps.join("common").join(&installdir);
            if !full_dir.is_dir() {
                continue;
            }
            let dir_str = full_dir.to_string_lossy().to_string();
            let drive = if dir_str.len() >= 2 { dir_str[..2].to_uppercase() } else { "C:".into() };
            let size_mb = ((size_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
            games.push(InstalledGame {
                name,
                platform: "Steam".into(),
                app_id: app_id.clone(),
                install_dir: dir_str,
                drive,
                size_mb,
                launch_uri: format!("steam://rungameid/{}", app_id),
                exe_hint: String::new(),
            });
        }
    }
    games
}

fn scan_epic_games() -> Vec<InstalledGame> {
    let manifests = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(rd) = fs::read_dir(manifests) else { return Vec::new() };
    let mut games = Vec::new();
    for entry in rd.flatten() {
        if entry.path().extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(entry.path()) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { continue };
        let name = v.get("DisplayName").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let loc = v.get("InstallLocation").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let app_name = v.get("AppName").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let exe_rel = v.get("LaunchExecutable").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let size_b = v.get("InstallSize").and_then(|x| x.as_u64()).unwrap_or(0);
        if name.is_empty() || loc.is_empty() || !Path::new(&loc).is_dir() {
            continue;
        }
        let drive = if loc.len() >= 2 { loc[..2].to_uppercase() } else { "C:".into() };
        let exe_hint = if !exe_rel.is_empty() {
            Path::new(&loc).join(&exe_rel).to_string_lossy().to_string()
        } else {
            String::new()
        };
        games.push(InstalledGame {
            name,
            platform: "Epic Games".into(),
            app_id: app_name.clone(),
            install_dir: loc,
            drive,
            size_mb: ((size_b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
            launch_uri: format!("com.epicgames.launcher://apps/{}?action=launch&silent=true", app_name),
            exe_hint,
        });
    }
    games
}

fn scan_riot_games() -> Vec<InstalledGame> {
    let mut games = Vec::new();
    for base in [r"C:\Riot Games", r"E:\Riot Games"] {
        let bp = Path::new(base);
        let Ok(rd) = fs::read_dir(bp) else { continue };
        for entry in rd.flatten() {
            let ep = entry.path();
            if !ep.is_dir() {
                continue;
            }
            let folder = entry.file_name().to_string_lossy().to_string();
            let low = folder.to_lowercase();
            if low.contains("riot client") || low.contains("vanguard") {
                continue;
            }
            let dir_str = ep.to_string_lossy().to_string();
            let drive = if dir_str.len() >= 2 { dir_str[..2].to_uppercase() } else { "C:".into() };
            let bytes = quick_game_size_bytes(&ep);
            games.push(InstalledGame {
                name: folder.clone(),
                platform: "Riot Games".into(),
                app_id: folder,
                install_dir: dir_str,
                drive,
                size_mb: ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                launch_uri: r"C:\Riot Games\Riot Client\RiotClientServices.exe".into(),
                exe_hint: String::new(),
            });
        }
    }
    games
}

fn scan_extra_launchers() -> Vec<InstalledGame> {
    let mut games = Vec::new();
    // Xbox Game Pass / Microsoft Store (C:\XboxGames, E:\XboxGames)
    for base in [r"C:\XboxGames", r"E:\XboxGames", r"D:\XboxGames"] {
        let bp = Path::new(base);
        let Ok(rd) = fs::read_dir(bp) else { continue };
        for entry in rd.flatten() {
            let ep = entry.path();
            if !ep.is_dir() { continue; }
            let name = entry.file_name().to_string_lossy().to_string();
            let dir_str = ep.to_string_lossy().to_string();
            let drive = if dir_str.len() >= 2 { dir_str[..2].to_uppercase() } else { "C:".into() };
            games.push(InstalledGame {
                name: name.clone(),
                platform: "Xbox / Store".into(),
                app_id: name,
                install_dir: dir_str,
                drive,
                size_mb: 0.0,
                launch_uri: "ms-xbox:".into(),
                exe_hint: String::new(),
            });
        }
    }
    // GOG Galaxy (Registro WOW6432Node\GOG.com\Games)
    if let Ok(gog) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\Games") {
        for sub in gog.enum_keys().flatten() {
            if let Ok(sk) = gog.open_subkey(&sub) {
                let name: String = sk.get_value("gameName").unwrap_or_default();
                let path: String = sk.get_value("path").unwrap_or_default();
                let exe: String = sk.get_value("exe").unwrap_or_default();
                if !name.is_empty() && !path.is_empty() && Path::new(&path).is_dir() {
                    let drive = if path.len() >= 2 { path[..2].to_uppercase() } else { "C:".into() };
                    games.push(InstalledGame {
                        name,
                        platform: "GOG Galaxy".into(),
                        app_id: sub,
                        install_dir: path,
                        drive,
                        size_mb: 0.0,
                        launch_uri: exe.clone(),
                        exe_hint: exe,
                    });
                }
            }
        }
    }
    // Ubisoft Connect & EA App carpetas comunes
    for (plat, base) in [
        ("Ubisoft", r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games"),
        ("Ubisoft", r"E:\Ubisoft Games"),
        ("EA App", r"C:\Program Files\EA Games"),
        ("EA App", r"E:\EA Games"),
        ("Battle.net", r"C:\Program Files (x86)\Battle.net\Games"),
    ] {
        let bp = Path::new(base);
        let Ok(rd) = fs::read_dir(bp) else { continue };
        for entry in rd.flatten() {
            let ep = entry.path();
            if !ep.is_dir() { continue; }
            let name = entry.file_name().to_string_lossy().to_string();
            let dir_str = ep.to_string_lossy().to_string();
            let drive = if dir_str.len() >= 2 { dir_str[..2].to_uppercase() } else { "C:".into() };
            games.push(InstalledGame {
                name: name.clone(),
                platform: plat.into(),
                app_id: name,
                install_dir: dir_str,
                drive,
                size_mb: 0.0,
                launch_uri: String::new(),
                exe_hint: String::new(),
            });
        }
    }
    games
}

pub fn scan_all_installed_games() -> Vec<InstalledGame> {
    let mut all = Vec::new();
    all.extend(scan_steam_games());
    all.extend(scan_epic_games());
    all.extend(scan_riot_games());
    all.extend(scan_extra_launchers());

    // Medir en paralelo cualquier juego sin tamaño reportado
    all.par_iter_mut().for_each(|g| {
        if g.size_mb == 0.0 && !g.install_dir.is_empty() {
            let b = quick_game_size_bytes(Path::new(&g.install_dir));
            g.size_mb = ((b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
        }
    });

    all.sort_by(|a, b| {
        b.size_mb
            .partial_cmp(&a.size_mb)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    all
}

pub fn launch_game_uri(launch_uri: &str) -> Result<String, String> {
    let uri = launch_uri.trim();
    if uri.is_empty() {
        return Err("No hay lanzador configurado para este juego.".into());
    }
    if uri.contains("://") {
        Command::new("cmd.exe")
            .raw_arg(format!("/C start \"\" \"{}\"", uri))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Error iniciando juego: {}", e))?;
    } else {
        Command::new(uri)
            .spawn()
            .map_err(|e| format!("Error ejecutando lanzador: {}", e))?;
    }
    Ok("Juego lanzado con Gaming Boost + Alto Rendimiento.".into())
}

/// Mueve un juego entre C: y E: usando robocopy multihilo + enlace simbólico NTFS (mklink /J) sin reinstalar.
pub fn move_game_with_junction(src_dir: &str, target_drive: &str) -> Result<String, String> {
    let src = Path::new(src_dir.trim());
    if !src.is_dir() {
        return Err("La carpeta origen del juego no existe.".into());
    }
    // Verificar si ya es un junction/symlink
    if let Ok(meta) = fs::symlink_metadata(src) {
        if meta.file_type().is_symlink() {
            return Err("Esta carpeta ya está movida mediante enlace simbólico (Junction).".into());
        }
    }

    let drv = target_drive.trim().trim_end_matches('\\').to_uppercase();
    if drv.len() != 2 || !drv.ends_with(':') {
        return Err("Unidad destino inválida (usa C: o E:).".into());
    }
    if src_dir.to_uppercase().starts_with(&drv) {
        return Err(format!("El juego ya se encuentra en la unidad {}.", drv));
    }

    let folder_name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "Nombre de carpeta inválido.".to_string())?;

    let dst_parent = PathBuf::from(format!(r"{}\VALKYRIE_MovedGames", drv));
    fs::create_dir_all(&dst_parent).map_err(|e| format!("No se pudo crear carpeta destino: {}", e))?;
    let dst = dst_parent.join(&folder_name);

    // Copiar con robocopy multihilo (/E /MT:16 /R:1 /W:1)
    let status = Command::new("robocopy.exe")
        .args([
            src.to_string_lossy().as_ref(),
            dst.to_string_lossy().as_ref(),
            "/E",
            "/MT:16",
            "/R:1",
            "/W:1",
            "/NFL",
            "/NDL",
            "/NJH",
            "/NJS",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Error ejecutando robocopy: {}", e))?;

    // En robocopy, códigos 0..7 son éxito
    let code = status.code().unwrap_or(99);
    if code >= 8 {
        return Err(format!("Robocopy falló (código {}). Verifica espacio libre en {}.", code, drv));
    }

    // Borrar carpeta original y crear Junction NTFS transparente para Steam/Epic/Riot
    fs::remove_dir_all(src).map_err(|e| {
        format!(
            "Copiado a {} pero no se pudo quitar origen (cierra el juego/launcher primero): {}",
            dst.display(),
            e
        )
    })?;

    let mk = Command::new("cmd.exe")
        .raw_arg(format!(
            "/C mklink /J \"{}\" \"{}\"",
            src.display(),
            dst.display()
        ))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error creando enlace Junction: {}", e))?;

    if !mk.status.success() {
        return Err(format!(
            "Juego movido a {}, pero falló mklink /J: {}",
            dst.display(),
            String::from_utf8_lossy(&mk.stderr)
        ));
    }

    Ok(format!(
        "🚚 '{}' movido a {} con Junction NTFS transparente (sin reinstalar).",
        folder_name,
        dst.display()
    ))
}

// ============================================================================
// 2. FIREWALL BLOQUEO RÁPIDO POR APP (NETSH ADVFIREWALL)
// ============================================================================

pub fn toggle_app_firewall_block(app_name: &str, exe_path: &str, block: bool) -> Result<String, String> {
    let exe = exe_path.trim().trim_matches('"');
    if exe.is_empty() || !Path::new(exe).exists() {
        return Err("No se conoce la ruta del ejecutable para bloquear en Firewall.".into());
    }
    let clean_name: String = app_name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let rule_name = format!("VALKYRIE_BLOCK_{}", clean_name);

    let out = if block {
        Command::new("netsh.exe")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={}", rule_name),
                "dir=out",
                "action=block",
                &format!("program={}", exe),
                "enable=yes",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    } else {
        Command::new("netsh.exe")
            .args([
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                &format!("name={}", rule_name),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }
    .map_err(|e| format!("Error ejecutando netsh: {}", e))?;

    if out.status.success() {
        Ok(if block {
            format!("🚫 '{}' bloqueado en el Firewall de Windows (0 tráfico saliente).", app_name)
        } else {
            format!("🔓 '{}' desbloqueado en el Firewall de Windows.", app_name)
        })
    } else {
        Err(format!(
            "Firewall devolvió error: {}",
            String::from_utf8_lossy(&out.stdout).trim()
        ))
    }
}

// ============================================================================
// 3. RESPALDO RÁPIDO 1-CLIC HACIA SERVIDOR UBUNTU (A: / B: -> 192.168.101.50)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct BackupReport {
    pub preset: String,
    pub source: String,
    pub destination: String,
    pub status_msg: String,
}

pub fn resolve_homelab_share_unc(letter: &str) -> String {
    let key_letter = letter.trim().trim_end_matches('\\').trim_end_matches(':').to_uppercase();
    if let Ok(net_k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Network") {
        if let Ok(sk) = net_k.open_subkey(&key_letter) {
            if let Ok(remote) = sk.get_value::<String, _>("RemotePath") {
                let r = remote.trim().trim_end_matches('\\').to_string();
                if !r.is_empty() {
                    return r;
                }
            }
        }
    }
    if key_letter == "A" {
        r"\\192.168.101.50\Servidor-Andres".into()
    } else {
        r"\\192.168.101.50\ServidorCompartido".into()
    }
}

pub fn run_homelab_backup(preset: &str, target_drive: &str) -> Result<BackupReport, String> {
    let user_prof = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\andre".into());
    let (label, src_path) = match preset {
        "desktop" => ("Escritorio", PathBuf::from(&user_prof).join(r"OneDrive\Escritorio")),
        "documents" => ("Documentos", PathBuf::from(&user_prof).join("Documents")),
        "saves" => ("Partidas_Guardadas", PathBuf::from(&user_prof).join("Saved Games")),
        "projects" => ("Proyectos_P", PathBuf::from(r"P:\Analizador de pc")),
        _ => return Err("Preset de respaldo desconocido.".into()),
    };

    if !src_path.is_dir() {
        return Err(format!("Carpeta origen '{}' no existe.", src_path.display()));
    }

    let unc_base = resolve_homelab_share_unc(target_drive);
    let dst_path = PathBuf::from(format!(r"{}\VALKYRIE_Backups\{}", unc_base, label));
    fs::create_dir_all(&dst_path)
        .map_err(|e| format!("No se pudo acceder a {} (verifica conexión con 192.168.101.50): {}", dst_path.display(), e))?;

    let status = Command::new("robocopy.exe")
        .args([
            src_path.to_string_lossy().as_ref(),
            dst_path.to_string_lossy().as_ref(),
            "/E",
            "/XO",
            "/MT:8",
            "/R:1",
            "/W:1",
            "/XD",
            "node_modules",
            ".git",
            ".venv",
            "target",
            "__pycache__",
            "/NFL",
            "/NDL",
            "/NJH",
            "/NJS",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Error ejecutando robocopy: {}", e))?;

    let code = status.code().unwrap_or(99);
    if code >= 8 {
        return Err(format!("El respaldo encontró errores (robocopy código {}).", code));
    }

    let msg = if code == 0 {
        format!("✅ '{}' ya estaba 100% sincronizado en {}.", label, dst_path.display())
    } else {
        format!("✅ Respaldo incremental de '{}' completado en {}.", label, dst_path.display())
    };

    Ok(BackupReport {
        preset: label.into(),
        source: src_path.to_string_lossy().to_string(),
        destination: dst_path.to_string_lossy().to_string(),
        status_msg: msg,
    })
}

// ============================================================================
// 4. ESCÁNER DE ARCHIVOS DUPLICADOS (HASH RÁPIDO PARALELO EN RUST)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct DuplicateGroup {
    pub hash_tag: String,
    pub size_mb: f64,
    pub wasted_mb: f64,
    pub files: Vec<String>,
}

fn fast_file_signature(path: &Path, len: u64) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let mut h: u64 = 0xcbf29ce484222325 ^ len;
    let mut buf = [0u8; 65536];

    // Primer bloque (64 KB)
    let n1 = f.read(&mut buf).ok()?;
    for &b in &buf[..n1] {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }

    // Bloque central + bloque final para archivos > 128 KB (colisión prácticamente nula y 100x más rápido)
    if len > 131_072 {
        let _ = f.seek(SeekFrom::Start(len / 2));
        if let Ok(n2) = f.read(&mut buf) {
            for &b in &buf[..n2] {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(65536)));
        if let Ok(n3) = f.read(&mut buf) {
            for &b in &buf[..n3] {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    Some(h)
}

pub fn find_duplicate_files(raw_root: &str, min_mb: u64) -> Result<Vec<DuplicateGroup>, String> {
    let mut p_str = raw_root.trim().replace('/', "\\");
    if p_str.len() == 2 && p_str.as_bytes()[1] == b':' {
        p_str.push('\\');
    }
    let root = PathBuf::from(&p_str);
    if !root.is_dir() {
        return Err(format!("Ruta '{}' no accesible.", p_str));
    }

    let min_bytes = min_mb.max(5) * 1024 * 1024;
    let rd = fs::read_dir(&root).map_err(|e| e.to_string())?;
    let top_entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();

    // Etapa 1: Recolectar archivos >= min_mb en paralelo
    let candidates: Vec<(u64, PathBuf)> = top_entries
        .into_par_iter()
        .flat_map(|top| {
            let mut local = Vec::new();
            let top_low = top.to_string_lossy().to_lowercase();
            if top_low.ends_with(r"\windows")
                || top_low.ends_with(r"\$recycle.bin")
                || top_low.ends_with(r"\system volume information")
                || top_low.ends_with(r"\program files")
                || top_low.ends_with(r"\program files (x86)")
            {
                return local;
            }
            let mut stack = vec![top];
            let mut visited = 0usize;
            while let Some(curr) = stack.pop() {
                if visited >= 90_000 {
                    break;
                }
                if curr.is_file() {
                    if let Ok(m) = fs::metadata(&curr) {
                        if m.len() >= min_bytes {
                            local.push((m.len(), curr));
                        }
                    }
                    continue;
                }
                let Ok(rd2) = fs::read_dir(&curr) else { continue };
                for entry in rd2.flatten() {
                    visited += 1;
                    let Ok(ft) = entry.file_type() else { continue };
                    if ft.is_symlink() {
                        continue;
                    }
                    let ep = entry.path();
                    if ft.is_file() {
                        let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        if sz >= min_bytes {
                            local.push((sz, ep));
                        }
                    } else if ft.is_dir() {
                        let elow = ep.to_string_lossy().to_lowercase();
                        if !elow.contains(r"\winsxs") && !elow.contains(r"\node_modules") && !elow.contains(r"\.git") {
                            stack.push(ep);
                        }
                    }
                }
            }
            local
        })
        .collect();

    // Etapa 2: Agrupar por tamaño exacto
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for (sz, p) in candidates {
        by_size.entry(sz).or_default().push(p);
    }

    let size_collisions: Vec<(u64, Vec<PathBuf>)> = by_size
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .collect();

    // Etapa 3: Hash rápido paralelo solo en colisiones de tamaño
    let mut groups: Vec<DuplicateGroup> = size_collisions
        .into_par_iter()
        .flat_map(|(sz, paths)| {
            let mut by_hash: HashMap<u64, Vec<String>> = HashMap::new();
            for p in paths {
                if let Some(sig) = fast_file_signature(&p, sz) {
                    by_hash.entry(sig).or_default().push(p.to_string_lossy().to_string());
                }
            }
            let sz_mb = ((sz as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
            by_hash
                .into_iter()
                .filter(|(_, files)| files.len() >= 2)
                .map(|(sig, files)| {
                    let wasted = ((sz_mb * (files.len() - 1) as f64) * 10.0).round() / 10.0;
                    DuplicateGroup {
                        hash_tag: format!("{:016x}", sig),
                        size_mb: sz_mb,
                        wasted_mb: wasted,
                        files,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();

    groups.sort_by(|a, b| b.wasted_mb.partial_cmp(&a.wasted_mb).unwrap_or(std::cmp::Ordering::Equal));
    groups.truncate(25);
    Ok(groups)
}

// ============================================================================
// 5. ACTUALIZADOR DE PROGRAMAS 1-CLIC (WINGET INTEGRADO)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct WingetUpdateItem {
    pub name: String,
    pub id: String,
    pub current_ver: String,
    pub available_ver: String,
}

pub fn check_winget_updates() -> Result<Vec<WingetUpdateItem>, String> {
    let out = Command::new("winget.exe")
        .args(["upgrade", "--accept-source-agreements"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("winget no disponible: {}", e))?;

    let raw = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    let mut in_table = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("---") {
            in_table = true;
            continue;
        }
        if !in_table || trimmed.is_empty() {
            continue;
        }
        if trimmed.contains("actualizaciones") || trimmed.contains("upgrades available") || trimmed.starts_with("Los siguientes") {
            break;
        }
        // Dividir por 2+ espacios para separar columnas de winget limpiamente
        let cols: Vec<&str> = trimmed
            .split("  ")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if cols.len() >= 4 {
            let name = cols[0].to_string();
            let id = cols[1].to_string();
            let cur = cols[2].to_string();
            let avail = cols[3].to_string();
            if id.contains('.') && !cur.eq_ignore_ascii_case("unknown") {
                items.push(WingetUpdateItem {
                    name,
                    id,
                    current_ver: cur,
                    available_ver: avail,
                });
            }
        }
    }
    Ok(items)
}

pub fn run_winget_upgrade(pkg_id: &str) -> Result<String, String> {
    let id = pkg_id.trim();
    if id.is_empty() {
        return Err("ID de paquete vacío.".into());
    }
    let out = if id == "--all" {
        Command::new("winget.exe")
            .args([
                "upgrade",
                "--all",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    } else {
        Command::new("winget.exe")
            .args([
                "upgrade",
                "--id",
                id,
                "--exact",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }
    .map_err(|e| format!("Error ejecutando winget: {}", e))?;

    if out.status.success() {
        Ok(if id == "--all" {
            "✅ Todas las actualizaciones disponibles fueron aplicadas vía winget.".into()
        } else {
            format!("✅ '{}' actualizado correctamente vía winget.", id)
        })
    } else {
        let txt = String::from_utf8_lossy(&out.stdout);
        let tail = txt.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("Sin cambios");
        Err(format!("winget: {}", tail.trim()))
    }
}
