//! 以用户扫码登录的身份直接调用 Steam 的云服务（Web API），不经过本机 Steam 客户端。
//! 能删 Steamworks API 拒绝的文件，例如 App 7 和 241100。

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const API: &str = "https://api.steampowered.com";
const DEVICE_NAME: &str = "Steam Cloud File Manager";
const PAGE_SIZE: usize = 500;
const LOGIN_TIMEOUT: Duration = Duration::from_secs(180);

// EResult::OK / EResult::Fail
const RESULT_OK: u32 = 1;
const RESULT_FAIL: u32 = 2;
// EAuthTokenPlatformType
const PLATFORM_STEAM_CLIENT: u32 = 1;

/// 访问令牌。只放在内存里；`Debug` 不显示内容，避免写进日志。
#[derive(Clone)]
pub struct AccessToken(String);

impl std::fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccessToken(..)")
    }
}

/// Steam Web API 的一次调用。
pub trait SteamApi {
    fn get(&self, method: &str, input: &Value) -> Result<Value>;
    fn post(&self, method: &str, input: &Value) -> Result<Value>;
}

/// 经 HTTPS 调用 Steam Web API。
pub struct WebApi {
    agent: ureq::Agent,
    token: Option<AccessToken>,
}

impl WebApi {
    fn new(token: Option<AccessToken>) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .new_agent();
        Self { agent, token }
    }

    fn token_param(&self) -> Option<(&str, &str)> {
        self.token
            .as_ref()
            .map(|token| ("access_token", token.0.as_str()))
    }

    fn read(method: &str, mut response: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let status = response.status();
        if status == 401 {
            bail!("Steam 拒绝了登录凭据，请重新扫码登录 ({method})");
        }
        if !status.is_success() {
            bail!("Steam 返回 HTTP {status} ({method})");
        }
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        let result = header("x-eresult");
        let message = header("x-error_message").unwrap_or_default();
        if let Some(code) = result.filter(|code| *code != RESULT_OK.to_string()) {
            bail!("Steam 返回错误 {code} {message} ({method})");
        }
        let body: Value = response
            .body_mut()
            .read_json()
            .with_context(|| format!("无法解析 Steam 的回应 ({method})"))?;
        Ok(body.get("response").cloned().unwrap_or(Value::Null))
    }
}

impl SteamApi for WebApi {
    fn get(&self, method: &str, input: &Value) -> Result<Value> {
        let mut request = self
            .agent
            .get(format!("{API}/{method}/v1/"))
            .query("input_json", input.to_string());
        if let Some((key, value)) = self.token_param() {
            request = request.query(key, value);
        }
        let response = request
            .call()
            .with_context(|| format!("无法连接 Steam ({method})"))?;
        Self::read(method, response)
    }

    fn post(&self, method: &str, input: &Value) -> Result<Value> {
        let input = input.to_string();
        let form = [Some(("input_json", input.as_str())), self.token_param()];
        let response = self
            .agent
            .post(format!("{API}/{method}/v1/"))
            .send_form(form.into_iter().flatten())
            .with_context(|| format!("无法连接 Steam ({method})"))?;
        Self::read(method, response)
    }
}

fn parse<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).context("Steam 的回应格式和预期不同")
}

// ---- 扫码登录 ----

/// 扫码登录成功后的账号。
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub account_name: String,
    pub token: AccessToken,
}

