//! 只读云端的操作：备份、备份整个账号、导出到文件夹。

use super::*;
use crate::cloud_service::RemoteFile;
use crate::game_files::{FileStatus, GameFile};
use crate::snapshot::{Side, SnapshotReason, save_new};
use anyhow::bail;

struct Found {
    file: GameFile,
    remote: Option<RemoteFile>,
}

impl Found {
    fn size(&self) -> u64 {
        self.version().map_or(0, |version| version.size)
    }

    fn version(&self) -> Option<&game_files::FileVersion> {
        self.file.cloud.as_ref().or(self.file.local.as_ref())
    }

    fn side(&self) -> Side {
        match self.file.status {
            FileStatus::LocalOnly => Side::Local,
            _ => Side::Cloud,
        }
    }
}

impl<S: SteamService> Runner<'_, S> {
    pub(super) fn back_up(&self, names: &[String]) -> Result<OperationState> {
        let files = self.recorder.step(StepKind::Check, |step| {
            let files = self.find(self.app.id, names);
            self.take_calls(step);
            files
        })?;
        self.list(&files);
        self.recorder.step(StepKind::Backup, |step| {
            let mut writer =
                self.snapshots
                    .create(self.app.id, &self.app.name, SnapshotReason::Manual)?;
            let state = self.each(step, &files, |found, data| {
                let time = found.version().and_then(|version| version.time);
                writer.add(&found.file.cloud_name, found.side(), data, time)
            })?;
            if !writer.is_empty() {
                let snapshot = writer.finish()?;
                self.recorder
                    .update(|operation| operation.output = Some(snapshot.path));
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
            self.each(step, &files, |found, data| {
                save_new(folder, &found.file.cloud_name, data).map(|_| ())
            })
        })
    }

    pub(super) fn back_up_account(&self, apps: &[App]) -> Result<OperationState> {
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
                let result = self.back_up_app(app);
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
    fn back_up_app(&self, app: &App) -> Result<u64> {
        let files = self.find(app.id, &[])?;
        let mut writer = self
            .snapshots
            .create(app.id, &app.name, SnapshotReason::Manual)?;
        let mut size = 0;
        let mut failed = Vec::new();
        for found in &files {
            let time = found.version().and_then(|version| version.time);
            let saved = self.read(found).and_then(|data| {
                size += data.len() as u64;
                writer.add(&found.file.cloud_name, found.side(), &data, time)
            });
            if let Err(e) = saved {
                failed.push(e);
            }
        }
        if !writer.is_empty() {
            writer.finish()?;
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
        let live = self
            .service
            .as_ref()
            .ok()
            .map(|service| service.files(app_id))
            .transpose()?;
        let files: Vec<Found> = (self.files)(app_id, live.as_deref())?
            .into_iter()
            .filter(|file| file.status != FileStatus::RecordOnly)
            .filter(|file| names.is_empty() || names.contains(&file.cloud_name))
            .map(|file| Found {
                remote: live
                    .iter()
                    .flatten()
                    .find(|remote| remote.filename == file.cloud_name)
                    .cloned(),
                file,
            })
            .collect();
        if files.is_empty() {
            bail!(say!(
                "云端和本地都没有文件",
                "There are no files in the cloud or on this computer"
            ));
        }
        Ok(files)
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
            let result = self.read(found).and_then(|data| save(found, &data));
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
    fn read(&self, found: &Found) -> Result<Vec<u8>> {
        if matches!(
            found.file.status,
            FileStatus::Synced | FileStatus::LocalOnly
        ) && let Some(path) = &found.file.local_path
        {
            return read_file(path);
        }
        match (&self.service, &found.remote) {
            (Ok(service), Some(remote)) => service.download(remote),
            _ => bail!(say!(
                "云端的内容和本地不同，需要 Steam 在调试模式下运行才能下载",
                "The cloud has different content; downloading it needs Steam running in debug mode"
            )),
        }
    }
}

pub(super) fn outcome(done: usize, total: usize) -> OperationState {
    match done {
        _ if done == total => OperationState::Done,
        0 => OperationState::Failed,
        _ => OperationState::Partial,
    }
}
