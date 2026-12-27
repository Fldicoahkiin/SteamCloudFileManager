use super::*;
use crate::cloud_service::tests::{FakeSteam, content, sha1};
use crate::cloud_service::{
    BeginBatchRequest, BeginUploadRequest, CommitUploadRequest, CompleteBatchRequest,
    DeleteRequest, RESULT_FAIL, RemoteFile,
};
use crate::game_files::{FileStatus, FileVersion, GameFile, SyncRecord};
use crate::snapshot::{Side, SnapshotReason};

// 一台装着 Steam 的电脑：云端是 `steam`，本地文件在 `saves/` 里
struct Computer {
    folder: tempfile::TempDir,
    steam: CloudService<FakeSteam>,
    operations: Operations,
    cancelled: bool,
    offline: bool,
    /// 本地的比云端新，Steam 还没上传。
    just_played: Vec<&'static str>,
}

impl Computer {
    fn new(steam: FakeSteam) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("saves")).unwrap();
        Self {
            operations: Operations::open(folder.path().join("operations")),
            steam: CloudService::over(steam),
            folder,
            cancelled: false,
            offline: false,
            just_played: Vec::new(),
        }
    }

    fn save(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.local(name);
        std::fs::write(&path, data).unwrap();
        path
    }

    fn local(&self, name: &str) -> PathBuf {
        self.folder.path().join("saves").join(name)
    }

    fn snapshots(&self) -> Snapshots {
        Snapshots::new(self.folder.path().join("backups"))
    }

    fn cloud(&self, name: &str) -> Option<Vec<u8>> {
        self.steam.steam().files.lock().unwrap().get(name).cloned()
    }

    // 没有 `live` 时是 Steam 的记录：本地有的已同步，其余只有记录
    fn files(&self, live: Option<&[RemoteFile]>) -> Vec<GameFile> {
        let Some(live) = live else {
            let names = self.steam.steam().files.lock().unwrap();
            return names.keys().map(|name| self.recorded(name)).collect();
        };
        live.iter()
            .map(|remote| (remote, self.just_played.contains(&remote.filename.as_str())))
            .map(|(remote, is_played)| GameFile {
                cloud_name: remote.filename.clone(),
                root: 0,
                name: remote.filename.clone(),
                cloud: Some(FileVersion {
                    size: Some(u64::from(remote.file_size)),
                    time: Some(5),
                    sha1: Some(remote.file_sha.clone()),
                }),
                local: is_played.then_some(FileVersion {
                    size: Some(0),
                    time: Some(9),
                    sha1: None,
                }),
                local_path: Some(self.local(&remote.filename)),
                record: None,
                status: if is_played {
                    FileStatus::LocalNewer
                } else {
                    FileStatus::CloudOnly
                },
            })
            .collect()
    }

    fn recorded(&self, name: &str) -> GameFile {
        let path = self.local(name);
        let local = LocalSeen::at(&path).map(|seen| FileVersion {
            size: Some(seen.size),
            time: seen.time,
            sha1: None,
        });
        GameFile {
            cloud_name: name.to_string(),
            root: 0,
            name: name.to_string(),
            cloud: local.clone(),
            status: if local.is_some() {
                FileStatus::Synced
            } else {
                FileStatus::RecordOnly
            },
            local,
            local_path: Some(path),
            record: Some(SyncRecord {
                sync_state: 2,
                persist_state: 0,
            }),
        }
    }

    fn perform(&self, kind: OperationKind, task: Task) -> Operation {
        let app = App {
            id: 7,
            name: "Steam".to_string(),
        };
        self.operations.shared.lock().operations.insert(
            0,
            Operation {
                id: 1,
                kind,
                app_id: app.id,
                app_name: app.name.clone(),
                state: OperationState::Running,
                finished_at: None,
                steps: steps(&task).into_iter().map(Step::pending).collect(),
                files: Vec::new(),
                output: None,
                task: task.clone(),
            },
        );
        let recorder = Recorder {
            shared: self.operations.shared.clone(),
            id: 1,
            cancelled: Arc::new(AtomicBool::new(self.cancelled)),
            saved_at: Mutex::new(None),
        };
        let state = Runner {
            recorder: &recorder,
            service: if self.offline {
                Err("offline".to_string())
            } else {
                Ok(&self.steam)
            },
            place: &|_, name| Some(self.local(name)),
            is_save: &|_, name| !name.starts_with("%MacHome%"),
            files: &|_, live| Ok(self.files(live)),
            snapshots: &self.snapshots(),
            app: &app,
            kind,
        }
        .perform(&task)
        .unwrap_or(OperationState::Failed);
        recorder.finish(state);
        self.operations.shared.lock().operations.remove(0)
    }

    fn change(&self, changes: Vec<Change>) -> Operation {
        self.perform(OperationKind::CloudDelete, Task::Change { changes })
    }

    fn restore_from_backup(&self, changes: Vec<Change>) -> Operation {
        self.perform(OperationKind::Restore, Task::Change { changes })
    }

    // 云端和本地都是现在的样子，还没有要求改动
    fn seen(&self, name: &str) -> Change {
        Change {
            cloud_name: name.to_string(),
            cloud_seen: self.cloud(name).map(|data| sha1(&data)),
            local_seen: LocalSeen::at(&self.local(name)),
            cloud: None,
            local: None,
        }
    }

    // 云端变的那一刻，本地文件的内容
    fn local_when_the_cloud_changes(&self, name: &str) -> Arc<Mutex<Option<Vec<u8>>>> {
        let seen = Arc::new(Mutex::new(Some(b"never looked".to_vec())));
        let (path, found) = (self.local(name), seen.clone());
        *self.steam.steam().on_change.lock().unwrap() = Some(Box::new(move || {
            *found.lock().unwrap() = std::fs::read(&path).ok();
        }));
        seen
    }

    fn delete(&self, name: &str) -> Change {
        Change {
            cloud: Some(CloudChange::Delete),
            ..self.seen(name)
        }
    }

    fn trash(&self, name: &str) -> Change {
        Change {
            local: Some(LocalChange::Trash),
            ..self.seen(name)
        }
    }

    // 用 `data` 替换两侧
    fn restore(&self, name: &str, data: &[u8]) -> Change {
        let path = self.folder.path().join(format!("source of {name}"));
        std::fs::write(&path, data).unwrap();
        let source = Source::of(path, None).unwrap();
        Change {
            cloud: Some(CloudChange::Upload(source.clone())),
            local: Some(LocalChange::Write(source)),
            ..self.seen(name)
        }
    }
}

