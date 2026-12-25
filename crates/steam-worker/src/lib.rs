// Steam API 服务：从 stdin 逐行读取 JSON 请求，把响应写到 stdout

mod steam_api;

use std::io::{BufRead, BufReader, stdin};
use steam_cloud_engine::language::use_english;
use steam_cloud_engine::steam_worker::{
    LANGUAGE_VARIABLE, WorkerCloudFile, WorkerRequest, WorkerResponse,
};

// Worker 子进程主循环
pub fn run() {
    if std::env::var(LANGUAGE_VARIABLE).is_ok_and(|language| language == "en") {
        use_english(true);
    }
    // 自定义的 Steam 路径在配置里
    if let Err(e) = steam_cloud_engine::config::init_config() {
        eprintln!("配置初始化失败: {e:#}");
    }
    let mut steam_manager = steam_api::SteamCloudManager::new();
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
    }
}

fn handle_worker_request(
    manager: &mut steam_api::SteamCloudManager,
    request: WorkerRequest,
) -> WorkerResponse {
    match request {
        WorkerRequest::Ping => WorkerResponse::Pong,

        WorkerRequest::SetLanguage { english } => {
            use_english(english);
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
