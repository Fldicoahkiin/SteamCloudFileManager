use crate::off_ui;
use nsh_core::prelude::*;
use steam_cloud_engine::{
    backup,
    cloud_log::{self, SyncAction as Action, SyncOutcome as Outcome},
    snapshot::{SnapshotReason as Reason, Snapshots},
    vdf_parser::VdfParser,
};

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SyncOutcome {
    Synced,
    /// Steam only compared the two sides.
    Checked,
    Failed,
    /// The log ends before the sync does.
    Unfinished,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SyncAction {
    Uploaded,
    Downloaded,
    DeletedInCloud,
    DeletedLocally,
    Forgotten,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SyncEvent {
    /// Unix time in milliseconds.
    pub time: f64,
    pub action: SyncAction,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LogLine {
    /// Unix time in milliseconds.
    pub time: f64,
    pub text: String,
}

/// One sync of a game, read from Steam's cloud_log.txt.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SyncSession {
    /// Unix time in milliseconds.
    pub started_at: f64,
    pub finished_at: f64,
    /// Steam's own words for why it synced, such as `up,AC Exit`.
    pub trigger: String,
    pub from_change: Option<f64>,
    pub to_change: Option<f64>,
    /// `full` or `delta`.
    pub mode: Option<String>,
    pub batch_id: Option<String>,
    pub outcome: SyncOutcome,
    pub conflict: bool,
    pub events: Vec<SyncEvent>,
    pub lines: Vec<LogLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SnapshotReason {
    Manual,
    BeforeDelete,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SnapshotFile {
    pub cloud_name: String,
    /// In bytes.
    pub size: f64,
    pub sha1: String,
}

/// A backup of a game's files on this computer.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Snapshot {
    pub path: String,
    /// Unix time in milliseconds.
    pub created_at: f64,
    pub reason: SnapshotReason,
    pub files: Vec<SnapshotFile>,
}

/// What happened to a game's files before.
#[module]
pub struct History;

#[module]
impl History {
    /// The syncs in Steam's log, the latest first.
    pub async fn syncs(app_id: u32) -> Result<Vec<SyncSession>, String> {
        off_ui(move || read_syncs(app_id)).await
    }

    /// The backups of a game, the latest first.
    pub async fn snapshots(app_id: u32) -> Result<Vec<Snapshot>, String> {
        off_ui(move || read_snapshots(app_id)).await
    }
}

fn read_syncs(app_id: u32) -> anyhow::Result<Vec<SyncSession>> {
    let steam = VdfParser::new()?;
    Ok(cloud_log::sync_sessions(steam.get_steam_path(), app_id)
        .into_iter()
        .map(|session| SyncSession {
            started_at: session.started_at as f64,
            finished_at: session.finished_at as f64,
            trigger: session.trigger,
            from_change: session.from_change.map(|n| n as f64),
            to_change: session.to_change.map(|n| n as f64),
            mode: session.mode,
            batch_id: session.batch_id,
            outcome: match session.outcome {
                Outcome::Synced => SyncOutcome::Synced,
                Outcome::Checked => SyncOutcome::Checked,
                Outcome::Failed => SyncOutcome::Failed,
                Outcome::Unfinished => SyncOutcome::Unfinished,
            },
            conflict: session.conflict,
            events: session
                .events
                .into_iter()
                .map(|event| SyncEvent {
                    time: event.time as f64,
                    action: match event.action {
                        Action::Uploaded => SyncAction::Uploaded,
                        Action::Downloaded => SyncAction::Downloaded,
                        Action::DeletedInCloud => SyncAction::DeletedInCloud,
                        Action::DeletedLocally => SyncAction::DeletedLocally,
                        Action::Forgotten => SyncAction::Forgotten,
                    },
                    file: event.file,
                })
                .collect(),
            lines: session
                .lines
                .into_iter()
                .map(|(time, text)| LogLine {
                    time: time as f64,
                    text,
                })
                .collect(),
        })
        .collect())
}

fn read_snapshots(app_id: u32) -> anyhow::Result<Vec<Snapshot>> {
    Ok(Snapshots::new(backup::get_backup_root_dir()?)
        .list(app_id)
        .into_iter()
        .map(|snapshot| Snapshot {
            path: snapshot.path.display().to_string(),
            created_at: snapshot.manifest.created_at.timestamp_millis() as f64,
            reason: match snapshot.manifest.reason {
                Reason::Manual => SnapshotReason::Manual,
                Reason::BeforeDelete => SnapshotReason::BeforeDelete,
            },
            files: snapshot
                .manifest
                .files
                .into_iter()
                .map(|file| SnapshotFile {
                    cloud_name: file.cloud_name,
                    size: file.size as f64,
                    sha1: file.sha1,
                })
                .collect(),
        })
        .collect())
}
