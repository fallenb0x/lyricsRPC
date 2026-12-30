use crate::lyrics::{parse_lrc, LyricsLine, SongLyrics};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use std::time::Duration;

const BASE_URL: &str = "https://lrclib.net/api";
const USER_AGENT: &str = "LyricsRPC/2.0.0 (https://github.com/fallenb0x/lyricsRPC)";

static BRACKET_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[\(\[][^\)\]]*(feat|ft|remaster|official|version|explicit|deluxe|mix|audio|video|edit)[^\)\]]*[\)\]]")
        .expect("valid regex")
});
static DASH_SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*-\s*(remastered|remaster|live|radio edit|deluxe|bonus track).*")
        .expect("valid regex")
});
static FEAT_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*(feat\.|ft\.).*").expect("valid regex"));

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    id: Option<i64>,
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LrcLibSearchHit {
    pub id: i64,
    pub track_name: String,
    pub artist_name: String,
    pub album_name: String,
    pub duration: f64,
    pub synced: bool,
    pub synced_lyrics: String,
    pub lines: Vec<LyricsLine>,
}

pub struct LrcLibSource {
    client: reqwest::Client,
}

impl Default for LrcLibSource {
    fn default() -> Self {
        Self::new()
    }
}

impl LrcLibSource {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(8))
            .build()
            .expect("http client");
        Self { client }
    }

    pub async fn get_lyrics(&self, name: &str, artist: &str, duration_ms: i64) -> Option<SongLyrics> {
        let clean_title = clean_title(name);
        let clean_artist = clean_artist(artist);

        if let Some(lyrics) = self.try_get(&clean_title, &clean_artist).await {
            return Some(lyrics);
        }

        if name != clean_title || artist != clean_artist {
            if let Some(lyrics) = self.try_get(name, artist).await {
                return Some(lyrics);
            }
        }

        let query = format!("{clean_title} {clean_artist}").trim().to_string();
        if !query.is_empty() {
            if let Some(lyrics) = self.try_search(&query, duration_ms).await {
                return Some(lyrics);
            }
        }

        None
    }

    async fn try_get(&self, track: &str, artist: &str) -> Option<SongLyrics> {
        let res = self
            .client
            .get(format!("{BASE_URL}/get"))
            .query(&[("track_name", track), ("artist_name", artist)])
            .send()
            .await
            .ok()?;

        if !res.status().is_success() {
            return None;
        }

        let body: LrcLibResponse = res.json().await.ok()?;
        let synced = body.synced_lyrics?;
        if synced.trim().is_empty() {
            return None;
        }

        let parsed = parse_lrc(&synced);
        (!parsed.lines.is_empty()).then_some(parsed)
    }

    async fn try_search(&self, query: &str, duration_ms: i64) -> Option<SongLyrics> {
        let res = self
            .client
            .get(format!("{BASE_URL}/search"))
            .query(&[("q", query)])
            .send()
            .await
            .ok()?;

        if !res.status().is_success() {
            return None;
        }

        let list: Vec<LrcLibResponse> = res.json().await.ok()?;
        let candidates: Vec<(f64, SongLyrics)> = list
            .into_iter()
            .filter_map(|item| {
                let raw = item.synced_lyrics?;
                if raw.trim().is_empty() {
                    return None;
                }
                let parsed = parse_lrc(&raw);
                if parsed.lines.is_empty() {
                    return None;
                }
                let diff = if duration_ms > 0 {
                    let dur_s = item.duration.unwrap_or(0.0);
                    (dur_s - (duration_ms as f64 / 1000.0)).abs()
                } else {
                    0.0
                };
                Some((diff, parsed))
            })
            .collect();

        if candidates.is_empty() {
            return None;
        }

        if duration_ms > 0 {
            candidates
                .into_iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, l)| l)
        } else {
            candidates.into_iter().next().map(|(_, l)| l)
        }
    }

    pub async fn search_candidates(&self, query: &str) -> Result<Vec<LrcLibSearchHit>, String> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let res = self
            .client
            .get(format!("{BASE_URL}/search"))
            .query(&[("q", q)])
            .send()
            .await
            .map_err(|e| format!("Błąd połączenia z LRCLIB: {e}"))?;

        if !res.status().is_success() {
            return Err(format!("LRCLIB zwrócił HTTP {}", res.status()));
        }

        let list: Vec<LrcLibResponse> = res
            .json()
            .await
            .map_err(|e| format!("Nieprawidłowa odpowiedź LRCLIB: {e}"))?;

        let mut hits: Vec<LrcLibSearchHit> = list
            .into_iter()
            .filter_map(|item| {
                let synced_raw = item.synced_lyrics.unwrap_or_default();
                let plain_raw = item.plain_lyrics.unwrap_or_default();
                if !synced_raw.trim().is_empty() {
                    let parsed = parse_lrc(&synced_raw);
                    if !parsed.lines.is_empty() {
                        return Some(LrcLibSearchHit {
                            id: item.id.unwrap_or(0),
                            track_name: item.track_name.unwrap_or_default(),
                            artist_name: item.artist_name.unwrap_or_default(),
                            album_name: item.album_name.unwrap_or_default(),
                            duration: item.duration.unwrap_or(0.0),
                            synced: true,
                            synced_lyrics: synced_raw,
                            lines: parsed.lines,
                        });
                    }
                }
                if !plain_raw.trim().is_empty() {
                    let dur_ms = (item.duration.unwrap_or(0.0) * 1000.0) as i64;
                    let raw_lines: Vec<&str> = plain_raw
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect();
                    if !raw_lines.is_empty() {
                        let count = raw_lines.len() as i64;
                        let lines: Vec<LyricsLine> = raw_lines
                            .into_iter()
                            .enumerate()
                            .map(|(i, text)| LyricsLine {
                                time_ms: if dur_ms > 0 { i as i64 * dur_ms / count } else { i as i64 * 3000 },
                                text: text.to_string(),
                            })
                            .collect();
                        let synth_lrc = crate::lyrics::export_lrc(&lines);
                        return Some(LrcLibSearchHit {
                            id: item.id.unwrap_or(0),
                            track_name: item.track_name.unwrap_or_default(),
                            artist_name: item.artist_name.unwrap_or_default(),
                            album_name: item.album_name.unwrap_or_default(),
                            duration: item.duration.unwrap_or(0.0),
                            synced: false,
                            synced_lyrics: synth_lrc,
                            lines,
                        });
                    }
                }
                None
            })
            .collect();

        hits.sort_by_key(|h| if h.synced { 0 } else { 1 });
        hits.truncate(20);
        Ok(hits)
    }
}

