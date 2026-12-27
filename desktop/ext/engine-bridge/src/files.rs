use crate::off_ui;
use nsh_core::prelude::*;
use steam_cloud_engine::{
    cloud_service::CloudService,
    game_files::{self, FileStatus, FileVersion, GameFile},
    game_scanner::{self, CloudGameInfo},
    operations::LocalSeen,
    path_resolver,
    vdf_parser::VdfParser,
};

/// A game with files in Steam Cloud.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Game {
    pub app_id: u32,
    /// `null` when Steam's local data does not name the game.
    pub name: Option<String>,
    pub file_count: u32,
    /// In bytes.
    pub total_size: f64,
    pub installed: bool,
    /// Where it is installed.
    pub install_folder: Option<String>,
    /// Unix time in milliseconds.
    pub last_played: Option<f64>,
    /// How long it was played, in milliseconds.
    pub play_time: Option<f64>,
    /// The collections of the Steam library the user put it in.
    pub collections: Vec<String>,
}

/// How the cloud and this computer compare for one file.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum SyncStatus {
    Synced,
    LocalNewer,
    CloudNewer,
    /// The contents differ and the times do not tell which is newer.
    Different,
    CloudOnly,
    LocalOnly,
    /// Neither side has it; only Steam's local record is left.
    RecordOnly,
}

/// A file as one side has it.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Version {
    /// In bytes; `null` when Steam's record does not say.
    pub size: Option<f64>,
    /// Unix time in milliseconds.
    pub time: Option<f64>,
    pub sha1: Option<String>,
}

/// A cloud file of a game: the cloud, this computer and Steam's record together.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct CloudFile {
    /// Its name in Steam's cloud service, such as `%GameInstall%Saves/1.sav`.
    pub cloud_name: String,
    /// Its name without the root.
    pub name: String,
    pub root: u32,
    /// The Steamworks name of `root`, such as `WinMyDocuments`.
    pub root_name: String,
    pub status: SyncStatus,
    pub cloud: Option<Version>,
    pub local: Option<Version>,
    /// Where the file belongs on this computer; `null` when the root has no path here.
    pub local_path: Option<String>,
    /// `syncstate` in Steam's remotecache.vdf; `null` without a record.
    pub sync_state: Option<i32>,
    pub persist_state: Option<i32>,
}

/// The cloud files of one game.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GameFiles {
    pub app_id: u32,
    /// The cloud side was read from Steam's servers just now. Otherwise it is what Steam recorded at its last sync.
    pub live: bool,
    /// Why the servers could not be read, when `live` is false.
    pub live_error: Option<String>,
    pub files: Vec<CloudFile>,
}

/// Where a cloud file belongs on this computer, and what is there now.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Place {
    pub cloud_name: String,
    /// The name is one of the game's saves. A backup from elsewhere could name anything, so others are not restored.
    pub is_save: bool,
    /// `null` when its root has no path here, as for a game that is not installed.
    pub path: Option<String>,
    /// `null` when there is no file.
    pub file: Option<Version>,
}

/// The games and cloud files of the signed-in Steam account.
#[module]
pub struct Library;

#[module]
impl Library {
    /// The games with files in Steam Cloud. Reading them needs no connection to Steam.
    pub async fn games() -> Result<Vec<Game>, String> {
        off_ui(read_games).await
    }

    /// Games with files in the cloud that Steam never synced on this computer. Needs Steam in debug mode with a store page open.
    pub async fn unsynced() -> Result<Vec<Game>, String> {
        off_ui(|| {
            let steam = VdfParser::new()?;
            let games = game_scanner::find_unsynced(steam.get_steam_path(), steam.get_user_id())?;
            Ok(games.into_iter().map(Game::from).collect())
        })
        .await
    }

    /// Any app by its number, for games Steam never synced on this computer.
    pub async fn find(app_id: u32) -> Result<Game, String> {
        off_ui(move || {
            let steam = VdfParser::new()?;
            let game = game_scanner::find(steam.get_steam_path(), steam.get_user_id(), app_id);
            Ok(game.into())
        })
        .await
    }

