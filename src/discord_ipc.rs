use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;
pub const OP_CLOSE: u32 = 2;
pub const OP_PING: u32 = 3;
pub const OP_PONG: u32 = 4;

pub const PIPE_TIMEOUT: Duration = Duration::from_secs(5);
pub const ACK_TIMEOUT: Duration = Duration::from_secs(15);
pub const RETRY_FIRST: Duration = Duration::from_millis(250);
pub const RETRY_CAP_MISSING: Duration = Duration::from_secs(2);
pub const RETRY_CAP_OTHER: Duration = Duration::from_secs(5);
pub const RETRY_STABLE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscordUser {
    pub id: String,
    pub username: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscordStatus {
    pub connected: bool,
    pub ready: bool,
    pub user: Option<DiscordUser>,
}

#[derive(Clone, Debug)]
pub enum IpcCommand {
    SetActivity(Value),
    ClearActivity,
    UpdateClientId(String),
    Shutdown,
}

pub fn parse_ack_nonce(msg: &Value) -> Option<u64> {
    msg.get("nonce")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
}

pub fn encode_frame(opcode: u32, body: &Value) -> Vec<u8> {
    let payload = serde_json::to_vec(body).unwrap_or_default();
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

pub async fn read_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> std::io::Result<(u32, Value)> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header).await?;
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    let mut buf = vec![0u8; length];
    reader.read_exact(&mut buf).await?;
    let body = serde_json::from_slice(&buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok((opcode, body))
}

pub fn retry_backoff(first: Duration, cap: Duration, attempt: u32) -> Duration {
    first.saturating_mul(1u32 << attempt.min(16)).min(cap)
}

#[cfg(windows)]
async fn open_discord_pipe() -> Option<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    (0..10).find_map(|i| ClientOptions::new().open(format!(r"\\.\pipe\discord-ipc-{i}")).ok())
}

async fn timed<T>(
    limit: Duration,
    what: &str,
    fut: impl std::future::Future<Output = std::io::Result<T>>,
) -> std::io::Result<T> {
    tokio::time::timeout(limit, fut)
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, format!("{what} timed out")))?
}

