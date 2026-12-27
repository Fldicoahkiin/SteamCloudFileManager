use crate::dialogs::{LocalFile, files_in};
use crate::off_ui;
use anyhow::anyhow;
use nsh_core::prelude::*;
use std::io::Read;
use std::path::PathBuf;
use steam_cloud_engine::{
    config::{self, PathTransform, RootOverrideEntry, SaveFileEntry, UfsGameConfig},
    custom_rules::{self, CustomRules},
    game_files, link_rules,
    path_resolver::{RootType, SaveFileConfig},
    symlink_manager::{LinkDirection, LinkStatus, SymlinkConfig, SymlinkManager},
    ufs_text,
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

/// A rule the user added for a game's saves.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OwnRule {
    /// The Steamworks name of the root, such as `WinMyDocuments`.
    pub root: String,
    pub path: String,
    pub pattern: String,
    pub recursive: bool,
    /// `windows`, `macos` and `linux`; empty means all.
    pub platforms: Vec<String>,
}

/// On one system, saves are looked for in another root.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OwnOverride {
    pub root: String,
    /// `windows`, `macos` or `linux`.
    pub system: String,
    pub new_root: String,
    /// Goes between the new root and the path, unless `find` is replaced.
    pub add_path: String,
    /// The start of the path that `replace` takes the place of; empty for none.
    pub find: String,
    pub replace: String,
}

/// What the user added to the developer's rules of a game.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OwnRules {
    pub rules: Vec<OwnRule>,
    pub overrides: Vec<OwnOverride>,
    /// Steam does not have them like this yet; it gets them when the app restarts it.
    pub pending: bool,
    /// Why they cannot be written for this Steam; `null` when they can.
    pub problem: Option<String>,
}

/// A file on this computer that a rule takes.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct RuleFile {
    /// Its name in the cloud, such as `%GameInstall%Saves/1.sav`.
    pub cloud_name: String,
    /// In bytes.
    pub size: f64,
    /// Unix time in milliseconds.
    pub time: Option<f64>,
}

/// What a rule finds on this computer.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct RulePreview {
    /// `null` when its root has no place here.
    pub folder: Option<String>,
    pub exists: bool,
    /// Where its files are in the cloud, such as `%GameInstall%Saves/`; `null` for a root nobody knows.
    pub cloud_folder: Option<String>,
    pub files: Vec<RuleFile>,
}

/// Rules read out of a text.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ParsedRules {
    pub rules: Vec<OwnRule>,
    pub overrides: Vec<OwnOverride>,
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

