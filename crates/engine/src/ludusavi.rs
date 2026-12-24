//! 读写 Ludusavi 的备份：每个游戏一个文件夹，`mapping.yaml` 记录文件原来的绝对路径。
//! 格式见 https://github.com/mtkennerly/ludusavi/blob/master/docs/help/backup-structure.md

use crate::downloader::path_within;
use crate::game_files;
use crate::language::say;
use crate::operations::App;
use crate::snapshot::{Side, SnapshotFile, SnapshotReason, Snapshots};
use crate::vdf_parser::VdfParser;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const MAPPING: &str = "mapping.yaml";
// 直接放在游戏文件夹里的备份叫 "."
const IN_PLACE: &str = ".";

#[derive(Debug, Serialize, Deserialize)]
struct Mapping {
    name: String,
    /// `drive-C` → `C:`；Linux 和 macOS 是 `drive-0` → 空。
    #[serde(default)]
    drives: BTreeMap<String, String>,
    #[serde(default)]
    backups: Vec<FullBackup>,
}

#[derive(Debug, Serialize, Deserialize)]
struct FullBackup {
    name: String,
    when: DateTime<Utc>,
    #[serde(default)]
    files: BTreeMap<String, StoredFile>,
    #[serde(default)]
    registry: Registry,
    #[serde(default)]
    children: Vec<DifferentialBackup>,
}

