# 待测清单

这些结论还没有在 Windows 或 Linux（SteamOS）上确认。每条写明怎么测、看什么。编号不重复使用，下一个是 W15 和 S3。

测之前：

- 用不重要的游戏和文件，先备份 `{Steam}/userdata/{uid}/{appid}/` 和游戏存档。
- 用 Steamworks API 的步骤，用本工具 1.3.x 操作；用云服务接口的步骤，用 [Steam-Cloud-Delete](https://github.com/akuanoishi/Steam-Cloud-Delete) 或本工具支持这个接口的版本。前者会删除所选应用的全部文件。
- 记下系统版本、Steam 版本（正式版或测试版）和测试时间。
- 云端的结果以[云存储页面](https://store.steampowered.com/account/remotestorage)为准，并保存 `{Steam}/logs/cloud_log.txt` 里对应的几行。

## Windows

<a id="w1"></a>

### W1 `syncstate` 的含义

1. 记录一个已同步文件的 `remotecache.vdf` 条目。
2. 断网，启动游戏并改动存档，退出后再看条目。
3. 联网，等 Steam 同步完，再看一次。

看 `syncstate`、`size`、`sha`、`remotetime` 各怎么变，以及什么时候出现 2。

<a id="w2"></a>

### W2 App 241100 的删除和本地位置

1. 找到 `{Steam}/steamapps/common/Steam Controller Configs/`，完整备份一份。看 `{Steam}/steamapps/` 里有没有 `appmanifest_241100.acf`，并记录 `{Steam}/userdata/{uid}/241100/remotecache.vdf` 里的 `root` 和文件路径。
2. 用 Steamworks API 删除一个不要的配置，看云端和本地。
3. 用云服务接口删除另一个，重启 Steam，看它会不会回来。

App 7 也按第 3 步测一次，但只删 `serverbrowser_hist.vdf`，不要动 `sharedconfig.vdf`；需要能单独删除一个文件的工具。SteamOS 上同样要测。

<a id="w3"></a>

### W3 用 Steamworks API 删除自动云的文件

选一个存档不在 `remote/` 里的游戏，对一个文件分别调用 `FileDelete` 和 `FileForget`。看返回值、云端和本地各有什么变化。

<a id="w4"></a>

### W4 删除没安装的游戏的云文件

选几个没安装的游戏，两种方式的游戏都要有：一部分使用自动云，一部分使用 Cloud API。看能不能连接、能不能删除，找出成功和失败的游戏有什么不同。

<a id="w5"></a>

### W5 直接放进 `remote/` 的文件会不会同步

1. 选一个使用 Cloud API 的游戏，在 `remote/` 里直接放一个新文件，启动并退出游戏，看云端。
2. 换成放在软链接文件夹里的文件，再测一次。
3. 用本工具上传后修改这个文件，看 Steam 会不会自动上传改动。

<a id="w6"></a>

### W6 云端删除后，本地副本会怎样

用云服务接口删除一个文件，保留本地副本，然后同步。`remote/` 里的文件和自动云的文件各测一次，看本地副本是被删除、保留，还是重新上传。记下日志里是 `(full)` 还是 `(delta)`。

再测一次软链接：链接指向一个专门建的测试文件夹，里面的文件另存一份，看真实文件会不会被删。

<a id="w7"></a>

### W7 App 744350 存的是什么

在聊天里发一张图片，看云存储页面的 744350 里有没有新文件。删掉它，看聊天记录里的图片还能不能显示。

<a id="w8"></a>

### W8 失败时的 `cloud_log.txt`

- **断网：** 断开网络后启动并退出游戏。
- **冲突：** 电脑甲断网玩一次并退出；电脑乙联网玩同一个游戏并退出；甲再联网启动游戏。
- **超出空间：** 不用特意制造，遇到时保存。

保存日志原文，并和 Linux 上的写法对比。

<a id="w9"></a>

### W9 `appinfo.vdf` 的版本

看正式版和测试版的 Steam 用的是 `appcache/appinfo.vdf` 还是 `appcache/appinfo/` 分片，并记录文件的前 4 个字节。字节是反序的，第 41 版显示为 `29 44 56 07`，第 42 版显示为 `2A 44 56 07`。

<a id="w10"></a>

### W10 本地规则什么时候被覆盖

1. 退出 Steam，备份 `appcache/appinfo.vdf`；新格式备份整个 `appcache/appinfo/`。
2. 在设置的实验功能里打开“给游戏加存档规则”，给一个测试游戏加一条规则，指向一个专门建的测试文件夹，再由本工具重启 Steam。
3. 看 Steam 能不能正常启动，在 Steam 控制台里用 `app_info_print <AppID>` 看规则有没有读进去，过多久从文件里消失。
4. 规则还在和消失以后各启动一次游戏，看测试文件夹里的文件有没有上传。
5. 去掉规则，由本工具重启 Steam，看文件是不是和备份一样。

单个 `appinfo.vdf` 和分片两种格式都要测。macOS 的分片格式已经做过第 1、2、5 步，第 3 步没等到规则消失；第 4 步要一个装在本机的测试游戏。

<a id="w11"></a>

### W11 同步状态和云同步开关

1. 选一个测试游戏，记录 `localconfig.vdf` 里它的 `last_sync_state`。
2. 断网玩一次并退出，再看一次；联网同步完，再看一次。记下文件过多久才更新。
3. 在游戏属性里关闭云同步，看 `last_sync_state` 和 `sharedconfig.vdf` 里的 `cloudenabled` 各怎么变，再重新打开。

<a id="w12"></a>

### W12 `pathtransforms` 的 `find` 为空

需要一个能在 Steamworks 后台改自动云规则的应用。

1. 加一条根先决替代，勾选“替换路径”，但不填原始路径，发布。
2. 在 `appinfo.vdf` 里确认 `find` 是空字符串。
3. 运行一次，看文件实际放在哪里：`replace` 有没有插到路径开头。

<a id="w13"></a>

### W13 Root 5 指向哪里

在各个 `remotecache.vdf` 里找 `"root" "5"` 的条目，看 `cloud_log.txt` 和磁盘上对应的文件在哪个文件夹。

<a id="w14"></a>

### W14 游戏退出时的 `gameprocess_log.txt`

1. 启动一个有云存档的游戏，玩到存档后退出。
2. 看 `{Steam}/logs/gameprocess_log.txt` 里有没有 `Remove <AppID> from running list`，每次退出是不是只有一行。
3. 和 `cloud_log.txt` 里 `Starting sync (up,AC Exit,)` 的时间比较，看哪个在前、差多久。

SteamOS 上同样要测，Proton 游戏和原生游戏各一次。

## SteamOS

<a id="s1"></a>

### S1 调试接口

在游戏模式的设置里打开“CEF 远程调试”，重启 Steam，再切到桌面模式。看 `http://127.0.0.1:8080/json/version` 有没有回应；没有的话试 8081。再看不加启动参数时，本工具能不能列出文件。

<a id="s2"></a>

### S2 Proton 游戏的存档位置

选一个 Windows 游戏，看存档是不是在游戏所在的 Steam 库的 `steamapps/compatdata/{appid}/pfx/drive_c/users/steamuser/` 下，以及本工具显示的本地路径对不对。
