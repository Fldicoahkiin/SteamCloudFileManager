use crate::game_scanner::CloudGameInfo;
use crate::i18n::I18n;
use crate::icons;
use crate::vdf_parser::UserInfo;
use egui;

pub fn draw_game_selector_window(
    ctx: &egui::Context,
    show: &mut bool,
    games: &[CloudGameInfo],
    is_scanning: bool,
    vdf_count: usize,
    cdp_count: usize,
    i18n: &I18n,
) -> (Option<u32>, bool) {
    let mut selected_app_id = None;
    let mut refresh_clicked = false;

    egui::Window::new(i18n.select_game_title())
        .open(show)
        .resizable(true)
        .default_size([600.0, 500.0])
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            if is_scanning && games.is_empty() {
                // 扫描中且没有游戏，显示居中的加载提示
                let rect = ui.available_rect_before_wrap();
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(rect).layout(
                        egui::Layout::top_down(egui::Align::Center)
                            .with_main_align(egui::Align::Center),
                    ),
                    |ui| {
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(i18n.scanning_games());
                    },
                );
            } else if games.is_empty() {
                let rect = ui.available_rect_before_wrap();
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(rect).layout(
                        egui::Layout::top_down(egui::Align::Center)
                            .with_main_align(egui::Align::Center),
                    ),
                    |ui| {
                        ui.label(i18n.no_cloud_games_found());
                    },
                );
            } else {
                ui.horizontal(|ui| {
                    ui.heading(i18n.games_with_cloud(games.len()));
                    // 显示 VDF/CDP 数量
                    ui.label(
                        egui::RichText::new(format!("(VDF: {} | CDP: {})", vdf_count, cdp_count))
                            .color(crate::ui::theme::muted_color(ui.ctx())),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // 刷新按钮
                        if ui
                            .add_enabled(!is_scanning, egui::Button::new(i18n.refresh()))
                            .clicked()
                        {
                            refresh_clicked = true;
                        }
                        // 扫描中显示 spinner
                        if is_scanning {
                            ui.spinner();
                        }
                    });
                });
                ui.add_space(10.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for game in games {
                        if let Some(app_id) = draw_game_item(ui, game, i18n) {
                            selected_app_id = Some(app_id);
                        }
                        ui.add_space(5.0);
                    }
                });
            }
        });

    (selected_app_id, refresh_clicked)
}

// 绘制单个游戏项
fn draw_game_item(ui: &mut egui::Ui, game: &CloudGameInfo, i18n: &I18n) -> Option<u32> {
    let mut clicked = false;

    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                // 游戏名称和状态
                ui.horizontal(|ui| {
                    if let Some(name) = &game.game_name {
                        ui.strong(name);
                    } else {
                        ui.strong(format!("App ID: {}", game.app_id));
                    }

                    if game.is_installed {
                        ui.colored_label(
                            crate::ui::theme::installed_color(ui.ctx()),
                            i18n.installed(),
                        );
                    } else {
                        ui.colored_label(
                            crate::ui::theme::muted_color(ui.ctx()),
                            i18n.not_installed(),
                        );
                    }
                });

                // App ID（如果有游戏名）
                if game.game_name.is_some() {
                    ui.label(format!("App ID: {}", game.app_id));
                }

                // 文件信息
                let file_info = i18n.game_file_info(
                    game.file_count,
                    &crate::file_manager::format_size(game.total_size),
                );
                ui.label(file_info);

                // 安装目录
                if let Some(dir) = &game.install_dir {
                    ui.label(i18n.install_dir_label(dir));
                }

                // 标签
                if !game.categories.is_empty() {
                    ui.label(i18n.tags_label(&game.categories.join(", ")));
                }

                // 游戏时间
                if let Some(playtime) = game.playtime {
                    let hours = playtime as f64 / 60.0;
                    ui.label(i18n.playtime_label(hours));
                }

                // 最后运行时间
                if let Some(last_played) = game.last_played
                    && last_played > 0
                {
                    use chrono::{DateTime, Local};
                    use std::time::{Duration, UNIX_EPOCH};
                    let dt = UNIX_EPOCH + Duration::from_secs(last_played as u64);
                    let local: DateTime<Local> = dt.into();
                    ui.label(i18n.last_played_label(&local.format("%Y-%m-%d %H:%M").to_string()));
                }
            });

            // 选择按钮
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(i18n.select_button()).clicked() {
                    clicked = true;
                }
            });
        });
    });

    if clicked { Some(game.app_id) } else { None }
}

// 绘制用户选择器窗口
pub fn draw_user_selector_window(
    ctx: &egui::Context,
    show: &mut bool,
    users: &[UserInfo],
    i18n: &I18n,
) -> Option<String> {
    let mut selected_user_id = None;

    egui::Window::new(i18n.select_user())
        .open(show)
        .resizable(true)
        .default_size([400.0, 300.0])
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.heading(i18n.steam_users(users.len()));
            ui.add_space(10.0);

            egui::ScrollArea::vertical().show(ui, |ui| {
                for user in users {
                    if let Some(user_id) = draw_user_item(ui, user, i18n) {
                        selected_user_id = Some(user_id);
                    }
                    ui.add_space(5.0);
                }
            });
        });

    selected_user_id
}

