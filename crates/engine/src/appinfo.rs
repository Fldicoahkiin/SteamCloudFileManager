//! 读取 Steam 的应用信息缓存（appcache）：旧版的单个 `appinfo.vdf`，新版的 `appinfo/appinfo_XX.vdf` 分片。

use crate::language::say;
use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const MAGIC_V27: u32 = 0x0756_4427;
const MAGIC_V28: u32 = 0x0756_4428;
const MAGIC_V29: u32 = 0x0756_4429;
const MAGIC_V30: u32 = 0x0756_442A;

// V29 文件头: magic(4) + universe(4) + 字符串表偏移(8)
const V29_HEADER: usize = 16;
// V29 条目头（size 字段之后）: infostate(4) + last_updated(4) + access_token(8) + sha(20) + change_number(4) + binary_sha(20)
const V29_ENTRY_HEADER: usize = 60;

// V30 文件头: magic(4) + universe(4) + 分片序号(4) + 分片总数(4) + 应用数(4) + 索引字节数(4)
//           + 字符串数(4) + 字符串表字节数(4) + 数据字节数(4) + 校验值(8)
const V30_HEADER: usize = 44;
// V30 索引条目: app_id(4) + 数据偏移(4) + 数据长度(4) + 其他字段(68)
const V30_INDEX_ENTRY: usize = 80;
// V30 应用数据以 sha(20) 开头
const V30_SHA: usize = 20;

/// 一个应用的二进制 VDF，键是 `strings` 的下标。
struct AppSection {
    app_id: u32,
    vdf: Vec<u8>,
}

/// 一个缓存文件的内容。
struct AppInfoFile {
    strings: Vec<String>,
    apps: Vec<AppSection>,
}

/// 2024 年之前的格式（V27、V28），只认得出，不解析。
#[derive(Debug)]
pub struct LegacyFormat;

impl std::fmt::Display for LegacyFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("不支持的 appinfo.vdf 版本")
    }
}

impl std::error::Error for LegacyFormat {}

/// 新版 Steam 的分片文件；Steam 用单个 `appinfo.vdf` 时为空。
pub fn shard_files(steam_path: &Path) -> Result<Vec<PathBuf>> {
    let dir = steam_path.join("appcache").join("appinfo");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = fs::read_dir(&dir)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<PathBuf>>>()
        })
        .with_context(|| say!("无法读取 {dir:?}", "Cannot read {dir:?}"))?;
    files.retain(|path| path.extension().is_some_and(|ext| ext == "vdf"));
    files.sort();
    Ok(files)
}

/// 所有应用的名称。读不了的文件记入日志并跳过。
pub fn app_names(steam_path: &Path) -> Result<HashMap<u32, String>> {
    let mut names = HashMap::new();
    for path in cache_files(steam_path)? {
        match read_file(&path) {
            Ok(file) => names.extend(file.apps.iter().filter_map(|app| {
                app_name(&app.vdf, &file.strings).map(|name| (app.app_id, name))
            })),
            Err(e) => tracing::warn!("跳过 {:?}: {:#}", path, e),
        }
    }
    Ok(names)
}

/// 在缓存中查找一个应用，返回它的二进制 VDF 和对应的字符串表。
pub fn find_app(steam_path: &Path, app_id: u32) -> Result<(Vec<u8>, Vec<String>)> {
    let mut failure = None;
    for path in cache_files(steam_path)? {
        match read_file(&path) {
            Ok(file) => {
                if let Some(app) = file.apps.into_iter().find(|app| app.app_id == app_id) {
                    return Ok((app.vdf, file.strings));
                }
            }
            Err(e) => failure = Some(e),
        }
    }
    Err(failure.unwrap_or_else(|| {
        anyhow!(say!(
            "Steam 的数据里没有 App {app_id}",
            "Steam's data does not have App {app_id}"
        ))
    }))
}

fn cache_files(steam_path: &Path) -> Result<Vec<PathBuf>> {
    let shards = shard_files(steam_path)?;
    if !shards.is_empty() {
        return Ok(shards);
    }
    let single = steam_path.join("appcache").join("appinfo.vdf");
    if !single.exists() {
        bail!(say!(
            "找不到 Steam 的 appinfo.vdf",
            "Steam's appinfo.vdf was not found"
        ));
    }
    Ok(vec![single])
}

fn read_file(path: &Path) -> Result<AppInfoFile> {
    let data = fs::read(path).with_context(|| say!("无法读取 {path:?}", "Cannot read {path:?}"))?;
    parse(&data).with_context(|| say!("无法解析 {path:?}", "Cannot understand {path:?}"))
}

