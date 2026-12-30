use serde::Serialize;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SleepMode {
    Off,
    At(Instant),
    EndOfSong(String),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepStatus {
    pub active: bool,
    pub label: String,
    pub value: String,
    pub remaining_secs: Option<u64>,
}

pub struct SleepTimer {
    mode: SleepMode,
}

impl Default for SleepTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl SleepTimer {
    pub fn new() -> Self {
        Self {
            mode: SleepMode::Off,
        }
    }

    pub fn set(&mut self, value: &str, now: Instant, current_song_key: &str) -> Result<(), String> {
        let v = value.trim().to_ascii_lowercase();
        if v.is_empty() || v == "off" || v == "0" {
            self.mode = SleepMode::Off;
            return Ok(());
        }
        if v == "end" || v == "song" || v == "end_of_song" {
            self.mode = SleepMode::EndOfSong(current_song_key.to_string());
            return Ok(());
        }
        let mins: f64 = v
            .parse()
            .map_err(|_| format!("Nieprawidłowa wartość sleep timera: '{value}'"))?;
        if !mins.is_finite() || mins <= 0.0 || mins > 1440.0 {
            return Err("Podaj liczbę minut od 1 do 1440".to_string());
        }
        let secs = (mins * 60.0).round().max(1.0) as u64;
        self.mode = SleepMode::At(now + Duration::from_secs(secs));
        Ok(())
    }

    pub fn tick(&mut self, now: Instant, song_key: &str, playing: bool) -> bool {
        match &self.mode {
            SleepMode::Off => false,
            SleepMode::At(deadline) => {
                if now >= *deadline {
                    self.mode = SleepMode::Off;
                    true
                } else {
                    false
                }
            }
            SleepMode::EndOfSong(started_key) => {
                if !started_key.is_empty() && !song_key.is_empty() && song_key != started_key {
                    self.mode = SleepMode::Off;
                    playing
                } else if started_key.is_empty() && !song_key.is_empty() {
                    self.mode = SleepMode::EndOfSong(song_key.to_string());
                    false
                } else {
                    false
                }
            }
        }
    }

    pub fn status(&self, now: Instant) -> SleepStatus {
        match &self.mode {
            SleepMode::Off => SleepStatus {
                active: false,
                label: String::new(),
                value: "off".to_string(),
                remaining_secs: None,
            },
            SleepMode::EndOfSong(_) => SleepStatus {
                active: true,
                label: "Koniec utworu".to_string(),
                value: "end".to_string(),
                remaining_secs: None,
            },
            SleepMode::At(deadline) => {
                let rem = deadline.saturating_duration_since(now).as_secs();
                let mins = rem / 60;
                let secs = rem % 60;
                let label = if mins >= 60 {
                    format!("{}h {}m", mins / 60, mins % 60)
                } else {
                    format!("{mins:02}:{secs:02}")
                };
                SleepStatus {
                    active: true,
                    label,
                    value: format!("{}", rem.div_ceil(60).max(1)),
                    remaining_secs: Some(rem),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_fires_once_at_deadline() {
        let t0 = Instant::now();
        let mut st = SleepTimer::new();
        st.set("1", t0, "a").unwrap();
        assert!(!st.tick(t0 + Duration::from_secs(59), "a", true));
        assert!(st.status(t0 + Duration::from_secs(30)).active);
        assert!(st.tick(t0 + Duration::from_secs(60), "a", true));
        assert!(!st.tick(t0 + Duration::from_secs(61), "a", true));
        assert!(!st.status(t0 + Duration::from_secs(61)).active);
    }

    #[test]
    fn end_of_song_fires_on_track_change() {
        let t0 = Instant::now();
        let mut st = SleepTimer::new();
        st.set("end", t0, "song_1").unwrap();
        assert!(!st.tick(t0 + Duration::from_secs(10), "song_1", true));
        assert_eq!(st.status(t0).label, "Koniec utworu");
        assert!(st.tick(t0 + Duration::from_secs(20), "song_2", true));
        assert!(!st.status(t0 + Duration::from_secs(20)).active);
    }

    #[test]
    fn rejects_invalid_minutes() {
        let t0 = Instant::now();
        let mut st = SleepTimer::new();
        assert!(st.set("abc", t0, "").is_err());
        assert!(st.set("-5", t0, "").is_err());
        assert!(st.set("9999", t0, "").is_err());
        st.set("off", t0, "").unwrap();
        assert!(!st.status(t0).active);
    }
}
