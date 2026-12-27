//! The app's version is written once, in `nsh.json`.

fn main() {
    let path = "../../nsh.json";
    println!("cargo:rerun-if-changed={path}");
    let config = std::fs::read_to_string(path).expect("nsh.json is next to the app");
    let version = config
        .split_once("\"version\"")
        .and_then(|(_, rest)| rest.split('"').nth(1))
        .expect("nsh.json has a version");
    println!("cargo:rustc-env=APP_VERSION={version}");
}
