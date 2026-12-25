use crate::downloader::path_within;
use crate::language::say;
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

// 链接方向
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkDirection {
    // 本地目录(源) → remote(链接)
    // 在 remote 目录创建指向本地目录的软链接，Steam 同步本地文件到云端
    RemoteToLocal,
    // remote(源) → 本地目录(链接)
    // 在本地目录创建指向 remote 的软链接，应用程序访问云端文件
    LocalToRemote,
}

impl LinkDirection {
    pub fn description(&self) -> &'static str {
        match self {
            LinkDirection::RemoteToLocal => "本地目录(源) → remote(链接)",
            LinkDirection::LocalToRemote => "remote(源) → 本地目录(链接)",
        }
    }
}

// 软链接状态
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkStatus {
    // 有效：链接存在且指向正确目标
    Valid,
    // 断开：链接存在但目标不存在
    Broken,
    // 不存在：链接未创建
    NotExists,
    // 冲突：链接位置已存在普通文件/目录
    Conflict,
}

impl LinkStatus {
    pub fn description(&self) -> &'static str {
        match self {
            LinkStatus::Valid => "链接有效",
            LinkStatus::Broken => "链接断开",
            LinkStatus::NotExists => "未创建",
            LinkStatus::Conflict => "路径冲突",
        }
    }
}

// 软链接配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymlinkConfig {
    // 唯一标识
    pub id: String,
    // 游戏 App ID
    pub app_id: u32,
    // 链接方向
    pub direction: LinkDirection,
    // 用户自定义的本地路径
    pub local_path: PathBuf,
    // remote 目录下的子文件夹名
    pub remote_subfolder: String,
    // 创建时的平台
    pub platform: String,
    // 创建时间 (Unix timestamp)
    pub created_at: i64,
    // 备注
    #[serde(default)]
    pub note: String,
}

impl SymlinkConfig {
    // 创建新配置
    pub fn new(
        app_id: u32,
        direction: LinkDirection,
        local_path: PathBuf,
        remote_subfolder: String,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            app_id,
            direction,
            local_path,
            remote_subfolder,
            platform: get_current_platform().to_string(),
            created_at: chrono::Utc::now().timestamp(),
            note: String::new(),
        }
    }

    // 获取链接路径（软链接本身的位置）
    pub fn get_link_path(&self, remote_dir: &Path) -> PathBuf {
        match self.direction {
            LinkDirection::RemoteToLocal => remote_dir.join(&self.remote_subfolder),
            LinkDirection::LocalToRemote => self.local_path.clone(),
        }
    }

    // 获取目标路径（软链接指向的位置）
    pub fn get_target_path(&self, remote_dir: &Path) -> PathBuf {
        match self.direction {
            LinkDirection::RemoteToLocal => self.local_path.clone(),
            LinkDirection::LocalToRemote => remote_dir.join(&self.remote_subfolder),
        }
    }
}

// 软链接管理器
pub struct SymlinkManager {
    steam_path: PathBuf,
    user_id: String,
}

impl SymlinkManager {
    // 创建管理器
    pub fn new(steam_path: PathBuf, user_id: String) -> Result<Self> {
        Ok(Self {
            steam_path,
            user_id,
        })
    }

    // 获取游戏的 remote 目录
    pub fn get_remote_dir(&self, app_id: u32) -> PathBuf {
        self.steam_path
            .join("userdata")
            .join(&self.user_id)
            .join(app_id.to_string())
            .join("remote")
    }

    // 云端文件夹的名字和本地文件夹能不能用来建链接
    pub(crate) fn check(&self, config: &SymlinkConfig) -> Result<()> {
        let remote_dir = self.get_remote_dir(config.app_id);
        let subfolder = config.remote_subfolder.as_str();
        ensure!(
            !subfolder.trim_matches(['/', '\\', '.', ' ']).is_empty()
                && !subfolder.starts_with('%')
                && path_within(&remote_dir, subfolder).is_ok(),
            say!(
                "云端文件夹的名字不能用: {subfolder}",
                "This name cannot be used for the cloud folder: {subfolder}"
            )
        );
        let local = config.local_path.display();
        // 互相包含会让链接绕回自己
        ensure!(
            config.local_path.is_absolute()
                && !config.local_path.starts_with(&remote_dir)
                && !remote_dir.starts_with(&config.local_path),
            say!(
                "这个文件夹和 Steam 的云端文件夹互相包含: {local}",
                "This folder and Steam's cloud folder are inside one another: {local}"
            )
        );
        Ok(())
    }

