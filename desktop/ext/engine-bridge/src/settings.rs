use crate::off_ui;
use anyhow::ensure;
use nsh_core::prelude::*;
use std::path::PathBuf;
use steam_cloud_engine::{
    backup,
    config::{self, SteamPathValidation},
    language, logger,
    operations::Task,
    vdf_parser::VdfParser,
};

/// What the user chose, kept in config.toml.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Preferences {
    /// `system`, `light` or `dark`.
    pub theme: String,
    /// `auto`, `zh` or `en`.
    pub language: String,
    /// Experimental: uploading to and deleting from Steam Cloud directly.
    pub cloud_changes: bool,
    /// Experimental: adding the user's own rules to Steam's list of where games save.
    pub own_rules: bool,
    /// A system notification when an operation ends while the window is behind others.
    pub notifications: bool,
    /// The introduction was shown.
    pub welcomed: bool,
    /// The width of the game list; `null` before the user changed it.
    pub sidebar_width: Option<f64>,
    /// Backs a game up after it was played, once Steam has synced it.
    pub back_up_after_playing: bool,
    /// Backs up every game once a day.
    pub back_up_daily: bool,
    /// Closing the window leaves the app in the tray.
    pub keep_running: bool,
    /// How many automatic backups to keep for each game; `null` keeps all.
    pub keep_automatic: Option<u32>,
    /// The rclone destination backups are copied to, such as `nas:steam-saves`.
    pub remote: Option<String>,
    /// The port Steam's debug mode uses; `null` for Steam's own choice, 8080.
    pub debug_port: Option<u32>,
    /// Starts Steam in debug mode with the app when it does not run yet.
    pub start_steam: bool,
    /// The app writes log files.
    pub log_files: bool,
}

/// The folders the app reads and writes.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct AppFolders {
    /// Steam's folder when the user chose it; `null` when it is found automatically.
    pub steam: Option<String>,
    pub backups: String,
    /// The user chose the backup folder.
    pub custom_backups: bool,
    pub logs: String,
    pub steam_logs: Option<String>,
    pub config: String,
}

/// Why a folder is not Steam's.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SteamFolderProblem {
    /// It holds no `userdata` folder.
    NotSteam,
    /// No account has signed in there.
    NoAccounts,
}

/// The app's settings.
#[module]
pub struct Settings;

#[module]
impl Settings {
    /// The saved settings.
    pub async fn read() -> Result<Preferences, String> {
        off_ui(|| {
            let config = config::get_config();
            Ok(Preferences {
                theme: config.appearance.theme_mode,
                language: config.appearance.language,
                cloud_changes: config.steam.cloud_changes_enabled,
                own_rules: config.steam.ufs_injection_enabled,
                notifications: config.ui.notifications,
                welcomed: config.ui.welcomed,
                sidebar_width: config.ui.sidebar_width,
                back_up_after_playing: config.backup.after_playing,
                back_up_daily: config.backup.daily,
                keep_running: config.ui.keep_running,
                keep_automatic: config.backup.keep_automatic.map(|keep| keep as u32),
                remote: config.backup.remote,
                debug_port: config.steam.debug_port.map(u32::from),
                start_steam: config.steam.start_with_app,
                log_files: config.logging.enabled,
            })
        })
        .await
    }

    /// Saves the settings.
    pub async fn write(preferences: Preferences) -> Result<(), String> {
        off_ui(move || {
            let remote = preferences.remote.filter(|remote| !remote.is_empty());
            if let Some(remote) = &remote {
                Task::copy_backups(remote, false)?;
            }
            let debug_port = preferences.debug_port.map(u16::try_from).transpose()?;
            config::update_config(|config| {
                config.appearance.theme_mode = preferences.theme;
                config.appearance.language = preferences.language;
                config.steam.cloud_changes_enabled = preferences.cloud_changes;
                config.steam.ufs_injection_enabled = preferences.own_rules;
                config.ui.notifications = preferences.notifications;
                config.ui.welcomed = preferences.welcomed;
                config.ui.sidebar_width = preferences.sidebar_width;
                config.backup.after_playing = preferences.back_up_after_playing;
                config.backup.daily = preferences.back_up_daily;
                config.ui.keep_running = preferences.keep_running;
                config.backup.keep_automatic = preferences.keep_automatic.map(|keep| keep as usize);
                config.backup.remote = remote;
                config.steam.debug_port = debug_port;
                config.steam.start_with_app = preferences.start_steam;
                config.logging.enabled = preferences.log_files;
            })?;
            logger::write_files(preferences.log_files);
            Ok(())
        })
        .await
    }

    /// Puts every setting back to how the app came, and keeps folder links and the introduction as they are.
    pub async fn reset() -> Result<(), String> {
        off_ui(|| {
            config::update_config(|config| {
                let symlinks = std::mem::take(&mut config.symlinks);
                *config = config::AppConfig {
                    symlinks,
                    ..Default::default()
                };
                config.ui.welcomed = true;
            })
        })
        .await
    }

    /// Which language the app's errors are in.
    pub async fn use_english(english: bool) -> Result<(), String> {
        language::use_english(english);
        Ok(())
    }

    /// Where Steam, backups, logs and settings are.
    pub async fn folders() -> Result<AppFolders, String> {
        off_ui(|| {
            let config = config::get_config();
            Ok(AppFolders {
                steam: config
                    .paths
                    .steam_path
                    .map(|path| path.display().to_string()),
                backups: backup::get_backup_root_dir()?.display().to_string(),
                custom_backups: config.backup.folder.is_some(),
                logs: logger::get_log_dir()?.display().to_string(),
                steam_logs: VdfParser::find_steam_path()
                    .ok()
                    .map(|path| path.join("logs").display().to_string()),
                config: config::get_config_dir()?.display().to_string(),
            })
        })
        .await
    }

    /// Uses `path` as Steam's folder, or finds it automatically with `null`. Resolves to why `path` was not taken.
    pub async fn set_steam_folder(
        path: Option<String>,
    ) -> Result<Option<SteamFolderProblem>, String> {
        off_ui(move || {
            let path = path.map(PathBuf::from);
            if let Some(path) = &path {
                match config::validate_steam_path(path) {
                    SteamPathValidation::Valid { .. } => {}
                    SteamPathValidation::NoUsers => {
                        return Ok(Some(SteamFolderProblem::NoAccounts));
                    }
                    SteamPathValidation::NotExists | SteamPathValidation::InvalidStructure => {
                        return Ok(Some(SteamFolderProblem::NotSteam));
                    }
                }
            }
            config::set_custom_steam_path(path)?;
            Ok(None)
        })
        .await
    }

    /// Keeps new backups in `path`, or in the usual folder with `null`. Earlier backups stay where they are.
    pub async fn set_backup_folder(path: Option<String>) -> Result<(), String> {
        off_ui(move || {
            let folder = path.map(PathBuf::from);
            if let Some(folder) = &folder {
                let test = folder.join(format!(".scfm-{}", std::process::id()));
                ensure!(
                    std::fs::create_dir(&test).is_ok(),
                    "{}: read-only",
                    folder.display()
                );
                std::fs::remove_dir(&test)?;
            }
            config::update_config(|config| config.backup.folder = folder)
        })
        .await
    }
}
