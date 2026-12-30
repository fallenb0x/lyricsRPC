use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub type Area = (i32, i32, i32, i32);

pub const SNAP_THRESHOLD: i32 = 24;
pub const SNAP_MARGIN: i32 = 12;
pub const DEFAULT_OVERLAY_SIZE: i64 = 30;
pub const MIN_OVERLAY_SIZE: i64 = 16;
pub const MAX_OVERLAY_SIZE: i64 = 72;
pub const OVERLAY_ROWS: i32 = 3;
pub const LINE_RATIO: f64 = 1.3;

pub fn ease_out(p: f64) -> f64 {
    let t = p.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn snap_axis(pos: i32, size: i32, lo: i32, hi: i32, center: bool, thr: i32, margin: i32) -> i32 {
    if hi - lo <= size {
        return lo;
    }
    let min_edge = lo + margin;
    let max_edge = hi - margin - size;
    let mut best = pos;
    let mut best_dist = thr + 1;

    if pos < min_edge || (pos - min_edge).abs() <= thr {
        let d = (pos - min_edge).abs();
        if pos < min_edge || d < best_dist {
            best = min_edge;
            best_dist = d;
        }
    }
    if pos > max_edge || (pos - max_edge).abs() <= thr {
        let d = (pos - max_edge).abs();
        if pos > max_edge || d < best_dist {
            best = max_edge;
            best_dist = d;
        }
    }
    if center {
        let mid = lo + (hi - lo - size) / 2;
        let d = (pos - mid).abs();
        if d <= thr && d < best_dist {
            best = mid;
        }
    }
    best.clamp(lo, hi - size)
}

pub fn snap_position(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    area: Area,
    threshold: i32,
    margin: i32,
) -> (i32, i32) {
    let (l, t, r, b) = area;
    (
        snap_axis(x, w, l, r, true, threshold, margin),
        snap_axis(y, h, t, b, false, threshold, margin),
    )
}

fn split_signed_pair(s: &str) -> Option<(i32, i32)> {
    let rest = s.trim().strip_prefix('+')?;
    let (xs, ys) = rest.split_once('+')?;
    Some((xs.parse().ok()?, ys.parse().ok()?))
}

pub fn parse_position(geometry: &str) -> Option<(i32, i32)> {
    let s = geometry.trim();
    if let Some((_, tail)) = s.split_once('x') {
        let pos_start = tail.find('+')?;
        return split_signed_pair(&tail[pos_start..]);
    }
    split_signed_pair(s)
}

pub fn parse_geometry(s: &str) -> Option<(i32, i32, i32, i32)> {
    let trimmed = s.trim();
    let (w_str, rest) = trimmed.split_once('x')?;
    let plus = rest.find('+')?;
    let h_str = &rest[..plus];
    let (x, y) = split_signed_pair(&rest[plus..])?;
    let w: i32 = w_str.parse().ok()?;
    let h: i32 = h_str.parse().ok()?;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some((w, h, x, y))
}

pub fn format_geometry(w: i32, h: i32, x: i32, y: i32) -> String {
    format!("{w}x{h}+{x}+{y}")
}

pub fn clamp_rect(x: i32, y: i32, w: i32, h: i32, work: Area) -> (i32, i32) {
    let (l, t, r, b) = work;
    let cx = if r - l >= w {
        x.clamp(l, r - w)
    } else {
        l + (r - l - w) / 2
    };
    let cy = if b - t >= h { y.clamp(t, b - h) } else { t };
    (cx, cy)
}

pub fn anchor_for(x: i32, y: i32, w: i32, h: i32, work: Option<Area>) -> (i32, i32, bool) {
    let cx = x + w / 2;
    let pin_top = work.is_some_and(|wk| (y as f64 + h as f64 * 0.5) < (wk.1 + wk.3) as f64 * 0.5);
    if pin_top {
        (cx, y, true)
    } else {
        (cx, y + h, false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayMetrics {
    pub w: i32,
    pub h: i32,
    pub s: f64,
    pub px: i32,
    pub npx: i32,
    pub lh: i32,
    pub nlh: i32,
    pub pad: i32,
    pub bar: i32,
    pub gap: i32,
}

pub fn overlay_metrics(size: i64, dpi: u32, work_w: i32, show_next: bool) -> OverlayMetrics {
    let s = dpi.max(1) as f64 / 96.0;
    let clamped = size.clamp(MIN_OVERLAY_SIZE, MAX_OVERLAY_SIZE) as f64;
    let px = (clamped * s).round().max(8.0) as i32;
    let npx = (px as f64 * 0.62).round().max(8.0) as i32;
    let lh = (px as f64 * LINE_RATIO).round() as i32;
    let nlh = (npx as f64 * LINE_RATIO).round() as i32;
    let pad = (px as f64 * 0.40).round().max(8.0) as i32;
    let bar = (26.0 * s).round() as i32;
    let gap = (px as f64 * 0.16).round() as i32;
    let max_w = (work_w - (16.0 * s).round() as i32).max(200);
    let target_w = ((560.0 * s).round() as i32).max(px * 30);
    let w = max_w.min(target_w);
    let extra = if show_next { gap + nlh } else { 0 };
    let h = bar + pad + OVERLAY_ROWS * lh + extra + pad;
    OverlayMetrics {
        w,
        h,
        s,
        px,
        npx,
        lh,
        nlh,
        pad,
        bar,
        gap,
    }
}

pub fn default_overlay_anchor(work: Area, dpi: u32) -> (i32, i32, bool) {
    let s = dpi.max(1) as f64 / 96.0;
    ((work.0 + work.2) / 2, work.3 - (36.0 * s) as i32, false)
}

#[derive(Default)]
struct DebounceInner {
    pending: Option<String>,
    due: Option<Instant>,
    active: bool,
}

#[derive(Default)]
pub struct Debounce {
    state: Mutex<DebounceInner>,
    cv: Condvar,
}

impl Debounce {
    pub fn push(
        self: &Arc<Self>,
        value: String,
        delay: Duration,
        sink: Arc<dyn Fn(String) + Send + Sync>,
    ) {
        let should_spawn = {
            let mut inner = self.state.lock().unwrap();
            inner.pending = Some(value);
            inner.due = Some(Instant::now() + delay);
            let spawn = !inner.active;
            inner.active = true;
            self.cv.notify_one();
            spawn
        };
        if !should_spawn {
            return;
        }
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let maybe_val = {
                let mut inner = me.state.lock().unwrap();
                loop {
                    let Some(due) = inner.due else {
                        inner.active = false;
                        return;
                    };
                    let now = Instant::now();
                    if due <= now {
                        inner.due = None;
                        inner.active = false;
                        break inner.pending.take();
                    }
                    let (guard, _) = me.cv.wait_timeout(inner, due - now).unwrap();
                    inner = guard;
                }
            };
            if let Some(v) = maybe_val {
                sink(v);
            }
        });
    }

    pub fn flush(&self, sink: impl FnOnce(String)) {
        let val = {
            let mut inner = self.state.lock().unwrap();
            inner.due = None;
            let v = inner.pending.take();
            self.cv.notify_one();
            v
        };
        if let Some(v) = val {
            sink(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = (0, 0, 1920, 1040);

    #[test]
    fn snaps_to_near_edges_and_corners() {
        assert_eq!(snap_position(5, 8, 440, 68, AREA, 24, 12), (12, 12));
        assert_eq!(
            snap_position(1920 - 440 - 3, 1040 - 68 - 5, 440, 68, AREA, 24, 12),
            (1920 - 440 - 12, 1040 - 68 - 12)
        );
        assert_eq!(
            snap_position(745, 400, 440, 68, AREA, 24, 12),
            ((1920 - 440) / 2, 400)
        );
        assert_eq!(snap_position(300, 400, 440, 68, AREA, 24, 12), (300, 400));
    }

    #[test]
    fn handles_multi_monitor_and_clamping() {
        let left: Area = (-1920, 0, 0, 1080);
        assert_eq!(snap_position(-1915, 4, 440, 68, left, 24, 12), (-1908, 12));
        assert_eq!(clamp_rect(-50, -50, 500, 100, AREA), (0, 0));
        assert_eq!(clamp_rect(1900, 1000, 500, 100, AREA), (1420, 940));
    }

    #[test]
    fn geometry_strings_round_trip() {
        assert_eq!(parse_position("440x68+10+-5"), Some((10, -5)));
        assert_eq!(parse_geometry("800x120+-1280+0"), Some((800, 120, -1280, 0)));
        assert_eq!(format_geometry(800, 120, -3, 4), "800x120+-3+4");
    }

    #[test]
    fn overlay_metrics_scale_with_dpi_and_next_line() {
        let a = overlay_metrics(30, 96, 1920, true);
        assert_eq!((a.px, a.npx, a.pad, a.bar), (30, 19, 12, 26));
        let no_next = overlay_metrics(30, 96, 1920, false);
        assert_eq!(a.h - no_next.h, a.gap + a.nlh);
        let hi = overlay_metrics(30, 192, 3840, true);
        assert_eq!((hi.px, hi.bar), (60, 52));
    }

    #[test]
    fn anchor_and_default_position() {
        assert_eq!(anchor_for(100, 900, 600, 100, Some(AREA)), (400, 1000, false));
        assert_eq!(anchor_for(100, 20, 600, 100, Some(AREA)), (400, 20, true));
        assert_eq!(default_overlay_anchor(AREA, 96), (960, 1004, false));
    }
}
