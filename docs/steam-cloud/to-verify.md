# 待测清单

这些结论还没有在 Windows 或 Linux（SteamOS）上确认。每条写明怎么测、看什么。编号不重复使用，下一个是 W18 和 S5。

测之前：

- 用不重要的游戏和文件，先备份 `{Steam}/userdata/{uid}/{appid}/` 和游戏存档。
- 用 Steamworks API 的步骤，用本工具 1.3.x 操作；用云服务接口的步骤，用 [Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 或本工具支持这个接口的版本。前者会删除所选应用的全部文件。
- 记下系统版本、Steam 版本（正式版或测试版）和测试时间。
- 云端的结果以[云存储页面](https://store.steampowered.com/account/remotestorage)为准，并保存 `{Steam}/logs/cloud_log.txt` 里对应的几行。

## Windows

<a id="w2"></a>

### W2 App 241100 的删除和本地位置

1. 找到 `{Steam}/steamapps/common/Steam Controller Configs/`，完整备份一份。看 `{Steam}/steamapps/` 里有没有 `appmanifest_241100.acf`，并记录 `{Steam}/userdata/{uid}/241100/remotecache.vdf` 里的 `root` 和文件路径。
2. 用 Steamworks API 删除一个不要的配置，看云端和本地。
3. 用云服务接口删除另一个，重启 Steam，看它会不会回来。

SteamOS 上同样要测。

<a id="w3"></a>

### W3 用 Steamworks API 删除自动云的文件

选一个开发者登记了自动云规则、存档已经在云端的游戏，对一个文件分别调用 `FileDelete` 和 `FileForget`。看返回值、云端和本地各有什么变化。App 480 没有这样的规则，不能用来测。

<a id="w4"></a>

### W4 删除没安装的游戏的云文件

选几个没安装的游戏，两种方式的游戏都要有：一部分使用自动云，一部分使用 Cloud API。看能不能连接、能不能删除，找出成功和失败的游戏有什么不同。

<a id="w6"></a>

### W6 云端删除后，本地副本会怎样

`remote/` 里的文件已知：`(delta)` 同步会删除从云端删除的文件的本地副本，其他情况都保留。

1. 遇到 `(delta)` 时，保存 `cloud_log.txt` 里前后的内容，找出 Steam 什么时候用它。
2. 软链接文件夹里的文件另存一份，看 `(delta)` 时真实文件会不会被删。
3. 用自动云的文件再做一次，看本地副本是被删除、保留，还是重新上传。要用开发者登记了自动云规则的游戏。

<a id="w7"></a>

### W7 App 744350 存的是什么

在聊天里发一张图片，看云存储页面的 744350 里有没有新文件。比较列表里的 SHA-1 和下载内容的 SHA-1。删掉它，看聊天记录里的图片还能不能显示。

<a id="w8"></a>

### W8 超出空间时的 `cloud_log.txt`

不用特意制造，遇到时保存日志原文。

<a id="w9"></a>

### W9 `appinfo.vdf` 的版本

看正式版的 Steam 用的是 `appcache/appinfo.vdf` 还是 `appcache/appinfo/` 分片，并记录文件的前 4 个字节。字节是反序的，第 41 版显示为 `29 44 56 07`，第 42 版显示为 `2A 44 56 07`。

<a id="w10"></a>

### W10 本地规则在其他游戏上的效果

App 480 的结果见[修改本地规则](file-formats.md#appinfovdf)。

1. 退出 Steam，备份 `appcache/appinfo.vdf`；新格式备份整个 `appcache/appinfo/`。
2. 选一个开发者登记了自动云规则的游戏，在设置的实验功能里打开“给游戏加存档规则”，加一条规则，指向一个专门建的测试文件夹，再由本工具重启 Steam。`root` 和开发者的规则相同、不同各试一次。
3. 启动并退出游戏，看 `cloud_log.txt` 里是 `Upload OK` 还是 `Upload No match`。
4. 留着规则，等这个游戏的应用信息更新（`app_info_print <AppID>` 里的 `change number` 变大），看规则还在不在。
5. 去掉规则，由本工具重启 Steam，看文件是不是和备份一样。

单个 `appinfo.vdf` 的格式也要测。

<a id="w11"></a>

### W11 `last_sync_state` 什么时候是 `disabled`

在游戏属性里关闭云同步，不改动存档，启动并退出游戏，看 `localconfig.vdf` 里的 `last_sync_state`。再重启一次 Steam 看，然后重新打开开关。

<a id="w12"></a>

### W12 `pathtransforms` 的 `find` 为空

需要一个能在 Steamworks 后台改自动云规则的应用。

1. 加一条根先决替代，勾选“替换路径”，但不填原始路径，发布。
2. 在 `appinfo.vdf` 里确认 `find` 是空字符串。
3. 运行一次，看文件实际放在哪里：`replace` 有没有插到路径开头。

<a id="w13"></a>

### W13 Root 5 指向哪里

在各个 `remotecache.vdf` 里找 `"root" "5"` 的条目，看 `cloud_log.txt` 和磁盘上对应的文件在哪个文件夹。

<a id="w15"></a>

### W15 用调试接口切换单个游戏的云同步

在新界面里打开 App 480，把页面右上角的“云同步”关掉再打开。每次都看 Steam“属性 → 常规”里的开关有没有跟着变，`sharedconfig.vdf` 里 480 的 `cloudenabled` 是 `0` 还是 `1`。

SteamOS 上同样要测。

<a id="w16"></a>

### W16 重新同步上次失败的游戏

1. 装好 Spacewar（App 480），断开网络后启动并退出它，让退出时的同步失败，再连上网络。
2. 在新界面打开它，点“重新同步”。
3. 看 `cloud_log.txt`：有没有新的 `Starting sync (up,…)` 或 `(down,…)`，文件有没有传输，还是只有 `(eval,)`。

SteamOS 上同样要测。

<a id="w17"></a>

### W17 列出没同步过的游戏

1. 重启 Steam，停在游戏库页面，不打开商店页。打开新界面，和[云存储页面](https://store.steampowered.com/account/remotestorage)比较，看列表里少了哪些游戏。
2. 在 Steam 里打开商店页，在新界面里刷新列表，再比较一次。

SteamOS 的桌面模式和游戏模式各测一次。

## SteamOS

<a id="s1"></a>

### S1 调试接口

在游戏模式的设置里打开“CEF 远程调试”，重启 Steam，再切到桌面模式。看 `http://127.0.0.1:8080/json/version` 有没有回应；没有的话试 8081。再看不加启动参数时，本工具能不能列出文件。

<a id="s2"></a>

### S2 Proton 游戏的存档位置

选一个 Windows 游戏，看存档是不是在游戏所在的 Steam 库的 `steamapps/compatdata/{appid}/pfx/drive_c/users/steamuser/` 下，以及本工具显示的本地路径对不对。

<a id="s3"></a>

### S3 游戏退出时的 `gameprocess_log.txt`

1. 启动一个有云存档的游戏，玩到存档后退出。Proton 游戏和原生游戏各一次。
2. 看 `{Steam}/logs/gameprocess_log.txt` 里有没有 `Remove <AppID> from running list`，每次退出是不是只有一行。
3. 和 `cloud_log.txt` 里 `Starting sync (up,AC Exit,)` 的时间比较，看哪个在前、差多久。

<a id="s4"></a>

### S4 失败时的 `cloud_log.txt`

- **离线：** 切到离线模式，启动并退出游戏。
- **冲突：** 离线时改动存档，同时在另一台设备上改动并上传，再联网启动游戏。

保存日志原文，和[同步机制](sync.md)里的写法对比。
