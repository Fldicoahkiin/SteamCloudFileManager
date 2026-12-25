use nsh_core::prelude::*;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// A file on this computer.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LocalFile {
    pub path: String,
    /// Its path in the folder it was picked with; only its name otherwise. Uses `/`.
    pub name: String,
    /// In bytes.
    pub size: f64,
    /// Unix time in milliseconds.
    pub time: Option<f64>,
}

/// The system's file dialogs, by path.
#[module]
pub struct Dialogs;

#[module]
impl Dialogs {
    /// The folder the user picked; `null` when they cancelled.
    pub async fn pick_folder(title: String) -> Result<Option<String>, String> {
        let picked = rfd::AsyncFileDialog::new()
            .set_title(title)
            .pick_folder()
            .await;
        Ok(picked.map(|folder| folder.path().display().to_string()))
    }

    /// The files the user picked.
    pub async fn pick_files(title: String) -> Result<Vec<LocalFile>, String> {
        let picked = rfd::AsyncFileDialog::new()
            .set_title(title)
            .pick_files()
            .await;
        let paths = picked.unwrap_or_default();
        Ok(paths
            .iter()
            .filter_map(|file| describe(file.path(), file.path().parent()?))
            .collect())
    }

    /// Where the user wants a new file; `null` when they cancelled.
    pub async fn save_file(title: String, name: String) -> Result<Option<String>, String> {
        let picked = rfd::AsyncFileDialog::new()
            .set_title(title)
            .set_file_name(name)
            .save_file()
            .await;
        Ok(picked.map(|file| file.path().display().to_string()))
    }

    /// Everything inside `folder`, named from there.
    pub async fn files_in(folder: String) -> Result<Vec<LocalFile>, String> {
        crate::off_ui(move || {
            let mut files = Vec::new();
            // The folder itself may be a link; the ones in it are not followed.
            let folder = PathBuf::from(folder).canonicalize()?;
            collect(&folder, &folder, &mut files);
            files.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(files)
        })
        .await
    }

    /// The files at `paths`, with everything inside the folders among them.
    pub async fn files_at(paths: Vec<String>) -> Result<Vec<LocalFile>, String> {
        crate::off_ui(move || {
            let mut files = Vec::new();
            for path in paths.into_iter().map(PathBuf::from) {
                if let Some(parent) = path.parent() {
                    collect(&path, parent, &mut files);
                }
            }
            files.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(files)
        })
        .await
    }
}

fn collect(path: &Path, base: &Path, files: &mut Vec<LocalFile>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            // A link could lead out of the folder, or back into it.
            if entry.file_type().is_ok_and(|kind| !kind.is_symlink()) {
                collect(&entry.path(), base, files);
            }
        }
    } else {
        files.extend(describe(path, base));
    }
}

fn describe(path: &Path, base: &Path) -> Option<LocalFile> {
    let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let name = path.strip_prefix(base).ok()?;
    let parts: Vec<_> = name.iter().map(|part| part.to_string_lossy()).collect();
    Some(LocalFile {
        path: path.display().to_string(),
        name: parts.join("/"),
        size: metadata.len() as f64,
        time: metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|age| age.as_secs() as f64 * 1000.0),
    })
}
