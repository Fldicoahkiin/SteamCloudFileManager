//! 存档快照：每个快照是一个目录，`files/` 里是文件，`manifest.json` 说明它们来自哪里。

use crate::cloud_service::hex;
use crate::downloader::path_within;
use anyhow::{Context, Result};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

const MANIFEST: &str = "manifest.json";
const FORMAT_VERSION: u32 = 2;

/// 为什么有这个快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotReason {
    Manual,
    BeforeDelete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotFile {
    /// 云服务里的名字，例如 `%GameInstall%Saves/1.sav`。
    pub cloud_name: String,
    /// 在快照 `files/` 目录里的位置，用 `/` 分隔。
    pub path: String,
    pub size: u64,
    pub sha1: String,
    /// 云端记录的修改时间，Unix 秒。
    pub time: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub app_id: u32,
    pub app_name: String,
    pub created_at: DateTime<Utc>,
    pub reason: SnapshotReason,
    pub files: Vec<SnapshotFile>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub manifest: Manifest,
}

/// 快照所在的目录，每个应用一个子目录。
#[derive(Debug, Clone)]
pub struct Snapshots {
    root: PathBuf,
}

impl Snapshots {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// 一个应用的快照，最近的在前。
    pub fn list(&self, app_id: u32) -> Vec<Snapshot> {
        let Ok(entries) = std::fs::read_dir(self.root.join(app_id.to_string())) else {
            return Vec::new();
        };
        let mut snapshots: Vec<Snapshot> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let text = std::fs::read_to_string(path.join(MANIFEST)).ok()?;
                match serde_json::from_str(&text) {
                    Ok(manifest) => Some(Snapshot { path, manifest }),
                    Err(e) => {
                        tracing::warn!("无法读取快照 {}: {e}", path.display());
                        None
                    }
                }
            })
            .collect();
        snapshots.sort_by_key(|snapshot| std::cmp::Reverse(snapshot.manifest.created_at));
        snapshots
    }

    /// 开始一个快照。没有 `finish` 就丢弃的话，已写入的文件会一起清掉。
    pub fn create(
        &self,
        app_id: u32,
        app_name: &str,
        reason: SnapshotReason,
    ) -> Result<SnapshotWriter> {
        let parent = self.root.join(app_id.to_string());
        std::fs::create_dir_all(&parent)
            .with_context(|| format!("无法创建备份目录 {}", parent.display()))?;
        let created_at = Utc::now();
        let stamp = created_at
            .with_timezone(&Local)
            .format("%Y%m%d_%H%M%S_%3f")
            .to_string();
        let path = parent.join(stamp);
        std::fs::create_dir(&path)
            .with_context(|| format!("无法创建备份目录 {}", path.display()))?;
        Ok(SnapshotWriter {
            path,
            finished: false,
            manifest: Manifest {
                version: FORMAT_VERSION,
                app_id,
                app_name: app_name.to_string(),
                created_at,
                reason,
                files: Vec::new(),
            },
        })
    }
}

/// 正在写入的快照。
pub struct SnapshotWriter {
    path: PathBuf,
    finished: bool,
    manifest: Manifest,
}

impl SnapshotWriter {
    /// 写入一个文件，再读回来核对内容。
    pub fn add(&mut self, cloud_name: &str, data: &[u8], time: Option<i64>) -> Result<()> {
        let (path, target) = self.write_new(&stored_path(cloud_name), data)?;
        let sha1 = hex(&Sha1::digest(data));
        anyhow::ensure!(
            crate::game_files::file_sha1(&target)? == sha1,
            "写入的备份和原内容不一致: {}",
            target.display()
        );
        self.manifest.files.push(SnapshotFile {
            cloud_name: cloud_name.to_string(),
            path,
            size: data.len() as u64,
            sha1,
            time,
        });
        Ok(())
    }