impl Operation {
    fn state_of(&self, name: &str) -> FileState {
        let file = self.files.iter().find(|file| file.cloud_name == name);
        file.unwrap().state
    }

    fn step(&self, kind: StepKind) -> &Step {
        self.steps.iter().find(|step| step.kind == kind).unwrap()
    }
}

#[test]
fn only_the_confirmed_files_are_deleted_after_a_backup() {
    let computer = Computer::new(FakeSteam::with(&["a", "b", "c"]));

    let operation = computer.change(vec![computer.delete("b")]);

    assert_eq!(operation.state, OperationState::Done);
    let steam = computer.steam.steam();
    let batches: Vec<BeginBatchRequest> = steam.requests("Cloud.BeginAppUploadBatch#1");
    assert_eq!(batches[0].files_to_delete, ["b"]);
    let deletes: Vec<DeleteRequest> = steam.requests("Cloud.ClientDeleteFile#1");
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].upload_batch_id, 42);
    let snapshot = &computer.snapshots().list(7)[0];
    assert_eq!(snapshot.manifest.files[0].cloud_name, "b");
}

#[test]
fn a_file_that_is_only_here_is_deleted_after_a_backup() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let path = computer.save("old", b"progress");

    let operation = computer.perform(
        OperationKind::LocalDelete,
        Task::Change {
            changes: vec![computer.trash("old")],
        },
    );

    assert_eq!(operation.state, OperationState::Done);
    assert!(!path.exists());
    let snapshot = &computer.snapshots().list(7)[0];
    assert_eq!(snapshot.manifest.files[0].cloud_name, "old");
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}

