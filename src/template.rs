use crate::lyrics::join_lines_with;
use crate::settings::{DiscordFormatSettings, DiscordSettings};
use serde_json::{json, Value};

pub const MAX_DISCORD_FIELD: usize = 128;
pub const STATUS_DISPLAY_NAME: i64 = 0;
pub const NO_LYRICS_FALLBACK: &str = "coś się, coś się popsuło i nie ma tekstu :3";
pub const INSTRUMENTAL_TEXT: &str = "♪ • • • ♪";
pub const UNKNOWN_ARTIST: &str = "Nieznany wykonawca";
pub const MULTI_LINE_SEP: &str = ", ";
pub const MAX_GROUP_LINES: usize = 4;

pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

pub fn truncate_discord(s: &str, max_units: usize) -> String {
    let mut used = 0usize;
    let mut out = String::new();
    for ch in s.chars() {
        let w = ch.len_utf16();
        if used + w > max_units {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TemplateContext<'a> {
    pub song_name: &'a str,
    pub song_author: &'a str,
    pub album: &'a str,
    pub lyrics: &'a str,
    pub lyrics_rest: &'a str,
    pub lyric_1: &'a str,
    pub lyric_2: &'a str,
    pub lyric_3: &'a str,
    pub lyric_4: &'a str,
}

pub fn format_template_ctx(template: &str, ctx: &TemplateContext<'_>) -> String {
    if template.is_empty() {
        return String::new();
    }

    let replacements = [
        ("{song_name}", ctx.song_name),
        ("{song_author}", ctx.song_author),
        ("{album}", ctx.album),
        ("{lyrics_rest}", ctx.lyrics_rest),
        ("{lyrics}", ctx.lyrics),
        ("{lyric_1}", ctx.lyric_1),
        ("{lyric_2}", ctx.lyric_2),
        ("{lyric_3}", ctx.lyric_3),
        ("{lyric_4}", ctx.lyric_4),
    ];

    let mut out = String::with_capacity(template.len() + ctx.lyrics.len());
    let mut rest = template;

    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        if let Some((token, val)) = replacements.iter().find(|(t, _)| tail.starts_with(t)) {
            out.push_str(val);
            rest = &tail[token.len()..];
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);

    out.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '_' | '–' | '—' | '·' | '/' | '|')
    })
    .trim()
    .to_string()
}

pub fn format_template(
    template: &str,
    song_name: &str,
    song_author: &str,
    lyrics: &str,
) -> String {
    format_template_ctx(
        template,
        &TemplateContext {
            song_name,
            song_author,
            lyrics,
            lyric_1: lyrics,
            ..Default::default()
        },
    )
}

#[derive(Clone, Copy, Debug)]
pub struct TemplateBudgets {
    pub all_lyrics: usize,
    pub rest_lyrics: usize,
    pub first_line: usize,
}

pub fn state_lyric_budget(
    state_tmpl: &str,
    song_name: &str,
    song_author: &str,
    album: &str,
) -> usize {
    if !state_tmpl.contains("{lyrics}") {
        return MAX_DISCORD_FIELD;
    }
    let fixed = format_template_ctx(
        state_tmpl,
        &TemplateContext {
            song_name,
            song_author,
            album,
            ..Default::default()
        },
    );
    if fixed.is_empty() {
        MAX_DISCORD_FIELD
    } else {
        MAX_DISCORD_FIELD
            .saturating_sub(utf16_len(&fixed).saturating_add(2))
            .max(24)
    }
}

