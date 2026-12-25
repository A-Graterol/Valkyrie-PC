const THEMES = {
      cyan:    { accent: "#00e5ff", soft: "rgba(0, 229, 255, 0.14)", glow: "rgba(0, 229, 255, 0.30)" },
      crimson: { accent: "#ff2e54", soft: "rgba(255, 46, 84, 0.15)",  glow: "rgba(255, 46, 84, 0.32)" },
      emerald: { accent: "#10b981", soft: "rgba(16, 185, 129, 0.15)", glow: "rgba(16, 185, 129, 0.30)" },
      amber:   { accent: "#f59e0b", soft: "rgba(245, 158, 11, 0.15)", glow: "rgba(245, 158, 11, 0.30)" },
      violet:  { accent: "#a855f7", soft: "rgba(168, 85, 247, 0.16)", glow: "rgba(168, 85, 247, 0.32)" }
    };

    const histCpu  = Array(120).fill(0);
    const histRam  = Array(120).fill(0);
    const histPing = Array(120).fill(0);
    let telemWindowSamples = 120;
    let lastTelemetry = null;
    let lastNetData = null;
    let lastBlackbox = null;
    let lastGiantsFiles = [];
    let procSortKey = "ram";
    let procSortDir = -1;
    let allSecurityPorts = [];
    let allDriversList = [];
    let allHostsEntries = [];
    let allUsbDevices = [];
    let allPathEntries = [];

    let currentSettings = null;
    let pollTimer = null;
    let allProcs = [];
    let procFilter = "all";
    let allStartups = [];
    let startupFilter = "all";
    let includeDeepStartups = false;
    let scanCategories = [];
    let allApps = [];
    let appsFilter = "all";
    let appsSort = "size_desc";
    let allDrives = [];
    let currentDiskScan = null;
    let diskSort = "size_desc";
    let allGames = [];
    let miniHudLockUntil = 0;
    let graphsPaused = false;

    function vkConfirm({ title, body, confirmText = "Confirmar", items = null }) {
      return new Promise(resolve => {
        const bd = document.getElementById("vk-modal-backdrop");
        const tEl = document.getElementById("vk-modal-title");
        const bEl = document.getElementById("vk-modal-body");
        const lEl = document.getElementById("vk-modal-list");
        const okBtn = document.getElementById("vk-modal-confirm");
        const caBtn = document.getElementById("vk-modal-cancel");

        tEl.textContent = t(title || "Confirmación VALKYRIE");
        bEl.textContent = t(body || "");
        okBtn.textContent = t(confirmText);

        if (Array.isArray(items) && items.length > 0) {
          lEl.innerHTML = items.map((it, idx) => `
            <label class="sub-capsule">
              <input type="checkbox" class="vk-modal-chk" data-idx="${idx}" checked />
              <span class="mono">📁 <strong>${esc(it.name)}</strong> <span class="text-muted">(${esc(it.scope)})</span></span>
              <span class="badge badge-accent">${fmtSizeMb(it.size_mb)}</span>
            </label>
          `).join("");
        } else {
          lEl.innerHTML = "";
        }

        const onKey = ev => {
          if (ev.key === "Escape") cleanup({ confirmed: false, selected: [] });
        };
        const cleanup = result => {
          bd.classList.remove("open");
          okBtn.onclick = null;
          caBtn.onclick = null;
          document.removeEventListener("keydown", onKey);
          resolve(result);
        };
        document.addEventListener("keydown", onKey);

        okBtn.onclick = () => {
          if (Array.isArray(items) && items.length > 0) {
            const selected = Array.from(lEl.querySelectorAll(".vk-modal-chk:checked"))
              .map(c => items[Number(c.dataset.idx)])
              .filter(Boolean);
            cleanup({ confirmed: true, selected });
          } else {
            cleanup({ confirmed: true, selected: [] });
          }
        };
        caBtn.onclick = () => cleanup({ confirmed: false, selected: [] });
        bd.classList.add("open");
      });
    }

    function esc(s) {
      return String(s ?? "")
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;")
        .replace(/'/g, "&#39;");
    }

    function currentLang() {
      return (currentSettings && currentSettings.lang) || document.documentElement.lang || "es";
    }

    function t(str) {
      const s = String(str ?? "");
      const lang = currentLang();
      if (lang === "es" || typeof I18N_PHRASES === "undefined") return s;
      const map = I18N_PHRASES[lang] || {};
      return map[s] || s;
    }

    function csvCellSafe(val) {
      let s = String(val ?? "").replace(/\r?\n/g, " ");
      if (/^[=+\-@\t\r]/.test(s)) s = "'" + s;
      if (/[",]/.test(s)) s = `"${s.replace(/"/g, '""')}"`;
      return s;
    }

    function exportSafeCsv(filename, headers, rows) {
      const lines = [headers.map(csvCellSafe).join(",")];
      (rows || []).forEach(r => lines.push(r.map(csvCellSafe).join(",")));
      const blob = new Blob(["\uFEFF" + lines.join("\r\n")], { type: "text/csv;charset=utf-8;" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      toast(`⬇ Exportado: ${filename}`);
    }

    function exportSafeJson(filename, obj) {
      const blob = new Blob([JSON.stringify(obj, null, 2)], { type: "application/json;charset=utf-8;" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      toast(`⬇ Exportado: ${filename}`);
    }

    function renderSafeMarkdown(raw) {
      return esc(raw)
        .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
        .replace(/`([^`]+)`/g, '<code class="chat-code">$1</code>')
        .replace(/\n/g, "<br>");
    }

    function toast(msg) {
      const box = document.getElementById("toast-container");
      const el = document.createElement("div");
      el.className = "toast";
      el.textContent = t(msg);
      box.appendChild(el);
      setTimeout(() => el.remove(), 4000);
    }

    function getValkyrieToken() {
      const meta = document.querySelector('meta[name="vk-token"]');
      return meta ? (meta.getAttribute("content") || "") : "";
    }

    async function api(path, method = "GET", body = null) {
      const headers = { "Content-Type": "application/json" };
      if (method && method.toUpperCase() !== "GET") {
        const tok = getValkyrieToken();
        if (tok) headers["X-Valkyrie-Token"] = tok;
      }
      const opts = { method, headers };
      if (body !== null) opts.body = JSON.stringify(body);
      const r = await fetch(path, opts);
      return await r.json();
    }

    function hexToRgba(hex, alpha) {
      const num = parseInt(hex.replace("#", ""), 16);
      return `rgba(${(num >> 16) & 255}, ${(num >> 8) & 255}, ${num & 255}, ${alpha})`;
    }

    function applyThemeVisuals(themeName, customHex) {
      const root = document.documentElement;
      if (THEMES[themeName]) {
        const t = THEMES[themeName];
        root.style.setProperty("--accent", t.accent);
        root.style.setProperty("--accent-soft", t.soft);
        root.style.setProperty("--accent-glow", t.glow);
      } else {
        const hx = customHex || "#00e5ff";
        root.style.setProperty("--accent", hx);
        root.style.setProperty("--accent-soft", hexToRgba(hx, 0.15));
        root.style.setProperty("--accent-glow", hexToRgba(hx, 0.32));
      }
      document.querySelectorAll("#theme-swatches .swatch-btn[data-theme]").forEach(b => {
        b.classList.toggle("active", b.dataset.theme === themeName);
      });
    }

    const sparkDataMap = {};
    function drawSpark(svgId, arr, maxVal, color) {
      const svg = document.getElementById(svgId);
      if (!svg) return;
      sparkDataMap[svgId] = arr.slice();
      const w = 220;
      const h = 42;
      const safeMax = Math.max(1, maxVal);
      const pts = arr.map((v, i) => {
        const x = (i / (arr.length - 1)) * w;
        const y = h - Math.min(1, Math.max(0, v / safeMax)) * (h - 6) - 3;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      }).join(" ");
      svg.innerHTML = `
        <polygon points="0,${h} ${pts} ${w},${h}" fill="${color}" fill-opacity="0.16"></polygon>
        <polyline points="${pts}" fill="none" stroke="${color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"></polyline>
      `;
      if (!svg.dataset.tipWired) {
        svg.dataset.tipWired = "1";
        const tip = document.getElementById("spark-tooltip");
        svg.addEventListener("mousemove", ev => {
          const data = sparkDataMap[svgId];
          if (!data || !tip) return;
          const rect = svg.getBoundingClientRect();
          const ratio = Math.min(1, Math.max(0, (ev.clientX - rect.left) / Math.max(1, rect.width)));
          const idx = Math.round(ratio * (data.length - 1));
          const val = Number(data[idx] || 0);
          const nonZero = data.filter(n => n > 0);
          const peak = Math.max(...data, 0);
          const avg = nonZero.length ? (nonZero.reduce((a, b) => a + b, 0) / nonZero.length) : 0;
          const unit = svgId.includes("ping") ? " ms" : "%";
          tip.textContent = `Valor: ${val.toFixed(1)}${unit} · Prom: ${avg.toFixed(1)}${unit} · Pico 2m: ${peak.toFixed(1)}${unit}`;
          tip.style.left = `${Math.min(window.innerWidth - 260, ev.clientX + 12)}px`;
          tip.style.top = `${Math.max(10, ev.clientY - 34)}px`;
          tip.classList.add("visible");
        });
        svg.addEventListener("mouseleave", () => {
          const tip = document.getElementById("spark-tooltip");
          if (tip) tip.classList.remove("visible");
        });
      }
    }

    function switchView(name, skipAutoLoad = false) {
      document.querySelectorAll(".view").forEach(v => v.classList.remove("active"));
      const v = document.getElementById(`view-${name}`);
      if (v) v.classList.add("active");
      document.querySelectorAll(".nav-btn, #btn-open-settings").forEach(b => {
        b.classList.toggle("active", b.dataset.nav === name);
      });

      if (skipAutoLoad) return;
      if (name === "processes") loadProcesses();
      if (name === "startups") loadStartups(includeDeepStartups);
      if (name === "cleaner" && scanCategories.length === 0) loadScanTree();
      if (name === "apps" && allApps.length === 0) loadInstalledApps();
      if (name === "disks") loadDiskDrives();
      if (name === "games" && allGames.length === 0) loadGames();
      if (name === "lab") { loadTweaks(); loadSecurityPorts(); }
      if (name === "deep") loadDeepCleanView();
      if (name === "shield") loadShieldView();
      if (name === "tools") loadToolsView();
      if (name === "blackbox") loadBlackbox();
      if (name === "customize") syncSettingsForm();
    }

    async function pollTelemetry() {
      try {
        const d = await api("/api/telemetry");
        if (!d.ok) return;
        lastTelemetry = d;

        if (!currentSettings && d.settings) {
          currentSettings = d.settings;
          applyThemeVisuals(currentSettings.theme, currentSettings.custom_hex);
          restartPollTimer(currentSettings.poll_ms);
        }

        const accentHex = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#00e5ff";

        const cpuPct = Number(d.cpu.pct || 0).toFixed(1);
        const maxCorePct = Number(d.cpu.max_core_pct || 0).toFixed(1);
        const ramPct = Number(d.ram.pct || 0).toFixed(1);
        const gpuPct = Number(d.gpu.rx570_load_3d_pct || 0).toFixed(1);
        const cFree = Number(d.disk_c_free_gb || 0).toFixed(1);

        const th = d.thermals || {};
        const gpuTempTxt = th.gpu_rx570_c != null ? `${Number(th.gpu_rx570_c).toFixed(0)}°C` : "N/D";
        const cpuTempTxt = th.cpu_zone_c != null ? `${Number(th.cpu_zone_c).toFixed(0)}°C` : "N/D";
        const fanTxt = th.gpu_fan_pct != null ? `${th.gpu_fan_pct}%` : "Auto";

        const targets = (d.net && d.net.targets) || [];
        const routerStat = targets.find(t => t.host === "192.168.101.1") || {};
        const inetStat = targets.find(t => t.host === "1.1.1.1") || {};
        const inetPingVal = inetStat.rtt_ms != null ? Number(inetStat.rtt_ms) : 0;
        const inetPingTxt = inetStat.rtt_ms != null ? `${Math.round(inetPingVal)} ms` : "-- ms";
        const routerPingTxt = routerStat.rtt_ms != null ? `${Number(routerStat.rtt_ms).toFixed(1)} ms` : "-- ms";

        // Top HUD Pills
        const admBadge = document.getElementById("hud-admin-badge");
        if (admBadge) {
          admBadge.textContent = d.is_admin ? "🛡 ADMIN" : "⚠ USUARIO";
          admBadge.className = d.is_admin ? "badge badge-emerald" : "badge badge-amber";
        }
        document.getElementById("hud-cpu").textContent = `${cpuPct}%`;
        document.getElementById("hud-ram").textContent = `${ramPct}%`;
        document.getElementById("hud-gpu").textContent = `${gpuPct}%`;
        document.getElementById("hud-temp").textContent = gpuTempTxt;
        document.getElementById("hud-ping").textContent = inetPingTxt;

        // Mini-HUD Sync (respetando ventana de bloqueo tras clic para evitar race condition)
        if (typeof d.mini_hud === "boolean" && Date.now() > miniHudLockUntil) {
          document.body.classList.toggle("mini-hud-mode", d.mini_hud);
        }
        document.getElementById("m-cpu").textContent = `${cpuPct}%`;
        document.getElementById("m-ram").textContent = `${ramPct}%`;
        document.getElementById("m-gpu").textContent = `${gpuPct}%`;
        document.getElementById("m-ping").textContent = inetPingTxt;
        document.getElementById("m-temp-line").textContent =
          `GPU: ${gpuTempTxt} (Fan ${fanTxt}) · Red: ↓${Number(d.net.download_mbps || 0).toFixed(1)} / ↑${Number(d.net.upload_mbps || 0).toFixed(1)} Mbps`;

        const dlMbps = Number(d.net.download_mbps || 0);
        const ulMbps = Number(d.net.upload_mbps || 0);
        const fmtNet = v => v >= 1 ? `${v.toFixed(2)} Mbps` : `${Math.round(v * 1000)} Kbps`;

        // Power Plan active pill sync
        if (d.power_plan && d.power_plan.active_mode) {
          document.querySelectorAll("#power-plan-pills [data-power]").forEach(b => {
            b.classList.toggle("active", b.dataset.power === d.power_plan.active_mode);
          });
        }

        // Per-Core 12-Thread Bars (iGPU)
        const coreBox = document.getElementById("cpu-core-bars");
        const coresArr = (d.cpu && d.cpu.per_core_pct) || [];
        if (coreBox && coresArr.length > 0 && !graphsPaused) {
          if (coreBox.children.length !== coresArr.length) {
            coreBox.innerHTML = coresArr.map((_, i) => `<div class="core-col" title="Hilo ${esc(i)}"><div class="core-fill"></div></div>`).join("");
          }
          coresArr.forEach((pct, i) => {
            const fill = coreBox.children[i] && coreBox.children[i].firstElementChild;
            if (fill) {
              const sc = Math.max(0.06, Math.min(1, Number(pct || 0) / 100));
              fill.style.transform = `scaleY(${sc})`;
            }
          });
        }

        const rawIgpuName = d.gpu && d.gpu.igpu_name;
        const rawIgpuStatus = d.gpu && d.gpu.igpu_status;
        const hasIgpu = rawIgpuName !== undefined
          ? (Boolean(String(rawIgpuName || "").trim()) && !/^(n\/?d|n\/?a|none|—|-)$/i.test(String(rawIgpuName).trim()))
          : (Boolean(String(rawIgpuStatus || "").trim()) && !/^(no detectada|n\/?d|n\/?a|none|—|-)$/i.test(String(rawIgpuStatus).trim()));

        const igpuPill = document.getElementById("igpu-temp-pill");
        if (igpuPill) {
          igpuPill.classList.toggle("is-hidden", !hasIgpu);
          if (hasIgpu) {
            igpuPill.textContent = th.igpu_c != null ? `iGPU ${Number(th.igpu_c).toFixed(0)}°C` : `iGPU ${d.gpu.igpu_enabled_in_windows ? "OK" : "OFF"}`;
          }
        }
        const igpuCard = document.getElementById("card-igpu-control");
        if (igpuCard) igpuCard.classList.toggle("is-hidden", !hasIgpu);

        // Cards
        document.getElementById("card-cpu").textContent = `${cpuPct}%`;
        const mhzNum = Number(d.cpu.mhz || 0);
        document.getElementById("cpu-mhz").textContent = mhzNum >= 1000 ? `${(mhzNum / 1000).toFixed(2)} GHz` : `${mhzNum} MHz`;
        document.getElementById("card-cpu-sub").textContent = `Pico proceso: ${maxCorePct}% · Temp: ${cpuTempTxt}`;

        document.getElementById("card-ram").textContent = `${ramPct}%`;
        document.getElementById("ram-free").textContent = `${Number(d.ram.avail_gb || 0).toFixed(2)} GB libres`;
        document.getElementById("card-ram-sub").textContent = `${Number(d.ram.used_gb || 0).toFixed(2)} / ${Number(d.ram.total_gb || 0).toFixed(1)} GB · Swap: ${Number(d.ram.swap_gb || 0).toFixed(2)} GB`;

        const gpuTitleEl = document.getElementById("card-gpu-title");
        const detectedGpuName = (d.gpu && (d.gpu.primary_name || d.gpu.gpu_name || d.gpu.rx570_name || "")).trim();
        if (gpuTitleEl && detectedGpuName && !/^(n\/?d|n\/?a|none)$/i.test(detectedGpuName)) {
          gpuTitleEl.textContent = detectedGpuName;
          gpuTitleEl.title = detectedGpuName;
        }
        document.getElementById("card-gpu").textContent = `${gpuPct}%`;
        document.getElementById("rx-temp-pill").textContent = gpuTempTxt;
        const fanNum = th.gpu_fan_pct != null ? Number(th.gpu_fan_pct) : 0;
        const vramBase = `VRAM: ${Number(d.gpu.rx570_vram_used_mb || 0).toFixed(0)} / ${Math.round(d.gpu.rx570_vram_total_mb)} MB`;
        document.getElementById("card-vram").textContent = fanNum > 0 ? `${vramBase} · Fan: ${fanTxt}` : vramBase;
        const vramRatio = Math.min(1, Math.max(0, d.gpu.rx570_vram_used_mb / Math.max(1, d.gpu.rx570_vram_total_mb)));
        document.getElementById("bar-vram").style.transform = `scaleX(${vramRatio})`;

        document.getElementById("card-net-dl").textContent = fmtNet(dlMbps);
        document.getElementById("card-net-ul").textContent = `Subida: ${fmtNet(ulMbps)} · Router: ${routerPingTxt}`;
        document.getElementById("inet-ping-pill").textContent = inetPingTxt;

        document.getElementById("hz-pill").textContent = d.gpu.monitor_res_hz;
        document.getElementById("thermal-badge").textContent = `Térmica: ${th.thermal_status || "ÓPTIMO"}`;
        document.getElementById("lab-igpu-status").textContent = `Estado: ${d.gpu.igpu_status}`;

        // #22: Bottleneck Verdict Badge
        const bnBadge = document.getElementById("bottleneck-badge");
        if (bnBadge && d.bottleneck) {
          bnBadge.textContent = d.bottleneck.message || "Balanceado";
          bnBadge.className = d.bottleneck.kind === "OK"
            ? "badge badge-emerald"
            : (d.bottleneck.kind === "GPU" ? "badge badge-accent" : "badge badge-amber");
        }

        const diagTxt = document.getElementById("diag-text");
        const dot = document.getElementById("hud-dot");
        const mdot = document.getElementById("mini-dot");
        const cpuWarn = (currentSettings && currentSettings.cpu_warn_pct) || 82;
        const ramWarn = (currentSettings && currentSettings.ram_warn_pct) || 84;
        const isWarn = d.cpu.pct >= cpuWarn || d.ram.pct >= ramWarn || inetPingVal >= 100;
        dot.className = isWarn ? "dot warn" : "dot";
        mdot.className = isWarn ? "dot warn" : "dot";
        diagTxt.textContent = isWarn
          ? `Atención: CPU ${cpuPct}% · RAM ${ramPct}% · Ping ${inetPingTxt}. Puedes pulsar Gaming Boost.`
          : `Sistema fluido · C: ${cFree} GB libres · GPU ${gpuTempTxt} · Ping ${inetPingTxt} · ${d.gpu.monitor_res_hz}`;

        if (!graphsPaused) {
          histCpu.push(d.cpu.pct); histCpu.shift();
          histRam.push(d.ram.pct); histRam.shift();
          histPing.push(inetPingVal); histPing.shift();
          drawSpark("spark-cpu", histCpu, 100, accentHex);
          drawSpark("spark-ram", histRam, 100, "#10b981");
          drawSpark("spark-ping", histPing, Math.max(60, ...histPing), "#f59e0b");
        }

        // Disks
        const dbox = document.getElementById("disks-box");
        dbox.innerHTML = (d.disks || []).map(dk => {
          const cls = dk.pct >= 90 ? "crimson" : (dk.pct >= 78 ? "amber" : "emerald");
          const ratio = Math.min(1, Math.max(0, dk.pct / 100));
          const targetPath = dk.mount || (dk.drive + "\\");
          return `
            <div class="sub-capsule">
              <div class="flex-1">
                <div class="row-actions">
                  <strong class="mono text-white">${esc(dk.drive)}</strong>
                  <span class="badge badge-dim">${esc(dk.label || dk.fstype)}</span>
                  <span class="mono text-muted">${Number(dk.free_gb).toFixed(1)} GB libres / ${Number(dk.total_gb).toFixed(1)} GB (${Number(dk.pct).toFixed(1)}%)</span>
                </div>
                <div class="bar-track"><div class="bar-fill ${cls}" data-scale="${ratio}"></div></div>
              </div>
              <div class="row-actions">
                <button type="button" class="btn btn-primary btn-sm" data-action="explore-disk" data-path="${esc(targetPath)}">🔍 Explorar</button>
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(targetPath)}">📂 Abrir</button>
              </div>
            </div>
          `;
        }).join("");
        dbox.querySelectorAll(".bar-fill[data-scale]").forEach(el => {
          el.style.transform = `scaleX(${el.dataset.scale})`;
        });

        // SMART Physical Disks
        const sbox = document.getElementById("smart-box");
        sbox.innerHTML = (th.disks_smart || []).map(sd => `
          <div class="sub-capsule">
            <span class="mono"><strong>${esc(sd.name)}</strong> <span class="badge badge-dim">${esc(sd.bus_type || sd.media_type)}</span></span>
            <span class="row-actions">
              ${sd.wear_pct != null ? `<span class="badge ${sd.wear_pct > 80 ? "badge-amber" : "badge-dim"}" title="Desgaste de vida útil (TBW)">Desgaste ${sd.wear_pct}%</span>` : ""}
              ${sd.power_on_hours != null ? `<span class="badge badge-dim" title="Horas encendido">${Math.round(sd.power_on_hours).toLocaleString()} h</span>` : ""}
              ${(sd.read_errors + sd.write_errors) > 0 ? `<span class="badge badge-amber" title="Errores no corregidos">⚠ ${sd.read_errors + sd.write_errors} err</span>` : ""}
              <span class="badge ${sd.health === "Healthy" ? "badge-emerald" : "badge-amber"}">${esc(sd.health)}${sd.temp_c != null ? ` · ${sd.temp_c}°C` : ""}</span>
            </span>
          </div>
        `).join("");

        // #14 & #20: Monitors Hz + Battery Health
        const mbBox = document.getElementById("monitors-battery-box");
        if (mbBox && d.hw_extras) {
          const mons = (d.hw_extras.monitors || []).map(m => `
            <div class="sub-capsule">
              <span class="mono">🖥 <strong>${esc(m.resolution)}</strong> @ ${m.current_hz} Hz <span class="text-muted">(Máx ${m.max_hz} Hz)</span></span>
              ${m.hz_warning
                ? `<button type="button" class="btn btn-amber btn-sm" data-action="open-path" data-path="ms-settings:display">⚠ Subir a ${m.max_hz}Hz</button>`
                : `<span class="badge badge-emerald">✓ Hz Óptimo</span>`}
            </div>
          `).join("");
          const bat = d.hw_extras.battery;
          const batHtml = bat && bat.is_laptop
            ? `<div class="sub-capsule"><span class="mono">🔋 <strong>${esc(bat.status_text)}</strong></span><span class="badge badge-accent">Portátil</span></div>`
            : "";
          mbBox.innerHTML = mons + batHtml;
        }

        // Top Procs
        const tbox = document.getElementById("top-procs-box");
        tbox.innerHTML = (d.top_procs || []).map(p => `
          <div class="sub-capsule">
            <span class="mono"><strong>${esc(p.name)}</strong> <span class="text-muted">#${p.pid}</span></span>
            <span class="badge badge-accent">CPU ${Number(p.cpu_pct).toFixed(1)}% · ${Number(p.ram_mb).toFixed(1)} MB</span>
          </div>
        `).join("");

        // Network Radar view update if active
        renderNetworkView(d.net);
      } catch (_e) {}
    }

    function renderNetworkView(net) {
      if (!net) return;
      lastNetData = net;
      const pgrid = document.getElementById("ping-targets-grid");
      if (pgrid) {
        pgrid.innerHTML = (net.targets || []).map(t => {
          const bCls = t.status === "EXCELENTE" ? "badge-emerald" : (t.status === "MODERADO" ? "badge-amber" : "badge-crimson");
          return `
            <div class="card">
              <div class="card-tag"><span>${esc(t.label)}</span><span class="badge ${bCls}">${esc(t.status)}</span></div>
              <div class="metric-big">${t.rtt_ms != null ? `${Number(t.rtt_ms).toFixed(1)} ms` : "OFFLINE"}</div>
              <div class="metric-sub">Host: ${esc(t.host)} · Jitter: ${Number(t.jitter_ms).toFixed(1)} ms · Pérdida: ${t.loss_pct}%</div>
            </div>
          `;
        }).join("");
      }

      const tbody = document.getElementById("net-apps-tbody");
      if (tbody) {
        const nq = ((document.getElementById("net-apps-search") || {}).value || "").toLowerCase();
        const apps = (net.active_apps || []).filter(a =>
          !nq || (a.name || "").toLowerCase().includes(nq) || (a.sample_remote || "").toLowerCase().includes(nq)
        );
        tbody.innerHTML = apps.length === 0
          ? `<tr><td colspan="5" class="text-muted">${nq ? "Sin aplicaciones que coincidan con el filtro." : "Escaneando conexiones TCP establecidas..."}</td></tr>`
          : apps.map(a => `
            <tr>
              <td class="mono text-muted">${esc(a.pid)}</td>
              <td><strong>${esc(a.name)}</strong></td>
              <td><span class="badge badge-accent">${esc(a.connections)} sockets</span></td>
              <td class="mono text-muted">${esc(a.sample_remote)}</td>
              <td class="td-right">
                <div class="row-actions-end">
                  <button type="button" class="btn btn-amber btn-sm" data-action="fw-block" data-pid="${esc(a.pid)}" data-name="${esc(a.name)}" title="Bloquear salida de internet por Firewall">🚫 Bloquear</button>
                  <button type="button" class="btn btn-sm" data-action="fw-unblock" data-pid="${esc(a.pid)}" data-name="${esc(a.name)}" title="Quitar bloqueo de Firewall">🔓</button>
                  <button type="button" class="btn btn-danger btn-sm" data-action="kill-proc" data-pid="${esc(a.pid)}" data-name="${esc(a.name)}">✕ Cerrar</button>
                </div>
              </td>
            </tr>
          `).join("");
      }
    }

    function renderBlackboxEvents() {
      const wlist = document.getElementById("bb-win-list");
      if (!wlist || !lastBlackbox) return;
      const q = ((document.getElementById("bb-search") || {}).value || "").toLowerCase();
      const sev = (document.getElementById("bb-sev-filter") || {}).value || "all";
      const evs = (lastBlackbox.windows_events_24h || []).filter(e => {
        const hay = `${e.source || ""} ${e.message || ""} ${e.id || ""}`.toLowerCase();
        if (q && !hay.includes(q)) return false;
        if (sev === "error" && /warn|advert/i.test(String(e.level || ""))) return false;
        if (sev === "warning" && !/warn|advert/i.test(String(e.level || e.message || ""))) return false;
        return true;
      });
      wlist.innerHTML = evs.length === 0
        ? `<div class="text-emerald">${q || sev !== "all" ? "Sin eventos para este filtro." : "✓ Sin reinicios de driver AMD ni cierres críticos en las últimas 24 horas."}</div>`
        : evs.map(e => `
          <div class="sub-capsule">
            <div>
              <div class="mono text-amber">${esc(e.time)} · Event ID ${esc(e.id)} (${esc(e.source)})</div>
              <div class="text-muted">${esc(e.message)}</div>
            </div>
          </div>
        `).join("");
    }

    async function loadBlackbox() {
      const d = await api("/api/blackbox");
      if (!d.ok || !d.blackbox) return;
      const bb = d.blackbox;
      lastBlackbox = bb;
      document.getElementById("bb-verdict").textContent = bb.forensic_verdict;
      document.getElementById("bb-cpu").textContent = `${Number(bb.max_cpu_5m).toFixed(1)}%`;
      document.getElementById("bb-ram").textContent = `${Number(bb.max_ram_5m).toFixed(1)}%`;
      document.getElementById("bb-gpu").textContent = `${Number(bb.max_gpu_5m).toFixed(1)}%`;
      document.getElementById("bb-ping").textContent = `${Math.round(bb.max_ping_5m)} ms`;

      const ilist = document.getElementById("bb-inc-list");
      ilist.innerHTML = (bb.incidents || []).length === 0
        ? `<div class="text-emerald">✓ Cero tirones o anomalías registradas en los últimos minutos.</div>`
        : bb.incidents.map(i => `
          <div class="sub-capsule">
            <div>
              <div class="mono text-accent">${esc(i.timestamp)} · [${esc(i.severity)}]</div>
              <strong>${esc(i.title)}</strong>
              <div class="text-muted">${esc(i.detail)}</div>
            </div>
          </div>
        `).join("");

      renderBlackboxEvents();
    }

    async function sendChatMessage(customText = null) {
      const inp = document.getElementById("chat-input");
      const msg = (customText !== null ? customText : inp.value).trim();
      if (!msg) return;
      if (customText === null) inp.value = "";

      const box = document.getElementById("chat-messages");
      const uEl = document.createElement("div");
      uEl.className = "chat-bubble user";
      uEl.textContent = msg;
      box.appendChild(uEl);

      const loadEl = document.createElement("div");
      loadEl.className = "chat-bubble bot";
      loadEl.innerHTML = `<div class="chat-meta">JARVIS × VALKYRIE // ANALIZANDO SENSORES...</div>Consultando telemetría en vivo y servidor Red LAN...`;
      box.appendChild(loadEl);
      box.scrollTop = box.scrollHeight;

      try {
        const d = await api("/api/chat", "POST", { message: msg });
        loadEl.innerHTML = `<div class="chat-meta">${esc(d.source || "JARVIS")}</div>${renderSafeMarkdown(d.reply || d.error || "Sin respuesta.")}`;
      } catch (err) {
        loadEl.innerHTML = `<div class="chat-meta">ERROR DE CONEXIÓN</div>No se pudo conectar con JARVIS (${esc(err.message || err)}).`;
      }
      box.scrollTop = box.scrollHeight;
    }

    function restartPollTimer(ms) {
      if (pollTimer) clearInterval(pollTimer);
      pollTimer = setInterval(pollTelemetry, Math.max(300, ms || 1200));
    }

    /* PROCESSES, STARTUPS, CLEANER, SETTINGS */
    async function loadProcesses() {
      const d = await api("/api/processes");
      if (d.ok) { allProcs = d.processes || []; renderProcesses(); }
    }

    function renderProcesses() {
      const q = (document.getElementById("proc-search").value || "").toLowerCase();
      const rows = allProcs.filter(p => {
        if (procFilter === "killable" && p.protected) return false;
        if (procFilter === "heavy" && p.ram_mb < 150) return false;
        if (q && !p.name.toLowerCase().includes(q) && !(p.exe_path || "").toLowerCase().includes(q)) return false;
        return true;
      }).sort((a, b) => {
        if (procSortKey === "name") return procSortDir * (a.name || "").localeCompare(b.name || "", "es", { sensitivity: "base" });
        if (procSortKey === "pid") return procSortDir * ((a.pid || 0) - (b.pid || 0));
        if (procSortKey === "cpu") return procSortDir * ((a.cpu_pct || 0) - (b.cpu_pct || 0));
        return procSortDir * ((a.ram_mb || 0) - (b.ram_mb || 0));
      });
      document.getElementById("proc-tbody").innerHTML = rows.map(p => `
        <tr>
          <td class="mono text-muted">${p.pid}</td>
          <td><strong>${esc(p.name)}</strong></td>
          <td class="mono">${Number(p.cpu_pct).toFixed(1)}%</td>
          <td class="mono text-accent">${Number(p.ram_mb).toFixed(1)} MB</td>
          <td>${p.rx570_bound ? `<span class="badge badge-emerald">✓ GPU</span>` : `<span class="badge badge-dim">Auto</span>`}</td>
          <td class="td-right">
            <div class="row-actions-end">
              ${p.exe_path ? `<button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(p.exe_path)}">📂</button>` : ""}
              ${!p.protected ? `<button type="button" class="btn btn-sm" data-action="proc-priority" data-pid="${p.pid}" data-name="${esc(p.name)}" title="Asignar Prioridad Alta CPU">⚡ Prioridad</button>` : ""}
              ${p.exe_path && !p.rx570_bound ? `<button type="button" class="btn btn-sm" data-action="bind-gpu" data-path="${esc(p.exe_path)}" data-name="${esc(p.name)}">🎯 GPU</button>` : ""}
              ${!p.protected ? `<button type="button" class="btn btn-danger btn-sm" data-action="kill-proc" data-pid="${p.pid}" data-name="${esc(p.name)}">✕ Cerrar</button>` : `<span class="badge badge-dim">🔒 Sistema</span>`}
            </div>
          </td>
        </tr>
      `).join("");
    }

    async function loadStartups(deep = false) {
      const d = await api(`/api/startups?deep=${deep ? 1 : 0}`);
      if (d.ok) { allStartups = d.items || []; renderStartups(); }
    }

    function renderStartups() {
      const q = (document.getElementById("startup-search").value || "").toLowerCase();
      const stFilter = (document.getElementById("startup-status-filter") || {}).value || "all";
      const rows = allStartups.filter(it => {
        if (startupFilter === "user" && it.requires_admin) return false;
        if (startupFilter === "machine" && (!it.requires_admin || it.layer === "ScheduledTask" || it.layer === "ThirdPartyService")) return false;
        if (startupFilter === "tasks" && it.layer !== "ScheduledTask" && it.layer !== "ThirdPartyService") return false;
        if (stFilter === "enabled" && !it.enabled) return false;
        if (stFilter === "disabled" && it.enabled) return false;
        if (q && !it.name.toLowerCase().includes(q) && !it.command_or_path.toLowerCase().includes(q)) return false;
        return true;
      });
      document.getElementById("startup-tbody").innerHTML = rows.map(it => `
        <tr>
          <td>
            <label class="switch">
              <input type="checkbox" data-action="toggle-startup" data-idx="${allStartups.indexOf(it)}" ${it.enabled ? "checked" : ""} />
              <span class="slider"></span>
            </label>
          </td>
          <td><strong>${esc(it.name)}</strong> ${it.high_impact ? `<span class="badge badge-amber">Alto Impacto</span>` : ""}</td>
          <td><span class="badge badge-dim">${esc(it.layer_label)}</span></td>
          <td>${it.requires_admin ? `<span class="badge badge-amber">🛡 Admin UAC</span>` : `<span class="badge badge-emerald">✓ Directo</span>`}</td>
          <td>
            <div class="row-actions">
              <button type="button" class="btn btn-sm" data-action="open-cmd" data-cmd="${esc(it.command_or_path)}">📂</button>
              <span class="mono cmd-trunc" title="${esc(it.command_or_path)}">${esc(it.command_or_path)}</span>
            </div>
          </td>
        </tr>
      `).join("");
    }

    async function loadScanTree() {
      toast("Escaneando subcarpetas en paralelo con Rust...");
      const d = await api("/api/scan-tree");
      if (d.ok) { scanCategories = d.categories || []; renderScanTree(); }
    }

    async function loadInstalledApps() {
      toast("Inventariando aplicaciones instaladas y pesos reales...");
      const d = await api("/api/apps");
      if (d.ok) {
        allApps = d.apps || [];
        const totalGb = (allApps.reduce((acc, a) => acc + (a.size_mb || 0), 0) / 1024).toFixed(1);
        document.getElementById("apps-summary-sub").textContent =
          `${allApps.length} aplicaciones detectadas (~${totalGb} GB totales) · Ordena por peso o nombre y desinstala con 1 clic.`;
        renderInstalledApps();
      }
    }

    function renderInstalledApps() {
      const q = (document.getElementById("apps-search").value || "").toLowerCase();
      let list = allApps.filter(a => {
        if (appsFilter === "c_drive" && a.drive !== "C:") return false;
        if (appsFilter === "heavy" && (a.size_mb || 0) < 1024) return false;
        if (appsFilter === "user_only" && a.is_essential) return false;
        if (q && !a.name.toLowerCase().includes(q) && !(a.publisher || "").toLowerCase().includes(q)) return false;
        return true;
      });

      list = list.slice().sort((a, b) => {
        if (appsSort === "size_desc") return (b.size_mb || 0) - (a.size_mb || 0);
        if (appsSort === "size_asc") return (a.size_mb || 0) - (b.size_mb || 0);
        if (appsSort === "name_asc") return a.name.localeCompare(b.name, "es", { sensitivity: "base" });
        if (appsSort === "name_desc") return b.name.localeCompare(a.name, "es", { sensitivity: "base" });
        if (appsSort === "date_desc") return String(b.install_date || "").localeCompare(String(a.install_date || ""));
        return 0;
      });

      const tbody = document.getElementById("apps-tbody");
      if (list.length === 0) {
        tbody.innerHTML = `<tr><td colspan="6" class="text-muted">No hay aplicaciones que coincidan con ese filtro.</td></tr>`;
        return;
      }

      tbody.innerHTML = list.map(a => {
        const origIdx = allApps.indexOf(a);
        const sizeStr = a.size_mb >= 1024
          ? `${(a.size_mb / 1024).toFixed(2)} GB`
          : (a.size_mb > 0 ? `${Number(a.size_mb).toFixed(1)} MB` : "—");
        const drvCls = a.drive === "C:" ? "badge-amber" : "badge-emerald";
        const typeBadge = a.reg_hive === "APPX"
          ? `<span class="badge badge-accent">Store / UWP</span>`
          : (a.is_essential
            ? `<span class="badge badge-crimson">Driver / Runtime</span>`
            : (a.drive === "C:" && a.size_mb >= 2048 ? `<span class="badge badge-amber">Pesada en C:</span>` : `<span class="badge badge-dim">Aplicación</span>`));
        return `
          <tr>
            <td><strong>${esc(a.name)}</strong> ${a.version ? `<span class="badge badge-dim">${esc(a.version)}</span>` : ""} ${a.install_date ? `<span class="mono text-muted">${esc(a.install_date)}</span>` : ""}</td>
            <td class="text-muted">${esc(a.publisher || "—")}</td>
            <td><span class="badge ${drvCls}">${esc(a.drive)}</span></td>
            <td class="mono text-accent">${sizeStr}</td>
            <td>${typeBadge}</td>
            <td class="td-right">
              <div class="row-actions-end">
                ${a.install_location ? `<button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(a.install_location)}">📂 Carpeta</button>` : ""}
                ${a.uninstall_cmd ? `<button type="button" class="btn btn-sm" data-action="uninstall-app" data-aidx="${origIdx}">🗑 Desinstalar</button>` : ""}
                <button type="button" class="btn btn-danger btn-sm" data-action="force-uninstall-app" data-aidx="${origIdx}" title="Cierra procesos, ejecuta desinstalación silenciosa, borra carpeta y purga Registro">⚡ Forzar</button>
              </div>
            </td>
          </tr>
        `;
      }).join("");
    }

    function fmtSizeMb(mb) {
      if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
      if (mb >= 0.1) return `${Number(mb).toFixed(1)} MB`;
      return `< 0.1 MB`;
    }

    async function loadDiskDrives(autoScanPath = null) {
      const d = await api("/api/disks/drives");
      if (!d.ok) return;
      allDrives = d.drives || [];
      renderDriveCards();
      if (autoScanPath) {
        await scanDiskPath(autoScanPath);
      } else if (!currentDiskScan && allDrives.length > 0) {
        await scanDiskPath(allDrives[0].mount);
      }
    }

    function renderDriveCards() {
      const grid = document.getElementById("disk-drives-grid");
      const currDrive = currentDiskScan ? currentDiskScan.current_path.slice(0, 2).toUpperCase() : "";
      grid.innerHTML = allDrives.map(drv => {
        const cls = drv.used_pct >= 90 ? "crimson" : (drv.used_pct >= 78 ? "amber" : "emerald");
        const ratio = Math.min(1, Math.max(0, drv.used_pct / 100));
        const activeCls = currDrive === drv.letter.toUpperCase() ? "active" : "";
        return `
          <button type="button" class="drive-card ${activeCls}" data-action="disk-cd" data-path="${esc(drv.mount)}">
            <div class="row-actions">
              <strong class="mono text-white">💾 ${esc(drv.letter)}</strong>
              <span class="badge badge-dim">${esc(drv.label)}</span>
            </div>
            <div class="mono text-muted">${Number(drv.free_gb).toFixed(1)} GB libres / ${Number(drv.total_gb).toFixed(1)} GB (${Number(drv.used_pct).toFixed(0)}%)</div>
            <div class="bar-track"><div class="bar-fill ${cls}" data-scale="${ratio}"></div></div>
          </button>
        `;
      }).join("");
      grid.querySelectorAll(".bar-fill[data-scale]").forEach(el => {
        el.style.transform = `scaleX(${el.dataset.scale})`;
      });
    }

    async function scanDiskPath(path, force = false) {
      document.getElementById("disks-summary-sub").textContent = `Escaneando en paralelo con Rust: ${path} ...`;
      document.getElementById("disk-entries-tbody").innerHTML = `<tr><td colspan="5" class="text-muted">⏳ Calculando tamaños reales de carpetas en ${esc(path)}...</td></tr>`;
      const d = await api("/api/disks/scan", "POST", { path, force });
      if (!d.ok) {
        toast(`⚠️ ${d.error || "Error escaneando ruta"}`);
        return;
      }
      currentDiskScan = d.result;
      renderDriveCards();
      renderDiskBreadcrumbs();
      renderDiskEntries();
      document.getElementById("disks-summary-sub").textContent =
        `${currentDiskScan.current_path} · ${currentDiskScan.total_items} ítems · Total escaneado: ${fmtSizeMb(currentDiskScan.total_scanned_mb)}`;
    }

    function renderDiskBreadcrumbs() {
      const bar = document.getElementById("disk-breadcrumbs");
      if (!currentDiskScan) return;
      const crumbs = currentDiskScan.breadcrumbs || [];
      const upBtn = crumbs.length > 1
        ? `<button type="button" class="crumb-btn" data-action="disk-cd" data-path="${esc(crumbs[crumbs.length - 2].path)}" title="Subir un nivel">⬆ Subir</button>`
        : "";
      bar.innerHTML = upBtn + crumbs.map((c, i) => `
        ${i > 0 || upBtn ? `<span class="text-dim">›</span>` : ""}
        <button type="button" class="crumb-btn" data-action="disk-cd" data-path="${esc(c.path)}">${esc(c.name)}</button>
      `).join("");
    }

    function renderDiskEntries() {
      const tbody = document.getElementById("disk-entries-tbody");
      if (!currentDiskScan) return;
      const q = (document.getElementById("disk-search").value || "").toLowerCase();
      const extF = (document.getElementById("disk-ext-filter") || {}).value || "all";
      let list = (currentDiskScan.entries || []).filter(e => {
        if (q && !e.name.toLowerCase().includes(q)) return false;
        if (extF !== "all") {
          const low = (e.name || "").toLowerCase();
          if (extF === ".zip" && !/\.(zip|rar|7z)$/.test(low)) return false;
          else if (extF === ".log" && !/\.(log|tmp)$/.test(low)) return false;
          else if (extF === ".exe" && !/\.(exe|msi)$/.test(low)) return false;
          else if (extF !== ".zip" && extF !== ".log" && extF !== ".exe" && !low.endsWith(extF)) return false;
        }
        return true;
      });
      list = list.slice().sort((a, b) => {
        if (diskSort === "size_desc") return b.size_bytes - a.size_bytes;
        if (diskSort === "size_asc") return a.size_bytes - b.size_bytes;
        if (diskSort === "name_asc") return a.name.localeCompare(b.name, "es", { sensitivity: "base" });
        if (diskSort === "name_desc") return b.name.localeCompare(a.name, "es", { sensitivity: "base" });
        if (diskSort === "dirs_first") {
          if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
          return b.size_bytes - a.size_bytes;
        }
        return 0;
      });

      if (list.length === 0) {
        tbody.innerHTML = `<tr><td colspan="5" class="text-muted">Carpeta vacía o sin resultados para este filtro.</td></tr>`;
        return;
      }

      tbody.innerHTML = list.map(e => {
        const ratio = Math.min(1, Math.max(0.01, (e.pct_of_parent || 0) / 100));
        const barCls = e.pct_of_parent >= 40 ? "crimson" : (e.pct_of_parent >= 15 ? "amber" : "emerald");
        const nameCell = e.is_dir
          ? `<button type="button" class="dir-link" data-action="disk-cd" data-path="${esc(e.path)}">📁 ${esc(e.name)}</button>`
          : `<span class="mono">📄 ${esc(e.name)}</span>`;
        const metaTxt = e.is_dir
          ? `${e.dir_count} carpetas · ${e.file_count} archivos`
          : `Archivo`;
        return `
          <tr>
            <td>${nameCell}</td>
            <td class="mono text-accent">${fmtSizeMb(e.size_mb)}</td>
            <td>
              <span class="pct-bar-wrap"><span class="bar-track"><span class="bar-fill ${barCls}" data-scale="${ratio}"></span></span></span>
              <span class="mono text-muted">${Number(e.pct_of_parent).toFixed(1)}%</span>
            </td>
            <td class="mono text-muted">${metaTxt}</td>
            <td class="td-right">
              <div class="row-actions-end">
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(e.path)}">📂 Abrir</button>
                ${e.protected
                  ? `<span class="badge badge-dim">🛡 Sistema</span>`
                  : `<button type="button" class="btn btn-danger btn-sm" data-action="disk-delete" data-path="${esc(e.path)}" data-name="${esc(e.name)}">🗑 Eliminar</button>`}
              </div>
            </td>
          </tr>
        `;
      }).join("");
      tbody.querySelectorAll(".bar-fill[data-scale]").forEach(el => {
        el.style.transform = `scaleX(${el.dataset.scale})`;
      });
    }

    function renderScanTree() {
      const box = document.getElementById("tree-container");
      box.innerHTML = scanCategories.map((cat, cIdx) => {
        const sizeLbl = cat.total_mb >= 1024 ? `${(cat.total_mb / 1024).toFixed(2)} GB` : `${cat.total_mb} MB`;
        const tagBadge = cat.is_safe_cache
          ? `<span class="badge badge-emerald">🟢 Caché Segura · ${sizeLbl}</span>`
          : `<span class="badge badge-amber">🟡 Revisión Manual · ${sizeLbl}</span>`;
        const childrenHtml = (cat.children || []).map(ch => {
          const chSize = ch.size_mb >= 1024 ? `${(ch.size_mb / 1024).toFixed(2)} GB` : `${ch.size_mb} MB`;
          return `
            <div class="sub-item">
              <div class="sub-left">
                <input type="checkbox" class="sub-clean-chk" data-path="${esc(ch.path)}" data-mb="${Number(ch.size_mb || 0)}" data-safe="${cat.is_safe_cache ? "1" : "0"}" ${ch.whitelisted ? "disabled" : (cat.is_safe_cache ? "checked" : "")} />
                <span class="mono">${ch.is_dir ? "📁" : "📄"} <strong>${esc(ch.name)}</strong></span>
                <span class="badge badge-accent">${chSize}</span>
              </div>
              <div class="row-actions">
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(ch.path)}">📂 Abrir</button>
                <button type="button" class="btn btn-sm" data-action="toggle-wl" data-path="${esc(ch.path)}">${ch.whitelisted ? "🛡 Protegida" : "🛡 Lista Blanca"}</button>
                ${!ch.whitelisted ? `<button type="button" class="btn btn-danger btn-sm" data-action="clean-one" data-path="${esc(ch.path)}" data-name="${esc(ch.name)}">🗑 Limpiar</button>` : ""}
              </div>
            </div>
          `;
        }).join("");
        return `
          <div class="tree-card" id="tcard-${cIdx}">
            <div class="tree-hdr" data-action="toggle-tree" data-cidx="${cIdx}">
              <div class="tree-hdr-left">
                <div class="tree-chevron">▶</div>
                <div>
                  <div><strong>${esc(cat.title)}</strong> <span class="text-muted">(${cat.children.length} ítems)</span></div>
                  <div class="section-sub">${esc(cat.description)}</div>
                </div>
              </div>
              <div class="row-actions">
                ${tagBadge}
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(cat.root_path)}">📂 Raíz</button>
              </div>
            </div>
            <div class="tree-children">${childrenHtml}</div>
          </div>
        `;
      }).join("");
      updateCleanerSelectedMb();
    }

    async function syncSettingsForm() {
      const d = await api("/api/settings");
      if (!d.ok) return;
      currentSettings = d.settings;
      const s = currentSettings;
      applyThemeVisuals(s.theme, s.custom_hex);
      document.getElementById("custom-color-picker").value = s.custom_hex || "#00e5ff";
      document.getElementById("rng-poll").value = s.poll_ms;
      document.getElementById("lbl-poll").textContent = `${s.poll_ms} ms`;
      document.getElementById("rng-cpu-w").value = s.cpu_warn_pct;
      document.getElementById("lbl-cpu-w").textContent = `${s.cpu_warn_pct}%`;
      document.getElementById("rng-ram-w").value = s.ram_warn_pct;
      document.getElementById("lbl-ram-w").textContent = `${s.ram_warn_pct}%`;
      document.getElementById("rng-hud-op").value = s.mini_hud_opacity ?? 82;
      document.getElementById("lbl-hud-op").textContent = `${s.mini_hud_opacity ?? 82}%`;
      const tg = s.telegram_alerts || { enabled: true, gpu_temp_c: 82, disk_c_min_gb: 20, crash_alerts: true };
      document.getElementById("rng-gpu-t").value = tg.gpu_temp_c ?? 82;
      document.getElementById("lbl-gpu-t").textContent = `${tg.gpu_temp_c ?? 82}°C`;
      document.getElementById("rng-c-min").value = tg.disk_c_min_gb ?? 20;
      document.getElementById("lbl-c-min").textContent = `${tg.disk_c_min_gb ?? 20} GB`;
      document.getElementById("sel-surface-mode").value = s.surface_mode || "obsidian";
      document.getElementById("sel-ui-scale").value = String(s.ui_scale || 1);
      document.getElementById("sel-lang").value = s.lang || "es";
      document.getElementById("sel-hud-layout").value = s.mini_hud_layout || "horizontal";
      document.getElementById("chk-native-toast").checked = s.native_notifications !== false;
      document.getElementById("chk-hud-ct").checked = Boolean(s.mini_hud_click_through);
      document.getElementById("chk-min-tray").checked = s.minimize_to_tray !== false;
      document.getElementById("chk-autostart").checked = Boolean(s.launch_on_startup);
      document.getElementById("chk-tg-enable").checked = tg.enabled !== false;
      document.getElementById("chk-tg-crash").checked = tg.crash_alerts !== false;
      document.getElementById("chk-gb-enable").checked = s.game_boost.enabled;
      document.getElementById("chk-gb-highperf").checked = s.game_boost.auto_high_perf_on_game !== false;
      document.getElementById("chk-gb-autohud").checked = s.game_boost.auto_hud_on_game !== false;
      document.getElementById("chk-gb-overwolf").checked = s.game_boost.close_overwolf;
      document.getElementById("chk-gb-onedrive").checked = s.game_boost.close_onedrive;
      document.getElementById("chk-gb-updaters").checked = s.game_boost.close_updaters;
      document.getElementById("chk-gb-discord").checked = s.game_boost.close_discord;
      document.getElementById("chk-gb-ram").checked = s.game_boost.auto_trim_ram;
      const am = s.auto_maint || { enabled: false, clean_caches_weekly: true, backup_saves_weekly: true, backup_share: "A:" };
      const amEn = document.getElementById("chk-am-enable");
      if (amEn) {
        amEn.checked = Boolean(am.enabled);
        document.getElementById("chk-am-cache").checked = am.clean_caches_weekly !== false;
        document.getElementById("chk-am-saves").checked = am.backup_saves_weekly !== false;
      }
      const ai = s.ai || { provider: "auto", api_key: "", endpoint: "http://127.0.0.1:11434", model: "gemini-2.5-flash" };
      const aiProv = document.getElementById("sel-ai-provider");
      if (aiProv) {
        aiProv.value = ai.provider || "auto";
        document.getElementById("inp-ai-key").value = ai.api_key || "";
        document.getElementById("inp-ai-endpoint").value = ai.endpoint || "http://127.0.0.1:11434";
        document.getElementById("inp-ai-model").value = ai.model || "gemini-2.5-flash";
        document.getElementById("inp-update-url").value = s.update_feed_url || "";
      }
      renderGameChips();
    }

    function renderGameChips() {
      if (!currentSettings) return;
      document.getElementById("watched-games-chips").innerHTML = (currentSettings.game_boost.watched_executables || []).map((g, i) => `
        <button type="button" class="btn btn-sm" data-action="remove-game" data-gidx="${i}">🎮 ${esc(g)} ✕</button>
      `).join("");
    }

    async function saveAllSettings() {
      if (!currentSettings) return;
      currentSettings.poll_ms = Number(document.getElementById("rng-poll").value);
      currentSettings.cpu_warn_pct = Number(document.getElementById("rng-cpu-w").value);
      currentSettings.ram_warn_pct = Number(document.getElementById("rng-ram-w").value);
      currentSettings.surface_mode = document.getElementById("sel-surface-mode").value;
      currentSettings.ui_scale = Number(document.getElementById("sel-ui-scale").value) || 1;
      currentSettings.lang = document.getElementById("sel-lang").value;
      currentSettings.mini_hud_layout = document.getElementById("sel-hud-layout").value;
      currentSettings.native_notifications = document.getElementById("chk-native-toast").checked;
      currentSettings.mini_hud_opacity = Number(document.getElementById("rng-hud-op").value);
      applyPhaseAVisuals(currentSettings);
      currentSettings.mini_hud_click_through = document.getElementById("chk-hud-ct").checked;
      currentSettings.minimize_to_tray = document.getElementById("chk-min-tray").checked;
      currentSettings.launch_on_startup = document.getElementById("chk-autostart").checked;
      currentSettings.telegram_alerts = {
        enabled: document.getElementById("chk-tg-enable").checked,
        gpu_temp_c: Number(document.getElementById("rng-gpu-t").value),
        disk_c_min_gb: Number(document.getElementById("rng-c-min").value),
        crash_alerts: document.getElementById("chk-tg-crash").checked
      };
      currentSettings.game_boost.enabled = document.getElementById("chk-gb-enable").checked;
      currentSettings.game_boost.auto_high_perf_on_game = document.getElementById("chk-gb-highperf").checked;
      currentSettings.game_boost.auto_hud_on_game = document.getElementById("chk-gb-autohud").checked;
      currentSettings.game_boost.close_overwolf = document.getElementById("chk-gb-overwolf").checked;
      currentSettings.game_boost.close_onedrive = document.getElementById("chk-gb-onedrive").checked;
      currentSettings.game_boost.close_updaters = document.getElementById("chk-gb-updaters").checked;
      currentSettings.game_boost.close_discord = document.getElementById("chk-gb-discord").checked;
      currentSettings.game_boost.auto_trim_ram = document.getElementById("chk-gb-ram").checked;
      const amEn = document.getElementById("chk-am-enable");
      if (amEn) {
        currentSettings.auto_maint = {
          enabled: amEn.checked,
          clean_caches_weekly: document.getElementById("chk-am-cache").checked,
          backup_saves_weekly: document.getElementById("chk-am-saves").checked,
          backup_share: (currentSettings.auto_maint && currentSettings.auto_maint.backup_share) || "A:",
          last_run_epoch: (currentSettings.auto_maint && currentSettings.auto_maint.last_run_epoch) || 0
        };
      }
      const aiProv = document.getElementById("sel-ai-provider");
      if (aiProv) {
        currentSettings.ai = {
          provider: aiProv.value,
          api_key: document.getElementById("inp-ai-key").value.trim(),
          endpoint: document.getElementById("inp-ai-endpoint").value.trim(),
          model: document.getElementById("inp-ai-model").value.trim()
        };
        currentSettings.update_feed_url = document.getElementById("inp-update-url").value.trim();
      }
      const d = await api("/api/settings", "POST", currentSettings);
      if (d.ok) { restartPollTimer(currentSettings.poll_ms); toast("✓ Preferencias guardadas."); }
    }

    function extractExePath(cmd) {
      const s = String(cmd || "").trim();
      if (s.startsWith('"')) {
        const end = s.indexOf('"', 1);
        if (end > 1) return s.slice(1, end);
      }
      const idx = s.toLowerCase().indexOf(".exe");
      return idx > 0 ? s.slice(0, idx + 4) : s;
    }

    /* FRAMELESS WINDOW DRAG & MINI-HUD CONTROLS */
    document.getElementById("frameless-drag-bar").addEventListener("mousedown", e => {
      if (e.button === 0 && !e.target.closest("button, input, .topbar-right")) {
        api("/api/window/drag", "POST", {});
      }
    });
    document.getElementById("frameless-drag-bar").addEventListener("dblclick", e => {
      if (!e.target.closest("button, input, .topbar-right")) {
        api("/api/window/maximize", "POST", {});
      }
    });
    document.querySelector(".mini-hud-shell").addEventListener("mousedown", e => {
      if (e.button === 0 && !e.target.closest("button")) {
        api("/api/window/drag", "POST", {});
      }
    });

    // 3-State Sidebar Cycle: expanded -> rail (icons only) -> collapsed (hidden)
    function applySidebarState(mode) {
      document.body.classList.remove("sidebar-rail", "sidebar-collapsed");
      if (mode === "rail") document.body.classList.add("sidebar-rail");
      if (mode === "collapsed") document.body.classList.add("sidebar-collapsed");
      try { localStorage.setItem("valkyrie_sidebar_mode", mode); } catch (_e) {}
    }
    document.getElementById("btn-toggle-sidebar").addEventListener("click", () => {
      const curr = document.body.classList.contains("sidebar-rail")
        ? "rail"
        : (document.body.classList.contains("sidebar-collapsed") ? "collapsed" : "expanded");
      const next = curr === "expanded" ? "rail" : (curr === "rail" ? "collapsed" : "expanded");
      applySidebarState(next);
    });
    try {
      const savedMode = localStorage.getItem("valkyrie_sidebar_mode");
      if (savedMode) applySidebarState(savedMode);
    } catch (_e) {}

    document.getElementById("btn-win-min").addEventListener("click", () => api("/api/window/minimize", "POST", {}));
    document.getElementById("btn-win-max").addEventListener("click", () => api("/api/window/maximize", "POST", {}));
    document.getElementById("btn-win-close").addEventListener("click", () => api("/api/window/close", "POST", {}));

    document.getElementById("btn-enter-minihud").addEventListener("click", async () => {
      miniHudLockUntil = Date.now() + 2000;
      document.body.classList.add("mini-hud-mode");
      await api("/api/window/minihud", "POST", { enable: true });
    });
    document.getElementById("btn-expand-studio").addEventListener("click", async () => {
      miniHudLockUntil = Date.now() + 2000;
      document.body.classList.remove("mini-hud-mode");
      await api("/api/window/minihud", "POST", { enable: false });
    });

    /* NAVIGATION & ACTIONS */
    document.querySelectorAll(".nav-btn[data-nav]").forEach(b => b.addEventListener("click", () => switchView(b.dataset.nav)));
    document.getElementById("btn-goto-procs").addEventListener("click", () => switchView("processes"));
    document.getElementById("btn-proc-reload").addEventListener("click", loadProcesses);
    document.getElementById("proc-search").addEventListener("input", renderProcesses);
    document.getElementById("startup-search").addEventListener("input", renderStartups);
    document.getElementById("btn-startup-reload").addEventListener("click", () => loadStartups(includeDeepStartups));
    document.getElementById("btn-startup-deep").addEventListener("click", () => { includeDeepStartups = true; toast("Cargando Tareas y Servicios..."); loadStartups(true); });
    document.getElementById("btn-net-repair").addEventListener("click", async () => { const d = await api("/api/net/repair", "POST", {}); toast(`🌐 ${d.message}`); });
    document.getElementById("btn-scan-tree").addEventListener("click", loadScanTree);
    document.getElementById("btn-apps-reload").addEventListener("click", loadInstalledApps);
    document.getElementById("btn-apps-winpanel").addEventListener("click", () => api("/api/open", "POST", { path: "ms-settings:appsfeatures" }));
    document.getElementById("apps-search").addEventListener("input", renderInstalledApps);
    document.getElementById("apps-sort").addEventListener("change", e => {
      appsSort = e.target.value;
      renderInstalledApps();
    });
    document.getElementById("apps-pills").addEventListener("click", e => {
      const b = e.target.closest("[data-afilter]");
      if (!b) return;
      appsFilter = b.dataset.afilter;
      document.querySelectorAll("#apps-pills .pill-tab").forEach(x => x.classList.remove("active"));
      b.classList.add("active");
      renderInstalledApps();
    });
    document.getElementById("disk-search").addEventListener("input", renderDiskEntries);
    document.getElementById("disk-sort").addEventListener("change", e => {
      diskSort = e.target.value;
      renderDiskEntries();
    });
    document.getElementById("btn-disk-up").addEventListener("click", () => {
      if (currentDiskScan && currentDiskScan.parent_path) {
        scanDiskPath(currentDiskScan.parent_path);
      } else {
        toast("Ya estás en la raíz de esta unidad.");
      }
    });
    document.getElementById("btn-disk-open-curr").addEventListener("click", () => {
      if (currentDiskScan) api("/api/open", "POST", { path: currentDiskScan.current_path });
    });
    document.getElementById("btn-disk-rescan").addEventListener("click", () => {
      if (currentDiskScan) scanDiskPath(currentDiskScan.current_path, true);
      else loadDiskDrives();
    });
    document.getElementById("btn-pause-graphs").addEventListener("click", e => {
      graphsPaused = !graphsPaused;
      e.currentTarget.textContent = graphsPaused ? "▶ Reanudar Gráficas" : "⏸ Pausar Gráficas";
      toast(graphsPaused ? "⏸ Gráficas pausadas." : "▶ Gráficas en vivo.");
    });

    document.getElementById("power-plan-pills").addEventListener("click", async e => {
      const b = e.target.closest("[data-power]");
      if (!b) return;
      const mode = b.dataset.power;
      toast(`⚡ Cambiando plan de energía...`);
      const d = await api("/api/power/set", "POST", { mode });
      if (d.ok) {
        toast(`✓ ${d.message}`);
        pollTelemetry();
      } else {
        toast(`⚠️ ${d.error || "No se pudo cambiar el plan."}`);
      }
    });

    document.getElementById("work-mode-pills").addEventListener("click", async e => {
      const b = e.target.closest("[data-wmode]");
      if (!b) return;
      document.querySelectorAll("#work-mode-pills .pill-tab").forEach(x => x.classList.remove("active"));
      b.classList.add("active");
      const d = await api("/api/profile/mode", "POST", { mode: b.dataset.wmode });
      if (d.ok) { toast(d.message); pollTelemetry(); }
    });

    async function runCleanAmdShaders() {
      const { confirmed } = await vkConfirm({
        title: "🔥 Limpiar Caché de Shaders GPU (AMD / NVIDIA / Intel)",
        body: "Elimina shaders compilados en AMD DxCache/GLCache/VkCache, NVIDIA DXCache/NV_Cache, Intel ShaderCache y DirectX D3DSCache.\n\nÚtil en cualquier PC cuando un juego presenta tirones (stuttering) tras actualizar drivers.",
        confirmText: "🔥 Limpiar Shaders"
      });
      if (!confirmed) return;
      toast("🔥 Limpiando cachés de shaders GPU...");
      const d = await api("/api/gpu/clean-shaders", "POST", {});
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error || "Error limpiando shaders."}`);
      pollTelemetry();
    }
    document.getElementById("btn-clean-shaders-c").addEventListener("click", runCleanAmdShaders);
    document.getElementById("btn-clean-shaders-g").addEventListener("click", runCleanAmdShaders);

    document.getElementById("btn-disk-giants").addEventListener("click", async () => {
      const target = (currentDiskScan && currentDiskScan.current_path) || "C:\\";
      document.getElementById("disks-summary-sub").textContent = `🔥 Buscando Top 30 archivos gigantes (>200 MB) en ${target}...`;
      document.getElementById("disk-entries-tbody").innerHTML = `<tr><td colspan="5" class="text-muted">⏳ Escaneando en paralelo archivos pesados en ${esc(target)}...</td></tr>`;
      const d = await api("/api/disks/giants", "POST", { path: target, min_mb: 200 });
      if (!d.ok) {
        toast(`⚠️ ${d.error || "Error buscando archivos gigantes."}`);
        return;
      }
      const files = d.files || [];
      document.getElementById("disks-summary-sub").textContent = `🔥 Top ${files.length} archivos más pesados en ${target} (pulsa Re-escanear para volver al árbol normal).`;
      const tbody = document.getElementById("disk-entries-tbody");
      if (!files.length) {
        tbody.innerHTML = `<tr><td colspan="5" class="text-muted">No se encontraron archivos mayores a 200 MB en esta ruta.</td></tr>`;
        return;
      }
      const maxB = Math.max(1, files[0].size_bytes);
      lastGiantsFiles = files;
      tbody.innerHTML = files.map(f => {
        const pct = Math.min(100, Math.round((f.size_bytes / maxB) * 100));
        return `
          <tr>
            <td><span class="mono">🔥 <strong>${esc(f.name)}</strong></span><div class="section-sub mono">${esc(f.path)}</div></td>
            <td class="mono text-accent">${fmtSizeMb(f.size_mb)}</td>
            <td><span class="pct-bar-wrap"><span class="bar-track"><span class="bar-fill crimson" data-scale="${pct / 100}"></span></span></span></td>
            <td class="mono text-muted">Archivo Gigante</td>
            <td class="td-right">
              <div class="row-actions-end">
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(f.path)}">📂 Abrir</button>
                ${f.protected ? `<span class="badge badge-dim">🛡 Sistema</span>` : `<button type="button" class="btn btn-danger btn-sm" data-action="disk-delete" data-path="${esc(f.path)}" data-name="${esc(f.name)}">🗑 Eliminar</button>`}
              </div>
            </td>
          </tr>
        `;
      }).join("");
      tbody.querySelectorAll(".bar-fill[data-scale]").forEach(el => {
        el.style.transform = `scaleX(${el.dataset.scale})`;
      });
    });

    document.getElementById("btn-win-health").addEventListener("click", async () => {
      const box = document.getElementById("win-health-text");
      box.textContent = "⏳ Ejecutando DISM /CheckHealth y verificando estado de Windows...";
      toast("🩺 Analizando salud de Windows (DISM)...");
      const d = await api("/api/system/health-check", "POST", { deep: false });
      if (d.ok && d.report) {
        const r = d.report;
        box.textContent = `${r.summary} · ${r.windows_version} · DISM: ${r.dism_status}`;
        toast("✓ Diagnóstico de Windows completado.");
      } else {
        box.textContent = "⚠️ No se pudo completar el diagnóstico DISM.";
      }
    });

    document.getElementById("rng-hud-op").addEventListener("input", e => {
      document.getElementById("lbl-hud-op").textContent = `${e.target.value}%`;
    });
    document.getElementById("rng-hud-op").addEventListener("change", async e => {
      await api("/api/window/opacity", "POST", { opacity: Number(e.target.value) });
    });
    document.getElementById("rng-gpu-t").addEventListener("input", e => {
      document.getElementById("lbl-gpu-t").textContent = `${e.target.value}°C`;
    });
    document.getElementById("rng-c-min").addEventListener("input", e => {
      document.getElementById("lbl-c-min").textContent = `${e.target.value} GB`;
    });
    document.getElementById("chk-hud-ct").addEventListener("change", async e => {
      const d = await api("/api/window/clickthrough", "POST", { enable: e.target.checked });
      if (d.ok) toast(e.target.checked ? "🎯 Click-Through activado (Ctrl+Shift+H para alternar)." : "Click-Through desactivado.");
    });
    document.getElementById("chk-autostart").addEventListener("change", async e => {
      const d = await api("/api/system/autostart", "POST", { enable: e.target.checked });
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
    });
    document.getElementById("btn-test-tg").addEventListener("click", async () => {
      toast("📡 Enviando alerta de prueba a Telegram vía JARVIS...");
      const d = await api("/api/alerts/test", "POST", {});
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
    });

    async function checkAndOfferLeftovers(app) {
      const d = await api("/api/apps/leftovers", "POST", { name: app.name, publisher: app.publisher || "" });
      if (!d.ok || !d.items || d.items.length === 0) return;
      const { confirmed, selected } = await vkConfirm({
        title: `🧹 Restos huérfanos detectados de "${app.name}"`,
        body: "Se encontraron carpetas residuales en AppData / ProgramData. Marca las que quieras eliminar para dejar tu disco limpio:",
        confirmText: "🗑 Borrar Restos Marcados",
        items: d.items
      });
      if (!confirmed || !selected.length) return;
      let freed = 0;
      for (const it of selected) {
        const r = await api("/api/disks/delete", "POST", { path: it.path });
        if (r.ok) freed += Number(r.freed_mb || 0);
      }
      toast(`🧹 Restos eliminados: ${freed.toFixed(1)} MB liberados.`);
      pollTelemetry();
    }

    async function loadGames() {
      document.getElementById("games-summary-sub").textContent = "Escaneando Steam, Epic, Riot, Xbox/Store, GOG, Ubisoft, EA y Battle.net...";
      api("/api/games/sessions").then(sr => {
        const sbox = document.getElementById("game-sessions-box");
        if (sbox && sr.ok && sr.sessions && sr.sessions.length > 0) {
          sbox.innerHTML = sr.sessions.slice(0, 6).map(s => `
            <div class="sub-capsule">
              <span>🎮 <strong>${esc(s.game)}</strong> <span class="mono text-muted">(${esc(s.started_at)} · ${s.duration_min} min)</span></span>
              <span class="badge badge-accent">GPU ${s.max_gpu_c}°C · RAM ${s.max_ram_pct}% · Ping ${Math.round(s.max_ping_ms)} ms</span>
            </div>
          `).join("");
        }
      });
      const d = await api("/api/games");
      if (!d.ok) return;
      allGames = d.games || [];
      const totalGb = (allGames.reduce((acc, g) => acc + (g.size_mb || 0), 0) / 1024).toFixed(1);
      document.getElementById("games-summary-sub").textContent =
        `${allGames.length} juegos detectados (~${totalGb} GB totales) · Lanza con Boost + GPU o mueve entre C: y E: sin reinstalar.`;
      renderGamesTable();
    }

    function renderGamesTable() {
      const tbody = document.getElementById("games-tbody");
      if (!tbody) return;
      const q = ((document.getElementById("games-search") || {}).value || "").toLowerCase();
      const plat = (document.getElementById("games-platform-filter") || {}).value || "all";
      const list = allGames.filter(g => {
        if (q && !(g.name || "").toLowerCase().includes(q) && !(g.install_dir || "").toLowerCase().includes(q)) return false;
        if (plat !== "all") {
          const gp = (g.platform || "").toLowerCase();
          if (plat === "other" && /steam|epic|riot|xbox|store|gog/.test(gp)) return false;
          if (plat !== "other" && !gp.includes(plat)) return false;
        }
        return true;
      });
      if (!list.length) {
        tbody.innerHTML = `<tr><td colspan="5" class="text-muted">${allGames.length ? "Sin juegos que coincidan con el filtro." : "No se detectaron juegos instalados en Steam, Epic o Riot."}</td></tr>`;
        return;
      }
      tbody.innerHTML = list.map(g => {
        const idx = allGames.indexOf(g);
        const moveTarget = g.drive === "C:" ? "E:" : "C:";
        const drvCls = g.drive === "C:" ? "badge-amber" : "badge-emerald";
        return `
          <tr>
            <td><strong>${esc(g.name)}</strong><div class="section-sub mono">${esc(g.install_dir)}</div></td>
            <td><span class="badge badge-accent">${esc(g.platform)}</span></td>
            <td><span class="badge ${drvCls}">${esc(g.drive)}</span></td>
            <td class="mono text-accent">${fmtSizeMb(g.size_mb || 0)}</td>
            <td class="td-right">
              <div class="row-actions-end">
                <button type="button" class="btn btn-emerald btn-sm" data-action="launch-game" data-gidx="${idx}">▶ Jugar + Boost</button>
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(g.install_dir)}">📂</button>
                <button type="button" class="btn btn-amber btn-sm" data-action="move-game" data-gidx="${idx}" data-target="${moveTarget}">🚚 Mover a ${moveTarget}</button>
              </div>
            </td>
          </tr>
        `;
      }).join("");
    }

    document.getElementById("btn-games-reload").addEventListener("click", loadGames);

    document.getElementById("btn-apps-updates").addEventListener("click", async () => {
      const box = document.getElementById("winget-updates-box");
      box.innerHTML = `<div class="diag-banner"><div class="section-sub">⏳ Consultando actualizaciones disponibles vía winget...</div></div>`;
      const d = await api("/api/apps/updates");
      if (!d.ok) {
        box.innerHTML = `<div class="diag-banner"><div class="section-sub">⚠️ ${esc(d.error || "winget no respondió")}</div></div>`;
        return;
      }
      const list = d.updates || [];
      if (!list.length) {
        box.innerHTML = `<div class="diag-banner"><div class="section-sub">✅ Todas tus aplicaciones compatibles con winget están al día.</div></div>`;
        return;
      }
      box.innerHTML = `
        <div class="card card-mb">
          <div class="card-tag">
            <span>⬆️ ${list.length} ACTUALIZACIONES DISPONIBLES (WINGET)</span>
            <button type="button" class="btn btn-emerald btn-sm" data-action="winget-upgrade" data-pkg="--all">⚡ Actualizar Todo</button>
          </div>
          <div class="stack-md">
            ${list.slice(0, 15).map(u => `
              <div class="sub-capsule">
                <span><strong>${esc(u.name)}</strong> <span class="mono text-muted">${esc(u.current_ver)} → ${esc(u.available_ver)}</span></span>
                <button type="button" class="btn btn-primary btn-sm" data-action="winget-upgrade" data-pkg="${esc(u.id)}">⬆️ Actualizar</button>
              </div>
            `).join("")}
          </div>
        </div>
      `;
    });

    document.getElementById("btn-disk-dups").addEventListener("click", async () => {
      const target = (currentDiskScan && currentDiskScan.current_path) || "C:\\";
      document.getElementById("disks-summary-sub").textContent = `🧬 Buscando archivos duplicados (>= 10 MB) en ${target}...`;
      document.getElementById("disk-entries-tbody").innerHTML = `<tr><td colspan="5" class="text-muted">⏳ Calculando firmas rápidas en paralelo en ${esc(target)}...</td></tr>`;
      const d = await api("/api/disks/duplicates", "POST", { path: target, min_mb: 10 });
      if (!d.ok) {
        toast(`⚠️ ${d.error || "Error buscando duplicados."}`);
        return;
      }
      const groups = d.groups || [];
      const totalWaste = groups.reduce((acc, g) => acc + (g.wasted_mb || 0), 0);
      document.getElementById("disks-summary-sub").textContent = `🧬 ${groups.length} grupos duplicados en ${target} · Desperdicio recuperable: ${fmtSizeMb(totalWaste)}.`;
      const tbody = document.getElementById("disk-entries-tbody");
      if (!groups.length) {
        tbody.innerHTML = `<tr><td colspan="5" class="text-muted">✅ No se encontraron archivos duplicados >= 10 MB en esta ruta.</td></tr>`;
        return;
      }
      tbody.innerHTML = groups.flatMap(g =>
        g.files.map((fp, idx) => `
          <tr>
            <td><span class="mono">${idx === 0 ? "🟢 Original" : "🧬 Copia"} · <strong>${esc(fp.split("\\").pop())}</strong></span><div class="section-sub mono">${esc(fp)}</div></td>
            <td class="mono text-accent">${fmtSizeMb(g.size_mb)}</td>
            <td><span class="badge ${idx === 0 ? "badge-emerald" : "badge-amber"}">${idx === 0 ? "Conservar" : "Duplicado"}</span></td>
            <td class="mono text-muted">Ahorro grupo: ${fmtSizeMb(g.wasted_mb)}</td>
            <td class="td-right">
              <div class="row-actions-end">
                <button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(fp)}">📂 Abrir</button>
                <button type="button" class="btn btn-danger btn-sm" data-action="disk-delete" data-path="${esc(fp)}" data-name="${esc(fp.split("\\").pop())}">🗑 Eliminar</button>
              </div>
            </td>
          </tr>
        `)
      ).join("");
    });

    let lastBenchReport = null;

    async function loadTweaks() {
      const d = await api("/api/tweaks");
      if (!d.ok) return;
      renderTweaks(d.tweaks || []);
    }

    function renderTweaks(items) {
      const box = document.getElementById("tweaks-list");
      if (!box) return;
      box.innerHTML = items.map(t => `
        <div class="sub-capsule">
          <div class="flex-1">
            <div><strong>${esc(t.title)}</strong> ${t.needs_reboot ? `<span class="badge badge-amber">Reinicio</span>` : ""}</div>
            <div class="section-sub">${esc(t.description)}</div>
          </div>
          <label class="switch">
            <input type="checkbox" data-action="toggle-tweak" data-tkey="${esc(t.key)}" ${t.enabled ? "checked" : ""} />
            <span class="slider"></span>
          </label>
        </div>
      `).join("");
    }

    async function loadSecurityPorts() {
      const tbody = document.getElementById("sec-ports-tbody");
      if (!tbody) return;
      tbody.innerHTML = `<tr><td colspan="5" class="text-muted">⏳ Escaneando puertos TCP abiertos...</td></tr>`;
      const d = await api("/api/security/ports");
      if (!d.ok) return;
      allSecurityPorts = d.ports || [];
      renderSecurityPorts();
    }

    function renderSecurityPorts() {
      const tbody = document.getElementById("sec-ports-tbody");
      if (!tbody) return;
      const q = ((document.getElementById("sec-ports-search") || {}).value || "").toLowerCase();
      const onlyFlagged = Boolean((document.getElementById("chk-sec-only-flagged") || {}).checked);
      const list = allSecurityPorts.filter(p => {
        if (onlyFlagged && !p.flagged && !p.external_exposed) return false;
        if (q && !String(p.port).includes(q) && !(p.process_name || "").toLowerCase().includes(q) && !(p.address || "").toLowerCase().includes(q)) return false;
        return true;
      });
      if (!list.length) {
        tbody.innerHTML = `<tr><td colspan="5" class="text-muted">${allSecurityPorts.length ? "Sin puertos para este filtro." : "Sin puertos de escucha detectados."}</td></tr>`;
        return;
      }
      tbody.innerHTML = list.map(p => `
        <tr>
          <td class="mono text-accent">:${esc(p.port)}</td>
          <td class="mono text-muted">${esc(p.address)}</td>
          <td><strong>${esc(p.process_name)}</strong> <span class="mono text-muted">#${esc(p.pid)}</span></td>
          <td>${p.flagged ? `<span class="badge badge-crimson">⚠ Expuesto (Revisar)</span>` : (p.external_exposed ? `<span class="badge badge-amber">LAN / Externo</span>` : `<span class="badge badge-emerald">Localhost</span>`)}</td>
          <td class="td-right">
            <div class="row-actions-end">
              ${p.exe_path ? `<button type="button" class="btn btn-sm" data-action="open-path" data-path="${esc(p.exe_path)}">📂</button>` : ""}
              <button type="button" class="btn btn-amber btn-sm" data-action="fw-block" data-pid="${esc(p.pid)}" data-name="${esc(p.process_name)}">🚫 Firewall</button>
              <button type="button" class="btn btn-danger btn-sm" data-action="kill-proc" data-pid="${esc(p.pid)}" data-name="${esc(p.process_name)}">✕ Cerrar</button>
            </div>
          </td>
        </tr>
      `).join("");
    }

    document.getElementById("btn-tweaks-restore").addEventListener("click", async () => {
      const { confirmed } = await vkConfirm({
        title: "♻️ Restaurar Tweaks a Valores de Fábrica",
        body: "Devolverá los 6 ajustes de Windows (Game Bar, HAGS, Mouse, TCPNoDelay y Telemetría) a sus valores originales.",
        confirmText: "♻️ Restaurar Todo"
      });
      if (!confirmed) return;
      const d = await api("/api/tweaks/restore", "POST", {});
      toast(d.ok ? d.message : `⚠️ ${d.error}`);
      if (d.ok && d.tweaks) renderTweaks(d.tweaks);
    });

    document.getElementById("btn-bench-run").addEventListener("click", async () => {
      const box = document.getElementById("bench-results-box");
      box.innerHTML = `<div class="sub-capsule"><span class="text-accent">⏳ Ejecutando Benchmark (CPU 12 hilos + SSD C: + HDD E: + Red LAN Red LAN)...</span></div>`;
      toast("🚀 Corriendo Benchmark rápido...");
      const d = await api("/api/benchmark/run", "POST", {});
      if (!d.ok || !d.report) {
        box.innerHTML = `<div class="sub-capsule"><span class="text-muted">⚠️ Error corriendo benchmark.</span></div>`;
        return;
      }
      lastBenchReport = d.report;
      const r = d.report;
      box.innerHTML = `
        <div class="sub-capsule">
          <span>⚙️ <strong>CPU Multi-Core (${esc(r.threads_used)} hilos)</strong></span>
          <span class="badge badge-accent">${r.cpu_score_pts} pts (${r.cpu_elapsed_ms} ms)</span>
        </div>
        ${(r.disks || []).map(dk => `
          <div class="sub-capsule">
            <span>💾 <strong>${esc(dk.label)}</strong></span>
            <span class="badge badge-emerald">${dk.ok ? `Escritura ${dk.write_mb_s} MB/s · Lectura ${dk.read_mb_s} MB/s` : "No disponible"}</span>
          </div>
        `).join("")}
        <div class="sub-capsule">
          <span>🌐 <strong>Red LAN Servidor Ubuntu (LAN / NAS)</strong></span>
          <span class="badge badge-amber">${r.lan_homelab_mb_s != null ? `${r.lan_homelab_mb_s} MB/s` : "Sin acceso SMB"}</span>
        </div>
      `;
      toast("✅ Benchmark completado.");
    });

    document.getElementById("btn-export-report").addEventListener("click", async () => {
      const cpu = document.getElementById("card-cpu").textContent;
      const ram = document.getElementById("card-ram").textContent;
      const gpu = document.getElementById("card-gpu").textContent;
      const temp = document.getElementById("rx-temp-pill").textContent;
      const benchStr = lastBenchReport
        ? `\nBENCHMARK:\n- CPU Multi-Core: ${lastBenchReport.cpu_score_pts} pts (${lastBenchReport.cpu_elapsed_ms} ms)\n` +
          (lastBenchReport.disks || []).map(x => `- ${x.label}: W ${x.write_mb_s} MB/s | R ${x.read_mb_s} MB/s`).join("\n") +
          `\n- Red LAN Red LAN: ${lastBenchReport.lan_homelab_mb_s ?? "N/D"} MB/s`
        : "\n(Ejecuta Benchmark Rápido para incluir puntajes de CPU/Disco/LAN)";
      const summary = `Valkyrie-PC — Reporte del Sistema\nFecha: ${new Date().toLocaleString()}\n\nTELEMETRÍA EN VIVO:\n- CPU iGPU: ${cpu}\n- RAM DDR4: ${ram}\n- GPU dedicada 8GB: ${gpu} (${temp})\n${benchStr}`;
      const d = await api("/api/benchmark/export", "POST", { summary });
      toast(d.ok ? d.message : `⚠️ ${d.error}`);
    });

    document.getElementById("btn-maint-now").addEventListener("click", async () => {
      toast("🗓️ Ejecutando mantenimiento automático (cachés + respaldo partidas)...");
      const d = await api("/api/maintenance/run", "POST", {});
      toast(d.ok ? d.message : `⚠️ ${d.error}`);
      pollTelemetry();
    });

    document.getElementById("btn-sec-scan").addEventListener("click", loadSecurityPorts);

    ["chk-am-enable", "chk-am-cache", "chk-am-saves"].forEach(id => {
      const el = document.getElementById(id);
      if (el) el.addEventListener("change", () => saveAllSettings());
    });

    document.getElementById("btn-bb-reload").addEventListener("click", loadBlackbox);
    document.getElementById("btn-chat-send").addEventListener("click", () => sendChatMessage());
    document.getElementById("chat-input").addEventListener("keydown", e => { if (e.key === "Enter") sendChatMessage(); });
    document.querySelectorAll("[data-quick-ask]").forEach(b => b.addEventListener("click", () => sendChatMessage(b.dataset.quickAsk)));

    document.getElementById("btn-clean-checked").addEventListener("click", async () => {
      const paths = Array.from(document.querySelectorAll(".sub-clean-chk:checked")).map(c => c.dataset.path);
      if (!paths.length) { toast("Marca al menos una subcarpeta."); return; }
      toast(`🧹 Limpiando ${paths.length} elementos seleccionados...`);
      const d = await api("/api/clean-paths", "POST", { paths });
      if (d.ok) { toast(`🗑 Liberados ${d.freed_mb} MB (${d.cleaned_count} limpiados).`); loadScanTree(); pollTelemetry(); }
      else { toast(`⚠️ ${d.error || "Algunas carpetas están en uso."}`); }
    });

    async function triggerBoost() {
      toast("Ejecutando Gaming Boost...");
      const d = await api("/api/gaming-boost", "POST", {});
      if (d.ok) { toast(`⚡ ${d.message}`); pollTelemetry(); }
    }
    document.getElementById("btn-boost-now").addEventListener("click", triggerBoost);
    document.getElementById("btn-proc-boost").addEventListener("click", triggerBoost);
    document.getElementById("btn-mini-boost").addEventListener("click", triggerBoost);

    document.getElementById("btn-safe-ram").addEventListener("click", async () => {
      toast("🧹 Liberando RAM inactiva y cachés...");
      const d = await api("/api/safe-heal", "POST", {});
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error || "No se pudo liberar RAM."}`);
      pollTelemetry();
    });

    document.getElementById("btn-jarvis-sync").addEventListener("click", async () => {
      toast("Enviando reporte a tu Telegram vía JARVIS...");
      const d = await api("/api/jarvis-push", "POST", {});
      toast(d.message || "Listo.");
    });

    document.getElementById("btn-open-appwiz").addEventListener("click", () => api("/api/open", "POST", { path: "ms-settings:appsfeatures" }));
    document.getElementById("btn-bind-exe").addEventListener("click", async () => {
      const p = document.getElementById("bind-exe-input").value.trim();
      if (!p) return;
      const d = await api("/api/gpu/bind", "POST", { path: p });
      toast(d.ok ? `🎯 ${d.message}` : `⚠️ ${d.error}`);
    });
    document.getElementById("btn-igpu-disable").addEventListener("click", async () => {
      const d = await api("/api/gpu/igpu-toggle", "POST", { enable: false });
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
      pollTelemetry();
    });
    document.getElementById("btn-igpu-enable").addEventListener("click", async () => {
      const d = await api("/api/gpu/igpu-toggle", "POST", { enable: true });
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
      pollTelemetry();
    });

    document.getElementById("proc-pills").addEventListener("click", e => {
      const b = e.target.closest("[data-pfilter]");
      if (!b) return;
      procFilter = b.dataset.pfilter;
      document.querySelectorAll("#proc-pills .pill-tab").forEach(x => x.classList.remove("active"));
      b.classList.add("active");
      renderProcesses();
    });
    document.getElementById("startup-pills").addEventListener("click", e => {
      const b = e.target.closest("[data-sfilter]");
      if (!b) return;
      startupFilter = b.dataset.sfilter;
      document.querySelectorAll("#startup-pills .pill-tab").forEach(x => x.classList.remove("active"));
      b.classList.add("active");
      renderStartups();
    });
    document.getElementById("theme-swatches").addEventListener("click", e => {
      const b = e.target.closest("[data-theme]");
      if (!b) return;
      const th = b.dataset.theme;
      applyThemeVisuals(th, currentSettings ? currentSettings.custom_hex : "#00e5ff");
      if (currentSettings) {
        currentSettings.theme = th;
        saveAllSettings();
      }
    });
    document.getElementById("custom-color-picker").addEventListener("input", e => {
      const hx = e.target.value;
      applyThemeVisuals("custom", hx);
      if (currentSettings) {
        currentSettings.theme = "custom";
        currentSettings.custom_hex = hx;
      }
    });
    document.getElementById("custom-color-picker").addEventListener("change", () => saveAllSettings());
    document.getElementById("rng-poll").addEventListener("input", e => { document.getElementById("lbl-poll").textContent = `${e.target.value} ms`; });
    document.getElementById("rng-cpu-w").addEventListener("input", e => { document.getElementById("lbl-cpu-w").textContent = `${e.target.value}%`; });
    document.getElementById("rng-ram-w").addEventListener("input", e => { document.getElementById("lbl-ram-w").textContent = `${e.target.value}%`; });
    document.getElementById("btn-save-settings").addEventListener("click", saveAllSettings);
    document.getElementById("btn-add-game").addEventListener("click", () => {
      const inp = document.getElementById("new-game-input");
      const val = inp.value.trim().toLowerCase();
      if (!val || !currentSettings) return;
      if (currentSettings.game_boost.watched_executables.includes(val)) {
        toast(`"${val}" ya está en tu lista.`);
        return;
      }
      currentSettings.game_boost.watched_executables.push(val);
      inp.value = "";
      const ai = s.ai || { provider: "auto", api_key: "", endpoint: "http://127.0.0.1:11434", model: "gemini-2.5-flash" };
      const aiProv = document.getElementById("sel-ai-provider");
      if (aiProv) {
        aiProv.value = ai.provider || "auto";
        document.getElementById("inp-ai-key").value = ai.api_key || "";
        document.getElementById("inp-ai-endpoint").value = ai.endpoint || "http://127.0.0.1:11434";
        document.getElementById("inp-ai-model").value = ai.model || "gemini-2.5-flash";
        document.getElementById("inp-update-url").value = s.update_feed_url || "";
      }
      renderGameChips();
      saveAllSettings();
    });

    document.addEventListener("click", async e => {
      const el = e.target.closest("[data-action]");
      if (!el) return;
      const act = el.dataset.action;
      if (act === "open-path") {
        e.stopPropagation();
        const d = await api("/api/open", "POST", { path: el.dataset.path });
        if (!d.ok) toast(`⚠️ ${d.error || "No se pudo abrir la ruta."}`);
      } else if (act === "open-cmd") {
        const d = await api("/api/open", "POST", { path: extractExePath(el.dataset.cmd) });
        if (!d.ok) toast(`⚠️ ${d.error || "No se pudo localizar el ejecutable."}`);
      } else if (act === "kill-proc") {
        const d = await api("/api/process/kill", "POST", { pid: Number(el.dataset.pid) });
        toast(d.ok ? `✕ ${el.dataset.name} cerrado.` : `⚠️ ${d.error}`);
        loadProcesses();
        pollTelemetry();
      } else if (act === "proc-priority") {
        const d = await api("/api/process/priority", "POST", { pid: Number(el.dataset.pid), high: true });
        toast(d.ok ? `⚡ ${el.dataset.name}: ${d.message}` : `⚠️ ${d.error}`);
      } else if (act === "bind-gpu") {
        const d = await api("/api/gpu/bind", "POST", { path: el.dataset.path });
        toast(d.ok ? `🎯 ${el.dataset.name} fijado en GPU.` : `⚠️ ${d.error}`);
        loadProcesses();
      } else if (act === "toggle-tree") {
        const card = document.getElementById(`tcard-${el.dataset.cidx}`);
        if (card) {
          card.classList.toggle("open");
          const ch = card.querySelector(".tree-chevron");
          if (ch) ch.textContent = card.classList.contains("open") ? "▼" : "▶";
        }
      } else if (act === "clean-one") {
        const d = await api("/api/clean-paths", "POST", { paths: [el.dataset.path] });
        if (d.ok) { toast(`🗑 ${el.dataset.name} limpiada (${d.freed_mb} MB).`); loadScanTree(); pollTelemetry(); }
        else { toast(`⚠️ ${d.error || "Carpeta en uso."}`); }
      } else if (act === "toggle-wl") {
        const d = await api("/api/whitelist/toggle", "POST", { path: el.dataset.path });
        if (d.ok) { toast(d.added ? "🛡 Protegida en Lista Blanca." : "Removida de Lista Blanca."); loadScanTree(); }
      } else if (act === "uninstall-app") {
        const app = allApps[Number(el.dataset.aidx)];
        if (!app) return;
        const { confirmed } = await vkConfirm({
          title: `🗑 Desinstalar "${app.name}"`,
          body: `Se iniciará el desinstalador oficial en primer plano.\nUnidad: ${app.drive} · Peso: ${fmtSizeMb(app.size_mb || 0)}`,
          confirmText: "🗑 Desinstalar"
        });
        if (!confirmed) return;
        toast(`🗑 Iniciando desinstalador oficial de ${app.name}...`);
        const d = await api("/api/apps/uninstall", "POST", {
          name: app.name,
          uninstall_cmd: app.uninstall_cmd,
          quiet_uninstall_cmd: app.quiet_uninstall_cmd,
          install_location: app.install_location,
          reg_hive: app.reg_hive,
          reg_subkey: app.reg_subkey,
          force: false
        });
        toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
        if (d.ok && app.reg_hive === "APPX") loadInstalledApps();
        if (d.ok) checkAndOfferLeftovers(app);
      } else if (act === "force-uninstall-app") {
        const app = allApps[Number(el.dataset.aidx)];
        if (!app) return;
        const { confirmed } = await vkConfirm({
          title: `⚡ Desinstalación Forzada de "${app.name}"`,
          body: "Esto cerrará sus procesos activos, ejecutará desinstalación silenciosa, borrará su carpeta de instalación y purgará su entrada del Registro de Windows.\n\nDespués escaneará restos huérfanos en AppData / ProgramData.",
          confirmText: "⚡ Forzar Ahora"
        });
        if (!confirmed) return;
        toast(`⚡ Forzando desinstalación completa de ${app.name}...`);
        const d = await api("/api/apps/uninstall", "POST", {
          name: app.name,
          uninstall_cmd: app.uninstall_cmd,
          quiet_uninstall_cmd: app.quiet_uninstall_cmd,
          install_location: app.install_location,
          reg_hive: app.reg_hive,
          reg_subkey: app.reg_subkey,
          force: true
        });
        toast(d.ok ? d.message : `⚠️ ${d.error}`);
        if (d.ok) {
          loadInstalledApps();
          pollTelemetry();
          await checkAndOfferLeftovers(app);
        }
      } else if (act === "explore-disk") {
        const targetPath = el.dataset.path;
        switchView("disks", true);
        loadDiskDrives(targetPath);
      } else if (act === "disk-cd") {
        document.getElementById("disk-search").value = "";
        scanDiskPath(el.dataset.path);
      } else if (act === "disk-delete") {
        const targetPath = el.dataset.path;
        const targetName = el.dataset.name;
        const { confirmed } = await vkConfirm({
          title: `🗑 Eliminar "${targetName}"`,
          body: `Ruta exacta:\n${targetPath}\n\nEsta acción elimina permanentemente el archivo o carpeta.`,
          confirmText: "🗑 Eliminar Permanentemente"
        });
        if (!confirmed) return;
        toast(`Eliminando ${targetName}...`);
        const d = await api("/api/disks/delete", "POST", { path: targetPath });
        toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
        if (d.ok && currentDiskScan) { scanDiskPath(currentDiskScan.current_path, true); pollTelemetry(); }
      } else if (act === "launch-game") {
        const g = allGames[Number(el.dataset.gidx)];
        if (!g) return;
        toast(`🎮 Lanzando ${g.name} con Gaming Boost + GPU + Mini-HUD...`);
        const d = await api("/api/games/launch", "POST", { launch_uri: g.launch_uri, exe_hint: g.exe_hint });
        toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
      } else if (act === "move-game") {
        const g = allGames[Number(el.dataset.gidx)];
        const target = el.dataset.target;
        if (!g || !target) return;
        let spaceWarn = "";
        const drvList = (lastTelemetry && lastTelemetry.disks) || allDrives || [];
        const tDrv = drvList.find(d => String(d.mount || d.drive || "").toUpperCase().startsWith(target.toUpperCase()));
        if (tDrv && g.size_mb) {
          const freeGb = Number(tDrv.free_gb ?? tDrv.avail_gb ?? 0);
          const gameGb = Number(g.size_mb) / 1024;
          spaceWarn = freeGb < gameGb
            ? `\n\n⚠️ ADVERTENCIA: ${target} solo tiene ${freeGb.toFixed(1)} GB libres y el juego ocupa ${gameGb.toFixed(1)} GB.`
            : `\n\n✅ Espacio libre en ${target}: ${freeGb.toFixed(1)} GB (juego: ${gameGb.toFixed(1)} GB).`;
        }
        const { confirmed } = await vkConfirm({
          title: `🚚 Mover "${g.name}" a ${target}`,
          body: `Se copiará con robocopy multihilo hacia ${target}\\VALKYRIE_MovedGames y se creará un enlace simbólico NTFS (Junction) para que ${g.platform} siga abriéndolo sin reinstalar.${spaceWarn}\n\nAsegúrate de que el juego esté cerrado.`,
          confirmText: `🚚 Mover a ${target}`
        });
        if (!confirmed) return;
        toast(`🚚 Moviendo ${g.name} hacia ${target}... (puede tardar según el peso)`);
        const d = await api("/api/games/move", "POST", { src_dir: g.install_dir, target_drive: target });
        toast(d.ok ? d.message : `⚠️ ${d.error}`);
        if (d.ok) { loadGames(); pollTelemetry(); }
      } else if (act === "fw-block" || act === "fw-unblock") {
        const block = act === "fw-block";
        const d = await api("/api/net/firewall-block", "POST", { pid: Number(el.dataset.pid), name: el.dataset.name, block });
        toast(d.ok ? d.message : `⚠️ ${d.error}`);
      } else if (act === "homelab-backup") {
        const share = document.getElementById("backup-target-share").value || "A:";
        const preset = el.dataset.preset;
        toast(`☁️ Sincronizando respaldo (${preset}) hacia ${share} (LAN / NAS)...`);
        const d = await api("/api/backup/homelab", "POST", { preset, target_drive: share });
        toast(d.ok ? d.message : `⚠️ ${d.error}`);
      } else if (act === "winget-upgrade") {
        const pkg = el.dataset.pkg;
        toast(`⬆️ Actualizando ${pkg === "--all" ? "todas las apps" : pkg} vía winget...`);
        const d = await api("/api/apps/upgrade", "POST", { id: pkg });
        toast(d.ok ? d.message : `⚠️ ${d.error}`);
      } else if (act === "remove-game" && currentSettings) {
        currentSettings.game_boost.watched_executables.splice(Number(el.dataset.gidx), 1);
        const ai = s.ai || { provider: "auto", api_key: "", endpoint: "http://127.0.0.1:11434", model: "gemini-2.5-flash" };
      const aiProv = document.getElementById("sel-ai-provider");
      if (aiProv) {
        aiProv.value = ai.provider || "auto";
        document.getElementById("inp-ai-key").value = ai.api_key || "";
        document.getElementById("inp-ai-endpoint").value = ai.endpoint || "http://127.0.0.1:11434";
        document.getElementById("inp-ai-model").value = ai.model || "gemini-2.5-flash";
        document.getElementById("inp-update-url").value = s.update_feed_url || "";
      }
      renderGameChips();
        saveAllSettings();
      }
    });

    document.addEventListener("change", async e => {
      const tw = e.target.closest("input[data-action='toggle-tweak']");
      if (tw) {
        const d = await api("/api/tweaks/set", "POST", { key: tw.dataset.tkey, enable: tw.checked });
        toast(d.ok ? `⚡ ${d.message}` : `⚠️ ${d.error}`);
        if (d.ok && d.tweaks) renderTweaks(d.tweaks);
        return;
      }
      const chk = e.target.closest("input[data-action='toggle-startup']");
      if (!chk) return;
      const item = allStartups[Number(chk.dataset.idx)];
      if (!item) return;
      if (item.requires_admin) toast(`Solicitando permiso Administrador para ${item.name}...`);
      const d = await api("/api/startups/toggle", "POST", { item, enable: chk.checked });
      toast(d.ok ? `✓ ${d.message}` : `⚠️ ${d.error}`);
      loadStartups(includeDeepStartups);
    });

    // =========================================================================
    // FASE A: SURFACE THEMES, MULTI-IDIOMA (ES/EN/PT), CTRL+K, ONBOARDING, D&D
    // =========================================================================
    const I18N = {
      es: {
        telemetry: "Telemetría & Térmica", processes: "Procesos & Cierre", startups: "Arranque Total (Admin)",
        network: "Red & Ping Gaming", cleaner: "Limpieza por Carpeta", apps: "Programas y Desinstalar",
        disks: "Discos y Carpetas", blackbox: "Caja Negra Forense", chat: "Asistente IA Valkyrie",
        customize: "GPU, Temas & Perfiles", games: "Juegos (Todos los Launchers)", lab: "Tweaks, Bench & Seguridad",
        deep: "Limpieza Profunda & Reparación", shield: "Red, Privacidad & Seguridad", tools: "Móvil LAN, PATH & BSOD"
      },
      en: {
        telemetry: "Telemetry & Thermals", processes: "Processes & Kill", startups: "Startup Manager (Admin)",
        network: "Network & Gaming Ping", cleaner: "Folder Cache Cleaner", apps: "Apps & Uninstaller",
        disks: "Drives & Storage Explorer", blackbox: "Forensic Blackbox", chat: "Valkyrie AI Assistant",
        customize: "GPU, Themes & Settings", games: "Games (All Launchers)", lab: "Tweaks, Bench & Security",
        deep: "Deep Clean & Repair", shield: "Network, Privacy & Security", tools: "Mobile LAN, PATH & BSOD"
      },
      pt: {
        telemetry: "Telemetria & Térmica", processes: "Processos & Fechar", startups: "Inicialização (Admin)",
        network: "Rede & Ping Gaming", cleaner: "Limpeza por Pasta", apps: "Programas & Desinstalar",
        disks: "Discos e Pastas", blackbox: "Caixa Preta Forense", chat: "Assistente IA Valkyrie",
        customize: "GPU, Temas & Perfis", games: "Jogos (Todos os Launchers)", lab: "Tweaks, Bench & Segurança",
        deep: "Limpeza Profunda & Reparo", shield: "Rede, Privacidade & Segurança", tools: "Celular LAN, PATH & BSOD"
      }
    };

    const btnSaveAiUpd = document.getElementById("btn-save-ai-upd");
    if (btnSaveAiUpd) btnSaveAiUpd.addEventListener("click", () => saveAllSettings());
    const btnOpenSettings = document.getElementById("btn-open-settings");
    if (btnOpenSettings) btnOpenSettings.addEventListener("click", () => switchView("customize"));

    // =========================================================================
    // MOTOR I18N COMPLETO ES / EN / PT (TODAS LAS 15 VISTAS, SUBMENÚS Y BOTONES)
    // =========================================================================
    const I18N_PHRASES = {
      en: {
        "MÓDULOS DE INGENIERÍA": "ENGINEERING MODULES",
        "⚡ Gaming Boost Ahora": "⚡ Gaming Boost Now",
        "🧹 Liberar RAM Inactiva": "🧹 Free Idle RAM",
        "📡 Enviar Parte a Telegram": "📡 Send Telegram Report",
        "Centro de Telemetría, Térmica y Salud SMART": "Telemetry, Thermals & SMART Health Center",
        "Monitor Universal de Hardware · CPU, GPU (AMD/NVIDIA/Intel), RAM, Discos y Red": "Universal Hardware Monitor · CPU, GPU (AMD/NVIDIA/Intel), RAM, Drives & Network",
        "Gestor Interactivo de Procesos y Afinidad GPU": "Interactive Process Manager & GPU Affinity",
        "Cierra procesos al instante, abre su ubicación o fíjalos en tu GPU dedicada.": "Kill processes instantly, open file location, or bind to dedicated GPU.",
        "Control Total de Inicio, Tareas y Servicios (Admin)": "Full Startup, Tasks & Services Manager (Admin)",
        "Detén o activa cualquier arranque de Usuario, Sistema (HKLM/WOW64), ProgramData, Tareas o Servicios.": "Disable or enable any User, System (HKLM/WOW64), ProgramData, Task or Service startup item.",
        "Radar de Ping, Jitter Gaming y Apps Conectadas": "Gaming Ping Radar, Jitter & Connected Apps",
        "Distingue en segundos si un tirón en partida viene de tu PC o de congestión en tu Router / Internet.": "Detect in seconds if in-game stutter comes from your PC or Router / Internet congestion.",
        "Limpieza Granular Carpeta por Carpeta + Lista Blanca": "Granular Folder-by-Folder Cleaner + Whitelist",
        "Despliega cada caché para abrir, proteger o borrar subcarpetas individuales en paralelo con Rust.": "Expand each cache to open, protect, or delete individual subfolders in parallel with Rust.",
        "Aplicaciones Instaladas y Desinstalador Oficial": "Installed Applications & Official Uninstaller",
        "Explorador de Discos y Carpetas (Todos los Discos)": "Drive & Folder Explorer (All Drives)",
        "Caja Negra Forense (Últimos 5 Minutos + Visor 24h)": "Forensic Blackbox (Last 5 Minutes + 24h Event Viewer)",
        "Registra automáticamente picos de CPU, RAM, GPU, calor y lagazos de red junto con errores críticos de Windows.": "Automatically logs CPU, RAM, GPU, heat, and network lag spikes along with Windows critical errors.",
        "Chat Directo con JARVIS IA × VALKYRIE": "Direct AI Chat × VALKYRIE",
        "Dual GPU, Personalización Visual y Perfiles Automáticos": "Dual GPU, Visual Customization & Auto Profiles",
        "Controla la integrada de tu iGPU, cambia colores en vivo y configura Auto-Game Boost.": "Control integrated GPU, customize live themes, and configure Auto-Game Boost.",
        "Biblioteca Universal de Juegos y Mover C: ↔ E:": "Universal Game Library & Move Between Drives",
        "Laboratorio Valkyrie-PC: Tweaks Gaming, Benchmark y Seguridad": "Valkyrie-PC Lab: Gaming Tweaks, Benchmark & Security",
        "Optimiza Windows 10/11 de forma 100% reversible, mide velocidad real de CPU/Discos/LAN y audita puertos abiertos.": "Optimize Windows 10/11 100% reversibly, benchmark CPU/Drives/LAN, and audit open ports.",
        "Limpieza Profunda, Discos y Reparación de Windows": "Deep Clean, Drives & Windows Repair",
        "Navegadores, bloatware, mapa visual de disco, carpetas vacías, backups universales, Windows Update y registro huérfano — todo con confirmación y respaldo.": "Browsers, bloatware, visual disk treemap, empty folders, universal backups, Windows Update & orphan registry — all with confirmation and backup.",
        "Red, Privacidad y Seguridad Avanzada": "Network, Privacy & Advanced Security",
        "Speedtest integrado, tráfico por app, monitor de cámara/micrófono, escudo de privacidad reversible, SHA-256 + VirusTotal, editor Hosts y auditor USB.": "Built-in speedtest, per-app traffic, camera/mic monitor, reversible privacy shield, SHA-256 + VirusTotal, Hosts editor & USB auditor.",
        "Productividad, Control Móvil LAN y Diagnóstico BSOD": "Productivity, Mobile LAN Control & BSOD Diagnostics",
        "Controla tu PC desde el teléfono en tu WiFi con PIN, edita las variables PATH visualmente y analiza pantallazos azules (Minidumps).": "Control your PC from your phone on WiFi with a PIN, edit PATH variables visually, and analyze Blue Screens (Minidumps).",
        "⏸ Pausar Gráficas": "⏸ Pause Charts",
        "👁 Tarjetas": "👁 Cards",
        "⚖️ Equilibrado": "⚖️ Balanced",
        "⚡ Alto Rend.": "⚡ High Perf.",
        "🔥 Máximo": "🔥 Ultimate",
        "🤫 Silencio": "🤫 Silent",
        "🎬 Creador": "🎬 Creator",
        "📡 Stream": "📡 Stream",
        "🔄 Actualizar": "🔄 Refresh",
        "🔄 Recargar": "🔄 Reload",
        "🔄 Re-escanear": "🔄 Re-scan",
        "🔍 Re-escanear": "🔍 Re-scan",
        "🔄 Re-Escanear Apps": "🔄 Re-Scan Apps",
        "🔄 Re-Escanear Juegos": "🔄 Re-Scan Games",
        "🔍 Re-Escanear Hilos Rust": "🔍 Re-Scan Rust Threads",
        "🔄 Revisar": "🔄 Check",
        "🔍 Analizar": "🔍 Analyze",
        "🔍 Detectar": "🔍 Detect",
        "🔍 Buscar huérfanos": "🔍 Find Orphans",
        "🔍 Escanear Puertos Ahora": "🔍 Scan Ports Now",
        "🔄 Escanear Periféricos": "🔄 Scan Peripherals",
        "🔄 Recargar PATH": "🔄 Reload PATH",
        "🔄 Buscar Actualización": "🔄 Check Updates",
        "🔄 Actualizar Caja Negra": "🔄 Refresh Blackbox",
        "🌐 Reparar Red / Flush DNS": "🌐 Repair Network / Flush DNS",
        "🔥 Limpiar Shaders GPU (AMD/NV/Intel)": "🔥 Clean GPU Shaders (AMD/NV/Intel)",
        "🩺 Diagnóstico Salud Windows (DISM)": "🩺 Windows Health Check (DISM)",
        "🩺 Auditar ahora": "🩺 Audit Now",
        "🧹 Limpiar seleccionados": "🧹 Clean Selected",
        "🗑️ Limpiar Marcadas": "🗑️ Clean Checked",
        "🗑 Limpiar seleccionados": "🗑 Clean Selected",
        "🗑 Quitar seleccionadas": "🗑 Remove Selected",
        "🗑 Eliminar seleccionados": "🗑 Delete Selected",
        "🧱 Visualizar": "🧱 Visualize",
        "💾 Ejecutar Backup": "💾 Run Backup",
        "💾 Guardar Preferencias": "💾 Save Preferences",
        "💾 Guardar IA & Updater": "💾 Save AI & Updater",
        "🛠️ Reparar Ahora": "🛠️ Repair Now",
        "🚀 Medir Velocidad": "🚀 Run Speedtest",
        "🚀 Benchmark Rápido": "🚀 Quick Benchmark",
        "📄 Exportar HTML": "📄 Export HTML",
        "♻️ Restaurar Fábrica": "♻️ Restore Defaults",
        "▶ Ejecutar Mantenimiento Ahora": "▶ Run Maintenance Now",
        "🧹 Limpiar Portapapeles": "🧹 Clear Clipboard",
        "🧬 Calcular": "🧬 Compute",
        "➕ Añadir": "➕ Add",
        "➕ Añadir al PATH": "➕ Add to PATH",
        "▶ Activar LAN": "▶ Start LAN",
        "⏹ Detener": "⏹ Stop",
        "🧭 Asistente Inicial": "🧭 Setup Wizard",
        "⬆️ Actualizaciones (winget)": "⬆️ Updates (winget)",
        "⚙️ Desinstalador Windows": "⚙️ Windows Uninstaller",
        "🔥 Top 30 Gigantes": "🔥 Top 30 Largest",
        "🧬 Duplicados": "🧬 Duplicates",
        "Enviar →": "Send →",
        "Confirmar": "Confirm",
        "Cancelar": "Cancel",
        "Cerrar": "Close",
        "APLICACIÓN": "APPLICATION",
        "APLICACIÓN / JUEGO": "APPLICATION / GAME",
        "PROCESO (PID)": "PROCESS (PID)",
        "ACCIÓN": "ACTION",
        "ACCIONES": "ACTIONS",
        "ESTADO": "STATUS",
        "DISPOSITIVO": "DEVICE",
        "CLASE": "CLASS",
        "FABRICANTE": "MANUFACTURER",
        "PUERTO": "PORT",
        "DIRECCIÓN": "ADDRESS",
        "CARPETA / ARCHIVO": "FOLDER / FILE",
        "PESO REAL": "ACTUAL SIZE",
        "PESO / TAMAÑO": "SIZE",
        "PROGRAMA / SERVICIO": "PROGRAM / SERVICE",
        "ORIGEN": "SOURCE",
        "RUTA / COMANDO": "PATH / COMMAND",
        "JUEGO": "GAME",
        "PLATAFORMA": "PLATFORM",
        "UNIDAD": "DRIVE",
        "DISCO": "DISK",
        "🌐 CACHÉ DE NAVEGADORES": "🌐 BROWSER CACHE",
        "🗑️ BLOATWARE DE WINDOWS": "🗑️ WINDOWS BLOATWARE",
        "🧱 MAPA VISUAL DE DISCO (TREEMAP)": "🧱 VISUAL DISK MAP (TREEMAP)",
        "📁 CARPETAS VACÍAS & ACCESOS ROTOS": "📁 EMPTY FOLDERS & BROKEN SHORTCUTS",
        "💾 BACKUP UNIVERSAL (LOCAL · USB · RED)": "💾 UNIVERSAL BACKUP (LOCAL · USB · LAN)",
        "🛠️ REPARAR WINDOWS UPDATE & STORE": "🛠️ REPAIR WINDOWS UPDATE & STORE",
        "🗝️ REGISTRO: PROGRAMAS FANTASMA": "🗝️ REGISTRY: GHOST PROGRAMS",
        "🚀 SPEEDTEST INTEGRADO": "🚀 BUILT-IN SPEEDTEST",
        "📶 TRÁFICO & CONEXIONES POR APP": "📶 PER-APP TRAFFIC & CONNECTIONS",
        "📷 CÁMARA, MICRÓFONO & PORTAPAPELES": "📷 CAMERA, MIC & CLIPBOARD",
        "🛡️ ESCUDO DE PRIVACIDAD WINDOWS": "🛡️ WINDOWS PRIVACY SHIELD",
        "🧬 VERIFICADOR SHA-256 & VIRUSTOTAL": "🧬 SHA-256 HASH & VIRUSTOTAL",
        "🌐 EDITOR VISUAL ARCHIVO HOSTS": "🌐 VISUAL HOSTS FILE EDITOR",
        "🔌 AUDITOR DE USB Y PERIFÉRICOS (PNP)": "🔌 USB & PERIPHERALS AUDITOR (PNP)",
        "📱 CONTROL MÓVIL LAN WEB (CON PIN)": "📱 MOBILE LAN WEB CONTROL (WITH PIN)",
        "💥 ANALIZADOR DE PANTALLAZOS AZULES (BSOD)": "💥 BLUE SCREEN (BSOD) ANALYZER",
        "🛤️ EDITOR VISUAL DE VARIABLES PATH (USUARIO Y SISTEMA)": "🛤️ VISUAL PATH EDITOR (USER & SYSTEM)",
        "🤖 ASISTENTE IA UNIVERSAL & AUTO-UPDATER": "🤖 UNIVERSAL AI ASSISTANT & AUTO-UPDATER",
        "⚙️ Configuración": "⚙️ Settings",
        "🧩 AUDITOR DE DRIVERS & REPARACIÓN 1-CLIC (v9.0)": "🧩 DRIVER AUDITOR & 1-CLICK REPAIR (v9.0)",
        "🔍 Auditar Drivers": "🔍 Audit Drivers",
        "🛠️ Reparación Completa 1-Clic": "🛠️ 1-Click Full Repair",
        "⚡ BENCHMARK DNS & CAMBIO RÁPIDO 1-CLIC (v9.1)": "⚡ DNS BENCHMARK & 1-CLICK SWITCHER (v9.1)",
        "📡 Medir Latencia DNS": "📡 Benchmark DNS Latency",
        "♻️ Restaurar Auto (DHCP)": "♻️ Reset Auto (DHCP)",
        "🖥️ FICHA TÉCNICA UNIVERSAL DE HARDWARE (v9.1)": "🖥️ UNIVERSAL HARDWARE SPEC SHEET (v9.1)",
        "🔄 Cargar Ficha": "🔄 Load Specs",
        "📋 Copiar Ficha": "📋 Copy Spec Sheet",
        "🛡️ PUNTOS DE RESTAURACIÓN DE WINDOWS": "🛡️ WINDOWS RESTORE POINTS",
        "🔄 Listar": "🔄 List",
        "➕ Crear Punto": "➕ Create Point",
        "🔋 GESTOR DE ENERGÍA, HIBERNACIÓN Y RENDIMIENTO": "🔋 POWER, HIBERNATION & PERFORMANCE MANAGER",
        "🔄 Consultar": "🔄 Check Status",
        "⚡ BENCHMARK DNS & CAMBIO RÁPIDO 1-CLIC (v10.0)": "⚡ DNS BENCHMARK & 1-CLICK SWITCHER (v10.0)",
        "🧩 AUDITOR DE DRIVERS & REPARACIÓN 1-CLIC (v10.0)": "🧩 DRIVER AUDITOR & 1-CLICK REPAIR (v10.0)",
        "⚡ Aplicar DNS Custom": "⚡ Apply Custom DNS",
        "☑ Seleccionar todo seguro": "☑ Select All Safe",
        "⬇ Exportar CSV": "⬇ Export CSV",
        "⬇ Respaldo JSON": "⬇ Backup JSON",
        "⬇ Reporte Forense JSON": "⬇ Forensic JSON",
        "⬇ Exportar Auditoría JSON": "⬇ Export Audit JSON",
        "⬇ Exportar Config JSON": "⬇ Export Config JSON",
        "⬆ Importar Config JSON": "⬆ Import Config JSON",
        "🧪 Probar conexión IA": "🧪 Test AI Connection",
        "🗑 Limpiar historial": "🗑 Clear History",
        "🧹 Liberar RAM": "🧹 Free RAM",
        "📈 Ventana: 2m": "📈 Window: 2m",
        "📈 Ventana: 10m": "📈 Window: 10m",
        "⬇ JSON": "⬇ JSON",
        "⬇ CSV": "⬇ CSV",
        "Solo antiguos (>18m)": "Outdated only (>18m)",
        "Incluir sfc /scannow": "Include sfc /scannow",
        "Solo externos / marcados": "External / flagged only",
        "Solo con error": "Errors only",
        "Solo rotas / duplicadas": "Broken / duplicates only",
        "Buscar proceso o ruta .exe...": "Search process or .exe path...",
        "Filtrar aplicación conectada o servidor remoto...": "Filter connected app or remote server...",
        "DNS Custom IPv4 (ej: 1.1.1.1 o 192.168.1.1)": "Custom IPv4 DNS (e.g. 1.1.1.1 or 192.168.1.1)",
        "Buscar juego por nombre o ruta...": "Search game by name or path...",
        "Filtrar puerto, proceso o dirección...": "Filter port, process or address...",
        "Filtrar evento, proveedor o código...": "Filter event, provider or code...",
        "Filtrar entradas de hosts por dominio o IP...": "Filter hosts entries by domain or IP...",
        "Filtrar dispositivo, clase o fabricante...": "Filter device, class or manufacturer...",
        "PIN (6 dígitos)": "PIN (6 digits)",
        "🧭 Asistente Inicial — Valkyrie-PC Universal": "🧭 Initial Setup Wizard — Valkyrie-PC Universal",
        "🌐 Idioma / Language": "🌐 Language",
        "🎨 Superficie Visual": "🎨 Visual Surface",
        "⚡ Perfil Inicial Recomendado": "⚡ Recommended Initial Profile",
        "🌌 Obsidian": "🌌 Obsidian",
        "🖤 AMOLED": "🖤 AMOLED",
        "☀️ Modo Claro": "☀️ Light Mode",
        "🎮 Perfil Gaming": "🎮 Gaming Profile",
        "💼 Trabajo / Estudio": "💼 Work / Study",
        "🔋 Ahorro / Silencioso": "🔋 Quiet / Power Saver"
      },
      pt: {
        "MÓDULOS DE INGENIERÍA": "MÓDULOS DE ENGENHARIA",
        "⚡ Gaming Boost Ahora": "⚡ Gaming Boost Agora",
        "🧹 Liberar RAM Inactiva": "🧹 Liberar RAM Inativa",
        "📡 Enviar Parte a Telegram": "📡 Enviar Relatório Telegram",
        "Centro de Telemetría, Térmica y Salud SMART": "Centro de Telemetria, Térmica e Saúde SMART",
        "Monitor Universal de Hardware · CPU, GPU (AMD/NVIDIA/Intel), RAM, Discos y Red": "Monitor Universal de Hardware · CPU, GPU (AMD/NVIDIA/Intel), RAM, Discos e Rede",
        "Gestor Interactivo de Procesos y Afinidad GPU": "Gerenciador Interativo de Processos e Afinidade GPU",
        "Cierra procesos al instante, abre su ubicación o fíjalos en tu GPU dedicada.": "Encerre processos na hora, abra o local ou fixe na GPU dedicada.",
        "Control Total de Inicio, Tareas y Servicios (Admin)": "Controle Total de Inicialização, Tarefas e Serviços (Admin)",
        "Detén o activa cualquier arranque de Usuario, Sistema (HKLM/WOW64), ProgramData, Tareas o Servicios.": "Desative ou ative qualquer item de inicialização de Usuário, Sistema, Tarefas ou Serviços.",
        "Radar de Ping, Jitter Gaming y Apps Conectadas": "Radar de Ping, Jitter Gaming e Apps Conectados",
        "Distingue en segundos si un tirón en partida viene de tu PC o de congestión en tu Router / Internet.": "Descubra em segundos se o travamento vem do seu PC ou do Roteador / Internet.",
        "Limpieza Granular Carpeta por Carpeta + Lista Blanca": "Limpeza Granular Pasta por Pasta + Lista Branca",
        "Despliega cada caché para abrir, proteger o borrar subcarpetas individuales en paralelo con Rust.": "Expanda cada cache para abrir, proteger ou apagar subpastas em paralelo com Rust.",
        "Aplicaciones Instaladas y Desinstalador Oficial": "Aplicativos Instalados e Desinstalador Oficial",
        "Explorador de Discos y Carpetas (Todos los Discos)": "Explorador de Discos e Pastas (Todos os Discos)",
        "Caja Negra Forense (Últimos 5 Minutos + Visor 24h)": "Caixa Preta Forense (Últimos 5 Minutos + Visor 24h)",
        "Registra automáticamente picos de CPU, RAM, GPU, calor y lagazos de red junto con errores críticos de Windows.": "Registra automaticamente picos de CPU, RAM, GPU, calor e lag de rede com erros críticos do Windows.",
        "Chat Directo con JARVIS IA × VALKYRIE": "Chat IA Direto × VALKYRIE",
        "Dual GPU, Personalización Visual y Perfiles Automáticos": "Dual GPU, Personalização Visual e Perfis Automáticos",
        "Controla la integrada de tu iGPU, cambia colores en vivo y configura Auto-Game Boost.": "Controle a GPU integrada, mude cores ao vivo e configure o Auto-Game Boost.",
        "Biblioteca Universal de Juegos y Mover C: ↔ E:": "Biblioteca Universal de Jogos e Mover entre Discos",
        "Laboratorio Valkyrie-PC: Tweaks Gaming, Benchmark y Seguridad": "Laboratório Valkyrie-PC: Tweaks Gaming, Benchmark e Segurança",
        "Optimiza Windows 10/11 de forma 100% reversible, mide velocidad real de CPU/Discos/LAN y audita puertos abiertos.": "Otimize o Windows 10/11 de forma 100% reversível, faça benchmark e audite portas abertas.",
        "Limpieza Profunda, Discos y Reparación de Windows": "Limpeza Profunda, Discos e Reparo do Windows",
        "Navegadores, bloatware, mapa visual de disco, carpetas vacías, backups universales, Windows Update y registro huérfano — todo con confirmación y respaldo.": "Navegadores, bloatware, treemap visual, pastas vazias, backups universais, Windows Update e registro órfão — tudo com confirmação e backup.",
        "Red, Privacidad y Seguridad Avanzada": "Rede, Privacidade e Segurança Avançada",
        "Speedtest integrado, tráfico por app, monitor de cámara/micrófono, escudo de privacidad reversible, SHA-256 + VirusTotal, editor Hosts y auditor USB.": "Speedtest integrado, tráfego por app, monitor de câmera/microfone, escudo de privacidade reversível, SHA-256 + VirusTotal, editor Hosts e auditor USB.",
        "Productividad, Control Móvil LAN y Diagnóstico BSOD": "Produtividade, Controle Celular LAN e Diagnóstico BSOD",
        "Controla tu PC desde el teléfono en tu WiFi con PIN, edita las variables PATH visualmente y analiza pantallazos azules (Minidumps).": "Controle seu PC pelo celular no WiFi com PIN, edite o PATH visualmente e analise telas azuis (Minidumps).",
        "⏸ Pausar Gráficas": "⏸ Pausar Gráficos",
        "👁 Tarjetas": "👁 Cartões",
        "⚖️ Equilibrado": "⚖️ Equilibrado",
        "⚡ Alto Rend.": "⚡ Alto Desemp.",
        "🔥 Máximo": "🔥 Máximo",
        "🤫 Silencio": "🤫 Silêncio",
        "🎬 Creador": "🎬 Criador",
        "📡 Stream": "📡 Stream",
        "🔄 Actualizar": "🔄 Atualizar",
        "🔄 Recargar": "🔄 Recarregar",
        "🔄 Re-escanear": "🔄 Re-escanear",
        "🔍 Re-escanear": "🔍 Re-escanear",
        "🔄 Re-Escanear Apps": "🔄 Re-Escanear Apps",
        "🔄 Re-Escanear Juegos": "🔄 Re-Escanear Jogos",
        "🔍 Re-Escanear Hilos Rust": "🔍 Re-Escanear Threads Rust",
        "🔄 Revisar": "🔄 Verificar",
        "🔍 Analizar": "🔍 Analisar",
        "🔍 Detectar": "🔍 Detectar",
        "🔍 Buscar huérfanos": "🔍 Buscar Órfãos",
        "🔍 Escanear Puertos Ahora": "🔍 Escanear Portas Agora",
        "🔄 Escanear Periféricos": "🔄 Escanear Periféricos",
        "🔄 Recargar PATH": "🔄 Recarregar PATH",
        "🔄 Buscar Actualización": "🔄 Buscar Atualização",
        "🔄 Actualizar Caja Negra": "🔄 Atualizar Caixa Preta",
        "🌐 Reparar Red / Flush DNS": "🌐 Reparar Rede / Flush DNS",
        "🔥 Limpiar Shaders GPU (AMD/NV/Intel)": "🔥 Limpar Shaders GPU (AMD/NV/Intel)",
        "🩺 Diagnóstico Salud Windows (DISM)": "🩺 Diagnóstico Saúde Windows (DISM)",
        "🩺 Auditar ahora": "🩺 Auditar Agora",
        "🧹 Limpiar seleccionados": "🧹 Limpar Selecionados",
        "🗑️ Limpiar Marcadas": "🗑️ Limpar Marcadas",
        "🗑 Limpiar seleccionados": "🗑 Limpar Selecionados",
        "🗑 Quitar seleccionadas": "🗑 Remover Selecionadas",
        "🗑 Eliminar seleccionados": "🗑 Excluir Selecionados",
        "🧱 Visualizar": "🧱 Visualizar",
        "💾 Ejecutar Backup": "💾 Executar Backup",
        "💾 Guardar Preferencias": "💾 Salvar Preferências",
        "💾 Guardar IA & Updater": "💾 Salvar IA & Updater",
        "🛠️ Reparar Ahora": "🛠️ Reparar Agora",
        "🚀 Medir Velocidad": "🚀 Medir Velocidade",
        "🚀 Benchmark Rápido": "🚀 Benchmark Rápido",
        "📄 Exportar HTML": "📄 Exportar HTML",
        "♻️ Restaurar Fábrica": "♻️ Restaurar Padrão",
        "▶ Ejecutar Mantenimiento Ahora": "▶ Executar Manutenção Agora",
        "🧹 Limpiar Portapapeles": "🧹 Limpar Área de Transf.",
        "🧬 Calcular": "🧬 Calcular",
        "➕ Añadir": "➕ Adicionar",
        "➕ Añadir al PATH": "➕ Adicionar ao PATH",
        "▶ Activar LAN": "▶ Ativar LAN",
        "⏹ Detener": "⏹ Parar",
        "🧭 Asistente Inicial": "🧭 Assistente Inicial",
        "⬆️ Actualizaciones (winget)": "⬆️ Atualizações (winget)",
        "⚙️ Desinstalador Windows": "⚙️ Desinstalador Windows",
        "🔥 Top 30 Gigantes": "🔥 Top 30 Maiores",
        "🧬 Duplicados": "🧬 Duplicados",
        "Enviar →": "Enviar →",
        "Confirmar": "Confirmar",
        "Cancelar": "Cancelar",
        "Cerrar": "Fechar",
        "APLICACIÓN": "APLICATIVO",
        "APLICACIÓN / JUEGO": "APLICATIVO / JOGO",
        "PROCESO (PID)": "PROCESSO (PID)",
        "ACCIÓN": "AÇÃO",
        "ACCIONES": "AÇÕES",
        "ESTADO": "STATUS",
        "DISPOSITIVO": "DISPOSITIVO",
        "CLASE": "CLASSE",
        "FABRICANTE": "FABRICANTE",
        "PUERTO": "PORTA",
        "DIRECCIÓN": "ENDEREÇO",
        "CARPETA / ARCHIVO": "PASTA / ARQUIVO",
        "PESO REAL": "TAMANHO REAL",
        "PESO / TAMAÑO": "TAMANHO",
        "PROGRAMA / SERVICIO": "PROGRAMA / SERVIÇO",
        "ORIGEN": "ORIGEM",
        "RUTA / COMANDO": "CAMINHO / COMANDO",
        "JUEGO": "JOGO",
        "PLATAFORMA": "PLATAFORMA",
        "UNIDAD": "UNIDADE",
        "DISCO": "DISCO",
        "🌐 CACHÉ DE NAVEGADORES": "🌐 CACHE DE NAVEGADORES",
        "🗑️ BLOATWARE DE WINDOWS": "🗑️ BLOATWARE DO WINDOWS",
        "🧱 MAPA VISUAL DE DISCO (TREEMAP)": "🧱 MAPA VISUAL DE DISCO (TREEMAP)",
        "📁 CARPETAS VACÍAS & ACCESOS ROTOS": "📁 PASTAS VAZIAS & ATALHOS QUEBRADOS",
        "💾 BACKUP UNIVERSAL (LOCAL · USB · RED)": "💾 BACKUP UNIVERSAL (LOCAL · USB · REDE)",
        "🛠️ REPARAR WINDOWS UPDATE & STORE": "🛠️ REPARAR WINDOWS UPDATE & STORE",
        "🗝️ REGISTRO: PROGRAMAS FANTASMA": "🗝️ REGISTRO: PROGRAMAS FANTASMA",
        "🚀 SPEEDTEST INTEGRADO": "🚀 SPEEDTEST INTEGRADO",
        "📶 TRÁFICO & CONEXIONES POR APP": "📶 TRÁFEGO & CONEXÕES POR APP",
        "📷 CÁMARA, MICRÓFONO & PORTAPAPELES": "📷 CÂMERA, MICROFONE & TRANSFERÊNCIA",
        "🛡️ ESCUDO DE PRIVACIDAD WINDOWS": "🛡️ ESCUDO DE PRIVACIDADE WINDOWS",
        "🧬 VERIFICADOR SHA-256 & VIRUSTOTAL": "🧬 VERIFICADOR SHA-256 & VIRUSTOTAL",
        "🌐 EDITOR VISUAL ARCHIVO HOSTS": "🌐 EDITOR VISUAL DO ARQUIVO HOSTS",
        "🔌 AUDITOR DE USB Y PERIFÉRICOS (PNP)": "🔌 AUDITOR DE USB E PERIFÉRICOS (PNP)",
        "📱 CONTROL MÓVIL LAN WEB (CON PIN)": "📱 CONTROLE CELULAR LAN WEB (COM PIN)",
        "💥 ANALIZADOR DE PANTALLAZOS AZULES (BSOD)": "💥 ANALISADOR DE TELAS AZUIS (BSOD)",
        "🛤️ EDITOR VISUAL DE VARIABLES PATH (USUARIO Y SISTEMA)": "🛤️ EDITOR VISUAL DE VARIÁVEIS PATH (USUÁRIO E SISTEMA)",
        "🤖 ASISTENTE IA UNIVERSAL & AUTO-UPDATER": "🤖 ASSISTENTE IA UNIVERSAL & AUTO-UPDATER",
        "⚙️ Configuración": "⚙️ Configurações",
        "🧩 AUDITOR DE DRIVERS & REPARACIÓN 1-CLIC (v9.0)": "🧩 AUDITOR DE DRIVERS & REPARO 1-CLIQUE (v9.0)",
        "🔍 Auditar Drivers": "🔍 Auditar Drivers",
        "🛠️ Reparación Completa 1-Clic": "🛠️ Reparo Completo 1-Clique",
        "⚡ BENCHMARK DNS & CAMBIO RÁPIDO 1-CLIC (v9.1)": "⚡ BENCHMARK DNS & TROCA RÁPIDA 1-CLIQUE (v9.1)",
        "📡 Medir Latencia DNS": "📡 Medir Latência DNS",
        "♻️ Restaurar Auto (DHCP)": "♻️ Restaurar Auto (DHCP)",
        "🖥️ FICHA TÉCNICA UNIVERSAL DE HARDWARE (v9.1)": "🖥️ FICHA TÉCNICA UNIVERSAL DE HARDWARE (v9.1)",
        "🔄 Cargar Ficha": "🔄 Carregar Ficha",
        "📋 Copiar Ficha": "📋 Copiar Ficha",
        "🛡️ PUNTOS DE RESTAURACIÓN DE WINDOWS": "🛡️ PONTOS DE RESTAURAÇÃO DO WINDOWS",
        "🔄 Listar": "🔄 Listar",
        "➕ Crear Punto": "➕ Criar Ponto",
        "🔋 GESTOR DE ENERGÍA, HIBERNACIÓN Y RENDIMIENTO": "🔋 GERENCIADOR DE ENERGIA, HIBERNAÇÃO E DESEMPENHO",
        "🔄 Consultar": "🔄 Consultar",
        "⚡ BENCHMARK DNS & CAMBIO RÁPIDO 1-CLIC (v10.0)": "⚡ BENCHMARK DNS & TROCA RÁPIDA 1-CLIQUE (v10.0)",
        "🧩 AUDITOR DE DRIVERS & REPARACIÓN 1-CLIC (v10.0)": "🧩 AUDITOR DE DRIVERS & REPARO 1-CLIQUE (v10.0)",
        "⚡ Aplicar DNS Custom": "⚡ Aplicar DNS Custom",
        "☑ Seleccionar todo seguro": "☑ Selecionar Tudo Seguro",
        "⬇ Exportar CSV": "⬇ Exportar CSV",
        "⬇ Respaldo JSON": "⬇ Backup JSON",
        "⬇ Reporte Forense JSON": "⬇ Relatório Forense JSON",
        "⬇ Exportar Auditoría JSON": "⬇ Exportar Auditoria JSON",
        "⬇ Exportar Config JSON": "⬇ Exportar Config JSON",
        "⬆ Importar Config JSON": "⬆ Importar Config JSON",
        "🧪 Probar conexión IA": "🧪 Testar Conexão IA",
        "🗑 Limpiar historial": "🗑 Limpar Histórico",
        "🧹 Liberar RAM": "🧹 Liberar RAM",
        "📈 Ventana: 2m": "📈 Janela: 2m",
        "📈 Ventana: 10m": "📈 Janela: 10m",
        "⬇ JSON": "⬇ JSON",
        "⬇ CSV": "⬇ CSV",
        "Solo antiguos (>18m)": "Apenas antigos (>18m)",
        "Incluir sfc /scannow": "Incluir sfc /scannow",
        "Solo externos / marcados": "Apenas externos / marcados",
        "Solo con error": "Apenas com erro",
        "Solo rotas / duplicadas": "Apenas quebradas / duplicadas",
        "Buscar proceso o ruta .exe...": "Buscar processo ou caminho .exe...",
        "Filtrar aplicación conectada o servidor remoto...": "Filtrar app conectado ou servidor remoto...",
        "DNS Custom IPv4 (ej: 1.1.1.1 o 192.168.1.1)": "DNS Custom IPv4 (ex: 1.1.1.1 ou 192.168.1.1)",
        "Buscar juego por nombre o ruta...": "Buscar jogo por nome ou caminho...",
        "Filtrar puerto, proceso o dirección...": "Filtrar porta, processo ou endereço...",
        "Filtrar evento, proveedor o código...": "Filtrar evento, provedor ou código...",
        "Filtrar entradas de hosts por dominio o IP...": "Filtrar entradas hosts por domínio ou IP...",
        "Filtrar dispositivo, clase o fabricante...": "Filtrar dispositivo, classe ou fabricante...",
        "PIN (6 dígitos)": "PIN (6 dígitos)",
        "🧭 Asistente Inicial — Valkyrie-PC Universal": "🧭 Assistente Inicial — Valkyrie-PC Universal",
        "🌐 Idioma / Language": "🌐 Idioma / Language",
        "🎨 Superficie Visual": "🎨 Superfície Visual",
        "⚡ Perfil Inicial Recomendado": "⚡ Perfil Inicial Recomendado",
        "🌌 Obsidian": "🌌 Obsidian",
        "🖤 AMOLED": "🖤 AMOLED",
        "☀️ Modo Claro": "☀️ Modo Claro",
        "🎮 Perfil Gaming": "🎮 Perfil Gaming",
        "💼 Trabajo / Estudio": "💼 Trabalho / Estudo",
        "🔋 Ahorro / Silencioso": "🔋 Economia / Silencioso"
      }
    };

    function applyFullI18n(lang) {
      const target = lang || "es";
      document.documentElement.lang = target;
      const map = I18N_PHRASES[target] || {};
      const sel = ".nav-label, .section-title, .section-sub, .card-tag > span:first-child, th, button, option, label.sub-capsule > span, .onboard-label, #onboard-title";
      document.querySelectorAll(sel).forEach(el => {
        if (el.children.length > 0) return;
        const cur = el.textContent.trim().replace(/\s+/g, " ");
        if (!cur) return;
        if (!el.dataset.i18nEs) el.dataset.i18nEs = cur;
        const orig = el.dataset.i18nEs;
        el.textContent = target === "es" ? orig : (map[orig] || orig);
      });
      document.querySelectorAll("input[placeholder], textarea[placeholder]").forEach(el => {
        if (!el.dataset.i18nPh) el.dataset.i18nPh = el.getAttribute("placeholder") || "";
        const orig = el.dataset.i18nPh;
        el.setAttribute("placeholder", target === "es" ? orig : (map[orig] || orig));
      });
      document.querySelectorAll("[title]").forEach(el => {
        if (!el.dataset.i18nTitle) el.dataset.i18nTitle = el.getAttribute("title") || "";
        const orig = el.dataset.i18nTitle;
        el.setAttribute("title", target === "es" ? orig : (map[orig] || orig));
      });
      document.querySelectorAll("[aria-label]").forEach(el => {
        if (!el.dataset.i18nAria) el.dataset.i18nAria = el.getAttribute("aria-label") || "";
        const orig = el.dataset.i18nAria;
        el.setAttribute("aria-label", target === "es" ? orig : (map[orig] || orig));
      });
    }

    let pendingUpdateInfo = null;
    async function checkAppUpdate(silent = false) {
      try {
        const d = await api("/api/app/version");
        if (!d.ok) return;
        const btn = document.getElementById("btn-apply-update");
        if (d.update_available) {
          pendingUpdateInfo = d;
          if (btn) {
            btn.classList.remove("is-hidden");
            btn.textContent = `🆕 v${d.latest_version}`;
          }
          if (!silent) toast(d.status);
        } else {
          if (btn) btn.classList.add("is-hidden");
          if (!silent) toast(d.status || `Valkyrie-PC v${d.current_version}`);
        }
      } catch {}
    }

    const btnApplyUpd = document.getElementById("btn-apply-update");
    if (btnApplyUpd) {
      btnApplyUpd.addEventListener("click", async () => {
        if (!pendingUpdateInfo) return;
        if (!pendingUpdateInfo.installer_url) {
          toast("🌐 Abriendo página de descarga en GitHub Releases...");
          await api("/api/open", "POST", { path: pendingUpdateInfo.download_url });
          return;
        }
        const ok = await vkConfirm({
          title: `Actualizar a Valkyrie-PC ${pendingUpdateInfo.latest_version}`,
          body: "Se descargará el instalador oficial desde GitHub Releases, se instalará automáticamente en modo silencioso y Valkyrie-PC se reiniciará actualizada.",
          confirmText: "Actualizar Ahora"
        });
        if (!ok.confirmed) return;
        btnApplyUpd.disabled = true;
        btnApplyUpd.textContent = "⏳ Descargando...";
        const r = await api("/api/app/apply-update", "POST", { installer_url: pendingUpdateInfo.installer_url });
        toast(r.message || r.error);
        if (!r.ok) { btnApplyUpd.disabled = false; btnApplyUpd.textContent = `🆕 v${pendingUpdateInfo.latest_version}`; }
      });
    }
    setTimeout(() => checkAppUpdate(true), 3500);

    function applyPhaseAVisuals(s) {
      if (!s) return;
      document.documentElement.dataset.surface = s.surface_mode || "obsidian";
      const sc = Number(s.ui_scale || 1);
      document.documentElement.style.fontSize = `${Math.round(sc * 100)}%`;
      document.body.classList.toggle("mini-hud-vertical", s.mini_hud_layout === "vertical");
      const lang = s.lang || "es";
      const dict = I18N[lang] || I18N.es;
      document.querySelectorAll(".nav-btn[data-nav]").forEach(btn => {
        const key = btn.dataset.nav;
        const lbl = btn.querySelector("span:not(.nav-num)");
        if (lbl && dict[key]) lbl.textContent = dict[key];
      });
      applyFullI18n(lang);
    }

    ["sel-surface-mode", "sel-ui-scale", "sel-lang", "sel-hud-layout"].forEach(id => {
      const el = document.getElementById(id);
      if (el) el.addEventListener("change", () => saveAllSettings());
    });

    // Command Palette (Ctrl+K)
    const CMDK_ITEMS = [
      { label: "01 · Ir a Telemetría & Térmica", tag: "Vista", run: () => switchView("telemetry") },
      { label: "02 · Ir a Procesos & Cierre", tag: "Vista", run: () => switchView("processes") },
      { label: "03 · Ir a Arranque Total (Admin)", tag: "Vista", run: () => switchView("startups") },
      { label: "04 · Ir a Red & Ping Gaming", tag: "Vista", run: () => switchView("network") },
      { label: "05 · Ir a Limpieza por Carpeta", tag: "Vista", run: () => switchView("cleaner") },
      { label: "06 · Ir a Programas y Desinstalar", tag: "Vista", run: () => switchView("apps") },
      { label: "07 · Ir a Discos y Carpetas", tag: "Vista", run: () => switchView("disks") },
      { label: "08 · Ir a Caja Negra Forense", tag: "Vista", run: () => switchView("blackbox") },
      { label: "09 · Ir a Chat con JARVIS IA", tag: "Vista", run: () => switchView("chat") },
      { label: "10 · Ir a GPU, Temas & Perfiles", tag: "Vista", run: () => switchView("customize") },
      { label: "11 · Ir a Juegos (Steam/Epic/Riot)", tag: "Vista", run: () => switchView("games") },
      { label: "12 · Ir a Tweaks, Bench & Seguridad", tag: "Vista", run: () => switchView("lab") },
        { label: "13 · Ir a Limpieza Profunda & Reparación", tag: "Vista", run: () => switchView("deep") },
        { label: "14 · Ir a Red, Privacidad & Seguridad", tag: "Vista", run: () => switchView("shield") },
        { label: "15 · Ir a Control Móvil LAN, PATH & BSOD", tag: "Vista", run: () => switchView("tools") },
        { label: "🚀 Correr Speedtest Integrado", tag: "Red", run: () => { switchView("shield"); $id("btn-speedtest-run").click(); } },
        { label: "🌐 Limpiar caché de navegadores", tag: "Limpieza", run: () => switchView("deep") },
        { label: "🛠️ Reparar Windows Update", tag: "Reparar", run: () => { switchView("deep"); $id("btn-repair-wu").click(); } },
      { label: "⚡ Ejecutar Gaming Boost Ahora", tag: "Acción", run: () => triggerBoost() },
      { label: "🧹 Liberar RAM Inactiva", tag: "Acción", run: () => document.getElementById("btn-safe-ram").click() },
      { label: "◱ Activar Mini-HUD Flotante", tag: "HUD", run: () => document.getElementById("btn-enter-minihud").click() },
      { label: "🚀 Correr Benchmark Rápido", tag: "Bench", run: () => { switchView("lab"); document.getElementById("btn-bench-run").click(); } },
      { label: "🔥 Limpiar Shaders AMD", tag: "GPU", run: () => runCleanAmdShaders() },
      { label: "⚖️ Plan de Energía: Equilibrado", tag: "Energía", run: () => api("/api/power/set", "POST", { mode: "balanced" }).then(() => toast("⚖️ Plan Equilibrado.")) },
      { label: "⚡ Plan de Energía: Alto Rendimiento", tag: "Energía", run: () => api("/api/power/set", "POST", { mode: "high" }).then(() => toast("⚡ Plan Alto Rendimiento.")) },
      { label: "🧭 Abrir Asistente Inicial Universal", tag: "Setup", run: () => openOnboardingWizard() }
    ];

    function renderCmdK(q = "") {
      const box = document.getElementById("cmdk-list");
      const ql = q.trim().toLowerCase();
      const filtered = CMDK_ITEMS.filter(it => !ql || t(it.label).toLowerCase().includes(ql) || it.label.toLowerCase().includes(ql) || it.tag.toLowerCase().includes(ql));
      box.innerHTML = filtered.map((it, i) => `
        <button type="button" class="cmdk-item ${i === 0 ? "active" : ""}" data-cmdk-idx="${CMDK_ITEMS.indexOf(it)}">
          <span>${esc(t(it.label))}</span>
          <span class="badge badge-dim">${esc(t(it.tag))}</span>
        </button>
      `).join("");
    }

    function openCmdK() {
      const bd = document.getElementById("cmdk-backdrop");
      const inp = document.getElementById("cmdk-input");
      bd.classList.add("open");
      inp.value = "";
      renderCmdK("");
      setTimeout(() => inp.focus(), 20);
    }
    function closeCmdK() {
      document.getElementById("cmdk-backdrop").classList.remove("open");
    }

    document.getElementById("btn-open-cmdk").addEventListener("click", openCmdK);
    document.getElementById("cmdk-backdrop").addEventListener("click", e => {
      if (e.target.id === "cmdk-backdrop") closeCmdK();
      const btn = e.target.closest("[data-cmdk-idx]");
      if (btn) {
        const it = CMDK_ITEMS[Number(btn.dataset.cmdkIdx)];
        closeCmdK();
        if (it) it.run();
      }
    });
    document.getElementById("cmdk-input").addEventListener("input", e => renderCmdK(e.target.value));
    document.getElementById("cmdk-input").addEventListener("keydown", e => {
      if (e.key === "Escape") closeCmdK();
      if (e.key === "Enter") {
        const first = document.querySelector("#cmdk-list .cmdk-item");
        if (first) first.click();
      }
    });
    document.addEventListener("keydown", e => {
      if (e.ctrlKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        if (document.getElementById("cmdk-backdrop").classList.contains("open")) closeCmdK();
        else openCmdK();
      } else if (e.key === "Escape") {
        closeCmdK();
      }
    });

    // Universal Onboarding Wizard v2 (#5 + v10.5)
    function syncOnboardingPills() {
      const curLang = currentLang();
      const curSurf = (currentSettings && currentSettings.surface_mode) || document.documentElement.dataset.surface || "obsidian";
      document.querySelectorAll("[data-onboard-lang]").forEach(b => b.classList.toggle("active", b.dataset.onboardLang === curLang));
      document.querySelectorAll("[data-onboard-surface]").forEach(b => b.classList.toggle("active", b.dataset.onboardSurface === curSurf));
    }

    async function openOnboardingWizard() {
      const bd = document.getElementById("onboard-backdrop");
      const txt = document.getElementById("onboard-hw-text");
      const grid = document.getElementById("onboard-hw-grid");
      bd.classList.add("open");
      syncOnboardingPills();
      txt.textContent = t("Detectando hardware de este equipo...");
      if (grid) grid.innerHTML = "";
      const d = await api("/api/system/hardware-profile");
      if (d.ok && d.profile) {
        const p = d.profile;
        const monHz = (lastTelemetry && lastTelemetry.gpu && lastTelemetry.gpu.monitor_res_hz) || p.monitor_res_hz || "Detectado";
        const pcType = p.is_laptop ? "Laptop / Portátil" : "PC de Escritorio";
        txt.textContent = `${p.pc_name} · ${pcType} · ${p.os_caption}`;
        if (grid) {
          grid.innerHTML = `
            <div class="spec-item"><span class="spec-label">CPU</span><span class="spec-val">${esc(p.cpu_name)} (${esc(p.cpu_threads)} hilos)</span></div>
            <div class="spec-item"><span class="spec-label">GPU</span><span class="spec-val">${esc((p.gpus || []).join(" + ") || "Detectada")}</span></div>
            <div class="spec-item"><span class="spec-label">RAM</span><span class="spec-val">${esc(p.ram_total_gb)} GB</span></div>
            <div class="spec-item"><span class="spec-label">Monitor / Tipo</span><span class="spec-val">${esc(monHz)} · ${esc(pcType)}</span></div>`;
        }
      }
    }
    document.querySelectorAll("[data-onboard-lang]").forEach(b => {
      b.addEventListener("click", () => {
        const lang = b.dataset.onboardLang;
        const sel = document.getElementById("sel-lang");
        if (sel) sel.value = lang;
        if (currentSettings) currentSettings.lang = lang;
        applyPhaseAVisuals(currentSettings || { lang, surface_mode: document.documentElement.dataset.surface || "obsidian" });
        syncOnboardingPills();
      });
    });
    document.querySelectorAll("[data-onboard-surface]").forEach(b => {
      b.addEventListener("click", () => {
        const surf = b.dataset.onboardSurface;
        const sel = document.getElementById("sel-surface-mode");
        if (sel) sel.value = surf;
        document.documentElement.dataset.surface = surf;
        if (currentSettings) currentSettings.surface_mode = surf;
        syncOnboardingPills();
      });
    });
    document.getElementById("btn-open-onboard").addEventListener("click", openOnboardingWizard);
    document.getElementById("onboard-close").addEventListener("click", () => {
      document.getElementById("onboard-backdrop").classList.remove("open");
    });
    document.querySelectorAll("[data-onboard-preset]").forEach(b => {
      b.addEventListener("click", async () => {
        const pr = b.dataset.onboardPreset;
        if (currentSettings) {
          currentSettings.onboarding_done = true;
          if (pr === "gaming") {
            currentSettings.poll_ms = 1000;
            currentSettings.game_boost.enabled = true;
            currentSettings.game_boost.auto_high_perf_on_game = true;
            currentSettings.game_boost.auto_hud_on_game = true;
            await api("/api/power/set", "POST", { mode: "high" });
          } else if (pr === "work") {
            currentSettings.poll_ms = 1500;
            currentSettings.game_boost.auto_hud_on_game = false;
            await api("/api/power/set", "POST", { mode: "balanced" });
          } else {
            currentSettings.poll_ms = 2200;
            currentSettings.game_boost.enabled = false;
            await api("/api/power/set", "POST", { mode: "balanced" });
          }
          await api("/api/settings", "POST", currentSettings);
        }
        document.getElementById("onboard-backdrop").classList.remove("open");
        toast(`🧭 Perfil '${pr.toUpperCase()}' aplicado a Valkyrie-PC.`);
        api("/api/notify/toast", "POST", { title: "Valkyrie-PC Configurado", body: `Perfil ${pr.toUpperCase()} activo.` });
      });
    });

    // Auto-Update Check (#10)
    document.getElementById("btn-check-update").addEventListener("click", async () => {
      const d = await api("/api/app/version");
      if (d.ok) toast(`✓ ${d.status}`);
    });

    // Drag & Drop Reorder + Show/Hide Telemetry Cards (#6)
    const cardsGrid = document.getElementById("telemetry-cards-grid");
    let dragCard = null;
    if (cardsGrid) {
      try {
        const savedOrder = JSON.parse(localStorage.getItem("valkyrie_card_order") || "[]");
        savedOrder.forEach(id => {
          const el = cardsGrid.querySelector(`[data-card-id="${id}"]`);
          if (el) cardsGrid.appendChild(el);
        });
        const hidden = JSON.parse(localStorage.getItem("valkyrie_hidden_cards") || "[]");
        hidden.forEach(id => {
          const el = cardsGrid.querySelector(`[data-card-id="${id}"]`);
          if (el) el.classList.add("card-hidden");
        });
      } catch (_e) {}

      cardsGrid.addEventListener("dragstart", e => {
        dragCard = e.target.closest("[data-card-id]");
        if (dragCard) dragCard.classList.add("dragging-card");
      });
      cardsGrid.addEventListener("dragend", () => {
        if (dragCard) dragCard.classList.remove("dragging-card");
        dragCard = null;
        const order = Array.from(cardsGrid.querySelectorAll("[data-card-id]")).map(c => c.dataset.cardId);
        try { localStorage.setItem("valkyrie_card_order", JSON.stringify(order)); } catch (_e) {}
      });
      cardsGrid.addEventListener("dragover", e => {
        e.preventDefault();
        const over = e.target.closest("[data-card-id]");
        if (over && dragCard && over !== dragCard) {
          const rect = over.getBoundingClientRect();
          const after = (e.clientX - rect.left) > (rect.width / 2);
          cardsGrid.insertBefore(dragCard, after ? over.nextSibling : over);
        }
      });
    }

    document.getElementById("btn-toggle-cards").addEventListener("click", async () => {
      const allIds = [
        { id: "cpu", name: "CPU & 12 Hilos", scope: "Telemetría", size_mb: 0 },
        { id: "ram", name: "RAM DDR4", scope: "Telemetría", size_mb: 0 },
        { id: "gpu", name: "GPU & VRAM", scope: "Telemetría", size_mb: 0 },
        { id: "net", name: "Red & Ping Gaming", scope: "Telemetría", size_mb: 0 }
      ];
      const { confirmed, selected } = await vkConfirm({
        title: "👁 Personalizar Tarjetas del Dashboard",
        body: "Marca las tarjetas visibles (también puedes arrastrarlas para cambiar su orden):",
        confirmText: "Aplicar",
        items: allIds
      });
      if (!confirmed) return;
      const keep = new Set(selected.map(x => x.id));
      const hidden = [];
      cardsGrid.querySelectorAll("[data-card-id]").forEach(c => {
        const hide = !keep.has(c.dataset.cardId);
        c.classList.toggle("card-hidden", hide);
        if (hide) hidden.push(c.dataset.cardId);
      });
      try { localStorage.setItem("valkyrie_hidden_cards", JSON.stringify(hidden)); } catch (_e) {}
    });

    api("/api/settings").then(d => {
      if (d.ok && d.settings) {
        currentSettings = d.settings;
        applyThemeVisuals(currentSettings.theme, currentSettings.custom_hex);
        applyPhaseAVisuals(currentSettings);
      }
    });

    pollTelemetry();
    restartPollTimer(1200);

    // =====================================================================
    // FASE C: LIMPIEZA PROFUNDA, DISCOS Y REPARACIÓN (#23-#32)
    // =====================================================================
    const deepState = { browsers: [], bloat: [], empty: null, orphans: [], destLoaded: false };
    const $id = id => document.getElementById(id);

    function checkedIdx(boxId) {
      return Array.from($id(boxId).querySelectorAll("input[type=checkbox]:checked")).map(c => c.dataset.k);
    }

    function capsuleChk(k, html, checked = true) {
      return `<label class="sub-capsule"><input type="checkbox" data-k="${esc(k)}" ${checked ? "checked" : ""} /> ${html}</label>`;
    }

    async function withBusy(btnId, fn) {
      const b = $id(btnId);
      const prev = b.textContent;
      b.disabled = true;
      b.textContent = "⏳ Procesando…";
      try { await fn(); } catch (e) { toast("⚠ " + e); } finally { b.disabled = false; b.textContent = prev; }
    }

    function loadDeepCleanView() {
      if (!deepState.browsers.length) scanBrowsers();
      if (!deepState.destLoaded) loadBackupDestinations();
    }

    async function scanBrowsers() {
      const d = await api("/api/browsers/scan");
      deepState.browsers = (d.browsers || []).filter(b => b.detected);
      $id("browsers-box").innerHTML = deepState.browsers.length
        ? deepState.browsers.map(b => capsuleChk(b.id,
            `<span class="mono"><strong>${esc(b.name)}</strong> <span class="text-muted">${b.file_count.toLocaleString()} archivos</span></span><span class="badge badge-accent">${fmtSizeMb(b.size_mb)}</span>`)).join("")
        : `<div class="sub-capsule"><span class="text-muted">No se detectaron navegadores compatibles.</span></div>`;
    }

    async function cleanBrowsers() {
      const ids = checkedIdx("browsers-box");
      if (!ids.length) return toast("Selecciona al menos un navegador.");
      const ok = await vkConfirm({ title: "Limpiar caché de navegadores", body: "Cierra los navegadores para liberar más espacio. Solo se borra caché: cookies, contraseñas, historial y sesiones se mantienen.", confirmText: "Limpiar" });
      if (!ok.confirmed) return;
      const r = await api("/api/browsers/clean", "POST", { ids });
      toast(r.message || r.error);
      scanBrowsers();
    }

    async function scanBloat() {
      const d = await api("/api/bloatware/list");
      deepState.bloat = d.apps || [];
      $id("bloat-box").innerHTML = deepState.bloat.length
        ? deepState.bloat.map(a => capsuleChk(a.package_full_name,
            `<span class="mono"><strong>${esc(a.description)}</strong> <span class="text-muted">${esc(a.name)}</span></span><span class="badge badge-dim">${esc(a.category)}</span>`, false)).join("")
        : `<div class="sub-capsule"><span class="text-muted">✅ Tu Windows está limpio: no hay bloatware conocido instalado.</span></div>`;
    }

    async function removeBloat() {
      const packages = checkedIdx("bloat-box");
      if (!packages.length) return toast("Marca las apps que quieres quitar.");
      const ok = await vkConfirm({ title: "Quitar apps preinstaladas", body: `Se desinstalarán ${packages.length} app(s) de Windows para tu usuario. Puedes reinstalarlas desde Microsoft Store.`, confirmText: "Quitar" });
      if (!ok.confirmed) return;
      const r = await api("/api/bloatware/remove", "POST", { packages });
      toast(r.message + (r.errors && r.errors.length ? ` (${r.errors.length} protegidas)` : ""));
      scanBloat();
    }

    async function renderTreemap(path) {
      $id("treemap-path").value = path;
      $id("treemap-box").innerHTML = `<span class="text-muted">⏳ Midiendo ${esc(path)}…</span>`;
      const d = await api("/api/disks/treemap", "POST", { path });
      if (!d.ok) { $id("treemap-box").innerHTML = `<span class="text-muted">⚠ ${esc(d.error)}</span>`; return; }
      const t = d.treemap;
      $id("treemap-box").innerHTML = t.blocks.map(b => `
        <div class="tm-block" style="flex-basis:${Math.max(4, b.pct)}%;background:${hexToRgba(b.color, 0.55)}" data-path="${esc(b.path)}" data-dir="${b.is_dir}" title="${esc(b.path)} — ${fmtSizeMb(b.size_mb)} (${b.pct}%)">
          <div class="tm-name">${b.is_dir ? "📁" : "📄"} ${esc(b.name)}</div>
          <div class="tm-size">${fmtSizeMb(b.size_mb)} · ${b.pct}%</div>
        </div>`).join("") || `<span class="text-muted">Carpeta vacía.</span>`;
    }

    async function scanEmpty() {
      const d = await api("/api/cleanup/empty-scan", "POST", {});
      const r = d.report || { empty_dirs: [], broken_shortcuts: [] };
      deepState.empty = r;
      const dirs = r.empty_dirs.map(p => capsuleChk("d|" + p, `<span class="mono">📁 ${esc(p)}</span>`));
      const lnks = r.broken_shortcuts.map(s => capsuleChk("l|" + s.lnk_path, `<span class="mono">🔗 ${esc(s.lnk_path.split("\\").pop())} <span class="text-muted">→ ${esc(s.missing_target)}</span></span>`));
      $id("empty-box").innerHTML = (dirs.concat(lnks).join("")) || `<div class="sub-capsule"><span class="text-muted">✅ No hay carpetas vacías ni accesos rotos.</span></div>`;
      toast(`📁 ${r.empty_dirs.length} carpetas vacías · 🔗 ${r.broken_shortcuts.length} accesos rotos`);
    }

    async function cleanEmpty() {
      const keys = checkedIdx("empty-box");
      if (!keys.length) return toast("No hay elementos seleccionados.");
      const ok = await vkConfirm({ title: "Eliminar carpetas vacías y accesos rotos", body: `Se eliminarán ${keys.length} elementos. Las carpetas solo se borran si siguen 100% vacías.`, confirmText: "Eliminar" });
      if (!ok.confirmed) return;
      const dirs = keys.filter(k => k.startsWith("d|")).map(k => k.slice(2));
      const lnks = keys.filter(k => k.startsWith("l|")).map(k => k.slice(2));
      const r = await api("/api/cleanup/empty-clean", "POST", { dirs, lnks });
      toast(r.message);
      scanEmpty();
    }

    async function loadBackupDestinations() {
      const d = await api("/api/backup/destinations");
      deepState.destLoaded = true;
      $id("backup-dest-select").innerHTML = (d.destinations || []).map(x => `<option value="${esc(x.path)}">${esc(x.label)}</option>`).join("");
      $id("backup-dest-path").value = $id("backup-dest-select").value || "";
    }

    async function runBackup() {
      const dest = $id("backup-dest-path").value.trim();
      const mode = $id("backup-mode").value;
      if (!dest) return toast("Elige o escribe un destino.");
      const r = await api("/api/backup/universal", "POST", { mode, dest });
      toast(r.ok ? r.message : `⚠ ${r.error || (r.result && r.result.errors.join(", "))}`);
    }

    async function repairWU() {
      const ok = await vkConfirm({ title: "Reparar Windows Update", body: "Se detendrán temporalmente los servicios de actualización y se renombrará la caché SoftwareDistribution. Es seguro y reversible.", confirmText: "Reparar" });
      if (!ok.confirmed) return;
      const r = await api("/api/repair/windows-update", "POST", { store: $id("chk-repair-store").checked });
      toast(r.message || r.error);
    }

    async function scanRegistry() {
      const d = await api("/api/registry/orphans");
      deepState.orphans = d.orphans || [];
      $id("reg-box").innerHTML = deepState.orphans.length
        ? deepState.orphans.map((o, i) => capsuleChk(String(i),
            `<span class="mono"><strong>${esc(o.display_name)}</strong> <span class="text-muted">${esc(o.missing_path)}</span></span><span class="badge badge-dim">${esc(o.hive)}</span>`)).join("")
        : `<div class="sub-capsule"><span class="text-muted">✅ No hay programas fantasma en el registro.</span></div>`;
    }

    async function cleanRegistry() {
      const items = checkedIdx("reg-box").map(k => deepState.orphans[Number(k)]).filter(Boolean).map(o => ({ hive: o.hive, subkey: o.subkey }));
      if (!items.length) return toast("No hay entradas seleccionadas.");
      const ok = await vkConfirm({ title: "Limpiar registro huérfano", body: `Se borrarán ${items.length} entradas de desinstalación rotas. Antes se exporta un respaldo .reg en data\\reg_backups.`, confirmText: "Limpiar" });
      if (!ok.confirmed) return;
      const r = await api("/api/registry/clean", "POST", { items });
      toast(r.message || r.error);
      scanRegistry();
    }

    [
      ["btn-browsers-scan", scanBrowsers], ["btn-browsers-clean", cleanBrowsers],
      ["btn-bloat-scan", scanBloat], ["btn-bloat-remove", removeBloat],
      ["btn-treemap", () => renderTreemap($id("treemap-path").value.trim() || "C:\\")],
      ["btn-empty-scan", scanEmpty], ["btn-empty-clean", cleanEmpty],
      ["btn-backup-run", runBackup], ["btn-repair-wu", repairWU],
      ["btn-reg-scan", scanRegistry], ["btn-reg-clean", cleanRegistry],
    ].forEach(([id, fn]) => $id(id).addEventListener("click", () => withBusy(id, fn)));

    $id("backup-dest-select").addEventListener("change", e => { $id("backup-dest-path").value = e.target.value; });
    $id("treemap-box").addEventListener("click", e => {
      const blk = e.target.closest(".tm-block");
      if (blk && blk.dataset.dir === "true" && blk.dataset.path !== $id("treemap-path").value) renderTreemap(blk.dataset.path);
    });

    // =====================================================================
    // FASE D: RED, PRIVACIDAD Y SEGURIDAD (#35-#42)
    // =====================================================================
    const shieldState = { loaded: false, lastSha: "" };

    function loadShieldView() {
      if (!shieldState.loaded) {
        shieldState.loaded = true;
        loadAppTraffic();
        loadPrivacyDevices();
        loadPrivacyShield();
        loadHostsList();
        loadUsbDevices();
      }
    }

    async function runSpeedtest() {
      $id("speedtest-box").innerHTML = `<div class="sub-capsule"><span class="text-muted">⏳ Probando ping, descarga (10 MB) y subida (2 MB) contra Cloudflare…</span></div>`;
      const d = await api("/api/net/speedtest", "POST", {});
      if (!d.ok) { $id("speedtest-box").innerHTML = `<div class="sub-capsule"><span class="text-muted">⚠ ${esc(d.error)}</span></div>`; return; }
      const r = d.result;
      $id("speedtest-box").innerHTML = `
        <div class="sub-capsule"><span>📡 Ping HTTP</span><span class="badge badge-accent">${r.ping_ms} ms</span></div>
        <div class="sub-capsule"><span>⬇️ Descarga</span><span class="badge badge-emerald">${r.download_mbps} Mbps</span></div>
        <div class="sub-capsule"><span>⬆️ Subida</span><span class="badge badge-emerald">${r.upload_mbps} Mbps</span></div>
        <div class="sub-capsule"><span class="text-muted">${esc(r.verdict)} · ${esc(r.server)}</span></div>`;
    }

    async function loadAppTraffic() {
      const d = await api("/api/net/app-traffic");
      const rows = d.apps || [];
      $id("traffic-box").innerHTML = rows.length
        ? rows.map(a => `
            <div class="sub-capsule">
              <span class="mono"><strong>${esc(a.name)}</strong> <span class="text-muted">PID ${a.pid} · ${esc(a.remotes)}</span></span>
              <span class="row-actions">
                <span class="badge badge-dim">${a.connections} conn</span>
                <span class="badge badge-accent">${a.io_kb_s} KB/s</span>
              </span>
            </div>`).join("")
        : `<div class="sub-capsule"><span class="text-muted">Sin conexiones TCP activas detectadas.</span></div>`;
    }

    async function loadPrivacyDevices() {
      const d = await api("/api/privacy/devices");
      const s = d.snapshot || { camera_active: [], mic_active: [], clipboard_summary: "" };
      const fmtList = (arr, ico, label) => {
        if (!arr.length) return `<div class="sub-capsule"><span>${ico} ${label}</span><span class="badge badge-emerald">Sin uso reciente</span></div>`;
        return arr.slice(0, 5).map(e => `
          <div class="sub-capsule">
            <span class="mono">${ico} <strong>${esc(e.app)}</strong> <span class="text-muted">(${esc(e.kind)})</span></span>
            <span class="badge ${e.active_now ? "badge-amber" : "badge-dim"}">${e.active_now ? "🔴 EN USO AHORA" : "Reciente"}</span>
          </div>`).join("");
      };
      $id("privdev-box").innerHTML =
        `<div class="sub-capsule"><span>📋 Portapapeles</span><span class="badge ${s.clipboard_has_content ? "badge-amber" : "badge-emerald"}">${esc(s.clipboard_summary)}</span></div>` +
        fmtList(s.camera_active, "📷", "Cámara") +
        fmtList(s.mic_active, "🎙️", "Micrófono");
    }

    async function clearClipboardNow() {
      const r = await api("/api/privacy/clipboard-clear", "POST", {});
      toast(r.message || r.error);
      loadPrivacyDevices();
    }

    function renderPrivacyShield(tweaks) {
      $id("privshield-box").innerHTML = (tweaks || []).map(t => `
        <div class="sub-capsule">
          <span><strong>${esc(t.label)}</strong><br><span class="text-muted">${esc(t.description)}</span></span>
          <button type="button" class="btn btn-sm ${t.enabled ? "btn-emerald" : ""}" data-priv-key="${esc(t.key)}" data-priv-en="${!t.enabled}">
            ${t.enabled ? "🛡️ Protegido" : "Activar"}
          </button>
        </div>`).join("");
    }

    async function loadPrivacyShield() {
      const d = await api("/api/privacy/shield");
      renderPrivacyShield(d.tweaks);
    }

    async function computeFileHash() {
      const path = $id("hash-file-path").value.trim();
      if (!path) return toast("Escribe la ruta completa de un archivo.");
      const d = await api("/api/security/hash", "POST", { path });
      if (!d.ok) { $id("hash-result-box").innerHTML = `<div class="sub-capsule"><span class="text-muted">⚠ ${esc(d.error)}</span></div>`; return; }
      const r = d.result;
      shieldState.lastSha = r.sha256;
      $id("hash-result-box").innerHTML = `
        <div class="sub-capsule"><span class="mono"><strong>${esc(r.file_name)}</strong></span><span class="badge badge-dim">${r.size_mb} MB</span></div>
        <div class="sub-capsule"><span class="spec-val">${esc(r.sha256)}</span></div>
        <div class="row-actions">
          <button type="button" class="btn btn-primary btn-sm" id="btn-vt-open">🔎 Abrir en VirusTotal</button>
        </div>`;
      $id("btn-vt-open").addEventListener("click", async () => {
        const res = await api("/api/security/virustotal", "POST", { sha256: shieldState.lastSha });
        toast(res.message || res.error);
      });
    }

    function renderHostsList(entries) {
      if (entries !== undefined) allHostsEntries = entries || [];
      const q = (($id("hosts-search") || {}).value || "").toLowerCase();
      const list = allHostsEntries.filter(e =>
        !q || (e.domain || "").toLowerCase().includes(q) || (e.ip || "").toLowerCase().includes(q)
      );
      $id("hosts-box").innerHTML = list.length
        ? list.map(e => `
            <div class="sub-capsule">
              <span class="mono">${e.enabled ? "🟢" : "⚪"} <strong>${esc(e.domain)}</strong> <span class="text-muted">→ ${esc(e.ip)}</span></span>
              <span class="row-actions">
                <button type="button" class="btn btn-sm" data-hosts-toggle="${esc(e.line_idx)}">${e.enabled ? "Pausar" : "Activar"}</button>
                <button type="button" class="btn btn-danger btn-sm" data-hosts-del="${esc(e.line_idx)}">✕</button>
              </span>
            </div>`).join("")
        : `<div class="sub-capsule"><span class="text-muted">${allHostsEntries.length ? "Sin entradas hosts para este filtro." : "No hay entradas personalizadas en el archivo hosts."}</span></div>`;
    }

    async function loadHostsList() {
      const d = await api("/api/hosts/list");
      renderHostsList(d.entries);
    }

    async function addHostsEntry() {
      const ip = $id("hosts-ip").value.trim() || "0.0.0.0";
      const domain = $id("hosts-domain").value.trim();
      if (!domain) return toast("Escribe un dominio (ej. ads.ejemplo.com).");
      const r = await api("/api/hosts/add", "POST", { ip, domain, comment: "Valkyrie-PC" });
      toast(r.message || r.error);
      if (r.ok) { $id("hosts-domain").value = ""; renderHostsList(r.entries); }
    }

    function renderUsbDevices() {
      const q = (($id("usb-search") || {}).value || "").toLowerCase();
      const onlyErr = Boolean(($id("chk-usb-errors") || {}).checked);
      const devs = allUsbDevices.filter(x => {
        if (onlyErr && x.status === "OK") return false;
        if (q && !(x.name || "").toLowerCase().includes(q) && !(x.class || "").toLowerCase().includes(q) && !(x.manufacturer || "").toLowerCase().includes(q)) return false;
        return true;
      });
      $id("usb-tbody").innerHTML = devs.length
        ? devs.map(x => `
            <tr>
              <td class="mono"><strong>${esc(x.name)}</strong></td>
              <td><span class="badge badge-dim">${esc(x.class)}</span></td>
              <td class="text-muted">${esc(x.manufacturer || "—")}</td>
              <td><span class="badge ${x.status === "OK" ? "badge-emerald" : "badge-amber"}">${esc(x.status)}</span></td>
              <td class="td-right"><button type="button" class="btn btn-sm" data-usb-rst="${esc(x.instance_id)}">🔄 Reiniciar</button></td>
            </tr>`).join("")
        : `<tr><td colspan="5" class="text-muted">${allUsbDevices.length ? "Sin periféricos para este filtro." : "Sin periféricos detectados."}</td></tr>`;
    }

    async function loadUsbDevices() {
      const d = await api("/api/usb/list");
      allUsbDevices = d.devices || [];
      renderUsbDevices();
    }

    [
      ["btn-speedtest-run", runSpeedtest],
      ["btn-traffic-scan", loadAppTraffic],
      ["btn-privdev-scan", loadPrivacyDevices],
      ["btn-clip-clear", clearClipboardNow],
      ["btn-hash-run", computeFileHash],
      ["btn-hosts-add", addHostsEntry],
      ["btn-usb-scan", loadUsbDevices],
    ].forEach(([id, fn]) => $id(id).addEventListener("click", () => withBusy(id, fn)));

    $id("privshield-box").addEventListener("click", async e => {
      const b = e.target.closest("[data-priv-key]");
      if (!b) return;
      const r = await api("/api/privacy/shield", "POST", { key: b.dataset.privKey, enable: b.dataset.privEn === "true" });
      toast(r.message || r.error);
      if (r.tweaks) renderPrivacyShield(r.tweaks);
    });

    $id("hosts-box").addEventListener("click", async e => {
      const t = e.target.closest("[data-hosts-toggle]");
      if (t) {
        const r = await api("/api/hosts/toggle", "POST", { line_idx: Number(t.dataset.hostsToggle) });
        toast(r.message || r.error);
        if (r.entries) renderHostsList(r.entries);
        return;
      }
      const d = e.target.closest("[data-hosts-del]");
      if (d) {
        const ok = await vkConfirm({ title: "Eliminar entrada Hosts", body: "¿Seguro que deseas eliminar esta línea de C:\\Windows\\System32\\drivers\\etc\\hosts?", confirmText: "Eliminar" });
        if (!ok.confirmed) return;
        const r = await api("/api/hosts/delete", "POST", { line_idx: Number(d.dataset.hostsDel) });
        toast(r.message || r.error);
        if (r.entries) renderHostsList(r.entries);
      }
    });

    $id("usb-tbody").addEventListener("click", async e => {
      const b = e.target.closest("[data-usb-rst]");
      if (!b) return;
      const ok = await vkConfirm({ title: "Reiniciar periférico USB", body: "Se deshabilitará y volverá a habilitar el dispositivo seleccionado. Útil si un periférico se trabó.", confirmText: "Reiniciar" });
      if (!ok.confirmed) return;
      const r = await api("/api/usb/restart", "POST", { instance_id: b.dataset.usbRst });
      toast(r.message || r.error);
      loadUsbDevices();
    });

    // =====================================================================
    // FASE E: CONTROL MÓVIL LAN, EDITOR PATH Y ANALIZADOR BSOD (#45, #47, #48)
    // =====================================================================
    const toolsState = { loaded: false };

    function loadToolsView() {
      if (!toolsState.loaded) {
        toolsState.loaded = true;
        loadMobileStatus();
        loadPathEntries();
        loadBsodAnalysis();
        loadSystemSpecs();
        loadRestorePoints();
        loadPowerFeatures();
      }
    }

    function renderMobileStatus(m) {
      const badge = $id("mobile-status-badge");
      badge.className = `badge ${m.running ? "badge-emerald" : "badge-dim"}`;
      badge.textContent = m.running ? "ACTIVO EN LAN" : "DETENIDO";
      $id("mobile-pin-input").value = m.pin || "";
      $id("mobile-info-box").innerHTML = `
        <div class="sub-capsule"><span>🌐 URL en tu WiFi</span><span class="mono"><strong>${esc(m.url)}</strong></span></div>
        <div class="sub-capsule"><span>🔐 PIN de acceso</span><span class="badge badge-accent">${esc(m.pin)}</span></div>
        <div class="sub-capsule"><span class="text-muted">${m.running ? "✅ Abre esa dirección en el navegador de tu teléfono (mismo WiFi) e introduce el PIN." : "Pulsa Activar LAN cuando quieras controlar tu PC desde el móvil."}</span></div>`;
    }

    async function loadMobileStatus() {
      const d = await api("/api/mobile/status");
      if (d.mobile) renderMobileStatus(d.mobile);
    }

    async function startMobileLan() {
      const pin = $id("mobile-pin-input").value.trim();
      const d = await api("/api/mobile/start", "POST", { pin });
      toast(d.message || d.error);
      if (d.mobile) renderMobileStatus(d.mobile);
    }

    async function stopMobileLan() {
      const d = await api("/api/mobile/stop", "POST", {});
      toast(d.message || d.error);
      if (d.mobile) renderMobileStatus(d.mobile);
    }

    function renderPathEntries(entries) {
      if (entries !== undefined) allPathEntries = entries || [];
      const onlyIssues = Boolean(($id("chk-path-issues") || {}).checked);
      const list = allPathEntries.filter(e => !onlyIssues || !e.exists || e.duplicate);
      $id("path-box").innerHTML = list.length
        ? list.map(e => `
            <div class="sub-capsule">
              <span class="mono"><span class="badge badge-dim">${e.scope === "system" ? "SYS" : "USR"}</span> ${esc(e.path)}</span>
              <span class="row-actions">
                ${e.duplicate ? `<span class="badge badge-amber">Duplicada</span>` : ""}
                <span class="badge ${e.exists ? "badge-emerald" : "badge-amber"}">${e.exists ? "OK" : "⚠ Rota"}</span>
                <button type="button" class="btn btn-danger btn-sm" data-path-del="${esc(e.path)}" data-path-scope="${esc(e.scope)}">✕</button>
              </span>
            </div>`).join("")
        : `<div class="sub-capsule"><span class="text-muted">${allPathEntries.length ? "Todas las entradas PATH están sanas y sin duplicados." : "No se encontraron entradas PATH."}</span></div>`;
    }

    async function loadPathEntries() {
      const d = await api("/api/path/list");
      renderPathEntries(d.entries);
    }

    async function addPathEntry() {
      const scope = $id("path-scope").value;
      const path = $id("path-new-dir").value.trim();
      if (!path) return toast("Escribe una ruta de carpeta válida.");
      const d = await api("/api/path/add", "POST", { scope, path });
      toast(d.message || d.error);
      if (d.ok) { $id("path-new-dir").value = ""; renderPathEntries(d.entries); }
    }

    async function loadBsodAnalysis() {
      const d = await api("/api/bsod/analyze");
      const r = d.report || { minidumps: [], events: [], verdict: "" };
      let html = `<div class="sub-capsule"><span class="text-muted">${esc(r.verdict)}</span></div>`;
      if (r.minidumps && r.minidumps.length) {
        html += r.minidumps.map(f => `<div class="sub-capsule"><span class="mono">💾 ${esc(f.name)}</span><span class="badge badge-amber">${f.size_kb} KB</span></div>`).join("");
      }
      if (r.events && r.events.length) {
        html += r.events.map(ev => `
          <div class="sub-capsule">
            <span class="mono"><strong>${esc(ev.time)}</strong> · ID ${ev.event_id} (${esc(ev.stop_code)})<br><span class="text-muted">${esc(ev.diagnosis)}</span></span>
          </div>`).join("");
      }
      $id("bsod-box").innerHTML = html;
    }

    [
      ["btn-mobile-start", startMobileLan],
      ["btn-mobile-stop", stopMobileLan],
      ["btn-bsod-scan", loadBsodAnalysis],
      ["btn-path-scan", loadPathEntries],
      ["btn-path-add", addPathEntry],
    ].forEach(([id, fn]) => $id(id).addEventListener("click", () => withBusy(id, fn)));

    $id("path-box").addEventListener("click", async e => {
      const b = e.target.closest("[data-path-del]");
      if (!b) return;
      const ok = await vkConfirm({ title: "Quitar entrada del PATH", body: `¿Seguro que quieres quitar '${b.dataset.pathDel}' del PATH (${b.dataset.pathScope})?`, confirmText: "Quitar" });
      if (!ok.confirmed) return;
      const d = await api("/api/path/remove", "POST", { scope: b.dataset.pathScope, path: b.dataset.pathDel });
      toast(d.message || d.error);
      if (d.entries) renderPathEntries(d.entries);
    });

    // =====================================================================
    // v9.0: AUDITOR DE DRIVERS Y REPARACIÓN COMPLETA 1-CLIC
    // =====================================================================
    function renderDriversList() {
      const onlyOld = Boolean(($id("chk-drivers-outdated") || {}).checked);
      const list = allDriversList.filter(dr => !onlyOld || dr.outdated);
      $id("drivers-box").innerHTML = list.length
        ? list.map(dr => `
            <div class="sub-capsule">
              <span class="mono"><strong>${esc(dr.device)}</strong> <span class="text-muted">v${esc(dr.version)} · ${esc(dr.date)} (${esc(dr.provider)})</span></span>
              <span class="row-actions">
                <span class="badge badge-dim">${esc(dr.class)}</span>
                <span class="badge ${dr.outdated ? "badge-amber" : "badge-emerald"}">${dr.outdated ? `⚠ ${Math.round(dr.age_days / 30)} meses` : "✓ Al día"}</span>
              </span>
            </div>`).join("")
        : `<div class="sub-capsule"><span class="text-muted">${allDriversList.length ? "Todos tus controladores auditados están al día." : "No se encontraron controladores firmados."}</span></div>`;
    }

    async function auditDrivers() {
      const d = await api("/api/system/drivers");
      allDriversList = d.drivers || [];
      renderDriversList();
      toast(`🧩 ${d.total || 0} drivers auditados · ${d.outdated || 0} antiguos (>18 meses).`);
    }

    async function runFullRepair() {
      const sfcScan = Boolean(($id("chk-repair-sfc") || {}).checked);
      const ok = await vkConfirm({
        title: "Reparación Completa 1-Clic",
        body: sfcScan
          ? "Limpiará la caché DNS, archivos temporales seguros y ejecutará DISM + sfc /scannow (puede tardar varios minutos). Es 100% seguro."
          : "Limpiará la caché DNS, archivos temporales seguros y verificará la integridad de Windows con DISM. Es 100% seguro.",
        confirmText: "Ejecutar Reparación"
      });
      if (!ok.confirmed) return;
      const r = await api("/api/repair/full-auto", "POST", { sfc_scan: sfcScan });
      toast(r.message || r.error);
    }

    if ($id("btn-drivers-scan")) $id("btn-drivers-scan").addEventListener("click", () => withBusy("btn-drivers-scan", auditDrivers));
    if ($id("btn-full-repair")) $id("btn-full-repair").addEventListener("click", () => withBusy("btn-full-repair", runFullRepair));

    // =====================================================================
    // v9.1: DNS BENCHMARK, RESTORE POINTS, HARDWARE SPEC SHEET & POWER MANAGER
    // =====================================================================
    let lastSpecSheetText = "";

    async function runDnsBenchmark() {
      const box = $id("dns-bench-grid");
      if (!box) return;
      box.innerHTML = `<div class="sub-capsule"><span class="text-muted">Midiendo latencia a Cloudflare, Google, Quad9, AdGuard y OpenDNS…</span></div>`;
      const d = await api("/api/dns/benchmark");
      const activeBanner = $id("dns-active-banner");
      if (activeBanner) {
        const curDns = Array.isArray(d.current_dns) && d.current_dns.length ? d.current_dns.join(", ") : "DHCP / Automático";
        activeBanner.innerHTML = `<span class="mono">🌐 Adaptador: <strong>${esc(d.active_adapter || "Activo")}</strong> · DNS actual: <strong class="text-accent">${esc(curDns)}</strong></span>${d.recommended ? `<span class="badge badge-emerald">Recomendado: ${esc(String(d.recommended).toUpperCase())}</span>` : ""}`;
      }
      const list = d.servers || d.results || d.dns || [];
      if (!list.length) {
        box.innerHTML = `<div class="sub-capsule"><span class="text-muted">${esc(d.error || "No se obtuvieron resultados de latencia DNS.")}</span></div>`;
        return;
      }
      const reachable = list
        .map(s => Number(s.latency_ms ?? s.avg_ms ?? s.ms ?? s.ping_ms ?? -1))
        .filter(ms => ms > 0);
      const bestMs = reachable.length ? Math.min(...reachable) : -1;

      box.innerHTML = list.map(s => {
        const preset = String(s.preset || s.id || s.name || "").toLowerCase().replace(/\s+/g, "");
        const ms = Number(s.latency_ms ?? s.avg_ms ?? s.ms ?? s.ping_ms ?? -1);
        const ok = s.reachable !== false && ms > 0;
        const isBest = ok && ms === bestMs;
        const badgeCls = !ok ? "badge-danger" : ms < 25 ? "badge-emerald" : ms < 60 ? "badge-amber" : "badge-dim";
        const ip = s.primary || s.ip || s.address || "";
        return `
          <div class="dns-item">
            <div class="dns-item-head">
              <strong>${esc(s.name || preset)}</strong>
              <span class="badge ${badgeCls}">${ok ? `${Math.round(ms)} ms` : "Sin respuesta"}</span>
            </div>
            <div class="mono text-muted">${esc(ip)}${s.secondary ? ` · ${esc(s.secondary)}` : ""}${s.jitter_ms != null ? ` · Jitter ${Number(s.jitter_ms).toFixed(1)} ms` : ""}</div>
            <div class="dns-item-foot">
              ${isBest ? `<span class="badge badge-accent">🏆 Más rápido</span>` : `<span class="text-muted">${esc(s.note || "IPv4")}</span>`}
              <button type="button" class="btn btn-emerald btn-sm" data-dns-preset="${esc(preset)}">⚡ Aplicar</button>
            </div>
          </div>`;
      }).join("");
      if (d.active_adapter) toast(`📡 Benchmark DNS listo (${d.active_adapter}).`);
    }

    async function applyDnsPreset(preset) {
      const label = preset === "auto" ? "Auto (DHCP)" : preset.toUpperCase();
      const ok = await vkConfirm({
        title: `Cambiar DNS del Sistema → ${label}`,
        body: preset === "auto"
          ? "Restaurará la configuración DNS automática (DHCP) en tu adaptador de red activo."
          : `Aplicará los servidores DNS de ${label} en tu adaptador de red activo. Puedes revertirlo a Auto (DHCP) en 1 clic.`,
        confirmText: "Aplicar DNS"
      });
      if (!ok.confirmed) return;
      const r = await api("/api/dns/set", "POST", { preset });
      toast(r.message || r.error || (r.ok ? `DNS actualizado a ${label}.` : "No se pudo cambiar el DNS."));
    }

    async function loadRestorePoints() {
      const box = $id("restore-list-box");
      if (!box) return;
      const d = await api("/api/restore/list");
      const pts = d.points || d.restore_points || d.items || [];
      box.innerHTML = pts.length
        ? pts.map(p => `
            <div class="sub-capsule">
              <span class="mono"><strong>#${esc(p.sequence_number ?? p.id ?? "?")}</strong> · ${esc(p.description || "Punto de restauración")}<br><span class="text-muted">${esc(p.creation_time || p.date || p.created_at || "")}</span></span>
              <span class="badge badge-dim">${esc(p.type || p.restore_type || "Sistema")}</span>
            </div>`).join("")
        : `<div class="sub-capsule"><span class="text-muted">${esc(d.message || d.error || "No hay puntos de restauración registrados o Protección del sistema está desactivada.")}</span></div>`;
    }

    async function createRestorePoint() {
      const input = $id("restore-desc-input");
      const description = (input && input.value.trim()) || "Valkyrie-PC Respaldo Manual";
      const ok = await vkConfirm({
        title: "Crear Punto de Restauración de Windows",
        body: `Se creará un punto de restauración del sistema con el nombre:\n"${description}"\n\nRequiere permisos de Administrador y puede tardar unos segundos.`,
        confirmText: "Crear Punto"
      });
      if (!ok.confirmed) return;
      const r = await api("/api/restore/create", "POST", { description });
      toast(r.message || r.error || (r.ok ? "Punto de restauración creado." : "No se pudo crear el punto."));
      if (r.ok) {
        if (input) input.value = "";
        loadRestorePoints();
      }
    }

    function fmtSpecValue(val) {
      if (val == null || val === "") return "—";
      if (Array.isArray(val)) {
        return val.map(v => typeof v === "object" && v !== null
          ? Object.values(v).filter(Boolean).join(" · ")
          : String(v)
        ).join("\n");
      }
      if (typeof val === "object") {
        return Object.entries(val).map(([k, v]) => `${k}: ${v}`).join(" · ");
      }
      return String(val);
    }

    async function loadSystemSpecs() {
      const box = $id("specs-grid");
      if (!box) return;
      const d = await api("/api/system/specs");
      const s = d.specs || d.data || d;
      if (!s || d.ok === false) {
        box.innerHTML = `<div class="sub-capsule"><span class="text-muted">${esc(d.error || "No se pudo leer la ficha técnica.")}</span></div>`;
        return;
      }
      const rows = [
        ["CPU", fmtSpecValue(s.cpu || s.processor)],
        ["Placa Base", fmtSpecValue(s.motherboard || s.board)],
        ["BIOS / UEFI", fmtSpecValue(s.bios)],
        ["Memoria RAM", fmtSpecValue(s.ram_modules || s.ram || s.memory)],
        ["Tarjetas Gráficas (GPU)", fmtSpecValue(s.gpus || s.gpu)],
        ["Sistema Operativo", fmtSpecValue(s.os || s.os_build || s.windows)],
        ["Discos / Almacenamiento", fmtSpecValue(s.disks || s.storage)]
      ].filter(([, v]) => v && v !== "—");

      lastSpecSheetText = rows.map(([k, v]) => `${k}: ${v.replace(/\n/g, " | ")}`).join("\n");
      box.innerHTML = rows.length
        ? rows.map(([label, val]) => `
            <div class="spec-item">
              <span class="spec-label">${esc(label)}</span>
              <span class="spec-val">${esc(val).replace(/\n/g, "<br>")}</span>
            </div>`).join("")
        : `<div class="sub-capsule"><span class="text-muted">Sin datos de hardware disponibles.</span></div>`;
    }

    async function copySystemSpecs() {
      if (!lastSpecSheetText) await loadSystemSpecs();
      if (!lastSpecSheetText) return toast("No hay ficha técnica cargada para copiar.");
      try {
        await navigator.clipboard.writeText(lastSpecSheetText);
        toast("📋 Ficha técnica copiada al portapapeles.");
      } catch {
        toast("No se pudo acceder al portapapeles.");
      }
    }

    async function loadPowerFeatures() {
      const box = $id("power-features-box");
      if (!box) return;
      const d = await api("/api/power/features");
      const f = d.features || d;
      const hibOn = Boolean(f.hibernation ?? f.hibernation_enabled);
      const fastOn = Boolean(f.fast_startup ?? f.fast_startup_enabled);
      const ultOn = Boolean(f.ultimate_plan ?? f.ultimate_performance_unlocked ?? f.ultimate_unlocked);

      const items = [
        {
          key: "hibernation",
          title: "Hibernación (hiberfil.sys)",
          desc: "Desactivarla libera varios GB de espacio en disco C:.",
          enabled: hibOn,
          canToggleOff: true
        },
        {
          key: "fast_startup",
          title: "Inicio Rápido (Fast Startup)",
          desc: "Acelera el arranque en frío de Windows (HiberbootEnabled).",
          enabled: fastOn,
          canToggleOff: true
        },
        {
          key: "ultimate_plan",
          title: "Plan Máximo Rendimiento (Ultimate Performance)",
          desc: "Desbloquea el esquema de energía oculto de estación de trabajo.",
          enabled: ultOn,
          canToggleOff: false
        }
      ];

      box.innerHTML = items.map(it => `
        <div class="sub-capsule">
          <div class="power-meta">
            <strong>${esc(it.title)}</strong>
            <span class="power-desc">${esc(it.desc)}</span>
          </div>
          <div class="row-actions">
            <span class="badge ${it.enabled ? "badge-emerald" : "badge-dim"}">${it.enabled ? "ACTIVO" : "INACTIVO"}</span>
            ${it.canToggleOff
              ? `<button type="button" class="btn btn-sm ${it.enabled ? "btn-amber" : "btn-emerald"}" data-power-feat="${it.key}" data-power-enable="${it.enabled ? "false" : "true"}">${it.enabled ? "Desactivar" : "Activar"}</button>`
              : `<button type="button" class="btn btn-sm btn-primary" data-power-feat="${it.key}" data-power-enable="true">${it.enabled ? "Re-aplicar" : "Desbloquear"}</button>`}
          </div>
        </div>`).join("");
    }

    async function togglePowerFeature(feature, enable) {
      if (feature === "hibernation") {
        const ok = await vkConfirm({
          title: enable ? "Activar Hibernación" : "Desactivar Hibernación",
          body: enable
            ? "Creará hiberfil.sys en disco C: para permitir hibernar Windows."
            : "Desactivará la hibernación y eliminará hiberfil.sys liberando varios GB en disco C:. Puedes reactivarla en 1 clic.",
          confirmText: enable ? "Activar" : "Desactivar"
        });
        if (!ok.confirmed) return;
      }
      const r = await api("/api/power/features", "POST", { feature, enable });
      toast(r.message || r.error || (r.ok ? "Configuración de energía actualizada." : "No se pudo aplicar el cambio."));
      loadPowerFeatures();
    }

    if ($id("btn-dns-bench")) $id("btn-dns-bench").addEventListener("click", () => withBusy("btn-dns-bench", runDnsBenchmark));
    if ($id("btn-dns-auto")) $id("btn-dns-auto").addEventListener("click", () => withBusy("btn-dns-auto", () => applyDnsPreset("auto")));
    if ($id("dns-bench-grid")) {
      $id("dns-bench-grid").addEventListener("click", e => {
        const b = e.target.closest("[data-dns-preset]");
        if (b) applyDnsPreset(b.dataset.dnsPreset);
      });
    }
    if ($id("btn-restore-list")) $id("btn-restore-list").addEventListener("click", () => withBusy("btn-restore-list", loadRestorePoints));
    if ($id("btn-restore-create")) $id("btn-restore-create").addEventListener("click", () => withBusy("btn-restore-create", createRestorePoint));
    if ($id("btn-specs-load")) $id("btn-specs-load").addEventListener("click", () => withBusy("btn-specs-load", loadSystemSpecs));
    if ($id("btn-specs-copy")) $id("btn-specs-copy").addEventListener("click", () => withBusy("btn-specs-copy", copySystemSpecs));
    if ($id("btn-power-load")) $id("btn-power-load").addEventListener("click", () => withBusy("btn-power-load", loadPowerFeatures));
    if ($id("power-features-box")) {
      $id("power-features-box").addEventListener("click", e => {
        const b = e.target.closest("[data-power-feat]");
        if (!b) return;
        togglePowerFeature(b.dataset.powerFeat, b.dataset.powerEnable === "true");
      });
    }

    // =====================================================================
    // v10.0: 15-ISLAND UX CONTROLS, EXPORTS, FILTERS, AI TEST & A11Y
    // =====================================================================
    function updateCleanerSelectedMb() {
      const badge = $id("clean-selected-badge");
      if (!badge) return;
      let totalMb = 0;
      document.querySelectorAll("#tree-container .sub-clean-chk:checked").forEach(chk => {
        totalMb += Number(chk.dataset.mb || 0);
      });
      badge.textContent = `${fmtSizeMb(totalMb)} seleccionados`;
    }

    if ($id("tree-container")) {
      $id("tree-container").addEventListener("change", e => {
        if (e.target.classList.contains("sub-clean-chk")) updateCleanerSelectedMb();
      });
    }
    if ($id("btn-clean-select-safe")) {
      $id("btn-clean-select-safe").addEventListener("click", () => {
        document.querySelectorAll("#tree-container .sub-clean-chk").forEach(chk => {
          if (!chk.disabled && chk.dataset.safe === "1") chk.checked = true;
        });
        updateCleanerSelectedMb();
        toast("☑ Cachés seguras seleccionadas.");
      });
    }

    if ($id("btn-telem-win")) {
      $id("btn-telem-win").addEventListener("click", () => {
        telemWindowSamples = telemWindowSamples === 120 ? 600 : 120;
        const targetLen = telemWindowSamples;
        [histCpu, histRam, histPing].forEach(arr => {
          while (arr.length < targetLen) arr.unshift(0);
          while (arr.length > targetLen) arr.shift();
        });
        $id("btn-telem-win").textContent = telemWindowSamples === 120 ? t("📈 Ventana: 2m") : t("📈 Ventana: 10m");
      });
    }
    if ($id("btn-telem-json")) {
      $id("btn-telem-json").addEventListener("click", () => {
        if (!lastTelemetry) return toast("Esperando primera muestra de telemetría...");
        exportSafeJson("valkyrie-telemetry.json", { exported_at: new Date().toISOString(), telemetry: lastTelemetry });
      });
    }
    if ($id("btn-telem-csv")) {
      $id("btn-telem-csv").addEventListener("click", () => {
        const rows = histCpu.map((c, i) => [i + 1, Number(c || 0).toFixed(1), Number(histRam[i] || 0).toFixed(1), Number(histPing[i] || 0).toFixed(1)]);
        exportSafeCsv("valkyrie-telemetry-history.csv", ["Sample", "CPU_Pct", "RAM_Pct", "Ping_ms"], rows);
      });
    }

    document.querySelectorAll(".th-sort[data-psort]").forEach(th => {
      th.addEventListener("click", () => {
        const key = th.dataset.psort;
        if (procSortKey === key) procSortDir *= -1;
        else { procSortKey = key; procSortDir = key === "name" ? 1 : -1; }
        renderProcesses();
      });
    });
    if ($id("btn-proc-csv")) {
      $id("btn-proc-csv").addEventListener("click", () => {
        exportSafeCsv("valkyrie-processes.csv", ["PID", "Name", "CPU_Pct", "RAM_MB", "GPU_Bound", "Path"],
          allProcs.map(p => [p.pid, p.name, Number(p.cpu_pct || 0).toFixed(1), Number(p.ram_mb || 0).toFixed(1), p.rx570_bound ? "GPU" : "Auto", p.exe_path || ""]));
      });
    }

    if ($id("startup-status-filter")) $id("startup-status-filter").addEventListener("change", renderStartups);
    if ($id("btn-startup-json")) {
      $id("btn-startup-json").addEventListener("click", () => {
        exportSafeJson("valkyrie-startups-backup.json", { exported_at: new Date().toISOString(), count: allStartups.length, items: allStartups });
      });
    }

    if ($id("net-apps-search")) $id("net-apps-search").addEventListener("input", () => renderNetworkView(lastNetData));
    if ($id("btn-dns-custom")) {
      $id("btn-dns-custom").addEventListener("click", () => withBusy("btn-dns-custom", async () => {
        const ip = (($id("dns-custom-ip") || {}).value || "").trim();
        if (!/^(\d{1,3}\.){3}\d{1,3}$/.test(ip) || ip.split(".").some(n => Number(n) > 255)) {
          return toast("⚠️ Ingresa una dirección IPv4 válida (ej: 1.1.1.1).");
        }
        const ok = await vkConfirm({
          title: `Aplicar DNS Custom → ${ip}`,
          body: `Configurará ${ip} como servidor DNS IPv4 en tu adaptador activo. Puedes revertir a Auto (DHCP) en 1 clic.`,
          confirmText: "Aplicar DNS"
        });
        if (!ok.confirmed) return;
        const r = await api("/api/dns/set", "POST", { preset: "custom", custom_ip: ip, primary: ip });
        toast(r.message || r.error || (r.ok ? `DNS custom ${ip} aplicado.` : "No se pudo aplicar DNS custom."));
      }));
    }

    if ($id("btn-apps-csv")) {
      $id("btn-apps-csv").addEventListener("click", () => {
        exportSafeCsv("valkyrie-apps.csv", ["Name", "Version", "InstallDate", "Publisher", "Drive", "Size_MB"],
          allApps.map(a => [a.name, a.version || "", a.install_date || "", a.publisher || "", a.drive || "", Number(a.size_mb || 0).toFixed(1)]));
      });
    }

    if ($id("disk-ext-filter")) $id("disk-ext-filter").addEventListener("change", renderDiskEntries);
    if ($id("btn-disk-giants-csv")) {
      $id("btn-disk-giants-csv").addEventListener("click", () => {
        const src = lastGiantsFiles.length ? lastGiantsFiles : ((currentDiskScan && currentDiskScan.entries) || []);
        if (!src.length) return toast("Primero escanea un disco o ejecuta Top 30 Gigantes.");
        exportSafeCsv("valkyrie-disk-giants.csv", ["Name", "Size_MB", "Path"],
          src.map(f => [f.name, Number(f.size_mb || 0).toFixed(2), f.path || ""]));
      });
    }

    if ($id("bb-search")) $id("bb-search").addEventListener("input", renderBlackboxEvents);
    if ($id("bb-sev-filter")) $id("bb-sev-filter").addEventListener("change", renderBlackboxEvents);
    if ($id("btn-bb-json")) {
      $id("btn-bb-json").addEventListener("click", () => {
        if (!lastBlackbox) return toast("Abre o actualiza la Caja Negra primero.");
        exportSafeJson("valkyrie-blackbox-forensic.json", { exported_at: new Date().toISOString(), blackbox: lastBlackbox });
      });
    }

    if ($id("btn-chat-clear")) {
      $id("btn-chat-clear").addEventListener("click", () => {
        const box = $id("chat-messages");
        if (!box) return;
        box.innerHTML = `<div class="chat-bubble bot"><div class="chat-meta">JARVIS × VALKYRIE // LISTO</div>Historial limpiado. Pregúntame lo que necesites sobre tu PC o cualquier juego.</div>`;
        toast("🗑 Historial del chat limpiado.");
      });
    }

    if ($id("games-search")) $id("games-search").addEventListener("input", renderGamesTable);
    if ($id("games-platform-filter")) $id("games-platform-filter").addEventListener("change", renderGamesTable);

    if ($id("sec-ports-search")) $id("sec-ports-search").addEventListener("input", renderSecurityPorts);
    if ($id("chk-sec-only-flagged")) $id("chk-sec-only-flagged").addEventListener("change", renderSecurityPorts);
    if ($id("btn-sec-ports-csv")) {
      $id("btn-sec-ports-csv").addEventListener("click", () => {
        exportSafeCsv("valkyrie-open-ports.csv", ["Port", "Address", "Process", "PID", "External", "Flagged"],
          allSecurityPorts.map(p => [p.port, p.address, p.process_name, p.pid, p.external_exposed ? "Yes" : "No", p.flagged ? "Yes" : "No"]));
      });
    }

    if ($id("chk-drivers-outdated")) $id("chk-drivers-outdated").addEventListener("change", renderDriversList);
    if ($id("reg-box")) {
      $id("reg-box").addEventListener("change", () => {
        const cnt = document.querySelectorAll("#reg-box input[type='checkbox']:checked").length;
        const b = $id("reg-selected-badge");
        if (b) b.textContent = cnt > 0 ? `${cnt} seleccionados · BACKUP .REG` : "BACKUP .REG";
      });
    }

    if ($id("hosts-search")) $id("hosts-search").addEventListener("input", () => renderHostsList());
    if ($id("usb-search")) $id("usb-search").addEventListener("input", renderUsbDevices);
    if ($id("chk-usb-errors")) $id("chk-usb-errors").addEventListener("change", renderUsbDevices);
    if ($id("btn-shield-json")) {
      $id("btn-shield-json").addEventListener("click", () => {
        exportSafeJson("valkyrie-shield-audit.json", {
          exported_at: new Date().toISOString(),
          hosts_count: allHostsEntries.length,
          hosts: allHostsEntries,
          usb_count: allUsbDevices.length,
          usb_devices: allUsbDevices
        });
      });
    }

    if ($id("chk-path-issues")) $id("chk-path-issues").addEventListener("change", () => renderPathEntries());

    if ($id("btn-cfg-export")) {
      $id("btn-cfg-export").addEventListener("click", () => {
        if (!currentSettings) return toast("Configuración aún no cargada.");
        const safeCfg = JSON.parse(JSON.stringify(currentSettings));
        if (safeCfg.ai && typeof safeCfg.ai.api_key === "string" && safeCfg.ai.api_key.startsWith("dpapi:")) {
          safeCfg.ai.api_key = "";
        }
        exportSafeJson("valkyrie-settings.json", safeCfg);
      });
    }
    if ($id("btn-cfg-import") && $id("inp-cfg-import")) {
      $id("btn-cfg-import").addEventListener("click", () => $id("inp-cfg-import").click());
      $id("inp-cfg-import").addEventListener("change", async e => {
        const file = e.target.files && e.target.files[0];
        if (!file) return;
        try {
          const text = await file.text();
          const parsed = JSON.parse(text);
          if (!parsed || typeof parsed !== "object") throw new Error("JSON inválido");
          const r = await api("/api/settings", "POST", parsed);
          toast(r.ok ? "✓ Configuración importada y aplicada." : `⚠️ ${r.error || "No se pudo importar."}`);
          if (r.ok && r.settings) {
            currentSettings = r.settings;
            syncSettingsForm();
            applyThemeVisuals(currentSettings.theme, currentSettings.custom_hex);
            applyPhaseAVisuals(currentSettings);
          }
        } catch (err) {
          toast(`⚠️ Error al importar JSON: ${err.message}`);
        } finally {
          e.target.value = "";
        }
      });
    }
    if ($id("btn-test-ai")) {
      $id("btn-test-ai").addEventListener("click", () => withBusy("btn-test-ai", async () => {
        const payload = {
          provider: ($id("sel-ai-provider") || {}).value || "auto",
          api_key: ($id("inp-ai-key") || {}).value || "",
          endpoint: ($id("inp-ai-endpoint") || {}).value || "",
          model: ($id("inp-ai-model") || {}).value || ""
        };
        const r = await api("/api/chat/test", "POST", payload);
        toast(r.ok ? `✅ ${r.message || "Conexión IA verificada."}` : `⚠️ ${r.error || r.message || "Error al probar IA."}`);
      }));
    }

    document.addEventListener("keydown", e => {
      if (e.key === "Escape") {
        const ob = $id("onboard-backdrop");
        if (ob && ob.classList.contains("open")) ob.classList.remove("open");
      }
    });
