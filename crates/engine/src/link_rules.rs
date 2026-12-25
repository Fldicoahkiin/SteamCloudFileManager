//! 链接规则文件：一个游戏的软链接写成别人也能用的样子。
//!
//! 文件夹写成 `%MacAppSupport%Game/Saves` 这种相对位置，不含用户名和账号编号。
//! 导入只登记链接，不动磁盘；建立链接仍由用户逐个确认。

use crate::downloader::path_within;
use crate::game_files;
use crate::language::say;
use crate::path_resolver::{RootType, leaves_sandbox};
use crate::symlink_manager::{LinkDirection, SymlinkConfig, SymlinkManager, get_current_platform};
use crate::user_manager::STEAM_ID64_BASE;
use crate::vdf_parser::VdfParser;
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FORMAT: &str = "steam-cloud-link-rules";
const VERSION: u32 = 1;

const WINDOWS_ROOTS: [RootType; 7] = [
    RootType::WinMyDocuments,
    RootType::WinAppDataLocalLow,
    RootType::WinAppDataLocal,
    RootType::WinAppDataRoaming,
    RootType::WinSavedGames,
    RootType::WinProgramData,
    RootType::WindowsHome,
];
const MAC_ROOTS: [RootType; 4] = [
    RootType::MacAppSupport,
    RootType::MacCaches,
    RootType::MacDocuments,
    RootType::MacHome,
];
const LINUX_ROOTS: [RootType; 3] = [
    RootType::LinuxXdgDataHome,
    RootType::LinuxXdgConfigHome,
    RootType::LinuxHome,
];

// 应用数据里存着密码、登录状态或开机启动项的文件夹，不属于任何游戏
const PRIVATE_FOLDERS: [&str; 14] = [
    "Microsoft",
    "Google",
    "google-chrome",
    "Chromium",
    "BraveSoftware",
    "Mozilla",
    "Firefox",
    "Apple",
    "AddressBook",
    "MobileSync",
    "keyrings",
    "gcloud",
    "autostart",
    "systemd",
];

#[derive(Debug, Serialize, Deserialize)]
struct RuleFile {
    format: String,
    version: u32,
    app_id: u32,
    links: Vec<LinkRule>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LinkRule {
    platform: String,
    /// `%Root 名%` 加相对路径。
    folder: String,
    cloud_folder: String,
    files_in_steam: bool,
}

/// 把一个游戏的链接写成规则文件的内容。
pub fn export(steam: &VdfParser, app_id: u32) -> Result<String> {
    let places = Places::of(steam, app_id);
    let links = manager(steam)?
        .get_configs_for_app(app_id)?
        .iter()
        .map(|link| places.rule(link))
        .collect::<Result<_>>()?;
    Ok(serde_json::to_string_pretty(&RuleFile {
        format: FORMAT.to_string(),
        version: VERSION,
        app_id,
        links,
    })?)
}

/// 登记规则文件里的链接，返回新登记的数量。有一条不能用时一条都不登记。
pub fn import(steam: &VdfParser, app_id: u32, text: &str) -> Result<usize> {
    let rules = read(text, app_id)?;
    let places = Places::of(steam, app_id);
    let manager = manager(steam)?;
    let known = manager.get_configs_for_app(app_id)?;
    let mut added = Vec::new();
    for rule in &rules {
        let link = places.link(app_id, rule)?;
        manager.check(&link)?;
        let folder = link.local_path.display();
        ensure!(
            !leaves_sandbox(steam.get_steam_path(), &link.local_path),
            say!(
                "这个文件夹在 Steam 的沙箱外面: {folder}",
                "This folder is outside Steam's sandbox: {folder}"
            )
        );
        let same = |other: &SymlinkConfig| {
            other.local_path == link.local_path && other.remote_subfolder == link.remote_subfolder
        };
        if !known.iter().chain(&added).any(same) {
            added.push(link);
        }
    }
    let count = added.len();
    for link in added {
        manager.add_config(link)?;
    }
    Ok(count)
}

fn manager(steam: &VdfParser) -> Result<SymlinkManager> {
    SymlinkManager::new(
        steam.get_steam_path().to_path_buf(),
        steam.get_user_id().to_string(),
    )
}

// 这个系统能用的规则
fn read(text: &str, app_id: u32) -> Result<Vec<LinkRule>> {
    let file: RuleFile = serde_json::from_str(text)
        .ok()
        .filter(|file: &RuleFile| file.format == FORMAT)
        .context(say!(
            "这不是链接规则文件",
            "This is not a file of link rules"
        ))?;
    ensure!(
        file.version <= VERSION,
        say!(
            "这个规则文件是更新的版本写的，请先更新程序",
            "A newer version of the app wrote this file. Update the app first"
        )
    );
    let other = file.app_id;
    ensure!(
        other == app_id,
        say!(
            "这些规则是给另一个游戏的: App {other}",
            "These rules are for another game: App {other}"
        )
    );
    let rules: Vec<_> = file
        .links
        .into_iter()
        .filter(|rule| rule.platform == get_current_platform())
        .collect();
    ensure!(
        !rules.is_empty(),
        say!(
            "里面没有适用于这个系统的规则",
            "It has no rules for this system"
        )
    );
    Ok(rules)
}

// 规则里的 Root 和占位符在这台电脑上是什么
struct Places {
    steam: PathBuf,
    roots: Vec<(RootType, PathBuf)>,
    accounts: Vec<(&'static str, String)>,
}

impl Places {
    fn of(steam: &VdfParser, app_id: u32) -> Self {
        let own: &[RootType] = match get_current_platform() {
            "windows" => &WINDOWS_ROOTS,
            "macos" => &MAC_ROOTS,
            _ => &LINUX_ROOTS,
        };
        // Linux 上只有 Proton 游戏才有 Windows 的文件夹
        let proton: &[RootType] = match get_current_platform() {
            "linux" => &WINDOWS_ROOTS,
            _ => &[],
        };
        let folder = |root: &RootType| {
            let file =
                game_files::local_path(steam, app_id, &game_files::cloud_name(root.to_u32(), "x"))?;
            Some((*root, file.parent()?.to_path_buf()))
        };
        let in_proton = |(_, folder): &(RootType, PathBuf)| {
            folder
                .components()
                .any(|part| part.as_os_str() == "drive_c")
        };
        let account = steam.get_user_id();
        let id64 = account.parse::<u64>().map(|id| id + STEAM_ID64_BASE);
        Self {
            steam: steam.get_steam_path().to_path_buf(),
            roots: std::iter::once(&RootType::GameInstall)
                .chain(own)
                .filter_map(folder)
                .chain(proton.iter().filter_map(folder).filter(in_proton))
                .collect(),
            accounts: id64
                .map(|id64| {
                    vec![
                        ("{64BitSteamID}", id64.to_string()),
                        ("{Steam3AccountID}", account.to_string()),
                    ]
                })
                .unwrap_or_default(),
        }
    }

