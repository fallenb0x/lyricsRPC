use crate::lyrics::{LyricsLine, SongLyrics};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const MIN_LISTEN_MS: u64 = 20_000;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub song_key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub listened_ms: i64,
    pub played_at_ms: i64,
    pub image_url: String,
    pub source: String,
    pub has_lyrics: bool,
    pub pinned: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopItem {
    pub name: String,
    pub artist: String,
    pub plays: i64,
    pub listened_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningStats {
    pub total_listened_ms: i64,
    pub total_plays: i64,
    pub unique_tracks: i64,
    pub unique_artists: i64,
    pub top_artists: Vec<TopItem>,
    pub top_tracks: Vec<TopItem>,
}

pub struct HistoryDb {
    path: PathBuf,
    conn: Mutex<Connection>,
}

impl HistoryDb {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let conn = Connection::open(&path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS plays (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 song_key TEXT NOT NULL,
                 title TEXT NOT NULL,
                 artist TEXT NOT NULL,
                 album TEXT NOT NULL DEFAULT '',
                 duration_ms INTEGER NOT NULL DEFAULT 0,
                 listened_ms INTEGER NOT NULL DEFAULT 0,
                 played_at_ms INTEGER NOT NULL,
                 image_url TEXT NOT NULL DEFAULT '',
                 source TEXT NOT NULL DEFAULT '',
                 lyrics_json TEXT NOT NULL DEFAULT '',
                 lyrics_text TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS idx_plays_time ON plays(played_at_ms DESC);
             CREATE INDEX IF NOT EXISTS idx_plays_key ON plays(song_key);
             CREATE TABLE IF NOT EXISTS pinned_lyrics (
                 song_key TEXT PRIMARY KEY,
                 title TEXT NOT NULL,
                 artist TEXT NOT NULL,
                 source TEXT NOT NULL,
                 lyrics_json TEXT NOT NULL,
                 saved_at_ms INTEGER NOT NULL
             );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            path,
            conn: Mutex::new(conn),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_play(
        &self,
        song_key: &str,
        title: &str,
        artist: &str,
        album: &str,
        duration_ms: i64,
        listened_ms: i64,
        played_at_ms: i64,
        image_url: &str,
        source: &str,
        lyrics: Option<&SongLyrics>,
    ) -> Result<(), String> {
        let lyrics_json = lyrics
            .and_then(|l| serde_json::to_string(&l.lines).ok())
            .unwrap_or_default();
        let lyrics_text = lyrics
            .map(|l| {
                l.lines
                    .iter()
                    .map(|ln| ln.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO plays (song_key, title, artist, album, duration_ms, listened_ms, played_at_ms, image_url, source, lyrics_json, lyrics_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                song_key,
                title,
                artist,
                album,
                duration_ms,
                listened_ms,
                played_at_ms,
                image_url,
                source,
                lyrics_json,
                lyrics_text
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn search_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let q = query.trim().to_lowercase();
        let limit = limit.clamp(1, 500) as i64;
        let sql = if q.is_empty() {
            "SELECT p.id, p.song_key, p.title, p.artist, p.album, p.duration_ms, p.listened_ms,
                    p.played_at_ms, p.image_url, p.source, length(p.lyrics_json) > 2,
                    EXISTS(SELECT 1 FROM pinned_lyrics pl WHERE pl.song_key = p.song_key)
             FROM plays p
             ORDER BY p.played_at_ms DESC
             LIMIT ?1"
        } else {
            "SELECT p.id, p.song_key, p.title, p.artist, p.album, p.duration_ms, p.listened_ms,
                    p.played_at_ms, p.image_url, p.source, length(p.lyrics_json) > 2,
                    EXISTS(SELECT 1 FROM pinned_lyrics pl WHERE pl.song_key = p.song_key)
             FROM plays p
             WHERE lower(p.title) LIKE ?2 OR lower(p.artist) LIKE ?2 OR lower(p.lyrics_text) LIKE ?2
             ORDER BY p.played_at_ms DESC
             LIMIT ?1"
        };

        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                song_key: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                duration_ms: row.get(5)?,
                listened_ms: row.get(6)?,
                played_at_ms: row.get(7)?,
                image_url: row.get(8)?,
                source: row.get(9)?,
                has_lyrics: row.get(10)?,
                pinned: row.get(11)?,
            })
        };

        let rows = if q.is_empty() {
            stmt.query_map(params![limit], map_row)
        } else {
            let pattern = format!("%{q}%");
            stmt.query_map(params![limit, pattern], map_row)
        }
        .map_err(|e| e.to_string())?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn get_play_lyrics(&self, play_id: i64) -> Result<Option<(String, String, SongLyrics)>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare("SELECT title, artist, lyrics_json FROM plays WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![play_id]).map_err(|e| e.to_string())?;
        let Some(row) = rows.next().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let title: String = row.get(0).map_err(|e| e.to_string())?;
        let artist: String = row.get(1).map_err(|e| e.to_string())?;
        let json: String = row.get(2).map_err(|e| e.to_string())?;
        if json.trim().is_empty() {
            return Ok(None);
        }
        let lines: Vec<LyricsLine> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        Ok(Some((title, artist, SongLyrics { lines })))
    }

    pub fn stats(&self) -> Result<ListeningStats, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let (total_listened_ms, total_plays, unique_tracks, unique_artists): (i64, i64, i64, i64) =
            conn.query_row(
                "SELECT COALESCE(SUM(listened_ms), 0), COUNT(*), COUNT(DISTINCT song_key), COUNT(DISTINCT artist) FROM plays",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|e| e.to_string())?;

        let mut artist_stmt = conn
            .prepare(
                "SELECT artist, COUNT(*) as c, SUM(listened_ms) as ms
                 FROM plays GROUP BY artist ORDER BY ms DESC, c DESC LIMIT 10",
            )
            .map_err(|e| e.to_string())?;
        let top_artists = artist_stmt
            .query_map([], |r| {
                Ok(TopItem {
                    name: r.get(0)?,
                    artist: r.get(0)?,
                    plays: r.get(1)?,
                    listened_ms: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        let mut track_stmt = conn
            .prepare(
                "SELECT title, artist, COUNT(*) as c, SUM(listened_ms) as ms
                 FROM plays GROUP BY song_key ORDER BY ms DESC, c DESC LIMIT 10",
            )
            .map_err(|e| e.to_string())?;
        let top_tracks = track_stmt
            .query_map([], |r| {
                Ok(TopItem {
                    name: r.get(0)?,
                    artist: r.get(1)?,
                    plays: r.get(2)?,
                    listened_ms: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();

        Ok(ListeningStats {
            total_listened_ms,
            total_plays,
            unique_tracks,
            unique_artists,
            top_artists,
            top_tracks,
        })
    }

    pub fn pin_lyrics(
        &self,
        song_key: &str,
        title: &str,
        artist: &str,
        source: &str,
        lyrics: &SongLyrics,
        saved_at_ms: i64,
    ) -> Result<(), String> {
        let json = serde_json::to_string(&lyrics.lines).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO pinned_lyrics (song_key, title, artist, source, lyrics_json, saved_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(song_key) DO UPDATE SET
               title = excluded.title,
               artist = excluded.artist,
               source = excluded.source,
               lyrics_json = excluded.lyrics_json,
               saved_at_ms = excluded.saved_at_ms",
            params![song_key, title, artist, source, json, saved_at_ms],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_pinned(&self, song_key: &str) -> Result<Option<(SongLyrics, String)>, String> {
        if song_key.trim().is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare("SELECT lyrics_json, source FROM pinned_lyrics WHERE song_key = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![song_key]).map_err(|e| e.to_string())?;
        let Some(row) = rows.next().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let json: String = row.get(0).map_err(|e| e.to_string())?;
        let source: String = row.get(1).map_err(|e| e.to_string())?;
        let lines: Vec<LyricsLine> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        if lines.is_empty() {
            return Ok(None);
        }
        Ok(Some((SongLyrics { lines }, source)))
    }

    pub fn unpin_lyrics(&self, song_key: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM pinned_lyrics WHERE song_key = ?1", params![song_key])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Default)]
pub struct HistoryTracker {
    active_key: String,
    title: String,
    artist: String,
    album: String,
    duration_ms: i64,
    image_url: String,
    source: String,
    lyrics: Option<SongLyrics>,
    started_at_ms: i64,
    listened: Duration,
    last_tick: Option<Instant>,
    playing: bool,
}

#[derive(Clone, Debug)]
pub struct CompletedPlay {
    pub song_key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub listened_ms: i64,
    pub played_at_ms: i64,
    pub image_url: String,
    pub source: String,
    pub lyrics: Option<SongLyrics>,
}

impl HistoryTracker {
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        song_key: &str,
        title: &str,
        artist: &str,
        album: &str,
        duration_ms: i64,
        image_url: &str,
        source: &str,
        lyrics: Option<&SongLyrics>,
        playing: bool,
        now: Instant,
        now_ms: i64,
    ) -> Option<CompletedPlay> {
        let mut completed = None;

        if let Some(prev) = self.last_tick {
            if self.playing && !self.active_key.is_empty() {
                let dt = now.saturating_duration_since(prev).min(Duration::from_secs(5));
                self.listened += dt;
            }
        }
        self.last_tick = Some(now);

        if song_key != self.active_key {
            completed = self.take_if_qualified();
            self.active_key = song_key.to_string();
            self.title = title.to_string();
            self.artist = artist.to_string();
            self.album = album.to_string();
            self.duration_ms = duration_ms;
            self.image_url = image_url.to_string();
            self.source = source.to_string();
            self.lyrics = lyrics.cloned();
            self.started_at_ms = now_ms;
            self.listened = Duration::ZERO;
        } else if !song_key.is_empty() {
            if !image_url.is_empty() {
                self.image_url = image_url.to_string();
            }
            if lyrics.is_some() {
                self.lyrics = lyrics.cloned();
                self.source = source.to_string();
            }
            if duration_ms > 0 {
                self.duration_ms = duration_ms;
            }
        }

        self.playing = playing;
        completed
    }

    pub fn flush(&mut self) -> Option<CompletedPlay> {
        self.take_if_qualified()
    }

    fn take_if_qualified(&mut self) -> Option<CompletedPlay> {
        if self.active_key.is_empty() || self.listened.as_millis() < MIN_LISTEN_MS as u128 {
            return None;
        }
        let rec = CompletedPlay {
            song_key: std::mem::take(&mut self.active_key),
            title: std::mem::take(&mut self.title),
            artist: std::mem::take(&mut self.artist),
            album: std::mem::take(&mut self.album),
            duration_ms: self.duration_ms,
            listened_ms: self.listened.as_millis() as i64,
            played_at_ms: self.started_at_ms,
            image_url: std::mem::take(&mut self.image_url),
            source: std::mem::take(&mut self.source),
            lyrics: self.lyrics.take(),
        };
        self.listened = Duration::ZERO;
        Some(rec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> PathBuf {
        std::env::temp_dir().join(format!("lyricsrpc-db-test-{}.db", uuid::Uuid::new_v4()))
    }

    #[test]
    fn records_searches_and_computes_stats() {
        let p = temp_db();
        let db = HistoryDb::open(p.clone()).unwrap();
        let ly = SongLyrics {
            lines: vec![LyricsLine {
                time_ms: 1000,
                text: "Midnight neon sky".into(),
            }],
        };
        db.record_play(
            "t1___a1",
            "Track One",
            "Artist A",
            "Album 1",
            180_000,
            60_000,
            1000,
            "",
            "LrcLib",
            Some(&ly),
        )
        .unwrap();
        db.record_play(
            "t2___a2",
            "Second Song",
            "Artist B",
            "Album 2",
            200_000,
            120_000,
            2000,
            "",
            "NetEase",
            None,
        )
        .unwrap();

        let all = db.search_history("", 50).unwrap();
        assert_eq!(all.len(), 2);
        let by_lyric = db.search_history("neon", 50).unwrap();
        assert_eq!(by_lyric.len(), 1);
        assert_eq!(by_lyric[0].title, "Track One");

        let stats = db.stats().unwrap();
        assert_eq!(stats.total_plays, 2);
        assert_eq!(stats.total_listened_ms, 180_000);
        assert_eq!(stats.top_artists[0].name, "Artist B");

        let _ = fs::remove_file(p);
    }

    #[test]
    fn pin_and_unpin_lyrics() {
        let p = temp_db();
        let db = HistoryDb::open(p.clone()).unwrap();
        let ly = SongLyrics {
            lines: vec![LyricsLine {
                time_ms: 500,
                text: "Pinned line".into(),
            }],
        };
        db.pin_lyrics("s___a", "Song", "Artist", "LrcLib (przypięty)", &ly, 5000)
            .unwrap();
        let got = db.get_pinned("s___a").unwrap().unwrap();
        assert_eq!(got.0.lines[0].text, "Pinned line");
        db.unpin_lyrics("s___a").unwrap();
        assert!(db.get_pinned("s___a").unwrap().is_none());
        let _ = fs::remove_file(p);
    }

    #[test]
    fn tracker_commits_only_after_20_seconds() {
        let t0 = Instant::now();
        let mut tr = HistoryTracker::default();
        tr.tick("a", "A", "Art", "", 100_000, "", "", None, true, t0, 1);
        for s in 1..=5 {
            tr.tick("a", "A", "Art", "", 100_000, "", "", None, true, t0 + Duration::from_secs(s * 3), 1);
        }
        assert!(tr.tick("b", "B", "Art", "", 100_000, "", "", None, true, t0 + Duration::from_secs(18), 2).is_none());
        for s in 1..=6 {
            tr.tick("b", "B", "Art", "", 100_000, "", "", None, true, t0 + Duration::from_secs(18 + s * 4), 2);
        }
        let rec = tr.flush().expect("played >= 20s");
        assert_eq!(rec.song_key, "b");
        assert!(rec.listened_ms >= 20_000);
    }
}
