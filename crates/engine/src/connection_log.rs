//! 把 Steam 的 connection_log.txt 还原成一次次断线：什么时候断的、为什么、怎么重连上的。

use chrono::{Local, NaiveDateTime, TimeZone};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 日志只读最后这么多，够看几天。
const TAIL: u64 = 2 * 1024 * 1024;
const KEPT: usize = 20;
/// 网卡断开后，Steam 要过一会儿才发现连接没了。
const DEVICE_DELAY: i64 = 15_000;

#[derive(Debug, Clone, PartialEq)]
pub enum LinkStep {
    /// 连接断了；`reason` 是 Steam 的原话。
    Disconnected {
        reason: String,
    },
    /// Steam 说它不会自己重连。
    StaysOffline {
        reason: String,
    },
    /// 网卡断开。
    NetworkLost,
    NetworkBack,
    /// 过这么多秒再试。
    Waiting {
        seconds: f64,
        attempt: u32,
    },
    /// 向目录要服务器列表的结果；0 表示没要到，用上次的列表。
    ServerList {
        servers: u32,
    },
    /// 试探服务器：试了几台，几台有回应。
    Probing {
        tried: u32,
        answered: u32,
    },
    Connecting {
        server: String,
    },
    Connected,
    ConnectFailed,
    LoggingOn,
    /// 服务器没让登录。
    Refused {
        reason: String,
    },
    LoggedOn,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkEvent {
    /// Unix 毫秒。
    pub time: i64,
    pub step: LinkStep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutageCause {
    /// 连接被对面或中间的代理关掉。
    Closed,
    /// 这台电脑断网。
    Network,
    /// 用户退出登录，或切换到离线模式。
    SignedOut,
    /// 同一个账号在别处登录。
    Elsewhere,
}

/// 从断开到重新登录。
#[derive(Debug, Clone, PartialEq)]
pub struct Outage {
    /// Unix 毫秒。
    pub started_at: i64,
    /// 还没恢复时没有。
    pub ended_at: Option<i64>,
    pub cause: OutageCause,
    /// 断开的那条连接经过这台电脑上的哪个代理，例如 `127.0.0.1:7890`。
    pub proxy: Option<String>,
    pub events: Vec<LinkEvent>,
    /// 日志原文，去掉了账号和登录凭据。
    pub lines: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LinkHistory {
    /// 这次登录是什么时候成功的；离线时没有。
    pub online_since: Option<i64>,
    /// 现在连着的服务器。
    pub server: Option<String>,
    /// 这条连接用的协议，例如 `WebSocket`。
    pub transport: Option<String>,
    /// 最近的在前。
    pub outages: Vec<Outage>,
}

pub fn read(steam_path: &Path) -> LinkHistory {
    let path = steam_path.join("logs").join("connection_log.txt");
    parse(&tail(&path).unwrap_or_default())
}

fn tail(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse(text: &str) -> LinkHistory {
    let mut history = LinkHistory::default();
    let mut current: Option<Outage> = None;
    let mut device_lost = None;
    let mut connecting = None;
    for (time, message) in text.lines().filter_map(entry) {
        // 退出登录后日志换了一段：是 Steam 退出，不是断线。被强制结束的那次没有 ended
        if message.starts_with("Log session ")
            && current
                .as_ref()
                .is_some_and(|outage| outage.cause == OutageCause::SignedOut)
        {
            current = None;
            continue;
        }
        let step = step(message);
        match &step {
            Some(LinkStep::NetworkLost) => device_lost = Some(time),
            Some(LinkStep::Connecting { server }) => {
                connecting = Some((server.clone(), transport(message)));
            }
            _ => {}
        }
        if let (
            None,
            Some(step @ (LinkStep::Disconnected { .. } | LinkStep::StaysOffline { .. })),
        ) = (&current, &step)
        {
            let lost = device_lost.filter(|lost| time - lost <= DEVICE_DELAY);
            let mut events = Vec::new();
            events.extend(lost.map(|time| LinkEvent {
                time,
                step: LinkStep::NetworkLost,
            }));
            current = Some(Outage {
                started_at: time,
                ended_at: None,
                cause: cause(step, lost.is_some()),
                proxy: local_proxy(message),
                events,
                lines: Vec::new(),
            });
            history.online_since = None;
            history.server = None;
            history.transport = None;
        }
        let Some(outage) = &mut current else {
            // 日志从中间读起时，第一次登录之前的断线没有开头
            if step == Some(LinkStep::LoggedOn) {
                history.sign_in(time, connecting.take());
            }
            continue;
        };
        if let Some(line) = without_account(message) {
            outage.lines.push((time, line));
        }
        let Some(step) = step else {
            continue;
        };
        if let LinkStep::StaysOffline { .. } = &step {
            outage.cause = cause(&step, false);
        }
        let restored = step == LinkStep::LoggedOn;
        outage.add(time, step);
        if restored {
            outage.ended_at = Some(time);
            history.sign_in(time, connecting.take());
            history.outages.extend(current.take());
        }
    }
    history.outages.extend(current);
    history.outages.reverse();
    history.outages.truncate(KEPT);
    history
}

impl LinkHistory {
    fn sign_in(&mut self, time: i64, connection: Option<(String, Option<String>)>) {
        let (server, transport) = connection.unzip();
        self.online_since = Some(time);
        self.server = server;
        self.transport = transport.flatten();
    }
}

impl Outage {
    // 试探一台服务器写一行，合成一步
    fn add(&mut self, time: i64, step: LinkStep) {
        if let LinkStep::Probing {
            tried: more,
            answered: well,
        } = &step
            && let Some(LinkEvent {
                step: LinkStep::Probing { tried, answered },
                ..
            }) = self.events.last_mut()
        {
            *tried += more;
            *answered += well;
            return;
        }
        self.events.push(LinkEvent { time, step });
    }
}

fn cause(step: &LinkStep, device_lost: bool) -> OutageCause {
    match step {
        LinkStep::StaysOffline { reason } if reason.contains("Elsewhere") => OutageCause::Elsewhere,
        LinkStep::StaysOffline { .. } => OutageCause::SignedOut,
        _ if device_lost => OutageCause::Network,
        _ => OutageCause::Closed,
    }
}

// "Connect() starting connection (eNetQOSLevelLow, cmp1-lax1.steamserver.net:443, WebSocket)"
fn transport(message: &str) -> Option<String> {
    let last = message.strip_suffix(')')?.rsplit(", ").next()?;
    Some(last.to_string())
}

// "[2026-12-25 07:04:25] [Logged Off, 4, 0] [U:1:1] 内容"，状态和账号不一定有
fn entry(line: &str) -> Option<(i64, &str)> {
    let (stamp, rest) = line.strip_prefix('[')?.split_once("] ")?;
    let time = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").ok()?;
    let time = Local
        .from_local_datetime(&time)
        .earliest()?
        .timestamp_millis();
    let mut message = rest;
    while let Some((_, rest)) = message
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
    {
        message = rest;
    }
    Some((time, message.trim()))
}

fn step(message: &str) -> Option<LinkStep> {
    let quoted = |index: usize| {
        message
            .split('\'')
            .nth(index * 2 + 1)
            .unwrap_or_default()
            .to_string()
    };
    if let Some(rest) = message.strip_prefix("ConnectionDisconnected(") {
        return Some(match rest.split_once("not auto reconnecting due to ") {
            Some((_, reason)) => LinkStep::StaysOffline {
                reason: reason.to_string(),
            },
            None => LinkStep::Disconnected { reason: quoted(0) },
        });
    }
    if let Some(rest) = message.strip_prefix("StartAutoReconnect() will start in ") {
        return Some(LinkStep::Waiting {
            seconds: rest.split(' ').next()?.parse().ok()?,
            attempt: number_after(rest, "attempt ")?,
        });
    }
    if message.starts_with("GetCMListForConnect -- web API call failed") {
        return Some(LinkStep::ServerList { servers: 0 });
    }
    if let Some(rest) = message.strip_prefix("GetCMListForConnect -- got ") {
        return Some(LinkStep::ServerList {
            servers: rest.split(' ').next()?.parse::<u32>().ok()? + number_after(rest, "and ")?,
        });
    }
    if let Some(rest) = message.strip_prefix("PingWebSocketCM() ") {
        return if rest.ends_with("starting...") {
            Some(LinkStep::Probing {
                tried: 1,
                answered: 0,
            })
        } else if rest.contains(" results: ") {
            Some(LinkStep::Probing {
                tried: 0,
                answered: 1,
            })
        } else {
            None
        };
    }
    if let Some(rest) = message.strip_prefix("Connect() starting connection (") {
        return Some(LinkStep::Connecting {
            server: rest.split(", ").nth(1)?.to_string(),
        });
    }
    if message.starts_with("ConnectionCompleted()") {
        return Some(LinkStep::Connected);
    }
    if message.starts_with("ConnectFailed(") {
        return Some(LinkStep::ConnectFailed);
    }
    if message.starts_with("Logging on") {
        return Some(LinkStep::LoggingOn);
    }
    if message.starts_with("RecvMsgClientLogOnResponse() : ")
        && !message.contains("processing complete")
        && !message.contains(", ignored")
    {
        let answer = quoted(0);
        return Some(if answer == "OK" {
            LinkStep::LoggedOn
        } else {
            LinkStep::Refused { reason: answer }
        });
    }
    if message.starts_with("CCMInterface::OnNetworkDeviceStateChange -- Lost device")
        && !message.contains("does not match")
    {
        return Some(LinkStep::NetworkLost);
    }
    if message.starts_with("CCMInterface::OnNetworkDeviceStateChange -- Saw device up") {
        return Some(LinkStep::NetworkBack);
    }
    None
}

fn number_after(text: &str, label: &str) -> Option<u32> {
    let rest = text.split_once(label)?.1;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

// "… : 'OK' (127.0.0.1:7979, WebSocket)"：地址是本机，说明连接先到这台电脑上的代理
fn local_proxy(message: &str) -> Option<String> {
    let address = message.rsplit_once(" (")?.1.split(',').next()?;
    address
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|address| address.ip().is_loopback())
        .then(|| address.to_string())
}

fn without_account(message: &str) -> Option<String> {
    if message.contains("JWT") || message.contains("SetSteamID") {
        return None;
    }
    let mut line = String::with_capacity(message.len());
    let mut rest = message;
    while let Some((before, after)) = rest.split_once("[U:") {
        line.push_str(before.trim_end());
        rest = after.split_once(']').map_or("", |(_, after)| after);
    }
    line.push_str(rest);
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
[2026-12-25 04:43:53] [Connecting, 4, 27] [U:1:42] Connect() starting connection (eNetQOSLevelLow, cmp1-lax1.steamserver.net:443, WebSocket)
[2026-12-25 04:43:58] [Logging On, 4, 27] [U:1:42] RecvMsgClientLogOnResponse() : [U:1:42] 'OK'
[2026-12-25 07:04:25] [Logged Off, 4, 0] [U:1:42] ConnectionDisconnected('Disconnected By Remote Host') : 'OK' (127.0.0.1:7979, WebSocket)
[2026-12-25 07:04:25] [Logged Off, 4, 0] [U:1:42] StartAutoReconnect() will start in 16.0 seconds (attempt 1)
[2026-12-25 07:06:08] GetCMListForConnect -- web API call failed (status = 200)
[2026-12-25 07:06:09] [Connecting, 4, 0] [U:1:42] PingWebSocketCM() (cmp2-lax1.steamserver.net:443) starting...
[2026-12-25 07:06:09] [Connecting, 4, 0] [U:1:42] PingWebSocketCM() (cmp2-dfw2.steamserver.net:27018) starting...
[2026-12-25 07:06:15] [Connecting, 4, 0] [U:1:42] PingWebSocketCM() (cmp2-lax1.steamserver.net:443) failed talking to cm (timeout/neterror - Invalid)
[2026-12-25 07:06:16] [Connecting, 4, 0] [U:1:42] PingWebSocketCM() (cmp2-dfw2.steamserver.net:27018) results: 275.3906ms + load 12.0000
[2026-12-25 07:06:51] [Connecting, 4, 31] [U:1:42] Connect() starting connection (eNetQOSLevelLow, cmp2-dfw2.steamserver.net:27018, WebSocket)
[2026-12-25 07:06:54] [Connecting, 4, 31] [U:1:42] ConnectionCompleted() (198.18.0.170:27018, WebSocket) local address (127.0.0.1:63091)
[2026-12-25 07:06:54] [Connected, 4, 31] [U:1:42] Logging on [U:1:42]
[2026-12-25 07:06:54] [Logging On, 4, 31] [U:1:42] Using JWT 99, persistence: 1, steamid: [U:1:42], issued: Mon Jan 19 00:46:22 2026
[2026-12-25 07:06:58] [Logging On, 4, 31] [U:1:42] RecvMsgClientLogOnResponse() : [U:1:42] 'OK'
[2026-12-25 07:06:58] [Logged On, 4, 31] [U:1:42] RecvMsgClientLogOnResponse() : processing complete
";

    #[test]
    fn an_outage_runs_from_the_disconnect_to_the_next_sign_in() {
        let history = parse(LOG);
        let [outage] = history.outages.as_slice() else {
            panic!("{:?}", history.outages);
        };
        assert_eq!(
            outage.ended_at.unwrap() - outage.started_at,
            (2 * 60 + 33) * 1000
        );
        assert_eq!(history.online_since, outage.ended_at);
        assert_eq!(
            history.server.as_deref(),
            Some("cmp2-dfw2.steamserver.net:27018")
        );
        assert_eq!(history.transport.as_deref(), Some("WebSocket"));
        assert_eq!(outage.cause, OutageCause::Closed);
        assert_eq!(outage.proxy.as_deref(), Some("127.0.0.1:7979"));
    }

    #[test]
    fn every_step_of_the_reconnect_is_kept_and_probes_are_counted_together() {
        let steps: Vec<_> = parse(LOG).outages[0]
            .events
            .iter()
            .map(|event| event.step.clone())
            .collect();
        assert_eq!(
            steps,
            [
                LinkStep::Disconnected {
                    reason: "Disconnected By Remote Host".into()
                },
                LinkStep::Waiting {
                    seconds: 16.0,
                    attempt: 1
                },
                LinkStep::ServerList { servers: 0 },
                LinkStep::Probing {
                    tried: 2,
                    answered: 1
                },
                LinkStep::Connecting {
                    server: "cmp2-dfw2.steamserver.net:27018".into()
                },
                LinkStep::Connected,
                LinkStep::LoggingOn,
                LinkStep::LoggedOn,
            ]
        );
    }

    #[test]
    fn the_log_lines_name_no_account_and_no_credential() {
        let outage = &parse(LOG).outages[0];
        assert!(
            outage
                .lines
                .iter()
                .all(|(_, line)| !line.contains("U:1") && !line.contains("JWT"))
        );
    }

    #[test]
    fn an_outage_without_a_later_sign_in_is_still_open() {
        let cut = LOG.split_inclusive('\n').take(4).collect::<String>();
        let history = parse(&cut);
        assert_eq!(history.online_since, None);
        assert_eq!(history.outages[0].ended_at, None);
    }

    const SIGN_OUT: &str = "\
[2026-12-25 11:11:58] [Logged Off, 0, 0] [U:1:42] ConnectionDisconnected('Disconnected By Remote Host') : 'OK' (127.0.0.1:7979, WebSocket)
[2026-12-25 11:11:58] [Logged Off, 0, 0] [U:1:42] ConnectionDisconnected() not auto reconnecting due to user initiated logoff
";

    #[test]
    fn quitting_steam_is_no_outage() {
        let ended = "[2026-12-25 11:12:00] [Logged Off, 0, 0] [U:1:42] Log session ended\n";
        let history = parse(&format!("{LOG}{SIGN_OUT}{ended}"));
        assert_eq!(history.outages.len(), 1);
        assert_eq!(history.online_since, None);
    }

    #[test]
    fn steam_that_was_forced_to_quit_and_started_again_had_no_outage() {
        let next = "\
[2026-12-25 11:12:04] Log session started
[2026-12-25 11:12:10] [Logging On, 4, 1] [U:1:42] RecvMsgClientLogOnResponse() : [U:1:42] 'OK'
";
        let history = parse(&format!("{LOG}{SIGN_OUT}{next}"));
        assert_eq!(history.outages.len(), 1);
        assert!(history.online_since > history.outages[0].ended_at);
    }

    #[test]
    fn signing_out_while_steam_keeps_running_is_listed() {
        let history = parse(SIGN_OUT);
        assert_eq!(history.outages[0].cause, OutageCause::SignedOut);
    }

    #[test]
    fn a_sign_in_elsewhere_is_not_taken_for_a_network_problem() {
        let history = parse(
            "[2026-12-24 09:00:00] [Logged Off, 4, 0] [U:1:42] ConnectionDisconnected() not auto reconnecting due to Logged In Elsewhere\n",
        );
        assert_eq!(history.outages[0].cause, OutageCause::Elsewhere);
    }
}
