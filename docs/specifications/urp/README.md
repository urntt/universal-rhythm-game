# URP 插件包规范草案

> 状态：**草案，暂定。** 机器可读的 JSON Schema（draft 2020-12）见 [`schemas/urp/plugin.schema.json`](../../../schemas/urp/plugin.schema.json)，由 `urg_plugin::package::Description` 生成，测试保证两者一致（D213）。本文描述 `urg-plugin` 0.1.0-alpha.1 实际读取的插件包和 `plugin.json`（D207），插件接口本身（API 版本 0.1.0）仍在设计中。本规范按 [CC0-1.0](../../../LICENSES/CC0-1.0.txt) 发布。

## 容器

| 形式 | 内容 |
| --- | --- |
| `.urp` 文件 | ZIP 压缩包，根目录下有 `plugin.json` |
| 文件夹 | 与压缩包相同的布局，用于开发中的插件；读取时不跟随符号链接 |

除了 `plugin.json` 和入口文件，包内其他文件（图片、音效等）由插件自己使用，不规定布局。路径使用 `/` 分隔，指向包外的路径、含 NUL 或冒号的路径，以及压缩包或文件夹中的符号链接在读取时被跳过，并列为问题。未打包的插件文件夹也检查文件名冲突（D394）。压缩包中用 `\` 分隔文件夹的文件名按 `/` 读取；两个文件忽略大小写后同名，或一个文件名同时是另一个文件的文件夹时，整个包以 `PackageError::ClashingFiles` 拒绝（D379）。文件名按 UTF-8 读取，无论压缩包是否标记了 UTF-8；不是 UTF-8 的文件名不猜测旧编码，直接跳过并列为问题（D383）。读取时只取 `plugin.json` 和文件列表，不运行插件，也不把文件解压到磁盘。

`Limits` 默认允许 10000 个条目、解压后合计 1 GiB。ZIP 按归档中的条目计数，文件夹按遍历到的条目计数，包括显式目录和被跳过的条目，根目录本身不计。文件夹内名称不合规的普通文件同样占用字节额度，跳过的目录或链接不再向下遍历。`plugin.json` 最大 1 MiB，读取到的字节数必须与文件列表中的大小一致。编辑期间若大小发生变化，请保存后重新读取（D426）。

## `plugin.json`

```json
{
    "id": "com.example.metronome",
    "name": "Metronome",
    "version": "1.2.0",
    "api": "^0.1",
    "permissions": ["chart_read", "audio"],
    "dependencies": { "com.example.base": ">=1.0" },
    "entries": [
        { "kind": "lua", "path": "main.lua" },
        { "kind": "native", "path": "lib/metronome.so", "platforms": ["linux-x86_64"] }
    ]
}
```

| 字段 | 必填 | 含义 |
| --- | --- | --- |
| `id` | 是 | 插件标识，两个插件不能相同 |
| `name` | 否 | 显示名称 |
| `version` | 是 | 插件版本，[语义化版本](https://semver.org/lang/zh-CN/) |
| `api` | 否 | 支持的插件接口版本范围，如 `^0.1`；省略时视为都支持 |
| `permissions` | 否 | 需要的权限，见下文 |
| `dependencies` | 否 | 依赖的插件 ID 到版本范围的映射 |
| `entries` | 否 | 要加载的入口，按列出的顺序加载；没有入口的包列为问题 |

### 权限

`chart_read`（读取当前谱面）、`rendering`（绘制）、`audio`（播放和处理声音）、`input`（获取游玩输入）和 `storage`（保存插件自己的数据）随启用插件一起授予。`chart_write`（修改编辑器中打开的工程）、`files`（访问玩家选择的文件）、`network`（联网）和 `devices`（连接外设）需要玩家单独授予，未授予时插件不加载。

### 入口

| 字段 | 含义 |
| --- | --- |
| `kind` | `lua`（Lua 脚本，`.lua`）、`wasm`（WebAssembly 模块，`.wasm`）或 `native`（原生库） |
| `path` | 包内文件路径，文件必须存在，扩展名与 `kind` 相符 |
| `platforms` | 适用的平台，省略时适用于所有平台 |

平台名为 `操作系统-架构`，沿用 Rust 的命名，如 `linux-x86_64`、`windows-x86_64`、`macos-aarch64` 和 `android-aarch64`；网页为 `web`。原生库必须列出至少一个平台，不能列 `web`，扩展名按平台为 `.dll`（Windows）、`.dylib`（macOS 和 iOS）或 `.so`（其他）。

在某个平台上加载的入口是没有列平台或列了该平台的入口。原生库只在宿主允许时加载，网页上从不加载。

## 校验与加载

读取成功后，`urg_plugin::package::Contents::check` 列出包本身的问题：没有入口、入口文件缺失、扩展名不符、原生库的平台不对，以及被跳过的文件。依赖是否满足、版本是否兼容和加载顺序由 `urg_plugin::load_order` 检查（D155），与包的读取分开。

## 待讨论

- 插件接口（Lua 与 WebAssembly 的宿主函数）、权限的细分和签名尚未设计。
- 平台名沿用 `os-arch`，是否需要区分 C 运行库等更细的目标待定（D207）。
