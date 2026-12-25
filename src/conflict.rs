use chrono::{DateTime, Local, TimeZone};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};

// 文件同步状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncStatus {
    #[default]
    Unknown, // 未知状态
    Synced,     // 完全同步
    LocalNewer, // 本地较新
    CloudNewer, // 云端较新
    Conflict,   // 冲突（需要用户决定）
    LocalOnly,  // 仅本地存在
    CloudOnly,  // 仅云端存在
}

// Hash 检测状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HashStatus {
    #[default]
    Pending, // 等待检测
    Skipped,  // 已跳过
    Checking, // 正在检测
    Match,    // Hash 匹配
    Mismatch, // Hash 不匹配
    Error,    // 检测出错
}

// 各项差异标记
#[derive(Debug, Clone, Default)]
pub struct DiffFlags {
    pub exists_diff: bool,    // 存在状态不同
    pub persisted_diff: bool, // 同步状态不同
    pub size_diff: bool,      // 大小不同
    pub time_diff: bool,      // 时间不同
    pub hash_diff: bool,      // Hash 不同
}

// 本地文件信息
#[derive(Debug, Clone)]
pub struct LocalFileInfo {
    pub size: u64,
    pub modified: DateTime<Local>,
    pub exists: bool,
    pub hash: Option<String>, // 本地文件 SHA1 hash
}

// 云端文件信息
#[derive(Debug, Clone)]
pub struct CloudFileInfo {
    pub size: u64,
    pub timestamp: Option<DateTime<Local>>,
    pub is_persisted: bool,
    pub hash: Option<String>,         // 云端文件 SHA1 hash（需要下载计算）
    pub download_url: Option<String>, // CDP 下载链接
}

// 文件对比结果
#[derive(Debug, Clone)]
pub struct FileComparison {
    pub filename: String,
    pub status: SyncStatus,
    pub local: Option<LocalFileInfo>,
    pub cloud: Option<CloudFileInfo>,
    pub time_diff_secs: i64,
    pub size_diff_bytes: i64,
    pub diff_flags: DiffFlags,
    pub hash_status: HashStatus,
    pub local_path: Option<PathBuf>, // 本地文件完整路径（用于 hash 计算）
}

impl FileComparison {
    pub fn new(
        filename: String,
        local: Option<LocalFileInfo>,
        cloud: Option<CloudFileInfo>,
        download_url: Option<String>,
        local_path: Option<PathBuf>,
    ) -> Self {
        let (status, time_diff_secs, size_diff_bytes, diff_flags) =
            Self::calculate_status(&local, &cloud);

        // 更新云端信息的下载链接
        let cloud = cloud.map(|mut c| {
            c.download_url = download_url;
            c
        });

        // 已同步的文件无需 hash 检测，直接标记为跳过
        let hash_status = if status == SyncStatus::Synced {
            HashStatus::Skipped
        } else {
            HashStatus::Pending
        };

        Self {
            filename,
            status,
            local,
            cloud,
            time_diff_secs,
            size_diff_bytes,
            diff_flags,
            hash_status,
            local_path,
        }
    }