pub fn lyric_budgets_for_settings(
    format: &DiscordFormatSettings,
    song_name: &str,
    song_author: &str,
    album: &str,
) -> TemplateBudgets {
    let mut all_room = MAX_DISCORD_FIELD;
    let mut rest_room = MAX_DISCORD_FIELD;
    let mut first_room = MAX_DISCORD_FIELD;

    for tmpl in [&format.name, &format.details, &format.state] {
        let has_all = tmpl.contains("{lyrics}");
        let has_rest = tmpl.contains("{lyrics_rest}");
        let has_first = tmpl.contains("{lyric_1}");
        if has_all || has_rest || has_first {
            let fixed = format_template_ctx(
                tmpl,
                &TemplateContext {
                    song_name,
                    song_author,
                    album,
                    ..Default::default()
                },
            );
            let fixed_len = if fixed.is_empty() {
                0
            } else {
                utf16_len(&fixed).saturating_add(2)
            };
            let room = MAX_DISCORD_FIELD.saturating_sub(fixed_len);
            if has_all {
                all_room = all_room.min(room);
            }
            if has_rest {
                rest_room = rest_room.min(room);
            }
            if has_first {
                first_room = first_room.min(room);
            }
        }
    }

    TemplateBudgets {
        all_lyrics: all_room.max(24),
        rest_lyrics: rest_room.max(24),
        first_line: first_room.max(24),
    }
}

fn finalize_field(value: String, fallback: &str) -> String {
    let candidate = if value.trim().is_empty() {
        fallback.to_string()
    } else {
        value
    };
    let clipped = truncate_discord(candidate.trim(), MAX_DISCORD_FIELD);
    if clipped.chars().count() < 2 {
        let fb = truncate_discord(fallback, MAX_DISCORD_FIELD);
        if fb.chars().count() >= 2 {
            return fb;
        }
        return "— ".to_string();
    }
    clipped
}

fn album_large_text(album: &str) -> Option<String> {
    let clipped = truncate_discord(album.trim(), MAX_DISCORD_FIELD);
    (clipped.chars().count() >= 2).then_some(clipped)
}

pub fn split_lines_balanced(
    lines: &[&str],
    sep: &str,
    max_line1: usize,
    max_line2: usize,
) -> (String, Option<String>) {
    match lines.len() {
        0 => (String::new(), None),
        1 => (truncate_discord(lines[0], max_line1), None),
        2 => (
            truncate_discord(lines[0], max_line1),
            Some(truncate_discord(lines[1], max_line2)),
        ),
        n => {
            let mut best: Option<((usize, usize, usize), String, String)> = None;
            for k in 1..n {
                let top = join_lines_with(&lines[..k], sep);
                let bot = join_lines_with(&lines[k..], sep);
                let l1 = utf16_len(&top);
                let l2 = utf16_len(&bot);
                let overflow = l1.saturating_sub(max_line1) + l2.saturating_sub(max_line2);
                let key = (overflow, l1.abs_diff(l2), l1.max(l2));
                if best.as_ref().is_none_or(|(bk, _, _)| key < *bk) {
                    best = Some((key, top, bot));
                }
            }
            let (_, top, bot) = best.unwrap();
            (
                truncate_discord(&top, max_line1),
                Some(truncate_discord(&bot, max_line2)),
            )
        }
    }
}

pub fn fits_stacked(lens: &[i64], seps: &[i64], max_line1: i64, max_line2: i64) -> bool {
    let n = lens.len();
    if n <= 1 {
        return true;
    }
    if n == 2 {
        return lens[0] <= max_line1 && lens[1] <= max_line2;
    }
    for k in 1..n {
        let mut w1 = lens[0];
        for i in 1..k {
            w1 += seps[i] + lens[i];
        }
        if w1 > max_line1 {
            continue;
        }
        let mut w2 = lens[k];
        for i in (k + 1)..n {
            w2 += seps[i] + lens[i];
        }
        if w2 <= max_line2 {
            return true;
        }
    }
    false
}

pub struct ActivityParams<'a> {
    pub song_name: &'a str,
    pub song_author: &'a str,
    pub album_title: &'a str,
    pub lyrics_text: &'a str,
    pub lyrics_lines: &'a [&'a str],
    pub has_lyrics: bool,
    pub image_url: &'a str,
    pub progress_ms: i64,
    pub duration_ms: i64,
    pub now_ms: i64,
    pub settings: &'a DiscordSettings,
}

