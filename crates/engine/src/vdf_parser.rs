use crate::language::say;
use anyhow::{Result, anyhow};
use byteorder::{LittleEndian, ReadBytesExt};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Once;

#[derive(Clone)]
pub struct VdfParser {
    steam_path: PathBuf,
    user_id: String,
}

#[derive(Debug, Clone)]
pub struct VdfFileEntry {
    pub filename: String,
    pub root: u32,
    pub size: u64,
    pub timestamp: i64,
    pub sha: String,
    /// 云端版本的时间，Unix 秒；从没上传过时为 0。
    pub remote_time: i64,
    pub sync_state: i32,
    // SteamDatabase ECloudStoragePersistState: 0=Persisted, 1=Forgotten, 2=Deleted
    pub persist_state: i32,
}

// syncstate 的取值，见 docs/steam-cloud/file-formats.md
const NOT_DOWNLOADED: i32 = 2;
const CHANGED_LOCALLY: i32 = 3;
const CONFLICT: i32 = 4;

impl VdfFileEntry {
    /// 云端是否有这个文件。
    /// 判断偏向“有”：误判为已在云端最多跳过一次同步，误判为仅本地会诱导用户覆盖存档。
    pub fn has_cloud_copy(&self) -> bool {
        match self.sync_state {
            // 云端有本地没有的新版本，本地删没删都一样
            CONFLICT => true,
            // persiststate 非 0：已移出或已删除
            _ if self.persist_state != 0 => false,
            NOT_DOWNLOADED => true,
            CHANGED_LOCALLY => self.remote_time != 0,
            1 => true,
            _ => self.sha.chars().any(|c| c != '0'),
        }
    }

    /// 本地改过还没上传。
    pub fn is_changed_locally(&self) -> bool {
        matches!(self.sync_state, CHANGED_LOCALLY | CONFLICT)
    }

    /// 记录里的大小和 SHA-1 是不是云端那一份的。本地改过时说的是本地，没下载过时没有写。
    pub fn describes_cloud_copy(&self) -> bool {
        !self.is_changed_locally() && self.sync_state != NOT_DOWNLOADED
    }
}

// Steam Cloud 配置 (来自 appinfo.vdf 的 ufs 节)
#[derive(Debug, Clone, Default)]
pub struct UfsConfig {
    pub quota: u64,
    pub maxnumfiles: u32,
    pub raw_text: String,
    pub savefiles: Vec<crate::path_resolver::SaveFileConfig>, // 解析后的 savefiles 配置
    pub rootoverrides: Vec<crate::path_resolver::RootOverrideConfig>, // 根目录覆盖配置
}

#[derive(Debug, Clone)]
pub struct UserInfo {
    pub user_id: String,
    pub persona_name: Option<String>,
    pub is_current: bool,
}

impl VdfParser {
    pub fn new() -> Result<Self> {
        let steam_path = Self::find_steam_path()?;
        let (user_id, _) = crate::user_manager::find_user_id(&steam_path)?;
        Ok(Self {
            steam_path,
            user_id,
        })
    }

    #[cfg(test)]
    pub(crate) fn at(steam_path: &Path, user_id: &str) -> Self {
        Self {
            steam_path: steam_path.to_path_buf(),
            user_id: user_id.to_string(),
        }
    }

