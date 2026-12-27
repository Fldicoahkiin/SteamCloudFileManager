//! 用户发起的操作：在后台执行，逐步记录过程，界面订阅，历史存盘。

mod change;
mod collect;
mod remote;

use crate::cloud_service::{Call, CloudService, SteamClientConnection, SteamService};
use crate::game_files;
use crate::language::say;
use crate::snapshot::Snapshots;
use crate::vdf_parser::VdfParser;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

// 启动时最多读回这么多条历史
const HISTORY: usize = 200;
const SAVE_PROGRESS_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Backup,
    /// 备份账号里的全部应用。
    AccountBackup,
    /// 把云端的文件存到用户选的文件夹。
    Export,
    CloudDelete,
    /// 只在这台电脑上的文件移到回收站。
    LocalDelete,
    /// 移出云端：云端不再保存，本地留着。
    Forget,
    Restore,
    /// 本地 → 云端。
    Upload,
    /// 云端 → 本地。
    Download,
    /// 把备份复制到 rclone 远端。
    SendBackups,
    /// 从 rclone 远端取回备份。
    FetchBackups,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// 确认文件和用户看到的一样。
    Check,
    Backup,
    /// 写到用户选的文件夹。
    Save,
    BeginBatch,
    Upload,
    Delete,
    CompleteBatch,
    /// 重新列出云端文件，核对结果。
    Verify,
    WriteLocal,
    /// 把本地文件移到回收站。
    TrashLocal,
    /// 和 rclone 远端之间复制。
    Transfer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    /// 不需要做，或前面的步骤没成功，或用户取消了。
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
    Running,
    Done,
    Failed,
}

/// 备份里的内容是从哪里来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// 从这台电脑读的，没有下载。
    Local,
    Downloaded,
    /// 以前的备份里已经有同样的内容，没有再下载。
    Kept,
    /// 下载是完整的，但和 Steam 记录的 SHA-1 不一致。
    Misrecorded,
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
    /// 云服务里的名字；账号备份里是应用编号。
    pub cloud_name: String,
    pub size: u64,
    pub state: FileState,
    pub error: Option<String>,
    /// 已经收到或发出的字节数。
    #[serde(default)]
    pub received: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// 云端和这台电脑上的内容不同，两份都存了。
    #[serde(default)]
    pub both_sides: bool,
    /// 账号备份里，这个应用的每个文件。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<OperationFile>,
}

