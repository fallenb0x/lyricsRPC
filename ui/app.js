(function () {
  "use strict";

  const invoke = window.__TAURI__?.core?.invoke || null;
  const listen = window.__TAURI__?.event?.listen || null;

  const $ = (id) => document.getElementById(id);

  const state = {
    playback: null,
    discord: null,
    settings: null,
    autostart: false,
    hotkeyErrors: {},
    viewMode: localStorage.getItem("lyricsrpc_view_mode") || "full",
    seeking: false,
    lastProgressBase: 0,
    lastProgressAt: performance.now(),
    lastImage: "",
    diagTimer: 0,
    wizStep: 1,
    wizShownAuto: false,
    previewCount: 2,
    wizPreviewCount: 2,
  };

  const DEFAULT_FMT = {
    name: "{song_name} — {lyrics}",
    details: "{song_name} — {song_author}",
    state: "{lyrics}",
  };

  let lastCfgFmtInput = null;
  let lastWizFmtInput = null;

  function joinLinesSmart(lines) {
    let out = "";
    for (let i = 0; i < lines.length; i++) {
      if (i > 0) out += /[.,!?;]$/.test(out) ? " " : ", ";
      out += lines[i];
    }
    return out;
  }

  function splitLinesBalanced(lines) {
    if (!lines.length) return ["", ""];
    if (lines.length === 1) return [lines[0], ""];
    if (lines.length === 2) return [lines[0], lines[1]];
    let best = null;
    for (let k = 1; k < lines.length; k++) {
      const top = joinLinesSmart(lines.slice(0, k));
      const bot = joinLinesSmart(lines.slice(k));
      const diff = Math.abs(top.length - bot.length);
      const mx = Math.max(top.length, bot.length);
      if (!best || diff < best.diff || (diff === best.diff && mx < best.mx)) {
        best = { diff, mx, top, bot };
      }
    }
    return [best.top, best.bot];
  }

  function formatTemplateCtx(template, ctx) {
    if (!template) return "";
    const map = [
      ["{song_name}", ctx.songName || ""],
      ["{song_author}", ctx.songAuthor || ""],
      ["{album}", ctx.album || ""],
      ["{lyrics_rest}", ctx.lyricsRest || ""],
      ["{lyrics}", ctx.lyrics || ""],
      ["{lyric_1}", ctx.lyric1 || ""],
      ["{lyric_2}", ctx.lyric2 || ""],
      ["{lyric_3}", ctx.lyric3 || ""],
      ["{lyric_4}", ctx.lyric4 || ""],
    ];
    let out = "";
    let rest = template;
    while (true) {
      const open = rest.indexOf("{");
      if (open < 0) {
        out += rest;
        break;
      }
      out += rest.slice(0, open);
      const tail = rest.slice(open);
      const hit = map.find(([tok]) => tail.startsWith(tok));
      if (hit) {
        out += hit[1];
        rest = tail.slice(hit[0].length);
      } else {
        out += "{";
        rest = tail.slice(1);
      }
    }
    return out.replace(/[\s\-_–—·/|]+$/, "").trim();
  }

  function renderCardPreview(prefix, count, nameTmpl, detTmpl, stTmpl) {
    const samples = {
      1: ["Italiana mobster"],
      2: ["Italiana mobster", "looking so precious, uh"],
    };
    const lines = samples[count] || samples[2];
    const song = state.playback?.songName || "Kill V. Maim";
    const artist = state.playback?.songAuthor || "Michi Mochievee";
    const album = state.playback?.albumTitle || "Art Angels";

    const ctx = {
      songName: song,
      songAuthor: artist,
      album,
      lyrics: joinLinesSmart(lines),
      lyricsRest: lines.length > 1 ? joinLinesSmart(lines.slice(1)) : "",
      lyric1: lines[0] || "",
      lyric2: lines[1] || "",
      lyric3: "",
      lyric4: "",
    };

    const nameOut = formatTemplateCtx(nameTmpl, ctx);
    $(`${prefix}dcm-name`).textContent = nameOut ? `Słucha ${nameOut}` : "";
    $(`${prefix}dcm-details`).textContent = formatTemplateCtx(detTmpl, ctx);

    const stEl = $(`${prefix}dcm-state`);
    const ltEl = $(`${prefix}dcm-large-text`);
    stEl.innerHTML = "";
    ltEl.textContent = "";

    if (lines.length >= 2) {
      const [top, bot] = splitLinesBalanced(lines);
      const stOut = stTmpl.includes("{lyrics}") ? formatTemplateCtx(stTmpl, { ...ctx, lyrics: top }) : top;
      const d = document.createElement("div");
      d.textContent = stOut;
      stEl.appendChild(d);
      ltEl.textContent = bot;
    } else {
      const stRaw = formatTemplateCtx(stTmpl, ctx);
      if (stRaw) {
        const d = document.createElement("div");
        d.textContent = stRaw;
        stEl.appendChild(d);
      }
      ltEl.textContent = album;
    }
  }

  function updateDiscordPreview() {
    renderCardPreview(
      "",
      state.previewCount,
      $("cfg-fmt-name").value,
      $("cfg-fmt-details").value,
      $("cfg-fmt-state").value
    );
  }

  function updateWizardPreview() {
    renderCardPreview(
      "wiz-",
      state.wizPreviewCount,
      $("wiz-fmt-name").value,
      $("wiz-fmt-details").value,
      $("wiz-fmt-state").value
    );
  }

  function insertTokenAtCursor(input, token) {
    if (!input) return;
    const start = typeof input.selectionStart === "number" ? input.selectionStart : input.value.length;
    const end = typeof input.selectionEnd === "number" ? input.selectionEnd : start;
    input.value = input.value.slice(0, start) + token + input.value.slice(end);
    const nextPos = start + token.length;
    input.focus();
    input.setSelectionRange(nextPos, nextPos);
  }

  function displayArtworkUrl(p) {
    if (!p) return "";
    if (invoke) return p.localArtworkUrl || p.imageUrl || "";
    if (p.hasSmtcArtwork && p.artworkEtag) {
      return `/api/artwork?v=${encodeURIComponent(p.artworkEtag)}`;
    }
    return p.imageUrl || "";
  }

  function hasPolishAltGrConflict(combo) {
    if (!combo) return false;
    const parts = combo.split("+").map((x) => x.trim().toLowerCase()).filter(Boolean);
    const hasCtrl = parts.includes("ctrl") || parts.includes("control");
    const hasAlt = parts.includes("alt");
    const hasWin = parts.includes("win") || parts.includes("super") || parts.includes("windows");
    const key = parts.find((p) => !["ctrl", "control", "alt", "shift", "win", "super", "windows"].includes(p));
    return hasCtrl && hasAlt && !hasWin && !!key && /^[a-z]$/.test(key);
  }

  function updateAltGrWarning() {
    const combos = [
      ["Overlay", $("hk-overlay").value],
      ["Mini Player", $("hk-mini").value],
      ["Pauza RPC", $("hk-toggle-rpc").value],
      ["Następny utwór", $("hk-skip").value],
    ];
    const hits = combos.filter(([, c]) => hasPolishAltGrConflict(c));
    const el = $("hk-altgr-warn");
    if (hits.length) {
      el.textContent = `⚠ Uwaga na konflikt z polskim AltGr (ś, ó, ń, ć, ą, ę, ł, ż, ź): ${hits.map(([n, c]) => `${n} (${c})`).join(", ")}. Zalecane: Ctrl+Shift+F9–F12.`;
      el.classList.remove("hidden");
    } else {
      el.classList.add("hidden");
    }
  }

  const sheet = new window.LyricsSheet($("lyrics-sheet-container"));

  function toast(msg) {
    const el = $("toast");
    el.textContent = msg;
    el.classList.remove("hidden");
    clearTimeout(toast._t);
    toast._t = setTimeout(() => el.classList.add("hidden"), 2400);
  }

  function fmtTime(ms) {
    const s = Math.max(0, Math.floor((ms || 0) / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  function fmtDurationLong(ms) {
    const s = Math.max(0, Math.floor((ms || 0) / 1000));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    return h > 0 ? `${h}h ${m}m` : `${m}m`;
  }

  function estProgressMs() {
    const p = state.playback;
    if (!p) return 0;
    let pos = state.lastProgressBase;
    if (p.active) pos += performance.now() - state.lastProgressAt;
    if (p.durationMs > 0) pos = Math.min(pos, p.durationMs);
    return Math.max(0, pos);
  }

  async function api(cmd, args, httpUrl, httpOpts) {
    if (invoke) return invoke(cmd, args || {});
    const res = await fetch(httpUrl, httpOpts);
    if (!res.ok) throw new Error(await res.text());
    return res.json();
  }

  async function savePatch(patch) {
    try {
      const res = await api(
        "save_settings",
        { patch },
        "/api/settings",
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(patch),
        }
      );
      if (res.settings) applySettings(res.settings, res.hotkeyErrors || {});
      return res;
    } catch (e) {
      toast(`Błąd zapisu: ${e}`);
      return null;
    }
  }

  function applyThemeAndPalette() {
    const ui = state.settings?.ui || {};
    const dark = ui.theme !== "light";
    document.documentElement.classList.toggle("light", !dark);

    const perf = ui.performanceMode || "auto";
    document.documentElement.classList.toggle("perf-fast", perf === "fast");

    const boost = Number(ui.fontSizeBoost) || 0;
    document.documentElement.style.setProperty("--lyric-boost", `${boost}px`);
    if (ui.fontFamily && ui.fontFamily.trim()) {
      document.documentElement.style.setProperty(
        "--app-font",
        `"${ui.fontFamily.trim()}", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif`
      );
    } else {
      document.documentElement.style.removeProperty("--app-font");
    }

    const pal = state.playback?.palette;
    const dispUrl = displayArtworkUrl(state.playback);
    const useTint = ui.albumTint !== false && pal && (pal.url === dispUrl || pal.url === state.playback?.imageUrl || pal.url === state.playback?.localArtworkUrl);
    const accent = useTint
      ? (dark ? pal.accent : pal.accentLight)
      : (ui.accentColor || "#1db954");
    document.documentElement.style.setProperty("--accent", accent);

    if (useTint) {
      const blobs = dark ? pal.blobs : pal.blobsLight;
      document.documentElement.style.setProperty("--blob1", blobs[0] || "#1f3b2c");
      document.documentElement.style.setProperty("--blob2", blobs[1] || "#1d2d4a");
      document.documentElement.style.setProperty("--blob3", blobs[2] || "#3a233d");
    }
  }

  function applySettings(s, hkErrors) {
    if (!s) return;
    state.settings = s;
    if (hkErrors) state.hotkeyErrors = hkErrors;

    const d = s.discord || {};
    $("cfg-enabled").checked = !!d.enabled;
    $("cfg-client-id").value = d.clientId || "";
    $("cfg-timestamps").checked = d.showTimestamps !== false;
    $("cfg-album-art").checked = d.showAlbumArt !== false;
    $("cfg-paused-status").checked = !!d.showPausedStatus;
    $("cfg-custom-image").value = d.customLargeImage || "";
    $("cfg-instrumental").value = d.instrumentalText || "♪ • • • ♪";
    $("cfg-fmt-name").value = d.format?.name || DEFAULT_FMT.name;
    $("cfg-fmt-details").value = d.format?.details || DEFAULT_FMT.details;
    $("cfg-fmt-state").value = d.format?.state || DEFAULT_FMT.state;
    $("cfg-blacklist").value = Array.isArray(d.blacklist) ? d.blacklist.join("\n") : "";
    updateDiscordPreview();

    const m = s.mini || {};
    $("mini-enabled").checked = !!m.enabled;
    $("mini-locked").checked = !!m.locked;
    $("mini-fade").checked = m.fadeOnIdle !== false;
    $("btn-quick-mini").classList.toggle("active", !!m.enabled);

    const o = s.overlay || {};
    $("ov-enabled").checked = !!o.enabled;
    $("ov-locked").checked = o.locked !== false;
    $("ov-next").checked = o.showNextLine !== false;
    $("ov-size").value = o.fontSize ?? 30;
    $("ov-size-lbl").textContent = `${o.fontSize ?? 30} px`;
    $("ov-opacity").value = o.opacity ?? 100;
    $("ov-opacity-lbl").textContent = `${o.opacity ?? 100}%`;
    $("ov-align").value = o.align || "center";
    $("btn-quick-overlay").classList.toggle("active", !!o.enabled);

    const u = s.ui || {};
    $("ui-theme").value = u.theme || "dark";
    $("ui-accent").value = u.accentColor || "#1db954";
    $("ui-tint").checked = u.albumTint !== false;
    $("ui-font").value = u.fontFamily || "";
    $("ui-perf").value = u.performanceMode || "auto";
    $("ui-boost").value = u.fontSizeBoost ?? 0;
    $("ui-boost-lbl").textContent = `${u.fontSizeBoost ?? 0} px`;

    const gOff = s.timing?.globalOffsetMs ?? 0;
    $("off-global").value = gOff;
    $("off-global-lbl").textContent = `${gOff} ms`;

    const h = s.hotkeys || {};
    $("hk-master-enabled").checked = !!s.hotkeysEnabled;
    $("hk-overlay-on").checked = !!h.overlayEnabled;
    $("hk-overlay").value = h.overlay || "ctrl+shift+f9";
    $("hk-mini-on").checked = !!h.miniEnabled;
    $("hk-mini").value = h.mini || "ctrl+shift+f10";
    $("hk-toggle-rpc-on").checked = !!h.toggleRpcEnabled;
    $("hk-toggle-rpc").value = h.toggleRpc || "ctrl+shift+f11";
    $("hk-skip-on").checked = !!h.skipEnabled;
    $("hk-skip").value = h.skip || "ctrl+shift+f12";
    updateAltGrWarning();
    const errList = Object.entries(state.hotkeyErrors || {}).map(([k, v]) => `${k}: ${v}`);
    $("hk-errors").textContent = errList.join(" · ");

    const hasMigratedId = !!(s.discord?.clientId && s.discord.clientId.trim());
    $("wizard-banner").classList.toggle("hidden", !!s.setupCompleted || !hasMigratedId);

    applyThemeAndPalette();
  }

  function applyDiscord(d) {
    state.discord = d;
    const chip = $("chip-discord");
    chip.classList.toggle("ok", !!d?.ready);
    chip.classList.toggle("warn", !d?.ready && !!d?.status);
    chip.querySelector("span").textContent = d?.ready ? "Discord OK" : "Discord";
    chip.title = d?.status || "Rozłączony";
  }

  function applyPlayback(p) {
    state.playback = p;
    state.lastProgressBase = p.progressMs || 0;
    state.lastProgressAt = performance.now();

    const sp = $("chip-spotify");
    sp.classList.toggle("ok", !!p.active);
    sp.classList.toggle("warn", !p.active && !!p.songName);
    sp.querySelector("span").textContent = p.active ? "Gra" : p.songName ? "Pauza" : "Spotify";

    const d = p.diagnostics || { rateUsed: 0, rateLimit: 5 };
    const b = $("chip-budget");
    b.textContent = `${d.rateUsed}/${d.rateLimit}`;
    b.classList.toggle("full", d.rateUsed >= d.rateLimit);

    $("now-title").textContent = p.songName || "Brak odtwarzania";
    $("now-artist").textContent = p.songAuthor || "Uruchom Spotify, aby rozpocząć";
    $("now-album").textContent = p.albumTitle || "";
    $("badge-source").textContent = p.source || "brak";
    $("badge-pinned").classList.toggle("hidden", !p.pinned);
    $("btn-unpin").classList.toggle("hidden", !p.pinned);
    const dpEl = $("discord-lyric");
    dpEl.innerHTML = "";
    const prevRows = Array.isArray(p.discordPreviewLines) && p.discordPreviewLines.length
      ? p.discordPreviewLines
      : (p.discordLyric ? [p.discordLyric] : ["—"]);
    for (const row of prevRows) {
      const div = document.createElement("div");
      div.textContent = row;
      dpEl.appendChild(div);
    }

    $("bb-title").textContent = p.songName || "Brak utworu";
    $("bb-artist").textContent = p.songAuthor || "Spotify SMTC";
    $("btn-play").textContent = p.active ? "⏸" : "▶";
    $("bb-seek").disabled = !p.canSeek || !p.durationMs;
    $("bb-time-tot").textContent = fmtTime(p.durationMs);
    $("bb-offset").textContent = `${((p.offsetMs || 0) / 1000).toFixed(1)}s`;
    $("off-track-lbl").textContent = p.songKey ? `Ten utwór: ${p.offsetMs || 0} ms` : "Utwór: brak";

    const sb = $("sleep-badge");
    if (p.sleepLabel) {
      sb.textContent = `💤 ${p.sleepLabel}`;
      sb.classList.remove("hidden");
    } else {
      sb.classList.add("hidden");
    }

    const artUrl = displayArtworkUrl(p);
    if (artUrl !== state.lastImage) {
      state.lastImage = artUrl;
      const has = !!state.lastImage;
      $("cover-wrap").classList.toggle("has", has);
      $("bb-cover-img").parentElement.classList.toggle("has", has);
      if (has) {
        $("cover-img").src = state.lastImage;
        $("bb-cover-img").src = state.lastImage;
        $("backdrop-img").style.backgroundImage = `url("${state.lastImage}")`;
        $("backdrop-img").classList.add("on");
      } else {
        $("cover-img").removeAttribute("src");
        $("bb-cover-img").removeAttribute("src");
        $("backdrop-img").classList.remove("on");
      }
    }

    const uiSrc = p.artworkSource || "brak";
    const dcSrc = p.discordArtworkSource || "brak";
    const dcScore = typeof p.discordArtworkScore === "number" ? ` (score: ${p.discordArtworkScore})` : "";
    $("diag-art-ui").textContent = uiSrc;
    $("diag-art-discord").textContent = `${dcSrc}${dcScore}`;

    updateWizardLive();
    applyThemeAndPalette();
    sheet.setLyrics(p.songKey || "", p.lines || [], p.gaps || [], p.durationMs || 0);
    const compactEl = $("compact-lyric-text");
    const multiLines = Array.isArray(p.activeLines) && p.activeLines.length > 1
      ? p.activeLines
      : null;
    compactEl.innerHTML = "";
    if (multiLines) {
      compactEl.classList.add("multi");
      for (const line of multiLines) {
        const div = document.createElement("div");
        div.className = "stacked-row";
        div.textContent = line;
        compactEl.appendChild(div);
      }
    } else {
      compactEl.classList.remove("multi");
      compactEl.textContent = p.lyrics || (p.songName ? "♪ …" : "♪ Czekam na odtworzenie utworu...");
    }
  }

  function applyViewMode(mode) {
    state.viewMode = mode === "compact" ? "compact" : "full";
    localStorage.setItem("lyricsrpc_view_mode", state.viewMode);
    $("mode-full").classList.toggle("active", state.viewMode === "full");
    $("mode-compact").classList.toggle("active", state.viewMode === "compact");
    $("lyrics-sheet-container").classList.toggle("hidden", state.viewMode !== "full");
    $("compact-lyric-box").classList.toggle("hidden", state.viewMode !== "compact");
  }

  function frame() {
    const p = state.playback;
    if (p) {
      const pos = estProgressMs();
      const eff = Math.max(0, pos - (p.offsetMs || 0));
      sheet.frame(eff, performance.now() / 1000, !!p.active);
      if (!state.seeking) {
        $("bb-time-cur").textContent = fmtTime(pos);
        $("bb-seek").value = p.durationMs > 0 ? Math.round((pos / p.durationMs) * 1000) : 0;
      }
    }
    requestAnimationFrame(frame);
  }

  async function loadHistory() {
    const q = $("history-search").value.trim();
    try {
      const res = await api(
        "get_history",
        { query: q, limit: 100 },
        `/api/history?q=${encodeURIComponent(q)}&limit=100`
      );
      const list = $("history-list");
      const items = res.items || [];
      if (!items.length) {
        list.innerHTML = `<div class="muted-note">Brak zapisanych odtworzeń.</div>`;
        return;
      }
      list.innerHTML = "";
      for (const it of items) {
        const el = document.createElement("div");
        el.className = "hist-item";
        const dt = new Date(it.playedAtMs).toLocaleString("pl-PL", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
        const img = it.imageUrl ? `<img class="hist-art" src="${it.imageUrl}" alt="" />` : `<div class="hist-art"></div>`;
        el.innerHTML = `
          ${img}
          <div>
            <div class="hist-title">${escapeHtml(it.title)} ${it.pinned ? "📌" : ""}</div>
            <div class="hist-sub">${escapeHtml(it.artist)} · ${dt} · ${fmtTime(it.listenedMs)} · ${escapeHtml(it.source || "brak")}</div>
          </div>
          <div class="hist-actions">
            ${it.hasLyrics ? `<button class="btn ghost sm" data-exp="${it.id}" data-fmt="lrc">.lrc</button><button class="btn ghost sm" data-exp="${it.id}" data-fmt="txt">.txt</button>` : ""}
          </div>`;
        list.appendChild(el);
      }
      list.querySelectorAll("[data-exp]").forEach((btn) => {
        btn.addEventListener("click", () => exportLyrics(Number(btn.dataset.exp), btn.dataset.fmt));
      });
    } catch (e) {
      toast(`Błąd historii: ${e}`);
    }
  }

  async function loadStats() {
    try {
      const s = await api("get_stats", {}, "/api/stats");
      $("stat-time").textContent = fmtDurationLong(s.totalListenedMs);
      $("stat-plays").textContent = s.totalPlays || 0;
      $("stat-tracks").textContent = s.uniqueTracks || 0;
      $("stat-artists").textContent = s.uniqueArtists || 0;
      renderTop($("top-artists"), s.topArtists || [], false);
      renderTop($("top-tracks"), s.topTracks || [], true);
    } catch (e) {
      toast(`Błąd statystyk: ${e}`);
    }
  }

  function renderTop(el, items, showArtist) {
    if (!items.length) {
      el.innerHTML = `<div class="muted-note">Brak danych.</div>`;
      return;
    }
    const maxMs = Math.max(1, ...items.map((x) => x.listenedMs || 0));
    el.innerHTML = items.map((x) => `
      <div class="top-row">
        <div class="top-meta">
          <span>${escapeHtml(x.name)}${showArtist ? ` — ${escapeHtml(x.artist)}` : ""}</span>
          <span>${fmtDurationLong(x.listenedMs)} (${x.plays}×)</span>
        </div>
        <div class="top-bar"><i style="width:${Math.max(4, Math.round((x.listenedMs / maxMs) * 100))}%"></i></div>
      </div>`).join("");
  }

  async function loadDiagnostics() {
    try {
      const d = await api("get_diagnostics", {}, "/api/diagnostics");
      $("diag-budget").textContent = `${d.rateUsed}/${d.rateLimit}`;
      $("diag-next").textContent = d.nextSlotMs > 0 ? `za ${(d.nextSlotMs / 1000).toFixed(1)}s` : "wolny";
      $("diag-inflight").textContent = d.inFlight ? "TAK (oczekuje ACK)" : "nie";
      $("diag-dropped").textContent = d.droppedLines || 0;
      $("diag-logs").textContent = (d.logs || []).slice(-60).join("\n") || "Brak logów.";
    } catch (_) {}
  }

  async function exportLyrics(playId, format) {
    try {
      if (invoke) {
        const res = await invoke("export_lyrics", { playId: playId || null, format });
        const blob = new Blob([res.content], { type: "text/plain;charset=utf-8" });
        const a = document.createElement("a");
        a.href = URL.createObjectURL(blob);
        a.download = res.filename;
        a.click();
        URL.revokeObjectURL(a.href);
        toast(`Zapisano ${res.filename}`);
      } else {
        const qs = new URLSearchParams({ format });
        if (playId) qs.set("id", String(playId));
        window.location.href = `/api/export?${qs.toString()}`;
      }
    } catch (e) {
      toast(`Nie można wyeksportować: ${e}`);
    }
  }

  async function changeOffset(scope, ms) {
    const songKey = state.playback?.songKey || "";
    const clamped = Math.max(-5000, Math.min(5000, ms));
    await api(
      "set_offset",
      { scope, songKey, offsetMs: clamped },
      "/api/offset",
      {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ scope, song_key: songKey, offset_ms: clamped }),
      }
    );
  }

  function escapeHtml(s) {
    return String(s || "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab;
      document.querySelectorAll(".nav-btn").forEach((b) => b.classList.toggle("active", b === btn));
      document.querySelectorAll(".tab-panel").forEach((p) => p.classList.toggle("active", p.id === `tab-${tab}`));
      clearInterval(state.diagTimer);
      if (tab === "history") loadHistory();
      if (tab === "stats") loadStats();
      if (tab === "settings") {
        loadDiagnostics();
        state.diagTimer = setInterval(loadDiagnostics, 1500);
      }
    });
  });

  $("mode-full").addEventListener("click", () => applyViewMode("full"));
  $("mode-compact").addEventListener("click", () => applyViewMode("compact"));

  const control = (action) => api("media_control", { action }, "/api/control", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ action }),
  }).catch(() => {});

  $("btn-prev").addEventListener("click", () => control("prev"));
  $("btn-play").addEventListener("click", () => control("toggle"));
  $("btn-next").addEventListener("click", () => control("next"));

  const seekEl = $("bb-seek");
  seekEl.addEventListener("input", () => {
    state.seeking = true;
    const dur = state.playback?.durationMs || 0;
    $("bb-time-cur").textContent = fmtTime((Number(seekEl.value) / 1000) * dur);
  });
  seekEl.addEventListener("change", () => {
    const dur = state.playback?.durationMs || 0;
    const target = Math.round((Number(seekEl.value) / 1000) * dur);
    state.seeking = false;
    api("media_seek", { positionMs: target }, "/api/seek", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ position_ms: target }),
    }).catch(() => {});
  });

  $("btn-quick-off-minus").addEventListener("click", () => changeOffset("track", (state.playback?.offsetMs || 0) - 100));
  $("btn-quick-off-plus").addEventListener("click", () => changeOffset("track", (state.playback?.offsetMs || 0) + 100));
  $("btn-off-track-minus").addEventListener("click", () => changeOffset("track", (state.playback?.offsetMs || 0) - 100));
  $("btn-off-track-plus").addEventListener("click", () => changeOffset("track", (state.playback?.offsetMs || 0) + 100));
  $("btn-off-track-reset").addEventListener("click", () => changeOffset("reset_track", 0));

  $("sleep-select").addEventListener("change", async (e) => {
    let val = e.target.value;
    if (val === "custom") {
      const input = prompt("Podaj liczbę minut (1–1440):", "20");
      if (!input) {
        e.target.value = state.playback?.sleepValue || "off";
        return;
      }
      val = input.trim();
    }
    try {
      await api("set_sleep_timer", { value: val }, "/api/sleep", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ value: val }),
      });
      toast(val === "off" ? "Sleep timer wyłączony" : "Sleep timer ustawiony");
    } catch (err) {
      toast(`${err}`);
    }
  });

  $("btn-quick-mini").addEventListener("click", () => savePatch({ mini: { enabled: !state.settings?.mini?.enabled } }));
  $("btn-quick-overlay").addEventListener("click", () => savePatch({ overlay: { enabled: !state.settings?.overlay?.enabled } }));

  $("btn-export-lrc").addEventListener("click", () => exportLyrics(null, "lrc"));
  $("btn-export-txt").addEventListener("click", () => exportLyrics(null, "txt"));
  $("btn-history-refresh").addEventListener("click", loadHistory);
  $("history-search").addEventListener("input", () => {
    clearTimeout(loadHistory._t);
    loadHistory._t = setTimeout(loadHistory, 200);
  });

  $("btn-open-search").addEventListener("click", () => {
    $("lrclib-modal").classList.remove("hidden");
    const p = state.playback;
    $("lrclib-query").value = p?.songName ? `${p.songAuthor} ${p.songName}`.trim() : "";
    if ($("lrclib-query").value) runLrcSearch();
  });
  $("modal-close").addEventListener("click", () => $("lrclib-modal").classList.add("hidden"));
  $("btn-lrclib-go").addEventListener("click", runLrcSearch);
  $("lrclib-query").addEventListener("keydown", (e) => { if (e.key === "Enter") runLrcSearch(); });

  async function runLrcSearch() {
    const q = $("lrclib-query").value.trim();
    const box = $("lrclib-results");
    if (!q) return;
    box.innerHTML = `<div class="muted-note">Szukam w LRCLIB...</div>`;
    try {
      const res = await api("search_lrclib", { query: q }, `/api/lrclib/search?q=${encodeURIComponent(q)}`);
      if (res?.error) {
        box.innerHTML = `<div class="error-text">${escapeHtml(res.error)}</div>`;
        return;
      }
      const rawHits = Array.isArray(res?.hits) ? res.hits : [];
      if (!rawHits.length) {
        box.innerHTML = `<div class="muted-note">Brak wyników w LRCLIB dla tego zapytania.</div>`;
        return;
      }
      const syncedHits = rawHits.filter((h) => h && h.synced && typeof h.syncedLyrics === "string" && h.syncedLyrics.trim());
      const hits = syncedHits.length ? syncedHits : rawHits.filter((h) => h && typeof h.syncedLyrics === "string" && h.syncedLyrics.trim());
      if (!hits.length) {
        box.innerHTML = `<div class="muted-note">Brak wyników z tekstem do przypięcia.</div>`;
        return;
      }
      box.innerHTML = "";
      for (const h of hits) {
        const preview = Array.isArray(h.lines) && h.lines.length
          ? h.lines.slice(0, 2).map((l) => l.text).join(" / ")
          : h.syncedLyrics.split("\n").slice(0, 2).join(" / ").replace(/\[[^\]]+\]/g, "");
        const durSec = typeof h.duration === "number" ? h.duration : (h.durationS || 0);
        const tag = h.synced ? "LRC" : "plain";
        const el = document.createElement("div");
        el.className = "hit-card";
        el.innerHTML = `
          <div>
            <div class="hit-title">${escapeHtml(h.trackName)} <span class="badge">${tag}</span></div>
            <div class="hit-sub">${escapeHtml(h.artistName)} · ${escapeHtml(h.albumName)} · ${fmtTime(durSec * 1000)}</div>
            <div class="hit-prev">${escapeHtml(preview)}</div>
          </div>
          <button class="btn primary sm">Przypnij</button>`;
        el.querySelector("button").addEventListener("click", async () => {
          const p = state.playback;
          if (!p?.songKey) return toast("Brak aktywnego utworu");
          await api(
            "pin_lyrics",
            { songKey: p.songKey, title: p.songName, artist: p.songAuthor, syncedLyrics: h.syncedLyrics, source: "LrcLib (przypięty)" },
            "/api/pin",
            {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ song_key: p.songKey, title: p.songName, artist: p.songAuthor, synced_lyrics: h.syncedLyrics, source: "LrcLib (przypięty)" }),
            }
          );
          $("lrclib-modal").classList.add("hidden");
          toast("Przypięto tekst do utworu!");
        });
        box.appendChild(el);
      }
    } catch (e) {
      box.innerHTML = `<div class="error-text">Błąd wyszukiwania: ${escapeHtml(e)}</div>`;
    }
  }

  $("btn-unpin").addEventListener("click", async () => {
    const key = state.playback?.songKey;
    if (!key) return;
    await api("unpin_lyrics", { songKey: key }, "/api/unpin", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ song_key: key }),
    });
    toast("Usunięto przypięty tekst");
  });

  $("btn-save-discord").addEventListener("click", async () => {
    const blacklist = $("cfg-blacklist").value.split("\n").map((s) => s.trim()).filter(Boolean);
    const ok = await savePatch({
      discord: {
        enabled: $("cfg-enabled").checked,
        clientId: $("cfg-client-id").value.trim(),
        showTimestamps: $("cfg-timestamps").checked,
        showAlbumArt: $("cfg-album-art").checked,
        showPausedStatus: $("cfg-paused-status").checked,
        customLargeImage: $("cfg-custom-image").value.trim(),
        instrumentalText: $("cfg-instrumental").value.trim(),
        format: {
          name: $("cfg-fmt-name").value,
          details: $("cfg-fmt-details").value,
          state: $("cfg-fmt-state").value,
        },
        blacklist,
      },
    });
    if (ok) toast("Zapisano ustawienia Discord RPC");
  });

  $("mini-enabled").addEventListener("change", (e) => savePatch({ mini: { enabled: e.target.checked } }));
  $("mini-locked").addEventListener("change", (e) => savePatch({ mini: { locked: e.target.checked } }));
  $("mini-fade").addEventListener("change", (e) => savePatch({ mini: { fadeOnIdle: e.target.checked } }));

  $("ov-enabled").addEventListener("change", (e) => savePatch({ overlay: { enabled: e.target.checked } }));
  $("ov-locked").addEventListener("change", (e) => savePatch({ overlay: { locked: e.target.checked } }));
  $("ov-next").addEventListener("change", (e) => savePatch({ overlay: { showNextLine: e.target.checked } }));
  $("ov-align").addEventListener("change", (e) => savePatch({ overlay: { align: e.target.value } }));
  $("ov-size").addEventListener("input", (e) => { $("ov-size-lbl").textContent = `${e.target.value} px`; });
  $("ov-size").addEventListener("change", (e) => savePatch({ overlay: { fontSize: Number(e.target.value) } }));
  $("ov-opacity").addEventListener("input", (e) => { $("ov-opacity-lbl").textContent = `${e.target.value}%`; });
  $("ov-opacity").addEventListener("change", (e) => savePatch({ overlay: { opacity: Number(e.target.value) } }));

  $("ui-theme").addEventListener("change", (e) => savePatch({ ui: { theme: e.target.value } }));
  $("ui-accent").addEventListener("change", (e) => savePatch({ ui: { accentColor: e.target.value } }));
  $("ui-tint").addEventListener("change", (e) => savePatch({ ui: { albumTint: e.target.checked } }));
  $("ui-font").addEventListener("change", (e) => savePatch({ ui: { fontFamily: e.target.value.trim() } }));
  $("ui-perf").addEventListener("change", (e) => savePatch({ ui: { performanceMode: e.target.value } }));
  $("ui-boost").addEventListener("input", (e) => { $("ui-boost-lbl").textContent = `${e.target.value} px`; });
  $("ui-boost").addEventListener("change", (e) => savePatch({ ui: { fontSizeBoost: Number(e.target.value) } }));

  $("off-global").addEventListener("input", (e) => { $("off-global-lbl").textContent = `${e.target.value} ms`; });
  $("off-global").addEventListener("change", (e) => changeOffset("global", Number(e.target.value)));

  $("hk-master-enabled").addEventListener("change", (e) => savePatch({ hotkeysEnabled: e.target.checked }));
  ["hk-overlay", "hk-mini", "hk-toggle-rpc", "hk-skip"].forEach((id) => {
    $(id).addEventListener("input", updateAltGrWarning);
  });

  $("btn-save-hotkeys").addEventListener("click", async () => {
    const res = await savePatch({
      hotkeysEnabled: $("hk-master-enabled").checked,
      hotkeys: {
        overlayEnabled: $("hk-overlay-on").checked,
        overlay: $("hk-overlay").value.trim(),
        miniEnabled: $("hk-mini-on").checked,
        mini: $("hk-mini").value.trim(),
        toggleRpcEnabled: $("hk-toggle-rpc-on").checked,
        toggleRpc: $("hk-toggle-rpc").value.trim(),
        skipEnabled: $("hk-skip-on").checked,
        skip: $("hk-skip").value.trim(),
      },
    });
    if (res) toast(Object.keys(res.hotkeyErrors || {}).length ? "Niektóre skróty nie są aktywne" : "Zastosowano skróty klawiszowe");
  });

  $("btn-art-refresh").addEventListener("click", async () => {
    try {
      await api("refresh_artwork", {}, "/api/artwork/refresh", { method: "POST" });
      toast("Odświeżam okładkę…");
    } catch (e) {
      toast(`Błąd: ${e}`);
    }
  });
  $("btn-art-clear").addEventListener("click", async () => {
    try {
      await api("clear_artwork_cache", {}, "/api/artwork/clear-cache", { method: "POST" });
      toast("Wyczyszczono cache okładek");
    } catch (e) {
      toast(`Błąd: ${e}`);
    }
  });

  ["cfg-fmt-name", "cfg-fmt-details", "cfg-fmt-state"].forEach((id) => {
    const el = $(id);
    el.addEventListener("focus", () => { lastCfgFmtInput = el; });
    el.addEventListener("input", updateDiscordPreview);
    el.addEventListener("change", updateDiscordPreview);
  });
  ["wiz-fmt-name", "wiz-fmt-details", "wiz-fmt-state"].forEach((id) => {
    const el = $(id);
    el.addEventListener("focus", () => { lastWizFmtInput = el; });
    el.addEventListener("input", updateWizardPreview);
    el.addEventListener("change", updateWizardPreview);
  });
  document.querySelectorAll(".var-chips").forEach((group) => {
    const scope = group.dataset.scope;
    group.querySelectorAll(".var-chip").forEach((chip) => {
      chip.addEventListener("click", () => {
        const tok = chip.dataset.tok || "";
        if (scope === "wiz") {
          insertTokenAtCursor(lastWizFmtInput || $("wiz-fmt-state"), tok);
          updateWizardPreview();
        } else {
          insertTokenAtCursor(lastCfgFmtInput || $("cfg-fmt-state"), tok);
          updateDiscordPreview();
        }
      });
    });
  });
  $("btn-reset-discord-fmt").addEventListener("click", () => {
    $("cfg-fmt-name").value = DEFAULT_FMT.name;
    $("cfg-fmt-details").value = DEFAULT_FMT.details;
    $("cfg-fmt-state").value = DEFAULT_FMT.state;
    updateDiscordPreview();
    toast("Przywrócono domyślne pola — kliknij „Zapisz Discord RPC”");
  });
  $("wiz-reset-discord-fmt").addEventListener("click", () => {
    $("wiz-fmt-name").value = DEFAULT_FMT.name;
    $("wiz-fmt-details").value = DEFAULT_FMT.details;
    $("wiz-fmt-state").value = DEFAULT_FMT.state;
    updateWizardPreview();
    toast("Przywrócono domyślne pola");
  });
  document.querySelectorAll("#preview-count-btns .seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      state.previewCount = Number(btn.dataset.cnt) || 2;
      document.querySelectorAll("#preview-count-btns .seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
      updateDiscordPreview();
    });
  });
  document.querySelectorAll("#wiz-preview-count-btns .seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      state.wizPreviewCount = Number(btn.dataset.cnt) || 2;
      document.querySelectorAll("#wiz-preview-count-btns .seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
      updateWizardPreview();
    });
  });

  function openWizard() {
    const s = state.settings || {};
    state.wizStep = 1;
    $("wiz-client-id").value = s.discord?.clientId || "";
    $("wiz-disable-rpc").checked = s.discord?.enabled === false;
    $("wiz-fmt-name").value = s.discord?.format?.name ?? DEFAULT_FMT.name;
    $("wiz-fmt-details").value = s.discord?.format?.details ?? DEFAULT_FMT.details;
    $("wiz-fmt-state").value = s.discord?.format?.state ?? DEFAULT_FMT.state;
    $("wiz-custom-image").value = s.discord?.customLargeImage || "";
    updateWizardPreview();
    $("wiz-autostart").checked = !!state.autostart;
    $("wiz-mini").checked = !!s.mini?.enabled;
    $("wiz-overlay").checked = !!s.overlay?.enabled;
    $("wiz-hotkeys").checked = !!s.hotkeysEnabled;
    validateWizardCid();
    setWizardStep(1);
    updateWizardLive();
    $("wizard-modal").classList.remove("hidden");
  }

  function setWizardStep(step) {
    state.wizStep = Math.max(1, Math.min(5, step));
    $("wiz-step-lbl").textContent = `Krok ${state.wizStep} z 5`;
    $("wiz-bar").style.width = `${state.wizStep * 20}%`;
    document.querySelectorAll(".wiz-step").forEach((el) => {
      el.classList.toggle("hidden", Number(el.dataset.step) !== state.wizStep);
    });
    $("wiz-prev").disabled = state.wizStep === 1;
    $("wiz-next").classList.toggle("hidden", state.wizStep === 5);
    $("wiz-finish").classList.toggle("hidden", state.wizStep !== 5);
  }

  function validateWizardCid() {
    const val = $("wiz-client-id").value.trim();
    const hint = $("wiz-cid-hint");
    if (!val) {
      hint.textContent = "Puste pole = możesz uzupełnić później lub wyłączyć RPC.";
      hint.className = "muted-note";
    } else if (/^\d{17,20}$/.test(val)) {
      hint.textContent = "✓ Poprawny format Application ID.";
      hint.className = "muted-note";
    } else {
      hint.textContent = "⚠ Application ID powinno składać się z samych cyfr (zwykle 17–20 znaków).";
      hint.className = "warn-text";
    }
  }

  function updateWizardLive() {
    if ($("wizard-modal").classList.contains("hidden")) return;
    const p = state.playback;
    const d = state.discord;

    const spRow = $("wiz-env-spotify");
    if (p?.songName) {
      spRow.querySelector(".env-icon").textContent = p.active ? "✅" : "⏸️";
      $("wiz-env-spotify-msg").textContent = p.active
        ? `Wykryto: ${p.songAuthor} — ${p.songName}`
        : `Wstrzymano: ${p.songAuthor} — ${p.songName}`;
    } else {
      spRow.querySelector(".env-icon").textContent = "ℹ️";
      $("wiz-env-spotify-msg").textContent = "Nie wykryto aktywnej sesji Spotify — uruchom utwór w desktopowym Spotify.";
    }

    const dcRow = $("wiz-env-discord");
    if (d?.ready) {
      dcRow.querySelector(".env-icon").textContent = "✅";
      $("wiz-env-discord-msg").textContent = `Połączono (${d.user?.username || "Discord IPC"})`;
    } else {
      dcRow.querySelector(".env-icon").textContent = "ℹ️";
      $("wiz-env-discord-msg").textContent = d?.status || "Discord nie jest jeszcze połączony (włącz aplikację Discord i wpisz Application ID w kroku 2).";
    }

    $("wiz-sum-track").textContent = p?.songName ? `${p.songAuthor} — ${p.songName}` : "Brak aktywnego utworu";
    $("wiz-sum-lyric").textContent = `Tekst: ${p?.lyrics || (p?.hasLyrics ? "…" : "brak")}`;
    const artSrc = p?.artworkSource || "brak";
    const dcSrc = p?.discordArtworkSource || "brak";
    const sc = typeof p?.discordArtworkScore === "number" ? `, score ${p.discordArtworkScore}` : "";
    $("wiz-sum-artwork").textContent = `Okładka UI: ${artSrc} · Discord: ${dcSrc}${sc}`;
    $("wiz-sum-discord").textContent = `Discord IPC: ${d?.ready ? "Połączono" : (d?.status || "rozłączony")}`;

    const aUrl = displayArtworkUrl(p);
    $("wiz-art-wrap").classList.toggle("has", !!aUrl);
    if (aUrl) $("wiz-art-img").src = aUrl;
    else $("wiz-art-img").removeAttribute("src");
  }

  async function saveWizardProgress(complete) {
    const cid = $("wiz-client-id").value.trim();
    const disableRpc = $("wiz-disable-rpc").checked;
    const discordPatch = {
      enabled: !disableRpc,
      customLargeImage: $("wiz-custom-image").value.trim(),
      format: {
        name: $("wiz-fmt-name").value,
        details: $("wiz-fmt-details").value,
        state: $("wiz-fmt-state").value,
      },
    };
    if (/^\d{17,20}$/.test(cid) || cid === "") {
      discordPatch.clientId = cid;
    }
    const patch = {
      discord: discordPatch,
      mini: { enabled: $("wiz-mini").checked },
      overlay: { enabled: $("wiz-overlay").checked },
      hotkeysEnabled: $("wiz-hotkeys").checked,
    };
    if (complete) patch.setupCompleted = true;
    await savePatch(patch);

    const wantAuto = $("wiz-autostart").checked;
    if (wantAuto !== state.autostart) {
      try {
        const res = await api("set_autostart", { enabled: wantAuto }, "/api/autostart", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ enabled: wantAuto }),
        });
        state.autostart = typeof res === "boolean" ? res : !!res.enabled;
        $("cfg-autostart").checked = state.autostart;
      } catch (_) {}
    }
  }

  $("wiz-client-id").addEventListener("input", validateWizardCid);
  $("wiz-open-portal").addEventListener("click", () => {
    const url = "https://discord.com/developers/applications";
    if (invoke) invoke("open_external_url", { url }).catch(() => window.open(url, "_blank"));
    else window.open(url, "_blank");
  });
  $("wiz-prev").addEventListener("click", () => setWizardStep(state.wizStep - 1));
  $("wiz-next").addEventListener("click", async () => {
    if (state.wizStep === 4) await saveWizardProgress(false);
    setWizardStep(state.wizStep + 1);
    updateWizardLive();
  });
  $("wiz-finish").addEventListener("click", async () => {
    await saveWizardProgress(true);
    $("wizard-modal").classList.add("hidden");
    toast("Konfiguracja zapisana!");
  });
  $("wiz-skip").addEventListener("click", async () => {
    await savePatch({ setupCompleted: true });
    $("wizard-modal").classList.add("hidden");
  });
  $("wiz-close").addEventListener("click", async () => {
    await savePatch({ setupCompleted: true });
    $("wizard-modal").classList.add("hidden");
  });
  $("btn-rerun-wizard").addEventListener("click", openWizard);
  $("btn-banner-wizard").addEventListener("click", openWizard);
  $("btn-banner-dismiss").addEventListener("click", () => savePatch({ setupCompleted: true }));

  $("cfg-autostart").addEventListener("change", async (e) => {
    try {
      const res = await api(
        "set_autostart",
        { enabled: e.target.checked },
        "/api/autostart",
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ enabled: e.target.checked }),
        }
      );
      const actual = typeof res === "boolean" ? res : !!res.enabled;
      $("cfg-autostart").checked = actual;
      toast(actual ? "Autostart włączony" : "Autostart wyłączony");
    } catch (err) {
      toast(`Błąd autostartu: ${err}`);
    }
  });

  $("btn-diag-refresh").addEventListener("click", loadDiagnostics);

  async function init() {
    applyViewMode(state.viewMode);
    try {
      const s = await api("get_status", {}, "/api/status");
      if (s.settings) applySettings(s.settings, s.hotkeyErrors || {});
      if (s.discord) applyDiscord(s.discord);
      if (s.playback) applyPlayback(s.playback);
      $("cfg-autostart").checked = !!s.autostart;
      state.autostart = !!s.autostart;
      if (s.settings && !s.settings.setupCompleted && !(s.settings.discord?.clientId || "").trim() && !state.wizShownAuto) {
        state.wizShownAuto = true;
        openWizard();
      }
    } catch (_) {}

    if (listen) {
      listen("playback_update", (e) => applyPlayback(e.payload));
      listen("discord_status", (e) => applyDiscord(e.payload));
      listen("config_update", (e) => {
        if (e.payload?.settings) applySettings(e.payload.settings, e.payload.hotkeyErrors || {});
      });
      listen("autostart_update", (e) => { $("cfg-autostart").checked = !!e.payload; });
    } else {
      const proto = location.protocol === "https:" ? "wss" : "ws";
      const ws = new WebSocket(`${proto}://${location.host}/ws`);
      ws.onmessage = (ev) => {
        try {
          const m = JSON.parse(ev.data);
          if (m.type === "INIT") {
            if (m.settings) applySettings(m.settings, m.hotkeyErrors || {});
            if (m.discord) applyDiscord(m.discord);
            if (m.playback) applyPlayback(m.playback);
            $("cfg-autostart").checked = !!m.autostart;
          } else if (m.type === "PLAYBACK_UPDATE") applyPlayback(m.playback);
          else if (m.type === "DISCORD_STATUS" || m.type === "STATUS_UPDATE") applyDiscord(m.discord);
          else if (m.type === "CONFIG_UPDATE" && m.settings) applySettings(m.settings, m.hotkeyErrors || {});
          else if (m.type === "AUTOSTART_UPDATE") $("cfg-autostart").checked = !!m.enabled;
        } catch (_) {}
      };
    }

    requestAnimationFrame(frame);
  }

  init();
})();
