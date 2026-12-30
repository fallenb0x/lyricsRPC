use crate::lyrics::{export_lrc, export_txt, parse_lrc};
use crate::settings::{AppSettingsPatch, DiscordSettingsPatch};
use crate::smtc::SmtcCommand;
use crate::sources::lrclib::LrcLibSource;
use crate::state::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const INDEX_HTML: &str = include_str!("../ui/index.html");
const STYLE_CSS: &str = include_str!("../ui/style.css");
const APP_JS: &str = include_str!("../ui/app.js");
const LYRICS_SHEET_JS: &str = include_str!("../ui/lyrics_sheet.js");
const MINI_HTML: &str = include_str!("../ui/mini.html");
const MINI_CSS: &str = include_str!("../ui/mini.css");
const MINI_JS: &str = include_str!("../ui/mini.js");
const OVERLAY_HTML: &str = include_str!("../ui/overlay.html");
const OVERLAY_CSS: &str = include_str!("../ui/overlay.css");
const OVERLAY_JS: &str = include_str!("../ui/overlay.js");
const LOGO_PNG: &[u8] = include_bytes!("../ui/logo.png");
const LOGO_ICO: &[u8] = include_bytes!("../ui/logo.ico");

#[derive(Debug, Deserialize)]
struct ConfigUpdateBody {
    discord: Option<DiscordSettingsPatch>,
}

#[derive(Debug, Deserialize)]
struct AutostartBody {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct ControlBody {
    action: String,
}

#[derive(Debug, Deserialize)]
struct SeekBody {
    position_ms: i64,
}

#[derive(Debug, Deserialize)]
struct OffsetBody {
    scope: String,
    #[serde(default)]
    song_key: String,
    offset_ms: i64,
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    q: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct ExportQuery {
    id: Option<i64>,
    format: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PinBody {
    song_key: String,
    title: String,
    artist: String,
    synced_lyrics: String,
    #[serde(default)]
    source: String,
}

#[derive(Debug, Deserialize)]
struct UnpinBody {
    song_key: String,
}

#[derive(Debug, Deserialize)]
struct SleepBody {
    value: String,
}

#[derive(Debug, Deserialize)]
struct ToggleBody {
    enabled: bool,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(|| async { html(INDEX_HTML) }))
        .route("/style.css", get(|| async { css(STYLE_CSS) }))
        .route("/app.js", get(|| async { js(APP_JS) }))
        .route("/lyrics_sheet.js", get(|| async { js(LYRICS_SHEET_JS) }))
        .route("/mini.html", get(|| async { html(MINI_HTML) }))
        .route("/mini.css", get(|| async { css(MINI_CSS) }))
        .route("/mini.js", get(|| async { js(MINI_JS) }))
        .route("/overlay.html", get(|| async { html(OVERLAY_HTML) }))
        .route("/overlay.css", get(|| async { css(OVERLAY_CSS) }))
        .route("/overlay.js", get(|| async { js(OVERLAY_JS) }))
        .route("/logo.png", get(|| async { ([(header::CONTENT_TYPE, "image/png")], LOGO_PNG) }))
        .route("/logo.ico", get(|| async { ([(header::CONTENT_TYPE, "image/x-icon")], LOGO_ICO) }))
        .route("/rpc", get(get_rpc))
        .route("/api/status", get(get_status))
        .route("/api/config", get(get_config).post(post_config))
        .route("/api/settings", post(post_settings))
        .route("/api/autostart", get(get_autostart).post(post_autostart))
        .route("/api/control", post(post_control))
        .route("/api/seek", post(post_seek))
        .route("/api/offset", post(post_offset))
        .route("/api/lrclib/search", get(get_lrclib_search))
        .route("/api/pin", post(post_pin))
        .route("/api/unpin", post(post_unpin))
        .route("/api/history", get(get_history))
        .route("/api/stats", get(get_stats))
        .route("/api/export", get(get_export))
        .route("/api/sleep", post(post_sleep))
        .route("/api/diagnostics", get(get_diagnostics))
        .route("/api/artwork", get(get_artwork))
        .route("/api/artwork/refresh", post(post_artwork_refresh))
        .route("/api/artwork/clear-cache", post(post_artwork_clear_cache))
        .route("/api/mini", post(post_mini))
        .route("/api/overlay", post(post_overlay))
        .route("/ws", get(ws_handler))
        .with_state(state)
}

fn html(body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], body).into_response()
}
fn css(body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], body).into_response()
}
fn js(body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8")], body).into_response()
}

