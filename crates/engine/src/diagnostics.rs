//! 给反馈问题用的诊断信息，去掉了账号、用户名和密码；还有到 Steam 云的网络检测。

use crate::operations::Operation;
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

    let settings = config::get_config();
    writeln!(text, "\n== config ==")?;
    writeln!(text, "{}", toml::to_string(&settings)?)?;

    writeln!(text, "== operations ==")?;
    for operation in operations.iter().take(OPERATIONS) {
        writeln!(text, "{}", serde_json::to_string(operation)?)?;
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

// 去掉账号编号、用户目录和网址里的账号密码
fn redact(text: &str, account: Option<&str>, home: Option<&Path>) -> String {
    let mut text = text.to_string();
    if let Some(home) = home.map(|home| home.display().to_string())
        && home.len() > 1
    {
        text = text.replace(&home, "~");
        // JSON 里的反斜杠是转义过的
        text = text.replace(&home.replace('\\', "\\\\"), "~");
    }
    if let Some(account) = account.and_then(|account| account.parse::<u64>().ok())
        && account > 0
    {
        // SteamID64 = 固定偏移 + 账号编号
        text = text.replace(&(76_561_197_960_265_728 + account).to_string(), "<steamid>");
        text = text.replace(&account.to_string(), "<account>");
    }
    text.lines()
        .map(without_password)
        .collect::<Vec<_>>()
        .join("\n")
}

// `scheme://user:password@host` → `scheme://…@host`
fn without_password(line: &str) -> String {
    let mut clean = String::new();
    let mut rest = line;
    while let Some(start) = rest.find("://") {
        let (before, after) = rest.split_at(start + 3);
        clean.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\''))
            .unwrap_or(after.len());
        match after[..end].rfind('@') {
            Some(at) => {
                clean.push('…');
                rest = &after[at..];
            }
            None => rest = after,
        }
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
        let text = "userdata/39876/7 steamid 76561197960305604 at /home/ada/.steam";
        let clean = redact(text, Some("39876"), Some(Path::new("/home/ada")));
        assert_eq!(clean, "userdata/<account>/7 steamid <steamid> at ~/.steam");
    }

    #[test]
    fn a_proxy_password_is_left_out() {
        assert_eq!(
            without_password("proxy http://ada:p@ss@10.0.0.1:80/x then https://a.b/c"),
            "proxy http://…@10.0.0.1:80/x then https://a.b/c"
        );
    }
}
