# 同步机制

## 自动云和 Cloud API

游戏接入 Steam 云有两种方式，云端存的是同一种文件：

|                    | 自动云（Auto-Cloud）                         | Cloud API（`ISteamRemoteStorage`）       |
| ------------------ | -------------------------------------------- | ---------------------------------------- |
| 谁决定同步哪些文件 | 开发者在 Steamworks 后台填写目录和文件名规则 | 游戏代码调用 `FileWrite` 等函数          |
| 文件在本地哪里     | 规则指定的目录，例如“保存的游戏”             | `{Steam}/userdata/{uid}/{appid}/remote/` |
| 规则存在哪里       | `appinfo.vdf` 的 [`ufs` 节](file-formats.md) | 游戏代码里                               |

自动云会在规则指定的每个目录里生成 `steam_autocloud.vdf`，由 Steam 使用，游戏可以忽略。（[官方文档](https://partner.steamgames.com/doc/features/cloud)）

把文件直接复制进 `remote/` 不会让 Steam 同步它，要由 API 写入才算登记。待测：[W5](to-verify.md#w5)。

## 什么时候同步

Steam 在每次游戏会话前后同步：启动前下载，退出后上传。（[官方文档](https://partner.steamgames.com/doc/features/cloud)）

支持动态同步（Dynamic Cloud Sync）的游戏，在 Steam Deck 挂起和唤醒时也会同步。（同一页）

`FileWrite` 成功只表示写进了本地，上传在之后进行。要确认已经传到云端，看[云存储页面](https://store.steampowered.com/account/remotestorage)或下面的日志。

通过 Steamworks API 读写云文件的工具要以游戏的 App ID 加载 SDK，Steam 会把它当成游戏在运行。断开时相当于退出游戏，Steam 随即同步一次，这时可能弹出 Steam 客户端自己的「无法同步」提示（例如 [#32](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/32)）。

## 大小限制

| 限制                                            | 数值               | 来源                                                                              |
| ----------------------------------------------- | ------------------ | --------------------------------------------------------------------------------- |
| 一次 `FileWrite` 或 `FileWriteStreamWriteChunk` | 100 MB             | [Steam 云](https://partner.steamgames.com/doc/features/cloud)                     |
| 单个文件                                        | 200 MiB            | [ISteamRemoteStorage](https://partner.steamgames.com/doc/api/ISteamRemoteStorage) |
| 每个用户的总空间和文件数                        | 由开发者按游戏设置 | [Steam 云](https://partner.steamgames.com/doc/features/cloud)                     |

官方的 Steam 云页面另外写着超过 256 MB 的文件可能影响传输速度，和 200 MiB 的上限对不上；页面也说明这些限制会变。

## 日志

`{Steam}/logs/cloud_log.txt` 按 App ID 记录每次同步，更早的内容在同一目录的 `cloud_log.previous.txt`。排查同步问题先看这里，搜索 `[AppID 游戏编号]`：

| 日志内容                                                                  | 含义                                                                          |
| ------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| `Starting sync (up,…)` / `(down,…)`                                       | 开始上传 / 下载                                                               |
| `… sync from local change number 'A' to global change number 'B' (delta)` | 从变更号 A 同步到 B；末尾是 `(full)` 或 `(delta)`                             |
| `Upload OK for file …`                                                    | 上传了一个文件                                                                |
| `Download OK for file …`                                                  | 下载了一个文件                                                                |
| `Delete OK for file …`                                                    | 从云端删除了一个文件                                                          |
| `Locally deleted file …`                                                  | 云端已经没有，Steam 删除了本地副本                                            |
| `Need to forget file …`                                                   | 移出云端                                                                      |
| `Successfully synced to ChangeNumber …`                                   | 同步完成；变更号每改动一次就增加                                              |
| `Upload complete, result OK`                                              | 上传完成                                                                      |
| `Currently already synced…`                                               | 两边本来就一致                                                                |
| `Starting sync (eval,…)`、`Eval complete`                                 | 只比较两边，没有传输                                                          |
| `… due to conflict…`                                                      | 两边都改过，同步因冲突停下                                                    |
| `Failed sync …`                                                           | 同步失败，带 `[login=false]` 时是没有连上服务器                               |
| `Starting sync (AC Exit,Sync Disabled,)`                                  | 游戏退出时账号没有登录，这次不同步；随后是带 `[login=false]` 的 `Failed sync` |

掉线的原因在同一目录的 `connection_log.txt`，它记录客户端什么时候断开、为什么断开、怎么重新连上。`Log session ended` 和 `Log session started` 是 Steam 退出和启动：前面的断开是退出造成的，不是掉线；Steam 被强制结束时没有 `ended` 这一行。

游戏的启动和退出记在 `gameprocess_log.txt`，不需要调试模式。`Remove <AppID> from running list` 是游戏退出，旧版 Steam 在末尾多写 `(pid)`。同一秒或下一秒，`cloud_log.txt` 出现 `Starting sync (up,AC Exit,)`；在那次同步结束之前，云端还是旧存档。Windows 上核对了日志里的 101 次退出同步，每次都有对应的一行，时间最多差一秒（Windows 11，日志跨多个 Steam 版本，最新为测试版 1797376590，2026-12-27）。SteamOS 上的写法待测：[S3](to-verify.md#s3)。

各平台、各种失败情况下的完整写法待测：[W8](to-verify.md#w8)。

开发者可以在 Steam 控制台（`steam://open/console`）里用 `testappcloudpaths <AppId>` 和 `set_spew_level 4 4` 观察自动云的活动，测完用 `testappcloudpaths 0` 和 `set_spew_level 0 0` 关闭。（[官方文档](https://partner.steamgames.com/doc/features/cloud)）

每个游戏当前的同步状态记在 [`localconfig.vdf`](file-formats.md#localconfigvdf) 里。

不要对 App 7 运行 `cloud_force_conflict`：它会在云端留下 `steam_cloud_conflict_test.txt`，而 App 7 的文件不能用 Steamworks API 删除（[#14](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/14)）。
