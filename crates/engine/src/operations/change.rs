//! 改动云端或本地的操作：核对、备份两侧、改本地、改云端、复查。

use super::collect::outcome;
use super::*;
use crate::cloud_service::{Batch, RemoteFile, hex};
use crate::game_files::file_sha1;
use crate::snapshot::{Side, SnapshotReason};
use anyhow::{Context, bail};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(not(test))]
use trash::delete as move_to_trash;

// 测试不往用户的回收站里放东西
#[cfg(test)]
use std::fs::remove_file as move_to_trash;

pub(super) fn steps(changes: &[Change]) -> Vec<StepKind> {
    let any = |test: fn(&Change) -> bool| changes.iter().any(test);
    let uploads = any(|change| matches!(change.cloud, Some(CloudChange::Upload(_))));
    let deletes = any(|change| {
        matches!(
            change.cloud,
            Some(CloudChange::Delete | CloudChange::Forget)
        )
    });
    let cloud = uploads || deletes;
    let writes = any(|change| {
        matches!(
            change.local,
            Some(LocalChange::Write(_) | LocalChange::WriteCloud)
        )
    });
    let trashes = any(|change| matches!(change.local, Some(LocalChange::Trash)));
    [
        (StepKind::Check, true),
        (StepKind::Backup, true),
        (StepKind::BeginBatch, cloud),
        (StepKind::WriteLocal, writes),
        (StepKind::TrashLocal, trashes),
        (StepKind::Upload, uploads),
        (StepKind::Delete, deletes),
        (StepKind::CompleteBatch, cloud),
        (StepKind::Verify, cloud),
    ]
    .into_iter()
    .filter_map(|(step, needed)| needed.then_some(step))
    .collect()
}

// 核对过的改动：已经是目标样子的一侧不再动
struct Checked<'a> {
    change: &'a Change,
    remote: Option<RemoteFile>,
    /// 本地文件的位置；不动本地时为 `None`。
    local_path: Option<PathBuf>,
    /// 这台电脑上现有的文件。只改云端时也要备份它：Steam 下次同步可能会删掉或盖掉它
    on_disk: Option<PathBuf>,
    cloud: Option<&'a CloudChange>,
    local: Option<&'a LocalChange>,
}

impl Checked<'_> {
    fn name(&self) -> &str {
        &self.change.cloud_name
    }
}

