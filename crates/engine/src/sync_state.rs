//! 每个游戏的云同步状态：以 Steam 自己记在 localconfig.vdf 里的为准，再用 cloud_log.txt 补上刚发生的事。

use crate::cloud_log::{SyncOutcome, SyncSession};
use std::collections::HashMap;
use std::path::Path;

/// 日志这么久没有新内容，就不当作还在同步。
const STALLED: i64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    Synchronized,
    InProgress,
    /// 云端有这台电脑还没下载的内容。
    ChangesInCloud,
    /// 这台电脑上有还没上传的内容。
    ChangesLocally,
    /// 两边都有对方没有的改动。
    ChangesOnBoth,
    /// 要用户选保留哪一边。
    Conflict,
    /// 上次同步没有成功。
    Failed,
    /// 这个游戏的云同步被关掉了。
    Disabled,
    /// Steam 没有记录。
    Unknown,
}

/// Steam 记下的状态，和记下的时间（Unix 毫秒）。
#[derive(Debug, Clone, Default)]
pub struct Recorded {
    states: HashMap<u32, SyncState>,
    written_at: i64,
}

impl Recorded {
    pub fn read(steam_path: &Path, user_id: &str) -> Self {
        let user = steam_path.join("userdata").join(user_id);
        let local = user.join("config").join("localconfig.vdf");
        let shared = user.join("7").join("remote").join("sharedconfig.vdf");
        let text = |path: &Path| {
            std::fs::read(path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default()
        };
        Self {
            states: parse(&text(&local), &text(&shared)),
            written_at: modified_at(&local),
        }
    }

    /// 一个游戏现在的状态。`sessions` 是它在日志里的同步，最近的在前。
    pub fn state(&self, app_id: u32, sessions: &[SyncSession], now: i64) -> SyncState {
        let recorded = self
            .states
            .get(&app_id)
            .copied()
            .unwrap_or(SyncState::Unknown);
        if sessions.first().is_some_and(|latest| {
            latest.outcome == SyncOutcome::Unfinished && now - latest.finished_at < STALLED
        }) {
            return SyncState::InProgress;
        }
        if matches!(recorded, SyncState::Disabled | SyncState::Conflict) {
            return recorded;
        }
        // 只比较没传输的同步不改变状态
        let last = sessions
            .iter()
            .find(|session| matches!(session.outcome, SyncOutcome::Synced | SyncOutcome::Failed));
        match last {
            Some(last) if last.conflict => SyncState::Conflict,
            Some(last) if last.outcome == SyncOutcome::Failed => SyncState::Failed,
            // Steam 隔一段时间才把状态写进文件
            Some(last) if last.finished_at > self.written_at => SyncState::Synchronized,
            _ if recorded == SyncState::InProgress => SyncState::Unknown,
            _ => recorded,
        }
    }
}

/// 同步日志和状态文件最后一次变化的时间，Unix 毫秒；都没有时为 0。
pub fn changed_at(steam_path: &Path, user_id: &str) -> i64 {
    [
        steam_path.join("logs").join("cloud_log.txt"),
        steam_path
            .join("userdata")
            .join(user_id)
            .join("config")
            .join("localconfig.vdf"),
    ]
    .iter()
    .map(|path| modified_at(path))
    .max()
    .unwrap_or_default()
}

fn modified_at(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|data| data.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_millis() as i64)
}

fn parse(local: &str, shared: &str) -> HashMap<u32, SyncState> {
    let mut states = HashMap::new();
    for_each_value(local, &mut |path, value| {
        if let [.., apps, app_id, cloud, "last_sync_state"] = path
            && apps.eq_ignore_ascii_case("apps")
            && *cloud == "cloud"
            && let Ok(app_id) = app_id.parse()
        {
            states.insert(app_id, state_named(value));
        }
    });
    for_each_value(shared, &mut |path, value| {
        if let [.., apps, app_id, key] = path
            && apps.eq_ignore_ascii_case("apps")
            && key.eq_ignore_ascii_case("cloudenabled")
            && let Ok(app_id) = app_id.parse()
        {
            if value == "0" {
                states.insert(app_id, SyncState::Disabled);
            } else if states.get(&app_id) == Some(&SyncState::Disabled) {
                // 刚打开，Steam 还没有再同步过，不知道两边怎样
                states.insert(app_id, SyncState::Unknown);
            }
        }
    });
    states
}

