use crate::sync_state::for_each_value;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudGameInfo {
    pub app_id: u32,
    pub file_count: usize,
    pub total_size: u64,
    pub last_played: Option<i64>,
    /// 玩了多少分钟。
    pub playtime: Option<u32>,
    pub game_name: Option<String>,
    pub is_installed: bool,
    pub install_dir: Option<String>,
    /// 用户在 Steam 库里把它放进的收藏。
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppManifest {
    pub app_id: u32,
    pub name: String,
    pub install_dir: PathBuf,
    pub size_on_disk: Option<u64>,
}

// 扫描所有 Steam 库目录
pub fn discover_library_steamapps(steam_path: &Path) -> Vec<PathBuf> {
    let mut libs = Vec::new();
    let main = steam_path.join("steamapps");
    libs.push(main.clone());

    let libraryfolders_path = main.join("libraryfolders.vdf");
    if let Ok(content) = fs::read_to_string(&libraryfolders_path) {
        for library in library_paths(&content) {
            let lib_path = library.join("steamapps");
            if lib_path.exists() && lib_path != main {
                libs.push(lib_path);
            }
        }
    }

    libs
}

// libraryfolders.vdf 里每个库的 "path" 值
fn library_paths(content: &str) -> Vec<PathBuf> {
    content
        .lines()
        .filter(|line| line.contains("\"path\""))
        .filter_map(|line| line.split('"').nth(3))
        .map(|value| PathBuf::from(unescape_vdf_value(value)))
        .collect()
}

// 文本 VDF 用反斜杠转义：Windows 路径写成 "E:\\SteamLibrary"
fn unescape_vdf_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

// 解析单个 app manifest 文件
pub fn parse_app_manifest(path: &Path) -> Result<AppManifest> {
    let content = fs::read_to_string(path)?;
    let mut app_id = None;
    let mut name = None;
    let mut install_dir = None;
    let mut size_on_disk = None;

    for line in content.lines() {
        let line = line.trim();
        if line.starts_with("\"appid\"") {
            if let Some(id_str) = line.split('"').nth(3) {
                app_id = id_str.parse().ok();
            }
        } else if line.starts_with("\"name\"") {
            if let Some(n) = line.split('"').nth(3) {
                name = Some(n.to_string());
            }
        } else if line.starts_with("\"installdir\"") {
            if let Some(dir) = line.split('"').nth(3) {
                let common = path.with_file_name("common");
                install_dir = Some(common.join(unescape_vdf_value(dir)));
            }
        } else if line.starts_with("\"SizeOnDisk\"")
            && let Some(size_str) = line.split('"').nth(3)
        {
            size_on_disk = size_str.parse().ok();
        }
    }

    if let (Some(app_id), Some(name), Some(install_dir)) = (app_id, name, install_dir) {
        Ok(AppManifest {
            app_id,
            name,
            install_dir,
            size_on_disk,
        })
    } else {
        Err(anyhow!("无法解析 manifest 文件"))
    }
}

// 扫描所有已安装游戏的 manifest
pub fn scan_app_manifests(steam_path: &Path) -> Result<HashMap<u32, AppManifest>> {
    let mut manifests = HashMap::new();
    for steamapps_path in discover_library_steamapps(steam_path) {
        if let Ok(entries) = fs::read_dir(&steamapps_path) {
            for entry in entries.flatten() {
                let filename = entry.file_name().to_string_lossy().to_string();
                if filename.starts_with("appmanifest_")
                    && filename.ends_with(".acf")
                    && let Ok(manifest) = parse_app_manifest(&entry.path())
                {
                    manifests.entry(manifest.app_id).or_insert(manifest);
                }
            }
        }
    }

    Ok(manifests)
}

// Steam 在 localconfig.vdf 里记的上次运行时间和游玩分钟数
fn play_records(steam_path: &Path, user_id: &str) -> HashMap<u32, (Option<i64>, Option<u32>)> {
    let path = user_folder(steam_path, user_id).join("config/localconfig.vdf");
    let text = fs::read(path).unwrap_or_default();
    let mut records: HashMap<u32, (Option<i64>, Option<u32>)> = HashMap::new();
    for_each_value(&String::from_utf8_lossy(&text), &mut |path, value| {
        if let [.., apps, app_id, key] = path
            && apps.eq_ignore_ascii_case("apps")
            && let Ok(app_id) = app_id.parse()
        {
            let record = records.entry(app_id).or_default();
            match *key {
                "LastPlayed" => record.0 = value.parse().ok().filter(|time| *time > 0),
                "Playtime" => record.1 = value.parse().ok().filter(|minutes| *minutes > 0),
                _ => {}
            }
        }
    });
    records
}

#[derive(Deserialize)]
struct Collection {
    name: String,
    #[serde(default)]
    added: Vec<u32>,
}

// 每个应用在哪些收藏里。按条件自动归类的收藏只在 Steam 里算，文件里没有结果
fn collections(steam_path: &Path, user_id: &str) -> HashMap<u32, Vec<String>> {
    let path =
        user_folder(steam_path, user_id).join("config/cloudstorage/cloud-storage-namespace-1.json");
    let entries: Vec<(String, serde_json::Value)> = fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    let mut found: HashMap<u32, Vec<String>> = HashMap::new();
    for (key, entry) in entries {
        let Some(collection) = entry["value"]
            .as_str()
            .filter(|_| key.starts_with("user-collections."))
            .filter(|_| entry["is_deleted"] != true)
            .and_then(|value| serde_json::from_str::<Collection>(value).ok())
        else {
            continue;
        };
        for app_id in collection.added {
            let names = found.entry(app_id).or_default();
            names.push(collection.name.clone());
        }
    }
    found
}

fn user_folder(steam_path: &Path, user_id: &str) -> PathBuf {
    steam_path.join("userdata").join(user_id)
}

// Steam 在这台电脑上记的游戏信息
struct Records {
    manifests: HashMap<u32, AppManifest>,
    names: HashMap<u32, String>,
    played: HashMap<u32, (Option<i64>, Option<u32>)>,
    collections: HashMap<u32, Vec<String>>,
}

impl Records {
    fn read(steam_path: &Path, user_id: &str) -> Self {
        Self {
            manifests: scan_app_manifests(steam_path).unwrap_or_default(),
            names: crate::appinfo::app_names(steam_path).unwrap_or_else(|e| {
                tracing::warn!("读取 appinfo 中的游戏名称失败: {e:#}");
                HashMap::new()
            }),
            played: play_records(steam_path, user_id),
            collections: collections(steam_path, user_id),
        }
    }

    // 没安装的游戏，名称在 appinfo 里
    fn describe(&self, app_id: u32, file_count: usize, total_size: u64) -> CloudGameInfo {
        let manifest = self.manifests.get(&app_id);
        let (last_played, playtime) = self.played.get(&app_id).copied().unwrap_or_default();
        CloudGameInfo {
            app_id,
            file_count,
            total_size,
            last_played,
            playtime,
            game_name: manifest
                .map(|manifest| manifest.name.clone())
                .or_else(|| self.names.get(&app_id).cloned()),
            is_installed: manifest.is_some(),
            install_dir: manifest.map(|manifest| manifest.install_dir.display().to_string()),
            categories: self.collections.get(&app_id).cloned().unwrap_or_default(),
        }
    }
}

/// 任意一个应用，不管 Steam 有没有在这台电脑上同步过它。
pub fn find(steam_path: &Path, user_id: &str, app_id: u32) -> CloudGameInfo {
    Records::read(steam_path, user_id).describe(app_id, 0, 0)
}

/// 云端有文件、但 Steam 没在这台电脑上同步过的应用。从 Steam 开着的商店页读，没有就读不到。
pub fn find_unsynced(steam_path: &Path, user_id: &str) -> Result<Vec<CloudGameInfo>> {
    let listed = crate::cdp_client::CdpClient::connect_to_store()?.fetch_game_list()?;
    let records = Records::read(steam_path, user_id);
    let userdata = user_folder(steam_path, user_id);
    Ok(unsynced(&records, listed, |app_id| {
        userdata
            .join(app_id.to_string())
            .join("remotecache.vdf")
            .exists()
    }))
}

fn unsynced(
    records: &Records,
    listed: Vec<CloudGameInfo>,
    is_synced: impl Fn(u32) -> bool,
) -> Vec<CloudGameInfo> {
    listed
        .into_iter()
        .filter(|game| game.file_count > 0 && !is_synced(game.app_id))
        .map(|game| {
            let known = records.describe(game.app_id, game.file_count, game.total_size);
            CloudGameInfo {
                game_name: known.game_name.clone().or(game.game_name),
                ..known
            }
        })
        .collect()
}

// 扫描所有有云存档的游戏
pub fn scan_cloud_games(steam_path: &Path, user_id: &str) -> Result<Vec<CloudGameInfo>> {
    let mut games = Vec::new();
    let userdata_path = steam_path.join("userdata").join(user_id);

    tracing::info!("扫描用户: {}", user_id);
    tracing::debug!("用户数据路径: {:?}", userdata_path);

    if !userdata_path.exists() {
        tracing::error!("用户数据路径不存在: {:?}", userdata_path);
        return Ok(games);
    }

    let records = Records::read(steam_path, user_id);

    // 收集有云存档的 app 信息用于日志汇总
    let mut app_file_counts: Vec<(u32, usize)> = Vec::new();

    if let Ok(entries) = fs::read_dir(&userdata_path) {
        let entries: Vec<_> = entries.flatten().collect();
        tracing::debug!("用户数据目录条目数: {}", entries.len());

        for entry in entries {
            let entry_name = entry.file_name().to_string_lossy().to_string();
            if let Ok(app_id) = entry_name.parse::<u32>() {
                let vdf_path = entry.path().join("remotecache.vdf");
                if vdf_path.exists() {
                    // 使用 VdfParser 解析文件
                    let files = if let Ok(parser) = crate::vdf_parser::VdfParser::new() {
                        parser.parse_remotecache(app_id).unwrap_or_default()
                    } else {
                        Vec::new()
                    };

                    if !files.is_empty() {
                        app_file_counts.push((app_id, files.len()));
                    }

                    let total_size: u64 = files.iter().map(|f| f.size).sum();
                    games.push(records.describe(app_id, files.len(), total_size));
                }
            }
        }
    }

    // 汇总输出有云存档的 app 信息，格式: App {id}({count})
    if !app_file_counts.is_empty() {
        let summary: Vec<String> = app_file_counts
            .iter()
            .map(|(id, count)| format!("{}({})", id, count))
            .collect();
        tracing::debug!("云存档: {}", summary.join(", "));
    }

    games.sort_by_key(|b| std::cmp::Reverse(b.last_played.unwrap_or(0)));
    tracing::info!("VDF 扫描完成，发现 {} 个有云存档的游戏", games.len());
    Ok(games)
}

// 扫描结果
pub struct ScanResult {
    pub games: Vec<CloudGameInfo>,
    pub vdf_count: usize,
    pub cdp_count: usize,
}

// 获取并合并游戏列表（包括 CDP 数据）
pub fn fetch_and_merge_games(steam_path: PathBuf, user_id: String) -> Result<ScanResult> {
    let mut games = scan_cloud_games(&steam_path, &user_id)?;
    let vdf_count = games.len();

    let mut cdp_count = 0;
    let mut cdp_order = std::collections::HashMap::new();
    if crate::cdp_client::CdpClient::is_cdp_running()
        && let Ok(cdp_games) = crate::cdp_client::CdpClient::connect()
            .and_then(|mut client| client.fetch_game_list())
            .inspect_err(|e| tracing::warn!("CDP 读取游戏列表失败: {}", e))
    {
        cdp_count = cdp_games.len();
        let map: std::collections::HashMap<u32, usize> = games
            .iter()
            .enumerate()
            .map(|(i, g)| (g.app_id, i))
            .collect();

        let mut added = 0;
        let mut updated = 0;

        for (idx, cdp_game) in cdp_games.into_iter().enumerate() {
            cdp_order.insert(cdp_game.app_id, idx);

            if let Some(&i) = map.get(&cdp_game.app_id) {
                let g = &mut games[i];
                g.file_count = cdp_game.file_count;
                g.total_size = cdp_game.total_size;
                if let Some(name) = cdp_game.game_name
                    && (g.game_name.is_none() || g.game_name.as_deref() == Some(""))
                {
                    g.game_name = Some(name);
                    updated += 1;
                }
            } else {
                games.push(cdp_game);
                added += 1;
            }
        }
        tracing::info!(
            "CDP 合并完成: 新增 {} 个游戏, 更新 {} 个信息",
            added,
            updated
        );
    }

    // 填充游戏名称缓存，供路径解析使用
    for game in &games {
        if let Some(ref name) = game.game_name
            && !name.is_empty()
        {
            crate::path_resolver::set_game_name_cache(game.app_id, name.clone());
        }
    }

    // 排序：已安装 -> CDP顺序 -> 名称
    games.sort_by(|a, b| {
        if a.is_installed != b.is_installed {
            return b.is_installed.cmp(&a.is_installed);
        }

        match (cdp_order.get(&a.app_id), cdp_order.get(&b.app_id)) {
            (Some(ia), Some(ib)) => ia.cmp(ib),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => {
                let name_a = a.game_name.as_deref().unwrap_or("");
                let name_b = b.game_name.as_deref().unwrap_or("");
                if name_a.is_empty() && name_b.is_empty() {
                    a.app_id.cmp(&b.app_id)
                } else {
                    name_a.cmp(name_b)
                }
            }
        }
    });

    Ok(ScanResult {
        games,
        vdf_count,
        cdp_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "1";

    fn steam(files: &[(&str, &str)]) -> tempfile::TempDir {
        let steam = tempfile::tempdir().unwrap();
        for (name, content) in files {
            let path = steam.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        steam
    }

    #[test]
    fn a_game_is_described_with_its_folder_play_time_and_collections() {
        let steam = steam(&[
            (
                "steamapps/appmanifest_480.acf",
                "\"AppState\"\n{\n\t\"appid\"\t\"480\"\n\t\"name\"\t\"Spacewar\"\n\t\"installdir\"\t\"Space War\"\n}\n",
            ),
            (
                "userdata/1/config/localconfig.vdf",
                "\"Store\"\n{\n\t\"480\"\n\t{\n\t\t\"Playtime\"\t\"9\"\n\t}\n\t\"apps\"\n\t{\n\t\t\"480\"\n\t\t{\n\t\t\t\"cloud\"\n\t\t\t{\n\t\t\t\t\"last_sync_state\"\t\"synchronized\"\n\t\t\t}\n\t\t\t\"LastPlayed\"\t\"1700000000\"\n\t\t\t\"Playtime\"\t\"1257\"\n\t\t}\n\t}\n}\n",
            ),
            (
                "userdata/1/config/cloudstorage/cloud-storage-namespace-1.json",
                r#"[["user-collections.a",{"value":"{\"id\":\"a\",\"name\":\"RPG\",\"added\":[480,10],\"removed\":[]}"}],
                    ["user-collections.b",{"value":"{\"id\":\"b\",\"name\":\"Old\",\"added\":[480]}","is_deleted":true}],
                    ["showcases.1",{"value":"{\"id\":\"c\",\"name\":\"Shelf\",\"added\":[480]}"}]]"#,
            ),
        ]);

        let game = find(steam.path(), USER, 480);

        assert_eq!(game.game_name.as_deref(), Some("Spacewar"));
        let common = steam.path().join("steamapps").join("common");
        let folder = common.join("Space War");
        assert_eq!(game.install_dir, Some(folder.display().to_string()));
        assert_eq!(game.last_played, Some(1_700_000_000));
        assert_eq!(game.playtime, Some(1257));
        assert_eq!(game.categories, ["RPG"]);
    }

    #[test]
    fn only_games_that_were_never_synced_here_are_added() {
        let steam = steam(&[]);
        let records = Records::read(steam.path(), USER);
        let listed = |app_id, file_count| CloudGameInfo {
            game_name: Some(format!("Game {app_id}")),
            ..records.describe(app_id, file_count, 100)
        };

        let added = unsynced(
            &records,
            vec![listed(1, 3), listed(2, 3), listed(3, 0)],
            |app_id| app_id == 1,
        );

        assert_eq!(added.len(), 1);
        assert_eq!(added[0].game_name.as_deref(), Some("Game 2"));
        assert_eq!((added[0].file_count, added[0].total_size), (3, 100));
    }

    #[test]
    fn library_paths_unescape_vdf_backslashes() {
        let content = r#""libraryfolders"
{
	"0"
	{
		"path"		"D:\\steam"
		"label"		""
	}
	"1"
	{
		"path"		"E:\\SteamLibrary"
	}
}
"#;
        assert_eq!(
            library_paths(content),
            vec![
                PathBuf::from(r"D:\steam"),
                PathBuf::from(r"E:\SteamLibrary")
            ]
        );
    }
}
