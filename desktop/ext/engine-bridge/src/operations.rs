use crate::off_ui;
use nsh_core::prelude::*;
use std::sync::OnceLock;
use std::time::Duration;
use steam_cloud_engine::{
    backup,
    cloud_service::RemoteFile,
    config,
    operations::{self as engine},
    snapshot::Snapshots,
};

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum OperationKind {
    Backup,
    CloudDelete,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum OperationState {
    Running,
    Done,
    /// Some of the files succeeded.
    Partial,
    Failed,
    Cancelled,
    /// The app quit before the operation ended.
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum StepKind {
    Check,
    Backup,
    BeginBatch,
    Delete,
    CompleteBatch,
    Verify,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum FileState {
    Pending,
    Done,
    Failed,
}

/// One request to Steam.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Call {
    /// Such as `Cloud.ClientDeleteFile#1`.
    pub method: String,
    /// Unix time in milliseconds.
    pub started_at: f64,
    pub elapsed_ms: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Fact {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Step {
    pub kind: StepKind,
    pub state: StepState,
    /// Unix time in milliseconds.
    pub started_at: Option<f64>,
    pub finished_at: Option<f64>,
    pub done: u32,
    pub total: u32,
    pub calls: Vec<Call>,
    pub facts: Vec<Fact>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OperationFile {
    pub cloud_name: String,
    /// In bytes.
    pub size: f64,
    pub state: FileState,
    pub error: Option<String>,
}

/// Something the user asked for, running or finished.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Operation {
    /// Also when it started: Unix time in milliseconds.
    pub id: f64,
    pub kind: OperationKind,
    pub app_id: u32,
    pub app_name: String,
    pub state: OperationState,
    pub finished_at: Option<f64>,
    pub steps: Vec<Step>,
    pub files: Vec<OperationFile>,
    /// The folder of the backup it made.
    pub snapshot: Option<String>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OperationList {
    pub revision: f64,
    /// The latest first.
    pub operations: Vec<Operation>,
}

/// A cloud file as the user saw it when they confirmed.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ConfirmedFile {
    pub cloud_name: String,
    pub sha1: String,
    /// Unix time in milliseconds.
    pub time: f64,
    /// In bytes.
    pub size: f64,
}

/// Backs up and deletes files in the background and keeps the record of how it went.
#[module]
pub struct Operations;

#[module]
impl Operations {
    /// Resolves when anything changed after `revision`, or after half a minute; at once without a `revision`.
    pub async fn watch(revision: Option<f64>) -> Result<OperationList, String> {
        off_ui(move || {
            let (revision, operations) =
                operations()?.wait_for_change(revision.map(|n| n as u64), Duration::from_secs(30));
            Ok(OperationList {
                revision: revision as f64,
                operations: operations.into_iter().map(Operation::from).collect(),
            })
        })
        .await
    }

    /// Backs up the named files of a game, all of them when `names` is empty. Resolves to the operation's id.
    pub async fn backup(app_id: u32, app_name: String, names: Vec<String>) -> Result<f64, String> {
        off_ui(move || {
            Ok(operations()?.start_backup(app_id, &app_name, names, snapshots()?) as f64)
        })
        .await
    }

    /// Backs up the files, then deletes them from Steam Cloud. Resolves to the operation's id.
    pub async fn delete_from_cloud(
        app_id: u32,
        app_name: String,
        files: Vec<ConfirmedFile>,
    ) -> Result<f64, String> {
        off_ui(move || {
            anyhow::ensure!(
                config::get_config().steam.cloud_delete_enabled,
                "从云端删除是实验功能，请先在设置里打开"
            );
            let files = files
                .into_iter()
                .map(|file| RemoteFile {
                    filename: file.cloud_name,
                    timestamp: (file.time / 1000.0) as u64,
                    file_size: file.size as u32,
                    file_sha: file.sha1,
                    url: String::new(),
                })
                .collect();
            Ok(operations()?.start_cloud_delete(app_id, &app_name, files, snapshots()?) as f64)
        })
        .await
    }

    /// Stops an operation after the request it is waiting for.
    pub async fn cancel(id: f64) -> Result<(), String> {
        off_ui(move || {
            operations()?.cancel(id as i64);
            Ok(())
        })
        .await
    }
}

fn operations() -> anyhow::Result<&'static engine::Operations> {
    static OPERATIONS: OnceLock<engine::Operations> = OnceLock::new();
    if let Some(operations) = OPERATIONS.get() {
        return Ok(operations);
    }
    let folder = config::get_config_dir()?.join("operations");
    Ok(OPERATIONS.get_or_init(|| engine::Operations::open(folder)))
}

fn snapshots() -> anyhow::Result<Snapshots> {
    Ok(Snapshots::new(backup::get_backup_root_dir()?))
}

impl From<engine::Operation> for Operation {
    fn from(operation: engine::Operation) -> Self {
        Self {
            id: operation.id as f64,
            kind: match operation.kind {
                engine::OperationKind::Backup => OperationKind::Backup,
                engine::OperationKind::CloudDelete => OperationKind::CloudDelete,
            },
            app_id: operation.app_id,
            app_name: operation.app_name,
            state: match operation.state {
                engine::OperationState::Running => OperationState::Running,
                engine::OperationState::Done => OperationState::Done,
                engine::OperationState::Partial => OperationState::Partial,
                engine::OperationState::Failed => OperationState::Failed,
                engine::OperationState::Cancelled => OperationState::Cancelled,
                engine::OperationState::Interrupted => OperationState::Interrupted,
            },
            finished_at: operation.finished_at.map(|time| time as f64),
            steps: operation.steps.into_iter().map(Step::from).collect(),
            files: operation
                .files
                .into_iter()
                .map(|file| OperationFile {
                    cloud_name: file.cloud_name,
                    size: file.size as f64,
                    state: match file.state {
                        engine::FileState::Pending => FileState::Pending,
                        engine::FileState::Done => FileState::Done,
                        engine::FileState::Failed => FileState::Failed,
                    },
                    error: file.error,
                })
                .collect(),
            snapshot: operation.snapshot.map(|path| path.display().to_string()),
        }
    }
}

impl From<engine::Step> for Step {
    fn from(step: engine::Step) -> Self {
        Self {
            kind: match step.kind {
                engine::StepKind::Check => StepKind::Check,
                engine::StepKind::Backup => StepKind::Backup,
                engine::StepKind::BeginBatch => StepKind::BeginBatch,
                engine::StepKind::Delete => StepKind::Delete,
                engine::StepKind::CompleteBatch => StepKind::CompleteBatch,
                engine::StepKind::Verify => StepKind::Verify,
            },
            state: match step.state {
                engine::StepState::Pending => StepState::Pending,
                engine::StepState::Running => StepState::Running,
                engine::StepState::Done => StepState::Done,
                engine::StepState::Failed => StepState::Failed,
                engine::StepState::Skipped => StepState::Skipped,
            },
            started_at: step.started_at.map(|time| time as f64),
            finished_at: step.finished_at.map(|time| time as f64),
            done: step.done,
            total: step.total,
            calls: step
                .calls
                .into_iter()
                .map(|call| Call {
                    method: call.method,
                    started_at: call.started_at as f64,
                    elapsed_ms: call.elapsed_ms,
                    error: call.error,
                })
                .collect(),
            facts: step
                .facts
                .into_iter()
                .map(|(name, value)| Fact { name, value })
                .collect(),
            error: step.error,
        }
    }
}