    // 创建软链接
    pub fn create_symlink(&self, config: &SymlinkConfig) -> Result<()> {
        let remote_dir = self.get_remote_dir(config.app_id);
        let link_path = config.get_link_path(&remote_dir);
        let target_path = config.get_target_path(&remote_dir);
        self.check(config)?;

        // 链接的位置只能是空的：里面有文件时不动它
        if let Ok(existing) = link_path.symlink_metadata() {
            let link = link_path.display();
            let is_empty = existing.is_dir() && fs::read_dir(&link_path)?.next().is_none();
            ensure!(
                is_empty,
                say!(
                    "这里已经有内容，请先移走: {link}",
                    "Something is already here. Move it away first: {link}"
                )
            );
        }
        if config.direction == LinkDirection::LocalToRemote {
            fs::create_dir_all(&target_path)?;
        }
        let local = config.local_path.display();
        ensure!(
            target_path.is_dir(),
            say!(
                "文件夹不存在: {local}",
                "The folder does not exist: {local}"
            )
        );
        if link_path.is_dir() {
            fs::remove_dir(&link_path)?;
        }

        // 确保链接的父目录存在
        if let Some(parent) = link_path.parent() {
            fs::create_dir_all(parent)?;
        }

        // 创建软链接
        create_symlink_platform(&target_path, &link_path)?;

        tracing::info!("创建软链接: {:?} → {:?}", link_path, target_path);

        Ok(())
    }

    // 删除软链接
    pub fn remove_symlink(&self, config: &SymlinkConfig) -> Result<()> {
        let remote_dir = self.get_remote_dir(config.app_id);
        let link_path = config.get_link_path(&remote_dir);

        // 检查是否是软链接
        if let Ok(metadata) = link_path.symlink_metadata()
            && metadata.file_type().is_symlink()
        {
            remove_symlink_platform(&link_path)?;
            tracing::info!("删除软链接: {:?}", link_path);
            return Ok(());
        }

        let link = link_path.display();
        Err(anyhow!(say!(
            "这里不是链接，没有改动: {link}",
            "This is not a link, so it was left alone: {link}"
        )))
    }

