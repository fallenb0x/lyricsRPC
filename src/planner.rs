use crate::lyrics::{Gap, SongLyrics};
use crate::template::{fits_stacked, utf16_len};
use std::collections::VecDeque;

pub const TITLE: &str = "\u{0}title";
pub const GAP: &str = "\u{0}gap";
pub const PLAN_HORIZON_MS: f64 = 30_000.0;
const GAP_TAIL_MS: f64 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Line,
    Gap,
    Title,
    Blank,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub kind: Kind,
    pub start: i64,
    pub end: i64,
    pub text: String,
    pub idx: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Publish {
    pub t: f64,
    pub kind: Kind,
    pub lines: Vec<String>,
    pub start: i64,
    pub end: i64,
    pub first: Option<usize>,
    pub last: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub calls: usize,
    pub window_ms: f64,
    pub max_state: usize,
    pub max_line2: usize,
    pub max_lines: usize,
    pub horizon_ms: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            calls: 5,
            window_ms: 20_000.0,
            max_state: 128,
            max_line2: 128,
            max_lines: 4,
            horizon_ms: PLAN_HORIZON_MS,
        }
    }
}

pub fn shown_for(p: &Publish) -> Vec<String> {
    match p.kind {
        Kind::Line => {
            let mut out = p.lines.clone();
            out.sort();
            out.dedup();
            out
        }
        Kind::Gap => vec![GAP.to_string()],
        _ => vec![TITLE.to_string()],
    }
}

pub fn build_units(lyrics: Option<&SongLyrics>, duration_ms: i64, gaps: &[Gap]) -> Vec<Unit> {
    let total = duration_ms.max(0);
    let Some(sheet) = lyrics.filter(|l| !l.lines.is_empty()) else {
        let end = if total > 0 { total } else { 1_000_000_000_000 };
        return vec![Unit {
            kind: Kind::Title,
            start: 0,
            end,
            text: TITLE.to_string(),
            idx: None,
        }];
    };

    let mut timeline: Vec<Unit> = Vec::with_capacity(sheet.lines.len() + 1);
    for (i, line) in sheet.lines.iter().enumerate() {
        let next_start = sheet
            .lines
            .get(i + 1)
            .map_or_else(|| total.max(line.time_ms + 5000), |n| n.time_ms);
        let text = line.text.trim();
        if text.is_empty() {
            timeline.push(Unit {
                kind: Kind::Blank,
                start: line.time_ms,
                end: next_start,
                text: String::new(),
                idx: Some(i),
            });
            continue;
        }
        if let Some(prev) = timeline.last_mut() {
            if prev.kind == Kind::Line && prev.text == text {
                prev.end = prev.end.max(next_start);
                continue;
            }
        }
        timeline.push(Unit {
            kind: Kind::Line,
            start: line.time_ms,
            end: next_start,
            text: text.to_string(),
            idx: Some(i),
        });
    }

    if let Some(first_start) = timeline.first().map(|u| u.start) {
        if first_start > 0 {
            timeline.insert(
                0,
                Unit {
                    kind: Kind::Title,
                    start: 0,
                    end: first_start,
                    text: TITLE.to_string(),
                    idx: None,
                },
            );
        }
    }

    let mut sorted_gaps: Vec<&Gap> = gaps.iter().collect();
    sorted_gaps.sort_by_key(|g| g.start_ms);

    for gap in sorted_gaps {
        let mut sliced = Vec::with_capacity(timeline.len() + 2);
        for seg in timeline {
            if seg.end <= gap.start_ms || seg.start >= gap.end_ms {
                sliced.push(seg);
                continue;
            }
            if seg.start < gap.start_ms {
                sliced.push(Unit {
                    end: gap.start_ms,
                    ..seg.clone()
                });
            }
            if seg.end > gap.end_ms {
                sliced.push(Unit {
                    start: gap.end_ms,
                    ..seg
                });
            }
        }
        sliced.push(Unit {
            kind: Kind::Gap,
            start: gap.start_ms,
            end: gap.end_ms,
            text: GAP.to_string(),
            idx: None,
        });
        sliced.sort_by_key(|u| u.start);
        timeline = sliced;
    }

    timeline.retain(|u| u.end > u.start);
    timeline
}

fn sep_width(prev_text: &str) -> i64 {
    if prev_text.ends_with(['.', '!', '?', ';', ',']) {
        1
    } else {
        2
    }
}

