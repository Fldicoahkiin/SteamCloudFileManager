//! `scfm`: status, backups and restores for scripts and plugins. Every command takes `--json`.

mod output;
mod restore;

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use output::Output;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use steam_cloud_engine::{
    backup,
    cloud_service::CloudService,
    config, game_files, game_scanner, language, ludusavi,
    operations::{App, Operation, OperationKind, OperationState, Operations, Task},
    snapshot::{Snapshot, Snapshots},
    vdf_parser::VdfParser,
};

/// See, back up and restore Steam Cloud saves.
#[derive(Parser)]
#[command(name = "scfm", version)]
struct Arguments {
    /// Print one JSON value instead of text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List games with cloud saves, or the files of one game.
    Status {
        /// The App ID; every game without it.
        app: Option<u32>,
    },
    /// Back up the cloud files of a game.
    Snapshot {
        /// The App ID.
        #[arg(required_unless_present = "all")]
        app: Option<u32>,
        /// Back up every game.
        #[arg(long, conflicts_with = "app")]
        all: bool,
        /// Keep the backup only when something changed, and count it as automatic.
        #[arg(long)]
        automatic: bool,
    },
    /// List the backups of a game, the latest first.
    Snapshots {
        /// The App ID.
        app: u32,
    },
    /// Put the files of a backup back. What it replaces is backed up first.
    Restore {
        /// The App ID.
        app: u32,
        /// The backup's folder name, as `snapshots` lists it, or `latest`.
        #[arg(default_value = "latest")]
        snapshot: String,
        /// Where to put the files.
        #[arg(long, value_enum, default_value_t = Target::Local)]
        to: Target,
        /// Only this file, by its cloud name. Can be given several times.
        #[arg(long = "file")]
        files: Vec<String>,
        /// Do it; without this the command only says what it would do.
        #[arg(long)]
        yes: bool,
    },
    /// Copy the cloud files of a game into a folder.
    Export {
        /// The App ID.
        app: u32,
        folder: PathBuf,
    },
    /// Read or write backups of Ludusavi.
    Ludusavi {
        #[command(subcommand)]
        direction: Ludusavi,
    },
    /// Copy backups to or from the rclone destination in the settings.
    Remote { direction: Direction },
}

