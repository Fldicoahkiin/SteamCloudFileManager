use crate::dialogs::{LocalFile, files_in};
use crate::off_ui;
use anyhow::anyhow;
use nsh_core::prelude::*;
use std::io::Read;
use std::path::PathBuf;
use steam_cloud_engine::{
    config, game_files, link_rules,
    symlink_manager::{LinkDirection, LinkStatus, SymlinkConfig, SymlinkManager},
    vdf_parser::VdfParser,
};

const MAX_RULES_SIZE: u64 = 1024 * 1024;

/// Where Steam looks for some of a game's saves.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SaveRule {
    /// The Steamworks name of the root, such as `WinMyDocuments`.
    pub root: String,
    pub path: String,
    /// Which files it takes, such as `*.sav`.
    pub pattern: String,
    pub recursive: bool,
    /// The systems it is for; empty means all.
    pub platforms: Vec<String>,
    /// It is for this computer's system.
    pub applies: bool,
    /// The folder on this computer; `null` when the root has no path here.
    pub folder: Option<String>,
    pub exists: bool,
}

/// What the game's developer told Steam about its saves.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SaveLocations {
    /// Where files go that the game hands to Steam itself.
    pub remote_folder: String,
    pub remote_exists: bool,
    pub rules: Vec<SaveRule>,
    /// How much a player can store, in bytes; `null` when Steam's data does not say.
    pub quota: Option<f64>,
    pub max_files: Option<u32>,
    /// The `ufs` section as Steam has it.
    pub raw: String,
}

/// How a link is right now.
#[derive(Debug, Clone, Copy, PartialEq, PropEnum)]
pub enum LinkState {
    Linked,
    /// It leads somewhere else, or to nothing.
    Broken,
    Missing,
    /// Something that is not a link is in its place.
    Blocked,
}

/// A folder of this computer that is the same as a folder in Steam's.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct FolderLink {
    pub id: String,
    pub local_folder: String,
    /// Its name inside the game's cloud folder.
    pub cloud_folder: String,
    /// The files are in Steam's folder, and `local_folder` is the link.
    pub files_in_steam: bool,
    pub state: LinkState,
}

/// Where a game's saves are, and folders linked into its cloud folder.
#[module]
pub struct Locations;

#[module]
impl Locations {
    /// Where Steam looks for the saves of a game.
    pub async fn read(app_id: u32) -> Result<SaveLocations, String> {
        off_ui(move || {
            let steam = VdfParser::new()?;
            let ufs = steam.get_ufs_config(app_id)?;
            let remote = links(&steam)?.get_remote_dir(app_id);
            Ok(SaveLocations {
                remote_exists: remote.is_dir(),
                remote_folder: remote.display().to_string(),
                rules: game_files::save_rules(&steam, app_id, &ufs.savefiles)
                    .into_iter()
                    .map(|rule| SaveRule {
                        root: rule.root,
                        path: rule.path,
                        pattern: rule.pattern,
                        recursive: rule.recursive,
                        platforms: rule.platforms,
                        applies: rule.applies,
                        exists: rule.folder.as_deref().is_some_and(|folder| folder.is_dir()),
                        folder: rule.folder.map(|folder| folder.display().to_string()),
                    })
                    .collect(),
                quota: Some(ufs.quota as f64).filter(|quota| *quota > 0.0),
                max_files: Some(ufs.maxnumfiles).filter(|count| *count > 0),
                raw: ufs.raw_text,
            })
        })
        .await
    }

    /// The linked folders of a game.
    pub async fn links(app_id: u32) -> Result<Vec<FolderLink>, String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            Ok(manager
                .get_configs_for_app(app_id)?
                .into_iter()
                .map(|link| FolderLink {
                    state: match manager.verify_symlink(&link) {
                        LinkStatus::Valid => LinkState::Linked,
                        LinkStatus::Broken => LinkState::Broken,
                        LinkStatus::NotExists => LinkState::Missing,
                        LinkStatus::Conflict => LinkState::Blocked,
                    },
                    id: link.id,
                    local_folder: link.local_path.display().to_string(),
                    cloud_folder: link.remote_subfolder,
                    files_in_steam: link.direction == LinkDirection::LocalToRemote,
                })
                .collect())
        })
        .await
    }

    /// Makes `local_folder` and `cloud_folder` the same folder. Only an empty folder gives way to the link.
    pub async fn link(
        app_id: u32,
        local_folder: String,
        cloud_folder: String,
        files_in_steam: bool,
    ) -> Result<(), String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            let direction = if files_in_steam {
                LinkDirection::LocalToRemote
            } else {
                LinkDirection::RemoteToLocal
            };
            let folder = PathBuf::from(local_folder);
            let link = SymlinkConfig::new(app_id, direction, folder, cloud_folder);
            manager.create_symlink(&link)?;
            manager.add_config(link)
        })
        .await
    }

    /// Makes a missing link again.
    pub async fn relink(app_id: u32, id: String) -> Result<(), String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            manager.create_symlink(&find(&manager, app_id, &id)?)
        })
        .await
    }

    /// Takes the link away and forgets it. The files stay where they are.
    pub async fn unlink(app_id: u32, id: String) -> Result<(), String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            let link = find(&manager, app_id, &id)?;
            // Anything else in its place is not ours to remove.
            if manager.is_in_place(&link) {
                manager.remove_symlink(&link)?;
            }
            config::remove_symlink_config(&id)
        })
        .await
    }

    /// The files in a linked folder, named from there.
    pub async fn files(app_id: u32, id: String) -> Result<Vec<LocalFile>, String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            let link = find(&manager, app_id, &id)?;
            manager.check(&link)?;
            files_in(&link.local_path)
        })
        .await
    }

    /// Writes the game's links to a file that works on other computers too.
    pub async fn export_rules(app_id: u32, path: String) -> Result<(), String> {
        off_ui(move || {
            Ok(std::fs::write(
                path,
                link_rules::export(&VdfParser::new()?, app_id)?,
            )?)
        })
        .await
    }

    /// Lists the links of a rule file as missing, for the user to make one by one. Gives how many are new.
    pub async fn import_rules(app_id: u32, path: String) -> Result<u32, String> {
        off_ui(move || {
            let mut text = String::new();
            std::fs::File::open(path)?
                .take(MAX_RULES_SIZE)
                .read_to_string(&mut text)?;
            Ok(link_rules::import(&VdfParser::new()?, app_id, &text)? as u32)
        })
        .await
    }
}

fn links(steam: &VdfParser) -> anyhow::Result<SymlinkManager> {
    SymlinkManager::new(
        steam.get_steam_path().to_path_buf(),
        steam.get_user_id().to_string(),
    )
}

fn find(manager: &SymlinkManager, app_id: u32, id: &str) -> anyhow::Result<SymlinkConfig> {
    manager
        .get_configs_for_app(app_id)?
        .into_iter()
        .find(|link| link.id == id)
        .ok_or_else(|| anyhow!("unknown link: {id}"))
}
