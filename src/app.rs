use crate::remote_storage::RemoteStorage;
use crate::steam_worker::SteamWorkerManager;
use crate::vdf_parser::VdfParser;
use eframe::egui;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct SteamCloudApp {
    // 核心服务
    steam_manager: Arc<Mutex<SteamWorkerManager>>,
    update_manager: crate::update::UpdateManager,

    // 业务逻辑处理器
    handlers: crate::app_handlers::AppHandlers,

    // 子状态
    connection: crate::app_state::ConnectionState,
    file_list: crate::app_state::FileListState,
    game_library: crate::app_state::GameLibraryState,
    dialogs: crate::app_state::DialogState,
    misc: crate::app_state::MiscState,

    // 异步处理器
    async_handlers: crate::async_handlers::AsyncHandlers,
}

impl Default for SteamCloudApp {
    fn default() -> Self {
        let steam_manager = Arc::new(Mutex::new(SteamWorkerManager::new(worker_program())));
        let vdf_parser = VdfParser::new().ok();
        let handlers =
            crate::app_handlers::AppHandlers::new(steam_manager.clone(), vdf_parser.clone());

        Self {
            steam_manager,
            update_manager: crate::update::UpdateManager::new(crate::version::version()),
            handlers,
            connection: Default::default(),
            file_list: Default::default(),
            game_library: Default::default(),
            dialogs: Default::default(),
            misc: Default::default(),
            async_handlers: Default::default(),
        }
    }
}

impl SteamCloudApp {
    fn show_error(&mut self, message: &str) {
        self.dialogs.show_error(message);
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::ui::setup_fonts(&cc.egui_ctx);

        let mut app = Self::default();
        crate::ui::theme::apply_theme(&cc.egui_ctx, app.dialogs.settings_state.theme_mode);
        app.scan_cloud_games();
        app
    }

    fn connect_to_steam(&mut self) {
        if self.connection.app_id_input.trim().is_empty() {
            self.show_error(self.misc.i18n.error_enter_app_id());
            return;
        }

        if self.connection.is_connecting || self.async_handlers.connect_rx.is_some() {
            return;
        }

        let app_id = match self.connection.app_id_input.trim().parse::<u32>() {
            Ok(id) => id,
            Err(_) => {
                self.show_error(self.misc.i18n.error_invalid_app_id());
                return;
            }
        };

        // 输入框里可能带空格，之后都按连接的这个游戏算
        self.connection.app_id_input = app_id.to_string();
        // 上一个游戏的列表和准备好的上传不能留给这个游戏
        self.file_list.clear();
        self.misc.quota_info = None;
        self.dialogs.upload_preview = None;
        self.handlers.connect_to_steam(
            &mut self.connection,
            &mut self.misc,
            &mut self.async_handlers,
            app_id,
        );
    }

    // 通过重启 Steam 切换到所选账号
    fn install_downloaded_update(&mut self) {
        if let crate::update::UpdateStatus::ReadyToInstall(path) =
            self.update_manager.status().clone()
            && let Err(e) = self.update_manager.install_downloaded_update(&path)
        {
            self.update_manager
                .set_error(self.misc.i18n.error_install_failed(&e.to_string()));
        }
    }

    // Steam 正在运行时，重启会关掉它和正在运行的游戏，先确认
    fn request_restart_steam(&mut self, ctx: &egui::Context) {
        // 写到一半时关掉 Steam，它可能会删掉本地的那份
        if self.transfer_running() {
            return;
        }
        if crate::steam_process::is_steam_running() {
            self.dialogs.confirm_restart_steam = true;
        } else {
            self.restart_steam_now(ctx);
        }
    }

    fn restart_steam_now(&mut self, ctx: &egui::Context) {
        if self.connection.is_connected {
            self.disconnect_from_steam();
        }
        self.dialogs.guide_dialog = Some(crate::ui::create_restart_progress_dialog(
            self.misc.i18n.closing_steam().to_string(),
        ));
        self.dialogs.show_debug_warning = false;
        self.handlers
            .start_restart_steam(ctx, &mut self.async_handlers);
    }

    fn switch_steam_account(&mut self, ctx: &egui::Context, user_id: String) {
        if self.transfer_running() {
            return;
        }
        let steam_path = match VdfParser::new() {
            Ok(parser) => parser.get_steam_path().clone(),
            Err(e) => {
                self.dialogs
                    .show_error(&self.misc.i18n.error_vdf_parser_init(&e.to_string()));
                return;
            }
        };

        let Some((account_name, remember_password)) =
            crate::user_manager::read_loginusers(&steam_path)
                .into_iter()
                .find(|u| u.user_id == user_id)
                .and_then(|u| u.account_name.map(|name| (name, u.remember_password)))
        else {
            self.dialogs
                .show_error(self.misc.i18n.error_account_not_in_loginusers());
            return;
        };

        tracing::info!("切换 Steam 账号: user_id={}", user_id);
        if self.connection.is_connected {
            self.disconnect_from_steam();
        }
        if !remember_password {
            self.misc.status_message = self.misc.i18n.account_switch_login_hint().to_string();
        }
        self.dialogs.guide_dialog = Some(crate::ui::create_restart_progress_dialog(
            self.misc.i18n.closing_steam().to_string(),
        ));
        self.game_library.account_switch_pending = true;
        self.handlers.start_switch_account(
            ctx,
            &mut self.async_handlers,
            steam_path,
            user_id,
            account_name,
        );
    }

