use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x08000000;

// ============================================================================
// #23 LIMPIADOR DE CACHÉ DE NAVEGADORES (SOLO CACHÉ — CERO COOKIES/PASSWORDS)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct BrowserCacheInfo {
    pub id: String,
    pub name: String,
    pub detected: bool,
    pub size_mb: f64,
    pub file_count: usize,
    pub cache_paths: Vec<String>,
}

fn dir_size_and_count(path: &Path, depth: u8) -> (u64, usize) {
    if depth > 6 || !path.exists() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut count = 0usize;
    if let Ok(rd) = fs::read_dir(path) {
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok(md) = entry.metadata() {
                if md.is_file() {
                    bytes = bytes.saturating_add(md.len());
                    count += 1;
                } else if md.is_dir() {
                    let (b, c) = dir_size_and_count(&p, depth + 1);
                    bytes = bytes.saturating_add(b);
                    count += c;
                }
            }
        }
    }
    (bytes, count)
}

fn collect_chromium_cache_dirs(user_data: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if !user_data.exists() {
        return out;
    }
    let cache_subs = [
        "Cache\\Cache_Data",
        "Cache",
        "Code Cache",
        "GPUCache",
        "DawnCache",
        "GrShaderCache",
        "Service Worker\\CacheStorage",
    ];
    if let Ok(rd) = fs::read_dir(user_data) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "Default" || name.starts_with("Profile ") || name == "Guest Profile" {
                let prof = entry.path();
                for sub in &cache_subs {
                    let c = prof.join(sub);
                    if c.is_dir() {
                        out.push(c);
                    }
                }
            }
        }
    }
    // Opera/Opera GX stores directly in profile root without Default
    for sub in &cache_subs {
        let c = user_data.join(sub);
        if c.is_dir() {
            out.push(c);
        }
    }
    out
}

fn collect_firefox_cache_dirs(local_app: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let profiles = local_app.join("Mozilla\\Firefox\\Profiles");
    if let Ok(rd) = fs::read_dir(&profiles) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                for sub in ["cache2", "startupCache", "thumbnails"] {
                    let c = p.join(sub);
                    if c.is_dir() {
                        out.push(c);
                    }
                }
            }
        }
    }
    out
}

pub fn scan_browser_caches() -> Vec<BrowserCacheInfo> {
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
    let roaming = PathBuf::from(std::env::var("APPDATA").unwrap_or_default());

    let defs: Vec<(&str, &str, Vec<PathBuf>)> = vec![
        ("chrome", "Google Chrome", collect_chromium_cache_dirs(&local.join("Google\\Chrome\\User Data"))),
        ("edge", "Microsoft Edge", collect_chromium_cache_dirs(&local.join("Microsoft\\Edge\\User Data"))),
        ("brave", "Brave Browser", collect_chromium_cache_dirs(&local.join("BraveSoftware\\Brave-Browser\\User Data"))),
        ("opera", "Opera / Opera GX", {
            let mut v = collect_chromium_cache_dirs(&local.join("Opera Software\\Opera Stable"));
            v.extend(collect_chromium_cache_dirs(&local.join("Opera Software\\Opera GX Stable")));
            v.extend(collect_chromium_cache_dirs(&roaming.join("Opera Software\\Opera Stable")));
            v.extend(collect_chromium_cache_dirs(&roaming.join("Opera Software\\Opera GX Stable")));
            v
        }),
        ("vivaldi", "Vivaldi", collect_chromium_cache_dirs(&local.join("Vivaldi\\User Data"))),
        ("firefox", "Mozilla Firefox", collect_firefox_cache_dirs(&local)),
    ];

    defs.into_iter()
        .map(|(id, name, dirs)| {
            let mut dedup = HashSet::new();
            let unique: Vec<PathBuf> = dirs
                .into_iter()
                .filter(|p| dedup.insert(p.to_string_lossy().to_lowercase()))
                .collect();
            let mut total_b = 0u64;
            let mut total_c = 0usize;
            for d in &unique {
                let (b, c) = dir_size_and_count(d, 0);
                total_b = total_b.saturating_add(b);
                total_c += c;
            }
            BrowserCacheInfo {
                id: id.to_string(),
                name: name.to_string(),
                detected: !unique.is_empty(),
                size_mb: ((total_b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                file_count: total_c,
                cache_paths: unique.iter().map(|p| p.to_string_lossy().to_string()).collect(),
            }
        })
        .collect()
}

fn clear_dir_contents(dir: &Path) -> u64 {
    let mut freed = 0u64;
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok(md) = entry.metadata() {
                if md.is_file() {
                    let len = md.len();
                    if fs::remove_file(&p).is_ok() {
                        freed = freed.saturating_add(len);
                    }
                } else if md.is_dir() {
                    freed = freed.saturating_add(clear_dir_contents(&p));
                    let _ = fs::remove_dir(&p);
                }
            }
        }
    }
    freed
}

