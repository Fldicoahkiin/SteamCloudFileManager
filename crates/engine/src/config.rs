use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

// 全局配置实例
static CONFIG: OnceLock<Mutex<AppConfig>> = OnceLock::new();

// 应用配置结构
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    // 路径设置
    #[serde(default)]
    pub paths: PathsConfig,

    // 外观设置
    #[serde(default)]
    pub appearance: AppearanceConfig,

    // 日志设置
    #[serde(default)]
    pub logging: LoggingConfig,

    // Steam 客户端行为
    #[serde(default)]
    pub steam: SteamConfig,

    // 备份
    #[serde(default)]
    pub backup: BackupConfig,

    // 界面记住的东西
    #[serde(default)]
    pub ui: UiConfig,

    // 软链接配置
    #[serde(default)]
    pub symlinks: Vec<SymlinkConfigEntry>,
}

// 软链接配置项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymlinkConfigEntry {
    pub id: String,
    pub app_id: u32,
    pub direction: String, // "remote_to_local" or "local_to_remote"
    pub local_path: PathBuf,
    pub remote_subfolder: String,
    #[serde(default)]
    pub platform: String, // "windows", "macos", "linux"
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub note: String,
}

// 单个 savefile 条目
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SaveFileEntry {
    pub root: String,    // Root 类型名称
    pub path: String,    // 相对路径
    pub pattern: String, // 文件匹配模式
    #[serde(default)]
    pub platforms: Vec<String>, // 支持的平台
    #[serde(default = "default_recursive")]
    pub recursive: bool, // 是否递归
}

fn default_recursive() -> bool {
    true
}

// 路径转换规则 (对应 VDF 中的 pathtransforms)
// Steamworks UI 中勾选 "Replace Path" 时会生成此结构
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct PathTransform {
    pub find: String,    // 要查找的路径片段
    pub replace: String, // 替换为的路径片段
}

// 单个 rootoverride 条目
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RootOverrideEntry {
    pub original_root: String, // 原始根名称 (VDF: root)
    pub os: String,            // 目标操作系统 (VDF: os)
    pub new_root: String,      // 新的根名称 (VDF: useinstead)
    #[serde(default)]
    pub add_path: String, // 附加路径 (VDF: addpath), 当无 pathtransforms 时使用
    #[serde(default)]
    pub path_transforms: Vec<PathTransform>, // 路径转换规则 (VDF: pathtransforms)
                               // 注意：Steamworks 中 "Replace Path" 勾选框的实际行为是：
                               // - 勾选: 生成 pathtransforms 结构，不生成 addpath
                               // - 不勾选: 生成 addpath 字段，不生成 pathtransforms
}

