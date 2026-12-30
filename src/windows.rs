use crate::settings::{
    AppSettingsPatch, MiniSettings, MiniSettingsPatch, OverlaySettings, OverlaySettingsPatch,
};
use crate::state::AppState;
use crate::win_geom::{
    anchor_for, clamp_rect, default_overlay_anchor, ease_out, format_geometry, overlay_metrics,
    parse_geometry, parse_position, snap_position, Debounce, OverlayMetrics, SNAP_MARGIN,
    SNAP_THRESHOLD,
};
use crate::win_mon;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

pub const MINI_LABEL: &str = "mini";
pub const OVERLAY_LABEL: &str = "overlay";
const MINI_WIDTH: f64 = 440.0;
const MINI_HEIGHT: f64 = 68.0;
const DRAG_SETTLE: Duration = Duration::from_millis(300);
const ECHO_GUARD: Duration = Duration::from_millis(250);
const GLIDE_DURATION_MS: f64 = 200.0;
const GEOMETRY_SAVE_DELAY: Duration = Duration::from_millis(400);
const TOPMOST_INTERVAL: Duration = Duration::from_millis(2000);

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayLayout {
    pub w: f64,
    pub h: f64,
    pub px: f64,
    pub npx: f64,
    pub lh: f64,
    pub nlh: f64,
    pub pad: f64,
    pub bar: f64,
    pub gap: f64,
}

fn to_css_px(px: i32, scale: f64) -> f64 {
    ((px as f64 / scale) * 10.0).round() / 10.0
}

pub fn layout_from_metrics(m: &OverlayMetrics) -> OverlayLayout {
    OverlayLayout {
        w: to_css_px(m.w, m.s),
        h: to_css_px(m.h, m.s),
        px: to_css_px(m.px, m.s),
        npx: to_css_px(m.npx, m.s),
        lh: to_css_px(m.lh, m.s),
        nlh: to_css_px(m.nlh, m.s),
        pad: to_css_px(m.pad, m.s),
        bar: to_css_px(m.bar, m.s),
        gap: to_css_px(m.gap, m.s),
    }
}

#[derive(Default)]
struct MiniState {
    open: AtomicBool,
    generation: AtomicU64,
    last_own_move: AtomicU64,
    drag_time: Mutex<Option<Instant>>,
    settling: AtomicBool,
    glide_gen: AtomicU64,
    applied: Mutex<Option<bool>>,
}

#[derive(Default)]
struct OverlayState {
    open: AtomicBool,
    shown: AtomicBool,
    generation: AtomicU64,
    last_own_move: AtomicU64,
    drag_time: Mutex<Option<Instant>>,
    settling: AtomicBool,
    anchor: Mutex<Option<(i32, i32, bool)>>,
    metrics: Mutex<Option<OverlayMetrics>>,
    anchor_loaded: AtomicBool,
    applied: Mutex<Option<(i64, bool, bool)>>,
    keeper_started: AtomicBool,
    geo_debounce: Arc<Debounce>,
}

#[derive(Default)]
pub struct WindowManager {
    lifecycle_lock: Mutex<()>,
    epoch: Mutex<Option<Instant>>,
    mini: MiniState,
    overlay: OverlayState,
}