    pub fn find_steam_path() -> Result<PathBuf> {
        static LOG_ONCE: Once = Once::new();

        // 检查用户配置的自定义路径
        if let Some(custom_path) = crate::config::get_custom_steam_path() {
            if custom_path.join("userdata").exists() {
                LOG_ONCE.call_once(|| {
                    tracing::debug!("使用用户配置的 Steam 路径: {:?}", custom_path);
                });
                return Ok(custom_path);
            } else {
                tracing::warn!("用户配置的 Steam 路径无效: {:?}", custom_path);
            }
        }

        #[cfg(target_os = "windows")]
        {
            let mut candidates: Vec<PathBuf> = Vec::new();

            // 环境变量
            if let Ok(p) = std::env::var("STEAM_PATH") {
                candidates.push(PathBuf::from(p));
            }

            // 从 Windows 注册表读取
            if let Some(path) = Self::read_steam_path_from_registry() {
                candidates.push(path);
            }

            // 默认位置
            if let Ok(p) = std::env::var("PROGRAMFILES(X86)") {
                candidates.push(PathBuf::from(p).join("Steam"));
            }
            if let Ok(p) = std::env::var("PROGRAMFILES") {
                candidates.push(PathBuf::from(p).join("Steam"));
            }
            if let Ok(p) = std::env::var("LOCALAPPDATA") {
                candidates.push(PathBuf::from(p).join("Steam"));
            }
            if let Ok(p) = std::env::var("APPDATA") {
                candidates.push(PathBuf::from(p).join("Steam"));
            }

            for c in candidates {
                if c.join("userdata").exists() || c.join("steam.exe").exists() {
                    LOG_ONCE.call_once(|| tracing::debug!("找到 Steam 安装路径: {:?}", c));
                    return Ok(c);
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            let home = std::env::var("HOME")?;
            let path = PathBuf::from(&home)
                .join("Library")
                .join("Application Support")
                .join("Steam");

            if path.exists() {
                return Ok(path);
            }
        }

        #[cfg(target_os = "linux")]
        {
            let home = std::env::var("HOME")?;
            let home = PathBuf::from(home);
            // 系统包、Flatpak、Snap；卸载后可能剩下空目录，所以看有没有 userdata
            let paths = [
                ".steam/steam",
                ".local/share/Steam",
                ".var/app/com.valvesoftware.Steam/.local/share/Steam",
                "snap/steam/common/.local/share/Steam",
            ]
            .map(|path| home.join(path));

            for wanted in ["userdata", ""] {
                if let Some(path) = paths.iter().find(|path| path.join(wanted).exists()) {
                    return Ok(path.clone());
                }
            }
        }

        Err(anyhow!(say!(
            "没有找到 Steam。请先安装 Steam 并登录一次；如果装在特别的位置，请选择它的文件夹",
            "Steam was not found. Install it and sign in once, or choose its folder if it is in an unusual place"
        )))
    }

    // 从 Windows 注册表读取 Steam 安装路径
    #[cfg(target_os = "windows")]
    fn read_steam_path_from_registry() -> Option<PathBuf> {
        use std::ptr::null_mut;
        use winapi::um::winnt::{KEY_READ, REG_SZ};
        use winapi::um::winreg::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RegCloseKey, RegOpenKeyExA, RegQueryValueExA,
        };

        // 尝试的注册表路径
        let registry_paths = [
            // 64 位系统上的 32 位 Steam
            (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Valve\\Steam\0"),
            // 32 位系统或 64 位 Steam
            (HKEY_LOCAL_MACHINE, "SOFTWARE\\Valve\\Steam\0"),
            // 当前用户
            (HKEY_CURRENT_USER, "SOFTWARE\\Valve\\Steam\0"),
        ];

        for (root_key, sub_key) in registry_paths {
            unsafe {
                let mut hkey: winapi::shared::minwindef::HKEY = null_mut();

                // 打开注册表键
                let result = RegOpenKeyExA(
                    root_key,
                    sub_key.as_ptr() as *const i8,
                    0,
                    KEY_READ,
                    &mut hkey,
                );

                if result != 0 {
                    continue; // 打开失败，尝试下一个路径
                }

                // 读取 InstallPath 值
                let value_name = "InstallPath\0";
                let mut buffer = [0u8; 512];
                let mut buffer_size = buffer.len() as u32;
                let mut value_type: u32 = 0;

                let result = RegQueryValueExA(
                    hkey,
                    value_name.as_ptr() as *const i8,
                    null_mut(),
                    &mut value_type,
                    buffer.as_mut_ptr(),
                    &mut buffer_size,
                );

                RegCloseKey(hkey);

                if result == 0 && value_type == REG_SZ && buffer_size > 1 {
                    // 移除末尾的 null 字符
                    let path_len = buffer_size as usize - 1;
                    if let Ok(path_str) = String::from_utf8(buffer[..path_len].to_vec()) {
                        let path = PathBuf::from(path_str.trim());
                        if path.exists() {
                            return Some(path);
                        }
                    }
                }
            }
        }

        tracing::debug!("未能从注册表读取 Steam 路径");
        None
    }

    // 解析remotecache.vdf文件
    pub fn parse_remotecache(&self, app_id: u32) -> Result<Vec<VdfFileEntry>> {
        let vdf_path = self
            .steam_path
            .join("userdata")
            .join(&self.user_id)
            .join(app_id.to_string())
            .join("remotecache.vdf");

        if !vdf_path.exists() {
            return Err(anyhow!(say!(
                "Steam 没有在这台电脑上同步过这个应用",
                "Steam has not synced this app on this computer"
            )));
        }

        Ok(Self::parse_records(&fs::read_to_string(&vdf_path)?))
    }

    // 最外层是 App ID，里面每个块是一个文件；文件名可以全是数字
    fn parse_records(content: &str) -> Vec<VdfFileEntry> {
        let mut files = Vec::new();

        let mut in_app = false;
        let mut pending_key: Option<String> = None;
        let mut in_entry = false;
        let mut current: Option<VdfFileEntry> = None;

        for raw in content.lines() {
            let line = raw.trim();

            if !in_app {
                in_app = line == "{";
                continue;
            }
            if !in_entry {
                if line.starts_with('"') && line.ends_with('"') {
                    pending_key = Some(line.trim_matches('"').to_string());
                } else if line == "{"
                    && let Some(name) = pending_key.take()
                {
                    in_entry = true;
                    current = Some(VdfFileEntry {
                        filename: name,
                        root: 0,
                        size: 0,
                        timestamp: 0,
                        sha: String::new(),
                        remote_time: 0,
                        sync_state: 0,
                        persist_state: 0,
                    });
                }
                continue;
            }

            if line == "}" {
                if let Some(e) = current.take() {
                    files.push(e);
                }
                in_entry = false;
                continue;
            }

            if let Some(e) = current.as_mut()
                && let Some((key, val)) = Self::extract_key_value(line)
            {
                match key {
                    "root" => {
                        e.root = val.parse().unwrap_or(0);
                    }
                    "size" => {
                        e.size = val.parse::<u64>().unwrap_or(0);
                    }
                    "localtime" => {
                        e.timestamp = val.parse::<i64>().unwrap_or(0);
                    }
                    "time" if e.timestamp == 0 => {
                        e.timestamp = val.parse::<i64>().unwrap_or(0);
                    }
                    "sha" => {
                        e.sha = val.to_string();
                    }
                    "remotetime" => {
                        e.remote_time = val.parse().unwrap_or(0);
                        if e.timestamp == 0 {
                            e.timestamp = e.remote_time;
                        }
                    }
                    "syncstate" => {
                        e.sync_state = val.parse().unwrap_or(0);
                    }
                    "persiststate" => {
                        e.persist_state = val.parse().unwrap_or(0);
                    }
                    _ => {}
                }
            }
        }

        files
    }

    fn extract_key_value(line: &str) -> Option<(&str, &str)> {
        let mut it = line.split('"');
        it.next()?;
        let key = it.next()?;
        it.next()?;
        let val = it.next()?;
        Some((key, val))
    }

    pub fn get_steam_path(&self) -> &PathBuf {
        &self.steam_path
    }

    pub fn get_user_id(&self) -> &str {
        &self.user_id
    }

    // 获取指定 app_id 的 ufs 云存储配置
    pub fn get_ufs_config(&self, app_id: u32) -> Result<UfsConfig> {
        Self::ufs_config_in(&self.steam_path, app_id)
    }

    pub fn ufs_config_in(steam_path: &Path, app_id: u32) -> Result<UfsConfig> {
        match crate::appinfo::find_app(steam_path, app_id) {
            Ok((vdf, strings)) => Self::extract_ufs_from_binary_vdf(&vdf, &strings),
            // 旧格式读不出配置，但自定义规则仍要能编辑，所以不当作失败
            Err(e) => match e.downcast_ref::<crate::appinfo::LegacyFormat>() {
                Some(legacy) => Ok(UfsConfig {
                    raw_text: legacy.to_string(),
                    ..Default::default()
                }),
                None => Err(e),
            },
        }
    }

    // 从二进制 VDF 数据提取完整的 ufs 配置
    pub(crate) fn extract_ufs_from_binary_vdf(
        data: &[u8],
        string_table: &[String],
    ) -> Result<UfsConfig> {
        let mut config = UfsConfig::default();

        let Some(ufs_start) = crate::appinfo::section(data, string_table, &["appinfo", "ufs"])
        else {
            config.raw_text = no_ufs();
            return Ok(config);
        };

        // 解析完整的 ufs 节
        let mut cursor = Cursor::new(&data[ufs_start..]);
        let mut lines = Vec::new();
        lines.push("\"ufs\"".to_string());
        lines.push("{".to_string());

        Self::parse_vdf_section(&mut cursor, string_table, &mut lines, 1, &mut config);

        lines.push("}".to_string());
        config.raw_text = lines.join("\n");

        Ok(config)
    }

    // 递归解析 VDF 节
    fn parse_vdf_section(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
        config: &mut UfsConfig,
    ) {
        Self::parse_vdf_section_inner(cursor, string_table, lines, indent, config, "");
    }

    // 递归解析 VDF 节 (内部实现)
    fn parse_vdf_section_inner(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
        config: &mut UfsConfig,
        parent_key: &str,
    ) {
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            match type_byte {
                0x00 => {
                    lines.push(format!("{}\"{}\"", indent_str, key));
                    lines.push(format!("{}{{", indent_str));

                    // 检查是否进入 savefiles 的子条目 (如 "0", "1", ...)
                    if parent_key == "savefiles" && key.chars().all(|c| c.is_ascii_digit()) {
                        let savefile =
                            Self::parse_savefile_entry(cursor, string_table, lines, indent + 1);
                        config.savefiles.push(savefile);
                    } else if parent_key == "rootoverrides"
                        && key.chars().all(|c| c.is_ascii_digit())
                    {
                        // 解析 rootoverrides 的子条目
                        let override_config =
                            Self::parse_rootoverride_entry(cursor, string_table, lines, indent + 1);
                        config.rootoverrides.push(override_config);
                    } else {
                        Self::parse_vdf_section_inner(
                            cursor,
                            string_table,
                            lines,
                            indent + 1,
                            config,
                            &key,
                        );
                    }
                    lines.push(format!("{}}}", indent_str));
                }
                0x01 => {
                    let value = Self::read_null_string(cursor);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                    if key == "quota" {
                        if let Ok(v) = value.parse::<u64>() {
                            config.quota = v;
                        }
                    } else if key == "maxnumfiles"
                        && let Ok(v) = value.parse::<u32>()
                    {
                        config.maxnumfiles = v;
                    }
                }
                0x02 => {
                    let value = cursor.read_i32::<LittleEndian>().unwrap_or(0);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                    if key == "quota" {
                        config.quota = value as u64;
                    } else if key == "maxnumfiles" {
                        config.maxnumfiles = value as u32;
                    }
                }
                0x07 => {
                    let value = cursor.read_u64::<LittleEndian>().unwrap_or(0);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                    if key == "quota" {
                        config.quota = value;
                    } else if key == "maxnumfiles" {
                        config.maxnumfiles = value as u32;
                    }
                }
                _ => {
                    tracing::debug!("未知 VDF 类型: 0x{:02x}, key={}", type_byte, key);
                }
            }
        }
    }

    // 解析单个 savefile 条目
    fn parse_savefile_entry(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
    ) -> crate::path_resolver::SaveFileConfig {
        let mut savefile = crate::path_resolver::SaveFileConfig {
            recursive: true,
            ..Default::default()
        };
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            match type_byte {
                0x00 => {
                    lines.push(format!("{}\"{}\"", indent_str, key));
                    lines.push(format!("{}{{", indent_str));
                    // 解析 platforms 子节
                    if key == "platforms" {
                        Self::parse_platforms(
                            cursor,
                            string_table,
                            lines,
                            indent + 1,
                            &mut savefile.platforms,
                        );
                    } else {
                        Self::skip_section(cursor);
                    }
                    lines.push(format!("{}}}", indent_str));
                }
                0x01 => {
                    let value = Self::read_null_string(cursor);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                    match key.as_str() {
                        "root" => savefile.root = value,
                        "path" => savefile.path = value,
                        "pattern" => savefile.pattern = value,
                        _ => {}
                    }
                }
                0x02 => {
                    let value = cursor.read_i32::<LittleEndian>().unwrap_or(0);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                }
                _ => {
                    tracing::debug!("savefile 未知类型: 0x{:02x}", type_byte);
                }
            }
        }

        savefile.root_type = crate::path_resolver::root_name_to_type(&savefile.root);
        savefile
    }