    fn rule(&self, link: &SymlinkConfig) -> Result<LinkRule> {
        let folder = link.local_path.display();
        let (root, rest) = self
            .roots
            .iter()
            .filter_map(|(root, base)| Some((root, base, link.local_path.strip_prefix(base).ok()?)))
            .max_by_key(|(_, base, _)| base.components().count())
            .map(|(root, _, rest)| (root, rest))
            .ok_or_else(|| {
                anyhow!(say!(
                    "别人的电脑上不会有这个文件夹，不能写成规则: {folder}",
                    "Other computers do not have this folder, so it cannot become a rule: {folder}"
                ))
            })?;
        let rest: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
        let rule = LinkRule {
            platform: get_current_platform().to_string(),
            folder: self.without_account(&format!("%{}%{}", root.to_name(), rest.join("/"))),
            cloud_folder: self.without_account(&link.remote_subfolder),
            files_in_steam: link.direction == LinkDirection::LocalToRemote,
        };
        // 自己导不回来的规则，别人也导不了
        self.link(link.app_id, &rule)?;
        Ok(rule)
    }

    fn link(&self, app_id: u32, rule: &LinkRule) -> Result<SymlinkConfig> {
        let folder = self.with_account(&rule.folder);
        let place = folder
            .strip_prefix('%')
            .and_then(|folder| folder.split_once('%'))
            .and_then(|(name, rest)| {
                let (_, base) = self.roots.iter().find(|(root, _)| root.to_name() == name)?;
                match rest {
                    "" => Some(base.clone()),
                    _ => path_within(base, rest).ok(),
                }
            })
            .filter(|place| self.may_be_shared(place))
            .ok_or_else(|| {
                anyhow!(say!(
                    "规则里的文件夹在这台电脑上没有对应位置，或不允许使用: {folder}",
                    "A folder in the rules has no place on this computer or is not allowed: {folder}"
                ))
            })?;
        let direction = if rule.files_in_steam {
            LinkDirection::LocalToRemote
        } else {
            LinkDirection::RemoteToLocal
        };
        let cloud_folder = self.with_account(&rule.cloud_folder);
        Ok(SymlinkConfig::new(app_id, direction, place, cloud_folder))
    }

