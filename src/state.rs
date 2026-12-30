use crate::artwork::ArtworkFetcher;
use crate::colors::CoverPalette;
use crate::db::HistoryDb;
use crate::discord_ipc::{DiscordStatus, IpcCommand};
use crate::lyrics::{Gap, LyricsLine, LyricsManager};
use crate::presence::PresenceDiagnostics;
use crate::settings::{
    AppSettings, AppSettingsPatch, DiscordSettings, DiscordSettingsPatch, MiniSettingsPatch,
    OverlaySettingsPatch, SettingsManager,
};
use crate::sleep::SleepTimer;
use crate::smtc::{SmtcCommand, SmtcThumbnail};
use crate::windows::{OverlayLayout, WindowManager};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tauri::menu::CheckMenuItem;
use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;
use tokio::sync::{broadcast, mpsc, Notify, RwLock};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsPayload {
    pub rate_used: usize,
    pub rate_limit: usize,
    pub next_slot_ms: u64,
    pub dropped_lines: u32,
    pub in_flight: bool,
    pub logs: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStatePayload {
    pub active: bool,
    pub has_lyrics: bool,
    pub song_name: String,
    pub song_author: String,
    pub album_title: String,
    pub song_key: String,
    pub lyrics: String,
    pub current_line_idx: Option<usize>,
    pub next_line_idx: Option<usize>,
    pub next_lyric: String,
    pub progress_ms: i64,
    pub duration_ms: i64,
    pub updated_at: i64,
    pub source: String,
    pub uri: String,
    pub image_url: String,
    pub has_smtc_artwork: bool,
    pub artwork_etag: String,
    pub local_artwork_url: String,
    pub artwork_source: String,
    pub discord_artwork_source: String,
    pub discord_artwork_score: Option<i32>,
    pub can_seek: bool,
    pub offset_ms: i64,
    pub pinned: bool,
    pub lines: Vec<LyricsLine>,
    pub gaps: Vec<Gap>,
    pub discord_lyric: String,
    pub active_lines: Vec<String>,
    pub discord_preview_lines: Vec<String>,
    pub palette: Option<CoverPalette>,
    pub sleep_label: String,
    pub sleep_value: String,
    pub overlay_layout: OverlayLayout,
    pub diagnostics: PresenceDiagnostics,
}

impl Default for PlaybackStatePayload {
    fn default() -> Self {
        Self {
            active: false,
            has_lyrics: false,
            song_name: String::new(),
            song_author: String::new(),
            album_title: String::new(),
            song_key: String::new(),
            lyrics: String::new(),
            current_line_idx: None,
            next_line_idx: None,
            next_lyric: String::new(),
            progress_ms: 0,
            duration_ms: 0,
            updated_at: 0,
            source: "brak".to_string(),
            uri: String::new(),
            image_url: String::new(),
            has_smtc_artwork: false,
            artwork_etag: String::new(),
            local_artwork_url: String::new(),
            artwork_source: "brak".to_string(),
            discord_artwork_source: "brak".to_string(),
            discord_artwork_score: None,
            can_seek: false,
            offset_ms: 0,
            pinned: false,
            lines: Vec::new(),
            gaps: Vec::new(),
            discord_lyric: String::new(),
            active_lines: Vec::new(),
            discord_preview_lines: Vec::new(),
            palette: None,
            sleep_label: String::new(),
            sleep_value: "off".to_string(),
            overlay_layout: OverlayLayout::default(),
            diagnostics: PresenceDiagnostics::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ServerEvent {
    PlaybackUpdate(Box<PlaybackStatePayload>),
    DiscordStatus(DiscordStatus),
    SettingsUpdate {
        settings: Box<AppSettings>,
        version: u64,
        hotkey_errors: HashMap<String, String>,
    },
    AutostartChanged(bool),
}

impl ServerEvent {
    pub fn to_ws_json(&self) -> Value {
        match self {
            ServerEvent::PlaybackUpdate(playback) => json!({
                "type": "PLAYBACK_UPDATE",
                "playback": playback,
            }),
            ServerEvent::DiscordStatus(discord) => json!({
                "type": "DISCORD_STATUS",
                "discord": discord,
            }),
            ServerEvent::SettingsUpdate {
                settings,
                version,
                hotkey_errors,
            } => json!({
                "type": "CONFIG_UPDATE",
                "config": {
                    "discord": settings.discord,
                    "version": version,
                },
                "settings": settings,
                "hotkeyErrors": hotkey_errors,
            }),
            ServerEvent::AutostartChanged(enabled) => json!({
                "type": "AUTOSTART_UPDATE",
                "enabled": enabled,
            }),
        }
    }
}

#[derive(Default)]
pub struct TrayHandles {
    pub autostart: Option<CheckMenuItem<tauri::Wry>>,
    pub rpc: Option<CheckMenuItem<tauri::Wry>>,
    pub mini: Option<CheckMenuItem<tauri::Wry>>,
    pub mini_lock: Option<CheckMenuItem<tauri::Wry>>,
    pub overlay: Option<CheckMenuItem<tauri::Wry>>,
    pub overlay_lock: Option<CheckMenuItem<tauri::Wry>>,
}

#[derive(Clone)]
pub struct AppState {
    pub settings: Arc<RwLock<SettingsManager>>,
    pub playback: Arc<RwLock<PlaybackStatePayload>>,
    pub discord_status: Arc<RwLock<DiscordStatus>>,
    pub events_tx: broadcast::Sender<ServerEvent>,
    pub ipc_tx: mpsc::UnboundedSender<IpcCommand>,
    pub smtc_tx: std::sync::mpsc::Sender<SmtcCommand>,
    pub in_flight_flag: Arc<AtomicBool>,
    pub db: Arc<HistoryDb>,
    pub lyrics_mgr: Arc<LyricsManager>,
    pub artwork_fetcher: Arc<ArtworkFetcher>,
    pub smtc_artwork: Arc<RwLock<Option<SmtcThumbnail>>>,
    pub server_port: u16,
    pub sleep_timer: Arc<tokio::sync::Mutex<SleepTimer>>,
    pub diagnostics: Arc<RwLock<PresenceDiagnostics>>,
    pub hotkey_errors: Arc<RwLock<HashMap<String, String>>>,
    pub win_mgr: Arc<WindowManager>,
    pub reload_lyrics_notify: Arc<Notify>,
    pub refresh_artwork_notify: Arc<Notify>,
    pub shutdown_notify: Arc<Notify>,
    pub app_handle: Arc<std::sync::RwLock<Option<AppHandle>>>,
    pub tray: Arc<std::sync::RwLock<TrayHandles>>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        settings: SettingsManager,
        ipc_tx: mpsc::UnboundedSender<IpcCommand>,
        smtc_tx: std::sync::mpsc::Sender<SmtcCommand>,
        in_flight_flag: Arc<AtomicBool>,
        db: Arc<HistoryDb>,
        lyrics_mgr: Arc<LyricsManager>,
        artwork_fetcher: Arc<ArtworkFetcher>,
        win_mgr: Arc<WindowManager>,
        server_port: u16,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(128);
        Self {
            settings: Arc::new(RwLock::new(settings)),
            playback: Arc::new(RwLock::new(PlaybackStatePayload::default())),
            discord_status: Arc::new(RwLock::new(DiscordStatus::default())),
            events_tx,
            ipc_tx,
            smtc_tx,
            in_flight_flag,
            db,
            lyrics_mgr,
            artwork_fetcher,
            smtc_artwork: Arc::new(RwLock::new(None)),
            server_port,
            sleep_timer: Arc::new(tokio::sync::Mutex::new(SleepTimer::new())),
            diagnostics: Arc::new(RwLock::new(PresenceDiagnostics::default())),
            hotkey_errors: Arc::new(RwLock::new(HashMap::new())),
            win_mgr,
            reload_lyrics_notify: Arc::new(Notify::new()),
            refresh_artwork_notify: Arc::new(Notify::new()),
            shutdown_notify: Arc::new(Notify::new()),
            app_handle: Arc::new(std::sync::RwLock::new(None)),
            tray: Arc::new(std::sync::RwLock::new(TrayHandles::default())),
        }
    }

    pub fn set_app_handle(&self, handle: AppHandle) {
        if let Ok(mut slot) = self.app_handle.write() {
            *slot = Some(handle);
        }
    }

    pub fn app_handle(&self) -> Option<AppHandle> {
        self.app_handle.read().ok().and_then(|g| g.clone())
    }

    pub fn sync_tray_checks(&self, s: &AppSettings) {
        if let Ok(t) = self.tray.read() {
            if let Some(i) = &t.rpc {
                let _ = i.set_checked(s.discord.enabled);
            }
            if let Some(i) = &t.mini {
                let _ = i.set_checked(s.mini.enabled);
            }
            if let Some(i) = &t.mini_lock {
                let _ = i.set_checked(s.mini.locked);
            }
            if let Some(i) = &t.overlay {
                let _ = i.set_checked(s.overlay.enabled);
            }
            if let Some(i) = &t.overlay_lock {
                let _ = i.set_checked(s.overlay.locked);
            }
        }
    }

    pub fn is_autostart_enabled(&self) -> bool {
        let enabled = self
            .app_handle()
            .and_then(|h| h.autolaunch().is_enabled().ok())
            .unwrap_or(false);
        if let Ok(guard) = self.tray.read() {
            if let Some(item) = guard.autostart.as_ref() {
                let _ = item.set_checked(enabled);
            }
        }
        enabled
    }

    pub fn set_autostart_enabled(&self, enabled: bool) -> Result<bool, String> {
        let handle = self
            .app_handle()
            .ok_or_else(|| "App handle unavailable".to_string())?;
        let mgr = handle.autolaunch();
        if enabled {
            mgr.enable().map_err(|e| e.to_string())?;
        } else {
            mgr.disable().map_err(|e| e.to_string())?;
        }
        let actual = mgr.is_enabled().unwrap_or(enabled);
        if let Ok(guard) = self.tray.read() {
            if let Some(item) = guard.autostart.as_ref() {
                let _ = item.set_checked(actual);
            }
        }
        let _ = self.events_tx.send(ServerEvent::AutostartChanged(actual));
        crate::log::info(&format!(
            "Autostart {}",
            if actual { "enabled" } else { "disabled" }
        ));
        Ok(actual)
    }

    pub async fn diagnostics_payload(&self) -> DiagnosticsPayload {
        let d = self.diagnostics.read().await.clone();
        DiagnosticsPayload {
            rate_used: d.rate_used,
            rate_limit: d.rate_limit,
            next_slot_ms: d.next_slot_ms,
            dropped_lines: d.dropped_lines,
            in_flight: self
                .in_flight_flag
                .load(std::sync::atomic::Ordering::Relaxed),
            logs: crate::log::recent(60),
        }
    }

    pub async fn status_json(&self) -> Value {
        let playback = self.playback.read().await.clone();
        let discord = self.discord_status.read().await.clone();
        let (settings_snapshot, version) = {
            let mgr = self.settings.read().await;
            (mgr.settings.clone(), mgr.version)
        };
        let hotkey_errors = self.hotkey_errors.read().await.clone();
        json!({
            "playback": playback,
            "discord": discord,
            "config": {
                "discord": settings_snapshot.discord,
                "version": version,
            },
            "settings": settings_snapshot,
            "autostart": self.is_autostart_enabled(),
            "hotkeyErrors": hotkey_errors,
            "diagnostics": self.diagnostics_payload().await,
        })
    }

    pub async fn rpc_json(&self) -> Value {
        let playback = self.playback.read().await.clone();
        let (discord_cfg, version) = {
            let mgr = self.settings.read().await;
            (mgr.settings.discord.clone(), mgr.version)
        };
        let mut obj = serde_json::to_value(&playback).unwrap_or_else(|_| json!({}));
        if let Some(map) = obj.as_object_mut() {
            map.insert(
                "config".to_string(),
                json!({
                    "discord": discord_cfg,
                    "version": version,
                }),
            );
        }
        obj
    }

    pub async fn config_json(&self) -> Value {
        let mgr = self.settings.read().await;
        json!({
            "discord": mgr.settings.discord,
            "version": mgr.version,
        })
    }

    pub async fn apply_discord_patch(&self, patch: DiscordSettingsPatch) -> Value {
        self.apply_settings_patch(AppSettingsPatch {
            discord: Some(patch),
            ..Default::default()
        })
        .await
    }

    pub async fn apply_settings_patch(&self, patch: AppSettingsPatch) -> Value {
        let (effects, settings_snapshot, version) = {
            let mut mgr = self.settings.write().await;
            let eff = mgr.apply_patch(patch);
            (eff, mgr.settings.clone(), mgr.version)
        };

        if effects.client_id_changed {
            let _ = self
                .ipc_tx
                .send(IpcCommand::UpdateClientId(settings_snapshot.discord.client_id.clone()));
        }

        if let Some(app) = self.app_handle() {
            if effects.mini_changed {
                self.win_mgr.sync_mini(&app, self, &settings_snapshot.mini);
            }
            if effects.overlay_changed {
                self.win_mgr
                    .sync_overlay(&app, self, &settings_snapshot.overlay);
            }
            if effects.hotkeys_changed {
                let errs = crate::hotkeys::apply(
                    &app,
                    self,
                    settings_snapshot.hotkeys_enabled,
                    &settings_snapshot.hotkeys,
                );
                *self.hotkey_errors.write().await = errs;
            }
        }

        self.sync_tray_checks(&settings_snapshot);
        let hotkey_errors = self.hotkey_errors.read().await.clone();

        let _ = self.events_tx.send(ServerEvent::SettingsUpdate {
            settings: Box::new(settings_snapshot.clone()),
            version,
            hotkey_errors: hotkey_errors.clone(),
        });

        json!({
            "ok": true,
            "config": {
                "discord": settings_snapshot.discord,
            },
            "settings": settings_snapshot,
            "version": version,
            "hotkeyErrors": hotkey_errors,
        })
    }

    pub async fn toggle_mini(&self, enabled: bool) -> Value {
        self.apply_settings_patch(AppSettingsPatch {
            mini: Some(MiniSettingsPatch {
                enabled: Some(enabled),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
    }

    pub async fn set_mini_locked(&self, locked: bool) -> Value {
        self.apply_settings_patch(AppSettingsPatch {
            mini: Some(MiniSettingsPatch {
                locked: Some(locked),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
    }

    pub async fn toggle_overlay(&self, enabled: bool) -> Value {
        self.apply_settings_patch(AppSettingsPatch {
            overlay: Some(OverlaySettingsPatch {
                enabled: Some(enabled),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
    }

    pub async fn set_overlay_locked(&self, locked: bool) -> Value {
        self.apply_settings_patch(AppSettingsPatch {
            overlay: Some(OverlaySettingsPatch {
                locked: Some(locked),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
    }

    pub async fn nudge_overlay_size(&self, delta: i64) -> Value {
        let cur = self.settings.read().await.settings.overlay.font_size;
        self.apply_settings_patch(AppSettingsPatch {
            overlay: Some(OverlaySettingsPatch {
                font_size: Some((cur + delta).clamp(16, 72)),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
    }

    pub async fn set_offset(&self, scope: &str, song_key: &str, offset_ms: i64) -> Value {
        let (settings_snapshot, version) = {
            let mut mgr = self.settings.write().await;
            if scope == "track" && !song_key.trim().is_empty() {
                mgr.set_track_offset(song_key, offset_ms);
            } else if scope == "reset_track" && !song_key.trim().is_empty() {
                mgr.clear_track_offset(song_key);
            } else {
                mgr.apply_patch(AppSettingsPatch {
                    timing: Some(crate::settings::TimingSettingsPatch {
                        global_offset_ms: Some(offset_ms),
                    }),
                    ..Default::default()
                });
            }
            (mgr.settings.clone(), mgr.version)
        };
        let hotkey_errors = self.hotkey_errors.read().await.clone();
        let _ = self.events_tx.send(ServerEvent::SettingsUpdate {
            settings: Box::new(settings_snapshot.clone()),
            version,
            hotkey_errors: hotkey_errors.clone(),
        });
        json!({
            "ok": true,
            "settings": settings_snapshot,
            "version": version,
        })
    }

    pub async fn set_sleep_timer(&self, value: &str) -> Result<Value, String> {
        let song_key = self.playback.read().await.song_key.clone();
        let now = Instant::now();
        let status = {
            let mut st = self.sleep_timer.lock().await;
            st.set(value, now, &song_key)?;
            st.status(now)
        };
        Ok(json!({ "ok": true, "sleep": status }))
    }

    pub async fn set_discord_status(&self, status: DiscordStatus) {
        let changed = {
            let mut cur = self.discord_status.write().await;
            if *cur == status {
                false
            } else {
                *cur = status.clone();
                true
            }
        };
        if changed {
            let _ = self.events_tx.send(ServerEvent::DiscordStatus(status));
        }
    }

    pub async fn init_ws_json(&self) -> Value {
        let playback = self.playback.read().await.clone();
        let discord = self.discord_status.read().await.clone();
        let (settings_snapshot, version) = {
            let mgr = self.settings.read().await;
            (mgr.settings.clone(), mgr.version)
        };
        let hotkey_errors = self.hotkey_errors.read().await.clone();
        json!({
            "type": "INIT",
            "playback": playback,
            "discord": discord,
            "config": {
                "discord": settings_snapshot.discord,
                "version": version,
            },
            "settings": settings_snapshot,
            "hotkeyErrors": hotkey_errors,
            "autostart": self.is_autostart_enabled(),
        })
    }

    pub async fn config_discord(&self) -> DiscordSettings {
        self.settings.read().await.settings.discord.clone()
    }
}
