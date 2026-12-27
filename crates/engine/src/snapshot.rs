//! 存档仓库：每个快照是一个目录，`files/` 里是原样的文件，`manifest.json` 说明它们来自哪里。
//! 同一个应用里内容相同的文件只占一份空间（硬链接），删掉任何一个快照都不影响其他的。
//! 格式说明见 `BACKUP_FORMAT.md`。

use crate::backup::{BackupManifest, get_root_folder_name};
use crate::cloud_service::hex;
use crate::downloader::path_within;
use crate::game_files::{self, file_sha1};
use crate::language::say;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const MANIFEST: &str = "manifest.json";
const FILES: &str = "files";
const FORMAT_VERSION: u32 = 2;

/// 为什么有这个快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotReason {
    Manual,
    BeforeDelete,
    BeforeRestore,
    BeforeUpload,
    /// 用云端内容覆盖本地之前。
    BeforeDownload,
    /// 由命令行或插件自动创建，例如开玩前。
    Automatic,
    Imported,
}

impl SnapshotReason {
    /// 用户自己留下的快照不会被自动清理。
    pub fn is_kept(self) -> bool {
        matches!(self, Self::Manual | Self::Imported)
    }
}

/// 文件是从哪一侧取的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Cloud,
    Local,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotFile {
    /// 云服务里的名字，例如 `%GameInstall%Saves/1.sav`。
    pub cloud_name: String,
    #[serde(default)]
    pub side: Side,
    /// 在快照 `files/` 目录里的位置，用 `/` 分隔。
    pub path: String,
    pub size: u64,
    /// 旧版备份没有记录时为空。
    pub sha1: String,
    /// 修改时间，Unix 秒。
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
    /// 该备份但没读到的文件，用云服务里的名字。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub manifest: Manifest,
    // 文件所在的目录：旧版备份直接放在快照目录里
    files: PathBuf,
}

impl Snapshot {
    /// 快照里一个文件的位置。
    pub fn file_path(&self, file: &SnapshotFile) -> Result<PathBuf> {
        path_within(&self.files, &file.path)
    }

    /// 读出一个文件，内容和清单不一致时报错。
    pub fn read(&self, file: &SnapshotFile) -> Result<Vec<u8>> {
        let path = self.file_path(file)?;
        let shown = path.display();
        let data = std::fs::read(&path)
            .with_context(|| say!("无法读取 {shown}", "Cannot read {shown}"))?;
        ensure!(
            file.sha1.is_empty() || hex(&Sha1::digest(&data)) == file.sha1,
            say!(
                "备份里的文件被改过或已损坏: {shown}",
                "The backed up file was changed or damaged: {shown}"
            )
        );
        Ok(data)
    }
}

/// 快照所在的目录，每个应用一个子目录。
#[derive(Debug, Clone)]
pub struct Snapshots {
    root: PathBuf,
    keep: Option<usize>,
}

impl Snapshots {
    pub fn new(root: PathBuf) -> Self {
        Self { root, keep: None }
    }