// 游戏 UFS 配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UfsGameConfig {
    pub app_id: u32,
    pub savefiles: Vec<SaveFileEntry>,
    #[serde(default)]
    pub root_overrides: Vec<RootOverrideEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BackupConfig {
    // 备份放在哪里（None = 默认位置），可以是网盘的同步文件夹
    pub folder: Option<PathBuf>,
    // 每个游戏最多留几个自动备份（None = 全部保留），手动备份不受影响
    pub keep_automatic: Option<usize>,
    // 游戏退出、Steam 同步完以后备份这个游戏
    #[serde(default)]
    pub after_playing: bool,
    // 每天备份一次全部游戏
    #[serde(default)]
    pub daily: bool,
    // 备份同步到的 rclone 位置，例如 "nas:steam-saves"（None = 不同步）
    pub remote: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UiConfig {
    // 看过第一次打开时的引导
    #[serde(default)]
    pub welcomed: bool,
    // 游戏列表的宽度
    pub sidebar_width: Option<f64>,
    // 关掉窗口后留在托盘里继续运行
    #[serde(default)]
    pub keep_running: bool,
    // 备份、删除这类操作结束时发系统通知
    #[serde(default)]
    pub notifications: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PathsConfig {
    // 自定义 Steam 路径（None = 自动检测）
    pub steam_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppearanceConfig {
    // 主题模式: "system", "light", "dark"
    #[serde(default = "default_theme")]
    pub theme_mode: String,

    // 语言设置: "auto", "zh", "en"
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_language() -> String {
    "auto".to_string()
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme_mode: default_theme(),
            language: default_language(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    // 是否启用日志文件存储
    #[serde(default = "default_log_enabled")]
    pub enabled: bool,
}

fn default_log_enabled() -> bool {
    true
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            enabled: default_log_enabled(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteamConfig {
    // 扫描游戏库和连接游戏时，让 Steam 打开对应的云存储页面
    #[serde(default = "default_auto_open_cloud_page")]
    pub auto_open_cloud_page: bool,
    // 实验功能：允许把 UFS 配置注入 appinfo.vdf，默认关闭
    #[serde(default)]
    pub ufs_injection_enabled: bool,
    // 实验功能：借用 Steam 客户端的连接，直接上传、删除云端文件，默认关闭
    #[serde(default)]
    pub cloud_changes_enabled: bool,
    // Steam 调试端口（None = Steam 默认的 8080）
    pub debug_port: Option<u16>,
    // 打开本程序时，如果 Steam 没在运行，就以调试模式启动它
    #[serde(default)]
    pub start_with_app: bool,
}

fn default_auto_open_cloud_page() -> bool {
    true
}

impl Default for SteamConfig {
    fn default() -> Self {
        Self {
            auto_open_cloud_page: default_auto_open_cloud_page(),
            ufs_injection_enabled: false,
            cloud_changes_enabled: false,
            debug_port: None,
            start_with_app: false,
        }
    }
}

pub fn set_auto_open_cloud_page(enabled: bool) -> Result<()> {
    update_config(|config| {
        config.steam.auto_open_cloud_page = enabled;
    })
}

pub fn set_ufs_injection_enabled(enabled: bool) -> Result<()> {
    update_config(|config| {
        config.steam.ufs_injection_enabled = enabled;
    })
}

impl AppConfig {
    // 生成默认配置文件内容
    pub fn default_toml_with_comments() -> String {
        include_str!("../../../assets/config_template.toml").to_string()
    }
}

// 获取配置目录
// - macOS: ~/Library/Application Support/SteamCloudFileManager
// - Windows: 应用所在目录；从微软商店装的是 %LOCALAPPDATA%\SteamCloudFileManager
// - Linux: ~/.config/SteamCloudFileManager
pub fn get_config_dir() -> Result<PathBuf> {
    let config_dir = if cfg!(target_os = "macos") {
        let home = std::env::var("HOME")?;
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("SteamCloudFileManager")
    } else if cfg!(target_os = "windows") {
        windows_data_dir()?
    } else {
        let home = std::env::var("HOME")?;
        PathBuf::from(home)
            .join(".config")
            .join("SteamCloudFileManager")
    };

    if !config_dir.exists() {
        std::fs::create_dir_all(&config_dir)?;
    }

    Ok(config_dir)
}

/// Windows 上放设置、备份和日志的文件夹。
pub fn windows_data_dir() -> Result<PathBuf> {
    let program = std::env::current_exe().unwrap_or_default();
    let local = PathBuf::from(std::env::var("LOCALAPPDATA")?);
    Ok(windows_data_dir_of(&program, &local))
}

// 用户自己的目录：更新会清空程序所在的文件夹，不能把备份放在那里。
// 只有 1.3 的界面放在程序旁边，它的更新只换程序文件
fn windows_data_dir_of(program: &Path, local: &Path) -> PathBuf {
    match (program.parent(), program.file_name()) {
        (Some(folder), Some(name)) if name.eq_ignore_ascii_case("SteamCloudFileManager.exe") => {
            folder.to_path_buf()
        }
        _ => local.join("SteamCloudFileManager"),
    }
}

// 获取配置文件路径
pub fn get_config_path() -> Result<PathBuf> {
    Ok(get_config_dir()?.join("config.toml"))
}

// 加载配置
pub fn load_config() -> Result<AppConfig> {
    let config_path = get_config_path()?;

    // 如果配置文件存在，加载它
    if config_path.exists() {
        let content = std::fs::read_to_string(&config_path)?;
        let config: AppConfig = toml::from_str(&content)?;
        tracing::debug!("加载配置文件: {:?}", config_path);
        return Ok(config);
    }

    // 配置文件不存在，创建默认配置
    let config = AppConfig::default();
    save_config(&config)?;

    Ok(config)
}

// 保存配置
pub fn save_config(config: &AppConfig) -> Result<()> {
    let config_path = get_config_path()?;
    let content = config_file_content(config)?;
    std::fs::write(&config_path, content)?;
    tracing::debug!("保存配置文件: {:?}", config_path);

    Ok(())
}

// 整份配置都是默认值时，写入带注释的版本
fn config_file_content(config: &AppConfig) -> Result<String> {
    let content = toml::to_string_pretty(config)?;
    if content == toml::to_string_pretty(&AppConfig::default())? {
        Ok(AppConfig::default_toml_with_comments())
    } else {
        Ok(content)
    }
}

// 初始化全局配置
pub fn init_config() -> Result<()> {
    let config = load_config()?;
    let _ = CONFIG.set(Mutex::new(config));
    Ok(())
}

// 获取当前配置的克隆
pub fn get_config() -> AppConfig {
    CONFIG
        .get()
        .and_then(|m| m.lock().ok())
        .map(|c| c.clone())
        .unwrap_or_default()
}

// 更新配置
pub fn update_config<F>(f: F) -> Result<()>
where
    F: FnOnce(&mut AppConfig),
{
    if let Some(mutex) = CONFIG.get()
        && let Ok(mut config) = mutex.lock()
    {
        f(&mut config);
        save_config(&config)?;
    }
    Ok(())
}

// 重置为默认配置
pub fn reset_to_default() -> Result<()> {
    let default_config = AppConfig::default();
    if let Some(mutex) = CONFIG.get()
        && let Ok(mut config) = mutex.lock()
    {
        *config = default_config.clone();
    }
    save_config(&default_config)?;
    tracing::info!("配置已重置为默认值");
    Ok(())
}

// 获取自定义 Steam 路径
pub fn get_custom_steam_path() -> Option<PathBuf> {
    get_config().paths.steam_path
}

// 设置自定义 Steam 路径
pub fn set_custom_steam_path(path: Option<PathBuf>) -> Result<()> {
    update_config(|config| {
        config.paths.steam_path = path;
    })
}

// 验证 Steam 路径是否有效
pub fn validate_steam_path(path: &std::path::Path) -> SteamPathValidation {
    if !path.exists() {
        return SteamPathValidation::NotExists;
    }

    let userdata = path.join("userdata");
    if !userdata.exists() {
        return SteamPathValidation::InvalidStructure;
    }

    // 统计用户数量
    let user_count = std::fs::read_dir(&userdata)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| {
                    e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                        && e.file_name()
                            .to_str()
                            .map(|s| s.chars().all(|c| c.is_ascii_digit()))
                            .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0);

    if user_count == 0 {
        return SteamPathValidation::NoUsers;
    }

    SteamPathValidation::Valid { user_count }
}

// Steam 路径验证结果
#[derive(Debug, Clone, PartialEq)]
pub enum SteamPathValidation {
    // 路径有效
    Valid { user_count: usize },
    // 路径不存在
    NotExists,
    // 路径存在但结构无效（缺少 userdata）
    InvalidStructure,
    // 没有找到用户
    NoUsers,
}

impl SteamPathValidation {
    pub fn is_valid(&self) -> bool {
        matches!(self, SteamPathValidation::Valid { .. })
    }
}

// 获取软链接配置
pub fn get_symlink_configs() -> Vec<SymlinkConfigEntry> {
    get_config().symlinks
}

// 获取指定游戏的软链接配置
pub fn get_symlink_configs_for_app(app_id: u32) -> Vec<SymlinkConfigEntry> {
    get_symlink_configs()
        .into_iter()
        .filter(|c| c.app_id == app_id)
        .collect()
}

// 添加软链接配置
pub fn add_symlink_config(entry: SymlinkConfigEntry) -> Result<()> {
    let config = CONFIG
        .get()
        .ok_or_else(|| anyhow::anyhow!("配置未初始化"))?;
    let mut config = config.lock().map_err(|_| anyhow::anyhow!("配置锁定失败"))?;
    config.symlinks.push(entry);

    // 保存到文件
    let config_path = get_config_path()?;
    let content = toml::to_string_pretty(&*config)?;
    std::fs::write(&config_path, content)?;
    Ok(())
}

// 删除软链接配置
pub fn remove_symlink_config(id: &str) -> Result<()> {
    let config = CONFIG
        .get()
        .ok_or_else(|| anyhow::anyhow!("配置未初始化"))?;
    let mut config = config.lock().map_err(|_| anyhow::anyhow!("配置锁定失败"))?;
    config.symlinks.retain(|c| c.id != id);

    // 保存到文件
    let config_path = get_config_path()?;
    let content = toml::to_string_pretty(&*config)?;
    std::fs::write(&config_path, content)?;
    Ok(())
}

// ============== UFS 游戏配置管理函数 ==============

// 获取 UFS 配置目录
pub fn get_ufs_config_dir() -> Result<PathBuf> {
    let dir = get_config_dir()?.join("ufs_configs");
    if !dir.exists() {
        std::fs::create_dir_all(&dir)?;
    }
    Ok(dir)
}

// 获取指定游戏的 UFS 配置
pub fn get_ufs_game_config(app_id: u32) -> Option<UfsGameConfig> {
    let dir = get_ufs_config_dir().ok()?;
    let path = dir.join(format!("{}.json", app_id));
    if !path.exists() {
        return None;
    }
    let content = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&content).ok()
}

// 保存或更新 UFS 游戏配置
pub fn save_ufs_game_config(entry: &UfsGameConfig) -> Result<()> {
    let dir = get_ufs_config_dir()?;
    let path = dir.join(format!("{}.json", entry.app_id));
    let content = serde_json::to_string_pretty(entry)?;
    std::fs::write(&path, content)?;
    tracing::info!("已保存 UFS 配置: {}", path.display());
    Ok(())
}

// 删除 UFS 游戏配置
pub fn remove_ufs_game_config(app_id: u32) -> Result<()> {
    let dir = get_ufs_config_dir()?;
    let path = dir.join(format!("{}.json", app_id));
    if path.exists() {
        std::fs::remove_file(&path)?;
        tracing::info!("已删除 UFS 配置: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, windows_data_dir_of};
    use std::path::Path;

    #[test]
    fn on_windows_only_the_1_3_interface_keeps_its_data_beside_the_program() {
        let local = Path::new("local");
        for (program, folder) in [
            (
                "apps/Steam Cloud File Manager.exe",
                "local/SteamCloudFileManager",
            ),
            ("tools/scfm.exe", "local/SteamCloudFileManager"),
            ("old/SteamCloudFileManager.exe", "old"),
        ] {
            assert_eq!(
                windows_data_dir_of(Path::new(program), local),
                Path::new(folder)
            );
        }
    }

    #[test]
    fn auto_open_cloud_page_defaults_on_for_old_configs() {
        let config: AppConfig = toml::from_str("[logging]\nenabled = true\n").unwrap();
        assert!(config.steam.auto_open_cloud_page);

        let config: AppConfig = toml::from_str(&AppConfig::default_toml_with_comments()).unwrap();
        assert!(config.steam.auto_open_cloud_page);

        let config: AppConfig = toml::from_str("[steam]\nauto_open_cloud_page = false\n").unwrap();
        assert!(!config.steam.auto_open_cloud_page);
    }

    #[test]
    fn saving_keeps_settings_outside_the_template_check() {
        let mut config = AppConfig::default();
        config.steam.auto_open_cloud_page = false;
        config.symlinks.push(super::SymlinkConfigEntry {
            id: "test".to_string(),
            app_id: 480,
            direction: "remote_to_local".to_string(),
            local_path: std::path::PathBuf::from("/tmp/saves"),
            remote_subfolder: "saves".to_string(),
            platform: "linux".to_string(),
            created_at: 0,
            note: String::new(),
        });

        let content = super::config_file_content(&config).unwrap();
        let saved: AppConfig = toml::from_str(&content).unwrap();
        assert!(!saved.steam.auto_open_cloud_page);
        assert_eq!(saved.symlinks.len(), 1);
    }

    #[test]
    fn default_config_is_saved_as_the_commented_template() {
        let content = super::config_file_content(&AppConfig::default()).unwrap();
        assert_eq!(content, AppConfig::default_toml_with_comments());

        let template: AppConfig = toml::from_str(&AppConfig::default_toml_with_comments()).unwrap();
        assert_eq!(
            toml::to_string_pretty(&template).unwrap(),
            toml::to_string_pretty(&AppConfig::default()).unwrap()
        );
    }

    #[test]
    fn ufs_injection_is_off_by_default() {
        assert!(!AppConfig::default().steam.ufs_injection_enabled);
        let config: AppConfig = toml::from_str("[steam]\nauto_open_cloud_page = true\n").unwrap();
        assert!(!config.steam.ufs_injection_enabled);
    }
}
