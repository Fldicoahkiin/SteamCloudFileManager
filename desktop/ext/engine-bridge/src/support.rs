use crate::off_ui;
use crate::operations::operations;
use nsh_core::prelude::*;
use std::path::PathBuf;
use std::time::Duration;
use steam_cloud_engine::{
    diagnostics,
    update::{InstallSource, UpdateManager},
    uptime,
    vdf_parser::VdfParser,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// This copy of the app.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct About {
    pub version: String,
    /// A package manager installed it, and updates it.
    pub managed: bool,
    /// The command that updates it, when the package manager has one.
    pub upgrade_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Release {
    pub version: String,
    /// Its page, with the notes and downloads.
    pub url: String,
}

/// A connection to one of the servers Steam Cloud uses.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Probe {
    pub host: String,
    pub elapsed_ms: u32,
    /// Why it could not be reached.
    pub error: Option<String>,
}

/// Updates, network checks and reports.
#[module]
pub struct Support;

#[module]
impl Support {
    /// This copy of the app.
    pub async fn about() -> Result<About, String> {
        off_ui(|| {
            let source = InstallSource::current();
            Ok(About {
                version: VERSION.to_string(),
                managed: source != InstallSource::Download,
                upgrade_command: source.upgrade_command().map(str::to_string),
            })
        })
        .await
    }

    /// How long this computer has been on, in seconds; `null` when it does not say.
    pub async fn uptime() -> Result<Option<f64>, String> {
        off_ui(|| Ok(uptime::uptime().map(|time| time.as_secs_f64()))).await
    }

    /// The release newer than this copy; `null` when this is the latest.
    pub async fn newer_release() -> Result<Option<Release>, String> {
        off_ui(|| {
            Ok(
                UpdateManager::newer_release(VERSION)?.map(|release| Release {
                    version: release.version().to_string(),
                    url: release.html_url,
                }),
            )
        })
        .await
    }

    /// Whether the servers of Steam Cloud answer. Sends each an empty request.
    pub async fn probe() -> Result<Vec<Probe>, String> {
        off_ui(|| {
            let steam = VdfParser::new().ok();
            let path = steam.as_ref().map(|steam| steam.get_steam_path().as_path());
            Ok(diagnostics::probe_steam_cloud(path)
                .into_iter()
                .map(|probe| Probe {
                    host: probe.host,
                    elapsed_ms: probe.elapsed_ms,
                    error: probe.error,
                })
                .collect())
        })
        .await
    }

    /// Writes a report without accounts or passwords to `path`, with the sync log of `app_ids`.
    pub async fn save_report(path: String, app_ids: Vec<u32>) -> Result<(), String> {
        off_ui(move || {
            let (_, list) = operations()?.wait_for_change(None, Duration::ZERO);
            let report = diagnostics::report(VERSION, &app_ids, &list)?;
            diagnostics::save(PathBuf::from(path), &report)
        })
        .await
    }
}