    // 解析单个 rootoverride 条目
    fn parse_rootoverride_entry(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
    ) -> crate::path_resolver::RootOverrideConfig {
        let mut override_config = crate::path_resolver::RootOverrideConfig::default();
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            match type_byte {
                0x00 => {
                    // 子节 (oslist 或 pathtransforms)
                    lines.push(format!("{}\"{}\"", indent_str, key));
                    lines.push(format!("{}{{", indent_str));
                    if key == "oslist" {
                        Self::parse_oslist(
                            cursor,
                            string_table,
                            lines,
                            indent + 1,
                            &mut override_config.oslist,
                        );
                    } else if key == "pathtransforms" {
                        // 解析 pathtransforms 节
                        Self::parse_pathtransforms(
                            cursor,
                            string_table,
                            lines,
                            indent + 1,
                            &mut override_config.path_transforms,
                        );
                    } else {
                        Self::skip_section(cursor);
                    }
                    lines.push(format!("{}}}", indent_str));
                }
                0x01 => {
                    let value = Self::read_null_string(cursor);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                    match key.as_str() {
                        "root" | "originalroot" => override_config.original_root = value,
                        "useinstead" | "newroot" => override_config.new_root = value,
                        "addpath" | "path" => override_config.add_path = value,
                        "os" => {
                            // os 字段是单个平台名称，如 "Linux", "MacOS", "Windows"
                            override_config.oslist = vec![value];
                        }
                        "oslist" => {
                            // oslist 可能是字符串形式 "windows,macos"
                            override_config.oslist =
                                value.split(',').map(|s| s.trim().to_string()).collect();
                        }
                        _ => {}
                    }
                }
                0x02 => {
                    let value = cursor.read_i32::<LittleEndian>().unwrap_or(0);
                    lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                    // oscompare 等整数字段不需要特殊处理
                }
                _ => {
                    tracing::debug!("rootoverride 未知类型: 0x{:02x}", type_byte);
                }
            }
        }

