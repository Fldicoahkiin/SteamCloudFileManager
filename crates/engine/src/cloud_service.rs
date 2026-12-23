//! 借用本机 Steam 客户端已登录的连接，直接调用 Steam 的云服务。
//! 能删 Steamworks API 拒绝的文件，例如 App 7 和 241100。
//! 登录凭据始终留在 Steam 里，这里只收发请求和回应。

use crate::cdp_client::CdpClient;
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, prelude::BASE64_STANDARD};
use prost::Message;
use sha1::{Digest, Sha1};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const DEVICE_NAME: &str = "Steam Cloud File Manager";
const PAGE_SIZE: u32 = 500;
// 列文件不改动任何东西，偶尔等不到回应时可以重发
const LIST_ATTEMPTS: usize = 3;

// EResult::OK / EResult::Fail
const RESULT_OK: u32 = 1;
const RESULT_FAIL: u32 = 2;

// EMsg::ServiceMethodCallFromClient，最高位表示消息体是 protobuf
const SERVICE_CALL: u32 = 151 | 0x8000_0000;

// ---- 消息格式，字段编号见 SteamDatabase/Protobufs 的 steammessages_*.proto ----

#[derive(Message)]
struct Header {
    #[prost(string, optional, tag = "12")]
    target_job_name: Option<String>,
    #[prost(int32, optional, tag = "13")]
    eresult: Option<i32>,
    #[prost(string, optional, tag = "14")]
    error_message: Option<String>,
}

#[derive(Message)]
struct ListRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(bool, tag = "2")]
    extended_details: bool,
    #[prost(uint32, tag = "3")]
    count: u32,
    #[prost(uint32, tag = "4")]
    start_index: u32,
}

#[derive(Message)]
struct ListResponse {
    #[prost(message, repeated, tag = "1")]
    files: Vec<RemoteFile>,
    #[prost(uint32, tag = "2")]
    total_files: u32,
}

/// 云服务里的一个文件。
#[derive(Clone, PartialEq, Message)]
pub struct RemoteFile {
    #[prost(string, tag = "3")]
    pub filename: String,
    #[prost(uint64, tag = "4")]
    pub timestamp: u64,
    #[prost(uint32, tag = "5")]
    pub file_size: u32,
    #[prost(string, tag = "6")]
    pub url: String,
    #[prost(string, tag = "10")]
    pub file_sha: String,
}

#[derive(Message)]
struct BeginBatchRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(string, tag = "2")]
    machine_name: String,
    #[prost(string, repeated, tag = "4")]
    files_to_delete: Vec<String>,
}

#[derive(Message)]
struct BeginBatchResponse {
    #[prost(uint64, tag = "1")]
    batch_id: u64,
}

#[derive(Message)]
struct DeleteRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(string, tag = "2")]
    filename: String,
    #[prost(bool, tag = "3")]
    is_explicit_delete: bool,
    #[prost(uint64, tag = "4")]
    upload_batch_id: u64,
}

#[derive(Message)]
struct CompleteBatchRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(uint64, tag = "2")]
    batch_id: u64,
    #[prost(uint32, tag = "3")]
    batch_eresult: u32,
}

// ---- 调用 ----

/// Steam 服务的一次调用，收发 protobuf 消息体。
pub trait SteamService {
    fn call(&self, method: &str, body: Vec<u8>) -> Result<Vec<u8>>;
}

/// 经调试端口，由 Steam 客户端转发请求。
pub struct SteamClientConnection {
    ui: RefCell<CdpClient>,
}

impl SteamService for SteamClientConnection {
    fn call(&self, method: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        let packet = BASE64_STANDARD.encode(pack(method, &body));
        // 不同版本的客户端返回 base64 或 ArrayBuffer
        let script = format!(
            r#"(async () => {{
                const connection = window.App?.cm?.m_hSharedConnection;
                const api = window.SteamClient?.SharedConnection;
                if (!connection || !api) return {{ unsupported: true }};
                const reply = await Promise.race([
                    api.SendMsgAndAwaitResponse(connection, "{packet}"),
                    new Promise(done => setTimeout(done, 15000)),
                ]);
                if (reply === undefined) return {{ timeout: true }};
                if (typeof reply === 'string') return {{ reply }};
                let bytes = '';
                for (const byte of new Uint8Array(reply)) bytes += String.fromCharCode(byte);
                return {{ reply: btoa(bytes) }};
            }})()"#
        );
        let value = self.ui.borrow_mut().evaluate(&script)?;
        if value["unsupported"] == true {
            bail!("Steam 没有登录，或这个版本的 Steam 不支持");
        }
        let reply = value["reply"]
            .as_str()
            .ok_or_else(|| anyhow!("Steam 没有回应 ({method})"))?;
        unpack(method, &BASE64_STANDARD.decode(reply)?)
    }
}

