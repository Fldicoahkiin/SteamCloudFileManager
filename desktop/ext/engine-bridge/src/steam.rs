use crate::off_ui;
use anyhow::anyhow;
use nsh_core::prelude::*;
use steam_cloud_engine::{
    backup, cdp_client::CdpClient, config, logger, steam_process, user_manager,
    vdf_parser::VdfParser,
};

/// What the app can use of Steam right now.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SteamStatus {
    /// Steam's data folder; `null` when it was not found.
    pub path: Option<String>,
    /// The signed-in account's profile name.
    pub user_name: Option<String>,
    pub running: bool,
    /// Steam runs in debug mode, so the app can ask its servers through it.
    pub reachable: bool,
}

/// The Steam client on this computer.
#[module]
pub struct Steam;

#[module]
impl Steam {
    /// Whether Steam is installed, running and reachable.
    pub async fn status() -> Result<SteamStatus, String> {
        off_ui(|| Ok(read_status())).await
    }

    /// Starts Steam in debug mode, closing it first when it runs. Resolves once its process is up.
    pub async fn restart_in_debug_mode() -> Result<(), String> {
        off_ui(|| {
            let (sender, updates) = std::sync::mpsc::channel();
            steam_process::restart_steam_with_status(sender, || {});
            for update in updates {
                match update {
                    steam_process::RestartStatus::Success => return Ok(()),
                    steam_process::RestartStatus::Error(e) => return Err(anyhow!(e)),
                    steam_process::RestartStatus::Closing
                    | steam_process::RestartStatus::Starting => {}
                }
            }
            Err(anyhow!("Steam 没有启动"))
        })
        .await
    }
}

fn read_status() -> SteamStatus {
    let steam = VdfParser::new().ok();
    let user_name = steam.as_ref().and_then(|steam| {
        user_manager::read_loginusers(steam.get_steam_path())
            .into_iter()
            .find(|user| user.user_id == steam.get_user_id())
            .and_then(|user| user.persona_name)
    });
    SteamStatus {
        path: steam.map(|steam| steam.get_steam_path().display().to_string()),
        user_name,
        running: steam_process::is_steam_running(),
        reachable: CdpClient::connect_to_client_ui().is_ok(),
    }
}

/// What the user chose, kept in config.toml.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Preferences {
    /// `system`, `light` or `dark`.
    pub theme: String,
    /// `auto`, `zh` or `en`.
    pub language: String,
    /// Experimental: deleting files from Steam Cloud.
    pub cloud_delete: bool,
}

/// The folders the app writes to.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct AppFolders {
    pub backups: String,
    pub logs: String,
    pub config: String,
}

/// The app's settings.
#[module]
pub struct Settings;

#[module]
impl Settings {
    /// The saved settings.
    pub async fn read() -> Result<Preferences, String> {
        off_ui(|| {
            config::init_config()?;
            let config = config::get_config();
            Ok(Preferences {
                theme: config.appearance.theme_mode,
                language: config.appearance.language,
                cloud_delete: config.steam.cloud_delete_enabled,
            })
        })
        .await
    }

    /// Saves the settings.
    pub async fn write(preferences: Preferences) -> Result<(), String> {
        off_ui(move || {
            config::update_config(|config| {
                config.appearance.theme_mode = preferences.theme;
                config.appearance.language = preferences.language;
                config.steam.cloud_delete_enabled = preferences.cloud_delete;
            })
        })
        .await
    }

    /// Where backups, logs and settings are kept.
    pub async fn folders() -> Result<AppFolders, String> {
        off_ui(|| {
            Ok(AppFolders {
                backups: backup::get_backup_root_dir()?.display().to_string(),
                logs: logger::get_log_dir()?.display().to_string(),
                config: config::get_config_dir()?.display().to_string(),
            })
        })
        .await
    }
}
