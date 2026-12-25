//! 用户给游戏加的存档规则。写进 Steam 本地的应用信息，排在开发者的规则后面，开发者的一个字节都不动。
//! Steam 重新下载应用信息后会没有这些规则，所以每次由本程序启动 Steam 之前再补一次。

use crate::appinfo::{self, Rewrite};
use crate::config::{self, RootOverrideEntry, SaveFileEntry, UfsGameConfig};
use crate::language::say;
use crate::vdf_parser::VdfParser;
use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};

const SECTION: u8 = 0x00;
const STRING: u8 = 0x01;
const INT32: u8 = 0x02;
const END: u8 = 0x08;

/// 上次写进去之前的内容，去掉规则时用它还原。
#[derive(Serialize, Deserialize)]
struct Applied {
    original: String,
    /// 写进去的内容的 SHA-1；Steam 里的不是它，说明 Steam 已经换过，不能再用 `original`。
    written: String,
}

/// 存着规则和写入记录的文件夹。
pub struct CustomRules {
    folder: PathBuf,
}

impl CustomRules {
    pub fn open() -> Result<Self> {
        Ok(Self {
            folder: config::get_ufs_config_dir()?,
        })
    }

    /// 用户给一个游戏加的规则。
    pub fn get(&self, app_id: u32) -> UfsGameConfig {
        let saved = std::fs::read_to_string(self.rules_file(app_id)).ok();
        saved
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(UfsGameConfig {
                app_id,
                savefiles: Vec::new(),
                root_overrides: Vec::new(),
            })
    }

    /// 存下规则，重启 Steam 时写进去。都删掉时，Steam 里的也会去掉。
    pub fn save(&self, rules: &UfsGameConfig) -> Result<()> {
        for rule in &rules.savefiles {
            check(rule)?;
        }
        std::fs::create_dir_all(&self.folder)?;
        std::fs::write(
            self.rules_file(rules.app_id),
            serde_json::to_string_pretty(rules)?,
        )?;
        Ok(())
    }

    /// 加过规则的游戏，包括规则已经删光、但还留在 Steam 里的。
    pub fn apps(&self) -> Vec<u32> {
        let mut apps: Vec<u32> = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                name.strip_suffix(".json")?.parse().ok()
            })
            .collect();
        apps.sort_unstable();
        apps
    }

    /// Steam 里的和存下的是不是还不一样。
    pub fn is_pending(&self, steam_path: &Path, app_id: u32) -> Result<bool> {
        let mut file = Rewrite::open(steam_path, app_id)?;
        let (_, wanted) = self.wanted(&mut file, app_id)?;
        Ok(wanted != file.vdf(app_id))
    }

    /// 把存下的规则都写进 Steam，返回改了几个游戏。只能在 Steam 退出之后调用。
    pub fn apply(&self, steam_path: &Path) -> Result<usize> {
        let mut changed = 0;
        for app_id in self.apps() {
            let written = self
                .apply_one(steam_path, app_id)
                .with_context(|| say!("应用 {app_id}", "App {app_id}"))?;
            changed += usize::from(written);
        }
        Ok(changed)
    }

    fn apply_one(&self, steam_path: &Path, app_id: u32) -> Result<bool> {
        let mut file = Rewrite::open(steam_path, app_id)?;
        let (original, wanted) = self.wanted(&mut file, app_id)?;
        if wanted == file.vdf(app_id) {
            return Ok(false);
        }
        let applied = Applied {
            original: BASE64_STANDARD.encode(&original),
            written: sha1(&wanted),
        };
        file.replace(app_id, wanted);
        let name = file.path().file_name().unwrap_or_default();
        // 先记下原来的内容：写到一半停电也能还原
        std::fs::write(self.applied_file(app_id), serde_json::to_string(&applied)?)?;
        file.save(&self.folder.join("steam").join(name))
    }

    // 没有自定义规则时的内容，和加上规则以后的内容
    fn wanted(&self, file: &mut Rewrite, app_id: u32) -> Result<(Vec<u8>, Vec<u8>)> {
        let now = file.vdf(app_id).to_vec();
        let applied: Option<Applied> = std::fs::read_to_string(self.applied_file(app_id))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        let original = match applied {
            Some(applied) if applied.written == sha1(&now) => {
                BASE64_STANDARD.decode(applied.original)?
            }
            _ => now,
        };
        let mut mine = self.get(app_id);
        leave_out_known(&mut mine, &original, &file.strings())?;
        let wanted = with_rules(file, &original, &mine)?;
        Ok((original, wanted))
    }

    fn rules_file(&self, app_id: u32) -> PathBuf {
        self.folder.join(format!("{app_id}.json"))
    }

    fn applied_file(&self, app_id: u32) -> PathBuf {
        self.folder.join(format!("{app_id}.applied"))
    }
}