// 包格式：消息类型、消息头长度（都是小端 u32）、消息头、消息体
fn pack(method: &str, body: &[u8]) -> Vec<u8> {
    let header = Header {
        target_job_name: Some(method.to_string()),
        ..Default::default()
    }
    .encode_to_vec();
    let mut packet = SERVICE_CALL.to_le_bytes().to_vec();
    packet.extend((header.len() as u32).to_le_bytes());
    packet.extend(header);
    packet.extend(body);
    packet
}

fn unpack(method: &str, packet: &[u8]) -> Result<Vec<u8>> {
    let incomplete = || anyhow!("Steam 的回应不完整 ({method})");
    let length = packet.get(4..8).ok_or_else(incomplete)?;
    let length = u32::from_le_bytes(length.try_into()?) as usize;
    let (header, body) = packet[8..]
        .split_at_checked(length)
        .ok_or_else(incomplete)?;
    let header = Header::decode(header)?;
    if header.eresult != Some(RESULT_OK as i32) {
        bail!(
            "Steam 返回错误 {} {} ({method})",
            header.eresult.unwrap_or_default(),
            header.error_message.unwrap_or_default()
        );
    }
    Ok(body.to_vec())
}

// ---- 云文件 ----

/// 一批删除的结果。
#[derive(Debug, Default, PartialEq)]
pub struct RemoteDeleteOutcome {
    pub deleted: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// 当前登录账号的云服务。
pub struct CloudService<S = SteamClientConnection> {
    steam: S,
}

impl CloudService<SteamClientConnection> {
    /// Steam 需要在调试模式下运行并已登录。
    pub fn connect() -> Result<Self> {
        Ok(Self {
            steam: SteamClientConnection {
                ui: RefCell::new(CdpClient::connect_to_client_ui()?),
            },
        })
    }
}

impl<S: SteamService> CloudService<S> {
    /// 下载一个文件到 `target`，内容和 Steam 记录的 SHA-1 一致才算成功。
    pub fn download(&self, file: &RemoteFile, target: &Path) -> Result<()> {
        if file.url.is_empty() {
            bail!("Steam 没有给出下载地址");
        }
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .new_agent();
        let mut response = agent.get(&file.url).call().context("下载失败")?;
        if !response.status().is_success() {
            bail!("下载失败: HTTP {}", response.status());
        }
        let data = response
            .body_mut()
            .with_config()
            .limit(u64::from(file.file_size) * 2 + 1024 * 1024)
            .read_to_vec()
            .context("下载失败")?;
        if hex(&Sha1::digest(&data)) != file.file_sha.to_lowercase() {
            bail!("下载的内容和 Steam 记录的不一致");
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, data)?;
        Ok(())
    }

    fn call<R: Message + Default>(&self, method: &str, request: impl Message) -> Result<R> {
        let body = self.steam.call(method, request.encode_to_vec())?;
        R::decode(body.as_slice()).context("Steam 的回应格式和预期不同")
    }

    fn page(&self, app_id: u32, start: usize) -> Result<ListResponse> {
        let mut attempt = 1;
        loop {
            let page = self.call(
                "Cloud.EnumerateUserFiles#1",
                ListRequest {
                    appid: app_id,
                    extended_details: true,
                    count: PAGE_SIZE,
                    start_index: start as u32,
                },
            );
            match page {
                Err(e) if attempt < LIST_ATTEMPTS => {
                    tracing::debug!("第 {attempt} 次读取云端文件列表失败: {e:#}");
                    attempt += 1;
                }
                page => return page,
            }
        }
    }

    /// 一个应用在云端的全部文件。
    pub fn files(&self, app_id: u32) -> Result<Vec<RemoteFile>> {
        let mut files: Vec<RemoteFile> = Vec::new();
        loop {
            let page = self.page(app_id, files.len())?;
            let received = page.files.len();
            files.extend(page.files);
            if received == 0 || files.len() >= page.total_files as usize {
                return Ok(files);
            }
        }
    }