#[test]
fn a_local_file_is_kept_when_the_cloud_turns_out_to_have_it() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let path = computer.save("a", b"progress");
    let change = Change {
        cloud_seen: None,
        ..computer.trash("a")
    };

    let operation = computer.change(vec![change]);

    assert_eq!(operation.state, OperationState::Failed);
    assert!(path.exists());
}

#[test]
fn an_upload_shows_how_much_was_sent() {
    let computer = Computer::new(FakeSteam::with(&["a"]));

    let operation = computer.change(vec![computer.restore("a", b"restored")]);

    assert_eq!(
        (operation.files[0].received, operation.files[0].size),
        (8, 8)
    );
}

#[test]
fn nothing_is_changed_when_a_file_cannot_be_backed_up() {
    let computer = Computer::new(FakeSteam {
        unreadable: vec!["b"],
        ..FakeSteam::with(&["a", "b"])
    });

    let operation = computer.change(vec![computer.delete("a"), computer.delete("b")]);

    assert_eq!(operation.state, OperationState::Failed);
    assert_eq!(operation.step(StepKind::Backup).state, StepState::Failed);
    assert_eq!(operation.step(StepKind::Delete).state, StepState::Skipped);
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}

#[test]
fn nothing_is_changed_when_the_cloud_changed_after_confirmation() {
    let computer = Computer::new(FakeSteam::with(&["a", "b"]));
    let changes = vec![computer.delete("a"), computer.delete("b")];
    let files = &computer.steam.steam().files;
    files
        .lock()
        .unwrap()
        .insert("b".to_string(), b"new".to_vec());

    let operation = computer.change(changes);

    assert_eq!(operation.state, OperationState::Failed);
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}

#[test]
fn nothing_is_changed_when_the_local_file_changed_after_confirmation() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"old");
    let changes = vec![computer.restore("a", b"restored")];
    computer.save("a", b"played on");

    let operation = computer.change(changes);

    assert_eq!(operation.state, OperationState::Failed);
    assert_eq!(std::fs::read(computer.local("a")).unwrap(), b"played on");
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}

#[test]
fn the_batch_is_closed_as_failed_when_a_delete_is_refused() {
    let computer = Computer::new(FakeSteam {
        refused: vec!["a"],
        ..FakeSteam::with(&["a", "b"])
    });

    let operation = computer.change(vec![computer.delete("a"), computer.delete("b")]);

    assert_eq!(operation.state, OperationState::Partial);
    assert_eq!(operation.state_of("a"), FileState::Failed);
    assert_eq!(operation.state_of("b"), FileState::Done);
    let closed: Vec<CompleteBatchRequest> = computer
        .steam
        .steam()
        .requests("Cloud.CompleteAppUploadBatchBlocking#1");
    assert_eq!(closed[0].batch_eresult, RESULT_FAIL);
}

#[test]
fn a_file_still_in_the_cloud_afterwards_is_not_called_deleted() {
    let computer = Computer::new(FakeSteam {
        stuck: vec!["a"],
        ..FakeSteam::with(&["a"])
    });
    let operation = computer.change(vec![computer.delete("a")]);
    assert_eq!(operation.state, OperationState::Failed);
    assert_eq!(operation.state_of("a"), FileState::Failed);
}

#[test]
fn a_request_without_a_reply_counts_when_the_cloud_shows_it() {
    let computer = Computer::new(FakeSteam {
        silent: vec!["a", "b"],
        ..FakeSteam::with(&["a", "b"])
    });
    let operation = computer.change(vec![computer.delete("a"), computer.restore("b", b"new")]);
    assert_eq!(operation.state, OperationState::Done);
}

