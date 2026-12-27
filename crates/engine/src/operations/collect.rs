//! 只读云端的操作：备份、备份整个账号、导出到文件夹。

use super::*;
use crate::cloud_service::{DOWNLOADS_AT_ONCE, Refused, RemoteFile, WrongSha1};
use crate::game_files::{FileStatus, GameFile};
use crate::snapshot::{Side, SnapshotReason, SnapshotWriter, save_new};
use anyhow::bail;
use std::sync::RwLock;
use std::sync::atomic::AtomicUsize;

/// 步骤里记着这一项时，备份的是这台电脑上的版本，值是没读到云端的原因。
const CLOUD_NOT_READ: &str = "cloud_not_read";

struct Found {
    file: GameFile,
    remote: Option<RemoteFile>,
    /// 没能列出云端文件的原因；这时用的是 Steam 上次同步的记录。
    offline: Option<String>,
    /// 这台电脑上的更新时用本地的：刚玩完的存档可能还没传上去。
    newest: bool,
}

struct Content {
    data: Vec<u8>,
    side: Side,
    time: Option<i64>,
    origin: Origin,
}

impl Found {
    fn size(&self) -> u64 {
        self.version()
            .and_then(|version| version.size)
            .unwrap_or_default()
    }

    fn takes_local(&self) -> bool {
        self.newest && self.file.status == FileStatus::LocalNewer
    }

    fn version(&self) -> Option<&game_files::FileVersion> {
        if self.takes_local() {
            return self.file.local.as_ref();
        }
        self.file.cloud.as_ref().or(self.file.local.as_ref())
    }

    fn side(&self) -> Side {
        match self.file.status {
            FileStatus::LocalOnly => Side::Local,
            _ if self.takes_local() => Side::Local,
            // 离线时读的是本地，云端可能已经有更新的版本
            _ if self.offline.is_some() => Side::Local,
            _ => Side::Cloud,
        }
    }

    // 这台电脑上的内容和要备份的云端版本不同时，它的位置
    fn other_side(&self) -> Option<&Path> {
        let differs = matches!(
            self.file.status,
            FileStatus::LocalNewer | FileStatus::CloudNewer | FileStatus::Different
        );
        self.file
            .local_path
            .as_deref()
            .filter(|_| differs && self.file.local.is_some() && !self.takes_local())
    }
}

