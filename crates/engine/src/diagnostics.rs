//! 给反馈问题用的诊断信息，去掉了账号、用户名和密码；还有到 Steam 云的网络检测。

use crate::operations::{Operation, Task};
use crate::{cloud_log, config, logger, steam_process, vdf_parser::VdfParser};
use anyhow::Result;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOG_LINES: usize = 400;
const OPERATIONS: usize = 20;
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

/// 一份纯文本报告；`app_ids` 是要附上同步日志的应用。
pub fn report(version: &str, app_ids: &[u32], operations: &[Operation]) -> Result<String> {
    let steam = VdfParser::new();
    let mut text = String::new();
    writeln!(text, "Steam Cloud File Manager {version}")?;
    writeln!(text, "{} {}", std::env::consts::OS, std::env::consts::ARCH)?;
    match &steam {
        Ok(steam) => writeln!(text, "Steam: {}", steam.get_steam_path().display())?,
        Err(e) => writeln!(text, "Steam: {e:#}")?,
    }
    writeln!(text, "Steam running: {}", steam_process::is_steam_running())?;

    // 逐项列出，新加的设置不会不经考虑就进到报告里
    let settings = config::get_config();
    writeln!(text, "\n== config ==")?;
    writeln!(
        text,
        "custom steam folder: {}",
        settings.paths.steam_path.is_some()
    )?;
    writeln!(
        text,
        "custom backup folder: {}",
        settings.backup.folder.is_some()
    )?;
    writeln!(text, "backup remote: {}", settings.backup.remote.is_some())?;
    writeln!(
        text,
        "automatic backups kept: {:?}",
        settings.backup.keep_automatic
    )?;
    writeln!(
        text,
        "cloud changes: {}",
        settings.steam.cloud_changes_enabled
    )?;
    writeln!(
        text,
        "ufs injection: {}",
        settings.steam.ufs_injection_enabled
    )?;
    writeln!(text, "language: {}", settings.appearance.language)?;

    writeln!(text, "\n== operations ==")?;
    for operation in operations.iter().take(OPERATIONS) {
        let operation = without_remote(operation.clone());
        writeln!(text, "{}", serde_json::to_string(&operation)?)?;
    }

    if let Ok(steam) = &steam {
        for app_id in app_ids {
            writeln!(text, "\n== cloud_log.txt, App {app_id} ==")?;
            let sessions = cloud_log::sync_sessions(steam.get_steam_path(), *app_id);
            for session in sessions.iter().take(5).rev() {
                for (time, line) in &session.lines {
                    writeln!(text, "{time} {line}")?;
                }
            }
        }
    }

    writeln!(text, "\n== app.log ==")?;
    if let Ok(log) = std::fs::read_to_string(logger::get_current_log_file()?) {
        let lines: Vec<&str> = log.lines().collect();
        for line in &lines[lines.len().saturating_sub(LOG_LINES)..] {
            writeln!(text, "{line}")?;
        }
    }

    let account = steam.as_ref().ok().map(|steam| steam.get_user_id());
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    Ok(redact(&text, account, home.as_deref().map(Path::new)))
}

// 远端的名字和路径可能说明用户是谁
fn without_remote(mut operation: Operation) -> Operation {
    if let Task::CopyBackups { remote, .. } = &mut operation.task {
        let original = std::mem::replace(remote, "<remote>".to_string());
        // rclone 的错误里可能只写名字，也可能只写路径
        let (name, path) = original.split_once(':').unwrap_or((&original, ""));
        for step in &mut operation.steps {
            step.facts.retain(|(name, _)| name == "rclone");
            if let Some(error) = &mut step.error {
                for part in [original.as_str(), path, name] {
                    if !part.is_empty() {
                        *error = error.replace(part, "<remote>");
                    }
                }
            }
        }
    }
    operation
}

// 去掉账号编号、用户目录，网址只留协议和主机：路径里可能有下载签名，前面可能有账号密码
fn redact(text: &str, account: Option<&str>, home: Option<&Path>) -> String {
    let mut text = text.to_string();
    if let Some(home) = home.map(|home| home.display().to_string())
        && home.len() > 1
    {
        text = text.replace(&home, "~");
        // JSON 里的反斜杠是转义过的
        text = text.replace(&home.replace('\\', "\\\\"), "~");
    }
    if let Some(account) = account.filter(|account| account.len() > 1) {
        text = without_number(&text, |number| number == account);
    }
    // SteamID64 都是 7656119 开头的 17 位数
    text = without_number(&text, |number| {
        number.len() == 17 && number.starts_with("7656119")
    });
    text.lines()
        .map(|line| without_user_folder(&without_url_details(line)))
        .collect::<Vec<_>>()
        .join("\n")
}

// 把符合条件的整个数字换成 `<account>`
fn without_number(text: &str, matches: impl Fn(&str) -> bool) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let end = rest[start..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(rest.len(), |length| start + length);
        clean.push_str(&rest[..start]);
        let number = &rest[start..end];
        clean.push_str(if matches(number) { "<account>" } else { number });
        rest = &rest[end..];
    }
    clean + rest
}

