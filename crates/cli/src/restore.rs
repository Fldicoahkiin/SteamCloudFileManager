use crate::Target;
use anyhow::{Result, ensure};
use std::collections::HashMap;
use steam_cloud_engine::{
    cloud_service::CloudService,
    game_files::{self, file_sha1},
    operations::{Change, CloudChange, LocalChange, LocalSeen, Source},
    snapshot::{Side, Snapshot, SnapshotFile},
    vdf_parser::VdfParser,
};

/// What putting the files back changes, leaving out what is already the same.
pub fn plan(
    app_id: u32,
    snapshot: &Snapshot,
    target: Target,
    names: &[String],
) -> Result<Vec<Change>> {
    let files = choose(snapshot, names)?;
    let steam = VdfParser::new()?;
    let cloud: HashMap<String, String> = if target == Target::Local {
        HashMap::new()
    } else {
        CloudService::connect()?
            .files(app_id)?
            .into_iter()
            .map(|file| (file.filename, file.file_sha.to_lowercase()))
            .collect()
    };
    let mut changes = Vec::new();
    for file in files {
        ensure!(
            game_files::is_save(&steam, app_id, &file.cloud_name),
            "{} is not in a save location of the game",
            file.cloud_name
        );
        let source = source(snapshot, file)?;
        let cloud_seen = cloud.get(&file.cloud_name).cloned();
        let place = game_files::local_path(&steam, app_id, &file.cloud_name)
            .filter(|_| target != Target::Cloud);
        ensure!(
            place.is_some() || target != Target::Local,
            "this computer has no place for {}; is the game installed?",
            file.cloud_name
        );
        let to_cloud = target != Target::Local && cloud_seen.as_ref() != Some(&source.sha1);
        let to_local = place
            .as_deref()
            .is_some_and(|path| file_sha1(path).ok().as_ref() != Some(&source.sha1));
        if to_cloud || to_local {
            changes.push(Change {
                cloud_name: file.cloud_name.clone(),
                cloud_seen,
                local_seen: place.as_deref().and_then(LocalSeen::at),
                cloud: to_cloud.then(|| CloudChange::Upload(source.clone())),
                local: to_local.then_some(LocalChange::Write(source)),
            });
        }
    }
    Ok(changes)
}

// The cloud's version of each file; this computer's when the backup has no other.
fn choose<'a>(snapshot: &'a Snapshot, names: &[String]) -> Result<Vec<&'a SnapshotFile>> {
    let mut files: Vec<&SnapshotFile> = Vec::new();
    for file in &snapshot.manifest.files {
        if !names.is_empty() && !names.contains(&file.cloud_name) {
            continue;
        }
        match files
            .iter_mut()
            .find(|other| other.cloud_name == file.cloud_name)
        {
            Some(other) if file.side == Side::Cloud => *other = file,
            Some(_) => {}
            None => files.push(file),
        }
    }
    if let Some(missing) = names
        .iter()
        .find(|name| !files.iter().any(|file| file.cloud_name == **name))
    {
        anyhow::bail!("the backup has no file named {missing}");
    }
    Ok(files)
}

fn source(snapshot: &Snapshot, file: &SnapshotFile) -> Result<Source> {
    let path = snapshot.file_path(file)?;
    if file.sha1.is_empty() {
        return Source::of(path, None);
    }
    Ok(Source {
        path,
        sha1: file.sha1.clone(),
        time: None,
    })
}