    // 账号切换完成后，按 Steam 当前登录账号重新加载
    fn reload_for_logged_in_user(&mut self) {
        crate::path_resolver::clear_account_path_cache();
        self.handlers = crate::app_handlers::AppHandlers::new(
            self.steam_manager.clone(),
            VdfParser::new().ok(),
        );
        self.game_library.all_users.clear();
        self.game_library.cloud_games.clear();
        self.file_list = Default::default();
        self.misc.status_message = self.misc.i18n.user_switched().to_string();
        self.scan_cloud_games();
    }

    fn disconnect_from_steam(&mut self) {
        // 准备好的上传是给断开的这个游戏的
        self.dialogs.upload_preview = None;
        self.handlers.disconnect_from_steam(
            &mut self.connection,
            &mut self.file_list,
            &mut self.misc,
            &mut self.async_handlers,
        );
    }

    fn refresh_files(&mut self) {
        if let Err(e) = self.handlers.refresh_files(
            &self.connection,
            &mut self.file_list,
            &mut self.async_handlers,
        ) {
            self.show_error(&e.to_string());
            return;
        }
        // 读完之前显示「加载中」，也不能对着空列表操作
        self.connection.remote_ready = false;
        self.connection.since_connected = Some(std::time::Instant::now());
    }

    fn open_cloud_url(&mut self) {
        self.handlers.open_cloud_url(&self.connection.app_id_input);
    }

    // 上传、下载和备份一次只跑一个，也不和删除、同步同时进行
    fn transfer_running(&mut self) -> bool {
        let running = self.async_handlers.upload_rx.is_some()
            || self.async_handlers.download_rx.is_some()
            || self.async_handlers.backup_rx.is_some();
        if running {
            self.show_error(self.misc.i18n.error_transfer_running());
        }
        running
    }

    fn download(&mut self) {
        if self.transfer_running() {
            return;
        }
        let app_id = self.connection.app_id_input.trim().parse().unwrap_or(0);
        if let Some((tasks, _base_dir)) = self.handlers.prepare_download(
            app_id,
            &self.file_list,
            &mut self.dialogs,
            &self.misc.i18n,
        ) {
            self.handlers
                .start_download(tasks, &mut self.dialogs, &mut self.async_handlers);
        }
    }

    fn upload(&mut self) {
        if self.transfer_running() {
            return;
        }
        self.handlers
            .upload_files(&self.connection, &mut self.dialogs, &self.misc.i18n);
    }

    fn upload_start(&mut self, queue: crate::file_manager::UploadQueue) {
        if self.transfer_running() {
            return;
        }
        let app_id = self.connection.app_id_input.trim().parse().unwrap_or(0);
        self.handlers
            .start_upload(app_id, queue, &mut self.dialogs, &mut self.async_handlers);
    }

    fn forget(&mut self) {
        if self.transfer_running() {
            return;
        }
        let app_id = self.connection.app_id_input.trim().parse().unwrap_or(0);
        if self
            .handlers
            .forget_files(&self.file_list, &mut self.misc, &mut self.dialogs, app_id)
        {
            self.refresh_files();
        }
    }

    fn sync_to_cloud(&mut self) {
        if self.transfer_running() {
            return;
        }
        if let Ok(app_id) = self.connection.app_id_input.trim().parse::<u32>() {
            if self.handlers.sync_to_cloud(
                &self.file_list,
                &mut self.misc,
                &mut self.dialogs,
                app_id,
            ) {
                self.refresh_files();
            }
        } else {
            self.show_error(self.misc.i18n.error_invalid_app_id());
        }
    }

    fn delete(&mut self) {
        if self.transfer_running() {
            return;
        }
        if let Ok(app_id) = self.connection.app_id_input.trim().parse::<u32>() {
            if self.handlers.delete_files(
                &self.file_list,
                &mut self.misc,
                &mut self.dialogs,
                app_id,
            ) {
                self.refresh_files();
            }
        } else {
            self.show_error(self.misc.i18n.error_invalid_app_id());
        }
    }

    fn compare_files(&mut self) {
        let app_id = self.connection.app_id_input.parse::<u32>().unwrap_or(0);
        self.handlers
            .compare_files(&mut self.file_list, &mut self.dialogs, app_id);
    }

    fn show_appinfo(&mut self, app_id: u32) {
        match crate::vdf_parser::VdfParser::new() {
            Ok(parser) => match parser.get_ufs_config(app_id) {
                Ok(config) => {
                    self.dialogs.appinfo_dialog =
                        Some(crate::ui::AppInfoDialog::new(app_id, config));
                }
                Err(e) => {
                    self.dialogs
                        .show_error(&self.misc.i18n.error_get_appinfo(&e.to_string()));
                }
            },
            Err(e) => {
                self.dialogs
                    .show_error(&self.misc.i18n.error_vdf_parser_init(&e.to_string()));
            }
        }
    }

