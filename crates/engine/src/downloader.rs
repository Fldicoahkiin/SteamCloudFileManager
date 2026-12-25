use crate::language::say;
use anyhow::{Result, anyhow};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use crate::cloud_file::CloudFile;

// 下载进度
#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub total_files: usize,
    pub completed_files: usize,
    pub current_file: String,
    pub failed_files: Vec<(String, String)>,
}

impl DownloadProgress {
    pub fn new(total_files: usize) -> Self {
        Self {
            total_files,
            completed_files: 0,
            current_file: String::new(),
            failed_files: Vec::new(),
        }
    }

    pub fn percent(&self) -> f32 {
        if self.total_files == 0 {
            return 100.0;
        }
        (self.completed_files as f32 / self.total_files as f32) * 100.0
    }
}

// 下载结果
#[derive(Debug, Clone)]
pub struct DownloadResult {
    pub success: bool,
    pub target_dir: PathBuf,
    pub total_files: usize,
    pub success_count: usize,
    pub failed_files: Vec<(String, String)>,
}

// 下载任务
pub struct DownloadTask {
    pub file: CloudFile,
    pub base_dir: PathBuf, // 文件按云端文件名写到这个目录里
    pub local_save_paths: Vec<(String, PathBuf)>,
}

// 批量下载执行器
pub struct BatchDownloader {
    tasks: Vec<DownloadTask>,
    cancel_flag: Arc<AtomicBool>,
    progress_tx: Option<Sender<DownloadProgress>>,
    steam_manager: Option<Arc<std::sync::Mutex<crate::steam_worker::SteamWorkerManager>>>,
}

impl BatchDownloader {
    pub fn new(tasks: Vec<DownloadTask>) -> Self {
        Self {
            tasks,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            progress_tx: None,
            steam_manager: None,
        }
    }

    pub fn with_cancel_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancel_flag = flag;
        self
    }

    pub fn with_progress_sender(mut self, tx: Sender<DownloadProgress>) -> Self {
        self.progress_tx = Some(tx);
        self
    }

    pub fn with_steam_manager(
        mut self,
        manager: Arc<std::sync::Mutex<crate::steam_worker::SteamWorkerManager>>,
    ) -> Self {
        self.steam_manager = Some(manager);
        self
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    fn send_progress(&self, progress: &DownloadProgress) {
        if let Some(ref tx) = self.progress_tx {
            let _ = tx.send(progress.clone());
        }
    }

    // 执行批量下载
    pub fn execute(self) -> DownloadResult {
        let total_files = self.tasks.len();
        let mut progress = DownloadProgress::new(total_files);
        let mut success_count = 0;
        let target_dir = self
            .tasks
            .first()
            .map(|t| {
                path_within(&t.base_dir, &t.file.name)
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| t.base_dir.clone())
            })
            .unwrap_or_default();

        for task in &self.tasks {
            // 检查取消
            if self.is_cancelled() {
                tracing::info!("下载已取消");
                break;
            }

            progress.current_file = task.file.name.clone();
            self.send_progress(&progress);

            // 执行下载
            let result = path_within(&task.base_dir, &task.file.name).and_then(|target_path| {
                download_file_full(
                    &task.file,
                    &target_path,
                    &task.local_save_paths,
                    self.steam_manager.as_ref(),
                )
            });

            match result {
                Ok(_) => {
                    success_count += 1;
                    tracing::debug!("下载成功: {}", task.file.name);
                }
                Err(e) => {
                    let err_msg = e.to_string();
                    tracing::warn!("下载失败: {} - {}", task.file.name, err_msg);
                    progress
                        .failed_files
                        .push((task.file.name.clone(), err_msg));
                }
            }

            progress.completed_files += 1;
            self.send_progress(&progress);
        }

        let cancelled = self.is_cancelled();
        DownloadResult {
            success: progress.failed_files.is_empty() && !cancelled,
            target_dir,
            total_files,
            success_count,
            failed_files: progress.failed_files,
        }
    }
}

// 云端文件名在 base_dir 里对应的路径。文件名来自服务器，会离开 base_dir 的一律拒绝；
// 两种斜杠都算分隔符，因为同一个文件可能在另一个系统上写入
pub fn path_within(base_dir: &Path, cloud_name: &str) -> Result<PathBuf> {
    let leaves_base = cloud_name.starts_with(['/', '\\'])
        || cloud_name.split(['/', '\\']).any(|part| part == "..")
        || Path::new(cloud_name)
            .components()
            .any(|part| matches!(part, Component::Prefix(_) | Component::RootDir));
    if leaves_base {
        return Err(anyhow!(say!(
            "文件名指向所选目录之外，已跳过",
            "The file name points outside the chosen folder, so it was skipped"
        )));
    }
    Ok(base_dir.join(cloud_name))
}

// 连不上 15 秒放弃；传输按文件大小没法预估，给足 5 分钟
fn fetch(url: &str) -> Result<Vec<u8>> {
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .build()
        .new_agent();
    let mut response = agent.get(url).call()?;
    Ok(response
        .body_mut()
        .with_config()
        .limit(crate::file_manager::MAX_FILE_SIZE * 2)
        .read_to_vec()?)
}

