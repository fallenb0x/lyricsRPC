use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

fn default_port() -> u16 {
    8999
}

fn default_true() -> bool {
    true
}

fn default_format_name() -> String {
    "{song_name} — {lyrics}".to_string()
}

fn default_format_details() -> String {
    "{song_name} — {song_author}".to_string()
}

fn default_format_state() -> String {
    "{lyrics}".to_string()
}

fn default_instrumental_text() -> String {
    "♪ • • • ♪".to_string()
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_accent_color() -> String {
    "#1db954".to_string()
}

fn default_performance_mode() -> String {
    "auto".to_string()
}

fn default_overlay_font_size() -> i64 {
    30
}

fn default_overlay_opacity() -> i64 {
    100
}

fn default_overlay_align() -> String {
    "center".to_string()
}

fn default_hotkey_overlay() -> String {
    "ctrl+shift+f9".to_string()
}

fn default_hotkey_mini() -> String {
    "ctrl+shift+f10".to_string()
}

fn default_hotkey_toggle_rpc() -> String {
    "ctrl+shift+f11".to_string()
}

fn default_hotkey_skip() -> String {
    "ctrl+shift+f12".to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFormatSettings {
    #[serde(default = "default_format_name")]
    pub name: String,
    #[serde(default = "default_format_details")]
    pub details: String,
    #[serde(default = "default_format_state")]
    pub state: String,
}

impl Default for DiscordFormatSettings {
    fn default() -> Self {
        Self {
            name: default_format_name(),
            details: default_format_details(),
            state: default_format_state(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordSettings {
    #[serde(default)]
    pub client_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub show_timestamps: bool,
    #[serde(default = "default_true")]
    pub show_album_art: bool,
    #[serde(default)]
    pub custom_large_image: String,
    #[serde(default)]
    pub format: DiscordFormatSettings,
    #[serde(default = "default_instrumental_text")]
    pub instrumental_text: String,
    #[serde(default)]
    pub show_paused_status: bool,
    #[serde(default)]
    pub blacklist: Vec<String>,
}

impl Default for DiscordSettings {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            enabled: true,
            show_timestamps: true,
            show_album_art: true,
            custom_large_image: String::new(),
            format: DiscordFormatSettings::default(),
            instrumental_text: default_instrumental_text(),
            show_paused_status: false,
            blacklist: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSettings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_true")]
    pub album_tint: bool,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_size_boost: i64,
    #[serde(default = "default_performance_mode")]
    pub performance_mode: String,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            accent_color: default_accent_color(),
            album_tint: true,
            font_family: String::new(),
            font_size_boost: 0,
            performance_mode: default_performance_mode(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingSettings {
    #[serde(default)]
    pub global_offset_ms: i64,
    #[serde(default)]
    pub track_offsets: HashMap<String, i64>,
}

impl TimingSettings {
    pub fn effective_offset_ms(&self, song_key: &str) -> i64 {
        let track = if !song_key.is_empty() {
            self.track_offsets.get(song_key).copied()
        } else {
            None
        };
        track.unwrap_or(self.global_offset_ms).clamp(-5000, 5000)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "default_true")]
    pub fade_on_idle: bool,
    #[serde(default)]
    pub geometry: String,
}

impl Default for MiniSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            locked: false,
            fade_on_idle: true,
            geometry: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub locked: bool,
    #[serde(default = "default_true")]
    pub show_next_line: bool,
    #[serde(default = "default_overlay_font_size")]
    pub font_size: i64,
    #[serde(default = "default_overlay_opacity")]
    pub opacity: i64,
    #[serde(default = "default_overlay_align")]
    pub align: String,
    #[serde(default)]
    pub geometry: String,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            locked: true,
            show_next_line: true,
            font_size: default_overlay_font_size(),
            opacity: default_overlay_opacity(),
            align: default_overlay_align(),
            geometry: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeySettings {
    #[serde(default)]
    pub overlay_enabled: bool,
    #[serde(default = "default_hotkey_overlay")]
    pub overlay: String,
    #[serde(default)]
    pub mini_enabled: bool,
    #[serde(default = "default_hotkey_mini")]
    pub mini: String,
    #[serde(default)]
    pub toggle_rpc_enabled: bool,
    #[serde(default = "default_hotkey_toggle_rpc")]
    pub toggle_rpc: String,
    #[serde(default)]
    pub skip_enabled: bool,
    #[serde(default = "default_hotkey_skip")]
    pub skip: String,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            overlay_enabled: false,
            overlay: default_hotkey_overlay(),
            mini_enabled: false,
            mini: default_hotkey_mini(),
            toggle_rpc_enabled: false,
            toggle_rpc: default_hotkey_toggle_rpc(),
            skip_enabled: false,
            skip: default_hotkey_skip(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_true")]
    pub open_browser_on_start: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub setup_completed: bool,
    #[serde(default)]
    pub hotkeys_enabled: bool,
    #[serde(default)]
    pub discord: DiscordSettings,
    #[serde(default)]
    pub ui: UiSettings,
    #[serde(default)]
    pub timing: TimingSettings,
    #[serde(default)]
    pub mini: MiniSettings,
    #[serde(default)]
    pub overlay: OverlaySettings,
    #[serde(default)]
    pub hotkeys: HotkeySettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            port: default_port(),
            open_browser_on_start: true,
            minimize_to_tray: true,
            setup_completed: false,
            hotkeys_enabled: false,
            discord: DiscordSettings::default(),
            ui: UiSettings::default(),
            timing: TimingSettings::default(),
            mini: MiniSettings::default(),
            overlay: OverlaySettings::default(),
            hotkeys: HotkeySettings::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFormatPatch {
    pub name: Option<String>,
    pub details: Option<String>,
    pub state: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordSettingsPatch {
    pub client_id: Option<String>,
    pub enabled: Option<bool>,
    pub show_timestamps: Option<bool>,
    pub show_album_art: Option<bool>,
    pub custom_large_image: Option<String>,
    pub format: Option<DiscordFormatPatch>,
    pub instrumental_text: Option<String>,
    pub show_paused_status: Option<bool>,
    pub blacklist: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSettingsPatch {
    pub theme: Option<String>,
    pub accent_color: Option<String>,
    pub album_tint: Option<bool>,
    pub font_family: Option<String>,
    pub font_size_boost: Option<i64>,
    pub performance_mode: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingSettingsPatch {
    pub global_offset_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniSettingsPatch {
    pub enabled: Option<bool>,
    pub locked: Option<bool>,
    pub fade_on_idle: Option<bool>,
    pub geometry: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySettingsPatch {
    pub enabled: Option<bool>,
    pub locked: Option<bool>,
    pub show_next_line: Option<bool>,
    pub font_size: Option<i64>,
    pub opacity: Option<i64>,
    pub align: Option<String>,
    pub geometry: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeySettingsPatch {
    pub overlay_enabled: Option<bool>,
    pub overlay: Option<String>,
    pub mini_enabled: Option<bool>,
    pub mini: Option<String>,
    pub toggle_rpc_enabled: Option<bool>,
    pub toggle_rpc: Option<String>,
    pub skip_enabled: Option<bool>,
    pub skip: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsPatch {
    pub setup_completed: Option<bool>,
    pub hotkeys_enabled: Option<bool>,
    pub discord: Option<DiscordSettingsPatch>,
    pub ui: Option<UiSettingsPatch>,
    pub timing: Option<TimingSettingsPatch>,
    pub mini: Option<MiniSettingsPatch>,
    pub overlay: Option<OverlaySettingsPatch>,
    pub hotkeys: Option<HotkeySettingsPatch>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ApplyEffects {
    pub client_id_changed: bool,
    pub hotkeys_changed: bool,
    pub mini_changed: bool,
    pub overlay_changed: bool,
}

pub struct SettingsManager {
    file_path: PathBuf,
    pub settings: AppSettings,
    pub version: u64,
}

impl SettingsManager {
    pub fn new(file_path: Option<PathBuf>) -> Self {
        let resolved = file_path.unwrap_or_else(resolve_settings_path);
        let mut mgr = Self {
            file_path: resolved,
            settings: AppSettings::default(),
            version: 1,
        };
        mgr.load();
        mgr
    }

    pub fn new_with_migration(target_path: PathBuf, migrate_from: Option<PathBuf>) -> Self {
        let mut mgr = Self {
            file_path: target_path,
            settings: AppSettings::default(),
            version: 1,
        };
        if mgr.file_path.exists() {
            mgr.load();
            return mgr;
        }
        if let Some(legacy_path) = migrate_from.filter(|p| p.is_file()) {
            match fs::read_to_string(&legacy_path) {
                Ok(raw) => match serde_json::from_str::<AppSettings>(&raw) {
                    Ok(parsed) => {
                        mgr.settings = parsed;
                        if mgr.settings.port == 0 {
                            mgr.settings.port = default_port();
                        }
                        crate::log::info(&format!(
                            "Migrated settings from {} to {}",
                            legacy_path.display(),
                            mgr.file_path.display()
                        ));
                    }
                    Err(e) => {
                        crate::log::info(&format!(
                            "Failed to parse legacy settings {}: {e}",
                            legacy_path.display()
                        ));
                    }
                },
                Err(e) => {
                    crate::log::info(&format!(
                        "Failed to read legacy settings {}: {e}",
                        legacy_path.display()
                    ));
                }
            }
        }
        mgr.save_without_bump();
        mgr
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    pub fn load(&mut self) {
        if self.file_path.exists() {
            match fs::read_to_string(&self.file_path) {
                Ok(raw) => match serde_json::from_str::<AppSettings>(&raw) {
                    Ok(parsed) => {
                        self.settings = parsed;
                        if self.settings.port == 0 {
                            self.settings.port = default_port();
                        }
                    }
                    Err(e) => {
                        crate::log::info(&format!(
                            "Failed to parse {}: {e}",
                            self.file_path.display()
                        ));
                    }
                },
                Err(e) => {
                    crate::log::info(&format!(
                        "Failed to read {}: {e}",
                        self.file_path.display()
                    ));
                }
            }
        } else {
            self.save_without_bump();
        }
    }

    pub fn save(&mut self) {
        self.version = self.version.saturating_add(1);
        self.save_without_bump();
    }

    fn save_without_bump(&self) {
        if let Some(parent) = self.file_path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                let _ = fs::create_dir_all(parent);
            }
        }
        match serde_json::to_string_pretty(&self.settings) {
            Ok(json) => {
                if let Err(e) = fs::write(&self.file_path, json) {
                    crate::log::info(&format!(
                        "Failed to write {}: {e}",
                        self.file_path.display()
                    ));
                }
            }
            Err(e) => {
                crate::log::info(&format!("Failed to serialize settings: {e}"));
            }
        }
    }

    pub fn update_discord(&mut self, patch: DiscordSettingsPatch) -> bool {
        let client_id_changed = self.apply_discord_inner(patch);
        self.save();
        client_id_changed
    }

    fn apply_discord_inner(&mut self, patch: DiscordSettingsPatch) -> bool {
        let mut client_id_changed = false;

        if let Some(cid) = patch.client_id {
            let trimmed = cid.trim().to_string();
            if self.settings.discord.client_id != trimmed {
                self.settings.discord.client_id = trimmed;
                client_id_changed = true;
            }
        }
        if let Some(enabled) = patch.enabled {
            self.settings.discord.enabled = enabled;
        }
        if let Some(show_ts) = patch.show_timestamps {
            self.settings.discord.show_timestamps = show_ts;
        }
        if let Some(show_art) = patch.show_album_art {
            self.settings.discord.show_album_art = show_art;
        }
        if let Some(custom_img) = patch.custom_large_image {
            self.settings.discord.custom_large_image = custom_img.trim().to_string();
        }
        if let Some(fmt) = patch.format {
            if let Some(name) = fmt.name {
                self.settings.discord.format.name = name;
            }
            if let Some(details) = fmt.details {
                self.settings.discord.format.details = details;
            }
            if let Some(state) = fmt.state {
                self.settings.discord.format.state = state;
            }
        }
        if let Some(instr) = patch.instrumental_text {
            let trimmed = instr.trim();
            self.settings.discord.instrumental_text = if trimmed.is_empty() {
                default_instrumental_text()
            } else {
                trimmed.to_string()
            };
        }
        if let Some(paused) = patch.show_paused_status {
            self.settings.discord.show_paused_status = paused;
        }
        if let Some(list) = patch.blacklist {
            self.settings.discord.blacklist = list
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }

        client_id_changed
    }

    pub fn apply_patch(&mut self, patch: AppSettingsPatch) -> ApplyEffects {
        let mut effects = ApplyEffects::default();

        if let Some(v) = patch.setup_completed {
            self.settings.setup_completed = v;
        }
        if let Some(v) = patch.hotkeys_enabled {
            self.settings.hotkeys_enabled = v;
            effects.hotkeys_changed = true;
        }

        if let Some(d) = patch.discord {
            effects.client_id_changed = self.apply_discord_inner(d);
        }
        if let Some(u) = patch.ui {
            if let Some(theme) = u.theme {
                self.settings.ui.theme = if theme == "light" { "light" } else { "dark" }.to_string();
            }
            if let Some(accent) = u.accent_color {
                let a = accent.trim();
                if a.starts_with('#') && (a.len() == 7 || a.len() == 4) {
                    self.settings.ui.accent_color = a.to_string();
                }
            }
            if let Some(tint) = u.album_tint {
                self.settings.ui.album_tint = tint;
            }
            if let Some(font) = u.font_family {
                self.settings.ui.font_family = font.trim().to_string();
            }
            if let Some(boost) = u.font_size_boost {
                self.settings.ui.font_size_boost = boost.clamp(-4, 12);
            }
            if let Some(perf) = u.performance_mode {
                self.settings.ui.performance_mode = match perf.as_str() {
                    "smooth" | "fast" | "auto" => perf,
                    _ => "auto".to_string(),
                };
            }
        }
        if let Some(t) = patch.timing {
            if let Some(ms) = t.global_offset_ms {
                self.settings.timing.global_offset_ms = ms.clamp(-5000, 5000);
            }
        }
        if let Some(m) = patch.mini {
            effects.mini_changed = true;
            if let Some(v) = m.enabled {
                self.settings.mini.enabled = v;
            }
            if let Some(v) = m.locked {
                self.settings.mini.locked = v;
            }
            if let Some(v) = m.fade_on_idle {
                self.settings.mini.fade_on_idle = v;
            }
            if let Some(v) = m.geometry {
                self.settings.mini.geometry = v;
            }
        }
        if let Some(o) = patch.overlay {
            effects.overlay_changed = true;
            if let Some(v) = o.enabled {
                self.settings.overlay.enabled = v;
            }
            if let Some(v) = o.locked {
                self.settings.overlay.locked = v;
            }
            if let Some(v) = o.show_next_line {
                self.settings.overlay.show_next_line = v;
            }
            if let Some(v) = o.font_size {
                self.settings.overlay.font_size = v.clamp(16, 72);
            }
            if let Some(v) = o.opacity {
                self.settings.overlay.opacity = v.clamp(20, 100);
            }
            if let Some(v) = o.align {
                self.settings.overlay.align = match v.as_str() {
                    "left" | "center" | "right" => v,
                    _ => "center".to_string(),
                };
            }
            if let Some(v) = o.geometry {
                self.settings.overlay.geometry = v;
            }
        }
        if let Some(h) = patch.hotkeys {
            effects.hotkeys_changed = true;
            if let Some(v) = h.overlay_enabled {
                self.settings.hotkeys.overlay_enabled = v;
            }
            if let Some(v) = h.overlay {
                self.settings.hotkeys.overlay = v.trim().to_string();
            }
            if let Some(v) = h.mini_enabled {
                self.settings.hotkeys.mini_enabled = v;
            }
            if let Some(v) = h.mini {
                self.settings.hotkeys.mini = v.trim().to_string();
            }
            if let Some(v) = h.toggle_rpc_enabled {
                self.settings.hotkeys.toggle_rpc_enabled = v;
            }
            if let Some(v) = h.toggle_rpc {
                self.settings.hotkeys.toggle_rpc = v.trim().to_string();
            }
            if let Some(v) = h.skip_enabled {
                self.settings.hotkeys.skip_enabled = v;
            }
            if let Some(v) = h.skip {
                self.settings.hotkeys.skip = v.trim().to_string();
            }
        }

        self.save();
        effects
    }

    pub fn set_track_offset(&mut self, song_key: &str, offset_ms: i64) {
        if song_key.trim().is_empty() {
            return;
        }
        self.settings
            .timing
            .track_offsets
            .insert(song_key.to_string(), offset_ms.clamp(-5000, 5000));
        self.save();
    }

    pub fn clear_track_offset(&mut self, song_key: &str) {
        if self.settings.timing.track_offsets.remove(song_key).is_some() {
            self.save();
        }
    }
}

pub fn resolve_settings_path() -> PathBuf {
    let cwd_path = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("settings.json");

    if cwd_path.exists() {
        return cwd_path;
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let beside_exe = exe_dir.join("settings.json");
            if beside_exe.exists() {
                return beside_exe;
            }
            if let Some(parent_dir) = exe_dir.parent() {
                let parent_path = parent_dir.join("settings.json");
                if parent_path.exists() {
                    return parent_path;
                }
            }
        }
    }

    cwd_path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_settings_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lyricsrpc-settings-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let _ = fs::create_dir_all(&dir);
        dir.join("settings.json")
    }

    #[test]
    fn legacy_settings_with_extra_keys_deserialize_cleanly() {
        let raw = r#"{
  "port": 8999,
  "openBrowserOnStart": true,
  "minimizeToTray": true,
  "mini": {
    "captureVisible": true
  },
  "discord": {
    "clientId": "1234567890",
    "enabled": true,
    "showTimestamps": true,
    "showAlbumArt": true,
    "customLargeImage": "https://example.com/art.gif",
    "lineJoinMode": "auto",
    "lyricsLayout": "stacked",
    "discordStackedMode": "stateAndLargeText",
    "maxGroupLines": 4,
    "joinSeparator": " · ",
    "largeTextFallback": "{album}",
    "format": {
      "name": "{song_name} - {lyrics}",
      "details": "{song_name} - {song_author}",
      "state": "{lyrics}"
    }
  }
}"#;
        let parsed: AppSettings = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.port, 8999);
        assert!(parsed.open_browser_on_start);
        assert!(parsed.minimize_to_tray);
        assert_eq!(parsed.discord.client_id, "1234567890");
        assert!(parsed.discord.enabled);
        assert!(parsed.discord.show_timestamps);
        assert!(parsed.discord.show_album_art);
        assert_eq!(parsed.discord.custom_large_image, "https://example.com/art.gif");
        assert_eq!(parsed.discord.format.name, "{song_name} - {lyrics}");
        assert_eq!(parsed.discord.format.details, "{song_name} - {song_author}");
        assert_eq!(parsed.discord.format.state, "{lyrics}");

        let re_encoded: serde_json::Value = serde_json::to_value(&parsed).unwrap();
        assert!(re_encoded.get("openBrowserOnStart").is_some());
        assert!(re_encoded.get("minimizeToTray").is_some());
        assert!(re_encoded["discord"].get("clientId").is_some());
        assert!(re_encoded["discord"].get("showTimestamps").is_some());
        assert!(re_encoded["discord"].get("showAlbumArt").is_some());
        assert!(re_encoded["discord"].get("customLargeImage").is_some());
    }

    #[test]
    fn partial_json_fills_missing_defaults() {
        let partial = r#"{ "discord": { "clientId": "42", "enabled": false } }"#;
        let parsed: AppSettings = serde_json::from_str(partial).unwrap();
        assert_eq!(parsed.port, 8999);
        assert!(parsed.open_browser_on_start);
        assert!(parsed.minimize_to_tray);
        assert_eq!(parsed.discord.client_id, "42");
        assert!(!parsed.discord.enabled);
        assert!(parsed.discord.show_timestamps);
        assert_eq!(parsed.discord.format.name, "{song_name} — {lyrics}");
        assert_eq!(parsed.discord.format.details, "{song_name} — {song_author}");
        assert_eq!(parsed.discord.format.state, "{lyrics}");
    }

    #[test]
    fn onboarding_and_hotkeys_default_off() {
        let legacy = r#"{ "discord": { "clientId": "123456" } }"#;
        let parsed: AppSettings = serde_json::from_str(legacy).unwrap();
        assert!(!parsed.setup_completed);
        assert!(!parsed.hotkeys_enabled);
        assert!(!parsed.hotkeys.overlay_enabled);
        assert!(!parsed.hotkeys.mini_enabled);
        assert!(!parsed.hotkeys.toggle_rpc_enabled);
        assert!(!parsed.hotkeys.skip_enabled);
        assert_eq!(parsed.hotkeys.overlay, "ctrl+shift+f9");
        assert_eq!(parsed.hotkeys.mini, "ctrl+shift+f10");
        assert_eq!(parsed.hotkeys.toggle_rpc, "ctrl+shift+f11");
        assert_eq!(parsed.hotkeys.skip, "ctrl+shift+f12");
    }

    #[test]
    fn patch_preserves_unspecified_fields_and_saves() {
        let path = temp_settings_path("patch");
        let mut mgr = SettingsManager::new(Some(path.clone()));
        assert!(path.exists());
        let initial_ver = mgr.version;

        let changed = mgr.update_discord(DiscordSettingsPatch {
            client_id: Some(" 999 ".into()),
            enabled: Some(false),
            ..Default::default()
        });
        assert!(changed);
        assert_eq!(mgr.version, initial_ver + 1);

        let changed2 = mgr.update_discord(DiscordSettingsPatch {
            format: Some(DiscordFormatPatch {
                state: Some("♪ {lyrics}".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!changed2);
        assert_eq!(mgr.settings.discord.client_id, "999");
        assert!(!mgr.settings.discord.enabled);
        assert_eq!(mgr.settings.discord.format.name, "{song_name} — {lyrics}");
        assert_eq!(mgr.settings.discord.format.state, "♪ {lyrics}");

        let reloaded = SettingsManager::new(Some(path.clone()));
        assert_eq!(reloaded.settings, mgr.settings);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migrates_legacy_portable_settings_into_user_config_dir() {
        let legacy_path = temp_settings_path("legacy-src");
        let target_path = temp_settings_path("legacy-dst");
        let _ = fs::remove_file(&target_path);

        let legacy_json = r#"{
  "port": 9123,
  "openBrowserOnStart": false,
  "minimizeToTray": true,
  "mini": {
    "captureVisible": true
  },
  "discord": {
    "clientId": "777888999",
    "enabled": false,
    "showTimestamps": false,
    "showAlbumArt": true,
    "customLargeImage": "https://cdn.example/cover.png",
    "format": {
      "name": "{song_name}",
      "details": "{song_author}",
      "state": "♪ {lyrics}"
    }
  }
}"#;
        fs::write(&legacy_path, legacy_json).unwrap();

        let mgr = SettingsManager::new_with_migration(target_path.clone(), Some(legacy_path.clone()));
        assert!(target_path.exists());
        assert_eq!(mgr.settings.port, 9123);
        assert!(!mgr.settings.open_browser_on_start);
        assert!(mgr.settings.minimize_to_tray);
        assert_eq!(mgr.settings.discord.client_id, "777888999");
        assert!(!mgr.settings.discord.enabled);
        assert!(!mgr.settings.discord.show_timestamps);
        assert!(mgr.settings.discord.show_album_art);
        assert_eq!(mgr.settings.discord.custom_large_image, "https://cdn.example/cover.png");
        assert_eq!(mgr.settings.discord.format.name, "{song_name}");
        assert_eq!(mgr.settings.discord.format.details, "{song_author}");
        assert_eq!(mgr.settings.discord.format.state, "♪ {lyrics}");

        let reloaded = SettingsManager::new(Some(target_path.clone()));
        assert_eq!(reloaded.settings, mgr.settings);

        let _ = fs::remove_dir_all(legacy_path.parent().unwrap());
        let _ = fs::remove_dir_all(target_path.parent().unwrap());
    }
}
