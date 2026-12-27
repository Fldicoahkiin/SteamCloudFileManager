//! 借用本机 Steam 客户端已登录的连接，直接调用 Steam 的云服务。
//! 能改 Steamworks API 拒绝的文件，例如 App 7 和 241100。
//! 登录凭据始终留在 Steam 里，这里只收发请求和回应。

use crate::cdp_client::CdpClient;
use crate::language::say;
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use prost::Message;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::io::{Cursor, Read};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const DEVICE_NAME: &str = "Steam Cloud File Manager";
const PAGE_SIZE: u32 = 500;
// 列文件不改动任何东西，偶尔等不到回应时可以重发
const LIST_ATTEMPTS: usize = 3;
/// 同时下载这么多个文件。存档大多很小，时间主要花在等服务器回应上。
pub(crate) const DOWNLOADS_AT_ONCE: usize = 6;

// EResult::OK / EResult::Fail
const RESULT_OK: u32 = 1;
pub(crate) const RESULT_FAIL: u32 = 2;

// EMsg::ServiceMethodCallFromClient，最高位表示消息体是 protobuf
const SERVICE_CALL: u32 = 151 | 0x8000_0000;

// EHTTPMethod
const HTTP_POST: i32 = 3;
const HTTP_PUT: i32 = 4;

const ALL_PLATFORMS: u32 = u32::MAX;

// ESteamRealm::SteamGlobal
const REALM_GLOBAL: u32 = 1;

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
pub(crate) struct BeginBatchRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(string, tag = "2")]
    machine_name: String,
    #[prost(string, repeated, tag = "3")]
    pub(crate) files_to_upload: Vec<String>,
    #[prost(string, repeated, tag = "4")]
    pub(crate) files_to_delete: Vec<String>,
}

#[derive(Message)]
struct BeginBatchResponse {
    #[prost(uint64, tag = "1")]
    batch_id: u64,
    #[prost(uint64, tag = "4")]
    app_change_number: u64,
}

#[derive(Message)]
pub(crate) struct BeginUploadRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    // 传输的大小和原始大小；不压缩，所以两者相同
    #[prost(uint32, tag = "2")]
    file_size: u32,
    #[prost(uint32, tag = "3")]
    raw_file_size: u32,
    #[prost(bytes = "vec", tag = "4")]
    pub(crate) file_sha: Vec<u8>,
    #[prost(uint64, tag = "5")]
    pub(crate) time_stamp: u64,
    #[prost(string, tag = "6")]
    pub(crate) filename: String,
    #[prost(uint32, tag = "7")]
    platforms_to_sync: u32,
    #[prost(uint64, tag = "13")]
    upload_batch_id: u64,
}

#[derive(Message)]
struct BeginUploadResponse {
    #[prost(bool, tag = "1")]
    encrypt_file: bool,
    #[prost(message, repeated, tag = "2")]
    block_requests: Vec<UploadBlock>,
}

/// Steam 给出的一次 HTTP 上传：文件的哪一段、发到哪里、带什么请求头。
#[derive(Clone, PartialEq, Message)]
pub struct UploadBlock {
    #[prost(string, tag = "1")]
    url_host: String,
    #[prost(string, tag = "2")]
    url_path: String,
    #[prost(bool, tag = "3")]
    use_https: bool,
    #[prost(int32, tag = "4")]
    http_method: i32,
    #[prost(message, repeated, tag = "5")]
    request_headers: Vec<HttpHeader>,
    #[prost(uint64, tag = "6")]
    block_offset: u64,
    #[prost(uint32, tag = "7")]
    block_length: u32,
    #[prost(bytes = "vec", tag = "8")]
    explicit_body_data: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct HttpHeader {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(string, tag = "2")]
    value: String,
}

#[derive(Message)]
struct DownloadRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(string, tag = "2")]
    filename: String,
    #[prost(uint32, tag = "3")]
    realm: u32,
}