/// 云端现在的内容，拿不准就返回错误。
///
/// 有下载地址时只从那里取。没有时向 Steam 读；自动云同步的文件读不到，
/// 这时本地副本和 Steam 上次同步的记录完全一致，才当作云端的内容。
pub fn cloud_content(
    file: &CloudFile,
    app_id: u32,
    local_save_paths: &[(String, PathBuf)],
    steam_manager: &std::sync::Mutex<crate::steam_worker::SteamWorkerManager>,
) -> Result<Vec<u8>> {
    let url = file
        .root_description
        .strip_prefix("CDP:")
        .and_then(|rest| rest.split('|').next())
        .filter(|url| !url.is_empty());
    if let Some(url) = url {
        return fetch(url);
    }
    let read = steam_manager
        .lock()
        .map_err(|_| anyhow!("worker lock"))
        .and_then(|mut manager| manager.read_file(&file.name));
    read.or_else(|e| synced_copy(file, app_id, local_save_paths).ok_or(e))
}

fn synced_copy(
    file: &CloudFile,
    app_id: u32,
    local_save_paths: &[(String, PathBuf)],
) -> Option<Vec<u8>> {
    use sha1::{Digest, Sha1};
    let steam = crate::vdf_parser::VdfParser::new().ok()?;
    let path = crate::conflict::local_copy(file, app_id, Some(&steam), local_save_paths)?;
    let data = std::fs::read(path).ok()?;
    let sha1 = crate::cloud_service::hex(&Sha1::digest(&data));
    let recorded = steam
        .parse_remotecache(app_id)
        .ok()?
        .into_iter()
        .any(|record| {
            record.root == file.root
                && record.filename == file.name
                && record.has_cloud_copy()
                && !record.is_changed_locally()
                && record.sha.eq_ignore_ascii_case(&sha1)
        });
    recorded.then_some(data)
}

// 完整下载单个文件（CDP -> Steam API -> 本地复制）
pub fn download_file_full(
    file: &CloudFile,
    target_path: &Path,
    local_save_paths: &[(String, PathBuf)],
    steam_manager: Option<&Arc<std::sync::Mutex<crate::steam_worker::SteamWorkerManager>>>,
) -> Result<()> {
    // 创建父目录
    if let Some(parent) = target_path.parent()
        && !parent.exists()
    {
        std::fs::create_dir_all(parent)?;
    }

    // 其他办法也不行时，把网络失败的原因告诉用户
    let mut network_error = None;

    // 使用 CDP URL 下载
    if file.root_description.starts_with("CDP:") {
        let content = &file.root_description[4..];
        let url = content.split('|').next().unwrap_or("");

        if !url.is_empty() {
            tracing::debug!("CDP 下载: {} -> {}", file.name, target_path.display());

            match fetch(url) {
                Ok(data) => {
                    std::fs::write(target_path, &data)?;
                    return Ok(());
                }
                Err(e) => {
                    tracing::warn!("CDP 下载失败，尝试其他方式: {e:#}");
                    network_error = Some(e);
                }
            }
        }
    }

    // Steam API 下载
    if file.is_persisted
        && let Some(manager) = steam_manager
    {
        tracing::debug!("使用 Steam API 下载: {}", file.name);
        if let Ok(mut mgr) = manager.lock()
            && let Ok(data) = mgr.read_file(&file.name)
        {
            std::fs::write(target_path, &data)?;
            return Ok(());
        }
    }

    // 从本地复制
    if file.exists {
        let file_root_desc = if file.root_description.starts_with("CDP:") {
            file.root_description
                .split('|')
                .nth(1)
                .unwrap_or(&file.root_description)
        } else {
            &file.root_description
        };

        for (desc, base_path) in local_save_paths {
            if desc == file_root_desc || file_root_desc.contains(desc) {
                let local_file_path = base_path.join(&file.name);
                if local_file_path.exists() {
                    tracing::debug!("从本地复制: {} -> {:?}", file.name, local_file_path);
                    let data = std::fs::read(&local_file_path)?;
                    std::fs::write(target_path, &data)?;
                    return Ok(());
                }
            }
        }
    }

    if let Some(e) = network_error {
        return Err(e.context(say!("从 Steam 下载失败", "The download from Steam failed")));
    }
    Err(anyhow!(say!(
        "云端和本地都找不到这个文件",
        "The file is neither in the cloud nor on this computer"
    )))
}

// 仅 CDP 下载（用于备份）
pub fn download_single_file(file: &CloudFile, target_path: &Path) -> Result<()> {
    download_file_full(file, target_path, &[], None)
}

#[cfg(test)]
mod tests {
    use super::{BatchDownloader, DownloadTask, path_within};
    use crate::cloud_file::CloudFile;
    use std::path::Path;

    #[test]
    fn cloud_names_stay_inside_the_chosen_folder() {
        let base = Path::new("downloads");

        assert_eq!(
            path_within(base, "saves/slot 1..2.dat").unwrap(),
            base.join("saves/slot 1..2.dat")
        );
    }

    #[test]
    fn cloud_names_that_leave_the_chosen_folder_are_rejected() {
        let base = Path::new("downloads");

        assert!(path_within(base, "../outside.dat").is_err());
        assert!(path_within(base, "saves/../../outside.dat").is_err());
        assert!(path_within(base, "saves\\..\\..\\outside.dat").is_err());
        assert!(path_within(base, "/etc/outside.dat").is_err());
        assert!(path_within(base, "\\outside.dat").is_err());
    }

    #[test]
    fn the_result_points_to_the_chosen_folder_when_the_first_name_is_rejected() {
        let base = Path::new("downloads");
        let task = DownloadTask {
            file: CloudFile {
                name: "../outside.dat".to_string(),
                size: 1,
                timestamp: None,
                is_persisted: true,
                exists: false,
                root: 0,
                root_description: String::new(),
            },
            base_dir: base.to_path_buf(),
            local_save_paths: Vec::new(),
        };

        let result = BatchDownloader::new(vec![task]).execute();

        assert_eq!(result.target_dir, base);
        assert_eq!(result.failed_files.len(), 1);
    }
}
