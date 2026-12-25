//! 读取 Steam 的应用信息缓存（appcache）：旧版的单个 `appinfo.vdf`，新版的 `appinfo/appinfo_XX.vdf` 分片。

use crate::language::say;
use anyhow::{Context, Result, anyhow, bail};
use sha1::{Digest, Sha1};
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
//           + 字符串数(4) + 字符串表字节数(4) + 数据字节数(4)
//           + 索引和字符串表的 CRC32(4) + 前面 40 字节的 CRC32(4)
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
        f.write_str(&say!(
            "这个 Steam 用的是 2024 年之前的 appinfo.vdf 格式，请先更新 Steam",
            "This Steam uses the format of appinfo.vdf from before 2024. Update Steam first"
        ))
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

/// 能不能改写这台 Steam 的应用信息；不能时说明原因。
pub fn check_writable(steam_path: &Path) -> Result<()> {
    let path = cache_files(steam_path)?.swap_remove(0);
    parse(&fs::read(path)?).map(|_| ())
}

/// 一个应用信息文件，改完再写回去。没改的应用和字符串原样保留。
/// Steam 退出时会用内存里的内容覆盖文件，所以要在它退出之后写。
pub struct Rewrite {
    path: PathBuf,
    data: Vec<u8>,
    strings: Vec<Vec<u8>>,
    apps: Vec<RawApp>,
}

// 除了内容以外的字段都是原样
struct RawApp {
    app_id: u32,
    fields: Vec<u8>,
    vdf: Vec<u8>,
}

impl Rewrite {
    /// 打开一个应用所在的文件。
    pub fn open(steam_path: &Path, app_id: u32) -> Result<Self> {
        for path in cache_files(steam_path)? {
            let data = fs::read(&path)
                .with_context(|| say!("无法读取 {path:?}", "Cannot read {path:?}"))?;
            let file = parse(&data)
                .with_context(|| say!("无法解析 {path:?}", "Cannot understand {path:?}"))?;
            if file.apps.iter().any(|app| app.app_id == app_id) {
                return Self::from(path, data);
            }
        }
        bail!(say!(
            "Steam 的数据里没有 App {app_id}",
            "Steam's data does not have App {app_id}"
        ))
    }