// `userdata/12345/7` 里也可能是这台电脑上别的账号
fn without_user_folder(line: &str) -> String {
    let mut clean = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("userdata") {
        let (before, after) = rest.split_at(start + "userdata".len());
        clean.push_str(before);
        let number = after.trim_start_matches(['/', '\\']);
        let separator = &after[..after.len() - number.len()];
        let end = number
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(number.len());
        clean.push_str(separator);
        if !separator.is_empty() && end > 0 {
            clean.push_str("<account>");
            rest = &number[end..];
        } else {
            rest = number;
        }
    }
    clean + rest
}

// `https://user:password@host/path?signature` → `https://host/…`
fn without_url_details(line: &str) -> String {
    let mut clean = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("://") {
        let (before, after) = rest.split_at(start + "://".len());
        clean.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\''))
            .unwrap_or(after.len());
        let url = &after[..end];
        // 密码里可能有斜杠或问号，所以先按最后一个 @ 去掉账号
        let host = url.rsplit_once('@').map_or(url, |(_, host)| host);
        let host_end = host.find(['/', '?', '#']).unwrap_or(host.len());
        clean.push_str(&host[..host_end]);
        if host_end < host.len() {
            clean.push_str("/…");
        }
        rest = &after[end..];
    }
    clean + rest
}

/// 一台服务器有没有回应。
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub host: String,
    pub elapsed_ms: u32,
    /// 连不上的原因。
    pub error: Option<String>,
}

/// 连一下 Steam 的网页服务，以及 Steam 自己最近传云存档用过的服务器。只发空的 HEAD 请求，不带内容。
pub fn probe_steam_cloud(steam_path: Option<&Path>) -> Vec<Probe> {
    let mut hosts = vec!["api.steampowered.com".to_string()];
    hosts.extend(steam_path.map(storage_hosts).unwrap_or_default());
    std::thread::scope(|scope| {
        let probes: Vec<_> = hosts
            .into_iter()
            .map(|host| scope.spawn(move || probe(host)))
            .collect();
        probes
            .into_iter()
            .filter_map(|probe| probe.join().ok())
            .collect()
    })
}

// 用 HTTPS 而不是只建立 TCP 连接：开着代理虚拟网卡时，TCP 总是立刻成功
fn probe(host: String) -> Probe {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .timeout_global(Some(PROBE_TIMEOUT))
        .build()
        .new_agent();
    let clock = Instant::now();
    let reply = agent.head(format!("https://{host}/")).call();
    Probe {
        host,
        elapsed_ms: u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX),
        error: reply.err().map(|e| e.to_string()),
    }
}

// cloud_log.txt 里最近出现的存储服务器，最多三台
fn storage_hosts(steam_path: &Path) -> Vec<String> {
    let log = steam_path.join("logs").join("cloud_log.txt");
    let text = std::fs::read(log).unwrap_or_default();
    let mut hosts: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(&text).lines().rev() {
        let Some(host) = line
            .split_once("host: ")
            .and_then(|(_, rest)| rest.split([')', ' ', ',']).next())
        else {
            continue;
        };
        if host.contains('.') && !hosts.iter().any(|known| known == host) {
            hosts.push(host.to_string());
        }
        if hosts.len() == 3 {
            break;
        }
    }
    hosts
}

/// 把报告写到 `path`。
pub fn save(path: PathBuf, report: &str) -> Result<()> {
    std::fs::write(&path, report)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_no_account_or_home_folder() {
        let text = "userdata/39876/7 of 76561197960305604 at /home/ada/.steam";
        let clean = redact(text, Some("39876"), Some(Path::new("/home/ada")));
        assert_eq!(clean, "userdata/<account>/7 of <account> at ~/.steam");
    }

    #[test]
    fn other_accounts_on_the_computer_are_left_out_too() {
        let text = r"C:\Steam\userdata\555\7 and 76561198000000000";
        let clean = redact(text, Some("39876"), None);
        assert_eq!(clean, r"C:\Steam\userdata\<account>\7 and <account>");
    }

    #[test]
    fn a_failed_copy_does_not_name_the_remote() {
        let operation: Operation = serde_json::from_value(serde_json::json!({
            "id": 1, "kind": "send_backups", "app_id": 0, "app_name": "", "state": "failed",
            "finished_at": 2, "files": [], "output": null,
            "task": { "type": "copy_backups", "remote": "adas-nas:private/saves", "fetch": false },
            "steps": [{
                "kind": "transfer", "state": "failed", "started_at": 1, "finished_at": 2,
                "done": 0, "total": 0, "calls": [], "facts": [["to", "adas-nas:private/saves"]],
                "error": "adas-nas: cannot open private/saves",
            }],
        }))
        .unwrap();

        let text = serde_json::to_string(&without_remote(operation)).unwrap();

        assert!(
            !text.contains("adas-nas") && !text.contains("private/saves"),
            "{text}"
        );
    }

    #[test]
    fn a_number_that_only_contains_the_account_stays() {
        assert_eq!(redact("size 1398761", Some("39876"), None), "size 1398761");
    }

    #[test]
    fn addresses_keep_only_their_host() {
        assert_eq!(
            redact(
                "proxy http://ada:p@s/s@10.0.0.1:80 got https://a.b/f?sig=x \"end\"",
                None,
                None
            ),
            "proxy http://10.0.0.1:80 got https://a.b/… \"end\""
        );
    }
}