        override_config
    }

    // 解析 pathtransforms 节
    fn parse_pathtransforms(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
        transforms: &mut Vec<crate::path_resolver::PathTransformConfig>,
    ) {
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            if type_byte == 0x00 {
                // 每个索引下有一个 transform 条目
                lines.push(format!("{}\"{}\"", indent_str, key));
                lines.push(format!("{}{{", indent_str));

                let transform =
                    Self::parse_single_pathtransform(cursor, string_table, lines, indent + 1);
                transforms.push(transform);

                lines.push(format!("{}}}", indent_str));
            }
        }
    }

    // 解析单个 pathtransform 条目 (find/replace 对)
    fn parse_single_pathtransform(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
    ) -> crate::path_resolver::PathTransformConfig {
        let mut transform = crate::path_resolver::PathTransformConfig::default();
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            if type_byte == 0x01 {
                let value = Self::read_null_string(cursor);
                lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                match key.as_str() {
                    "find" => transform.find = value,
                    "replace" => transform.replace = value,
                    _ => {}
                }
            }
        }

        transform
    }

    // 解析 oslist 子节
    fn parse_oslist(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
        oslist: &mut Vec<String>,
    ) {
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            if type_byte == 0x01 {
                let value = Self::read_null_string(cursor);
                lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                oslist.push(value);
            }
        }
    }

    // 解析 platforms 子节
    fn parse_platforms(
        cursor: &mut Cursor<&[u8]>,
        string_table: &[String],
        lines: &mut Vec<String>,
        indent: usize,
        platforms: &mut Vec<String>,
    ) {
        let indent_str = "    ".repeat(indent);

        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }

            let key_idx = match cursor.read_u32::<LittleEndian>() {
                Ok(idx) => idx as usize,
                Err(_) => break,
            };

            let key = string_table
                .get(key_idx)
                .cloned()
                .unwrap_or_else(|| format!("#{}", key_idx));

            if type_byte == 0x01 {
                let value = Self::read_null_string(cursor);
                lines.push(format!("{}\"{}\" \"{}\"", indent_str, key, value));
                platforms.push(value);
            }
        }
    }

    // 跳过一个 section
    fn skip_section(cursor: &mut Cursor<&[u8]>) {
        while let Ok(type_byte) = cursor.read_u8() {
            if type_byte == 0x08 {
                break;
            }
            // 跳过 key index
            let _ = cursor.read_u32::<LittleEndian>();
            match type_byte {
                0x00 => Self::skip_section(cursor),
                0x01 => {
                    Self::read_null_string(cursor);
                }
                0x02 => {
                    let _ = cursor.read_i32::<LittleEndian>();
                }
                0x07 => {
                    let _ = cursor.read_u64::<LittleEndian>();
                }
                _ => {}
            }
        }
    }

    // 读取 null 结尾的字符串
    fn read_null_string(cursor: &mut Cursor<&[u8]>) -> String {
        let mut bytes = Vec::new();
        loop {
            match cursor.read_u8() {
                Ok(0) => break,
                Ok(b) => bytes.push(b),
                Err(_) => break,
            }
        }
        String::from_utf8(bytes).unwrap_or_default()
    }
}