pub fn clean_browser_caches(selected_ids: &[String]) -> (f64, usize) {
    let all = scan_browser_caches();
    let filter_all = selected_ids.is_empty();
    let mut freed_bytes = 0u64;
    let mut cleaned_browsers = 0usize;

    for b in all {
        if !b.detected {
            continue;
        }
        if filter_all || selected_ids.iter().any(|id| id == &b.id) {
            let mut b_freed = 0u64;
            for p in &b.cache_paths {
                b_freed = b_freed.saturating_add(clear_dir_contents(Path::new(p)));
            }
            freed_bytes = freed_bytes.saturating_add(b_freed);
            cleaned_browsers += 1;
        }
    }
    let mb = ((freed_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
    (mb, cleaned_browsers)
}

// ============================================================================
// #24 DESINSTALADOR DE BLOATWARE DE WINDOWS (APPX)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct BloatwareItem {
    pub name: String,
    pub package_full_name: String,
    pub category: String,
    pub description: String,
}

const KNOWN_BLOATWARE: &[(&str, &str, &str)] = &[
    ("Microsoft.BingNews", "Noticias / MSN", "Widget y app de noticias MSN"),
    ("Microsoft.BingWeather", "Noticias / MSN", "App de clima MSN"),
    ("Microsoft.BingFinance", "Noticias / MSN", "App de finanzas MSN"),
    ("Microsoft.BingSports", "Noticias / MSN", "App de deportes MSN"),
    ("Microsoft.MicrosoftSolitaireCollection", "Juegos Preinstalados", "Colección de Solitario con anuncios"),
    ("Microsoft.549981C3F5F10", "Asistente", "Cortana (descontinuada)"),
    ("Microsoft.GetHelp", "Soporte", "App Obtener Ayuda de Microsoft"),
    ("Microsoft.Getstarted", "Soporte", "Sugerencias y primeros pasos"),
    ("Microsoft.MicrosoftOfficeHub", "Promocional", "Hub promocional de Microsoft 365"),
    ("Microsoft.People", "Social", "App Contactos de Windows"),
    ("Microsoft.SkypeApp", "Social", "Skype preinstalado"),
    ("Microsoft.Todos", "Productividad", "Microsoft To Do"),
    ("Microsoft.ZuneMusic", "Multimedia", "Groove / Reproductor multimedia legacy"),
    ("Microsoft.ZuneVideo", "Multimedia", "Películas y TV"),
    ("Microsoft.WindowsFeedbackHub", "Telemetría", "Centro de opiniones de Windows"),
    ("Microsoft.PowerAutomateDesktop", "Productividad", "Power Automate Desktop"),
    ("Microsoft.YourPhone", "Conectividad", "Enlace Móvil (Phone Link)"),
    ("Clipchamp.Clipchamp", "Multimedia", "Editor de video Clipchamp"),
    ("Microsoft.XboxSpeechToTextOverlay", "Xbox", "Superposición voz a texto Xbox"),
    ("Microsoft.MixedReality.Portal", "VR", "Portal de Realidad Mixta"),
    ("MicrosoftTeams", "Social", "Microsoft Teams personal"),
    ("Microsoft.WindowsMaps", "Utilidades", "Mapas de Windows"),
    ("Microsoft.WindowsAlarms", "Utilidades", "Reloj y alarmas"),
    ("Microsoft.WindowsSoundRecorder", "Utilidades", "Grabadora de voz"),
    ("king.com.", "Juegos Preinstalados", "Juego promocional preinstalado (Candy Crush)"),
    ("BytedancePte.Ltd.TikTok", "Promocional", "App promocional TikTok"),
    ("SpotifyAB.SpotifyMusic", "Promocional", "Spotify Store preinstalado"),
    ("7EE7776C.LinkedInforWindows", "Promocional", "LinkedIn preinstalado"),
];

pub fn list_bloatware_apps() -> Vec<BloatwareItem> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
Get-AppxPackage | Select-Object Name, PackageFullName | ConvertTo-Json -Compress
"#;
    let mut out = Vec::new();
    if let Ok(res) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let raw = String::from_utf8_lossy(&res.stdout);
        let parsed: serde_json::Value = serde_json::from_str(raw.trim()).unwrap_or(serde_json::Value::Null);
        let arr = if let Some(a) = parsed.as_array() {
            a.clone()
        } else if parsed.is_object() {
            vec![parsed]
        } else {
            vec![]
        };

        for item in arr {
            let name = item.get("Name").and_then(|x| x.as_str()).unwrap_or("");
            let full = item.get("PackageFullName").and_then(|x| x.as_str()).unwrap_or("");
            if name.is_empty() || full.is_empty() {
                continue;
            }
            for (pat, cat, desc) in KNOWN_BLOATWARE {
                if name.eq_ignore_ascii_case(pat) || name.to_lowercase().starts_with(&pat.to_lowercase()) {
                    out.push(BloatwareItem {
                        name: name.to_string(),
                        package_full_name: full.to_string(),
                        category: cat.to_string(),
                        description: desc.to_string(),
                    });
                    break;
                }
            }
        }
    }
    out.sort_by(|a, b| a.category.cmp(&b.category).then(a.name.cmp(&b.name)));
    out
}