    fn show_symlink_manager(&mut self, app_id: u32) {
        match crate::vdf_parser::VdfParser::new() {
            Ok(parser) => {
                let game_name = self
                    .game_library
                    .cloud_games
                    .iter()
                    .find(|g| g.app_id == app_id)
                    .and_then(|g| g.game_name.clone())
                    .unwrap_or_else(|| format!("Game {}", app_id));

                self.dialogs.symlink_dialog = Some(crate::ui::SymlinkDialog::new(
                    app_id,
                    game_name,
                    parser.get_steam_path().clone(),
                    parser.get_user_id().to_string(),
                    Some(self.steam_manager.clone()),
                ));
            }
            Err(e) => {
                self.dialogs
                    .show_error(&self.misc.i18n.error_vdf_parser_init(&e.to_string()));
            }
        }
    }

    fn refresh_appinfo_config(&mut self) {
        if let Some(ref mut dialog) = self.dialogs.appinfo_dialog {
            let app_id = dialog.app_id;
            match crate::vdf_parser::VdfParser::new() {
                Ok(parser) => match parser.get_ufs_config(app_id) {
                    Ok(config) => {
                        dialog.config = config;
                    }
                    Err(e) => {
                        // Steam 重启后 appinfo.vdf 暂时不存在是正常的，使用 debug 级别
                        let msg = e.to_string();
                        if msg.contains("不存在") {
                            tracing::debug!("appinfo.vdf 暂不可用（Steam 可能正在启动）: {}", e);
                        } else {
                            tracing::warn!("刷新 appinfo 配置失败: {}", e);
                        }
                    }
                },
                Err(e) => {
                    tracing::debug!("VDF 解析器初始化失败: {}", e);
                }
            }
        }
    }

    // 注入完整 UFS 配置（新版）
    fn inject_full_ufs_config(&mut self) {
        if let Some(ref mut dialog) = self.dialogs.appinfo_dialog {
            let game_config = dialog.build_game_config();
            let app_id = dialog.app_id;

            if game_config.savefiles.is_empty() && game_config.root_overrides.is_empty() {
                dialog.inject_status = Some(self.misc.i18n.ufs_inject_empty().to_string());
                dialog.inject_status_is_success = false;
                return;
            }

            match crate::appinfo_writer::AppInfoWriter::new() {
                Ok(writer) => match writer.inject_full_ufs_config(app_id, &game_config) {
                    Ok(_) => {
                        dialog.inject_status = Some(self.misc.i18n.ufs_inject_success(
                            game_config.savefiles.len(),
                            game_config.root_overrides.len(),
                        ));
                        dialog.inject_status_is_success = true;
                        // 刷新配置显示
                        self.refresh_appinfo_config();
                    }
                    Err(e) => {
                        dialog.inject_status =
                            Some(self.misc.i18n.ufs_inject_error(&e.to_string()));
                        dialog.inject_status_is_success = false;
                    }
                },
                Err(e) => {
                    dialog.inject_status =
                        Some(self.misc.i18n.ufs_writer_init_error(&e.to_string()));
                    dialog.inject_status_is_success = false;
                }
            }
        }
    }

    // 保存完整 UFS 配置（新版）
    fn save_game_config(&mut self) {
        if let Some(ref mut dialog) = self.dialogs.appinfo_dialog {
            let game_config = dialog.build_game_config();

            match crate::config::save_ufs_game_config(&game_config) {
                Ok(_) => {
                    dialog.inject_status = Some(self.misc.i18n.ufs_save_success(
                        game_config.savefiles.len(),
                        game_config.root_overrides.len(),
                    ));
                    dialog.inject_status_is_success = true;
                    dialog.game_config = Some(game_config);
                    dialog.refresh_saved_configs();
                }
                Err(e) => {
                    dialog.inject_status = Some(self.misc.i18n.ufs_save_error(&e.to_string()));
                    dialog.inject_status_is_success = false;
                }
            }
        }
    }

    fn clear_game_config(&mut self) {
        if let Some(ref mut dialog) = self.dialogs.appinfo_dialog {
            let app_id = dialog.app_id;

            match crate::config::remove_ufs_game_config(app_id) {
                Ok(_) => {
                    dialog.inject_status = Some(self.misc.i18n.ufs_clear_success().to_string());
                    dialog.inject_status_is_success = true;
                    dialog.game_config = None;
                    dialog.refresh_saved_configs();
                }
                Err(e) => {
                    dialog.inject_status = Some(self.misc.i18n.ufs_clear_error(&e.to_string()));
                    dialog.inject_status_is_success = false;
                }
            }
        }
    }

    fn scan_cloud_games(&mut self) {
        self.handlers.scan_cloud_games(
            &mut self.game_library,
            &mut self.misc,
            &mut self.async_handlers,
            &mut self.dialogs,
        );
    }

    fn handle_file_drop(&mut self, ctx: &egui::Context, _ui: &mut egui::Ui) {
        // 检测文件拖拽悬停
        if !ctx.input(|i| i.raw.hovered_files.is_empty()) {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("file_drop_overlay"),
            ));

