use crate::off_ui;
use anyhow::Context;
use nsh_core::prelude::*;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use steam_cloud_engine::{
    auto_backup, backup, config,
    operations::{self as engine, App, CloudChange, LocalChange, LocalSeen, Source, Task},
    snapshot::Snapshots,
};

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum OperationKind {
    Backup,
    AccountBackup,
    Export,
    CloudDelete,
    /// Moves files that are only on this computer to its trash.
    LocalDelete,
    Forget,
    Restore,
    Upload,
    Download,
    SendBackups,
    FetchBackups,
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
    Save,
    BeginBatch,
    Upload,
    Delete,
    CompleteBatch,
    Verify,
    WriteLocal,
    TrashLocal,
    Transfer,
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
    Running,
    Done,
    Failed,
}

/// Where the content in a backup came from.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum Origin {
    /// Read from this computer, without a download.
    Local,
    Downloaded,
    /// An earlier backup already held the same content.
    Kept,
    /// Downloaded completely, but not what the SHA-1 in Steam's record says.
    Misrecorded,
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
    /// How many requests it sent; `Operations.calls` has them.
    pub calls: u32,
    pub facts: Vec<Fact>,
    pub error: Option<String>,
}

/// A file of an operation; in a backup of every game, one of the games.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OperationFile {
    /// The App ID for a game.
    pub cloud_name: String,
    /// The game's name; `null` for a file.
    pub app_name: Option<String>,
    /// In bytes.
    pub size: f64,
    /// How much of it is here so far, in bytes.
    pub received: f64,
    pub state: FileState,
    pub error: Option<String>,
    /// In a backup, once the file is in it.
    pub origin: Option<Origin>,
    /// The two sides differ and the backup holds both.
    pub both_sides: bool,
    /// How many files the game has; `Operations.parts` has them.
    pub parts: u32,
    /// How many of them ended, well or not.
    pub parts_ended: u32,
    /// The one being worked on.
    pub current_part: Option<String>,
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
    /// The folder of the backup or the copies it made.
    pub output: Option<String>,
    /// The app started it by itself.
    pub automatic: bool,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OperationList {
    pub revision: f64,
    /// The latest first.
    pub operations: Vec<Operation>,
}

/// What to do with the cloud's copy of a file.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum CloudPlan {
    /// Upload the file at `source`.
    Upload,
    Delete,
    /// Stop keeping it in the cloud and leave this computer's copy alone.
    Forget,
}

/// What to do with this computer's copy of a file.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum LocalPlan {
    /// Write the content of `source`.
    Write,
    /// Write what the cloud holds.
    WriteCloud,
    Trash,
}

/// A version of a local file.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SeenFile {
    /// In bytes.
    pub size: f64,
    /// Unix time in milliseconds.
    pub time: Option<f64>,
}

/// How one file should change, with both sides as the user saw them when they confirmed.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct PlannedChange {
    pub cloud_name: String,
    /// The SHA-1 of the cloud's copy; `null` when the cloud has none.
    pub cloud_seen: Option<String>,
    /// `null` when this computer has none.
    pub local_seen: Option<SeenFile>,
    /// `null` leaves the cloud alone.
    pub cloud: Option<CloudPlan>,
    /// `null` leaves this computer alone.
    pub local: Option<LocalPlan>,
    /// Where the new content is.
    pub source: Option<String>,
    /// What the content must be, for a file of a backup; its present content is taken without it.
    pub source_sha1: Option<String>,
    /// The modification time to record, Unix time in milliseconds; the current time without it.
    pub source_time: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct AppName {
    pub app_id: u32,
    pub name: String,
}

/// Backs up and changes files in the background and keeps the record of how it went.
#[module]
pub struct Operations;

