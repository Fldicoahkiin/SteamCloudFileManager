//! 一个游戏的云文件：把云端、本地磁盘和 Steam 的本地记录合到一起。

use crate::cloud_service::RemoteFile;
use crate::downloader::path_within;
use crate::path_resolver::{
    RootType, SaveFileConfig, get_root_type_name, leaves_sandbox, platform_matches_current,
    resolve_cloud_file_path,
};
use crate::vdf_parser::VdfParser;
use anyhow::Result;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

// Steam 输入把每个游戏的手柄配置存在这个应用里
const CONTROLLER_LAYOUTS: u32 = 241_100;

// Steam 在自动云的每个文件夹里放的标记，不是存档
const AUTO_CLOUD_MARK: &str = "steam_autocloud.vdf";

// 规则写得太宽时，不把整个磁盘翻一遍
const MOST_ENTRIES: usize = 20_000;

/// 文件在一侧的样子。
#[derive(Debug, Clone, PartialEq)]
pub struct FileVersion {
    /// Steam 的记录里没有写时为 `None`。
    pub size: Option<u64>,
    /// Unix 秒；没有记录时为 `None`。
    pub time: Option<i64>,
    /// 小写十六进制；没有计算或没有记录时为 `None`。
    pub sha1: Option<String>,
}

/// 云端和本地的关系。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Synced,
    LocalNewer,
    CloudNewer,
    /// 内容不同，但时间分不出先后。
    Different,
    CloudOnly,
    LocalOnly,
    /// 两边都没有，只剩 Steam 的记录。
    RecordOnly,
}

