//! What the TSX screens use of `steam-cloud-engine`.

mod files;
mod history;
mod operations;
mod steam;

use nsh_core::prelude::*;

#[native_module("engine-bridge")]
fn native(registry: &mut Registry) {
    registry.module::<files::Library>();
    registry.module::<history::History>();
    registry.module::<operations::Operations>();
    registry.module::<steam::Steam>();
    registry.module::<steam::Settings>();
}

/// Runs engine work off the UI thread and gives its error as text.
async fn off_ui<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    blocking(work)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))
}
