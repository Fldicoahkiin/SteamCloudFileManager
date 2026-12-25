// 把引擎返回的文件操作结果写成界面消息

use crate::file_manager::{DeleteOutcome, FailureReason, FileFailure, ForgetOutcome, SyncOutcome};
use crate::i18n::I18n;
use steam_cloud_engine::language::say;

// Ok 是成功消息，文件列表需要刷新；Err 是错误消息
pub type Message = Result<String, String>;

pub fn forget_message(outcome: &ForgetOutcome, i18n: &I18n) -> Message {
    let mut messages = Vec::new();
    if outcome.forgotten > 0 {
        messages.push(i18n.forgotten_files(outcome.forgotten));
        messages.push(i18n.cloud_changes_after_disconnect().to_string());
    }
    if outcome.auto_cloud_refused > 0 {
        messages.push(i18n.ufs_forget_failed(outcome.auto_cloud_refused));
    }
    if !outcome.failed.is_empty() {
        messages.push(
            i18n.forget_failed_files(outcome.failed.len(), &failure_list(&outcome.failed, i18n)),
        );
    }
    if outcome.skipped_local_only > 0 {
        messages.push(if messages.is_empty() {
            i18n.error_local_only_no_forget(outcome.skipped_local_only)
        } else {
            i18n.skipped_local_only_files(outcome.skipped_local_only)
        });
    }
    if messages.is_empty() {
        return Err(i18n.no_files_forgotten().to_string());
    }
    finish(messages, outcome.forgotten > 0)
}

pub fn delete_message(outcome: &DeleteOutcome, i18n: &I18n) -> Message {
    let mut messages = Vec::new();
    if outcome.deleted > 0 {
        messages.push(i18n.deleted_files(outcome.deleted));
    }
    if outcome.through_api {
        messages.push(i18n.cloud_changes_after_disconnect().to_string());
    }
    if outcome.waiting_for_sync {
        messages.push(i18n.ufs_cloud_sync_hint().to_string());
    }
    if outcome.unreachable > 0 {
        messages.push(if outcome.game_installed {
            i18n.ufs_delete_failed_no_local_copy(outcome.unreachable)
        } else {
            i18n.ufs_delete_failed(outcome.unreachable)
        });
    }
    if !outcome.failed.is_empty() {
        messages.push(
            i18n.delete_failed_files(outcome.failed.len(), &failure_list(&outcome.failed, i18n)),
        );
    }
    if messages.is_empty() {
        return Err(i18n.no_files_deleted().to_string());
    }
    finish(messages, outcome.deleted > 0)
}

pub fn sync_message(outcome: &SyncOutcome, i18n: &I18n) -> Message {
    if !outcome.failed.is_empty() {
        Err(i18n.partial_sync_failed(&failure_list(&outcome.failed, i18n)))
    } else if outcome.synced > 0 {
        Ok(i18n.synced_files_to_cloud(outcome.synced))
    } else if outcome.already_in_cloud > 0 {
        Err(i18n.all_files_in_cloud(outcome.already_in_cloud))
    } else {
        Err(i18n.no_files_synced().to_string())
    }
}

fn finish(messages: Vec<String>, succeeded: bool) -> Message {
    let message = messages.join(&say!("，", ". "));
    if succeeded { Ok(message) } else { Err(message) }
}

fn failure_list(failures: &[FileFailure], i18n: &I18n) -> String {
    failures
        .iter()
        .map(|f| format!("{} ({})", f.name, failure_reason(&f.reason, i18n)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn failure_reason(reason: &FailureReason, i18n: &I18n) -> String {
    match reason {
        FailureReason::DeleteRefused => i18n.failure_delete_refused().to_string(),
        FailureReason::ForgetRefused => i18n.failure_forget_refused().to_string(),
        FailureReason::Steam(e) => i18n.failure_steam(e),
        FailureReason::RemoveLocal(e) => i18n.failure_remove_local(e),
        FailureReason::ReadLocal(e) => i18n.failure_read_local(e),
        FailureReason::WriteCloud(e) => i18n.failure_write_cloud(e),
        FailureReason::LocalMissing => i18n.failure_local_missing().to_string(),
        FailureReason::UnresolvedPath => i18n.failure_unresolved_path().to_string(),
        FailureReason::AnotherGame => i18n.failure_another_game().to_string(),
        FailureReason::SharedName => i18n.failure_shared_name().to_string(),
    }
}
