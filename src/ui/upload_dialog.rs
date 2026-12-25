use crate::file_manager::{UploadQueue, format_size};
use crate::i18n::I18n;
use crate::icons;
use egui::RichText;

// 上传对话框的操作结果
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UploadAction {
    None,
    Confirm, // 确认上传
    Cancel,  // 取消
}

// 文件预览对话框
pub struct UploadPreviewDialog {
    pub queue: UploadQueue,
    pub show: bool,
    // 编辑状态：(任务索引, 编辑中的路径)
    editing_index: Option<usize>,
    editing_path: String,
}

impl UploadPreviewDialog {
    pub fn new(queue: UploadQueue) -> Self {
        Self {
            queue,
            show: true,
            editing_index: None,
            editing_path: String::new(),
        }
    }

    pub fn draw(&mut self, ctx: &egui::Context, i18n: &I18n) -> UploadAction {
        let mut action = UploadAction::None;

        if !self.show {
            return action;
        }

        egui::Window::new(i18n.prepare_upload())
            .resizable(true)
            .collapsible(false)
            .min_width(600.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // 统计信息
                let total_files = self.queue.total_files();
                let total_size = self.queue.total_size();

                ui.horizontal(|ui| {
                    ui.label(RichText::new(i18n.will_upload_files(total_files)).strong());
                    ui.label(" | ");
                    ui.label(i18n.total_size_label(&format_size(total_size)));
                });

                ui.add_space(8.0);

                // 操作按钮 - 添加文件/文件夹
                ui.horizontal(|ui| {
                    if ui.button(i18n.add_files()).clicked()
                        && let Some(paths) = rfd::FileDialog::new().pick_files()
                    {
                        for path in paths {
                            if let Err(e) = self.queue.add_file(path.clone()) {
                                tracing::warn!("添加文件失败 {}: {}", path.display(), e);
                            }
                        }
                    }

                    if ui.button(i18n.add_folder()).clicked()
                        && let Some(folder) = rfd::FileDialog::new().pick_folder()
                        && let Err(e) = self.queue.add_folder(&folder)
                    {
                        tracing::warn!("添加文件夹失败 {}: {}", folder.display(), e);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.queue.tasks.is_empty()
                            && ui
                                .button(
                                    RichText::new(i18n.clear_all())
                                        .color(crate::ui::theme::muted_color(ctx)),
                                )
                                .clicked()
                        {
                            self.queue.tasks.clear();
                            self.editing_index = None;
                            self.editing_path.clear();
                        }
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                // 文件列表
                if self.queue.tasks.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.label(
                            RichText::new(i18n.no_files_to_upload())
                                .color(crate::ui::theme::muted_color(ctx))
                                .size(14.0),
                        );
                        ui.add_space(40.0);
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(350.0)
                        .show(ui, |ui| {
                            self.draw_file_list(ui, i18n);
                        });
                }

                ui.add_space(8.0);

                if !self.queue.too_large.is_empty() {
                    ui.colored_label(
                        crate::ui::theme::warning_color(ctx),
                        i18n.upload_too_large(&self.queue.too_large.join(", ")),
                    );
                    ui.add_space(8.0);
                }

                // 警告信息
                if self.has_warnings() {
                    ui.colored_label(crate::ui::theme::warning_color(ctx), i18n.warning());
                    ui.label(i18n.overwrite_warning());
                    ui.add_space(8.0);
                }

                ui.separator();
                ui.add_space(8.0);

                // 操作按钮 - 取消/确认
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_upload = !self.queue.tasks.is_empty();

                        if ui
                            .add_enabled(can_upload, egui::Button::new(i18n.confirm_upload()))
                            .clicked()
                        {
                            // 正在编辑的路径也算数，不要求先点 ✓
                            self.apply_edited_path();
                            action = UploadAction::Confirm;
                            self.show = false;
                        }

                        ui.add_space(10.0);

                        if ui.button(i18n.cancel()).clicked() {
                            action = UploadAction::Cancel;
                            self.show = false;
                        }
                    });
                });
            });

        action
    }

    fn apply_edited_path(&mut self) {
        if let Some(index) = self.editing_index.take()
            && !self.editing_path.is_empty()
            && let Some(task) = self.queue.tasks.get_mut(index)
        {
            task.cloud_path = self.editing_path.clone();
        }
    }

    fn draw_file_list(&mut self, ui: &mut egui::Ui, i18n: &I18n) {
        let mut to_remove: Option<usize> = None;
        let mut path_edited = false;

        // 表头
        ui.horizontal(|ui| {
            ui.add_space(30.0); // 为删除按钮留空间
            ui.label(RichText::new(i18n.cloud_path()).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(i18n.size()).strong());
            });
        });
        ui.separator();

        for (index, task) in self.queue.tasks.iter().enumerate() {
            let is_editing = self.editing_index == Some(index);

            ui.horizontal(|ui| {
                // 删除按钮
                if ui
                    .button(
                        RichText::new(icons::CLOSE).color(crate::ui::theme::error_color(ui.ctx())),
                    )
                    .on_hover_text(i18n.remove_file())
                    .clicked()
                {
                    to_remove = Some(index);
                }

                // 云端路径
                if is_editing {
                    // 编辑模式：输入框 + 确认/取消按钮
                    let available_width = ui.available_width() - 80.0; // 留出大小显示空间
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.editing_path)
                            .desired_width(available_width - 60.0)
                            .hint_text(i18n.cloud_path()),
                    );

                    // 按 Enter 确认编辑
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        path_edited = true;
                    }

                    // 确认按钮
                    if ui.button(icons::CHECK).clicked() {
                        path_edited = true;
                    }

                    // 取消按钮
                    if ui.button(icons::CLOSE).clicked() {
                        self.editing_index = None;
                    }
                } else {
                    // 显示云端路径
                    let path_parts: Vec<&str> = task.cloud_path.split('/').collect();
                    let display_path = if path_parts.len() > 1 {
                        let folder = path_parts[..path_parts.len() - 1].join("/");
                        let filename = path_parts.last().unwrap();
                        format!(
                            "{} {} / {} {}",
                            icons::FOLDER,
                            folder,
                            icons::FILE,
                            filename
                        )
                    } else {
                        format!("{} {}", icons::FILE, task.cloud_path)
                    };

                    // 路径标签
                    let available_width = ui.available_width() - 125.0; // 留出大小和编辑按钮空间
                    let path_response = ui
                        .allocate_ui_with_layout(
                            egui::vec2(available_width, ui.spacing().interact_size.y),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(available_width);
                                ui.add(
                                    egui::Label::new(display_path)
                                        .wrap_mode(egui::TextWrapMode::Truncate)
                                        .sense(egui::Sense::click()),
                                )
                            },
                        )
                        .inner;

                    if path_response.clicked() {
                        self.editing_index = Some(index);
                        self.editing_path = task.cloud_path.clone();
                    }

                    path_response.on_hover_text(format!(
                        "{}: {}\n{}: {}",
                        i18n.cloud_path(),
                        task.cloud_path,
                        i18n.local_file(),
                        task.local_path.display()
                    ));

                    // 编辑按钮
                    if ui
                        .button(
                            RichText::new(icons::EDIT)
                                .color(crate::ui::theme::muted_color(ui.ctx())),
                        )
                        .on_hover_text(i18n.edit_path())
                        .clicked()
                    {
                        self.editing_index = Some(index);
                        self.editing_path = task.cloud_path.clone();
                    }
                }

                // 文件大小
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_size(task.size))
                            .color(crate::ui::theme::muted_color(ui.ctx())),
                    );
                });
            });

            ui.add_space(2.0);
        }

        if path_edited {
            self.apply_edited_path();
        }

        // 处理删除
        if let Some(index) = to_remove {
            self.queue.tasks.remove(index);
            // 如果删除的是正在编辑的项，取消编辑状态
            if self.editing_index == Some(index) {
                self.editing_index = None;
            } else if let Some(editing) = self.editing_index
                && editing > index
            {
                self.editing_index = Some(editing - 1);
            }
        }
    }

    fn has_warnings(&self) -> bool {
        // 有文件待上传时显示覆盖警告
        !self.queue.tasks.is_empty()
    }
}

