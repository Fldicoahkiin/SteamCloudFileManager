# 特殊 App ID

Steam 自己的功能也用 App ID 存云文件。它们不在游戏库里，但会出现在[云存储页面](https://store.steampowered.com/account/remotestorage)上。名称来自 Steam 的公开接口 [`ICommunityService/GetApps`](https://api.steampowered.com/ICommunityService/GetApps/v1/?appids%5B0%5D=7&appids%5B1%5D=241100&appids%5B2%5D=744350)。

| App ID | 名称                | 存什么                                        |
| ------ | ------------------- | --------------------------------------------- |
| 7      | Steam Client        | Steam 客户端在各设备间共享的设置              |
| 241100 | Steam Input Configs | Steam Input 手柄配置                          |
| 744350 | Steam Chat Images   | 聊天里发送的图片。待测：[W7](to-verify.md#w7) |

## App 7：Steam Client

用户反馈的云存储页面上有两个 Steam 自己的文件（[#14](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/14)、[#34](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/34)）：

- `sharedconfig.vdf`：客户端在各设备间共享的设置
- `serverbrowser_hist.vdf`：服务器浏览器的记录

**删除。** Steamworks API 删不掉，云服务接口可以，重启 Steam 后不会自己回来，见[删除云文件](delete.md#文件为什么会回来)。全部删除会连同 `sharedconfig.vdf` 一起删掉，先下载备份。

**里面出现了游戏存档。** #14 和 #34 的 App 7 里都有《赛博朋克 2077》的存档，文件夹显示为 `WinSavedGames`；#14 还有《漫威蜘蛛侠：重制版》的存档。这些文件不属于 App 7，原因没有查明。

## App 744350：Steam Chat Images

`Cloud.EnumerateUserFiles` 给出的 SHA-1 可能和文件内容不一致。查过的一张图片，两个下载地址给出同样的内容，大小和列表一致，MD5 也和存储服务器返回的 `Content-MD5` 一致，只有 SHA-1 对不上（macOS，2026-12-26）。本工具备份时会保存这样的文件并注明；改动云端前的备份仍然要求 SHA-1 一致。待测：[W7](to-verify.md#w7)。

## App 241100：Steam Input Configs

也叫 Steam Controller Configs。存每个账号的手柄配置和自己保存的模板。Valve 自带的模板随客户端安装，不在这里。

- 云端的文件路径形如 `{uid}/config/{appid}/….vdf`，每个游戏一个文件夹。待测：[W2](to-verify.md#w2)。
- 本地位置是 `{Steam}/steamapps/common/Steam Controller Configs/{uid}/config/`（[Steam 社区的用户反馈](https://steamcommunity.com/discussions/forum/1/628941283089458738/)）。Windows 和 SteamOS 上的位置待测：[W2](to-verify.md#w2)。

**删除。** 云服务接口可以删掉（[#14](https://github.com/Fldicoahkiin/SteamCloudFileManager/issues/14)），手柄布局会重置（[Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 的说明）。本地副本留着的话，Steam 可能重新上传；待测：[W2](to-verify.md#w2)。以后调整手柄布局，会产生新的配置文件。
