use std::path::{Path, PathBuf};

pub const APP_IDENTIFIER: &str = "com.fallenb0x.lyricsrpc";
pub const AUTOSTART_APP_NAME: &str = "LyricsRPC";
pub const AUTOSTART_ARG: &str = "--autostart";

pub fn is_minimized_launch(args: &[String]) -> bool {
    args.iter()
        .any(|a| a == "--autostart" || a == "--minimized")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPaths {
    pub settings_path: PathBuf,
    pub cache_dir: PathBuf,
    pub migrated_from: Option<PathBuf>,
    pub portable: bool,
}

fn find_legacy_settings(cwd: Option<&Path>, exe_dir: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    if let Some(d) = cwd {
        let candidate = d.join("settings.json");
        if candidate.is_file() {
            return Some((candidate, d.to_path_buf()));
        }
    }
    if let Some(d) = exe_dir {
        let beside = d.join("settings.json");
        if beside.is_file() {
            return Some((beside, d.to_path_buf()));
        }
        if let Some(parent) = d.parent() {
            let parent_cfg = parent.join("settings.json");
            if parent_cfg.is_file() {
                return Some((parent_cfg, parent.to_path_buf()));
            }
        }
    }
    None
}

pub fn resolve_paths(
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    config_dir: Option<&Path>,
    local_data_dir: Option<&Path>,
) -> DataPaths {
    let is_installed = exe_dir.is_some_and(|d| d.join("uninstall.exe").is_file());
    let legacy = find_legacy_settings(cwd, exe_dir);

    let user_settings = config_dir.map(|d| d.join("settings.json"));
    let user_cache = local_data_dir.map(|d| d.join("cache"));

    if is_installed {
        if let (Some(settings_path), Some(cache_dir)) = (&user_settings, &user_cache) {
            let migrated_from = if !settings_path.is_file() {
                legacy.map(|(p, _)| p)
            } else {
                None
            };
            return DataPaths {
                settings_path: settings_path.clone(),
                cache_dir: cache_dir.clone(),
                migrated_from,
                portable: false,
            };
        }
    }

    if let Some((legacy_settings, legacy_base)) = legacy {
        return DataPaths {
            settings_path: legacy_settings,
            cache_dir: legacy_base.join("cache"),
            migrated_from: None,
            portable: true,
        };
    }

    if let (Some(settings_path), Some(cache_dir)) = (user_settings, user_cache) {
        return DataPaths {
            settings_path,
            cache_dir,
            migrated_from: None,
            portable: false,
        };
    }

    let fallback_dir = exe_dir
        .or(cwd)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    DataPaths {
        settings_path: fallback_dir.join("settings.json"),
        cache_dir: fallback_dir.join("cache"),
        migrated_from: None,
        portable: true,
    }
}

pub fn resolve_runtime_paths(
    config_dir: Option<PathBuf>,
    local_data_dir: Option<PathBuf>,
) -> DataPaths {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    let cwd = std::env::current_dir().ok();

    let cfg = config_dir.or_else(|| {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|v| PathBuf::from(v).join(APP_IDENTIFIER))
    });
    let local = local_data_dir.or_else(|| {
        std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(|v| PathBuf::from(v).join(APP_IDENTIFIER))
    });

    resolve_paths(exe_dir, cwd.as_deref(), cfg.as_deref(), local.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lyricsrpc-datadir-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn installed_mode_uses_user_dirs_and_migrates_legacy_portable_settings() {
        let exe = tmp_dir("inst-exe");
        let cwd = tmp_dir("inst-cwd");
        let cfg = tmp_dir("inst-cfg");
        let local = tmp_dir("inst-local");

        fs::write(exe.join("uninstall.exe"), b"stub").unwrap();
        let legacy = exe.join("settings.json");
        fs::write(&legacy, b"{}").unwrap();

        let paths = resolve_paths(Some(&exe), Some(&cwd), Some(&cfg), Some(&local));
        assert!(!paths.portable);
        assert_eq!(paths.settings_path, cfg.join("settings.json"));
        assert_eq!(paths.cache_dir, local.join("cache"));
        assert_eq!(paths.migrated_from, Some(legacy));

        for d in [exe, cwd, cfg, local] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn installed_mode_does_not_overwrite_existing_user_settings_on_reinstall() {
        let exe = tmp_dir("reinst-exe");
        let cfg = tmp_dir("reinst-cfg");
        let local = tmp_dir("reinst-local");

        fs::write(exe.join("uninstall.exe"), b"stub").unwrap();
        fs::write(exe.join("settings.json"), b"{}").unwrap();
        fs::write(cfg.join("settings.json"), b"{}").unwrap();

        let paths = resolve_paths(Some(&exe), None, Some(&cfg), Some(&local));
        assert!(!paths.portable);
        assert_eq!(paths.settings_path, cfg.join("settings.json"));
        assert!(paths.migrated_from.is_none());

        for d in [exe, cfg, local] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn portable_mode_keeps_local_settings_and_cache() {
        let exe = tmp_dir("port-exe");
        let cfg = tmp_dir("port-cfg");
        let local = tmp_dir("port-local");

        let port_settings = exe.join("settings.json");
        fs::write(&port_settings, b"{}").unwrap();

        let paths = resolve_paths(Some(&exe), None, Some(&cfg), Some(&local));
        assert!(paths.portable);
        assert_eq!(paths.settings_path, port_settings);
        assert_eq!(paths.cache_dir, exe.join("cache"));
        assert!(paths.migrated_from.is_none());

        for d in [exe, cfg, local] {
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn minimized_launch_recognizes_autostart_and_minimized_flags() {
        assert!(!is_minimized_launch(&[]));
        assert!(!is_minimized_launch(&["LyricsRPC.exe".into()]));
        assert!(is_minimized_launch(&["LyricsRPC.exe".into(), "--autostart".into()]));
        assert!(is_minimized_launch(&["LyricsRPC.exe".into(), "--minimized".into()]));
    }
}