    /// 每个应用最多留 `keep` 个自动创建的快照；`None` 全部保留。
    pub fn keeping(self, keep: Option<usize>) -> Self {
        Self { keep, ..self }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 一个应用的快照，最近的在前。
    pub fn list(&self, app_id: u32) -> Vec<Snapshot> {
        let mut snapshots: Vec<Snapshot> = folders(&self.root.join(app_id.to_string()))
            .filter_map(|path| read(&path))
            .collect();
        let suffix = format!("_{app_id}_");
        snapshots.extend(
            folders(&self.root)
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().contains(&suffix))
                })
                .filter_map(|path| read_earlier_format(&path))
                .filter(|snapshot| snapshot.manifest.app_id == app_id),
        );
        snapshots.sort_by_key(|snapshot| std::cmp::Reverse(snapshot.manifest.created_at));
        snapshots
    }

    /// 有快照的应用。
    pub fn apps(&self) -> Vec<u32> {
        let mut apps: Vec<u32> = folders(&self.root)
            .filter_map(|path| path.file_name()?.to_str()?.parse().ok())
            .collect();
        apps.sort_unstable();
        apps
    }

    /// 把一个快照移到回收站；只接受仓库里的快照。
    pub fn trash(&self, path: &Path) -> Result<()> {
        let shown = path.display();
        ensure!(
            path.starts_with(&self.root)
                && path != self.root
                && path.join(MANIFEST).is_file()
                && !path.components().any(|part| part.as_os_str() == ".."),
            say!("这不是一个备份: {shown}", "This is not a backup: {shown}")
        );
        trash::delete(path).with_context(|| {
            say!(
                "无法移到回收站",
                "Could not move the backup to the recycle bin"
            )
        })
    }

    /// 把超出保留数量的自动快照移到回收站。
    pub fn prune(&self, app_id: u32) {
        for snapshot in self.expired(app_id) {
            if let Err(e) = trash::delete(&snapshot.path) {
                tracing::warn!("无法清理旧备份 {}: {e}", snapshot.path.display());
            }
        }
    }

    fn expired(&self, app_id: u32) -> Vec<Snapshot> {
        let Some(keep) = self.keep else {
            return Vec::new();
        };
        self.list(app_id)
            .into_iter()
            .filter(|snapshot| !snapshot.manifest.reason.is_kept())
            .skip(keep)
            .collect()
    }

    /// 开始一个快照。没有 `finish` 就丢弃的话，已写入的文件会一起清掉。
    pub fn create(
        &self,
        app_id: u32,
        app_name: &str,
        reason: SnapshotReason,
    ) -> Result<SnapshotWriter> {
        self.create_at(app_id, app_name, reason, Utc::now())
    }

    /// 同 [`Snapshots::create`]，时间由调用者给出，用于导入别处的备份。
    pub fn create_at(
        &self,
        app_id: u32,
        app_name: &str,
        reason: SnapshotReason,
        created_at: DateTime<Utc>,
    ) -> Result<SnapshotWriter> {
        let mut known = HashMap::new();
        for snapshot in self.list(app_id) {
            for file in &snapshot.manifest.files {
                if let Ok(path) = snapshot.file_path(file)
                    && !file.sha1.is_empty()
                {
                    known.entry(file.sha1.clone()).or_insert(path);
                }
            }
        }
        let stamp = created_at
            .with_timezone(&Local)
            .format("%Y%m%d_%H%M%S_%3f")
            .to_string();
        let path = new_folder(&self.root.join(app_id.to_string()), &stamp)?;
        Ok(SnapshotWriter {
            known,
            finished: false,
            manifest: Manifest {
                version: FORMAT_VERSION,
                app_id,
                app_name: app_name.to_string(),
                created_at,
                reason,
                files: Vec::new(),
                missing: Vec::new(),
            },
            path,
        })
    }
}

// 同一毫秒里可能开始两个快照
fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    let shown = parent.display();
    let failed = || {
        say!(
            "无法创建备份目录 {shown}",
            "Cannot create the backup folder {shown}"
        )
    };
    std::fs::create_dir_all(parent).with_context(failed)?;
    for copy in 1.. {
        let path = parent.join(match copy {
            1 => name.to_string(),
            _ => format!("{name}~{copy}"),
        });
        match std::fs::create_dir(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            created => return created.map(|()| path).with_context(failed),
        }
    }
    unreachable!("总能找到没用过的名字")
}

fn folders(parent: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
}

fn read(path: &Path) -> Option<Snapshot> {
    let text = std::fs::read_to_string(path.join(MANIFEST)).ok()?;
    match serde_json::from_str(&text) {
        Ok(manifest) => Some(Snapshot {
            files: path.join(FILES),
            path: path.to_path_buf(),
            manifest,
        }),
        Err(e) => {
            tracing::warn!("无法读取快照 {}: {e}", path.display());
            None
        }
    }
}

// 1.3 版的备份：每个 Root 一个目录，清单里没有 SHA-1
fn read_earlier_format(path: &Path) -> Option<Snapshot> {
    let text = std::fs::read_to_string(path.join(MANIFEST)).ok()?;
    let manifest: BackupManifest = serde_json::from_str(&text).ok()?;
    let created_at = DateTime::parse_from_rfc3339(&manifest.backup_time).ok()?;
    Some(Snapshot {
        files: path.to_path_buf(),
        path: path.to_path_buf(),
        manifest: Manifest {
            version: manifest.version,
            app_id: manifest.app_id,
            app_name: manifest.game_name,
            created_at: created_at.with_timezone(&Utc),
            reason: SnapshotReason::Manual,
            files: manifest
                .files
                .into_iter()
                .map(|file| SnapshotFile {
                    cloud_name: game_files::cloud_name(file.root_index, &file.name),
                    side: Side::Cloud,
                    path: format!(
                        "{}/{}",
                        get_root_folder_name(file.root_index),
                        file.relative_path
                    ),
                    size: file.size,
                    sha1: file.sha1.unwrap_or_default(),
                    time: None,
                })
                .collect(),
            missing: Vec::new(),
        },
    })
}