#[test]
fn cancelling_before_the_first_request_changes_nothing() {
    let computer = Computer {
        cancelled: true,
        ..Computer::new(FakeSteam::with(&["a"]))
    };
    let operation = computer.change(vec![computer.delete("a")]);
    assert_eq!(operation.state, OperationState::Cancelled);
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}

#[test]
fn every_call_to_steam_is_recorded() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let operation = computer.change(vec![computer.delete("a")]);
    let calls = &operation.step(StepKind::Delete).calls;
    assert_eq!(calls[0].method, "Cloud.ClientDeleteFile#1");
    assert_eq!(
        operation.step(StepKind::BeginBatch).facts,
        [
            ("batch_id".to_string(), "42".to_string()),
            ("change_number".to_string(), "9".to_string())
        ]
    );
}

#[test]
fn removing_from_the_cloud_only_is_not_an_explicit_delete() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"mine");
    let forget = Change {
        cloud: Some(CloudChange::Forget),
        ..computer.seen("a")
    };

    computer.change(vec![forget]);

    let steam = computer.steam.steam();
    let requests: Vec<DeleteRequest> = steam.requests("Cloud.ClientDeleteFile#1");
    assert!(!requests[0].is_explicit_delete);
    assert!(computer.local("a").exists());
}

#[test]
fn restoring_replaces_both_sides_and_keeps_what_was_there() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"local before");

    let operation = computer.change(vec![computer.restore("a", b"restored")]);

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(computer.cloud("a").unwrap(), b"restored");
    assert_eq!(std::fs::read(computer.local("a")).unwrap(), b"restored");
    let snapshot = &computer.snapshots().list(7)[0];
    assert_eq!(snapshot.manifest.reason, SnapshotReason::BeforeRestore);
    let kept: Vec<_> = snapshot
        .manifest
        .files
        .iter()
        .map(|file| (file.side, snapshot.read(file).unwrap()))
        .collect();
    assert_eq!(
        kept,
        [
            (Side::Cloud, content("a")),
            (Side::Local, b"local before".to_vec())
        ]
    );
}

#[test]
fn a_restored_file_is_in_place_when_steam_notices_the_cloud_changed() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"local before");
    let seen = computer.local_when_the_cloud_changes("a");

    computer.change(vec![computer.restore("a", b"restored")]);

    assert_eq!(*seen.lock().unwrap(), Some(b"restored".to_vec()));
}

#[test]
fn a_file_deleted_on_both_sides_is_gone_when_steam_notices_the_cloud_changed() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"not uploaded yet");
    let seen = computer.local_when_the_cloud_changes("a");

    computer.change(vec![Change {
        cloud: Some(CloudChange::Delete),
        ..computer.trash("a")
    }]);

    assert_eq!(*seen.lock().unwrap(), None);
}

#[test]
fn a_file_the_cloud_refuses_says_that_this_computer_has_it() {
    let computer = Computer::new(FakeSteam {
        refused: vec!["a"],
        ..FakeSteam::with(&["a"])
    });
    computer.save("a", b"local before");

    let operation = computer.change(vec![computer.restore("a", b"restored")]);

    assert_eq!(operation.state_of("a"), FileState::Failed);
    let error = operation.files[0].error.as_deref().unwrap();
    assert!(error.contains("这台电脑上"), "{error}");
    assert_eq!(std::fs::read(computer.local("a")).unwrap(), b"restored");
}

#[test]
fn the_cloud_file_stays_when_the_local_one_cannot_be_replaced() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let restore = computer.restore("a", b"restored");
    std::fs::create_dir(computer.local("a")).unwrap();

    let operation = computer.change(vec![restore]);

    assert_eq!(operation.state, OperationState::Failed);
    assert_eq!(computer.cloud("a"), Some(content("a")));
}

