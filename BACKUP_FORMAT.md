# Backup format

Version 2. Backups are plain files: you can read, copy and restore them without this app.

```text
<backup folder>/
└── <App ID>/
    └── 20261224_101500_123/      one backup, named after the local time it was made
        ├── manifest.json
        └── files/
            ├── GameInstall/Saves/1.sav     %GameInstall%Saves/1.sav
            └── Default/settings.ini        settings.ini (no root)
```

The first folder under `files/` is the Steam Cloud root, `Default` when the file has none. A name that would collide with another on this disk, such as `Save.dat` and `save.dat` on Windows, gets `~2` at its end; `manifest.json` has the original name.

Files with the same content in backups of the same app are hard links where the disk supports them, so they take space once. Deleting a backup never affects another. Editing a file in place would change every backup that shares it; copy it out first.

## manifest.json

| Field | Meaning |
| --- | --- |
| `version` | `2` |
| `app_id`, `app_name` | The Steam app |
| `created_at` | RFC 3339, UTC |
| `reason` | `manual`, `before_delete`, `before_restore`, `before_upload`, `before_download`, `automatic` or `imported` |
| `files[].cloud_name` | The name in Steam's cloud service, such as `%GameInstall%Saves/1.sav` |
| `files[].side` | `cloud` or `local`: which side the content came from. One file can appear with both, when the two sides differed |
| `files[].path` | Its place under `files/`, with `/` |
| `files[].size` | Bytes |
| `files[].sha1` | Lowercase hex, checked again before a restore |
| `files[].time` | Modification time, Unix seconds, or `null` |
| `missing` | The cloud names of files that could not be read when the backup was made; left out when there are none |

`manual` and `imported` backups are kept until you delete them. The others count towards the number of automatic backups to keep.

## Backups made by version 1.3

Version 1.3 wrote `<Game>_<App ID>_<time>/` folders with one folder per root, such as `root1_GameInstall/`, and a `manifest.json` with `version` 1 and no SHA-1. The app lists and restores them as they are.
