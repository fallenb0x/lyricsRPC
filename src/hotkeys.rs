use crate::settings::{DiscordSettingsPatch, HotkeySettings};
use crate::smtc::SmtcCommand;
use crate::state::AppState;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(300);

fn parse_key_code(token: &str) -> Option<Code> {
    use Code::*;
    Some(match token {
        "a" => KeyA,
        "b" => KeyB,
        "c" => KeyC,
        "d" => KeyD,
        "e" => KeyE,
        "f" => KeyF,
        "g" => KeyG,
        "h" => KeyH,
        "i" => KeyI,
        "j" => KeyJ,
        "k" => KeyK,
        "l" => KeyL,
        "m" => KeyM,
        "n" => KeyN,
        "o" => KeyO,
        "p" => KeyP,
        "q" => KeyQ,
        "r" => KeyR,
        "s" => KeyS,
        "t" => KeyT,
        "u" => KeyU,
        "v" => KeyV,
        "w" => KeyW,
        "x" => KeyX,
        "y" => KeyY,
        "z" => KeyZ,
        "0" => Digit0,
        "1" => Digit1,
        "2" => Digit2,
        "3" => Digit3,
        "4" => Digit4,
        "5" => Digit5,
        "6" => Digit6,
        "7" => Digit7,
        "8" => Digit8,
        "9" => Digit9,
        "f1" => F1,
        "f2" => F2,
        "f3" => F3,
        "f4" => F4,
        "f5" => F5,
        "f6" => F6,
        "f7" => F7,
        "f8" => F8,
        "f9" => F9,
        "f10" => F10,
        "f11" => F11,
        "f12" => F12,
        "f13" => F13,
        "f14" => F14,
        "f15" => F15,
        "f16" => F16,
        "f17" => F17,
        "f18" => F18,
        "f19" => F19,
        "f20" => F20,
        "f21" => F21,
        "f22" => F22,
        "f23" => F23,
        "f24" => F24,
        "num0" | "numpad0" => Numpad0,
        "num1" | "numpad1" => Numpad1,
        "num2" | "numpad2" => Numpad2,
        "num3" | "numpad3" => Numpad3,
        "num4" | "numpad4" => Numpad4,
        "num5" | "numpad5" => Numpad5,
        "num6" | "numpad6" => Numpad6,
        "num7" | "numpad7" => Numpad7,
        "num8" | "numpad8" => Numpad8,
        "num9" | "numpad9" => Numpad9,
        "space" => Space,
        "enter" | "return" => Enter,
        "tab" => Tab,
        "esc" | "escape" => Escape,
        "backspace" => Backspace,
        "insert" | "ins" => Insert,
        "delete" | "del" => Delete,
        "home" => Home,
        "end" => End,
        "pageup" | "pgup" => PageUp,
        "pagedown" | "pgdn" => PageDown,
        "left" => ArrowLeft,
        "up" => ArrowUp,
        "right" => ArrowRight,
        "down" => ArrowDown,
        "pause" => Pause,
        "printscreen" => PrintScreen,
        "capslock" => CapsLock,
        "playpause" => MediaPlayPause,
        "nexttrack" => MediaTrackNext,
        "prevtrack" => MediaTrackPrevious,
        ";" => Semicolon,
        "=" => Equal,
        "," => Comma,
        "-" => Minus,
        "." => Period,
        "/" => Slash,
        "`" => Backquote,
        "[" => BracketLeft,
        "\\" => Backslash,
        "]" => BracketRight,
        "'" => Quote,
        _ => return None,
    })
}

fn is_letter_code(code: Code) -> bool {
    use Code::*;
    matches!(
        code,
        KeyA | KeyB
            | KeyC
            | KeyD
            | KeyE
            | KeyF
            | KeyG
            | KeyH
            | KeyI
            | KeyJ
            | KeyK
            | KeyL
            | KeyM
            | KeyN
            | KeyO
            | KeyP
            | KeyQ
            | KeyR
            | KeyS
            | KeyT
            | KeyU
            | KeyV
            | KeyW
            | KeyX
            | KeyY
            | KeyZ
    )
}

pub fn parse_combo(combo: &str) -> Result<(Modifiers, Code), String> {
    let mut mods = Modifiers::empty();
    let mut key_tokens = Vec::new();

    for raw in combo.split('+') {
        let part = raw.trim().to_lowercase().replace(' ', "");
        if part.is_empty() {
            continue;
        }
        match part.as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "windows" | "super" => mods |= Modifiers::SUPER,
            _ => key_tokens.push(part),
        }
    }

    if key_tokens.is_empty() && mods.is_empty() {
        return Err("pusty skrót".into());
    }
    if key_tokens.len() != 1 {
        return Err(format!("'{combo}' wymaga dokładnie jednego głównego klawisza"));
    }
    let Some(code) = parse_key_code(&key_tokens[0]) else {
        return Err(format!("nieznany klawisz '{}' w '{combo}'", key_tokens[0]));
    };
    if mods.is_empty() {
        return Err(format!(
            "'{combo}' wymaga co najmniej jednego modyfikatora (ctrl/alt/shift/win)"
        ));
    }
    Ok((mods, code))
}

pub fn has_polish_altgr_conflict(combo: &str) -> bool {
    let Ok((mods, code)) = parse_combo(combo) else {
        return false;
    };
    mods.contains(Modifiers::CONTROL)
        && mods.contains(Modifiers::ALT)
        && !mods.contains(Modifiers::SUPER)
        && is_letter_code(code)
}

