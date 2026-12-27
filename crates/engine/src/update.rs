use crate::language::say;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use ureq::ResponseExt;

const GITHUB_API_RELEASES: &str =
    "https://api.github.com/repos/Fldicoahkiin/SteamCloudFileManager/releases/latest";
const GITHUB_REPO_URL: &str = "https://github.com/Fldicoahkiin/SteamCloudFileManager";
const LATEST_PAGE: &str = "https://github.com/Fldicoahkiin/SteamCloudFileManager/releases/latest";
const USER_AGENT: &str = "SteamCloudFileManager";
// 包管理器里的名字
const PACKAGE: &str = "steam-cloud-file-manager";
const MAX_RETRIES: u32 = 3;
const RETRY_DELAY_MS: u64 = 1000;
const DOWNLOAD_CHUNK_SIZE: usize = 8192; // 8KB chunks

// GitHub Release 信息
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub html_url: String,
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseInfo {
    pub fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }
}

/// 一个发布的页面，上面有说明和下载。
#[derive(Debug, Clone, PartialEq)]
pub struct ReleasePage {
    pub version: String,
    pub url: String,
}

impl ReleasePage {
    // 发布页面的地址以标签结尾
    fn at(url: &str) -> Option<Self> {
        let (_, tag) = url.split_once("/releases/tag/")?;
        Some(Self {
            version: tag.trim_start_matches('v').to_string(),
            url: url.to_string(),
        })
    }
}

// Release 资源文件
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
    /// GitHub 算出的校验值，形如 `sha256:…`；早期的发布没有。
    #[serde(default)]
    pub digest: Option<String>,
}

/// 程序是怎么装的；由包管理器装的不自己更新。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallSource {
    /// 直接下载的压缩包、dmg、AppImage 或安装包。
    Download,
    Homebrew,
    Scoop,
    /// deb、rpm、AUR 这类系统包。
    SystemPackage,
    Flatpak,
    MicrosoftStore,
}

impl InstallSource {
    pub fn current() -> Self {
        if std::env::var_os("FLATPAK_ID").is_some() {
            return Self::Flatpak;
        }
        // Homebrew 的 cask 把 .app 放进 /Applications，只在 Caskroom 里留记录
        let casks = ["/opt/homebrew/Caskroom", "/usr/local/Caskroom"];
        if cfg!(target_os = "macos")
            && casks
                .iter()
                .any(|folder| Path::new(folder).join(PACKAGE).exists())
        {
            return Self::Homebrew;
        }
        std::env::current_exe()
            .map(|path| Self::of(&path.to_string_lossy()))
            .unwrap_or(Self::Download)
    }

    fn of(executable: &str) -> Self {
        let path = executable.replace('\\', "/").to_lowercase();
        if path.contains("/cellar/") || path.contains("/caskroom/") || path.contains("/homebrew/") {
            Self::Homebrew
        } else if path.contains("/scoop/apps/") {
            Self::Scoop
        } else if path.contains("/windowsapps/") {
            Self::MicrosoftStore
        } else if path.starts_with("/usr/") && !path.starts_with("/usr/local/") {
            Self::SystemPackage
        } else {
            Self::Download
        }
    }

    /// 用哪条命令更新；系统包的命令因发行版而异，没有统一的一条。
    pub fn upgrade_command(self) -> Option<&'static str> {
        match self {
            Self::Homebrew => Some("brew upgrade steam-cloud-file-manager"),
            Self::Scoop => Some("scoop update steam-cloud-file-manager"),
            Self::Flatpak => Some("flatpak update"),
            Self::SystemPackage | Self::MicrosoftStore | Self::Download => None,
        }
    }
}

// 更新状态
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    Available(ReleaseInfo),
    NoUpdate,
    Downloading(f32), // 下载进度 0.0-1.0
    Installing,
    ReadyToInstall(std::path::PathBuf), // 已下载，等用户确认重启安装
    CheckFailed(String),                // 检查更新失败
    Error(String),                      // 下载或安装失败
}

// Inno Setup 在安装目录里留下的卸载程序
fn installed_by_setup() -> bool {
    std::env::current_exe().is_ok_and(|path| path.with_file_name("unins000.exe").is_file())
}

