pub mod artwork;
pub mod colors;
pub mod datadir;
pub mod db;
pub mod discord_ipc;
pub mod hotkeys;
pub mod log;
pub mod lyrics;
pub mod planner;
pub mod presence;
pub mod settings;
pub mod sleep;
pub mod smtc;
pub mod sources;
pub mod state;
pub mod template;
pub mod tray;
pub mod web;
pub mod win_geom;
pub mod win_mon;
pub mod windows;

use crate::artwork::ArtworkFetcher;
use crate::colors::{extract_palette_from_bytes, fetch_cover_palette, CoverPalette};
use crate::db::{HistoryDb, HistoryTracker};
use crate::discord_ipc::IpcCommand;
use crate::lyrics::{export_lrc, export_txt, instrumental_gaps, parse_lrc, resolve_overlay_lines, LyricsManager, SongLyrics};
use crate::presence::{Presence, PresenceEffect, PresenceSnapshot};
use crate::settings::{AppSettingsPatch, DiscordSettingsPatch, SettingsManager};
use crate::smtc::{PlaybackStatus, RawMedia, SmtcClock, SmtcCommand};
use crate::sources::lrclib::LrcLibSource;
use crate::state::{AppState, PlaybackStatePayload, ServerEvent};
use crate::windows::WindowManager;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{mpsc, watch, Mutex};

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(state.status_json().await)
}

#[tauri::command]
async fn save_config(
    state: State<'_, AppState>,
    discord: DiscordSettingsPatch,
) -> Result<Value, String> {
    Ok(state.apply_discord_patch(discord).await)
}

#[tauri::command]
async fn save_settings(
    state: State<'_, AppState>,
    patch: AppSettingsPatch,
) -> Result<Value, String> {
    Ok(state.apply_settings_patch(patch).await)
}

#[tauri::command]
async fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Unsupported URL scheme".to_string());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_autostart(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.is_autostart_enabled())
}

#[tauri::command]
async fn set_autostart(state: State<'_, AppState>, enabled: bool) -> Result<bool, String> {
    state.set_autostart_enabled(enabled)
}

#[tauri::command]
async fn media_control(state: State<'_, AppState>, action: String) -> Result<bool, String> {
    let cmd = match action.as_str() {
        "play" => SmtcCommand::Play,
        "pause" => SmtcCommand::Pause,
        "toggle" => SmtcCommand::Toggle,
        "next" => SmtcCommand::Next,
        "prev" | "previous" => SmtcCommand::Previous,
        _ => return Err(format!("Nieznana akcja: {action}")),
    };
    state
        .smtc_tx
        .send(cmd)
        .map_err(|_| "SMTC niedostępny".to_string())?;
    Ok(true)
}

#[tauri::command]
async fn media_seek(state: State<'_, AppState>, position_ms: i64) -> Result<bool, String> {
    state
        .smtc_tx
        .send(SmtcCommand::Seek(position_ms.max(0)))
        .map_err(|_| "SMTC niedostępny".to_string())?;
    Ok(true)
}

#[tauri::command]
async fn set_offset(
    state: State<'_, AppState>,
    scope: String,
    song_key: String,
    offset_ms: i64,
) -> Result<Value, String> {
    Ok(state.set_offset(&scope, &song_key, offset_ms).await)
}

#[tauri::command]
async fn search_lrclib(query: String) -> Result<Value, String> {
    let src = LrcLibSource::new();
    let hits = src.search_candidates(&query).await?;
    Ok(json!({ "hits": hits }))
}

#[tauri::command]
async fn pin_lyrics(
    state: State<'_, AppState>,
    song_key: String,
    title: String,
    artist: String,
    synced_lyrics: String,
    source: Option<String>,
) -> Result<Value, String> {
    let lyrics = parse_lrc(&synced_lyrics);
    if lyrics.lines.is_empty() {
        return Err("Wybrany wynik nie zawiera zsynchronizowanych wersów LRC".to_string());
    }
    let src = source
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "LrcLib (przypięty)".to_string());
    state
        .db
        .pin_lyrics(&song_key, &title, &artist, &src, &lyrics, now_epoch_ms())?;
    state.reload_lyrics_notify.notify_waiters();
    crate::log::info(&format!("Pinned lyrics for {artist} — {title} ({src})"));
    Ok(json!({ "ok": true }))
}