pub fn remove_bloatware_app(package_full_name: &str) -> Result<String, String> {
    if package_full_name.is_empty()
        || !package_full_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' || c == '~')
    {
        return Err("Nombre de paquete AppX inválido.".into());
    }
    let ps = format!(
        "$ProgressPreference='SilentlyContinue'; Remove-AppxPackage -Package '{}' -ErrorAction Stop",
        package_full_name
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("No se pudo ejecutar PowerShell: {}", e))?;

    if out.status.success() {
        Ok(format!("✅ Bloatware eliminado: {}", package_full_name))
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            "Windows protegió este paquete o requiere reinicio.".into()
        } else {
            err
        })
    }
}

// ============================================================================
// #25 TREEMAP VISUAL DE DISCO (REUTILIZA disk_explorer)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct TreemapBlock {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub size_mb: f64,
    pub pct: f64,
    pub color: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TreemapResult {
    pub root: String,
    pub total_mb: f64,
    pub blocks: Vec<TreemapBlock>,
}

fn color_for_entry(name: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return "#38bdf8"; // cyan folder
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "#a855f7",
        "zip" | "rar" | "7z" | "iso" | "tar" | "gz" => "#f59e0b",
        "exe" | "msi" | "dll" | "pak" | "vpk" => "#ef4444",
        "png" | "jpg" | "jpeg" | "webp" | "psd" => "#22c55e",
        _ => "#64748b",
    }
}