fn target_group_size(
    units: &[Unit],
    cur: usize,
    send_at: f64,
    active_sends: &VecDeque<f64>,
    lim: Limits,
) -> usize {
    let max_l = lim.max_lines.clamp(1, 4);
    let win_end = send_at + lim.window_ms;

    let mut upcoming = 0usize;
    let mut covered_end = send_at;
    for u in &units[cur..] {
        if (u.start as f64) >= win_end {
            break;
        }
        if u.kind == Kind::Line {
            upcoming += 1;
            covered_end = covered_end.max((u.end as f64).min(win_end));
        }
    }

    if upcoming <= 1 {
        return 1;
    }

    let span = (covered_end - send_at).max(4_000.0);
    let projected = if span < lim.window_ms {
        (upcoming as f64 * lim.window_ms / span).ceil() as usize
    } else {
        upcoming
    };

    let density_target = if projected <= lim.calls {
        1
    } else {
        projected.div_ceil(lim.calls).clamp(1, max_l)
    };

    let mut slots_open = lim.calls.saturating_sub(active_sends.len());
    for &ts in active_sends {
        if ts + lim.window_ms <= win_end {
            slots_open = slots_open.saturating_add(1);
        }
    }
    let slots_open = slots_open.max(1);
    let budget_target = upcoming.div_ceil(slots_open).clamp(1, max_l);

    let mut target = density_target.max(budget_target);

    if active_sends.len() + 1 >= lim.calls && target == 1 {
        if let Some(next_u) = units.get(cur + 1) {
            let reopen = active_sends
                .front()
                .map_or(send_at, |ts| ts + lim.window_ms);
            if next_u.kind == Kind::Line && (next_u.start as f64) < reopen {
                target = 2.min(max_l);
            }
        }
    }

    target
}

