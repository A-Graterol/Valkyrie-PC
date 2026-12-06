use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct SubFolderEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub size_mb: f64,
    pub file_count: usize,
    pub whitelisted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheCategory {
    pub id: String,
    pub title: String,
    pub root_path: String,
    pub description: String,
    pub is_safe_cache: bool,
    pub total_bytes: u64,
    pub total_mb: f64,
    pub total_files: usize,
    pub children: Vec<SubFolderEntry>,
}

fn measure_tree_fast(path: &Path, max_files: usize) -> (u64, usize) {
    if !path.exists() {
        return (0, 0);
    }
    if path.is_file() {
        let sz = path.metadata().map(|m| m.len()).unwrap_or(0);
        return (sz, 1);
    }

    let mut total: u64 = 0;
    let mut count: usize = 0;
    let mut stack = vec![path.to_path_buf()];

    while let Some(curr) = stack.pop() {
        if count >= max_files {
            break;
        }
        let rd = match fs::read_dir(&curr) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for entry in rd.flatten() {
            let ft = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total += meta.len();
                    count += 1;
                    if count >= max_files {
                        break;
                    }
                }
            } else if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    (total, count)
}

fn scan_category_granular(
    id: &str,
    title: &str,
    root: PathBuf,
    desc: &str,
    is_safe_cache: bool,
    whitelist: &HashSet<String>,
) -> Option<CacheCategory> {
    if !root.exists() {
        return None;
    }

    let rd = fs::read_dir(&root).ok()?;
    let raw_entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();

    // Escaneo paralelo multihilo por subcarpeta / archivo raíz usando Rayon
    let mut children: Vec<SubFolderEntry> = raw_entries
        .par_iter()
        .filter_map(|sub_path| {
            let meta = fs::symlink_metadata(sub_path).ok()?;
            if meta.file_type().is_symlink() {
                return None;
            }
            let is_dir = meta.is_dir();
            let (sz, fc) = if is_dir {
                measure_tree_fast(sub_path, 15_000)
            } else {
                (meta.len(), 1)
            };

            // Ignorar entradas diminutas (< 256 KB) en la vista de árbol para máxima claridad
            if sz < 262_144 {
                return None;
            }

            let path_str = sub_path.to_string_lossy().to_string();
            let norm = path_str.trim_end_matches('\\').to_lowercase();
            let is_wl = whitelist.iter().any(|w| norm == *w || norm.starts_with(&format!("{}\\", w)));

            let name = sub_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path_str.clone());

            Some(SubFolderEntry {
                name,
                path: path_str,
                is_dir,
                size_bytes: sz,
                size_mb: ((sz as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                file_count: fc,
                whitelisted: is_wl,
            })
        })
        .collect();

    children.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let total_bytes: u64 = children.iter().map(|c| c.size_bytes).sum();
    let total_files: usize = children.iter().map(|c| c.file_count).sum();

    if total_bytes < 1_048_576 {
        return None;
    }

    // Limitar vista a las 60 subcarpetas/archivos más pesados por categoría
    if children.len() > 60 {
        children.truncate(60);
    }

    Some(CacheCategory {
        id: id.to_string(),
        title: title.to_string(),
        root_path: root.to_string_lossy().to_string(),
        description: desc.to_string(),
        is_safe_cache,
        total_bytes,
        total_mb: ((total_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
        total_files,
        children,
    })
}

pub fn scan_all_granular(whitelist: &HashSet<String>) -> Vec<CacheCategory> {
    let user_profile = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\andre".into());
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| format!(r"{}\AppData\Local", user_profile));
    let roaming_app = std::env::var("APPDATA").unwrap_or_else(|_| format!(r"{}\AppData\Roaming", user_profile));
    let temp_dir = std::env::var("TEMP").unwrap_or_else(|_| format!(r"{}\Temp", local_app));

    let specs: Vec<(&str, &str, PathBuf, &str, bool)> = vec![
        ("temp_user", "Temporales de Usuario (%TEMP%)", PathBuf::from(&temp_dir), "Subcarpetas y archivos temporales de apps/instaladores", true),
        ("temp_win", "Temporales de Windows (C:\\Windows\\Temp)", PathBuf::from(r"C:\Windows\Temp"), "Temporales del sistema operativo", true),
        ("dx_shader", "Caché de Shaders DirectX (D3DSCache)", PathBuf::from(&local_app).join("D3DSCache"), "Shaders compilados DirectX (se regeneran limpios)", true),
        ("amd_dxcache", "Caché de Shaders AMD Radeon (DxCache)", PathBuf::from(&local_app).join("AMD").join("DxCache"), "Caché DirectX de tu Radeon RX 570", true),
        ("amd_glcache", "Caché AMD OpenGL / Vulkan", PathBuf::from(&local_app).join("AMD").join("GLCache"), "Caché OpenGL secundaria de Radeon", true),
        ("crash_dumps", "Volcados de Crash (CrashDumps)", PathBuf::from(&local_app).join("CrashDumps"), "Archivos .dmp de cierres antiguos", true),
        ("wer", "Reportes de Error de Windows (WER)", PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER"), "Reportes de fallos históricos", true),
        ("wu_dl", "Descargas Antiguas Windows Update", PathBuf::from(r"C:\Windows\SoftwareDistribution\Download"), "Paquetes ya instalados de Windows Update", true),
        ("npm_cache", "Caché de Node.js (npm-cache)", PathBuf::from(&local_app).join("npm-cache"), "Paquetes cacheados de npm", true),
        ("pip_cache", "Caché de Python (pip)", PathBuf::from(&local_app).join("pip").join("Cache"), "Wheels cacheados de pip", true),
        ("uv_cache", "Caché de Python (uv)", PathBuf::from(&local_app).join("uv").join("cache"), "Paquetes cacheados de uv", true),
        ("nuget_cache", "Caché de .NET (NuGet)", PathBuf::from(&user_profile).join(".nuget").join("packages"), "Librerías compiladas .NET", true),
        ("ai_cache", "Cachés IA / HuggingFace / Torch (~/.cache)", PathBuf::from(&user_profile).join(".cache"), "Modelos o pesos descargados en C: (revisa carpeta por carpeta)", false),
        ("downloads", "Carpeta Descargas (Downloads)", PathBuf::from(&user_profile).join("Downloads"), "Instaladores .exe/.zip/.iso pesados en C: (selección manual)", false),
        ("appdata_local", "Explorador de Peso en AppData\\Local", PathBuf::from(&local_app), "Subcarpetas más pesadas de aplicaciones locales en C:", false),
        ("appdata_roaming", "Explorador de Peso en AppData\\Roaming", PathBuf::from(&roaming_app), "Datos de apps y posibles restos huérfanos en C:", false),
        ("program_data", "Explorador de Peso en C:\\ProgramData", PathBuf::from(r"C:\ProgramData"), "Datos globales de launchers/juegos en C:", false),
    ];

    let mut results: Vec<CacheCategory> = specs
        .into_par_iter()
        .filter_map(|(id, title, path, desc, safe)| {
            scan_category_granular(id, title, path, desc, safe, whitelist)
        })
        .collect();

    results.sort_by(|a, b| {
        b.is_safe_cache
            .cmp(&a.is_safe_cache)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });
    results
}

fn is_critical_protected_path(p: &Path) -> bool {
    let norm = p.to_string_lossy().to_lowercase();
    norm.starts_with(r"p:\")
        || norm == r"c:\"
        || norm == r"c:\windows"
        || norm.starts_with(r"c:\windows\system32")
        || norm.starts_with(r"c:\program files")
        || norm.contains(r"\.ssh")
        || norm.contains(r"\.gemini")
}

pub fn delete_single_entry(target_path: &str, whitelist: &HashSet<String>) -> Result<u64, String> {
    let p = Path::new(target_path);
    if !p.exists() {
        return Ok(0);
    }
    if is_critical_protected_path(p) {
        return Err(format!("Ruta crítica protegida por seguridad: {}", target_path));
    }
    let norm = target_path.trim_end_matches('\\').to_lowercase();
    if whitelist.iter().any(|w| norm == *w || norm.starts_with(&format!("{}\\", w))) {
        return Err("Esta carpeta está protegida en tu Lista Blanca.".into());
    }

    let (approx_sz, _) = measure_tree_fast(p, 20_000);
    if p.is_dir() {
        // Borrado tolerante a archivos en uso: reporta únicamente bytes realmente liberados
        let mut freed = 0u64;
        delete_unlocked_recursive(p, &mut freed);
        let removed_root = fs::remove_dir(p).is_ok();
        if freed == 0 && !removed_root && approx_sz > 0 {
            return Err("Carpeta en uso por Windows u otra aplicación (0 MB liberados).".into());
        }
        Ok(freed)
    } else {
        match fs::remove_file(p) {
            Ok(_) => Ok(approx_sz),
            Err(e) => Err(format!("Archivo en uso por otra app: {}", e)),
        }
    }
}

fn delete_unlocked_recursive(dir: &Path, freed: &mut u64) {
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let ep = entry.path();
            if let Ok(ft) = entry.file_type() {
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    delete_unlocked_recursive(&ep, freed);
                    let _ = fs::remove_dir(&ep);
                } else if ft.is_file() {
                    let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(&ep).is_ok() {
                        *freed += sz;
                    }
                }
            }
        }
    }
}

fn expand_win_env_vars(raw: &str) -> String {
    let mut out = raw.to_string();
    for var in [
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "SystemRoot",
        "WINDIR",
    ] {
        let token = format!("%{}%", var);
        if out.to_lowercase().contains(&token.to_lowercase()) {
            if let Ok(val) = std::env::var(var) {
                let re_low = out.to_lowercase();
                if let Some(idx) = re_low.find(&token.to_lowercase()) {
                    out.replace_range(idx..idx + token.len(), &val);
                }
            }
        }
    }
    out
}

/// Abre una carpeta o selecciona un archivo directamente en primer plano usando explorer.exe nativo.
pub fn open_in_explorer(target_path: &str) -> Result<(), String> {
    let expanded = expand_win_env_vars(target_path);
    let cleaned = expanded.trim().trim_matches('"');
    if cleaned.is_empty() {
        return Err("Ruta vacía.".into());
    }
    let p = Path::new(cleaned);
    if p.exists() {
        if p.is_dir() {
            Command::new("explorer.exe")
                .arg(p)
                .spawn()
                .map_err(|e| format!("No se pudo abrir Explorer: {}", e))?;
        } else {
            Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", p.display()))
                .spawn()
                .map_err(|e| format!("No se pudo seleccionar archivo: {}", e))?;
        }
        return Ok(());
    }
    if let Some(parent) = p.parent() {
        if parent.exists() {
            Command::new("explorer.exe")
                .arg(parent)
                .spawn()
                .map_err(|e| format!("No se pudo abrir carpeta padre: {}", e))?;
            return Ok(());
        }
    }
    Err(format!("La ruta no existe en disco: {}", cleaned))
}
