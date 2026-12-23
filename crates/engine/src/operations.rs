//! 用户发起的操作：在后台执行，逐步记录过程，界面订阅，历史存盘。

use crate::cloud_service::{Call, CloudService, RemoteFile, SteamService};
use crate::game_files::{self, FileStatus, GameFile};
use crate::snapshot::{Snapshot, SnapshotReason, Snapshots};
use crate::vdf_parser::VdfParser;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

// 启动时最多读回这么多条历史
const HISTORY: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Backup,
    CloudDelete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// 列出文件，并确认它们和用户看到的一样。
    Check,
    Backup,
    BeginBatch,
    Delete,
    CompleteBatch,
    /// 重新列出云端文件，核对结果。
    Verify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    /// 前面的步骤没成功，或用户取消了，所以没有执行。
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Running,
    Done,
    /// 一部分文件成功。
    Partial,
    Failed,
    Cancelled,
    /// 程序在操作结束前退出了。
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Pending,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub kind: StepKind,
    pub state: StepState,
    /// Unix 毫秒。
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub done: u32,
    pub total: u32,
    pub calls: Vec<Call>,
    /// 批次号这类只在这一步出现的值。
    pub facts: Vec<(String, String)>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationFile {
    pub cloud_name: String,
    pub size: u64,
    pub state: FileState,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    /// 开始时间，Unix 毫秒；同时用作编号。
    pub id: i64,
    pub kind: OperationKind,
    pub app_id: u32,
    pub app_name: String,
    pub state: OperationState,
    pub finished_at: Option<i64>,
    pub steps: Vec<Step>,
    pub files: Vec<OperationFile>,
    pub snapshot: Option<PathBuf>,
}

struct Shared {
    folder: PathBuf,
    board: Mutex<Board>,
    changed: Condvar,
}

#[derive(Default)]
struct Board {
    revision: u64,
    /// 最近的在前。
    operations: Vec<Operation>,
    cancel: HashMap<i64, Arc<AtomicBool>>,
}

/// 正在进行的操作和历史。
#[derive(Clone)]
pub struct Operations {
    shared: Arc<Shared>,
}

impl Operations {
    /// `folder` 存放历史，每个操作一个 JSON 文件。
    pub fn open(folder: PathBuf) -> Self {
        let mut operations = read_history(&folder);
        for operation in &mut operations {
            if operation.state == OperationState::Running {
                operation.interrupt();
            }
        }
        Self {
            shared: Arc::new(Shared {
                folder,
                board: Mutex::new(Board {
                    operations,
                    ..Board::default()
                }),
                changed: Condvar::new(),
            }),
        }
    }

    /// 等到版本号超过 `after` 或超时，返回当前版本号和全部操作。
    pub fn wait_for_change(&self, after: Option<u64>, timeout: Duration) -> (u64, Vec<Operation>) {
        let board = self.shared.lock();
        let (board, _) = self
            .shared
            .changed
            .wait_timeout_while(board, timeout, |board| Some(board.revision) == after)
            .unwrap_or_else(PoisonError::into_inner);
        (board.revision, board.operations.clone())
    }