    fn calculate_status(
        local: &Option<LocalFileInfo>,
        cloud: &Option<CloudFileInfo>,
    ) -> (SyncStatus, i64, i64, DiffFlags) {
        let mut flags = DiffFlags::default();

        match (local, cloud) {
            (Some(l), Some(c)) => {
                // 同时检查本地和云端状态
                match (l.exists, c.is_persisted) {
                    (false, false) => {
                        // 本地和云端都不存在 → Steam 缓存残留，标记为未知
                        flags.exists_diff = true;
                        flags.persisted_diff = true;
                        return (SyncStatus::Unknown, 0, 0, flags);
                    }
                    (false, true) => {
                        // 本地不存在，但云端存在 → 仅云端
                        flags.exists_diff = true;
                        return (SyncStatus::CloudOnly, 0, 0, flags);
                    }
                    (true, false) => {
                        // 本地存在，但云端未同步 → 仅本地
                        flags.persisted_diff = true;
                        return (SyncStatus::LocalOnly, 0, 0, flags);
                    }
                    (true, true) => {
                        // 两边都存在，继续比较
                    }
                }

                // 计算大小差异（按精度最低的来，即 CDP 精度：1% 或最小 1KB）
                let size_diff = l.size as i64 - c.size as i64;
                let size_tolerance = (c.size as f64 * 0.01).max(1024.0) as i64;
                flags.size_diff = size_diff.abs() > size_tolerance;

                // 云端时间未知时不判断新旧，等 hash 确认
                let Some(cloud_time) = c.timestamp else {
                    return (SyncStatus::Unknown, 0, size_diff, flags);
                };

                // 计算时间差异
                let local_minutes = l.modified.timestamp() / 60;
                let cloud_minutes = cloud_time.timestamp() / 60;
                let time_diff_minutes = local_minutes - cloud_minutes;
                flags.time_diff = time_diff_minutes != 0;

                // 判断状态
                let status = if time_diff_minutes > 0 {
                    SyncStatus::LocalNewer
                } else if time_diff_minutes < 0 {
                    SyncStatus::CloudNewer
                } else if flags.size_diff {
                    // 时间相同但大小不同 → 需要 hash 确认
                    SyncStatus::Unknown
                } else {
                    SyncStatus::Synced
                };

                // time_diff_secs 保留秒级差异用于显示
                let time_diff_secs = l.modified.timestamp() - cloud_time.timestamp();
                (status, time_diff_secs, size_diff, flags)
            }
            (Some(l), None) if l.exists => {
                flags.exists_diff = true;
                (SyncStatus::LocalOnly, 0, 0, flags)
            }
            (None, Some(c)) if c.is_persisted => {
                flags.exists_diff = true;
                (SyncStatus::CloudOnly, 0, 0, flags)
            }
            _ => (SyncStatus::Unknown, 0, 0, flags),
        }
    }

    pub fn status_display(&self, i18n: &crate::i18n::I18n) -> String {
        match self.status {
            SyncStatus::Synced => i18n.sync_status_synced(),
            SyncStatus::LocalNewer => i18n.sync_status_local_newer(),
            SyncStatus::CloudNewer => i18n.sync_status_cloud_newer(),
            SyncStatus::Conflict => i18n.sync_status_conflict(),
            SyncStatus::LocalOnly => i18n.sync_status_local_only(),
            SyncStatus::CloudOnly => i18n.sync_status_cloud_only(),
            SyncStatus::Unknown => i18n.sync_status_unknown(),
        }
    }

    pub fn hash_status_display(&self, i18n: &crate::i18n::I18n) -> String {
        match self.hash_status {
            HashStatus::Pending => i18n.hash_status_pending(),
            HashStatus::Skipped => i18n.hash_status_skipped(),
            HashStatus::Checking => i18n.hash_status_checking(),
            HashStatus::Match => i18n.hash_status_match(),
            HashStatus::Mismatch => i18n.hash_status_mismatch(),
            HashStatus::Error => i18n.hash_status_error(),
        }
    }
}