#[module]
impl Operations {
    /// Resolves when anything changed after `revision`, or after half a minute; at once without a `revision`.
    pub async fn watch(revision: Option<f64>) -> Result<OperationList, String> {
        off_ui(move || {
            let all = operations()?;
            if let Some(revision) = revision {
                all.watch(Some(revision as u64), Duration::from_secs(30), |_| ());
                // Progress comes in bursts, and the window needs no more than a few updates a second.
                std::thread::sleep(BURST);
            }
            let (revision, operations) = all.watch(None, Duration::ZERO, |operations| {
                operations.iter().map(Operation::from).collect()
            });
            Ok(OperationList {
                revision: revision as f64,
                operations,
            })
        })
        .await
    }

    /// The files of a game in a backup of every game; none when either is not known.
    pub async fn parts(id: f64, cloud_name: String) -> Result<Vec<OperationFile>, String> {
        off_ui(move || {
            look_at(id, |operation| {
                let game = operation
                    .files
                    .iter()
                    .find(|file| file.cloud_name == cloud_name);
                let parts = game.map(|game| game.parts.as_slice()).unwrap_or_default();
                parts
                    .iter()
                    .map(|part| OperationFile::of(part, None))
                    .collect()
            })
        })
        .await
    }

    /// The requests a step sent, in order.
    pub async fn calls(id: f64, kind: StepKind) -> Result<Vec<Call>, String> {
        off_ui(move || {
            look_at(id, |operation| {
                let step = operation
                    .steps
                    .iter()
                    .find(|step| StepKind::from(step.kind) == kind);
                let calls = step.map(|step| step.calls.as_slice()).unwrap_or_default();
                calls.iter().map(Call::from).collect()
            })
        })
        .await
    }

    /// Backs up the named files of a game, all of them when `names` is empty. Resolves to the operation's id.
    pub async fn backup(app_id: u32, app_name: String, names: Vec<String>) -> Result<f64, String> {
        off_ui(move || {
            start(
                engine::OperationKind::Backup,
                app_id,
                app_name,
                Task::Backup {
                    files: names,
                    automatic: false,
                },
            )
        })
        .await
    }

    /// Backs up every file of the games. Resolves to the operation's id.
    pub async fn backup_account(games: Vec<AppName>) -> Result<f64, String> {
        off_ui(move || {
            let apps = games
                .into_iter()
                .map(|game| App {
                    id: game.app_id,
                    name: game.name,
                })
                .collect();
            start(
                engine::OperationKind::AccountBackup,
                0,
                String::new(),
                Task::AccountBackup {
                    apps,
                    automatic: false,
                },
            )
        })
        .await
    }

    /// Copies the named files of a game into `folder`, all of them when `names` is empty. Resolves to the operation's id.
    pub async fn export(
        app_id: u32,
        app_name: String,
        names: Vec<String>,
        folder: String,
    ) -> Result<f64, String> {
        off_ui(move || {
            start(
                engine::OperationKind::Export,
                app_id,
                app_name,
                Task::Export {
                    files: names,
                    folder: PathBuf::from(folder),
                },
            )
        })
        .await
    }

    /// Copies backups between the backup folder and the rclone destination in the settings; adds what is missing and never replaces or removes. Resolves to the operation's id.
    pub async fn copy_backups(fetch: bool) -> Result<f64, String> {
        off_ui(move || {
            let remote = config::get_config().backup.remote.unwrap_or_default();
            let kind = if fetch {
                engine::OperationKind::FetchBackups
            } else {
                engine::OperationKind::SendBackups
            };
            start(kind, 0, String::new(), Task::copy_backups(&remote, fetch)?)
        })
        .await
    }

    /// Backs up both sides of the files, then changes them as planned. Resolves to the operation's id.
    pub async fn change(
        kind: OperationKind,
        app_id: u32,
        app_name: String,
        changes: Vec<PlannedChange>,
    ) -> Result<f64, String> {
        off_ui(move || {
            allow_cloud_changes(changes.iter().any(|change| change.cloud.is_some()))?;
            let changes = changes
                .into_iter()
                .map(engine::Change::try_from)
                .collect::<anyhow::Result<Vec<_>>>()?;
            start(kind.into(), app_id, app_name, Task::Change { changes })
        })
        .await
    }