fn matches_digest(path: &Path, digest: Option<&str>) -> bool {
    use sha2::{Digest, Sha256};
    let Some(expected) = digest.and_then(|digest| digest.strip_prefix("sha256:")) else {
        return true;
    };
    fs::read(path).is_ok_and(|data| {
        crate::cloud_service::hex(&Sha256::digest(&data)) == expected.to_lowercase()
    })
}

// 用户有没有设置代理环境变量（和 ureq 读取的一致）
fn proxy_configured() -> bool {
    ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY"]
        .iter()
        .flat_map(|name| [name.to_string(), name.to_lowercase()])
        .any(|name| std::env::var(name).is_ok_and(|value| !value.is_empty()))
}

// 更新管理器
pub struct UpdateManager {
    status: UpdateStatus,
    current_version: String,
    progress_rx: Option<Receiver<f32>>,
    check_rx: Option<Receiver<Result<Option<ReleaseInfo>, String>>>,
}

impl UpdateManager {
    pub fn new(current_version: &str) -> Self {
        Self {
            status: UpdateStatus::Idle,
            current_version: current_version.to_string(),
            progress_rx: None,
            check_rx: None,
        }
    }

    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    // 轮询检查结果和下载进度
    pub fn poll_progress(&mut self) {
        if let Some(rx) = &self.check_rx {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(say!("任务中断", "The task was aborted")))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.check_rx = None;
                self.apply_check_result(result);
            }
        }

        if let Some(rx) = &self.progress_rx {
            let mut latest_progress = None;
            while let Ok(progress) = rx.try_recv() {
                latest_progress = Some(progress);
            }
            if let Some(progress) = latest_progress {
                self.status = UpdateStatus::Downloading(progress);
            }
        }
    }

    // 创建 HTTP agent，支持代理和超时
    // global_timeout: API 请求传 Some(30s)，大文件下载传 None
    fn create_agent(global_timeout: Option<std::time::Duration>) -> ureq::Agent {
        use std::time::Duration;
        use ureq::config::Config;

        let mut config_builder = Config::builder().timeout_connect(Some(Duration::from_secs(15)));

        if let Some(timeout) = global_timeout {
            config_builder = config_builder.timeout_global(Some(timeout));
        }

        // ureq 默认按环境变量选代理。代理地址可能带账号密码，日志只记主机和端口
        match ureq::Proxy::try_from_env() {
            Some(proxy) => tracing::debug!("使用代理: {}:{}", proxy.host(), proxy.port()),
            None if proxy_configured() => {
                tracing::warn!("环境变量里的代理地址都无法解析，不使用代理")
            }
            None => {}
        }

        config_builder.build().new_agent()
    }

    // 带重试的 HTTP 请求
    fn request_with_retry<F, T>(operation: F) -> Result<T>
    where
        F: Fn() -> Result<T>,
    {
        let mut last_error = anyhow!("未知错误");

        for attempt in 1..=MAX_RETRIES {
            match operation() {
                Ok(result) => return Ok(result),
                Err(e) => {
                    last_error = e;
                    if attempt < MAX_RETRIES {
                        tracing::warn!(
                            "请求失败 (尝试 {}/{}): {}",
                            attempt,
                            MAX_RETRIES,
                            last_error
                        );
                        std::thread::sleep(std::time::Duration::from_millis(
                            RETRY_DELAY_MS * attempt as u64,
                        ));
                    }
                }
            }
        }

        Err(last_error)
    }

    // 正在下载或已经下载好时不再检查，免得检查结果盖掉下载状态
    pub fn can_check(&self) -> bool {
        !matches!(
            self.status,
            UpdateStatus::Checking
                | UpdateStatus::Downloading(_)
                | UpdateStatus::ReadyToInstall(_)
                | UpdateStatus::Installing
        )
    }

    // 在后台检查更新，结果由 poll_progress 取走
    pub fn check_update(&mut self) {
        if !self.can_check() {
            return;
        }
        self.status = UpdateStatus::Checking;
        tracing::debug!("检查更新...");
        let (tx, rx) = channel();
        self.check_rx = Some(rx);
        let current_version = self.current_version.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Self::newer_release(&current_version).map_err(|e| e.to_string()));
        });
    }

    /// 比 `current_version` 新的发布的页面；当场请求，要在后台线程上调用。
    /// 只看“最新发布”转到哪一页：GitHub 的 API 对同一个 IP 每小时只回答 60 次，共用网络时很快用完。
    pub fn newer_release_page(current_version: &str) -> Result<Option<ReleasePage>> {
        let page = Self::request_with_retry(|| {
            let response = Self::create_agent(Some(std::time::Duration::from_secs(30)))
                .head(LATEST_PAGE)
                .header("User-Agent", USER_AGENT)
                .call()
                .map_err(|e| anyhow!(say!("请求失败: {e}", "The request failed: {e}")))?;
            ReleasePage::at(&response.get_uri().to_string())
                .ok_or_else(|| anyhow!(say!("没有找到发布", "No release was found")))
        })?;
        let newer = Self::is_newer_version(&page.version, current_version);
        tracing::debug!("最新版本: {}, 当前版本: {current_version}", page.version);
        Ok(newer.then_some(page))
    }

    // 同上，带着安装包列表
    fn newer_release(current_version: &str) -> Result<Option<ReleaseInfo>> {
        let release = Self::fetch_latest_release()?;
        let newer = Self::is_newer_version(release.version(), current_version);
        tracing::debug!(
            "最新版本: {}, 当前版本: {current_version}",
            release.version()
        );
        Ok(newer.then_some(release))
    }

    fn apply_check_result(&mut self, result: Result<Option<ReleaseInfo>, String>) {
        match result {
            Ok(Some(release)) => self.status = UpdateStatus::Available(release),
            Ok(None) => self.status = UpdateStatus::NoUpdate,
            Err(e) => {
                tracing::error!("检查更新失败: {e}");
                self.status = UpdateStatus::CheckFailed(e);
            }
        }
    }

    // 获取最新 Release 信息
    fn fetch_latest_release() -> Result<ReleaseInfo> {
        Self::request_with_retry(|| {
            let agent = Self::create_agent(Some(std::time::Duration::from_secs(30)));
            let response = agent
                .get(GITHUB_API_RELEASES)
                .header("User-Agent", USER_AGENT)
                .header("Accept", "application/vnd.github.v3+json")
                .call()
                .map_err(|e| anyhow!(say!("请求失败: {e}", "The request failed: {e}")))?;

            let release: ReleaseInfo = serde_json::from_reader(response.into_body().as_reader())
                .map_err(|e| {
                    anyhow!(say!(
                        "解析响应失败: {e}",
                        "The reply could not be read: {e}"
                    ))
                })?;

            Ok(release)
        })
    }

    // 比较版本号；`2.0.0-beta.1` 比 `2.0.0` 旧
    fn is_newer_version(latest: &str, current: &str) -> bool {
        let parse = |version: &str| {
            let (numbers, is_release) = match version.split_once('-') {
                Some((numbers, _)) => (numbers, false),
                None => (version, true),
            };
            let mut parts = numbers.split('.').map(|part| part.parse().unwrap_or(0));
            let mut next = || parts.next().unwrap_or(0u32);
            ([next(), next(), next()], is_release)
        };
        parse(latest) > parse(current)
    }

    // 启动异步下载
    pub fn start_download(&mut self, release: &ReleaseInfo) -> Receiver<Result<PathBuf, String>> {
        tracing::debug!("开始异步下载更新: {}", release.tag_name);

        // 打印下载目录
        if let Ok(update_dir) = Self::get_update_dir() {
            tracing::debug!("下载目录: {}", update_dir.display());
        }

        let (result_tx, result_rx) = channel();
        let (progress_tx, progress_rx) = channel();
        let release_clone = release.clone();

        // 保存进度接收器
        self.progress_rx = Some(progress_rx);

        std::thread::spawn(move || {
            let result = Self::download_in_background(&release_clone, progress_tx);
            let _ = result_tx.send(result);
        });

        self.check_rx = None;
        self.status = UpdateStatus::Downloading(0.0);
        result_rx
    }

    // 后台下载（失败自动重试）
    fn download_in_background(
        release: &ReleaseInfo,
        progress_tx: Sender<f32>,
    ) -> Result<PathBuf, String> {
        let asset = Self::select_asset(
            std::env::consts::OS,
            std::env::consts::ARCH,
            installed_by_setup(),
            &release.assets,
        )
        .map_err(|e| e.to_string())?;
        tracing::debug!("选择资源文件: {}", asset.name);

        let update_dir = Self::get_update_dir().map_err(|e| e.to_string())?;
        let download_path = update_dir.join(&asset.name);

        tracing::debug!(
            "下载: {} ({:.2} MB)",
            asset.name,
            asset.size as f64 / 1024.0 / 1024.0
        );

        let _ = progress_tx.send(0.0);
        let mut last_error = String::from("未知错误");

        for attempt in 1..=MAX_RETRIES {
            if attempt > 1 {
                tracing::warn!("下载重试 ({}/{})", attempt, MAX_RETRIES);
                std::thread::sleep(std::time::Duration::from_millis(
                    RETRY_DELAY_MS * attempt as u64,
                ));
            }

            match Self::do_download(
                &asset.browser_download_url,
                &download_path,
                asset.size,
                &progress_tx,
            ) {
                Ok(()) if matches_digest(&download_path, asset.digest.as_deref()) => {
                    tracing::info!("下载完成: {}", download_path.display());
                    return Ok(download_path);
                }
                downloaded => {
                    let e = downloaded
                        .err()
                        .unwrap_or_else(|| "下载的文件和发布的校验值不一致".to_string());
                    tracing::error!("下载失败 (尝试 {}/{}): {}", attempt, MAX_RETRIES, e);
                    last_error = e;
                    // 清理不完整的文件，下次重头开始
                    if download_path.exists() {
                        let _ = fs::remove_file(&download_path);
                    }
                }
            }
        }

        Err(format!("下载失败: {}", last_error))
    }

    // 执行一次完整下载
    fn do_download(
        url: &str,
        download_path: &std::path::Path,
        total_size: u64,
        progress_tx: &Sender<f32>,
    ) -> Result<(), String> {
        use std::io::Write;

        let agent = Self::create_agent(None);
        let response = agent
            .get(url)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| format!("HTTP 请求失败: {}", e))?;

        let mut file =
            fs::File::create(download_path).map_err(|e| format!("创建文件失败: {}", e))?;
        let mut body = response.into_body();
        let mut reader = body.as_reader();
        let mut downloaded: u64 = 0;
        let mut buffer = vec![0u8; DOWNLOAD_CHUNK_SIZE];
        let mut last_progress_percent = 0;

        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    file.write_all(&buffer[..n])
                        .map_err(|e| format!("写入文件失败: {}", e))?;

                    downloaded += n as u64;
                    if total_size > 0 {
                        let percent = (downloaded as f32 / total_size as f32 * 100.0) as i32;
                        if percent > last_progress_percent {
                            last_progress_percent = percent;
                            let _ = progress_tx.send(downloaded as f32 / total_size as f32);
                        }
                    }
                }
                Err(e) => return Err(format!("读取数据失败: {}", e)),
            }
        }

        // 验证完整性
        if total_size > 0 && downloaded < total_size {
            return Err(format!("下载不完整: {}/{} bytes", downloaded, total_size));
        }

        let _ = progress_tx.send(1.0);
        Ok(())
    }

    // 下载完成，等用户确认后再安装（安装会退出程序）
    pub fn set_ready_to_install(&mut self, download_path: std::path::PathBuf) {
        self.progress_rx = None;
        self.status = UpdateStatus::ReadyToInstall(download_path);
    }

    // 安装已下载的更新：启动安装脚本后退出程序
    pub fn install_downloaded_update(&mut self, download_path: &std::path::Path) -> Result<()> {
        self.status = UpdateStatus::Installing;
        self.install_update(download_path)
    }

    // 根据平台选择资源文件
    fn select_asset(
        platform: &str,
        arch: &str,
        by_setup: bool,
        assets: &[ReleaseAsset],
    ) -> Result<ReleaseAsset> {
        // macOS 的更新包用 .tgz：1.3.9 及更早的版本只认 .tar.gz，而它们的安装脚本会删掉程序本身
        // 用安装包装的，用新的安装包更新，这样「应用和功能」里的版本号也跟着变
        let suffix = match (platform, arch) {
            ("windows", "x86_64") if by_setup => "-windows-x86_64-setup.exe",
            ("macos", "x86_64") => "-macos-x86_64.tgz",
            ("macos", "aarch64") => "-macos-aarch64.tgz",
            ("windows", "x86_64") => "-windows-x86_64.zip",
            ("linux", "x86_64") => "-linux-x86_64.tar.gz",
            _ => return Err(anyhow!("不支持的平台: {} ({})", platform, arch)),
        };

        assets
            .iter()
            .find(|a| a.name.ends_with(suffix))
            .cloned()
            .ok_or_else(|| anyhow!("未找到适合当前平台的安装包"))
    }

    // 获取更新下载目录
    pub fn get_update_dir() -> Result<PathBuf> {
        let update_dir = if cfg!(target_os = "macos") {
            let home = std::env::var("HOME")?;
            PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("SteamCloudFileManager")
                .join("updates")
        } else if cfg!(target_os = "windows") {
            let appdata = std::env::var("LOCALAPPDATA")?;
            PathBuf::from(appdata)
                .join("SteamCloudFileManager")
                .join("updates")
        } else {
            let home = std::env::var("HOME")?;
            PathBuf::from(home)
                .join(".cache")
                .join("SteamCloudFileManager")
                .join("updates")
        };

        if !update_dir.exists() {
            fs::create_dir_all(&update_dir)?;
        }

        Ok(update_dir)
    }

    // 安装更新
    fn install_update(&self, download_path: &std::path::Path) -> Result<()> {
        if download_path.extension().is_some_and(|kind| kind == "exe") {
            std::process::Command::new(download_path)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/UPDATE=1",
                ])
                .spawn()?;
            std::process::exit(0);
        }
        let current_exe = std::env::current_exe()?;
        let exe_dir = current_exe
            .parent()
            .ok_or_else(|| anyhow!("无法获取程序目录"))?;
        // macOS 的程序目录在 .app 里面，替换时会跟着旧版本一起移走，所以解压到缓存目录
        let temp_extract_dir = if cfg!(target_os = "macos") {
            Self::get_update_dir()?.join("extracted")
        } else {
            exe_dir.join("update_temp")
        };

        // 创建临时解压目录
        if temp_extract_dir.exists() {
            fs::remove_dir_all(&temp_extract_dir)?;
        }
        fs::create_dir_all(&temp_extract_dir)?;

        #[cfg(target_os = "windows")]
        {
            self.install_windows(download_path, &current_exe, exe_dir, &temp_extract_dir)?;
        }

        #[cfg(target_os = "macos")]
        {
            self.install_macos(download_path, &current_exe, &temp_extract_dir)?;
        }

        #[cfg(target_os = "linux")]
        {
            self.install_linux(download_path, &current_exe, exe_dir, &temp_extract_dir)?;
        }

        Ok(())
    }

    // Windows 安装逻辑
    #[cfg(target_os = "windows")]
    fn install_windows(
        &self,
        download_path: &std::path::Path,
        current_exe: &std::path::Path,
        exe_dir: &std::path::Path,
        temp_extract_dir: &std::path::Path,
    ) -> Result<()> {
        tracing::debug!("开始安装 Windows 更新...");

        // 使用 self_update 的 Extract 功能解压 ZIP
        tracing::debug!("解压更新包...");
        self_update::Extract::from_source(download_path)
            .extract_into(temp_extract_dir)
            .map_err(|e| anyhow!("解压 ZIP 失败: {}", e))?;

        // 查找解压后的文件
        let new_exe = temp_extract_dir.join("SteamCloudFileManager.exe");
        if !new_exe.exists() {
            return Err(anyhow!("未找到更新的程序文件"));
        }

        // 查找 DLL
        let new_dll = temp_extract_dir.join("steam_api64.dll");
        let current_dll = exe_dir.join("steam_api64.dll");

        let update_script = exe_dir.join("update.ps1");

        // 使用模板脚本并替换占位符
        let ps_content = include_str!("../../../scripts/update_windows.ps1")
            .replace("{{NEW_EXE}}", &new_exe.display().to_string())
            .replace("{{CURRENT_EXE}}", &current_exe.display().to_string())
            .replace("{{NEW_DLL}}", &new_dll.display().to_string())
            .replace("{{CURRENT_DLL}}", &current_dll.display().to_string())
            .replace("{{TEMP_DIR}}", &temp_extract_dir.display().to_string())
            .replace("{{DOWNLOAD_PATH}}", &download_path.display().to_string());

        // 写入 PowerShell 脚本（使用 UTF-8 with BOM）
        let bom = [0xEF, 0xBB, 0xBF];
        let mut content_with_bom = Vec::new();
        content_with_bom.extend_from_slice(&bom);
        content_with_bom.extend_from_slice(ps_content.as_bytes());
        fs::write(&update_script, content_with_bom)?;

        tracing::debug!("创建更新脚本: {}", update_script.display());

        // 启动 PowerShell 脚本并退出当前程序
        tracing::debug!("启动更新脚本并退出程序...");
        {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                    &update_script.to_string_lossy(),
                ])
                .creation_flags(winapi::um::winbase::CREATE_NO_WINDOW)
                .spawn()?;
        }

        // 退出当前程序
        std::process::exit(0);
    }

    // macOS 安装逻辑
    #[cfg(target_os = "macos")]
    fn install_macos(
        &self,
        download_path: &std::path::Path,
        current_exe: &std::path::Path,
        temp_extract_dir: &std::path::Path,
    ) -> Result<()> {
        tracing::debug!("开始安装 macOS 更新...");

        let new_app = unpack_app(download_path, temp_extract_dir)?;

        // 获取当前 .app bundle 路径
        // current_exe 是 .app/Contents/MacOS/SteamCloudFileManager
        let current_app = current_exe
            .parent() // MacOS
            .and_then(|p| p.parent()) // Contents
            .and_then(|p| p.parent()) // .app
            .ok_or_else(|| anyhow!("无法获取 .app bundle 路径"))?;

        tracing::debug!(
            "当前 App: {}, 新 App: {}",
            current_app.display(),
            new_app.display()
        );

        // 退出前先把新版本完整放到旧版本旁边，放不下或没有权限时旧版本不动
        let staged_app = stage_app(&new_app, current_app)?;

        // 使用模板脚本并替换占位符
        let update_script = temp_extract_dir.join("update.sh");
        let sh_content = include_str!("../../../scripts/update_macos.sh")
            .replace("{{CURRENT_APP}}", &current_app.display().to_string())
            .replace("{{STAGED_APP}}", &staged_app.display().to_string())
            .replace("{{TEMP_DIR}}", &temp_extract_dir.display().to_string())
            .replace("{{DOWNLOAD_PATH}}", &download_path.display().to_string());

        fs::write(&update_script, sh_content)?;

        // 设置执行权限
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&update_script)?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&update_script, perms)?;
        }

        tracing::debug!("启动更新脚本并退出程序...");
        std::process::Command::new("bash")
            .arg(&update_script)
            .spawn()?;

        std::process::exit(0);
    }

    // Linux 安装逻辑
    #[cfg(target_os = "linux")]
    fn install_linux(
        &self,
        download_path: &std::path::Path,
        current_exe: &std::path::Path,
        exe_dir: &std::path::Path,
        temp_extract_dir: &std::path::Path,
    ) -> Result<()> {
        tracing::debug!("开始安装 Linux 更新...");

        // 使用 self_update 解压 tar.gz
        tracing::debug!("解压更新包...");
        self_update::Extract::from_source(download_path)
            .extract_into(temp_extract_dir)
            .map_err(|e| anyhow!("解压 tar.gz 失败: {}", e))?;

        // 查找解压后的二进制文件
        let new_exe = temp_extract_dir.join("steam-cloud-file-manager");
        if !new_exe.exists() {
            return Err(anyhow!("未找到更新的程序文件"));
        }

        // 查找 SO 文件
        let new_so = temp_extract_dir.join("libsteam_api.so");
        let current_so = exe_dir.join("libsteam_api.so");

        // 使用模板脚本并替换占位符
        let update_script = temp_extract_dir.join("update.sh");
        let sh_content = include_str!("../../../scripts/update_linux.sh")
            .replace("{{NEW_EXE}}", &new_exe.display().to_string())
            .replace("{{CURRENT_EXE}}", &current_exe.display().to_string())
            .replace("{{NEW_SO}}", &new_so.display().to_string())
            .replace("{{CURRENT_SO}}", &current_so.display().to_string())
            .replace("{{TEMP_DIR}}", &temp_extract_dir.display().to_string())
            .replace("{{DOWNLOAD_PATH}}", &download_path.display().to_string());

        fs::write(&update_script, sh_content)?;

        // 设置执行权限
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&update_script)?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&update_script, perms)?;
        }

        tracing::debug!("启动更新脚本并退出程序...");
        std::process::Command::new("bash")
            .arg(&update_script)
            .spawn()?;

        std::process::exit(0);
    }

    // 重置状态
    pub fn reset(&mut self) {
        self.status = UpdateStatus::Idle;
    }

    // 设置错误状态
    pub fn set_error(&mut self, error: String) {
        self.progress_rx = None;
        self.status = UpdateStatus::Error(error);
    }

    // 打开 GitHub Release 页面
    pub fn open_release_page() {
        let url = format!("{}/releases", GITHUB_REPO_URL);
        if let Err(e) = open::that(&url) {
            tracing::error!("打开浏览器失败: {}", e);
        }
    }
}

