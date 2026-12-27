use crate::downloader::path_within;
use crate::language::say;
use crate::path_resolver::escapes_sandbox;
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
    pub fn description(&self) -> String {
        match self {
            LinkDirection::RemoteToLocal => {
                say!(
                    "本地目录(源) → remote(链接)",
                    "Local folder (source) → remote (link)"
                )
            }
            LinkDirection::LocalToRemote => {
                say!(
                    "remote(源) → 本地目录(链接)",
                    "remote (source) → local folder (link)"
                )
            }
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
    pub fn description(&self) -> String {
        match self {
            LinkStatus::Valid => say!("链接有效", "Linked"),
            LinkStatus::Broken => say!("链接断开", "Broken link"),
            LinkStatus::NotExists => say!("未创建", "Not created"),
            LinkStatus::Conflict => say!("路径冲突", "Path in use"),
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

/// 手动建立和去掉链接的命令；Windows 上是 PowerShell 的写法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCommands {
    /// Windows 上要管理员权限或开发者模式。
    pub make: String,
    /// Windows 上不要这些权限的写法。
    pub junction: Option<String>,
    /// 那里不是链接时什么也不做。
    pub remove: String,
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
    pub fn check(&self, config: &SymlinkConfig) -> Result<()> {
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
        // 沙箱里的游戏能把自己的文件夹换成通到外面的链接
        let cloud_folder = remote_dir.join(subfolder);
        let steam_side = match config.direction {
            LinkDirection::LocalToRemote => cloud_folder.as_path(),
            // 最后一层就是要建的链接
            LinkDirection::RemoteToLocal => cloud_folder.parent().unwrap_or(&remote_dir),
        };
        ensure!(
            ![config.local_path.as_path(), steam_side]
                .iter()
                .any(|path| escapes_sandbox(&self.steam_path, path)),
            say!(
                "这个文件夹通到 Steam 的沙箱外面: {local}",
                "This folder leads out of Steam's sandbox: {local}"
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
            ensure!(
                existing.is_dir() && is_empty_folder(&link_path)?,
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

        // 同一个位置可能是用户自己的另一条链接
        if self.is_in_place(config) {
            remove_symlink_platform(&link_path)?;
            tracing::info!("删除软链接: {:?}", link_path);
            return Ok(());
        }

        let link = link_path.display();
        Err(anyhow!(say!(
            "这里不是本程序建立的链接，没有改动: {link}",
            "The app did not make this link, so it was left alone: {link}"
        )))
    }

    // 这条链接在它的位置上，且指向它的目标；目标不在了也算
    pub fn is_in_place(&self, config: &SymlinkConfig) -> bool {
        let remote_dir = self.get_remote_dir(config.app_id);
        points_to(
            &config.get_link_path(&remote_dir),
            &config.get_target_path(&remote_dir),
        )
    }

    // 验证软链接状态
    pub fn verify_symlink(&self, config: &SymlinkConfig) -> LinkStatus {
        let remote_dir = self.get_remote_dir(config.app_id);
        let link_path = config.get_link_path(&remote_dir);
        let target_path = config.get_target_path(&remote_dir);

        // 检查链接路径
        match link_path.symlink_metadata() {
            Ok(metadata) => {
                if !metadata.file_type().is_symlink() {
                    // 空文件夹会让位给链接
                    if metadata.is_dir() && is_empty_folder(&link_path).unwrap_or(false) {
                        LinkStatus::NotExists
                    } else {
                        LinkStatus::Conflict
                    }
                } else if points_to(&link_path, &target_path) && target_path.exists() {
                    LinkStatus::Valid
                } else {
                    LinkStatus::Broken
                }
            }
            Err(_) => LinkStatus::NotExists,
        }
    }

    /// 在终端里自己动手的命令。
    pub fn commands(&self, config: &SymlinkConfig) -> LinkCommands {
        let remote_dir = self.get_remote_dir(config.app_id);
        link_commands(
            &config.get_target_path(&remote_dir),
            &config.get_link_path(&remote_dir),
        )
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

fn is_empty_folder(folder: &Path) -> std::io::Result<bool> {
    Ok(fs::read_dir(folder)?.next().is_none())
}

// 这个位置是不是指向 target 的链接；target 不在了也算
fn points_to(link: &Path, target: &Path) -> bool {
    let Ok(leads_to) = fs::read_link(link) else {
        return false;
    };
    let leads_to = link.parent().unwrap_or(Path::new("")).join(leads_to);
    leads_to == target
        || matches!((leads_to.canonicalize(), target.canonicalize()), (Ok(a), Ok(b)) if a == b)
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
    // 指向目录的链接要用 remove_dir。链接本身的 is_dir() 总是 false
    use std::os::windows::fs::FileTypeExt;
    if link.symlink_metadata()?.file_type().is_symlink_dir() {
        fs::remove_dir(link)?;
    } else {
        fs::remove_file(link)?;
    }
    Ok(())
}

fn link_commands(target: &Path, link: &Path) -> LinkCommands {
    let target = quoted(target);
    let link = quoted(link);
    if cfg!(target_os = "windows") {
        let make = |kind| format!("New-Item -ItemType {kind} -Path {link} -Target {target}");
        LinkCommands {
            make: make("SymbolicLink"),
            junction: Some(make("Junction")),
            // 只删链接，不进到它指向的文件夹
            remove: format!(
                "if ((Get-Item -LiteralPath {link}).LinkType) {{ [IO.Directory]::Delete({link}) }}"
            ),
        }
    } else {
        LinkCommands {
            make: format!("ln -s {target} {link}"),
            junction: None,
            remove: format!("[ -L {link} ] && rm {link}"),
        }
    }
}

// 路径可能来自别人分享的规则，单引号里的内容不会被终端执行
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(target_os = "windows") {
        quoted_for_powershell(&path)
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

// PowerShell 把弯引号也当成单引号，写两遍才是字符本身
fn quoted_for_powershell(text: &str) -> String {
    let mut quoted = String::from("'");
    for character in text.chars() {
        if matches!(character, '\'' | '\u{2018}'..='\u{201B}') {
            quoted.push(character);
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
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

    #[test]
    fn a_command_does_not_run_what_is_in_a_folder_name() {
        let commands = link_commands(Path::new("/a/$(x) it's"), Path::new("/b c"));
        assert_eq!(commands.make, r"ln -s '/a/$(x) it'\''s' '/b c'");
        assert_eq!(commands.remove, "[ -L '/b c' ] && rm '/b c'");
    }

    #[test]
    fn no_kind_of_quote_in_a_folder_name_ends_the_text_in_powershell() {
        assert_eq!(
            quoted_for_powershell("C:\\a\u{2019}; b' \u{2018}c"),
            "'C:\\a\u{2019}\u{2019}; b'' \u{2018}\u{2018}c'"
        );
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
        assert_eq!(place.manager.verify_symlink(&link), LinkStatus::Conflict);
        assert!(place.manager.create_symlink(&link).is_err());
        assert_eq!(fs::read(place.saves.join("1.sav")).unwrap(), b"one");

        fs::remove_file(place.saves.join("1.sav")).unwrap();
        assert_eq!(place.manager.verify_symlink(&link), LinkStatus::NotExists);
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
    #[test]
    fn a_link_that_leads_elsewhere_is_left_alone() {
        let place = place();
        let (own, other) = (place.saves.join("own"), place.saves.join("gone"));
        std::os::unix::fs::symlink(&other, &own).unwrap();
        let link = config(LinkDirection::LocalToRemote, &own, "saves");
        assert_eq!(place.manager.verify_symlink(&link), LinkStatus::Broken);
        assert!(place.manager.remove_symlink(&link).is_err());
        assert_eq!(fs::read_link(&own).unwrap(), other);
    }

    #[test]
    fn a_sandboxed_game_cannot_lead_a_link_out() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join(".var/app/com.valvesoftware.Steam");
        let outside = folder.path().join("private");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("saves")).unwrap();
        let steam = home.join(".local/share/Steam");
        let manager = SymlinkManager::new(steam, "1".to_string()).unwrap();

        let link = config(LinkDirection::RemoteToLocal, &home.join("saves"), "saves");
        assert!(manager.create_symlink(&link).is_err());
        // 用户自己选的外部文件夹可以用
        let link = config(LinkDirection::RemoteToLocal, &outside, "saves");
        assert!(manager.check(&link).is_ok());

        let remote = manager.get_remote_dir(480);
        fs::create_dir_all(&remote).unwrap();
        std::os::unix::fs::symlink(&outside, remote.join("saves")).unwrap();
        let link = config(LinkDirection::LocalToRemote, &home.join("game"), "saves");
        assert!(manager.create_symlink(&link).is_err());
    }
}