pub fn plan(
    units: &[Unit],
    pos_ms: f64,
    history_ms: &[f64],
    shown: &[String],
    gate_ms: f64,
    lim: Limits,
) -> Vec<Publish> {
    if lim.calls == 0 || units.is_empty() {
        return Vec::new();
    }

    let mut idx = 0usize;
    while idx < units.len() && (units[idx].end as f64) <= pos_ms {
        idx += 1;
    }
    let horizon_end = pos_ms + lim.horizon_ms;
    let mut end_idx = idx;
    while end_idx < units.len() && (units[end_idx].start as f64) < horizon_end {
        end_idx += 1;
    }
    if idx >= end_idx {
        return Vec::new();
    }

    let mut hist: Vec<f64> = history_ms.to_vec();
    hist.sort_by(f64::total_cmp);
    let skip = hist.len().saturating_sub(lim.calls);
    let mut sends: VecDeque<f64> = hist.into_iter().skip(skip).collect();
    let mut current_shown: Vec<String> = shown.to_vec();
    let mut plan_out: Vec<Publish> = Vec::new();

    while idx < end_idx {
        let seg = &units[idx];
        if seg.kind == Kind::Blank {
            idx += 1;
            continue;
        }
        if current_shown.iter().any(|s| s == &seg.text) {
            idx += 1;
            continue;
        }

        let seg_start = (seg.start as f64).max(pos_ms);
        let last_send = sends.back().copied().unwrap_or(f64::NEG_INFINITY);
        let slot_ready = if sends.len() >= lim.calls {
            sends[sends.len() - lim.calls] + lim.window_ms
        } else {
            f64::NEG_INFINITY
        };
        let t = seg_start.max(slot_ready).max(last_send).max(gate_ms);

        let tail = if seg.kind == Kind::Gap {
            GAP_TAIL_MS
        } else {
            0.0
        };
        if t >= seg.end as f64 - tail {
            idx += 1;
            continue;
        }

        while sends.front().is_some_and(|&ts| ts + lim.window_ms <= t) {
            sends.pop_front();
        }

        if seg.kind != Kind::Line {
            let ev = Publish {
                t,
                kind: seg.kind,
                lines: Vec::new(),
                start: seg.start,
                end: seg.end,
                first: None,
                last: None,
            };
            sends.push_back(t);
            current_shown = shown_for(&ev);
            plan_out.push(ev);
            idx += 1;
            continue;
        }

        let wanted = target_group_size(units, idx, t, &sends, lim);
        let max_end = end_idx.min(idx + wanted);
        let mut group_lines: Vec<String> = Vec::with_capacity(wanted);
        let mut lens: Vec<i64> = Vec::with_capacity(wanted);
        let mut seps: Vec<i64> = Vec::with_capacity(wanted);
        let mut last_idx = idx;

        for j in idx..max_end {
            let cand = &units[j];
            if cand.kind != Kind::Line {
                break;
            }
            let w = utf16_len(&cand.text) as i64;
            let sep = if j == idx {
                0
            } else {
                sep_width(&units[j - 1].text)
            };
            lens.push(w);
            seps.push(sep);
            if j > idx
                && !fits_stacked(&lens, &seps, lim.max_state as i64, lim.max_line2 as i64)
            {
                lens.pop();
                seps.pop();
                break;
            }
            group_lines.push(cand.text.clone());
            last_idx = j;
        }

        let ev = Publish {
            t,
            kind: Kind::Line,
            lines: group_lines,
            start: units[idx].start,
            end: units[last_idx].end,
            first: units[idx].idx,
            last: units[last_idx].idx,
        };
        sends.push_back(t);
        current_shown = shown_for(&ev);
        plan_out.push(ev);
        idx = last_idx + 1;
    }

    plan_out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LyricsLine;

    fn sheet(lines: &[(i64, &str)]) -> SongLyrics {
        SongLyrics {
            lines: lines
                .iter()
                .map(|&(time_ms, text)| LyricsLine {
                    time_ms,
                    text: text.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn slow_lines_go_out_one_at_a_time() {
        let l = sheet(&[(1000, "a"), (6000, "b"), (11000, "c")]);
        let units = build_units(Some(&l), 20_000, &[]);
        assert_eq!(units[0].kind, Kind::Title);
        let p = plan(&units, 1000.0, &[], &[], 1000.0, Limits::default());
        assert_eq!(p[0].t, 1000.0);
        assert_eq!(p[0].lines, vec!["a"]);
        assert_eq!(p[1].t, 6000.0);
        assert_eq!(p[1].lines, vec!["b"]);
    }

    #[test]
    fn dense_lines_pack_up_to_four_and_respect_window() {
        let lines: Vec<(i64, String)> = (0..25)
            .map(|i| (i * 800, format!("line {i:02}")))
            .collect();
        let refs: Vec<(i64, &str)> = lines.iter().map(|(t, s)| (*t, s.as_str())).collect();
        let units = build_units(Some(&sheet(&refs)), 24_000, &[]);
        let p = plan(&units, 0.0, &[], &[], 0.0, Limits::default());
        assert!(p.iter().any(|e| e.lines.len() >= 3));
        assert!(p.iter().all(|e| e.lines.len() <= 4));
        for i in 0..p.len() {
            let count = p[i..].iter().take_while(|x| x.t < p[i].t + 20_000.0).count();
            assert!(count <= 5);
        }
    }

    #[test]
    fn consecutive_duplicate_lines_are_collapsed() {
        let l = sheet(&[(0, "yeah"), (800, "yeah"), (1600, "yeah"), (2400, "next")]);
        let units = build_units(Some(&l), 10_000, &[]);
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].text, "yeah");
        assert_eq!(units[0].end, 2400);
    }

    #[test]
    fn already_shown_text_is_not_resent() {
        let l = sheet(&[(0, "same"), (5000, "same")]);
        let units = build_units(Some(&l), 10_000, &[]);
        let p = plan(&units, 0.0, &[], &["same".to_string()], 0.0, Limits::default());
        assert!(p.is_empty());
    }

    #[test]
    fn no_lyrics_produces_single_title_unit() {
        let units = build_units(None, 120_000, &[]);
        assert_eq!(units.len(), 1);
        let p = plan(&units, 0.0, &[], &[], 1500.0, Limits::default());
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].kind, Kind::Title);
        assert_eq!(p[0].t, 1500.0);
    }

    #[test]
    fn full_ledger_respects_window_and_waits() {
        let l = sheet(&[(0, "one"), (2000, "two"), (22_000, "three")]);
        let units = build_units(Some(&l), 30_000, &[]);
        let hist = [-1000.0, -800.0, -600.0, -400.0, -200.0];
        let p = plan(&units, 0.0, &hist, &[], 0.0, Limits::default());
        assert!(!p.is_empty());
        assert!(p[0].t >= 19_000.0 - 1e-6);
    }

    #[test]
    fn two_line_budget_packs_two_ninety_char_lines() {
        let a = "a".repeat(90);
        let b = "b".repeat(90);
        let l = sheet(&[(0, &a), (1000, &b)]);
        let units = build_units(Some(&l), 10_000, &[]);
        let hist = [-400.0, -300.0, -200.0, -100.0];
        let p = plan(&units, 0.0, &hist, &[], 0.0, Limits::default());
        assert_eq!(p[0].lines.len(), 2);
    }
}