impl<S: SteamService> Runner<'_, S> {
    pub(super) fn change(&self, changes: &[Change]) -> Result<OperationState> {
        self.recorder.set_files(
            changes
                .iter()
                .map(|change| OperationFile::pending(&change.cloud_name, 0))
                .collect(),
        );
        let files = self.recorder.step(StepKind::Check, |step| {
            let files = self.check(changes);
            self.take_calls(step);
            files
        })?;
        for file in &files {
            let size = file
                .remote
                .as_ref()
                .map(|remote| u64::from(remote.file_size));
            let size = size.or(file.change.local_seen.as_ref().map(|seen| seen.size));
            let uploaded = sources(file.change)
                .next()
                .and_then(|source| LocalSeen::at(&source.path))
                .map(|seen| seen.size);
            let size = uploaded.or(size);
            self.recorder.show_file(None, file.name(), |file| {
                file.size = size.unwrap_or_default();
            });
        }
        self.recorder
            .step(StepKind::Backup, |step| self.back_up_before(step, &files))?;
        if self.recorder.is_cancelled() {
            return Ok(OperationState::Cancelled);
        }

        // 这批改动一结束，Steam 马上开始同步。那时本地要已经是新的样子，否则 Steam 会报告冲突，或者把删掉的文件又传上去
        let batch = self.begin_batch(&files)?;
        let ready = self.change_local(&files)?;
        if let Some(batch) = batch {
            self.change_cloud(&files, &ready, &batch)?;
        }

        let mut done = 0;
        self.recorder.update(|operation| {
            done = operation
                .files
                .iter()
                .filter(|file| file.state == FileState::Done)
                .count();
        });
        Ok(match outcome(done, files.len()) {
            OperationState::Done => {
                // 全部做完才清理：要恢复的可能正是最旧的那个自动备份
                self.snapshots.prune(self.app.id);
                OperationState::Done
            }
            _ if self.recorder.is_cancelled() => OperationState::Cancelled,
            state => state,
        })
    }

    // 两侧都和用户确认时一样才继续
    fn check<'c>(&self, changes: &'c [Change]) -> Result<Vec<Checked<'c>>> {
        if changes.is_empty() {
            bail!(say!("没有选择文件", "No files were selected"));
        }
        // 删本地文件也要看云端：云端还有它时，Steam 下次同步会把那一份也删掉
        let uses_cloud = |change: &Change| {
            change.cloud.is_some()
                || matches!(
                    change.local,
                    Some(LocalChange::WriteCloud | LocalChange::Trash)
                )
        };
        let needs_cloud = changes.iter().any(uses_cloud);
        let mut live: HashMap<String, RemoteFile> = HashMap::new();
        if needs_cloud {
            for file in self.service()?.files(self.app.id)? {
                live.insert(file.filename.clone(), file);
            }
        }
        let mut places = HashSet::new();
        let mut files = Vec::new();
        for change in changes {
            let name = &change.cloud_name;
            let remote = live.remove(name);
            let sha = remote.as_ref().map(|file| file.file_sha.to_lowercase());
            // 重试时，上次可能已经改好了一侧
            let already = match &change.cloud {
                Some(CloudChange::Upload(source)) => sha.as_ref() == Some(&source.sha1),
                Some(CloudChange::Delete | CloudChange::Forget) => sha.is_none(),
                None => false,
            };
            if uses_cloud(change) && !already && sha != change.cloud_seen {
                bail!(say!(
                    "云端文件在确认之后变了: {name}",
                    "The file in the cloud changed after you confirmed: {name}"
                ));
            }
            if let Some(source) = sources(change).next() {
                source.check()?;
            }

            // 备份可能来自别处。只传到云端也要确认：Steam 会把云端的文件写到本地
            let from_backup = self.kind == OperationKind::Restore
                || matches!(change.local, Some(LocalChange::Write(_)));
            if from_backup && !(self.is_save)(self.app.id, name) {
                bail!(say!(
                    "这不是这个游戏的存档位置，没有恢复: {name}",
                    "This is not a save location of the game, so nothing was restored: {name}"
                ));
            }
            let local_path = match change.local {
                None => None,
                Some(_) => Some(self.local_place(change, &mut places)?),
            };
            let local_sha = local_path.as_deref().and_then(|path| file_sha1(path).ok());
            files.push(Checked {
                change,
                on_disk: (self.place)(self.app.id, name).filter(|path| path.is_file()),
                cloud: change.cloud.as_ref().filter(|wanted| match wanted {
                    CloudChange::Upload(source) => sha.as_ref() != Some(&source.sha1),
                    CloudChange::Delete | CloudChange::Forget => sha.is_some(),
                }),
                local: change.local.as_ref().filter(|wanted| match wanted {
                    LocalChange::Write(source) => local_sha.as_ref() != Some(&source.sha1),
                    LocalChange::WriteCloud => local_sha != sha,
                    LocalChange::Trash => local_path.as_deref().is_some_and(Path::exists),
                }),
                remote,
                local_path,
            });
        }
        Ok(files)
    }

    fn local_place(&self, change: &Change, places: &mut HashSet<String>) -> Result<PathBuf> {
        let name = &change.cloud_name;
        let path = (self.place)(self.app.id, name).with_context(|| {
            say!(
                "这台电脑上没有对应的位置: {name}",
                "This computer has no place for the file: {name}"
            )
        })?;
        unchanged(&path, change)?;
        // 云端区分大小写，这台电脑的磁盘可能不区分
        if !places.insert(path.to_string_lossy().to_lowercase()) {
            bail!(say!(
                "两个云文件对应同一个本地位置: {name}",
                "Two cloud files belong to the same place on this computer: {name}"
            ));
        }
        Ok(path)
    }

    // 会被改掉的内容先存进一个快照，有一个存不下来就停止
    fn back_up_before(&self, step: &StepRecorder, files: &[Checked]) -> Result<()> {
        let mut writer = self
            .snapshots
            .create(self.app.id, &self.app.name, reason(files))?;
        for (index, file) in files.iter().enumerate() {
            step.progress(index, files.len());
            if self.recorder.is_cancelled() {
                return Ok(());
            }
            let name = file.name();
            let failed = || say!("没能备份 {name}", "Could not back up {name}");
            let mut saved = None;
            if let (Some(_), Some(remote)) = (file.cloud, &file.remote) {
                let time = i64::try_from(remote.timestamp).ok();
                let data = self.service()?.download(self.app.id, remote);
                self.take_calls(step);
                writer
                    .add(name, Side::Cloud, &data.with_context(failed)?, time)
                    .with_context(failed)?;
                saved = Some(remote.file_sha.to_lowercase());
            }
            if (file.cloud.is_some() || file.local.is_some())
                && let Some(path) = &file.on_disk
            {
                let data = read_file(path).with_context(failed)?;
                let sha1 = Some(hex(&Sha1::digest(&data)));
                // 上传的就是这份内容时，它不会丢
                let uploaded = sources(file.change)
                    .map(|source| source.sha1.clone())
                    .next();
                if saved != sha1 && uploaded != sha1 {
                    let time = LocalSeen::at(path).and_then(|seen| seen.time);
                    writer
                        .add(name, Side::Local, &data, time)
                        .with_context(failed)?;
                }
            }
        }
        step.progress(files.len(), files.len());
        if !writer.is_empty() {
            let snapshot = writer.finish()?;
            self.recorder
                .update(|operation| operation.output = Some(snapshot.path));
        }
        Ok(())
    }

    // 向 Steam 登记要改的云端文件；不用改云端时为 `None`
    fn begin_batch(&self, files: &[Checked]) -> Result<Option<Batch>> {
        let changed: Vec<&Checked> = files.iter().filter(|file| file.cloud.is_some()).collect();
        if changed.is_empty() {
            return Ok(None);
        }
        let service = self.service()?;
        let app_id = self.app.id;
        let names = |uploads: bool| {
            changed
                .iter()
                .filter(|file| matches!(file.cloud, Some(CloudChange::Upload(_))) == uploads)
                .map(|file| file.name().to_string())
                .collect::<Vec<_>>()
        };
        self.recorder.step(StepKind::BeginBatch, |step| {
            // 备份要花时间，期间别的电脑可能传了新版本，它不在备份里
            let now = service.files(app_id);
            self.take_calls(step);
            let now: HashMap<String, String> = now?
                .into_iter()
                .map(|file| (file.filename, file.file_sha.to_lowercase()))
                .collect();
            for file in &changed {
                let backed_up = file.remote.as_ref().map(|remote| remote.file_sha.to_lowercase());
                let name = file.name();
                ensure!(
                    now.get(name) == backed_up.as_ref(),
                    say!(
                        "备份期间云端文件变了，没有改动: {name}",
                        "The file in the cloud changed during the backup, so nothing was changed: {name}"
                    )
                );
            }
            let batch = service.begin_batch(app_id, names(true), names(false));
            self.take_calls(step);
            let batch = batch?;
            step.fact("batch_id", batch.id);
            step.fact("change_number", batch.change_number);
            Ok(Some(batch))
        })
    }

    // 改云端；`ready` 之外的文件本地没有改成，云端也不动
    fn change_cloud(&self, files: &[Checked], ready: &HashSet<&str>, batch: &Batch) -> Result<()> {
        let service = self.service()?;
        let app_id = self.app.id;
        let changed: Vec<&Checked> = files.iter().filter(|file| file.cloud.is_some()).collect();
        let mut errors: HashMap<&str, String> = HashMap::new();
        let mut tried: HashSet<&str> = HashSet::new();
        for (kind, uploads) in [(StepKind::Upload, true), (StepKind::Delete, false)] {
            let turn: Vec<&&Checked> = changed
                .iter()
                .filter(|file| matches!(file.cloud, Some(CloudChange::Upload(_))) == uploads)
                .filter(|file| ready.contains(file.name()))
                .collect();
            if turn.is_empty() {
                continue;
            }
            self.recorder.step(kind, |step| {
                for (index, file) in turn.iter().enumerate() {
                    step.progress(index, turn.len());
                    if self.recorder.is_cancelled() {
                        return Ok(());
                    }
                    let name = file.name();
                    tried.insert(name);
                    let result = match file.cloud {
                        Some(CloudChange::Upload(source)) => source.read().and_then(|data| {
                            let time = source.time_or_now();
                            let show = |bytes| {
                                self.recorder.show_file(None, name, |file| {
                                    file.received = bytes;
                                    file.state = FileState::Running;
                                });
                            };
                            show(0);
                            service.upload(app_id, name, &data, time, batch.id, &show)
                        }),
                        Some(CloudChange::Forget) => {
                            service.delete_file(app_id, name, false, batch.id)
                        }
                        _ => service.delete_file(app_id, name, true, batch.id),
                    };
                    self.take_calls(step);
                    if let Err(e) = result {
                        let error = format!("{e:#}");
                        step.fail(error.clone());
                        errors.insert(name, error);
                    }
                }
                step.progress(turn.len(), turn.len());
                Ok(())
            })?;
        }

        // 不管前面有没有失败，批次都要结束；这一步失败也还要核对结果
        let complete = errors.is_empty() && tried.len() == changed.len();
        let _ = self.recorder.step(StepKind::CompleteBatch, |step| {
            let result = service.complete_batch(app_id, batch.id, complete);
            self.take_calls(step);
            result
        });

        // 以云端的实际内容为准：没等到回应的请求可能已经生效，答应了的也可能没做
        let live: HashMap<String, String> = self.recorder.step(StepKind::Verify, |step| {
            let files = service.files(app_id);
            self.take_calls(step);
            let files = files.with_context(|| {
                say!(
                    "请求已发出，但没能确认结果",
                    "The requests were sent, but the result could not be confirmed"
                )
            })?;
            step.fact("files_left", files.len());
            Ok(files
                .into_iter()
                .map(|file| (file.filename, file.file_sha.to_lowercase()))
                .collect())
        })?;
        for file in changed.iter().filter(|file| tried.contains(file.name())) {
            let name = file.name();
            let now = live.get(name);
            let succeeded = match file.cloud {
                Some(CloudChange::Upload(source)) => now == Some(&source.sha1),
                _ => now.is_none(),
            };
            if succeeded {
                self.recorder.set_file(name, FileState::Done, None);
                continue;
            }
            let mut error = errors.remove(name).unwrap_or_else(|| {
                say!(
                    "Steam 接受了请求，但云端没有变化",
                    "Steam accepted the request, but the cloud did not change"
                )
            });
            if file.local.is_some() {
                error = say!(
                    "{error}。这台电脑上的文件已经改好",
                    "{error}. The file on this computer has been changed"
                );
            }
            self.recorder.set_file(name, FileState::Failed, Some(error));
        }
        Ok(())
    }

    // 改本地；返回可以接着改云端的文件
    fn change_local<'c>(&self, files: &'c [Checked]) -> Result<HashSet<&'c str>> {
        let mut ready = HashSet::new();
        for file in files.iter().filter(|file| file.local.is_none()) {
            ready.insert(file.name());
            if file.cloud.is_none() {
                self.recorder.set_file(file.name(), FileState::Done, None);
            }
        }
        for (kind, trashes) in [(StepKind::WriteLocal, false), (StepKind::TrashLocal, true)] {
            let turn: Vec<&Checked> = files
                .iter()
                .filter(|file| {
                    file.local
                        .is_some_and(|local| (*local == LocalChange::Trash) == trashes)
                })
                .collect();
            if turn.is_empty() {
                continue;
            }
            self.recorder.step(kind, |step| {
                for (index, file) in turn.iter().enumerate() {
                    step.progress(index, turn.len());
                    if self.recorder.is_cancelled() {
                        return Ok(());
                    }
                    let result = self.change_local_file(file);
                    self.take_calls(step);
                    match result {
                        Ok(()) => {
                            ready.insert(file.name());
                            if file.cloud.is_none() {
                                self.recorder.set_file(file.name(), FileState::Done, None);
                            }
                        }
                        Err(e) => {
                            let error = format!("{e:#}");
                            step.fail(error.clone());
                            self.recorder
                                .set_file(file.name(), FileState::Failed, Some(error));
                        }
                    }
                }
                step.progress(turn.len(), turn.len());
                Ok(())
            })?;
        }
        Ok(ready)
    }

    fn change_local_file(&self, file: &Checked) -> Result<()> {
        let (Some(path), Some(change)) = (&file.local_path, file.local) else {
            return Ok(());
        };
        // 备份期间链接可能被换掉，动手前再看一次
        ensure!(
            (self.place)(self.app.id, file.name()).as_ref() == Some(path),
            say!(
                "文件的位置在操作期间变了，没有改动",
                "The file's location changed meanwhile, so it was left alone"
            )
        );
        match change {
            LocalChange::Write(source) => {
                let data = source.read()?;
                unchanged(path, file.change)?;
                replace(path, &data, source.time_or_now())
            }
            LocalChange::WriteCloud => {
                let remote = file
                    .remote
                    .as_ref()
                    .with_context(|| say!("云端没有这个文件", "The file is not in the cloud"))?;
                let data = self.service()?.download(self.app.id, remote)?;
                unchanged(path, file.change)?;
                replace(path, &data, remote.timestamp)
            }
            LocalChange::Trash => {
                // 备份期间文件可能已经被删掉
                if !path.exists() {
                    return Ok(());
                }
                unchanged(path, file.change)?;
                move_to_trash(path).with_context(|| {
                    say!(
                        "无法移到回收站",
                        "Could not move the file to the recycle bin"
                    )
                })
            }
        }
    }
}

