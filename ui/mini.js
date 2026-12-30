(function () {
  "use strict";

  const invoke = window.__TAURI__?.core?.invoke || null;
  const listen = window.__TAURI__?.event?.listen || null;
  const win = window.__TAURI__?.window?.getCurrentWindow?.() || null;

  const pill = document.getElementById("pill");
  const bg = pill.querySelector(".bg");
  const cover = document.getElementById("cover");
  const coverImg = cover.querySelector("img");
  const titleEl = document.querySelector("#track b");
  const artistEl = document.querySelector("#track span");
  const lyricEl = document.getElementById("lyric");
  const toggleBtn = document.getElementById("toggle");

  let settings = null;
  let lastArt = "";
  let lastLyricKey = null;
  let idleTimer = 0;
  let drag = null;

  function armIdle() {
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => pill.classList.add("idle"), 1500);
  }

  pill.addEventListener("pointerenter", () => {
    clearTimeout(idleTimer);
    pill.classList.remove("idle");
    pill.classList.add("hover");
  });

  pill.addEventListener("pointerleave", () => {
    if (drag?.moved) return;
    pill.classList.remove("hover");
    armIdle();
  });

  function buttonId(target) {
    const btn = target?.closest?.(".ctl");
    return btn ? btn.id : null;
  }

  pill.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    drag = { x: e.screenX, y: e.screenY, btn: buttonId(e.target), moved: false };
    invoke?.("mini_press").catch(() => {});
  });

  pill.addEventListener("pointermove", (e) => {
    if (!drag || drag.moved || !(e.buttons & 1) || settings?.mini?.locked) return;
    if (Math.hypot(e.screenX - drag.x, e.screenY - drag.y) < 4) return;
    drag.moved = true;
    win?.startDragging?.().catch(() => {});
  });

  pill.addEventListener("pointerup", (e) => {
    const d = drag;
    drag = null;
    if (!d || d.moved || e.button !== 0) return;
    if (d.btn && d.btn === buttonId(e.target)) {
      invoke?.("media_control", { action: d.btn }).catch(() => {});
    }
  });

  pill.addEventListener("dblclick", (e) => {
    if (e.target.closest("#cover")) invoke?.("show_main").catch(() => {});
  });

  pill.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    invoke?.("mini_menu").catch(() => {});
  });

  function renderLyric(lines) {
    const key = lines.join("\n");
    if (key === lastLyricKey) return;
    const initial = lastLyricKey === null;
    lastLyricKey = key;

    const node = document.createElement("div");
    node.className = lines.length > 1 ? "ly multi" : "ly";
    if (lines.length > 1) {
      for (const row of lines) {
        const div = document.createElement("div");
        div.className = "ly-row";
        div.textContent = row;
        node.appendChild(div);
      }
    } else {
      const div = document.createElement("div");
      div.className = "ly-single";
      div.textContent = lines[0] || "";
      node.appendChild(div);
    }

    const old = Array.from(lyricEl.children);
    lyricEl.appendChild(node);
    const animate = !initial && (settings?.ui?.performanceMode || "auto") !== "fast";
    if (!animate) {
      old.forEach((n) => n.remove());
      return;
    }
    const timing = { duration: 240, fill: "both", easing: "cubic-bezier(0.22, 1, 0.36, 1)" };
    old.forEach((n) => {
      n.animate([{ transform: "translateY(0)", opacity: 1 }, { transform: "translateY(-10px)", opacity: 0 }], timing)
        .finished.finally(() => n.remove());
    });
    node.animate([{ transform: "translateY(10px)", opacity: 0 }, { transform: "translateY(0)", opacity: 1 }], timing);
  }

  function applySettings(s) {
    if (!s) return;
    settings = s;
    document.documentElement.classList.toggle("light", s.ui?.theme === "light");
    document.documentElement.style.setProperty("--accent", s.ui?.accentColor || "#1db954");
    pill.classList.toggle("no-fade", s.mini?.fadeOnIdle === false);
  }

  function applyPlayback(p) {
    if (!p) return;
    titleEl.textContent = p.songName || "LyricsRPC";
    artistEl.textContent = p.songAuthor ? ` · ${p.songAuthor}` : "";
    toggleBtn.classList.toggle("playing", !!p.active);

    const art = p.localArtworkUrl || p.imageUrl || "";
    if (art !== lastArt) {
      lastArt = art;
      cover.classList.toggle("has", !!art);
      if (art) {
        coverImg.src = art;
        bg.style.backgroundImage = `url("${art}")`;
        bg.classList.add("on");
      } else {
        coverImg.removeAttribute("src");
        bg.classList.remove("on");
      }
    }

    const pal = p.palette;
    if (settings?.ui?.albumTint !== false && pal && (pal.url === art || pal.url === p.imageUrl)) {
      const dark = settings?.ui?.theme !== "light";
      document.documentElement.style.setProperty("--accent", dark ? pal.accent : pal.accentLight);
    }

    const line = p.lyrics || (p.songName ? "♪ …" : "Czekam na Spotify...");
    renderLyric([line]);
  }

  async function init() {
    if (invoke) {
      const st = await invoke("get_status").catch(() => null);
      if (st?.settings) applySettings(st.settings);
      if (st?.playback) applyPlayback(st.playback);
    }
    if (listen) {
      listen("config_update", (e) => applySettings(e.payload?.settings));
      listen("playback_update", (e) => applyPlayback(e.payload));
      listen("mini-drag-end", (e) => {
        if (!e.payload?.inside) {
          pill.classList.remove("hover");
          armIdle();
        }
      });
    }
    armIdle();
  }

  init();
})();