#[cfg(windows)]
pub async fn run_ipc(
    initial_client_id: String,
    mut rx: mpsc::UnboundedReceiver<IpcCommand>,
    in_flight_flag: Arc<AtomicBool>,
    on_status: impl Fn(DiscordStatus) + Send + Sync + 'static,
) {
    use std::time::Instant;

    let mut client_id = initial_client_id.trim().to_string();
    let mut attempt: u32 = 0;
    let mut nonce_counter: u64 = 0;

    loop {
        in_flight_flag.store(false, Ordering::Relaxed);

        while client_id.is_empty() {
            on_status(DiscordStatus::default());
            match rx.recv().await {
                Some(IpcCommand::UpdateClientId(new_id)) => {
                    client_id = new_id.trim().to_string();
                    attempt = 0;
                }
                Some(IpcCommand::Shutdown) | None => return,
                Some(IpcCommand::SetActivity(_)) | Some(IpcCommand::ClearActivity) => {}
            }
        }

        let Some(pipe) = open_discord_pipe().await else {
            on_status(DiscordStatus::default());
            let wait = retry_backoff(RETRY_FIRST, RETRY_CAP_MISSING, attempt);
            attempt = attempt.saturating_add(1);
            let sleep = tokio::time::sleep(wait);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    _ = &mut sleep => break,
                    cmd = rx.recv() => match cmd {
                        Some(IpcCommand::UpdateClientId(new_id)) => {
                            client_id = new_id.trim().to_string();
                            attempt = 0;
                            break;
                        }
                        Some(IpcCommand::Shutdown) | None => return,
                        _ => {}
                    }
                }
            }
            continue;
        };

        let (mut rd, mut wr) = tokio::io::split(pipe);
        on_status(DiscordStatus {
            connected: true,
            ready: false,
            user: None,
        });

        let handshake = encode_frame(OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id }));
        let ready_res = async {
            timed(PIPE_TIMEOUT, "handshake write", wr.write_all(&handshake)).await?;
            timed(PIPE_TIMEOUT, "handshake read", read_frame(&mut rd)).await
        }
        .await;

        let Ok((OP_FRAME, body)) = ready_res else {
            if let Err(e) = ready_res {
                crate::log::info(&format!("IPC handshake failed: {e}"));
            }
            on_status(DiscordStatus::default());
            let wait = retry_backoff(RETRY_FIRST, RETRY_CAP_OTHER, attempt);
            attempt = attempt.saturating_add(1);
            tokio::time::sleep(wait).await;
            continue;
        };

        if body.get("evt").and_then(Value::as_str) != Some("READY") {
            crate::log::info(&format!("IPC handshake rejected: {body}"));
            on_status(DiscordStatus::default());
            let wait = retry_backoff(RETRY_FIRST, RETRY_CAP_OTHER, attempt);
            attempt = attempt.saturating_add(1);
            tokio::time::sleep(wait).await;
            continue;
        }

        let user = body.get("data").and_then(|d| d.get("user")).map(|u| DiscordUser {
            id: u.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            username: u
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("Discord")
                .to_string(),
        });

        crate::log::info(&format!(
            "IPC READY as {}",
            user.as_ref().map_or("?", |u| u.username.as_str())
        ));
        on_status(DiscordStatus {
            connected: true,
            ready: true,
            user,
        });

        let up_since = Instant::now();
        let (ack_tx, mut ack_rx) = tokio::sync::watch::channel(0u64);
        let (ping_tx, mut ping_rx) = mpsc::unbounded_channel::<Value>();
        let mut reader = tokio::spawn(async move {
            while let Ok((op, msg)) = read_frame(&mut rd).await {
                match op {
                    OP_FRAME => {
                        if msg.get("evt").and_then(Value::as_str) == Some("ERROR") {
                            crate::log::info(&format!("IPC ERROR: {msg}"));
                        }
                        if let Some(n) = parse_ack_nonce(&msg) {
                            ack_tx.send_modify(|cur| *cur = (*cur).max(n));
                        }
                    }
                    OP_PING => {
                        let _ = ping_tx.send(msg);
                    }
                    OP_CLOSE => break,
                    _ => {}
                }
            }
        });

        let mut reader_done = false;
        let mut pending: Option<IpcCommand> = None;
        let mut in_flight: Option<(u64, tokio::time::Instant)> = None;
        let mut shutdown_requested = false;
        let mut restart_immediately = false;

        loop {
            if let Some((n, sent_at)) = in_flight {
                if *ack_rx.borrow_and_update() >= n {
                    let rtt_ms = sent_at.elapsed().as_millis();
                    crate::log::info(&format!("IPC ACK nonce={n} rtt={rtt_ms}ms"));
                    in_flight = None;
                    in_flight_flag.store(false, Ordering::Relaxed);
                }
            }

            if in_flight.is_none() {
                if let Some(cmd) = pending.take() {
                    nonce_counter = nonce_counter.saturating_add(1);
                    let n = nonce_counter;
                    let nonce_str = n.to_string();
                    let (label, payload) = match cmd {
                        IpcCommand::SetActivity(act) => {
                            let state = act.get("state").and_then(Value::as_str).unwrap_or("");
                            let lt = act
                                .get("assets")
                                .and_then(|a| a.get("large_text"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let label = if lt.is_empty() {
                                format!("SET_ACTIVITY state=\"{state}\"")
                            } else {
                                format!("SET_ACTIVITY state=\"{state}\" large_text=\"{lt}\"")
                            };
                            (
                                label,
                                json!({
                                    "cmd": "SET_ACTIVITY",
                                    "args": { "pid": std::process::id(), "activity": act },
                                    "nonce": nonce_str
                                }),
                            )
                        }
                        IpcCommand::ClearActivity => (
                            "CLEAR_ACTIVITY".to_string(),
                            json!({
                                "cmd": "SET_ACTIVITY",
                                "args": { "pid": std::process::id() },
                                "nonce": nonce_str
                            }),
                        ),
                        IpcCommand::UpdateClientId(new_id) => {
                            client_id = new_id.trim().to_string();
                            attempt = 0;
                            restart_immediately = true;
                            break;
                        }
                        IpcCommand::Shutdown => {
                            shutdown_requested = true;
                            break;
                        }
                    };

                    crate::log::info(&format!("IPC TX {label} nonce={n}"));
                    let bytes = encode_frame(OP_FRAME, &payload);
                    if let Err(e) = timed(PIPE_TIMEOUT, "IPC write", wr.write_all(&bytes)).await {
                        crate::log::info(&format!("IPC write error: {e}"));
                        break;
                    }
                    in_flight = Some((n, tokio::time::Instant::now()));
                    in_flight_flag.store(true, Ordering::Relaxed);
                }
            }

            let ack_deadline = in_flight
                .as_ref()
                .map_or_else(tokio::time::Instant::now, |(_, at)| *at + ACK_TIMEOUT);

            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(IpcCommand::UpdateClientId(new_id)) => {
                        client_id = new_id.trim().to_string();
                        attempt = 0;
                        restart_immediately = true;
                        break;
                    }
                    Some(IpcCommand::Shutdown) => {
                        nonce_counter = nonce_counter.saturating_add(1);
                        let clear_msg = json!({
                            "cmd": "SET_ACTIVITY",
                            "args": { "pid": std::process::id() },
                            "nonce": nonce_counter.to_string()
                        });
                        crate::log::info("IPC TX CLEAR_ACTIVITY (shutdown)");
                        let _ = timed(Duration::from_millis(500), "shutdown clear", wr.write_all(&encode_frame(OP_FRAME, &clear_msg))).await;
                        shutdown_requested = true;
                        break;
                    }
                    Some(c) => {
                        pending = Some(c);
                        while let Ok(next) = rx.try_recv() {
                            match next {
                                IpcCommand::UpdateClientId(new_id) => {
                                    client_id = new_id.trim().to_string();
                                    attempt = 0;
                                    restart_immediately = true;
                                    pending = None;
                                    break;
                                }
                                IpcCommand::Shutdown => {
                                    shutdown_requested = true;
                                    pending = None;
                                    break;
                                }
                                other => pending = Some(other),
                            }
                        }
                        if restart_immediately || shutdown_requested {
                            break;
                        }
                    }
                    None => {
                        shutdown_requested = true;
                        break;
                    }
                },
                Some(ping_body) = ping_rx.recv() => {
                    let _ = timed(PIPE_TIMEOUT, "pong write", wr.write_all(&encode_frame(OP_PONG, &ping_body))).await;
                }
                res = ack_rx.changed(), if in_flight.is_some() => {
                    if res.is_err() {
                        break;
                    }
                }
                _ = tokio::time::sleep_until(ack_deadline), if in_flight.is_some() => {
                    crate::log::info(&format!(
                        "IPC ACK timeout after {}s — reconnecting",
                        ACK_TIMEOUT.as_secs()
                    ));
                    break;
                }
                _ = &mut reader => {
                    reader_done = true;
                    break;
                }
            }
        }

        if !reader_done {
            reader.abort();
            let _ = reader.await;
        }
        drop(wr);
        in_flight_flag.store(false, Ordering::Relaxed);
        on_status(DiscordStatus::default());

        if shutdown_requested {
            return;
        }
        if restart_immediately {
            continue;
        }

        if up_since.elapsed() >= RETRY_STABLE {
            attempt = 0;
        }
        let wait = retry_backoff(RETRY_FIRST, RETRY_CAP_OTHER, attempt);
        attempt = attempt.saturating_add(1);
        tokio::time::sleep(wait).await;
    }
}