fn no_ufs() -> String {
    say!(
        "Steam 没有这个应用的云存档规则",
        "Steam has no save rules for this app"
    )
}

#[cfg(test)]
mod tests {
    use super::{VdfFileEntry, VdfParser};

    fn entry(sha: &str, sync_state: i32) -> VdfFileEntry {
        VdfFileEntry {
            filename: "save.dat".to_string(),
            root: 0,
            size: 0,
            timestamp: 0,
            sha: sha.to_string(),
            remote_time: 0,
            sync_state,
            persist_state: 0,
        }
    }

    #[test]
    fn forgotten_or_deleted_entry_has_no_cloud_copy() {
        for persist_state in [1, 2] {
            let mut e = entry("8d4b0c4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c", 1);
            e.persist_state = persist_state;
            assert!(!e.has_cloud_copy());
        }
    }

    #[test]
    fn synced_entry_has_cloud_copy() {
        assert!(entry("8d4b0c4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c", 1).has_cloud_copy());
    }

    #[test]
    fn a_file_steam_has_not_downloaded_has_a_cloud_copy() {
        assert!(entry("0000000000000000000000000000000000000000", 2).has_cloud_copy());
    }

    #[test]
    fn a_conflict_has_a_cloud_copy_that_the_record_does_not_describe() {
        let mut e = entry("8d4b0c4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c", 4);
        e.remote_time = 5;
        assert!(e.has_cloud_copy());
        assert!(!e.describes_cloud_copy());

        // 本地删掉了，云端又有了新版本
        e.persist_state = 2;
        assert!(e.has_cloud_copy());
    }