// 上传进度对话框
pub struct UploadProgressDialog {
    pub show: bool,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub current_file: String,
    pub total_files: usize,
    pub finished_files: Vec<(String, bool)>, // 文件名和有没有传成功
}

impl UploadProgressDialog {
    pub fn new(total_files: usize, cancel: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        Self {
            show: true,
            cancel,
            current_file: String::new(),
            total_files,
            finished_files: Vec::new(),
        }
    }

    pub fn draw(&mut self, ctx: &egui::Context, i18n: &I18n) {
        if !self.show {
            return;
        }

        egui::Window::new(i18n.uploading_files())
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    // 进度条（蓝色主题）
                    let progress_color = crate::ui::theme::accent_color(ctx);
                    ui.add(
                        egui::ProgressBar::new(
                            self.finished_files.len() as f32 / self.total_files.max(1) as f32,
                        )
                        .fill(progress_color)
                        .show_percentage()
                        .animate(true),
                    );

                    ui.add_space(10.0);

                    // 当前文件
                    ui.label(i18n.uploading_file(&self.current_file));
                    ui.label(i18n.upload_progress(self.finished_files.len(), self.total_files));

                    ui.add_space(10.0);

                    // 已完成文件列表
                    egui::ScrollArea::vertical()
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for (file, uploaded) in &self.finished_files {
                                let icon = if *uploaded {
                                    icons::CHECK
                                } else {
                                    icons::CLOSE
                                };
                                ui.label(format!("{} {}", icon, file));
                            }
                            if !self.current_file.is_empty() {
                                ui.label(format!("{} {}", icons::HOURGLASS, self.current_file));
                            }
                        });

                    ui.add_space(10.0);

                    // 控制按钮
                    ui.horizontal(|ui| {
                        if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            ui.add_enabled(false, egui::Button::new(i18n.upload_cancelling()));
                        } else if ui
                            .button(format!("{} {}", icons::CLOSE, i18n.cancel()))
                            .clicked()
                        {
                            self.cancel
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    });
                });
            });
    }
}

