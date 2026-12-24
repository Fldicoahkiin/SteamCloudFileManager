//! 一个游戏的云文件：把云端、本地磁盘和 Steam 的本地记录合到一起。

use crate::cloud_service::RemoteFile;
use crate::path_resolver::{get_root_type_name, resolve_cloud_file_path};
use crate::vdf_parser::VdfParser;
use anyhow::Result;
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// 文件在一侧的样子。
#[derive(Debug, Clone, PartialEq)]
pub struct FileVersion {
    pub size: u64,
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
    if let Ok(ufs) = steam.get_ufs_config(app_id)
        && !ufs.rootoverrides.is_empty()
    {
        crate::path_resolver::set_root_overrides_cache(app_id, ufs.rootoverrides);
    }

    let mut files: BTreeMap<String, GameFile> = BTreeMap::new();
    for record in records {
        let cloud = (live.is_none() && record.has_cloud_copy()).then(|| FileVersion {
            size: record.size,
            time: Some(if record.is_changed_locally() {
                record.remote_time
            } else {
                record.timestamp
            })
            .filter(|time| *time > 0),
            sha1: known_sha(&record.sha).filter(|_| !record.is_changed_locally()),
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
            size: u64::from(remote.file_size),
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

/// 一个云文件在这台电脑上的位置，不管现在有没有。
pub fn local_path(steam: &VdfParser, app_id: u32, cloud_name: &str) -> Option<PathBuf> {
    let (root, name) = split_cloud_name(cloud_name);
    resolve_cloud_file_path(
        root,
        name,
        steam.get_steam_path(),
        steam.get_user_id(),
        app_id,
    )
    .ok()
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
    let same_size = cloud.is_some_and(|cloud| cloud.size == metadata.len());
    Some(FileVersion {
        size: metadata.len(),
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
            size,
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
    fn the_same_content_is_synced_whatever_the_times_say() {
        assert_eq!(
            status(Some(&version(3, 10, "aa")), Some(&version(3, 99, "aa"))),
            FileStatus::Synced
        );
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

    #[test]
    fn a_file_on_one_side_only_says_which() {
        let file = version(3, 10, "aa");
        assert_eq!(status(Some(&file), None), FileStatus::CloudOnly);
        assert_eq!(status(None, Some(&file)), FileStatus::LocalOnly);
        assert_eq!(status(None, None), FileStatus::RecordOnly);
    }
}