            let screen_rect = ctx.content_rect();
            painter.rect_filled(
                screen_rect,
                0.0,
                egui::Color32::from_rgba_premultiplied(0, 0, 0, 150),
            );

            painter.text(
                screen_rect.center(),
                egui::Align2::CENTER_CENTER,
                self.misc.i18n.drop_files_to_upload(),
                egui::FontId::proportional(30.0),
                egui::Color32::WHITE,
            );
        }

        // 处理文件拖放
        let dropped_files = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped_files.is_empty() {
            if !self.connection.is_connected {
                self.show_error(self.misc.i18n.error_not_connected());
                return;
            }

            if self.transfer_running() {
                return;
            }
            let app_id = self.connection.app_id_input.trim().parse().unwrap_or(0);
            if crate::app_handlers::is_system_app_id(app_id) {
                self.show_error(self.misc.i18n.error_system_app_read_only());
                return;
            }

            let mut queue = crate::file_manager::UploadQueue::new();
            let mut added_count = 0;

            for file in dropped_files {
                let path = file.path();
                if path.is_file() {
                    if let Err(e) = queue.add_file(path.to_path_buf()) {
                        tracing::warn!("添加文件失败 {}: {}", path.display(), e);
                    } else {
                        added_count += 1;
                    }
                } else if path.is_dir() {
                    if let Err(e) = queue.add_folder(path) {
                        tracing::warn!("添加文件夹失败 {}: {}", path.display(), e);
                    } else {
                        added_count += 1;
                    }
                }
            }

            if added_count > 0 || !queue.too_large.is_empty() {
                // 显示预览对话框，而不是直接上传
                self.dialogs.upload_preview = Some(crate::ui::UploadPreviewDialog::new(queue));
            }
        }
    }

    fn poll_async_results(&mut self) {
        // 连接结果
        if let Some(result) = self
            .async_handlers
            .poll_connect(self.misc.i18n.error_task_aborted())
            && self.handlers.handle_connect_result(
                result,
                &mut self.connection,
                &mut self.misc,
                &mut self.dialogs,
            )
        {
            self.refresh_files();
        }

        // 文件加载结果
        if let Some(result) = self
            .async_handlers
            .poll_loader(self.misc.i18n.error_task_aborted())
        {
            self.handlers.handle_loader_result(
                result,
                &mut self.connection,
                &mut self.file_list,
                &mut self.misc,
                &mut self.dialogs,
                &mut self.async_handlers,
            );
        }

        // 本地文件扫描结果
        if let Some(scanned) = self.async_handlers.poll_local_scan() {
            self.handlers.handle_local_scan_result(
                scanned,
                &mut self.file_list,
                &self.connection,
                &mut self.dialogs,
            );
        }

        // 游戏扫描结果
        if let Some(result) = self
            .async_handlers
            .poll_scan_games(self.misc.i18n.error_task_aborted())
        {
            self.handlers.handle_scan_games_result(
                result,
                &mut self.game_library,
                &mut self.misc,
                &mut self.dialogs,
            );
        }

        // 上传进度
        while let Some(progress_data) = self.async_handlers.poll_upload_progress() {
            self.handlers
                .handle_upload_progress(progress_data, &mut self.dialogs);
        }

        // 上传结果
        if let Some(result) = self
            .async_handlers
            .poll_upload_result(self.misc.i18n.error_task_aborted())
        {
            self.handlers
                .handle_upload_result(result, &mut self.dialogs, &self.misc.i18n);
        }

        // Hash 检测结果
        self.handlers
            .poll_hash_results(&mut self.file_list, &mut self.dialogs);

        // 更新下载进度
        self.update_manager.poll_progress();

        // 更新下载结果
        if let Some(result) = self
            .async_handlers
            .poll_update_download(self.misc.i18n.error_task_aborted())
        {
            self.handlers.handle_update_download_result(
                result,
                &mut self.update_manager,
                &self.misc.i18n,
            );
        }

        // 备份进度
        if let Some(ref rx) = self.async_handlers.backup_progress_rx {
            while let Ok(progress) = rx.try_recv() {
                if let Some(ref mut dialog) = self.dialogs.backup_progress {
                    dialog.progress = progress;
                }
            }
        }

        // 备份结果
        if let Some(ref rx) = self.async_handlers.backup_rx
            && let Some(result) = finished(rx)
        {
            match (result, self.dialogs.backup_progress.as_mut()) {
                (Some(result), Some(dialog)) => dialog.set_result(result),
                (None, _) => {
                    self.dialogs.backup_progress = None;
                    self.dialogs.show_error(self.misc.i18n.error_task_aborted());
                }
                _ => {}
            }
            self.async_handlers.backup_rx = None;
            self.async_handlers.backup_progress_rx = None;
        }

        // 下载进度
        if let Some(ref rx) = self.async_handlers.download_progress_rx {
            while let Ok(progress) = rx.try_recv() {
                if let Some(ref mut dialog) = self.dialogs.download_progress {
                    dialog.progress = progress;
                }
            }
        }

        // 下载结果
        if let Some(ref rx) = self.async_handlers.download_rx
            && let Some(result) = finished(rx)
        {
            match (result, self.dialogs.download_progress.as_mut()) {
                (Some(result), Some(dialog)) => dialog.set_result(result),
                (None, _) => {
                    self.dialogs.download_progress = None;
                    self.dialogs.show_error(self.misc.i18n.error_task_aborted());
                }
                _ => {}
            }
            self.async_handlers.download_rx = None;
            self.async_handlers.download_progress_rx = None;
        }

        // Steam 重启状态
        if let Some(status) = self.async_handlers.poll_restart() {
            use crate::steam_process::RestartStatus;
            if self.game_library.account_switch_pending {
                match status {
                    RestartStatus::Success => {
                        self.game_library.account_switch_pending = false;
                        self.reload_for_logged_in_user();
                    }
                    RestartStatus::Error(msg) => {
                        // 显示真实原因，而不是通用的“手动添加调试参数”引导
                        self.game_library.account_switch_pending = false;
                        self.dialogs.guide_dialog = None;
                        self.dialogs.show_error(&msg);
                        return;
                    }
                    RestartStatus::Closing | RestartStatus::Starting => {}
                }
            }
            self.handlers
                .handle_restart_status(status, &mut self.dialogs, &self.misc.i18n);
        }
    }

    fn check_steam_connection(&mut self) {
        if self.connection.is_connected {
            // Steam 客户端自己的文件不经过 Worker，没有 Worker 不算断开
            let app_id = self.connection.app_id_input.trim().parse().unwrap_or(0);
            // 只用 try_lock：后台线程持锁时跳过本帧，不阻塞 UI
            if !crate::app_handlers::is_system_app_id(app_id)
                && let Ok(mut manager) = self.steam_manager.try_lock()
            {
                if !manager.is_connected() {
                    // Worker 已被终止（请求失败或进程退出）
                    drop(manager);
                    tracing::warn!("Steam Worker 已断开，重置连接状态");
                    self.connection.reset();
                    self.file_list.clear();
                    self.misc.quota_info = None;
                    self.misc.status_message = self.misc.i18n.error_worker_lost().to_string();
                    return;
                }

                let stale = self
                    .connection
                    .cloud_status_checked
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
                if stale {
                    self.connection.cloud_status = (
                        manager.is_cloud_enabled_for_account().ok(),
                        manager.is_cloud_enabled_for_app().ok(),
                    );
                    self.connection.cloud_status_checked = Some(std::time::Instant::now());
                }
            }

            // 检查超时（30秒）
            if !self.connection.remote_ready
                && self.file_list.is_refreshing
                && let Some(since) = self.connection.since_connected
                && since.elapsed() >= Duration::from_secs(30)
            {
                tracing::warn!("Steam API 加载超时，停止等待");
                self.file_list.is_refreshing = false;
                self.connection.remote_ready = true;
                self.async_handlers.loader_rx = None;
                self.misc.status_message = self.misc.i18n.error_load_timeout().to_string();
                self.file_list.load_error = Some(self.misc.i18n.error_load_timeout().to_string());
            }
        }
    }
}

