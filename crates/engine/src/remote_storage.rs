use anyhow::Result;

// 对一个游戏的 Steam 云存储的写操作
pub trait RemoteStorage {
    fn write_file(&mut self, filename: &str, data: &[u8]) -> Result<bool>;
    fn delete_file(&mut self, filename: &str) -> Result<bool>;
    fn forget_file(&mut self, filename: &str) -> Result<bool>;
    fn sync_cloud_files(&mut self) -> Result<()>;
    fn is_cloud_enabled_for_app(&mut self) -> Result<bool>;
    fn set_cloud_enabled_for_app(&mut self, enabled: bool) -> Result<()>;
}