/// 实验功能开着时补上规则。由本程序启动 Steam 之前调用。
pub fn apply_before_start() -> Result<()> {
    if !config::get_config().steam.ufs_injection_enabled {
        return Ok(());
    }
    let steam_path = VdfParser::find_steam_path()?;
    let changed = CustomRules::open()?.apply(&steam_path)?;
    if changed > 0 {
        tracing::info!("已把自定义存档规则写进 {changed} 个游戏");
    }
    Ok(())
}

// 旧界面存的是整张表，里面有开发者自己的规则
fn leave_out_known(mine: &mut UfsGameConfig, vdf: &[u8], strings: &[String]) -> Result<()> {
    let known = VdfParser::extract_ufs_from_binary_vdf(vdf, strings)?;
    let folder = |path: &str| path.replace('\\', "/").trim_matches('/').to_lowercase();
    mine.savefiles.retain(|rule| {
        !known.savefiles.iter().any(|one| {
            one.root == rule.root
                && folder(&one.path) == folder(&rule.path)
                && one.pattern == rule.pattern
        })
    });
    mine.root_overrides.retain(|rule| {
        !known.rootoverrides.iter().any(|one| {
            one.original_root == rule.original_root
                && one.new_root == rule.new_root
                && one
                    .oslist
                    .iter()
                    .any(|os| os.eq_ignore_ascii_case(&rule.os))
        })
    });
    Ok(())
}

fn sha1(data: &[u8]) -> String {
    crate::cloud_service::hex(&Sha1::digest(data))
}

fn check(rule: &SaveFileEntry) -> Result<()> {
    let path = rule.path.trim();
    ensure!(
        !path.split(['/', '\\']).any(|part| part == ".."),
        say!("路径里不能有 ..", "A path cannot contain ..")
    );
    // 空路径加上全部文件，会把整个用户文件夹传上云端
    let is_everything = matches!(rule.pattern.trim(), "" | "*" | "*.*");
    let is_own_folder = rule.root.contains("Install") || rule.root == "SteamCloudDocuments";
    let is_wide = matches!(path, "" | "." | "/") && !is_own_folder;
    ensure!(
        !(is_everything && is_wide),
        say!(
            "请填子文件夹，否则整个 {} 都会同步到云端",
            "Name a folder, or all of {} is synced to the cloud",
            rule.root
        )
    );
    Ok(())
}

// 内容里的几个位置，都是节的结束标记
#[derive(Default)]
struct Places {
    root_end: usize,
    ufs_end: Option<usize>,
    files: Option<List>,
    overrides: Option<List>,
}

#[derive(Default)]
struct List {
    end: usize,
    next: u32,
}