fn unchanged(path: &Path, change: &Change) -> Result<()> {
    let name = &change.cloud_name;
    let already = match &change.local {
        Some(LocalChange::Write(source)) => file_sha1(path).is_ok_and(|sha1| sha1 == source.sha1),
        Some(LocalChange::Trash) => !path.exists(),
        _ => false,
    };
    ensure!(
        already || LocalSeen::at(path) == change.local_seen,
        say!(
            "本地文件在确认之后变了: {name}",
            "The file on this computer changed after you confirmed: {name}"
        )
    );
    Ok(())
}

fn sources(change: &Change) -> impl Iterator<Item = &Source> {
    let cloud = match &change.cloud {
        Some(CloudChange::Upload(source)) => Some(source),
        _ => None,
    };
    let local = match &change.local {
        Some(LocalChange::Write(source)) => Some(source),
        _ => None,
    };
    cloud.into_iter().chain(local)
}

fn reason(files: &[Checked]) -> SnapshotReason {
    let any = |test: fn(&Change) -> bool| files.iter().any(|file| test(file.change));
    if any(|change| matches!(change.local, Some(LocalChange::Write(_)))) {
        SnapshotReason::BeforeRestore
    } else if any(|change| matches!(change.cloud, Some(CloudChange::Upload(_)))) {
        SnapshotReason::BeforeUpload
    } else if any(|change| matches!(change.local, Some(LocalChange::WriteCloud))) {
        SnapshotReason::BeforeDownload
    } else {
        SnapshotReason::BeforeDelete
    }
}

