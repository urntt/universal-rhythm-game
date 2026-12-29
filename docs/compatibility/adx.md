# AstroDX 谱面包兼容说明

> 状态：M2，对应 `urg-format-adx` 0.1.0-alpha.1（暂定决策 D47）。包结构依据 AstroDX 的[安装说明](https://wiki.astrodx.com/en/install/android)，谱面本身按 [Simai 兼容说明](simai.md)读写。《Unary》的 ADX 已通过工具链往返，见[兼容性清单](README.md#unary)。还没有在 AstroDX 中实际导入过 `urg` 写出的包。

AstroDX 的谱面包（`.adx`）是改了扩展名的 zip 压缩包，里面放一个或多个关卡文件夹。每个关卡文件夹就是一首 Simai 歌曲：

| 文件 | 内容 | 是否必需 |
| --- | --- | --- |
| `maidata.txt` | 各难度的谱面 | 必需 |
| `track.mp3` 或 `track.ogg` | 音频 | AstroDX 必需 |
| `bg.*`（如 `bg.jpg`、`bg.png`） | 曲绘 | 可选 |
| `pv.mp4` | 视频，AstroDX 只认这个名字 | 可选 |

`urg` 读取普通的 Simai 文件夹时也按这张表找资源，规则由 `urg_format_simai::folder` 统一定义。

## 读取

1. 包内每个含 `maidata.txt` 的文件夹都算一个关卡，按路径排序。中文或日文系统上压缩、没有 UTF-8 标记的文件名按 GBK 或 Shift-JIS 读取（D369），关卡文件夹名不会变成乱码。文件名不分 ASCII 大小写，`MAIDATA.TXT` 也算（D365）。压缩工具生成的 `__MACOSX/` 文件夹不算。
2. 默认读取第一个关卡；包里还有其他关卡时报告 `adx.more_levels`。库函数 `urg_format_adx::import` 和命令行的 `--level <文件夹名>`（`urg info`、`validate`、`import`、`convert`）按文件夹名指定关卡，`.` 表示包的顶层，末尾的 `/` 可省略；指定的关卡不存在时报错并列出已有的关卡。`urg info` 在包里有多个关卡时列出全部关卡和正在读取的那个，JSON 输出中为 `package_levels` 和 `package_level`。`urg batch` 把有多个关卡的 `.adx` 压缩包拆成每个关卡一项，输出以包名下的关卡文件夹命名；解包后的文件夹本来就按关卡文件夹逐个查找。
3. 关卡文件夹中直接放着的 `track.*`、`bg.*`、`pv.*` 成为资源，同样不分大小写；同名多个时优先取大小写完全一致的，再取名称排序最前的一个；子文件夹里的文件不读。找不到 `track.*` 时报告 `simai.missing_music`。
4. 音频不是 mp3 或 ogg、视频不是 mp4 时报告 `adx.unsupported_file`，资源照常读入。

按 [D763](../decisions/701-800.md#d763)，在桌面和网页转换页打开多曲目包时，若目录可读但当前谱面损坏，仍可手动选择其他曲目。不会自动略过损坏的谱面。

命令行按扩展名 `.adx` 识别谱面包，也会把不含 `urc.json` 和 Phira 信息文件、但含 `maidata.txt` 的 zip 压缩包（如 `.adx.zip`）当作谱面包。文件夹本身没有可识别的谱面、但直接包含的某个子文件夹里有 `maidata.txt` 时，按解包后的谱面包读取，例如 `-o` 为文件夹时写出的结构。

## 写出

- `urg convert <谱面> --to adx -o song.adx` 写出压缩包，`-o` 为文件夹时写出解包后的结构。
- 包内只有一个关卡文件夹，以曲名命名：路径分隔符、Windows 禁用字符和控制字符换成 `_`，去掉首尾空格和句点，最多 100 个字符，曲名为空时用 `level`。
- 每张圆环式谱面写进 `maidata.txt`，写法与 [Simai 写出](simai.md#写出)相同；判定线式谱面先按[跨玩法转换](conversion.md)转成圆环式。
- 第一个音频、曲绘和视频改名为 `track`、`bg`、`pv`，保留原扩展名。一首歌只能有一个，后面的同类资源保留原路径并报告 `simai.extra_resource`。其他资源保留原路径。
- 文档没有音频时报告 `adx.export.missing_music`；音频不是 mp3 或 ogg、视频不是 mp4 时报告 `adx.export.unsupported_file`，文件照常写出，需要自己转换格式。
- 加 `--keep-source` 时，关卡文件夹中另有 `urg-source.json`，保存转换前的 URC 文档和 `maidata.txt` 的哈希，格式见 [URC 规范](../specifications/urc/README.md#随其他格式的谱面包附带)。再次读取时只有清单记录的文件名与选中关卡实际使用的谱面名完全一致、内容也没变，才恢复原文档（报告 `urc.source.restored`），例如 RPE 转来的关卡读回后仍是判定线谱面；改过时照常读取，报告 `urc.source.outdated`。这个文件不算资源。AstroDX 是否会忽略它还没有实际验证。
- 使用 `--as-written` 时直接读取选中关卡的 `maidata.txt`，跳过原稿恢复。库中对应 `urg_format_adx::import_with_policy` 和 `urg_urc::source::SourcePolicy::AsWritten`，关卡选择和资源识别规则不变。
- 按 [D560](../decisions/501-600.md#d560)，请求恢复且所选目录列有 `urg-source.json` 时，读取回调未返回该文件也会报告 `urc.source.invalid`，保留成品和原关卡的媒体。
- 按 [D561](../decisions/501-600.md#d561)，CLI 先检查整包目录，再按所选关卡的完整目录名读取媒体。`--level A` 不读取 `AA/` 下的资源。`batch validate` 分关卡报告损坏的引用资源。

## 已知限制

- 一次只读一个关卡（批量处理时逐个读取），写出时每个包只有一个关卡，多关卡的包不能整体往返。
- AstroDX 的合集（`collections` 文件夹和 `manifest.json`）不读也不写。
- 不检查音频和视频的实际编码，只看扩展名。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `adx.more_levels` | 警告 | 包里有多个关卡，只读了第一个 |
| `adx.unsupported_file` | 警告 | 读取时发现 AstroDX 不能播放的音频或视频 |
| `adx.export.missing_music` | 警告 | 写出的关卡没有音频 |
| `adx.export.unsupported_file` | 警告 | 写出的音频不是 mp3 或 ogg，或视频不是 mp4 |
| `adx.export.reserved_path` | 警告 | 某个资源名为 `maidata.txt`，会被谱面覆盖 |
| `simai.missing_music` | 警告 | 关卡或 Simai 文件夹里没有 `track.*` |
| `simai.extra_resource` | 警告 | 同类资源多于一个，多出的保留原路径 |
| `urc.source.restored` | 提示 | 关卡附带的原始 URC 数据已恢复 |
| `urc.source.outdated` / `urc.source.invalid` | 警告 | 附带的原始 URC 数据已过期或无法读取，照常读取 `maidata.txt` |