    /// 请求停下。正在执行的那次调用会先完成。
    pub fn cancel(&self, id: i64) {
        if let Some(flag) = self.shared.lock().cancel.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// 备份一个应用的云文件；`names` 为空时备份全部。
    pub fn start_backup(
        &self,
        app_id: u32,
        app_name: &str,
        names: Vec<String>,
        snapshots: Snapshots,
    ) -> i64 {
        let app = app_name.to_string();
        self.start(
            OperationKind::Backup,
            app_id,
            app_name,
            &[StepKind::Check, StepKind::Backup],
            move |recorder| {
                let service = CloudService::connect().ok();
                let files = recorder.step(StepKind::Check, |step| {
                    let steam = VdfParser::new()?;
                    let live = service.as_ref().map(|service| service.files(app_id));
                    step.take_calls(service.as_ref());
                    let live = live.transpose()?;
                    let files = game_files::load(&steam, app_id, live.as_deref())?;
                    let files: Vec<(GameFile, Option<RemoteFile>)> = files
                        .into_iter()
                        .filter(|file| file.status != FileStatus::RecordOnly)
                        .filter(|file| names.is_empty() || names.contains(&file.cloud_name))
                        .map(|file| {
                            let remote = live
                                .iter()
                                .flatten()
                                .find(|remote| remote.filename == file.cloud_name);
                            let remote = remote.cloned();
                            (file, remote)
                        })
                        .collect();
                    if files.is_empty() {
                        bail!("没有可以备份的文件");
                    }
                    Ok(files)
                })?;
                backup(recorder, service.as_ref(), app_id, &app, &files, &snapshots)
            },
        )
    }

    /// 从云端删除 `confirmed`：先核对，再备份，然后才删。
    pub fn start_cloud_delete(
        &self,
        app_id: u32,
        app_name: &str,
        confirmed: Vec<RemoteFile>,
        snapshots: Snapshots,
    ) -> i64 {
        let app = app_name.to_string();
        self.start(
            OperationKind::CloudDelete,
            app_id,
            app_name,
            &DELETE_STEPS,
            move |recorder| {
                let service = recorder.step(StepKind::Check, |_| {
                    if confirmed.is_empty() {
                        bail!("没有选择文件");
                    }
                    CloudService::connect()
                })?;
                delete_from_cloud(recorder, &service, app_id, &app, &confirmed, &snapshots)
            },
        )
    }

    fn start(
        &self,
        kind: OperationKind,
        app_id: u32,
        app_name: &str,
        steps: &[StepKind],
        run: impl FnOnce(&Recorder) -> Result<OperationState> + Send + 'static,
    ) -> i64 {
        let cancelled = Arc::new(AtomicBool::new(false));
        let id = {
            let mut board = self.shared.lock();
            let newest = board.operations.first().map_or(0, |operation| operation.id);
            let id = now().max(newest + 1);
            board.operations.insert(
                0,
                Operation {
                    id,
                    kind,
                    app_id,
                    app_name: app_name.to_string(),
                    state: OperationState::Running,
                    finished_at: None,
                    steps: steps.iter().map(|kind| Step::pending(*kind)).collect(),
                    files: Vec::new(),
                    snapshot: None,
                },
            );
            board.cancel.insert(id, cancelled.clone());
            id
        };
        let recorder = Recorder {
            shared: self.shared.clone(),
            id,
            cancelled,
        };
        recorder.update(|_| {});
        std::thread::spawn(move || {
            // 出错的那一步已经记下原因
            let state = run(&recorder).unwrap_or(OperationState::Failed);
            recorder.finish(state);
        });
        id
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, operation: &Operation) -> Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let path = self.folder.join(format!("{}.json", operation.id));
        std::fs::write(path, serde_json::to_vec_pretty(operation)?)?;
        Ok(())
    }
}

impl Step {
    fn pending(kind: StepKind) -> Self {
        Self {
            kind,
            state: StepState::Pending,
            started_at: None,
            finished_at: None,
            done: 0,
            total: 0,
            calls: Vec::new(),
            facts: Vec::new(),
            error: None,
        }
    }
}

impl Operation {
    fn interrupt(&mut self) {
        self.state = OperationState::Interrupted;
        for step in &mut self.steps {
            step.state = match step.state {
                StepState::Running => StepState::Failed,
                StepState::Pending => StepState::Skipped,
                state => state,
            };
        }
    }
}

fn read_history(folder: &std::path::Path) -> Vec<Operation> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<(i64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let id = path.file_stem()?.to_str()?.parse().ok()?;
            Some((id, path))
        })
        .collect();
    paths.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
    paths
        .into_iter()
        .take(HISTORY)
        .filter_map(|(_, path)| {
            let text = std::fs::read_to_string(&path).ok()?;
            serde_json::from_str(&text)
                .inspect_err(|e| tracing::warn!("无法读取操作记录 {}: {e}", path.display()))
                .ok()
        })
        .collect()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---- 记录 ----

struct Recorder {
    shared: Arc<Shared>,
    id: i64,
    cancelled: Arc<AtomicBool>,
}

