# Steam 调试接口

Steam 客户端的界面由内置的 Chromium（CEF）显示，启动时可以打开它的调试接口，即 Chrome DevTools 协议。本工具用它读取所有游戏的云文件列表和下载链接，也通过它让 Steam 客户端调用[云服务接口](delete.md)。登录信息留在 Steam 里，不需要另外登录。

## 开启

- **Windows、Linux：** 启动 Steam 时加参数 `-cef-enable-debugging`。
- **SteamOS：** 设置 → 系统 → 开启开发者模式，再到“开发者”里打开“CEF 远程调试”，然后重启 Steam（菜单在游戏模式里）。Decky Loader 的[安装脚本](https://github.com/SteamDeckHomebrew/decky-installer/blob/main/cli/install_release.sh)用另一种方式：创建空文件 `~/.steam/steam/.cef-enable-remote-debugging`。

默认地址是 `http://127.0.0.1:8080`，端口可以用启动参数 `-devtools-port <端口>` 改，重启 Steam 后才生效。Steam 自己的重启（`SteamClient.User.StartRestart`）会丢掉 `-cef-enable-debugging`，要退出后带参数重新启动（Windows 11，Steam 测试版 1798075442，2026-12-27）。打开 `http://127.0.0.1:8080/json/version` 能看到回应，且 `User-Agent` 带有 `Valve`，说明接口可用。端口被其他程序占用时接口打不开。SteamOS 上 Decky Loader 可能占用 8081，本工具也会试这个端口。待测：[S1](to-verify.md#s1)。

调试接口能控制整个 Steam 界面，本机上的任何程序都能连接。不用时关掉它：去掉启动参数后重启 Steam；SteamOS 上关闭“CEF 远程调试”，用空文件开启的就删掉那个文件。

## 两种用法

- **调用云服务。** 名为 `SharedJSContext`、地址以 `https://steamloopback.host/` 开头的页面是 Steam 界面的后台页面。本工具在里面用 `SteamClient.SharedConnection` 借已登录的连接收发请求。1.3.x 之后的新界面和命令行用这种方式。
- **读取网页。** 在商店页里读取云存储网页上的列表和下载链接。1.3.x 用这种方式。新界面和命令行只用它找没在这台电脑上同步过的应用：云服务接口按应用列出文件，没有找到能列出全部应用的方法（试过 `Cloud.EnumerateUserApps#1`，返回 EResult 2，2026-12-27）。Steam 没有开着商店页时不读，不会另开页面。只在 macOS 上看过，待测：[W17](to-verify.md#w17)。

## 单个游戏的云同步开关

在 `SharedJSContext` 里可以读取和切换，和 Steam“属性 → 常规”里的是同一个开关：

- **读取。** `SteamClient.Apps.RegisterForAppDetails(appid, 回调)` 登记后马上回调一次。`bCloudAvailable` 是游戏有没有云存档，`bCloudEnabledForApp` 是开关，`strCloudBytesUsed` 和 `strCloudBytesAvailable` 是显示用的已用和可用空间。返回的对象有 `unregister()`。
- **切换。** `SteamClient.Apps.ToggleAppSteamCloudEnabled(appid)` 只能切到另一种状态，不能指定开或关，也不返回结果，要先读再切，切完再读一次。

切换后 [`sharedconfig.vdf`](file-formats.md) 里的 `cloudenabled` 立刻改变。关掉再打开以后，开关、`sharedconfig.vdf` 都和原来一样（App 480；macOS，2026-12-27；Windows 11，Steam 测试版 1798075442，2026-12-28）。SteamOS 上待测：[S5](to-verify.md#s5)。

## 重新同步单个游戏

在 `SharedJSContext` 里调用 `SteamClient.Cloud.RetryAppSync(appid)`，和 Steam 云同步出错的提示里“重试”是同一个调用。它马上返回，不给结果，结果在 [`cloud_log.txt`](sync.md) 里。

对没有安装的 App 480 调用，日志里是 `Starting sync (init,)` 或 `Starting sync (eval,)`：Steam 重新比较两边并写入 `remotecache.vdf`，不传输文件，云端有更新时写 `Need to sync … but not attempting now`（macOS，2026-12-27）。已经安装、上次同步失败的游戏会不会重新传输，待测：[W16](to-verify.md#w16)。

## 读取的页面

| 页面                                                                       | 内容                                                                |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| `store.steampowered.com/account/remotestorage`                             | 有云文件的全部应用，包括没安装的                                    |
| `store.steampowered.com/account/remotestorageapp/?appid={appid}&index={n}` | 一个应用的文件，每页 50 个；`index` 是起始序号，依次为 0、50、100…… |

文件列表给出文件夹、文件名、大小、时间和下载链接。文件夹一栏是 Root 名称，例如 `WinSavedGames`；放在 `remote/` 里的文件这一栏是空的。

大小和时间是显示用的文本，格式随语言变化。准确的字节数、SHA-1 和数字 Root 要从 [`remotecache.vdf`](file-formats.md) 读取。

## 注意

- 在已经打开的商店页里用 `fetch` 读取，不要让页面跳转，否则会打乱用户正在看的界面。
- 新建的页面可能没有登录，会跳到登录页。
- 页面结构和启动参数都没有公开承诺，Steam 更新后可能失效。
