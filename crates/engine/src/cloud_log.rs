//! 把 Steam 的 cloud_log.txt 还原成一次次同步。

use chrono::{Local, NaiveDateTime, TimeZone};
use std::collections::HashMap;
use std::path::Path;

/// 一次同步的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    /// 两边已经一致。
    Synced,
    /// 只比较了两边，没有传输。
    Checked,
    Failed,
    /// 这个游戏的云同步关着，Steam 没有同步。
    Off,
    /// 日志里没有写到结束。
    Unfinished,
}

/// 同步对一个文件做的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    Uploaded,
    Downloaded,
    DeletedInCloud,
    DeletedLocally,
    Forgotten,
    /// 服务器不收这个文件，云端没有它。
    Refused,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncEvent {
    /// Unix 毫秒。
    pub time: i64,
    pub action: SyncAction,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncSession {
    /// Unix 毫秒。
    pub started_at: i64,
    pub finished_at: i64,
    /// Steam 写在括号里的原因，例如 `up,AC Exit`。
    pub trigger: String,
    pub from_change: Option<u64>,
    pub to_change: Option<u64>,
    /// `full` 或 `delta`。
    pub mode: Option<String>,
    pub batch_id: Option<String>,
    pub outcome: SyncOutcome,
    pub conflict: bool,
    /// 失败时 Steam 没有连上服务器。
    pub offline: bool,
    pub events: Vec<SyncEvent>,
    /// 日志原文，不含 App ID。
    pub lines: Vec<(i64, String)>,
}

/// 一个应用的全部同步，最近的在前。
pub fn sync_sessions(steam_path: &Path, app_id: u32) -> Vec<SyncSession> {
    let mut sessions = parse(&read_logs(steam_path), |id| id == app_id)
        .remove(&app_id)
        .unwrap_or_default();
    sessions.reverse();
    sessions
}

/// 日志里每个应用的全部同步，最近的在前。
pub fn all_sync_sessions(steam_path: &Path) -> HashMap<u32, Vec<SyncSession>> {
    let mut apps = parse(&read_logs(steam_path), |_| true);
    for sessions in apps.values_mut() {
        sessions.reverse();
    }
    apps
}

fn read_logs(steam_path: &Path) -> String {
    let logs = steam_path.join("logs");
    ["cloud_log.previous.txt", "cloud_log.txt"]
        .iter()
        .filter_map(|name| std::fs::read(logs.join(name)).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

fn parse(text: &str, wanted: impl Fn(u32) -> bool) -> HashMap<u32, Vec<SyncSession>> {
    let mut apps: HashMap<u32, Vec<SyncSession>> = HashMap::new();
    for line in text.lines() {
        let Some((head, id, message)) = line.split_once("[AppID ").and_then(|(head, rest)| {
            let (id, message) = rest.split_once("] ")?;
            Some((head, id.parse().ok()?, message.trim()))
        }) else {
            continue;
        };
        if !wanted(id) {
            continue;
        }
        let Some(time) = log_time(head) else {
            continue;
        };
        let sessions = apps.entry(id).or_default();
        if let Some(trigger) = message
            .strip_prefix("Starting sync (")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            sessions.push(SyncSession {
                started_at: time,
                finished_at: time,
                trigger: trigger.trim_end_matches(',').to_string(),
                from_change: None,
                to_change: None,
                mode: None,
                batch_id: None,
                // 云同步关着时，日志就到这一行为止
                outcome: if trigger.contains("Sync Disabled") {
                    SyncOutcome::Off
                } else {
                    SyncOutcome::Unfinished
                },
                conflict: false,
                offline: false,
                events: Vec::new(),
                lines: Vec::new(),
            });
        }
        if let Some(session) = sessions.last_mut() {
            session.read(time, message);
        }
    }
    apps
}

impl SyncSession {
    fn read(&mut self, time: i64, message: &str) {
        self.finished_at = time;
        self.lines.push((time, message.to_string()));

        for (prefix, action) in [
            ("Upload OK for file ", SyncAction::Uploaded),
            ("Download OK for file ", SyncAction::Downloaded),
            ("Delete OK for file ", SyncAction::DeletedInCloud),
            ("Locally deleted file ", SyncAction::DeletedLocally),
            ("Need to forget file ", SyncAction::Forgotten),
            ("Upload No match for file ", SyncAction::Refused),
        ] {
            if let Some(file) = message.strip_prefix(prefix) {
                self.events.push(SyncEvent {
                    time,
                    action,
                    file: file.to_string(),
                });
                return;
            }
        }

        if message.contains("sync from local change number") {
            let mut numbers = message
                .split('\'')
                .skip(1)
                .step_by(2)
                .map(|n| n.parse().ok());
            self.from_change = numbers.next().flatten();
            self.to_change = numbers.next().flatten();
            self.mode = ["full", "delta"]
                .into_iter()
                .find(|mode| message.contains(&format!("({mode})")))
                .map(str::to_string);
        } else if let Some(rest) = message.strip_prefix("Upload batch initiated, ID: ") {
            self.batch_id = rest.split(',').next().map(str::to_string);
        } else if let Some(change) = message.strip_prefix("Successfully synced to ChangeNumber ") {
            self.to_change = change.trim().parse().ok().or(self.to_change);
            self.outcome = SyncOutcome::Synced;
        } else if message.starts_with("Currently already synced")
            || message.ends_with("complete, result OK")
        {
            self.outcome = SyncOutcome::Synced;
        } else if message.starts_with("Failed sync") {
            self.outcome = SyncOutcome::Failed;
            self.offline = message.contains("[login=false]");
        } else if (message == "Eval complete"
            || message == "Init cache request complete"
            // 查配额也写成一次同步；没有改动的同步最后只写记录文件
            || message.starts_with("GetAppQuotaUsage - ")
            || message.starts_with("YldWriteCacheDirectoryToFile - "))
            && self.outcome == SyncOutcome::Unfinished
        {
            self.outcome = SyncOutcome::Checked;
        }
        if message.contains("due to conflict") {
            self.conflict = true;
            self.outcome = SyncOutcome::Failed;
        }
    }
}

// "[2026-12-23 10:16:15] " 或 "[2026-12-23 10:16:15] [U:1:1] "，时间是本地时间
fn log_time(head: &str) -> Option<i64> {
    let stamp = head.strip_prefix('[')?.split(']').next()?;
    let time = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").ok()?;
    Some(
        Local
            .from_local_datetime(&time)
            .earliest()?
            .timestamp_millis(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
[2026-12-23 10:16:15] [AppID 480] Starting sync (up,)
[2026-12-23 10:16:15] [AppID 7] Starting sync (down,)
[2026-12-23 10:16:15] [AppID 480] Upload batch initiated, ID: 1511517336418445068, ChangeNumber: 8, App Build ID: 0
[2026-12-23 10:16:19] [AppID 480] Upload OK for file saves/slot 1.txt
[2026-12-23 10:16:19] [AppID 480] Upload complete, result OK
[2026-12-23 10:46:10] [AppID 480] Starting sync (down,)
[2026-12-23 10:46:11] [AppID 480] Attempting to sync from local change number '9' to global change number '10' (delta)
[2026-12-23 10:46:11] [AppID 480] Locally deleted file saves/slot 1.txt
[2026-12-23 10:46:11] [AppID 480] Successfully synced to ChangeNumber 10
[2026-12-23 10:50:00] [AppID 480] Starting sync (eval,)
[2026-12-23 10:50:00] [U:1:1] [AppID 480] Eval complete
[2026-12-23 10:51:00] [AppID 480] Starting sync (up,)
[2026-12-23 10:51:00] [AppID 480] Upload failed due to conflicts in build list
";

    #[test]
    fn each_sync_of_the_app_is_one_session() {
        let sessions = &parse(LOG, |id| id == 480)[&480];
        let outcomes: Vec<_> = sessions.iter().map(|s| s.outcome).collect();
        assert_eq!(
            outcomes,
            [
                SyncOutcome::Synced,
                SyncOutcome::Synced,
                SyncOutcome::Checked,
                SyncOutcome::Failed
            ]
        );
        assert!(sessions[3].conflict);
    }

    #[test]
    fn a_file_the_servers_refuse_is_told_apart_from_an_upload() {
        let log = "\
[2026-12-27 10:16:15] [AppID 480] Starting sync (up,AC Exit)
[2026-12-27 10:16:19] [AppID 480] Upload No match for file %WinAppDataLocal%scfm/1.txt
";
        let session = &parse(log, |id| id == 480)[&480][0];
        assert_eq!(session.events[0].action, SyncAction::Refused);
        assert_eq!(session.events[0].file, "%WinAppDataLocal%scfm/1.txt");
    }

    #[test]
    fn an_upload_names_its_batch_and_files() {
        let session = &parse(LOG, |id| id == 480)[&480][0];
        assert_eq!(session.batch_id.as_deref(), Some("1511517336418445068"));
        assert_eq!(session.events[0].action, SyncAction::Uploaded);
        assert_eq!(session.events[0].file, "saves/slot 1.txt");
        assert_eq!(session.finished_at - session.started_at, 4000);
    }

    #[test]
    fn a_download_that_deletes_a_local_file_says_so() {
        let session = &parse(LOG, |id| id == 480)[&480][1];
        assert_eq!(session.events[0].action, SyncAction::DeletedLocally);
        assert_eq!(
            (session.from_change, session.to_change),
            (Some(9), Some(10))
        );
        assert_eq!(session.mode.as_deref(), Some("delta"));
    }

    #[test]
    fn asking_for_the_quota_is_no_sync_still_running() {
        let log = "\
[2026-12-25 01:16:53] [AppID 760] Starting sync (Get App Quota Usage,)
[2026-12-25 01:16:53] [AppID 760] GetAppQuotaUsage - Success
";
        assert_eq!(parse(log, |_| true)[&760][0].outcome, SyncOutcome::Checked);
    }

    #[test]
    fn a_game_with_its_cloud_off_is_not_syncing_after_it_quits() {
        let log = "[2026-12-27 02:49:40] [AppID 480] Starting sync (AC Exit,Sync Disabled,)\n";
        assert_eq!(parse(log, |_| true)[&480][0].outcome, SyncOutcome::Off);

        let signed_out = format!(
            "{log}[2026-12-27 02:49:40] [AppID 480] Failed sync for 'AC Exit,Sync Disabled,' [login=false][offlineMode=true]\n"
        );
        let session = &parse(&signed_out, |_| true)[&480][0];
        assert_eq!(
            (session.outcome, session.offline),
            (SyncOutcome::Failed, true)
        );
    }

    #[test]
    fn the_syncs_of_two_apps_are_kept_apart() {
        let apps = parse(LOG, |_| true);
        assert_eq!((apps[&480].len(), apps[&7].len()), (4, 1));
    }
}
