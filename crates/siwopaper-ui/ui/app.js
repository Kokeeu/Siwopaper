const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const BUILTIN_SHADERS = [
  {
    id: "builtin-aurora",
    name: "Aurora Borealis",
    subtitle: "HLSL nativo · <1% GPU",
    preset: "aurora",
    source: { type: "shader_preset", preset: "aurora" },
    builtin: true,
  },
  {
    id: "builtin-nebula",
    name: "Deep Nebula",
    subtitle: "HLSL fBM · Fluido",
    preset: "nebula",
    source: { type: "shader_preset", preset: "nebula" },
    builtin: true,
  },
  {
    id: "builtin-pulse_grid",
    name: "Synth Pulse Grid",
    subtitle: "HLSL retro-wave",
    preset: "pulse_grid",
    source: { type: "shader_preset", preset: "pulse_grid" },
    builtin: true,
  },
];

let state = {
  daemonRunning: false,
  status: null,
  config: null,
  library: [],
  autostartEnabled: false,
  configDir: "",
  activeView: "all",
  selectedMonitor: 0,
  search: "",
};

let shaderAnimFrame = null;
let shaderCanvases = [];

function asciiBar(value, max, width = 10) {
  const ratio = max > 0 ? Math.max(0, Math.min(1, value / max)) : 0;
  const filled = Math.round(ratio * width);
  return `[${"▓".repeat(filled)}${"░".repeat(width - filled)}]`;
}

function toast(message, isError = false) {
  const stack = document.getElementById("toast-stack");
  const el = document.createElement("div");
  el.className = `toast${isError ? " error" : ""}`;
  el.textContent = `${isError ? "✕" : "✓"} ${message}`;
  stack.appendChild(el);
  setTimeout(() => {
    el.style.opacity = "0";
    el.style.transition = "opacity 0.22s ease";
    setTimeout(() => el.remove(), 240);
  }, 2800);
}

