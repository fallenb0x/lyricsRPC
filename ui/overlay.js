(function () {
  "use strict";

  const invoke = window.__TAURI__?.core?.invoke || null;
  const listen = window.__TAURI__?.event?.listen || null;
  const win = window.__TAURI__?.window?.getCurrentWindow?.() || null;

  const root = document.getElementById("root");
  const stage = document.getElementById("stage");
  const panel = document.getElementById("panel");
  const lockBtn = document.getElementById("lock");
  const closeBtn = document.getElementById("close");

  let settings = null;
  let playback = null;
  let basePos = 0;
  let baseAt = performance.now();
  let lastMainKey = "";
  let lastNextText = "";
  let currentScene = null;
  let pausedAt = null;
  let shownWin = false;

  function estPos() {
    if (!playback) return 0;
    let pos = basePos + (playback.active ? performance.now() - baseAt : 0);
    if (playback.durationMs > 0) pos = Math.min(pos, playback.durationMs);
    return Math.max(0, pos - (playback.offsetMs || 0));
  }

  function applyLayout() {
    const ov = settings?.overlay || {};
    const ui = settings?.ui || {};
    const l = playback?.overlayLayout || {};
    const setPx = (k, v) => { if (typeof v === "number") root.style.setProperty(k, `${v}px`); };
    setPx("--px", l.px || ov.fontSize || 30);
    setPx("--npx", l.npx || Math.round((ov.fontSize || 30) * 0.62));
    setPx("--pad", l.pad || 12);
    setPx("--bar", l.bar || 26);
    setPx("--gap", l.gap || 5);
    setPx("--nlh", l.nlh || 25);
    root.style.setProperty("--align", ov.align || "center");
    root.style.setProperty("--acc", (ui.albumTint !== false && playback?.palette?.accent) || ui.accentColor || "#1db954");
    root.style.opacity = shownWin ? String(Math.max(0.2, Math.min(1, (ov.opacity ?? 100) / 100))) : "0";
    root.classList.toggle("unlocked", ov.locked === false);
  }

  function nextNonEmptyFrom(lines, startIdx) {
    for (let j = Math.max(0, startIdx); j < lines.length; j++) {
      const text = (lines[j].text || "").trim();
      if (text) return { idx: j, text };
    }
    return { idx: -1, text: "" };
  }

  function pickView(pos) {
    const lines = playback?.lines;
    if (!Array.isArray(lines) || !lines.length) return null;
    for (const g of playback.gaps || []) {
      if (pos >= g.startMs && pos < g.endMs) {
        const span = Math.max(1, g.endMs - g.startMs);
        const dots = Math.max(1, Math.min(3, Math.ceil(((pos - g.startMs) / span) * 3)));
        const firstAfter = lines.findIndex((l) => l.time >= g.endMs && (l.text || "").trim());
        const next = firstAfter >= 0 ? lines[firstAfter].text.trim() : "";
        return { kind: "gap", mainKey: `G:${dots}`, dots, next };
      }
    }
    let idx = -1;
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].time <= pos) idx = i;
      else break;
    }
    if (idx < 0) {
      const upcoming = nextNonEmptyFrom(lines, 0);
      return { kind: "gap", mainKey: "G:pre", dots: 1, next: upcoming.text };
    }
    const curText = (lines[idx].text || "").trim();
    const upcoming = nextNonEmptyFrom(lines, idx + 1);
    if (!curText) {
      return { kind: "gap", mainKey: "G:blank", dots: 1, next: upcoming.text };
    }
    return {
      kind: "line",
      mainKey: `L:${curText}`,
      cur: curText,
      next: upcoming.text,
    };
  }

  function render(view) {
    const showNext = settings?.overlay?.showNextLine !== false;
    const nextText = showNext ? (view.next || "") : "";

    if (view.mainKey === lastMainKey && currentScene) {
      if (nextText !== lastNextText) {
        lastNextText = nextText;
        const nxtEl = currentScene.querySelector(".nxt");
        if (nxtEl) nxtEl.textContent = nextText;
      }
      return;
    }

    lastMainKey = view.mainKey;
    lastNextText = nextText;

    const scene = document.createElement("div");
    scene.className = view.kind === "gap" ? "scene gap" : "scene";
    const cur = document.createElement("div");
    cur.className = "cur";
    const txt = document.createElement("div");
    txt.className = "txt";
    if (view.kind === "gap") {
      ["♪", "•", "•", "•"].forEach((ch, i) => {
        const s = document.createElement("span");
        s.textContent = ch;
        s.className = i === 0 || i <= view.dots ? "on" : "off";
        txt.appendChild(s);
      });
    } else {
      txt.textContent = view.cur || "";
    }
    cur.appendChild(txt);
    scene.appendChild(cur);
    if (showNext) {
      const nxt = document.createElement("div");
      nxt.className = "nxt";
      nxt.textContent = nextText;
      scene.appendChild(nxt);
    }

    const prev = Array.from(stage.children);
    stage.appendChild(scene);
    currentScene = scene;

    const animate = (settings?.ui?.performanceMode || "auto") !== "fast";
    if (!animate) {
      prev.forEach((p) => p.remove());
      return;
    }
    const opts = { duration: 220, fill: "both", easing: "ease-out" };
    prev.forEach((p) => p.animate([{ opacity: 1 }, { opacity: 0 }], opts).finished.finally(() => p.remove()));
    scene.animate([{ opacity: 0, transform: "translateY(8px)" }, { opacity: 1, transform: "translateY(0)" }], opts);
  }

  function setWinVisible(v) {
    if (v === shownWin) return;
    shownWin = v;
    root.classList.toggle("visible", v);
    invoke?.("overlay_visible", { visible: v }).catch(() => {});
    applyLayout();
  }

  function loop() {
    const unlocked = settings?.overlay?.locked === false;
    const view = pickView(estPos());
    if (playback?.active) pausedAt = null;
    else if (pausedAt === null) pausedAt = performance.now();
    const pauseExpired = pausedAt !== null && performance.now() - pausedAt > 5000;
    const show = unlocked || (!!view && !pauseExpired);
    setWinVisible(show);
    if (view) render(view);
    else if (unlocked && lastMainKey !== "EMPTY") {
      lastMainKey = "EMPTY";
      lastNextText = "";
      currentScene = null;
      stage.innerHTML = "";
    }
    requestAnimationFrame(loop);
  }

  panel.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || e.target.closest("button") || settings?.overlay?.locked !== false) return;
    win?.startDragging?.().catch(() => {});
  });
  panel.addEventListener("dblclick", () => invoke?.("set_overlay_locked", { locked: true }).catch(() => {}));
  panel.addEventListener("wheel", (e) => {
    if (settings?.overlay?.locked !== false) return;
    e.preventDefault();
    invoke?.("nudge_overlay_size", { delta: e.deltaY < 0 ? 2 : -2 }).catch(() => {});
  }, { passive: false });
  lockBtn.addEventListener("click", () => invoke?.("set_overlay_locked", { locked: true }).catch(() => {}));
  closeBtn.addEventListener("click", () => invoke?.("toggle_overlay", { enabled: false }).catch(() => {}));

  async function init() {
    if (invoke) {
      const st = await invoke("get_status").catch(() => null);
      if (st?.settings) settings = st.settings;
      if (st?.playback) {
        playback = st.playback;
        basePos = playback.progressMs || 0;
        baseAt = performance.now();
      }
      applyLayout();
    }
    if (listen) {
      listen("config_update", (e) => {
        if (e.payload?.settings) settings = e.payload.settings;
        applyLayout();
      });
      listen("playback_update", (e) => {
        playback = e.payload;
        basePos = playback?.progressMs || 0;
        baseAt = performance.now();
        applyLayout();
      });
    }
    requestAnimationFrame(loop);
  }

  init();
})();
