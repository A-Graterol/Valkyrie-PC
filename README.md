<div align="center">
  <img src="ui/valkyrie_logo.png" alt="Valkyrie-PC Logo" width="140" />
  <h1>🛡️ Valkyrie-PC</h1>
  <p><strong>Suite universal todo-en-uno de optimización, telemetría, privacidad y diagnóstico para Windows 10/11 (x64)</strong></p>
  <p>Construida con <strong>Rust + Win32 API + WebView2</strong> (<strong>SHA-256, HTTP/TLS y Portapapeles 100% nativos en Rust</strong>, <strong>0% Python</strong>), blindaje de seguridad <strong>Anti-Todo</strong> (CSRF 256-bit, CSP estricta, DPAPI, verificación SHA-256 en Auto-Updater), <strong>9/9 pruebas unitarias (`cargo test`)</strong>, <strong>Onboarding v2 multi-hardware</strong>, <strong>CI/CD automático en GitHub Actions</strong> e <strong>i18n dinámico 100% (ES / EN / PT)</strong>.</p>
</div>

---

## ✨ Características Principales (v10.5.0 Pro)

| Icono | Módulo | Capacidades |
| :---: |---|---|
| <img src="ui/icons/telemetry.svg" width="28" /> | **Telemetría & Térmica** | CPU por núcleo/hilo, GPU universal (**AMD ADL, NVIDIA NVML, Intel**), RAM, discos, sensores SMART avanzados (desgaste TBW, horas, errores), monitores Hz, salud de batería en laptops y detector de cuello de botella. |
| <img src="ui/icons/processes.svg" width="28" /> | **Procesos & Prioridad** | Cierre instantáneo, fijar ejecutable en GPU dedicada (DirectX) y ajuste nativo Win32 de prioridad CPU (Alta/Normal). |
| <img src="ui/icons/startups.svg" width="28" /> | **Arranque Total (Admin)** | Gestión unificada de Registro (`HKCU`/`HKLM`), Tareas Programadas y carpetas Startup con pausa reversible. |
| <img src="ui/icons/network.svg" width="28" /> | **Red, Ping & DNS** | Ping multi-destino con jitter/pérdida, **Benchmark & Cambiador DNS 1-Clic** (Cloudflare, Google, Quad9, AdGuard, OpenDNS, Auto DHCP), reparación DNS/Winsock y radar de apps activas. |
| <img src="ui/icons/cleaner.svg" width="28" /> | **Limpieza por Carpeta** | Escaneo granular paralelo con lista blanca (whitelist) protegida. |
| <img src="ui/icons/apps.svg" width="28" /> | **Programas y Desinstalar** | Desinstalador estándar y forzado con detector de residuos (leftovers) + actualizaciones `winget`. |
| <img src="ui/icons/disks.svg" width="28" /> | **Explorador de Discos** | Navegador rápido de unidades locales/USB/SMB, buscador de archivos gigantes y duplicados. |
| <img src="ui/icons/blackbox.svg" width="28" /> | **Caja Negra Forense** | Registro 24/7 de picos de CPU/RAM/GPU/ping + eventos críticos de Windows. |
| <img src="ui/icons/chat.svg" width="28" /> | **Asistente IA Universal** | Soporta **Google Gemini API**, **OpenAI / Groq / OpenRouter**, **Ollama local** y **Motor Forense Offline**. |
| <img src="ui/icons/customize.svg" width="28" /> | **Personalización & Perfiles** | 5 temas de superficie, paleta `Ctrl+K`, 3 modos de sidebar, Mini-HUD flotante modular, idiomas **ES / EN / PT** y Auto-Updater vía GitHub Releases. |
| <img src="ui/icons/games.svg" width="28" /> | **Biblioteca Gaming** | Detecta **Steam, Epic, Riot, Xbox, GOG, Ubisoft, EA y Battle.net**, mueve juegos con Junctions sin reinstalar, limpiador universal de shaders y tracker de sesiones. |
| <img src="ui/icons/lab.svg" width="28" /> | **Tweaks, Bench & Puertos** | Tweaks gaming 100% reversibles, benchmark CPU/Disco/LAN con exportación HTML y auditor de puertos TCP abiertos. |
| <img src="ui/icons/deep.svg" width="28" /> | **Limpieza Profunda & Reparación** | Caché de navegadores (cookies/contraseñas intactas), desinstalador de bloatware AppX, **Treemap visual**, carpetas vacías/accesos rotos, backup universal, reparador Windows Update/Store y limpiador seguro de registro con respaldo `.reg`. |
| <img src="ui/icons/shield.svg" width="28" /> | **Red, Privacidad & Seguridad** | **Speedtest integrado**, tráfico por app, monitor de cámara/micrófono/portapapeles, escudo de privacidad Windows (6 switches reversibles), **SHA-256 + VirusTotal**, editor visual de `hosts` y auditor USB/PnP. |
| <img src="ui/icons/tools.svg" width="28" /> | **Herramientas Pro & Diagnóstico** | **Control remoto móvil por WiFi (PIN 6 dígitos + bloqueo anti fuerza bruta + sesión TTL 30m)**, editor visual de variables `PATH` con filtro de rutas rotas/duplicadas, analizador de pantallazos azules (`Minidump` + Event Log), **Puntos de Restauración de Windows**, **Ficha Técnica de Hardware (VRAM 64-bit real)** y **Gestor de Energía/Hibernación** (Fast Startup + Plan Máximo Rendimiento). |

---

## 📦 Descarga e Instalación

Descarga la última versión desde **[Releases](https://github.com/A-Graterol/Valkyrie-PC/releases/latest)**:

- **Instalador Windows x64 (`.exe`):** `Valkyrie-PC-Setup-v10.5.0.exe` (instalación guiada ES/EN/PT con accesos directos, auto-actualizador 1-clic con verificación SHA-256 nativa y desinstalador).
- **Versión Portable (`.zip`):** `Valkyrie-PC-v10.5-Portable.zip` (o ejecuta `valkyrie_studio.exe` solo: toda la interfaz modular de 15 islas, Onboarding v2 multi-hardware y los 15 iconos están embebidos en un único binario, 0% Python).

---

## 🛠️ Compilación desde el código fuente

Requisitos: Rust (`x86_64-pc-windows-gnu` o MSVC) y Windows 10/11 con WebView2.

```powershell
cd rust_studio
cargo build --release
```

Para generar el instalador `.exe` profesional con Inno Setup 6:

```powershell
iscc dist\Valkyrie-PC-Setup.iss
```

---

<div align="center">
  Desarrollado por <a href="https://a-graterol.github.io">A-Graterol</a>
</div>