function formatBytes(bytes) {
  if (!bytes) return "";
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function shortSourceName(src) {
  if (!src) return "—";
  if (src.type === "shader_preset") {
    const p = BUILTIN_SHADERS.find((b) => b.preset === src.preset);
    return p ? p.name : src.preset;
  }
  if (src.type === "video") {
    const match = state.library.find(
      (x) => x.source.type === "video" && x.source.path.toLowerCase() === src.path.toLowerCase()
    );
    return match ? match.name : (src.path.split(/[\\/]/).pop() || "video");
  }
  return src.path.split(/[\\/]/).pop() || "custom.hlsl";
}

function activeLayout() {
  return state.status?.layout || state.config?.layout || "per_monitor";
}

function getMonitorsList() {
  if (state.status?.monitors && state.status.monitors.length > 0) {
    return state.status.monitors;
  }
  return [
    {
      index: 0,
      label: activeLayout() === "span_all" ? "Todos (Span)" : "Monitor 1 (Principal)",
      is_primary: true,
      position: [0, 0],
      resolution: [1920, 1080],
      source: state.config?.source || { type: "shader_preset", preset: "aurora" },
      paused: !state.daemonRunning,
      pause_reason: state.daemonRunning ? null : "Detenido",
      actual_fps: 0,
    },
  ];
}

function selectedMonitorObj() {
  const mons = getMonitorsList();
  const found = mons.find((m) => m.index === state.selectedMonitor);
  if (found) return found;
  state.selectedMonitor = mons[0]?.index ?? 0;
  return mons[0];
}

function isSourceActiveOnSelected(src) {
  const mon = selectedMonitorObj();
  const cur = mon?.source;
  if (!cur || !src || cur.type !== src.type) return false;
  if (src.type === "shader_preset") return cur.preset === src.preset;
  if (src.type === "video" || src.type === "custom_shader") {
    return (cur.path || "").toLowerCase() === (src.path || "").toLowerCase();
  }
  return false;
}

function getAllEntries() {
  const userEntries = state.library.map((item) => ({
    ...item,
    builtin: false,
  }));
  return [...userEntries, ...BUILTIN_SHADERS];
}

function updateCounts() {
  const all = getAllEntries();
  const videos = all.filter((e) => e.source.type === "video").length;
  const shaders = all.filter((e) => e.source.type !== "video").length;
  const favs = state.library.filter((e) => e.favorite).length;

  document.getElementById("count-all").textContent = `[${all.length}]`;
  document.getElementById("count-videos").textContent = `[${videos}]`;
  document.getElementById("count-shaders").textContent = `[${shaders}]`;
  document.getElementById("count-favorites").textContent = `[${favs}]`;
}

function renderMonitorsPanel() {
  const row = document.getElementById("ascii-monitors-row");
  const mons = getMonitorsList();
  const layout = activeLayout();

  document.querySelectorAll("#layout-switch button, #settings-layout-group button").forEach((b) => {
    const isAct = b.dataset.layout === layout;
    b.classList.toggle("active", isAct);
    if (b.parentElement?.id === "layout-switch") {
      const label = b.dataset.layout === "per_monitor" ? "independiente" : "span_todos";
      b.textContent = `[ ${isAct ? "●" : "○"} ${label} ]`;
    }
  });

  if (!mons.some((m) => m.index === state.selectedMonitor)) {
    state.selectedMonitor = mons[0]?.index ?? 0;
  }

  row.innerHTML = "";
  for (const mon of mons) {
    const isSel = mon.index === state.selectedMonitor;
    const card = document.createElement("div");
    card.className = `ascii-monitor-card${isSel ? " selected" : ""}`;

    const stateGlyph = !state.daemonRunning
      ? "○ OFF"
      : mon.paused
      ? `◐ ${mon.pause_reason || "PAUSA"}`
      : `● ${Math.round(mon.actual_fps)} FPS`;

    const primaryBadge = mon.is_primary ? "★ " : "";
    card.innerHTML = `
      <div class="ascii-monitor-screen">
        <div class="mon-top">
          <span>[M${mon.index + 1}] ${primaryBadge}${mon.is_primary && layout !== "span_all" ? "PRINCIPAL" : mon.label.toUpperCase()}</span>
        </div>
        <div class="mon-res">
          <span>${mon.resolution[0]}×${mon.resolution[1]}</span>
          <span>${stateGlyph}</span>
        </div>
        <div class="mon-src" title="${shortSourceName(mon.source)}">▸ ${shortSourceName(mon.source)}</div>
      </div>
      <div class="mon-stand">───┴───</div>
    `;

    card.addEventListener("click", () => {
      state.selectedMonitor = mon.index;
      renderMonitorsPanel();
      updateEngineHUD();
      renderGallery();
    });
    row.appendChild(card);
  }

  const sel = selectedMonitorObj();
  document.getElementById("target-hint").textContent =
    layout === "span_all"
      ? "▸ destino: [SPAN] Todos los monitores"
      : `▸ destino: [M${sel.index + 1}] ${sel.label} (${sel.resolution[0]}×${sel.resolution[1]})`;
}

function updateEngineHUD() {
  const dot = document.getElementById("engine-dot");
  const stateText = document.getElementById("engine-state-text");
  const fpsMeter = document.getElementById("engine-fps-meter");
  const miniMons = document.getElementById("engine-monitors-mini");
  const pauseBtn = document.getElementById("btn-pause-toggle");
  const daemonBtn = document.getElementById("btn-daemon-toggle");
  const modePill = document.getElementById("desktop-mode-pill");

  const dockBadge = document.getElementById("dock-type-badge");
  const dockTitle = document.getElementById("dock-title");
  const dockSub = document.getElementById("dock-sub");
  const dockPlay = document.getElementById("dock-play-btn");
  const dockMute = document.getElementById("dock-mute-btn");
  const dockVol = document.getElementById("dock-volume");

  const st = state.status;
  const cfg = state.config;
  const sel = selectedMonitorObj();

  if (!state.daemonRunning || !st) {
    dot.className = "status-glyph offline";
    dot.textContent = "○";
    stateText.textContent = "DETENIDO";
    fpsMeter.textContent = `FPS ${asciiBar(0, cfg?.fps_cap ?? 60, 10)} 0/${cfg?.fps_cap ?? 60}`;
    miniMons.innerHTML = `<div class="mini-mon-line">[M1] ○ motor inactivo</div>`;
    pauseBtn.disabled = true;
    pauseBtn.textContent = "[ ⏸ pausa ]";
    daemonBtn.textContent = "[ ▶ iniciar ]";
    daemonBtn.classList.remove("danger");
    modePill.textContent = "[ daemon offline ]";
    dockBadge.textContent = "[OFF]";
    dockTitle.textContent = "Motor inactivo";
    dockSub.textContent = "Haz clic en un fondo para encender el daemon";
    dockPlay.textContent = "▶";
  } else {
    pauseBtn.disabled = false;
    daemonBtn.textContent = "[ ■ stop ]";
    daemonBtn.classList.add("danger");

    if (st.paused) {
      dot.className = "status-glyph paused";
      dot.textContent = "◐";
      stateText.textContent = st.pause_reason ? `PAUSA · ${st.pause_reason}` : "PAUSADO";
      pauseBtn.textContent = "[ ▶ seguir ]";
      dockPlay.textContent = "▶";
    } else {
      dot.className = "status-glyph active";
      dot.textContent = "●";
      stateText.textContent = `ACTIVO · ${Math.round(st.actual_fps)} FPS`;
      pauseBtn.textContent = "[ ⏸ pausa ]";
      dockPlay.textContent = "⏸";
    }

    fpsMeter.textContent = `FPS ${asciiBar(st.actual_fps, st.fps_cap, 10)} ${Math.round(st.actual_fps)}/${st.fps_cap}`;
    modePill.textContent = `[ ${st.desktop_mode} ]`;

    miniMons.innerHTML = st.monitors
      .map((m) => {
        const g = m.paused ? "◐" : "●";
        const info = m.paused ? (m.pause_reason || "pausa") : `${Math.round(m.actual_fps)}fps`;
        return `<div class="mini-mon-line">[M${m.index + 1}] ${g} ${info} · ${shortSourceName(m.source)}</div>`;
      })
      .join("");

    const src = sel?.source || st.source;
    if (src.type === "video") {
      dockBadge.textContent = "[VIDEO·HW]";
      dockTitle.textContent = shortSourceName(src);
      dockSub.textContent = `M${sel.index + 1} · ${sel.paused ? "0% GPU (pausado)" : `${Math.round(sel.actual_fps)} FPS`} · ${src.fit.toUpperCase()}`;
    } else if (src.type === "shader_preset") {
      dockBadge.textContent = "[SHADER]";
      dockTitle.textContent = shortSourceName(src);
      dockSub.textContent = `M${sel.index + 1} · ${sel.paused ? "0% GPU (pausado)" : `${Math.round(sel.actual_fps)} FPS`} · HLSL nativo`;
    } else {
      dockBadge.textContent = "[HLSL]";
      dockTitle.textContent = shortSourceName(src);
      dockSub.textContent = `M${sel.index + 1} · ${sel.paused ? "0% GPU (pausado)" : `${Math.round(sel.actual_fps)} FPS`} · Personalizado`;
    }

    dockMute.textContent = st.muted ? "🔇" : "🔊";
    dockVol.value = Math.round(st.volume * 100);
  }

  // Sync Settings Controls
  const fpsCap = st?.fps_cap ?? cfg?.fps_cap ?? 60;
  document.querySelectorAll("#dock-fps-pills button, #fps-group button").forEach((b) => {
    b.classList.toggle("active", Number(b.dataset.fps) === fpsCap);
  });

  const activeFit =
    (sel?.source?.type === "video" && sel.source.fit) ||
    (cfg?.source?.type === "video" && cfg.source.fit) ||
    "cover";
  document.querySelectorAll("#fit-group button").forEach((b) => {
    b.classList.toggle("active", b.dataset.fit === activeFit);
  });

  const muted = st?.muted ?? cfg?.muted ?? true;
  const vol = Math.round((st?.volume ?? cfg?.volume ?? 0) * 100);
  const speed = cfg?.playback_rate ?? 1.0;

  document.getElementById("opt-autostart").checked = state.autostartEnabled;
  document.getElementById("opt-muted").checked = muted;
  document.getElementById("opt-volume").value = vol;
  document.getElementById("opt-volume-val").textContent = `${asciiBar(vol, 100, 10)} ${vol}%`;
  document.getElementById("opt-speed").value = speed;
  document.getElementById("opt-speed-val").textContent = `${asciiBar(speed - 0.25, 1.75, 10)} ${Number(speed).toFixed(2)}x`;

  const pol = st?.pause_policy ?? cfg?.pause_policy;
  if (pol) {
    document.getElementById("pol-fullscreen").checked = pol.pause_on_fullscreen;
    document.getElementById("pol-maximized").checked = pol.pause_on_maximized;
    document.getElementById("pol-battery-saver").checked = pol.pause_on_battery_saver;
    document.getElementById("pol-battery").checked = pol.pause_on_battery;
    document.getElementById("pol-session-lock").checked = pol.pause_on_session_lock;
  }

  if (state.configDir) {
    document.getElementById("config-dir-label").textContent = state.configDir;
  }
}

function renderGallery() {
  const grid = document.getElementById("wallpaper-grid");
  grid.innerHTML = "";
  shaderCanvases = [];

  const q = state.search.trim().toLowerCase();
  const entries = getAllEntries().filter((entry) => {
    if (state.activeView === "videos" && entry.source.type !== "video") return false;
    if (state.activeView === "shaders" && entry.source.type === "video") return false;
    if (state.activeView === "favorites" && !entry.favorite) return false;
    if (q && !entry.name.toLowerCase().includes(q)) return false;
    return true;
  });

  document.getElementById("gallery-count-label").textContent =
    entries.length === 1 ? "1 elemento" : `${entries.length} elementos`;

  if (entries.length === 0) {
    const empty = document.createElement("div");
    empty.className = "empty-state";
    empty.innerHTML = `
      <h3>[ vacío ]</h3>
      <p>Usa <strong>+ añadir_fondos</strong> o arrastra tus MP4 / WEBM / MKV / HLSL aquí.</p>
    `;
    grid.appendChild(empty);
    return;
  }

  for (const entry of entries) {
    const active = state.daemonRunning && isSourceActiveOnSelected(entry.source);
    const card = document.createElement("article");
    card.className = `wp-card${active ? " is-active" : ""}`;

    const thumb = document.createElement("div");
    thumb.className = "wp-thumb";

    if (entry.source.type === "shader_preset") {
      const canvas = document.createElement("canvas");
      canvas.width = 240;
      canvas.height = 135;
      thumb.appendChild(canvas);
      shaderCanvases.push({ canvas, preset: entry.source.preset });
    } else if (entry.source.type === "video") {
      const video = document.createElement("video");
      video.src = convertFileSrc(entry.source.path);
      video.muted = true;
      video.loop = true;
      video.playsInline = true;
      video.preload = "metadata";
      video.addEventListener("loadeddata", () => {
        try {
          if (video.duration > 1.0) video.currentTime = 0.5;
        } catch (_) {}
      });
      card.addEventListener("mouseenter", () => {
        video.play().catch(() => {});
      });
      card.addEventListener("mouseleave", () => {
        video.pause();
      });
      thumb.appendChild(video);
    } else {
      const ph = document.createElement("div");
      ph.className = "wp-shader-placeholder";
      ph.innerHTML = `<div>╭── HLSL ──╮<br/>│  ps_5_0  │<br/>╰──────────╯</div>`;
      thumb.appendChild(ph);
    }

    const badges = document.createElement("div");
    badges.className = "wp-badges";
    if (active) {
      const act = document.createElement("span");
      act.className = "badge active-pill";
      act.textContent = `● M${state.selectedMonitor + 1}`;
      badges.appendChild(act);
    }
    const kindBadge = document.createElement("span");
    kindBadge.className = "badge";
    if (entry.source.type === "video") {
      const ext = (entry.source.path.split(".").pop() || "VID").toUpperCase();
      kindBadge.textContent = `[${ext}·DXVA]`;
    } else if (entry.source.type === "shader_preset") {
      kindBadge.textContent = "[SHADER]";
    } else {
      kindBadge.textContent = "[HLSL]";
    }
    badges.appendChild(kindBadge);
    thumb.appendChild(badges);

    if (!entry.builtin) {
      const tools = document.createElement("div");
      tools.className = `wp-card-tools${entry.favorite ? " has-fav" : ""}`;

      const favBtn = document.createElement("button");
      favBtn.className = `card-tool-btn${entry.favorite ? " fav-on" : ""}`;
      favBtn.title = entry.favorite ? "Quitar favorito" : "Favorito";
      favBtn.textContent = "★";
      favBtn.addEventListener("click", async (ev) => {
        ev.stopPropagation();
        state.library = await invoke("toggle_favorite", { id: entry.id });
        updateCounts();
        renderGallery();
      });

      const delBtn = document.createElement("button");
      delBtn.className = "card-tool-btn del";
      delBtn.title = "Quitar de la biblioteca (no borra tu archivo)";
      delBtn.textContent = "✕";
      delBtn.addEventListener("click", async (ev) => {
        ev.stopPropagation();
        state.library = await invoke("remove_wallpaper", { id: entry.id });
        updateCounts();
        renderGallery();
        toast(`Quitado: ${entry.name}`);
      });

      tools.appendChild(favBtn);
      tools.appendChild(delBtn);
      thumb.appendChild(tools);
    }

    const body = document.createElement("div");
    body.className = "wp-body";

    const info = document.createElement("div");
    info.className = "wp-info";
    const nameEl = document.createElement("div");
    nameEl.className = "wp-name";
    nameEl.textContent = entry.name;
    nameEl.title = entry.name;

    const metaEl = document.createElement("div");
    metaEl.className = "wp-meta";
    if (entry.builtin) {
      metaEl.textContent = entry.subtitle;
    } else if (entry.source.type === "video") {
      const sz = formatBytes(entry.file_size_bytes);
      metaEl.textContent = sz ? `zero-copy · ${sz}` : "zero-copy gpu";
    } else {
      metaEl.textContent = entry.source.path;
    }

    info.appendChild(nameEl);
    info.appendChild(metaEl);

    const hint = document.createElement("span");
    hint.className = "wp-apply-hint";
    hint.textContent = active ? "[activo]" : "[aplicar ▸]";

    body.appendChild(info);
    body.appendChild(hint);

    card.appendChild(thumb);
    card.appendChild(body);
    card.addEventListener("click", () => applyEntry(entry));
    grid.appendChild(card);
  }

  startShaderPreviewLoop();
}

function startShaderPreviewLoop() {
  if (shaderAnimFrame) cancelAnimationFrame(shaderAnimFrame);
  if (shaderCanvases.length === 0) return;

  let lastDraw = 0;
  function tick(ts) {
    if (ts - lastDraw >= 66) {
      lastDraw = ts;
      const t = ts * 0.001;
      for (const { canvas, preset } of shaderCanvases) {
        const ctx = canvas.getContext("2d");
        const w = canvas.width;
        const h = canvas.height;
        if (preset === "aurora") {
          const g = ctx.createLinearGradient(0, 0, 0, h);
          g.addColorStop(0, "#050b18");
          g.addColorStop(1, "#0b1a30");
          ctx.fillStyle = g;
          ctx.fillRect(0, 0, w, h);

          for (let i = 0; i < 3; i++) {
            const colors = ["rgba(16,225,158,0.42)", "rgba(46,133,250,0.36)", "rgba(158,64,235,0.28)"];
            ctx.beginPath();
            for (let x = 0; x <= w; x += 12) {
              const y =
                h * (0.36 + i * 0.14) +
                Math.sin(x * 0.025 + t * (1.1 + i * 0.35) + i * 1.7) * 18;
              if (x === 0) ctx.moveTo(x, y);
              else ctx.lineTo(x, y);
            }
            ctx.lineWidth = 22;
            ctx.strokeStyle = colors[i];
            ctx.stroke();
          }
        } else if (preset === "nebula") {
          ctx.fillStyle = "#080612";
          ctx.fillRect(0, 0, w, h);
          const orbs = [
            { x: 0.3 + Math.sin(t * 0.5) * 0.15, y: 0.45 + Math.cos(t * 0.4) * 0.12, r: 95, c: "rgba(32,88,210,0.55)" },
            { x: 0.68 + Math.cos(t * 0.45) * 0.14, y: 0.52 + Math.sin(t * 0.35) * 0.12, r: 90, c: "rgba(180,45,148,0.5)" },
            { x: 0.5 + Math.sin(t * 0.3) * 0.18, y: 0.35, r: 70, c: "rgba(248,145,72,0.34)" },
          ];
          for (const o of orbs) {
            const rg = ctx.createRadialGradient(o.x * w, o.y * h, 4, o.x * w, o.y * h, o.r);
            rg.addColorStop(0, o.c);
            rg.addColorStop(1, "rgba(0,0,0,0)");
            ctx.fillStyle = rg;
            ctx.fillRect(0, 0, w, h);
          }
        } else {
          const sky = ctx.createLinearGradient(0, 0, 0, h * 0.55);
          sky.addColorStop(0, "#050714");
          sky.addColorStop(1, "#1c0e38");
          ctx.fillStyle = sky;
          ctx.fillRect(0, 0, w, h);

          const sunG = ctx.createLinearGradient(0, h * 0.18, 0, h * 0.56);
          sunG.addColorStop(0, "#ffcf4a");
          sunG.addColorStop(1, "#ff388c");
          ctx.beginPath();
          ctx.arc(w * 0.5, h * 0.42, 26, 0, Math.PI * 2);
          ctx.fillStyle = sunG;
          ctx.fill();

          ctx.fillStyle = "#080614";
          ctx.fillRect(0, h * 0.52, w, h * 0.48);

          ctx.strokeStyle = "rgba(20, 218, 250, 0.52)";
          ctx.lineWidth = 1;
          for (let i = -5; i <= 5; i++) {
            ctx.beginPath();
            ctx.moveTo(w * 0.5 + i * 10, h * 0.52);
            ctx.lineTo(w * 0.5 + i * 48, h);
            ctx.stroke();
          }
          const offset = (t * 24) % 14;
          for (let j = 0; j < 7; j++) {
            const p = (j * 14 + offset) / 98;
            const y = h * 0.52 + p * p * (h * 0.48);
            ctx.beginPath();
            ctx.moveTo(0, y);
            ctx.lineTo(w, y);
            ctx.stroke();
          }
        }
      }
    }
    shaderAnimFrame = requestAnimationFrame(tick);
  }
  shaderAnimFrame = requestAnimationFrame(tick);
}

async function applyEntry(entry) {
  const monitor = activeLayout() === "span_all" ? 0 : state.selectedMonitor;
  try {
    let status;
    if (entry.source.type === "shader_preset") {
      status = await invoke("apply_shader_preset", { preset: entry.source.preset, monitor });
    } else if (entry.source.type === "custom_shader") {
      status = await invoke("apply_custom_shader", { path: entry.source.path, monitor });
    } else {
      const sel = selectedMonitorObj();
      const fit =
        (sel?.source?.type === "video" && sel.source.fit) || entry.source.fit || "cover";
      status = await invoke("apply_video", { path: entry.source.path, fit, monitor });
    }
    state.status = status;
    state.daemonRunning = true;
    renderMonitorsPanel();
    updateEngineHUD();
    renderGallery();
    toast(`[M${monitor + 1}] ${entry.name}`);
  } catch (err) {
    toast(String(err), true);
  }
}

async function importViaDialog() {
  try {
    const res = await invoke("pick_wallpapers_dialog");
    handleImportResult(res);
  } catch (err) {
    toast(String(err), true);
  }
}

function handleImportResult(res) {
  if (!res) return;
  state.library = res.items || state.library;
  updateCounts();
  renderGallery();
  if (res.added > 0) {
    toast(res.added === 1 ? "1 fondo importado" : `${res.added} fondos importados`);
  }
  if (res.errors && res.errors.length > 0) {
    toast(res.errors[0], true);
  }
}

async function refreshState(renderCards = false) {
  try {
    const snap = await invoke("get_state");
    const prevKey = JSON.stringify(state.status?.monitors?.map((m) => m.source));
    state.daemonRunning = snap.daemon_running;
    state.status = snap.status;
    state.config = snap.config;
    state.library = snap.library;
    state.autostartEnabled = snap.autostart_enabled;
    state.configDir = snap.config_dir;

    updateCounts();
    renderMonitorsPanel();
    updateEngineHUD();
    const nextKey = JSON.stringify(snap.status?.monitors?.map((m) => m.source));
    if (renderCards || prevKey !== nextKey) {
      renderGallery();
    }
  } catch (err) {
    console.error("get_state failed:", err);
  }
}

function switchView(view) {
  state.activeView = view;
  document.querySelectorAll(".nav-item").forEach((b) => {
    b.classList.toggle("active", b.dataset.view === view);
  });

  const isSettings = view === "settings";
  document.getElementById("view-gallery").classList.toggle("hidden", isSettings);
  document.getElementById("view-settings").classList.toggle("hidden", !isSettings);
  document.getElementById("search-wrap").classList.toggle("hidden", isSettings);

  const titles = {
    all: "biblioteca",
    videos: "videos_hw",
    shaders: "shaders_hlsl",
    favorites: "favoritos",
    settings: "ajustes_sistema",
  };
  document.getElementById("view-title").textContent = titles[view] || "siwopaper";
  if (!isSettings) {
    renderMonitorsPanel();
    renderGallery();
  }
}

function wireEvents() {
  document.querySelectorAll(".nav-item").forEach((btn) => {
    btn.addEventListener("click", () => switchView(btn.dataset.view));
  });

  document.getElementById("search-input").addEventListener("input", (e) => {
    state.search = e.target.value;
    renderGallery();
  });

  document.getElementById("btn-add-wallpapers").addEventListener("click", importViaDialog);
  document.getElementById("btn-add-inline").addEventListener("click", importViaDialog);

  const handleLayoutSwitch = async (layout) => {
    try {
      state.status = await invoke("set_layout", { layout });
      state.daemonRunning = true;
      state.selectedMonitor = 0;
      renderMonitorsPanel();
      updateEngineHUD();
      renderGallery();
      toast(layout === "span_all" ? "Modo Span (todos los monitores)" : "Modo independiente por monitor");
    } catch (err) {
      toast(String(err), true);
    }
  };

  document.querySelectorAll("#layout-switch button, #settings-layout-group button").forEach((btn) => {
    btn.addEventListener("click", () => handleLayoutSwitch(btn.dataset.layout));
  });

  document.getElementById("opt-autostart").addEventListener("change", async (e) => {
    const enabled = e.target.checked;
    try {
      state.autostartEnabled = await invoke("set_autostart", { enabled });
      updateEngineHUD();
      toast(
        state.autostartEnabled
          ? "Inicio automático con Windows activado"
          : "Inicio automático con Windows desactivado"
      );
    } catch (err) {
      e.target.checked = !enabled;
      toast(String(err), true);
    }
  });

  const doTogglePause = async () => {
    try {
      if (!state.daemonRunning) {
        state.status = await invoke("start_daemon");
        state.daemonRunning = true;
      } else {
        state.status = await invoke("toggle_pause");
      }
      renderMonitorsPanel();
      updateEngineHUD();
    } catch (err) {
      toast(String(err), true);
    }
  };

  document.getElementById("btn-pause-toggle").addEventListener("click", doTogglePause);
  document.getElementById("dock-play-btn").addEventListener("click", doTogglePause);

  document.getElementById("btn-daemon-toggle").addEventListener("click", async () => {
    try {
      if (state.daemonRunning) {
        const msg = await invoke("stop_daemon");
        state.daemonRunning = false;
        state.status = null;
        renderMonitorsPanel();
        updateEngineHUD();
        renderGallery();
        toast(msg);
      } else {
        toast("Iniciando daemon Siwopaper...");
        state.status = await invoke("start_daemon");
        state.daemonRunning = true;
        renderMonitorsPanel();
        updateEngineHUD();
        renderGallery();
        toast("Daemon activo detrás de los íconos");
      }
    } catch (err) {
      toast(String(err), true);
    }
  });

  document.querySelectorAll("#fps-group button, #dock-fps-pills button").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const fps = Number(btn.dataset.fps);
      try {
        state.status = await invoke("set_fps", { fps });
        updateEngineHUD();
        toast(`Límite FPS: ${fps}`);
      } catch (err) {
        toast(String(err), true);
      }
    });
  });

  document.querySelectorAll("#fit-group button").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const fit = btn.dataset.fit;
      try {
        state.status = await invoke("set_fit_mode", { fit, monitor: state.selectedMonitor });
        updateEngineHUD();
        toast(`Ajuste [M${state.selectedMonitor + 1}]: ${fit}`);
      } catch (err) {
        toast(String(err), true);
      }
    });
  });

  const handleMute = async (muted) => {
    try {
      state.status = await invoke("set_muted", { muted });
      updateEngineHUD();
    } catch (err) {
      toast(String(err), true);
    }
  };

  document.getElementById("opt-muted").addEventListener("change", (e) => handleMute(e.target.checked));
  document.getElementById("dock-mute-btn").addEventListener("click", () => {
    const curMuted = state.status?.muted ?? state.config?.muted ?? true;
    handleMute(!curMuted);
  });

  const handleVolume = async (pct) => {
    try {
      state.status = await invoke("set_volume", { volume: pct / 100 });
      updateEngineHUD();
    } catch (_) {}
  };

  document.getElementById("opt-volume").addEventListener("input", (e) => {
    const v = Number(e.target.value);
    document.getElementById("opt-volume-val").textContent = `${asciiBar(v, 100, 10)} ${v}%`;
  });
  document.getElementById("opt-volume").addEventListener("change", (e) => handleVolume(Number(e.target.value)));
  document.getElementById("dock-volume").addEventListener("change", (e) => handleVolume(Number(e.target.value)));

  document.getElementById("opt-speed").addEventListener("input", (e) => {
    const s = Number(e.target.value);
    document.getElementById("opt-speed-val").textContent = `${asciiBar(s - 0.25, 1.75, 10)} ${s.toFixed(2)}x`;
  });
  document.getElementById("opt-speed").addEventListener("change", async (e) => {
    try {
      state.status = await invoke("set_speed", { rate: Number(e.target.value) });
      updateEngineHUD();
    } catch (err) {
      toast(String(err), true);
    }
  });

  const pushPolicy = async () => {
    const policy = {
      pause_on_fullscreen: document.getElementById("pol-fullscreen").checked,
      pause_on_maximized: document.getElementById("pol-maximized").checked,
      pause_on_battery_saver: document.getElementById("pol-battery-saver").checked,
      pause_on_battery: document.getElementById("pol-battery").checked,
      pause_on_session_lock: document.getElementById("pol-session-lock").checked,
    };
    try {
      state.status = await invoke("set_pause_policy", { policy });
      renderMonitorsPanel();
      updateEngineHUD();
    } catch (err) {
      toast(String(err), true);
    }
  };

  ["pol-fullscreen", "pol-maximized", "pol-battery-saver", "pol-battery", "pol-session-lock"].forEach(
    (id) => document.getElementById(id).addEventListener("change", pushPolicy)
  );

  document.getElementById("btn-open-config").addEventListener("click", async () => {
    try {
      await invoke("open_config_folder");
    } catch (err) {
      toast(String(err), true);
    }
  });
}

async function init() {
  wireEvents();

  await listen("siwopaper://drag-hover", (event) => {
    document.getElementById("drag-overlay").classList.toggle("hidden", !event.payload);
  });
  await listen("siwopaper://library-updated", (event) => {
    handleImportResult(event.payload);
  });

  await refreshState(true);
  setInterval(() => refreshState(false), 2000);
}

init();