impl OperationFile {
    fn pending(name: &str, size: u64) -> Self {
        Self {
            cloud_name: name.to_string(),
            size,
            state: FileState::Pending,
            error: None,
            received: 0,
            origin: None,
            both_sides: false,
            parts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub id: u32,
    pub name: String,
}

/// 要做的事，可以原样再做一次。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Task {
    /// `files` 为空时备份全部。`automatic` 的备份和上一个完全一样时不留。
    Backup {
        files: Vec<String>,
        automatic: bool,
    },
    /// `automatic` 时，和上一个备份一样的应用不留新的，也不下载。
    AccountBackup {
        apps: Vec<App>,
        #[serde(default)]
        automatic: bool,
    },
    /// `files` 为空时导出全部。
    Export {
        files: Vec<String>,
        folder: PathBuf,
    },
    Change {
        changes: Vec<Change>,
    },
    /// `remote` 是 rclone 的写法，例如 `nas:steam-saves`。
    CopyBackups {
        remote: String,
        fetch: bool,
    },
}

/// 实验功能关着时，要改动云端的操作得到的说明。
pub fn experiment_is_off() -> String {
    say!(
        "直接改动 Steam 云端是实验功能，请先在设置里打开",
        "Changing Steam Cloud directly is an experiment; turn it on in the settings first"
    )
}

impl Task {
    /// 和 rclone 远端之间复制备份。带参数的写法里可能有密码，不接受，免得存进操作记录。
    pub fn copy_backups(remote: &str, fetch: bool) -> Result<Self> {
        ensure!(
            remote::is_named_destination(remote),
            say!(
                "请填 rclone 里配置好的远端名字，例如 nas:steam-saves；不接受带参数的写法，里面可能有密码",
                "Use the name of a remote set up in rclone, such as nas:steam-saves; connection strings are not taken because they can hold a password"
            )
        );
        Ok(Self::CopyBackups {
            remote: remote.to_string(),
            fetch,
        })
    }
}

/// 一个文件要改成什么样；`None` 是不动那一侧。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub cloud_name: String,
    /// 用户确认时云端内容的 SHA-1；`None` 是云端没有这个文件。
    pub cloud_seen: Option<String>,
    /// 用户确认时的本地文件；`None` 是本地没有。
    pub local_seen: Option<LocalSeen>,
    pub cloud: Option<CloudChange>,
    pub local: Option<LocalChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalSeen {
    pub size: u64,
    /// Unix 秒。
    pub time: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudChange {
    Upload(Source),
    Delete,
    Forget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalChange {
    Write(Source),
    /// 写入云端现在的内容。
    WriteCloud,
    Trash,
}

/// 磁盘上的一份内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub path: PathBuf,
    /// 用户确认时的内容；读出来不一样就不用。
    pub sha1: String,
    /// 写入后记的修改时间，Unix 秒；`None` 用当时的时间。
    pub time: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    /// 开始时间，Unix 毫秒；同时用作编号。
    pub id: i64,
    pub kind: OperationKind,
    /// 账号备份没有对应的应用，为 0。
    pub app_id: u32,
    pub app_name: String,
    pub state: OperationState,
    pub finished_at: Option<i64>,
    pub steps: Vec<Step>,
    pub files: Vec<OperationFile>,
    /// 这个操作产生的备份或导出的文件夹。
    pub output: Option<PathBuf>,
    pub task: Task,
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
        self.watch(after, timeout, <[_]>::to_vec)
    }

    /// 同 [`Operations::wait_for_change`]，只取 `view` 要的部分，不用复制全部记录。
    pub fn watch<T>(
        &self,
        after: Option<u64>,
        timeout: Duration,
        view: impl FnOnce(&[Operation]) -> T,
    ) -> (u64, T) {
        let board = self.shared.lock();
        let (board, _) = self
            .shared
            .changed
            .wait_timeout_while(board, timeout, |board| Some(board.revision) == after)
            .unwrap_or_else(PoisonError::into_inner);
        (board.revision, view(&board.operations))
    }

    /// 请求停下。正在执行的那次调用会先完成。
    pub fn cancel(&self, id: i64) {
        if let Some(flag) = self.shared.lock().cancel.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// 开始一个操作，返回它的编号。
    pub fn start(&self, kind: OperationKind, app: App, task: Task, snapshots: Snapshots) -> i64 {
        let steps = steps(&task);
        self.run(kind, app.clone(), task.clone(), &steps, move |recorder| {
            let steam = VdfParser::new()?;
            let service = CloudService::connect();
            let place = |app_id, name: &str| game_files::local_path(&steam, app_id, name);
            let files = |app_id, live: Option<&[_]>| game_files::load(&steam, app_id, live);
            Runner {
                recorder,
                service: service.as_ref().map_err(|e| format!("{e:#}")),
                place: &place,
                is_save: &|app_id, name| game_files::is_save(&steam, app_id, name),
                files: &files,
                snapshots: &snapshots,
                app: &app,
                kind,
            }
            .perform(&task)
        })
    }

    /// 一个操作会不会改动云端；找不到时为 false。
    pub fn changes_cloud(&self, id: i64) -> bool {
        let board = self.shared.lock();
        let operation = board.operations.iter().find(|operation| operation.id == id);
        operation.is_some_and(|operation| match &operation.task {
            Task::Change { changes } => changes.iter().any(|change| change.cloud.is_some()),
            _ => false,
        })
    }

    /// 再做一次没有成功的文件。
    pub fn retry(&self, id: i64, snapshots: Snapshots) -> Result<i64> {
        let missing = || anyhow::anyhow!(say!("找不到这个操作", "This operation was not found"));
        let operations = self.shared.lock().operations.clone();
        let operation = operations
            .into_iter()
            .find(|operation| operation.id == id)
            .ok_or_else(missing)?;
        ensure!(
            operation.state != OperationState::Running,
            say!("这个操作还没有结束", "This operation is still running")
        );
        let app = App {
            id: operation.app_id,
            name: operation.app_name.clone(),
        };
        let task = operation.unfinished();
        Ok(self.start(operation.kind, app, task, snapshots))
    }

    fn run(
        &self,
        kind: OperationKind,
        app: App,
        task: Task,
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
                    app_id: app.id,
                    app_name: app.name,
                    state: OperationState::Running,
                    finished_at: None,
                    steps: steps.iter().map(|kind| Step::pending(*kind)).collect(),
                    files: Vec::new(),
                    output: None,
                    task,
                },
            );
            board.cancel.insert(id, cancelled.clone());
            id
        };
        let recorder = Recorder {
            shared: self.shared.clone(),
            id,
            cancelled,
            saved_at: Mutex::new(None),
        };
        recorder.update(|_| {});
        std::thread::spawn(move || {
            let state = run(&recorder).unwrap_or_else(|e| {
                recorder.fail_first_step(&e);
                OperationState::Failed
            });
            recorder.finish(state);
        });
        id
    }
}