// 上传完成对话框
pub struct UploadCompleteDialog {
    pub show: bool,
    pub success_count: usize,
    pub failed_count: usize,
    pub cancelled_count: usize,
    pub total_size: u64,
    pub elapsed_secs: u64,
    pub failed_files: Vec<(String, String)>,
}

impl UploadCompleteDialog {
    pub fn new(
        success_count: usize,
        failed_count: usize,
        cancelled_count: usize,
        total_size: u64,
        elapsed_secs: u64,
        failed_files: Vec<(String, String)>,
    ) -> Self {
        Self {
            show: true,
            success_count,
            failed_count,
            cancelled_count,
            total_size,
            elapsed_secs,
            failed_files,
        }
    }

    pub fn draw(&mut self, ctx: &egui::Context, i18n: &I18n) -> bool {
        let mut should_close = false;

        if !self.show {
            return should_close;
        }

        let title = if self.cancelled_count > 0 {
            i18n.upload_cancelled_title().to_string()
        } else if self.failed_count > 0 {
            i18n.upload_incomplete_title().to_string()
        } else {
            i18n.upload_complete()
        };
        egui::Window::new(title)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if self.success_count == 0 && self.failed_count == 0 {
                        ui.label(RichText::new(i18n.upload_cancelled_none()).size(16.0));
                    } else if self.failed_count == 0 {
                        ui.label(
                            RichText::new(i18n.upload_success(self.success_count))
                                .size(16.0)
                                .color(crate::ui::theme::success_color(ctx)),
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                i18n.upload_partial(self.success_count, self.failed_count),
                            )
                            .size(16.0)
                            .color(crate::ui::theme::warning_color(ctx)),
                        );
                    }

                    if self.cancelled_count > 0 {
                        ui.label(i18n.upload_cancelled_remaining(self.cancelled_count));
                    }

                    ui.add_space(10.0);

                    if self.success_count > 0 {
                        ui.label(i18n.total_size_label(&format_size(self.total_size)));
                        ui.label(i18n.elapsed_time(self.elapsed_secs));
                    }

                    if self.success_count > 0 && self.elapsed_secs > 0 {
                        let speed = self.total_size as f64 / self.elapsed_secs as f64;
                        ui.label(i18n.avg_speed(&format_size(speed as u64)));
                    }

                    ui.add_space(10.0);

                    // 显示失败文件列表
                    if self.failed_count > 0 {
                        ui.separator();
                        ui.label(
                            RichText::new(i18n.failed_files())
                                .color(crate::ui::theme::error_color(ctx)),
                        );

                        egui::ScrollArea::vertical()
                            .max_height(150.0)
                            .show(ui, |ui| {
                                for (filename, error) in &self.failed_files {
                                    ui.horizontal(|ui| {
                                        ui.label(icons::CLOSE);
                                        ui.label(
                                            RichText::new(filename)
                                                .color(crate::ui::theme::muted_color(ctx)),
                                        );
                                    });
                                    ui.label(
                                        RichText::new(i18n.reason(error))
                                            .size(12.0)
                                            .color(crate::ui::theme::muted_color(ctx)),
                                    );
                                    ui.add_space(5.0);
                                }
                            });
                    }

                    ui.add_space(10.0);

                    if ui.button(i18n.ok()).clicked() {
                        self.show = false;
                        should_close = true;
                    }
                });
            });

        should_close
    }
}
