//Steam API 子进程 Worker
//在独立子进程中运行 Steam API，断开时杀死子进程，
//使 Steam 客户端立即识别游戏已退出。

use crate::i18n::say;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

// IPC 请求
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WorkerRequest {
    Connect {
        app_id: u32,
    },
    Disconnect,
    GetFiles,
    ReadFile {
        filename: String,
    },
    WriteFile {
        filename: String,
        #[serde(with = "base64_text")]
        data: Vec<u8>,
    },
    DeleteFile {
        filename: String,
    },
    ForgetFile {
        filename: String,
    },
    SetLanguage {
        english: bool,
    },
    IsCloudEnabledForAccount,
    IsCloudEnabledForApp,
    SetCloudEnabledForApp {
        enabled: bool,
    },
    SyncCloudFiles,
    Ping,
    Exit,
}

// 文件内容在 JSON 里写成 base64，比数字数组小得多
mod base64_text {
    use base64::{Engine, prelude::BASE64_STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(data: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64_STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        BASE64_STANDARD.decode(text).map_err(D::Error::custom)
    }
}

// IPC 响应
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WorkerResponse {
    Ok,
    Error {
        message: String,
    },
    Connected {
        app_id: u32,
        account_id: u32,
    },
    Files {
        files: Vec<WorkerCloudFile>,
    },
    Quota {
        total: u64,
        available: u64,
    },
    FileData {
        #[serde(with = "base64_text")]
        data: Vec<u8>,
    },
    Bool {
        value: bool,
    },
    Pong,
}

// CloudFile 用于 IPC
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerCloudFile {
    pub name: String,
    pub size: u64,
    pub timestamp: i64,
    pub is_persisted: bool,
    pub exists: bool,
    pub root: u32,
    pub root_description: String,
}

// 主程序用这个变量告诉 Worker 错误说明用哪种语言
const LANGUAGE_VARIABLE: &str = "SCFM_LANGUAGE";

const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

// 传文件时按大小放宽，按最慢每秒 1 MB 算；中途杀掉 Worker 会让 Steam 删掉写了一半的本地文件
fn transfer_timeout(size: u64) -> std::time::Duration {
    REQUEST_TIMEOUT + std::time::Duration::from_secs(size / (1024 * 1024))
}

// 状态查询在 UI 线程上执行，用短超时
const STATUS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

// Worker 子进程管理器
pub struct SteamWorkerManager {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    response_rx: Option<Receiver<WorkerResponse>>,
    app_id: u32,
    language: crate::i18n::Language, // Worker 的错误说明用的语言
}

impl Default for SteamWorkerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SteamWorkerManager {
    pub fn new() -> Self {
        Self {
            child: None,
            stdin: None,
            response_rx: None,
            app_id: 0,
            language: crate::i18n::error_language(),
        }
    }

    // 启动 Worker 子进程
    fn spawn_worker(&mut self) -> Result<()> {
        if self.child.is_some() {
            return Ok(());
        }

        self.language = crate::i18n::error_language();
        let exe_path = std::env::current_exe()?;
        tracing::info!("启动 Steam Worker 子进程: {:?}", exe_path);

        let mut child = Command::new(&exe_path)
            .arg("--steam-worker")
            .env(LANGUAGE_VARIABLE, self.language.to_config())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| {
                anyhow!(say!(
                    "无法启动 Worker 子进程: {e}",
                    "The helper process did not start: {e}"
                ))
            })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("无法获取 stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("无法获取 stdout"))?;

        // 创建响应接收线程
        let (tx, rx) = channel();
        thread::spawn(move || {
            Self::response_reader_thread(stdout, tx);
        });

        self.child = Some(child);
        self.stdin = Some(stdin);
        self.response_rx = Some(rx);

        // 等待 Worker 就绪；失败时清理，避免留下半初始化的 Worker
        let ready = self
            .send_request(&WorkerRequest::Ping)
            .and_then(|_| self.receive_response_timeout(std::time::Duration::from_secs(5)));
        match ready {
            Ok(WorkerResponse::Pong) => {
                tracing::info!("Steam Worker 子进程已就绪");
                Ok(())
            }
            Ok(other) => {
                self.disconnect();
                Err(anyhow!("Worker 启动失败，意外响应: {:?}", other))
            }
            Err(e) => {
                self.disconnect();
                Err(e)
            }
        }
    }

