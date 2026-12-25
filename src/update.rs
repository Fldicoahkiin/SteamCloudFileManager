use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

const GITHUB_API_RELEASES: &str =
    "https://api.github.com/repos/Fldicoahkiin/SteamCloudFileManager/releases/latest";
const GITHUB_REPO_URL: &str = "https://github.com/Fldicoahkiin/SteamCloudFileManager";
const USER_AGENT: &str = "SteamCloudFileManager";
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
    Error(String),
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
    check_rx: Option<Receiver<Result<ReleaseInfo, String>>>,
}

impl UpdateManager {
    pub fn new() -> Self {
        Self {
            status: UpdateStatus::Idle,
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            progress_rx: None,
            check_rx: None,
        }
    }

    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    // 轮询检查结果和下载进度
    pub fn poll_progress(&mut self, i18n: &crate::i18n::I18n) {
        if let Some(rx) = &self.check_rx {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err(i18n.error_task_aborted().to_string())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.check_rx = None;
                self.apply_check_result(result, i18n);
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
        std::thread::spawn(move || {
            let _ = tx.send(Self::fetch_latest_release().map_err(|e| e.to_string()));
        });
    }

    fn apply_check_result(
        &mut self,
        result: Result<ReleaseInfo, String>,
        i18n: &crate::i18n::I18n,
    ) {
        match result {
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
            }
            Err(e) => {
                let err_msg = i18n.check_update_failed(&e);
                tracing::error!("{}", err_msg);
                self.status = UpdateStatus::Error(err_msg);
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
                .map_err(|e| anyhow!("请求失败: {}", e))?;

            let release: ReleaseInfo = serde_json::from_reader(response.into_body().as_reader())
                .map_err(|e| anyhow!("解析响应失败: {}", e))?;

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
                Ok(()) => {
                    tracing::info!("下载完成: {}", download_path.display());
                    return Ok(download_path);
                }
                Err(e) => {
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
    fn select_asset(platform: &str, arch: &str, assets: &[ReleaseAsset]) -> Result<ReleaseAsset> {
        // macOS 的更新包用 .tgz：1.3.9 及更早的版本只认 .tar.gz，而它们的安装脚本会删掉程序本身
        let suffix = match (platform, arch) {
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
        let ps_content = include_str!("../scripts/update_windows.ps1")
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
        let sh_content = include_str!("../scripts/update_macos.sh")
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
        let sh_content = include_str!("../scripts/update_linux.sh")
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

impl Default for UpdateManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{ReleaseAsset, UpdateManager, UpdateStatus};

    fn assets(names: &[&str]) -> Vec<ReleaseAsset> {
        names
            .iter()
            .map(|name| ReleaseAsset {
                name: name.to_string(),
                browser_download_url: String::new(),
                size: 0,
            })
            .collect()
    }

    fn selected(platform: &str, arch: &str) -> String {
        let release = assets(&[
            "SteamCloudFileManager-1.4.0-linux-x86_64-aur.tar.gz",
            "SteamCloudFileManager-1.4.0-linux-x86_64.tar.gz",
            "SteamCloudFileManager-1.4.0-macos-aarch64.dmg",
            "SteamCloudFileManager-1.4.0-macos-aarch64.tgz",
            "SteamCloudFileManager-1.4.0-macos-x86_64.tgz",
            "SteamCloudFileManager-1.4.0-windows-x86_64.zip",
        ]);
        UpdateManager::select_asset(platform, arch, &release)
            .unwrap()
            .name
    }

    #[test]
    fn each_platform_gets_its_own_package() {
        assert!(selected("linux", "x86_64").ends_with("-linux-x86_64.tar.gz"));
        assert!(selected("macos", "aarch64").ends_with("-macos-aarch64.tgz"));
        assert!(selected("macos", "x86_64").ends_with("-macos-x86_64.tgz"));
        assert!(selected("windows", "x86_64").ends_with("-windows-x86_64.zip"));
    }

    #[test]
    fn progress_that_arrives_late_does_not_hide_a_finished_download() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut manager = UpdateManager::new();
        manager.progress_rx = Some(rx);
        manager.set_ready_to_install("update.zip".into());
        let _ = tx.send(1.0);

        manager.poll_progress(&crate::i18n::I18n::new(crate::i18n::Language::English));

        assert_eq!(
            manager.status(),
            &UpdateStatus::ReadyToInstall("update.zip".into())
        );
    }

    #[test]
    fn a_finished_download_is_not_replaced_by_a_new_check() {
        let mut manager = UpdateManager::new();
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
