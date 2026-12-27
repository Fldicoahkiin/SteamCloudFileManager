//! 自动备份：游戏退出后备份这个游戏，或者每天备份一次全部游戏。内容没变就不留新的备份。

use crate::cloud_log::{self, SyncOutcome, SyncSession};
use crate::connection::Monitor;
use crate::operations::{App, Operation, OperationKind, OperationState, Operations, Task};
use crate::play_log::PlayLog;
use crate::snapshot::Snapshots;
use crate::{config, game_scanner, language::say, vdf_parser::VdfParser};
use anyhow::Result;
use std::time::Duration;

const CHECK_EVERY: Duration = Duration::from_secs(3);

// 以下都是毫秒
/// Steam 在游戏退出后这么久还没开始同步，就是不会同步了。
const SYNC_STARTS_IN: i64 = 15_000;
/// 同步写完最后一行后再等一会儿，确认没有下文。
const SYNC_SETTLES_IN: i64 = 3_000;
/// 同步最多等这么久，断网时 Steam 会一直重试。
const SYNC_TAKES: i64 = 90_000;
const DAY: i64 = 24 * 60 * 60 * 1000;

struct Exit {
    app_id: u32,
    at: i64,
}

/// 一直按设置备份，不返回。
pub fn run(operations: &Operations, snapshots: impl Fn() -> Result<Snapshots>) -> ! {
    let mut log: Option<PlayLog> = None;
    let mut exits: Vec<Exit> = Vec::new();
    loop {
        std::thread::sleep(CHECK_EVERY);
        let plan = config::get_config().backup;
        if !plan.after_playing {
            log = None;
            exits.clear();
        }
        if !plan.after_playing && !plan.daily {
            continue;
        }
        let Ok(steam) = VdfParser::new() else {
            continue;
        };
        let now = chrono::Local::now().timestamp_millis();
        if plan.after_playing {
            let steam_path = steam.get_steam_path();
            if log.as_ref().is_none_or(|log| !log.is_in(steam_path)) {
                log = Some(PlayLog::from_now(steam_path));
            }
            for app_id in log.iter_mut().flat_map(PlayLog::exits) {
                exits.retain(|exit| exit.app_id != app_id);
                exits.push(Exit { app_id, at: now });
            }
        }
        // 一次只做一件，也不和用户自己的操作抢
        let (_, history) = operations.wait_for_change(None, Duration::ZERO);
        if history
            .iter()
            .any(|one| one.state == OperationState::Running)
        {
            continue;
        }
        let settled = exits.iter().position(|exit| {
            let syncs = cloud_log::sync_sessions(steam.get_steam_path(), exit.app_id);
            is_settled(&syncs, exit.at, now)
        });
        let wanted = settled.map(|index| exits.remove(index).app_id);
        let is_due = plan.daily
            && last_daily(&history).is_none_or(|last| now - last >= DAY)
            && Monitor::shared().is_online();
        if wanted.is_none() && !is_due {
            continue;
        }
        let started = apps(&steam).and_then(|apps| {
            let snapshots = snapshots()?;
            if let Some(app_id) = wanted {
                // 没有云存档的游戏不在列表里
                if let Some(app) = apps.into_iter().find(|app| app.id == app_id) {
                    let task = Task::Backup {
                        files: Vec::new(),
                        automatic: true,
                    };
                    operations.start(OperationKind::Backup, app, task, snapshots);
                }
            } else {
                let task = Task::AccountBackup {
                    apps,
                    automatic: true,
                };
                let account = App {
                    id: 0,
                    name: String::new(),
                };
                operations.start(OperationKind::AccountBackup, account, task, snapshots);
            }
            Ok(())
        });
        if let Err(e) = started {
            tracing::warn!("自动备份没有开始: {e:#}");
        }
    }
}

/// 每个有云存档的游戏。
pub fn apps(steam: &VdfParser) -> Result<Vec<App>> {
    let (folder, user) = (steam.get_steam_path(), steam.get_user_id());
    let mut games = game_scanner::scan_cloud_games(folder, user)?;
    // 没有同步过的只能从云端备份，连不上 Steam 时本来也备份不了
    match game_scanner::find_unsynced(folder, user) {
        Ok(unsynced) => games.extend(unsynced),
        Err(e) => tracing::debug!("没有读到其他有云文件的游戏: {e:#}"),
    }
    Ok(games
        .into_iter()
        .map(|game| App {
            id: game.app_id,
            name: game.game_name.unwrap_or_else(|| {
                let id = game.app_id;
                say!("应用 {id}", "App {id}")
            }),
        })
        .collect())
}

fn last_daily(history: &[Operation]) -> Option<i64> {
    history
        .iter()
        .filter(|one| {
            matches!(
                one.task,
                Task::AccountBackup {
                    automatic: true,
                    ..
                }
            )
        })
        .map(|one| one.id)
        .max()
}

/// Steam 对这次退出的同步是不是已经结束。退出那一刻云端还是旧存档，要等 Steam 传完。
fn is_settled(syncs: &[SyncSession], exited_at: i64, now: i64) -> bool {
    let waited = now - exited_at;
    // 日志只精确到秒，发现退出也比退出晚一点
    let latest = syncs
        .iter()
        .find(|sync| sync.started_at >= exited_at - CHECK_EVERY.as_millis() as i64 - 1000);
    match latest {
        None => waited >= SYNC_STARTS_IN,
        Some(sync) if sync.outcome == SyncOutcome::Unfinished => waited >= SYNC_TAKES,
        Some(sync) => now - sync.finished_at >= SYNC_SETTLES_IN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sync(started_at: i64, outcome: SyncOutcome) -> SyncSession {
        SyncSession {
            started_at,
            finished_at: started_at + 1000,
            trigger: "up,AC Exit".to_string(),
            from_change: None,
            to_change: None,
            mode: None,
            batch_id: None,
            outcome,
            conflict: false,
            offline: false,
            events: Vec::new(),
            lines: Vec::new(),
        }
    }

    #[test]
    fn a_backup_waits_until_steam_has_uploaded_the_save() {
        let exited_at = 100_000;
        let uploading = [sync(101_000, SyncOutcome::Unfinished)];
        assert!(!is_settled(&uploading, exited_at, 110_000));
        let uploaded = [sync(101_000, SyncOutcome::Synced)];
        assert!(!is_settled(&uploaded, exited_at, 103_000));
        assert!(is_settled(&uploaded, exited_at, 105_000));
    }

    #[test]
    fn a_sync_from_before_the_game_quit_is_not_the_one_waited_for() {
        let earlier = [sync(40_000, SyncOutcome::Synced)];
        assert!(!is_settled(&earlier, 100_000, 105_000));
        assert!(is_settled(&earlier, 100_000, 115_000));
    }

    #[test]
    fn a_sync_that_never_ends_does_not_hold_the_backup_back_forever() {
        let stuck = [sync(101_000, SyncOutcome::Unfinished)];
        assert!(is_settled(&stuck, 100_000, 190_000));
    }
}
