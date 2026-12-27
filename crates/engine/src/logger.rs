// 日志管理模块
use anyhow::Result;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

// 全局日志启用状态
static LOG_ENABLED: AtomicBool = AtomicBool::new(true);
// 当前配置状态
static CURRENT_CONFIG: AtomicBool = AtomicBool::new(true);

// 检查日志是否启用
pub fn is_log_enabled() -> bool {
    CURRENT_CONFIG.load(Ordering::Relaxed)
}

// 检查日志配置是否已更改（需要重启）
pub fn is_log_config_changed() -> bool {
    LOG_ENABLED.load(Ordering::Relaxed) != CURRENT_CONFIG.load(Ordering::Relaxed)
}

// 设置日志启用状态
pub fn set_log_enabled(enabled: bool) {
    write_files(enabled);

    // 保存到配置文件
    if let Err(e) = crate::config::update_config(|config| {
        config.logging.enabled = enabled;
    }) {
        tracing::warn!("保存日志配置失败: {}", e);
    }
}

/// 从现在起写不写日志文件。
pub fn write_files(enabled: bool) {
    LOG_ENABLED.store(enabled, Ordering::Relaxed);
    CURRENT_CONFIG.store(enabled, Ordering::Relaxed);
}

// 加载日志配置
fn load_log_config() -> bool {
    crate::config::get_config().logging.enabled
}

// 获取日志目录路径
// - Windows: 应用所在目录的 logs 文件夹
// - macOS: ~/Library/Logs/SteamCloudFileManager
// - Linux: ~/.local/share/SteamCloudFileManager/logs
pub fn get_log_dir() -> Result<PathBuf> {
    let log_dir = if cfg!(target_os = "macos") {
        let home = std::env::var("HOME")?;
        PathBuf::from(home)
            .join("Library")
            .join("Logs")
            .join("SteamCloudFileManager")
    } else if cfg!(target_os = "windows") {
        crate::config::windows_data_dir()?.join("logs")
    } else {
        // Linux
        let home = std::env::var("HOME")?;
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("SteamCloudFileManager")
            .join("logs")
    };

    // 确保目录存在
    if !log_dir.exists() {
        std::fs::create_dir_all(&log_dir)?;
    }

    Ok(log_dir)
}

// 获取当前日志文件路径
pub fn get_current_log_file() -> Result<PathBuf> {
    let log_dir = get_log_dir()?;
    let log_file = log_dir.join("app.log");
    Ok(log_file)
}

// 打开日志目录
pub fn open_log_directory() -> Result<()> {
    let log_dir = get_log_dir()?;

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(&log_dir).spawn()?;
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&log_dir)
            .spawn()?;
    }

    #[cfg(target_os = "linux")]
    {
        // 尝试多个文件管理器
        let managers = ["xdg-open", "nautilus", "dolphin", "thunar"];
        let mut success = false;

        for manager in &managers {
            if std::process::Command::new(manager)
                .arg(&log_dir)
                .spawn()
                .is_ok()
            {
                success = true;
                break;
            }
        }

        if !success {
            return Err(anyhow::anyhow!("无法找到文件管理器"));
        }
    }

    Ok(())
}

// 日志文件长到这么大以后，下次启动另开一个，只留上一个
const LARGEST_LOG: u64 = 5 * 1024 * 1024;

// 初始化日志系统。日志文件随时能开关，不用重启
pub fn init_logger() -> Result<()> {
    use tracing_subscriber::Layer;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let log_enabled = load_log_config();
    LOG_ENABLED.store(log_enabled, Ordering::Relaxed);
    CURRENT_CONFIG.store(log_enabled, Ordering::Relaxed);

    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        "info,SteamCloudFileManager=debug,steam_cloud_engine=debug,ureq=warn,rustls=warn,tungstenite=warn".into()
    });
    let console_layer = tracing_subscriber::fmt::layer()
        .with_target(true)
        .with_line_number(true)
        .with_thread_ids(false);
    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(LogFile::default())
        .with_ansi(false)
        .with_target(true)
        .with_line_number(true)
        .with_thread_ids(false)
        .with_filter(tracing_subscriber::filter::filter_fn(|_| is_log_enabled()));

    start_new_file_when_large(&get_current_log_file()?);
    tracing_subscriber::registry()
        .with(env_filter)
        .with(console_layer)
        .with(file_layer)
        .try_init()?;
    Ok(())
}

fn start_new_file_when_large(path: &Path) {
    let is_large = std::fs::metadata(path).is_ok_and(|file| file.len() > LARGEST_LOG);
    if is_large && let Err(e) = std::fs::rename(path, path.with_extension("old.log")) {
        eprintln!("{}: {e}", path.display());
    }
}

// 写第一条时才打开，关着的时候不留空文件
#[derive(Default)]
struct LogFile {
    file: OnceLock<Option<File>>,
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogFile {
    type Writer = Box<dyn Write + 'a>;

    fn make_writer(&'a self) -> Self::Writer {
        let file = self.file.get_or_init(|| {
            let path = get_current_log_file().ok()?;
            let mut options = std::fs::OpenOptions::new();
            options.create(true).append(true).open(path).ok()
        });
        match file {
            Some(file) => Box::new(file),
            None => Box::new(std::io::sink()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_log_makes_room_for_a_new_one() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("app.log");
        let file = File::create(&log).unwrap();
        file.set_len(LARGEST_LOG).unwrap();
        start_new_file_when_large(&log);
        assert!(log.exists());

        file.set_len(LARGEST_LOG + 1).unwrap();
        start_new_file_when_large(&log);

        assert!(!log.exists());
        assert!(folder.path().join("app.old.log").exists());
    }
}