#[derive(Deserialize)]
struct QrStarted {
    client_id: String,
    challenge_url: String,
    request_id: String,
    interval: f32,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct QrStatus {
    new_client_id: Option<String>,
    new_challenge_url: Option<String>,
    access_token: String,
    account_name: String,
}

/// 用 Steam 手机应用扫码登录。`show_code` 收到二维码要显示的地址，地址更换时会再次调用。
pub fn sign_in_with_qr(
    mut show_code: impl FnMut(&str),
    cancelled: &AtomicBool,
) -> Result<SignedIn> {
    let api = WebApi::new(None);
    let started: QrStarted = parse(api.post(
        "IAuthenticationService/BeginAuthSessionViaQR",
        &json!({
            "device_friendly_name": DEVICE_NAME,
            "platform_type": PLATFORM_STEAM_CLIENT,
            "device_details": {
                "device_friendly_name": DEVICE_NAME,
                "platform_type": PLATFORM_STEAM_CLIENT,
            },
        }),
    )?)?;
    show_code(&started.challenge_url);

    let mut client_id = started.client_id;
    let interval = Duration::from_secs_f32(started.interval.clamp(1.0, 30.0));
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    while Instant::now() < deadline {
        if wait(interval, cancelled) {
            bail!("已取消登录");
        }
        let status: QrStatus = parse(api.post(
            "IAuthenticationService/PollAuthSessionStatus",
            &json!({ "client_id": client_id, "request_id": started.request_id }),
        )?)?;
        if !status.access_token.is_empty() {
            return Ok(SignedIn {
                account_name: status.account_name,
                token: AccessToken(status.access_token),
            });
        }
        if let Some(id) = status.new_client_id {
            client_id = id;
        }
        if let Some(url) = status.new_challenge_url {
            show_code(&url);
        }
    }
    bail!("二维码已过期，请重新登录")
}

// 等待一段时间，返回是否被取消
fn wait(duration: Duration, cancelled: &AtomicBool) -> bool {
    let until = Instant::now() + duration;
    while Instant::now() < until {
        if cancelled.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    cancelled.load(Ordering::Relaxed)
}

// ---- 云文件 ----

/// 云服务里的一个文件。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteFile {
    pub filename: String,
    #[serde(default, deserialize_with = "number")]
    pub timestamp: u64,
    #[serde(default, deserialize_with = "number")]
    pub file_size: u64,
    #[serde(default)]
    pub file_sha: String,
    #[serde(default)]
    pub url: String,
}

// Steam 的 JSON 把 64 位整数写成字符串，32 位写成数字
fn number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Integer(u64),
        Text(String),
    }
    match Number::deserialize(deserializer)? {
        Number::Integer(value) => Ok(value),
        Number::Text(text) => text.parse().map_err(serde::de::Error::custom),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FilePage {
    files: Vec<RemoteFile>,
    total_files: usize,
}

#[derive(Deserialize)]
struct BatchStarted {
    #[serde(deserialize_with = "number")]
    batch_id: u64,
}

/// 一批删除的结果。
#[derive(Debug, Default, PartialEq)]
pub struct RemoteDeleteOutcome {
    pub deleted: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// 登录后的云服务。
pub struct CloudService<A = WebApi> {
    api: A,
}

impl CloudService<WebApi> {
    pub fn new(token: AccessToken) -> Self {
        Self {
            api: WebApi::new(Some(token)),
        }
    }

    /// 下载一个文件到 `target`，内容和 Steam 记录的 SHA-1 一致才算成功。
    pub fn download(&self, file: &RemoteFile, target: &Path) -> Result<()> {
        if file.url.is_empty() {
            bail!("Steam 没有给出下载地址");
        }
        let mut response = self.api.agent.get(&file.url).call().context("下载失败")?;
        if !response.status().is_success() {
            bail!("下载失败: HTTP {}", response.status());
        }
        let data = response
            .body_mut()
            .with_config()
            .limit(file.file_size.max(1) * 2 + 1024 * 1024)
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
}

impl<A: SteamApi> CloudService<A> {
    /// 一个应用在云端的全部文件。
    pub fn files(&self, app_id: u32) -> Result<Vec<RemoteFile>> {
        let mut files: Vec<RemoteFile> = Vec::new();
        loop {
            let page: FilePage = parse(self.api.get(
                "ICloudService/EnumerateUserFiles",
                &json!({
                    "appid": app_id,
                    "extended_details": true,
                    "count": PAGE_SIZE,
                    "start_index": files.len(),
                }),
            )?)?;
            let received = page.files.len();
            files.extend(page.files);
            if received == 0 || files.len() >= page.total_files {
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

        let names: Vec<&str> = confirmed
            .iter()
            .map(|file| file.filename.as_str())
            .collect();
        let batch: BatchStarted = parse(self.api.post(
            "ICloudService/BeginAppUploadBatch",
            &json!({ "appid": app_id, "machine_name": DEVICE_NAME, "files_to_delete": names }),
        )?)?;

        let mut outcome = RemoteDeleteOutcome::default();
        for name in names {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            match self.api.post(
                "ICloudService/Delete",
                &json!({
                    "appid": app_id,
                    "filename": name,
                    "upload_batch_id": batch.batch_id.to_string(),
                }),
            ) {
                Ok(_) => outcome.deleted.push(name.to_string()),
                Err(e) => outcome.failed.push((name.to_string(), format!("{e:#}"))),
            }
        }

        // 批次不结束，Steam 会以为这台设备还在同步
        let complete = outcome.deleted.len() == confirmed.len();
        self.api
            .post(
                "ICloudService/CompleteAppUploadBatchBlocking",
                &json!({
                    "appid": app_id,
                    "batch_id": batch.batch_id.to_string(),
                    "batch_eresult": if complete { RESULT_OK } else { RESULT_FAIL },
                }),
            )
            .context("文件已处理，但没能结束这次同步")?;

        // 以云端的实际内容为准
        let remaining: HashSet<String> = self
            .files(app_id)
            .context("删除请求已发出，但没能确认结果")?
            .into_iter()
            .map(|file| file.filename)
            .collect();
        let (kept, deleted) = outcome
            .deleted
            .into_iter()
            .partition(|name| remaining.contains(name));
        outcome.deleted = deleted;
        for name in kept {
            outcome
                .failed
                .push((name, "Steam 接受了请求，但文件仍在云端".to_string()));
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
    use std::cell::RefCell;

    // 记录调用的假 Steam；`refused` 里的文件拒绝删除，`stuck` 里的答应了但不删
    #[derive(Default)]
    struct FakeSteam {
        files: RefCell<Vec<&'static str>>,
        refused: Vec<&'static str>,
        stuck: Vec<&'static str>,
        calls: RefCell<Vec<(String, Value)>>,
    }

    impl SteamApi for FakeSteam {
        fn get(&self, _: &str, input: &Value) -> Result<Value> {
            let start = input["start_index"].as_u64().unwrap() as usize;
            // 一次最多给两个，覆盖分页
            let all = self.files.borrow();
            let files: Vec<Value> = all
                .iter()
                .skip(start)
                .take(2)
                .map(|name| json!({ "filename": name, "file_sha": "aa", "timestamp": "5" }))
                .collect();
            Ok(json!({ "files": files, "total_files": all.len() }))
        }

        fn post(&self, method: &str, input: &Value) -> Result<Value> {
            self.calls
                .borrow_mut()
                .push((method.to_string(), input.clone()));
            if self.refused.iter().any(|name| input["filename"] == *name) {
                bail!("refused");
            }
            if method.ends_with("/Delete")
                && !self.stuck.iter().any(|name| input["filename"] == *name)
            {
                self.files
                    .borrow_mut()
                    .retain(|name| input["filename"] != *name);
            }
            Ok(json!({ "batch_id": "42" }))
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

    fn calls_to(service: &CloudService<FakeSteam>, method: &str) -> Vec<Value> {
        let calls = service.api.calls.borrow();
        calls
            .iter()
            .filter(|(name, _)| name.ends_with(method))
            .map(|(_, input)| input.clone())
            .collect()
    }

    fn running() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn every_page_of_files_is_listed() {
        let service = CloudService {
            api: FakeSteam {
                files: RefCell::new(vec!["a", "b", "c", "d", "e"]),
                ..Default::default()
            },
        };
        assert_eq!(service.files(7).unwrap().len(), 5);
    }

    #[test]
    fn only_the_confirmed_files_are_deleted() {
        let service = CloudService {
            api: FakeSteam {
                files: RefCell::new(vec!["a", "b", "c"]),
                ..Default::default()
            },
        };

        let outcome = service.delete(7, &[file("b")], &running()).unwrap();

        assert_eq!(outcome.deleted, ["b"]);
        let batches = calls_to(&service, "BeginAppUploadBatch");
        assert_eq!(batches[0]["files_to_delete"], json!(["b"]));
        assert_eq!(calls_to(&service, "/Delete").len(), 1);
    }

    #[test]
    fn nothing_is_deleted_when_the_cloud_changed_after_confirmation() {
        let service = CloudService {
            api: FakeSteam {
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

        assert!(service.api.calls.borrow().is_empty());
    }

    #[test]
    fn the_batch_is_closed_as_failed_when_a_delete_is_refused() {
        let service = CloudService {
            api: FakeSteam {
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
        let closed = calls_to(&service, "CompleteAppUploadBatchBlocking");
        assert_eq!(closed[0]["batch_eresult"], RESULT_FAIL);
    }

    #[test]
    fn a_file_still_in_the_cloud_afterwards_is_not_called_deleted() {
        let service = CloudService {
            api: FakeSteam {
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
            api: FakeSteam {
                files: RefCell::new(vec!["a"]),
                ..Default::default()
            },
        };

        let outcome = service
            .delete(7, &[file("a")], &AtomicBool::new(true))
            .unwrap();

        assert!(outcome.deleted.is_empty());
        assert_eq!(
            calls_to(&service, "CompleteAppUploadBatchBlocking").len(),
            1
        );
    }

    #[test]
    fn the_token_is_not_shown_in_debug_output() {
        let signed_in = SignedIn {
            account_name: "me".to_string(),
            token: AccessToken("secret".to_string()),
        };
        assert!(!format!("{signed_in:?}").contains("secret"));
    }
}
