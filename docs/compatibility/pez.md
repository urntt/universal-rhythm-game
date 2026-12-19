# Phira 谱面包兼容说明

> 状态：M2，对应 `urg-format-pez` 0.1.0-alpha.1（暂定决策 D44）。读取顺序和字段默认值参考 Phira 的 `prpr/src/info.rs` 与 `prpr/src/fs.rs`，只参考行为，不使用其代码。

Phira 谱面包（`.pez`）是一个 zip 压缩包，装着一张谱面、音频、曲绘和一个信息文件。`urg` 也把含信息文件的普通文件夹当作解包后的谱面包。

## 读取顺序

1. 压缩包顶层只有一个文件夹、没有其他文件时，以该文件夹为根，与 Phira 一致。
2. 依次查找 `info.yml`、`info.txt`、`info.csv`，用找到的第一个。三者都没有时，谱面取根目录下按名称排在最前的 `.json` 或 `.pec` 文件，音频和曲绘先用谱面 `META` 中写的文件，没有时取根目录下第一个音频（`mp3`、`ogg`、`wav`、`flac`、`aac`）和图片（`png`、`jpg`、`jpeg`、`bmp`、`gif`、`webp`、`avif`、`ppm`）。
3. 有信息文件时，谱面默认为 `chart.json`，音频默认为 `song.mp3`，曲绘默认为 `background.png`，与 Phira 一致。文件不存在时报告 `pez.missing_resource` 并跳过该资源。
4. `format` 为 `rpe` 时用 [RPE 适配器](rpe.md)读取谱面，为 `pec` 时用 [PEC 适配器](pec.md)，为 `pgr` 时用 [Phigros 官方谱面适配器](pgr.md)，为 `pbc` 时用 [PBC 适配器](pbc.md)。没有写 `format` 时按谱面内容判断。`format` 为其他值，`format: rpe` 而谱面不是 RPE，或谱面不是这四种格式时，整个包拒绝读取并说明原因。

## 信息文件

