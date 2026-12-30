use chrono::Local;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

const MAX_LOG_LINES: usize = 150;

static LOG_RING: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();

fn ring() -> &'static Mutex<VecDeque<String>> {
    LOG_RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)))
}

pub fn info(msg: &str) {
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("[{ts}] {msg}");
    eprintln!("{line}");
    if let Ok(mut buf) = ring().lock() {
        if buf.len() >= MAX_LOG_LINES {
            buf.pop_front();
        }
        buf.push_back(line);
    }
}

pub fn recent(limit: usize) -> Vec<String> {
    if let Ok(buf) = ring().lock() {
        let skip = buf.len().saturating_sub(limit);
        buf.iter().skip(skip).cloned().collect()
    } else {
        Vec::new()
    }
}