pub fn build_disk_treemap(scan: &crate::disk_explorer::DiskScanResult) -> TreemapResult {
    let total_bytes: u64 = scan.entries.iter().map(|e| e.size_bytes).sum();
    let denom = total_bytes.max(1) as f64;
    let mut blocks = Vec::new();
    let mut others_bytes = 0u64;

    for (idx, e) in scan.entries.iter().enumerate() {
        if e.size_bytes == 0 {
            continue;
        }
        if idx < 18 {
            let pct = ((e.size_bytes as f64 / denom) * 1000.0).round() / 10.0;
            blocks.push(TreemapBlock {
                name: e.name.clone(),
                path: e.path.clone(),
                is_dir: e.is_dir,
                size_bytes: e.size_bytes,
                size_mb: ((e.size_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                pct,
                color: color_for_entry(&e.name, e.is_dir).to_string(),
            });
        } else {
            others_bytes = others_bytes.saturating_add(e.size_bytes);
        }
    }

    if others_bytes > 0 {
        let pct = ((others_bytes as f64 / denom) * 1000.0).round() / 10.0;
        blocks.push(TreemapBlock {
            name: "Otros elementos".into(),
            path: scan.current_path.clone(),
            is_dir: true,
            size_bytes: others_bytes,
            size_mb: ((others_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
            pct,
            color: "#475569".into(),
        });
    }

    TreemapResult {
        root: scan.current_path.clone(),
        total_mb: ((total_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
        blocks,
    }
}

// ============================================================================
// #26 CARPETAS VACÍAS Y ACCESOS DIRECTOS ROTOS (.LNK)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct EmptyAndBrokenReport {
    pub empty_dirs: Vec<String>,
    pub broken_shortcuts: Vec<BrokenShortcut>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BrokenShortcut {
    pub lnk_path: String,
    pub missing_target: String,
}

fn find_empty_dirs_rec(dir: &Path, depth: u8, out: &mut Vec<String>) {
    if depth > 4 || out.len() >= 120 {
        return;
    }
    let lower = dir.to_string_lossy().to_lowercase();
    if lower.contains("\\windows")
        || lower.contains("\\program files")
        || lower.contains("\\appdata")
        || lower.contains("\\.git")
        || lower.contains("\\node_modules")
    {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries = 0usize;
    let mut subdirs = Vec::new();
    for entry in rd.flatten() {
        entries += 1;
        let p = entry.path();
        if entry.metadata().map(|m| m.is_dir()).unwrap_or(false) {
            subdirs.push(p);
        }
    }
    if entries == 0 && depth > 0 {
        out.push(dir.to_string_lossy().to_string());
    } else {
        for sd in subdirs {
            find_empty_dirs_rec(&sd, depth + 1, out);
        }
    }
}

fn find_broken_shortcuts() -> Vec<BrokenShortcut> {
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$sh = New-Object -ComObject WScript.Shell
$roots = @(
    [Environment]::GetFolderPath('Desktop'),
    [Environment]::GetFolderPath('CommonDesktopDirectory'),
    [Environment]::GetFolderPath('StartMenu')
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -Unique
$broken = @()
foreach ($r in $roots) {
    Get-ChildItem -Path $r -Filter *.lnk -Recurse -ErrorAction SilentlyContinue | Select-Object -First 250 | ForEach-Object {
        try {
            $sc = $sh.CreateShortcut($_.FullName)
            $t = $sc.TargetPath
            if ($t -and $t -match '^[A-Za-z]:\\' -and -not (Test-Path -LiteralPath $t)) {
                $broken += [PSCustomObject]@{ lnk = $_.FullName; target = $t }
            }
        } catch {}
    }
}
@($broken) | ConvertTo-Json -Compress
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
            let lnk = item.get("lnk").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let target = item.get("target").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if !lnk.is_empty() {
                out.push(BrokenShortcut {
                    lnk_path: lnk,
                    missing_target: target,
                });
            }
        }
    }
    out
}

pub fn scan_empty_and_broken(custom_root: Option<&str>) -> EmptyAndBrokenReport {
    let mut empty_dirs = Vec::new();
    if let Some(root) = custom_root.filter(|s| !s.trim().is_empty()) {
        find_empty_dirs_rec(Path::new(root), 0, &mut empty_dirs);
    } else if let Ok(profile) = std::env::var("USERPROFILE") {
        let base = PathBuf::from(profile);
        for sub in ["Downloads", "Documents", "Desktop", "Pictures", "Videos"] {
            let p = base.join(sub);
            if p.is_dir() {
                find_empty_dirs_rec(&p, 0, &mut empty_dirs);
            }
        }
    }
    let broken_shortcuts = find_broken_shortcuts();
    EmptyAndBrokenReport {
        empty_dirs,
        broken_shortcuts,
    }
}

pub fn clean_empty_and_broken(empty_dirs: &[String], broken_lnks: &[String]) -> (usize, usize) {
    let mut dirs_removed = 0usize;
    let mut lnks_removed = 0usize;
    for d in empty_dirs {
        // fs::remove_dir ONLY deletes if truly empty — 100% safe against data loss
        if fs::remove_dir(Path::new(d)).is_ok() {
            dirs_removed += 1;
        }
    }
    for l in broken_lnks {
        if l.to_lowercase().ends_with(".lnk") && fs::remove_file(Path::new(l)).is_ok() {
            lnks_removed += 1;
        }
    }
    (dirs_removed, lnks_removed)
}

// ============================================================================
// #30 GESTOR DE BACKUPS UNIVERSAL (LOCAL, USB, RED/SMB)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct BackupDestination {
    pub label: String,
    pub path: String,
    pub kind: String,
    pub free_gb: f64,
}

pub fn list_backup_destinations() -> Vec<BackupDestination> {
    let drives = crate::disk_explorer::list_all_drives();
    let mut out = Vec::new();
    for d in drives {
        let fs_up = d.fs_type.to_uppercase();
        let kind = if d.mount.starts_with("\\\\") || fs_up.contains("SMB") || fs_up.contains("CIFS") {
            "Red / NAS / SMB"
        } else if fs_up.contains("FAT") {
            "USB / Extraíble"
        } else {
            "Disco Local"
        };
        out.push(BackupDestination {
            label: format!("{} ({} · {:.1} GB libres)", d.letter, kind, d.free_gb),
            path: format!("{}\\Valkyrie_Backups", d.letter.trim_end_matches('\\')),
            kind: kind.to_string(),
            free_gb: d.free_gb,
        });
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct UniversalBackupResult {
    pub destination: String,
    pub mode: String,
    pub copied_sources: Vec<String>,
    pub errors: Vec<String>,
}

pub fn run_universal_backup(mode: &str, dest_root: &str) -> Result<UniversalBackupResult, String> {
    let dest_clean = dest_root.trim();
    if dest_clean.is_empty() {
        return Err("Especifica una ruta de destino válida (ej. D:\\Backups o \\\\server\\share).".into());
    }
    let dest_base = PathBuf::from(dest_clean);
    fs::create_dir_all(&dest_base)
        .map_err(|e| format!("No se pudo crear la carpeta destino '{}': {}", dest_clean, e))?;

    let profile = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
    let mut sources: Vec<(&str, PathBuf)> = Vec::new();
    match mode {
        "saves" => {
            sources.push(("SavedGames", profile.join("Saved Games")));
            sources.push(("MyGames", profile.join("Documents\\My Games")));
        }
        "docs" => {
            sources.push(("Documents", profile.join("Documents")));
            sources.push(("Desktop", profile.join("Desktop")));
        }
        "config" => {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    sources.push(("ValkyrieData", dir.join("data")));
                }
            }
        }
        _ => {
            sources.push(("SavedGames", profile.join("Saved Games")));
            sources.push(("MyGames", profile.join("Documents\\My Games")));
            sources.push(("Documents", profile.join("Documents")));
        }
    }

    let mut copied_sources = Vec::new();
    let mut errors = Vec::new();

    for (name, src) in sources {
        if !src.is_dir() {
            continue;
        }
        let target = dest_base.join(name);
        let status = Command::new("robocopy.exe")
            .args([
                src.to_string_lossy().as_ref(),
                target.to_string_lossy().as_ref(),
                "/E",
                "/XO",
                "/R:1",
                "/W:1",
                "/NP",
                "/NFL",
                "/NDL",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        match status {
            Ok(s) if s.code().unwrap_or(16) < 8 => {
                copied_sources.push(format!("{} -> {}", name, target.to_string_lossy()));
            }
            Ok(s) => {
                errors.push(format!("{} (código robocopy {})", name, s.code().unwrap_or(-1)));
            }
            Err(e) => {
                errors.push(format!("{}: {}", name, e));
            }
        }
    }

    Ok(UniversalBackupResult {
        destination: dest_clean.to_string(),
        mode: mode.to_string(),
        copied_sources,
        errors,
    })
}

// ============================================================================
// #31 REPARADOR DE WINDOWS UPDATE Y MICROSOFT STORE
// ============================================================================
pub fn repair_windows_update_and_store(include_store: bool) -> Result<String, String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let store_cmd = if include_store {
        "Start-Process 'wsreset.exe' -WindowStyle Hidden -ErrorAction SilentlyContinue; $steps += 'Caché de Microsoft Store reiniciada (wsreset)'"
    } else {
        ""
    };

    let ps = format!(
        r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='SilentlyContinue';
$steps = @()
net stop wuauserv | Out-Null
net stop bits | Out-Null
net stop cryptsvc | Out-Null
$steps += 'Servicios wuauserv/bits/cryptsvc detenidos'
$sd = 'C:\Windows\SoftwareDistribution'
if (Test-Path $sd) {{
    Rename-Item -Path $sd -NewName 'SoftwareDistribution.bak_{ts}' -Force -ErrorAction SilentlyContinue
    if (-not (Test-Path $sd)) {{ $steps += 'Carpeta SoftwareDistribution renombrada (caché limpia)' }}
    else {{ $steps += 'SoftwareDistribution en uso parcial (se limpiará al reiniciar)' }}
}}
net start cryptsvc | Out-Null
net start bits | Out-Null
net start wuauserv | Out-Null
$steps += 'Servicios de Windows Update reiniciados'
{store_cmd}
$steps -join ' · '
"#,
        ts = ts,
        store_cmd = store_cmd
    );

    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error ejecutando reparador: {}", e))?;

    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if msg.is_empty() {
        Ok("Windows Update y servicios reiniciados.".into())
    } else {
        Ok(msg)
    }
}

// ============================================================================
// #32 LIMPIADOR SEGURO DE REGISTRO (SOLO ENTRADAS HUÉRFANAS + BACKUP .REG)
// ============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct RegistryOrphan {
    pub hive: String,
    pub subkey: String,
    pub display_name: String,
    pub missing_path: String,
}

fn extract_exe_from_uninstall_cmd(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    // Ignore msiexec / rundll32 / system uninstallers — never mark those as orphan
    if lower.contains("msiexec") || lower.contains("rundll32") || lower.contains("cmd.exe") {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().map(|s| s.to_string())
    } else {
        trimmed.split_whitespace().next().map(|s| s.to_string())
    }
}

fn scan_uninstall_hive(hive_name: &str, root: RegKey, base_path: &str, out: &mut Vec<RegistryOrphan>) {
    let Ok(uninst) = root.open_subkey(base_path) else { return };
    for key_name in uninst.enum_keys().flatten() {
        let Ok(sub) = uninst.open_subkey(&key_name) else { continue };
        let display_name: String = sub.get_value("DisplayName").unwrap_or_default();
        if display_name.is_empty() {
            continue;
        }
        let loc: String = sub.get_value("InstallLocation").unwrap_or_default();
        let uninst_str: String = sub.get_value("UninstallString").unwrap_or_default();

        // Only flag if BOTH InstallLocation (when present) doesn't exist AND UninstallString exe doesn't exist
        let loc_clean = loc.trim().trim_matches('"');
        let exe_opt = extract_exe_from_uninstall_cmd(&uninst_str);

        let loc_missing = !loc_clean.is_empty()
            && loc_clean.len() > 4
            && loc_clean.chars().nth(1) == Some(':')
            && !Path::new(loc_clean).exists();

        let exe_missing = exe_opt
            .as_ref()
            .map(|e| e.len() > 4 && e.chars().nth(1) == Some(':') && !Path::new(e).exists())
            .unwrap_or(false);

        if (loc_missing && (exe_opt.is_none() || exe_missing)) || (loc_clean.is_empty() && exe_missing) {
            out.push(RegistryOrphan {
                hive: hive_name.to_string(),
                subkey: format!("{}\\{}", base_path, key_name),
                display_name,
                missing_path: if loc_missing {
                    loc_clean.to_string()
                } else {
                    exe_opt.unwrap_or_default()
                },
            });
        }
    }
}

pub fn scan_registry_orphans() -> Vec<RegistryOrphan> {
    let mut out = Vec::new();
    scan_uninstall_hive(
        "HKCU",
        RegKey::predef(HKEY_CURRENT_USER),
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        &mut out,
    );
    scan_uninstall_hive(
        "HKLM",
        RegKey::predef(HKEY_LOCAL_MACHINE),
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        &mut out,
    );
    scan_uninstall_hive(
        "HKLM",
        RegKey::predef(HKEY_LOCAL_MACHINE),
        "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        &mut out,
    );
    out
}

fn is_allowed_uninstall_subkey(subkey: &str) -> bool {
    let valid_prefix = subkey.starts_with("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\")
        || subkey.starts_with("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\")
        || subkey.starts_with("SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\");
    valid_prefix && !subkey.contains("..") && !subkey.ends_with('\\')
}

pub fn clean_registry_orphans(items: &[(String, String)]) -> Result<(usize, String), String> {
    if items.is_empty() {
        return Ok((0, String::new()));
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup_dir = crate::profiles::StudioSettings::data_dir().join("reg_backups");
    let _ = fs::create_dir_all(&backup_dir);
    let backup_file = backup_dir.join(format!("uninstall_backup_{}.reg", ts));

    // Export HKCU (and HKLM if any HKLM key is selected) as safety backup before touching any key
    let _ = Command::new("reg.exe")
        .args([
            "export",
            "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            backup_file.to_string_lossy().as_ref(),
            "/y",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    if items.iter().any(|(h, _)| h == "HKLM") {
        let hklm_bak = backup_dir.join(format!("uninstall_hklm_backup_{}.reg", ts));
        let _ = Command::new("reg.exe")
            .args([
                "export",
                "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
                hklm_bak.to_string_lossy().as_ref(),
                "/y",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }

    let mut removed = 0usize;
    for (hive, subkey) in items {
        if !is_allowed_uninstall_subkey(subkey) {
            continue;
        }
        let root = match hive.as_str() {
            "HKCU" => RegKey::predef(HKEY_CURRENT_USER),
            "HKLM" => RegKey::predef(HKEY_LOCAL_MACHINE),
            _ => continue,
        };
        if root.delete_subkey_all(subkey).is_ok() {
            removed += 1;
        }
    }

    Ok((removed, backup_file.to_string_lossy().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uninstall_registry_allowlist() {
        assert!(is_allowed_uninstall_subkey(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MyOldApp"
        ));
        assert!(is_allowed_uninstall_subkey(
            "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{1234}"
        ));
        assert!(!is_allowed_uninstall_subkey(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Evil"
        ));
        assert!(!is_allowed_uninstall_subkey(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\"
        ));
        assert!(!is_allowed_uninstall_subkey(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\..\\Run"
        ));
    }
}