| 内容 | `info.yml` 字段 | `info.txt` / `info.csv` 的键 | URC |
| --- | --- | --- | --- |
| 曲名 | `name` | `Name` | `metadata.title` |
| 曲师 | `composer` | `Artist`、`Composer`、`Musician` | `metadata.artist` |
| 画师 | `illustrator` | `Illustrator` | `metadata.illustrator` |
| 难度 | `level` | `Level` | 谱面 `level` |
| 谱师 | `charter` | `Charter`、`Designer` | 谱面 `designer` |
| 标签 | `tags` | | `metadata.tags` |
| 谱面 | `chart` | `Chart` | 只用于读取 |
| 音频、曲绘 | `music`、`illustration` | `Music`/`Song`、`Image`/`Picture` | 资源 `music`、`illustration` |
| 解锁视频 | `unlockVideo` | | 资源 `unlock_video`（视频） |
| 偏移 | `offset` | | 加到谱面偏移上，见下文 |
| 其他 | `difficulty`、`previewStart`、`previewEnd`、`aspectRatio`、`backgroundDim`、`lineLength`、`tip`、`intro`、`id`、`uploader`、`holdPartialCover`、`noteUniformScale`、`forceAspectRatio`、`useRpe170Speed`、`useAttachUiFix`、`created`、`updated`、`chartUpdated` 及未知字段 | `AspectRatio`、`BackgroundDim` | 扩展字段 `pez`，写出时还原。`holdPartialCover` 还用于绘制：开启时从遮挡判定线下方来的 Hold 要整条都在线下才隐藏（D318），[Phira 读完谱面后应用信息设置](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/scene/game.rs#L197-L217)。包内省略时按[默认值](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/info.rs#L76-L82)关闭，PBC 谱面自己的开关仍保留。将开启此项的独立 PBC 打包时，信息文件会显式开启（D396）。`lineLength`（默认 6）也用于绘制：没有贴图的判定线长度乘以 `lineLength` / 6（D334）。`noteUniformScale` 开启时音符的大小和大小控制曲线同时放大音符的高度，否则只放大宽度（D335） |

- 信息文件里写了的字段覆盖谱面 `META` 中的同名信息，没写的保留 `META` 的值。
- 三种信息文件都可以是 UTF-8（可带 BOM）或以 BOM 开头的 UTF-16。与 Phira 一样，不是 UTF-8 的文件按旧编码读取：用与 Simai 相同的规则在 GBK 和 Shift-JIS 中选择，并报告 `pez.legacy_encoding`（D375）。Phira 自行猜测编码，个别文件可能与它选得不同。
- `info.txt` 的第一行必须是 `#`（可带 BOM），之后每行 `键: 值`。`info.csv` 第一行是表头，有多行记录时用最后一行。两者的 `Path`、`LastEditTime`、`Length`、`EditTime` 静默忽略，其他不认识的键报告 `pez.ignored_info_key`。与 Phira 一样，难度数值取 `Level` 末尾的数字，如 `IN Lv.13` 为 13。
- `difficulty` 与 `level` 末尾的数字相同时不存入扩展字段，写出时重新算出。

## 偏移

Phira 播放时把谱面偏移（RPE 的 `META.offset` 除以 1000）与信息文件的 `offset`（秒）相加。读取时两者合并为 URC 的谱面偏移；写出时整个偏移写进 `chart.json` 的 `META.offset`，`info.yml` 不写 `offset`，播放效果不变。

## 写出

- `urg convert … --to pez -o song.pez` 写成压缩包，`-o` 给出其他名称时写成解包后的文件夹，`-o -` 把压缩包写到标准输出。包内有 `info.yml`、`chart.json` 和谱面引用的资源，资源路径不变。
- `info.yml` 按 Phira 的字段顺序写出，固定写 `chart: chart.json` 和 `format: rpe`。RPE 的判定线固定为 4000 个画布单位，所以判定线长度（如读自官方谱面或 PEC 的 5175、5278.5，再乘原包的 `lineLength` / 6）不是 4000 时，写成 `lineLength` = 6 × 长度 / 4000，Phira 画出的长度不变，也不报告 `rpe.export.line_length`（D334）。没有音频时报告 `pez.export.no_music`，Phira 无法播放这样的包。
- 一个谱面包只放一张谱面。文档有多张谱面时写第一张有判定线玩法的谱面（或 `--chart` 指定的那张），并报告 `pez.export.one_chart`。
- 资源名与 `chart.json` 或信息文件重名时报告 `pez.export.reserved_path`，该资源被覆盖。
- 加 `--keep-source` 时，包内另有 `urg-source.json`，保存转换前的 URC 文档和 `chart.json`、`info.yml` 的哈希，格式见 [URC 规范](../specifications/urc/README.md#随其他格式的谱面包附带)。再次读取时，这两个文件都没变就恢复原文档（报告 `urc.source.restored`），例如 Simai 转来的谱面包读回后仍是圆环式谱面；任何一个被改过时照常读取包内的谱面，报告 `urc.source.outdated`。Phira 只读信息文件指定的文件，多出的 `urg-source.json` 不影响游玩，但还没有用 Phira 实际验证。

## 扩展字段

命名空间 `pez`，版本 1，存在文档 `metadata.extensions` 中。`data` 是信息文件中 URC 没有对应字段的键值，键名保持 `info.yml` 原文（驼峰式）。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `format.unreadable` | 错误 | 信息文件损坏、谱面缺失或格式不受支持 |
| `pez.missing_resource` | 警告 | 信息文件指定的音频、曲绘或解锁视频不在包内 |
| `pez.missing_music` | 警告 | 没有信息文件，包内也找不到音频 |
| `pez.invalid_info_line` | 警告 | `info.txt` 中有一行不是 `键: 值` |
| `pez.invalid_info_value` | 警告 | 字段类型不对，如 `offset` 不是数字；该字段不使用，原值保留在扩展字段 |
| `pez.ignored_info_key` | 警告 | `info.txt` 或 `info.csv` 中有不认识的键 |
| `pez.legacy_encoding` | 警告 | 信息文件不是 UTF-8，按 GBK 或 Shift-JIS 读取（消息中注明），写出时改为 UTF-8 |
| `pez.invalid_info_text` | 警告 | 信息文件既不是有效的 UTF-8，也不能按 GBK 或 Shift-JIS 读取（或以 BOM 开头却不是有效的 UTF-16）；无效字节被替换 |
| `pez.export.no_music` / `pez.export.one_chart` / `pez.export.reserved_path` | 警告 | 见“写出” |
| `urc.source.restored` | 提示 | 包里附带的原始 URC 数据已恢复 |
| `urc.source.outdated` / `urc.source.invalid` | 警告 | 附带的原始 URC 数据已过期或无法读取，照常读取包内的谱面 |

## 已知限制

- `info.yml` 用 `serde_norway` 解析。它与 Phira 使用的 `serde_yaml` 同样基于 libyaml，对 YAML 的理解应当一致，但尚未用真实谱面包逐项核对。