fn clean_title(title: &str) -> String {
    let step1 = BRACKET_TAG_RE.replace_all(title, "");
    DASH_SUFFIX_RE.replace_all(&step1, "").trim().to_string()
}

fn clean_artist(artist: &str) -> String {
    let first = artist.split(',').next().unwrap_or(artist);
    FEAT_SUFFIX_RE.replace_all(first, "").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_titles_and_artists_like_original() {
        assert_eq!(clean_title("Song (feat. Guest)"), "Song");
        assert_eq!(clean_title("Song - Remastered 2011"), "Song");
        assert_eq!(clean_artist("Alpha, Beta feat. Gamma"), "Alpha");
    }

    #[test]
    fn search_hit_serializes_flat_array_for_ui() {
        let hit = LrcLibSearchHit {
            id: 42502321,
            track_name: "Gourmet".into(),
            artist_name: "Young Multi".into(),
            album_name: "Gourmet".into(),
            duration: 185.0,
            synced: true,
            synced_lyrics: "[00:01.00]test line\n".into(),
            lines: vec![LyricsLine {
                time_ms: 1000,
                text: "test line".into(),
            }],
        };
        let payload = serde_json::json!({ "hits": vec![hit] });
        let arr = payload["hits"].as_array().expect("hits must be a JSON array");
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["trackName"], "Gourmet");
        assert_eq!(arr[0]["artistName"], "Young Multi");
        assert_eq!(arr[0]["duration"], 185.0);
        assert_eq!(arr[0]["synced"], true);
        assert_eq!(arr[0]["syncedLyrics"], "[00:01.00]test line\n");
        assert!(arr[0]["lines"].is_array());
    }
}