// 绘制单个用户项
fn draw_user_item(ui: &mut egui::Ui, user: &UserInfo, i18n: &I18n) -> Option<String> {
    let mut clicked = false;

    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                if let Some(name) = &user.persona_name {
                    ui.strong(name);
                    ui.label(format!("ID: {}", user.user_id));
                } else {
                    ui.strong(format!("{}: {}", i18n.user_id(), user.user_id));
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if user.is_current {
                    ui.label(format!("{} {}", icons::CHECK, i18n.current_user()));
                } else if ui.button(i18n.switch()).clicked() {
                    clicked = true;
                }
            });
        });
    });

    if clicked {
        Some(user.user_id.clone())
    } else {
        None
    }
}

// 切换账号确认窗口：Some(true) 确认，Some(false) 取消，None 尚未选择
pub fn draw_switch_account_confirm(
    ctx: &egui::Context,
    account_label: &str,
    i18n: &I18n,
) -> Option<bool> {
    let mut choice = None;
    let mut open = true;

    egui::Window::new(i18n.switch_account_confirm_title())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.label(i18n.switch_account_confirm_message(account_label));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button(i18n.ok()).clicked() {
                    choice = Some(true);
                }
                if ui.button(i18n.cancel()).clicked() {
                    choice = Some(false);
                }
            });
        });

    if !open { Some(false) } else { choice }
}

// 删除或移出云端，执行前确认
#[derive(Clone, Copy)]
pub enum FileRemoval {
    Delete,
    Forget,
}

pub fn draw_file_removal_confirm(
    ctx: &egui::Context,
    removal: FileRemoval,
    files: &[&crate::cloud_file::CloudFile],
    i18n: &I18n,
) -> Option<bool> {
    let in_cloud = files.iter().filter(|f| f.is_persisted).count();
    let local = files.iter().filter(|f| f.exists).count();
    let (title, cloud_line, local_line, confirm_label) = match removal {
        FileRemoval::Delete => (
            i18n.delete_confirm_title(files.len()),
            i18n.removal_cloud_delete(in_cloud),
            i18n.removal_local_delete(local),
            i18n.delete(),
        ),
        FileRemoval::Forget => (
            i18n.forget_confirm_title(in_cloud),
            i18n.removal_cloud_forget(in_cloud),
            i18n.removal_local_kept(),
            i18n.forget(),
        ),
    };

    let mut choice = None;
    let modal = egui::Modal::new(egui::Id::unique("file_removal_confirm")).show(ctx, |ui| {
        ui.set_max_width(480.0);
        ui.heading(title);
        ui.add_space(8.0);
        ui.label(cloud_line);
        ui.label(local_line);
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(200.0)
            .show(ui, |ui| {
                for file in files {
                    ui.monospace(&file.name);
                }
            });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let confirm =
                egui::Button::new(egui::RichText::new(confirm_label).color(egui::Color32::WHITE))
                    .fill(crate::ui::theme::error_color(ui.ctx()));
            if ui.add(confirm).clicked() {
                choice = Some(true);
            }
            if ui.button(i18n.cancel()).clicked() {
                choice = Some(false);
            }
        });
    });

    if modal.should_close() {
        Some(false)
    } else {
        choice
    }
}

pub fn draw_restart_steam_confirm(ctx: &egui::Context, i18n: &I18n) -> Option<bool> {
    let mut choice = None;
    let modal = egui::Modal::new(egui::Id::unique("restart_steam_confirm")).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.heading(i18n.restart_steam_confirm_title());
        ui.add_space(8.0);
        ui.label(i18n.restart_steam_confirm_message());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(i18n.restart_steam_confirm_title()).clicked() {
                choice = Some(true);
            }
            if ui.button(i18n.cancel()).clicked() {
                choice = Some(false);
            }
        });
    });

    if modal.should_close() {
        Some(false)
    } else {
        choice
    }
}

pub fn draw_update_ready_confirm(ctx: &egui::Context, busy: bool, i18n: &I18n) -> Option<bool> {
    let mut choice = None;
    let modal = egui::Modal::new(egui::Id::unique("update_ready_confirm")).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.heading(i18n.update_ready_title());
        ui.add_space(8.0);
        ui.label(i18n.update_ready_message());
        if busy {
            ui.label(i18n.update_ready_busy());
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(i18n.restart_now()).clicked() {
                choice = Some(true);
            }
            if ui.button(i18n.later()).clicked() {
                choice = Some(false);
            }
        });
    });

    if modal.should_close() {
        Some(false)
    } else {
        choice
    }
}

// 绘制错误窗口
pub fn draw_error_window(
    ctx: &egui::Context,
    show: &mut bool,
    error_message: &str,
    i18n: &I18n,
) -> bool {
    let mut confirmed = false;

    egui::Window::new(i18n.error_title())
        .open(show)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .max_height(400.0)
                .show(ui, |ui| {
                    ui.label(error_message);
                });
            ui.add_space(12.0);
            if ui.button(i18n.ok()).clicked() {
                confirmed = true;
            }
        });

    confirmed
}

// 绘制结果窗口（用于展示操作成功或部分成功的详细信息）
pub fn draw_result_window(
    ctx: &egui::Context,
    show: &mut bool,
    message: &str,
    i18n: &I18n,
) -> bool {
    let mut confirmed = false;

    egui::Window::new(i18n.operation_result_title())
        .open(show)
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_size([500.0, 300.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .max_height(400.0)
                .show(ui, |ui| {
                    ui.label(message);
                });
            ui.add_space(12.0);
            if ui.button(i18n.ok()).clicked() {
                confirmed = true;
            }
        });

    confirmed
}