#[cfg(not(windows))]
pub async fn run_ipc(
    _initial_client_id: String,
    mut rx: mpsc::UnboundedReceiver<IpcCommand>,
    _in_flight_flag: Arc<AtomicBool>,
    on_status: impl Fn(DiscordStatus) + Send + Sync + 'static,
) {
    on_status(DiscordStatus::default());
    while let Some(cmd) = rx.recv().await {
        if matches!(cmd, IpcCommand::Shutdown) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[tokio::test]
    async fn binary_frame_round_trips() {
        let payload = json!({ "cmd": "PING", "v": 1 });
        let bytes = encode_frame(OP_FRAME, &payload);
        assert_eq!(&bytes[..4], &OP_FRAME.to_le_bytes());
        let mut cursor = Cursor::new(bytes);
        let (op, body) = read_frame(&mut cursor).await.unwrap();
        assert_eq!(op, OP_FRAME);
        assert_eq!(body, payload);
    }

    #[test]
    fn backoff_doubles_and_caps() {
        let d = |n| retry_backoff(Duration::from_millis(250), Duration::from_secs(2), n).as_millis();
        assert_eq!((0..6).map(d).collect::<Vec<_>>(), vec![250, 500, 1000, 2000, 2000, 2000]);
        assert_eq!(d(100_000), 2000);
    }

    #[test]
    fn monotonic_ack_nonce_ignores_unrelated_frames() {
        assert_eq!(parse_ack_nonce(&json!({"cmd": "SET_ACTIVITY", "nonce": "7"})), Some(7));
        assert_eq!(parse_ack_nonce(&json!({"evt": "READY"})), None);
        assert_eq!(parse_ack_nonce(&json!({"nonce": "not-a-number"})), None);

        let (tx, mut rx) = tokio::sync::watch::channel(0u64);
        tx.send_modify(|cur| *cur = (*cur).max(5));
        tx.send_modify(|cur| *cur = (*cur).max(3));
        assert_eq!(*rx.borrow_and_update(), 5);
    }
}
