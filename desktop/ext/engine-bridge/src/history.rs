use crate::off_ui;
use crate::operations::snapshots;
use nsh_core::prelude::*;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use steam_cloud_engine::{
    cloud_log::{self, SyncAction as Action, SyncOutcome as Outcome},
    game_scanner, ludusavi,
    operations::App,
    snapshot::{Side, SnapshotReason as Reason},
    sync_state::{self, Recorded},
    vdf_parser::VdfParser,
};

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SyncOutcome {
    Synced,
    /// Steam only compared the two sides.
    Checked,
    Failed,
    /// The log ends before the sync does.
    /// Steam Cloud was off for the game.
    Off,
    Unfinished,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SyncAction {
    Uploaded,
    Downloaded,
    DeletedInCloud,
    DeletedLocally,
    Forgotten,
    /// Steam's servers do not take the file.
    Refused,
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
    /// It failed because Steam was not connected to its servers.
    pub offline: bool,
    pub events: Vec<SyncEvent>,
    pub lines: Vec<LogLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SnapshotReason {
    Manual,
    BeforeDelete,
    BeforeRestore,
    BeforeUpload,
    BeforeDownload,
    Automatic,
    Imported,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SnapshotFile {
    pub cloud_name: String,
    /// Where the copy is on this computer.
    pub path: String,
    /// It was this computer's copy, and the cloud had another or none.
    pub was_local: bool,
    /// In bytes.
    pub size: f64,
    /// `null` in backups made by version 1.3.
    pub sha1: Option<String>,
    /// Unix time in milliseconds.
    pub time: Option<f64>,
}

/// A backup of a game's files on this computer.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Snapshot {
    pub path: String,
    /// Unix time in milliseconds.
    pub created_at: f64,
    pub reason: SnapshotReason,
    pub files: Vec<SnapshotFile>,
    /// The files that could not be read when it was made.
    pub missing: Vec<String>,
}

/// Where a game's saves stand between this computer and the cloud, as Steam sees it.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SyncState {
    Synchronized,
    InProgress,
    /// The cloud has something this computer has not downloaded.
    ChangesInCloud,
    /// This computer has something that is not uploaded.
    ChangesLocally,
    ChangesOnBoth,
    /// The user has to pick a side.
    Conflict,
    Failed,
    /// Steam Cloud is off for this game.
    Disabled,
    Unknown,
}

/// How a game is doing, without its files.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GameState {
    pub app_id: u32,
    pub sync: SyncState,
    /// When its latest backup was made, in Unix milliseconds.
    pub last_backup: Option<f64>,
    /// Its latest finished sync in Steam's log.
    pub last_sync: Option<SyncGlance>,
    /// Its latest sync that moved or deleted files.
    pub last_change: Option<SyncGlance>,
}

/// One sync in a few words.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SyncGlance {
    /// Unix time in milliseconds.
    pub time: f64,
    pub outcome: SyncOutcome,
    pub conflict: bool,
    pub offline: bool,
    pub events: Vec<SyncEvent>,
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

    /// How each of these games is doing.
    pub async fn overview(app_ids: Vec<u32>) -> Result<Vec<GameState>, String> {
        off_ui(move || {
            let steam = VdfParser::new()?;
            let mut syncs = cloud_log::all_sync_sessions(steam.get_steam_path());
            let snapshots = snapshots()?;
            let recorded = Recorded::read(steam.get_steam_path(), steam.get_user_id());
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_millis() as i64);
            Ok(app_ids
                .into_iter()
                .map(|app_id| {
                    let sessions = syncs.remove(&app_id).unwrap_or_default();
                    let glance = |wanted: fn(&cloud_log::SyncSession) -> bool| {
                        sessions
                            .iter()
                            .find(|session| wanted(session))
                            .map(SyncGlance::from)
                    };
                    GameState {
                        app_id,
                        sync: recorded.state(app_id, &sessions, now).into(),
                        last_backup: snapshots
                            .list(app_id)
                            .first()
                            .map(|latest| latest.manifest.created_at.timestamp_millis() as f64),
                        last_sync: glance(|session| session.outcome != Outcome::Unfinished),
                        last_change: glance(|session| !session.events.is_empty()),
                    }
                })
                .collect())
        })
        .await
    }

    /// Moves a backup to the recycle bin.
    pub async fn trash_snapshot(path: String) -> Result<(), String> {
        off_ui(move || snapshots()?.trash(Path::new(&path))).await
    }
}

/// A game that was left out, and why.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SkippedGame {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LudusaviReport {
    /// How many backups were written.
    pub backups: u32,
    pub skipped: Vec<SkippedGame>,
}

/// Backups in the format of Ludusavi.
#[module]
pub struct Backups;

