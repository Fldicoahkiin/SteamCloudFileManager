use chrono::{DateTime, Local};

#[derive(Debug, Clone)]
pub struct CloudFile {
    pub name: String,
    pub size: u64,
    pub timestamp: DateTime<Local>,
    pub is_persisted: bool,
    pub exists: bool,
    pub root: u32,
    pub root_description: String,
}