pub fn active_bindings(
    global_enabled: bool,
    cfg: &HotkeySettings,
) -> Vec<(&'static str, &str)> {
    if !global_enabled {
        return Vec::new();
    }
    [
        ("overlay", cfg.overlay_enabled, cfg.overlay.trim()),
        ("mini", cfg.mini_enabled, cfg.mini.trim()),
        ("toggleRpc", cfg.toggle_rpc_enabled, cfg.toggle_rpc.trim()),
        ("skip", cfg.skip_enabled, cfg.skip.trim()),
    ]
    .into_iter()
    .filter(|(_, on, combo)| *on && !combo.is_empty())
    .map(|(name, _, combo)| (name, combo))
    .collect()
}

fn run_action(state: AppState, action: &'static str) {
    match action {
        "overlay" => {
            tauri::async_runtime::spawn(async move {
                let cur = state.settings.read().await.settings.overlay.enabled;
                let _ = state.toggle_overlay(!cur).await;
            });
        }
        "mini" => {
            tauri::async_runtime::spawn(async move {
                let cur = state.settings.read().await.settings.mini.enabled;
                let _ = state.toggle_mini(!cur).await;
            });
        }
        "toggleRpc" => {
            tauri::async_runtime::spawn(async move {
                let cur = state.settings.read().await.settings.discord.enabled;
                state
                    .apply_discord_patch(DiscordSettingsPatch {
                        enabled: Some(!cur),
                        ..Default::default()
                    })
                    .await;
                crate::log::info(&format!(
                    "Hotkey: Discord RPC {}",
                    if !cur { "enabled" } else { "paused" }
                ));
            });
        }
        "skip" => {
            let _ = state.smtc_tx.send(SmtcCommand::Next);
            crate::log::info("Hotkey: skip track (SMTC Next)");
        }
        _ => {}
    }
}

pub fn apply(
    app: &AppHandle,
    state: &AppState,
    enabled: bool,
    cfg: &HotkeySettings,
) -> HashMap<String, String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut errors = HashMap::new();

    let list = active_bindings(enabled, cfg);
    if list.is_empty() {
        crate::log::info("Global hotkeys disabled (0 registered)");
        return errors;
    }

    let fired: Arc<Mutex<HashMap<&'static str, Instant>>> = Default::default();
    let mut ok_list = Vec::new();

    for (name, combo) in list {
        let (mods, code) = match parse_combo(combo) {
            Ok(parsed) => parsed,
            Err(e) => {
                errors.insert(name.to_string(), e);
                continue;
            }
        };
        if has_polish_altgr_conflict(combo) {
            crate::log::info(&format!(
                "Hotkey warning: '{combo}' ({name}) may conflict with Polish AltGr characters"
            ));
        }
        let guard = Arc::clone(&fired);
        let st = state.clone();
        let res = gs.on_shortcut(Shortcut::new(Some(mods), code), move |_app, _sc, ev| {
            if ev.state != ShortcutState::Pressed {
                return;
            }
            {
                let mut map = guard.lock().unwrap();
                let now = Instant::now();
                if map
                    .get(name)
                    .is_some_and(|prev| now.duration_since(*prev) < DEBOUNCE_WINDOW)
                {
                    return;
                }
                map.insert(name, now);
            }
            run_action(st.clone(), name);
        });
        if let Err(e) = res {
            let msg = e.to_string();
            let reason = if msg.to_lowercase().contains("already") {
                format!("'{combo}' jest już zajęty przez inny program")
            } else {
                format!("'{combo}' nie mógł zostać zarejestrowany ({msg})")
            };
            errors.insert(name.to_string(), reason);
        } else {
            ok_list.push(format!("{name}={combo}"));
        }
    }

    if !ok_list.is_empty() {
        crate::log::info(&format!("Hotkeys active: {}", ok_list.join(" ")));
    }
    for (k, v) in &errors {
        crate::log::info(&format!("Hotkey '{k}' inactive: {v}"));
    }

    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_and_alias_combos() {
        let defaults = HotkeySettings::default();
        for c in [
            &defaults.overlay,
            &defaults.mini,
            &defaults.toggle_rpc,
            &defaults.skip,
        ] {
            assert!(parse_combo(c).is_ok());
            assert!(!has_polish_altgr_conflict(c));
        }
        assert_eq!(parse_combo("win+f5").unwrap(), (Modifiers::SUPER, Code::F5));
        assert_eq!(parse_combo("ctrl+numpad2").unwrap().1, Code::Numpad2);
        assert_eq!(parse_combo("alt+playpause").unwrap().1, Code::MediaPlayPause);
    }

    #[test]
    fn detects_polish_altgr_conflicts() {
        assert!(has_polish_altgr_conflict("ctrl+alt+s"));
        assert!(has_polish_altgr_conflict("Ctrl + Alt + O"));
        assert!(has_polish_altgr_conflict("ctrl+alt+n"));
        assert!(!has_polish_altgr_conflict("ctrl+shift+f9"));
        assert!(!has_polish_altgr_conflict("ctrl+alt+f9"));
        assert!(!has_polish_altgr_conflict("ctrl+shift+s"));
    }

    #[test]
    fn active_bindings_require_global_and_per_action_opt_in() {
        let defaults = HotkeySettings::default();
        assert!(active_bindings(false, &defaults).is_empty());
        assert!(active_bindings(true, &defaults).is_empty());

        let cfg = HotkeySettings {
            overlay_enabled: true,
            skip_enabled: true,
            ..Default::default()
        };
        assert!(active_bindings(false, &cfg).is_empty());
        assert_eq!(
            active_bindings(true, &cfg),
            vec![("overlay", "ctrl+shift+f9"), ("skip", "ctrl+shift+f12")]
        );
    }

    #[test]
    fn rejects_invalid_combos() {
        assert!(parse_combo("").is_err());
        assert!(parse_combo("n").is_err());
        assert!(parse_combo("ctrl+a+b").is_err());
        assert!(parse_combo("ctrl+f25").is_err());
    }
}
