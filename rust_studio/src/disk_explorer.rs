use rayon::prelude::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::Disks;
use winreg::enums::*;
use winreg::RegKey;

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        lpDirectoryName: *const u16,
        lpFreeBytesAvailableToCaller: *mut u64,
        lpTotalNumberOfBytes: *mut u64,
        lpTotalNumberOfFreeBytes: *mut u64,
    ) -> i32;
}

const DRIVE_REMOTE: u32 = 4;

fn scan_cache() -> &'static Mutex<HashMap<String, (Instant, DiskScanResult)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, DiskScanResult)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone, Serialize)]
pub struct DriveOverview {
    pub letter: String,
    pub mount: String,
    pub label: String,
    pub fs_type: String,
    pub total_gb: f64,
    pub used_gb: f64,
    pub free_gb: f64,
    pub used_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Breadcrumb {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub size_mb: f64,
    pub pct_of_parent: f64,
    pub file_count: u64,
    pub dir_count: u64,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskScanResult {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub breadcrumbs: Vec<Breadcrumb>,
    pub total_scanned_mb: f64,
    pub total_items: usize,
    pub entries: Vec<DiskEntry>,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn list_all_drives() -> Vec<DriveOverview> {
    let disks = Disks::new_with_refreshed_list();
    let mut out = Vec::new();
    let mut seen_letters = HashSet::new();

    for d in disks.list() {
        let tot = d.total_space();
        // Filtrar particiones reservadas del sistema (< 1 GB, ej: 50 MB F:)
        if tot < 1_073_741_824 {
            continue;
        }
        let avail = d.available_space();
        let used = tot.saturating_sub(avail);
        let mount = d.mount_point().to_string_lossy().to_string();
        let letter = mount.trim_end_matches('\\').to_uppercase();
        if !seen_letters.insert(letter.clone()) {
            continue;
        }
        let label = d.name().to_string_lossy().trim().to_string();
        let fs_type = d.file_system().to_string_lossy().to_string();
        out.push(DriveOverview {
            letter,
            mount,
            label: if label.is_empty() { "Disco Local".into() } else { label },
            fs_type,
            total_gb: ((tot as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
            used_gb: ((used as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
            free_gb: ((avail as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
            used_pct: (((used as f64 / tot as f64) * 100.0) * 10.0).round() / 10.0,
        });
    }

    // Incluir unidades de red mapeadas (ej: A:, B: del servidor Ubuntu) vía Win32 nativo
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i as u8) as char;
        let letter = format!("{}:", ch);
        if seen_letters.contains(&letter) {
            continue;
        }
        let mount = format!("{}:\\", ch);
        let wide = to_wide_null(&mount);
        let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if dtype != DRIVE_REMOTE {
            continue;
        }
        let mut avail = 0u64;
        let mut tot = 0u64;
        let mut free = 0u64;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut tot, &mut free) };
        if ok != 0 && tot >= 1_073_741_824 {
            let used = tot.saturating_sub(avail);
            seen_letters.insert(letter.clone());
            out.push(DriveOverview {
                letter,
                mount,
                label: "Red / Homelab".into(),
                fs_type: "SMB".into(),
                total_gb: ((tot as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                used_gb: ((used as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                free_gb: ((avail as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                used_pct: (((used as f64 / tot as f64) * 100.0) * 10.0).round() / 10.0,
            });
        }
    }

    // Fallback para procesos elevados (UAC Split-Token): leer unidades mapeadas desde HKCU\Network\<Letra>\RemotePath
    if let Ok(net_key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Network") {
        for sub_name in net_key.enum_keys().flatten() {
            let letter = format!("{}:", sub_name.trim().to_uppercase());
            if seen_letters.contains(&letter) {
                continue;
            }
            if let Ok(sk) = net_key.open_subkey(&sub_name) {
                if let Ok(remote) = sk.get_value::<String, _>("RemotePath") {
                    let remote_clean = remote.trim().trim_end_matches('\\').to_string();
                    if remote_clean.is_empty() {
                        continue;
                    }
                    let unc_mount = format!("{}\\", remote_clean);
                    let wide = to_wide_null(&unc_mount);
                    let mut avail = 0u64;
                    let mut tot = 0u64;
                    let mut free = 0u64;
                    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut tot, &mut free) };
                    if ok != 0 && tot >= 1_073_741_824 {
                        let used = tot.saturating_sub(avail);
                        let share_label = remote_clean
                            .rsplit('\\')
                            .next()
                            .unwrap_or("Red / Homelab")
                            .to_string();
                        seen_letters.insert(letter.clone());
                        out.push(DriveOverview {
                            letter,
                            mount: unc_mount,
                            label: share_label,
                            fs_type: "SMB".into(),
                            total_gb: ((tot as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                            used_gb: ((used as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                            free_gb: ((avail as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                            used_pct: (((used as f64 / tot as f64) * 100.0) * 10.0).round() / 10.0,
                        });
                    }
                }
            }
        }
    }

    out.sort_by(|a, b| a.letter.cmp(&b.letter));
    out
}

pub fn is_protected_disk_path(path: &Path) -> bool {
    let norm = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase();

    if norm.len() <= 3 {
        return true;
    }

    let exact = [
        r"c:\windows",
        r"c:\windows\system32",
        r"c:\windows\syswow64",
        r"c:\program files",
        r"c:\program files (x86)",
        r"c:\programdata",
        r"c:\users",
        r"c:\users\public",
        r"c:\recovery",
        r"c:\boot",
        r"c:\system volume information",
        r"c:\$recycle.bin",
        r"c:\pagefile.sys",
        r"c:\hiberfil.sys",
        r"c:\swapfile.sys",
        r"p:\analizador de pc",
    ];
    if exact.iter().any(|x| *x == norm) {
        return true;
    }
    if norm.starts_with(r"c:\windows\")
        || norm.ends_with(r"\system volume information")
        || norm.ends_with(r"\$recycle.bin")
    {
        return true;
    }

    if let Ok(up) = std::env::var("USERPROFILE") {
        let up_low = up.trim_end_matches('\\').to_lowercase();
        if norm == up_low
            || norm == format!(r"{}\appdata", up_low)
            || norm == format!(r"{}\appdata\local", up_low)
            || norm == format!(r"{}\appdata\roaming", up_low)
        {
            return true;
        }
    }

    false
}

fn measure_tree_fast(root: &Path, max_files: usize) -> (u64, u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut dirs = 0u64;
    let mut stack = vec![root.to_path_buf()];

    while let Some(curr) = stack.pop() {
        if files as usize >= max_files {
            break;
        }
        let Ok(rd) = fs::read_dir(&curr) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
                files += 1;
                if files as usize >= max_files {
                    break;
                }
            } else if ft.is_dir() {
                dirs += 1;
                stack.push(entry.path());
            }
        }
    }
    (bytes, files, dirs)
}

fn build_breadcrumbs(norm_path: &str) -> Vec<Breadcrumb> {
    let mut crumbs = Vec::new();
    let trimmed = norm_path.trim_end_matches('\\');
    let parts: Vec<&str> = trimmed.split('\\').filter(|s| !s.is_empty()).collect();
    let mut accum = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            accum = format!("{}\\", part);
            crumbs.push(Breadcrumb {
                name: (*part).to_string(),
                path: accum.clone(),
            });
        } else {
            if !accum.ends_with('\\') {
                accum.push('\\');
            }
            accum.push_str(part);
            crumbs.push(Breadcrumb {
                name: (*part).to_string(),
                path: accum.clone(),
            });
        }
    }
    crumbs
}

pub fn scan_directory(raw_path: &str, force: bool) -> Result<DiskScanResult, String> {
    let mut p_str = raw_path.trim().replace('/', "\\");
    if p_str.len() == 2 && p_str.as_bytes()[1] == b':' {
        p_str.push('\\');
    }
    // Si una letra de red (A:\ o B:\) no es visible por UAC elevado, traducirla automáticamente a su ruta UNC del servidor Ubuntu
    if p_str.len() >= 2 && p_str.as_bytes()[1] == b':' && !Path::new(&p_str).is_dir() {
        let drv_letter = p_str[..1].to_uppercase();
        if let Ok(net_k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Network") {
            if let Ok(sk) = net_k.open_subkey(&drv_letter) {
                if let Ok(remote) = sk.get_value::<String, _>("RemotePath") {
                    let rest = p_str[2..].trim_start_matches('\\');
                    let base = remote.trim().trim_end_matches('\\');
                    p_str = if rest.is_empty() {
                        format!("{}\\", base)
                    } else {
                        format!("{}\\{}", base, rest)
                    };
                }
            }
        }
    }

    let cache_key = p_str.to_lowercase();
    if !force {
        if let Ok(guard) = scan_cache().lock() {
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < Duration::from_secs(45) {
                    return Ok(cached.clone());
                }
            }
        }
    }

    let target = PathBuf::from(&p_str);
    if !target.is_dir() {
        return Err(format!("La ruta '{}' no existe o no es accesible.", p_str));
    }

    let rd = fs::read_dir(&target)
        .map_err(|e| format!("No se pudo leer '{}': {}", p_str, e))?;

    let raw_items: Vec<(String, PathBuf, bool, bool)> = rd
        .flatten()
        .filter_map(|entry| {
            let ft = entry.file_type().ok()?;
            let is_sym = ft.is_symlink();
            let is_dir = ft.is_dir();
            let name = entry.file_name().to_string_lossy().to_string();
            Some((name, entry.path(), is_dir, is_sym))
        })
        .collect();

    // Medir en paralelo con Rayon todas las carpetas e ítems inmediatos
    let mut entries: Vec<DiskEntry> = raw_items
        .into_par_iter()
        .map(|(name, path, is_dir, is_sym)| {
            let (size_bytes, file_count, dir_count) = if is_sym {
                (0, 0, 0)
            } else if is_dir {
                measure_tree_fast(&path, 85_000)
            } else {
                let sz = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                (sz, 1, 0)
            };
            let protected = is_protected_disk_path(&path);
            DiskEntry {
                name,
                path: path.to_string_lossy().to_string(),
                is_dir,
                size_bytes,
                size_mb: ((size_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                pct_of_parent: 0.0,
                file_count,
                dir_count,
                protected,
            }
        })
        .collect();

    let total_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    let total_f = total_bytes.max(1) as f64;
    for e in &mut entries {
        e.pct_of_parent = (((e.size_bytes as f64 / total_f) * 100.0) * 10.0).round() / 10.0;
    }

    entries.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let parent_path = target.parent().map(|p| {
        let s = p.to_string_lossy().to_string();
        if s.len() == 2 && s.as_bytes()[1] == b':' {
            format!("{}\\", s)
        } else {
            s
        }
    });

    let total_items = entries.len();
    let total_scanned_mb = ((total_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;

    let res = DiskScanResult {
        current_path: p_str.clone(),
        parent_path,
        breadcrumbs: build_breadcrumbs(&p_str),
        total_scanned_mb,
        total_items,
        entries,
    };

    if let Ok(mut guard) = scan_cache().lock() {
        guard.insert(cache_key, (Instant::now(), res.clone()));
    }

    Ok(res)
}

pub fn delete_disk_entry(raw_path: &str) -> Result<(f64, String), String> {
    let p = Path::new(raw_path.trim());
    if !p.exists() {
        return Err("El archivo o carpeta ya no existe.".into());
    }
    if is_protected_disk_path(p) {
        return Err("Protegido por VALKYRIE: no se permite eliminar carpetas críticas del sistema.".into());
    }

    if let Ok(mut guard) = scan_cache().lock() {
        guard.clear();
    }

    if p.is_file() {
        let bytes = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        if let Ok(meta) = fs::metadata(p) {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(p, perms);
            }
        }
        fs::remove_file(p).map_err(|e| format!("No se pudo eliminar el archivo: {}", e))?;
        let mb = ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
        return Ok((mb, format!("Archivo eliminado ({:.1} MB liberados).", mb)));
    }

    let (bytes, _, _) = measure_tree_fast(p, 50_000);
    let mut stack = vec![p.to_path_buf()];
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
                let ep = entry.path();
                if let Ok(ft) = entry.file_type() {
                    if ft.is_symlink() {
                        let _ = fs::remove_file(&ep).or_else(|_| fs::remove_dir(&ep));
                        continue;
                    }
                    if ft.is_dir() {
                        stack.push(ep);
                    } else if let Ok(meta) = fs::metadata(&ep) {
                        let mut perms = meta.permissions();
                        if perms.readonly() {
                            perms.set_readonly(false);
                            let _ = fs::set_permissions(&ep, perms);
                        }
                    }
                }
            }
        }
    }

    fs::remove_dir_all(p).map_err(|e| {
        format!(
            "No se pudo eliminar por completo (algunos archivos pueden estar en uso): {}",
            e
        )
    })?;
    let mb = ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
    Ok((mb, format!("Carpeta eliminada ({:.1} MB liberados).", mb)))
}

#[derive(Debug, Clone, Serialize)]
pub struct GiantFileEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub size_mb: f64,
    pub protected: bool,
}

/// Busca en paralelo (Rayon) los archivos más pesados (>= min_mb) en cualquier disco o carpeta.
pub fn find_giant_files(raw_root: &str, min_mb: u64, limit: usize) -> Result<Vec<GiantFileEntry>, String> {
    let mut p_str = raw_root.trim().replace('/', "\\");
    if p_str.len() == 2 && p_str.as_bytes()[1] == b':' {
        p_str.push('\\');
    }
    let root = PathBuf::from(&p_str);
    if !root.is_dir() {
        return Err(format!("Ruta '{}' no accesible.", p_str));
    }

    let min_bytes = min_mb.max(50) * 1024 * 1024;
    let rd = fs::read_dir(&root).map_err(|e| e.to_string())?;
    let top_entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();

    let mut found: Vec<GiantFileEntry> = top_entries
        .into_par_iter()
        .flat_map(|top| {
            let mut local = Vec::new();
            let top_low = top.to_string_lossy().to_lowercase();
            // Evitar entrar a WinSxS / $Recycle.Bin / System Volume Information
            if top_low.ends_with(r"\windows")
                || top_low.ends_with(r"\$recycle.bin")
                || top_low.ends_with(r"\system volume information")
            {
                return local;
            }
            if top.is_file() {
                if let Ok(m) = fs::metadata(&top) {
                    if m.len() >= min_bytes {
                        let name = top.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        local.push(GiantFileEntry {
                            name,
                            path: top.to_string_lossy().to_string(),
                            size_bytes: m.len(),
                            size_mb: ((m.len() as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                            protected: is_protected_disk_path(&top),
                        });
                    }
                }
                return local;
            }
            let mut stack = vec![top];
            let mut visited = 0usize;
            while let Some(curr) = stack.pop() {
                if visited >= 140_000 {
                    break;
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
                            local.push(GiantFileEntry {
                                name: entry.file_name().to_string_lossy().to_string(),
                                path: ep.to_string_lossy().to_string(),
                                size_bytes: sz,
                                size_mb: ((sz as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
                                protected: is_protected_disk_path(&ep),
                            });
                        }
                    } else if ft.is_dir() {
                        let elow = ep.to_string_lossy().to_lowercase();
                        if !elow.contains(r"\winsxs") && !elow.contains(r"\node_modules") {
                            stack.push(ep);
                        }
                    }
                }
            }
            local
        })
        .collect();

    found.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    found.truncate(limit.clamp(5, 100));
    Ok(found)
}