    /// 从云端删除 `confirmed` 里的文件。它们是用户确认过的；云端已经变化时一个都不删。
    pub fn delete(
        &self,
        app_id: u32,
        confirmed: &[RemoteFile],
        cancelled: &AtomicBool,
    ) -> Result<RemoteDeleteOutcome> {
        let current: HashMap<String, RemoteFile> = self
            .files(app_id)?
            .into_iter()
            .map(|file| (file.filename.clone(), file))
            .collect();
        for file in confirmed {
            let unchanged = current.get(&file.filename).is_some_and(|now| {
                now.file_sha == file.file_sha && now.timestamp == file.timestamp
            });
            if !unchanged {
                bail!(
                    "云端文件在确认之后变了，没有删除任何文件: {}",
                    file.filename
                );
            }
        }

        let names: Vec<String> = confirmed.iter().map(|file| file.filename.clone()).collect();
        let batch: BeginBatchResponse = self.call(
            "Cloud.BeginAppUploadBatch#1",
            BeginBatchRequest {
                appid: app_id,
                machine_name: DEVICE_NAME.to_string(),
                files_to_delete: names.clone(),
            },
        )?;

        let mut errors: Vec<(String, Option<String>)> = Vec::new();
        for name in names {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            let result = self.call::<()>(
                "Cloud.ClientDeleteFile#1",
                DeleteRequest {
                    appid: app_id,
                    filename: name.clone(),
                    is_explicit_delete: true,
                    upload_batch_id: batch.batch_id,
                },
            );
            errors.push((name, result.err().map(|e| format!("{e:#}"))));
        }

        // 批次不结束，Steam 会以为这台设备还在同步
        let complete =
            errors.len() == confirmed.len() && errors.iter().all(|(_, error)| error.is_none());
        self.call::<()>(
            "Cloud.CompleteAppUploadBatchBlocking#1",
            CompleteBatchRequest {
                appid: app_id,
                batch_id: batch.batch_id,
                batch_eresult: if complete { RESULT_OK } else { RESULT_FAIL },
            },
        )
        .context("文件已处理，但没能结束这次同步")?;

        // 以云端的实际内容为准：没等到回应的删除可能已经生效，答应了的也可能没删
        let remaining: HashSet<String> = self
            .files(app_id)
            .context("删除请求已发出，但没能确认结果")?
            .into_iter()
            .map(|file| file.filename)
            .collect();
        let mut outcome = RemoteDeleteOutcome::default();
        for (name, error) in errors {
            if remaining.contains(&name) {
                let error = error.unwrap_or_else(|| "Steam 接受了请求，但文件仍在云端".to_string());
                outcome.failed.push((name, error));
            } else {
                outcome.deleted.push(name);
            }
        }
        Ok(outcome)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 记录调用的假 Steam；`refused` 里的文件拒绝删除，`stuck` 里的答应了但不删，
    // `silent` 里的删了但没有回应
    #[derive(Default)]
    struct FakeSteam {
        files: RefCell<Vec<&'static str>>,
        refused: Vec<&'static str>,
        stuck: Vec<&'static str>,
        silent: Vec<&'static str>,
        lists_without_reply: RefCell<usize>,
        calls: RefCell<Vec<(String, Vec<u8>)>>,
    }

    impl FakeSteam {
        // 一次最多给两个，覆盖分页
        fn list(&self, request: ListRequest) -> Result<Vec<u8>> {
            let mut without_reply = self.lists_without_reply.borrow_mut();
            if *without_reply > 0 {
                *without_reply -= 1;
                bail!("no reply");
            }
            let all = self.files.borrow();
            Ok(ListResponse {
                files: all
                    .iter()
                    .skip(request.start_index as usize)
                    .take(2)
                    .map(|name| file(name))
                    .collect(),
                total_files: all.len() as u32,
            }
            .encode_to_vec())
        }

        fn delete(&self, request: DeleteRequest) -> Result<Vec<u8>> {
            let name = request.filename.as_str();
            if self.refused.contains(&name) {
                bail!("refused");
            }
            if !self.stuck.contains(&name) {
                self.files.borrow_mut().retain(|file| *file != name);
            }
            if self.silent.contains(&name) {
                bail!("no reply");
            }
            Ok(Vec::new())
        }
    }

    impl SteamService for FakeSteam {
        fn call(&self, method: &str, body: Vec<u8>) -> Result<Vec<u8>> {
            if method == "Cloud.EnumerateUserFiles#1" {
                return self.list(ListRequest::decode(body.as_slice())?);
            }
            self.calls
                .borrow_mut()
                .push((method.to_string(), body.clone()));
            match method {
                "Cloud.ClientDeleteFile#1" => self.delete(DeleteRequest::decode(body.as_slice())?),
                "Cloud.BeginAppUploadBatch#1" => {
                    Ok(BeginBatchResponse { batch_id: 42 }.encode_to_vec())
                }
                _ => Ok(Vec::new()),
            }
        }
    }

    fn file(name: &str) -> RemoteFile {
        RemoteFile {
            filename: name.to_string(),
            timestamp: 5,
            file_size: 0,
            file_sha: "aa".to_string(),
            url: String::new(),
        }
    }

    fn calls_to<R: Message + Default>(service: &CloudService<FakeSteam>, method: &str) -> Vec<R> {
        let calls = service.steam.calls.borrow();
        calls
            .iter()
            .filter(|(name, _)| name == method)
            .map(|(_, body)| R::decode(body.as_slice()).unwrap())
            .collect()
    }

    fn running() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn every_page_of_files_is_listed() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a", "b", "c", "d", "e"]),
                ..Default::default()
            },
        };
        assert_eq!(service.files(7).unwrap().len(), 5);
    }

    #[test]
    fn only_the_confirmed_files_are_deleted() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a", "b", "c"]),
                ..Default::default()
            },
        };

        let outcome = service.delete(7, &[file("b")], &running()).unwrap();

        assert_eq!(outcome.deleted, ["b"]);
        let batches: Vec<BeginBatchRequest> = calls_to(&service, "Cloud.BeginAppUploadBatch#1");
        assert_eq!(batches[0].files_to_delete, ["b"]);
        let deletes: Vec<DeleteRequest> = calls_to(&service, "Cloud.ClientDeleteFile#1");
        assert_eq!(deletes.len(), 1);
        assert_eq!(deletes[0].upload_batch_id, 42);
    }

    #[test]
    fn nothing_is_deleted_when_the_cloud_changed_after_confirmation() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a", "b"]),
                ..Default::default()
            },
        };
        let mut changed = file("b");
        changed.file_sha = "bb".to_string();

        assert!(
            service
                .delete(7, &[file("a"), changed], &running())
                .is_err()
        );

        assert!(service.steam.calls.borrow().is_empty());
    }

    #[test]
    fn the_batch_is_closed_as_failed_when_a_delete_is_refused() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a", "b"]),
                refused: vec!["a"],
                ..Default::default()
            },
        };

        let outcome = service
            .delete(7, &[file("a"), file("b")], &running())
            .unwrap();

        assert_eq!(outcome.deleted, ["b"]);
        assert_eq!(outcome.failed[0].0, "a");
        let closed: Vec<CompleteBatchRequest> =
            calls_to(&service, "Cloud.CompleteAppUploadBatchBlocking#1");
        assert_eq!(closed[0].batch_eresult, RESULT_FAIL);
    }

    #[test]
    fn a_file_still_in_the_cloud_afterwards_is_not_called_deleted() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a"]),
                stuck: vec!["a"],
                ..Default::default()
            },
        };

        let outcome = service.delete(7, &[file("a")], &running()).unwrap();

        assert!(outcome.deleted.is_empty());
        assert_eq!(outcome.failed[0].0, "a");
    }

    #[test]
    fn the_batch_is_closed_when_the_user_cancels() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a"]),
                ..Default::default()
            },
        };

        let outcome = service
            .delete(7, &[file("a")], &AtomicBool::new(true))
            .unwrap();

        assert!(outcome.deleted.is_empty());
        let closed: Vec<CompleteBatchRequest> =
            calls_to(&service, "Cloud.CompleteAppUploadBatchBlocking#1");
        assert_eq!(closed.len(), 1);
    }

    #[test]
    fn a_file_deleted_without_a_reply_is_reported_as_deleted() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a"]),
                silent: vec!["a"],
                ..Default::default()
            },
        };

        let outcome = service.delete(7, &[file("a")], &running()).unwrap();

        assert_eq!(outcome.deleted, ["a"]);
        assert!(outcome.failed.is_empty());
    }

    #[test]
    fn listing_is_retried_when_steam_does_not_reply() {
        let service = CloudService {
            steam: FakeSteam {
                files: RefCell::new(vec!["a"]),
                lists_without_reply: RefCell::new(2),
                ..Default::default()
            },
        };
        assert_eq!(service.files(7).unwrap().len(), 1);
    }

    #[test]
    fn a_reply_with_an_error_code_is_an_error() {
        let header = Header {
            eresult: Some(15),
            ..Default::default()
        }
        .encode_to_vec();
        let mut packet = vec![0; 4];
        packet.extend((header.len() as u32).to_le_bytes());
        packet.extend(header);

        let error = unpack("Cloud.ClientDeleteFile#1", &packet).unwrap_err();

        assert!(error.to_string().contains("15"));
    }

    #[test]
    fn a_truncated_reply_is_an_error() {
        assert!(unpack("Cloud.ClientDeleteFile#1", &[0, 0, 0, 0, 9, 0, 0, 0, 1]).is_err());
    }
}