    // 响应读取线程
    fn response_reader_thread(stdout: ChildStdout, tx: Sender<WorkerResponse>) {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(json_line) => {
                    if json_line.trim().is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<WorkerResponse>(&json_line) {
                        Ok(response) => {
                            if tx.send(response).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            tracing::error!("解析 Worker 响应失败: {} - {}", e, json_line);
                        }
                    }
                }
                Err(e) => {
                    tracing::error!("读取 Worker 输出失败: {}", e);
                    break;
                }
            }
        }
        tracing::debug!("Worker 响应读取线程退出");
    }

    // 发送请求到 Worker
    fn send_request(&mut self, request: &WorkerRequest) -> Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!(say!("Worker 未启动", "Not connected to Steam")))?;
        let json = serde_json::to_string(request)?;
        writeln!(stdin, "{}", json)?;
        stdin.flush()?;
        Ok(())
    }

    // 接收响应
    fn receive_response_timeout(&self, timeout: std::time::Duration) -> Result<WorkerResponse> {
        let rx = self
            .response_rx
            .as_ref()
            .ok_or_else(|| anyhow!(say!("Worker 未启动", "Not connected to Steam")))?;
        rx.recv_timeout(timeout).map_err(|e| match e {
            std::sync::mpsc::RecvTimeoutError::Timeout => {
                anyhow!(say!(
                    "Worker 响应超时 ({}s)",
                    "Steam did not answer within {} seconds",
                    timeout.as_secs()
                ))
            }
            std::sync::mpsc::RecvTimeoutError::Disconnected => {
                anyhow!(say!("Worker 进程已退出", "The connection to Steam ended"))
            }
        })
    }

    // 连接到 Steam（启动 Worker 子进程）
    pub fn connect(&mut self, app_id: u32) -> Result<()> {
        // 如果已连接到不同的 app_id，或 Worker 已退出，先断开
        let exited = self
            .child
            .as_mut()
            .is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
        if exited || (self.is_connected() && self.app_id != app_id) {
            self.disconnect();
        }

        // 启动 Worker
        self.spawn_worker()?;

        // 发送连接请求
        let (connected_id, account_id) =
            self.request(&WorkerRequest::Connect { app_id }, |r| match r {
                WorkerResponse::Connected { app_id, account_id } => Ok((app_id, account_id)),
                other => Err(anyhow!("连接失败，意外响应: {:?}", other)),
            })?;

        // 本地路径按 loginusers.vdf 推断的账号解析，云端操作作用于 Steam 会话账号；
        // 两者不一致时，同步/删除会读写另一个账号的文件，所以拒绝连接
        let local_user_id = crate::vdf_parser::VdfParser::new()?
            .get_user_id()
            .to_string();
        tracing::info!(
            "Worker 已连接到 Steam (App ID: {}, 会话账号: {}, 本地账号: {})",
            connected_id,
            account_id,
            local_user_id
        );
        if local_user_id != account_id.to_string() {
            self.disconnect();
            return Err(anyhow!(say!(
                "Steam 当前登录的账号 ({}) 与软件读取的账号 ({}) 不一致。请在「账户」中切换到当前登录的账号，或在 Steam 中登录对应账号后重试",
                "Steam is signed in as {}, but this program reads the files of {}. Choose the signed-in account under Accounts, or sign in to the other one in Steam, and try again",
                account_id,
                local_user_id
            )));
        }
        self.app_id = connected_id;
        Ok(())
    }

    // 异步连接
    pub fn connect_async(
        manager: std::sync::Arc<std::sync::Mutex<Self>>,
        app_id: u32,
    ) -> Receiver<Result<u32, String>> {
        let (tx, rx) = channel();

        thread::spawn(move || {
            let result = {
                let mut mgr = match manager.lock() {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = tx.send(Err(format!("锁错误: {}", e)));
                        return;
                    }
                };
                mgr.connect(app_id)
            };
            let _ = tx.send(result.map(|_| app_id).map_err(|e| e.to_string()));
        });

        rx
    }

    // 断开连接（杀死 Worker 子进程）
    pub fn disconnect(&mut self) {
        if let Some(mut child) = self.child.take() {
            tracing::info!(
                "断开 Steam 连接，终止 Worker 子进程 (App ID: {})",
                self.app_id
            );

            // 尝试优雅退出
            if let Some(mut stdin) = self.stdin.take() {
                let _ = writeln!(stdin, r#"{{"type":"Exit"}}"#);
                let _ = stdin.flush();
            }

            // 等待一小段时间让子进程优雅退出
            thread::sleep(std::time::Duration::from_millis(100));

            // 强制杀死子进程
            match child.try_wait() {
                Ok(Some(_)) => {
                    tracing::info!("Worker 子进程已优雅退出");
                }
                _ => {
                    tracing::info!("强制终止 Worker 子进程");
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }

            tracing::info!("Steam Worker 子进程已终止，Steam 应该识别游戏已退出");
        }

        self.stdin = None;
        self.response_rx = None;
        self.app_id = 0;
    }

    pub fn is_connected(&self) -> bool {
        self.child.is_some() && self.app_id > 0
    }

    pub fn get_app_id(&self) -> u32 {
        self.app_id
    }

    // 通用请求-响应处理
    fn request<T, F>(&mut self, req: &WorkerRequest, extract: F) -> Result<T>
    where
        F: FnOnce(WorkerResponse) -> Result<T>,
    {
        self.request_with_timeout(req, REQUEST_TIMEOUT, extract)
    }

    fn follow_language(&mut self, language: crate::i18n::Language) -> Result<()> {
        if self.language != language {
            self.send_request(&WorkerRequest::SetLanguage {
                english: language == crate::i18n::Language::English,
            })?;
            self.receive_response_timeout(REQUEST_TIMEOUT)?;
            self.language = language;
        }
        Ok(())
    }

    // 协议没有请求 id：一旦收包失败，晚到的响应会被下一个请求读走。
    // 所以任何发送/接收失败都直接终止 Worker，由调用方重新连接。
    fn request_with_timeout<T, F>(
        &mut self,
        req: &WorkerRequest,
        timeout: std::time::Duration,
        extract: F,
    ) -> Result<T>
    where
        F: FnOnce(WorkerResponse) -> Result<T>,
    {
        // 界面换了语言，先告诉正在运行的 Worker
        let language = crate::i18n::error_language();
        let resp = match self
            .follow_language(language)
            .and_then(|_| self.send_request(req))
            .and_then(|_| self.receive_response_timeout(timeout))
        {
            Ok(resp) => resp,
            Err(e) => {
                if self.child.is_some() {
                    tracing::error!("Worker 请求失败，终止 Worker: {}", e);
                    self.disconnect();
                }
                return Err(e);
            }
        };
        if let WorkerResponse::Error { message } = &resp {
            return Err(anyhow!("{}", message));
        }
        extract(resp)
    }

    pub fn get_files(&mut self) -> Result<Vec<WorkerCloudFile>> {
        self.request(&WorkerRequest::GetFiles, |r| match r {
            WorkerResponse::Files { files } => Ok(files),
            other => Err(anyhow!("意外响应: {:?}", other)),
        })
    }

    pub fn read_file(&mut self, filename: &str) -> Result<Vec<u8>> {
        // 读之前不知道大小，按允许上传的最大文件算
        self.request_with_timeout(
            &WorkerRequest::ReadFile {
                filename: filename.to_string(),
            },
            transfer_timeout(crate::file_manager::MAX_FILE_SIZE),
            |r| match r {
                WorkerResponse::FileData { data } => Ok(data),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn write_file(&mut self, filename: &str, data: &[u8]) -> Result<bool> {
        self.request_with_timeout(
            &WorkerRequest::WriteFile {
                filename: filename.to_string(),
                data: data.to_vec(),
            },
            transfer_timeout(data.len() as u64),
            |r| match r {
                WorkerResponse::Ok => Ok(true),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn delete_file(&mut self, filename: &str) -> Result<bool> {
        self.request(
            &WorkerRequest::DeleteFile {
                filename: filename.to_string(),
            },
            |r| match r {
                WorkerResponse::Bool { value } => Ok(value),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn forget_file(&mut self, filename: &str) -> Result<bool> {
        self.request(
            &WorkerRequest::ForgetFile {
                filename: filename.to_string(),
            },
            |r| match r {
                WorkerResponse::Bool { value } => Ok(value),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn is_cloud_enabled_for_account(&mut self) -> Result<bool> {
        self.request_with_timeout(
            &WorkerRequest::IsCloudEnabledForAccount,
            STATUS_TIMEOUT,
            |r| match r {
                WorkerResponse::Bool { value } => Ok(value),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn is_cloud_enabled_for_app(&mut self) -> Result<bool> {
        self.request_with_timeout(
            &WorkerRequest::IsCloudEnabledForApp,
            STATUS_TIMEOUT,
            |r| match r {
                WorkerResponse::Bool { value } => Ok(value),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn set_cloud_enabled_for_app(&mut self, enabled: bool) -> Result<()> {
        self.request(
            &WorkerRequest::SetCloudEnabledForApp { enabled },
            |r| match r {
                WorkerResponse::Ok => Ok(()),
                other => Err(anyhow!("意外响应: {:?}", other)),
            },
        )
    }

    pub fn sync_cloud_files(&mut self) -> Result<()> {
        self.request(&WorkerRequest::SyncCloudFiles, |r| match r {
            WorkerResponse::Ok => Ok(()),
            other => Err(anyhow!("意外响应: {:?}", other)),
        })
    }
}

impl Drop for SteamWorkerManager {
    fn drop(&mut self) {
        self.disconnect();
    }
}

// Worker 子进程主循环
pub fn run_worker() {
    use std::io::stdin;

    if std::env::var(LANGUAGE_VARIABLE).is_ok_and(|language| language == "en") {
        crate::i18n::set_error_language(crate::i18n::Language::English);
    }

    let mut steam_manager = crate::steam_api::SteamCloudManager::new();
    let reader = BufReader::new(stdin());

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };

        if line.trim().is_empty() {
            continue;
        }

        let request: WorkerRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                let response = WorkerResponse::Error {
                    message: format!("解析请求失败: {}", e),
                };
                println!("{}", serde_json::to_string(&response).unwrap());
                continue;
            }
        };

        let response = handle_worker_request(&mut steam_manager, request);
        println!("{}", serde_json::to_string(&response).unwrap());

        // 如果是 Exit 请求，退出循环
        if matches!(response, WorkerResponse::Ok) {
            // 检查是否是 Exit 响应（通过之前的请求）
        }
    }
}

fn handle_worker_request(
    manager: &mut crate::steam_api::SteamCloudManager,
    request: WorkerRequest,
) -> WorkerResponse {
    match request {
        WorkerRequest::Ping => WorkerResponse::Pong,

        WorkerRequest::SetLanguage { english } => {
            crate::i18n::set_error_language(if english {
                crate::i18n::Language::English
            } else {
                crate::i18n::Language::Chinese
            });
            WorkerResponse::Ok
        }

        WorkerRequest::Exit => {
            manager.disconnect();
            std::process::exit(0);
        }

        WorkerRequest::Connect { app_id } => {
            match manager
                .connect(app_id)
                .and_then(|_| manager.session_account_id())
            {
                Ok(account_id) => WorkerResponse::Connected { app_id, account_id },
                Err(e) => WorkerResponse::Error {
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::Disconnect => {
            manager.disconnect();
            WorkerResponse::Ok
        }

        WorkerRequest::GetFiles => match manager.get_files_from_api() {
            Ok(files) => {
                let worker_files: Vec<WorkerCloudFile> = files
                    .into_iter()
                    .map(|f| WorkerCloudFile {
                        name: f.name,
                        size: f.size,
                        timestamp: f.timestamp.map_or(0, |time| time.timestamp()),
                        is_persisted: f.is_persisted,
                        exists: f.exists,
                        root: f.root,
                        root_description: f.root_description,
                    })
                    .collect();
                WorkerResponse::Files {
                    files: worker_files,
                }
            }
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::ReadFile { filename } => match manager.read_file(&filename) {
            Ok(data) => WorkerResponse::FileData { data },
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::WriteFile { filename, data } => match manager.write_file(&filename, &data) {
            Ok(_) => WorkerResponse::Ok,
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::DeleteFile { filename } => match manager.delete_file(&filename) {
            Ok(result) => WorkerResponse::Bool { value: result },
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::ForgetFile { filename } => match manager.forget_file(&filename) {
            Ok(result) => WorkerResponse::Bool { value: result },
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::IsCloudEnabledForAccount => match manager.is_cloud_enabled_for_account() {
            Ok(enabled) => WorkerResponse::Bool { value: enabled },
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::IsCloudEnabledForApp => match manager.is_cloud_enabled_for_app() {
            Ok(enabled) => WorkerResponse::Bool { value: enabled },
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },

        WorkerRequest::SetCloudEnabledForApp { enabled } => {
            match manager.set_cloud_enabled_for_app(enabled) {
                Ok(_) => WorkerResponse::Ok,
                Err(e) => WorkerResponse::Error {
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::SyncCloudFiles => match manager.sync_cloud_files() {
            Ok(_) => WorkerResponse::Ok,
            Err(e) => WorkerResponse::Error {
                message: e.to_string(),
            },
        },
    }
}
