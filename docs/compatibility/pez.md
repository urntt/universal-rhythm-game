# Phira 谱面包兼容说明

> 状态：M2，对应 `urg-format-pez` 0.1.0-alpha.1（暂定决策 D44）。读取顺序和字段默认值参考 Phira 的 `prpr/src/info.rs` 与 `prpr/src/fs.rs`，只参考行为，不使用其代码。

Phira 谱面包（`.pez`）是一个 zip 压缩包，通常装着一张谱面、音频、曲绘和一个信息文件。`urg` 也把含信息文件的普通文件夹当作解包后的谱面包。

## 读取顺序

桌面和网页播放器、转换页及独立网页转换器在手选格式后按指定格式读取。自动识别 ZIP 时先查根目录的 `urc.json`、Phira 信息文件和 AstroDX 的 `maidata.txt`。没有这些标识且文件名以 `.pez` 结尾时，仍按下列规则读取，不区分扩展名大小写（[D559](../decisions/501-600.md#d559)）。普通 `.zip` 没有这些标识时可手选 PEZ。CLI 沿用指定格式优先、其次看已知扩展名的规则。

1. 压缩包顶层只有一个文件夹、没有其他文件时，以该文件夹为根，与 Phira 一致。
2. 依次查找 `info.yml`、`info.txt`、`info.csv`，用找到的第一个。三者都没有时，谱面取根目录下按名称排在最前的 `.json`、`.pec` 或 `.pbc` 文件（跳过 `urg-source.json`），音频和曲绘先用谱面 `META` 中写的文件，没有时取根目录下第一个音频（`mp3`、`ogg`、`wav`、`flac`、`aac`）和图片（`png`、`jpg`、`jpeg`、`bmp`、`gif`、`webp`、`avif`、`ppm`）。
3. 有信息文件时，谱面默认为 `chart.json`，音频默认为 `song.mp3`，曲绘默认为 `background.png`，与 Phira 一致。音频或明确指定的曲绘、解锁视频不存在时报告 `pez.missing_resource` 并跳过该资源。未指定曲绘且包内没有默认曲绘时静默跳过。谱面必须是包内列出的文件，子目录用 `/` 分隔，大小写要与实际路径相符。信息文件和 `urg-source.json` 不能用作谱面。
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
| 其他 | `difficulty`、`previewStart`、`previewEnd`、`aspectRatio`、`backgroundDim`、`lineLength`、`tip`、`intro`、`id`、`uploader`、`holdPartialCover`、`noteUniformScale`、`forceAspectRatio`、`useRpe170Speed`、`useAttachUiFix`、`created`、`updated`、`chartUpdated` 及未知字段 | `AspectRatio`、`BackgroundDim` | 扩展字段 `pez`，写出时还原。`holdPartialCover` 还用于绘制：开启时从遮挡判定线下方来的 Hold 要整条都在线下才隐藏（D318），[Phira 读完谱面后应用信息设置](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/scene/game.rs#L197-L217)。包内省略时按[默认值](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/info.rs#L76-L82)关闭，PBC 谱面自己的开关仍保留。将开启此项的独立 PBC 打包时，信息文件会显式开启（D396）。`lineLength`（默认 6）也用于绘制：没有贴图的判定线长度乘以 `lineLength` / 6（D334）。`noteUniformScale` 开启时音符的大小和大小控制曲线同时放大音符的高度，否则只放大宽度（D335）。播放器按 `backgroundDim` 调整背景上的遮罩：Phira 的默认值 0.6 对应播放器平常的暗度，0 不加遮罩，越接近 1 越暗（D797） |

- 信息文件里写了的字段覆盖谱面 `META` 中的同名信息，没写的保留 `META` 的值。
- 三种信息文件都可以是 UTF-8（可带 BOM）或以 BOM 开头的 UTF-16。与 Phira 一样，不是 UTF-8 的文件按旧编码读取：用与 Simai 相同的规则在 GBK 和 Shift-JIS 中选择，并报告 `pez.legacy_encoding`（D375）。Phira 自行猜测编码，个别文件可能与它选得不同。
- `info.txt` 的第一行必须是 `#`（可带 BOM），之后每行 `键: 值`。`info.csv` 第一行是表头，有多行记录时用最后一行。两者的 `Path`、`LastEditTime`、`Length`、`EditTime` 静默忽略，其他不认识的键报告 `pez.ignored_info_key`。与 Phira 一样，难度数值取 `Level` 末尾的数字，如 `IN Lv.13` 为 13。
- `difficulty` 与 `level` 末尾的数字相同时不存入扩展字段，写出时重新算出。
- 按 [D783](../decisions/701-800.md#d783) 保留未提取的扩展字段之间的相对顺序。已识别的元数据按写出器约定排列，输入 YAML 的注释和排版不会保留。
- 导出 PEZ 时，若 URC 分开记录难度名和数字等级，`info.yml` 将两者合写，例如 `Re:Master Lv.14`、`Expert Lv.10+`。已有的完整标签（如 `IN Lv.14`）、非数字等级和没有难度名的原始等级保持原样。此显示规则不修改内谱、音符或难度定数。
- 按 [D558](../decisions/501-600.md#d558)，`import_with_missing` 另列可补选的安全路径。播放器或独立转换器补齐相应文件时恢复资源关联。未补选时仍跳过，`unlockVideo` 仍写回解锁视频字段，不绑定为谱面背景。成功恢复内嵌原谱时使用原谱声明。

## 偏移

[Phira 计时](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/scene/game.rs#L801-L806)会把谱面偏移（如 RPE 的 `META.offset` 除以 1000）和信息文件的 `offset`（秒）相加。读取时两者合并为 URC 的谱面偏移。写出时从合并后的值重新计算，避免重复应用旧信息文件中的偏移。

- RPE 的 `META.offset` 只能写整数毫秒。使用与单独导出 RPE 相同的取整规则，再把非零差值按秒写入 `info.yml` 的 `offset`。例如 −1.5 毫秒拆成 −1 毫秒和 −0.0005 秒，+0.5 毫秒拆成 1 毫秒和 −0.0005 秒。整数毫秒不写补偿项（D439）。
- 补偿项按 YAML 浮点数保存。读回能还原原偏移时，包的报告省去 `rpe.export.offset_rounded`。余数需要近似时改报 `pez.export.offset_rounded`。极小的余数若转成十进制后分母超出 URC 可读范围，保留内谱的整数偏移和原取整警告。播放器仍受浮点精度限制。
- PEC、PGR 和 PBC 继续将偏移交给内谱，不写信息文件偏移。精度限制与这些格式直接导出相同。

### 正偏移与零拍首音

Phira 把歌曲到达偏移前的谱面时钟保持在零。若此时已有需要判定的零拍音符，自动演示会立即触发它。按 [D743](../decisions/701-800.md#d743)，导出 PEZ 时只检查所选难度，满足下列条件就给成品留出前奏。

- 偏移为正，且第零拍有判定音符，或有动画早于第零拍开始。[D744](../decisions/701-800.md#d744) 增加了动画条件，首拍休止时开头的 Touch 和星星也可能已经在移动。只有假音符且没有提前开始的动画时不调整。
- 同时有圆环式和判定线式谱面。圆环式转判定线后会保留这两个视图。只含判定线的原生谱面保留原拍位。
- 时间可整体平移。单线 BPM 倍率不为一、GIF 时间轨道、动画表达式或按拍位保存的 RPE 变速扩展都会阻止平移。遇到这些情况或原生判定线谱面时，给出 `pez.export.early_start` 提示。

把偏移向上取到整数毫秒作为前奏长度，加在第一段 BPM 的开头。原偏移减去这段时长，所有音符头尾、后续 BPM 变化、判定线动画和判定轨道加上等长的拍数。RPE 另从第零拍开始保持首段流速的起值，防止把第一段渐变延伸到前奏。以整数毫秒平移保持 PBC 时间网格。新偏移在 −1 毫秒与 0 之间，不包括 −1 毫秒。RPE 的不足一毫秒部分仍用上面的补偿规则。

只有导出的内谱和相应的包偏移使用新原点。音符在歌曲里的时刻不变，各格式原有的数值精度限制仍适用。举例来说，偏移为 0.5 秒、起始速度为 120 BPM 的第零拍音符改写为偏移为零的第一拍音符。保留在包内的原稿、编辑中的 URC 和单独导出的 RPE、PEC 仍用原拍位。单独写出 PBC 或官方 JSON 时，只有提前开始的动画触发平移。用 `--as-written` 核对成品时，应按歌曲时间比较。

## 写出

`urg convert … --to pez -o song.pez` 写成 ZIP 压缩包，`-o` 给出其他路径时写成解包后的文件夹，`-o -` 把压缩包写到标准输出。包内有 `info.yml`、一张谱面和谱面引用的资源，资源路径不变。

`export`、`convert` 和 `batch convert` 仅在 `--to pez` 时接受 `--pez-format`。省略时默认写 RPE，读取其他编码的包后要按原编码导出时也应显式选择。预演与实际打包调用同一编码器，单文件格式报告的近似与丢失仍会列出（D397）。这四个值与 [Phira 谱面格式枚举](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/info.rs#L6-L13)一致。

| 选项值与 `info.yml` 的 `format` | `chart` 文件 | 未缩放的线长（画布单位） |
| --- | --- | --- |
| [`rpe`](rpe.md) | `chart.json` | 4000 |
| [`pec`](pec.md) | `chart.pec` | 5278.5 |
| [`pgr`](pgr.md) | `chart.json` | 5175，按 3:2 画布计算 |
| [`pbc`](pbc.md) | `chart.pbc` | 由 PBC 自身的设置决定 |

- RPE、PEC 和官方 JSON 在信息文件中用 `lineLength` 补偿单文件无法表达的线长。该值是 6 乘以原显示长度再除以目标的固有线长。PBC 自己记录线长，信息文件保留原包的缩放倍率。值为默认的 6 时省略。线长已由包表达的情况下不再报告单文件的线长丢失（D334）。
- 一个包只放一张谱面。文档有多张谱面时写第一张有判定线玩法的谱面（或 `--chart` 指定的那张），并报告 `pez.export.one_chart`。`urg convert --to pez` 只转换将写出的那一张，报告和严格转换也只针对它（D449）。没有音频时报告 `pez.export.no_music`，Phira 无法播放这样的包。
- 资源名与所选的谱面文件或信息文件重名时报告 `pez.export.reserved_path`，包内该路径留给谱面或信息文件。
- 谱面有噪域（如转换时选了把地雷改成噪域，D830）且编码为 RPE 时，包内另有 `chart.blockAreaList.json`，内容是官方谱面写法的 `blockAreaList`，时间按包内谱面的第 0 拍计算。Phira Pro 读这个文件，官方 Phira 不读，谱面本身不变。编码为官方 JSON 时噪域写在谱面里；PEC 和 PBC 不写，报告 `pec.export.noise_areas` 或 `pbc.export.noise_areas`。
- 加 `--keep-source` 时，包内另有 `urg-source.json`，保存转换前的 URC 文档和实际写出的谱面、`info.yml` 的哈希，格式见 [URC 规范](../specifications/urc/README.md#随其他格式的谱面包附带)。再次读取时，这两个文件都没变就恢复原文档（报告 `urc.source.restored`），例如 Simai 转来的谱面包读回后仍是圆环式谱面。任何一个被改过时照常读取包内的谱面，报告 `urc.source.outdated`。只记录谱面的旧清单也必须列出当前选中的谱面。改选其他文件后，即使旧文件还在包里也不会恢复旧原稿。
- 核对包内实际谱面时使用 `--as-written`。库调用 `urg_format_pez::import_with_policy` 并传入 `urg_urc::source::SourcePolicy::AsWritten` 可跳过原稿恢复，信息文件中的设置仍然生效。
- 按 [D560](../decisions/501-600.md#d560)，请求恢复且根目录列有 `urg-source.json` 时，读取回调未返回该文件也会报告 `urc.source.invalid`，保留成品和待补选的媒体路径。
- 按 [D561](../decisions/501-600.md#d561)，CLI 先检查整包目录，再从包根或单层目录按相对路径读取。`--as-written` 跳过原谱文件，即使该条目校验失败也能打开成品。完整解包仍要求每个文件都能读取。
- Rust 使用 `urg_format_pez::export_with_encoding` 和 `ChartEncoding::chart_file()`，网页接口见 [WebAssembly](../architecture/wasm.md)。自动化已核对四种编码的写入与读回。[Phira 0.8.3 实测](player-checks.md#unary)覆盖《Unary》的 RPE 内谱，另三种编码仍待逐项验证。

## 屏幕特效

包内有 `extra.json` 时（[D796](../decisions/701-800.md#d796)），读取器把它作为资源 `pez_extra` 保留，其中自定义着色器和视频引用的包内文件依次保留为 `pez_extra_0`、`pez_extra_1` 等，导出 PEZ 时原样写回。`urg_format_pez::extra::parse` 按 Phira 的读法解析：`bpm` 可以是单个数值或 `{time, bpm}` 列表，各特效的 `start` 和 `end` 是 RPE 拍位，按文件自己的 BPM 换算为秒，在 `end` 时刻不再绘制；`vars` 可以是固定的数值、二维向量或 0–255 的四通道颜色，也可以是带 `easingType`、`easingLeft` 和 `easingRight` 的 RPE 式事件列表，事件之间保持上一事件的结束值，第一个事件之前取它的起始值。省略的参数取内置着色器的默认值。

播放器绘制 Phira 的十种内置特效：`chromatic`、`circleBlur`、`fisheye`、`glitch`、`grayscale`、`noise`、`pixel`、`radialBlur`、`shockwave` 和 `vignette`。这些效果按各自在画面上的作用由 URG 自行实现，没有使用 Phira 的着色器代码，参数含义相同，但画面不会逐像素一致。两端都作用于整个舞台面板，包括背景、判定线和音符。网页端在有特效时把背景按页面样式画进 WebGL 画面，再在上面运行特效（[D802](../decisions/801-900.md#d802)）；画布不能运行 WebGL 2 时，灰度仍以 CSS 滤镜作用于背景图片和视频。像素尺寸（`circleBlur` 和 `pixel` 的 `size`）按 1080 像素高的屏幕换算到舞台高度。

`shader` 以 `/` 开头时是包内的 GLSL ES 1.00 片段着色器（[D802](../decisions/801-900.md#d802)），与 Phira 相同，可以读取 `uv`、`screenTexture`、`time`、`screenSize`、`UVScale` 和 `vars` 给出的 uniform，`uniform float power; // %0.5%` 这样的注释给出默认值。着色器来自谱面包，按不可信输入处理。`urg_format_pez::extra::shader` 先检查：文件不超过 64 KiB，是 UTF-8 文本，有 `main`，只读取 `screenTexture` 这一张纹理，不用数组 uniform、`attribute`、带参数的宏或会藏起循环的宏，自有 uniform 不超过 29 个，默认值是对应类型的数字。通过后，每个 `for`、`while` 和 `do` 循环体开头都会插入同一个计数器，一个像素的所有循环合计运行 1024 次后全部提前结束，着色器不会无限运行。桌面端把它改写为 GLSL 4.50，交给 naga 解析和校验，再在 wgpu 的错误范围内建立管线，任何一步失败都只略过这个特效。网页端在 WebGL 2 中按 GLSL ES 1.00 编译，失败时在控制台说明并略过。图形设备因此丢失时，网页会像其他设备丢失一样切换到兼容模式。

`videos` 中的视频按 Phira 的方式播放（[D810](../decisions/801-900.md#d810)）：从 `time` 的拍位开始播放一次，不出声，画在背景之上、判定线和音符之下，按 `scale` 铺满、完整显示或拉伸到谱面画布，`alpha` 和 `dim` 可以是固定值或事件。带 `attach` 的视频随判定线移动、旋转、缩放和变色，各个系数的含义与 Phira 相同，`alphaFactor` 和 `tintFactor` 同样不起作用。只有以原本的下落式显示时才画视频，由“背景视频”开关控制。

音符的 `hitsound` 指定包内文件时（[D816](../decisions/801-900.md#d816)），RPE 读取器把每个文件作为一份打击音资源 `hitsound_0`、`hitsound_1` 等（按文件名排序）列出，PEZ 读取器只保留包里有的文件并随导出写回；`tap.mp3`、`flick.mp3` 和 `drag.mp3` 与 Phira 一样表示内置的 Tap、Flick 和 Drag 打击音，不读取同名文件。包里缺少的文件报告 `pez.hitsound.missing_file`，这些音符播放默认打击音，名字仍保留在音符上。

判定线的贴图（RPE 的 `Texture`、PBC 的贴图线）同样作为贴图资源保留并随转换、打包和导出写回（[D821](../decisions/801-900.md#d821)）。Phira 遇到包里缺少的贴图会拒绝打开整张谱面；URG 报告 `pez.texture.missing_file`，这条线按没有贴图画出，名字仍保留在线上。写出 PEC 或官方谱面时线会失去贴图（另有报告），文件仍放在包里。

`global` 在 Phira 中决定特效是否也盖住分数、连击数等界面。URG 中 `global` 特效生效时，曲名、曲绘、分数和连击数也画在特效之下，按钮和其余控件仍在特效上方（D807）。网页端只对完全落在谱面画布内的这些元素这样处理；圆环视图的画布不含舞台上下边缘，落在边缘的元素不受特效影响。同一帧既有 `global` 又有普通特效时，所有特效都盖住这些界面。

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
| `pez.export.offset_rounded` | 警告 | 信息文件中的偏移余数使用了近似值，附原值和实际写入的秒数 |
| `pez.export.lead_in` | 信息 | 给首音和动画留出前奏，列出谱面原点提前的时长 |
| `pez.export.early_start` | 警告 | 保留原拍位，请在 Phira 复核首音和前奏动画 |
| `pez.export.no_music` / `pez.export.one_chart` / `pez.export.reserved_path` | 警告 | 见“写出” |
| `pez.extra.unreadable` | 警告 | `extra.json` 无法按 Phira 的读法解析，屏幕特效不显示；文件仍保留并随导出写回 |
| `pez.extra.missing_file` | 警告 | `extra.json` 引用的着色器或视频不在包内 |
| `pez.hitsound.missing_file` | 警告 | 音符的 `hitsound` 指定的文件不在包内，这些音符播放默认打击音 |
| `pez.texture.missing_file` | 警告 | 判定线的贴图不在包内。Phira 会拒绝打开谱面，URG 把这条线画成普通的线 |
| `pez.extra.shader_refused` | 警告 | 包内着色器没有通过检查（消息中注明原因），用到它的特效不显示 |
| `urc.source.restored` | 提示 | 包里附带的原始 URC 数据已恢复 |
| `urc.source.outdated` / `urc.source.invalid` | 警告 | 附带的原始 URC 数据已过期或无法读取，照常读取包内的谱面 |

## 已知限制

- 网页端的 Canvas 2D 后备渲染只用 CSS 显示灰度，其余特效不显示。
- 桌面端每段 `extra.json` 视频各需一个 FFmpeg 解码进程。
- 包内着色器的循环合计超过每像素 1024 次时会提前结束，画面可能与 Phira 不同。

- `info.yml` 用 `serde_norway` 解析。它与 Phira 使用的 `serde_yaml` 同样基于 libyaml，对 YAML 的理解应当一致，但尚未用真实谱面包逐项核对。