#[tauri::command]
async fn unpin_lyrics(state: State<'_, AppState>, song_key: String) -> Result<Value, String> {
    state.db.unpin_lyrics(&song_key)?;
    state.reload_lyrics_notify.notify_waiters();
    crate::log::info(&format!("Unpinned lyrics for {song_key}"));
    Ok(json!({ "ok": true }))
}

#[tauri::command]
async fn get_history(
    state: State<'_, AppState>,
    query: Option<String>,
    limit: Option<usize>,
) -> Result<Value, String> {
    let items = state
        .db
        .search_history(query.as_deref().unwrap_or(""), limit.unwrap_or(100))?;
    Ok(json!({ "items": items }))
}

#[tauri::command]
async fn get_stats(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(json!(state.db.stats()?))
}

#[tauri::command]
async fn export_lyrics(
    state: State<'_, AppState>,
    play_id: Option<i64>,
    format: String,
) -> Result<Value, String> {
    let (title, artist, ly) = if let Some(id) = play_id {
        state
            .db
            .get_play_lyrics(id)?
            .ok_or_else(|| "Brak tekstu dla wybranego wpisu".to_string())?
    } else {
        let p = state.playback.read().await;
        if p.lines.is_empty() {
            return Err("Aktualny utwór nie ma tekstu".to_string());
        }
        (
            p.song_name.clone(),
            p.song_author.clone(),
            SongLyrics {
                lines: p.lines.clone(),
            },
        )
    };
    let ext = if format == "txt" { "txt" } else { "lrc" };
    let content = if ext == "txt" {
        export_txt(&ly.lines)
    } else {
        export_lrc(&ly.lines)
    };
    let filename = format!("{artist} - {title}.{ext}")
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect::<String>();
    Ok(json!({ "filename": filename, "content": content }))
}

#[tauri::command]
async fn set_sleep_timer(state: State<'_, AppState>, value: String) -> Result<Value, String> {
    state.set_sleep_timer(&value).await
}

#[tauri::command]
async fn toggle_mini(state: State<'_, AppState>, enabled: bool) -> Result<Value, String> {
    Ok(state.toggle_mini(enabled).await)
}

#[tauri::command]
async fn set_mini_locked(state: State<'_, AppState>, locked: bool) -> Result<Value, String> {
    Ok(state.set_mini_locked(locked).await)
}

#[tauri::command]
async fn mini_menu(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.win_mgr.popup_mini_menu(&app, &state);
    Ok(())
}

#[tauri::command]
async fn mini_press(state: State<'_, AppState>) -> Result<(), String> {
    state.win_mgr.cancel_mini_glide();
    Ok(())
}

#[tauri::command]
async fn show_main(app: tauri::AppHandle) -> Result<(), String> {
    tray::show_main_window(&app);
    Ok(())
}

#[tauri::command]
async fn toggle_overlay(state: State<'_, AppState>, enabled: bool) -> Result<Value, String> {
    Ok(state.toggle_overlay(enabled).await)
}

#[tauri::command]
async fn set_overlay_locked(state: State<'_, AppState>, locked: bool) -> Result<Value, String> {
    Ok(state.set_overlay_locked(locked).await)
}

#[tauri::command]
async fn nudge_overlay_size(state: State<'_, AppState>, delta: i64) -> Result<Value, String> {
    Ok(state.nudge_overlay_size(delta).await)
}

#[tauri::command]
async fn overlay_visible(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    visible: bool,
) -> Result<(), String> {
    state.win_mgr.set_overlay_visible(&app, visible);
    Ok(())
}

#[tauri::command]
async fn raise_overlay(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.win_mgr.raise_overlay(&app);
    Ok(())
}

#[tauri::command]
async fn get_diagnostics(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(json!(state.diagnostics_payload().await))
}

#[tauri::command]
async fn refresh_artwork(state: State<'_, AppState>) -> Result<Value, String> {
    let p = state.playback.read().await.clone();
    if !p.song_name.is_empty() && !p.song_author.is_empty() {
        state
            .artwork_fetcher
            .invalidate(&p.song_name, &p.song_author, &p.album_title, p.duration_ms)
            .await;
    }
    state.refresh_artwork_notify.notify_waiters();
    Ok(json!({ "ok": true }))
}