// 批量检测文件同步状态
pub fn detect_all(
    cloud_files: &[crate::steam_api::CloudFile],
    local_save_paths: &[(String, PathBuf)],
    app_id: u32,
) -> Vec<FileComparison> {
    tracing::info!("开始文件对比检测，共 {} 个云端文件", cloud_files.len());

    let steam = crate::vdf_parser::VdfParser::new().ok();

    let comparisons: Vec<FileComparison> = cloud_files
        .iter()
        .map(|cf| {
            // 提取下载 URL
            let (download_url, _) =
                crate::path_resolver::parse_cdp_root_description(&cf.root_description);
            let download_url = download_url.map(|s| s.to_string());

            let full_local_path = local_copy(cf, app_id, steam.as_ref(), local_save_paths);

            let cloud_info = CloudFileInfo {
                size: cf.size,
                timestamp: cf.timestamp,
                is_persisted: cf.is_persisted,
                hash: None,
                download_url: None,
            };
            let local_info = full_local_path.as_ref().and_then(get_local_file_info);
            FileComparison::new(
                cf.name.clone(),
                local_info,
                Some(cloud_info),
                download_url,
                full_local_path,
            )
        })
        .collect();

    // 统计并输出日志
    let mut synced = 0;
    let mut local_newer = 0;
    let mut cloud_newer = 0;
    let mut conflicts = 0;
    let mut local_only = 0;
    let mut cloud_only = 0;
    let mut unknown = 0;

    for c in &comparisons {
        match c.status {
            SyncStatus::Synced => synced += 1,
            SyncStatus::LocalNewer => local_newer += 1,
            SyncStatus::CloudNewer => cloud_newer += 1,
            SyncStatus::Conflict => conflicts += 1,
            SyncStatus::LocalOnly => local_only += 1,
            SyncStatus::CloudOnly => cloud_only += 1,
            SyncStatus::Unknown => unknown += 1,
        }
    }

    tracing::info!(
        "对比完成: 已同步={}, 本地较新={}, 云端较新={}, 冲突={}, 仅本地={}, 仅云端={}, 待检测={}",
        synced,
        local_newer,
        cloud_newer,
        conflicts,
        local_only,
        cloud_only,
        unknown
    );

    comparisons
}

// 一个云文件在本地的位置。以 resolve_cloud_file_path 为准，它应用了 rootoverrides 和 addpath；
// 只有它解析不了时，才按 Root 说明在扫描到的目录里找
pub fn local_copy(
    file: &crate::steam_api::CloudFile,
    app_id: u32,
    steam: Option<&crate::vdf_parser::VdfParser>,
    local_save_paths: &[(String, PathBuf)],
) -> Option<PathBuf> {
    steam
        .and_then(|steam| {
            crate::path_resolver::resolve_cloud_file_path(
                file.root,
                &file.name,
                steam.get_steam_path(),
                steam.get_user_id(),
                app_id,
            )
            .ok()
        })
        .or_else(|| {
            let base = find_local_path_for_file(file, local_save_paths)?;
            crate::downloader::path_within(&base, &file.name).ok()
        })
}

fn find_local_path_for_file(
    cloud_file: &crate::steam_api::CloudFile,
    local_save_paths: &[(String, PathBuf)],
) -> Option<PathBuf> {
    // 通过 root ID 精确匹配 (desc 格式: "TypeName (ID)")
    let target_id_suffix = format!("({})", cloud_file.root);
    for (desc, base_path) in local_save_paths {
        if desc.ends_with(&target_id_suffix) {
            return Some(base_path.clone());
        }
    }

    // 通过 root_description 字符串匹配
    let (_, file_root_desc) =
        crate::path_resolver::parse_cdp_root_description(&cloud_file.root_description);

    for (desc, base_path) in local_save_paths {
        if desc == file_root_desc || file_root_desc.contains(desc) {
            return Some(base_path.clone());
        }
    }

    // 通过 CDP folder 名称模糊匹配 desc 中的 root 类型名
    // 处理 VDF root 值和实际存储位置因 rootoverrides 不一致的情况
    for (desc, base_path) in local_save_paths {
        // 提取 desc 中括号前的类型名
        let desc_root_name = if let Some(paren_pos) = desc.rfind('(') {
            desc[..paren_pos].trim()
        } else {
            desc.as_str()
        };

        if !desc_root_name.is_empty()
            && desc_root_name.to_lowercase() == file_root_desc.to_lowercase()
        {
            tracing::debug!(
                "通过 CDP folder 名称匹配到本地路径: {} -> {} (文件 root={}, CDP={})",
                desc,
                base_path.display(),
                cloud_file.root,
                file_root_desc
            );
            return Some(base_path.clone());
        }
    }

    // 所有匹配失败，返回 None
    tracing::debug!(
        "无法匹配本地路径: root={}, root_desc={}, local_paths={:?}",
        cloud_file.root,
        cloud_file.root_description,
        local_save_paths.iter().map(|(d, _)| d).collect::<Vec<_>>()
    );
    None
}