pub fn build_activity(p: &ActivityParams<'_>) -> Value {
    let song_author = if p.song_author.trim().is_empty() {
        UNKNOWN_ARTIST
    } else {
        p.song_author
    };
    let album_eff = p.album_title.trim();

    let effective_lyrics = if !p.lyrics_text.is_empty() {
        p.lyrics_text
    } else if !p.has_lyrics {
        NO_LYRICS_FALLBACK
    } else {
        INSTRUMENTAL_TEXT
    };

    let fallback_details = format!("{} — {song_author}", p.song_name);
    let capped_lines: &[&str] = if p.lyrics_lines.len() > MAX_GROUP_LINES {
        &p.lyrics_lines[..MAX_GROUP_LINES]
    } else {
        p.lyrics_lines
    };

    let lyric_1 = capped_lines.first().copied().unwrap_or(effective_lyrics);
    let lyric_2 = capped_lines.get(1).copied().unwrap_or("");
    let lyric_3 = capped_lines.get(2).copied().unwrap_or("");
    let lyric_4 = capped_lines.get(3).copied().unwrap_or("");
    let lyrics_joined = if !capped_lines.is_empty() {
        join_lines_with(capped_lines, MULTI_LINE_SEP)
    } else {
        effective_lyrics.to_string()
    };
    let lyrics_rest = if capped_lines.len() > 1 {
        join_lines_with(&capped_lines[1..], MULTI_LINE_SEP)
    } else {
        String::new()
    };

    let ctx = TemplateContext {
        song_name: p.song_name,
        song_author,
        album: album_eff,
        lyrics: &lyrics_joined,
        lyrics_rest: &lyrics_rest,
        lyric_1,
        lyric_2,
        lyric_3,
        lyric_4,
    };

    let name = finalize_field(format_template_ctx(&p.settings.format.name, &ctx), p.song_name);
    let details = finalize_field(
        format_template_ctx(&p.settings.format.details, &ctx),
        &fallback_details,
    );

    let (state_opt, large_text_opt) = if capped_lines.len() >= 2 {
        let st_room =
            state_lyric_budget(&p.settings.format.state, p.song_name, song_author, album_eff);
        let (top, bot_opt) =
            split_lines_balanced(capped_lines, MULTI_LINE_SEP, st_room, MAX_DISCORD_FIELD);
        let state_rendered = if p.settings.format.state.contains("{lyrics}") {
            let top_ctx = TemplateContext {
                lyrics: &top,
                ..ctx
            };
            format_template_ctx(&p.settings.format.state, &top_ctx)
        } else {
            top
        };
        (
            Some(finalize_field(state_rendered, effective_lyrics)),
            bot_opt.and_then(|b| {
                let clipped = truncate_discord(b.trim(), MAX_DISCORD_FIELD);
                (clipped.chars().count() >= 2).then_some(clipped)
            }),
        )
    } else {
        let raw_state = format_template_ctx(&p.settings.format.state, &ctx);
        let state_tmpl = p.settings.format.state.trim();
        let optional_only = !state_tmpl.is_empty()
            && !state_tmpl.contains("{lyrics}")
            && !state_tmpl.contains("{lyric_1}")
            && !state_tmpl.contains("{song_name}")
            && !state_tmpl.contains("{song_author}")
            && !state_tmpl.contains("{album}");
        let state_opt = if raw_state.trim().is_empty() && (state_tmpl.is_empty() || optional_only) {
            None
        } else {
            Some(finalize_field(raw_state, effective_lyrics))
        };
        (state_opt, album_large_text(album_eff))
    };

    let custom_img = p.settings.custom_large_image.trim();
    let large_image = if !custom_img.is_empty() {
        custom_img
    } else if p.settings.show_album_art && !p.image_url.trim().is_empty() {
        p.image_url.trim()
    } else {
        "spotify"
    };

    let mut activity = json!({
        "type": 2,
        "status_display_type": STATUS_DISPLAY_NAME,
        "name": name,
        "details": details,
        "assets": {
            "large_image": large_image
        }
    });
    if let Some(lt) = large_text_opt {
        activity["assets"]["large_text"] = json!(lt);
    }
    if let Some(st) = state_opt {
        activity["state"] = json!(st);
    }

    if p.settings.show_timestamps && p.duration_ms > 0 {
        let clamped_pos = p.progress_ms.clamp(0, p.duration_ms);
        let start = p.now_ms - clamped_pos;
        let end = start + p.duration_ms;
        activity["timestamps"] = json!({
            "start": start,
            "end": end
        });
    }

    activity
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_cfg() -> DiscordSettings {
        DiscordSettings::default()
    }

    #[test]
    fn single_pass_prevents_recursive_expansion() {
        let out = format_template("{song_name} - {lyrics}", "{lyrics}", "Band", "Real lyric");
        assert_eq!(out, "{lyrics} - Real lyric");
    }

    #[test]
    fn strips_trailing_separators_when_lyrics_empty() {
        assert_eq!(format_template("{song_name} - {lyrics}", "Track", "Band", ""), "Track");
        assert_eq!(
            format_template("{song_name} — {lyrics} ", "Track", "Band", ""),
            "Track"
        );
    }

    #[test]
    fn truncate_respects_utf16_units_including_emoji() {
        let emoji = "🎵".repeat(100);
        let cut = truncate_discord(&emoji, MAX_DISCORD_FIELD);
        assert!(utf16_len(&cut) <= MAX_DISCORD_FIELD);
        assert_eq!(cut.chars().count(), 64);
    }

    #[test]
    fn build_activity_caps_all_fields_at_128_and_selects_image_priority() {
        let settings = DiscordSettings {
            show_album_art: true,
            show_timestamps: true,
            custom_large_image: "https://custom/img.gif".into(),
            ..Default::default()
        };
        let long_song = "S".repeat(120);
        let long_lyric = "L".repeat(120);
        let act = build_activity(&ActivityParams {
            song_name: &long_song,
            song_author: "Artist",
            album_title: "Album",
            lyrics_text: &long_lyric,
            lyrics_lines: &[],
            has_lyrics: true,
            image_url: "https://album/art.jpg",
            progress_ms: 10_000,
            duration_ms: 180_000,
            now_ms: 1_000_000,
            settings: &settings,
        });

        for field in ["name", "details", "state"] {
            let s = act[field].as_str().unwrap();
            assert!(utf16_len(s) <= MAX_DISCORD_FIELD, "{field} exceeded 128");
        }
        assert_eq!(act["assets"]["large_image"], "https://custom/img.gif");
        assert_eq!(act["timestamps"]["start"], 990_000);
        assert_eq!(act["timestamps"]["end"], 1_170_000);

        let no_custom = DiscordSettings {
            show_album_art: true,
            custom_large_image: String::new(),
            ..Default::default()
        };
        let act2 = build_activity(&ActivityParams {
            song_name: "Song",
            song_author: "Artist",
            album_title: "Album",
            lyrics_text: "",
            lyrics_lines: &[],
            has_lyrics: false,
            image_url: "https://album/art.jpg",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 1_000,
            settings: &no_custom,
        });
        assert_eq!(act2["state"], NO_LYRICS_FALLBACK);
        assert_eq!(act2["assets"]["large_image"], "https://album/art.jpg");

        let no_art = DiscordSettings {
            show_album_art: false,
            custom_large_image: String::new(),
            ..Default::default()
        };
        let act3 = build_activity(&ActivityParams {
            song_name: "Song",
            song_author: "Artist",
            album_title: "Album",
            lyrics_text: "hi",
            lyrics_lines: &[],
            has_lyrics: true,
            image_url: "https://album/art.jpg",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 1_000,
            settings: &no_art,
        });
        assert_eq!(act3["assets"]["large_image"], "spotify");
    }

    #[test]
    fn lyric_budget_accounts_for_template_fixed_text() {
        let fmt = DiscordFormatSettings {
            name: "{song_name} - {lyrics}".into(),
            details: "{song_name} - {song_author}".into(),
            state: "{lyrics}".into(),
        };
        let budget = lyric_budgets_for_settings(&fmt, "Hello World", "Artist", "").all_lyrics;
        assert!(budget < MAX_DISCORD_FIELD);
        assert!(budget >= 110);
    }

    #[test]
    fn split_lines_balanced_handles_1_2_3_4_lines_and_caps_utf16() {
        assert_eq!(
            split_lines_balanced(&["only line"], " · ", 128, 128),
            ("only line".into(), None)
        );
        assert_eq!(
            split_lines_balanced(&["first line", "second line"], " · ", 128, 128),
            ("first line".into(), Some("second line".into()))
        );
        let (t3, b3) = split_lines_balanced(
            &["hi", "yo", "this is a much longer ending"],
            " · ",
            128,
            128,
        );
        assert_eq!(t3, "hi · yo");
        assert_eq!(b3.as_deref(), Some("this is a much longer ending"));

        let (t4, b4) = split_lines_balanced(&["one", "two", "three", "four"], ", ", 128, 128);
        assert_eq!(t4, "one, two");
        assert_eq!(b4.as_deref(), Some("three, four"));

        let long_a = "A".repeat(150);
        let long_b = "B".repeat(150);
        let (tc, bc) = split_lines_balanced(&[&long_a, &long_b], ", ", 128, 128);
        assert_eq!(utf16_len(&tc), 128);
        assert_eq!(utf16_len(bc.as_deref().unwrap()), 128);
    }

    #[test]
    fn album_template_variable_substitutes_cleanly() {
        let ctx = TemplateContext {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album: "Art Angels",
            ..Default::default()
        };
        assert_eq!(format_template_ctx("{album}", &ctx), "Art Angels");
        assert_eq!(
            format_template_ctx("{song_name} — {album}", &ctx),
            "Kill V. Maim — Art Angels"
        );
    }

    #[test]
    fn one_line_keeps_details_and_uses_album_or_omits_when_empty() {
        let cfg = default_cfg();
        let act = build_activity(&ActivityParams {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album_title: "Art Angels",
            lyrics_text: "Single line",
            lyrics_lines: &["Single line"],
            has_lyrics: true,
            image_url: "https://example.com/art.jpg",
            progress_ms: 5000,
            duration_ms: 180_000,
            now_ms: 1_000_000,
            settings: &cfg,
        });
        assert_eq!(act["status_display_type"], STATUS_DISPLAY_NAME);
        assert_eq!(act["name"], "Kill V. Maim — Single line");
        assert_eq!(act["details"], "Kill V. Maim — Michi Mochievee");
        assert_eq!(act["state"], "Single line");
        assert_eq!(act["assets"]["large_text"], "Art Angels");

        let act_no_alb = build_activity(&ActivityParams {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album_title: "",
            lyrics_text: "Single line",
            lyrics_lines: &["Single line"],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert!(act_no_alb["assets"].get("large_text").is_none());
    }

    #[test]
    fn two_short_lines_stack_in_state_and_large_text() {
        let cfg = default_cfg();
        let act = build_activity(&ActivityParams {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album_title: "Art Angels",
            lyrics_text: "",
            lyrics_lines: &["Italiana mobster", "looking so precious, uh"],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(
            act["name"],
            "Kill V. Maim — Italiana mobster, looking so precious, uh"
        );
        assert_eq!(act["details"], "Kill V. Maim — Michi Mochievee");
        assert_eq!(act["state"], "Italiana mobster");
        assert_eq!(act["assets"]["large_text"], "looking so precious, uh");
    }

    #[test]
    fn two_long_lines_fit_within_128_each() {
        let cfg = default_cfg();
        let l1 = "I got friends in high places who keep telling me everything is going to turn out just fine tonight";
        let l2 = "I got in a fight with my own shadow right outside the neon diner before the rain started pouring down";
        let act = build_activity(&ActivityParams {
            song_name: "Track",
            song_author: "Artist",
            album_title: "Album",
            lyrics_text: "",
            lyrics_lines: &[l1, l2],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(act["state"], l1);
        assert_eq!(act["assets"]["large_text"], l2);
        assert!(utf16_len(act["state"].as_str().unwrap()) <= MAX_DISCORD_FIELD);
        assert!(utf16_len(act["assets"]["large_text"].as_str().unwrap()) <= MAX_DISCORD_FIELD);

        let over1 = "X".repeat(150);
        let over2 = "Y".repeat(150);
        let act_over = build_activity(&ActivityParams {
            song_name: "Track",
            song_author: "Artist",
            album_title: "Album",
            lyrics_text: "",
            lyrics_lines: &[&over1, &over2],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(utf16_len(act_over["state"].as_str().unwrap()), MAX_DISCORD_FIELD);
        assert_eq!(
            utf16_len(act_over["assets"]["large_text"].as_str().unwrap()),
            MAX_DISCORD_FIELD
        );
    }

    #[test]
    fn four_fast_lines_balance_two_plus_two() {
        let cfg = default_cfg();
        let act = build_activity(&ActivityParams {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album_title: "Art Angels",
            lyrics_text: "",
            lyrics_lines: &["Line one", "Line two", "Line three", "Line four"],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(act["details"], "Kill V. Maim — Michi Mochievee");
        assert_eq!(act["state"], "Line one, Line two");
        assert_eq!(act["assets"]["large_text"], "Line three, Line four");
        assert!(utf16_len(act["state"].as_str().unwrap()) <= MAX_DISCORD_FIELD);
        assert!(utf16_len(act["assets"]["large_text"].as_str().unwrap()) <= MAX_DISCORD_FIELD);
    }

    #[test]
    fn instrumental_and_paused_use_album_or_omit_large_text() {
        let cfg = default_cfg();
        let act_gap = build_activity(&ActivityParams {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album_title: "Art Angels",
            lyrics_text: INSTRUMENTAL_TEXT,
            lyrics_lines: &[],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(act_gap["state"], INSTRUMENTAL_TEXT);
        assert_eq!(act_gap["assets"]["large_text"], "Art Angels");

        let act_paused_no_album = build_activity(&ActivityParams {
            song_name: "Kill V. Maim",
            song_author: "Michi Mochievee",
            album_title: "",
            lyrics_text: "⏸ Paused",
            lyrics_lines: &[],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(act_paused_no_album["state"], "⏸ Paused");
        assert!(act_paused_no_album["assets"].get("large_text").is_none());
    }

    #[test]
    fn lyric_1_works_in_name_without_overwriting_details() {
        let cfg = DiscordSettings {
            format: DiscordFormatSettings {
                name: "{song_name} - {lyric_1}".into(),
                details: "{song_name} - {song_author}".into(),
                state: "{lyrics}".into(),
            },
            ..Default::default()
        };
        let act = build_activity(&ActivityParams {
            song_name: "Gourmet",
            song_author: "Young Multi",
            album_title: "Gourmet",
            lyrics_text: "",
            lyrics_lines: &["Pierwszy", "Drugi"],
            has_lyrics: true,
            image_url: "",
            progress_ms: 0,
            duration_ms: 0,
            now_ms: 0,
            settings: &cfg,
        });
        assert_eq!(act["name"], "Gourmet - Pierwszy");
        assert_eq!(act["details"], "Gourmet - Young Multi");
        assert_eq!(act["state"], "Pierwszy");
        assert_eq!(act["assets"]["large_text"], "Drugi");
    }
}