#[tauri::command]
async fn clear_artwork_cache(state: State<'_, AppState>) -> Result<Value, String> {
    state.artwork_fetcher.clear_cache().await;
    state.refresh_artwork_notify.notify_waiters();
    Ok(json!({ "ok": true }))
}

struct TrackAssets {
    song_key: String,
    lyrics: Option<SongLyrics>,
    lyrics_source: String,
    pinned: bool,
    image_url: String,
    discord_artwork_source: String,
    discord_artwork_score: Option<i32>,
    palette: Option<CoverPalette>,
    palette_from_smtc: bool,
    smtc_etag: String,
}

#[allow(clippy::too_many_arguments)]
fn spawn_artwork_lookup(
    state: AppState,
    assets: Arc<Mutex<TrackAssets>>,
    key: String,
    title: String,
    artist: String,
    album: String,
    duration_ms: i64,
    smtc_thumb: Option<Arc<Vec<u8>>>,
) {
    tokio::spawn(async move {
        let matched = state
            .artwork_fetcher
            .get_artwork(
                &title,
                &artist,
                &album,
                duration_ms,
                smtc_thumb.as_deref().map(|v| v.as_slice()),
            )
            .await;
        let (url, src, score) = match matched {
            Some(m) => (m.url, m.source, Some(m.score)),
            None => (String::new(), "brak".to_string(), None),
        };
        let need_remote_palette = {
            let mut a = assets.lock().await;
            if a.song_key != key {
                return;
            }
            a.image_url = url.clone();
            a.discord_artwork_source = src;
            a.discord_artwork_score = score;
            !a.palette_from_smtc && !url.is_empty()
        };
        if need_remote_palette {
            if let Some(pal) = fetch_cover_palette(&url).await {
                let mut a = assets.lock().await;
                if a.song_key == key && !a.palette_from_smtc && a.image_url == url {
                    a.palette = Some(pal);
                }
            }
        }
    });
}

fn spawn_lyrics_load(
    state: AppState,
    assets: Arc<Mutex<TrackAssets>>,
    key: String,
    title: String,
    artist: String,
    dur: i64,
) {
    tokio::spawn(async move {
        if let Ok(Some((ly, src))) = state.db.get_pinned(&key) {
            let mut a = assets.lock().await;
            if a.song_key == key {
                a.lyrics = Some(ly);
                a.lyrics_source = src;
                a.pinned = true;
            }
            return;
        }
        if let Some(fetched) = state.lyrics_mgr.get_lyrics(&title, &artist, dur).await {
            let mut a = assets.lock().await;
            if a.song_key == key {
                a.lyrics = Some(fetched.lyrics);
                a.lyrics_source = fetched.source;
                a.pinned = false;
            }
        }
    });
}