/// 正在写入的快照。
pub struct SnapshotWriter {
    path: PathBuf,
    finished: bool,
    manifest: Manifest,
    // 这个应用已有的内容：SHA-1 → 文件
    known: HashMap<String, PathBuf>,
}

impl SnapshotWriter {
    pub fn is_empty(&self) -> bool {
        self.manifest.files.is_empty()
    }

    /// 以前的快照里有这份内容时读出来，内容核对过。
    pub fn kept(&self, sha1: &str) -> Option<Vec<u8>> {
        let data = std::fs::read(self.known.get(sha1)?).ok()?;
        (hex(&Sha1::digest(&data)) == sha1).then_some(data)
    }

    /// 记下一个没读到的文件。
    pub fn miss(&mut self, cloud_name: &str) {
        self.manifest.missing.push(cloud_name.to_string());
    }

    /// 按名字排好清单；几个文件同时写入时，先后不定。
    pub fn sort(&mut self) {
        let files = &mut self.manifest.files;
        files.sort_by(|a, b| a.cloud_name.cmp(&b.cloud_name));
    }

    /// 和另一个快照的文件和内容都一样。
    pub fn holds_the_same_as(&self, other: &Snapshot) -> bool {
        let contents = |files: &[SnapshotFile]| {
            let mut contents: Vec<_> = files
                .iter()
                .map(|file| (file.cloud_name.clone(), file.sha1.clone()))
                .collect();
            contents.sort();
            contents
        };
        contents(&self.manifest.files) == contents(&other.manifest.files)
    }

    /// 写入一个文件，再读回来核对内容。
    pub fn add(
        &mut self,
        cloud_name: &str,
        side: Side,
        data: &[u8],
        time: Option<i64>,
    ) -> Result<()> {
        let sha1 = hex(&Sha1::digest(data));
        let earlier = self
            .known
            .get(&sha1)
            .filter(|path| file_sha1(path).is_ok_and(|found| found == sha1));
        let folder = self.path.join(FILES);
        let (path, target) = write_new(&folder, cloud_name, |target| {
            // 磁盘不支持硬链接时照常写一份
            if let Some(earlier) = earlier {
                match std::fs::hard_link(earlier, target) {
                    Err(e) if e.kind() != ErrorKind::AlreadyExists => {}
                    linked => return linked,
                }
            }
            std::fs::File::create_new(target)?.write_all(data)
        })?;
        ensure!(
            file_sha1(&target)? == sha1,
            say!(
                "写入的备份和原内容不一致: {path}",
                "The written backup does not match the original: {path}"
            )
        );
        self.known.entry(sha1.clone()).or_insert(target);
        self.manifest.files.push(SnapshotFile {
            cloud_name: cloud_name.to_string(),
            side,
            path,
            size: data.len() as u64,
            sha1,
            time,
        });
        Ok(())
    }

    pub fn finish(mut self) -> Result<Snapshot> {
        let text = serde_json::to_string_pretty(&self.manifest)?;
        std::fs::write(self.path.join(MANIFEST), text)
            .with_context(|| say!("无法写入备份清单", "Cannot write the backup's manifest"))?;
        self.finished = true;
        Ok(Snapshot {
            path: self.path.clone(),
            files: self.path.join(FILES),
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

/// 把一个云文件写进 `folder`，从不覆盖已有的文件；返回写到了哪里。
pub fn save_new(folder: &Path, cloud_name: &str, data: &[u8]) -> Result<PathBuf> {
    write_new(folder, cloud_name, |target| {
        std::fs::File::create_new(target)?.write_all(data)
    })
    .map(|(_, target)| target)
}

// 云端区分大小写，这台电脑的磁盘可能不区分，重名时换一个名字
fn write_new(
    folder: &Path,
    cloud_name: &str,
    write: impl Fn(&Path) -> std::io::Result<()>,
) -> Result<(String, PathBuf)> {
    let stored = stored_path(cloud_name);
    for copy in 1.. {
        let path = match copy {
            1 => stored.clone(),
            _ => format!("{stored}~{copy}"),
        };
        let target = path_within(folder, &path)?;
        let shown = target.display();
        let failed = || say!("无法写入 {shown}", "Cannot write {shown}");
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).with_context(failed)?;
        }
        match write(&target) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            written => {
                written.with_context(failed)?;
                return Ok((path, target));
            }
        }
    }
    unreachable!("总能找到没用过的名字")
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
            .add("%GameInstall%Saves/1.sav", Side::Cloud, b"one", Some(5))
            .unwrap();
        writer
            .add("Saves/1.sav", Side::Cloud, b"two", None)
            .unwrap();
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
        writer.add("1.sav", Side::Cloud, b"one", None).unwrap();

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
        writer
            .add("saves/1.sav", Side::Cloud, b"one", None)
            .unwrap();
        writer
            .add("saves//1.sav", Side::Cloud, b"two", None)
            .unwrap();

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
        assert!(
            writer
                .add("../../1.sav", Side::Cloud, b"one", None)
                .is_err()
        );
    }