fn find(file: &Rewrite, vdf: &[u8]) -> Result<Places> {
    let damaged = || say!("这个游戏的数据读不懂", "This game's data cannot be read");
    let mut places = Places::default();
    let mut path: Vec<Vec<u8>> = Vec::new();
    let mut pos = 0;
    while let Some(kind) = vdf.get(pos) {
        if *kind == END {
            match path.iter().map(Vec::as_slice).collect::<Vec<_>>()[..] {
                [_] => places.root_end = pos,
                [_, b"ufs"] => places.ufs_end = Some(pos),
                [_, b"ufs", b"savefiles"] => places.files.get_or_insert_default().end = pos,
                [_, b"ufs", b"rootoverrides"] => {
                    places.overrides.get_or_insert_default().end = pos;
                }
                _ => {}
            }
            path.pop();
            pos += 1;
            continue;
        }
        let index = vdf.get(pos + 1..pos + 5).with_context(damaged)?;
        let key = file.key(u32::from_le_bytes(index.try_into()?));
        let key = key.with_context(damaged)?.to_vec();
        pos += 5;
        match *kind {
            SECTION => {
                let number: Option<u32> = std::str::from_utf8(&key)
                    .ok()
                    .and_then(|key| key.parse().ok());
                let list = match path.iter().map(Vec::as_slice).collect::<Vec<_>>()[..] {
                    [_, b"ufs", b"savefiles"] => Some(places.files.get_or_insert_default()),
                    [_, b"ufs", b"rootoverrides"] => Some(places.overrides.get_or_insert_default()),
                    _ => None,
                };
                if let (Some(list), Some(number)) = (list, number) {
                    list.next = list.next.max(number + 1);
                }
                path.push(key);
            }
            STRING => {
                let rest = vdf.get(pos..).with_context(damaged)?;
                let length = rest.iter().position(|byte| *byte == 0);
                pos += length.with_context(damaged)? + 1;
            }
            0x02 | 0x03 | 0x04 | 0x06 => pos += 4,
            0x07 | 0x0A => pos += 8,
            _ => anyhow::bail!(damaged()),
        }
    }
    ensure!(places.root_end > 0, damaged());
    Ok(places)
}

fn with_rules(file: &mut Rewrite, original: &[u8], rules: &UfsGameConfig) -> Result<Vec<u8>> {
    if rules.savefiles.is_empty() && rules.root_overrides.is_empty() {
        return Ok(original.to_vec());
    }
    let places = find(file, original)?;
    let mut writer = Writer {
        file,
        data: Vec::new(),
    };
    let ufs_end = places.ufs_end;
    let whole_ufs = ufs_end.unwrap_or(places.root_end);
    let mut inserts: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut new_sections = Vec::new();
    if !rules.savefiles.is_empty() {
        let first = places.files.as_ref().map_or(0, |list| list.next);
        let entries = writer.taking(|writer| {
            for (number, rule) in (first..).zip(&rules.savefiles) {
                writer.section(&number.to_string(), |writer| writer.save_file(rule));
            }
        });
        match places.files {
            Some(list) => inserts.push((list.end, entries)),
            None => new_sections.extend(writer.wrap("savefiles", entries)),
        }
    }
    if !rules.root_overrides.is_empty() {
        let first = places.overrides.as_ref().map_or(0, |list| list.next);
        let entries = writer.taking(|writer| {
            for (number, rule) in (first..).zip(&rules.root_overrides) {
                writer.section(&number.to_string(), |writer| writer.root_override(rule));
            }
        });
        match places.overrides {
            Some(list) => inserts.push((list.end, entries)),
            None => new_sections.extend(writer.wrap("rootoverrides", entries)),
        }
    }
    if ufs_end.is_none() {
        new_sections = writer.wrap("ufs", new_sections);
    }
    inserts.push((whole_ufs, new_sections));
    inserts.sort_by_key(|(place, _)| *place);

    let mut data = Vec::with_capacity(original.len() + 1024);
    let mut copied = 0;
    for (place, insert) in inserts {
        data.extend(&original[copied..place]);
        data.extend(insert);
        copied = place;
    }
    data.extend(&original[copied..]);
    Ok(data)
}

struct Writer<'a> {
    file: &'a mut Rewrite,
    data: Vec<u8>,
}

