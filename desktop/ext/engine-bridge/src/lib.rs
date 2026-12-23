//! What the TSX screens use of `steam-cloud-engine`.

use nsh_core::prelude::*;
use steam_cloud_engine::{
    file_manager::FileService, game_scanner, path_resolver, vdf_parser::VdfParser,
};

#[native_module("engine-bridge")]
fn native(registry: &mut Registry) {
    registry.module::<Library>();
}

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
}

/// A file of a game's Steam Cloud, as this computer's Steam records it.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct CloudFileEntry {
    pub name: String,
    /// In bytes.
    pub size: f64,
    /// Unix time in milliseconds; `null` when Steam has no time for the file.
    pub modified: Option<f64>,
    pub in_cloud: bool,
    pub on_disk: bool,
    pub root: u32,
    /// The Steamworks name of `root`, such as `WinMyDocuments`.
    pub root_name: String,
    /// Where the file belongs on this computer; `null` when the root has no path here.
    pub local_path: Option<String>,
}

/// The games and cloud files that Steam records on this computer. Reading them needs no connection to Steam.
#[module]
pub struct Library;

#[module]
impl Library {
    /// The games with files in Steam Cloud.
    pub async fn games() -> Result<Vec<Game>, String> {
        blocking(read_games).await.map_err(|e| e.to_string())?
    }

    /// The cloud files of one game.
    pub async fn files(app_id: u32) -> Result<Vec<CloudFileEntry>, String> {
        blocking(move || read_files(app_id))
            .await
            .map_err(|e| e.to_string())?
    }
}

fn read_games() -> Result<Vec<Game>, String> {
    let steam = VdfParser::new().map_err(|e| e.to_string())?;
    let games = game_scanner::scan_cloud_games(steam.get_steam_path(), steam.get_user_id())
        .map_err(|e| e.to_string())?;
    Ok(games
        .into_iter()
        .map(|game| Game {
            app_id: game.app_id,
            name: game.game_name,
            file_count: game.file_count as u32,
            total_size: game.total_size as f64,
            installed: game.is_installed,
        })
        .collect())
}

fn read_files(app_id: u32) -> Result<Vec<CloudFileEntry>, String> {
    let steam = VdfParser::new().map_err(|e| e.to_string())?;
    let files = FileService::new()
        .get_cloud_files(app_id)
        .map_err(|e| e.to_string())?;
    Ok(files
        .into_iter()
        .map(|file| CloudFileEntry {
            local_path: path_resolver::resolve_cloud_file_path(
                file.root,
                &file.name,
                steam.get_steam_path(),
                steam.get_user_id(),
                app_id,
            )
            .ok()
            .map(|path| path.display().to_string()),
            root_name: path_resolver::get_root_type_name(file.root).to_string(),
            name: file.name,
            size: file.size as f64,
            modified: file.timestamp.map(|time| time.timestamp_millis() as f64),
            in_cloud: file.is_persisted,
            on_disk: file.exists,
            root: file.root,
        })
        .collect())
}
