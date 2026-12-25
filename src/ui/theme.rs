use egui::Color32;

// 主题模式
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ThemeMode {
    // 浅色主题
    Light,
    // 深色主题
    Dark,
    // 跟随系统
    #[default]
    System,
}

impl ThemeMode {
    // 获取所有主题模式
    pub fn all() -> &'static [ThemeMode] {
        &[ThemeMode::Dark, ThemeMode::Light, ThemeMode::System]
    }

    pub fn from_config(value: &str) -> Self {
        match value {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        }
    }

    pub fn to_config(self) -> &'static str {
        match self {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
            ThemeMode::System => "system",
        }
    }

    // 获取显示名称
    pub fn display_name(&self, i18n: &crate::i18n::I18n) -> &'static str {
        match self {
            ThemeMode::Light => i18n.theme_light(),
            ThemeMode::Dark => i18n.theme_dark(),
            ThemeMode::System => i18n.theme_system(),
        }
    }
}

// 判断当前是否为深色模式
pub fn is_dark_mode(ctx: &egui::Context) -> bool {
    ctx.global_style().visuals.dark_mode
}

// 应用主题到 egui Context。跟随系统时，系统切换深浅色会实时生效
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    ctx.set_theme(match mode {
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::System => egui::ThemePreference::System,
    });
}

// 获取适合当前主题的强调色（Steam Blue）
pub fn accent_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(102, 192, 244) // Steam Blue
    } else {
        Color32::from_rgb(0, 100, 160) // Darker blue for light mode
    }
}

// 获取适合当前主题的成功/已同步颜色（绿色）
pub fn success_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(46, 160, 67) // Slightly darker green
    } else {
        Color32::from_rgb(30, 100, 40) // Much darker green for light mode
    }
}

// 获取适合当前主题的警告颜色（黄/橙色）
pub fn warning_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(230, 160, 0) // Darker amber
    } else {
        Color32::from_rgb(160, 100, 0) // Much darker amber for light mode
    }
}

// 获取适合当前主题的错误颜色（红色）
pub fn error_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(220, 80, 80) // Red
    } else {
        Color32::from_rgb(180, 40, 40) // Darker red for light mode
    }
}

// 获取适合当前主题的信息颜色（蓝色）
pub fn info_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(80, 160, 220) // Blue
    } else {
        Color32::from_rgb(20, 100, 180) // Darker blue for light mode
    }
}

// 获取适合当前主题的同步状态颜色（云图标 - 仅云端）
pub fn cloud_only_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(200, 180, 100) // Darker khaki
    } else {
        Color32::from_rgb(140, 120, 30) // Much darker for light mode
    }
}

// 获取适合当前主题的次要/禁用颜色（灰色）
pub fn muted_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(120, 120, 120)
    } else {
        Color32::from_rgb(100, 100, 100)
    }
}

// 获取适合当前主题的本地存在标记颜色（深绿色勾号）
pub fn local_exists_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(0, 180, 80) // Bright green
    } else {
        Color32::from_rgb(0, 120, 50) // Darker green
    }
}

// 获取适合当前主题的云端存在标记颜色（深蓝色勾号）
pub fn cloud_exists_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(0, 150, 220) // Blue
    } else {
        Color32::from_rgb(0, 100, 170) // Darker blue
    }
}

// 获取适合当前主题的"已安装"标签颜色
pub fn installed_color(ctx: &egui::Context) -> Color32 {
    if is_dark_mode(ctx) {
        Color32::from_rgb(0, 180, 80)
    } else {
        Color32::from_rgb(0, 130, 50)
    }
}

// 获取主要按钮文字颜色（白色）
pub fn primary_button_text_color(_ctx: &egui::Context) -> Color32 {
    Color32::WHITE
}

// 获取透明颜色
pub fn transparent_color() -> Color32 {
    Color32::TRANSPARENT
}

#[cfg(test)]
mod tests {
    use super::ThemeMode;

    #[test]
    fn every_theme_mode_survives_a_restart() {
        for mode in ThemeMode::all() {
            assert_eq!(ThemeMode::from_config(mode.to_config()), *mode);
        }
    }
}
