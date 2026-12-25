//! 从 Steam 的 gameprocess_log.txt 看出哪些游戏刚退出，不需要 Steam 开着调试模式。

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct PlayLog {
    path: PathBuf,
    read_to: u64,
}

impl PlayLog {
    /// 只看从现在起写进日志的内容。
    pub fn from_now(steam_path: &Path) -> Self {
        let path = place(steam_path);
        let read_to = std::fs::metadata(&path).map_or(0, |file| file.len());
        Self { path, read_to }
    }

    pub fn is_in(&self, steam_path: &Path) -> bool {
        self.path == place(steam_path)
    }

    /// 上次看过之后退出的游戏，按先后排列。
    pub fn exits(&mut self) -> Vec<u32> {
        self.read_new()
            .unwrap_or_default()
            .lines()
            .filter_map(exited)
            .collect()
    }

    fn read_new(&mut self) -> std::io::Result<String> {
        let mut file = std::fs::File::open(&self.path)?;
        // 变短了说明 Steam 换了一份新日志
        if file.metadata()?.len() < self.read_to {
            self.read_to = 0;
        }
        file.seek(SeekFrom::Start(self.read_to))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        // 最后一行可能还没写完，留到下次
        let whole = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |end| end + 1);
        self.read_to += whole as u64;
        Ok(String::from_utf8_lossy(&bytes[..whole]).into_owned())
    }
}

fn place(steam_path: &Path) -> PathBuf {
    steam_path.join("logs").join("gameprocess_log.txt")
}

// "[2026-12-25 05:12:51] Remove 480 from running list"，旧版在末尾多写 "(pid)"
fn exited(line: &str) -> Option<u32> {
    let (app, rest) = line.split_once("] Remove ")?.1.split_once(' ')?;
    rest.starts_with("from running list").then_some(())?;
    app.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Steam(tempfile::TempDir);

    impl Steam {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            std::fs::create_dir(folder.path().join("logs")).unwrap();
            Self(folder)
        }

        fn log(&self) -> PathBuf {
            self.0.path().join("logs/gameprocess_log.txt")
        }

        fn write(&self, text: &str) {
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.log())
                .unwrap();
            log.write_all(text.as_bytes()).unwrap();
        }
    }

    #[test]
    fn only_games_that_quit_from_now_on_are_told() {
        let steam = Steam::new();
        steam.write("[2026-12-25 05:01:35] Remove 480 from running list\n");
        let mut log = PlayLog::from_now(steam.0.path());

        steam.write(
            "\
[2026-12-25 05:12:44] AppID 504230 adding PID 26932 as a tracked process
[2026-12-25 05:12:51] AppID 504230 no longer tracking PID 26932, exit code -1
[2026-12-25 05:12:51] Remove 504230 from running list
[2026-12-25 05:12:52] Remove 550 from running list(pid)
",
        );

        assert_eq!(log.exits(), [504230, 550]);
        assert!(log.exits().is_empty());
    }

    #[test]
    fn a_line_still_being_written_is_read_once_it_is_whole() {
        let steam = Steam::new();
        let mut log = PlayLog::from_now(steam.0.path());
        steam.write("[2026-12-25 05:12:51] Remove 48");
        assert!(log.exits().is_empty());
        steam.write("0 from running list\n");
        assert_eq!(log.exits(), [480]);
    }

    #[test]
    fn a_new_log_is_read_from_its_start() {
        let steam = Steam::new();
        steam.write(&"[2026-12-25 05:00:46] SSGL: persona state flags\n".repeat(9));
        let mut log = PlayLog::from_now(steam.0.path());
        std::fs::write(
            steam.log(),
            "[2026-12-25 06:00:00] Remove 480 from running list\n",
        )
        .unwrap();
        assert_eq!(log.exits(), [480]);
    }
}
