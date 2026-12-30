use image::imageops::FilterType;
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

pub const MIN_CONFIDENCE_SCORE: i32 = 95;

const FAST_ACCEPT_SCORE: i32 = 125;

const HIT_TTL: Duration = Duration::from_secs(6 * 60 * 60);

const MISS_TTL: Duration = Duration::from_secs(60);

const USER_AGENT: &str = "LyricsRPC/2.0.0 (https://github.com/fallenb0x/lyricsRPC)";

static NOISE_PAREN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\(\[](?:feat\.?|ft\.?|featuring|with|prod\.?|remaster(?:ed)?(?:\s+\d{4})?|\d{4}\s+remaster(?:ed)?|radio\s+edit|single\s+version|album\s+version|explicit|clean|deluxe(?:\s+edition)?|bonus\s+track|mono|stereo)[^\)\]]*[\)\]]")
        .expect("valid regex")
});
static NOISE_DASH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[-–—]\s*(?:remaster(?:ed)?(?:\s+\d{4})?|\d{4}\s+remaster(?:ed)?|radio\s+edit|single\s+version|album\s+version|explicit|clean|deluxe(?:\s+edition)?|bonus\s+track|mono|stereo|from\s+.*)\s*$")
        .expect("valid regex")
});
static FEAT_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s+(?:feat\.?|ft\.?|featuring)\s+.+$").expect("valid regex")
});
static ARTIST_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*(?:,|;|&|/|\bfeat\.?\b|\bft\.?\b|\bfeaturing\b|\bx\b)\s*")
        .expect("valid regex")
});
static NON_ALNUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").expect("valid regex"));

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackQuery {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtworkCandidate {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: Option<i64>,
    pub url: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtworkMatch {
    pub url: String,
    pub source: String,
    pub score: i32,
    pub matched_title: String,
    pub matched_artist: String,
    pub matched_album: String,
}

#[derive(Clone, Debug)]
struct CacheEntry {
    value: Option<ArtworkMatch>,
    expires_at: Instant,
}

#[derive(Debug, Deserialize)]
struct DeezerArtist {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbum {
    title: Option<String>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeezerTrack {
    title: Option<String>,
    duration: Option<i64>,
    artist: Option<DeezerArtist>,
    album: Option<DeezerAlbum>,
}

#[derive(Debug, Deserialize)]
struct DeezerSearchResponse {
    data: Option<Vec<DeezerTrack>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesItem {
    track_name: Option<String>,
    artist_name: Option<String>,
    collection_name: Option<String>,
    track_time_millis: Option<i64>,
    artwork_url100: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ItunesResponse {
    results: Option<Vec<ItunesItem>>,
}

#[derive(Debug, Deserialize)]
struct MbArtistCredit {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MbRelease {
    id: Option<String>,
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MbRecording {
    title: Option<String>,
    length: Option<i64>,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MbArtistCredit>>,
    releases: Option<Vec<MbRelease>>,
}

#[derive(Debug, Deserialize)]
struct MbResponse {
    recordings: Option<Vec<MbRecording>>,
}

pub fn fold_diacritics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let mapped = match ch {
            'ą' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'Ą' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' => 'a',
            'ć' | 'ç' | 'č' | 'Ć' | 'Ç' | 'Č' => 'c',
            'ę' | 'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
            'Ę' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' => 'i',
            'ł' | 'Ł' => 'l',
            'ń' | 'ñ' | 'ň' | 'Ń' | 'Ñ' | 'Ň' => 'n',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' => 'o',
            'ś' | 'š' | 'ş' | 'Ś' | 'Š' | 'Ş' => 's',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' => 'u',
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
            'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => 'z',
            'ß' => {
                out.push_str("ss");
                continue;
            }
            other => other,
        };
        for lc in mapped.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

pub fn normalize_text(s: &str) -> String {
    let unified = s
        .replace(['’', '‘', '`', '´'], "'")
        .replace(['“', '”'], "\"")
        .replace(['–', '—'], "-");
    let no_paren = NOISE_PAREN_RE.replace_all(&unified, " ");
    let no_dash = NOISE_DASH_RE.replace_all(&no_paren, " ");
    let no_feat = FEAT_TAIL_RE.replace_all(&no_dash, " ");
    let lc = no_feat.to_lowercase();
    NON_ALNUM_RE
        .replace_all(&lc, " ")
        .trim()
        .to_string()
}

pub fn split_artists(s: &str) -> Vec<String> {
    let unified = s.replace(['’', '‘'], "'");
    let mut out = Vec::new();
    for part in ARTIST_SPLIT_RE.split(&unified) {
        let norm = fold_diacritics(&NON_ALNUM_RE.replace_all(&part.to_lowercase(), " "));
        let trimmed = norm.trim().to_string();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

fn token_set(folded: &str) -> HashSet<&str> {
    folded.split_whitespace().collect()
}

fn jaccard_overlap(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let sa = token_set(a);
    let sb = token_set(b);
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count() as f64;
    let union = sa.union(&sb).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        inter / union
    }
}

fn contains_token_phrase(haystack_folded: &str, phrase: &str) -> bool {
    let h = format!(" {haystack_folded} ");
    let p = format!(" {phrase} ");
    h.contains(&p)
}

fn variant_penalty(query: &TrackQuery, cand: &ArtworkCandidate) -> i32 {
    const HARD_BAD: &[&str] = &[
        "karaoke",
        "tribute",
        "in the style of",
        "made famous by",
        "cover",
        "lullaby",
        "8-bit",
        "8 bit",
        "ringtone",
        "piano version",
    ];
    const EDITION_TAGS: &[&str] = &[
        "instrumental",
        "slowed",
        "sped up",
        "speed up",
        "nightcore",
        "8d",
        "live",
        "remix",
        "acoustic",
        "lo-fi",
        "lofi",
    ];

    let q_raw = fold_diacritics(&format!("{} {}", query.title, query.album));
    let q_norm = NON_ALNUM_RE.replace_all(&q_raw, " ").to_string();
    let c_raw = fold_diacritics(&format!("{} {} {}", cand.title, cand.artist, cand.album));
    let c_norm = NON_ALNUM_RE.replace_all(&c_raw, " ").to_string();

    let mut delta = 0;

    for tag in HARD_BAD {
        let q_has = contains_token_phrase(&q_norm, tag);
        let c_has = contains_token_phrase(&c_norm, tag);
        if c_has && !q_has {
            delta -= 80;
        }
    }

    for tag in EDITION_TAGS {
        let q_has = contains_token_phrase(&q_norm, tag);
        let c_has = contains_token_phrase(&c_norm, tag);
        if c_has && !q_has {
            delta -= 55;
        } else if q_has && c_has {
            delta += 15;
        } else if q_has && !c_has && matches!(*tag, "remix" | "live" | "acoustic" | "instrumental") {
            delta -= 25;
        }
    }

    delta
}

pub fn score_candidate(query: &TrackQuery, cand: &ArtworkCandidate) -> Option<i32> {
    if !cand.url.starts_with("https://") {
        return None;
    }

    let q_title_norm = normalize_text(&query.title);
    let q_title_fold = fold_diacritics(&q_title_norm);
    let c_title_norm = normalize_text(&cand.title);
    let c_title_fold = fold_diacritics(&c_title_norm);

    if q_title_fold.is_empty() || c_title_fold.is_empty() {
        return None;
    }

    let title_sim = jaccard_overlap(&q_title_fold, &c_title_fold);
    let title_exact = q_title_fold == c_title_fold;
    let min_t = q_title_fold.len().min(c_title_fold.len());
    let max_t = q_title_fold.len().max(c_title_fold.len());
    let title_contained = min_t >= 4
        && max_t > 0
        && min_t * 10 >= max_t * 6
        && (c_title_fold.contains(&q_title_fold) || q_title_fold.contains(&c_title_fold));

    if !title_exact && title_sim < 0.55 && !title_contained {
        return None;
    }

    let q_artists = split_artists(&query.artist);
    let c_artists = split_artists(&cand.artist);
    if q_artists.is_empty() || c_artists.is_empty() {
        return None;
    }

    let q_primary = &q_artists[0];
    let c_primary = &c_artists[0];
    let exact_primary = q_primary == c_primary;
    let shared_exact_artist = q_artists.iter().any(|qa| c_artists.iter().any(|ca| ca == qa));
    let best_artist_sim = q_artists
        .iter()
        .flat_map(|qa| c_artists.iter().map(move |ca| jaccard_overlap(qa, ca)))
        .fold(0.0f64, f64::max);

    if !shared_exact_artist && best_artist_sim < 0.50 {
        return None;
    }

    let mut score = 0i32;

    if title_exact {
        score += 56;
        if q_title_norm == c_title_norm {
            score += 4;
        }
    } else if title_sim >= 0.55 {
        score += (title_sim * 50.0).round() as i32;
    } else {
        score += 30;
    }

    if exact_primary {
        score += 46;
        let q_artist_raw = fold_diacritics(&query.artist);
        let c_artist_raw = fold_diacritics(&cand.artist);
        if q_artist_raw == c_artist_raw {
            score += 4;
        }
    } else if shared_exact_artist {
        score += 38;
    } else {
        score += (best_artist_sim * 34.0).round() as i32;
    }

    let q_album = fold_diacritics(&normalize_text(&query.album));
    let c_album = fold_diacritics(&normalize_text(&cand.album));
    if !q_album.is_empty() && !c_album.is_empty() {
        if q_album == c_album {
            score += 24;
        } else {
            let alb_sim = jaccard_overlap(&q_album, &c_album);
            if alb_sim >= 0.5 || q_album.contains(&c_album) || c_album.contains(&q_album) {
                score += 14;
            }
        }
    }

    if query.duration_ms > 0 {
        if let Some(cdur) = cand.duration_ms.filter(|&d| d > 0) {
            let diff_ms = (cdur - query.duration_ms).abs();
            if diff_ms <= 3_000 {
                score += 25;
            } else if diff_ms <= 7_000 {
                score += 12;
            } else if diff_ms <= 15_000 {
            } else if diff_ms <= 30_000 {
                score -= 25;
            } else {
                score -= 50;
            }
        }
    }

    score += variant_penalty(query, cand);

    Some(score)
}

pub fn image_fingerprint(bytes: &[u8]) -> Option<[u8; 192]> {
    let img = image::load_from_memory(bytes).ok()?;
    let small = img.resize_exact(8, 8, FilterType::Triangle).to_rgb8();
    let raw = small.into_raw();
    if raw.len() != 192 {
        return None;
    }
    let mut out = [0u8; 192];
    out.copy_from_slice(&raw);
    Some(out)
}

pub fn visual_mae(a: &[u8; 192], b: &[u8; 192]) -> u8 {
    let sum: u32 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| x.abs_diff(y) as u32)
        .sum();
    (sum / 192) as u8
}

pub fn visual_score_adjustment(mae: u8) -> i32 {
    if mae <= 28 {
        45
    } else if mae <= 48 {
        15
    } else if mae <= 68 {
        0
    } else {
        -60
    }
}

fn preview_url_for(url: &str) -> String {
    if url.contains("dzcdn.net") {
        url.replace("1000x1000-000000-80-0-0", "250x250-000000-80-0-0")
            .replace("500x500-000000-80-0-0", "250x250-000000-80-0-0")
    } else if url.contains("mzstatic.com") {
        url.replace("600x600bb.jpg", "100x100bb.jpg")
    } else {
        url.to_string()
    }
}

pub fn pick_best_candidate(
    query: &TrackQuery,
    candidates: &[ArtworkCandidate],
) -> Option<ArtworkMatch> {
    rank_candidates(query, candidates).into_iter().next()
}

fn rank_candidates(query: &TrackQuery, candidates: &[ArtworkCandidate]) -> Vec<ArtworkMatch> {
    let mut ranked: Vec<ArtworkMatch> = Vec::new();
    let mut seen_urls = HashSet::new();
    for c in candidates {
        let Some(score) = score_candidate(query, c) else {
            continue;
        };
        if score < MIN_CONFIDENCE_SCORE {
            continue;
        }
        if !seen_urls.insert(c.url.clone()) {
            continue;
        }
        ranked.push(ArtworkMatch {
            url: c.url.clone(),
            source: c.source.clone(),
            score,
            matched_title: c.title.clone(),
            matched_artist: c.artist.clone(),
            matched_album: c.album.clone(),
        });
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.score));
    ranked
}

pub fn cache_key(name: &str, artist: &str, album_title: &str, duration_ms: i64) -> String {
    let t = fold_diacritics(&normalize_text(name));
    let a = split_artists(artist).join(",");
    let al = fold_diacritics(&normalize_text(album_title));
    let dur_bucket = if duration_ms > 0 {
        (duration_ms + 2_500) / 5_000
    } else {
        0
    };
    format!("{a}|{t}|{al}|{dur_bucket}")
}

pub struct ArtworkFetcher {
    client: reqwest::Client,
    cache: RwLock<HashMap<String, CacheEntry>>,
}

impl Default for ArtworkFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtworkFetcher {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .user_agent(USER_AGENT)
            .build()
            .expect("http client");
        Self {
            client,
            cache: RwLock::new(HashMap::new()),
        }
    }

    pub async fn clear_cache(&self) {
        self.cache.write().await.clear();
        crate::log::info("Artwork cache cleared");
    }

    pub async fn invalidate(&self, name: &str, artist: &str, album_title: &str, duration_ms: i64) {
        let key = cache_key(name, artist, album_title, duration_ms);
        self.cache.write().await.remove(&key);
    }

    pub async fn get_artwork(
        &self,
        name: &str,
        artist: &str,
        album_title: &str,
        duration_ms: i64,
        smtc_thumb: Option<&[u8]>,
    ) -> Option<ArtworkMatch> {
        if name.trim().is_empty() || artist.trim().is_empty() {
            return None;
        }

        let key = cache_key(name, artist, album_title, duration_ms);
        if let Some(entry) = self.cache.read().await.get(&key) {
            if Instant::now() < entry.expires_at {
                return entry.value.clone();
            }
        }

        let query = TrackQuery {
            title: name.trim().to_string(),
            artist: artist.trim().to_string(),
            album: album_title.trim().to_string(),
            duration_ms,
        };
        let clean_title = normalize_text(&query.title);
        let primary_artist = query
            .artist
            .split(',')
            .next()
            .unwrap_or(&query.artist)
            .trim()
            .to_string();

        let mut candidates = self
            .fetch_deezer(&primary_artist, &clean_title, &query.album)
            .await;

        let deezer_best = pick_best_candidate(&query, &candidates);
        let skip_itunes = deezer_best
            .as_ref()
            .is_some_and(|m| m.score >= FAST_ACCEPT_SCORE)
            && smtc_thumb.is_none();

        if !skip_itunes {
            let itunes = self
                .fetch_itunes(&primary_artist, &clean_title, &query.album)
                .await;
            candidates.extend(itunes);
        }

        let mut ranked = rank_candidates(&query, &candidates);
        if ranked.is_empty() {
            if let Some(mb) = self
                .fetch_musicbrainz_caa(&query, &primary_artist, &clean_title)
                .await
            {
                ranked.push(mb);
            }
        }

        let matched = if let Some(ref_fp) = smtc_thumb.and_then(image_fingerprint) {
            let mut best: Option<(ArtworkMatch, u8)> = None;
            for mut cand in ranked.into_iter().take(3) {
                let preview = preview_url_for(&cand.url);
                let bytes = match self
                    .client
                    .get(&preview)
                    .timeout(Duration::from_secs(3))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r.bytes().await.ok(),
                    _ => None,
                };
                if let Some(fp) = bytes.as_deref().and_then(image_fingerprint) {
                    let mae = visual_mae(&ref_fp, &fp);
                    let adj = visual_score_adjustment(mae);
                    cand.score += adj;
                    if cand.score < MIN_CONFIDENCE_SCORE {
                        crate::log::info(&format!(
                            "Artwork visual reject [{}] mae={mae} adj={adj} url={}",
                            cand.source, cand.url
                        ));
                        continue;
                    }
                    let is_better = best.as_ref().is_none_or(|(b, _)| cand.score > b.score);
                    if is_better {
                        best = Some((cand, mae));
                    }
                    if mae <= 28 {
                        break;
                    }
                } else if best.is_none() {
                    best = Some((cand, 255));
                }
            }
            if let Some((m, mae)) = &best {
                crate::log::info(&format!(
                    "Artwork match [{}] score={} mae={} for \"{} — {}\" -> \"{} — {}\" ({})",
                    m.source,
                    m.score,
                    mae,
                    query.artist,
                    query.title,
                    m.matched_artist,
                    m.matched_title,
                    m.matched_album
                ));
            }
            best.map(|(m, _)| m)
        } else {
            let top = ranked.into_iter().next();
            if let Some(m) = &top {
                crate::log::info(&format!(
                    "Artwork match [{}] score={} for \"{} — {}\" -> \"{} — {}\" ({})",
                    m.source,
                    m.score,
                    query.artist,
                    query.title,
                    m.matched_artist,
                    m.matched_title,
                    m.matched_album
                ));
            }
            top
        };

        if matched.is_none() {
            crate::log::info(&format!(
                "Artwork rejected all {} candidates for \"{} — {}\" (dur={}ms, album=\"{}\")",
                candidates.len(),
                query.artist,
                query.title,
                query.duration_ms,
                query.album
            ));
        }

        let ttl = if matched.is_some() { HIT_TTL } else { MISS_TTL };
        self.cache.write().await.insert(
            key,
            CacheEntry {
                value: matched.clone(),
                expires_at: Instant::now() + ttl,
            },
        );

        matched
    }

    async fn fetch_deezer(
        &self,
        artist: &str,
        clean_title: &str,
        album: &str,
    ) -> Vec<ArtworkCandidate> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut queries = vec![format!("{artist} {clean_title}").trim().to_string()];
        let album_fold = fold_diacritics(&normalize_text(album));
        if !album_fold.is_empty() {
            queries.push(format!("{artist} {clean_title} {album}").trim().to_string());
        }

        for q in queries {
            let Ok(res) = self
                .client
                .get("https://api.deezer.com/search/track")
                .query(&[("q", q.as_str()), ("limit", "15")])
                .send()
                .await
            else {
                continue;
            };
            if !res.status().is_success() {
                continue;
            }
            let Ok(data) = res.json::<DeezerSearchResponse>().await else {
                continue;
            };
            if let Some(items) = data.data {
                for item in items {
                    let Some(alb) = item.album else { continue };
                    let Some(url) = alb.cover_xl.or(alb.cover_big).filter(|u| !u.is_empty()) else {
                        continue;
                    };
                    if seen.insert(url.clone()) {
                        out.push(ArtworkCandidate {
                            title: item.title.unwrap_or_default(),
                            artist: item.artist.and_then(|a| a.name).unwrap_or_default(),
                            album: alb.title.unwrap_or_default(),
                            duration_ms: item.duration.map(|s| s * 1000),
                            url,
                            source: "Deezer".to_string(),
                        });
                    }
                }
            }
            if !out.is_empty()
                && (album_fold.is_empty()
                    || out
                        .iter()
                        .any(|c| fold_diacritics(&normalize_text(&c.album)) == album_fold))
            {
                break;
            }
        }
        out
    }

    async fn fetch_itunes(
        &self,
        artist: &str,
        clean_title: &str,
        album: &str,
    ) -> Vec<ArtworkCandidate> {
        let mut out = Vec::new();
        let mut queries = vec![format!("{artist} {clean_title}").trim().to_string()];
        if !album.is_empty() {
            queries.push(format!("{artist} {clean_title} {album}").trim().to_string());
        }

        for q in queries {
            let Ok(res) = self
                .client
                .get("https://itunes.apple.com/search")
                .query(&[
                    ("term", q.as_str()),
                    ("media", "music"),
                    ("entity", "song"),
                    ("limit", "15"),
                ])
                .send()
                .await
            else {
                continue;
            };
            if !res.status().is_success() {
                continue;
            }
            let Ok(text) = res.text().await else {
                continue;
            };
            let Ok(data) = serde_json::from_str::<ItunesResponse>(&text) else {
                continue;
            };
            if let Some(items) = data.results {
                for item in items {
                    let Some(raw_url) = item.artwork_url100.filter(|u| !u.is_empty()) else {
                        continue;
                    };
                    let url = raw_url.replace("100x100bb.jpg", "600x600bb.jpg");
                    out.push(ArtworkCandidate {
                        title: item.track_name.unwrap_or_default(),
                        artist: item.artist_name.unwrap_or_default(),
                        album: item.collection_name.unwrap_or_default(),
                        duration_ms: item.track_time_millis,
                        url,
                        source: "iTunes".to_string(),
                    });
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        out
    }

    async fn fetch_musicbrainz_caa(
        &self,
        query: &TrackQuery,
        primary_artist: &str,
        clean_title: &str,
    ) -> Option<ArtworkMatch> {
        let mb_q = format!(r#"recording:"{clean_title}" AND artist:"{primary_artist}""#);
        let res = self
            .client
            .get("https://musicbrainz.org/ws/2/recording/")
            .query(&[("query", mb_q.as_str()), ("limit", "8"), ("fmt", "json")])
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let data = res.json::<MbResponse>().await.ok()?;
        let recordings = data.recordings?;

        let mut scored: Vec<ArtworkMatch> = Vec::new();
        for rec in recordings {
            let title = rec.title.unwrap_or_default();
            let artist = rec
                .artist_credit
                .unwrap_or_default()
                .into_iter()
                .filter_map(|a| a.name)
                .collect::<Vec<_>>()
                .join(", ");
            for rel in rec.releases.unwrap_or_default() {
                let Some(mbid) = rel.id.filter(|id| !id.is_empty()) else {
                    continue;
                };
                let cand = ArtworkCandidate {
                    title: title.clone(),
                    artist: artist.clone(),
                    album: rel.title.unwrap_or_default(),
                    duration_ms: rec.length,
                    url: format!("https://coverartarchive.org/release/{mbid}/front-500"),
                    source: "MusicBrainz / CAA".to_string(),
                };
                if let Some(score) = score_candidate(query, &cand) {
                    if score >= MIN_CONFIDENCE_SCORE {
                        scored.push(ArtworkMatch {
                            url: cand.url,
                            source: cand.source,
                            score,
                            matched_title: cand.title,
                            matched_artist: cand.artist,
                            matched_album: cand.album,
                        });
                    }
                }
            }
        }
        scored.sort_by_key(|a| std::cmp::Reverse(a.score));

        for candidate in scored.into_iter().take(2) {
            if let Ok(head) = self.client.head(&candidate.url).send().await {
                if head.status().is_success() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(title: &str, artist: &str, album: &str, dur_s: i64, url: &str) -> ArtworkCandidate {
        ArtworkCandidate {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration_ms: Some(dur_s * 1000),
            url: url.into(),
            source: "Test".into(),
        }
    }

    #[test]
    fn picks_real_single_over_karaoke_tribute_and_wrong_artist() {
        let q = TrackQuery {
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            album: "After Hours".into(),
            duration_ms: 200_000,
        };
        let list = vec![
            cand(
                "Blinding Lights (Karaoke Version)",
                "The Weeknd",
                "Karaoke Hits",
                200,
                "https://cdn.example/karaoke.jpg",
            ),
            cand(
                "Blinding Lights",
                "Tribute Band",
                "In The Style Of The Weeknd",
                200,
                "https://cdn.example/tribute.jpg",
            ),
            cand(
                "Blinding Lights",
                "Different Artist",
                "Other Album",
                200,
                "https://cdn.example/other.jpg",
            ),
            cand(
                "Blinding Lights",
                "The Weeknd",
                "After Hours",
                200,
                "https://cdn.example/real.jpg",
            ),
        ];
        let best = pick_best_candidate(&q, &list).expect("should match real single");
        assert_eq!(best.url, "https://cdn.example/real.jpg");
    }

    #[test]
    fn prefers_duration_within_2s_over_45s_mismatch() {
        let q = TrackQuery {
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: "Hurry Up, We're Dreaming".into(),
            duration_ms: 243_000,
        };
        let list = vec![
            cand(
                "Midnight City",
                "M83",
                "Hurry Up, We're Dreaming",
                288,
                "https://cdn.example/extended.jpg",
            ),
            cand(
                "Midnight City",
                "M83",
                "Hurry Up, We're Dreaming",
                245,
                "https://cdn.example/exact.jpg",
            ),
        ];
        let best = pick_best_candidate(&q, &list).unwrap();
        assert_eq!(best.url, "https://cdn.example/exact.jpg");
    }

    #[test]
    fn handles_polish_diacritics_feat_remaster_and_multi_artists() {
        let q = TrackQuery {
            title: "Żółć i Świat (feat. Gość) - Remastered 2021".into(),
            artist: "Łódź Band, Gość".into(),
            album: "Świt".into(),
            duration_ms: 190_000,
        };
        let list = vec![cand(
            "Zolc i Swiat",
            "Lodz Band",
            "Swit",
            191,
            "https://cdn.example/pl.jpg",
        )];
        let best = pick_best_candidate(&q, &list).expect("should fold Polish diacritics");
        assert_eq!(best.url, "https://cdn.example/pl.jpg");
        assert!(best.score >= MIN_CONFIDENCE_SCORE);
    }

    #[test]
    fn rejects_weak_candidates_below_threshold() {
        let q = TrackQuery {
            title: "Exact Track Name".into(),
            artist: "Known Artist".into(),
            album: "Real Album".into(),
            duration_ms: 180_000,
        };
        let list = vec![
            cand(
                "Exact Track Name (Slowed + Reverb)",
                "Known Artist",
                "Edits",
                240,
                "https://cdn.example/slowed.jpg",
            ),
            cand(
                "Totally Different",
                "Random",
                "Nowhere",
                180,
                "https://cdn.example/wrong.jpg",
            ),
        ];
        assert!(pick_best_candidate(&q, &list).is_none());
    }

    #[test]
    fn preserves_remix_and_live_when_query_requests_them() {
        let q_remix = TrackQuery {
            title: "Titanium (Remix)".into(),
            artist: "David Guetta, Sia".into(),
            album: "".into(),
            duration_ms: 245_000,
        };
        let list = vec![
            cand(
                "Titanium",
                "David Guetta",
                "Nothing but the Beat",
                245,
                "https://cdn.example/studio.jpg",
            ),
            cand(
                "Titanium (Remix)",
                "David Guetta",
                "Remix EP",
                245,
                "https://cdn.example/remix.jpg",
            ),
        ];
        assert_eq!(
            pick_best_candidate(&q_remix, &list).unwrap().url,
            "https://cdn.example/remix.jpg"
        );

        let q_live = TrackQuery {
            title: "Comfortably Numb (Live)".into(),
            artist: "Pink Floyd".into(),
            album: "".into(),
            duration_ms: 420_000,
        };
        let live_list = vec![
            cand(
                "Comfortably Numb",
                "Pink Floyd",
                "The Wall",
                382,
                "https://cdn.example/wall.jpg",
            ),
            cand(
                "Comfortably Numb (Live)",
                "Pink Floyd",
                "Pulse",
                421,
                "https://cdn.example/pulse.jpg",
            ),
        ];
        assert_eq!(
            pick_best_candidate(&q_live, &live_list).unwrap().url,
            "https://cdn.example/pulse.jpg"
        );
    }

    #[test]
    fn cache_key_normalizes_and_buckets_duration() {
        let k1 = cache_key("Świat (feat. X)", "Łódź, X", "Album (Deluxe)", 181_000);
        let k2 = cache_key("Swiat", "Lodz, X", "Album", 182_000);
        let k3 = cache_key("Swiat", "Lodz, X", "Album", 210_000);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
    }

    #[test]
    fn short_substring_title_does_not_bypass_similarity_gate() {
        let q = TrackQuery {
            title: "Gdzie mój dom?".into(),
            artist: "Young Multi".into(),
            album: "Lost Media".into(),
            duration_ms: 162_000,
        };
        let short_sub = cand("Gdzie", "Young Multi", "Other", 162, "https://cdn.example/s.jpg");
        assert!(score_candidate(&q, &short_sub).is_none());
    }

    #[test]
    fn visual_fingerprint_prefers_matching_cover_and_rejects_unrelated_art() {
        let mk_png = |rgb: [u8; 3]| {
            let img = image::RgbImage::from_fn(16, 16, |_, _| image::Rgb(rgb));
            let mut buf = std::io::Cursor::new(Vec::new());
            img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
            buf.into_inner()
        };
        let ref_fp = image_fingerprint(&mk_png([20, 30, 40])).unwrap();
        let similar_fp = image_fingerprint(&mk_png([28, 36, 48])).unwrap();
        let anime_fp = image_fingerprint(&mk_png([240, 120, 210])).unwrap();

        let mae_same = visual_mae(&ref_fp, &similar_fp);
        let mae_diff = visual_mae(&ref_fp, &anime_fp);
        assert!(mae_same <= 28, "expected low MAE, got {mae_same}");
        assert!(mae_diff > 68, "expected high MAE, got {mae_diff}");
        assert_eq!(visual_score_adjustment(mae_same), 45);
        assert_eq!(visual_score_adjustment(mae_diff), -60);
    }
}