// 只记录和完整备份不同的部分；`None` 是被删掉的文件
#[derive(Debug, Serialize, Deserialize)]
struct DifferentialBackup {
    name: String,
    when: DateTime<Utc>,
    #[serde(default)]
    files: BTreeMap<String, Option<StoredFile>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredFile {
    hash: String,
    size: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Registry {
    hash: Option<String>,
}

/// 导入或导出的结果。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// 写了多少个备份。
    pub backups: usize,
    /// 没有处理的游戏和原因。
    pub skipped: Vec<(String, String)>,
}

// 一个时间点上的全部文件：原来的路径 → 现在的位置
struct Moment {
    when: DateTime<Utc>,
    files: BTreeMap<String, PathBuf>,
}

/// 把 `folder` 里的 Ludusavi 备份导入仓库；`apps` 是认识的游戏。
pub fn import(
    steam: &VdfParser,
    snapshots: &Snapshots,
    folder: &Path,
    apps: &[App],
) -> Result<Report> {
    let mut report = Report::default();
    let mut seen = 0;
    for entry in std::fs::read_dir(folder)?.flatten() {
        let game = entry.path();
        let Ok(text) = std::fs::read_to_string(game.join(MAPPING)) else {
            continue;
        };
        seen += 1;
        let title = entry.file_name().to_string_lossy().into_owned();
        let imported = yaml_serde::from_str(&text)
            .map_err(anyhow::Error::from)
            .and_then(|mapping| import_game(steam, snapshots, &game, &mapping, apps));
        match imported {
            Ok(count) => report.backups += count,
            Err(e) => report.skipped.push((title, format!("{e:#}"))),
        }
    }
    ensure!(
        seen > 0,
        say!(
            "这个文件夹里没有 Ludusavi 的备份",
            "This folder has no Ludusavi backups"
        )
    );
    Ok(report)
}

fn import_game(
    steam: &VdfParser,
    snapshots: &Snapshots,
    folder: &Path,
    mapping: &Mapping,
    apps: &[App],
) -> Result<usize> {
    let app = apps
        .iter()
        .find(|app| app.name.eq_ignore_ascii_case(&mapping.name))
        .with_context(|| {
            say!(
                "你的 Steam 云端没有同名的游戏",
                "No game in your Steam Cloud has this name"
            )
        })?;
    // Ludusavi 按绝对路径存，用这台电脑上的位置对应回云文件
    let names: HashMap<String, String> = game_files::load(steam, app.id, None)?
        .into_iter()
        .filter_map(|file| Some((comparable(&file.local_path?), file.cloud_name)))
        .collect();
    let existing: Vec<_> = snapshots
        .list(app.id)
        .into_iter()
        .map(|snapshot| snapshot.manifest.created_at)
        .collect();
    let mut count = 0;
    let mut matched = false;
    for moment in moments(folder, mapping)? {
        let files: Vec<_> = moment
            .files
            .iter()
            .filter_map(|(path, stored)| Some((names.get(&comparable(Path::new(path)))?, stored)))
            .collect();
        matched |= !files.is_empty();
        if files.is_empty() || existing.contains(&moment.when) {
            continue;
        }
        let mut writer =
            snapshots.create_at(app.id, &app.name, SnapshotReason::Imported, moment.when)?;
        for (cloud_name, stored) in files {
            let data = read_inside(folder, stored)?;
            writer.add(cloud_name, Side::Local, &data, None)?;
        }
        writer.finish()?;
        count += 1;
    }
    ensure!(
        matched,
        say!(
            "备份里的路径和这台电脑上的存档位置都对不上",
            "None of the backed up paths is a save location on this computer"
        )
    );
    Ok(count)
}

// 备份文件夹可能来自别处，里面的链接不能指到外面
fn read_inside(folder: &Path, stored: &Path) -> Result<Vec<u8>> {
    let shown = stored.display();
    let real = stored
        .canonicalize()
        .with_context(|| say!("备份里缺少文件 {shown}", "The backup is missing {shown}"))?;
    ensure!(
        real.starts_with(folder.canonicalize()?) && real.is_file(),
        say!(
            "备份里的文件指向文件夹外面: {shown}",
            "A file of the backup points outside its folder: {shown}"
        )
    );
    Ok(std::fs::read(real)?)
}

// Windows 的路径不区分大小写，两种斜杠都可能出现
fn comparable(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    if cfg!(target_os = "linux") {
        path
    } else {
        path.to_lowercase()
    }
}

fn moments(folder: &Path, mapping: &Mapping) -> Result<Vec<Moment>> {
    let mut moments = Vec::new();
    for full in &mapping.backups {
        let mut files = BTreeMap::new();
        for path in full.files.keys() {
            files.insert(path.clone(), stored_at(folder, &full.name, mapping, path)?);
        }
        for child in &full.children {
            let mut changed = files.clone();
            for (path, stored) in &child.files {
                match stored {
                    Some(_) => {
                        let at = stored_at(folder, &child.name, mapping, path)?;
                        changed.insert(path.clone(), at);
                    }
                    None => {
                        changed.remove(path);
                    }
                }
            }
            moments.push(Moment {
                when: child.when,
                files: changed,
            });
        }
        moments.push(Moment {
            when: full.when,
            files,
        });
    }
    Ok(moments)
}

fn stored_at(folder: &Path, backup: &str, mapping: &Mapping, path: &str) -> Result<PathBuf> {
    ensure!(
        !backup.ends_with(".zip"),
        say!(
            "备份是 zip 格式。请在 Ludusavi 里改用 simple 格式再备份一次",
            "The backup is a zip file. Back up again in Ludusavi with the simple format"
        )
    );
    // `C:/Users/…` 存在 `drive-C/Users/…`；最长的盘符先匹配，空盘符放最后
    let (drive, rest) = mapping
        .drives
        .iter()
        .filter_map(|(drive, prefix)| Some((drive, prefix, path.strip_prefix(prefix.as_str())?)))
        .max_by_key(|(_, prefix, _)| prefix.len())
        .map(|(drive, _, rest)| (drive, rest.trim_start_matches('/')))
        .with_context(|| path.to_string())?;
    let folder = match backup {
        IN_PLACE => folder.to_path_buf(),
        _ => path_within(folder, backup)?,
    };
    path_within(&path_within(&folder, drive)?, rest)
}

/// 把每个应用最近的一个备份写成 Ludusavi 能读的格式；已有同名游戏时跳过，不覆盖。
pub fn export(
    steam: &VdfParser,
    snapshots: &Snapshots,
    folder: &Path,
    apps: &[App],
) -> Result<Report> {
    let mut report = Report::default();
    for app in apps {
        let Some(snapshot) = snapshots.list(app.id).into_iter().next() else {
            continue;
        };
        let place = |file: &SnapshotFile| game_files::local_path(steam, app.id, &file.cloud_name);
        match export_game(&snapshot, folder, app, &place) {
            Ok(left_out) => {
                report.backups += 1;
                if left_out > 0 {
                    let reason = say!(
                        "写好了，但有 {left_out} 个文件在这台电脑上没有位置，没有写进去",
                        "written, but {left_out} files have no place on this computer and were left out"
                    );
                    report.skipped.push((app.name.clone(), reason));
                }
            }
            Err(e) => report.skipped.push((app.name.clone(), format!("{e:#}"))),
        }
    }
    Ok(report)
}

// 返回有几个文件没有写进去
fn export_game(
    snapshot: &crate::snapshot::Snapshot,
    folder: &Path,
    app: &App,
    place: &dyn Fn(&SnapshotFile) -> Option<PathBuf>,
) -> Result<usize> {
    let target = folder.join(folder_name(&app.name));
    ensure!(
        !target.exists(),
        say!("已经有这个游戏的文件夹", "This game already has a folder")
    );
    let mut mapping = Mapping {
        name: app.name.clone(),
        drives: BTreeMap::new(),
        backups: Vec::new(),
    };
    let mut files = BTreeMap::new();
    let mut left_out = 0;
    for file in &snapshot.manifest.files {
        let Some(path) = place(file) else {
            left_out += 1;
            continue;
        };
        let path = path.to_string_lossy().replace('\\', "/");
        let (drive, prefix, rest) = split_drive(&path);
        mapping.drives.insert(drive.clone(), prefix);
        let stored = path_within(&path_within(&target, &drive)?, &rest)?;
        if let Some(parent) = stored.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let data = snapshot.read(file)?;
        std::fs::write(&stored, &data)?;
        files.insert(
            path,
            StoredFile {
                hash: file.sha1.clone(),
                size: data.len() as u64,
            },
        );
    }
    ensure!(
        !files.is_empty(),
        say!(
            "游戏没有安装，不知道存档在这台电脑上的位置",
            "The game is not installed, so its save location on this computer is unknown"
        )
    );
    mapping.backups.push(FullBackup {
        name: IN_PLACE.to_string(),
        when: snapshot.manifest.created_at,
        files,
        registry: Registry::default(),
        children: Vec::new(),
    });
    std::fs::write(target.join(MAPPING), yaml_serde::to_string(&mapping)?)?;
    Ok(left_out)
}

// `C:/a` → (`drive-C`, `C:`, `a`)；`/a` → (`drive-0`, 空, `a`)
fn split_drive(path: &str) -> (String, String, String) {
    match path.split_once(":/") {
        Some((letter, rest)) if letter.len() == 1 => (
            format!("drive-{letter}"),
            format!("{letter}:"),
            rest.to_string(),
        ),
        _ => (
            "drive-0".to_string(),
            String::new(),
            path.trim_start_matches('/').to_string(),
        ),
    }
}

// 和 Ludusavi 的规则一致：开头结尾的点和文件名里不能用的字符换成 `_`
fn folder_name(name: &str) -> String {
    let mut name: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c => c,
        })
        .collect();
    if name.starts_with('.') {
        name.replace_range(..1, "_");
    }
    if name.ends_with('.') {
        name.replace_range(name.len() - 1.., "_");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPPING_YAML: &str = r#"
name: Celeste
drives:
  drive-0: ""
backups:
  - name: "."
    when: 2026-01-02T03:04:05Z
    os: mac
    files:
      /saves/0.sav: { hash: aa, size: 3 }
      /saves/1.sav: { hash: bb, size: 3 }
    registry: { hash: ~ }
    children:
      - name: backup-20260103T000000Z-diff
        when: 2026-01-03T00:00:00Z
        files:
          /saves/0.sav: { hash: cc, size: 3 }
          /saves/1.sav: ~
"#;

    #[test]
    fn a_differential_backup_replaces_and_removes_files_of_the_full_one() {
        let mapping: Mapping = yaml_serde::from_str(MAPPING_YAML).unwrap();
        let moments = moments(Path::new("/backup/Celeste"), &mapping).unwrap();

        assert_eq!(
            moments[0].files,
            BTreeMap::from([(
                "/saves/0.sav".to_string(),
                PathBuf::from("/backup/Celeste/backup-20260103T000000Z-diff/drive-0/saves/0.sav")
            )])
        );
        assert_eq!(moments[1].files.len(), 2);
        assert_eq!(
            moments[1].files["/saves/1.sav"],
            PathBuf::from("/backup/Celeste/drive-0/saves/1.sav")
        );
    }

    #[test]
    fn a_windows_path_is_stored_under_its_drive() {
        let mapping = Mapping {
            name: "Game".to_string(),
            drives: BTreeMap::from([("drive-C".to_string(), "C:".to_string())]),
            backups: Vec::new(),
        };
        assert_eq!(
            stored_at(Path::new("/b"), IN_PLACE, &mapping, "C:/Users/a/1.sav").unwrap(),
            PathBuf::from("/b/drive-C/Users/a/1.sav")
        );
        assert_eq!(
            split_drive("C:/Users/a/1.sav"),
            (
                "drive-C".to_string(),
                "C:".to_string(),
                "Users/a/1.sav".to_string()
            )
        );
    }

    #[test]
    fn an_exported_backup_reads_back_as_the_same_files() {
        let folder = tempfile::tempdir().unwrap();
        let app = App {
            id: 7,
            name: "A: Game.".to_string(),
        };
        let mut writer = Snapshots::new(folder.path().join("backups"))
            .create(app.id, &app.name, SnapshotReason::Manual)
            .unwrap();
        writer.add("1.sav", Side::Cloud, b"one", None).unwrap();
        let snapshot = writer.finish().unwrap();
        let out = folder.path().join("ludusavi");

        let place = |_: &SnapshotFile| Some(PathBuf::from("/saves/1.sav"));
        export_game(&snapshot, &out, &app, &place).unwrap();

        let game = out.join("A_ Game_");
        let text = std::fs::read_to_string(game.join(MAPPING)).unwrap();
        let mapping: Mapping = yaml_serde::from_str(&text).unwrap();
        let moments = moments(&game, &mapping).unwrap();
        assert_eq!(moments[0].when, snapshot.manifest.created_at);
        assert_eq!(
            std::fs::read(&moments[0].files["/saves/1.sav"]).unwrap(),
            b"one"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_backup_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("game");
        std::fs::create_dir(&game).unwrap();
        std::fs::write(folder.path().join("secret"), b"x").unwrap();
        std::fs::write(game.join("1.sav"), b"one").unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret"), game.join("2.sav")).unwrap();

        assert_eq!(read_inside(&game, &game.join("1.sav")).unwrap(), b"one");
        assert!(read_inside(&game, &game.join("2.sav")).is_err());
    }

    #[test]
    fn a_mapping_cannot_point_outside_its_folder() {
        let mapping = Mapping {
            name: "Game".to_string(),
            drives: BTreeMap::from([("..".to_string(), String::new())]),
            backups: Vec::new(),
        };
        assert!(stored_at(Path::new("/b"), IN_PLACE, &mapping, "/etc/passwd").is_err());
    }
}
