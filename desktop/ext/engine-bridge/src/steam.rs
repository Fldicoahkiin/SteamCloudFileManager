use crate::off_ui;
use anyhow::anyhow;
use nsh_core::prelude::*;
use std::sync::{
    Mutex,
    mpsc::{Receiver, channel},
};
use steam_cloud_engine::{
    cdp_client::CdpClient,
    path_resolver,
    steam_process::{self, RestartStatus},
    user_manager,
    vdf_parser::VdfParser,
};

/// What the app can use of Steam right now.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SteamStatus {
    /// Steam's data folder; `null` when it was not found.
    pub path: Option<String>,
    /// The signed-in account.
    pub user_id: Option<String>,
    /// The signed-in account's profile name.
    pub user_name: Option<String>,
    pub running: bool,
    /// Steam runs in debug mode, so the app can talk to it.
    pub reachable: bool,
    /// Steam is signed in to its servers. Only known while `reachable`.
    pub online: bool,
    /// Steam shows its sign-in window and stays offline until the user signs in there.
    pub waits_for_sign_in: bool,
}

/// An account that signed in to Steam on this computer.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SteamAccount {
    pub user_id: String,
    pub name: Option<String>,
    pub current: bool,
    /// Steam signs in to it without asking for the password.
    pub remembered: bool,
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
            let (sender, updates) = channel();
            steam_process::restart_steam_with_status(sender, || {});
            outcome(updates)
        })
        .await
    }

    /// The accounts Steam can switch to, the signed-in one first.
    pub async fn accounts() -> Result<Vec<SteamAccount>, String> {
        off_ui(|| {
            let steam = VdfParser::new()?;
            let mut accounts: Vec<_> = user_manager::read_loginusers(steam.get_steam_path())
                .into_iter()
                .filter(|user| user.account_name.is_some())
                .map(|user| SteamAccount {
                    current: user.user_id == steam.get_user_id(),
                    user_id: user.user_id,
                    name: user.persona_name,
                    remembered: user.remember_password,
                })
                .collect();
            accounts.sort_by_key(|account| !account.current);
            Ok(accounts)
        })
        .await
    }

    /// Restarts Steam, in debug mode, signed in to another account. Resolves once its process is up.
    pub async fn switch_account(user_id: String) -> Result<(), String> {
        off_ui(move || {
            let steam_path = VdfParser::find_steam_path()?;
            let account_name = user_manager::account_name(&steam_path, &user_id)?;
            let (sender, updates) = channel();
            steam_process::switch_account_with_status(
                sender,
                steam_path,
                user_id,
                account_name,
                || {},
            );
            outcome(updates)
        })
        .await
    }
}

fn outcome(updates: Receiver<RestartStatus>) -> anyhow::Result<()> {
    for update in updates {
        match update {
            RestartStatus::Success => return Ok(()),
            RestartStatus::Error(e) if e.contains(steam_process::MANUAL_OPERATION_REQUIRED) => {
                return Err(anyhow!(steam_process::manual_instructions()));
            }
            RestartStatus::Error(e) => return Err(anyhow!(e)),
            RestartStatus::Closing | RestartStatus::Starting => {}
        }
    }
    Err(anyhow!(steam_process::manual_instructions()))
}

// 云文档等路径里带着账号，换了账号就要重新找
fn follow_account(user_id: Option<&str>) {
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() != user_id {
        path_resolver::clear_account_path_cache();
        *last = user_id.map(str::to_owned);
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
    let user_id = steam.as_ref().map(|steam| steam.get_user_id().to_string());
    follow_account(user_id.as_deref());
    let mut client = CdpClient::connect_to_client_ui().ok();
    SteamStatus {
        online: client.as_mut().is_some_and(CdpClient::is_signed_in),
        waits_for_sign_in: client.as_mut().is_some_and(CdpClient::waits_for_sign_in),
        reachable: client.is_some(),
        path: steam.map(|steam| steam.get_steam_path().display().to_string()),
        user_id,
        user_name,
        running: steam_process::is_steam_running(),
    }
}
