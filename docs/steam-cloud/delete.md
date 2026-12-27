# 删除云文件

云端不保留旧版本（[Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 的说明），删除前先备份：用本工具备份，或从 [Steam 的云存储页面](https://store.steampowered.com/account/remotestorage)下载。

## 删除和移出云端

[`ISteamRemoteStorage`](https://partner.steamgames.com/doc/api/ISteamRemoteStorage) 提供两种操作：

|                       | 云端 | 本地                                 |
| --------------------- | ---- | ------------------------------------ |
| 删除 `FileDelete`     | 删除 | 删除                                 |
| 移出云端 `FileForget` | 删除 | 保留，之后不再同步，直到游戏重新写入 |

`remote/` 里的文件在 Windows 上测过，结果和上表一致；云端的改动在退出游戏时才发生（Windows 11，Steam 测试版 1798075442，2026-12-27）。

两个函数的返回值只说明本地的调用有没有成功。要确认云端真的没有了，以云存储页面为准。

## 用哪种接口

|                      | Steamworks API                                                                 | Steam 云服务                                                                                    |
| -------------------- | ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------- |
| 调用                 | `FileDelete`、`FileForget`                                                     | `Cloud.BeginAppUploadBatch` → `Cloud.ClientDeleteFile` → `Cloud.CompleteAppUploadBatchBlocking` |
| 身份                 | 以游戏的身份                                                                   | 以已登录的 Steam 客户端的身份                                                                   |
| Steam 是否显示正在玩 | 是                                                                             | 否                                                                                              |
| App 7                | 失败（[#14](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/14)） | 能删（[#14](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/14)）                  |
| App 241100           | 待测：[W2](to-verify.md#w2)                                                    | 能删（[#14](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/14)）                  |

云服务是 Steam 客户端自己使用的接口，Valve 没有为第三方提供文档，消息格式见 [SteamDatabase/Protobufs](https://github.com/SteamDatabase/Protobufs/blob/master/steam/steammessages_cloud.steamclient.proto)。其他操作用到的方法：列出文件 `Cloud.EnumerateUserFiles`，下载 `Cloud.ClientFileDownload`，上传 `Cloud.ClientBeginFileUpload` 和 `Cloud.ClientCommitFileUpload`。

云服务里的文件名：Root 0 的文件直接写文件名，其他的在前面加 `%Root 名称%`，例如 `%WinSavedGames%CompanyName/Saves/slot1.sav`。

本工具用 `ClientDeleteFile` 的 `is_explicit_delete` 区分删除（`true`）和移出云端（`false`）。

本工具 1.3.x 使用 Steamworks API。之后的新界面和命令行使用云服务接口，请求由已登录的 Steam 客户端发出，要先开启[调试接口](debug-port.md)。

[Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 使用云服务接口，只支持 Windows，需要用手机扫码登录；它删除所选应用的全部文件，不能只删一个。

## 自动云的文件

自动云的文件不在 `remote/` 里，而在游戏自己的存档目录。[Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 的作者认为 `ISteamRemoteStorage` 看不到也删不掉这类文件，而云服务接口可以，游戏没安装也行。本工具的使用经验是 Steamworks API 有时能删，不同游戏的结果不一样，规律还不清楚。待测：[W3](to-verify.md#w3)、[W4](to-verify.md#w4)。

还没有传到云端的自动云文件，Steamworks API 看不到：`GetFileCount` 不包含它，`FileDelete` 和 `FileForget` 返回 `false`，本地文件不变（Windows 11，Steam 测试版 1798075442，2026-12-27）。已经在云端的文件是否也这样，待测：[W3](to-verify.md#w3)。

遇到删不掉的情况，可以试试安装并启动一次游戏，退出后等 Steam 同步完，再删除。

<a id="文件为什么会回来"></a>

## 文件为什么会回来

- **只删了本地文件。** 云端还在，下次同步会重新下载。
- **只删了云端，本地还在。** 下次玩这个游戏时，Steam 可能把本地文件重新上传（[Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 的说明）。在 Windows 上测试时没有重新上传，见下文；本地有没同步的改动时会马上重新上传，见[什么时候同步](sync.md#什么时候同步)；自动云的文件待测：[W6](to-verify.md#w6)。
- **另一台设备还有副本。** 它没有同步到这次删除就运行了游戏，可能把旧文件传上去。删除时退出其他设备上的 Steam，删完后逐台上线并检查云存储页面。
- **游戏自己重新生成。** 游戏启动时可能补上缺少的文件。

反过来，云端删除后，Steam 下次同步可能把本地副本也删掉。想保留本地文件就先复制到别处。

用云服务接口删除 `remote/` 里的文件，本地副本的结果取决于 `cloud_log.txt` 里这次同步的类型（Windows 11，Steam 测试版 1798075442，2026-12-27）：

| 同步类型  | 删除                                  | 移出云端 |
| --------- | ------------------------------------- | -------- |
| `(delta)` | 删除，日志里有 `Locally deleted file` | 保留     |
| `(full)`  | 保留                                  | 保留     |

保留下来的文件从 `remotecache.vdf` 里去掉，之后启动并退出游戏也不会重新上传。软链接文件夹里的文件在 `(full)` 时同样保留。

多数情况是 `(full)`：Steam 在线时删除或移出、离线时改动再联网、删除后重启 Steam，都遇到过。`(delta)` 只在 Steam 在线时遇到过两次，删除和移出各一次，同样的操作再做又是 `(full)`，Steam 按什么选择还不清楚。软链接里的文件遇到 `(delta)`，以及自动云的文件会怎样，待测：[W6](to-verify.md#w6)。

存在游戏服务器上的进度与 Steam 云无关，删除云文件不影响它。