fn get_local_file_info(path: &PathBuf) -> Option<LocalFileInfo> {
    if !path.exists() {
        return Some(LocalFileInfo {
            size: 0,
            modified: Local::now(),
            exists: false,
            hash: None,
        });
    }

    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|t| {
            let duration = t.duration_since(std::time::UNIX_EPOCH).ok()?;
            Local.timestamp_opt(duration.as_secs() as i64, 0).single()
        })
        .unwrap_or_else(Local::now);

    Some(LocalFileInfo {
        size: metadata.len(),
        modified,
        exists: true,
        hash: None, // Hash 会在异步检测时填充
    })
}

// Hash 检测任务
#[derive(Debug, Clone)]
pub struct HashCheckTask {
    pub cloud_size: u64,
    pub filename: String,
    pub local_path: Option<PathBuf>,
    pub download_url: Option<String>,
}

// Hash 检测结果
#[derive(Debug, Clone)]
pub struct HashCheckResult {
    pub filename: String,
    pub local_hash: Option<String>,
    pub cloud_hash: Option<String>,
    pub error: Option<String>,
}

impl HashCheckResult {
    // 处理 hash 检测结果，返回 (hash_status, sync_status_changed)
    pub fn process(&self) -> (HashStatus, Option<SyncStatus>) {
        if self.error.is_some() {
            return (HashStatus::Error, None);
        }

        match (&self.local_hash, &self.cloud_hash) {
            (Some(lh), Some(ch)) if lh == ch => (HashStatus::Match, Some(SyncStatus::Synced)),
            (Some(_), Some(_)) => (HashStatus::Mismatch, Some(SyncStatus::Conflict)),
            _ => (HashStatus::Error, None),
        }
    }
}

// 异步 Hash 检测器
pub struct AsyncHashChecker {
    app_id: Arc<AtomicU32>,
    cancelled: Arc<AtomicBool>,
    tasks: Arc<Mutex<Vec<HashCheckTask>>>,
    results: Arc<Mutex<HashMap<String, HashCheckResult>>>,
    progress: Arc<Mutex<(usize, usize)>>, // (completed, total)
    result_rx: Option<mpsc::Receiver<HashCheckResult>>,
}

impl AsyncHashChecker {
    pub fn new() -> Self {
        Self {
            app_id: Arc::new(AtomicU32::new(0)),
            cancelled: Arc::new(AtomicBool::new(false)),
            tasks: Arc::new(Mutex::new(Vec::new())),
            results: Arc::new(Mutex::new(HashMap::new())),
            progress: Arc::new(Mutex::new((0, 0))),
            result_rx: None,
        }
    }

    // 开始检测新的 appid
    pub fn start(&mut self, app_id: u32, comparisons: &[FileComparison]) {
        // 取消之前的检测
        self.cancel();

        self.app_id.store(app_id, Ordering::SeqCst);
        self.cancelled.store(false, Ordering::SeqCst);

        // 收集需要检测的任务
        let tasks: Vec<HashCheckTask> = comparisons
            .iter()
            .filter(|c| {
                // 跳过已同步的文件，不需要浪费性能做 hash 检测
                if c.status == SyncStatus::Synced {
                    return false;
                }
                // 只检测本地和云端都存在的文件
                c.local.as_ref().map(|l| l.exists).unwrap_or(false)
                    && c.cloud.as_ref().map(|c| c.is_persisted).unwrap_or(false)
                    && c.local_path.is_some()
            })
            .map(|c| HashCheckTask {
                cloud_size: c.cloud.as_ref().map_or(0, |cloud| cloud.size),
                filename: c.filename.clone(),
                local_path: c.local_path.clone(),
                download_url: c.cloud.as_ref().and_then(|c| c.download_url.clone()),
            })
            .collect();

        let total = tasks.len();
        let skipped = comparisons.len() - total;
        tracing::info!(
            "Hash 检测任务: {} 个待检测, {} 个已同步跳过",
            total,
            skipped
        );
        *self.progress.lock().unwrap() = (0, total);
        *self.tasks.lock().unwrap() = tasks.clone();
        self.results.lock().unwrap().clear();

        if total == 0 {
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.result_rx = Some(rx);

        let cancelled = Arc::clone(&self.cancelled);
        let tasks = Arc::clone(&self.tasks);
        let progress = Arc::clone(&self.progress);

        // 启动后台线程
        std::thread::spawn(move || {
            let tasks = tasks.lock().unwrap().clone();

            for (idx, task) in tasks.iter().enumerate() {
                if cancelled.load(Ordering::SeqCst) {
                    tracing::debug!("Hash 检测已取消");
                    break;
                }

                let result = check_file_hash(task);

                if tx.send(result).is_err() {
                    break;
                }

                *progress.lock().unwrap() = (idx + 1, tasks.len());
            }
        });
    }

    // 取消当前检测
    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.result_rx = None;
    }

