use crate::language::say;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

const GITHUB_API_RELEASES: &str =
    "https://api.github.com/repos/Fldicoahkiin/SteamCloudFileManager/releases/latest";
const GITHUB_REPO_URL: &str = "https://github.com/Fldicoahkiin/SteamCloudFileManager";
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
            Self::SystemPackage | Self::Download => None,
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
}

impl UpdateManager {
    pub fn new(current_version: &str) -> Self {
        Self {
            status: UpdateStatus::Idle,
            current_version: current_version.to_string(),
            progress_rx: None,
        }
    }

    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    // 轮询下载进度
    pub fn poll_progress(&mut self) {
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

    // 检查更新
    pub fn check_update(&mut self) -> Result<()> {
        self.status = UpdateStatus::Checking;
        tracing::debug!("检查更新...");

        match self.fetch_latest_release() {
            Ok(release) => {
                let latest_version = release.tag_name.trim_start_matches('v');
                tracing::debug!(
                    "最新版本: {}, 当前版本: {}",
                    latest_version,
                    self.current_version
                );

                if Self::is_newer_version(latest_version, &self.current_version) {
                    tracing::info!("发现新版本: {}", latest_version);
                    self.status = UpdateStatus::Available(release);
                } else {
                    tracing::debug!("当前已是最新版本");
                    self.status = UpdateStatus::NoUpdate;
                }
                Ok(())
            }
            Err(e) => {
                tracing::error!("检查更新失败: {}", e);
                self.status = UpdateStatus::CheckFailed(e.to_string());
                Err(e)
            }
        }
    }

    // 获取最新 Release 信息
    fn fetch_latest_release(&self) -> Result<ReleaseInfo> {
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

    // 比较版本号
    fn is_newer_version(latest: &str, current: &str) -> bool {
        let parse_version =
            |v: &str| -> Vec<u32> { v.split('.').filter_map(|s| s.parse::<u32>().ok()).collect() };

        let latest_parts = parse_version(latest);
        let current_parts = parse_version(current);

        for i in 0..latest_parts.len().max(current_parts.len()) {
            let latest_part = latest_parts.get(i).unwrap_or(&0);
            let current_part = current_parts.get(i).unwrap_or(&0);

            if latest_part > current_part {
                return true;
            } else if latest_part < current_part {
                return false;
            }
        }

        false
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

        self.status = UpdateStatus::Downloading(0.0);
        result_rx
    }

    // 后台下载（失败自动重试）
    fn download_in_background(
        release: &ReleaseInfo,
        progress_tx: Sender<f32>,
    ) -> Result<PathBuf, String> {
        let asset = Self::select_asset_for_platform(&release.assets).map_err(|e| e.to_string())?;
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
        self.status = UpdateStatus::ReadyToInstall(download_path);
    }

    // 安装已下载的更新：启动安装脚本后退出程序
    pub fn install_downloaded_update(&mut self, download_path: &std::path::Path) -> Result<()> {
        self.status = UpdateStatus::Installing;
        self.install_update(download_path)
    }

    // 根据平台选择资源文件
    fn select_asset_for_platform(assets: &[ReleaseAsset]) -> Result<ReleaseAsset> {
        let platform = std::env::consts::OS;
        let arch = std::env::consts::ARCH;

        // macOS 自动更新使用 tar.gz，手动下载使用 dmg
        let pattern = match (platform, arch) {
            ("macos", "x86_64") => "macos-x86_64",
            ("macos", "aarch64") => "macos-aarch64",
            ("windows", "x86_64") => "windows-x86_64",
            ("linux", "x86_64") => "linux-x86_64",
            _ => return Err(anyhow!("不支持的平台: {} ({})", platform, arch)),
        };

        // 用安装包装的，用新的安装包更新，这样「应用和功能」里的版本号也跟着变
        let ending = match platform {
            "windows" if installed_by_setup() => "-setup.exe",
            "windows" => ".zip",
            _ => ".tar.gz",
        };
        let name_ends = format!("-{pattern}{ending}");

        assets
            .iter()
            .find(|a| a.name.starts_with("SteamCloudFileManager-") && a.name.ends_with(&name_ends))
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
        let temp_extract_dir = exe_dir.join("update_temp");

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

        // 使用 self_update 解压 tar.gz
        tracing::debug!("解压更新包...");
        self_update::Extract::from_source(download_path)
            .extract_into(temp_extract_dir)
            .map_err(|e| anyhow!("解压 tar.gz 失败: {}", e))?;

        // 查找解压后的 .app bundle
        let entries: Vec<_> = fs::read_dir(temp_extract_dir)?
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .map(|ext| ext == "app")
                    .unwrap_or(false)
            })
            .collect();

        let new_app = entries
            .first()
            .map(|e| e.path())
            .ok_or_else(|| anyhow!("未找到 .app bundle"))?;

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

        // 使用模板脚本并替换占位符
        let update_script = temp_extract_dir.join("update.sh");
        let sh_content = include_str!("../../../scripts/update_macos.sh")
            .replace("{{CURRENT_APP}}", &current_app.display().to_string())
            .replace("{{NEW_APP}}", &new_app.display().to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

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
            ("/home/a/Downloads/x", InstallSource::Download),
        ] {
            assert_eq!(InstallSource::of(path), source, "{path}");
        }
    }
}