#[module]
impl Backups {
    /// Takes over the backups in Ludusavi's backup folder.
    pub async fn import_ludusavi(folder: String) -> Result<LudusaviReport, String> {
        off_ui(move || {
            with_apps(|steam, apps| {
                ludusavi::import(steam, &snapshots()?, Path::new(&folder), apps)
            })
        })
        .await
    }

    /// Writes the latest backup of each game into `folder`; never overwrites a game that is there.
    pub async fn export_ludusavi(folder: String) -> Result<LudusaviReport, String> {
        off_ui(move || {
            with_apps(|steam, apps| {
                ludusavi::export(steam, &snapshots()?, Path::new(&folder), apps)
            })
        })
        .await
    }
}

fn with_apps(
    work: impl FnOnce(&VdfParser, &[App]) -> anyhow::Result<ludusavi::Report>,
) -> anyhow::Result<LudusaviReport> {
    let steam = VdfParser::new()?;
    let apps: Vec<App> =
        game_scanner::scan_cloud_games(steam.get_steam_path(), steam.get_user_id())?
            .into_iter()
            .filter_map(|game| {
                Some(App {
                    id: game.app_id,
                    name: game.game_name?,
                })
            })
            .collect();
    let report = work(&steam, &apps)?;
    Ok(LudusaviReport {
        backups: report.backups as u32,
        skipped: report
            .skipped
            .into_iter()
            .map(|(name, reason)| SkippedGame { name, reason })
            .collect(),
    })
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
            outcome: session.outcome.into(),
            conflict: session.conflict,
            offline: session.offline,
            events: session.events.iter().map(SyncEvent::from).collect(),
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
    Ok(snapshots()?
        .list(app_id)
        .into_iter()
        .map(|snapshot| Snapshot {
            path: snapshot.path.display().to_string(),
            created_at: snapshot.manifest.created_at.timestamp_millis() as f64,
            reason: match snapshot.manifest.reason {
                Reason::Manual => SnapshotReason::Manual,
                Reason::BeforeDelete => SnapshotReason::BeforeDelete,
                Reason::BeforeRestore => SnapshotReason::BeforeRestore,
                Reason::BeforeUpload => SnapshotReason::BeforeUpload,
                Reason::BeforeDownload => SnapshotReason::BeforeDownload,
                Reason::Automatic => SnapshotReason::Automatic,
                Reason::Imported => SnapshotReason::Imported,
            },
            files: snapshot
                .manifest
                .files
                .iter()
                .filter_map(|file| {
                    Some(SnapshotFile {
                        cloud_name: file.cloud_name.clone(),
                        path: snapshot.file_path(file).ok()?.display().to_string(),
                        was_local: file.side == Side::Local,
                        size: file.size as f64,
                        sha1: Some(file.sha1.clone()).filter(|sha1| !sha1.is_empty()),
                        time: file.time.map(|seconds| seconds as f64 * 1000.0),
                    })
                })
                .collect(),
            missing: snapshot.manifest.missing,
        })
        .collect())
}

impl From<sync_state::SyncState> for SyncState {
    fn from(state: sync_state::SyncState) -> Self {
        use sync_state::SyncState as State;
        match state {
            State::Synchronized => Self::Synchronized,
            State::InProgress => Self::InProgress,
            State::ChangesInCloud => Self::ChangesInCloud,
            State::ChangesLocally => Self::ChangesLocally,
            State::ChangesOnBoth => Self::ChangesOnBoth,
            State::Conflict => Self::Conflict,
            State::Failed => Self::Failed,
            State::Disabled => Self::Disabled,
            State::Unknown => Self::Unknown,
        }
    }
}

impl From<Outcome> for SyncOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Synced => Self::Synced,
            Outcome::Checked => Self::Checked,
            Outcome::Failed => Self::Failed,
            Outcome::Off => Self::Off,
            Outcome::Unfinished => Self::Unfinished,
        }
    }
}

impl From<&cloud_log::SyncEvent> for SyncEvent {
    fn from(event: &cloud_log::SyncEvent) -> Self {
        Self {
            time: event.time as f64,
            action: match event.action {
                Action::Uploaded => SyncAction::Uploaded,
                Action::Downloaded => SyncAction::Downloaded,
                Action::DeletedInCloud => SyncAction::DeletedInCloud,
                Action::DeletedLocally => SyncAction::DeletedLocally,
                Action::Forgotten => SyncAction::Forgotten,
                Action::Refused => SyncAction::Refused,
            },
            file: event.file.clone(),
        }
    }
}

impl From<&cloud_log::SyncSession> for SyncGlance {
    fn from(session: &cloud_log::SyncSession) -> Self {
        Self {
            time: session.finished_at as f64,
            outcome: session.outcome.into(),
            conflict: session.conflict,
            offline: session.offline,
            events: session.events.iter().map(SyncEvent::from).collect(),
        }
    }
}