impl Source {
    /// 磁盘上一个文件现在的内容。
    pub fn of(path: PathBuf, time: Option<i64>) -> Result<Self> {
        let shown = path.display();
        let sha1 =
            file_sha1(&path).with_context(|| say!("无法读取 {shown}", "Cannot read {shown}"))?;
        Ok(Self { path, sha1, time })
    }

    fn check(&self) -> Result<()> {
        self.read().map(|_| ())
    }

    fn read(&self) -> Result<Vec<u8>> {
        let data = read_file(&self.path)?;
        let shown = self.path.display();
        ensure!(
            hex(&Sha1::digest(&data)) == self.sha1,
            say!(
                "文件的内容变了，没有使用: {shown}",
                "The file's content changed, so it was not used: {shown}"
            )
        );
        Ok(data)
    }

    fn time_or_now(&self) -> u64 {
        self.time
            .and_then(|time| u64::try_from(time).ok())
            .unwrap_or_else(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            })
    }
}

impl LocalSeen {
    /// 磁盘上现在的文件。
    pub fn at(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        Some(Self {
            size: metadata.len(),
            time: modified(&metadata),
        })
    }
}

// Unix 秒
fn modified(metadata: &std::fs::Metadata) -> Option<i64> {
    let age = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(age.as_secs()).ok()
}

// 先写临时文件再换上去，中途失败时原文件还在
fn replace(path: &Path, data: &[u8], time: u64) -> Result<()> {
    let shown = path.display();
    let failed = || say!("无法写入 {shown}", "Cannot write {shown}");
    let folder = path.parent().with_context(failed)?;
    std::fs::create_dir_all(folder).with_context(failed)?;
    let mut name = path.file_name().with_context(failed)?.to_os_string();
    name.push(format!(".{}.tmp", uuid::Uuid::new_v4().simple()));
    let temporary = folder.join(name);
    let written = std::fs::File::create_new(&temporary).and_then(|mut file| {
        file.write_all(data)?;
        file.set_modified(UNIX_EPOCH + Duration::from_secs(time))?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written.with_context(failed)
}