impl Recorder {
    fn update(&self, change: impl FnOnce(&mut Operation)) {
        let mut board = self.shared.lock();
        board.revision += 1;
        if let Some(operation) = board.operations.iter_mut().find(|o| o.id == self.id) {
            change(operation);
            if let Err(e) = self.shared.save(operation) {
                tracing::warn!("无法保存操作记录: {e:#}");
            }
        }
        drop(board);
        self.shared.changed.notify_all();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn step<T>(&self, kind: StepKind, work: impl FnOnce(&StepRecorder) -> Result<T>) -> Result<T> {
        let step = StepRecorder {
            recorder: self,
            kind,
        };
        step.update(|step| {
            step.state = StepState::Running;
            step.started_at = step.started_at.or(Some(now()));
        });
        let result = work(&step);
        step.update(|step| {
            step.finished_at = Some(now());
            match &result {
                Ok(_) if step.error.is_none() => step.state = StepState::Done,
                Ok(_) => step.state = StepState::Failed,
                Err(e) => {
                    step.state = StepState::Failed;
                    step.error = Some(format!("{e:#}"));
                }
            }
        });
        result
    }

    fn set_files(&self, files: Vec<OperationFile>) {
        self.update(|operation| operation.files = files);
    }

    fn set_file(&self, name: &str, state: FileState, error: Option<String>) {
        self.update(|operation| {
            if let Some(file) = operation.files.iter_mut().find(|f| f.cloud_name == name) {
                file.state = state;
                file.error = error;
            }
        });
    }

    fn finish(&self, state: OperationState) {
        self.update(|operation| {
            operation.state = state;
            operation.finished_at = Some(now());
            for step in &mut operation.steps {
                if step.state == StepState::Pending {
                    step.state = StepState::Skipped;
                }
            }
        });
        self.shared.lock().cancel.remove(&self.id);
    }
}

struct StepRecorder<'a> {
    recorder: &'a Recorder,
    kind: StepKind,
}

impl StepRecorder<'_> {
    fn update(&self, change: impl FnOnce(&mut Step)) {
        self.recorder.update(|operation| {
            if let Some(step) = operation.steps.iter_mut().find(|s| s.kind == self.kind) {
                change(step);
            }
        });
    }

    fn progress(&self, done: usize, total: usize) {
        self.update(|step| {
            step.done = done as u32;
            step.total = total as u32;
        });
    }

    fn fact(&self, name: &str, value: impl ToString) {
        self.update(|step| step.facts.push((name.to_string(), value.to_string())));
    }

    // 有文件失败，但这一步还是走完了
    fn fail(&self, error: String) {
        self.update(|step| {
            step.error.get_or_insert(error);
        });
    }

    fn take_calls<S: SteamService>(&self, service: Option<&CloudService<S>>) {
        let calls = service.map(CloudService::take_calls).unwrap_or_default();
        if !calls.is_empty() {
            self.update(|step| step.calls.extend(calls));
        }
    }
}

// ---- 备份 ----

fn backup<S: SteamService>(
    recorder: &Recorder,
    service: Option<&CloudService<S>>,
    app_id: u32,
    app_name: &str,
    files: &[(GameFile, Option<RemoteFile>)],
    snapshots: &Snapshots,
) -> Result<OperationState> {
    recorder.set_files(
        files
            .iter()
            .map(|(file, _)| OperationFile {
                cloud_name: file.cloud_name.clone(),
                size: file
                    .cloud
                    .as_ref()
                    .or(file.local.as_ref())
                    .map_or(0, |v| v.size),
                state: FileState::Pending,
                error: None,
            })
            .collect(),
    );
    recorder.step(StepKind::Backup, |step| {
        let mut writer = snapshots.create(app_id, app_name, SnapshotReason::Manual)?;
        let mut saved = 0;
        for (index, (file, remote)) in files.iter().enumerate() {
            step.progress(index, files.len());
            if recorder.is_cancelled() {
                break;
            }
            let time = file
                .cloud
                .as_ref()
                .or(file.local.as_ref())
                .and_then(|v| v.time);
            let result = read_for_backup(service, file, remote.as_ref())
                .and_then(|data| writer.add(&file.cloud_name, &data, time));
            step.take_calls(service);
            match result {
                Ok(()) => {
                    saved += 1;
                    recorder.set_file(&file.cloud_name, FileState::Done, None);
                }
                Err(e) => {
                    let error = format!("{e:#}");
                    step.fail(error.clone());
                    recorder.set_file(&file.cloud_name, FileState::Failed, Some(error));
                }
            }
        }
        step.progress(saved, files.len());
        if saved == 0 {
            if recorder.is_cancelled() {
                return Ok(OperationState::Cancelled);
            }
            bail!("没有一个文件备份成功");
        }
        let snapshot = writer.finish()?;
        recorder.update(|operation| operation.snapshot = Some(snapshot.path));
        Ok(if recorder.is_cancelled() {
            OperationState::Cancelled
        } else if saved == files.len() {
            OperationState::Done
        } else {
            OperationState::Partial
        })
    })
}

