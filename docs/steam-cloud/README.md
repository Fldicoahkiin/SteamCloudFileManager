# Steam 云存档技术文档

Steam 云怎么存、怎么同步、怎么删，以及本地文件和接口的格式。Valve 只公开了面向游戏开发者的部分，其余来自协议定义、源码和用户反馈。

| 文档                                          | 内容                                                                    |
| --------------------------------------------- | ----------------------------------------------------------------------- |
| [同步机制](sync.md)                           | 自动云和 Cloud API、同步发生的时机、大小限制、日志                      |
| [删除云文件](delete.md)                       | 删除和移出云端的区别、文件为什么会回来、删不掉时怎么办                  |
| [特殊 App ID](special-app-ids.md)             | App 7、241100、744350                                                   |
| [本地文件格式](file-formats.md)               | `remotecache.vdf`、`localconfig.vdf`、`appinfo.vdf` 和其中的 `ufs` 规则 |
| [Root 路径映射表](../../ROOT_PATH_MAPPING.md) | 数字 Root ID 对应的名称和路径                                           |
| [Steam 调试接口](debug-port.md)               | 读取云文件列表、调用云服务的方式                                        |
| [软链接](symlinks.md)                         | 把云存储目录和别处的文件夹连起来                                        |
| [待测清单](to-verify.md)                      | 还需要在 Windows 和 SteamOS 上确认的结论                                |

## 结论的依据

来源包括 Steamworks 官方文档、公开的协议定义、开源项目和 issue 里的用户反馈，用到的地方附链接。没有附链接的来自本工具的源码和维护者的经验。

以 Windows 和 Linux（SteamOS）的行为为准。需要在这两个平台上再确认的结论标为「待测」，并链接到[待测清单](to-verify.md)里的对应条目。测过的话，欢迎[提交 issue](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues)，附上系统、Steam 版本和 `cloud_log.txt` 的相关几行。

## 路径约定

`{Steam}` 是 Steam 的安装目录：

| 系统                      | 常见位置                                                |
| ------------------------- | ------------------------------------------------------- |
| Windows                   | `C:\Program Files (x86)\Steam`                          |
| Linux、SteamOS            | `~/.steam/steam` 或 `~/.local/share/Steam`              |
| Linux（Flatpak 版 Steam） | `~/.var/app/com.valvesoftware.Steam/.local/share/Steam` |
| Linux（Snap 版 Steam）    | `~/snap/steam/common/.local/share/Steam`                |

`{uid}` 是账号编号，即 `{Steam}/userdata/` 下的数字文件夹名；`{appid}` 是游戏的 App ID。

<a id="维护"></a>

## 维护

这些文档写 Steam 的行为和格式，跟着代码更新。哪部分代码对应哪一篇，见 [AGENTS.md](../../AGENTS.md#文档同步)。

- 直接改成现在的事实，不留“以前写错了”之类的说明。
- 每条结论附上依据。没有在 Windows 或 SteamOS 上确认的标「待测」，并在[待测清单](to-verify.md)里写明怎么测。
- 测完一条：把结论写进对应的文档，注明系统、Steam 版本和测试日期，去掉「待测」，再从清单里删掉这一条。