impl<S: SteamService> Runner<'_, S> {
    pub(super) fn back_up(&self, names: &[String], automatic: bool) -> Result<OperationState> {
        let mut files = self.recorder.step(StepKind::Check, |step| {
            let files = self.find(self.app.id, names);
            self.take_calls(step);
            files
        })?;
        for file in &mut files {
            file.newest = automatic;
        }
        self.recorder
            .update(|operation| operation.files = rows(&files));
        self.recorder.step(StepKind::Backup, |step| {
            step.progress(0, files.len());
            let saved = self.save_snapshot(step, self.app, None, &files, automatic)?;
            self.recorder
                .update(|operation| operation.output = saved.path);
            if saved.is_stopped {
                return Ok(OperationState::Cancelled);
            }
            step.progress(saved.done, files.len());
            Ok(outcome(saved.done, files.len()))
        })
    }

    // 把一个应用的文件存成一个快照；中途取消时什么也不留。`row` 是账号备份里这个应用的那一行
    fn save_snapshot(
        &self,
        step: &StepRecorder,
        app: &App,
        row: Option<&str>,
        files: &[Found],
        automatic: bool,
    ) -> Result<Saved> {
        note_offline(step, files);
        let reason = if automatic {
            SnapshotReason::Automatic
        } else {
            SnapshotReason::Manual
        };
        let latest = self.snapshots.list(app.id).into_iter().next();
        let writer = RwLock::new(self.snapshots.create(app.id, &app.name, reason)?);
        let handled = self.each(step, row, files, |found| {
            self.save_file(&writer, app.id, row, found)
        });
        if handled.is_stopped {
            self.recorder.update(|operation| forget(operation, row));
            return Ok(Saved {
                is_stopped: true,
                ..Saved::default()
            });
        }
        let mut writer = writer.into_inner().unwrap_or_else(PoisonError::into_inner);
        writer.sort();
        for (index, _) in &handled.failed {
            writer.miss(&files[*index].file.cloud_name);
        }
        let path = match latest {
            Some(latest) if automatic && writer.holds_the_same_as(&latest) => Some(latest.path),
            _ if writer.is_empty() => None,
            _ => Some(writer.finish()?.path),
        };
        if automatic {
            self.snapshots.prune(app.id);
        }
        Ok(Saved {
            done: files.len() - handled.failed.len(),
            path,
            first_error: handled.failed.into_iter().next().map(|(_, e)| e),
            is_stopped: false,
        })
    }

    fn save_file(
        &self,
        writer: &RwLock<SnapshotWriter>,
        app_id: u32,
        row: Option<&str>,
        found: &Found,
    ) -> Result<()> {
        let name = &found.file.cloud_name;
        let known = found.version().and_then(|version| version.sha1.as_deref());
        let kept = known.and_then(|sha1| {
            let writer = writer.read().unwrap_or_else(PoisonError::into_inner);
            writer.kept(sha1)
        });
        let add = |side, data: &[u8], time| {
            let mut writer = writer.write().unwrap_or_else(PoisonError::into_inner);
            writer.add(name, side, data, time)
        };
        let content = match kept {
            Some(data) => Content {
                data,
                side: found.side(),
                time: found.version().and_then(|version| version.time),
                origin: Origin::Kept,
            },
            None => self.read(app_id, row, found)?,
        };
        add(content.side, &content.data, content.time)?;
        let mut both_sides = false;
        if let Some(path) = found.other_side() {
            let data = read_file(path)?;
            if data != content.data {
                let time = found.file.local.as_ref().and_then(|local| local.time);
                add(Side::Local, &data, time)?;
                both_sides = true;
            }
        }
        self.recorder.show_file(row, name, |file| {
            file.size = content.data.len() as u64;
            file.received = file.size;
            file.origin = Some(content.origin);
            file.both_sides = both_sides;
        });
        Ok(())
    }

    // 同时处理几个文件；用户让它停下以后，不再开始新的
    fn each(
        &self,
        step: &StepRecorder,
        row: Option<&str>,
        files: &[Found],
        work: impl Fn(&Found) -> Result<()> + Sync,
    ) -> Handled {
        let next = AtomicUsize::new(0);
        let failed = Mutex::new(Vec::new());
        let work_on_files = || {
            while !self.recorder.is_cancelled() {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(found) = files.get(index) else {
                    break;
                };
                if let Err(e) = self.handle(step, row, found, || work(found)) {
                    let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
                    failed.push((index, e));
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..files.len().min(DOWNLOADS_AT_ONCE) {
                scope.spawn(work_on_files);
            }
        });
        let mut failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
        failed.sort_by_key(|(index, _)| *index);
        if let Some((_, e)) = failed.first()
            && row.is_none()
        {
            step.fail(format!("{e:#}"));
        }
        Handled {
            failed,
            is_stopped: next.into_inner() < files.len(),
        }
    }

    // 处理一个文件，把经过记在它那一行
    fn handle(
        &self,
        step: &StepRecorder,
        row: Option<&str>,
        found: &Found,
        work: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let name = &found.file.cloud_name;
        self.recorder
            .show_file(row, name, |file| file.state = FileState::Running);
        let result = work();
        self.take_calls(step);
        self.recorder.show_file(row, name, |file| match &result {
            Ok(()) => file.state = FileState::Done,
            Err(e) => {
                file.state = FileState::Failed;
                file.error = Some(format!("{e:#}"));
            }
        });
        step.advance();
        result
    }

    pub(super) fn export(&self, names: &[String], folder: &Path) -> Result<OperationState> {
        let files = self.recorder.step(StepKind::Check, |step| {
            let files = self.find(self.app.id, names);
            self.take_calls(step);
            files
        })?;
        self.recorder.update(|operation| {
            operation.files = rows(&files);
            operation.output = Some(folder.to_path_buf());
        });
        self.recorder.step(StepKind::Save, |step| {
            note_offline(step, &files);
            step.progress(0, files.len());
            let handled = self.each(step, None, &files, |found| {
                let content = self.read(self.app.id, None, found)?;
                save_new(folder, &found.file.cloud_name, &content.data).map(|_| ())
            });
            if handled.is_stopped {
                return Ok(OperationState::Cancelled);
            }
            let saved = files.len() - handled.failed.len();
            step.progress(saved, files.len());
            Ok(outcome(saved, files.len()))
        })
    }

    pub(super) fn back_up_account(&self, apps: &[App], automatic: bool) -> Result<OperationState> {
        let named = |app: &App| OperationFile::pending(&app.id.to_string(), 0);
        self.recorder.update(|operation| {
            operation.files = apps.iter().map(named).collect();
            operation.output = Some(self.snapshots.root().to_path_buf());
        });
        // 先列出每个应用的文件，这样一开始就知道总共有多少
        let found = self.recorder.step(StepKind::Check, |step| {
            anyhow::ensure!(
                !apps.is_empty(),
                say!("没有需要备份的游戏", "There are no games to back up")
            );
            let mut found = Vec::new();
            for (index, app) in apps.iter().enumerate() {
                step.progress(index, apps.len());
                if self.recorder.is_cancelled() {
                    break;
                }
                let row = app.id.to_string();
                self.recorder
                    .show_file(None, &row, |app| app.state = FileState::Running);
                let files = self.look_for(app.id, &[]);
                self.take_calls(step);
                self.recorder.show_file(None, &row, |app| match &files {
                    Ok(files) => {
                        app.state = FileState::Pending;
                        app.size = files.iter().map(Found::size).sum();
                        app.parts = rows(files);
                    }
                    Err(e) => {
                        app.state = FileState::Failed;
                        app.error = Some(format!("{e:#}"));
                    }
                });
                match files {
                    Ok(files) => found.push((app, files)),
                    Err(e) => step.fail(format!("{}: {e:#}", app.name)),
                }
            }
            step.progress(found.len(), apps.len());
            Ok(found)
        })?;
        if self.recorder.is_cancelled() {
            return Ok(OperationState::Cancelled);
        }
        self.recorder.step(StepKind::Backup, |step| {
            step.progress(0, found.iter().map(|(_, files)| files.len()).sum());
            let mut complete = 0;
            for (app, mut files) in found {
                for file in &mut files {
                    file.newest = automatic;
                }
                let row = app.id.to_string();
                self.recorder
                    .show_file(None, &row, |app| app.state = FileState::Running);
                let error = match self.back_up_app(step, app, &row, &files, automatic) {
                    Ok(true) => None,
                    Ok(false) => return Ok(OperationState::Cancelled),
                    Err(e) => Some(e),
                };
                complete += usize::from(error.is_none());
                let error = error.map(|e| format!("{e:#}"));
                if let Some(error) = &error {
                    step.fail(format!("{}: {error}", app.name));
                }
                self.recorder.show_file(None, &row, |app| {
                    app.size = app.parts.iter().map(|part| part.size).sum();
                    app.state = match error {
                        None => FileState::Done,
                        Some(_) => FileState::Failed,
                    };
                    app.error = error;
                });
            }
            Ok(outcome(complete, apps.len()))
        })
    }

    // 中途停下时返回 false
    fn back_up_app(
        &self,
        step: &StepRecorder,
        app: &App,
        row: &str,
        files: &[Found],
        automatic: bool,
    ) -> Result<bool> {
        if files.is_empty() {
            return Ok(true);
        }
        let saved = self.save_snapshot(step, app, Some(row), files, automatic)?;
        let (total, count) = (files.len(), files.len() - saved.done);
        match saved.first_error {
            None => Ok(!saved.is_stopped),
            Some(first) => Err(first.context(say!(
                "{total} 个文件里有 {count} 个没有备份",
                "{count} of {total} files were not backed up"
            ))),
        }
    }

    fn find(&self, app_id: u32, names: &[String]) -> Result<Vec<Found>> {
        let files = self.look_for(app_id, names)?;
        some_files(&files)?;
        Ok(files)
    }

    fn look_for(&self, app_id: u32, names: &[String]) -> Result<Vec<Found>> {
        // 云端列不出来时还能处理本地的文件；拿不到内容的那些各自报错，不会悄悄漏掉
        let (live, offline) = match self.service().and_then(|service| service.files(app_id)) {
            Ok(files) => (Some(files), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        let has_content = |file: &GameFile| {
            let kept = |record: &game_files::SyncRecord| record.persist_state == 0;
            file.status != FileStatus::RecordOnly
                || (offline.is_some() && file.record.as_ref().is_some_and(kept))
        };
        Ok((self.files)(app_id, live.as_deref())?
            .into_iter()
            .filter(|file| has_content(file))
            .filter(|file| names.is_empty() || names.contains(&file.cloud_name))
            .map(|file| Found {
                remote: live
                    .iter()
                    .flatten()
                    .find(|remote| remote.filename == file.cloud_name)
                    .cloned(),
                offline: offline.clone(),
                newest: false,
                file,
            })
            .collect())
    }

    // 本地内容和云端一样时直接读本地，不用下载
    fn read(&self, app_id: u32, row: Option<&str>, found: &Found) -> Result<Content> {
        let time = found.version().and_then(|version| version.time);
        let is_here = matches!(
            found.file.status,
            FileStatus::Synced | FileStatus::LocalOnly
        );
        if (is_here || found.takes_local())
            && let Some(path) = &found.file.local_path
        {
            return Ok(Content {
                data: read_file(path)?,
                side: found.side(),
                time,
                origin: Origin::Local,
            });
        }
        let (Ok(service), Some(remote)) = (&self.service, &found.remote) else {
            let reason = found.offline.clone().unwrap_or_default();
            bail!(say!(
                "内容只在云端，现在下载不了：{reason}",
                "The content is only in the cloud and cannot be downloaded now: {reason}"
            ))
        };
        let downloaded = |data, time, origin| Content {
            data,
            side: Side::Cloud,
            time,
            origin,
        };
        let received = |bytes| {
            self.recorder
                .show_file(row, &remote.filename, |file| file.received = bytes);
        };
        let download = || service.download_with(app_id, remote, &received);
        // 几百个文件里总会有一两次连接中断
        let result = download().or_else(|e| match e.is::<WrongSha1>() || e.is::<Refused>() {
            true => Err(e),
            false => download(),
        });
        let wrong = match result {
            Ok(data) => return Ok(downloaded(data, time, Origin::Downloaded)),
            Err(e) => e.downcast::<WrongSha1>()?,
        };
        // 列出文件以后，别的电脑可能又传了新版本
        let now = service.files(app_id)?;
        let now = now.iter().find(|file| file.filename == remote.filename);
        match now {
            Some(now) if now.file_sha != remote.file_sha => {
                let data = service.download_with(app_id, now, &received)?;
                let time = i64::try_from(now.timestamp).ok();
                Ok(downloaded(data, time, Origin::Downloaded))
            }
            _ if wrong.is_complete => Ok(downloaded(wrong.data, time, Origin::Misrecorded)),
            _ => Err(wrong.into()),
        }
    }
}

struct Handled {
    /// 没做成的文件是第几个，和原因。
    failed: Vec<(usize, anyhow::Error)>,
    /// 用户让它停下了，后面的文件没有处理。
    is_stopped: bool,
}

#[derive(Default)]
struct Saved {
    /// 存下了几个文件。
    done: usize,
    path: Option<PathBuf>,
    first_error: Option<anyhow::Error>,
    /// 用户让它停下了，没有留下快照。
    is_stopped: bool,
}

// 没做完的快照不留，它的文件也都不算处理过
fn forget(operation: &mut Operation, row: Option<&str>) {
    let is_unfinished = |file: &&mut OperationFile| row.is_none_or(|row| file.cloud_name == row);
    for file in operation.files.iter_mut().filter(is_unfinished) {
        *file = OperationFile {
            parts: file
                .parts
                .iter()
                .map(|part| OperationFile::pending(&part.cloud_name, part.size))
                .collect(),
            ..OperationFile::pending(&file.cloud_name, file.size)
        };
    }
}

fn rows(files: &[Found]) -> Vec<OperationFile> {
    files
        .iter()
        .map(|found| OperationFile::pending(&found.file.cloud_name, found.size()))
        .collect()
}

fn some_files(files: &[Found]) -> Result<()> {
    anyhow::ensure!(
        !files.is_empty(),
        say!(
            "云端和本地都没有文件",
            "There are no files in the cloud or on this computer"
        )
    );
    Ok(())
}

// 没读到云端也能备份，但要让用户知道：更新的版本可能在云端
fn note_offline(step: &StepRecorder, files: &[Found]) {
    if let Some(reason) = files.iter().find_map(|found| found.offline.clone()) {
        step.update(|step| {
            if !step.facts.iter().any(|(name, _)| name == CLOUD_NOT_READ) {
                step.facts.push((CLOUD_NOT_READ.to_string(), reason));
            }
        });
    }
}

pub(super) fn outcome(done: usize, total: usize) -> OperationState {
    match done {
        _ if done == total => OperationState::Done,
        0 => OperationState::Failed,
        _ => OperationState::Partial,
    }
}
