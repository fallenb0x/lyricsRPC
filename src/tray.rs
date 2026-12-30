use crate::discord_ipc::IpcCommand;
use crate::settings::DiscordSettingsPatch;
use crate::state::AppState;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn shutdown_app(app: &AppHandle, state: &AppState) {
    state.shutdown_notify.notify_waiters();
    state.win_mgr.close_all_aux_windows(app, state);
    let _ = state.ipc_tx.send(IpcCommand::ClearActivity);
    let _ = state.ipc_tx.send(IpcCommand::Shutdown);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(220)).await;
        handle.exit(0);
    });
}

pub fn build_tray(app: &AppHandle, state: AppState) -> tauri::Result<()> {
    let initial = state
        .settings
        .try_read()
        .map(|m| m.settings.clone())
        .unwrap_or_default();
    let initial_autostart = state.is_autostart_enabled();

    let open_item = MenuItem::with_id(app, "open", "Otwórz LyricsRPC", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let mini_item = CheckMenuItem::with_id(
        app,
        "mini",
        "Mini Player",
        true,
        initial.mini.enabled,
        None::<&str>,
    )?;
    let mini_lock_item = CheckMenuItem::with_id(
        app,
        "mini_lock",
        "Zablokuj Mini Player",
        true,
        initial.mini.locked,
        None::<&str>,
    )?;
    let overlay_item = CheckMenuItem::with_id(
        app,
        "overlay",
        "Nakładka z tekstem (Overlay)",
        true,
        initial.overlay.enabled,
        None::<&str>,
    )?;
    let overlay_lock_item = CheckMenuItem::with_id(
        app,
        "overlay_lock",
        "Zablokuj Overlay (click-through)",
        true,
        initial.overlay.locked,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let rpc_item = CheckMenuItem::with_id(
        app,
        "rpc",
        "Status Discord RPC",
        true,
        initial.discord.enabled,
        None::<&str>,
    )?;
    let autostart_item = CheckMenuItem::with_id(
        app,
        "autostart",
        "Uruchamiaj z systemem Windows",
        true,
        initial_autostart,
        None::<&str>,
    )?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let exit_item = MenuItem::with_id(app, "exit", "Wyłącz", true, None::<&str>)?;

    if let Ok(mut handles) = state.tray.write() {
        handles.autostart = Some(autostart_item.clone());
        handles.rpc = Some(rpc_item.clone());
        handles.mini = Some(mini_item.clone());
        handles.mini_lock = Some(mini_lock_item.clone());
        handles.overlay = Some(overlay_item.clone());
        handles.overlay_lock = Some(overlay_lock_item.clone());
    }

    let menu = Menu::with_items(
        app,
        &[
            &open_item,
            &sep1,
            &mini_item,
            &mini_lock_item,
            &overlay_item,
            &overlay_lock_item,
            &sep2,
            &rpc_item,
            &autostart_item,
            &sep3,
            &exit_item,
        ],
    )?;

    let st = state.clone();
    let mut builder = TrayIconBuilder::with_id("lyricsrpc")
        .tooltip("LyricsRPC")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app_handle, event| {
            let st = st.clone();
            match event.id.as_ref() {
                "open" => show_main_window(app_handle),
                "mini" => {
                    tauri::async_runtime::spawn(async move {
                        let cur = st.settings.read().await.settings.mini.enabled;
                        st.toggle_mini(!cur).await;
                    });
                }
                "mini_lock" => {
                    tauri::async_runtime::spawn(async move {
                        let cur = st.settings.read().await.settings.mini.locked;
                        st.set_mini_locked(!cur).await;
                    });
                }
                "overlay" => {
                    tauri::async_runtime::spawn(async move {
                        let cur = st.settings.read().await.settings.overlay.enabled;
                        st.toggle_overlay(!cur).await;
                    });
                }
                "overlay_lock" => {
                    tauri::async_runtime::spawn(async move {
                        let cur = st.settings.read().await.settings.overlay.locked;
                        st.set_overlay_locked(!cur).await;
                    });
                }
                "rpc" => {
                    tauri::async_runtime::spawn(async move {
                        let cur = st.settings.read().await.settings.discord.enabled;
                        st.apply_discord_patch(DiscordSettingsPatch {
                            enabled: Some(!cur),
                            ..Default::default()
                        })
                        .await;
                    });
                }
                "autostart" => {
                    let target = !st.is_autostart_enabled();
                    if let Err(e) = st.set_autostart_enabled(target) {
                        crate::log::info(&format!("Tray autostart toggle failed: {e}"));
                    }
                }
                "exit" => shutdown_app(app_handle, &st),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    let _tray = builder.build(app)?;
    crate::log::info("System tray initialized");
    Ok(())
}