    #[test]
    fn a_file_changed_locally_and_never_uploaded_has_no_cloud_copy() {
        let mut e = entry("8d4b0c4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c", 3);
        assert!(!e.has_cloud_copy());

        e.remote_time = 5;
        assert!(e.has_cloud_copy());
    }

    #[test]
    fn a_file_named_with_digits_is_read() {
        let records = VdfParser::parse_records(
            "\"480\"\n{\n\t\"ChangeNumber\"\t\t\"15\"\n\t\"1\"\n\t{\n\t\t\"root\"\t\t\"0\"\n\t\t\"size\"\t\t\"39\"\n\t}\n}\n",
        );
        assert_eq!(records.len(), 1);
        assert_eq!((records[0].filename.as_str(), records[0].size), ("1", 39));
    }

    #[test]
    fn an_older_appinfo_format_still_gives_a_config_to_edit() {
        let steam = tempfile::tempdir().unwrap();
        let appcache = steam.path().join("appcache");
        std::fs::create_dir(&appcache).unwrap();
        std::fs::write(appcache.join("appinfo.vdf"), 0x0756_4428_u32.to_le_bytes()).unwrap();
        let parser = VdfParser {
            steam_path: steam.path().to_path_buf(),
            user_id: "1".to_string(),
        };

        let config = parser.get_ufs_config(730).unwrap();

        assert!(config.savefiles.is_empty());
        assert!(config.raw_text.contains("appinfo.vdf"));
    }
}