// 本地内容和云端一样时直接读本地，不用下载
fn read_for_backup<S: SteamService>(
    service: Option<&CloudService<S>>,
    file: &GameFile,
    remote: Option<&RemoteFile>,
) -> Result<Vec<u8>> {
    if matches!(file.status, FileStatus::Synced | FileStatus::LocalOnly)
        && let Some(path) = &file.local_path
    {
        return std::fs::read(path).with_context(|| format!("无法读取 {}", path.display()));
    }
    match (service, remote) {
        (Some(service), Some(remote)) => service.download(remote),
        _ => bail!("云端的内容和本地不同，需要 Steam 在调试模式下运行才能下载"),
    }
}

// ---- 从云端删除 ----

const DELETE_STEPS: [StepKind; 6] = [
    StepKind::Check,
    StepKind::Backup,
    StepKind::BeginBatch,
    StepKind::Delete,
    StepKind::CompleteBatch,
    StepKind::Verify,
];

fn delete_from_cloud<S: SteamService>(
    recorder: &Recorder,
    service: &CloudService<S>,
    app_id: u32,
    app_name: &str,
    confirmed: &[RemoteFile],
    snapshots: &Snapshots,
) -> Result<OperationState> {
    recorder.set_files(
        confirmed
            .iter()
            .map(|file| OperationFile {
                cloud_name: file.filename.clone(),
                size: u64::from(file.file_size),
                state: FileState::Pending,
                error: None,
            })
            .collect(),
    );

    let current = recorder.step(StepKind::Check, |step| {
        let files = service.files(app_id);
        step.take_calls(Some(service));
        unchanged(files?, confirmed)
    })?;

    let snapshot = recorder.step(StepKind::Backup, |step| {
        back_up_before_delete(
            recorder, step, service, app_id, app_name, &current, snapshots,
        )
    })?;
    let Some(snapshot) = snapshot else {
        return Ok(OperationState::Cancelled);
    };
    recorder.update(|operation| operation.snapshot = Some(snapshot.path));

    let names: Vec<String> = confirmed.iter().map(|file| file.filename.clone()).collect();
    let batch_id = recorder.step(StepKind::BeginBatch, |step| {
        let batch = service.begin_delete_batch(app_id, names.clone());
        step.take_calls(Some(service));
        step.fact("batch_id", batch.as_ref().map_or(0, |id| *id));
        batch
    })?;

    let mut errors: HashMap<String, String> = HashMap::new();
    let mut tried: HashSet<String> = HashSet::new();
    recorder.step(StepKind::Delete, |step| {
        for (index, name) in names.iter().enumerate() {
            step.progress(index, names.len());
            if recorder.is_cancelled() {
                return Ok(());
            }
            let result = service.delete_file(app_id, name, batch_id);
            step.take_calls(Some(service));
            tried.insert(name.clone());
            if let Err(e) = result {
                let error = format!("{e:#}");
                step.fail(error.clone());
                errors.insert(name.clone(), error);
            }
        }
        step.progress(names.len(), names.len());
        Ok(())
    })?;

    // 不管前面有没有失败，批次都要结束；这一步失败也还要核对结果
    let complete = errors.is_empty() && tried.len() == names.len();
    let _ = recorder.step(StepKind::CompleteBatch, |step| {
        let result = service.complete_batch(app_id, batch_id, complete);
        step.take_calls(Some(service));
        result
    });

    // 以云端的实际内容为准：没等到回应的删除可能已经生效，答应了的也可能没删
    let remaining: HashSet<String> = recorder.step(StepKind::Verify, |step| {
        let files = service.files(app_id);
        step.take_calls(Some(service));
        let files = files.context("删除请求已发出，但没能确认结果")?;
        step.fact("files_left", files.len());
        Ok(files.into_iter().map(|file| file.filename).collect())
    })?;
    let mut deleted = 0;
    for name in &names {
        if !remaining.contains(name) {
            deleted += 1;
            recorder.set_file(name, FileState::Done, None);
        } else if tried.contains(name) {
            let error = errors
                .remove(name)
                .unwrap_or_else(|| "Steam 接受了请求，但文件仍在云端".to_string());
            recorder.set_file(name, FileState::Failed, Some(error));
        }
    }
    Ok(match deleted {
        _ if deleted == names.len() => OperationState::Done,
        _ if recorder.is_cancelled() => OperationState::Cancelled,
        0 => OperationState::Failed,
        _ => OperationState::Partial,
    })
}