#[derive(Message)]
struct DownloadResponse {
    // 传输的大小和原始大小；不同时内容是压缩过的
    #[prost(uint32, tag = "2")]
    file_size: u32,
    #[prost(uint32, tag = "3")]
    raw_file_size: u32,
    #[prost(string, tag = "7")]
    url_host: String,
    #[prost(string, tag = "8")]
    url_path: String,
    #[prost(bool, tag = "9")]
    use_https: bool,
    #[prost(message, repeated, tag = "10")]
    request_headers: Vec<HttpHeader>,
    #[prost(bool, tag = "11")]
    encrypted: bool,
}

#[derive(Message)]
pub(crate) struct CommitUploadRequest {
    #[prost(bool, tag = "1")]
    pub(crate) transfer_succeeded: bool,
    #[prost(uint32, tag = "2")]
    appid: u32,
    #[prost(bytes = "vec", tag = "3")]
    file_sha: Vec<u8>,
    #[prost(string, tag = "4")]
    pub(crate) filename: String,
}

#[derive(Message)]
struct CommitUploadResponse {
    #[prost(bool, tag = "1")]
    file_committed: bool,
}

#[derive(Message)]
pub(crate) struct DeleteRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(string, tag = "2")]
    filename: String,
    #[prost(bool, tag = "3")]
    pub(crate) is_explicit_delete: bool,
    #[prost(uint64, tag = "4")]
    pub(crate) upload_batch_id: u64,
}

#[derive(Message)]
pub(crate) struct CompleteBatchRequest {
    #[prost(uint32, tag = "1")]
    appid: u32,
    #[prost(uint64, tag = "2")]
    batch_id: u64,
    #[prost(uint32, tag = "3")]
    pub(crate) batch_eresult: u32,
}

// ---- 调用 ----

/// 和 Steam 服务器打交道的方式。
pub trait SteamService: Sync {
    /// 调用一个服务接口，收发 protobuf 消息体。
    fn call(&self, method: &str, body: Vec<u8>) -> Result<Vec<u8>>;
    /// 从 Steam 给出的地址下载，最多 `limit` 字节；`received` 随时得知已经收到多少字节。
    fn get(
        &self,
        url: &str,
        headers: &[HttpHeader],
        limit: u64,
        received: &dyn Fn(u64),
    ) -> Result<Vec<u8>>;
    /// 发送文件的一段。
    fn send(&self, block: &UploadBlock, body: &[u8]) -> Result<()>;
}

/// Steam 拒绝了请求。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    /// Steam 的 EResult。
    pub code: i32,
}

impl std::error::Error for Refused {}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.code;
        let text = match code {
            3 => say!(
                "Steam 没有连上服务器（EResult {code}）",
                "Steam is not connected to its servers (EResult {code})"
            ),
            9 => say!(
                "云端没有这个文件（EResult {code}）",
                "The file is not in the cloud (EResult {code})"
            ),
            15 => say!(
                "Steam 不允许改动这个应用的云存档，通常是因为它没有开通云存档（EResult {code}）",
                "Steam does not allow changes to this app's cloud, usually because it has no cloud saves (EResult {code})"
            ),
            16 => say!(
                "Steam 服务器超时，请稍后再试（EResult {code}）",
                "Steam's servers timed out; try again later (EResult {code})"
            ),
            25 => say!(
                "超出了这个应用的云端配额（EResult {code}）",
                "This exceeds the app's cloud quota (EResult {code})"
            ),
            20 => say!(
                "Steam 服务器暂时不可用，请稍后再试（EResult {code}）",
                "Steam's servers are unavailable; try again later (EResult {code})"
            ),
            42 => say!(
                "服务器不接受这个位置：开发者没有为它登记存档规则（EResult {code}）",
                "Steam's servers do not take files for this folder: the developer has no save rule for it (EResult {code})"
            ),
            84 => say!(
                "请求太频繁，请过几分钟再试（EResult {code}）",
                "Too many requests; try again in a few minutes (EResult {code})"
            ),
            _ => say!(
                "Steam 拒绝了请求（EResult {code}）",
                "Steam refused the request (EResult {code})"
            ),
        };
        f.write_str(&text)
    }
}