impl Writer<'_> {
    fn taking(&mut self, write: impl FnOnce(&mut Self)) -> Vec<u8> {
        let before = std::mem::take(&mut self.data);
        write(self);
        std::mem::replace(&mut self.data, before)
    }

    fn wrap(&mut self, name: &str, content: Vec<u8>) -> Vec<u8> {
        self.taking(|writer| writer.section(name, |writer| writer.data.extend(content)))
    }

    fn key(&mut self, kind: u8, key: &str) {
        self.data.push(kind);
        self.data.extend(self.file.index_of(key).to_le_bytes());
    }

    fn section(&mut self, name: &str, write: impl FnOnce(&mut Self)) {
        self.key(SECTION, name);
        write(self);
        self.data.push(END);
    }

    fn string(&mut self, key: &str, value: &str) {
        self.key(STRING, key);
        // 内容以 0 结尾，中间不能再有
        self.data.extend(value.bytes().filter(|byte| *byte != 0));
        self.data.push(0);
    }

    fn save_file(&mut self, rule: &SaveFileEntry) {
        self.string("root", &rule.root);
        self.string("path", rule.path.trim());
        let pattern = rule.pattern.trim();
        self.string("pattern", if pattern.is_empty() { "*" } else { pattern });
        let systems: Vec<_> = rule.platforms.iter().map(|one| system(one)).collect();
        if !systems.is_empty() && !systems.contains(&"all") {
            self.section("platforms", |writer| {
                for (number, system) in (1..).zip(systems) {
                    writer.string(&number.to_string(), system);
                }
            });
        }
        if rule.recursive {
            self.key(INT32, "recursive");
            self.data.extend(1i32.to_le_bytes());
        }
    }

    fn root_override(&mut self, rule: &RootOverrideEntry) {
        self.string("root", &rule.original_root);
        self.string("os", system(&rule.os));
        self.string("oscompare", "=");
        self.string("useinstead", &rule.new_root);
        if !rule.path_transforms.is_empty() {
            self.section("pathtransforms", |writer| {
                for (number, transform) in rule.path_transforms.iter().enumerate() {
                    writer.section(&number.to_string(), |writer| {
                        writer.string("find", &transform.find);
                        writer.string("replace", &transform.replace);
                    });
                }
            });
        } else if !rule.add_path.is_empty() {
            self.string("addpath", &rule.add_path);
        }
    }
}

// Steam 自己的写法
fn system(name: &str) -> &'static str {
    match name.to_lowercase().as_str() {
        "windows" => "Windows",
        "macos" => "MacOS",
        "linux" => "Linux",
        _ => "all",
    }
}

