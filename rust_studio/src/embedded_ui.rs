//! Recursos UI embebidos dentro del binario valkyrie_studio.exe.
//! Permite ejecutar Valkyrie-PC como un único archivo .exe 100% standalone
//! sin depender de la carpeta `ui/` externa (si existe en disco, se prefiere la de disco).

pub const INDEX_HTML: &[u8] = include_bytes!("../../ui/index.html");
pub const STYLES_CSS: &[u8] = include_bytes!("../../ui/styles.css");
pub const APP_JS: &[u8] = include_bytes!("../../ui/app.js");
pub const LOGO_PNG: &[u8] = include_bytes!("../../ui/valkyrie_logo.png");
pub const FAVICON_ICO: &[u8] = include_bytes!("../../ui/valkyrie_pc.ico");

pub fn embedded_icon(name: &str) -> Option<&'static [u8]> {
    match name {
        "telemetry.svg" => Some(include_bytes!("../../ui/icons/telemetry.svg")),
        "processes.svg" => Some(include_bytes!("../../ui/icons/processes.svg")),
        "startups.svg" => Some(include_bytes!("../../ui/icons/startups.svg")),
        "network.svg" => Some(include_bytes!("../../ui/icons/network.svg")),
        "cleaner.svg" => Some(include_bytes!("../../ui/icons/cleaner.svg")),
        "apps.svg" => Some(include_bytes!("../../ui/icons/apps.svg")),
        "disks.svg" => Some(include_bytes!("../../ui/icons/disks.svg")),
        "blackbox.svg" => Some(include_bytes!("../../ui/icons/blackbox.svg")),
        "chat.svg" => Some(include_bytes!("../../ui/icons/chat.svg")),
        "customize.svg" => Some(include_bytes!("../../ui/icons/customize.svg")),
        "games.svg" => Some(include_bytes!("../../ui/icons/games.svg")),
        "lab.svg" => Some(include_bytes!("../../ui/icons/lab.svg")),
        "deep.svg" => Some(include_bytes!("../../ui/icons/deep.svg")),
        "shield.svg" => Some(include_bytes!("../../ui/icons/shield.svg")),
        "tools.svg" => Some(include_bytes!("../../ui/icons/tools.svg")),
        _ => None,
    }
}