    // 验证软链接状态
    pub fn verify_symlink(&self, config: &SymlinkConfig) -> LinkStatus {
        let remote_dir = self.get_remote_dir(config.app_id);
        let link_path = config.get_link_path(&remote_dir);
        let target_path = config.get_target_path(&remote_dir);

        // 检查链接路径
        match link_path.symlink_metadata() {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    // 是软链接，检查目标
                    if let Ok(resolved) = fs::read_link(&link_path) {
                        // 比较解析后的路径是否指向正确目标
                        let resolved_abs = if resolved.is_absolute() {
                            resolved
                        } else {
                            link_path.parent().unwrap_or(Path::new("")).join(&resolved)
                        };

                        if resolved_abs == target_path
                            || fs::canonicalize(&resolved_abs).ok()
                                == fs::canonicalize(&target_path).ok()
                        {
                            if target_path.exists() {
                                LinkStatus::Valid
                            } else {
                                LinkStatus::Broken
                            }
                        } else {
                            LinkStatus::Broken
                        }
                    } else {
                        LinkStatus::Broken
                    }
                } else {
                    // 不是软链接，是普通文件/目录
                    LinkStatus::Conflict
                }
            }
            Err(_) => LinkStatus::NotExists,
        }
    }

    // 生成手动执行的命令
    pub fn generate_commands(&self, config: &SymlinkConfig) -> Vec<String> {
        let remote_dir = self.get_remote_dir(config.app_id);
        let link_path = config.get_link_path(&remote_dir);
        let target_path = config.get_target_path(&remote_dir);

        generate_symlink_commands(&target_path, &link_path)
    }

    // 添加配置
    pub fn add_config(&self, config: SymlinkConfig) -> Result<()> {
        let entry = crate::config::SymlinkConfigEntry {
            id: config.id,
            app_id: config.app_id,
            direction: match config.direction {
                LinkDirection::LocalToRemote => "local_to_remote".to_string(),
                LinkDirection::RemoteToLocal => "remote_to_local".to_string(),
            },
            local_path: config.local_path,
            remote_subfolder: config.remote_subfolder,
            platform: config.platform,
            created_at: config.created_at,
            note: config.note,
        };
        crate::config::add_symlink_config(entry)
    }

    // 删除配置
    pub fn remove_config(&self, id: &str) -> Result<()> {
        crate::config::remove_symlink_config(id)
    }

    // 获取指定游戏的配置
    pub fn get_configs_for_app(&self, app_id: u32) -> Result<Vec<SymlinkConfig>> {
        let configs = crate::config::get_symlink_configs_for_app(app_id);
        Ok(configs
            .into_iter()
            .map(|entry| SymlinkConfig {
                id: entry.id,
                app_id: entry.app_id,
                direction: if entry.direction == "local_to_remote" {
                    LinkDirection::LocalToRemote
                } else {
                    LinkDirection::RemoteToLocal
                },
                local_path: entry.local_path,
                remote_subfolder: entry.remote_subfolder,
                platform: entry.platform,
                created_at: entry.created_at,
                note: entry.note,
            })
            .collect())
    }

    // 扫描软链接目录中的所有文件
    // 返回 (云端路径, 本地文件绝对路径, 文件大小) 列表
    pub fn scan_symlink_files(
        &self,
        config: &SymlinkConfig,
    ) -> Result<Vec<(String, PathBuf, u64)>> {
        let remote_dir = self.get_remote_dir(config.app_id);

        // 对于 RemoteToLocal：源是 local_path，链接在 remote
        // 需要扫描的是源目录（local_path），注册时使用 remote_subfolder 前缀
        let (scan_dir, cloud_prefix) = match config.direction {
            LinkDirection::RemoteToLocal => {
                // 扫描本地目录，上传到 remote_subfolder/*
                (&config.local_path, config.remote_subfolder.clone())
            }
            LinkDirection::LocalToRemote => {
                // 扫描 remote 子目录，上传到 remote_subfolder/*
                let remote_subdir = remote_dir.join(&config.remote_subfolder);
                return self.scan_directory(&remote_subdir, &config.remote_subfolder);
            }
        };

        self.scan_directory(scan_dir, &cloud_prefix)
    }

    // 扫描指定目录下的所有文件
    fn scan_directory(&self, dir: &Path, prefix: &str) -> Result<Vec<(String, PathBuf, u64)>> {
        use walkdir::WalkDir;

        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut files = Vec::new();

        for entry in WalkDir::new(dir).follow_links(true) {
            let entry = entry?;
            if entry.file_type().is_file() {
                let file_path = entry.path().to_path_buf();
                let size = entry.metadata()?.len();

                // 计算相对路径
                let relative_path = file_path
                    .strip_prefix(dir)
                    .map_err(|e| anyhow!("无法计算相对路径: {}", e))?;

                let relative_str = relative_path
                    .to_str()
                    .ok_or_else(|| anyhow!("路径包含非 UTF-8 字符"))?
                    .replace("\\", "/");

                // 构建云端路径: prefix/relative_path
                let cloud_path = if prefix.is_empty() {
                    relative_str
                } else if relative_str.is_empty() {
                    prefix.to_string()
                } else {
                    format!("{}/{}", prefix, relative_str)
                };

                files.push((cloud_path, file_path, size));
            }
        }

        tracing::debug!(
            "扫描目录 {:?} 发现 {} 个文件 (前缀: {})",
            dir,
            files.len(),
            prefix
        );

        Ok(files)
    }
}

// 获取当前平台名称
pub(crate) fn get_current_platform() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "linux")]
    {
        "linux"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        "unknown"
    }
}

// 跨平台创建软链接
#[cfg(unix)]
fn create_symlink_platform(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}

#[cfg(windows)]
fn create_symlink_platform(target: &Path, link: &Path) -> Result<()> {
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    let result = if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    };
    result.map_err(|e| match e.raw_os_error() {
        Some(PRIVILEGE_NOT_HELD) => anyhow!(say!(
            "Windows 不允许普通程序建立链接。在系统设置里打开“开发者模式”后再试",
            "Windows does not let ordinary programs make links. Turn on Developer Mode in the system settings, then try again"
        )),
        _ => e.into(),
    })
}

// 跨平台删除软链接
#[cfg(unix)]
fn remove_symlink_platform(link: &Path) -> Result<()> {
    fs::remove_file(link)?;
    Ok(())
}

#[cfg(windows)]
fn remove_symlink_platform(link: &Path) -> Result<()> {
    // Windows 上需要判断链接是文件还是目录类型
    let metadata = link.symlink_metadata()?;
    if metadata.is_dir() {
        fs::remove_dir(link)?;
    } else {
        fs::remove_file(link)?;
    }
    Ok(())
}