#[test]
fn an_upload_states_the_files_hash_and_time() {
    let computer = Computer::new(FakeSteam::with(&[]));
    let source = Source::of(computer.save("new", b"data"), Some(1234)).unwrap();
    let upload = Change {
        cloud: Some(CloudChange::Upload(source)),
        ..computer.seen("new")
    };

    let operation = computer.change(vec![upload]);

    assert_eq!(operation.state, OperationState::Done);
    let steam = computer.steam.steam();
    let batches: Vec<BeginBatchRequest> = steam.requests("Cloud.BeginAppUploadBatch#1");
    assert_eq!(batches[0].files_to_upload, ["new"]);
    let begun: Vec<BeginUploadRequest> = steam.requests("Cloud.ClientBeginFileUpload#1");
    assert_eq!(begun[0].time_stamp, 1234);
    assert_eq!(crate::cloud_service::hex(&begun[0].file_sha), sha1(b"data"));
    let commits: Vec<CommitUploadRequest> = steam.requests("Cloud.ClientCommitFileUpload#1");
    assert!(commits[0].transfer_succeeded);
    assert!(computer.snapshots().list(7).is_empty());
}

#[test]
fn a_file_that_is_already_right_is_left_alone() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", &content("a"));

    let operation = computer.change(vec![computer.restore("a", &content("a"))]);

    assert_eq!(operation.state, OperationState::Done);
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}

#[test]
fn restoring_only_this_computer_needs_no_steam() {
    let computer = Computer {
        offline: true,
        ..Computer::new(FakeSteam::with(&["a"]))
    };
    let restore = Change {
        cloud: None,
        ..computer.restore("a", b"restored")
    };

    let operation = computer.change(vec![restore]);

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(std::fs::read(computer.local("a")).unwrap(), b"restored");
}

#[test]
fn the_local_file_can_be_replaced_with_the_cloud_copy() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"local before");
    let download = Change {
        local: Some(LocalChange::WriteCloud),
        ..computer.seen("a")
    };

    let operation = computer.change(vec![download]);

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(std::fs::read(computer.local("a")).unwrap(), content("a"));
    assert_eq!(LocalSeen::at(&computer.local("a")).unwrap().time, Some(5));
    let snapshot = &computer.snapshots().list(7)[0];
    assert_eq!(
        snapshot.read(&snapshot.manifest.files[0]).unwrap(),
        b"local before"
    );
}

#[test]
fn two_cloud_files_for_one_local_place_are_refused() {
    let computer = Computer::new(FakeSteam::with(&["Save", "save"]));
    let download = |name| Change {
        local: Some(LocalChange::WriteCloud),
        ..computer.seen(name)
    };
    let operation = computer.change(vec![download("Save"), download("save")]);
    assert_eq!(operation.state, OperationState::Failed);
}

#[test]
fn exporting_never_overwrites_a_file() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let folder = computer.folder.path().join("export");
    std::fs::create_dir_all(folder.join("Default")).unwrap();
    std::fs::write(folder.join("Default/a"), b"mine").unwrap();
    let export = Task::Export {
        files: Vec::new(),
        folder: folder.clone(),
    };

    let operation = computer.perform(OperationKind::Export, export);

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(std::fs::read(folder.join("Default/a")).unwrap(), b"mine");
    assert_eq!(
        std::fs::read(folder.join("Default/a~2")).unwrap(),
        content("a")
    );
}

#[test]
fn an_account_backup_makes_a_snapshot_of_each_app() {
    let computer = Computer::new(FakeSteam::with(&["a", "b"]));
    let app = |id: u32| App {
        id,
        name: format!("app {id}"),
    };

    let operation = computer.perform(
        OperationKind::AccountBackup,
        Task::AccountBackup {
            apps: vec![app(7), app(8)],
            automatic: false,
        },
    );

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(computer.snapshots().apps(), [7, 8]);
    assert_eq!(computer.snapshots().list(8)[0].manifest.files.len(), 2);
}