    fn from(path: PathBuf, data: Vec<u8>) -> Result<Self> {
        let is_v30 = u32_at(&data, 0)? == MAGIC_V30;
        let (table, count, apps) = if is_v30 {
            let index_size = u32_at(&data, 20)? as usize;
            let table = V30_HEADER + index_size;
            let size = u32_at(&data, 28)? as usize;
            let body = slice_from(&data, table + size)?;
            let apps = slice(&data, V30_HEADER, index_size)?
                .as_chunks::<V30_INDEX_ENTRY>()
                .0
                .iter()
                .map(|entry| {
                    let app = slice(body, u32_at(entry, 4)? as usize, u32_at(entry, 8)? as usize)?;
                    Ok(RawApp {
                        app_id: u32_at(entry, 0)?,
                        fields: entry[12..].to_vec(),
                        vdf: slice_from(app, V30_SHA)?.to_vec(),
                    })
                })
                .collect::<Result<_>>()?;
            (slice(&data, table, size)?, u32_at(&data, 24)?, apps)
        } else {
            let table = u64::from_le_bytes(slice(&data, 8, 8)?.try_into()?) as usize;
            let mut apps = Vec::new();
            let mut pos = V29_HEADER;
            loop {
                let app_id = u32_at(&data, pos)?;
                if app_id == 0 {
                    break;
                }
                let entry = slice(&data, pos + 8, u32_at(&data, pos + 4)? as usize)?;
                apps.push(RawApp {
                    app_id,
                    fields: slice(entry, 0, V29_ENTRY_HEADER)?.to_vec(),
                    vdf: entry[V29_ENTRY_HEADER..].to_vec(),
                });
                pos += 8 + entry.len();
            }
            (slice_from(&data, table + 4)?, u32_at(&data, table)?, apps)
        };
        let strings = table
            .split(|byte| *byte == 0)
            .take(count as usize)
            .map(<[u8]>::to_vec)
            .collect();
        Ok(Self {
            path,
            strings,
            apps,
            data,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn vdf(&self, app_id: u32) -> &[u8] {
        let app = self.apps.iter().find(|app| app.app_id == app_id);
        app.map_or(&[], |app| &app.vdf)
    }

    pub fn replace(&mut self, app_id: u32, vdf: Vec<u8>) {
        if let Some(app) = self.apps.iter_mut().find(|app| app.app_id == app_id) {
            app.vdf = vdf;
        }
    }

    pub fn strings(&self) -> Vec<String> {
        let text = |one: &Vec<u8>| String::from_utf8_lossy(one).into_owned();
        self.strings.iter().map(text).collect()
    }

    pub fn key(&self, index: u32) -> Option<&[u8]> {
        self.strings.get(index as usize).map(Vec::as_slice)
    }

    /// 一个键在字符串表里的下标；没有就加在末尾，原来的下标都不变。
    pub fn index_of(&mut self, key: &str) -> u32 {
        let known = self.strings.iter().position(|one| one == key.as_bytes());
        known.unwrap_or_else(|| {
            self.strings.push(key.as_bytes().to_vec());
            self.strings.len() - 1
        }) as u32
    }

    /// 写回去；一样时不写。原来的文件先留一份在 `backup`。
    pub fn save(&self, backup: &Path) -> Result<bool> {
        let data = self.encode()?;
        if data == self.data {
            return Ok(false);
        }
        let shown = self.path.display();
        let failed = || say!("无法写入 {shown}", "Cannot write {shown}");
        // 写出来的文件自己先读得懂
        parse(&data).with_context(failed)?;
        if let Some(folder) = backup.parent() {
            fs::create_dir_all(folder).with_context(failed)?;
        }
        fs::write(backup, &self.data).with_context(failed)?;
        let unfinished = self.path.with_extension("vdf.new");
        fs::write(&unfinished, data).with_context(failed)?;
        fs::rename(&unfinished, &self.path).with_context(failed)?;
        Ok(true)
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let strings: Vec<u8> = self
            .strings
            .iter()
            .flat_map(|one| one.iter().copied().chain([0]))
            .collect();
        let count = self.strings.len() as u32;
        if u32_at(&self.data, 0)? != MAGIC_V30 {
            let mut data = self.data[..8].to_vec();
            data.extend([0; 8]);
            for app in &self.apps {
                let size = V29_ENTRY_HEADER + app.vdf.len();
                data.extend(app.app_id.to_le_bytes());
                data.extend((size as u32).to_le_bytes());
                // 末尾 20 字节是内容的 SHA-1；前面那个是服务器给的，要留着，否则 Steam 会重新下载
                data.extend(&app.fields[..V29_ENTRY_HEADER - 20]);
                data.extend(Sha1::digest(&app.vdf));
                data.extend(&app.vdf);
            }
            data.extend([0; 4]);
            let table = data.len() as u64;
            data[8..16].copy_from_slice(&table.to_le_bytes());
            data.extend(count.to_le_bytes());
            data.extend(strings);
            return Ok(data);
        }
        let (mut index, mut body) = (Vec::new(), Vec::new());
        for app in &self.apps {
            index.extend(app.app_id.to_le_bytes());
            index.extend((body.len() as u32).to_le_bytes());
            index.extend(((V30_SHA + app.vdf.len()) as u32).to_le_bytes());
            index.extend(&app.fields);
            body.extend(Sha1::digest(&app.vdf));
            body.extend(&app.vdf);
        }
        let mut data = self.data[..20].to_vec();
        for size in [index.len(), self.strings.len(), strings.len(), body.len()] {
            data.extend((size as u32).to_le_bytes());
        }
        index.extend(strings);
        data.extend(crc32(&index).to_le_bytes());
        data.extend(crc32(&data).to_le_bytes());
        data.extend(index);
        data.extend(body);
        Ok(data)
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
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

/// 一个小节的内容从哪里开始。
pub fn section(vdf: &[u8], strings: &[String], wanted: &[&str]) -> Option<usize> {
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
            0x00 => {
                path.push(key);
                if path == wanted {
                    return Some(pos);
                }
            }
            0x01 => pos += vdf.get(pos..)?.iter().position(|&byte| byte == 0)? + 1,
            0x02 | 0x03 | 0x04 | 0x06 => pos += 4,
            0x07 | 0x0A => pos += 8,
            _ => return None,
        }
    }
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
pub(crate) mod tests {
    use super::*;

    /// 只有一个应用的缓存文件，放进一个 Steam 文件夹；`sharded` 是新版的分片。
    pub(crate) fn steam_with_app(
        app_id: u32,
        vdf: &[u8],
        strings: &[&str],
        sharded: bool,
    ) -> tempfile::TempDir {
        let table: Vec<u8> = strings
            .iter()
            .flat_map(|one| [one.as_bytes(), &[0]].concat())
            .collect();
        let count = strings.len() as u32;
        if sharded {
            let data = [Sha1::digest(vdf).to_vec(), vdf.to_vec()].concat();
            let mut index = words(&[app_id, 0, data.len() as u32]);
            index.extend([7; V30_INDEX_ENTRY - 12]);
            let mut file = words(&[MAGIC_V30, 1, 0, 256, 1]);
            file.extend(words(&[
                index.len() as u32,
                count,
                table.len() as u32,
                data.len() as u32,
            ]));
            index.extend(table);
            file.extend(crc32(&index).to_le_bytes());
            file.extend(crc32(&file).to_le_bytes());
            file.extend(index);
            file.extend(data);
            return steam_with(&[("appinfo/appinfo_00.vdf", file)]);
        }
        let mut entry = words(&[app_id, (V29_ENTRY_HEADER + vdf.len()) as u32]);
        entry.extend([7; V29_ENTRY_HEADER - 20]);
        entry.extend(Sha1::digest(vdf));
        entry.extend(vdf);
        entry.extend(words(&[0]));
        let mut file = words(&[MAGIC_V29, 1]);
        file.extend(((V29_HEADER + entry.len()) as u64).to_le_bytes());
        file.extend(entry);
        file.extend(count.to_le_bytes());
        file.extend(table);
        steam_with(&[("appinfo.vdf", file)])
    }

    #[test]
    fn a_file_with_nothing_changed_is_written_back_as_it_was() {
        for sharded in [false, true] {
            let steam = steam_with_app(480, &app("Spacewar"), &STRINGS, sharded);
            let file = Rewrite::open(steam.path(), 480).unwrap();
            assert_eq!(file.encode().unwrap(), file.data);
            assert!(!file.save(&steam.path().join("backup")).unwrap());
        }
    }

    #[test]
    fn a_shard_carries_the_checksums_steam_looks_at() {
        let steam = steam_with_app(480, &app("Spacewar"), &STRINGS, true);
        let mut file = Rewrite::open(steam.path(), 480).unwrap();
        file.replace(480, app("Renamed"));
        file.index_of("a new key");
        assert!(file.save(&steam.path().join("backup")).unwrap());

        let data = fs::read(file.path()).unwrap();
        let body = V30_HEADER + u32_at(&data, 20).unwrap() as usize;
        let body = body + u32_at(&data, 28).unwrap() as usize;
        assert_eq!(u32_at(&data, 36).unwrap(), crc32(&data[V30_HEADER..body]));
        assert_eq!(u32_at(&data, 40).unwrap(), crc32(&data[..40]));
        assert_eq!(data[body..body + V30_SHA], Sha1::digest(app("Renamed"))[..]);
        assert_eq!(app_names(steam.path()).unwrap()[&480], "Renamed");
    }

    #[test]
    fn a_section_is_found_by_its_place_and_not_by_bytes_that_look_like_it() {
        let strings = STRINGS.map(str::to_string);
        // 数字的字节和 `common` 小节的开头一样
        let number = [&[0x02], &2u32.to_le_bytes()[..], &[0, 3, 0, 0]].concat();
        let vdf = section(0, [number.clone(), section(3, string(4, "x"))].concat());
        let place = super::section(&vdf, &strings, &["appinfo", "common"]);
        assert_eq!(place, Some(5 + number.len() + 5));
        let without = section(0, number);
        assert_eq!(
            super::section(&without, &strings, &["appinfo", "common"]),
            None
        );
    }

    #[test]
    fn the_checksum_is_the_common_crc32() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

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
