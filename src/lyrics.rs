use crate::sources::lrclib::LrcLibSource;
use crate::sources::netease::NetEaseSource;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

static LRC_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").expect("valid regex"));

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsLine {
    #[serde(rename = "time", alias = "startMs")]
    pub time_ms: i64,
    #[serde(alias = "words")]
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongLyrics {
    pub lines: Vec<LyricsLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub start_ms: i64,
    pub end_ms: i64,
    pub gap_ms: i64,
    pub key: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedSongLyrics {
    pub name: String,
    pub artist: String,
    pub source: String,
    pub lyrics: SongLyrics,
    pub saved_at: i64,
}

#[derive(Clone, Debug)]
pub struct FetchedLyrics {
    pub lyrics: SongLyrics,
    pub source: String,
}

pub fn parse_lrc(raw: &str) -> SongLyrics {
    let mut lines = Vec::new();

    for row in raw.lines() {
        let trimmed = row.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut stamps = Vec::new();
        for caps in LRC_TAG_RE.captures_iter(trimmed) {
            let mins: i64 = caps[1].parse().unwrap_or(0);
            let secs: i64 = caps[2].parse().unwrap_or(0);
            let frac = caps.get(3).map_or("0", |m| m.as_str());
            let mut ms_buf = frac.to_string();
            while ms_buf.len() < 3 {
                ms_buf.push('0');
            }
            let millis: i64 = ms_buf[..3].parse().unwrap_or(0);
            stamps.push((mins * 60 + secs) * 1000 + millis);
        }

        let text = LRC_TAG_RE.replace_all(trimmed, "").trim().to_string();
        if !stamps.is_empty() && !text.is_empty() {
            for time_ms in stamps {
                lines.push(LyricsLine {
                    time_ms,
                    text: text.clone(),
                });
            }
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    SongLyrics { lines }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayLyricState {
    pub current_idx: Option<usize>,
    pub next_idx: Option<usize>,
    pub current_line: String,
    pub next_line: String,
}

pub fn resolve_overlay_lines(lyrics: &SongLyrics, progress_ms: i64) -> OverlayLyricState {
    if lyrics.lines.is_empty() {
        return OverlayLyricState::default();
    }
    let pos_idx = lyrics
        .lines
        .partition_point(|l| l.time_ms <= progress_ms)
        .checked_sub(1);

    let next_from = |start: usize| {
        lyrics.lines[start..]
            .iter()
            .enumerate()
            .find_map(|(off, line)| {
                let text = line.text.trim();
                (!text.is_empty()).then(|| (start + off, text.to_string()))
            })
    };

    let Some(cur_idx) = pos_idx else {
        return match next_from(0) {
            Some((next_idx, next_line)) => OverlayLyricState {
                current_idx: None,
                next_idx: Some(next_idx),
                current_line: String::new(),
                next_line,
            },
            None => OverlayLyricState::default(),
        };
    };

    let cur_text = lyrics.lines[cur_idx].text.trim();
    let (next_idx, next_line) = match next_from(cur_idx + 1) {
        Some((idx, text)) => (Some(idx), text),
        None => (None, String::new()),
    };
    if cur_text.is_empty() {
        return OverlayLyricState {
            current_idx: None,
            next_idx,
            current_line: String::new(),
            next_line,
        };
    }

    OverlayLyricState {
        current_idx: Some(cur_idx),
        next_idx,
        current_line: cur_text.to_string(),
        next_line,
    }
}

pub fn find_active_line(lyrics: &SongLyrics, progress_ms: i64) -> Option<&LyricsLine> {
    if lyrics.lines.is_empty() {
        return None;
    }
    let idx = lyrics.lines.partition_point(|l| l.time_ms <= progress_ms);
    idx.checked_sub(1).map(|i| &lyrics.lines[i])
}

pub fn join_lines_with(parts: &[&str], sep: &str) -> String {
    let mut result = String::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            let ends_punct = result.ends_with(['.', '!', '?', ';', ',']);
            result.push_str(if sep == ", " && ends_punct { " " } else { sep });
        }
        result.push_str(part);
    }
    result
}

pub fn join_lines(parts: &[&str]) -> String {
    join_lines_with(parts, ", ")
}

pub fn export_lrc(lines: &[LyricsLine]) -> String {
    let mut out = String::new();
    for l in lines {
        let t = l.time_ms.max(0);
        let m = t / 60_000;
        let s = (t % 60_000) / 1000;
        let cs = (t % 1000) / 10;
        out.push_str(&format!("[{m:02}:{s:02}.{cs:02}]{}\n", l.text));
    }
    out
}

pub fn export_txt(lines: &[LyricsLine]) -> String {
    lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn instrumental_gaps(lines: &[LyricsLine], duration_ms: i64) -> Vec<Gap> {
    if lines.is_empty() || duration_ms <= 0 {
        return Vec::new();
    }

    let mut deltas: Vec<i64> = lines
        .windows(2)
        .map(|w| (w[1].time_ms - w[0].time_ms).max(0))
        .collect();
    if lines[0].time_ms > 0 {
        deltas.push(lines[0].time_ms);
    }
    deltas.push((duration_ms - lines[lines.len() - 1].time_ms).max(0));
    deltas.sort_unstable();

    let mid = deltas.len() / 2;
    let typical = if deltas.len() % 2 == 0 {
        (deltas[mid - 1] + deltas[mid]) as f64 / 2.0
    } else {
        deltas[mid] as f64
    };
    let min_gap = (typical * 2.0).max(8000.0) as i64;

    let mut found = Vec::new();

    let intro = lines[0].time_ms;
    if intro >= min_gap {
        found.push(Gap {
            start_ms: 0,
            end_ms: intro,
            gap_ms: intro,
            key: -2,
        });
    }

    for (i, pair) in lines.windows(2).enumerate() {
        let span = pair[1].time_ms - pair[0].time_ms;
        if span < min_gap {
            continue;
        }
        let est_end = pair[0].time_ms + (typical as i64).min(span - 1000);
        if pair[1].time_ms - est_end < 4000 {
            continue;
        }
        let start_ms = pair[0].time_ms + 3000;
        if start_ms < pair[1].time_ms {
            found.push(Gap {
                start_ms,
                end_ms: pair[1].time_ms,
                gap_ms: span,
                key: i as i64,
            });
        }
    }

    let tail_time = lines[lines.len() - 1].time_ms;
    let outro = duration_ms - tail_time;
    if outro >= min_gap {
        let start_ms = tail_time + (typical as i64).min(outro - 1000);
        if start_ms < duration_ms {
            found.push(Gap {
                start_ms,
                end_ms: duration_ms,
                gap_ms: outro,
                key: -3,
            });
        }
    }

    found.sort_by_key(|g| g.start_ms);
    found
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn resolve_cache_dir() -> PathBuf {
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let candidate = exe_dir.join("cache");
            if candidate.exists() {
                return candidate;
            }
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("cache")
}

pub struct LyricsManager {
    cache_dir: PathBuf,
    lrclib: LrcLibSource,
    netease: NetEaseSource,
}

impl LyricsManager {
    pub fn new(cache_dir: Option<PathBuf>) -> Self {
        let dir = cache_dir.unwrap_or_else(resolve_cache_dir);
        if !dir.exists() {
            let _ = fs::create_dir_all(&dir);
        }
        Self {
            cache_dir: dir,
            lrclib: LrcLibSource::new(),
            netease: NetEaseSource::new(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    fn cache_file_path(&self, name: &str, artist: &str) -> PathBuf {
        let key: String = format!("{name}_{artist}")
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.cache_dir.join(format!("{key}.json"))
    }

    pub async fn get_lyrics(
        &self,
        name: &str,
        artist: &str,
        duration_ms: i64,
    ) -> Option<FetchedLyrics> {
        if name.trim().is_empty() || artist.trim().is_empty() {
            return None;
        }

        let cache_file = self.cache_file_path(name, artist);
        if cache_file.exists() {
            if let Ok(raw) = fs::read_to_string(&cache_file) {
                if let Ok(cached) = serde_json::from_str::<CachedSongLyrics>(&raw) {
                    if !cached.lyrics.lines.is_empty() {
                        return Some(FetchedLyrics {
                            lyrics: cached.lyrics,
                            source: format!("Pamięć podręczna ({})", cached.source),
                        });
                    }
                }
            }
        }

        if let Some(lyrics) = self.lrclib.get_lyrics(name, artist, duration_ms).await {
            let source = "LrcLib".to_string();
            self.write_cache(&cache_file, name, artist, &source, &lyrics);
            return Some(FetchedLyrics { lyrics, source });
        }

        if let Some(lyrics) = self.netease.get_lyrics(name, artist).await {
            let source = "NetEase Music".to_string();
            self.write_cache(&cache_file, name, artist, &source, &lyrics);
            return Some(FetchedLyrics { lyrics, source });
        }

        None
    }

    fn write_cache(
        &self,
        path: &Path,
        name: &str,
        artist: &str,
        source: &str,
        lyrics: &SongLyrics,
    ) {
        if !self.cache_dir.exists() {
            let _ = fs::create_dir_all(&self.cache_dir);
        }
        let payload = CachedSongLyrics {
            name: name.to_string(),
            artist: artist.to_string(),
            source: source.to_string(),
            lyrics: lyrics.clone(),
            saved_at: now_epoch_ms(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&payload) {
            let _ = fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_handles_multiple_tags_and_fractions() {
        let raw = "[00:01.5]first\n[00:02.25][01:00.000] chorus \n[00:03.00]\nno tag here\n";
        let parsed = parse_lrc(raw);
        assert_eq!(
            parsed.lines,
            vec![
                LyricsLine {
                    time_ms: 1500,
                    text: "first".into()
                },
                LyricsLine {
                    time_ms: 2250,
                    text: "chorus".into()
                },
                LyricsLine {
                    time_ms: 60_000,
                    text: "chorus".into()
                },
            ]
        );
    }

    #[test]
    fn find_active_line_returns_latest_started_line() {
        let lyrics = parse_lrc("[00:01.00]a\n[00:05.00]b\n[00:10.00]c");
        assert_eq!(find_active_line(&lyrics, 500), None);
        assert_eq!(find_active_line(&lyrics, 1000).map(|l| l.text.as_str()), Some("a"));
        assert_eq!(find_active_line(&lyrics, 4999).map(|l| l.text.as_str()), Some("a"));
        assert_eq!(find_active_line(&lyrics, 5000).map(|l| l.text.as_str()), Some("b"));
        assert_eq!(find_active_line(&lyrics, 99_000).map(|l| l.text.as_str()), Some("c"));
    }

    #[test]
    fn join_lines_respects_punctuation() {
        assert_eq!(join_lines(&["one", "two"]), "one, two");
        assert_eq!(join_lines(&["one.", "two"]), "one. two");
        assert_eq!(join_lines(&["why?", "because"]), "why? because");
        assert_eq!(join_lines_with(&["one", "two", "three"], " · "), "one · two · three");
        assert_eq!(join_lines_with(&["one.", "two"], " / "), "one. / two");
    }

    #[test]
    fn exports_lrc_and_txt() {
        let lines = vec![
            LyricsLine {
                time_ms: 65_430,
                text: "Hello world".into(),
            },
            LyricsLine {
                time_ms: 70_000,
                text: "Next line".into(),
            },
        ];
        assert_eq!(export_lrc(&lines), "[01:05.43]Hello world\n[01:10.00]Next line\n");
        assert_eq!(export_txt(&lines), "Hello world\nNext line");
    }

    #[test]
    fn instrumental_gaps_detect_intro_mid_and_outro() {
        let mut lines: Vec<LyricsLine> = (0..4)
            .map(|i| LyricsLine {
                time_ms: 12_000 + i * 3_000,
                text: "w".into(),
            })
            .collect();
        lines.push(LyricsLine {
            time_ms: 41_000,
            text: "w".into(),
        });
        for i in 1..5 {
            lines.push(LyricsLine {
                time_ms: 41_000 + i * 3_000,
                text: "w".into(),
            });
        }
        let gaps = instrumental_gaps(&lines, 83_000);
        assert_eq!(gaps.len(), 3);
        assert_eq!(
            gaps[0],
            Gap {
                start_ms: 0,
                end_ms: 12_000,
                gap_ms: 12_000,
                key: -2
            }
        );
        assert_eq!(
            gaps[1],
            Gap {
                start_ms: 24_000,
                end_ms: 41_000,
                gap_ms: 20_000,
                key: 3
            }
        );
        assert_eq!(
            gaps[2],
            Gap {
                start_ms: 56_000,
                end_ms: 83_000,
                gap_ms: 30_000,
                key: -3
            }
        );
    }

    #[test]
    fn resolve_overlay_lines_keeps_next_distinct_and_skips_blanks() {
        let sheet = SongLyrics {
            lines: vec![
                LyricsLine { time_ms: 1000, text: "First".into() },
                LyricsLine { time_ms: 2000, text: "   ".into() },
                LyricsLine { time_ms: 3000, text: "Second".into() },
                LyricsLine { time_ms: 4000, text: "Third".into() },
            ],
        };

        let intro = resolve_overlay_lines(&sheet, 500);
        assert_eq!(intro.current_idx, None);
        assert_eq!(intro.next_idx, Some(0));
        assert_eq!(intro.next_line, "First");

        let at_first = resolve_overlay_lines(&sheet, 1500);
        assert_eq!(at_first.current_idx, Some(0));
        assert_eq!(at_first.current_line, "First");
        assert_eq!(at_first.next_idx, Some(2));
        assert_eq!(at_first.next_line, "Second");

        let at_blank = resolve_overlay_lines(&sheet, 2200);
        assert_eq!(at_blank.current_idx, None);
        assert_eq!(at_blank.next_idx, Some(2));
        assert_eq!(at_blank.next_line, "Second");

        let at_second = resolve_overlay_lines(&sheet, 3500);
        assert_eq!(at_second.current_idx, Some(2));
        assert_eq!(at_second.next_idx, Some(3));
        assert_eq!(at_second.next_line, "Third");

        let outro = resolve_overlay_lines(&sheet, 9000);
        assert_eq!(outro.current_idx, Some(3));
        assert_eq!(outro.next_idx, None);
        assert!(outro.next_line.is_empty());
    }

    #[test]
    fn legacy_cache_json_deserializes() {
        let legacy = r#"{
  "name": "Test",
  "artist": "Artist",
  "source": "LrcLib",
  "lyrics": {
    "lines": [
      { "time": 1200, "text": "hello" }
    ]
  },
  "savedAt": 1700000000000
}"#;
        let cached: CachedSongLyrics = serde_json::from_str(legacy).unwrap();
        assert_eq!(cached.source, "LrcLib");
        assert_eq!(cached.lyrics.lines[0].time_ms, 1200);
        assert_eq!(cached.lyrics.lines[0].text, "hello");
    }
}