    // 从不覆盖已写入的文件：云端区分大小写，这台电脑的磁盘可能不区分，重名时换一个名字
    fn write_new(&self, path: &str, data: &[u8]) -> Result<(String, PathBuf)> {
        let folder = self.path.join("files");
        for copy in 1.. {
            let path = match copy {
                1 => path.to_string(),
                _ => format!("{path}~{copy}"),
            };
            let target = path_within(&folder, &path)?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match std::fs::File::create_new(&target) {
                Ok(mut file) => {
                    file.write_all(data)
                        .with_context(|| format!("无法写入 {}", target.display()))?;
                    return Ok((path, target));
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(e).with_context(|| format!("无法写入 {}", target.display()));
                }
            }
        }
        unreachable!("总能找到没用过的名字")
    }

    pub fn finish(mut self) -> Result<Snapshot> {
        let text = serde_json::to_string_pretty(&self.manifest)?;
        std::fs::write(self.path.join(MANIFEST), text).context("无法写入备份清单")?;
        self.finished = true;
        Ok(Snapshot {
            path: self.path.clone(),
            manifest: self.manifest.clone(),
        })
    }
}

impl Drop for SnapshotWriter {
    fn drop(&mut self) {
        if !self.finished
            && let Err(e) = std::fs::remove_dir_all(&self.path)
        {
            tracing::warn!("无法清理没完成的备份 {}: {e}", self.path.display());
        }
    }
}

// Root 放在第一层目录，避免不同 Root 下的同名文件互相覆盖
fn stored_path(cloud_name: &str) -> String {
    match cloud_name
        .strip_prefix('%')
        .and_then(|rest| rest.split_once('%'))
    {
        Some((root, name)) if !root.is_empty() => format!("{root}/{name}"),
        _ => format!("Default/{cloud_name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_snapshot_is_listed_with_its_files() {
        let folder = tempfile::tempdir().unwrap();
        let snapshots = Snapshots::new(folder.path().to_path_buf());

        let mut writer = snapshots
            .create(7, "Steam", SnapshotReason::Manual)
            .unwrap();
        writer
            .add("%GameInstall%Saves/1.sav", b"one", Some(5))
            .unwrap();
        writer.add("Saves/1.sav", b"two", None).unwrap();
        writer.finish().unwrap();

        let listed = snapshots.list(7);
        let files = listed[0].path.join("files");
        assert_eq!(
            std::fs::read(files.join("GameInstall/Saves/1.sav")).unwrap(),
            b"one"
        );
        assert_eq!(
            std::fs::read(files.join("Default/Saves/1.sav")).unwrap(),
            b"two"
        );
        assert_eq!(listed[0].manifest.files.len(), 2);
    }

    #[test]
    fn an_unfinished_snapshot_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let snapshots = Snapshots::new(folder.path().to_path_buf());
        let mut writer = snapshots
            .create(7, "Steam", SnapshotReason::Manual)
            .unwrap();
        writer.add("1.sav", b"one", None).unwrap();

        drop(writer);

        let left = std::fs::read_dir(folder.path().join("7")).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn two_cloud_names_for_one_place_on_disk_are_both_kept() {
        let folder = tempfile::tempdir().unwrap();
        let mut writer = Snapshots::new(folder.path().to_path_buf())
            .create(7, "Steam", SnapshotReason::BeforeDelete)
            .unwrap();
        writer.add("saves/1.sav", b"one", None).unwrap();
        writer.add("saves//1.sav", b"two", None).unwrap();

        let snapshot = writer.finish().unwrap();

        let contents: Vec<_> = snapshot
            .manifest
            .files
            .iter()
            .map(|file| std::fs::read(snapshot.path.join("files").join(&file.path)).unwrap())
            .collect();
        assert_eq!(contents, [b"one", b"two"]);
    }

    #[test]
    fn a_name_that_leaves_the_snapshot_is_rejected() {
        let folder = tempfile::tempdir().unwrap();
        let mut writer = Snapshots::new(folder.path().to_path_buf())
            .create(7, "Steam", SnapshotReason::Manual)
            .unwrap();
        assert!(writer.add("../../1.sav", b"one", None).is_err());
    }
}