fn parse(data: &[u8]) -> Result<AppInfoFile> {
    match u32_at(data, 0)? {
        MAGIC_V29 => parse_v29(data),
        MAGIC_V30 => parse_v30(data),
        MAGIC_V27 | MAGIC_V28 => Err(LegacyFormat.into()),
        magic => bail!(say!(
            "不认识这个版本的 appinfo.vdf: 0x{magic:X}",
            "Unknown version of appinfo.vdf: 0x{magic:X}"
        )),
    }
}

fn parse_v29(data: &[u8]) -> Result<AppInfoFile> {
    let table = u64::from_le_bytes(slice(data, 8, 8)?.try_into()?) as usize;
    let count = u32_at(data, table)? as usize;
    let strings = parse_strings(slice_from(data, table + 4)?, count)?;

    let mut apps = Vec::new();
    let mut pos = V29_HEADER;
    loop {
        let app_id = u32_at(data, pos)?;
        if app_id == 0 {
            break;
        }
        let entry = slice(data, pos + 8, u32_at(data, pos + 4)? as usize)?;
        apps.push(AppSection {
            app_id,
            vdf: slice_from(entry, V29_ENTRY_HEADER)?.to_vec(),
        });
        pos += 8 + entry.len();
    }
    Ok(AppInfoFile { strings, apps })
}

fn parse_v30(data: &[u8]) -> Result<AppInfoFile> {
    let app_count = u32_at(data, 16)? as usize;
    let index_size = u32_at(data, 20)? as usize;
    let string_count = u32_at(data, 24)? as usize;
    let strings_size = u32_at(data, 28)? as usize;
    let body_size = u32_at(data, 32)? as usize;

    let index = slice(data, V30_HEADER, index_size)?;
    let strings_start = V30_HEADER + index_size;
    let strings = parse_strings(slice(data, strings_start, strings_size)?, string_count)?;
    let body = slice(data, strings_start + strings_size, body_size)?;

    let apps = (0..app_count)
        .map(|i| {
            let entry = slice(index, i * V30_INDEX_ENTRY, V30_INDEX_ENTRY)?;
            let app = slice(body, u32_at(entry, 4)? as usize, u32_at(entry, 8)? as usize)?;
            Ok(AppSection {
                app_id: u32_at(entry, 0)?,
                vdf: slice_from(app, V30_SHA)?.to_vec(),
            })
        })
        .collect::<Result<_>>()?;
    Ok(AppInfoFile { strings, apps })
}

// 键按下标引用字符串表，所以空字符串和非 UTF-8 的条目也要占位
fn parse_strings(data: &[u8], count: usize) -> Result<Vec<String>> {
    let strings: Vec<String> = data
        .split(|&b| b == 0)
        .take(count)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    if strings.len() < count {
        bail!(
            "字符串表不完整: 应有 {} 个，实际 {} 个",
            count,
            strings.len()
        );
    }
    Ok(strings)
}

// 取 appinfo → common → name
fn app_name(vdf: &[u8], strings: &[String]) -> Option<String> {
    let mut path: Vec<&str> = Vec::new();
    let mut pos = 0;
    loop {
        let kind = *vdf.get(pos)?;
        pos += 1;
        if kind == 0x08 {
            path.pop()?;
            continue;
        }
        let key = strings.get(u32_at(vdf, pos).ok()? as usize)?;
        pos += 4;
        match kind {
            0x00 => path.push(key),
            0x01 => {
                let value = vdf.get(pos..)?.split(|&b| b == 0).next()?;
                if key == "name" && path == ["appinfo", "common"] {
                    let name = String::from_utf8_lossy(value).into_owned();
                    return (!name.is_empty()).then_some(name);
                }
                pos += value.len() + 1;
            }
            0x02 | 0x03 | 0x04 | 0x06 => pos += 4,
            0x07 | 0x0A => pos += 8,
            _ => return None,
        }
    }
}

fn slice(data: &[u8], start: usize, len: usize) -> Result<&[u8]> {
    start
        .checked_add(len)
        .and_then(|end| data.get(start..end))
        .ok_or_else(|| anyhow!(say!("数据不完整", "The data is incomplete")))
}

fn slice_from(data: &[u8], start: usize) -> Result<&[u8]> {
    data.get(start..)
        .ok_or_else(|| anyhow!(say!("数据不完整", "The data is incomplete")))
}

