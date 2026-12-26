//! 只读云端的操作：备份、备份整个账号、导出到文件夹。

use super::*;
use crate::cloud_service::RemoteFile;
use crate::game_files::{FileStatus, GameFile};
use crate::snapshot::{Side, Snapshot, SnapshotReason, save_new};
use anyhow::bail;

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
        self.list(&files);
        self.recorder.step(StepKind::Backup, |step| {
            note_offline(step, &files);
            let reason = if automatic {
                SnapshotReason::Automatic
            } else {
                SnapshotReason::Manual
            };
            let latest = self.snapshots.list(self.app.id).into_iter().next();
            let mut writer = self.snapshots.create(self.app.id, &self.app.name, reason)?;
            let state = self.each(step, &files, |found, data| {
                let time = found.version().and_then(|version| version.time);
                writer.add(&found.file.cloud_name, found.side(), data, time)
            })?;
            let output = match latest {
                Some(latest) if automatic && writer.holds_the_same_as(&latest) => Some(latest),
                _ if writer.is_empty() => None,
                _ => Some(writer.finish()?),
            };
            self.recorder
                .update(|operation| operation.output = output.map(|snapshot| snapshot.path));
            if automatic {
                self.snapshots.prune(self.app.id);
            }
            Ok(state)
        })
    }

    pub(super) fn export(&self, names: &[String], folder: &Path) -> Result<OperationState> {
        let files = self.recorder.step(StepKind::Check, |step| {
            let files = self.find(self.app.id, names);
            self.take_calls(step);
            files
        })?;
        self.list(&files);
        self.recorder
            .update(|operation| operation.output = Some(folder.to_path_buf()));
        self.recorder.step(StepKind::Save, |step| {
            note_offline(step, &files);
            self.each(step, &files, |found, data| {
                save_new(folder, &found.file.cloud_name, data).map(|_| ())
            })
        })
    }

    pub(super) fn back_up_account(&self, apps: &[App], automatic: bool) -> Result<OperationState> {
        self.recorder.set_files(
            apps.iter()
                .map(|app| OperationFile {
                    cloud_name: app.id.to_string(),
                    size: 0,
                    state: FileState::Pending,
                    error: None,
                })
                .collect(),
        );
        self.recorder.step(StepKind::Check, |_| {
            anyhow::ensure!(
                !apps.is_empty(),
                say!("没有需要备份的游戏", "There are no games to back up")
            );
            Ok(())
        })?;
        self.recorder
            .update(|operation| operation.output = Some(self.snapshots.root().to_path_buf()));
        self.recorder.step(StepKind::Backup, |step| {
            let mut complete = 0;
            for (index, app) in apps.iter().enumerate() {
                step.progress(index, apps.len());
                if self.recorder.is_cancelled() {
                    return Ok(OperationState::Cancelled);
                }
                let result = self.back_up_app(step, app, automatic);
                self.take_calls(step);
                let name = app.id.to_string();
                match result {
                    Ok(size) => {
                        complete += 1;
                        self.recorder.set_size(&name, size);
                        self.recorder.set_file(&name, FileState::Done, None);
                    }
                    Err(e) => {
                        let error = format!("{e:#}");
                        step.fail(format!("{}: {error}", app.name));
                        self.recorder
                            .set_file(&name, FileState::Failed, Some(error));
                    }
                }
            }
            step.progress(complete, apps.len());
            Ok(outcome(complete, apps.len()))
        })
    }

    // 备份一个应用的全部文件，返回总大小；有文件没读到时，读到的仍然留下
    fn back_up_app(&self, step: &StepRecorder, app: &App, automatic: bool) -> Result<u64> {
        let mut files = self.look_for(app.id, &[])?;
        if automatic && files.is_empty() {
            return Ok(0);
        }
        some_files(&files)?;
        for file in &mut files {
            file.newest = automatic;
        }
        note_offline(step, &files);
        let latest = self.snapshots.list(app.id).into_iter().next();
        if let Some(latest) = &latest
            && automatic
            && is_the_same_as(&files, latest)
        {
            return Ok(files.iter().map(Found::size).sum());
        }
        let reason = if automatic {
            SnapshotReason::Automatic
        } else {
            SnapshotReason::Manual
        };
        let mut writer = self.snapshots.create(app.id, &app.name, reason)?;
        let mut size = 0;
        let mut failed = Vec::new();
        for found in &files {
            let time = found.version().and_then(|version| version.time);
            let saved = self.read(app.id, found).and_then(|data| {
                size += data.len() as u64;
                writer.add(&found.file.cloud_name, found.side(), &data, time)
            });
            if let Err(e) = saved {
                failed.push(e);
            }
        }
        let unchanged = automatic && latest.is_some_and(|latest| writer.holds_the_same_as(&latest));
        if !writer.is_empty() && !unchanged {
            writer.finish()?;
        }
        if automatic {
            self.snapshots.prune(app.id);
        }
        let (count, total) = (failed.len(), files.len());
        match failed.into_iter().next() {
            None => Ok(size),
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

    fn list(&self, files: &[Found]) {
        self.recorder.set_files(
            files
                .iter()
                .map(|found| OperationFile {
                    cloud_name: found.file.cloud_name.clone(),
                    size: found.size(),
                    state: FileState::Pending,
                    error: None,
                })
                .collect(),
        );
    }

    // 逐个读出内容交给 `save`
    fn each(
        &self,
        step: &StepRecorder,
        files: &[Found],
        mut save: impl FnMut(&Found, &[u8]) -> Result<()>,
    ) -> Result<OperationState> {
        let mut saved = 0;
        for (index, found) in files.iter().enumerate() {
            step.progress(index, files.len());
            if self.recorder.is_cancelled() {
                return Ok(OperationState::Cancelled);
            }
            let result = self
                .read(self.app.id, found)
                .and_then(|data| save(found, &data));
            self.take_calls(step);
            let name = &found.file.cloud_name;
            match result {
                Ok(()) => {
                    saved += 1;
                    self.recorder.set_file(name, FileState::Done, None);
                }
                Err(e) => {
                    let error = format!("{e:#}");
                    step.fail(error.clone());
                    self.recorder.set_file(name, FileState::Failed, Some(error));
                }
            }
        }
        step.progress(saved, files.len());
        Ok(outcome(saved, files.len()))
    }

    // 本地内容和云端一样时直接读本地，不用下载
    fn read(&self, app_id: u32, found: &Found) -> Result<Vec<u8>> {
        let is_here = matches!(
            found.file.status,
            FileStatus::Synced | FileStatus::LocalOnly
        );
        if (is_here || found.takes_local())
            && let Some(path) = &found.file.local_path
        {
            return read_file(path);
        }
        match (&self.service, &found.remote) {
            (Ok(service), Some(remote)) => service.download(app_id, remote),
            _ => {
                let reason = found.offline.clone().unwrap_or_default();
                bail!(say!(
                    "内容只在云端，现在下载不了：{reason}",
                    "The content is only in the cloud and cannot be downloaded now: {reason}"
                ))
            }
        }
    }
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

// 不用读内容，按清单里的 SHA-1 就能看出和一个快照一样；有的文件没有 SHA-1 时看不出来
fn is_the_same_as(files: &[Found], snapshot: &Snapshot) -> bool {
    let kept = &snapshot.manifest.files;
    files.len() == kept.len()
        && files.iter().all(|found| {
            let sha1 = found.version().and_then(|version| version.sha1.as_ref());
            sha1.is_some_and(|sha1| {
                kept.iter()
                    .any(|file| file.cloud_name == found.file.cloud_name && file.sha1 == *sha1)
            })
        })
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