async fn run_engine_loop(
    state: AppState,
    mut media_rx: watch::Receiver<Option<RawMedia>>,
) {
    let assets = Arc::new(Mutex::new(TrackAssets {
        song_key: String::new(),
        lyrics: None,
        lyrics_source: "brak".to_string(),
        pinned: false,
        image_url: String::new(),
        discord_artwork_source: "brak".to_string(),
        discord_artwork_score: None,
        palette: None,
        palette_from_smtc: false,
        smtc_etag: String::new(),
    }));

    let initial_ver = state.settings.read().await.version;
    let mut presence = Presence::new(Instant::now(), initial_ver);
    let mut smtc_clock = SmtcClock::new(Instant::now());
    let mut history_tracker = HistoryTracker::default();
    let mut last_media: Option<RawMedia> = None;
    let mut last_song_key = String::new();
    let mut last_displayed_lyric = String::new();
    let mut last_active_lines: Vec<String> = Vec::new();
    let mut last_discord_preview_lines: Vec<String> = Vec::new();
    let mut last_broadcast_lyric = String::new();
    let mut last_broadcast_line_idx: Option<usize> = None;
    let mut last_broadcast_next_idx: Option<usize> = None;
    let mut last_broadcast_preview: Vec<String> = Vec::new();
    let mut last_broadcast_key = String::new();
    let mut last_broadcast_playing = false;
    let mut last_broadcast_image = String::new();
    let mut last_broadcast_smtc_etag = String::new();
    let mut last_broadcast_has_lyrics = false;
    let mut last_broadcast_source = String::new();
    let mut last_broadcast_pinned = false;
    let mut last_broadcast_offset = 0i64;
    let mut last_broadcast_palette = false;
    let mut last_broadcast_at = Instant::now() - Duration::from_secs(10);

    let mut tick = tokio::time::interval(Duration::from_millis(50));

    loop {
        tokio::select! {
            _ = tick.tick() => {}
            changed = media_rx.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            _ = state.reload_lyrics_notify.notified() => {
                if let Some(m) = &last_media {
                    if !m.title.is_empty() {
                        let key = format!("{}___{}", m.title, m.artist);
                        {
                            let mut a = assets.lock().await;
                            if a.song_key == key {
                                a.lyrics = None;
                                a.lyrics_source = "brak".to_string();
                                a.pinned = false;
                            }
                        }
                        spawn_lyrics_load(
                            state.clone(),
                            assets.clone(),
                            key,
                            m.title.clone(),
                            m.artist.clone(),
                            m.duration_ms,
                        );
                    }
                }
            }
            _ = state.refresh_artwork_notify.notified() => {
                if let Some(m) = &last_media {
                    if !m.title.is_empty() {
                        let key = format!("{}___{}", m.title, m.artist);
                        {
                            let mut a = assets.lock().await;
                            if a.song_key == key {
                                a.image_url.clear();
                                a.discord_artwork_source = "szukam…".to_string();
                                a.discord_artwork_score = None;
                            }
                        }
                        let thumb_bytes = state
                            .smtc_artwork
                            .read()
                            .await
                            .as_ref()
                            .map(|t| t.bytes.clone());
                        spawn_artwork_lookup(
                            state.clone(),
                            assets.clone(),
                            key,
                            m.title.clone(),
                            m.artist.clone(),
                            m.album_title.clone(),
                            m.duration_ms,
                            thumb_bytes,
                        );
                    }
                }
            }
            _ = state.shutdown_notify.notified() => {
                if let Some(rec) = history_tracker.flush() {
                    let _ = state.db.record_play(
                        &rec.song_key, &rec.title, &rec.artist, &rec.album,
                        rec.duration_ms, rec.listened_ms, rec.played_at_ms,
                        &rec.image_url, &rec.source, rec.lyrics.as_ref(),
                    );
                }
                break;
            }
        }

        let now = Instant::now();
        let now_ms = now_epoch_ms();
        let current_media = media_rx.borrow_and_update().clone();

        if current_media != last_media {
            last_media = current_media.clone();
            match &current_media {
                Some(m) if !m.title.is_empty() => {
                    let key = format!("{}___{}", m.title, m.artist);
                    smtc_clock.update(&key, m, now, now_ms);

                    let track_changed = key != last_song_key;
                    if track_changed {
                        last_song_key = key.clone();
                        *state.smtc_artwork.write().await = None;
                        {
                            let mut a = assets.lock().await;
                            a.song_key = key.clone();
                            a.lyrics = None;
                            a.lyrics_source = "brak".to_string();
                            a.pinned = false;
                            a.image_url.clear();
                            a.discord_artwork_source = "brak".to_string();
                            a.discord_artwork_score = None;
                            a.palette = None;
                            a.palette_from_smtc = false;
                            a.smtc_etag.clear();
                        }

                        spawn_lyrics_load(
                            state.clone(),
                            assets.clone(),
                            key.clone(),
                            m.title.clone(),
                            m.artist.clone(),
                            m.duration_ms,
                        );

                        spawn_artwork_lookup(
                            state.clone(),
                            assets.clone(),
                            key.clone(),
                            m.title.clone(),
                            m.artist.clone(),
                            m.album_title.clone(),
                            m.duration_ms,
                            m.thumbnail.as_ref().map(|t| t.bytes.clone()),
                        );
                    }

                    if let Some(thumb) = m.thumbnail.clone() {
                        let new_thumb = {
                            let a = assets.lock().await;
                            a.song_key == key && a.smtc_etag != thumb.etag
                        };
                        if new_thumb {
                            *state.smtc_artwork.write().await = Some(thumb.clone());
                            let local_url = format!(
                                "http://127.0.0.1:{}/api/artwork?v={}",
                                state.server_port, thumb.etag
                            );
                            {
                                let mut a = assets.lock().await;
                                if a.song_key == key {
                                    a.smtc_etag = thumb.etag.clone();
                                    a.palette_from_smtc = true;
                                }
                            }
                            let a_ref = assets.clone();
                            let key_c = key.clone();
                            let etag_c = thumb.etag.clone();
                            let bytes_c = thumb.bytes.clone();
                            tokio::task::spawn_blocking(move || {
                                if let Some(pal) = extract_palette_from_bytes(&local_url, &bytes_c) {
                                    tauri::async_runtime::spawn(async move {
                                        let mut a = a_ref.lock().await;
                                        if a.song_key == key_c && a.smtc_etag == etag_c {
                                            a.palette = Some(pal);
                                        }
                                    });
                                }
                            });
                            if !track_changed {
                                state
                                    .artwork_fetcher
                                    .invalidate(&m.title, &m.artist, &m.album_title, m.duration_ms)
                                    .await;
                                spawn_artwork_lookup(
                                    state.clone(),
                                    assets.clone(),
                                    key.clone(),
                                    m.title.clone(),
                                    m.artist.clone(),
                                    m.album_title.clone(),
                                    m.duration_ms,
                                    Some(thumb.bytes.clone()),
                                );
                            }
                        }
                    }
                }
                _ => {
                    smtc_clock.clear(now);
                    last_song_key.clear();
                    *state.smtc_artwork.write().await = None;
                }
            }
        }

        let (discord_cfg, timing_cfg, overlay_cfg, cfg_version) = {
            let mgr = state.settings.read().await;
            (
                mgr.settings.discord.clone(),
                mgr.settings.timing.clone(),
                mgr.settings.overlay.clone(),
                mgr.version,
            )
        };
        let discord_ready = state.discord_status.read().await.ready;

        let (song_name, song_author, album_title, playing, duration_ms, pos_ms, song_key, can_seek) =
            match &current_media {
                Some(m) if !m.title.is_empty() => (
                    m.title.clone(),
                    m.artist.clone(),
                    m.album_title.clone(),
                    m.status == PlaybackStatus::Playing,
                    m.duration_ms,
                    smtc_clock.position_at(now),
                    format!("{}___{}", m.title, m.artist),
                    m.can_seek,
                ),
                _ => (
                    String::new(),
                    String::new(),
                    String::new(),
                    false,
                    0,
                    0,
                    String::new(),
                    false,
                ),
            };

        let offset_ms = timing_cfg.effective_offset_ms(&song_key);

        let (
            lyrics_opt,
            lyrics_source,
            pinned,
            image_url,
            discord_artwork_source_raw,
            discord_artwork_score,
            smtc_etag,
            palette,
        ) = {
            let a = assets.lock().await;
            if a.song_key == song_key && !song_key.is_empty() {
                (
                    a.lyrics.clone(),
                    a.lyrics_source.clone(),
                    a.pinned,
                    a.image_url.clone(),
                    a.discord_artwork_source.clone(),
                    a.discord_artwork_score,
                    a.smtc_etag.clone(),
                    a.palette.clone(),
                )
            } else {
                (
                    None,
                    "brak".to_string(),
                    false,
                    String::new(),
                    "brak".to_string(),
                    None,
                    String::new(),
                    None,
                )
            }
        };
        let has_smtc_artwork = !smtc_etag.is_empty();
        let local_artwork_url = if has_smtc_artwork {
            format!("http://127.0.0.1:{}/api/artwork?v={smtc_etag}", state.server_port)
        } else {
            String::new()
        };
        let discord_artwork_source = if !discord_cfg.custom_large_image.trim().is_empty() {
            "customLargeImage".to_string()
        } else {
            discord_artwork_source_raw
        };
        let artwork_source = if has_smtc_artwork {
            "SMTC Thumbnail".to_string()
        } else if !image_url.is_empty() {
            discord_artwork_source.clone()
        } else {
            "brak".to_string()
        };

        let sleep_status = {
            let mut st = state.sleep_timer.lock().await;
            if st.tick(now, &song_key, playing) {
                let _ = state.smtc_tx.send(SmtcCommand::Pause);
                log::info("Sleep timer triggered — sent SMTC Pause");
            }
            st.status(now)
        };

        if let Some(rec) = history_tracker.tick(
            &song_key,
            &song_name,
            &song_author,
            &album_title,
            duration_ms,
            &image_url,
            &lyrics_source,
            lyrics_opt.as_ref(),
            playing,
            now,
            now_ms,
        ) {
            if let Err(e) = state.db.record_play(
                &rec.song_key,
                &rec.title,
                &rec.artist,
                &rec.album,
                rec.duration_ms,
                rec.listened_ms,
                rec.played_at_ms,
                &rec.image_url,
                &rec.source,
                rec.lyrics.as_ref(),
            ) {
                log::info(&format!("History DB write failed: {e}"));
            }
        }

        let presence_snap = PresenceSnapshot {
            song_key: song_key.clone(),
            song_name: song_name.clone(),
            song_author: song_author.clone(),
            album_title: album_title.clone(),
            image_url: image_url.clone(),
            playing,
            position_ms: pos_ms,
            duration_ms,
            offset_ms,
            lyrics: lyrics_opt.clone(),
            discord_ready,
        };

        for effect in presence.tick(&presence_snap, now, now_ms, &discord_cfg, cfg_version) {
            match effect {
                PresenceEffect::SendActivity(activity) => {
                    let _ = state.ipc_tx.send(IpcCommand::SetActivity(activity));
                }
                PresenceEffect::ClearActivity => {
                    let _ = state.ipc_tx.send(IpcCommand::ClearActivity);
                }
                PresenceEffect::DisplayedLyric(text) => {
                    last_displayed_lyric = text;
                }
                PresenceEffect::DisplayedLines {
                    raw_lines,
                    preview_lines,
                } => {
                    last_active_lines = raw_lines;
                    last_discord_preview_lines = preview_lines;
                }
                PresenceEffect::Log(msg) => {
                    log::info(&msg);
                }
            }
        }

        let diag = presence.diagnostics(now);
        *state.diagnostics.write().await = diag.clone();

        let effective_pos = (pos_ms - offset_ms).max(0);
        let overlay_state = lyrics_opt
            .as_ref()
            .map(|l| resolve_overlay_lines(l, effective_pos))
            .unwrap_or_default();
        let active_line = overlay_state.current_line.clone();
        let has_lyrics = lyrics_opt.as_ref().is_some_and(|l| !l.lines.is_empty());

        let significant_change = song_key != last_broadcast_key
            || playing != last_broadcast_playing
            || active_line != last_broadcast_lyric
            || overlay_state.current_idx != last_broadcast_line_idx
            || overlay_state.next_idx != last_broadcast_next_idx
            || last_discord_preview_lines != last_broadcast_preview
            || image_url != last_broadcast_image
            || smtc_etag != last_broadcast_smtc_etag
            || has_lyrics != last_broadcast_has_lyrics
            || lyrics_source != last_broadcast_source
            || pinned != last_broadcast_pinned
            || offset_ms != last_broadcast_offset
            || palette.is_some() != last_broadcast_palette
            || now.saturating_duration_since(last_broadcast_at) >= Duration::from_millis(450);

        if significant_change {
            let lines = lyrics_opt
                .as_ref()
                .map(|l| l.lines.clone())
                .unwrap_or_default();
            let gaps = lyrics_opt
                .as_ref()
                .map(|l| instrumental_gaps(&l.lines, duration_ms))
                .unwrap_or_default();
            let overlay_layout = state.win_mgr.current_overlay_layout(&overlay_cfg);

            let payload = PlaybackStatePayload {
                active: playing,
                has_lyrics,
                song_name,
                song_author,
                album_title,
                song_key: song_key.clone(),
                lyrics: active_line.clone(),
                current_line_idx: overlay_state.current_idx,
                next_line_idx: overlay_state.next_idx,
                next_lyric: overlay_state.next_line,
                progress_ms: pos_ms,
                duration_ms,
                updated_at: now_ms,
                source: if has_lyrics {
                    lyrics_source.clone()
                } else {
                    "brak".to_string()
                },
                uri: song_key.clone(),
                image_url: image_url.clone(),
                has_smtc_artwork,
                artwork_etag: smtc_etag.clone(),
                local_artwork_url,
                artwork_source,
                discord_artwork_source,
                discord_artwork_score,
                can_seek,
                offset_ms,
                pinned,
                lines,
                gaps,
                discord_lyric: last_displayed_lyric.clone(),
                active_lines: last_active_lines.clone(),
                discord_preview_lines: last_discord_preview_lines.clone(),
                palette: palette.clone(),
                sleep_label: sleep_status.label,
                sleep_value: sleep_status.value,
                overlay_layout,
                diagnostics: diag,
            };

            *state.playback.write().await = payload.clone();
            let _ = state
                .events_tx
                .send(ServerEvent::PlaybackUpdate(Box::new(payload)));

            last_broadcast_key = song_key;
            last_broadcast_playing = playing;
            last_broadcast_lyric = active_line;
            last_broadcast_line_idx = overlay_state.current_idx;
            last_broadcast_next_idx = overlay_state.next_idx;
            last_broadcast_preview = last_discord_preview_lines.clone();
            last_broadcast_image = image_url;
            last_broadcast_smtc_etag = smtc_etag;
            last_broadcast_has_lyrics = has_lyrics;
            last_broadcast_source = lyrics_source;
            last_broadcast_pinned = pinned;
            last_broadcast_offset = offset_ms;
            last_broadcast_palette = palette.is_some();
            last_broadcast_at = now;
        }
    }
}