#[test]
fn trying_again_leaves_out_the_files_that_succeeded() {
    let computer = Computer::new(FakeSteam {
        refused: vec!["a"],
        ..FakeSteam::with(&["a", "b"])
    });
    let failed = computer.delete("a");

    let operation = computer.change(vec![failed.clone(), computer.delete("b")]);

    assert_eq!(
        operation.unfinished(),
        Task::Change {
            changes: vec![failed]
        }
    );
}

#[test]
fn an_operation_cut_off_by_an_exit_is_read_back_as_interrupted() {
    let folder = tempfile::tempdir().unwrap();
    let operations = Operations::open(folder.path().to_path_buf());
    let (started, wait) = std::sync::mpsc::channel();
    let app = App {
        id: 7,
        name: "Steam".to_string(),
    };
    let task = Task::Backup {
        files: Vec::new(),
        automatic: false,
    };
    operations.run(
        OperationKind::Backup,
        app,
        task.clone(),
        &steps(&task),
        move |recorder| {
            recorder.step(StepKind::Check, |_| {
                started.send(()).unwrap();
                std::thread::park();
                Ok(OperationState::Done)
            })
        },
    );
    wait.recv().unwrap();

    let reopened = Operations::open(folder.path().to_path_buf());

    let (_, history) = reopened.wait_for_change(None, Duration::ZERO);
    assert_eq!(history[0].state, OperationState::Interrupted);
    assert_eq!(history[0].steps[0].state, StepState::Failed);
    assert_eq!(history[0].steps[1].state, StepState::Skipped);
}

#[test]
fn an_automatic_backup_of_unchanged_files_is_not_kept() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let backup = |automatic| Task::Backup {
        files: Vec::new(),
        automatic,
    };
    computer.perform(OperationKind::Backup, backup(false));

    let unchanged = computer.perform(OperationKind::Backup, backup(true));
    assert_eq!(unchanged.state, OperationState::Done);
    assert_eq!(computer.snapshots().list(7).len(), 1);

    let files = &computer.steam.steam().files;
    files
        .lock()
        .unwrap()
        .insert("a".to_string(), b"new".to_vec());
    computer.perform(OperationKind::Backup, backup(true));
    assert_eq!(computer.snapshots().list(7).len(), 2);
}

#[test]
fn an_automatic_backup_takes_the_save_steam_has_not_uploaded_yet() {
    let computer = Computer {
        just_played: vec!["a"],
        ..Computer::new(FakeSteam::with(&["a"]))
    };
    computer.save("a", b"just played");
    let backup = Task::Backup {
        files: Vec::new(),
        automatic: true,
    };

    let operation = computer.perform(OperationKind::Backup, backup);

    assert_eq!(operation.state, OperationState::Done);
    let snapshot = &computer.snapshots().list(7)[0];
    let file = &snapshot.manifest.files[0];
    assert_eq!(file.side, Side::Local);
    assert_eq!(snapshot.read(file).unwrap(), b"just played");
}

#[test]
fn a_daily_backup_neither_downloads_nor_keeps_what_did_not_change() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    let daily = || {
        let app = App {
            id: 7,
            name: "app".to_string(),
        };
        computer.perform(
            OperationKind::AccountBackup,
            Task::AccountBackup {
                apps: vec![app],
                automatic: true,
            },
        )
    };
    daily();
    let first = computer.snapshots().list(7);
    assert_eq!(first[0].manifest.reason, SnapshotReason::Automatic);

    let again = daily();
    assert_eq!(again.state, OperationState::Done);
    assert_eq!(computer.snapshots().list(7).len(), 1);
    let calls = &again.step(StepKind::Backup).calls;
    assert!(calls.iter().all(|call| call.method != "HTTPS GET"));
}

