use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct SmtcThumbnail {
    pub bytes: Arc<Vec<u8>>,
    pub mime: String,
    pub etag: String,
}

impl PartialEq for SmtcThumbnail {
    fn eq(&self, other: &Self) -> bool {
        self.etag == other.etag
    }
}

impl Eq for SmtcThumbnail {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawMedia {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album_title: String,
    pub album_artist: String,
    pub status: PlaybackStatus,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub last_updated_ms: i64,
    pub can_seek: bool,
    pub thumbnail: Option<SmtcThumbnail>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl PlaybackStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "Playing",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtcCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(i64),
}

pub fn app_key(app: &str) -> String {
    let file = app.rsplit(['\\', '/']).next().unwrap_or(app).to_ascii_lowercase();
    let file = file.split('!').next().unwrap_or("");
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    let name = match stem.rsplit_once('_') {
        Some((n, id)) if id.len() == 13 => n,
        _ => stem,
    };
    if name.starts_with("spotifyab.") {
        "spotify".to_string()
    } else {
        name.to_string()
    }
}

pub fn is_spotify_session(app: &str) -> bool {
    let key = app_key(app);
    key == "spotify" || key.contains("spotify")
}

pub fn clean_raw(mut r: RawMedia) -> Option<RawMedia> {
    r.title = r.title.trim().to_string();
    r.artist = r.artist.trim().to_string();
    r.album_title = r.album_title.trim().to_string();
    r.album_artist = r.album_artist.trim().to_string();
    if r.artist.is_empty() && !r.album_artist.is_empty() {
        r.artist = r.album_artist.clone();
    }
    let is_ad = r.artist.is_empty()
        || (r.album_title.is_empty() && matches!(r.title.as_str(), "Advertisement" | "Spotify"));
    (!r.title.is_empty() && !is_ad).then_some(r)
}

const STALE_MS: i64 = 20 * 60_000;
const JITTER_MS: f64 = 150.0;

pub struct SmtcClock {
    song_key: String,
    playing: bool,
    anchor_pos_ms: f64,
    anchor_at: Instant,
    duration_ms: i64,
    seen_report: (i64, i64),
}

impl SmtcClock {
    pub fn new(now: Instant) -> Self {
        Self {
            song_key: String::new(),
            playing: false,
            anchor_pos_ms: 0.0,
            anchor_at: now,
            duration_ms: 0,
            seen_report: (0, 0),
        }
    }

    pub fn position_at(&self, now: Instant) -> i64 {
        let mut p = self.anchor_pos_ms;
        if self.playing {
            p += now.saturating_duration_since(self.anchor_at).as_secs_f64() * 1000.0;
        }
        let clamped = p.max(0.0) as i64;
        if self.duration_ms > 0 {
            clamped.min(self.duration_ms)
        } else {
            clamped
        }
    }

    pub fn update(&mut self, song_key: &str, r: &RawMedia, now: Instant, now_epoch_ms: i64) -> i64 {
        let new_song = self.song_key != song_key;
        let is_playing = r.status == PlaybackStatus::Playing;
        self.duration_ms = r.duration_ms;

        if new_song {
            self.song_key = song_key.to_string();
            self.anchor_pos_ms = 0.0;
            self.anchor_at = now;
        } else if self.playing != is_playing {
            self.anchor_pos_ms = self.position_at(now) as f64;
            self.anchor_at = now;
        }
        self.playing = is_playing;

        let report = (r.position_ms, r.last_updated_ms);
        if r.last_updated_ms > 0 && report != self.seen_report {
            self.seen_report = report;
            let age = now_epoch_ms - r.last_updated_ms;
            let elapsed = if is_playing && (0..STALE_MS).contains(&age) {
                age
            } else {
                0
            };
            let reported_now = (r.position_ms + elapsed) as f64;
            let valid_range = r.duration_ms <= 0 || reported_now <= r.duration_ms as f64 + 2000.0;
            let current_est = self.position_at(now) as f64;
            if valid_range && (new_song || (reported_now - current_est).abs() > JITTER_MS) {
                self.anchor_pos_ms = reported_now.max(0.0);
                self.anchor_at = now;
            }
        } else if r.last_updated_ms == 0 && new_song && r.position_ms > 0 {
            self.anchor_pos_ms = r.position_ms as f64;
            self.anchor_at = now;
        }

        self.position_at(now)
    }