pub fn run() {
    let autostart_plugin = tauri_plugin_autostart::Builder::new()
        .app_name(datadir::AUTOSTART_APP_NAME)
        .arg(datadir::AUTOSTART_ARG)
        .build();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(autostart_plugin)
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if !datadir::is_minimized_launch(&argv) {
                tray::show_main_window(app);
            }
        }))
        .invoke_handler(tauri::generate_handler![
            get_status,
            save_config,
            save_settings,
            open_external_url,
            get_autostart,
            set_autostart,
            media_control,
            media_seek,
            set_offset,
            search_lrclib,
            pin_lyrics,
            unpin_lyrics,
            get_history,
            get_stats,
            export_lyrics,
            set_sleep_timer,
            toggle_mini,
            set_mini_locked,
            mini_menu,
            mini_press,
            show_main,
            toggle_overlay,
            set_overlay_locked,
            nudge_overlay_size,
            overlay_visible,
            raise_overlay,
            get_diagnostics,
            refresh_artwork,
            clear_artwork_cache,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();

            let paths = datadir::resolve_runtime_paths(
                app.path().app_config_dir().ok(),
                app.path().app_local_data_dir().ok(),
            );
            log::info(&format!(
                "Data mode: {} | settings={} | cache={}",
                if paths.portable { "portable" } else { "user-profile" },
                paths.settings_path.display(),
                paths.cache_dir.display()
            ));

            let settings_mgr =
                SettingsManager::new_with_migration(paths.settings_path, paths.migrated_from);
            let initial_settings = settings_mgr.settings.clone();
            let initial_port = initial_settings.port;
            let initial_client_id = initial_settings.discord.client_id.clone();
            let open_on_start = initial_settings.open_browser_on_start;

            let db_path = paths
                .cache_dir
                .parent()
                .unwrap_or(&paths.cache_dir)
                .join("history.db");
            let db = Arc::new(HistoryDb::open(db_path).expect("failed to open history.db"));
            let lyrics_mgr = Arc::new(LyricsManager::new(Some(paths.cache_dir)));
            let artwork_fetcher = Arc::new(ArtworkFetcher::new());
            let win_mgr = WindowManager::new();
            let in_flight_flag = Arc::new(AtomicBool::new(false));

            let (ipc_tx, ipc_rx) = mpsc::unbounded_channel::<IpcCommand>();
            let (smtc_cmd_tx, smtc_cmd_rx) = std::sync::mpsc::channel::<SmtcCommand>();

            let st = AppState::new(
                settings_mgr,
                ipc_tx,
                smtc_cmd_tx,
                in_flight_flag.clone(),
                db,
                lyrics_mgr,
                artwork_fetcher,
                win_mgr,
                initial_port,
            );
            st.set_app_handle(handle.clone());
            app.manage(st.clone());

            if let Err(e) = tray::build_tray(&handle, st.clone()) {
                log::info(&format!("Tray initialization failed: {e}"));
            }

            let menu_state = st.clone();
            handle.on_menu_event(move |app_handle, event| {
                let id = event.id().as_ref();
                if !id.starts_with("mini:") {
                    return;
                }
                let st_m = menu_state.clone();
                match id {
                    "mini:open" => tray::show_main_window(app_handle),
                    "mini:lock" => {
                        tauri::async_runtime::spawn(async move {
                            let cur = st_m.settings.read().await.settings.mini.locked;
                            st_m.set_mini_locked(!cur).await;
                        });
                    }
                    "mini:fade" => {
                        tauri::async_runtime::spawn(async move {
                            let cur = st_m.settings.read().await.settings.mini.fade_on_idle;
                            st_m.apply_settings_patch(AppSettingsPatch {
                                mini: Some(crate::settings::MiniSettingsPatch {
                                    fade_on_idle: Some(!cur),
                                    ..Default::default()
                                }),
                                ..Default::default()
                            })
                            .await;
                        });
                    }
                    "mini:close" => {
                        tauri::async_runtime::spawn(async move {
                            st_m.toggle_mini(false).await;
                        });
                    }
                    _ => {}
                }
            });

            let hk_errs = hotkeys::apply(
                &handle,
                &st,
                initial_settings.hotkeys_enabled,
                &initial_settings.hotkeys,
            );
            if !hk_errs.is_empty() {
                if let Ok(mut slot) = st.hotkey_errors.try_write() {
                    *slot = hk_errs;
                }
            }

            st.win_mgr.sync_mini(&handle, &st, &initial_settings.mini);
            st.win_mgr
                .sync_overlay(&handle, &st, &initial_settings.overlay);

            let mut ev_rx = st.events_tx.subscribe();
            let ev_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match ev_rx.recv().await {
                        Ok(ServerEvent::PlaybackUpdate(p)) => {
                            let _ = ev_handle.emit("playback_update", p);
                        }
                        Ok(ServerEvent::DiscordStatus(d)) => {
                            let _ = ev_handle.emit("discord_status", d);
                        }
                        Ok(ServerEvent::SettingsUpdate {
                            settings,
                            version,
                            hotkey_errors,
                        }) => {
                            let _ = ev_handle.emit(
                                "config_update",
                                json!({
                                    "discord": settings.discord,
                                    "settings": settings,
                                    "version": version,
                                    "hotkeyErrors": hotkey_errors,
                                }),
                            );
                        }
                        Ok(ServerEvent::AutostartChanged(enabled)) => {
                            let _ = ev_handle.emit("autostart_update", enabled);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            let web_state = st.clone();
            tauri::async_runtime::spawn(async move {
                web::run_server(web_state, initial_port).await;
            });

            let ipc_state = st.clone();
            tauri::async_runtime::spawn(async move {
                discord_ipc::run_ipc(initial_client_id, ipc_rx, in_flight_flag, move |status| {
                    let s = ipc_state.clone();
                    tauri::async_runtime::spawn(async move {
                        s.set_discord_status(status).await;
                    });
                })
                .await;
            });

            let (media_tx, media_rx) = watch::channel::<Option<RawMedia>>(None);
            #[cfg(windows)]
            smtc::sys::spawn_watcher(media_tx, smtc_cmd_rx);
            #[cfg(not(windows))]
            let _ = (media_tx, smtc_cmd_rx);

            let engine_state = st.clone();
            tauri::async_runtime::spawn(async move {
                run_engine_loop(engine_state, media_rx).await;
            });

            if let Some(window) = app.get_webview_window("main") {
                let close_state = st.clone();
                let close_handle = handle.clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        let minimize = close_state
                            .settings
                            .try_read()
                            .map(|m| m.settings.minimize_to_tray)
                            .unwrap_or(true);
                        if minimize {
                            api.prevent_close();
                            if let Some(win) = close_handle.get_webview_window("main") {
                                let _ = win.hide();
                            }
                        } else {
                            api.prevent_close();
                            tray::shutdown_app(&close_handle, &close_state);
                        }
                    }
                });
            }

            let args: Vec<String> = std::env::args().collect();
            let silent_start = datadir::is_minimized_launch(&args);
            if silent_start {
                log::info("Started silently in tray (--autostart/--minimized)");
            } else if open_on_start {
                tray::show_main_window(&handle);
            } else {
                log::info("openBrowserOnStart=false — starting minimized in tray");
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running LyricsRPC");
}