    /// Does what is left of a finished operation again. Resolves to the new operation's id.
    pub async fn retry(id: f64) -> Result<f64, String> {
        off_ui(move || {
            let (operations, id) = (operations()?, id as i64);
            allow_cloud_changes(operations.changes_cloud(id))?;
            Ok(operations.retry(id, snapshots()?)? as f64)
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

const BURST: Duration = Duration::from_millis(120);

fn look_at<T: Default>(id: f64, view: impl FnOnce(&engine::Operation) -> T) -> anyhow::Result<T> {
    let (_, seen) = operations()?.watch(None, Duration::ZERO, |operations| {
        operations
            .iter()
            .find(|operation| operation.id == id as i64)
            .map(view)
    });
    Ok(seen.unwrap_or_default())
}

pub(crate) fn operations() -> anyhow::Result<&'static engine::Operations> {
    static OPERATIONS: OnceLock<engine::Operations> = OnceLock::new();
    if let Some(operations) = OPERATIONS.get() {
        return Ok(operations);
    }
    let folder = config::get_config_dir()?.join("operations");
    Ok(OPERATIONS.get_or_init(|| {
        let operations = engine::Operations::open(folder);
        let schedule = operations.clone();
        std::thread::spawn(move || auto_backup::run(&schedule, snapshots));
        operations
    }))
}

pub(crate) fn snapshots() -> anyhow::Result<Snapshots> {
    let keep = config::get_config().backup.keep_automatic;
    Ok(Snapshots::new(backup::get_backup_root_dir()?).keeping(keep))
}

// The user can turn the experiment off between a failure and trying again.
fn allow_cloud_changes(wanted: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        !wanted || config::get_config().steam.cloud_changes_enabled,
        "{}",
        engine::experiment_is_off()
    );
    Ok(())
}

fn start(
    kind: engine::OperationKind,
    app_id: u32,
    app_name: String,
    task: Task,
) -> anyhow::Result<f64> {
    let app = App {
        id: app_id,
        name: app_name,
    };
    Ok(operations()?.start(kind, app, task, snapshots()?) as f64)
}

fn seconds(milliseconds: f64) -> i64 {
    (milliseconds / 1000.0) as i64
}

impl TryFrom<PlannedChange> for engine::Change {
    type Error = anyhow::Error;

    fn try_from(plan: PlannedChange) -> anyhow::Result<Self> {
        let time = plan.source_time.map(seconds);
        let source = plan
            .source
            .map(PathBuf::from)
            .map(|path| match plan.source_sha1 {
                Some(sha1) => Ok(Source { path, sha1, time }),
                None => Source::of(path, time),
            })
            .transpose()?;
        let content = || source.clone().context("The change has no source");
        Ok(Self {
            cloud_name: plan.cloud_name,
            cloud_seen: plan.cloud_seen,
            local_seen: plan.local_seen.map(|seen| LocalSeen {
                size: seen.size as u64,
                time: seen.time.map(seconds),
            }),
            cloud: match plan.cloud {
                None => None,
                Some(CloudPlan::Upload) => Some(CloudChange::Upload(content()?)),
                Some(CloudPlan::Delete) => Some(CloudChange::Delete),
                Some(CloudPlan::Forget) => Some(CloudChange::Forget),
            },
            local: match plan.local {
                None => None,
                Some(LocalPlan::Write) => Some(LocalChange::Write(content()?)),
                Some(LocalPlan::WriteCloud) => Some(LocalChange::WriteCloud),
                Some(LocalPlan::Trash) => Some(LocalChange::Trash),
            },
        })
    }
}

macro_rules! same_variants {
    ($name:ident: $($variant:ident),+) => {
        impl From<engine::$name> for $name {
            fn from(value: engine::$name) -> Self {
                match value { $(engine::$name::$variant => Self::$variant),+ }
            }
        }
    };
}

same_variants!(OperationKind: Backup, AccountBackup, Export, CloudDelete, LocalDelete, Forget, Restore, Upload, Download, SendBackups, FetchBackups);
same_variants!(OperationState: Running, Done, Partial, Failed, Cancelled, Interrupted);
same_variants!(StepKind: Check, Backup, Save, BeginBatch, Upload, Delete, CompleteBatch, Verify, WriteLocal, TrashLocal, Transfer);
same_variants!(StepState: Pending, Running, Done, Failed, Skipped);
same_variants!(FileState: Pending, Running, Done, Failed);
same_variants!(Origin: Local, Downloaded, Kept, Misrecorded);

impl From<OperationKind> for engine::OperationKind {
    fn from(kind: OperationKind) -> Self {
        match kind {
            OperationKind::Backup => Self::Backup,
            OperationKind::AccountBackup => Self::AccountBackup,
            OperationKind::Export => Self::Export,
            OperationKind::CloudDelete => Self::CloudDelete,
            OperationKind::LocalDelete => Self::LocalDelete,
            OperationKind::Forget => Self::Forget,
            OperationKind::Restore => Self::Restore,
            OperationKind::Upload => Self::Upload,
            OperationKind::Download => Self::Download,
            OperationKind::SendBackups => Self::SendBackups,
            OperationKind::FetchBackups => Self::FetchBackups,
        }
    }
}

impl OperationFile {
    fn of(file: &engine::OperationFile, app_name: Option<String>) -> Self {
        let ended = |part: &&engine::OperationFile| {
            matches!(
                part.state,
                engine::FileState::Done | engine::FileState::Failed
            )
        };
        Self {
            cloud_name: file.cloud_name.clone(),
            app_name,
            size: file.size as f64,
            received: file.received as f64,
            state: file.state.into(),
            error: file.error.clone(),
            origin: file.origin.map(Origin::from),
            both_sides: file.both_sides,
            parts: file.parts.len() as u32,
            parts_ended: file.parts.iter().filter(ended).count() as u32,
            current_part: file
                .parts
                .iter()
                .find(|part| part.state == engine::FileState::Running)
                .map(|part| part.cloud_name.clone()),
        }
    }
}

impl From<&engine::Operation> for Operation {
    fn from(operation: &engine::Operation) -> Self {
        let apps = match &operation.task {
            Task::AccountBackup { apps, .. } => apps.as_slice(),
            _ => &[],
        };
        let app_name = |file: &engine::OperationFile| {
            let app = apps
                .iter()
                .find(|app| app.id.to_string() == file.cloud_name);
            app.map(|app| app.name.clone())
        };
        Self {
            automatic: matches!(
                operation.task,
                Task::Backup {
                    automatic: true,
                    ..
                } | Task::AccountBackup {
                    automatic: true,
                    ..
                }
            ),
            id: operation.id as f64,
            kind: operation.kind.into(),
            app_id: operation.app_id,
            app_name: operation.app_name.clone(),
            state: operation.state.into(),
            finished_at: operation.finished_at.map(|time| time as f64),
            steps: operation.steps.iter().map(Step::from).collect(),
            files: operation
                .files
                .iter()
                .map(|file| OperationFile::of(file, app_name(file)))
                .collect(),
            output: operation
                .output
                .as_ref()
                .map(|path| path.display().to_string()),
        }
    }
}

impl From<&engine::Step> for Step {
    fn from(step: &engine::Step) -> Self {
        let fact = |(name, value): &(String, String)| Fact {
            name: name.clone(),
            value: value.clone(),
        };
        Self {
            kind: step.kind.into(),
            state: step.state.into(),
            started_at: step.started_at.map(|time| time as f64),
            finished_at: step.finished_at.map(|time| time as f64),
            done: step.done,
            total: step.total,
            calls: step.calls.len() as u32,
            facts: step.facts.iter().map(fact).collect(),
            error: step.error.clone(),
        }
    }
}

impl From<&steam_cloud_engine::cloud_service::Call> for Call {
    fn from(call: &steam_cloud_engine::cloud_service::Call) -> Self {
        Self {
            method: call.method.clone(),
            started_at: call.started_at as f64,
            elapsed_ms: call.elapsed_ms,
            error: call.error.clone(),
        }
    }
}