/// 能不能往这台 Steam 里写规则；不能时说明原因。
pub fn check_writable(steam_path: &Path) -> Result<()> {
    appinfo::check_writable(steam_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appinfo::tests::steam_with_app;
    use crate::config::PathTransform;

    const KEYS: [&str; 8] = [
        "appinfo",
        "ufs",
        "quota",
        "savefiles",
        "0",
        "root",
        "path",
        "pattern",
    ];

    fn section(key: u32, content: &[Vec<u8>]) -> Vec<u8> {
        [
            &[SECTION],
            &key.to_le_bytes()[..],
            &content.concat(),
            &[END],
        ]
        .concat()
    }

    fn string(key: u32, value: &str) -> Vec<u8> {
        [&[STRING], &key.to_le_bytes()[..], value.as_bytes(), &[0]].concat()
    }

    // 开发者写了一条规则的游戏
    fn game(path: &str) -> Vec<u8> {
        let rule = section(
            4,
            &[
                string(5, "WinMyDocuments"),
                string(6, path),
                string(7, "*.sav"),
            ],
        );
        let ufs = section(1, &[string(2, "1000"), section(3, &[rule])]);
        [section(0, &[ufs]), vec![END]].concat()
    }

    fn mine() -> UfsGameConfig {
        UfsGameConfig {
            app_id: 480,
            savefiles: vec![SaveFileEntry {
                root: "MacAppSupport".to_string(),
                path: "Mods".to_string(),
                pattern: "*".to_string(),
                platforms: vec!["macos".to_string()],
                recursive: true,
            }],
            root_overrides: vec![RootOverrideEntry {
                original_root: "WinMyDocuments".to_string(),
                os: "macos".to_string(),
                new_root: "MacDocuments".to_string(),
                add_path: String::new(),
                path_transforms: vec![PathTransform {
                    find: "Saves".to_string(),
                    replace: "saves".to_string(),
                }],
            }],
        }
    }

    fn rules() -> (tempfile::TempDir, CustomRules) {
        let folder = tempfile::tempdir().unwrap();
        let rules = CustomRules {
            folder: folder.path().to_path_buf(),
        };
        (folder, rules)
    }

    fn vdf(steam: &Path) -> Vec<u8> {
        Rewrite::open(steam, 480).unwrap().vdf(480).to_vec()
    }

    #[test]
    fn my_rules_follow_the_developers_in_both_formats() {
        for sharded in [false, true] {
            let steam = steam_with_app(480, &game("Saves"), &KEYS, sharded);
            let (_folder, rules) = rules();
            rules.save(&mine()).unwrap();
            assert!(rules.is_pending(steam.path(), 480).unwrap());

            assert_eq!(rules.apply(steam.path()).unwrap(), 1);

            assert!(!rules.is_pending(steam.path(), 480).unwrap());
            let ufs = VdfParser::ufs_config_in(steam.path(), 480).unwrap();
            let found: Vec<_> = ufs
                .savefiles
                .iter()
                .map(|rule| (rule.root.as_str(), rule.path.as_str()))
                .collect();
            assert_eq!(
                found,
                [("WinMyDocuments", "Saves"), ("MacAppSupport", "Mods")]
            );
            assert_eq!(ufs.savefiles[1].platforms, ["MacOS"]);
            assert_eq!(ufs.rootoverrides[0].new_root, "MacDocuments");
            assert_eq!(ufs.rootoverrides[0].path_transforms[0].replace, "saves");
            assert_eq!(rules.apply(steam.path()).unwrap(), 0);
        }
    }

    #[test]
    fn taking_my_rules_out_leaves_exactly_what_was_there() {
        let steam = steam_with_app(480, &game("Saves"), &KEYS, true);
        let (_folder, rules) = rules();
        rules.save(&mine()).unwrap();
        rules.apply(steam.path()).unwrap();

        let nothing = UfsGameConfig {
            savefiles: Vec::new(),
            root_overrides: Vec::new(),
            ..mine()
        };
        rules.save(&nothing).unwrap();
        assert_eq!(rules.apply(steam.path()).unwrap(), 1);
        assert_eq!(vdf(steam.path()), game("Saves"));
    }

    #[test]
    fn rules_are_put_back_after_steam_fetched_the_games_data_again() {
        let (_folder, rules) = rules();
        rules.save(&mine()).unwrap();
        let before = steam_with_app(480, &game("Saves"), &KEYS, true);
        rules.apply(before.path()).unwrap();

        let updated = steam_with_app(480, &game("New Saves"), &KEYS, true);
        assert_eq!(rules.apply(updated.path()).unwrap(), 1);

        let ufs = VdfParser::ufs_config_in(updated.path(), 480).unwrap();
        let paths: Vec<_> = ufs.savefiles.iter().map(|rule| &rule.path).collect();
        assert_eq!(paths, ["New Saves", "Mods"]);
    }

    #[test]
    fn a_rule_the_developer_has_too_is_not_added_twice() {
        let steam = steam_with_app(480, &game("Saves"), &KEYS, true);
        let (_folder, rules) = rules();
        let mut both = mine();
        both.savefiles.push(SaveFileEntry {
            root: "WinMyDocuments".to_string(),
            path: "Saves/".to_string(),
            pattern: "*.sav".to_string(),
            ..SaveFileEntry::default()
        });
        rules.save(&both).unwrap();
        rules.apply(steam.path()).unwrap();
        let ufs = VdfParser::ufs_config_in(steam.path(), 480).unwrap();
        assert_eq!(ufs.savefiles.len(), 2);
        assert!(!rules.is_pending(steam.path(), 480).unwrap());
    }

    #[test]
    fn a_game_without_any_rules_gets_the_whole_section() {
        let bare = [section(0, &[string(2, "1")]), vec![END]].concat();
        let steam = steam_with_app(480, &bare, &KEYS, false);
        let (_folder, rules) = rules();
        rules.save(&mine()).unwrap();
        rules.apply(steam.path()).unwrap();
        let ufs = VdfParser::ufs_config_in(steam.path(), 480).unwrap();
        assert_eq!(ufs.savefiles[0].path, "Mods");
    }

    #[test]
    fn a_rule_that_would_upload_a_whole_home_folder_is_not_taken() {
        let (_folder, rules) = rules();
        let mut wide = mine();
        wide.savefiles[0].path = String::new();
        assert!(rules.save(&wide).is_err());
        wide.savefiles[0].path = "../..".to_string();
        assert!(rules.save(&wide).is_err());
    }
}
