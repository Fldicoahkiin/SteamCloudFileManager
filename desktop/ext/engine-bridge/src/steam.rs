use crate::history::LogLine;
use crate::off_ui;
use anyhow::anyhow;
use nsh_core::prelude::*;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use steam_cloud_engine::{
    connection::{self, Connection, Monitor, Problem, Stage},
    connection_log::{self, LinkStep as Step, OutageCause as Cause},
    game_cloud,
    steam_process::{self, RestartStatus},
    user_manager,
    vdf_parser::VdfParser,
};

/// The cloud switch of one game, the same as in its properties in Steam.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GameCloud {
    /// The developer gave the game cloud saves.
    pub available: bool,
    pub enabled: bool,
}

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
    /// The debugging port Steam answers on, or should.
    pub port: u32,
    /// What it takes to see the cloud live, in the order it has to come true.
    pub stages: Vec<StageStatus>,
    /// Steam Cloud is on in the account's settings; `null` when Steam cannot be asked.
    pub cloud_enabled: Option<bool>,
    /// When Steam last wrote about a sync, in Unix milliseconds.
    pub synced_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SteamStage {
    Installed,
    Running,
    DebugPort,
    /// The page of Steam's client that runs scripts.
    Interface,
    /// Signed in to Steam's servers.
    Servers,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum StageState {
    Ready,
    /// The stage before it is not ready, so this one cannot be checked.
    Pending,
    NotFound,
    NotRunning,
    /// Steam runs, but not in debug mode.
    NoDebugMode,
    /// Another program answers on the port.
    PortTaken,
    InterfaceStarting,
    Offline,
    SignInNeeded,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct StageStatus {
    pub stage: SteamStage,
    pub state: StageState,
    /// When it became so, in Unix milliseconds; `null` while it was so all along.
    pub since: Option<f64>,
    /// How long the latest check took.
    pub checked_in_ms: f64,
    /// What the check found, such as a folder or a port.
    pub detail: Option<String>,
}

/// `status` as of `revision`.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SteamWatch {
    pub revision: f64,
    pub status: SteamStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum LinkStepKind {
    Disconnected,
    /// Steam does not reconnect by itself.
    StaysOffline,
    NetworkLost,
    NetworkBack,
    Waiting,
    ServerList,
    Probing,
    Connecting,
    Connected,
    ConnectFailed,
    LoggingOn,
    Refused,
    LoggedOn,
}

/// One step of losing the servers or getting back to them.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LinkEvent {
    /// Unix time in milliseconds.
    pub time: f64,
    pub step: LinkStepKind,
    /// Steam's own words, or the server's address.
    pub text: Option<String>,
    /// Seconds to wait for `waiting`, servers named for `serverList`, servers tried for `probing`.
    pub count: Option<f64>,
    /// The number of the attempt for `waiting`, servers that answered for `probing`.
    pub of: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum OutageCause {
    /// The other end, or a proxy in between, closed the connection.
    Closed,
    /// This computer lost its network.
    Network,
    SignedOut,
    /// The account signed in elsewhere.
    Elsewhere,
}

/// From losing Steam's servers to signing in again.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Outage {
    /// Unix time in milliseconds.
    pub started_at: f64,
    /// `null` while it lasts.
    pub ended_at: Option<f64>,
    pub cause: OutageCause,
    /// The proxy on this computer the lost connection went through.
    pub proxy: Option<String>,
    pub events: Vec<LinkEvent>,
    pub lines: Vec<LogLine>,
}

/// What Steam's log says about its connection to the servers.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LinkHistory {
    /// When Steam signed in; `null` while it is offline.
    pub online_since: Option<f64>,
    pub server: Option<String>,
    /// The protocol of that connection, such as `WebSocket`.
    pub transport: Option<String>,
    /// The latest first.
    pub outages: Vec<Outage>,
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
    /// Resolves when the status is newer than `revision`, or after half a minute without change.
    pub async fn watch(revision: Option<f64>) -> Result<SteamWatch, String> {
        off_ui(move || {
            let after = revision.map(|n| n as u64);
            let (revision, connection) =
                Monitor::shared().wait_for_change(after, Duration::from_secs(30));
            Ok(SteamWatch {
                revision: revision as f64,
                status: connection.into(),
            })
        })
        .await
    }

    /// Whether a window shows the status. Without one it is checked less often.
    pub fn set_seen(seen: bool) {
        Monitor::shared().set_seen(seen);
    }

    /// Checks the status right now.
    pub async fn check() -> Result<SteamStatus, String> {
        off_ui(|| Ok(Monitor::shared().check_now().into())).await
    }

    /// The cloud switch of a game; `null` when Steam does not know the app. Needs Steam in debug mode.
    pub async fn game_cloud(app_id: u32) -> Result<Option<GameCloud>, String> {
        off_ui(move || {
            Ok(game_cloud::read(app_id)?.map(|cloud| GameCloud {
                available: cloud.available,
                enabled: cloud.enabled,
            }))
        })
        .await
    }

    /// Turns the cloud sync of a game on or off in Steam. What the cloud has already stays.
    pub async fn set_game_cloud(app_id: u32, enabled: bool) -> Result<(), String> {
        off_ui(move || game_cloud::set(app_id, enabled)).await
    }

    /// Has Steam sync a game now, as its own "retry" does. How it went is in the sync log.
    pub async fn sync_again(app_id: u32) -> Result<(), String> {
        off_ui(move || game_cloud::sync_again(app_id)).await
    }

    /// When and why Steam lost its servers lately, read from its log.
    pub async fn link_history() -> Result<LinkHistory, String> {
        off_ui(|| {
            let steam = VdfParser::find_steam_path()?;
            Ok(connection_log::read(&steam).into())
        })
        .await
    }

    /// The command that starts Steam in debug mode by hand.
    pub async fn debug_command() -> Result<String, String> {
        off_ui(|| Ok(steam_process::debug_command())).await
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

impl From<Connection> for SteamStatus {
    fn from(connection: Connection) -> Self {
        Self {
            running: connection.is_ready(Stage::Running),
            reachable: connection.is_ready(Stage::Interface),
            online: connection.is_ready(Stage::Servers),
            waits_for_sign_in: connection.problem() == Some(Problem::SignInNeeded),
            port: connection.port.into(),
            cloud_enabled: connection.cloud_enabled,
            synced_at: connection.synced_at as f64,
            stages: connection
                .stages
                .into_iter()
                .map(StageStatus::from)
                .collect(),
            path: connection.steam_path,
            user_id: connection.user_id,
            user_name: connection.user_name,
        }
    }
}

impl From<connection::StageStatus> for StageStatus {
    fn from(status: connection::StageStatus) -> Self {
        Self {
            stage: match status.stage {
                Stage::Installed => SteamStage::Installed,
                Stage::Running => SteamStage::Running,
                Stage::DebugPort => SteamStage::DebugPort,
                Stage::Interface => SteamStage::Interface,
                Stage::Servers => SteamStage::Servers,
            },
            state: match status.state {
                connection::StageState::Ready => StageState::Ready,
                connection::StageState::Pending => StageState::Pending,
                connection::StageState::Blocked(problem) => match problem {
                    Problem::NotFound => StageState::NotFound,
                    Problem::NotRunning => StageState::NotRunning,
                    Problem::NoDebugMode => StageState::NoDebugMode,
                    Problem::PortTaken => StageState::PortTaken,
                    Problem::InterfaceStarting => StageState::InterfaceStarting,
                    Problem::Offline => StageState::Offline,
                    Problem::SignInNeeded => StageState::SignInNeeded,
                },
            },
            since: status.since.map(|time| time as f64),
            checked_in_ms: status.checked_in.as_secs_f64() * 1000.0,
            detail: status.detail,
        }
    }
}

impl From<connection_log::LinkHistory> for LinkHistory {
    fn from(history: connection_log::LinkHistory) -> Self {
        Self {
            online_since: history.online_since.map(|time| time as f64),
            server: history.server,
            transport: history.transport,
            outages: history.outages.into_iter().map(Outage::from).collect(),
        }
    }
}

impl From<connection_log::Outage> for Outage {
    fn from(outage: connection_log::Outage) -> Self {
        Self {
            started_at: outage.started_at as f64,
            ended_at: outage.ended_at.map(|time| time as f64),
            cause: match outage.cause {
                Cause::Closed => OutageCause::Closed,
                Cause::Network => OutageCause::Network,
                Cause::SignedOut => OutageCause::SignedOut,
                Cause::Elsewhere => OutageCause::Elsewhere,
            },
            proxy: outage.proxy,
            events: outage.events.into_iter().map(LinkEvent::from).collect(),
            lines: outage
                .lines
                .into_iter()
                .map(|(time, text)| LogLine {
                    time: time as f64,
                    text,
                })
                .collect(),
        }
    }
}

impl From<connection_log::LinkEvent> for LinkEvent {
    fn from(event: connection_log::LinkEvent) -> Self {
        let (step, text, count, of) = match event.step {
            Step::Disconnected { reason } => (LinkStepKind::Disconnected, Some(reason), None, None),
            Step::StaysOffline { reason } => (LinkStepKind::StaysOffline, Some(reason), None, None),
            Step::NetworkLost => (LinkStepKind::NetworkLost, None, None, None),
            Step::NetworkBack => (LinkStepKind::NetworkBack, None, None, None),
            Step::Waiting { seconds, attempt } => (
                LinkStepKind::Waiting,
                None,
                Some(seconds),
                Some(attempt.into()),
            ),
            Step::ServerList { servers } => {
                (LinkStepKind::ServerList, None, Some(servers.into()), None)
            }
            Step::Probing { tried, answered } => (
                LinkStepKind::Probing,
                None,
                Some(tried.into()),
                Some(answered.into()),
            ),
            Step::Connecting { server } => (LinkStepKind::Connecting, Some(server), None, None),
            Step::Connected => (LinkStepKind::Connected, None, None, None),
            Step::ConnectFailed => (LinkStepKind::ConnectFailed, None, None, None),
            Step::LoggingOn => (LinkStepKind::LoggingOn, None, None, None),
            Step::Refused { reason } => (LinkStepKind::Refused, Some(reason), None, None),
            Step::LoggedOn => (LinkStepKind::LoggedOn, None, None, None),
        };
        Self {
            time: event.time as f64,
            step,
            text,
            count,
            of,
        }
    }
}
