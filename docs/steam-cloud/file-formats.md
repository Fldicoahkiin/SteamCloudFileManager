# 本地文件格式

## remotecache.vdf

位置：`{Steam}/userdata/{uid}/{appid}/remotecache.vdf`。它是 Steam 对这个游戏云文件的本地记录，文本格式。

```vdf
"{appid}"
{
    "ChangeNumber"  "12"
    "CompanyName/Saves/slot1.sav"
    {
        "root"              "9"
        "size"              "2048"
        "localtime"         "1733580330"
        "time"              "1733580330"
        "remotetime"        "1733580330"
        "sha"               "…"
        "syncstate"         "1"
        "persiststate"      "0"
        "platformstosync2"  "-1"
    }
}
```

| 字段                      | 含义                                                                                                                                    |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `ChangeNumber`            | 本地已经同步到的变更号，云端每改动一次就增加                                                                                            |
| `root`                    | 文件放在哪个基础目录，见 [Root 路径映射表](../../ROOT_PATH_MAPPING.md)                                                                  |
| `size`、`sha`             | 字节数和 SHA-1                                                                                                                          |
| `localtime`、`remotetime` | 本地和云端版本的时间，Unix 秒；从没上传过时 `remotetime` 是 0                                                                           |
| `time`                    | 另一个 Unix 秒时间，含义不明                                                                                                            |
| `persiststate`            | 0 在云端，1 已移出，2 已删除（[`ECloudStoragePersistState`](https://github.com/SteamDatabase/Protobufs/blob/master/steam/enums.proto)） |
| `platformstosync2`        | 同步到哪些平台的位掩码，`-1` 是全部                                                                                                     |

`syncstate` 没有公开定义，观察到的规律如下（Windows 11，Steam 测试版 1798075442，2026-12-27）。

| 值 | 含义                                                             | 条目的样子                                                                                                |
| -- | ---------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| 1  | 本地与云端一致                                                   | 有大小、SHA-1 和云端时间                                                                                  |
| 2  | 云端有，这台电脑没有下载，例如游戏没安装，或路径不适用于这个系统 | 大小为 0、SHA-1 全是 0                                                                                    |
| 3  | 本地有改动，还没同步到云端                                       | 大小和 SHA-1 是本地文件的；新文件的 `remotetime` 是 0。等待删除时 `persiststate` 是 2，等待移出云端时是 1 |
| 4  | 冲突，本地和云端都改过                                           | 大小和 SHA-1 是本地文件的，`remotetime` 是云端新版本的                                                    |

在 macOS 上抽查了 9 个应用里值为 2 的 525 条，524 条对应的文件在云端；另一条所在的应用一直停在冲突上，记录已经过时。这个应用还有 3 条是 4，同时 `persiststate` 是 2、大小和 SHA-1 都是 0，其中 1 条的文件在云端（2026-12-27）。

不要手动编辑这个文件。记录和实际文件对不上时，Steam 可能重新下载或提示冲突。

<a id="localconfigvdf"></a>

## localconfig.vdf

位置：`{Steam}/userdata/{uid}/config/localconfig.vdf`。它保存这台电脑上的账号设置，文本格式。每个游戏的云同步状态在 `apps/{appid}/cloud/last_sync_state`：

| 值                         | 含义                     |
| -------------------------- | ------------------------ |
| `synchronized`             | 已同步                   |
| `inprogress`               | 正在同步                 |
| `changesincloud`           | 云端有本地还没下载的改动 |
| `changeslocally`           | 本地有还没上传的改动     |
| `changesincloudandlocally` | 两边都有改动             |
| `conflictingchanges`       | 有冲突，要选择保留哪一边 |
| `disabled`                 | 这个游戏关闭了云同步     |

测试时同步结束后 1 到 14 秒写入这个文件，刚结束的同步以 [`cloud_log.txt`](sync.md) 为准。断开连接时改过存档是 `changeslocally`，联网并上传后变回 `synchronized`；两边都改过是 `conflictingchanges`（Windows 11，Steam 测试版 1798075442，2026-12-27）。

同一个 `apps/{appid}` 里还有 `LastPlayed`（上次运行，Unix 秒）和 `Playtime`（总共玩了多少分钟）。没安装的游戏也有。

单个游戏的云同步开关在 `{Steam}/userdata/{uid}/7/remote/sharedconfig.vdf` 的 `apps/{appid}/cloudenabled`，`0` 是关闭，`1` 是打开，切换后立刻写入。这时 `localconfig.vdf` 不会马上更新，`last_sync_state` 还是原来的值（Windows 11，Steam 测试版 1798075442，2026-12-27）。

这两处都没有公开文档。关闭云同步后改动存档，`last_sync_state` 是 `changeslocally`，没有变成 `disabled`；什么时候出现 `disabled`，待测：[W11](to-verify.md#w11)。

## 游戏库的收藏

位置：`{Steam}/userdata/{uid}/config/cloudstorage/cloud-storage-namespace-1.json`，没有公开文档。它是 `[键, 内容]` 的列表，键以 `user-collections.` 开头的是一个收藏，`value` 又是一段 JSON：`id`、`name`，以及加进去的 AppID `added`。`is_deleted` 为真的已经删掉。“收藏夹”的 `id` 是 `favorite`，“已隐藏”是 `hidden`。按条件自动归类的收藏，文件里没有它包含哪些游戏。`sharedconfig.vdf` 里以前的 `tags` 已经不用了（macOS，2026-12-27）。

## appinfo.vdf

位置：`{Steam}/appcache/appinfo.vdf`。它缓存所有应用的配置，包括自动云规则，二进制格式，没有加密。完整的格式说明见 [SteamDatabase/SteamAppInfo](https://github.com/SteamDatabase/SteamAppInfo)。

| 文件头       | 版本 | 变化                                                                         |
| ------------ | ---- | ---------------------------------------------------------------------------- |
| `0x07564427` | 39   |                                                                              |
| `0x07564428` | 40   | 每个条目增加二进制数据的 SHA-1                                               |
| `0x07564429` | 41   | 键名移到文件末尾的字符串表                                                   |
| `0x0756442A` | 42   | 拆成 256 个分片 `appcache/appinfo/appinfo_XX.vdf`，旧文件由 Steam 转换后删除 |

版本号是文件头最低一个字节的十进制值。Windows 上的 Steam 测试版 1797376590 和 1798075442 用第 42 版（2026-12-27）；正式版待测：[W9](to-verify.md#w9)。本工具能读取和修改第 41、42 版的规则。

第 41 版每个应用条目的结构：

| 字段               | 字节 |
| ------------------ | ---- |
| App ID，0 表示结束 | 4    |
| 之后的长度         | 4    |
| 状态               | 4    |
| 更新时间           | 4    |
| 访问令牌           | 8    |
| 文本格式的 SHA-1   | 20   |
| 变更号             | 4    |
| 二进制数据的 SHA-1 | 20   |
| 二进制 VDF         | 其余 |

第 42 版的每个分片依次是文件头、索引、字符串表、数据。文件头 44 字节，都是 4 字节一个数：文件标记、universe、分片序号、分片总数、应用数、索引字节数、字符串数、字符串表字节数、数据字节数、索引加字符串表的 CRC32、前面 40 字节的 CRC32。索引按 App ID 从小到大，每个应用 80 字节：

| 字段                           | 字节 |
| ------------------------------ | ---- |
| App ID                         | 4    |
| 数据的位置                     | 4    |
| 数据的长度                     | 4    |
| 状态                           | 4    |
| 变更号                         | 4    |
| 更新时间                       | 4    |
| 访问令牌                       | 8    |
| 文本格式的 SHA-1，由服务器给出 | 20   |
| 其他，含义不明                 | 28   |

每个应用的数据是二进制 VDF 的 SHA-1（20 字节）加二进制 VDF。以上在 macOS 测试版 Steam 的 256 个分片、787 个应用上逐个核对过。文本格式的 SHA-1 从二进制 VDF 算不出来。

## ufs：自动云规则

```vdf
"ufs"
{
    "quota"        "104857600"
    "maxnumfiles"  "500"
    "savefiles"
    {
        "0"
        {
            "root"       "WinSavedGames"
            "path"       "CompanyName/Saves"
            "pattern"    "*.sav"
            "platforms"
            {
                "1"      "Windows"
            }
            "recursive"  "1"
        }
    }
}
```

`quota` 是每个用户的空间（字节），`maxnumfiles` 是文件数上限。这里的 `root` 是名称，`remotecache.vdf` 里的是数字。`platforms` 是一个小节，值写成 `Windows`、`MacOS`、`Linux` 或 `all`，没有这一节就是所有系统；`recursive` 是整数，只在包含子文件夹时出现。跨平台的 `rootoverrides` 和全部字段见 [Root 路径映射表](../../ROOT_PATH_MAPPING.md)。

**修改本地规则。** Steam 启动时读入这个文件，所以要在 Steam 退出之后写；开着时它用的是内存里的内容。给 App 480（空间 4 KB，开发者没有登记自动云规则）追加一条规则，在第 42 版分片上测过（Windows 11，Steam 测试版 1798075442，2026-12-27）：

- **Steam 会读入规则，但文件传不上去。** 退出游戏时，Steam 按规则找到了文件并尝试上传，服务器对每个文件都返回 42（`No match`），云端没有新文件。直接调用云服务上传带 `%WinAppDataLocal%`、`%GameInstall%` 或 `%WinMyDocuments%` 前缀的文件名，结果相同；不带前缀的可以上传。开发者登记过自动云规则的游戏会不会接受另加的文件夹，待测：[W10](to-verify.md#w10)。
- **规则不会很快消失。** 重启 Steam、在控制台运行 `app_info_update 1` 之后都还在，这期间 480 的应用信息没有更新。应用信息有更新时，Steam 会重新下载，规则应该会被覆盖，没有实际遇到，待测：[W10](to-verify.md#w10)。
- **规则去掉以后，Steam 会把这些文件移出云端。** 下次退出游戏时，`cloud_log.txt` 里对每个不再符合规则的文件写 `Removing from cloud` 和 `Forget OK`，本地文件保留。测试时这些文件本来就没有传上去。
- **可以完全还原。** 换回原来的分片并重启后，全部 256 个分片和写之前逐字节相同。在 macOS 上也是这样。

游戏没有开通云存储时，改本地规则换不来云端空间：维护者用自己的一个没有开通云存储的应用试过，开始上传时服务器返回 15（拒绝访问）。规则写错会让 Steam 同步错误的文件夹。
