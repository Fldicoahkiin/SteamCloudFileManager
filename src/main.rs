#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod app_handlers;
mod app_state;
mod appinfo;
mod appinfo_writer;
mod async_handlers;
mod backup;
mod cdp_client;
mod config;
mod conflict;
mod downloader;
mod file_manager;
mod file_tree;
mod game_scanner;
mod i18n;
mod icons;
mod logger;
mod path_resolver;
mod steam_api;
mod steam_process;
mod steam_worker;
mod symlink_manager;
mod ufs_dump;
mod ufs_text;
mod ui;
mod update;
mod user_manager;
mod vdf_parser;
mod version;

use app::SteamCloudApp;
use eframe::egui;

fn main() -> Result<(), eframe::Error> {
    // 检查是否以 Worker 模式启动
    let args: Vec<String> = std::env::args().collect();
    if args.contains(&"--steam-worker".to_string()) {
        // Worker 模式：不初始化 GUI，只运行 Steam API 服务。自定义的 Steam 路径在配置里
        if let Err(e) = config::init_config() {
            eprintln!("配置初始化失败: {}", e);
        }
        steam_worker::run_worker();
        return Ok(());
    }

    // 检查是否请求 UFS 配置转储
    if let Some(pos) = args.iter().position(|a| a == "--ufs") {
        if let Some(app_id_str) = args.get(pos + 1) {
            dump_ufs_config(app_id_str);
            std::process::exit(0);
        } else {
            eprintln!("用法: {} --ufs <app_id>", args[0]);
            std::process::exit(1);
        }
    }

    // 初始化配置系统
    if let Err(e) = config::init_config() {
        eprintln!("配置初始化失败: {}", e);
    }

    // 初始化日志系统（输出到文件和控制台）
    if let Err(e) = logger::init_logger() {
        eprintln!("日志初始化失败: {}", e);
        // 降级到只输出到控制台
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                    "info,SteamCloudFileManager=debug,ureq=warn,rustls=warn,tungstenite=warn".into()
                }),
            )
            .with_target(true)
            .with_thread_ids(false)
            .with_line_number(true)
            .init();
    }

    // 打印版本信息
    tracing::info!("\n{}", version::version_info());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([800.0, 600.0])
            .with_app_id("com.flacier.steamcloudfilemanager")
            .with_icon(load_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "Steam Cloud File Manager",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_embed_viewports(false);
            Ok(Box::new(SteamCloudApp::new(cc)))
        }),
    )
}

fn load_icon() -> egui::IconData {
    let icon_bytes = include_bytes!("../assets/steam_cloud-macOS-Default-1024x1024@1x.png");
    match image::load_from_memory(icon_bytes) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![255; 32 * 32 * 4],
            width: 32,
            height: 32,
        },
    }
}

// UFS 配置转储功能
// 用法: ./SteamCloudFileManager --ufs <app_id>
fn dump_ufs_config(app_id_str: &str) {
    ufs_dump::dump(app_id_str);
}