    // 规则可能来自别人，只能指向像是游戏存档的文件夹：不能是装着别的程序的大文件夹、
    // Steam 自己的文件夹、隐藏文件夹，或存着密码和开机启动项的地方
    fn may_be_shared(&self, place: &Path) -> bool {
        let place = real_place(place);
        let roots: Vec<_> = self
            .roots
            .iter()
            .map(|(root, base)| (*root, real_place(base)))
            .collect();
        let in_game = roots
            .iter()
            .any(|(root, base)| *root == RootType::GameInstall && place.starts_with(base));
        if !in_game
            && (roots.iter().any(|(_, base)| base.starts_with(&place))
                || place.starts_with(real_place(&self.steam)))
        {
            return false;
        }
        let Some((root, rest)) = roots
            .iter()
            .filter_map(|(root, base)| Some((root, base, place.strip_prefix(base).ok()?)))
            .max_by_key(|(_, base, _)| base.components().count())
            .map(|(root, _, rest)| (root, rest.to_string_lossy().into_owned()))
        else {
            return false;
        };
        // Windows 会忽略名字末尾的点和空格
        let mut parts = rest
            .split(['/', '\\'])
            .map(|part| part.trim_end_matches(['.', ' ']))
            .peekable();
        let private: &[&str] = match root {
            RootType::GameInstall => &[],
            // 里面能放存档的几个文件夹各有自己的 Root
            RootType::MacHome => &["Library"],
            RootType::WindowsHome => &["AppData"],
            _ => &PRIVATE_FOLDERS,
        };
        let is_private = parts.peek().is_some_and(|first| {
            first.starts_with("com.apple.")
                || private.iter().any(|name| name.eq_ignore_ascii_case(first))
        });
        !is_private && !parts.any(|part| part.starts_with('.'))
    }

    fn without_account(&self, text: &str) -> String {
        self.accounts
            .iter()
            .fold(text.to_string(), |text, (name, id)| text.replace(id, name))
    }

    fn with_account(&self, text: &str) -> String {
        self.accounts
            .iter()
            .fold(text.to_string(), |text, (name, id)| text.replace(name, id))
    }
}

// 上级文件夹的真实位置加自己的名字；自己可能就是一条建好的链接，不跟过去
fn real_place(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or(path);
    let existing = parent.ancestors().find(|folder| folder.exists());
    existing
        .and_then(|folder| {
            let rest = path.strip_prefix(folder).ok()?;
            Some(folder.canonicalize().ok()?.join(rest))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(home: &str) -> Places {
        let home = std::env::temp_dir().join(home);
        Places {
            steam: home.join("Support/Steam"),
            roots: vec![
                (
                    RootType::GameInstall,
                    home.join("Support/Steam/steamapps/common/Game"),
                ),
                (RootType::MacAppSupport, home.join("Support")),
                (RootType::MacHome, home),
            ],
            accounts: vec![
                ("{64BitSteamID}", "76561197960265730".to_string()),
                ("{Steam3AccountID}", "4242".to_string()),
            ],
        }
    }

    fn file(app_id: u32, platform: &str) -> String {
        serde_json::json!({
            "format": FORMAT, "version": VERSION, "app_id": app_id,
            "links": [{"platform": platform, "folder": "%MacHome%a", "cloud_folder": "a", "files_in_steam": false}],
        })
        .to_string()
    }

    #[test]
    fn a_rule_names_no_user_and_finds_the_same_folder_elsewhere() {
        let (ada, ben) = (places("ada"), places("ben"));
        let saves = ada.roots[1].1.join("Game/4242/Saves");
        let link = SymlinkConfig::new(480, LinkDirection::LocalToRemote, saves, "s".to_string());

        let rule = ada.rule(&link).unwrap();
        assert_eq!(rule.folder, "%MacAppSupport%Game/{Steam3AccountID}/Saves");

        let there = ben.link(480, &rule).unwrap();
        assert_eq!(there.local_path, ben.roots[1].1.join("Game/4242/Saves"));
        assert_eq!(there.direction, LinkDirection::LocalToRemote);
    }

    #[test]
    fn a_folder_only_this_computer_has_is_no_rule() {
        let folder = std::env::temp_dir().join("elsewhere");
        let link = SymlinkConfig::new(480, LinkDirection::RemoteToLocal, folder, "s".to_string());
        assert!(places("ada").rule(&link).is_err());
    }

    #[test]
    fn a_rule_only_leads_to_folders_that_can_hold_saves() {
        for folder in [
            "%MacHome%../ben",
            "%MacHome%/etc",
            "%MacHome%",
            "%MacHome%.ssh",
            r"%MacHome%a\.ssh",
            "%MacHome%Library/Keychains",
            "%MacHome%Support",
            "%MacAppSupport%Steam/config",
            "%MacAppSupport%google. /Chrome",
            "%Unknown%a",
            "/etc",
            "a",
        ] {
            let rule = LinkRule {
                platform: get_current_platform().to_string(),
                folder: folder.to_string(),
                cloud_folder: "s".to_string(),
                files_in_steam: false,
            };
            assert!(places("ada").link(480, &rule).is_err(), "{folder}");
        }
        for folder in ["%GameInstall%", "%GameInstall%Saves", "%MacHome%Games/a"] {
            let rule = LinkRule {
                platform: get_current_platform().to_string(),
                folder: folder.to_string(),
                cloud_folder: "s".to_string(),
                files_in_steam: false,
            };
            assert!(places("ada").link(480, &rule).is_ok(), "{folder}");
        }
    }

    #[test]
    fn only_rules_for_this_game_and_system_are_read() {
        let here = get_current_platform();
        assert_eq!(read(&file(480, here), 480).unwrap().len(), 1);
        assert!(read(&file(481, here), 480).is_err());
        assert!(read(&file(480, "other"), 480).is_err());
        assert!(read("{}", 480).is_err());
    }
}