// 解压更新包，返回里面的 .app
#[cfg(target_os = "macos")]
fn unpack_app(package: &std::path::Path, folder: &std::path::Path) -> Result<PathBuf> {
    tracing::debug!("解压更新包...");
    self_update::Extract::from_source(package)
        .extract_into(folder)
        .map_err(|e| anyhow!("解压更新包失败: {}", e))?;
    fs::read_dir(folder)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        // macOS 的 tar 会附带同名的 ._xxx.app 小文件，只有文件夹才是程序
        .find(|path| path.is_dir() && path.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| anyhow!("未找到 .app bundle"))
}

// 把新版本复制到旧版本旁边，返回它的位置
#[cfg(target_os = "macos")]
fn stage_app(new_app: &std::path::Path, current_app: &std::path::Path) -> Result<PathBuf> {
    let mut staged = current_app.as_os_str().to_owned();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    if staged.exists() {
        fs::remove_dir_all(&staged)?;
    }
    let copied = std::process::Command::new("cp")
        .arg("-R")
        .arg(new_app)
        .arg(&staged)
        .output()?;
    if !copied.status.success() {
        let _ = fs::remove_dir_all(&staged);
        return Err(anyhow!(
            "新版本放不进 {}: {}",
            current_app.parent().unwrap_or(current_app).display(),
            String::from_utf8_lossy(&copied.stderr).trim()
        ));
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_release_is_read_from_the_address_of_its_page() {
        let url = "https://github.com/a/b/releases/tag/v2.0.0";
        assert_eq!(ReleasePage::at(url).unwrap().version, "2.0.0");
        // 还没有发布时停在列表页
        assert_eq!(ReleasePage::at("https://github.com/a/b/releases"), None);
    }

    #[test]
    fn a_download_that_does_not_match_its_digest_is_rejected() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), b"abc").unwrap();
        let abc = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches_digest(file.path(), Some(abc)));
        assert!(!matches_digest(file.path(), Some("sha256:00")));
        assert!(matches_digest(file.path(), None));
    }

    #[test]
    fn the_install_source_follows_from_where_the_program_is() {
        for (path, source) in [
            (
                "/opt/homebrew/Cellar/steam-cloud-file-manager/1/bin/x",
                InstallSource::Homebrew,
            ),
            (
                "C:\\Users\\a\\scoop\\apps\\scfm\\current\\x.exe",
                InstallSource::Scoop,
            ),
            (
                "/usr/bin/steam-cloud-file-manager",
                InstallSource::SystemPackage,
            ),
            (
                "C:\\Program Files\\WindowsApps\\Flacier.SteamCloudFileManager_2.0.0.0_x64__a\\x.exe",
                InstallSource::MicrosoftStore,
            ),
            ("/home/a/Downloads/x", InstallSource::Download),
        ] {
            assert_eq!(InstallSource::of(path), source, "{path}");
        }
    }

    #[test]
    fn a_test_version_is_older_than_its_release() {
        for (latest, current, is_newer) in [
            ("2.0.0", "2.0.0-beta.1", true),
            ("1.3.9", "2.0.0-beta.1", false),
            ("2.0.0", "2.0.0", false),
            ("2.0.1", "2.0.0", true),
            ("1.10.0", "1.9.9", true),
        ] {
            assert_eq!(
                UpdateManager::is_newer_version(latest, current),
                is_newer,
                "{latest} {current}"
            );
        }
    }

    fn assets(names: &[&str]) -> Vec<ReleaseAsset> {
        names
            .iter()
            .map(|name| ReleaseAsset {
                name: name.to_string(),
                browser_download_url: String::new(),
                size: 0,
                digest: None,
            })
            .collect()
    }

    fn selected(platform: &str, arch: &str) -> String {
        selected_for(platform, arch, false)
    }

    fn selected_for(platform: &str, arch: &str, by_setup: bool) -> String {
        let release = assets(&[
            "SteamCloudFileManager-1.4.0-linux-x86_64-aur.tar.gz",
            "SteamCloudFileManager-1.4.0-linux-x86_64.tar.gz",
            "SteamCloudFileManager-1.4.0-macos-aarch64.dmg",
            "SteamCloudFileManager-1.4.0-macos-aarch64.tgz",
            "SteamCloudFileManager-1.4.0-macos-x86_64.tgz",
            "SteamCloudFileManager-1.4.0-windows-x86_64-setup.exe",
            "SteamCloudFileManager-1.4.0-windows-x86_64.zip",
            "scfm-1.4.0-linux-x64.tar.gz",
        ]);
        UpdateManager::select_asset(platform, arch, by_setup, &release)
            .unwrap()
            .name
    }

    #[test]
    fn each_platform_gets_its_own_package() {
        assert!(selected("linux", "x86_64").ends_with("-linux-x86_64.tar.gz"));
        assert!(selected("macos", "aarch64").ends_with("-macos-aarch64.tgz"));
        assert!(selected("macos", "x86_64").ends_with("-macos-x86_64.tgz"));
        assert!(selected("windows", "x86_64").ends_with("-windows-x86_64.zip"));
        assert!(selected_for("windows", "x86_64", true).ends_with("-setup.exe"));
    }

    #[test]
    fn progress_that_arrives_late_does_not_hide_a_finished_download() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut manager = UpdateManager::new("1.3.10");
        manager.progress_rx = Some(rx);
        manager.set_ready_to_install("update.zip".into());
        let _ = tx.send(1.0);

        manager.poll_progress();

        assert_eq!(
            manager.status(),
            &UpdateStatus::ReadyToInstall("update.zip".into())
        );
    }

    #[test]
    fn a_finished_download_is_not_replaced_by_a_new_check() {
        let mut manager = UpdateManager::new("1.3.10");
        manager.set_ready_to_install("update.zip".into());

        manager.check_update();

        assert_eq!(
            manager.status(),
            &UpdateStatus::ReadyToInstall("update.zip".into())
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_app_in_a_macos_package_is_unpacked_ready_to_run() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let program = folder
            .path()
            .join("built/My App.app/Contents/MacOS/program");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "new").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let package = folder.path().join("App-1.4.0-macos-aarch64.tgz");
        let packed = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&package)
            .arg("-C")
            .arg(folder.path().join("built"))
            .arg("My App.app")
            .status()
            .unwrap();
        assert!(packed.success());

        let app = super::unpack_app(&package, &folder.path().join("extracted")).unwrap();

        let program = app.join("Contents/MacOS/program");
        assert_eq!(std::fs::read(&program).unwrap(), b"new");
        assert_eq!(
            program.metadata().unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_macos_update_replaces_the_app_and_a_failed_one_keeps_it() {
        let folder = tempfile::tempdir().unwrap();
        let new_app = folder.path().join("extracted/App.app");
        let current = folder.path().join("Applications/App.app");
        std::fs::create_dir_all(&new_app).unwrap();
        std::fs::create_dir_all(&current).unwrap();
        std::fs::write(new_app.join("version"), "new").unwrap();
        std::fs::write(current.join("version"), "old").unwrap();

        assert!(super::stage_app(&folder.path().join("missing.app"), &current).is_err());
        assert_eq!(std::fs::read(current.join("version")).unwrap(), b"old");

        let staged = super::stage_app(&new_app, &current).unwrap();
        assert_eq!(staged.parent(), current.parent());
        assert_eq!(std::fs::read(staged.join("version")).unwrap(), b"new");
    }
}