/// 下载的内容和 Steam 记录的 SHA-1 不一致。
#[derive(Debug)]
pub(crate) struct WrongSha1 {
    pub(crate) data: Vec<u8>,
    /// 两个下载地址给出同样的内容，大小也和记录一致：文件是完整的，错的是记录。
    pub(crate) is_complete: bool,
}

impl std::error::Error for WrongSha1 {}

impl std::fmt::Display for WrongSha1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&say!(
            "下载的内容和 Steam 记录的 SHA-1 不一致",
            "The downloaded content does not match the SHA-1 Steam recorded"
        ))
    }
}

/// 一次接口调用的记录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub method: String,
    /// Unix 毫秒。
    pub started_at: i64,
    pub elapsed_ms: u32,
    /// 失败时的原文。
    pub error: Option<String>,
}

/// 经调试端口，由 Steam 客户端转发请求。
pub struct SteamClientConnection {
    ui: Mutex<CdpClient>,
    // 同一个 agent 会复用连接，文件多时省下每次重新握手的时间
    agent: ureq::Agent,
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
                let offline = false;
                const reply = await Promise.race([
                    api.SendMsgAndAwaitResponse(connection, "{packet}").catch(() => {{ offline = true; }}),
                    new Promise(done => setTimeout(done, 15000)),
                ]);
                if (offline) return {{ offline }};
                if (reply === undefined) return {{ timeout: true }};
                if (typeof reply === 'string') return {{ reply }};
                let bytes = '';
                for (const byte of new Uint8Array(reply)) bytes += String.fromCharCode(byte);
                return {{ reply: btoa(bytes) }};
            }})()"#
        );
        let value = lock(&self.ui).evaluate(&script)?;
        if value["unsupported"] == true {
            bail!(say!(
                "Steam 没有登录，或这个版本的 Steam 不支持",
                "Steam is not signed in, or this version of Steam is not supported"
            ));
        }
        if value["offline"] == true {
            bail!(say!(
                "Steam 没有连上服务器，请检查网络，或等 Steam 重新连上再试",
                "Steam is not connected to its servers; check the network, or try again once Steam is back online"
            ));
        }
        let reply = value["reply"].as_str().ok_or_else(|| {
            anyhow!(say!(
                "Steam 没有回应 ({method})",
                "Steam did not reply ({method})"
            ))
        })?;
        unpack(method, &BASE64_STANDARD.decode(reply)?)
    }

    fn get(
        &self,
        url: &str,
        headers: &[HttpHeader],
        limit: u64,
        received: &dyn Fn(u64),
    ) -> Result<Vec<u8>> {
        let mut request = self.agent.get(url);
        for header in headers {
            if !header.name.eq_ignore_ascii_case("host") {
                request = request.header(&header.name, &header.value);
            }
        }
        let failed = || say!("下载失败", "The download failed");
        let mut response = request.call().with_context(failed)?;
        let status = response.status();
        ensure!(status.is_success(), "{}: HTTP {status}", failed());
        let mut body = response.body_mut().with_config().limit(limit).reader();
        let mut data = Vec::new();
        let mut part = vec![0; 64 * 1024];
        loop {
            match body.read(&mut part).with_context(failed)? {
                0 => return Ok(data),
                length => data.extend(&part[..length]),
            }
            received(data.len() as u64);
        }
    }

    fn send(&self, block: &UploadBlock, body: &[u8]) -> Result<()> {
        // 地址和请求头都由 Steam 给出，请求头里有签名
        let url = format!("https://{}{}", block.url_host, block.url_path);
        let mut request = match block.http_method {
            HTTP_POST => self.agent.post(&url),
            HTTP_PUT => self.agent.put(&url),
            method => bail!(say!(
                "不认识的上传方式 {method}",
                "Unknown upload method {method}"
            )),
        };
        for header in &block.request_headers {
            let name = header.name.to_ascii_lowercase();
            if name != "host" && name != "content-length" {
                request = request.header(&header.name, &header.value);
            }
        }
        let failed = || say!("上传失败", "The upload failed");
        let response = request.send(body).with_context(failed)?;
        let status = response.status();
        ensure!(status.is_success(), "{}: HTTP {status}", failed());
        Ok(())
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_idle_connections_per_host(DOWNLOADS_AT_ONCE)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .new_agent()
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
    let incomplete = || {
        anyhow!(say!(
            "Steam 的回应不完整 ({method})",
            "Steam's reply is incomplete ({method})"
        ))
    };
    let length = packet.get(4..8).ok_or_else(incomplete)?;
    let length = u32::from_le_bytes(length.try_into()?) as usize;
    let (header, body) = packet[8..]
        .split_at_checked(length)
        .ok_or_else(incomplete)?;
    let header = Header::decode(header)?;
    if header.eresult != Some(RESULT_OK as i32) {
        let refused = Refused {
            code: header.eresult.unwrap_or_default(),
        };
        return Err(match header.error_message.filter(|text| !text.is_empty()) {
            Some(text) => anyhow::Error::new(refused).context(text),
            None => refused.into(),
        });
    }
    Ok(body.to_vec())
}