/// Commands for a terminal; for PowerShell on Windows.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LinkCommands {
    /// On Windows it needs an administrator, or developer mode.
    pub make: String,
    /// The way that needs neither, on Windows only.
    pub junction: Option<String>,
    pub remove: String,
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

    /// The rules the user added for a game.
    pub async fn own_rules(app_id: u32) -> Result<OwnRules, String> {
        off_ui(move || {
            let steam_path = VdfParser::find_steam_path()?;
            let saved = CustomRules::open()?;
            let mine = saved.get(app_id);
            let problem = custom_rules::check_writable(&steam_path).err();
            let pending = match problem {
                Some(_) => false,
                None => saved.is_pending(&steam_path, app_id)?,
            };
            Ok(OwnRules {
                rules: mine.savefiles.into_iter().map(OwnRule::from).collect(),
                overrides: mine
                    .root_overrides
                    .into_iter()
                    .map(OwnOverride::from)
                    .collect(),
                pending,
                problem: problem.map(|e| format!("{e:#}")),
            })
        })
        .await
    }

    /// Keeps the rules. Steam gets them the next time the app starts it.
    pub async fn save_own_rules(
        app_id: u32,
        rules: Vec<OwnRule>,
        overrides: Vec<OwnOverride>,
    ) -> Result<(), String> {
        off_ui(move || {
            CustomRules::open()?.save(&UfsGameConfig {
                app_id,
                savefiles: rules.into_iter().map(SaveFileEntry::from).collect(),
                root_overrides: overrides.into_iter().map(RootOverrideEntry::from).collect(),
            })
        })
        .await
    }

    /// The games the user added rules for.
    pub async fn games_with_own_rules() -> Result<Vec<u32>, String> {
        off_ui(|| {
            let saved = CustomRules::open()?;
            let has_rules = |app_id: &u32| {
                let mine = saved.get(*app_id);
                !mine.savefiles.is_empty() || !mine.root_overrides.is_empty()
            };
            Ok(saved.apps().into_iter().filter(has_rules).collect())
        })
        .await
    }

    /// What a rule finds on this computer, whichever systems it is for.
    pub async fn preview(app_id: u32, rule: OwnRule) -> Result<RulePreview, String> {
        off_ui(move || {
            let rule = SaveFileConfig {
                root_type: RootType::from_name(&rule.root),
                root: rule.root,
                path: rule.path,
                pattern: rule.pattern,
                platforms: Vec::new(),
                recursive: rule.recursive,
            };
            let steam = VdfParser::new()?;
            let (folder, files) = game_files::preview_rule(&steam, app_id, &rule);
            Ok(RulePreview {
                cloud_folder: game_files::cloud_folder(&steam, &rule),
                exists: folder.as_deref().is_some_and(|folder| folder.is_dir()),
                folder: folder.map(|folder| folder.display().to_string()),
                files: files
                    .into_iter()
                    .map(|file| RuleFile {
                        cloud_name: file.cloud_name,
                        size: file.size as f64,
                        time: file.time.map(|seconds| seconds as f64 * 1000.0),
                    })
                    .collect(),
            })
        })
        .await
    }

    /// The rule for everything in a folder of this computer; `null` when no root leads to it.
    pub async fn rule_at(app_id: u32, folder: String) -> Result<Option<OwnRule>, String> {
        off_ui(move || {
            let found =
                game_files::rule_for_folder(&VdfParser::new()?, app_id, &PathBuf::from(folder));
            Ok(found.map(|(root, path)| OwnRule {
                root: root.to_string(),
                path,
                pattern: "*".to_string(),
                recursive: true,
                platforms: Vec::new(),
            }))
        })
        .await
    }

    /// Rules as the text Steam's data uses.
    pub async fn rules_as_text(
        rules: Vec<OwnRule>,
        overrides: Vec<OwnOverride>,
    ) -> Result<String, String> {
        let rules: Vec<_> = rules.into_iter().map(SaveFileEntry::from).collect();
        let overrides: Vec<_> = overrides.into_iter().map(RootOverrideEntry::from).collect();
        Ok(ufs_text::entries_to_ufs_text(&rules, &overrides))
    }

    /// The rules in such a text.
    pub async fn rules_from_text(text: String) -> Result<ParsedRules, String> {
        let (rules, overrides) = ufs_text::parse_ufs_text(&text);
        Ok(ParsedRules {
            rules: rules.into_iter().map(OwnRule::from).collect(),
            overrides: overrides.into_iter().map(OwnOverride::from).collect(),
        })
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

    /// Keeps a link between `local_folder` and `cloud_folder`, and with `make` makes it at once. Only an empty folder gives way to the link.
    pub async fn link(
        app_id: u32,
        local_folder: String,
        cloud_folder: String,
        files_in_steam: bool,
        make: bool,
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
            if make {
                manager.create_symlink(&link)?;
            } else {
                manager.check(&link)?;
            }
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

    /// The commands that make the link and take it away by hand.
    pub async fn link_commands(app_id: u32, id: String) -> Result<LinkCommands, String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            let link = find(&manager, app_id, &id)?;
            manager.check(&link)?;
            let commands = manager.commands(&link);
            Ok(LinkCommands {
                make: commands.make,
                junction: commands.junction,
                remove: commands.remove,
            })
        })
        .await
    }

    /// Takes the link away, and with `forget` drops it from the list too. The files stay where they are.
    pub async fn unlink(app_id: u32, id: String, forget: bool) -> Result<(), String> {
        off_ui(move || {
            let manager = links(&VdfParser::new()?)?;
            let link = find(&manager, app_id, &id)?;
            // Anything else in its place is not ours to remove.
            if manager.is_in_place(&link) {
                manager.remove_symlink(&link)?;
            }
            if forget {
                config::remove_symlink_config(&id)?;
            }
            Ok(())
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

impl From<SaveFileEntry> for OwnRule {
    fn from(rule: SaveFileEntry) -> Self {
        Self {
            root: rule.root,
            path: rule.path,
            pattern: rule.pattern,
            recursive: rule.recursive,
            platforms: rule
                .platforms
                .into_iter()
                .map(|system| system.to_lowercase())
                .filter(|system| system != "all")
                .collect(),
        }
    }
}

impl From<OwnRule> for SaveFileEntry {
    fn from(rule: OwnRule) -> Self {
        Self {
            root: rule.root,
            path: rule.path,
            pattern: rule.pattern,
            recursive: rule.recursive,
            platforms: rule.platforms,
        }
    }
}

impl From<RootOverrideEntry> for OwnOverride {
    fn from(rule: RootOverrideEntry) -> Self {
        let transform = rule.path_transforms.into_iter().next().unwrap_or_default();
        Self {
            root: rule.original_root,
            system: rule.os.to_lowercase(),
            new_root: rule.new_root,
            add_path: rule.add_path,
            find: transform.find,
            replace: transform.replace,
        }
    }
}

impl From<OwnOverride> for RootOverrideEntry {
    fn from(rule: OwnOverride) -> Self {
        let transform = PathTransform {
            find: rule.find,
            replace: rule.replace,
        };
        Self {
            original_root: rule.root,
            os: rule.system,
            new_root: rule.new_root,
            add_path: rule.add_path,
            path_transforms: if transform.find.is_empty() {
                Vec::new()
            } else {
                vec![transform]
            },
        }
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
