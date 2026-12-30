use image::imageops::FilterType;
use serde::Serialize;

pub type Rgb = [u8; 3];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverPalette {
    pub url: String,
    pub base: String,
    pub base_light: String,
    pub blobs: Vec<String>,
    pub blobs_light: Vec<String>,
    pub accent: String,
    pub accent_light: String,
}

fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn channel_to_linear(v: u8) -> f64 {
    let f = v as f64 / 255.0;
    if f <= 0.03928 {
        f / 12.92
    } else {
        ((f + 0.055) / 1.055).powf(2.4)
    }
}

pub fn rel_lum(c: Rgb) -> f64 {
    0.2126 * channel_to_linear(c[0])
        + 0.7152 * channel_to_linear(c[1])
        + 0.0722 * channel_to_linear(c[2])
}

pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let la = rel_lum(a);
    let lb = rel_lum(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn rgb_to_hsv(c: Rgb) -> (f64, f64, f64) {
    let r = c[0] as f64 / 255.0;
    let g = c[1] as f64 / 255.0;
    let b = c[2] as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if max == g {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { delta / max };
    (h, s, max)
}

pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> Rgb {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    ]
}

fn color_distance(a: Rgb, b: Rgb) -> i32 {
    (a[0] as i32 - b[0] as i32).abs()
        + (a[1] as i32 - b[1] as i32).abs()
        + (a[2] as i32 - b[2] as i32).abs()
}

pub fn palette_from_pixels(pixels: &[Rgb], limit: usize) -> Vec<Rgb> {
    if pixels.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut bins = [(0u64, 0u64, 0u64, 0u64); 64];
    for p in pixels {
        let idx = ((p[0] as usize >> 6) << 4)
            | ((p[1] as usize >> 6) << 2)
            | (p[2] as usize >> 6);
        let b = &mut bins[idx];
        b.0 += 1;
        b.1 += p[0] as u64;
        b.2 += p[1] as u64;
        b.3 += p[2] as u64;
    }

    let mut ranked: Vec<(u64, Rgb)> = bins
        .into_iter()
        .filter(|b| b.0 > 0)
        .map(|(n, r, g, b)| (n, [(r / n) as u8, (g / n) as u8, (b / n) as u8]))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));

    let mut chosen: Vec<Rgb> = Vec::new();
    for (_, c) in ranked {
        if chosen.iter().all(|o| color_distance(c, *o) > 75) {
            chosen.push(c);
        }
        if chosen.len() >= limit {
            break;
        }
    }
    chosen
}

fn tune_surface(c: Rgb, dark: bool, is_base: bool) -> Rgb {
    let (h, s, v) = rgb_to_hsv(c);
    let mut val = if dark {
        if is_base {
            v.clamp(0.11, 0.22)
        } else {
            v.clamp(0.24, 0.46)
        }
    } else if is_base {
        v.clamp(0.88, 0.94)
    } else {
        v.clamp(0.76, 0.88)
    };
    let sat = if dark {
        (s * 1.1).min(0.85)
    } else {
        (s * 0.55).min(0.45)
    };
    let mut out = hsv_to_rgb(h, sat, val);
    while dark && val > 0.05 && rel_lum(out) > 0.16 {
        val -= 0.02;
        out = hsv_to_rgb(h, sat, val);
    }
    while !dark && val < 0.98 && rel_lum(out) < 0.55 {
        val += 0.02;
        out = hsv_to_rgb(h, sat, val);
    }
    out
}