/// Steam 写在 remotecache.vdf 里的记录。
#[derive(Debug, Clone, PartialEq)]
pub struct SyncRecord {
    pub sync_state: i32,
    pub persist_state: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameFile {
    /// 云服务里的名字，例如 `%GameInstall%Saves/1.sav`。
    pub cloud_name: String,
    pub root: u32,
    /// 不含 Root 的名字。
    pub name: String,
    pub cloud: Option<FileVersion>,
    pub local: Option<FileVersion>,
    /// 文件在这台电脑上的位置，不管现在有没有。
    pub local_path: Option<PathBuf>,
    pub record: Option<SyncRecord>,
    pub status: FileStatus,
}

/// 读取一个游戏的全部云文件。有 `live` 时云端以它为准，否则用 Steam 上次同步的记录。
pub fn load(steam: &VdfParser, app_id: u32, live: Option<&[RemoteFile]>) -> Result<Vec<GameFile>> {
    let records = match steam.parse_remotecache(app_id) {
        Ok(records) => records,
        // 没在这台电脑上同步过的游戏没有记录
        Err(_) if live.is_some() => Vec::new(),
        Err(e) => return Err(e),
    };
    let rules = match steam.get_ufs_config(app_id) {
        Ok(ufs) => {
            if !ufs.rootoverrides.is_empty() {
                crate::path_resolver::set_root_overrides_cache(app_id, ufs.rootoverrides);
            }
            ufs.savefiles
        }
        Err(_) => Vec::new(),
    };

    let mut files: BTreeMap<String, GameFile> = BTreeMap::new();
    for record in records {
        let cloud = (live.is_none() && record.has_cloud_copy()).then(|| FileVersion {
            size: record.describes_cloud_copy().then_some(record.size),
            time: Some(if record.is_changed_locally() {
                record.remote_time
            } else {
                record.timestamp
            })
            .filter(|time| *time > 0),
            sha1: known_sha(&record.sha).filter(|_| record.describes_cloud_copy()),
        });
        let cloud_name = cloud_name(record.root, &record.filename);
        files.insert(
            cloud_name.clone(),
            GameFile {
                cloud_name,
                root: record.root,
                name: record.filename.clone(),
                cloud,
                local: None,
                local_path: None,
                record: Some(SyncRecord {
                    sync_state: record.sync_state,
                    persist_state: record.persist_state,
                }),
                status: FileStatus::RecordOnly,
            },
        );
    }
    for remote in live.unwrap_or_default() {
        let version = FileVersion {
            size: Some(u64::from(remote.file_size)),
            time: i64::try_from(remote.timestamp)
                .ok()
                .filter(|time| *time > 0),
            sha1: known_sha(&remote.file_sha),
        };
        let (root, name) = split_cloud_name(&remote.filename);
        files
            .entry(remote.filename.clone())
            .or_insert_with(|| GameFile {
                cloud_name: remote.filename.clone(),
                root,
                name: name.to_string(),
                cloud: None,
                local: None,
                local_path: None,
                record: None,
                status: FileStatus::CloudOnly,
            })
            .cloud = Some(version);
    }
    // 还没同步过的存档，Steam 没有记录，云端也没有，只能按规则去文件夹里找
    let known: BTreeSet<String> = files.keys().map(|name| same_name(name)).collect();
    for (root, name) in saves_on_disk(steam, app_id, &rules) {
        let cloud_name = cloud_name(root, &name);
        if !known.contains(&same_name(&cloud_name)) {
            files.entry(cloud_name.clone()).or_insert(GameFile {
                cloud_name,
                root,
                name,
                cloud: None,
                local: None,
                local_path: None,
                record: None,
                status: FileStatus::LocalOnly,
            });
        }
    }

    Ok(files
        .into_values()
        .map(|mut file| {
            file.local_path = local_path(steam, app_id, &file.cloud_name);
            file.local = file
                .local_path
                .as_deref()
                .and_then(|path| local_version(path, file.cloud.as_ref()));
            file.status = status(file.cloud.as_ref(), file.local.as_ref());
            file
        })
        .collect())
}

// Steam 记录里的大小写和斜杠可能和规则、磁盘上的不同
fn same_name(cloud_name: &str) -> String {
    cloud_name.replace('\\', "/").to_lowercase()
}

// 这台电脑上符合存档规则的文件：Root 和不含 Root 的名字
fn saves_on_disk(steam: &VdfParser, app_id: u32, rules: &[SaveFileConfig]) -> Vec<(u32, String)> {
    let named = |rule: &SaveFileConfig| {
        let found = save_rules(steam, app_id, std::slice::from_ref(rule)).pop()?;
        let root = rule.root_type?.to_u32();
        let below = name_below(&rule_path(steam, &rule.path));
        let files = files_below(&found.folder?, rule).into_iter();
        Some(files.map(move |name| (root, below(&name))))
    };
    rules.iter().filter_map(named).flatten().collect()
}

// 规则文件夹里的文件在 Root 下的名字
fn name_below(path: &str) -> impl Fn(&str) -> String + use<> {
    let folder = match path {
        "" | "." => String::new(),
        _ => format!("{path}/"),
    };
    move |name| format!("{folder}{name}")
}

/// 一条规则的文件在云端的哪个文件夹，例如 `%GameInstall%Saves/`。
pub fn cloud_folder(steam: &VdfParser, rule: &SaveFileConfig) -> Option<String> {
    let below = name_below(&rule_path(steam, &rule.path));
    Some(cloud_name(rule.root_type?.to_u32(), &below("")))
}

/// 一条规则在这台电脑上找到的文件。
#[derive(Debug, Clone, PartialEq)]
pub struct RuleFile {
    pub cloud_name: String,
    pub path: PathBuf,
    pub size: u64,
    /// Unix 秒。
    pub time: Option<i64>,
}

/// 一条规则在这台电脑上对应的文件夹，和里面符合规则的文件，按名字排列。不看规则用于哪个系统。
pub fn preview_rule(
    steam: &VdfParser,
    app_id: u32,
    rule: &SaveFileConfig,
) -> (Option<PathBuf>, Vec<RuleFile>) {
    let here = SaveFileConfig {
        platforms: Vec::new(),
        ..rule.clone()
    };
    let folder = save_rules(steam, app_id, std::slice::from_ref(&here))
        .pop()
        .and_then(|rule| rule.folder);
    let (Some(folder), Some(root)) = (folder, rule.root_type) else {
        return (None, Vec::new());
    };
    let below = name_below(&rule_path(steam, &rule.path));
    let mut names = files_below(&folder, &here);
    names.sort();
    let files = names
        .into_iter()
        .filter_map(|name| {
            let path = folder.join(&name);
            let version = local_version(&path, None)?;
            Some(RuleFile {
                cloud_name: cloud_name(root.to_u32(), &below(&name)),
                path,
                size: version.size?,
                time: version.time,
            })
        })
        .collect();
    (Some(folder), files)
}

// 每个系统自己的 Root，用 Steamworks 的写法
const ROOTS_HERE: &[&str] = if cfg!(target_os = "windows") {
    &[
        "WinAppDataLocalLow",
        "WinAppDataLocal",
        "WinAppDataRoaming",
        "WinSavedGames",
        "WinMyDocuments",
        "WindowsHome",
    ]
} else if cfg!(target_os = "macos") {
    &["MacAppSupport", "MacDocuments", "MacHome"]
} else {
    &["LinuxXdgDataHome", "LinuxXdgConfigHome", "LinuxHome"]
};

/// 规则里怎么写一个文件夹：Root 和它下面的路径。最靠近它的 Root 优先；哪个都到不了时为 `None`。
pub fn rule_for_folder(
    steam: &VdfParser,
    app_id: u32,
    folder: &Path,
) -> Option<(&'static str, String)> {
    let base = |root: &str| {
        let rule = SaveFileConfig {
            root: root.to_string(),
            root_type: RootType::from_name(root),
            ..Default::default()
        };
        preview_folder(steam, app_id, &rule)
    };
    std::iter::once("App Install Directory")
        .chain(ROOTS_HERE.iter().copied())
        .filter_map(|root| {
            let base = base(root)?;
            let path = folder.strip_prefix(&base).ok()?;
            let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
            Some((base.components().count(), root, parts?.join("/")))
        })
        // 一样近时用排在前面的
        .rev()
        .max_by_key(|(depth, _, _)| *depth)
        .map(|(_, root, path)| (root, path))
}

fn preview_folder(steam: &VdfParser, app_id: u32, rule: &SaveFileConfig) -> Option<PathBuf> {
    let rules = save_rules(steam, app_id, std::slice::from_ref(rule));
    rules.into_iter().next()?.folder
}

// `folder` 里符合规则的文件，名字从 `folder` 算起，用 `/` 分隔。不跟着软链接走，免得绕圈
fn files_below(folder: &Path, rule: &SaveFileConfig) -> Vec<String> {
    let pattern = rule.pattern.to_lowercase();
    let mut found = Vec::new();
    let mut seen = 0;
    let mut folders = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, above)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOST_ENTRIES {
                tracing::warn!("存档规则下的文件太多，只看了一部分: {}", folder.display());
                return found;
            }
            // 云端的名字是 UTF-8
            let Ok(file) = entry.file_name().into_string() else {
                continue;
            };
            let name = format!("{above}{file}");
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && rule.recursive => {
                    folders.push((entry.path(), format!("{name}/")));
                }
                Ok(kind) if kind.is_file() => {
                    let file = file.to_lowercase();
                    if file != AUTO_CLOUD_MARK && matches_pattern(&pattern, &file) {
                        found.push(name);
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// 一个云文件在这台电脑上的位置，不管现在有没有。
pub fn local_path(steam: &VdfParser, app_id: u32, cloud_name: &str) -> Option<PathBuf> {
    let (root, name) = split_cloud_name(cloud_name);
    // 不知道有没有替换规则时不猜位置，否则会读写另一个文件夹；Root 0 没有这种规则
    if root != 0 {
        crate::path_resolver::ensure_root_overrides(app_id, || {
            Ok(steam.get_ufs_config(app_id)?.rootoverrides)
        })
        .inspect_err(|e| tracing::warn!("读不到 App {app_id} 的路径规则: {e:#}"))
        .ok()?;
    }
    resolve_cloud_file_path(
        root,
        name,
        steam.get_steam_path(),
        steam.get_user_id(),
        app_id,
    )
    .ok()
    .filter(|path| !leaves_sandbox(steam.get_steam_path(), path))
}

/// 这个名字是不是这个应用的存档：在 Steam 的记录里，或符合应用的存档规则。
/// 备份清单可能来自别处，写到本地之前要用它确认，否则清单能把文件写到用户目录的任何地方。
pub fn is_save(steam: &VdfParser, app_id: u32, cloud_name: &str) -> bool {
    let (root, name) = split_cloud_name(cloud_name);
    if !stays_in_its_root(root, name) {
        return false;
    }
    let recorded = || {
        steam
            .parse_remotecache(app_id)
            .unwrap_or_default()
            .iter()
            .any(|record| record.root == root && record.filename == name)
    };
    let ruled = || {
        steam
            .get_ufs_config(app_id)
            .is_ok_and(|ufs| ufs.savefiles.iter().any(|rule| follows(rule, root, name)))
    };
    // Root 0 是 Steam 给这个应用单独留的目录；手柄配置没有存档规则，删掉以后也没有记录
    root == 0 || is_controller_layout(app_id, root, name) || recorded() || ruled()
}

/// Steam 按哪些规则找一个游戏的存档。
#[derive(Debug, Clone, PartialEq)]
pub struct SaveRule {
    pub root: String,
    pub path: String,
    pub pattern: String,
    pub recursive: bool,
    /// 只用于这些系统；空表示都用。
    pub platforms: Vec<String>,
    /// 用于这台电脑的系统。
    pub applies: bool,
    /// 在这台电脑上对应的文件夹，不管它存不存在。
    pub folder: Option<PathBuf>,
}

// 规则里的文件夹：填好账号编号，用 `/` 分隔，两头没有 `/`
fn rule_path(steam: &VdfParser, path: &str) -> String {
    let account = steam.get_user_id();
    let id64 = account
        .parse::<u64>()
        .map(|id| (id + crate::user_manager::STEAM_ID64_BASE).to_string())
        .unwrap_or_default();
    path.replace("{64BitSteamID}", &id64)
        .replace("{Steam3AccountID}", account)
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_matches('/')
        .to_string()
}

pub fn save_rules(steam: &VdfParser, app_id: u32, rules: &[SaveFileConfig]) -> Vec<SaveRule> {
    rules
        .iter()
        .map(|rule| {
            let applies = platform_matches_current(&rule.platforms);
            let path = rule_path(steam, &rule.path);
            // 规则说的是文件夹；借一个文件名来找它
            let file = match path.as_str() {
                "" | "." => "file".to_string(),
                _ => format!("{path}/file"),
            };
            let folder = rule
                .root_type
                .filter(|_| applies)
                .and_then(|root| local_path(steam, app_id, &cloud_name(root.to_u32(), &file)))
                .and_then(|file| Some(file.parent()?.to_path_buf()));
            SaveRule {
                root: rule.root.clone(),
                path: rule.path.clone(),
                pattern: rule.pattern.clone(),
                recursive: rule.recursive,
                platforms: rule.platforms.clone(),
                applies,
                folder,
            }
        })
        .collect()
}

// 不含 `..` 和绝对路径；`%名字%` 开头却不认识的 Root 会被当成 Root 0，Steam 可能另有解释，也不接受
fn stays_in_its_root(root: u32, name: &str) -> bool {
    path_within(Path::new(""), name).is_ok() && !(root == 0 && name.starts_with('%'))
}

// `<账号>/config/<App ID>/<文件>.vdf` 或 `<账号>/config/<文件>.vdf`
fn is_controller_layout(app_id: u32, root: u32, name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    let (account, folder, file) = match parts[..] {
        [account, "config", file] => (account, None, file),
        [account, "config", folder, file] => (account, Some(folder), file),
        _ => return false,
    };
    let is_number = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    app_id == CONTROLLER_LAYOUTS
        && root == RootType::GameInstall.to_u32()
        && is_number(account)
        && folder.is_none_or(is_number)
        && file.ends_with(".vdf")
        && !name.contains('\\')
}

fn follows(rule: &SaveFileConfig, root: u32, name: &str) -> bool {
    if rule.root_type.map(RootType::to_u32) != Some(root) {
        return false;
    }
    let parts = |path: &str| -> Vec<String> {
        path.split(['/', '\\'])
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_lowercase)
            .collect()
    };
    let (folder, name) = (parts(&rule.path), parts(name));
    let Some((file, folders)) = name.split_last() else {
        return false;
    };
    folders.len() >= folder.len()
        && (rule.recursive || folders.len() == folder.len())
        // `{64BitSteamID}` 这类占位符对应账号编号
        && folder.iter().zip(folders).all(|(rule, part)| {
            rule == part || (rule.starts_with('{') && part.chars().all(|c| c.is_ascii_digit()))
        })
        && matches_pattern(&rule.pattern.to_lowercase(), file)
}

// 只有 `*` 是通配符；空的规则表示全部
fn matches_pattern(pattern: &str, name: &str) -> bool {
    // 和 Windows 的通配符一样，也包括没有扩展名的文件
    if pattern == "*.*" {
        return true;
    }
    let Some((start, rest)) = pattern.split_once('*') else {
        return pattern.is_empty() || pattern == name;
    };
    let Some(mut name) = name.strip_prefix(start) else {
        return false;
    };
    let mut pieces: Vec<&str> = rest.split('*').collect();
    let end = pieces.pop().unwrap_or_default();
    for piece in pieces {
        match name.find(piece) {
            Some(at) => name = &name[at + piece.len()..],
            None => return false,
        }
    }
    name.ends_with(end)
}

/// 云服务里的名字：Root 0 直接用文件名，其余在前面加 `%Root 名%`。
pub fn cloud_name(root: u32, name: &str) -> String {
    match root {
        0 => name.to_string(),
        _ => format!("%{}%{name}", get_root_type_name(root)),
    }
}

fn split_cloud_name(cloud_name: &str) -> (u32, &str) {
    cloud_name
        .strip_prefix('%')
        .and_then(|rest| rest.split_once('%'))
        .and_then(|(root_name, name)| {
            let root = (1..64).find(|root| get_root_type_name(*root) == root_name)?;
            Some((root, name))
        })
        .unwrap_or((0, cloud_name))
}

fn known_sha(sha: &str) -> Option<String> {
    sha.chars()
        .any(|c| c != '0')
        .then(|| sha.to_ascii_lowercase())
}

// 大小和云端一样时才算 SHA-1，不一样已经能断定内容不同
fn local_version(path: &Path, cloud: Option<&FileVersion>) -> Option<FileVersion> {
    let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let same_size = cloud.is_some_and(|cloud| cloud.size == Some(metadata.len()));
    Some(FileVersion {
        size: Some(metadata.len()),
        time: metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|age| i64::try_from(age.as_secs()).ok()),
        sha1: same_size.then(|| file_sha1(path).ok()).flatten(),
    })
}

/// 文件内容的 SHA-1，小写十六进制。
pub fn file_sha1(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(crate::cloud_service::hex(&hasher.finalize())),
            read => hasher.update(&buffer[..read]),
        }
    }
}

