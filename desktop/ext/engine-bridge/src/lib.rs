//! What the TSX screens use of `steam-cloud-engine`.

mod dialogs;
mod files;
mod history;
mod locations;
mod operations;
mod settings;
mod steam;
mod support;

use nsh_core::prelude::*;

#[native_module("engine-bridge")]
fn native(registry: &mut Registry) {
    registry.module::<files::Library>();
    registry.module::<history::History>();
    registry.module::<history::Backups>();
    registry.module::<locations::Locations>();
    registry.module::<operations::Operations>();
    registry.module::<steam::Steam>();
    registry.module::<settings::Settings>();
    registry.module::<support::Support>();
    registry.module::<dialogs::Dialogs>();
}

/// Runs engine work off the UI thread and gives its error as text.
async fn off_ui<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    static CONFIG: std::sync::Once = std::sync::Once::new();
    blocking(|| {
        CONFIG.call_once(|| {
            if let Err(e) = steam_cloud_engine::config::init_config() {
                eprintln!("config.toml: {e:#}");
            }
            if let Err(e) = steam_cloud_engine::logger::init_logger() {
                eprintln!("app.log: {e:#}");
            }
        });
        work()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}
