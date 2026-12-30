use crate::lyrics::{parse_lrc, SongLyrics};
use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;
use std::time::Duration;

static PAREN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\(.*?\)\s*").expect("valid regex"));

#[derive(Debug, Deserialize)]
struct SearchSong {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct SearchResult {
    songs: Option<Vec<SearchSong>>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    result: Option<SearchResult>,
}

#[derive(Debug, Deserialize)]
struct LrcBlock {
    lyric: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LyricsResponse {
    lrc: Option<LrcBlock>,
}

pub struct NetEaseSource {
    client: reqwest::Client,
}

impl Default for NetEaseSource {
    fn default() -> Self {
        Self::new()
    }
}

impl NetEaseSource {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .expect("http client");
        Self { client }
    }

    pub async fn get_lyrics(&self, name: &str, artist: &str) -> Option<SongLyrics> {
        let clean_name = PAREN_RE.replace_all(name, " ").trim().to_string();
        let query = format!("{clean_name} {artist}");

        let search_res = self
            .client
            .get("https://music.163.com/api/search/get")
            .query(&[
                ("s", query.as_str()),
                ("type", "1"),
                ("offset", "0"),
                ("limit", "3"),
            ])
            .header("Referer", "https://music.163.com")
            .header("Cookie", "appver=2.0.2")
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .send()
            .await
            .ok()?;

        if !search_res.status().is_success() {
            return None;
        }

        let search_json: SearchResponse = search_res.json().await.ok()?;
        let song_id = search_json.result?.songs?.first()?.id;

        let lyrics_res = self
            .client
            .get("https://music.163.com/api/song/lyric")
            .query(&[
                ("tv", "-1"),
                ("kv", "-1"),
                ("lv", "-1"),
                ("os", "pc"),
                ("id", &song_id.to_string()),
            ])
            .header("Referer", "https://music.163.com")
            .header("Cookie", "appver=2.0.2")
            .send()
            .await
            .ok()?;

        if !lyrics_res.status().is_success() {
            return None;
        }

        let lyrics_json: LyricsResponse = lyrics_res.json().await.ok()?;
        let raw = lyrics_json.lrc?.lyric?;
        let parsed = parse_lrc(&raw);
        (!parsed.lines.is_empty()).then_some(parsed)
    }
}