fn status(cloud: Option<&FileVersion>, local: Option<&FileVersion>) -> FileStatus {
    let (cloud, local) = match (cloud, local) {
        (Some(cloud), Some(local)) => (cloud, local),
        (Some(_), None) => return FileStatus::CloudOnly,
        (None, Some(_)) => return FileStatus::LocalOnly,
        (None, None) => return FileStatus::RecordOnly,
    };
    if cloud.size == local.size && cloud.sha1.is_some() && cloud.sha1 == local.sha1 {
        return FileStatus::Synced;
    }
    match (cloud.time, local.time) {
        (Some(cloud), Some(local)) if local > cloud => FileStatus::LocalNewer,
        (Some(cloud), Some(local)) if cloud > local => FileStatus::CloudNewer,
        _ => FileStatus::Different,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(size: u64, time: i64, sha1: &str) -> FileVersion {
        FileVersion {
            size: Some(size),
            time: Some(time),
            sha1: Some(sha1.to_string()),
        }
    }

    #[test]
    fn a_cloud_name_keeps_its_root() {
        assert_eq!(cloud_name(1, "Saves/1.sav"), "%GameInstall%Saves/1.sav");
        assert_eq!(cloud_name(0, "1.sav"), "1.sav");
        assert_eq!(
            split_cloud_name("%GameInstall%Saves/1.sav"),
            (1, "Saves/1.sav")
        );
        assert_eq!(split_cloud_name("100%.sav"), (0, "100%.sav"));
    }

    #[test]
    fn only_names_under_the_games_save_rules_are_its_saves() {
        let rule = SaveFileConfig {
            root_type: Some(RootType::MacHome),
            path: "Library/Game/{64BitSteamID}".to_string(),
            pattern: "*.sav".to_string(),
            recursive: true,
            ..Default::default()
        };
        for (name, expected) in [
            ("Library/Game/76561/1.sav", true),
            (r"library\game\76561\slot\1.sav", true),
            ("Library/Game/76561/run.sh", false),
            ("Library/Game/other/1.sav", false),
            (".zshrc", false),
        ] {
            assert_eq!(
                follows(&rule, RootType::MacHome.to_u32(), name),
                expected,
                "{name}"
            );
        }
        assert!(!follows(&rule, 1, "Library/Game/76561/1.sav"));
    }

    #[test]
    fn a_name_that_leaves_its_root_is_no_save() {
        for name in [
            "../1.sav",
            r"a\..\..\1.sav",
            "/etc/passwd",
            "%machome%.zshrc",
            "%NoSuchRoot%1.sav",
        ] {
            let (root, name) = split_cloud_name(name);
            assert!(!stays_in_its_root(root, name), "{name}");
        }
        assert!(stays_in_its_root(0, "saves/1.sav"));
        assert!(stays_in_its_root(1, "100%.sav"));
    }

    #[test]
    fn a_controller_layout_has_one_exact_shape() {
        let is_layout = |name| is_controller_layout(CONTROLLER_LAYOUTS, 1, name);
        assert!(is_layout("1021/config/504230/controller_mobile_touch.vdf"));
        assert!(is_layout("1021/config/preferences_MT-1.vdf"));
        assert!(!is_layout("1021/config/../../run.vdf"));
        assert!(!is_layout(r"1021/config/504230/..\..\run.vdf"));
        assert!(!is_layout("1021/config/504230/run.sh"));
        assert!(!is_controller_layout(480, 1, "1021/config/preferences.vdf"));
    }

    #[test]
    fn a_pattern_matches_whole_names() {
        assert!(matches_pattern("save*.d*t", "save01.dat"));
        assert!(matches_pattern("", "anything"));
        assert!(matches_pattern("*.*", "anything"));
        assert!(!matches_pattern("*.sav", "1.sav.exe"));
        assert!(!matches_pattern("save.dat", "save.dat2"));
    }

    #[test]
    fn the_same_content_is_synced_whatever_the_times_say() {
        assert_eq!(
            status(Some(&version(3, 10, "aa")), Some(&version(3, 99, "aa"))),
            FileStatus::Synced
        );
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_is_named_from_the_nearest_root() {
        let steam = tempfile::tempdir().unwrap();
        let steam = VdfParser::at(steam.path(), "1");
        // 一个没有替换规则的应用
        let app = 990_001;
        crate::path_resolver::set_root_overrides_cache(app, Vec::new());
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        let (folder, root) = if cfg!(target_os = "macos") {
            ("Library/Application Support", "MacAppSupport")
        } else {
            (".config", "LinuxXdgConfigHome")
        };

        let named = |folder: PathBuf| rule_for_folder(&steam, app, &folder);

        assert_eq!(
            named(home.join(folder).join("Game/Saves")),
            Some((root, "Game/Saves".to_string()))
        );
        assert_eq!(named(PathBuf::from("/somewhere/else")), None);
    }

    #[test]
    fn saves_steam_has_not_recorded_are_found_by_the_rules() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["1.SAV", "slot/2.sav", "notes.txt", AUTO_CLOUD_MARK] {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "one").unwrap();
        }
        let rule = |pattern: &str, recursive| SaveFileConfig {
            pattern: pattern.to_string(),
            recursive,
            ..Default::default()
        };
        let found = |rule| {
            let mut names = files_below(folder.path(), &rule);
            names.sort();
            names
        };

        assert_eq!(found(rule("*.sav", true)), ["1.SAV", "slot/2.sav"]);
        assert_eq!(found(rule("*.sav", false)), ["1.SAV"]);
        assert_eq!(found(rule("*", true)), ["1.SAV", "notes.txt", "slot/2.sav"]);
    }

    #[test]
    fn different_content_is_ordered_by_time() {
        assert_eq!(
            status(Some(&version(3, 10, "aa")), Some(&version(3, 99, "bb"))),
            FileStatus::LocalNewer
        );
        assert_eq!(
            status(Some(&version(3, 99, "aa")), Some(&version(4, 10, "bb"))),
            FileStatus::CloudNewer
        );
    }

    // 没连上 Steam 时，本地有一个内容是 one 的 1.sav，Steam 的记录是这样
    fn offline_file(size: u32, sha1: &str, times: u32, sync_state: u32) -> GameFile {
        let steam = tempfile::tempdir().unwrap();
        let app = steam.path().join("userdata/1/480");
        std::fs::create_dir_all(app.join("remote")).unwrap();
        std::fs::write(app.join("remote/1.sav"), "one").unwrap();
        let record = format!(
            "\"480\"\n{{\n\t\"1.sav\"\n\t{{\n\t\t\"root\"\t\t\"0\"\n\t\t\"size\"\t\t\"{size}\"\n\t\t\"time\"\t\t\"{times}\"\n\t\t\"remotetime\"\t\t\"{times}\"\n\t\t\"sha\"\t\t\"{sha1}\"\n\t\t\"syncstate\"\t\t\"{sync_state}\"\n\t\t\"persiststate\"\t\t\"0\"\n\t}}\n}}\n"
        );
        std::fs::write(app.join("remotecache.vdf"), record).unwrap();
        load(&VdfParser::at(steam.path(), "1"), 480, None)
            .unwrap()
            .remove(0)
    }

    const ONE: &str = "fe05bcdcdc4928012781a5f1a2a77cbb5398e106";

    #[test]
    fn a_synced_record_describes_both_sides() {
        assert_eq!(offline_file(3, ONE, 5, 1).status, FileStatus::Synced);
    }

    #[test]
    fn a_conflict_is_not_taken_for_synced() {
        let file = offline_file(3, ONE, 5, 4);
        assert_eq!(file.status, FileStatus::LocalNewer);
        assert_eq!(file.cloud.unwrap().size, None);
    }

    #[test]
    fn a_cloud_file_not_downloaded_yet_is_not_taken_for_a_local_one() {
        let file = offline_file(0, &"0".repeat(40), 0, 2);
        assert_eq!(file.status, FileStatus::Different);
    }

    #[test]
    fn a_file_on_one_side_only_says_which() {
        let file = version(3, 10, "aa");
        assert_eq!(status(Some(&file), None), FileStatus::CloudOnly);
        assert_eq!(status(None, Some(&file)), FileStatus::LocalOnly);
        assert_eq!(status(None, None), FileStatus::RecordOnly);
    }
}