// 生成平台特定的软链接命令
fn generate_symlink_commands(target: &Path, link: &Path) -> Vec<String> {
    let target_str = target.to_string_lossy();
    let link_str = link.to_string_lossy();

    #[cfg(target_os = "macos")]
    {
        vec![
            "# macOS 创建软链接".to_string(),
            format!("ln -s \"{}\" \"{}\"", target_str, link_str),
            String::new(),
            "# 删除软链接".to_string(),
            format!("rm \"{}\"", link_str),
        ]
    }

    #[cfg(target_os = "linux")]
    {
        vec![
            "# Linux 创建软链接".to_string(),
            format!("ln -s \"{}\" \"{}\"", target_str, link_str),
            String::new(),
            "# 删除软链接".to_string(),
            format!("rm \"{}\"", link_str),
        ]
    }

    #[cfg(target_os = "windows")]
    {
        vec![
            "# Windows PowerShell (需要管理员权限)".to_string(),
            format!(
                "New-Item -ItemType SymbolicLink -Path \"{}\" -Target \"{}\"",
                link_str, target_str
            ),
            String::new(),
            "# Windows CMD (需要管理员权限)".to_string(),
            format!("mklink /D \"{}\" \"{}\"", link_str, target_str),
            String::new(),
            "# Windows Junction (无需管理员权限，仅目录)".to_string(),
            format!("mklink /J \"{}\" \"{}\"", link_str, target_str),
            String::new(),
            "# 删除软链接".to_string(),
            format!("rmdir \"{}\"", link_str),
        ]
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        vec!["# 不支持的平台".to_string()]
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    struct Place {
        manager: SymlinkManager,
        remote: PathBuf,
        saves: PathBuf,
        _folder: tempfile::TempDir,
    }

    fn place() -> Place {
        let folder = tempfile::tempdir().unwrap();
        let manager = SymlinkManager::new(folder.path().join("steam"), "1".to_string()).unwrap();
        let saves = folder.path().join("game/saves");
        fs::create_dir_all(&saves).unwrap();
        Place {
            remote: manager.get_remote_dir(480),
            manager,
            saves,
            _folder: folder,
        }
    }

    fn config(direction: LinkDirection, local: &Path, subfolder: &str) -> SymlinkConfig {
        SymlinkConfig::new(480, direction, local.to_path_buf(), subfolder.to_string())
    }

    #[test]
    fn a_file_written_to_the_cloud_folder_lands_in_the_linked_folder() {
        let place = place();
        let link = config(LinkDirection::RemoteToLocal, &place.saves, "saves");
        place.manager.create_symlink(&link).unwrap();
        assert_eq!(place.manager.verify_symlink(&link), LinkStatus::Valid);

        fs::write(place.remote.join("saves/1.sav"), b"one").unwrap();
        assert_eq!(fs::read(place.saves.join("1.sav")).unwrap(), b"one");

        place.manager.remove_symlink(&link).unwrap();
        assert_eq!(place.manager.verify_symlink(&link), LinkStatus::NotExists);
        assert_eq!(fs::read(place.saves.join("1.sav")).unwrap(), b"one");
    }

    #[test]
    fn a_folder_with_files_is_never_replaced_by_a_link() {
        let place = place();
        fs::write(place.saves.join("1.sav"), b"one").unwrap();
        let link = config(LinkDirection::LocalToRemote, &place.saves, "saves");
        assert!(place.manager.create_symlink(&link).is_err());
        assert_eq!(fs::read(place.saves.join("1.sav")).unwrap(), b"one");

        fs::remove_file(place.saves.join("1.sav")).unwrap();
        place.manager.create_symlink(&link).unwrap();
        assert_eq!(place.manager.verify_symlink(&link), LinkStatus::Valid);
    }

    #[test]
    fn links_stay_in_the_cloud_folder_and_do_not_loop() {
        let place = place();
        fs::create_dir_all(&place.remote).unwrap();
        for subfolder in ["", ".", "../other", "/tmp/x", "%MacHome%saves"] {
            let link = config(LinkDirection::RemoteToLocal, &place.saves, subfolder);
            assert!(place.manager.create_symlink(&link).is_err(), "{subfolder}");
        }
        let around = place.remote.parent().unwrap();
        for local in [around, &place.remote] {
            let link = config(LinkDirection::RemoteToLocal, local, "saves");
            assert!(place.manager.create_symlink(&link).is_err(), "{local:?}");
        }
    }
}