    pub fn clear(&mut self, now: Instant) {
        self.song_key.clear();
        self.playing = false;
        self.anchor_pos_ms = 0.0;
        self.anchor_at = now;
        self.duration_ms = 0;
        self.seen_report = (0, 0);
    }
}

#[cfg(windows)]
pub mod sys {
    use super::{clean_raw, is_spotify_session, PlaybackStatus, RawMedia, SmtcCommand, SmtcThumbnail};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::watch;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProps,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as WinPlaybackStatus,
    };
    use windows::Storage::Streams::{DataReader, InputStreamOptions};
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    const TICKS_PER_MS: i64 = 10_000;
    const EPOCH_1601_MS: i64 = 11_644_473_600_000;
    const POLL_INTERVAL: Duration = Duration::from_millis(500);
    const MAX_THUMB_BYTES: u64 = 10 * 1024 * 1024;

    fn fnv1a_etag(track_sig: &str, bytes: &[u8]) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in track_sig.as_bytes().iter().chain(bytes.iter()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}-{}", bytes.len())
    }

    fn read_thumbnail(props: &MediaProps, track_sig: &str) -> Option<SmtcThumbnail> {
        let thumb_ref = props.Thumbnail().ok()?;
        let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > MAX_THUMB_BYTES {
            let _ = stream.Close();
            return None;
        }
        let mime_raw = stream.ContentType().ok().map(|h| h.to_string()).unwrap_or_default();
        let mime = if mime_raw.starts_with("image/") {
            mime_raw
        } else {
            "image/jpeg".to_string()
        };
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        let _ = reader.SetInputStreamOptions(InputStreamOptions::ReadAhead);
        let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()?;
        if loaded == 0 {
            let _ = reader.Close();
            let _ = stream.Close();
            return None;
        }
        let mut buf = vec![0u8; loaded as usize];
        let read_res = reader.ReadBytes(&mut buf);
        let _ = reader.Close();
        let _ = stream.Close();
        read_res.ok()?;

        let etag = fnv1a_etag(track_sig, &buf);
        Some(SmtcThumbnail {
            bytes: Arc::new(buf),
            mime,
            etag,
        })
    }

    enum Wake {
        Event,
        Command(SmtcCommand),
    }

    struct SubscribedSession {
        app_id: String,
        session: Session,
        media_token: i64,
        playback_token: i64,
        timeline_token: i64,
    }

    impl SubscribedSession {
        fn unsubscribe(&self) {
            let _ = self.session.RemoveMediaPropertiesChanged(self.media_token);
            let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
            let _ = self.session.RemoveTimelinePropertiesChanged(self.timeline_token);
        }
    }

    fn read_session(
        s: &Session,
        cached_thumb: &mut (String, Option<SmtcThumbnail>, u8),
    ) -> windows::core::Result<RawMedia> {
        let info = s.GetPlaybackInfo()?;
        let props = s.TryGetMediaPropertiesAsync()?.join()?;
        let timeline = s.GetTimelineProperties()?;

        let to_ms = |ts: windows::Foundation::TimeSpan| ts.Duration / TICKS_PER_MS;
        let start = to_ms(timeline.StartTime()?);
        let end = to_ms(timeline.EndTime()?);
        let pos = to_ms(timeline.Position()?);
        let updated_raw = timeline.LastUpdatedTime()?.UniversalTime / TICKS_PER_MS - EPOCH_1601_MS;

        let status = match info.PlaybackStatus()? {
            WinPlaybackStatus::Playing => PlaybackStatus::Playing,
            WinPlaybackStatus::Paused => PlaybackStatus::Paused,
            _ => PlaybackStatus::Stopped,
        };
        let can_seek = info
            .Controls()
            .and_then(|c| c.IsPlaybackPositionEnabled())
            .unwrap_or(false);

        let title = props.Title()?.to_string();
        let artist = props.Artist()?.to_string();
        let album_title = props.AlbumTitle()?.to_string();
        let album_artist = props.AlbumArtist()?.to_string();

        let track_sig = format!("{artist}|{title}|{album_title}");
        if cached_thumb.0 != track_sig {
            cached_thumb.0 = track_sig.clone();
            cached_thumb.1 = None;
            cached_thumb.2 = 0;
        }
        if !title.trim().is_empty() && cached_thumb.1.is_none() && cached_thumb.2 < 3 {
            cached_thumb.2 += 1;
            if let Some(t) = read_thumbnail(&props, &track_sig) {
                crate::log::info(&format!(
                    "SMTC thumbnail loaded ({} B, {})",
                    t.bytes.len(),
                    t.mime
                ));
                cached_thumb.1 = Some(t);
            }
        }

        Ok(RawMedia {
            app: s.SourceAppUserModelId()?.to_string(),
            title,
            artist,
            album_title,
            album_artist,
            status,
            position_ms: (pos - start).max(0),
            duration_ms: (end - start).max(0),
            last_updated_ms: if end > start { updated_raw.max(0) } else { 0 },
            can_seek,
            thumbnail: cached_thumb.1.clone(),
        })
    }

    fn execute_command(session: &Session, cmd: SmtcCommand) -> windows::core::Result<bool> {
        let op = match cmd {
            SmtcCommand::Play => session.TryPlayAsync()?,
            SmtcCommand::Pause => session.TryPauseAsync()?,
            SmtcCommand::Toggle => session.TryTogglePlayPauseAsync()?,
            SmtcCommand::Next => session.TrySkipNextAsync()?,
            SmtcCommand::Previous => session.TrySkipPreviousAsync()?,
            SmtcCommand::Seek(ms) => session.TryChangePlaybackPositionAsync(ms.max(0) * TICKS_PER_MS)?,
        };
        op.join()
    }

    fn find_spotify(manager: &Manager) -> Option<(String, Session)> {
        let sessions = manager.GetSessions().ok()?;
        let mut fallback: Option<(String, Session)> = None;
        for s in sessions {
            let Ok(id) = s.SourceAppUserModelId().map(|h| h.to_string()) else {
                continue;
            };
            if !is_spotify_session(&id) {
                continue;
            }
            let playing = s
                .GetPlaybackInfo()
                .and_then(|i| i.PlaybackStatus())
                .is_ok_and(|st| st == WinPlaybackStatus::Playing);
            if playing {
                return Some((id, s));
            }
            if fallback.is_none() {
                fallback = Some((id, s));
            }
        }
        fallback
    }

    fn subscribe_session(
        app_id: String,
        session: Session,
        wake_tx: &mpsc::Sender<Wake>,
    ) -> Option<SubscribedSession> {
        let tx1 = wake_tx.clone();
        let media_token = session
            .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = tx1.send(Wake::Event);
                Ok(())
            }))
            .ok()?;

        let tx2 = wake_tx.clone();
        let playback_token = session
            .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = tx2.send(Wake::Event);
                Ok(())
            }))
            .ok()?;

        let tx3 = wake_tx.clone();
        let timeline_token = session
            .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = tx3.send(Wake::Event);
                Ok(())
            }))
            .ok()?;

        Some(SubscribedSession {
            app_id,
            session,
            media_token,
            playback_token,
            timeline_token,
        })
    }

    pub fn spawn_watcher(
        tx: watch::Sender<Option<RawMedia>>,
        cmd_rx: mpsc::Receiver<SmtcCommand>,
    ) {
        let (wake_tx, wake_rx) = mpsc::channel::<Wake>();
        let cmd_wake = wake_tx.clone();
        let _ = std::thread::Builder::new()
            .name("smtc-cmd-bridge".into())
            .spawn(move || {
                while let Ok(cmd) = cmd_rx.recv() {
                    if cmd_wake.send(Wake::Command(cmd)).is_err() {
                        break;
                    }
                }
            });

        let _ = std::thread::Builder::new()
            .name("smtc-watcher".into())
            .spawn(move || {
                // SAFETY: initializes WinRT MTA on this dedicated thread.
                let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };

                let mut manager: Option<Manager> = None;
                let mut sessions_token: Option<i64> = None;
                let mut sub: Option<SubscribedSession> = None;
                let mut last_sent: Option<RawMedia> = None;
                let mut cached_thumb: (String, Option<SmtcThumbnail>, u8) =
                    (String::new(), None, 0);

                loop {
                    if manager.is_none() {
                        match Manager::RequestAsync().and_then(|op| op.join()) {
                            Ok(mgr) => {
                                let wtx = wake_tx.clone();
                                sessions_token = mgr
                                    .SessionsChanged(&TypedEventHandler::new(move |_, _| {
                                        let _ = wtx.send(Wake::Event);
                                        Ok(())
                                    }))
                                    .ok();
                                manager = Some(mgr);
                                crate::log::info("SMTC watcher connected to Windows Media Session");
                            }
                            Err(e) => {
                                crate::log::info(&format!("SMTC unavailable: {e} — retrying in 3s"));
                                std::thread::sleep(Duration::from_secs(3));
                                continue;
                            }
                        }
                    }

                    let mgr = manager.as_ref().expect("checked above");
                    let found = find_spotify(mgr);

                    match (found, sub.as_ref()) {
                        (Some((id, session)), Some(cur)) if cur.app_id == id => {
                            let _ = session;
                        }
                        (Some((id, session)), _) => {
                            if let Some(old) = sub.take() {
                                old.unsubscribe();
                            }
                            sub = subscribe_session(id, session, &wake_tx);
                        }
                        (None, Some(_)) => {
                            if let Some(old) = sub.take() {
                                old.unsubscribe();
                            }
                        }
                        (None, None) => {}
                    }

                    let current = sub
                        .as_ref()
                        .and_then(|s| read_session(&s.session, &mut cached_thumb).ok())
                        .and_then(clean_raw);

                    if current != last_sent {
                        if let Some(m) = &current {
                            let changed_track = last_sent
                                .as_ref()
                                .is_none_or(|p| p.title != m.title || p.artist != m.artist);
                            let changed_state = last_sent
                                .as_ref()
                                .is_some_and(|p| p.status != m.status);
                            if changed_track {
                                crate::log::info(&format!(
                                    "SMTC track=\"{} — {}\" pos={}ms dur={}ms can_seek={}",
                                    m.artist, m.title, m.position_ms, m.duration_ms, m.can_seek
                                ));
                            } else if changed_state {
                                crate::log::info(&format!(
                                    "SMTC status={} pos={}ms",
                                    m.status.as_str(),
                                    m.position_ms
                                ));
                            }
                        } else if last_sent.is_some() {
                            crate::log::info("SMTC session lost/stopped");
                        }
                        last_sent = current.clone();
                        let _ = tx.send(current);
                    }

                    match wake_rx.recv_timeout(POLL_INTERVAL) {
                        Ok(Wake::Command(cmd)) => {
                            if let Some(s) = &sub {
                                match execute_command(&s.session, cmd) {
                                    Ok(true) => crate::log::info(&format!("SMTC cmd {cmd:?} OK")),
                                    Ok(false) => crate::log::info(&format!("SMTC cmd {cmd:?} ignored")),
                                    Err(e) => crate::log::info(&format!("SMTC cmd {cmd:?} failed: {e}")),
                                }
                            }
                        }
                        Ok(Wake::Event) | Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }

                    while let Ok(item) = wake_rx.try_recv() {
                        if let Wake::Command(cmd) = item {
                            if let Some(s) = &sub {
                                let _ = execute_command(&s.session, cmd);
                            }
                        }
                    }
                }

                if let Some(old) = sub.take() {
                    old.unsubscribe();
                }
                if let (Some(mgr), Some(tok)) = (manager, sessions_token) {
                    let _ = mgr.RemoveSessionsChanged(tok);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const T0: i64 = 1_700_000_000_000;

    fn sample(status: PlaybackStatus, pos: i64, updated_offset: i64) -> RawMedia {
        RawMedia {
            app: "Spotify.exe".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            album_title: "Album".into(),
            album_artist: "Artist".into(),
            status,
            position_ms: pos,
            duration_ms: 200_000,
            last_updated_ms: if updated_offset >= 0 {
                T0 + updated_offset
            } else {
                0
            },
            can_seek: true,
            thumbnail: None,
        }
    }

    #[test]
    fn recognizes_spotify_desktop_and_store_aumids() {
        assert!(is_spotify_session("Spotify.exe"));
        assert!(is_spotify_session("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!is_spotify_session("msedge.exe"));
        assert!(!is_spotify_session("vlc.exe"));
    }

    #[test]
    fn filters_spotify_ads() {
        let mut ad = sample(PlaybackStatus::Playing, 0, 0);
        ad.title = "Advertisement".into();
        ad.album_title.clear();
        assert!(clean_raw(ad).is_none());

        let mut no_artist = sample(PlaybackStatus::Playing, 0, 0);
        no_artist.artist.clear();
        no_artist.album_artist.clear();
        assert!(clean_raw(no_artist).is_none());
    }

    #[test]
    fn extrapolates_while_playing_and_freezes_when_paused() {
        let base = Instant::now();
        let mut clock = SmtcClock::new(base);

        let r = sample(PlaybackStatus::Playing, 60_000, 0);
        assert_eq!(clock.update("song_a", &r, base + Duration::from_secs(3), T0 + 3000), 63_000);
        assert_eq!(clock.position_at(base + Duration::from_secs(4)), 64_000);

        let jitter = sample(PlaybackStatus::Playing, 65_080, 5000);
        assert_eq!(clock.update("song_a", &jitter, base + Duration::from_secs(5), T0 + 5000), 65_000);

        let seek = sample(PlaybackStatus::Playing, 10_000, 6000);
        assert_eq!(clock.update("song_a", &seek, base + Duration::from_secs(6), T0 + 6000), 10_000);

        let paused = sample(PlaybackStatus::Paused, 10_000, 6000);
        assert_eq!(clock.update("song_a", &paused, base + Duration::from_secs(8), T0 + 8000), 12_000);
        assert_eq!(clock.position_at(base + Duration::from_secs(60)), 12_000);
    }

    #[test]
    fn track_change_ignores_stale_position_from_previous_song() {
        let base = Instant::now();
        let mut clock = SmtcClock::new(base);

        clock.update("a", &sample(PlaybackStatus::Playing, 150_000, 0), base, T0);
        assert_eq!(
            clock.update("b", &sample(PlaybackStatus::Playing, 150_000, 0), base + Duration::from_secs(1), T0 + 1000),
            0
        );
        assert_eq!(
            clock.update("b", &sample(PlaybackStatus::Playing, 500, 1500), base + Duration::from_secs(2), T0 + 2000),
            1000
        );
    }
}