impl WindowManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn elapsed_ms(&self) -> u64 {
        let mut start = self.epoch.lock().unwrap();
        start.get_or_insert_with(Instant::now).elapsed().as_millis() as u64 + 1
    }

    fn stamp_move(slot: &AtomicU64, now: u64) {
        slot.store(now, Ordering::SeqCst);
    }

    fn is_own_move_echo(slot: &AtomicU64, now: u64) -> bool {
        let prev = slot.load(Ordering::SeqCst);
        prev != 0 && now.saturating_sub(prev) < ECHO_GUARD.as_millis() as u64
    }

    pub fn is_mini_open(&self) -> bool {
        self.mini.open.load(Ordering::SeqCst)
    }

    pub fn is_overlay_open(&self) -> bool {
        self.overlay.open.load(Ordering::SeqCst)
    }

    pub fn current_overlay_layout(&self, ov: &OverlaySettings) -> OverlayLayout {
        let metrics = self
            .overlay
            .metrics
            .lock()
            .unwrap()
            .unwrap_or_else(|| overlay_metrics(ov.font_size, 96, 1920, ov.show_next_line));
        layout_from_metrics(&metrics)
    }

    fn resolve_monitor(app: &AppHandle, x: i32, y: i32, primary: bool) -> win_mon::MonitorInfo {
        if let Some(info) = win_mon::monitor_at(x, y, primary) {
            return info;
        }
        let fallback = app
            .monitor_from_point(x as f64, y as f64)
            .ok()
            .flatten()
            .or_else(|| app.primary_monitor().ok().flatten());
        match fallback {
            Some(m) => {
                let p = m.position();
                let s = m.size();
                win_mon::MonitorInfo {
                    work: (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32),
                    dpi: (m.scale_factor() * 96.0).round() as u32,
                    found: true,
                }
            }
            None => win_mon::MonitorInfo {
                work: (0, 0, 1920, 1040),
                dpi: 96,
                found: false,
            },
        }
    }

    #[cfg(windows)]
    fn hwnd_of(w: &WebviewWindow) -> Option<isize> {
        w.hwnd().ok().map(|h| h.0 as isize)
    }

    #[cfg(not(windows))]
    fn hwnd_of(_w: &WebviewWindow) -> Option<isize> {
        None
    }

    fn read_geometry(w: &WebviewWindow) -> Option<(i32, i32, i32, i32)> {
        let pos = w.outer_position().ok()?;
        let size = w.outer_size().ok()?;
        Some((size.width as i32, size.height as i32, pos.x, pos.y))
    }

    fn wait_for_label_release(app: &AppHandle, label: &str) {
        for _ in 0..100 {
            if app.get_webview_window(label).is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn move_window(
        &self,
        w: &WebviewWindow,
        move_stamp: &AtomicU64,
        size: Option<(i32, i32)>,
        pos: (i32, i32),
        round_corners: bool,
    ) {
        Self::stamp_move(move_stamp, self.elapsed_ms());
        let _ = w.set_position(PhysicalPosition::new(pos.0, pos.1));
        if let Some((sw, sh)) = size {
            let _ = w.set_size(PhysicalSize::new(sw.max(1) as u32, sh.max(1) as u32));
            let _ = w.set_position(PhysicalPosition::new(pos.0, pos.1));
            if round_corners {
                if let Some(h) = Self::hwnd_of(w) {
                    win_mon::round_region(h, sw, sh);
                }
            }
        }
        Self::stamp_move(move_stamp, self.elapsed_ms());
    }

    fn start_topmost_refresh(self: &Arc<Self>, app: AppHandle) {
        if self.overlay.keeper_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("overlay-topmost".into())
            .spawn(move || loop {
                std::thread::sleep(TOPMOST_INTERVAL);
                if me.overlay.open.load(Ordering::SeqCst) && me.overlay.shown.load(Ordering::SeqCst)
                {
                    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
                        if let Some(hwnd) = Self::hwnd_of(&win) {
                            win_mon::raise_topmost(hwnd);
                        }
                    }
                }
            })
            .ok();
    }

    pub fn sync_mini(self: &Arc<Self>, app: &AppHandle, state: &AppState, cfg: &MiniSettings) {
        if cfg.enabled {
            if !self.is_mini_open() {
                if let Err(e) = self.open_mini(app, state, cfg) {
                    crate::log::info(&format!("Mini Player open failed: {e}"));
                }
            } else {
                self.reapply_mini(app, cfg);
            }
        } else if self.is_mini_open() {
            self.close_mini(app, state);
        }
    }

    pub fn sync_overlay(self: &Arc<Self>, app: &AppHandle, state: &AppState, cfg: &OverlaySettings) {
        if cfg.enabled {
            if !self.is_overlay_open() {
                if let Err(e) = self.open_overlay(app, state, cfg) {
                    crate::log::info(&format!("Overlay open failed: {e}"));
                }
            } else {
                self.reapply_overlay(app, cfg);
            }
        } else if self.is_overlay_open() {
            self.close_overlay(app, state);
        }
    }

    pub fn open_mini(
        self: &Arc<Self>,
        app: &AppHandle,
        state: &AppState,
        cfg: &MiniSettings,
    ) -> Result<(), String> {
        let _guard = self.lifecycle_lock.lock().unwrap();
        if self.mini.open.load(Ordering::SeqCst) {
            return Ok(());
        }
        Self::wait_for_label_release(app, MINI_LABEL);

        let saved = parse_position(&cfg.geometry);
        let mon = match saved {
            Some((x, y)) => Self::resolve_monitor(app, x, y, false),
            None => Self::resolve_monitor(app, 0, 0, true),
        };
        let scale = mon.dpi as f64 / 96.0;
        let w = (MINI_WIDTH * scale).round() as i32;
        let h = (MINI_HEIGHT * scale).round() as i32;
        let initial_pos =
            saved.unwrap_or((mon.work.0 + (mon.work.2 - mon.work.0 - w) / 2, mon.work.1 + 40));
        let target_mon =
            Self::resolve_monitor(app, initial_pos.0 + w / 2, initial_pos.1 + h / 2, false);
        let (x, y) = snap_position(initial_pos.0, initial_pos.1, w, h, target_mon.work, 0, 0);

        let win =
            WebviewWindowBuilder::new(app, MINI_LABEL, WebviewUrl::App("mini.html".into()))
            .title("LyricsRPC Mini Player")
            .inner_size(MINI_WIDTH, MINI_HEIGHT)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focusable(false)
            .focused(false)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;

        self.move_window(&win, &self.mini.last_own_move, Some((w, h)), (x, y), true);
        let _ = win.set_always_on_top(true);
        let _ = win.set_skip_taskbar(true);
        if let Some(hwnd) = Self::hwnd_of(&win) {
            win_mon::hide_from_switcher(hwnd);
            win_mon::round_region(hwnd, w, h);
            win_mon::raise_topmost(hwnd);
        }
        let _ = win.show();
        self.mini.open.store(true, Ordering::SeqCst);
        let gen = self.mini.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *self.mini.applied.lock().unwrap() = Some(cfg.locked);

        let me = Arc::clone(self);
        let app_handle = app.clone();
        let app_state = state.clone();
        win.on_window_event(move |ev| match ev {
            WindowEvent::Moved(_) => {
                if !Self::is_own_move_echo(&me.mini.last_own_move, me.elapsed_ms()) {
                    *me.mini.drag_time.lock().unwrap() = Some(Instant::now());
                    if !me.mini.settling.swap(true, Ordering::SeqCst) {
                        me.settle_mini_drag(app_handle.clone(), app_state.clone());
                    }
                }
            }
            WindowEvent::Destroyed if me.mini.generation.load(Ordering::SeqCst) == gen => {
                me.mini.open.store(false, Ordering::SeqCst);
                *me.mini.applied.lock().unwrap() = None;
            }
            _ => {}
        });

        crate::log::info(&format!("Mini Player opened at ({x}, {y})"));
        Ok(())
    }

    fn reapply_mini(&self, app: &AppHandle, cfg: &MiniSettings) {
        if *self.mini.applied.lock().unwrap() == Some(cfg.locked) {
            return;
        }
        if let Some(win) = app.get_webview_window(MINI_LABEL) {
            if let Some(hwnd) = Self::hwnd_of(&win) {
                win_mon::hide_from_switcher(hwnd);
                win_mon::raise_topmost(hwnd);
            }
            let _ = win.set_skip_taskbar(true);
            *self.mini.applied.lock().unwrap() = Some(cfg.locked);
        }
    }

    pub fn cancel_mini_glide(&self) {
        self.mini.glide_gen.fetch_add(1, Ordering::SeqCst);
    }

    fn settle_mini_drag(self: &Arc<Self>, app: AppHandle, state: AppState) {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("mini-drag-settle".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(35));
                if win_mon::left_button_down() {
                    continue;
                }
                let settled = me
                    .mini
                    .drag_time
                    .lock()
                    .unwrap()
                    .is_some_and(|t| t.elapsed() >= DRAG_SETTLE);
                if !settled {
                    continue;
                }
                me.mini.settling.store(false, Ordering::SeqCst);
                let Some(win) = app.get_webview_window(MINI_LABEL) else {
                    break;
                };
                let Some((gw, gh, gx, gy)) = Self::read_geometry(&win) else {
                    break;
                };
                let inside = win_mon::cursor_pos()
                    .is_some_and(|(cx, cy)| cx >= gx && cx < gx + gw && cy >= gy && cy < gy + gh);
                let _ = win.emit("mini-drag-end", serde_json::json!({ "inside": inside }));

                let mon = Self::resolve_monitor(&app, gx + gw / 2, gy + gh / 2, false);
                let scale = mon.dpi as f64 / 96.0;
                let tw = (MINI_WIDTH * scale).round() as i32;
                let th = (MINI_HEIGHT * scale).round() as i32;
                let (tx, ty) =
                    snap_position(gx, gy, tw, th, mon.work, SNAP_THRESHOLD, SNAP_MARGIN);

                let glide_id = me.mini.glide_gen.fetch_add(1, Ordering::SeqCst) + 1;
                if (tx, ty, tw, th) != (gx, gy, gw, gh) {
                    let steps = 12;
                    let started = Instant::now();
                    for k in 1..=steps {
                        if me.mini.glide_gen.load(Ordering::SeqCst) != glide_id {
                            break;
                        }
                        let p = ease_out(k as f64 / steps as f64);
                        let nx = gx + ((tx - gx) as f64 * p).round() as i32;
                        let ny = gy + ((ty - gy) as f64 * p).round() as i32;
                        me.move_window(
                            &win,
                            &me.mini.last_own_move,
                            (k == steps).then_some((tw, th)),
                            (nx, ny),
                            true,
                        );
                        let due_ms = (GLIDE_DURATION_MS * k as f64 / steps as f64) as u64;
                        let used_ms = started.elapsed().as_millis() as u64;
                        if due_ms > used_ms {
                            std::thread::sleep(Duration::from_millis(due_ms - used_ms));
                        }
                    }
                }
                let geom = format_geometry(tw, th, tx, ty);
                tauri::async_runtime::spawn(async move {
                    let mut mgr = state.settings.write().await;
                    if mgr.settings.mini.geometry != geom {
                        mgr.apply_patch(AppSettingsPatch {
                            mini: Some(MiniSettingsPatch {
                                geometry: Some(geom),
                                ..Default::default()
                            }),
                            ..Default::default()
                        });
                    }
                });
                break;
            })
            .ok();
    }

    pub fn close_mini(&self, app: &AppHandle, state: &AppState) {
        let _guard = self.lifecycle_lock.lock().unwrap();
        self.cancel_mini_glide();
        if let Some(win) = app.get_webview_window(MINI_LABEL) {
            if let Some((gw, gh, gx, gy)) = Self::read_geometry(&win) {
                let geom = format_geometry(gw, gh, gx, gy);
                if let Ok(mut mgr) = state.settings.try_write() {
                    if mgr.settings.mini.geometry != geom {
                        mgr.apply_patch(AppSettingsPatch {
                            mini: Some(MiniSettingsPatch {
                                geometry: Some(geom),
                                ..Default::default()
                            }),
                            ..Default::default()
                        });
                    }
                }
            }
            let _ = win.destroy();
        }
        self.mini.open.store(false, Ordering::SeqCst);
        *self.mini.applied.lock().unwrap() = None;
        crate::log::info("Mini Player closed");
    }

    pub fn popup_mini_menu(&self, app: &AppHandle, state: &AppState) {
        let Some(win) = app.get_webview_window(MINI_LABEL) else {
            return;
        };
        let (locked, fade) = state
            .settings
            .try_read()
            .map(|m| (m.settings.mini.locked, m.settings.mini.fade_on_idle))
            .unwrap_or((false, true));

        let app_c = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Ok(open_main) =
                MenuItem::with_id(&app_c, "mini:open", "Otwórz LyricsRPC", true, None::<&str>)
            else {
                return;
            };
            let Ok(lock_it) = CheckMenuItem::with_id(
                &app_c,
                "mini:lock",
                "Zablokuj pozycję",
                true,
                locked,
                None::<&str>,
            ) else {
                return;
            };
            let Ok(fade_it) = CheckMenuItem::with_id(
                &app_c,
                "mini:fade",
                "Przygasaj bez kursora",
                true,
                fade,
                None::<&str>,
            ) else {
                return;
            };
            let Ok(sep) = PredefinedMenuItem::separator(&app_c) else {
                return;
            };
            let Ok(close_it) = MenuItem::with_id(
                &app_c,
                "mini:close",
                "Zamknij Mini Player",
                true,
                None::<&str>,
            ) else {
                return;
            };
            if let Ok(menu) =
                Menu::with_items(&app_c, &[&open_main, &lock_it, &fade_it, &sep, &close_it])
            {
                let _ = win.popup_menu(&menu);
            }
        });
    }

    pub fn open_overlay(
        self: &Arc<Self>,
        app: &AppHandle,
        state: &AppState,
        cfg: &OverlaySettings,
    ) -> Result<(), String> {
        let _guard = self.lifecycle_lock.lock().unwrap();
        if self.overlay.open.load(Ordering::SeqCst) {
            return Ok(());
        }
        Self::wait_for_label_release(app, OVERLAY_LABEL);
        self.start_topmost_refresh(app.clone());

        let (anchor, mon) = {
            if !self.overlay.anchor_loaded.swap(true, Ordering::SeqCst) {
                if let Some((w, h, x, y)) = parse_geometry(&cfg.geometry) {
                    let m = Self::resolve_monitor(app, x + w / 2, y + h / 2, false);
                    *self.overlay.anchor.lock().unwrap() =
                        Some(anchor_for(x, y, w, h, Some(m.work)));
                }
            }
            let current = *self.overlay.anchor.lock().unwrap();
            match current {
                Some((cx, ey, top)) => {
                    let m = Self::resolve_monitor(app, cx, ey, false);
                    ((cx, ey, top), m)
                }
                None => {
                    let m = Self::resolve_monitor(app, 0, 0, true);
                    let a = default_overlay_anchor(m.work, m.dpi);
                    *self.overlay.anchor.lock().unwrap() = Some(a);
                    (a, m)
                }
            }
        };

        let metrics =
            overlay_metrics(cfg.font_size, mon.dpi, mon.work.2 - mon.work.0, cfg.show_next_line);
        let raw_x = anchor.0 - metrics.w / 2;
        let raw_y = if anchor.2 {
            anchor.1
        } else {
            anchor.1 - metrics.h
        };
        let (x, y) = clamp_rect(raw_x, raw_y, metrics.w, metrics.h, mon.work);

        let win =
            WebviewWindowBuilder::new(app, OVERLAY_LABEL, WebviewUrl::App("overlay.html".into()))
                .title("LyricsRPC Overlay")
                .inner_size(metrics.w as f64 / metrics.s, metrics.h as f64 / metrics.s)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .maximizable(false)
                .minimizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focusable(false)
                .focused(false)
                .visible(false)
                .build()
                .map_err(|e| e.to_string())?;

        self.move_window(
            &win,
            &self.overlay.last_own_move,
            Some((metrics.w, metrics.h)),
            (x, y),
            false,
        );
        let _ = win.set_always_on_top(true);
        let _ = win.set_skip_taskbar(true);
        let _ = win.set_ignore_cursor_events(cfg.locked);
        if let Some(hwnd) = Self::hwnd_of(&win) {
            win_mon::hide_from_switcher(hwnd);
            win_mon::raise_topmost(hwnd);
        }

        self.overlay.open.store(true, Ordering::SeqCst);
        self.overlay.shown.store(false, Ordering::SeqCst);
        let gen = self.overlay.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *self.overlay.metrics.lock().unwrap() = Some(metrics);
        *self.overlay.applied.lock().unwrap() = Some((cfg.font_size, cfg.show_next_line, cfg.locked));

        let me = Arc::clone(self);
        let app_handle = app.clone();
        let app_state = state.clone();
        win.on_window_event(move |ev| match ev {
            WindowEvent::Moved(_) => {
                if !Self::is_own_move_echo(&me.overlay.last_own_move, me.elapsed_ms()) {
                    *me.overlay.drag_time.lock().unwrap() = Some(Instant::now());
                    if !me.overlay.settling.swap(true, Ordering::SeqCst) {
                        me.settle_overlay_drag(app_handle.clone(), app_state.clone());
                    }
                }
            }
            WindowEvent::Destroyed if me.overlay.generation.load(Ordering::SeqCst) == gen => {
                me.overlay.open.store(false, Ordering::SeqCst);
                me.overlay.shown.store(false, Ordering::SeqCst);
                *me.overlay.applied.lock().unwrap() = None;
            }
            _ => {}
        });

        crate::log::info(&format!(
            "Overlay opened at ({x}, {y}) locked={}",
            cfg.locked
        ));
        Ok(())
    }

    fn reapply_overlay(&self, app: &AppHandle, cfg: &OverlaySettings) {
        let Some(win) = app.get_webview_window(OVERLAY_LABEL) else {
            return;
        };
        let desired = (cfg.font_size, cfg.show_next_line, cfg.locked);
        if *self.overlay.applied.lock().unwrap() == Some(desired) {
            return;
        }
        let anchor = self.overlay.anchor.lock().unwrap().unwrap_or_else(|| {
            let m = Self::resolve_monitor(app, 0, 0, true);
            default_overlay_anchor(m.work, m.dpi)
        });
        let mon = Self::resolve_monitor(app, anchor.0, anchor.1, false);
        let metrics =
            overlay_metrics(cfg.font_size, mon.dpi, mon.work.2 - mon.work.0, cfg.show_next_line);
        let raw_x = anchor.0 - metrics.w / 2;
        let raw_y = if anchor.2 {
            anchor.1
        } else {
            anchor.1 - metrics.h
        };
        let (x, y) = clamp_rect(raw_x, raw_y, metrics.w, metrics.h, mon.work);

        self.move_window(
            &win,
            &self.overlay.last_own_move,
            Some((metrics.w, metrics.h)),
            (x, y),
            false,
        );
        let _ = win.set_ignore_cursor_events(cfg.locked);
        if let Some(hwnd) = Self::hwnd_of(&win) {
            win_mon::hide_from_switcher(hwnd);
            win_mon::raise_topmost(hwnd);
        }
        *self.overlay.metrics.lock().unwrap() = Some(metrics);
        *self.overlay.applied.lock().unwrap() = Some(desired);
    }

    fn settle_overlay_drag(self: &Arc<Self>, app: AppHandle, state: AppState) {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("overlay-drag-settle".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(40));
                if win_mon::left_button_down() {
                    continue;
                }
                let settled = me
                    .overlay
                    .drag_time
                    .lock()
                    .unwrap()
                    .is_some_and(|t| t.elapsed() >= DRAG_SETTLE);
                if !settled {
                    continue;
                }
                me.overlay.settling.store(false, Ordering::SeqCst);
                let Some(win) = app.get_webview_window(OVERLAY_LABEL) else {
                    break;
                };
                let Some((gw, gh, gx, gy)) = Self::read_geometry(&win) else {
                    break;
                };
                let mon = Self::resolve_monitor(&app, gx + gw / 2, gy + gh / 2, false);
                let (cx, cy) = clamp_rect(gx, gy, gw, gh, mon.work);
                *me.overlay.anchor.lock().unwrap() = Some(anchor_for(cx, cy, gw, gh, Some(mon.work)));
                let geom = format_geometry(gw, gh, cx, cy);
                let st_sink = state.clone();
                let sink: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |val| {
                    let s = st_sink.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut mgr = s.settings.write().await;
                        mgr.apply_patch(AppSettingsPatch {
                            overlay: Some(OverlaySettingsPatch {
                                geometry: Some(val),
                                ..Default::default()
                            }),
                            ..Default::default()
                        });
                    });
                });
                me.overlay.geo_debounce.push(geom, GEOMETRY_SAVE_DELAY, sink);
                break;
            })
            .ok();
    }

    pub fn set_overlay_visible(&self, app: &AppHandle, visible: bool) {
        if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
            if visible {
                let _ = win.show();
                self.overlay.shown.store(true, Ordering::SeqCst);
                if let Some(hwnd) = Self::hwnd_of(&win) {
                    win_mon::hide_from_switcher(hwnd);
                    win_mon::raise_topmost(hwnd);
                }
            } else {
                self.overlay.shown.store(false, Ordering::SeqCst);
                let _ = win.hide();
            }
        }
    }

    pub fn raise_overlay(&self, app: &AppHandle) {
        if self.overlay.shown.load(Ordering::SeqCst) {
            if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
                if let Some(hwnd) = Self::hwnd_of(&win) {
                    win_mon::raise_topmost(hwnd);
                }
            }
        }
    }

    pub fn close_overlay(&self, app: &AppHandle, state: &AppState) {
        let _guard = self.lifecycle_lock.lock().unwrap();
        let st_flush = state.clone();
        self.overlay.geo_debounce.flush(|val| {
            if let Ok(mut mgr) = st_flush.settings.try_write() {
                mgr.apply_patch(AppSettingsPatch {
                    overlay: Some(OverlaySettingsPatch {
                        geometry: Some(val),
                        ..Default::default()
                    }),
                    ..Default::default()
                });
            }
        });
        if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
            let _ = win.destroy();
        }
        self.overlay.open.store(false, Ordering::SeqCst);
        self.overlay.shown.store(false, Ordering::SeqCst);
        *self.overlay.applied.lock().unwrap() = None;
        crate::log::info("Overlay closed");
    }

    pub fn close_all_aux_windows(&self, app: &AppHandle, state: &AppState) {
        self.close_mini(app, state);
        self.close_overlay(app, state);
    }
}
