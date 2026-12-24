//! Runs scfm in a home folder with a small Steam of its own.
#![cfg(unix)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const ACCOUNT: &str = "39876";

struct Home {
    folder: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        let steam = home.steam();
        write(
            &steam.join("config/loginusers.vdf"),
            "\"users\"\n{\n\t\"76561197960305604\"\n\t{\n\t\t\"AccountName\"\t\t\"ada\"\n\t\t\"PersonaName\"\t\t\"Ada\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n",
        );
        write(
            &steam.join("steamapps/appmanifest_480.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"480\"\n\t\"name\"\t\t\"Spacewar\"\n\t\"installdir\"\t\t\"Spacewar\"\n}\n",
        );
        write(
            &home.app().join("remotecache.vdf"),
            "\"480\"\n{\n\t\"ChangeNumber\"\t\t\"1\"\n\t\"1.sav\"\n\t{\n\t\t\"root\"\t\t\"0\"\n\t\t\"size\"\t\t\"3\"\n\t\t\"localtime\"\t\t\"5\"\n\t\t\"time\"\t\t\"5\"\n\t\t\"remotetime\"\t\t\"5\"\n\t\t\"sha\"\t\t\"fe05bcdcdc4928012781a5f1a2a77cbb5398e106\"\n\t\t\"syncstate\"\t\t\"1\"\n\t\t\"persiststate\"\t\t\"0\"\n\t}\n}\n",
        );
        write(&home.save(), "one");
        home
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn steam(&self) -> PathBuf {
        self.path().join(if cfg!(target_os = "macos") {
            "Library/Application Support/Steam"
        } else {
            ".local/share/Steam"
        })
    }

    fn app(&self) -> PathBuf {
        self.steam().join("userdata").join(ACCOUNT).join("480")
    }

    fn save(&self) -> PathBuf {
        self.app().join("remote/1.sav")
    }

    fn scfm(&self, arguments: &[&str]) -> (bool, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_scfm"))
            .arg("--json")
            .args(arguments)
            .env("HOME", self.path())
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let value = serde_json::from_str(&text)
            .unwrap_or_else(|_| panic!("{text}{}", String::from_utf8_lossy(&output.stderr)));
        (output.status.success(), value)
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_changed_save_goes_back_to_its_backup_only_after_yes() {
    let home = Home::new();
    let (_, games) = home.scfm(&["status"]);
    assert_eq!(games[0]["name"], "Spacewar");

    let (done, backup) = home.scfm(&["snapshot", "480"]);
    assert!(done, "{backup}");
    write(&home.save(), "two!");
    let (_, status) = home.scfm(&["status", "480"]);
    assert_ne!(status["files"][0]["status"], "synced");

    let (_, plan) = home.scfm(&["restore", "480"]);
    assert_eq!(plan["would_change"][0]["cloud_name"], "1.sav");
    assert_eq!(std::fs::read(home.save()).unwrap(), b"two!");

    let (done, restored) = home.scfm(&["restore", "480", "--yes"]);
    assert!(done, "{restored}");
    assert_eq!(std::fs::read(home.save()).unwrap(), b"one");
    let (_, backups) = home.scfm(&["snapshots", "480"]);
    assert_eq!(backups[0]["reason"], "before_restore");
}

#[test]
fn changing_the_cloud_is_refused_while_the_experiment_is_off() {
    let home = Home::new();
    home.scfm(&["snapshot", "480"]);
    let (done, answer) = home.scfm(&["restore", "480", "--to", "cloud", "--yes"]);
    assert!(!done);
    assert!(answer["error"].as_str().unwrap().contains("experiment"));
}

#[test]
fn a_backup_survives_the_way_through_ludusavi() {
    let home = Home::new();
    home.scfm(&["snapshot", "480"]);
    let out = home.path().join("ludusavi");
    std::fs::create_dir(&out).unwrap();
    let folder = out.to_str().unwrap();

    let (_, exported) = home.scfm(&["ludusavi", "export", folder]);
    assert_eq!(exported["backups"], 1, "{exported}");
    let (_, again) = home.scfm(&["ludusavi", "import", folder]);
    assert_eq!(again["backups"], 0, "the same moment is already there");

    let backups = home.scfm(&["snapshots", "480"]).1[0]["path"].clone();
    std::fs::remove_dir_all(backups.as_str().unwrap()).unwrap();
    let (_, imported) = home.scfm(&["ludusavi", "import", folder]);
    assert_eq!(imported["backups"], 1, "{imported}");
    write(&home.save(), "two!");
    home.scfm(&["restore", "480", "--yes"]);
    assert_eq!(std::fs::read(home.save()).unwrap(), b"one");
}

// The next tests run the real programs; CI installs them.

fn run(home: &Home, program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program)
        .args(arguments)
        .env("HOME", home.path())
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{program}: {text}{errors}");
    text
}

#[test]
#[ignore = "needs rclone"]
fn backups_go_to_an_rclone_remote_and_come_back() {
    let home = Home::new();
    let remote = home.path().join("nas");
    let config = if cfg!(target_os = "macos") {
        "Library/Application Support/SteamCloudFileManager/config.toml"
    } else {
        ".config/SteamCloudFileManager/config.toml"
    };
    write(
        &home.path().join(config),
        "[backup]\nremote = \"nas:saves\"\n",
    );
    write(
        &home.path().join(".config/rclone/rclone.conf"),
        &format!("[nas]\ntype = alias\nremote = {}\n", remote.display()),
    );
    home.scfm(&["snapshot", "480"]);
    let backup = home.scfm(&["snapshots", "480"]).1[0]["path"].clone();
    let backup = PathBuf::from(backup.as_str().unwrap());

    let (sent, operation) = home.scfm(&["remote", "send"]);

    assert!(sent, "{operation}");
    let copy = remote.join("saves/480").join(backup.file_name().unwrap());
    assert!(copy.join("manifest.json").is_file());

    std::fs::remove_dir_all(&backup).unwrap();
    let (fetched, operation) = home.scfm(&["remote", "fetch"]);
    assert!(fetched, "{operation}");
    write(&home.save(), "two!");
    let (restored, operation) = home.scfm(&["restore", "480", "--yes"]);
    assert!(restored, "{operation}");
    assert_eq!(std::fs::read(home.save()).unwrap(), b"one");
}

#[test]
#[ignore = "needs ludusavi"]
fn ludusavi_reads_what_is_exported() {
    let home = Home::new();
    home.scfm(&["snapshot", "480"]);
    let out = home.path().join("exported");
    std::fs::create_dir(&out).unwrap();
    let folder = out.to_str().unwrap();
    home.scfm(&["ludusavi", "export", folder]);

    let listed = run(&home, "ludusavi", &["backups", "--path", folder, "--api"]);

    let listed: Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(
        listed["games"]["Spacewar"]["backups"][0]["name"], ".",
        "{listed}"
    );
}

#[test]
#[ignore = "needs ludusavi"]
fn a_backup_made_by_ludusavi_is_imported() {
    let home = Home::new();
    write(
        &home.path().join(".config/ludusavi/config.yaml"),
        &format!(
            "customGames:\n  - name: Spacewar\n    files:\n      - \"{}\"\n",
            home.save().display()
        ),
    );
    let out = home.path().join("made");
    let folder = out.to_str().unwrap();
    run(
        &home,
        "ludusavi",
        &["backup", "--path", folder, "--force", "Spacewar"],
    );

    let (_, imported) = home.scfm(&["ludusavi", "import", folder]);

    assert_eq!(imported["backups"], 1, "{imported}");
    write(&home.save(), "two!");
    home.scfm(&["restore", "480", "--yes"]);
    assert_eq!(std::fs::read(home.save()).unwrap(), b"one");
}
