use crate::off_ui;
use anyhow::anyhow;
use nsh_core::prelude::*;
use steam_cloud_engine::{
    cdp_client::CdpClient, steam_process, user_manager, vdf_parser::VdfParser,
};

/// What the app can use of Steam right now.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SteamStatus {
    /// Steam's data folder; `null` when it was not found.
    pub path: Option<String>,
    /// The signed-in account's profile name.
    pub user_name: Option<String>,
    pub running: bool,
    /// Steam runs in debug mode, so the app can talk to it.
    pub reachable: bool,
    /// Steam is signed in to its servers. Only known while `reachable`.
    pub online: bool,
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
                    steam_process::RestartStatus::Error(e)
                        if e.contains(steam_process::MANUAL_OPERATION_REQUIRED) =>
                    {
                        return Err(anyhow!(steam_process::manual_instructions()));
                    }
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
    let mut client = CdpClient::connect_to_client_ui().ok();
    SteamStatus {
        online: client.as_mut().is_some_and(CdpClient::is_signed_in),
        reachable: client.is_some(),
        path: steam.map(|steam| steam.get_steam_path().display().to_string()),
        user_name,
        running: steam_process::is_steam_running(),
    }
}