// 云端现在的文件和用户确认的一样时才继续，返回带新下载地址的版本
fn unchanged(current: Vec<RemoteFile>, confirmed: &[RemoteFile]) -> Result<Vec<RemoteFile>> {
    let mut current: HashMap<String, RemoteFile> = current
        .into_iter()
        .map(|file| (file.filename.clone(), file))
        .collect();
    confirmed
        .iter()
        .map(|file| {
            current
                .remove(&file.filename)
                .filter(|now| now.file_sha == file.file_sha && now.timestamp == file.timestamp)
                .ok_or_else(|| anyhow!("云端文件在确认之后变了: {}", file.filename))
        })
        .collect()
}

// 任何一个文件没备份成功都不继续；用户取消时返回 None
fn back_up_before_delete<S: SteamService>(
    recorder: &Recorder,
    step: &StepRecorder,
    service: &CloudService<S>,
    app_id: u32,
    app_name: &str,
    files: &[RemoteFile],
    snapshots: &Snapshots,
) -> Result<Option<Snapshot>> {
    let mut writer = snapshots.create(app_id, app_name, SnapshotReason::BeforeDelete)?;
    for (index, file) in files.iter().enumerate() {
        step.progress(index, files.len());
        if recorder.is_cancelled() {
            return Ok(None);
        }
        let time = i64::try_from(file.timestamp).ok();
        let result = service
            .download(file)
            .and_then(|data| writer.add(&file.filename, &data, time));
        step.take_calls(Some(service));
        result.with_context(|| format!("没能备份 {}", file.filename))?;
    }
    step.progress(files.len(), files.len());
    if recorder.is_cancelled() {
        return Ok(None);
    }
    writer.finish().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud_service::tests::{FakeSteam, file};
    use crate::cloud_service::{
        BeginBatchRequest, CompleteBatchRequest, DeleteRequest, RESULT_FAIL,
    };
    use std::cell::RefCell;

    struct Run {
        operation: Operation,
        steam: CloudService<FakeSteam>,
        snapshots: Snapshots,
        _folder: tempfile::TempDir,
    }

    impl Run {
        fn state_of(&self, name: &str) -> FileState {
            let files = &self.operation.files;
            files.iter().find(|f| f.cloud_name == name).unwrap().state
        }

        fn step(&self, kind: StepKind) -> &Step {
            let steps = &self.operation.steps;
            steps.iter().find(|step| step.kind == kind).unwrap()
        }
    }

    fn delete(steam: FakeSteam, confirmed: &[RemoteFile], cancelled: bool) -> Run {
        let folder = tempfile::tempdir().unwrap();
        let snapshots = Snapshots::new(folder.path().join("backups"));
        let operations = Operations::open(folder.path().join("operations"));
        let operation = Operation {
            id: 1,
            kind: OperationKind::CloudDelete,
            app_id: 7,
            app_name: "Steam".to_string(),
            state: OperationState::Running,
            finished_at: None,
            steps: DELETE_STEPS.map(Step::pending).to_vec(),
            files: Vec::new(),
            snapshot: None,
        };
        operations.shared.lock().operations.push(operation);
        let recorder = Recorder {
            shared: operations.shared.clone(),
            id: 1,
            cancelled: Arc::new(AtomicBool::new(cancelled)),
        };
        let steam = CloudService::over(steam);
        let state = delete_from_cloud(&recorder, &steam, 7, "Steam", confirmed, &snapshots)
            .unwrap_or(OperationState::Failed);
        recorder.finish(state);
        let (_, operations) = operations.wait_for_change(None, Duration::ZERO);
        Run {
            operation: operations[0].clone(),
            steam,
            snapshots,
            _folder: folder,
        }
    }

    fn cloud(files: Vec<&'static str>) -> FakeSteam {
        FakeSteam {
            files: RefCell::new(files),
            ..Default::default()
        }
    }

    #[test]
    fn only_the_confirmed_files_are_deleted_after_a_backup() {
        let run = delete(cloud(vec!["a", "b", "c"]), &[file("b")], false);

        assert_eq!(run.operation.state, OperationState::Done);
        assert_eq!(run.state_of("b"), FileState::Done);
        let steam = run.steam.steam();
        let batches: Vec<BeginBatchRequest> = steam.requests("Cloud.BeginAppUploadBatch#1");
        assert_eq!(batches[0].files_to_delete, ["b"]);
        let deletes: Vec<DeleteRequest> = steam.requests("Cloud.ClientDeleteFile#1");
        assert_eq!(deletes.len(), 1);
        assert_eq!(deletes[0].upload_batch_id, 42);
        assert_eq!(run.snapshots.list(7)[0].manifest.files[0].cloud_name, "b");
    }

    #[test]
    fn nothing_is_deleted_when_a_file_cannot_be_backed_up() {
        let steam = FakeSteam {
            unreadable: vec!["b"],
            ..cloud(vec!["a", "b"])
        };

        let run = delete(steam, &[file("a"), file("b")], false);

        assert_eq!(run.operation.state, OperationState::Failed);
        assert_eq!(run.step(StepKind::Backup).state, StepState::Failed);
        assert_eq!(run.step(StepKind::Delete).state, StepState::Skipped);
        assert!(run.steam.steam().calls.borrow().is_empty());
    }

    #[test]
    fn nothing_is_deleted_when_the_cloud_changed_after_confirmation() {
        let mut changed = file("b");
        changed.file_sha = file("a").file_sha;

        let run = delete(cloud(vec!["a", "b"]), &[file("a"), changed], false);

        assert_eq!(run.operation.state, OperationState::Failed);
        assert!(run.steam.steam().calls.borrow().is_empty());
    }

    #[test]
    fn the_batch_is_closed_as_failed_when_a_delete_is_refused() {
        let steam = FakeSteam {
            refused: vec!["a"],
            ..cloud(vec!["a", "b"])
        };

        let run = delete(steam, &[file("a"), file("b")], false);

        assert_eq!(run.operation.state, OperationState::Partial);
        assert_eq!(run.state_of("a"), FileState::Failed);
        assert_eq!(run.state_of("b"), FileState::Done);
        let closed: Vec<CompleteBatchRequest> = run
            .steam
            .steam()
            .requests("Cloud.CompleteAppUploadBatchBlocking#1");
        assert_eq!(closed[0].batch_eresult, RESULT_FAIL);
    }

    #[test]
    fn a_file_still_in_the_cloud_afterwards_is_not_called_deleted() {
        let steam = FakeSteam {
            stuck: vec!["a"],
            ..cloud(vec!["a"])
        };
        let run = delete(steam, &[file("a")], false);
        assert_eq!(run.operation.state, OperationState::Failed);
        assert_eq!(run.state_of("a"), FileState::Failed);
    }

    #[test]
    fn a_file_deleted_without_a_reply_is_reported_as_deleted() {
        let steam = FakeSteam {
            silent: vec!["a"],
            ..cloud(vec!["a"])
        };
        let run = delete(steam, &[file("a")], false);
        assert_eq!(run.operation.state, OperationState::Done);
    }

    #[test]
    fn cancelling_before_the_first_delete_changes_nothing() {
        let run = delete(cloud(vec!["a"]), &[file("a")], true);
        assert_eq!(run.operation.state, OperationState::Cancelled);
        assert!(run.steam.steam().calls.borrow().is_empty());
    }

    #[test]
    fn every_call_to_steam_is_recorded() {
        let run = delete(cloud(vec!["a"]), &[file("a")], false);
        let calls = &run.step(StepKind::Delete).calls;
        assert_eq!(calls[0].method, "Cloud.ClientDeleteFile#1");
        assert_eq!(
            run.step(StepKind::BeginBatch).facts,
            [("batch_id".to_string(), "42".to_string())]
        );
    }

    #[test]
    fn an_operation_cut_off_by_an_exit_is_read_back_as_interrupted() {
        let folder = tempfile::tempdir().unwrap();
        let operations = Operations::open(folder.path().to_path_buf());
        let (started, wait) = std::sync::mpsc::channel();
        operations.start(
            OperationKind::Backup,
            7,
            "Steam",
            &[StepKind::Check, StepKind::Backup],
            move |recorder| {
                recorder.step(StepKind::Check, |_| {
                    started.send(()).unwrap();
                    std::thread::park();
                    Ok(OperationState::Done)
                })
            },
        );
        wait.recv().unwrap();

        let reopened = Operations::open(folder.path().to_path_buf());

        let (_, history) = reopened.wait_for_change(None, Duration::ZERO);
        assert_eq!(history[0].state, OperationState::Interrupted);
        assert_eq!(history[0].steps[0].state, StepState::Failed);
        assert_eq!(history[0].steps[1].state, StepState::Skipped);
    }
}
