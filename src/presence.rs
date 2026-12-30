use crate::lyrics::{instrumental_gaps, join_lines, SongLyrics};
use crate::planner::{self, Kind, Limits, Publish, Unit};
use crate::settings::DiscordSettings;
use crate::template::{
    build_activity, state_lyric_budget, ActivityParams, MAX_DISCORD_FIELD, MAX_GROUP_LINES,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const RATE_CALLS: usize = 5;
pub const RATE_WINDOW: Duration = Duration::from_secs(20);
pub const PAUSE_HOLD: Duration = Duration::from_millis(1500);
pub const PAUSE_RESERVE: usize = 1;
pub const PAUSED_TEXT: &str = "⏸ Paused";
pub const PLAN_DRIFT_MS: f64 = 1500.0;
pub const SEEK_SETTLE: Duration = Duration::from_millis(500);
pub const BAR_TOLERANCE: Duration = Duration::from_millis(1500);
pub const BAR_SETTLE: Duration = Duration::from_millis(2000);
pub const KNOWN_SETTLE: Duration = Duration::from_millis(400);
pub const RESUME_SETTLE: Duration = Duration::from_millis(300);
pub const CALIBRATION: Duration = Duration::from_millis(1500);
pub const BURST_WINDOW: Duration = Duration::from_millis(3000);

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceDiagnostics {
    pub rate_used: usize,
    pub rate_limit: usize,
    pub next_slot_ms: u64,
    pub dropped_lines: u32,
}

#[derive(Clone, Debug, Default)]
pub struct PresenceSnapshot {
    pub song_key: String,
    pub song_name: String,
    pub song_author: String,
    pub album_title: String,
    pub image_url: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub offset_ms: i64,
    pub lyrics: Option<SongLyrics>,
    pub discord_ready: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PresenceEffect {
    SendActivity(Value),
    ClearActivity,
    DisplayedLyric(String),
    DisplayedLines {
        raw_lines: Vec<String>,
        preview_lines: Vec<String>,
    },
    Log(String),
}

#[derive(Clone, Copy, Debug)]
enum Settle {
    Track,
    Burst,
    Resume,
}

impl Settle {
    fn wait(self, lyrics_known: bool) -> Duration {
        match self {
            Settle::Track if lyrics_known => KNOWN_SETTLE,
            Settle::Resume if lyrics_known => RESUME_SETTLE,
            Settle::Track | Settle::Burst | Settle::Resume => CALIBRATION,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owed {
    Pause,
    Disabled,
    Blacklist,
}

pub fn is_blacklisted(song_name: &str, song_author: &str, blacklist: &[String]) -> bool {
    if blacklist.is_empty() {
        return false;
    }
    let title_lc = song_name.to_lowercase();
    let author_lc = song_author.to_lowercase();
    blacklist.iter().any(|entry| {
        let needle = entry.trim().to_lowercase();
        !needle.is_empty() && (title_lc.contains(&needle) || author_lc.contains(&needle))
    })
}

pub struct Presence {
    fresh: bool,
    rl: VecDeque<Instant>,
    last_song_key: Option<String>,
    was_playing: bool,
    settle: Option<(Instant, Settle)>,
    last_change: Option<Instant>,
    resume_key: Option<String>,
    pause_since: Option<(Instant, f64)>,
    owed: Option<Owed>,
    bar_behind: Duration,
    bar_fix_at: Option<Instant>,
    seek_fix_at: Option<Instant>,
    hold_until: Option<Instant>,
    bar_at: Option<(f64, Instant)>,
    rpc_was_active: bool,
    shown: Vec<String>,
    upcoming: Option<Vec<Publish>>,
    plan_src: Option<(Option<SongLyrics>, i64)>,
    plan_anchor: (f64, Instant),
    units: Vec<Unit>,
    have_presence: bool,
    last_cfg_version: u64,
    last_image_url: String,
    rl_logged_for: Option<(String, Option<i64>)>,
    cur_key: Option<(Kind, i64)>,
    cur_seen: bool,
    pub dropped_lines: u32,
}

impl Presence {
    pub fn new(now: Instant, cfg_version: u64) -> Self {
        Self {
            fresh: true,
            rl: VecDeque::new(),
            last_song_key: None,
            was_playing: false,
            settle: None,
            last_change: None,
            resume_key: None,
            pause_since: None,
            owed: None,
            bar_behind: Duration::ZERO,
            bar_fix_at: None,
            seek_fix_at: None,
            hold_until: None,
            bar_at: None,
            rpc_was_active: true,
            shown: Vec::new(),
            upcoming: None,
            plan_src: None,
            plan_anchor: (0.0, now),
            units: Vec::new(),
            have_presence: false,
            last_cfg_version: cfg_version,
            last_image_url: String::new(),
            rl_logged_for: None,
            cur_key: None,
            cur_seen: false,
            dropped_lines: 0,
        }
    }

    pub fn diagnostics(&mut self, now: Instant) -> PresenceDiagnostics {
        self.prune(now);
        let next_slot_ms = if self.rl.len() >= RATE_CALLS {
            self.rl
                .front()
                .map(|t| {
                    RATE_WINDOW
                        .saturating_sub(now.saturating_duration_since(*t))
                        .as_millis() as u64
                })
                .unwrap_or(0)
        } else {
            0
        };
        PresenceDiagnostics {
            rate_used: self.rl.len(),
            rate_limit: RATE_CALLS,
            next_slot_ms,
            dropped_lines: self.dropped_lines,
        }
    }

    #[cfg(test)]
    pub fn ledger_len(&mut self, now: Instant) -> usize {
        self.prune(now);
        self.rl.len()
    }

    fn restart_preserving_ledger(&mut self, now: Instant, cfg_version: u64) {
        let rl = std::mem::take(&mut self.rl);
        let dropped = self.dropped_lines;
        *self = Self::new(now, cfg_version);
        self.rl = rl;
        self.dropped_lines = dropped;
    }

    fn reset_track_state(&mut self) {
        self.last_song_key = None;
        self.was_playing = false;
        self.settle = None;
        self.seek_fix_at = None;
        self.hold_until = None;
        self.pause_since = None;
        self.bar_behind = Duration::ZERO;
        self.bar_fix_at = None;
        self.bar_at = None;
        self.shown.clear();
        self.upcoming = None;
        self.rl_logged_for = None;
        self.cur_key = None;
        self.cur_seen = false;
    }

    fn prune(&mut self, now: Instant) {
        while self
            .rl
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= RATE_WINDOW)
        {
            self.rl.pop_front();
        }
    }

    fn free_slots(&mut self, now: Instant) -> usize {
        self.prune(now);
        RATE_CALLS.saturating_sub(self.rl.len())
    }

    fn avail(&mut self, now: Instant) -> bool {
        self.free_slots(now) > 0
    }

    fn record_send(&mut self, now: Instant) {
        self.rl.push_back(now);
    }

    fn gate_until(&self, lyrics_known: bool) -> Option<Instant> {
        let settle = self.settle.map(|(since, kind)| since + kind.wait(lyrics_known));
        match (settle, self.hold_until) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    fn unit_at(&self, pos: f64) -> Option<&Unit> {
        let i = self.units.partition_point(|u| (u.start as f64) <= pos);
        let u = self.units.get(i.checked_sub(1)?)?;
        (pos < u.end as f64).then_some(u)
    }

    fn settle_owed(
        &mut self,
        snap: &PresenceSnapshot,
        now: Instant,
        now_ms: i64,
        cfg: &DiscordSettings,
        out: &mut Vec<PresenceEffect>,
    ) {
        let Some(why) = self.owed else {
            return;
        };

        let send_paused =
            why == Owed::Pause && cfg.show_paused_status && !snap.song_name.trim().is_empty();

        if send_paused {
            if self.free_slots(now) <= PAUSE_RESERVE {
                return;
            }
            self.owed = None;
            let mut paused_cfg = cfg.clone();
            paused_cfg.show_timestamps = false;
            let activity = build_activity(&ActivityParams {
                song_name: &snap.song_name,
                song_author: &snap.song_author,
                album_title: &snap.album_title,
                lyrics_text: PAUSED_TEXT,
                lyrics_lines: &[],
                has_lyrics: true,
                image_url: &snap.image_url,
                progress_ms: 0,
                duration_ms: 0,
                now_ms,
                settings: &paused_cfg,
            });
            self.record_send(now);
            self.have_presence = true;
            self.bar_at = None;
            self.shown = vec![PAUSED_TEXT.to_string()];
            self.upcoming = None;
            out.push(PresenceEffect::SendActivity(activity));
            out.push(PresenceEffect::DisplayedLyric(PAUSED_TEXT.to_string()));
            out.push(PresenceEffect::DisplayedLines {
                raw_lines: Vec::new(),
                preview_lines: vec![PAUSED_TEXT.to_string()],
            });
            out.push(PresenceEffect::Log(format!(
                "RPC paused indicator — budget {}/{RATE_CALLS}",
                self.rl.len()
            )));
            return;
        }

        if !self.have_presence {
            self.owed = None;
            if why == Owed::Pause {
                out.push(PresenceEffect::DisplayedLyric(String::new()));
            }
            return;
        }
        if !self.avail(now) {
            return;
        }
        self.owed = None;
        self.record_send(now);
        self.have_presence = false;
        self.bar_at = None;
        self.shown.clear();
        self.upcoming = None;
        out.push(PresenceEffect::ClearActivity);
        out.push(PresenceEffect::DisplayedLyric(String::new()));
        out.push(PresenceEffect::DisplayedLines {
            raw_lines: Vec::new(),
            preview_lines: Vec::new(),
        });
        let reason = match why {
            Owed::Pause => "pause >= 1.5s",
            Owed::Disabled => "rpc disabled",
            Owed::Blacklist => "blacklisted track",
        };
        out.push(PresenceEffect::Log(format!(
            "RPC clear queued ({reason}) — budget {}/{RATE_CALLS}",
            self.rl.len()
        )));
    }

    fn resumed_quickly(&mut self, away: Duration, moved: Duration, now: Instant) {
        if self.have_presence {
            self.bar_behind += away.saturating_sub(moved);
            if self.bar_behind > BAR_TOLERANCE {
                self.bar_fix_at = Some(now + BAR_SETTLE);
            }
        } else {
            self.settle = Some((now, Settle::Resume));
            self.upcoming = None;
        }
    }

    pub fn tick(
        &mut self,
        snap: &PresenceSnapshot,
        now: Instant,
        now_ms: i64,
        cfg: &DiscordSettings,
        cfg_version: u64,
    ) -> Vec<PresenceEffect> {
        let mut out = Vec::new();

        if !snap.discord_ready {
            if !self.fresh {
                self.restart_preserving_ledger(now, cfg_version);
                out.push(PresenceEffect::Log(format!(
                    "Discord disconnected — state reset, rate ledger kept ({}/{RATE_CALLS})",
                    self.rl.len()
                )));
            }
            return out;
        }
        self.fresh = false;

        let active_cfg = cfg.enabled && !cfg.client_id.trim().is_empty();
        if !active_cfg {
            if self.rpc_was_active {
                self.rpc_was_active = false;
                self.reset_track_state();
                self.resume_key = None;
                self.owed = Some(Owed::Disabled);
            }
            self.settle_owed(snap, now, now_ms, cfg, &mut out);
            self.last_cfg_version = cfg_version;
            return out;
        }

        if !self.rpc_was_active {
            self.reset_track_state();
            self.rpc_was_active = true;
            if snap.playing {
                self.owed = None;
            }
        }

        if cfg_version != self.last_cfg_version {
            self.last_cfg_version = cfg_version;
            self.shown.clear();
            self.upcoming = None;
        }

        if !snap.playing || snap.song_name.trim().is_empty() {
            if self.was_playing {
                self.was_playing = false;
                self.resume_key = self.last_song_key.clone();
                self.pause_since = Some((now, (snap.position_ms - snap.offset_ms) as f64));
            }
            if self
                .pause_since
                .is_some_and(|(t, _)| now.saturating_duration_since(t) >= PAUSE_HOLD)
            {
                self.pause_since = None;
                self.reset_track_state();
                self.owed = Some(Owed::Pause);
            }
            self.settle_owed(snap, now, now_ms, cfg, &mut out);
            return out;
        }

        if is_blacklisted(&snap.song_name, &snap.song_author, &cfg.blacklist) {
            if self.last_song_key.as_deref() != Some(snap.song_key.as_str()) {
                self.reset_track_state();
                self.last_song_key = Some(snap.song_key.clone());
                self.owed = Some(Owed::Blacklist);
                out.push(PresenceEffect::DisplayedLyric(
                    "— zablokowany (blacklist) —".into(),
                ));
            }
            self.settle_owed(snap, now, now_ms, cfg, &mut out);
            return out;
        }

        self.was_playing = true;
        let paused = self.pause_since.take();
        let away = paused.map(|(t, _)| now.saturating_duration_since(t));
        let resume_key = self.resume_key.take();

        match away {
            Some(d) if d >= PAUSE_HOLD => self.reset_track_state(),
            Some(d) if self.last_song_key.as_deref() == Some(snap.song_key.as_str()) => {
                let at_pause = paused.map_or(0.0, |(_, p)| p);
                let moved = ((snap.position_ms - snap.offset_ms) as f64 - at_pause).max(0.0);
                self.resumed_quickly(d, Duration::from_millis(moved as u64), now);
            }
            _ => {}
        }

        self.owed = None;

        if self.last_song_key.as_deref() != Some(snap.song_key.as_str()) {
            let resumed = resume_key.is_some_and(|k| k == snap.song_key);
            self.last_song_key = Some(snap.song_key.clone());
            self.last_image_url = snap.image_url.clone();
            self.shown.clear();
            self.upcoming = None;
            self.seek_fix_at = None;
            self.hold_until = None;
            self.bar_behind = Duration::ZERO;
            self.bar_fix_at = None;
            self.bar_at = None;
            self.rl_logged_for = None;
            self.cur_key = None;
            self.cur_seen = false;
            self.dropped_lines = 0;

            let kind = if resumed {
                Settle::Resume
            } else {
                let burst = self
                    .last_change
                    .is_some_and(|t| now.saturating_duration_since(t) < BURST_WINDOW);
                self.last_change = Some(now);
                if burst {
                    Settle::Burst
                } else {
                    Settle::Track
                }
            };
            self.settle = Some((now, kind));
        } else if !snap.image_url.is_empty() && snap.image_url != self.last_image_url {
            self.last_image_url = snap.image_url.clone();
            let sent_recently = self
                .bar_at
                .is_some_and(|(_, t)| now.saturating_duration_since(t) < Duration::from_millis(2000));
            if !sent_recently {
                self.shown.clear();
                self.upcoming = None;
            }
        }

        let lyrics_known = snap.lyrics.as_ref().is_some_and(|l| !l.lines.is_empty());

        if self.bar_fix_at.is_some_and(|t| now >= t) {
            self.bar_fix_at = None;
            self.shown.clear();
            self.upcoming = None;
        }

        if self.seek_fix_at.is_some_and(|t| now >= t) {
            self.seek_fix_at = None;
            self.shown.clear();
            self.upcoming = None;
        }

        let pos = (snap.position_ms - snap.offset_ms).max(0) as f64;
        let elapsed_since_anchor =
            now.saturating_duration_since(self.plan_anchor.1).as_secs_f64() * 1000.0;
        let jumped = self.plan_src.is_some()
            && (pos - self.plan_anchor.0 - elapsed_since_anchor).abs() > PLAN_DRIFT_MS;

        if jumped {
            self.cur_key = None;
            self.hold_until = Some(now + SEEK_SETTLE);
            self.upcoming = None;
            self.plan_anchor = (pos, now);

            let paused_ms = self.bar_behind.as_secs_f64() * 1000.0;
            let bar_off = self.bar_at.map_or(0.0, |(p, t)| {
                pos - p - now.saturating_duration_since(t).as_secs_f64() * 1000.0 + paused_ms
            });
            self.seek_fix_at = (bar_off.abs() > PLAN_DRIFT_MS).then_some(now + SEEK_SETTLE);
        }

        if self.hold_until.is_some_and(|t| now < t) {
            return out;
        }
        self.hold_until = None;

        let src_changed = self
            .plan_src
            .as_ref()
            .is_none_or(|(l, d)| *d != snap.duration_ms || *l != snap.lyrics);

        if self.upcoming.is_none()
            || jumped
            || src_changed
            || pos >= self.plan_anchor.0 + planner::PLAN_HORIZON_MS / 2.0
        {
            self.prune(now);
            if src_changed {
                let gaps = snap
                    .lyrics
                    .as_ref()
                    .map(|l| instrumental_gaps(&l.lines, snap.duration_ms))
                    .unwrap_or_default();
                self.units = planner::build_units(snap.lyrics.as_ref(), snap.duration_ms, &gaps);
                self.plan_src = Some((snap.lyrics.clone(), snap.duration_ms));
            }
            let hist: Vec<f64> = self
                .rl
                .iter()
                .map(|x| pos - now.saturating_duration_since(*x).as_secs_f64() * 1000.0)
                .collect();
            let wait_ms = self
                .gate_until(lyrics_known)
                .map_or(0.0, |g| g.saturating_duration_since(now).as_secs_f64() * 1000.0);
            let max_state = state_lyric_budget(
                &cfg.format.state,
                &snap.song_name,
                &snap.song_author,
                &snap.album_title,
            );
            let lim = Limits {
                calls: RATE_CALLS,
                window_ms: RATE_WINDOW.as_secs_f64() * 1000.0,
                max_state,
                max_line2: MAX_DISCORD_FIELD,
                max_lines: MAX_GROUP_LINES,
                horizon_ms: planner::PLAN_HORIZON_MS,
            };
            self.upcoming = Some(planner::plan(
                &self.units,
                pos,
                &hist,
                &self.shown,
                pos + wait_ms,
                lim,
            ));
            self.plan_anchor = (pos, now);
        }

        if let Some((u_kind, u_start, u_text)) = self
            .unit_at(pos)
            .map(|u| (u.kind, u.start, u.text.clone()))
        {
            let key = Some((u_kind, u_start));
            if key != self.cur_key {
                if self.cur_key.is_some_and(|(k, _)| k == Kind::Line) && !self.cur_seen {
                    self.dropped_lines = self.dropped_lines.saturating_add(1);
                }
                self.cur_key = key;
                self.cur_seen = u_kind != Kind::Line || self.shown.contains(&u_text);
            } else if u_kind == Kind::Line && self.shown.contains(&u_text) {
                self.cur_seen = true;
            }
        }

        let Some(ev) = self.upcoming.as_ref().and_then(|v| v.first()).cloned() else {
            return out;
        };

        if pos >= ev.end as f64 {
            self.upcoming = None;
            return out;
        }

        if pos < ev.t {
            let settled = self.gate_until(lyrics_known).is_none_or(|g| now >= g);
            let note_key = (snap.song_key.clone(), Some(ev.start));
            if settled && self.rl_logged_for.as_ref() != Some(&note_key) && self.rl.len() >= RATE_CALLS
            {
                self.rl_logged_for = Some(note_key);
                let wait_s = (ev.t - pos) / 1000.0;
                out.push(PresenceEffect::Log(format!(
                    "Rate limited ({}/{RATE_CALLS}) — next update in {wait_s:.1}s",
                    self.rl.len()
                )));
            }
            return out;
        }

        if !self.avail(now) {
            return out;
        }

        let line_refs: Vec<&str> = if ev.kind == Kind::Line {
            ev.lines.iter().map(String::as_str).collect()
        } else {
            Vec::new()
        };
        let (lyrics_text, display_text) = match ev.kind {
            Kind::Line => {
                let joined = join_lines(&line_refs);
                (joined.clone(), joined)
            }
            Kind::Gap => {
                let text = cfg.instrumental_text.trim();
                let instr = if text.is_empty() {
                    crate::template::INSTRUMENTAL_TEXT
                } else {
                    text
                };
                (instr.to_string(), instr.to_string())
            }
            _ => (String::new(), String::new()),
        };

        let activity = build_activity(&ActivityParams {
            song_name: &snap.song_name,
            song_author: &snap.song_author,
            album_title: &snap.album_title,
            lyrics_text: &lyrics_text,
            lyrics_lines: &line_refs,
            has_lyrics: lyrics_known,
            image_url: &snap.image_url,
            progress_ms: snap.position_ms,
            duration_ms: snap.duration_ms,
            now_ms,
            settings: cfg,
        });

        let mut preview_lines = Vec::new();
        if let Some(st) = activity.get("state").and_then(Value::as_str) {
            preview_lines.push(st.to_string());
        }
        if ev.kind == Kind::Line && ev.lines.len() >= 2 {
            if let Some(lt) = activity
                .get("assets")
                .and_then(|a| a.get("large_text"))
                .and_then(Value::as_str)
            {
                preview_lines.push(lt.to_string());
            }
        }
        let log_preview = if preview_lines.is_empty() {
            "<title/fallback>".to_string()
        } else {
            preview_lines.join(" // ")
        };

        self.record_send(now);
        self.have_presence = true;
        self.bar_at = Some((pos, now));
        self.bar_behind = Duration::ZERO;
        self.bar_fix_at = None;
        self.seek_fix_at = None;
        self.shown = planner::shown_for(&ev);
        if let Some(u) = self.unit_at(pos) {
            if u.kind == Kind::Line && self.shown.contains(&u.text) {
                self.cur_seen = true;
            }
        }
        self.upcoming = None;

        out.push(PresenceEffect::SendActivity(activity));
        out.push(PresenceEffect::DisplayedLyric(display_text));
        out.push(PresenceEffect::DisplayedLines {
            raw_lines: if ev.kind == Kind::Line {
                ev.lines.clone()
            } else {
                Vec::new()
            },
            preview_lines,
        });
        out.push(PresenceEffect::Log(format!(
            "RPC send ({}L) — budget {}/{RATE_CALLS} — {log_preview}",
            ev.lines.len(),
            self.rl.len(),
        )));

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LyricsLine;
    use crate::template::{utf16_len, STATUS_DISPLAY_NAME};

    const BASE_MS: i64 = 1_700_000_000_000;

    fn cfg() -> DiscordSettings {
        DiscordSettings {
            client_id: "1234567890".into(),
            enabled: true,
            show_timestamps: true,
            show_album_art: true,
            custom_large_image: String::new(),
            ..Default::default()
        }
    }

    fn lyrics(items: &[(i64, &str)]) -> SongLyrics {
        SongLyrics {
            lines: items
                .iter()
                .map(|&(time_ms, text)| LyricsLine {
                    time_ms,
                    text: text.to_string(),
                })
                .collect(),
        }
    }

    fn snap(key: &str, l: Option<SongLyrics>, dur: i64) -> PresenceSnapshot {
        PresenceSnapshot {
            song_key: key.into(),
            song_name: "Song".into(),
            song_author: "Artist".into(),
            album_title: "Album".into(),
            image_url: "https://example.com/cover.jpg".into(),
            playing: true,
            position_ms: 0,
            duration_ms: dur,
            offset_ms: 0,
            lyrics: l,
            discord_ready: true,
        }
    }

    enum Sent {
        Activity(u64, Value),
        Clear(u64),
    }

    impl Sent {
        fn time(&self) -> u64 {
            match self {
                Sent::Activity(t, _) | Sent::Clear(t) => *t,
            }
        }
    }

    struct Harness {
        presence: Presence,
        t0: Instant,
        sent: Vec<Sent>,
    }

    impl Harness {
        fn new() -> Self {
            let t0 = Instant::now();
            Self {
                presence: Presence::new(t0, 1),
                t0,
                sent: Vec::new(),
            }
        }

        fn tick(&mut self, t_ms: u64, s: &mut PresenceSnapshot, pos_ms: i64, c: &DiscordSettings) {
            s.position_ms = pos_ms;
            let now = self.t0 + Duration::from_millis(t_ms);
            let now_ms = BASE_MS + t_ms as i64;
            for eff in self.presence.tick(s, now, now_ms, c, 1) {
                match eff {
                    PresenceEffect::SendActivity(v) => self.sent.push(Sent::Activity(t_ms, v)),
                    PresenceEffect::ClearActivity => self.sent.push(Sent::Clear(t_ms)),
                    _ => {}
                }
            }
        }

        fn play(
            &mut self,
            start_ms: u64,
            s: &mut PresenceSnapshot,
            from_pos: i64,
            dur_ms: u64,
            c: &DiscordSettings,
        ) -> u64 {
            let mut t = start_ms;
            while t <= start_ms + dur_ms {
                self.tick(t, s, from_pos + (t - start_ms) as i64, c);
                t += 50;
            }
            t
        }

        fn pause(
            &mut self,
            start_ms: u64,
            s: &mut PresenceSnapshot,
            pos_ms: i64,
            dur_ms: u64,
            c: &DiscordSettings,
        ) -> u64 {
            s.playing = false;
            let mut t = start_ms;
            while t < start_ms + dur_ms {
                self.tick(t, s, pos_ms, c);
                t += 50;
            }
            t
        }

        fn max_in_20s(&self) -> usize {
            let times: Vec<u64> = self.sent.iter().map(Sent::time).collect();
            (0..times.len())
                .map(|i| times[i..].iter().take_while(|x| **x < times[i] + 20_000).count())
                .max()
                .unwrap_or(0)
        }

        fn max_gap_ms(&self) -> u64 {
            self.sent
                .windows(2)
                .map(|w| w[1].time().saturating_sub(w[0].time()))
                .max()
                .unwrap_or(0)
        }

        fn combined_texts(&self) -> Vec<String> {
            self.sent
                .iter()
                .filter_map(|s| match s {
                    Sent::Activity(_, v) => {
                        let st = v["state"].as_str().unwrap_or("");
                        let lt = v["assets"]["large_text"].as_str().unwrap_or("");
                        Some(format!("{st} | {lt}"))
                    }
                    Sent::Clear(_) => None,
                })
                .collect()
        }

        fn states(&self) -> Vec<String> {
            self.sent
                .iter()
                .filter_map(|s| match s {
                    Sent::Activity(_, v) => v["state"].as_str().map(str::to_string),
                    Sent::Clear(_) => None,
                })
                .collect()
        }
    }

    #[test]
    fn fast_verse_one_line_per_second_30s_stays_fluid() {
        let raw_lines: Vec<(i64, String)> = (0..30)
            .map(|i| (i * 1000, format!("wers {i:02}")))
            .collect();
        let refs: Vec<(i64, &str)> = raw_lines.iter().map(|(t, s)| (*t, s.as_str())).collect();
        let mut h = Harness::new();
        let mut s = snap("fast30", Some(lyrics(&refs)), 32_000);
        let c = cfg();

        h.play(0, &mut s, 0, 30_000, &c);

        assert!(h.sent.len() >= 7);
        assert!(h.max_in_20s() <= RATE_CALLS);
        assert!(h.max_gap_ms() <= 8000);
        for sent in &h.sent {
            if let Sent::Activity(_, v) = sent {
                assert!(utf16_len(v["state"].as_str().unwrap()) <= MAX_DISCORD_FIELD);
                if let Some(lt) = v["assets"]["large_text"].as_str() {
                    assert!(utf16_len(lt) <= MAX_DISCORD_FIELD);
                }
            }
        }
        let joined_all = h.combined_texts().join(" | ");
        let covered = (0..30).filter(|i| joined_all.contains(&format!("wers {i:02}"))).count();
        assert!(covered >= 24, "covered {covered}/30");
    }

    #[test]
    fn rapid_rap_800ms_lines_25s_expands_dynamically() {
        let raw_lines: Vec<(i64, String)> = (0..31)
            .map(|i| (i * 800, format!("bar {i:02} flow")))
            .collect();
        let refs: Vec<(i64, &str)> = raw_lines.iter().map(|(t, s)| (*t, s.as_str())).collect();
        let mut h = Harness::new();
        let mut s = snap("rap", Some(lyrics(&refs)), 28_000);
        let c = cfg();

        h.play(0, &mut s, 0, 25_000, &c);

        assert!(h.max_in_20s() <= RATE_CALLS);
        assert!(h.max_gap_ms() <= 8500);
        assert!(h.combined_texts().iter().any(|txt| txt.matches(", ").count() >= 1));
        for sent in &h.sent {
            if let Sent::Activity(_, v) = sent {
                assert!(utf16_len(v["state"].as_str().unwrap()) <= MAX_DISCORD_FIELD);
                if let Some(lt) = v["assets"]["large_text"].as_str() {
                    assert!(utf16_len(lt) <= MAX_DISCORD_FIELD);
                }
            }
        }
    }

    #[test]
    fn pause_shorter_than_1500ms_does_not_clear() {
        let mut h = Harness::new();
        let mut s = snap("a", Some(lyrics(&[(0, "first"), (30_000, "second")])), 60_000);
        let c = cfg();

        let t = h.play(0, &mut s, 0, 2000, &c);
        assert_eq!(h.sent.len(), 1);
        let t = h.pause(t, &mut s, 2050, 1400, &c);
        s.playing = true;
        h.play(t, &mut s, 2050, 5000, &c);

        assert!(h.sent.iter().all(|x| matches!(x, Sent::Activity(_, _))));
        assert_eq!(h.sent.len(), 1);
    }

    #[test]
    fn pause_longer_than_1500ms_clears_and_counts_against_5_per_20s_limit() {
        let mut h = Harness::new();
        let mut s = snap("a", Some(lyrics(&[(0, "first"), (30_000, "second")])), 60_000);
        let c = cfg();

        let t = h.play(0, &mut s, 0, 2000, &c);
        assert_eq!(h.sent.len(), 1);

        let t = h.pause(t, &mut s, 2050, 2500, &c);
        assert_eq!(h.sent.len(), 2);
        assert!(matches!(h.sent[1], Sent::Clear(_)));
        assert_eq!(h.presence.ledger_len(h.t0 + Duration::from_millis(t)), 2);

        s.playing = true;
        h.play(t, &mut s, 2050, 1500, &c);
        assert_eq!(h.sent.len(), 3);
        assert!(matches!(h.sent[2], Sent::Activity(_, _)));
    }

    #[test]
    fn show_paused_status_reserves_slot_for_resume() {
        let mut h = Harness::new();
        let mut s = snap("a", Some(lyrics(&[(0, "first")])), 60_000);
        let mut c = cfg();
        c.show_paused_status = true;

        let t = h.play(0, &mut s, 0, 1000, &c);
        for k in 1..=3 {
            h.presence.record_send(h.t0 + Duration::from_millis(t + k));
        }
        let t = h.pause(t + 10, &mut s, 1000, 3000, &c);
        assert_eq!(h.sent.len(), 1);

        s.playing = true;
        h.play(t, &mut s, 1000, 1000, &c);
        assert!(h.sent.iter().all(|x| matches!(x, Sent::Activity(_, _))));
        assert!(h.states().iter().all(|st| st != PAUSED_TEXT));
    }

    #[test]
    fn pause_clear_waits_when_budget_full_and_cancels_if_resumed() {
        let mut h = Harness::new();
        let mut s = snap("a", Some(lyrics(&[(0, "first"), (30_000, "second")])), 60_000);
        let c = cfg();

        let t = h.play(0, &mut s, 0, 1000, &c);
        for k in 1..=4 {
            h.presence.record_send(h.t0 + Duration::from_millis(t + k));
        }

        let t = h.pause(t + 10, &mut s, 1000, 3000, &c);
        assert_eq!(h.sent.len(), 1);

        s.playing = true;
        h.play(t, &mut s, 1000, 25_000, &c);
        assert!(h.sent.iter().all(|x| matches!(x, Sent::Activity(_, _))));
    }

    #[test]
    fn seek_burst_sends_exactly_one_update_after_last_seek() {
        let lines: Vec<(i64, String)> = (0..12)
            .map(|i| (i * 5000, format!("line {i}")))
            .collect();
        let refs: Vec<(i64, &str)> = lines.iter().map(|(t, s)| (*t, s.as_str())).collect();
        let mut h = Harness::new();
        let mut s = snap("seek", Some(lyrics(&refs)), 60_000);
        let c = cfg();

        let mut t = h.play(0, &mut s, 0, 2000, &c);
        assert_eq!(h.sent.len(), 1);

        let mut last_seek = 0;
        for pos in [31_000, 46_000, 11_000, 36_000, 21_000] {
            h.tick(t, &mut s, pos, &c);
            last_seek = t;
            t += 250;
        }
        assert_eq!(h.sent.len(), 1);

        h.play(last_seek + 50, &mut s, 21_050, 1500, &c);

        assert_eq!(h.states(), vec!["line 0", "line 4"]);
        let second_t = h.sent[1].time();
        assert!(second_t >= last_seek + 500 && second_t <= last_seek + 600);
    }

    #[test]
    fn discord_restart_preserves_rate_limit_ledger_and_republishes() {
        let lines: Vec<(i64, String)> = (0..30)
            .map(|i| (i * 5000, format!("line {i}")))
            .collect();
        let refs: Vec<(i64, &str)> = lines.iter().map(|(t, s)| (*t, s.as_str())).collect();
        let mut h = Harness::new();
        let mut s = snap("reconn", Some(lyrics(&refs)), 180_000);
        let c = cfg();

        let mut t = 0u64;
        for _ in 0..10 {
            s.discord_ready = true;
            t = h.play(t, &mut s, t as i64, 600, &c);
            s.discord_ready = false;
            t = h.play(t, &mut s, t as i64, 400, &c);
        }

        assert!(h.sent.len() >= 5);
        assert!(h.max_in_20s() <= RATE_CALLS);
    }

    #[test]
    fn blacklist_suppresses_discord_presence() {
        let mut h = Harness::new();
        let mut s = snap("ok", Some(lyrics(&[(0, "hello")])), 60_000);
        let mut c = cfg();
        c.blacklist = vec!["forbidden".into()];

        let t = h.play(0, &mut s, 0, 1500, &c);
        assert_eq!(h.sent.len(), 1);

        let mut blocked = snap("bad", Some(lyrics(&[(0, "secret")])), 60_000);
        blocked.song_name = "My Forbidden Track".into();
        h.play(t, &mut blocked, 0, 3000, &c);
        assert_eq!(h.sent.len(), 2);
        assert!(matches!(h.sent[1], Sent::Clear(_)));
    }

    #[test]
    fn offset_ms_shifts_active_lyric_timing() {
        let mut h = Harness::new();
        let mut s = snap("off", Some(lyrics(&[(0, "first"), (8000, "second")])), 30_000);
        s.offset_ms = -2000;
        let c = cfg();
        h.play(0, &mut s, 0, 7000, &c);
        assert!(h.states().contains(&"second".to_string()));
    }

    #[test]
    fn all_fields_stay_within_128_chars_after_template_substitution() {
        let mut h = Harness::new();
        let mut s = snap("long", Some(lyrics(&[(0, &"A".repeat(140))])), 30_000);
        s.song_name = "B".repeat(90);
        s.song_author = "C".repeat(90);
        let c = cfg();

        h.play(0, &mut s, 0, 2000, &c);
        assert_eq!(h.sent.len(), 1);
        if let Sent::Activity(_, v) = &h.sent[0] {
            for field in ["name", "details", "state"] {
                assert!(utf16_len(v[field].as_str().unwrap()) <= MAX_DISCORD_FIELD);
            }
        } else {
            panic!("expected activity");
        }
    }

    #[test]
    fn no_lyrics_displays_fallback_text() {
        let mut h = Harness::new();
        let mut s = snap("none", None, 60_000);
        let c = cfg();

        h.play(0, &mut s, 0, 2500, &c);
        assert_eq!(
            h.states(),
            vec![crate::template::NO_LYRICS_FALLBACK.to_string()]
        );
    }

    #[test]
    fn two_line_state_and_large_text_end_to_end() {
        let mut lines = vec![(10_000, "Solo opening line".to_string())];
        for i in 0..16 {
            lines.push((18_000 + i * 1000, format!("fast bar {i:02}")));
        }
        let refs: Vec<(i64, &str)> = lines.iter().map(|(t, s)| (*t, s.as_str())).collect();

        let mut h = Harness::new();
        let mut s = snap("two_line_e2e", Some(lyrics(&refs)), 40_000);
        s.song_name = "Kill V. Maim".into();
        s.song_author = "Michi Mochievee".into();
        s.album_title = "Art Angels".into();
        let mut c = cfg();
        c.show_paused_status = true;

        let t = h.play(0, &mut s, 0, 2_000, &c);
        let t = h.play(t, &mut s, 10_000, 1_500, &c);
        let t = h.play(t, &mut s, 18_000, 16_000, &c);
        h.pause(t, &mut s, 34_000, 3_000, &c);

        assert!(h.max_in_20s() <= RATE_CALLS);
        let mut saw_album_lt = false;
        let mut saw_lyric_lt = false;
        let mut saw_paused = false;

        for sent in &h.sent {
            if let Sent::Activity(_, v) = sent {
                assert_eq!(v["status_display_type"], STATUS_DISPLAY_NAME);
                let name = v["name"].as_str().unwrap();
                assert!(name.starts_with("Kill V. Maim — "));
                assert!(utf16_len(name) <= MAX_DISCORD_FIELD);
                assert_eq!(v["details"], "Kill V. Maim — Michi Mochievee");
                let st = v["state"].as_str().unwrap();
                let lt = v["assets"]["large_text"].as_str().unwrap();
                assert!(utf16_len(st) <= MAX_DISCORD_FIELD);
                assert!(utf16_len(lt) <= MAX_DISCORD_FIELD);
                if lt == "Art Angels" {
                    saw_album_lt = true;
                }
                if lt.contains("fast bar") {
                    saw_lyric_lt = true;
                }
                if st == PAUSED_TEXT && lt == "Art Angels" {
                    saw_paused = true;
                }
            }
        }
        assert!(saw_album_lt);
        assert!(saw_lyric_lt);
        assert!(saw_paused);
    }

    #[test]
    fn overlay_indices_stay_non_overlapping_while_planner_packs_lines() {
        let sheet = lyrics(&[
            (0, "Alpha"),
            (800, "Beta"),
            (1600, "Gamma"),
            (2400, "Delta"),
            (3200, "Epsilon"),
            (4000, "Zeta"),
        ]);
        let units = planner::build_units(Some(&sheet), 10_000, &[]);
        let hist = [-400.0, -300.0, -200.0, -100.0];
        let plan = planner::plan(&units, 0.0, &hist, &[], 0.0, Limits::default());
        assert!(plan.iter().any(|ev| ev.lines.len() >= 2));

        for idx in 0..sheet.lines.len() {
            let pos = sheet.lines[idx].time_ms + 100;
            let ov = crate::lyrics::resolve_overlay_lines(&sheet, pos);
            assert_eq!(ov.current_idx, Some(idx));
            assert_eq!(ov.current_line, sheet.lines[idx].text);
            if idx + 1 < sheet.lines.len() {
                assert_eq!(ov.next_idx, Some(idx + 1));
                assert_eq!(ov.next_line, sheet.lines[idx + 1].text);
                assert_ne!(ov.current_idx, ov.next_idx);
            } else {
                assert_eq!(ov.next_idx, None);
                assert!(ov.next_line.is_empty());
            }
        }
    }
}
