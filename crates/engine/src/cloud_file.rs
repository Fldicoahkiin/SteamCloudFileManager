use chrono::{DateTime, Local};

#[derive(Debug, Clone)]
pub struct CloudFile {
    pub name: String,
    pub size: u64,
    // Steam 没有记录时间时为 None
    pub timestamp: Option<DateTime<Local>>,
    pub is_persisted: bool,
    pub exists: bool,
    pub root: u32,
    pub root_description: String,
}