// Steam 客户端里的全部取值
fn state_named(name: &str) -> SyncState {
    match name {
        "synchronized" => SyncState::Synchronized,
        "inprogress" => SyncState::InProgress,
        "changesincloud" => SyncState::ChangesInCloud,
        "changeslocally" => SyncState::ChangesLocally,
        "changesincloudandlocally" => SyncState::ChangesOnBoth,
        "conflictingchanges" => SyncState::Conflict,
        "disabled" => SyncState::Disabled,
        _ => SyncState::Unknown,
    }
}

// 逐个给出 VDF 文本里的值和它的完整路径。Steam 写的文件每行一个键
pub(crate) fn for_each_value(text: &str, found: &mut dyn FnMut(&[&str], &str)) {
    let mut path: Vec<&str> = Vec::new();
    let mut name = None;
    for line in text.lines().map(str::trim) {
        match line {
            "{" => path.push(name.take().unwrap_or_default()),
            "}" => {
                path.pop();
            }
            _ => {
                let mut quoted = line.split('"').skip(1).step_by(2);
                let key = quoted.next();
                if let (Some(key), Some(value)) = (key, quoted.next()) {
                    path.push(key);
                    found(&path, value);
                    path.pop();
                } else {
                    name = key;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: &str = r#"
"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"apps"
				{
					"480"
					{
						"LastPlayed"		"1"
						"cloud"
						{
							"last_sync_state"		"changesincloud"
						}
					}
					"7"
					{
						"cloud"
						{
							"last_sync_state"		"synchronized"
						}
					}
				}
			}
		}
	}
}
"#;

    fn session(outcome: SyncOutcome, time: i64) -> SyncSession {
        SyncSession {
            started_at: time,
            finished_at: time,
            trigger: String::new(),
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

    fn recorded(written_at: i64) -> Recorded {
        Recorded {
            states: parse(LOCAL, ""),
            written_at,
        }
    }

    #[test]
    fn each_game_has_the_state_steam_recorded() {
        let recorded = recorded(1000);
        assert_eq!(recorded.state(480, &[], 2000), SyncState::ChangesInCloud);
        assert_eq!(recorded.state(7, &[], 2000), SyncState::Synchronized);
        assert_eq!(recorded.state(10, &[], 2000), SyncState::Unknown);
    }

    #[test]
    fn a_game_with_its_cloud_switched_off_is_disabled() {
        let shared = "\"Apps\"\n{\n\t\"480\"\n\t{\n\t\t\"cloudenabled\"\t\t\"0\"\n\t}\n}\n";
        assert_eq!(parse(LOCAL, shared)[&480], SyncState::Disabled);
    }

    #[test]
    fn a_game_with_its_cloud_just_switched_on_is_not_disabled_any_more() {
        let local = "\"Apps\"\n{\n\t\"480\"\n\t{\n\t\t\"cloud\"\n\t\t{\n\t\t\t\"last_sync_state\"\t\t\"disabled\"\n\t\t}\n\t}\n}\n";
        let shared = "\"Apps\"\n{\n\t\"480\"\n\t{\n\t\t\"cloudenabled\"\t\t\"1\"\n\t}\n}\n";
        assert_eq!(parse(local, shared)[&480], SyncState::Unknown);
        assert_eq!(parse(LOCAL, shared)[&7], SyncState::Synchronized);
    }

    #[test]
    fn a_sync_newer_than_the_record_counts() {
        let synced = [session(SyncOutcome::Synced, 1500)];
        assert_eq!(
            recorded(1000).state(480, &synced, 9000),
            SyncState::Synchronized
        );
        assert_eq!(
            recorded(2000).state(480, &synced, 9000),
            SyncState::ChangesInCloud
        );
    }

    #[test]
    fn a_failed_sync_is_not_hidden_by_the_record() {
        let failed = [
            session(SyncOutcome::Checked, 1600),
            session(SyncOutcome::Failed, 1500),
        ];
        assert_eq!(recorded(2000).state(7, &failed, 9000), SyncState::Failed);
    }

    #[test]
    fn a_sync_the_log_never_ended_is_in_progress_only_for_a_while() {
        let running = [session(SyncOutcome::Unfinished, 1500)];
        assert_eq!(
            recorded(1000).state(7, &running, 2000),
            SyncState::InProgress
        );
        assert_eq!(
            recorded(1000).state(7, &running, 1500 + STALLED),
            SyncState::Synchronized
        );
    }
}