fn pick_accent(pixels: &[Rgb], bg: Rgb, dark: bool) -> Rgb {
    let mut best: Option<(f64, Rgb)> = None;
    for p in pixels {
        let (_, s, v) = rgb_to_hsv(*p);
        if s < 0.25 || !(0.2..=0.95).contains(&v) {
            continue;
        }
        let score = s * (1.0 - (v - 0.65).abs());
        if best.is_none_or(|(bs, _)| score > bs) {
            best = Some((score, *p));
        }
    }
    let Some((_, raw)) = best else {
        return if dark { [29, 185, 84] } else { [20, 138, 62] };
    };
    let (h, s, _) = rgb_to_hsv(raw);
    let sat = s.clamp(0.35, 0.82);
    let mut val = if dark { 0.88 } else { 0.48 };
    let step = if dark { 0.02 } else { -0.02 };
    let mut out = hsv_to_rgb(h, sat, val);
    while contrast_ratio(out, bg) < 4.2 && (0.12..=0.98).contains(&val) {
        val += step;
        out = hsv_to_rgb(h, sat, val);
    }
    out
}

pub fn extract_palette_from_bytes(url: &str, bytes: &[u8]) -> Option<CoverPalette> {
    let img = image::load_from_memory(bytes).ok()?;
    let small = img.resize_exact(32, 32, FilterType::Triangle).to_rgb8();
    let pixels: Vec<Rgb> = small.pixels().map(|p| [p[0], p[1], p[2]]).collect();
    let raw = palette_from_pixels(&pixels, 5);
    let seed_dark = raw.first().copied().unwrap_or([22, 24, 32]);
    let seed_light = raw.first().copied().unwrap_or([236, 239, 244]);
    let base_dark = tune_surface(seed_dark, true, true);
    let base_light = tune_surface(seed_light, false, true);

    let sources = if raw.len() > 1 { &raw[1..] } else { &raw[..] };
    let blobs: Vec<String> = (0..5)
        .map(|i| {
            let c = sources.get(i % sources.len().max(1)).copied().unwrap_or(seed_dark);
            to_hex(tune_surface(c, true, false))
        })
        .collect();
    let blobs_light: Vec<String> = (0..5)
        .map(|i| {
            let c = sources.get(i % sources.len().max(1)).copied().unwrap_or(seed_light);
            to_hex(tune_surface(c, false, false))
        })
        .collect();

    let accent = pick_accent(&pixels, base_dark, true);
    let accent_light = pick_accent(&pixels, base_light, false);

    Some(CoverPalette {
        url: url.to_string(),
        base: to_hex(base_dark),
        base_light: to_hex(base_light),
        blobs,
        blobs_light,
        accent: to_hex(accent),
        accent_light: to_hex(accent_light),
    })
}

pub async fn fetch_cover_palette(url: &str) -> Option<CoverPalette> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
        .ok()?;
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let owned = url.to_string();
    tokio::task::spawn_blocking(move || extract_palette_from_bytes(&owned, &bytes))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trip() {
        for c in [[200u8, 30, 90], [10, 200, 10], [255, 255, 0], [128, 128, 128]] {
            let (h, s, v) = rgb_to_hsv(c);
            let back = hsv_to_rgb(h, s, v);
            for i in 0..3 {
                assert!((back[i] as i32 - c[i] as i32).abs() <= 1);
            }
        }
    }

    #[test]
    fn palette_leads_with_dominant_and_skips_near_duplicates() {
        let mut px = vec![[200u8, 20, 20]; 600];
        px.extend(vec![[205u8, 22, 18]; 100]);
        px.extend(vec![[20u8, 20, 200]; 300]);
        px.extend(vec![[240u8, 240, 240]; 100]);
        let p = palette_from_pixels(&px, 5);
        assert!(p.len() >= 3);
        assert!(p[0][0] > 150 && p[0][2] < 80);
    }

    #[test]
    fn extracts_palette_from_generated_png() {
        let img = image::RgbImage::from_fn(16, 16, |x, _| {
            if x < 10 {
                image::Rgb([220, 40, 80])
            } else {
                image::Rgb([30, 90, 210])
            }
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        let pal = extract_palette_from_bytes("https://example.com/a.png", &buf.into_inner()).unwrap();
        assert_eq!(pal.blobs.len(), 5);
        assert!(pal.accent.starts_with('#'));
        assert!(pal.base.starts_with('#'));
    }
}
