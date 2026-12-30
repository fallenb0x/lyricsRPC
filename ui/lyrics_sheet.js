(function (global) {
  "use strict";

  const HOLD_MS = 3500;
  const MIN_GAP_MS = 8000;

  function clamp(v, lo, hi) {
    return Math.min(hi, Math.max(lo, v));
  }

  function findGaps(lines, durationMs) {
    if (!lines.length || durationMs <= 0) return [];
    const diffs = [];
    for (let i = 1; i < lines.length; i++) {
      diffs.push(Math.max(0, lines[i].time - lines[i - 1].time));
    }
    if (lines[0].time > 0) diffs.push(lines[0].time);
    diffs.push(Math.max(0, durationMs - lines[lines.length - 1].time));
    diffs.sort((a, b) => a - b);
    const m = diffs.length >> 1;
    const median = diffs.length % 2 ? diffs[m] : (diffs[m - 1] + diffs[m]) * 0.5;
    const threshold = Math.max(MIN_GAP_MS, median * 2);

    const out = [];
    if (lines[0].time >= threshold) {
      out.push({ startMs: 0, endMs: lines[0].time, key: -2 });
    }
    for (let i = 0; i < lines.length - 1; i++) {
      const span = lines[i + 1].time - lines[i].time;
      if (span < threshold) continue;
      const sungEnd = lines[i].time + Math.min(Math.trunc(median), span - 1000);
      if (lines[i + 1].time - sungEnd < 4000) continue;
      const startMs = lines[i].time + 3000;
      if (startMs < lines[i + 1].time) {
        out.push({ startMs, endMs: lines[i + 1].time, key: i });
      }
    }
    const last = lines[lines.length - 1].time;
    const outro = durationMs - last;
    if (outro >= threshold) {
      const startMs = last + Math.min(Math.trunc(median), outro - 1000);
      if (startMs < durationMs) {
        out.push({ startMs, endMs: durationMs, key: -3 });
      }
    }
    return out.sort((a, b) => a.startMs - b.startMs);
  }

  function buildTimeline(lines, gaps, durationMs) {
    if (!lines.length) {
      return [{ kind: "empty", t0: 0, t1: 0, text: "" }];
    }
    const gapMap = new Map();
    let outro = null;
    for (const g of gaps) {
      if (g.key === -3) outro = g;
      else if (g.key >= 0) gapMap.set(g.key, g);
    }
    const items = [];
    if (lines[0].time > 1500) {
      items.push({ kind: "gap", t0: 0, t1: lines[0].time, text: "" });
    }
    for (let i = 0; i < lines.length; i++) {
      const cur = lines[i];
      const nextT = i + 1 < lines.length ? lines[i + 1].time : durationMs || cur.time;
      const text = (cur.text || "").trim();
      if (!text) {
        items.push({ kind: "gap", t0: cur.time, t1: nextT, text: "" });
        continue;
      }
      items.push({ kind: "line", t0: cur.time, t1: nextT, text });
      const midGap = gapMap.get(i);
      if (midGap && midGap.startMs > cur.time && midGap.startMs < nextT - 800) {
        items.push({ kind: "gap", t0: midGap.startMs, t1: nextT, text: "" });
      }
    }
    if (outro && outro.startMs < outro.endMs - 800) {
      items.push({ kind: "gap", t0: outro.startMs, t1: outro.endMs, text: "" });
    }
    return items;
  }

  function locateRow(times, posMs) {
    let lo = 0;
    let hi = times.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (times[mid] <= posMs) lo = mid + 1;
      else hi = mid;
    }
    return Math.max(0, lo - 1);
  }

  class LyricsSheet {
    constructor(host) {
      this.host = host;
      this.host.classList.add("sheet");
      this.viewport = document.createElement("div");
      this.viewport.className = "pan";
      this.list = document.createElement("div");
      this.list.className = "rows";
      this.viewport.appendChild(this.list);
      this.host.appendChild(this.viewport);

      this.items = [];
      this.starts = [];
      this.activeIdx = -1;
      this.offsetY = 0;
      this.cacheKey = "";
      this.scrollOffset = 0;
      this.scrollUntil = 0;
      this.lastWidth = 0;

      this.host.addEventListener("wheel", (ev) => this.handleWheel(ev), { passive: false });
      if (typeof ResizeObserver !== "undefined") {
        new ResizeObserver(() => {
          const w = this.list.clientWidth;
          if (w !== this.lastWidth) {
            this.lastWidth = w;
            this.measure();
            if (this.activeIdx >= 0) this.focusRow(this.activeIdx, true);
          }
        }).observe(this.host);
      }
      this.setEmpty("♪ Czekam na odtworzenie utworu...");
    }

    setEmpty(msg) {
      const key = `E:${msg}`;
      if (this.cacheKey === key) return;
      this.cacheKey = key;
      this.items = [];
      this.starts = [];
      this.activeIdx = -1;
      this.scrollOffset = 0;
      this.viewport.style.transform = "";
      this.host.classList.remove("browsing");
      this.list.innerHTML = "";
      const node = document.createElement("div");
      node.className = "sheet-empty";
      node.textContent = msg;
      this.list.appendChild(node);
    }

    setLyrics(songKey, lines, gaps, durationMs) {
      if (!lines || !lines.length) {
        this.setEmpty(
          songKey ? "♪ coś się, coś się popsuło i nie ma tekstu :3" : "♪ Czekam na odtworzenie utworu..."
        );
        return;
      }
      const effGaps = gaps && gaps.length ? gaps : findGaps(lines, durationMs);
      const key = `${songKey}:${lines.length}:${lines[0].time}:${lines[lines.length - 1].time}:${effGaps.length}`;
      if (key === this.cacheKey) return;
      this.cacheKey = key;

      const timeline = buildTimeline(lines, effGaps, durationMs);
      this.list.innerHTML = "";
      this.activeIdx = -1;
      this.scrollOffset = 0;
      this.viewport.style.transform = "";
      this.host.classList.remove("browsing");

      this.items = timeline.map((entry, idx) => {
        const el = document.createElement("div");
        el.className = "ln";
        el.dataset.i = String(idx);
        let dots = null;
        if (entry.kind === "gap") {
          el.classList.add("dots");
          dots = document.createElement("div");
          dots.className = "dw";
          dots.innerHTML = "<i></i><i></i><i></i>";
          el.appendChild(dots);
        } else {
          el.textContent = entry.text;
        }
        this.list.appendChild(el);
        return { ...entry, el, dots, top: 0, h: 0 };
      });
      this.starts = this.items.map((x) => x.t0);
      this.measure();
    }

    measure() {
      for (const item of this.items) {
        item.top = item.el.offsetTop;
        item.h = item.el.offsetHeight;
      }
    }

    handleWheel(ev) {
      if (!this.items.length) return;
      ev.preventDefault();
      const maxTop = this.items[this.items.length - 1].top;
      this.scrollOffset = clamp(this.scrollOffset + ev.deltaY * 0.85, -this.offsetY, maxTop - this.offsetY);
      this.scrollUntil = performance.now() + HOLD_MS;
      this.host.classList.add("browsing");
      this.viewport.style.transform = `translate3d(0, ${-this.scrollOffset}px, 0)`;
    }

    focusRow(idx, instant) {
      const target = clamp(idx, 0, this.items.length - 1);
      const jump = this.activeIdx < 0 || Math.abs(target - this.activeIdx) > 6;
      const snap = instant || jump;
      if (snap) this.list.classList.add("nt");
      this.activeIdx = target;
      this.offsetY = this.items[target].top;
      const ty = `translate3d(0, ${-this.offsetY}px, 0)`;

      for (let i = 0; i < this.items.length; i++) {
        const item = this.items[i];
        const dist = clamp(i - target, -4, 5);
        item.el.dataset.d = String(dist);
        item.el.classList.toggle("now", i === target);
        item.el.style.setProperty("--dl", snap ? "0ms" : `${clamp(i - target, 0, 5) * 40}ms`);
        item.el.style.transform = ty;
        item.el.classList.toggle("off", Math.abs(item.top - this.offsetY) > Math.max(480, this.host.clientHeight + 160));
      }
      if (snap) {
        void this.list.offsetWidth;
        this.list.classList.remove("nt");
      }
    }

    updateDots(posMs, nowS, playing) {
      const active = this.items[this.activeIdx];
      for (let i = 0; i < this.items.length; i++) {
        const item = this.items[i];
        if (!item.dots) continue;
        const isCurrent = item === active;
        item.dots.classList.toggle("live", isCurrent);
        if (!isCurrent) {
          item.dots.style.removeProperty("--s");
          continue;
        }
        const span = Math.max(1, item.t1 - item.t0);
        const prog = clamp((posMs - item.t0) / span, 0, 1);
        const pulse = playing ? 1 + 0.08 * Math.sin(nowS * 2.6) : 1;
        const edge = Math.min(clamp((posMs - item.t0) / 350, 0, 1), clamp((item.t1 - posMs) / 350, 0, 1));
        item.dots.style.setProperty("--s", (pulse * (0.65 + 0.35 * edge)).toFixed(3));
        item.dots.style.setProperty("--l0", (0.3 + 0.7 * clamp(prog * 3, 0, 1)).toFixed(2));
        item.dots.style.setProperty("--l1", (0.3 + 0.7 * clamp(prog * 3 - 1, 0, 1)).toFixed(2));
        item.dots.style.setProperty("--l2", (0.3 + 0.7 * clamp(prog * 3 - 2, 0, 1)).toFixed(2));
      }
    }

    frame(posMs, nowS, playing) {
      if (!this.items.length) return;
      if (this.scrollUntil && performance.now() > this.scrollUntil) {
        this.scrollUntil = 0;
        this.scrollOffset = 0;
        this.viewport.style.transform = "";
        this.host.classList.remove("browsing");
      }
      const nextIdx = locateRow(this.starts, posMs);
      if (nextIdx !== this.activeIdx) {
        this.focusRow(nextIdx, false);
      }
      this.updateDots(posMs, nowS, playing);
    }
  }

  global.LyricsSheet = LyricsSheet;
})(window);