    fn snapshot(root: &Path, reason: SnapshotReason, content: &[u8]) -> Snapshot {
        let mut writer = Snapshots::new(root.to_path_buf())
            .create(7, "Steam", reason)
            .unwrap();
        writer.add("1.sav", Side::Cloud, content, None).unwrap();
        writer.finish().unwrap()
    }

    #[test]
    fn deleting_a_snapshot_leaves_the_same_content_in_another() {
        let folder = tempfile::tempdir().unwrap();
        let first = snapshot(folder.path(), SnapshotReason::Manual, b"one");
        let second = snapshot(folder.path(), SnapshotReason::Manual, b"one");

        std::fs::remove_dir_all(&first.path).unwrap();

        assert_eq!(second.read(&second.manifest.files[0]).unwrap(), b"one");
    }

    #[cfg(unix)]
    #[test]
    fn the_same_content_takes_space_once() {
        use std::os::unix::fs::MetadataExt;
        let folder = tempfile::tempdir().unwrap();
        snapshot(folder.path(), SnapshotReason::Manual, b"one");
        let second = snapshot(folder.path(), SnapshotReason::Manual, b"one");

        let path = second.file_path(&second.manifest.files[0]).unwrap();
        assert_eq!(std::fs::metadata(path).unwrap().nlink(), 2);
    }

    #[test]
    fn a_damaged_file_is_not_read_as_a_backup() {
        let folder = tempfile::tempdir().unwrap();
        let snapshot = snapshot(folder.path(), SnapshotReason::Manual, b"one");
        let file = &snapshot.manifest.files[0];

        std::fs::write(snapshot.file_path(file).unwrap(), b"two").unwrap();

        assert!(snapshot.read(file).is_err());
    }

    #[test]
    fn only_automatic_snapshots_expire() {
        let folder = tempfile::tempdir().unwrap();
        snapshot(folder.path(), SnapshotReason::Manual, b"one");
        let oldest = snapshot(folder.path(), SnapshotReason::BeforeDelete, b"two");
        snapshot(folder.path(), SnapshotReason::BeforeDelete, b"three");

        let expired = Snapshots::new(folder.path().to_path_buf())
            .keeping(Some(1))
            .expired(7);

        assert_eq!(expired, [oldest]);
    }

    #[test]
    fn a_backup_made_by_version_1_3_is_listed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Steam_7_20260102_030405");
        std::fs::create_dir_all(path.join("root1_GameInstall")).unwrap();
        std::fs::write(path.join("root1_GameInstall/1.sav"), b"one").unwrap();
        let manifest = serde_json::json!({
            "version": 1, "app_id": 7, "game_name": "Steam",
            "backup_time": "2026-01-02T03:04:05+08:00", "total_files": 1, "total_size": 3,
            "files": [{ "name": "1.sav", "size": 3, "sha1": null, "root_index": 1,
                        "root_name": "GameInstall", "relative_path": "1.sav" }],
            "roots": [],
        });
        std::fs::write(path.join(MANIFEST), manifest.to_string()).unwrap();

        let listed = Snapshots::new(folder.path().to_path_buf()).list(7);

        let file = &listed[0].manifest.files[0];
        assert_eq!(file.cloud_name, "%GameInstall%1.sav");
        assert_eq!(listed[0].read(file).unwrap(), b"one");
    }
}
