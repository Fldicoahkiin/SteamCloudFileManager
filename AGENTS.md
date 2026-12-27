# Steam Cloud File Manager

跨平台的 Steam 云存档管理器：查看、上传、删除、备份和恢复 Steam 云文件。这里写在本仓库开发时要遵守的规则，人和 agent 通用。

## 代码在哪里

| 路径                   | 内容                                                                 |
| ---------------------- | -------------------------------------------------------------------- |
| `crates/engine/`       | 引擎：读 Steam 的本地数据，收发云文件，备份和恢复。不含界面          |
| `crates/steam-worker/` | 调用 Steamworks API 的子进程                                         |
| `crates/cli/`          | 命令行工具 `scfm`                                                    |
| `desktop/`             | 新界面，用 nsh（TSX）写；`desktop/ext/engine-bridge/` 把引擎接给界面 |
| `src/`                 | 1.3.x 的 egui 界面                                                   |
| `integrations/`        | Decky 和 Playnite 插件，都通过 `scfm` 工作                           |
| `docs/steam-cloud/`    | Steam 云的行为和文件格式                                             |

行为放在引擎里，界面、命令行和插件只调用它。

## 命令

| 做什么               | 命令                                                                                 |
| -------------------- | ------------------------------------------------------------------------------------ |
| 格式化 Rust          | `cargo fmt --all`                                                                    |
| 格式化其他文件       | `fama <改过的文件>`                                                                  |
| 引擎和命令行的 lint  | `cargo clippy -p steam-cloud-engine -p steam-cloud-cli --all-targets -- -D warnings` |
| 引擎和命令行的测试   | `cargo test -p steam-cloud-engine -p steam-cloud-cli`                                |
| 提交后的完整检查     | `just check`（工作区有没提交的改动时会失败）                                         |
| 新界面的类型检查     | `cd desktop && nsh check`                                                            |
| 新界面的测试         | `cd desktop && nsh test App.test.tsx < /dev/null`（不接 `/dev/null` 会一直等输入）   |
| 这次改动涉及哪些文档 | `just docs`                                                                          |

只在一个平台上编译的代码，本机查不出错误，以 CI 的三个平台为准。

## 文档同步

`docs/steam-cloud/` 记录 Steam 的行为，代码依赖这些事实。提交前运行 `just docs`，它按下表列出没提交的改动涉及的文档；开 PR 前运行 `just docs master`，看整个分支。逐篇看：写的事实变了、或代码用到了文档里没有的事实，就在同一个提交里改文档；没有变就不用改。

<!-- just docs 和 crates/engine/tests/docs.rs 读取这张表 -->

| 代码                                     | 文档                                                                                          |
| ---------------------------------------- | --------------------------------------------------------------------------------------------- |
| `crates/engine/src/cloud_log.rs`         | `docs/steam-cloud/sync.md`                                                                    |
| `crates/engine/src/connection_log.rs`    | `docs/steam-cloud/sync.md`                                                                    |
| `crates/engine/src/play_log.rs`          | `docs/steam-cloud/sync.md`                                                                    |
| `crates/engine/src/auto_backup.rs`       | `docs/steam-cloud/sync.md`                                                                    |
| `crates/engine/src/sync_state.rs`        | `docs/steam-cloud/file-formats.md` `docs/steam-cloud/sync.md`                                 |
| `crates/engine/src/vdf_parser.rs`        | `docs/steam-cloud/file-formats.md` `docs/steam-cloud/README.md` `ROOT_PATH_MAPPING.md`        |
| `crates/engine/src/game_scanner.rs`      | `docs/steam-cloud/file-formats.md`                                                            |
| `crates/engine/src/appinfo.rs`           | `docs/steam-cloud/file-formats.md`                                                            |
| `crates/engine/src/custom_rules.rs`      | `docs/steam-cloud/file-formats.md` `ROOT_PATH_MAPPING.md`                                     |
| `crates/engine/src/appinfo_writer.rs`    | `docs/steam-cloud/file-formats.md` `ROOT_PATH_MAPPING.md`                                     |
| `crates/engine/src/ufs_text.rs`          | `docs/steam-cloud/file-formats.md` `ROOT_PATH_MAPPING.md`                                     |
| `crates/engine/src/path_resolver.rs`     | `ROOT_PATH_MAPPING.md`                                                                        |
| `crates/engine/src/game_files.rs`        | `docs/steam-cloud/delete.md` `docs/steam-cloud/special-app-ids.md` `docs/steam-cloud/sync.md` |
| `crates/engine/src/cdp_client.rs`        | `docs/steam-cloud/debug-port.md`                                                              |
| `crates/engine/src/game_cloud.rs`        | `docs/steam-cloud/debug-port.md` `docs/steam-cloud/file-formats.md`                           |
| `crates/engine/src/steam_process.rs`     | `docs/steam-cloud/debug-port.md`                                                              |
| `crates/engine/src/cloud_service.rs`     | `docs/steam-cloud/delete.md` `docs/steam-cloud/special-app-ids.md`                            |
| `crates/engine/src/operations/change.rs` | `docs/steam-cloud/delete.md` `docs/steam-cloud/sync.md`                                       |
| `crates/steam-worker/src/steam_api.rs`   | `docs/steam-cloud/delete.md` `docs/steam-cloud/sync.md`                                       |
| `crates/engine/src/symlink_manager.rs`   | `docs/steam-cloud/symlinks.md`                                                                |
| `crates/engine/src/snapshot.rs`          | `BACKUP_FORMAT.md`                                                                            |
| `src/i18n/`                              | `I18N_GUIDE.md`                                                                               |

- 改了标着「待测」的结论，也要改[待测清单](docs/steam-cloud/to-verify.md)里对应的步骤。
- 新增的模块依赖 Steam 的某个行为或格式时，给这张表加一行。
- 写法、依据和「待测」的规则见 [docs/steam-cloud/README.md](docs/steam-cloud/README.md#维护)。以 Windows 和 SteamOS 的行为为准；只在 macOS 上看到的结论标「待测」。
- 在 Windows 或 SteamOS 上测试前，先看[待测清单](docs/steam-cloud/to-verify.md)，能顺带测的一起测。
- 代码里的 `V27`、`V28`、`V29`、`V30` 是 `appinfo.vdf` 的第 39、40、41、42 版（文件头最低字节 `0x27`、`0x28`、`0x29`、`0x2A`）。文档用后一种写法。
- 增减功能，或改了 README 里写到的用法，同时改 `README.md` 和 `README.zh-CN.md`。

## 写代码

- 引擎给用户看的文字用 `say!(中文, English)`；新界面的文字放在 `desktop/locales/app.yml`；旧界面的在 `src/i18n/`。
- 会删除或覆盖存档的操作，先备份，再改动；备份失败就停下。
- 不读取、不保存、不写进日志：Steam 的登录凭据和代理密码。
- 测试不连真的 Steam。引擎的测试用 `cloud_service.rs` 里的 `FakeSteam`。
- 在真的 Steam 上测试时，只动自己上传的测试文件。

## 提交

- [Conventional Commits](https://www.conventionalcommits.org/)，英文，写用户或调用方能看到的变化。一个提交只做一件事。
- 打 tag 和发布版本由维护者决定。