async fn get_rpc(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(state.rpc_json().await)
}

async fn get_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(state.status_json().await)
}

async fn get_config(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(state.config_json().await)
}

async fn post_config(
    State(state): State<AppState>,
    Json(body): Json<ConfigUpdateBody>,
) -> Response {
    if let Some(patch) = body.discord {
        (StatusCode::OK, Json(state.apply_discord_patch(patch).await)).into_response()
    } else {
        (
            StatusCode::OK,
            Json(json!({ "ok": true, "config": state.config_json().await })),
        )
            .into_response()
    }
}

async fn post_settings(
    State(state): State<AppState>,
    Json(patch): Json<AppSettingsPatch>,
) -> Json<serde_json::Value> {
    Json(state.apply_settings_patch(patch).await)
}

async fn get_autostart(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({ "enabled": state.is_autostart_enabled() }))
}

async fn post_autostart(
    State(state): State<AppState>,
    Json(body): Json<AutostartBody>,
) -> Response {
    match state.set_autostart_enabled(body.enabled) {
        Ok(actual) => (StatusCode::OK, Json(json!({ "ok": true, "enabled": actual }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

async fn post_control(State(state): State<AppState>, Json(body): Json<ControlBody>) -> Response {
    let cmd = match body.action.as_str() {
        "play" => Some(SmtcCommand::Play),
        "pause" => Some(SmtcCommand::Pause),
        "toggle" => Some(SmtcCommand::Toggle),
        "next" => Some(SmtcCommand::Next),
        "prev" | "previous" => Some(SmtcCommand::Previous),
        _ => None,
    };
    if let Some(c) = cmd {
        let _ = state.smtc_tx.send(c);
        (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
    } else {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Unknown action" })),
        )
            .into_response()
    }
}

async fn post_seek(State(state): State<AppState>, Json(body): Json<SeekBody>) -> Json<serde_json::Value> {
    let _ = state.smtc_tx.send(SmtcCommand::Seek(body.position_ms.max(0)));
    Json(json!({ "ok": true }))
}

async fn post_offset(State(state): State<AppState>, Json(body): Json<OffsetBody>) -> Json<serde_json::Value> {
    Json(state.set_offset(&body.scope, &body.song_key, body.offset_ms).await)
}

async fn get_lrclib_search(Query(q): Query<SearchQuery>) -> Response {
    let query = q.q.unwrap_or_default();
    let src = LrcLibSource::new();
    match src.search_candidates(&query).await {
        Ok(hits) => (StatusCode::OK, Json(json!({ "hits": hits }))).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "hits": [], "error": e })),
        )
            .into_response(),
    }
}

async fn post_pin(State(state): State<AppState>, Json(body): Json<PinBody>) -> Response {
    let lyrics = parse_lrc(&body.synced_lyrics);
    if lyrics.lines.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Brak zsynchronizowanych wersów LRC" })),
        )
            .into_response();
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let src = if body.source.trim().is_empty() {
        "LrcLib (przypięty)".to_string()
    } else {
        body.source
    };
    match state
        .db
        .pin_lyrics(&body.song_key, &body.title, &body.artist, &src, &lyrics, now_ms)
    {
        Ok(()) => {
            state.reload_lyrics_notify.notify_waiters();
            (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

async fn post_unpin(State(state): State<AppState>, Json(body): Json<UnpinBody>) -> Response {
    match state.db.unpin_lyrics(&body.song_key) {
        Ok(()) => {
            state.reload_lyrics_notify.notify_waiters();
            (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

async fn get_history(State(state): State<AppState>, Query(q): Query<SearchQuery>) -> Response {
    match state
        .db
        .search_history(q.q.as_deref().unwrap_or(""), q.limit.unwrap_or(100))
    {
        Ok(items) => (StatusCode::OK, Json(json!({ "items": items }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn get_stats(State(state): State<AppState>) -> Response {
    match state.db.stats() {
        Ok(stats) => (StatusCode::OK, Json(json!(stats))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn get_export(State(state): State<AppState>, Query(q): Query<ExportQuery>) -> Response {
    let fmt = q.format.as_deref().unwrap_or("lrc");
    let data = if let Some(id) = q.id {
        state.db.get_play_lyrics(id).ok().flatten()
    } else {
        let p = state.playback.read().await;
        if p.lines.is_empty() {
            None
        } else {
            Some((
                p.song_name.clone(),
                p.song_author.clone(),
                crate::lyrics::SongLyrics {
                    lines: p.lines.clone(),
                },
            ))
        }
    };
    let Some((title, artist, ly)) = data else {
        return (StatusCode::NOT_FOUND, "Brak tekstu do eksportu").into_response();
    };
    let safe = format!("{artist} - {title}")
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' })
        .collect::<String>();
    let (content, ext) = if fmt == "txt" {
        (export_txt(&ly.lines), "txt")
    } else {
        (export_lrc(&ly.lines), "lrc")
    };
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{safe}.{ext}\""),
            ),
        ],
        content,
    )
        .into_response()
}

async fn post_sleep(State(state): State<AppState>, Json(body): Json<SleepBody>) -> Response {
    match state.set_sleep_timer(&body.value).await {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

async fn get_diagnostics(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!(state.diagnostics_payload().await))
}

async fn get_artwork(State(state): State<AppState>) -> Response {
    let thumb = state.smtc_artwork.read().await.clone();
    let Some(t) = thumb else {
        return (StatusCode::NOT_FOUND, "No SMTC artwork").into_response();
    };
    (
        [
            (header::CONTENT_TYPE, t.mime),
            (header::ETAG, format!("\"{}\"", t.etag)),
            (
                header::CACHE_CONTROL,
                "no-cache, no-store, must-revalidate".to_string(),
            ),
        ],
        (*t.bytes).clone(),
    )
        .into_response()
}

async fn post_artwork_refresh(State(state): State<AppState>) -> Json<serde_json::Value> {
    let p = state.playback.read().await.clone();
    if !p.song_name.is_empty() && !p.song_author.is_empty() {
        state
            .artwork_fetcher
            .invalidate(&p.song_name, &p.song_author, &p.album_title, p.duration_ms)
            .await;
    }
    state.refresh_artwork_notify.notify_waiters();
    Json(json!({ "ok": true }))
}

async fn post_artwork_clear_cache(State(state): State<AppState>) -> Json<serde_json::Value> {
    state.artwork_fetcher.clear_cache().await;
    state.refresh_artwork_notify.notify_waiters();
    Json(json!({ "ok": true }))
}

async fn post_mini(State(state): State<AppState>, Json(body): Json<ToggleBody>) -> Json<serde_json::Value> {
    Json(state.toggle_mini(body.enabled).await)
}

async fn post_overlay(State(state): State<AppState>, Json(body): Json<ToggleBody>) -> Json<serde_json::Value> {
    Json(state.toggle_overlay(body.enabled).await)
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.events_tx.subscribe();

    let init_msg = state.init_ws_json().await.to_string();
    if sender.send(Message::Text(init_msg)).await.is_err() {
        return;
    }

    let mut status_tick = tokio::time::interval(Duration::from_secs(1));

    loop {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    Ok(event) => {
                        let text = event.to_ws_json().to_string();
                        if sender.send(Message::Text(text)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = status_tick.tick() => {
                let discord = state.discord_status.read().await.clone();
                let text = json!({
                    "type": "STATUS_UPDATE",
                    "discord": discord,
                }).to_string();
                if sender.send(Message::Text(text)).await.is_err() {
                    break;
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(parsed) = serde_json::from_str::<ConfigUpdateBody>(&text) {
                            if let Some(patch) = parsed.discord {
                                state.apply_discord_patch(patch).await;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

pub async fn run_server(state: AppState, port: u16) {
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            crate::log::info(&format!("Local HTTP/WS server running at http://localhost:{port}"));
            if let Err(e) = axum::serve(listener, router(state)).await {
                crate::log::info(&format!("HTTP server stopped with error: {e}"));
            }
        }
        Err(e) => {
            crate::log::info(&format!(
                "Could not bind HTTP/WS server on port {port}: {e} — continuing with Tauri window"
            ));
        }
    }
}