// 后台任务结束了没有：Some(Some) 是结果，Some(None) 是没给结果就退出了
fn finished<T>(rx: &std::sync::mpsc::Receiver<T>) -> Option<Option<T>> {
    match rx.try_recv() {
        Ok(result) => Some(Some(result)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
    }
}

impl eframe::App for SteamCloudApp {
    fn on_exit(&mut self) {
        crate::cdp_client::close_owned_targets();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 动态更新窗口标题
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(
            self.misc.i18n.app_title().to_string(),
        ));

        // Steam 连接状态检查
        self.check_steam_connection();

        // 轮询所有异步结果
        self.poll_async_results();

        // 渲染顶部面板
        let top_event = egui::Panel::top("top_panel")
            .show(ui, |ui| {
                crate::ui::render_top_panel(
                    ui,
                    &mut self.dialogs,
                    &mut self.connection,
                    &mut self.game_library,
                    &self.file_list,
                    &mut self.async_handlers,
                    &mut self.misc,
                )
            })
            .inner;

        // 处理顶部面板事件
        match top_event {
            crate::ui::TopPanelEvent::ScanGames => self.scan_cloud_games(),
            crate::ui::TopPanelEvent::Connect => self.connect_to_steam(),
            crate::ui::TopPanelEvent::Disconnect => self.disconnect_from_steam(),
            crate::ui::TopPanelEvent::Refresh => {
                self.open_cloud_url();
                self.refresh_files();
            }
            crate::ui::TopPanelEvent::Restart => self.request_restart_steam(ui.ctx()),
            crate::ui::TopPanelEvent::None => {}
        }

        // 渲染底部面板
        let bottom_event = egui::Panel::bottom("bottom_panel")
            .show(ui, |ui| {
                crate::ui::render_bottom_panel(
                    ui,
                    &self.connection,
                    &mut self.file_list,
                    &self.misc,
                    &self.game_library,
                )
            })
            .inner;

        // 处理底部面板事件
        match bottom_event {
            crate::ui::BottomPanelEvent::SelectAll => {
                self.file_list.selected_files =
                    crate::ui::select_all_files(&self.file_list.visible_files);
            }
            crate::ui::BottomPanelEvent::InvertSelection => {
                self.file_list.selected_files = crate::ui::invert_file_selection(
                    &self.file_list.selected_files,
                    &self.file_list.visible_files,
                );
            }
            crate::ui::BottomPanelEvent::ClearSelection => {
                self.file_list.selected_files = crate::ui::clear_file_selection();
            }
            crate::ui::BottomPanelEvent::Download => self.download(),
            crate::ui::BottomPanelEvent::Upload => self.upload(),
            crate::ui::BottomPanelEvent::Delete => {
                self.dialogs.pending_removal = Some(crate::ui::FileRemoval::Delete);
            }
            crate::ui::BottomPanelEvent::Forget => {
                self.dialogs.pending_removal = Some(crate::ui::FileRemoval::Forget);
            }
            crate::ui::BottomPanelEvent::SyncToCloud => self.sync_to_cloud(),
            crate::ui::BottomPanelEvent::CompareFiles => self.compare_files(),
            crate::ui::BottomPanelEvent::ToggleCloud => {
                if let Ok(mut manager) = self.steam_manager.try_lock()
                    && let Ok(enabled) = manager.is_cloud_enabled_for_app()
                {
                    let _ = manager.set_cloud_enabled_for_app(!enabled);
                }
                self.connection.cloud_status_checked = None;
            }
            crate::ui::BottomPanelEvent::ShowAppInfo(app_id) => {
                self.show_appinfo(app_id);
            }
            crate::ui::BottomPanelEvent::ShowSymlinkManager(app_id) => {
                self.show_symlink_manager(app_id);
            }
            crate::ui::BottomPanelEvent::None => {}
        }

        // 渲染中心面板
        egui::CentralPanel::default().show(ui, |ui| {
            if self.connection.is_connected && self.connection.remote_ready {
                let ctx = ui.ctx().clone();
                self.handle_file_drop(&ctx, ui);
            }

            if crate::ui::render_center_panel(ui, &self.connection, &mut self.file_list, &self.misc)
            {
                self.refresh_files();
            }
        });

        // 打开文件夹失败时弹窗
        if let Some(path) = self.file_list.open_folder_error.take() {
            self.dialogs
                .show_error(&self.misc.i18n.folder_not_exist(&path));
        }

        if self.dialogs.show_error
            && crate::ui::draw_error_window(
                ui.ctx(),
                &mut self.dialogs.show_error,
                &self.dialogs.error_message,
                &self.misc.i18n,
            )
        {
            self.dialogs.show_error = false;
        }

        if self.dialogs.show_result
            && crate::ui::draw_result_window(
                ui.ctx(),
                &mut self.dialogs.show_result,
                &self.dialogs.result_message,
                &self.misc.i18n,
            )
        {
            self.dialogs.show_result = false;
        }

        // AppInfo 对话框
        if let Some(ref mut dialog) = self.dialogs.appinfo_dialog {
            match crate::ui::draw_appinfo_dialog(ui.ctx(), dialog, &self.misc.i18n) {
                crate::ui::AppInfoDialogAction::Close => {
                    self.dialogs.appinfo_dialog = None;
                }
                crate::ui::AppInfoDialogAction::InjectFullConfig => {
                    self.inject_full_ufs_config();
                }
                crate::ui::AppInfoDialogAction::SaveGameConfig => {
                    self.save_game_config();
                }
                crate::ui::AppInfoDialogAction::ClearGameConfig => {
                    self.clear_game_config();
                }
                crate::ui::AppInfoDialogAction::RestartSteam => {
                    self.request_restart_steam(ui.ctx());
                }

                crate::ui::AppInfoDialogAction::RefreshConfig => {
                    self.refresh_appinfo_config();
                }
                crate::ui::AppInfoDialogAction::None => {}
            }
        }

        // Symlink 管理对话框
        let mut close_symlink_dialog = false;
        if let Some(ref mut dialog) = self.dialogs.symlink_dialog {
            let _action = dialog.draw(ui.ctx(), &self.misc.i18n);
            if !dialog.show {
                close_symlink_dialog = true;
            }
        }
        if close_symlink_dialog {
            self.dialogs.symlink_dialog = None;
        }

        if self.game_library.show_game_selector {
            let (selected_app_id, refresh_clicked) = crate::ui::draw_game_selector_window(
                ui.ctx(),
                &mut self.game_library.show_game_selector,
                &self.game_library.cloud_games,
                self.game_library.is_scanning_games,
                self.game_library.vdf_count,
                self.game_library.cdp_count,
                &self.misc.i18n,
            );
            if let Some(app_id) = selected_app_id.filter(|_| !self.connection.is_connecting) {
                self.connection.app_id_input = app_id.to_string();
                self.game_library.show_game_selector = false;
                self.connect_to_steam();
            }
            if refresh_clicked {
                tracing::info!("用户点击刷新游戏库");
                self.scan_cloud_games();
            }
        }

        // 绘制引导对话框
        let mut close_dialog = false;
        if let Some(dialog) = &mut self.dialogs.guide_dialog {
            let action = dialog.draw(ui.ctx(), &self.misc.i18n);
            match action {
                crate::ui::GuideDialogAction::Confirm => {
                    tracing::info!("用户确认引导对话框");
                    close_dialog = true;
                }
                crate::ui::GuideDialogAction::None => {}
            }
            if !dialog.show {
                close_dialog = true;
            }
        }
        if close_dialog {
            self.dialogs.guide_dialog = None;
        }

        // 用户切换对话框
        if self.game_library.show_user_selector {
            if self.game_library.all_users.is_empty()
                && let Ok(parser) = VdfParser::new()
            {
                self.game_library.all_users = crate::user_manager::get_all_users_info(
                    parser.get_steam_path(),
                    parser.get_user_id(),
                )
                .unwrap_or_default();
            }

            let selected_user_id = crate::ui::draw_user_selector_window(
                ui.ctx(),
                &mut self.game_library.show_user_selector,
                &self.game_library.all_users,
                &self.misc.i18n,
            );
            if let Some(user_id) = selected_user_id {
                self.game_library.show_user_selector = false;
                self.game_library.switch_confirm_user = Some(user_id);
            }
        }

        // 切换账号会关闭 Steam（以及正在运行的游戏），先确认
        if let Some(user_id) = self.game_library.switch_confirm_user.clone() {
            let label = self
                .game_library
                .all_users
                .iter()
                .find(|u| u.user_id == user_id)
                .and_then(|u| u.persona_name.clone())
                .unwrap_or_else(|| user_id.clone());
            match crate::ui::draw_switch_account_confirm(ui.ctx(), &label, &self.misc.i18n) {
                Some(true) => {
                    self.game_library.switch_confirm_user = None;
                    self.switch_steam_account(ui.ctx(), user_id);
                }
                Some(false) => self.game_library.switch_confirm_user = None,
                None => {}
            }
        }

        // 更新下载完成：安装会退出程序，先问
        if matches!(
            self.update_manager.status(),
            crate::update::UpdateStatus::ReadyToInstall(_)
        ) && !self.dialogs.update_install_postponed
        {
            let busy = self.dialogs.upload_progress.is_some()
                || self.dialogs.backup_progress.is_some()
                || self.dialogs.download_progress.is_some();
            match crate::ui::draw_update_ready_confirm(ui.ctx(), busy, &self.misc.i18n) {
                Some(true) => self.install_downloaded_update(),
                Some(false) => self.dialogs.update_install_postponed = true,
                None => {}
            }
        }

        if self.dialogs.confirm_restart_steam {
            match crate::ui::draw_restart_steam_confirm(ui.ctx(), &self.misc.i18n) {
                Some(true) => {
                    self.dialogs.confirm_restart_steam = false;
                    self.restart_steam_now(ui.ctx());
                }
                Some(false) => self.dialogs.confirm_restart_steam = false,
                None => {}
            }
        }

        // 删除和移出云端：执行前确认
        if let Some(removal) = self.dialogs.pending_removal {
            let files: Vec<&crate::cloud_file::CloudFile> = self
                .file_list
                .selected_files
                .iter()
                .filter_map(|&i| self.file_list.files.get(i))
                .collect();
            match crate::ui::draw_file_removal_confirm(ui.ctx(), removal, &files, &self.misc.i18n) {
                Some(true) => {
                    self.dialogs.pending_removal = None;
                    match removal {
                        crate::ui::FileRemoval::Delete => self.delete(),
                        crate::ui::FileRemoval::Forget => self.forget(),
                    }
                }
                Some(false) => self.dialogs.pending_removal = None,
                None => {}
            }
        }

        // 上传预览对话框
        if let Some(preview) = &mut self.dialogs.upload_preview {
            match preview.draw(ui.ctx(), &self.misc.i18n) {
                crate::ui::UploadAction::Confirm => {
                    // 开始上传
                    if let Some(preview) = self.dialogs.upload_preview.take() {
                        self.upload_start(preview.queue);
                    }
                }
                crate::ui::UploadAction::Cancel => {
                    self.dialogs.upload_preview = None;
                }
                crate::ui::UploadAction::None => {}
            }
        }

        // 上传进度对话框
        if let Some(progress) = &mut self.dialogs.upload_progress {
            progress.draw(ui.ctx(), &self.misc.i18n);
            if !progress.show {
                self.dialogs.upload_progress = None;
            }
        }

        // 上传完成对话框
        if let Some(complete) = &mut self.dialogs.upload_complete
            && complete.draw(ui.ctx(), &self.misc.i18n)
        {
            self.dialogs.upload_complete = None;
            self.refresh_files();
        }

        // 文件对比对话框（只读信息展示）
        if let crate::ui::ConflictDialogEvent::RetryHashCheck(filename) =
            crate::ui::draw_conflict_dialog(
                ui.ctx(),
                &mut self.dialogs.conflict_dialog,
                &self.misc.i18n,
            )
        {
            let app_id = self.connection.app_id_input.parse::<u32>().unwrap_or(0);
            self.handlers.retry_hash_check(
                &filename,
                &mut self.file_list,
                &mut self.dialogs,
                app_id,
            );
        }

        let was_showing_settings = self.dialogs.show_settings;
        if self.dialogs.show_settings
            && let Some(release) = crate::ui::draw_settings_window(
                ui.ctx(),
                &mut self.dialogs.show_settings,
                &mut self.dialogs.settings_state,
                &mut self.update_manager,
                &self.misc.i18n,
            )
        {
            // 启动异步下载
            let rx = self.update_manager.start_download(&release);
            self.async_handlers.update_download_rx = Some(rx);
        }

        if std::mem::take(&mut self.dialogs.settings_state.install_update_requested) {
            self.install_downloaded_update();
        }

        if let Some(lang) = self.dialogs.settings_state.language_selection.take() {
            self.misc.i18n.set_language(lang);
            crate::i18n::set_error_language(lang);
            if self.connection.is_connected && self.connection.remote_ready {
                self.misc.status_message = self
                    .misc
                    .i18n
                    .status_files_loaded(self.file_list.files.len());
            } else if !self.connection.is_connecting {
                self.misc.status_message = self.misc.i18n.status_enter_app_id().to_string();
            }
            if let Err(e) = crate::config::update_config(|config| {
                config.appearance.language = lang.to_config().to_string();
            }) {
                tracing::error!("保存语言设置失败: {}", e);
            }
        }

        // 关闭设置窗口时，如果是 NoUpdate 状态则重置为 Idle
        if was_showing_settings
            && !self.dialogs.show_settings
            && matches!(
                self.update_manager.status(),
                crate::update::UpdateStatus::NoUpdate
            )
        {
            self.update_manager.reset();
        }

        // 备份对话框
        if self.dialogs.show_backup && self.transfer_running() {
            self.dialogs.show_backup = false;
        }
        if self.dialogs.show_backup && self.dialogs.backup_preview.is_none() {
            // 创建备份预览对话框
            let app_id = self.connection.app_id_input.parse::<u32>().unwrap_or(0);
            let game_name = self
                .game_library
                .cloud_games
                .iter()
                .find(|g| g.app_id == app_id)
                .and_then(|g| g.game_name.clone())
                .unwrap_or_else(|| format!("Game {}", app_id));

            self.dialogs.backup_preview = Some(crate::ui::BackupPreviewDialog::new(
                app_id,
                game_name,
                self.file_list.files.clone(),
                self.file_list.local_save_paths.clone(),
            ));
            self.dialogs.show_backup = false;
        }

        // 绘制备份预览对话框
        if let Some(ref mut preview) = self.dialogs.backup_preview {
            let action = preview.draw(ui.ctx(), &self.misc.i18n);
            match action {
                crate::ui::BackupAction::StartBackup => {
                    // 开始备份
                    let app_id = preview.app_id;
                    let game_name = preview.game_name.clone();
                    let files = preview.files.clone();
                    let local_save_paths = preview.local_save_paths.clone();
                    self.dialogs.backup_preview = None;

                    // 启动备份任务
                    self.handlers.start_backup(
                        app_id,
                        game_name,
                        files,
                        local_save_paths,
                        &mut self.dialogs,
                        &mut self.async_handlers,
                    );
                }
                crate::ui::BackupAction::Cancel => {
                    self.dialogs.backup_preview = None;
                }
                crate::ui::BackupAction::OpenBackupDir => {
                    if let Ok(manager) = crate::backup::BackupManager::new() {
                        let _ = manager.open_backup_dir();
                    }
                }
                crate::ui::BackupAction::None => {}
            }
        }

        // 绘制备份进度对话框
        if let Some(ref mut progress_dialog) = self.dialogs.backup_progress {
            match progress_dialog.draw(ui.ctx(), &self.misc.i18n) {
                crate::ui::ProgressAction::Cancel => {
                    self.async_handlers.cancel_backup();
                }
                crate::ui::ProgressAction::Close => {
                    self.dialogs.backup_progress = None;
                    self.async_handlers.backup_progress_rx = None;
                    self.async_handlers.backup_cancel = None;
                }
                crate::ui::ProgressAction::None => {}
            }
        }

        // 绘制下载进度对话框
        if let Some(ref mut progress_dialog) = self.dialogs.download_progress {
            match progress_dialog.draw(ui.ctx(), &self.misc.i18n) {
                crate::ui::ProgressAction::Cancel => {
                    self.async_handlers.cancel_download();
                }
                crate::ui::ProgressAction::Close => {
                    self.dialogs.download_progress = None;
                    self.async_handlers.download_progress_rx = None;
                    self.async_handlers.download_cancel = None;
                }
                crate::ui::ProgressAction::None => {}
            }
        }

        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
}

// Steam Worker 是带 --steam-worker 参数的本程序
fn worker_program() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_else(|e| {
        tracing::error!("无法获取程序路径，Steam Worker 将无法启动: {}", e);
        std::path::PathBuf::new()
    })
}