#[derive(Subcommand)]
enum Ludusavi {
    /// Take over the backups in Ludusavi's backup folder.
    Import { folder: PathBuf },
    /// Write the latest backup of every game in Ludusavi's format.
    Export { folder: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum Direction {
    Send,
    Fetch,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Target {
    /// This computer. Works without Steam.
    Local,
    /// Steam Cloud. Needs Steam in debug mode and the experiment turned on.
    Cloud,
    Both,
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    language::use_english(true);
    let output = Output {
        json: arguments.json,
    };
    match run(arguments.command, &output) {
        Ok(code) => code,
        Err(e) => {
            output.error(&e);
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command, output: &Output) -> Result<ExitCode> {
    config::init_config()?;
    match command {
        Command::Status { app: None } => output.games(&games()?),
        Command::Status { app: Some(app) } => {
            let steam = VdfParser::new()?;
            let live = CloudService::connect().and_then(|cloud| cloud.files(app));
            let files = game_files::load(&steam, app, live.as_deref().ok())?;
            output.files(app, live.is_ok(), &files);
        }
        Command::Snapshots { app } => output.snapshots(&snapshots()?.list(app)),
        Command::Snapshot {
            all: true,
            automatic,
            ..
        } => {
            let task = Task::AccountBackup {
                apps: apps()?,
                automatic,
            };
            return perform(OperationKind::AccountBackup, account(), task, output);
        }
        Command::Snapshot { app, automatic, .. } => {
            let app = named(app.context("the App ID is missing")?);
            let task = Task::Backup {
                files: Vec::new(),
                automatic,
            };
            return perform(OperationKind::Backup, app, task, output);
        }
        Command::Restore {
            app,
            snapshot,
            to,
            files,
            yes,
        } => {
            let snapshot = find_snapshot(&snapshots()?, app, &snapshot)?;
            ensure!(
                to == Target::Local || config::get_config().steam.cloud_changes_enabled,
                "changing Steam Cloud is an experiment; turn it on in the app's settings first"
            );
            let changes = restore::plan(app, &snapshot, to, &files)?;
            if changes.is_empty() {
                output.message("Everything is already as it was in the backup.");
            } else if yes {
                let task = Task::Change { changes };
                return perform(OperationKind::Restore, named(app), task, output);
            } else {
                output.plan(&snapshot, &changes);
            }
        }
        Command::Export { app, folder } => {
            let task = Task::Export {
                files: Vec::new(),
                folder: std::path::absolute(folder)?,
            };
            return perform(OperationKind::Export, named(app), task, output);
        }
        Command::Ludusavi { direction } => {
            let steam = VdfParser::new()?;
            let report = match direction {
                Ludusavi::Import { folder } => {
                    ludusavi::import(&steam, &snapshots()?, &folder, &apps()?)
                }
                Ludusavi::Export { folder } => {
                    ludusavi::export(&steam, &snapshots()?, &folder, &apps()?)
                }
            }?;
            output.report(&report);
        }
        Command::Remote { direction } => {
            let remote = config::get_config().backup.remote;
            let remote = remote.context("no rclone destination is set (backup.remote)")?;
            let (kind, fetch) = match direction {
                Direction::Send => (OperationKind::SendBackups, false),
                Direction::Fetch => (OperationKind::FetchBackups, true),
            };
            let task = Task::copy_backups(&remote, fetch)?;
            return perform(kind, account(), task, output);
        }
    }
    Ok(ExitCode::SUCCESS)
}

// Runs in the same history as the app, so what a script did shows up there too.
fn perform(kind: OperationKind, app: App, task: Task, output: &Output) -> Result<ExitCode> {
    let operations = Operations::open(config::get_config_dir()?.join("operations"));
    let id = operations.start(kind, app, task, snapshots()?);
    let operation = wait(&operations, id)?;
    output.operation(&operation);
    Ok(match operation.state {
        OperationState::Done => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    })
}

fn wait(operations: &Operations, id: i64) -> Result<Operation> {
    let mut revision = None;
    loop {
        let (latest, list) = operations.wait_for_change(revision, Duration::from_secs(30));
        revision = Some(latest);
        let operation = list.into_iter().find(|operation| operation.id == id);
        let operation = operation.context("the operation is gone")?;
        if operation.finished_at.is_some() {
            return Ok(operation);
        }
    }
}

fn snapshots() -> Result<Snapshots> {
    let keep = config::get_config().backup.keep_automatic;
    Ok(Snapshots::new(backup::get_backup_root_dir()?).keeping(keep))
}

fn find_snapshot(snapshots: &Snapshots, app: u32, name: &str) -> Result<Snapshot> {
    let found = snapshots.list(app).into_iter().find(|snapshot| {
        name == "latest"
            || snapshot
                .path
                .file_name()
                .is_some_and(|folder| folder == name)
    });
    match found {
        Some(snapshot) => Ok(snapshot),
        None if name == "latest" => bail!("App {app} has no backups"),
        None => bail!("App {app} has no backup named {name}"),
    }
}

// 包括 Steam 没在这台电脑上同步过的；连不上 Steam 时没有它们
fn games() -> Result<Vec<game_scanner::CloudGameInfo>> {
    let steam = VdfParser::new()?;
    let (folder, user) = (steam.get_steam_path(), steam.get_user_id());
    let mut games = game_scanner::scan_cloud_games(folder, user)?;
    games.extend(game_scanner::find_unsynced(folder, user).unwrap_or_default());
    Ok(games)
}

fn apps() -> Result<Vec<App>> {
    let app = |game: game_scanner::CloudGameInfo| App {
        name: game
            .game_name
            .unwrap_or_else(|| format!("App {}", game.app_id)),
        id: game.app_id,
    };
    Ok(games()?.into_iter().map(app).collect())
}

fn named(id: u32) -> App {
    let known = VdfParser::new()
        .map(|steam| game_scanner::find(steam.get_steam_path(), steam.get_user_id(), id));
    App {
        id,
        name: known
            .ok()
            .and_then(|game| game.game_name)
            .unwrap_or_else(|| format!("App {id}")),
    }
}

fn account() -> App {
    App {
        id: 0,
        name: String::new(),
    }
}
