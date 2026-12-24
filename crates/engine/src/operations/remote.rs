//! 用 rclone 在备份文件夹和远端之间复制。快照写好以后不会再变，所以两个方向都只补缺的文件，从不覆盖或删除。

use super::*;
use anyhow::{Context, bail};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

impl<S: SteamService> Runner<'_, S> {
    pub(super) fn copy_backups(&self, remote: &str, fetch: bool) -> Result<OperationState> {
        self.recorder.step(StepKind::Check, |step| {
            ensure!(
                is_named_destination(remote),
                say!(
                    "请填 rclone 里配置好的远端名字，例如 nas:steam-saves；不接受带参数的写法，里面可能有密码",
                    "Use the name of a remote set up in rclone, such as nas:steam-saves; connection strings are not taken because they can hold a password"
                )
            );
            let version = rclone(&["version"])
                .stderr(Stdio::null())
                .output()
                .with_context(missing)?;
            let text = String::from_utf8_lossy(&version.stdout).into_owned();
            step.fact("rclone", text.lines().next().unwrap_or_default());
            std::fs::create_dir_all(self.snapshots.root())?;
            Ok(())
        })?;
        let local = self.snapshots.root().to_string_lossy().into_owned();
        let (from, to) = if fetch {
            (remote, local.as_str())
        } else {
            (local.as_str(), remote)
        };
        self.recorder.step(StepKind::Transfer, |step| {
            step.fact("from", from);
            step.fact("to", to);
            let mut child = rclone(&[
                "copy",
                from,
                to,
                "--ignore-existing",
                "--use-json-log",
                "--stats",
                "1s",
                "--stats-log-level",
                "NOTICE",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(missing)?;
            let last_error = self.follow(step, &mut child);
            let status = child.wait()?;
            if self.recorder.is_cancelled() {
                return Ok(OperationState::Cancelled);
            }
            if !status.success() {
                bail!(last_error.unwrap_or_else(|| status.to_string()));
            }
            Ok(OperationState::Done)
        })
    }

    // 边读 rclone 的日志边更新进度，返回最后一条错误
    fn follow(&self, step: &StepRecorder, child: &mut Child) -> Option<String> {
        let output = child.stderr.take()?;
        let mut error = None;
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if self.recorder.is_cancelled() {
                let _ = child.kill();
                break;
            }
            let Ok(entry) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let count = |name: &str| entry["stats"][name].as_u64().map(|n| n as usize);
            if let (Some(done), Some(total)) = (count("transfers"), count("totalTransfers")) {
                step.progress(done, total);
            } else if entry["level"] == "error" {
                error = entry["msg"].as_str().map(str::to_string);
            }
        }
        error
    }
}

// 本地文件夹或 `名字:路径`。`:webdav,pass=…:` 和 `nas,pass=…:` 这类写法带参数，会随操作记录存下来
fn is_named_destination(remote: &str) -> bool {
    let name = remote.split(':').next().unwrap_or_default();
    !name.trim().is_empty() && !name.starts_with('-') && !name.contains([',', '='])
}

fn missing() -> String {
    say!(
        "没有找到 rclone，请先安装它（rclone.org）并配置好远端",
        "rclone was not found; install it from rclone.org and set up a remote first"
    )
}

fn rclone(arguments: &[&str]) -> Command {
    let mut command = Command::new(program());
    command.args(arguments).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

// 从 Finder 打开的程序拿不到终端里的 PATH，Homebrew 的位置要单独看；
// 其他系统只按 PATH 找，这些路径在 Windows 上谁都能建
fn program() -> PathBuf {
    let homebrew = ["/opt/homebrew/bin/rclone", "/usr/local/bin/rclone"];
    homebrew
        .into_iter()
        .filter(|_| cfg!(target_os = "macos"))
        .map(PathBuf::from)
        .find(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("rclone"))
}

#[cfg(test)]
mod tests {
    use super::is_named_destination;

    #[test]
    fn only_named_remotes_and_folders_are_destinations() {
        for remote in [
            "nas:steam-saves",
            "nas:a,b=c",
            "/Volumes/usb/saves",
            r"D:\saves",
        ] {
            assert!(is_named_destination(remote), "{remote}");
        }
        for remote in [
            "",
            ":webdav,pass=x:saves",
            "nas,pass=x:saves",
            "--config=/tmp/x",
        ] {
            assert!(!is_named_destination(remote), "{remote}");
        }
    }
}