fn u32_at(data: &[u8], pos: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(slice(data, pos, 4)?.try_into()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 空字符串在表中占一个下标
    const STRINGS: [&str; 5] = ["appinfo", "", "extended", "common", "name"];

    fn string(key: u32, value: &str) -> Vec<u8> {
        [&[0x01], &key.to_le_bytes()[..], value.as_bytes(), &[0]].concat()
    }

    fn section(key: u32, body: Vec<u8>) -> Vec<u8> {
        [&[0x00], &key.to_le_bytes()[..], &body, &[0x08]].concat()
    }

    fn app(name: &str) -> Vec<u8> {
        let extended = section(2, string(4, "not the title"));
        let common = section(3, string(4, name));
        let mut vdf = section(0, [extended, common].concat());
        vdf.push(0x08);
        vdf
    }

    fn string_table() -> Vec<u8> {
        STRINGS
            .iter()
            .flat_map(|s| [s.as_bytes(), &[0]].concat())
            .collect()
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn v29(apps: &[(u32, &str)]) -> Vec<u8> {
        let mut entries = Vec::new();
        for (app_id, name) in apps {
            let vdf = app(name);
            entries.extend(words(&[*app_id, (V29_ENTRY_HEADER + vdf.len()) as u32]));
            entries.extend([0; V29_ENTRY_HEADER]);
            entries.extend(vdf);
        }
        entries.extend(words(&[0]));
        let table = (V29_HEADER + entries.len()) as u64;
        [
            words(&[MAGIC_V29, 1]),
            table.to_le_bytes().to_vec(),
            entries,
            words(&[STRINGS.len() as u32]),
            string_table(),
        ]
        .concat()
    }

    fn v30(apps: &[(u32, &str)]) -> Vec<u8> {
        let (mut index, mut body) = (Vec::new(), Vec::new());
        for (app_id, name) in apps {
            let data = [vec![0; V30_SHA], app(name)].concat();
            index.extend(words(&[*app_id, body.len() as u32, data.len() as u32]));
            index.extend([0; V30_INDEX_ENTRY - 12]);
            body.extend(data);
        }
        let strings = string_table();
        let sizes = [
            apps.len(),
            index.len(),
            STRINGS.len(),
            strings.len(),
            body.len(),
        ];
        let mut header = words(&[MAGIC_V30, 1, 0, 256]);
        header.extend(words(&sizes.map(|size| size as u32)));
        header.extend([0; 8]);
        [header, index, strings, body].concat()
    }

    fn steam_with(files: &[(&str, Vec<u8>)]) -> tempfile::TempDir {
        let steam = tempfile::tempdir().unwrap();
        for (name, data) in files {
            let path = steam.path().join("appcache").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        steam
    }

    #[test]
    fn names_come_from_the_single_file() {
        let steam = steam_with(&[(
            "appinfo.vdf",
            v29(&[(730, "Counter-Strike 2"), (7, "空洞骑士")]),
        )]);
        let names = app_names(steam.path()).unwrap();
        assert_eq!(names[&730], "Counter-Strike 2");
        assert_eq!(names[&7], "空洞骑士");
    }

    #[test]
    fn names_come_from_every_shard() {
        let steam = steam_with(&[
            (
                "appinfo/appinfo_00.vdf",
                v30(&[(730, "Counter-Strike 2"), (550, "Left 4 Dead 2")]),
            ),
            ("appinfo/appinfo_01.vdf", v30(&[(504230, "Celeste")])),
        ]);
        let names = app_names(steam.path()).unwrap();
        assert_eq!(names[&550], "Left 4 Dead 2");
        assert_eq!(names[&504230], "Celeste");
    }

    #[test]
    fn shards_win_over_a_leftover_single_file() {
        let steam = steam_with(&[
            (
                "appinfo.vdf",
                v29(&[(730, "Counter-Strike: Global Offensive")]),
            ),
            ("appinfo/appinfo_00.vdf", v30(&[(730, "Counter-Strike 2")])),
        ]);
        assert_eq!(app_names(steam.path()).unwrap()[&730], "Counter-Strike 2");
    }

    #[test]
    fn a_damaged_shard_does_not_hide_the_others() {
        let mut damaged = v30(&[(550, "Left 4 Dead 2")]);
        damaged.truncate(damaged.len() - 20);
        let steam = steam_with(&[
            ("appinfo/appinfo_00.vdf", damaged),
            ("appinfo/appinfo_01.vdf", v30(&[(504230, "Celeste")])),
        ]);
        assert_eq!(app_names(steam.path()).unwrap()[&504230], "Celeste");
    }

    #[test]
    fn an_app_is_found_in_its_shard() {
        let steam = steam_with(&[
            ("appinfo/appinfo_00.vdf", v30(&[(730, "Counter-Strike 2")])),
            ("appinfo/appinfo_01.vdf", v30(&[(504230, "Celeste")])),
        ]);
        let (vdf, strings) = find_app(steam.path(), 504230).unwrap();
        assert_eq!(app_name(&vdf, &strings).unwrap(), "Celeste");
        assert!(find_app(steam.path(), 1).is_err());
    }

    #[test]
    fn an_empty_shard_directory_leaves_the_single_file_in_use() {
        let steam = steam_with(&[("appinfo.vdf", v29(&[(730, "Counter-Strike 2")]))]);
        fs::create_dir(steam.path().join("appcache/appinfo")).unwrap();
        assert!(shard_files(steam.path()).unwrap().is_empty());
        assert_eq!(app_names(steam.path()).unwrap()[&730], "Counter-Strike 2");
    }
}