// 每种任务会经过哪些步骤
fn steps(task: &Task) -> Vec<StepKind> {
    match task {
        Task::Backup { .. } | Task::AccountBackup { .. } => {
            vec![StepKind::Check, StepKind::Backup]
        }
        Task::Export { .. } => vec![StepKind::Check, StepKind::Save],
        Task::CopyBackups { .. } => vec![StepKind::Check, StepKind::Transfer],
        Task::Change { changes } => change::steps(changes),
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
    // 同样的任务，去掉已经成功的文件
    fn unfinished(&self) -> Task {
        let done = |name: &str| {
            self.files
                .iter()
                .any(|file| file.cloud_name == name && file.state == FileState::Done)
        };
        // 空列表表示全部，所以全部成功时原样返回
        let names = |files: &[String]| {
            let failed: Vec<String> = self
                .files
                .iter()
                .filter(|file| file.state != FileState::Done)
                .map(|file| file.cloud_name.clone())
                .collect();
            if failed.is_empty() {
                files.to_vec()
            } else {
                failed
            }
        };
        match self.task.clone() {
            // 备份要完整；已经存过的内容不会再下载
            task @ (Task::Backup { .. } | Task::CopyBackups { .. }) => task,
            Task::Export { files, folder } => Task::Export {
                files: names(&files),
                folder,
            },
            Task::AccountBackup {
                mut apps,
                automatic,
            } => {
                apps.retain(|app| !done(&app.id.to_string()));
                Task::AccountBackup { apps, automatic }
            }
            Task::Change { mut changes } => {
                changes.retain(|change| !done(&change.cloud_name));
                Task::Change { changes }
            }
        }
    }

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
    saved_at: Mutex<Option<Instant>>,
}

impl Recorder {
    fn update(&self, change: impl FnOnce(&mut Operation)) {
        self.record(change, true);
    }

    // 进度变得很快，界面马上能看到，存盘最多每秒一次
    fn show(&self, change: impl FnOnce(&mut Operation)) {
        let is_due = |saved: Instant| saved.elapsed() >= SAVE_PROGRESS_EVERY;
        let is_due = self.saved_at().is_none_or(is_due);
        self.record(change, is_due);
    }

    fn saved_at(&self) -> MutexGuard<'_, Option<Instant>> {
        self.saved_at.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, change: impl FnOnce(&mut Operation), save: bool) {
        let mut board = self.shared.lock();
        board.revision += 1;
        if let Some(operation) = board.operations.iter_mut().find(|o| o.id == self.id) {
            change(operation);
            if save {
                *self.saved_at() = Some(Instant::now());
                if let Err(e) = self.shared.save(operation) {
                    tracing::warn!("无法保存操作记录: {e:#}");
                }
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

    // 还没进入任何步骤就失败时，把原因记在第一步
    fn fail_first_step(&self, error: &anyhow::Error) {
        self.update(|operation| {
            let recorded = operation.steps.iter().any(|step| step.error.is_some());
            if let Some(step) = operation.steps.first_mut().filter(|_| !recorded) {
                step.state = StepState::Failed;
                step.error = Some(format!("{error:#}"));
            }
        });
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

    // `app` 是账号备份里文件所属的应用
    fn show_file(&self, app: Option<&str>, name: &str, change: impl FnOnce(&mut OperationFile)) {
        self.show(|operation| {
            let named = |files: &mut Vec<OperationFile>, name: &str| {
                files.iter().position(|file| file.cloud_name == name)
            };
            let Some(app) = app else {
                if let Some(index) = named(&mut operation.files, name) {
                    change(&mut operation.files[index]);
                }
                return;
            };
            if let Some(index) = named(&mut operation.files, app) {
                let app = &mut operation.files[index];
                if let Some(index) = named(&mut app.parts, name) {
                    change(&mut app.parts[index]);
                }
                app.received = app.parts.iter().map(|part| part.received).sum();
            }
        });
    }

    fn finish(&self, state: OperationState) {
        self.update(|operation| {
            operation.state = state;
            operation.finished_at = Some(now());
            // 传到一半，或没能确认结果的文件
            for file in &mut operation.files {
                if file.state == FileState::Running {
                    file.state = FileState::Failed;
                }
            }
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

    fn show(&self, change: impl FnOnce(&mut Step)) {
        self.recorder.show(|operation| {
            if let Some(step) = operation.steps.iter_mut().find(|s| s.kind == self.kind) {
                change(step);
            }
        });
    }

    fn progress(&self, done: usize, total: usize) {
        self.show(|step| {
            step.done = done as u32;
            step.total = total as u32;
        });
    }

    fn advance(&self) {
        self.show(|step| step.done += 1);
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
            self.show(|step| step.calls.extend(calls));
        }
    }
}

// ---- 执行 ----

type Place<'a> = &'a (dyn Fn(u32, &str) -> Option<PathBuf> + Sync);
type IsSave<'a> = &'a (dyn Fn(u32, &str) -> bool + Sync);
type Files<'a> = &'a (
        dyn Fn(
    u32,
    Option<&[crate::cloud_service::RemoteFile]>,
) -> Result<Vec<game_files::GameFile>>
            + Sync
    );

// 一个操作执行时要用到的东西
struct Runner<'a, S = SteamClientConnection> {
    recorder: &'a Recorder,
    /// 连不上时是原因；只动本地的操作不需要它。
    service: Result<&'a CloudService<S>, String>,
    /// 云文件在这台电脑上的位置。
    place: Place<'a>,
    /// 这个名字是不是这个应用的存档。
    is_save: IsSave<'a>,
    /// 一个应用的全部文件，两侧合在一起。
    files: Files<'a>,
    snapshots: &'a Snapshots,
    app: &'a App,
    kind: OperationKind,
}

impl<S: SteamService> Runner<'_, S> {
    fn perform(&self, task: &Task) -> Result<OperationState> {
        match task {
            Task::Backup { files, automatic } => self.back_up(files, *automatic),
            Task::AccountBackup { apps, automatic } => self.back_up_account(apps, *automatic),
            Task::Export { files, folder } => self.export(files, folder),
            Task::Change { changes } => self.change(changes),
            Task::CopyBackups { remote, fetch } => self.copy_backups(remote, *fetch),
        }
    }

    fn service(&self) -> Result<&CloudService<S>> {
        self.service
            .as_ref()
            .copied()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn take_calls(&self, step: &StepRecorder) {
        step.take_calls(self.service.as_ref().ok().copied());
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    use anyhow::Context;
    let shown = path.display();
    std::fs::read(path).with_context(|| say!("无法读取 {shown}", "Cannot read {shown}"))
}

#[cfg(test)]
mod tests;