#[test]
fn an_offline_backup_keeps_local_files_and_names_the_ones_it_could_not_get() {
    let computer = Computer {
        offline: true,
        ..Computer::new(FakeSteam::with(&["a", "b"]))
    };
    computer.save("a", b"local");
    let backup = Task::Backup {
        files: Vec::new(),
        automatic: false,
    };

    let operation = computer.perform(OperationKind::Backup, backup);

    assert_eq!(operation.state, OperationState::Partial);
    assert_eq!(operation.state_of("a"), FileState::Done);
    assert_eq!(operation.state_of("b"), FileState::Failed);
    let backup = operation.step(StepKind::Backup);
    assert_eq!(backup.facts[0].0, "cloud_not_read");
    let snapshot = &computer.snapshots().list(7)[0];
    assert_eq!(snapshot.manifest.files[0].side, Side::Local);
}

fn back_up_all(automatic: bool) -> Task {
    Task::Backup {
        files: Vec::new(),
        automatic,
    }
}

#[test]
fn content_an_earlier_backup_holds_is_not_downloaded_again() {
    let computer = Computer::new(FakeSteam::with(&["a", "b"]));
    computer.perform(OperationKind::Backup, back_up_all(false));
    let files = &computer.steam.steam().files;
    files
        .lock()
        .unwrap()
        .insert("b".to_string(), b"new".to_vec());

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    let origins: Vec<_> = operation.files.iter().map(|file| file.origin).collect();
    assert_eq!(origins, [Some(Origin::Kept), Some(Origin::Downloaded)]);
    let calls = &operation.step(StepKind::Backup).calls;
    assert_eq!(calls.len(), 1);
    assert_eq!(computer.snapshots().list(7)[0].manifest.files.len(), 2);
}

#[test]
fn a_backup_holds_both_versions_when_the_two_sides_differ() {
    let computer = Computer {
        just_played: vec!["a"],
        ..Computer::new(FakeSteam::with(&["a"]))
    };
    computer.save("a", b"just played");

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert!(operation.files[0].both_sides);
    let snapshot = &computer.snapshots().list(7)[0];
    let kept: Vec<_> = snapshot
        .manifest
        .files
        .iter()
        .map(|file| (file.side, snapshot.read(file).unwrap()))
        .collect();
    assert_eq!(
        kept,
        [
            (Side::Cloud, content("a")),
            (Side::Local, b"just played".to_vec())
        ]
    );
}

#[test]
fn a_file_steam_recorded_wrongly_is_backed_up_and_marked() {
    let computer = Computer::new(FakeSteam {
        misrecorded: vec!["a"],
        ..FakeSteam::with(&["a"])
    });

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(operation.files[0].origin, Some(Origin::Misrecorded));
    let snapshot = &computer.snapshots().list(7)[0];
    let kept = snapshot.read(&snapshot.manifest.files[0]).unwrap();
    assert_eq!(kept, content("a"));
}

#[test]
fn a_version_uploaded_after_the_files_were_listed_is_the_one_backed_up() {
    let computer = Computer::new(FakeSteam {
        replaced_after_listing: vec!["a"].into(),
        ..FakeSteam::with(&["a"])
    });

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert_eq!(operation.state, OperationState::Done);
    let snapshot = &computer.snapshots().list(7)[0];
    let kept = snapshot.read(&snapshot.manifest.files[0]).unwrap();
    assert_eq!(kept, b"newer");
}

#[test]
fn a_download_that_is_cut_off_is_tried_again() {
    let computer = Computer::new(FakeSteam {
        // 两个下载地址各断一次
        interrupted: 2.into(),
        ..FakeSteam::with(&["a"])
    });

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert_eq!(operation.state, OperationState::Done);
}

#[test]
fn a_backup_downloads_several_files_at_once_and_lists_them_in_order() {
    let names = ["a", "b", "c", "d"];
    let computer = Computer::new(FakeSteam {
        together: names.len(),
        ..FakeSteam::with(&names)
    });

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert_eq!(operation.state, OperationState::Done);
    let files = &computer.snapshots().list(7)[0].manifest.files;
    let kept: Vec<&str> = files.iter().map(|file| file.cloud_name.as_str()).collect();
    assert_eq!(kept, names);
}