// ---- 云文件 ----

/// 一批改动。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Batch {
    pub(crate) id: u64,
    /// 开始这批改动之后，这个应用在云端的变更号。
    pub(crate) change_number: u64,
}

/// 当前登录账号的云服务。
pub struct CloudService<S = SteamClientConnection> {
    steam: S,
    calls: Mutex<Vec<Call>>,
}

impl CloudService<SteamClientConnection> {
    /// Steam 需要在调试模式下运行并已登录。
    pub fn connect() -> Result<Self> {
        Ok(Self::over(SteamClientConnection {
            ui: Mutex::new(CdpClient::connect_to_client_ui()?),
            agent: agent(),
        }))
    }
}

impl<S: SteamService> CloudService<S> {
    pub(crate) fn over(steam: S) -> Self {
        Self {
            steam,
            calls: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn steam(&self) -> &S {
        &self.steam
    }

    /// 上次取走之后的全部调用。
    pub(crate) fn take_calls(&self) -> Vec<Call> {
        std::mem::take(&mut lock(&self.calls))
    }

    fn recorded<T>(&self, method: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let started_at = chrono::Utc::now().timestamp_millis();
        let clock = Instant::now();
        let result = work();
        lock(&self.calls).push(Call {
            method: method.to_string(),
            started_at,
            elapsed_ms: u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX),
            error: result.as_ref().err().map(|e| format!("{e:#}")),
        });
        result
    }

    /// 下载一个文件，内容和 Steam 记录的 SHA-1 一致才算成功。
    pub fn download(&self, app_id: u32, file: &RemoteFile) -> Result<Vec<u8>> {
        self.download_with(app_id, file, &|_| {})
    }

    /// 同 [`CloudService::download`]，`received` 随时得知已经收到多少字节。
    pub(crate) fn download_with(
        &self,
        app_id: u32,
        file: &RemoteFile,
        received: &dyn Fn(u64),
    ) -> Result<Vec<u8>> {
        // 文件列表里的地址少一次请求，但刚上传的文件在那里可能是 404
        let mut listed = None;
        if !file.url.is_empty() {
            let size = u64::from(file.file_size);
            match self.fetch(file, &file.url, &[], size, received, Ok) {
                Ok(data) => return Ok(data),
                Err(e) => listed = e.downcast::<WrongSha1>().ok(),
            }
        }
        self.download_as_steam_does(app_id, file, received)
            .map_err(|e| match e.downcast::<WrongSha1>() {
                Ok(wrong) => WrongSha1 {
                    is_complete: wrong.data.len() as u64 == u64::from(file.file_size)
                        && listed.is_some_and(|listed| listed.data == wrong.data),
                    ..wrong
                }
                .into(),
                Err(e) => e,
            })
    }

    fn download_as_steam_does(
        &self,
        app_id: u32,
        file: &RemoteFile,
        received: &dyn Fn(u64),
    ) -> Result<Vec<u8>> {
        let place: DownloadResponse = self.call(
            "Cloud.ClientFileDownload#1",
            DownloadRequest {
                appid: app_id,
                filename: file.filename.clone(),
                realm: REALM_GLOBAL,
            },
        )?;
        ensure!(
            place.use_https && !place.encrypted,
            say!(
                "不支持 Steam 给出的下载方式",
                "The way Steam offers this download is not supported"
            )
        );
        let url = format!("https://{}{}", place.url_host, place.url_path);
        let size = u64::from(place.file_size);
        let is_compressed = place.file_size != place.raw_file_size;
        let headers = &place.request_headers;
        self.fetch(file, &url, headers, size, received, |data| {
            if is_compressed {
                unzip(&data, u64::from(place.raw_file_size))
            } else {
                Ok(data)
            }
        })
    }

    fn fetch(
        &self,
        file: &RemoteFile,
        url: &str,
        headers: &[HttpHeader],
        size: u64,
        received: &dyn Fn(u64),
        unpack: impl FnOnce(Vec<u8>) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        self.recorded("HTTPS GET", || {
            let limit = size * 2 + 1024 * 1024;
            let data = unpack(self.steam.get(url, headers, limit, received)?)?;
            if hex(&Sha1::digest(&data)) == file.file_sha.to_lowercase() {
                return Ok(data);
            }
            Err(WrongSha1 {
                data,
                is_complete: false,
            }
            .into())
        })
    }

    fn call<R: Message + Default>(&self, method: &str, request: impl Message) -> Result<R> {
        self.recorded(method, || {
            let body = self.steam.call(method, request.encode_to_vec())?;
            R::decode(body.as_slice()).with_context(|| {
                say!(
                    "Steam 的回应格式和预期不同",
                    "Steam's reply has an unexpected format"
                )
            })
        })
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

    /// 声明要上传和删除哪些文件。之后必须调用 `complete_batch`，否则 Steam 会以为这台设备还在同步。
    pub(crate) fn begin_batch(
        &self,
        app_id: u32,
        upload: Vec<String>,
        delete: Vec<String>,
    ) -> Result<Batch> {
        let batch: BeginBatchResponse = self.call(
            "Cloud.BeginAppUploadBatch#1",
            BeginBatchRequest {
                appid: app_id,
                machine_name: DEVICE_NAME.to_string(),
                files_to_upload: upload,
                files_to_delete: delete,
            },
        )?;
        Ok(Batch {
            id: batch.batch_id,
            change_number: batch.app_change_number,
        })
    }

    /// 上传一个文件，同名的会被替换。没成功时云端保留原来的内容。
    /// `sent_bytes` 随时得知已经发出多少字节。
    pub(crate) fn upload(
        &self,
        app_id: u32,
        name: &str,
        data: &[u8],
        time: u64,
        batch_id: u64,
        sent_bytes: &dyn Fn(u64),
    ) -> Result<()> {
        let size = u32::try_from(data.len()).with_context(|| {
            say!(
                "文件太大，Steam 云不支持",
                "The file is too large for Steam Cloud"
            )
        })?;
        let sha = Sha1::digest(data).to_vec();
        let upload: BeginUploadResponse = self.call(
            "Cloud.ClientBeginFileUpload#1",
            BeginUploadRequest {
                appid: app_id,
                file_size: size,
                raw_file_size: size,
                file_sha: sha.clone(),
                time_stamp: time,
                filename: name.to_string(),
                platforms_to_sync: ALL_PLATFORMS,
                upload_batch_id: batch_id,
            },
        )?;
        let sent = self.send_blocks(&upload, data, sent_bytes);
        let committed: Result<CommitUploadResponse> = self.call(
            "Cloud.ClientCommitFileUpload#1",
            CommitUploadRequest {
                transfer_succeeded: sent.is_ok(),
                appid: app_id,
                file_sha: sha,
                filename: name.to_string(),
            },
        );
        sent?;
        ensure!(
            committed?.file_committed,
            say!(
                "Steam 没有接受上传的文件",
                "Steam did not accept the uploaded file"
            )
        );
        Ok(())
    }

    fn send_blocks(
        &self,
        upload: &BeginUploadResponse,
        data: &[u8],
        sent_bytes: &dyn Fn(u64),
    ) -> Result<()> {
        let mut sent = 0;
        ensure!(
            !upload.encrypt_file,
            say!(
                "这个应用要求加密上传，目前不支持",
                "This app requires encrypted uploads, which are not supported"
            )
        );
        for block in &upload.block_requests {
            let body = if block.explicit_body_data.is_empty() {
                usize::try_from(block.block_offset)
                    .ok()
                    .and_then(|start| {
                        data.get(start..start.checked_add(block.block_length as usize)?)
                    })
                    .with_context(|| {
                        say!(
                            "Steam 要求的分段超出了文件",
                            "Steam asked for a part outside the file"
                        )
                    })?
            } else {
                &block.explicit_body_data
            };
            self.recorded("HTTPS PUT", || {
                ensure!(
                    block.use_https,
                    say!(
                        "Steam 给出的上传地址没有加密",
                        "Steam gave an upload address without encryption"
                    )
                );
                self.steam.send(block, body)
            })?;
            sent += body.len() as u64;
            sent_bytes(sent);
        }
        Ok(())
    }

    /// `explicit` 为 false 是「移出云端」。
    pub(crate) fn delete_file(
        &self,
        app_id: u32,
        name: &str,
        explicit: bool,
        batch_id: u64,
    ) -> Result<()> {
        self.call(
            "Cloud.ClientDeleteFile#1",
            DeleteRequest {
                appid: app_id,
                filename: name.to_string(),
                is_explicit_delete: explicit,
                upload_batch_id: batch_id,
            },
        )
    }

    pub(crate) fn complete_batch(&self, app_id: u32, batch_id: u64, complete: bool) -> Result<()> {
        self.call(
            "Cloud.CompleteAppUploadBatchBlocking#1",
            CompleteBatchRequest {
                appid: app_id,
                batch_id,
                batch_eresult: if complete { RESULT_OK } else { RESULT_FAIL },
            },
        )
    }
}

// Steam 客户端把大一些的文件压缩成只有一个文件的 zip
fn unzip(data: &[u8], size: u64) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    let mut content = Vec::new();
    archive.by_index(0)?.take(size).read_to_end(&mut content)?;
    Ok(content)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::sync::Condvar;

    // 记录调用的假 Steam；`refused` 里的文件拒绝改动，`stuck` 里的答应了但不改，
    // `silent` 里的改了但没有回应，`unreadable` 里的下载不了，
    // 接下来的 `interrupted` 次下载会断开，
    // `replaced_after_download` 里的一下载完就被别的电脑换成新版本，
    // `replaced_after_listing` 里的一列出来就被换成新版本，`misrecorded` 里的记录的 SHA-1 不对，
    // `together` 是几个下载都到齐了才给内容
    #[derive(Default)]
    pub(crate) struct FakeSteam {
        pub(crate) files: Mutex<BTreeMap<String, Vec<u8>>>,
        pub(crate) refused: Vec<&'static str>,
        pub(crate) stuck: Vec<&'static str>,
        pub(crate) silent: Vec<&'static str>,
        pub(crate) unreadable: Vec<&'static str>,
        pub(crate) interrupted: Mutex<usize>,
        pub(crate) together: usize,
        pub(crate) arrived: (Mutex<usize>, Condvar),
        pub(crate) replaced_after_download: Vec<&'static str>,
        pub(crate) replaced_after_listing: Mutex<Vec<&'static str>>,
        pub(crate) misrecorded: Vec<&'static str>,
        /// 列表里的下载地址还取不到内容。
        pub(crate) just_uploaded: bool,
        pub(crate) lists_without_reply: Mutex<usize>,
        pub(crate) calls: Mutex<Vec<(String, Vec<u8>)>>,
        pub(crate) sent: Mutex<Vec<u8>>,
        /// 云端改动时调用；用来看那一刻的本地文件。
        pub(crate) on_change: Mutex<Option<Box<dyn Fn() + Send>>>,
    }

    impl FakeSteam {
        // 云端有这些文件，内容见 `content`
        pub(crate) fn with(names: &[&str]) -> Self {
            let files = names.iter().map(|name| (name.to_string(), content(name)));
            Self {
                files: Mutex::new(files.collect()),
                ..Default::default()
            }
        }

        // 一次最多给两个，覆盖分页
        fn list(&self, request: ListRequest) -> Result<Vec<u8>> {
            let mut without_reply = lock(&self.lists_without_reply);
            if *without_reply > 0 {
                *without_reply -= 1;
                bail!("no reply");
            }
            let mut all = lock(&self.files);
            let files = all.iter().skip(request.start_index as usize).take(2);
            let files = files.map(|(name, data)| RemoteFile {
                file_sha: if self.misrecorded.contains(&name.as_str()) {
                    sha1(b"something else")
                } else {
                    sha1(data)
                },
                ..remote(name, data)
            });
            let page = ListResponse {
                files: files.collect(),
                total_files: all.len() as u32,
            };
            for name in std::mem::take(&mut *lock(&self.replaced_after_listing)) {
                all.insert(name.to_string(), b"newer".to_vec());
            }
            Ok(page.encode_to_vec())
        }

        fn edit(
            &self,
            name: &str,
            edit: impl FnOnce(&mut BTreeMap<String, Vec<u8>>),
        ) -> Result<()> {
            if self.refused.contains(&name) {
                return Err(Refused { code: 15 }.into());
            }
            if !self.stuck.contains(&name) {
                edit(&mut lock(&self.files));
                if let Some(look) = &*lock(&self.on_change) {
                    look();
                }
            }
            if self.silent.contains(&name) {
                bail!("no reply");
            }
            Ok(())
        }
    }

    impl SteamService for FakeSteam {
        fn get(
            &self,
            url: &str,
            _: &[HttpHeader],
            _: u64,
            received: &dyn Fn(u64),
        ) -> Result<Vec<u8>> {
            let mut interrupted = lock(&self.interrupted);
            if *interrupted > 0 {
                *interrupted -= 1;
                bail!("connection closed");
            }
            drop(interrupted);
            let (count, changed) = &self.arrived;
            *lock(count) += 1;
            changed.notify_all();
            let (all_here, waited) = changed
                .wait_timeout_while(lock(count), Duration::from_secs(10), |count| {
                    *count < self.together
                })
                .unwrap();
            drop(all_here);
            ensure!(!waited.timed_out(), "the others never came");
            let (place, name) = url
                .strip_prefix("https://")
                .and_then(|rest| rest.split_once('/'))
                .context("no address")?;
            if self.unreadable.contains(&name) || (place == "list" && self.just_uploaded) {
                bail!("no download");
            }
            let mut files = lock(&self.files);
            let data = files.get(name).cloned().context("no such file")?;
            received(data.len() as u64);
            if self.replaced_after_download.contains(&name) {
                files.insert(name.to_string(), b"newer".to_vec());
            }
            if place == "list" {
                return Ok(data);
            }
            let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
            archive.start_file("z", zip::write::SimpleFileOptions::default())?;
            archive.write_all(&data)?;
            Ok(archive.finish()?.into_inner())
        }

        fn send(&self, _: &UploadBlock, body: &[u8]) -> Result<()> {
            lock(&self.sent).extend(body);
            Ok(())
        }

        fn call(&self, method: &str, body: Vec<u8>) -> Result<Vec<u8>> {
            if method == "Cloud.EnumerateUserFiles#1" {
                return self.list(ListRequest::decode(body.as_slice())?);
            }
            if method == "Cloud.ClientFileDownload#1" {
                let name = DownloadRequest::decode(body.as_slice())?.filename;
                let raw_file_size = lock(&self.files).get(&name).map_or(0, Vec::len) as u32;
                return Ok(DownloadResponse {
                    file_size: raw_file_size + 1,
                    raw_file_size,
                    url_host: "storage".to_string(),
                    url_path: format!("/{name}"),
                    use_https: true,
                    ..Default::default()
                }
                .encode_to_vec());
            }
            lock(&self.calls).push((method.to_string(), body.clone()));
            match method {
                "Cloud.BeginAppUploadBatch#1" => Ok(BeginBatchResponse {
                    batch_id: 42,
                    app_change_number: 9,
                }
                .encode_to_vec()),
                "Cloud.ClientDeleteFile#1" => {
                    let name = DeleteRequest::decode(body.as_slice())?.filename;
                    self.edit(&name, |files| {
                        files.remove(&name);
                    })?;
                    Ok(Vec::new())
                }
                // 分两段传
                "Cloud.ClientBeginFileUpload#1" => {
                    let size = BeginUploadRequest::decode(body.as_slice())?.file_size;
                    let half = size / 2;
                    let block = |block_offset, block_length| UploadBlock {
                        use_https: true,
                        block_offset,
                        block_length,
                        ..Default::default()
                    };
                    Ok(BeginUploadResponse {
                        encrypt_file: false,
                        block_requests: vec![block(0, half), block(u64::from(half), size - half)],
                    }
                    .encode_to_vec())
                }
                "Cloud.ClientCommitFileUpload#1" => {
                    let commit = CommitUploadRequest::decode(body.as_slice())?;
                    let data = std::mem::take(&mut *lock(&self.sent));
                    self.edit(&commit.filename, |files| {
                        files.insert(commit.filename.clone(), data);
                    })?;
                    Ok(CommitUploadResponse {
                        file_committed: true,
                    }
                    .encode_to_vec())
                }
                _ => Ok(Vec::new()),
            }
        }
    }

    pub(crate) fn content(name: &str) -> Vec<u8> {
        format!("content of {name}").into_bytes()
    }

    pub(crate) fn sha1(data: &[u8]) -> String {
        hex(&Sha1::digest(data))
    }

    fn remote(name: &str, data: &[u8]) -> RemoteFile {
        RemoteFile {
            filename: name.to_string(),
            timestamp: 5,
            file_size: data.len() as u32,
            file_sha: sha1(data),
            url: format!("https://list/{name}"),
        }
    }

    impl FakeSteam {
        // 发给 `method` 的全部请求
        pub(crate) fn requests<R: Message + Default>(&self, method: &str) -> Vec<R> {
            let calls = lock(&self.calls);
            calls
                .iter()
                .filter(|(name, _)| name == method)
                .map(|(_, body)| R::decode(body.as_slice()).unwrap())
                .collect()
        }
    }

    #[test]
    fn every_page_of_files_is_listed() {
        let service = CloudService::over(FakeSteam::with(&["a", "b", "c", "d", "e"]));
        assert_eq!(service.files(7).unwrap().len(), 5);
    }

    #[test]
    fn listing_is_retried_when_steam_does_not_reply() {
        let service = CloudService::over(FakeSteam {
            lists_without_reply: Mutex::new(2),
            ..FakeSteam::with(&["a"])
        });
        assert_eq!(service.files(7).unwrap().len(), 1);
    }

    #[test]
    fn a_download_that_does_not_match_its_sha1_is_rejected() {
        let service = CloudService::over(FakeSteam::with(&["a"]));
        let mut other = service.files(7).unwrap().remove(0);
        assert!(service.download(7, &other).is_ok());

        other.file_sha = sha1(b"something else");
        assert!(service.download(7, &other).is_err());
    }

    #[test]
    fn a_file_uploaded_a_moment_ago_is_downloaded_as_steam_does_it() {
        let service = CloudService::over(FakeSteam {
            just_uploaded: true,
            ..FakeSteam::with(&["a"])
        });
        let file = service.files(7).unwrap().remove(0);
        assert_eq!(service.download(7, &file).unwrap(), content("a"));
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

        assert_eq!(error.downcast_ref::<Refused>().unwrap().code, 15);
    }

    #[test]
    fn a_truncated_reply_is_an_error() {
        assert!(unpack("Cloud.ClientDeleteFile#1", &[0, 0, 0, 0, 9, 0, 0, 0, 1]).is_err());
    }
}
