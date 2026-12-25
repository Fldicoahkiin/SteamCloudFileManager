//! 文档里写的事实和路径要和代码一致。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use steam_cloud_engine::path_resolver::RootType;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(repository().join(path)).unwrap()
}

fn steam_documents() -> Vec<String> {
    std::fs::read_dir(repository().join("docs/steam-cloud"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".md"))
        .map(|name| format!("docs/steam-cloud/{name}"))
        .collect()
}

// 去掉代码块：里面的方括号和 # 不是链接和标题
fn prose(text: &str) -> String {
    text.split("```").step_by(2).collect()
}

// 标题在 GitHub 上的锚点，加上手写的 <a id>
fn anchors(text: &str) -> HashSet<String> {
    let headings = text
        .lines()
        .filter(|line| line.starts_with('#'))
        .map(|line| {
            line.trim_start_matches('#')
                .trim()
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
                .map(|c| if c == ' ' { '-' } else { c })
                .collect()
        });
    let written = text
        .split("<a id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next().map(str::to_string));
    headings.chain(written).collect()
}

// 找不到目标的站内链接
fn broken_links(document: &str) -> Vec<String> {
    let text = prose(&read(document));
    let folder = repository().join(document).parent().unwrap().to_path_buf();
    text.split("](")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .filter(|link| !link.contains("://"))
        .filter(|link| {
            let (path, anchor) = link.split_once('#').unwrap_or((link, ""));
            let target = if path.is_empty() {
                repository().join(document)
            } else {
                folder.join(path)
            };
            !target.exists()
                || (!anchor.is_empty()
                    && !std::fs::read_to_string(&target)
                        .is_ok_and(|text| anchors(&prose(&text)).contains(anchor)))
        })
        .map(|link| format!("{document}: {link}"))
        .collect()
}

#[test]
fn links_between_documents_lead_somewhere() {
    let documents = [
        steam_documents(),
        vec!["AGENTS.md".into(), "ROOT_PATH_MAPPING.md".into()],
    ];
    let broken: Vec<_> = documents
        .iter()
        .flatten()
        .flat_map(|document| broken_links(document))
        .collect();
    assert_eq!(broken, Vec::<String>::new());
}

#[test]
fn every_unconfirmed_fact_names_its_test() {
    let unnamed: Vec<_> = steam_documents()
        .into_iter()
        .filter(|path| !path.ends_with("/README.md") && !path.ends_with("/to-verify.md"))
        .chain(["ROOT_PATH_MAPPING.md".into()])
        .flat_map(|path| {
            read(&path)
                .lines()
                .filter(|line| line.contains("待测") && !line.contains("to-verify.md#"))
                .map(|line| format!("{path}: {line}"))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(unnamed, Vec::<String>::new());
}

#[test]
fn every_path_in_the_sync_table_exists() {
    let missing: Vec<_> = sync_table()
        .into_iter()
        .filter(|path| !repository().join(path).exists())
        .collect();
    assert_eq!(missing, Vec::<String>::new());
}

#[test]
fn every_steam_document_is_in_the_sync_table() {
    let table = sync_table();
    let unlisted: Vec<_> = steam_documents()
        .into_iter()
        .filter(|path| !path.ends_with("/to-verify.md") && !table.contains(path))
        .collect();
    assert_eq!(unlisted, Vec::<String>::new());
}

// AGENTS.md「文档同步」表里的全部路径
fn sync_table() -> HashSet<String> {
    read("AGENTS.md")
        .lines()
        .skip_while(|line| *line != "## 文档同步")
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| line.starts_with('|'))
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .map(str::to_string)
        .collect()
}

#[test]
fn the_root_table_has_the_names_the_engine_uses() {
    let documented: Vec<(u32, String)> = read("ROOT_PATH_MAPPING.md")
        .lines()
        .filter_map(|line| {
            let cells: Vec<_> = line.split('|').map(str::trim).collect();
            let id = cells.get(1)?.strip_prefix("**")?.strip_suffix("**")?;
            Some((
                id.parse().ok()?,
                cells.get(3)?.trim_matches('`').to_string(),
            ))
        })
        .collect();
    let used: Vec<(u32, String)> = (0..)
        .map_while(RootType::from_u32)
        .map(|root| {
            let name = root.to_name().trim_end_matches("(API)");
            (root.to_u32(), name.to_string())
        })
        .collect();
    assert_eq!(documented, used);
}