#[test]
fn a_backup_names_the_files_it_misses() {
    let computer = Computer::new(FakeSteam {
        unreadable: vec!["a"],
        ..FakeSteam::with(&["a", "b"])
    });

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert_eq!(operation.state, OperationState::Partial);
    assert_eq!(computer.snapshots().list(7)[0].manifest.missing, ["a"]);
}

#[test]
fn a_stopped_backup_leaves_nothing_behind() {
    let computer = Computer {
        cancelled: true,
        ..Computer::new(FakeSteam::with(&["a"]))
    };

    let operation = computer.perform(OperationKind::Backup, back_up_all(false));

    assert_eq!(operation.state, OperationState::Cancelled);
    assert_eq!(operation.output, None);
    assert!(computer.snapshots().list(7).is_empty());
}

#[test]
fn an_account_backup_records_every_file_of_each_app() {
    let computer = Computer::new(FakeSteam {
        unreadable: vec!["b"],
        ..FakeSteam::with(&["a", "b"])
    });
    let app = App {
        id: 7,
        name: "app".to_string(),
    };

    let operation = computer.perform(
        OperationKind::AccountBackup,
        Task::AccountBackup {
            apps: vec![app],
            automatic: false,
        },
    );

    let row = &operation.files[0];
    assert_eq!(row.state, FileState::Failed);
    let states: Vec<_> = row.parts.iter().map(|part| part.state).collect();
    assert_eq!(states, [FileState::Done, FileState::Failed]);
    assert_eq!(row.received, content("a").len() as u64);
    assert_eq!(operation.step(StepKind::Backup).total, 2);
}

#[test]
fn a_backup_cannot_bring_in_a_file_that_is_not_a_save() {
    let name = "%MacHome%.zshrc";
    let computer = Computer::new(FakeSteam::with(&[name]));
    let restore = computer.restore(name, b"planted");
    // 只传到云端也不行：Steam 会把它写到本地
    let to_cloud = Change {
        local: None,
        ..restore.clone()
    };

    for change in [restore, to_cloud] {
        let operation = computer.restore_from_backup(vec![change]);
        assert_eq!(operation.state, OperationState::Failed);
    }

    assert_eq!(computer.cloud(name).unwrap(), content(name));
    assert!(!computer.local(name).exists());
}

#[test]
fn deleting_from_the_cloud_keeps_unsynced_progress_of_this_computer() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"not uploaded yet");

    computer.change(vec![computer.delete("a")]);

    let snapshot = &computer.snapshots().list(7)[0];
    let sides: Vec<_> = snapshot.manifest.files.iter().map(|f| f.side).collect();
    assert_eq!(sides, [Side::Cloud, Side::Local]);
    assert_eq!(
        snapshot.read(&snapshot.manifest.files[1]).unwrap(),
        b"not uploaded yet"
    );
}

#[test]
fn a_change_that_half_succeeded_can_be_tried_again() {
    let computer = Computer::new(FakeSteam::with(&["a"]));
    computer.save("a", b"before");
    let restore = computer.restore("a", b"restored");
    // 上次云端已经改好，本地没写成
    let files = &computer.steam.steam().files;
    files
        .lock()
        .unwrap()
        .insert("a".to_string(), b"restored".to_vec());

    let operation = computer.change(vec![restore]);

    assert_eq!(operation.state, OperationState::Done);
    assert_eq!(std::fs::read(computer.local("a")).unwrap(), b"restored");
}

#[test]
fn a_version_that_arrives_during_the_backup_is_not_deleted() {
    let computer = Computer::new(FakeSteam {
        replaced_after_download: vec!["a"],
        ..FakeSteam::with(&["a"])
    });

    let operation = computer.change(vec![computer.delete("a")]);

    assert_eq!(operation.state, OperationState::Failed);
    assert_eq!(computer.cloud("a").unwrap(), b"newer");
    assert!(computer.steam.steam().calls.lock().unwrap().is_empty());
}