    // 轮询结果
    pub fn poll(&mut self) -> Vec<HashCheckResult> {
        let mut results = Vec::new();

        if let Some(rx) = &self.result_rx {
            while let Ok(result) = rx.try_recv() {
                results.push(result.clone());
                self.results
                    .lock()
                    .unwrap()
                    .insert(result.filename.clone(), result);
            }
        }

        results
    }

    // 检查是否完成所有检测
    pub fn is_completed(&self) -> bool {
        let (completed, total) = *self.progress.lock().unwrap();
        total > 0 && completed >= total
    }

    // 检查是否正在检测中
    pub fn is_running(&self) -> bool {
        let (completed, total) = *self.progress.lock().unwrap();
        total > 0 && completed < total && !self.cancelled.load(Ordering::SeqCst)
    }

    // 获取当前检测的 app_id
    pub fn get_app_id(&self) -> u32 {
        self.app_id.load(Ordering::SeqCst)
    }
}

impl Default for AsyncHashChecker {
    fn default() -> Self {
        Self::new()
    }
}

// 检测单个文件的 hash
fn check_file_hash(task: &HashCheckTask) -> HashCheckResult {
    let mut result = HashCheckResult {
        filename: task.filename.clone(),
        local_hash: None,
        cloud_hash: None,
        error: None,
    };

    // 计算本地文件 hash
    if let Some(ref path) = task.local_path {
        match calculate_file_hash(path) {
            Ok(hash) => result.local_hash = Some(hash),
            Err(e) => {
                result.error = Some(format!("Local file hash error: {}", e));
                return result;
            }
        }
    }

    // 下载云端文件并计算 hash
    if let Some(ref url) = task.download_url {
        match download_and_hash(url, task.cloud_size) {
            Ok(hash) => result.cloud_hash = Some(hash),
            Err(e) => {
                result.error = Some(format!("Cloud file hash error: {}", e));
            }
        }
    }

    result
}

// 计算文件 hash
fn calculate_file_hash(path: &PathBuf) -> Result<String, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha1::new();
    hasher.update(&data);
    let hash = hasher.finalize();
    Ok(hash.iter().map(|b| format!("{:02x}", b)).collect())
}

// 下载文件并计算 hash
fn download_and_hash(url: &str, size: u64) -> Result<String, String> {
    let data =
        crate::downloader::fetch(url, size).map_err(|e| format!("Download failed: {}", e))?;
    let mut hasher = Sha1::new();
    hasher.update(&data);
    let hash = hasher.finalize();
    Ok(hash.iter().map(|b| format!("{:02x}", b)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_file_without_a_time_is_not_called_older_or_newer() {
        let local = LocalFileInfo {
            size: 1,
            modified: Local::now(),
            exists: true,
            hash: None,
        };
        let cloud = CloudFileInfo {
            size: 1,
            timestamp: None,
            is_persisted: true,
            hash: None,
            download_url: None,
        };

        let comparison =
            FileComparison::new("a.sav".to_string(), Some(local), Some(cloud), None, None);

        assert_eq!(comparison.status, SyncStatus::Unknown);
    }
}