    /// The cloud files of one game: from Steam's servers when its client can be reached, from its local record otherwise.
    pub async fn files(app_id: u32) -> Result<GameFiles, String> {
        off_ui(move || read_files(app_id)).await
    }

    /// Where files of a game belong on this computer, whether or not Steam lists them now.
    pub async fn places(app_id: u32, names: Vec<String>) -> Result<Vec<Place>, String> {
        off_ui(move || {
            let steam = VdfParser::new()?;
            Ok(names
                .into_iter()
                .map(|cloud_name| {
                    let is_save = game_files::is_save(&steam, app_id, &cloud_name);
                    let path = game_files::local_path(&steam, app_id, &cloud_name);
                    Place {
                        is_save,
                        file: path.as_deref().and_then(version_at),
                        path: path.map(|path| path.display().to_string()),
                        cloud_name,
                    }
                })
                .collect())
        })
        .await
    }
}

fn read_games() -> anyhow::Result<Vec<Game>> {
    let steam = VdfParser::new()?;
    let games = game_scanner::scan_cloud_games(steam.get_steam_path(), steam.get_user_id())?;
    Ok(games.into_iter().map(Game::from).collect())
}

impl From<CloudGameInfo> for Game {
    fn from(game: CloudGameInfo) -> Self {
        Self {
            app_id: game.app_id,
            name: game.game_name,
            file_count: game.file_count as u32,
            total_size: game.total_size as f64,
            installed: game.is_installed,
            install_folder: game.install_dir,
            last_played: game.last_played.map(|seconds| seconds as f64 * 1000.0),
            play_time: game.playtime.map(|minutes| f64::from(minutes) * 60_000.0),
            collections: game.categories,
        }
    }
}

fn read_files(app_id: u32) -> anyhow::Result<GameFiles> {
    let steam = VdfParser::new()?;
    let live = CloudService::connect().and_then(|cloud| cloud.files(app_id));
    let files = game_files::load(&steam, app_id, live.as_deref().ok())?;
    Ok(GameFiles {
        app_id,
        live: live.is_ok(),
        live_error: live.err().map(|e| format!("{e:#}")),
        files: files.into_iter().map(CloudFile::from).collect(),
    })
}

fn version_at(path: &std::path::Path) -> Option<Version> {
    let seen = LocalSeen::at(path)?;
    Some(Version {
        size: Some(seen.size as f64),
        time: seen.time.map(|seconds| seconds as f64 * 1000.0),
        sha1: game_files::file_sha1(path).ok(),
    })
}

impl From<GameFile> for CloudFile {
    fn from(file: GameFile) -> Self {
        Self {
            cloud_name: file.cloud_name,
            name: file.name,
            root: file.root,
            root_name: path_resolver::get_root_type_name(file.root).to_string(),
            status: match file.status {
                FileStatus::Synced => SyncStatus::Synced,
                FileStatus::LocalNewer => SyncStatus::LocalNewer,
                FileStatus::CloudNewer => SyncStatus::CloudNewer,
                FileStatus::Different => SyncStatus::Different,
                FileStatus::CloudOnly => SyncStatus::CloudOnly,
                FileStatus::LocalOnly => SyncStatus::LocalOnly,
                FileStatus::RecordOnly => SyncStatus::RecordOnly,
            },
            cloud: file.cloud.map(Version::from),
            local: file.local.map(Version::from),
            local_path: file.local_path.map(|path| path.display().to_string()),
            sync_state: file.record.as_ref().map(|record| record.sync_state),
            persist_state: file.record.as_ref().map(|record| record.persist_state),
        }
    }
}

impl From<FileVersion> for Version {
    fn from(version: FileVersion) -> Self {
        Self {
            size: version.size.map(|size| size as f64),
            time: version.time.map(|seconds| seconds as f64 * 1000.0),
            sha1: version.sha1,
        }
    }
}
