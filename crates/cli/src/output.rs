use serde::Serialize;
use serde_json::json;
use steam_cloud_engine::{
    game_files::{FileStatus, FileVersion, GameFile},
    game_scanner::CloudGameInfo,
    ludusavi::Report,
    operations::{Change, FileState, Operation, OperationState},
    snapshot::Snapshot,
};

/// Writes results as text, or as one JSON value.
pub struct Output {
    pub json: bool,
}

impl Output {
    fn print(&self, value: impl Serialize, text: impl FnOnce()) {
        if self.json {
            println!("{}", json!(value));
        } else {
            text();
        }
    }

    pub fn error(&self, error: &anyhow::Error) {
        if self.json {
            println!("{}", json!({ "error": format!("{error:#}") }));
        } else {
            eprintln!("scfm: {error:#}");
        }
    }

    pub fn message(&self, text: &str) {
        self.print(json!({ "message": text }), || println!("{text}"));
    }

    pub fn games(&self, games: &[CloudGameInfo]) {
        let value: Vec<_> = games
            .iter()
            .map(|game| {
                json!({
                    "app_id": game.app_id,
                    "name": game.game_name,
                    "files": game.file_count,
                    "size": game.total_size,
                    "installed": game.is_installed,
                })
            })
            .collect();
        self.print(value, || {
            for game in games {
                let name = game.game_name.as_deref().unwrap_or("?");
                println!("{:>8}  {:>4} files  {name}", game.app_id, game.file_count);
            }
        });
    }

    pub fn files(&self, app_id: u32, live: bool, files: &[GameFile]) {
        let version = |version: &Option<FileVersion>| {
            version
                .as_ref()
                .map(|v| json!({ "size": v.size, "time": v.time, "sha1": v.sha1 }))
        };
        let value = json!({
            "app_id": app_id,
            "live": live,
            "files": files.iter().map(|file| json!({
                "cloud_name": file.cloud_name,
                "status": status(file.status),
                "cloud": version(&file.cloud),
                "local": version(&file.local),
                "local_path": file.local_path,
            })).collect::<Vec<_>>(),
        });
        self.print(value, || {
            if !live {
                println!("(Steam's record of its last sync; live data needs Steam in debug mode)");
            }
            for file in files {
                println!("{:<12} {}", status(file.status), file.cloud_name);
            }
        });
    }

    pub fn snapshots(&self, snapshots: &[Snapshot]) {
        let value: Vec<_> = snapshots
            .iter()
            .map(|snapshot| {
                json!({
                    "name": name(snapshot),
                    "path": snapshot.path,
                    "created_at": snapshot.manifest.created_at,
                    "reason": snapshot.manifest.reason,
                    "files": snapshot.manifest.files,
                })
            })
            .collect();
        self.print(value, || {
            for snapshot in snapshots {
                println!(
                    "{}  {:>4} files  {}",
                    name(snapshot),
                    snapshot.manifest.files.len(),
                    snapshot
                        .manifest
                        .created_at
                        .with_timezone(&chrono::Local)
                        .format("%F %T"),
                );
            }
        });
    }

    pub fn plan(&self, snapshot: &Snapshot, changes: &[Change]) {
        let value = json!({ "snapshot": name(snapshot), "would_change": changes });
        self.print(value, || {
            println!("Would restore from {}:", name(snapshot));
            for change in changes {
                let sides = match (&change.cloud, &change.local) {
                    (Some(_), Some(_)) => "cloud and local",
                    (Some(_), None) => "cloud",
                    _ => "local",
                };
                println!("  {sides:<15} {}", change.cloud_name);
            }
            println!("Run again with --yes to do it.");
        });
    }

    pub fn operation(&self, operation: &Operation) {
        self.print(operation, || {
            let done = |state| {
                operation
                    .files
                    .iter()
                    .filter(|file| file.state == state)
                    .count()
            };
            println!(
                "{}: {} of {} files",
                state(operation.state),
                done(FileState::Done),
                operation.files.len()
            );
            for step in &operation.steps {
                for (name, reason) in &step.facts {
                    if name == "cloud_not_read" {
                        println!("The cloud was not read, so newer versions there are not included: {reason}");
                    }
                }
                if let Some(error) = &step.error {
                    eprintln!("  {error}");
                }
            }
            if let Some(path) = &operation.output {
                println!("{}", path.display());
            }
        });
    }

    pub fn report(&self, report: &Report) {
        let value = json!({
            "backups": report.backups,
            "skipped": report.skipped.iter().map(|(game, reason)| json!({ "game": game, "reason": reason })).collect::<Vec<_>>(),
        });
        self.print(value, || {
            println!("{} backups written", report.backups);
            for (game, reason) in &report.skipped {
                println!("skipped {game}: {reason}");
            }
        });
    }
}

fn name(snapshot: &Snapshot) -> String {
    let name = snapshot.path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn state(state: OperationState) -> &'static str {
    match state {
        OperationState::Running => "running",
        OperationState::Done => "done",
        OperationState::Partial => "partly done",
        OperationState::Failed => "failed",
        OperationState::Cancelled => "cancelled",
        OperationState::Interrupted => "interrupted",
    }
}

fn status(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Synced => "synced",
        FileStatus::LocalNewer => "local-newer",
        FileStatus::CloudNewer => "cloud-newer",
        FileStatus::Different => "different",
        FileStatus::CloudOnly => "cloud-only",
        FileStatus::LocalOnly => "local-only",
        FileStatus::RecordOnly => "record-only",
    }
}
