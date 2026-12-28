//! 和 Steam 的连接：从装没装到登没登录，分成几步。每一步记着现在的状态、卡在哪、从什么时候开始。
//! 状态由后台线程更新，界面等它变化。

use crate::cdp_client::{CdpClient, DebugPort};
use crate::{
    cdp_client, path_resolver, steam_process, sync_state, user_manager, vdf_parser::VdfParser,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const CHECK_EVERY: Duration = Duration::from_secs(2);
/// 没有窗口在看的时候。
const CHECK_UNSEEN_EVERY: Duration = Duration::from_secs(30);

/// 要用上云端的实时内容，依次要满足的条件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Installed,
    Running,
    DebugPort,
    /// 能执行脚本的客户端界面。
    Interface,
    /// 登录到 Steam 的服务器。
    Servers,
}

/// 一步为什么没有满足。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    NotFound,
    NotRunning,
    /// Steam 开着，但不是调试模式。
    NoDebugMode,
    /// 端口上是别的程序。
    PortTaken,
    InterfaceStarting,
    Offline,
    /// Steam 开着登录窗口，在等用户。
    SignInNeeded,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StageState {
    Ready,
    Blocked(Problem),
    /// 前一步没有满足，还查不到。
    Pending,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StageStatus {
    pub stage: Stage,
    pub state: StageState,
    /// 这次运行期间状态变化的时间，Unix 毫秒；一直没变过时没有。
    pub since: Option<i64>,
    /// 最近一次检查用了多久。
    pub checked_in: Duration,
    /// 查到的事实，例如文件夹、端口和版本。
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Connection {
    pub steam_path: Option<String>,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    pub port: u16,
    pub stages: Vec<StageStatus>,
    /// 账号设置里 Steam 云是不是开着；连不上界面时不知道。
    pub cloud_enabled: Option<bool>,
    /// 同步日志或状态上次变化的时间，Unix 毫秒。
    pub synced_at: i64,
}

impl Connection {
    pub fn is_ready(&self, stage: Stage) -> bool {
        self.stages
            .iter()
            .any(|status| status.stage == stage && status.state == StageState::Ready)
    }

    pub fn problem(&self) -> Option<Problem> {
        self.stages.iter().find_map(|status| match status.state {
            StageState::Blocked(problem) => Some(problem),
            _ => None,
        })
    }

    // 检查用时每次都不同，不算变化
    fn differs_from(&self, other: &Self) -> bool {
        let facts = |connection: &Self| {
            let mut connection = connection.clone();
            for status in &mut connection.stages {
                status.checked_in = Duration::ZERO;
            }
            connection
        };
        facts(self) != facts(other)
    }
}

type Finding = (Result<Option<String>, Problem>, Duration);

/// 依次检查；一步不满足，后面的就查不到。
fn check_stages(checks: &mut dyn FnMut(Stage) -> Finding) -> Vec<StageStatus> {
    let mut blocked = false;
    [
        Stage::Installed,
        Stage::Running,
        Stage::DebugPort,
        Stage::Interface,
        Stage::Servers,
    ]
    .into_iter()
    .map(|stage| {
        let (state, checked_in, detail) = if blocked {
            (StageState::Pending, Duration::ZERO, None)
        } else {
            match checks(stage) {
                (Ok(detail), time) => (StageState::Ready, time, detail),
                (Err(problem), time) => {
                    blocked = true;
                    (StageState::Blocked(problem), time, None)
                }
            }
        };
        StageStatus {
            stage,
            state,
            since: None,
            checked_in,
            detail,
        }
    })
    .collect()
}

/// 状态没变的步骤沿用原来的开始时间。
fn keep_since(before: &[StageStatus], now: &mut [StageStatus], time: i64) {
    for (before, now) in before.iter().zip(now) {
        now.since = if before.state == now.state {
            before.since
        } else {
            Some(time)
        };
    }
}

fn timed(check: impl FnOnce() -> Result<Option<String>, Problem>) -> Finding {
    let start = Instant::now();
    let found = check();
    (found, start.elapsed())
}

/// 现在的状态。
pub fn check() -> Connection {
    let steam = VdfParser::new().ok();
    let user_id = steam.as_ref().map(|steam| steam.get_user_id().to_string());
    follow_account(user_id.as_deref());
    // 装好了还没登录过的 Steam 没有账号，但不是没找到
    let steam_path = VdfParser::find_steam_path()
        .ok()
        .map(|path| path.display().to_string());
    let mut client = None;
    let stages = check_stages(&mut |stage| {
        timed(|| match stage {
            Stage::Installed => steam_path.clone().map(Some).ok_or(Problem::NotFound),
            Stage::Running => steam_process::is_steam_running()
                .then(|| Some(steam_process::PROCESS.to_string()))
                .ok_or(Problem::NotRunning),
            Stage::DebugPort => match cdp_client::find_debug_port() {
                DebugPort::Steam { port, browser } => Ok(Some(format!(
                    "http://127.0.0.1:{port}/json/version · {browser}"
                ))),
                DebugPort::Taken => Err(Problem::PortTaken),
                DebugPort::Closed => Err(Problem::NoDebugMode),
            },
            Stage::Interface => {
                client = CdpClient::connect_to_client_ui().ok();
                client
                    .is_some()
                    .then(|| Some(cdp_client::CLIENT_UI.join(" · ")))
                    .ok_or(Problem::InterfaceStarting)
            }
            Stage::Servers => match &mut client {
                Some(client) => match (client.is_signed_in(), client.waits_for_sign_in()) {
                    (true, _) => Ok(None),
                    (false, true) => Err(Problem::SignInNeeded),
                    (false, false) => Err(Problem::Offline),
                },
                None => Err(Problem::Offline),
            },
        })
    });
    Connection {
        user_name: steam.as_ref().and_then(|steam| {
            user_manager::read_loginusers(steam.get_steam_path())
                .into_iter()
                .find(|user| Some(&user.user_id) == user_id.as_ref())
                .and_then(|user| user.persona_name)
        }),
        cloud_enabled: client.as_mut().and_then(CdpClient::cloud_enabled),
        synced_at: steam.as_ref().map_or(0, |steam| {
            sync_state::changed_at(steam.get_steam_path(), steam.get_user_id())
        }),
        steam_path,
        user_id,
        port: cdp_client::debug_port(),
        stages,
    }
}

// 云文档等路径里带着账号，换了账号就要重新找
fn follow_account(user_id: Option<&str>) {
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.as_deref() != user_id {
        path_resolver::clear_account_path_cache();
        *last = user_id.map(str::to_owned);
    }
}

#[derive(Default)]
struct Board {
    revision: u64,
    connection: Connection,
}

/// 一直看着连接的后台线程。
pub struct Monitor {
    unseen: AtomicBool,
    board: Mutex<Board>,
    changed: Condvar,
}

impl Monitor {
    /// 整个程序共用的一个，第一次用到时开始检查。
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<Monitor> = OnceLock::new();
        static THREAD: std::sync::Once = std::sync::Once::new();
        let monitor = SHARED.get_or_init(|| Self {
            unseen: AtomicBool::new(false),
            board: Mutex::default(),
            changed: Condvar::new(),
        });
        THREAD.call_once(|| {
            std::thread::spawn(|| {
                loop {
                    monitor.check_now();
                    let mut waited = Duration::ZERO;
                    while waited < monitor.pace() {
                        std::thread::sleep(CHECK_EVERY);
                        waited += CHECK_EVERY;
                    }
                }
            });
        });
        monitor
    }

    /// 有没有窗口在看；没有时少检查几次。
    pub fn set_seen(&self, seen: bool) {
        self.unseen.store(!seen, Ordering::Relaxed);
    }

    fn pace(&self) -> Duration {
        if self.unseen.load(Ordering::Relaxed) {
            CHECK_UNSEEN_EVERY
        } else {
            CHECK_EVERY
        }
    }

    fn lock(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, mut now: Connection) {
        let mut board = self.lock();
        keep_since(
            &board.connection.stages,
            &mut now.stages,
            chrono::Local::now().timestamp_millis(),
        );
        if board.revision == 0 || now.differs_from(&board.connection) {
            board.revision += 1;
            self.changed.notify_all();
        }
        board.connection = now;
    }

    /// 最近一次检查时，Steam 是不是连着服务器。
    pub fn is_online(&self) -> bool {
        self.lock().connection.is_ready(Stage::Servers)
    }

    /// 现在就查一次，不等下一轮。
    pub fn check_now(&self) -> Connection {
        self.publish(check());
        self.lock().connection.clone()
    }

    /// 等到版本号超过 `after` 或超时，返回当前版本号和状态。
    pub fn wait_for_change(&self, after: Option<u64>, timeout: Duration) -> (u64, Connection) {
        let after = after.unwrap_or(0);
        let (board, _) = self
            .changed
            .wait_timeout_while(self.lock(), timeout, |board| board.revision == after)
            .unwrap_or_else(PoisonError::into_inner);
        (board.revision, board.connection.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stages(problem_at: Option<(Stage, Problem)>) -> Vec<StageStatus> {
        check_stages(&mut |stage| match problem_at {
            Some((at, problem)) if at == stage => (Err(problem), Duration::from_millis(3)),
            _ => (Ok(None), Duration::from_millis(1)),
        })
    }

    #[test]
    fn what_comes_after_a_blocked_stage_is_not_known() {
        let states: Vec<_> = stages(Some((Stage::DebugPort, Problem::PortTaken)))
            .into_iter()
            .map(|status| status.state)
            .collect();
        assert_eq!(
            states,
            [
                StageState::Ready,
                StageState::Ready,
                StageState::Blocked(Problem::PortTaken),
                StageState::Pending,
                StageState::Pending
            ]
        );
    }

    #[test]
    fn a_stage_keeps_the_time_it_changed_until_it_changes_again() {
        let mut offline = stages(Some((Stage::Servers, Problem::Offline)));
        keep_since(&stages(None), &mut offline, 100);
        assert_eq!((offline[0].since, offline[4].since), (None, Some(100)));

        let mut still_offline = stages(Some((Stage::Servers, Problem::Offline)));
        keep_since(&offline, &mut still_offline, 200);
        assert_eq!(still_offline[4].since, Some(100));

        let mut online = stages(None);
        keep_since(&still_offline, &mut online, 300);
        assert_eq!(online[4].since, Some(300));
    }

    #[test]
    fn a_check_that_only_took_longer_is_no_change() {
        let connection = |time| Connection {
            stages: check_stages(&mut |_| (Ok(None), Duration::from_millis(time))),
            ..Default::default()
        };
        assert!(!connection(1).differs_from(&connection(9)));
    }
}
