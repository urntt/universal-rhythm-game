# 架构概览

以下按现有代码说明模块关系。播放器仍处于 M3 原型阶段，计划和待验证事项见 [RFC 0004](../rfcs/0004-player.md)。

## 依赖关系

```text
apps/client (urg-client)
 ├── crates/wasm (urg-wasm)
 ├── crates/formats/pez、crates/formats/simai
 ├── crates/library、crates/storage、crates/video，desktop 功能另用 crates/audio
 └── crates/converter、crates/core、crates/gameplay、crates/playback、crates/renderer、crates/urc

apps/cli (urg-cli)
 ├── crates/analyzer (urg-analyzer)
 │    └── crates/playback
 ├── crates/converter (urg-converter)
 │    ├── crates/logging
 │    └── crates/urc
 ├── crates/formats/adx (urg-format-adx)
 │    └── crates/formats/simai
 ├── crates/formats/ma2 (urg-format-ma2)
 │    └── crates/urc
 ├── crates/formats/simai (urg-format-simai)
 │    └── crates/urc
 ├── crates/formats/pez (urg-format-pez)
 │    ├── crates/formats/pbc (urg-format-pbc)
 │    │    └── crates/urc
 │    ├── crates/formats/pec (urg-format-pec)
 │    │    └── crates/formats/rpe
 │    ├── crates/formats/pgr (urg-format-pgr)
 │    │    └── crates/urc
 │    └── crates/formats/rpe
 ├── crates/formats/rpe (urg-format-rpe)
 │    └── crates/urc
 ├── crates/renderer (urg-renderer)
 │    └── crates/playback
 └── crates/urc (urg-urc)
      ├── crates/archive (urg-archive)
      └── crates/core (urg-core)

crates/editor (urg-editor)：制谱核心，依赖 crates/urc
crates/playback (urg-playback)：播放控制、时间轴与音符时间，依赖 crates/audio 和 crates/urc
crates/gameplay (urg-gameplay)：判定与计分，依赖 crates/audio、crates/playback 和 crates/urc
crates/analyzer (urg-analyzer)：谱面分析，依赖 crates/playback 和 crates/urc
crates/library (urg-library)：曲库检索与选曲，依赖 crates/gameplay、crates/playback 和 crates/urc
crates/input (urg-input)：键盘绑定、界面快捷键与手势，不依赖其他包
crates/renderer (urg-renderer)：图形渲染，目前是判定线谱面在某一时刻画出的判定线与音符，依赖 crates/playback 和 crates/urc
crates/video (urg-video)：视频播放策略，目前是背景视频跟随音频时钟的取帧规则，以及 MP4 和 WebM 容器的时间读取，不依赖其他包
crates/audio (urg-audio)：音频策略、立体声变速保调、设备设置、按键音、多轨混音、音频效果、声音分析和音效提示，不依赖其他工作区包
crates/storage (urg-storage)：本地数据存储、离线备份、缓存管理、数据目录与便携模式、安全模式、云同步设置，依赖 crates/archive 和 crates/protocol（主机名格式，D347）
crates/logging (urg-logging)：运行日志的级别、筛选、脱敏和保留期限，崩溃与诊断报告，使用情况统计的同意与内容检查，不依赖其他包
crates/platform (urg-platform)：平台适配，目前是兼容模式与功能回退、切到后台与中断时的处理、联网控制、画质与帧率设置、无障碍设置、界面语言选择、启动页面，不依赖其他包
crates/resources (urg-resources)：资源与皮肤，目前是按组件混用资源包的预设与资源优先级、音符配色的色觉检查、`.urs` 资源包的读写，依赖 crates/archive
crates/plugin (urg-plugin)：插件系统，目前是插件包的读取与清单、权限授予、依赖检查与加载顺序、更新检查与版本回退，依赖 crates/archive
crates/protocol (urg-protocol)：网络协议与共享数据类型，目前是外部制谱器实时预览的消息、版本协商与授权、分享链接、谱面可见性、在线曲库搜索、授权争议流程和服务器主机名格式，不依赖其他包
crates/network (urg-network)：网络客户端，目前是服务器与账号、启动时登录和成绩上传目标，依赖 crates/protocol（主机名格式，D347）
crates/ui (urg-ui)：界面文字，目前是富文本标记、逐字歌词和字体回退，不依赖其他项目包
crates/wasm (urg-wasm)：网页用，依赖 analyzer、converter、editor、gameplay、input、library、logging、network、platform、playback、protocol、resources、storage、ui、audio、video、plugin、Simai、MA2、RPE、PEC、官方谱面、PBC、Phira 谱面包和 AstroDX 谱面包适配器、renderer 以及 crates/urc
```

基础库不依赖应用入口。格式适配器之间互不依赖，只通过 URC 交换数据，有两个例外：谱面包适配器调用包内谱面格式的适配器（`urg-format-pez` 读写其中的 RPE 谱面，读取其中的 PEC、Phigros 官方谱面和 PBC；`urg-format-adx` 读写其中的 Simai 谱面）；`urg-format-pec` 借用 `urg-format-rpe` 的缓动编号表，因为 Phira 对两者使用同一张表，并用 `urg-format-pbc` 在扩展字段 `pbc` 中标记 PhiEditor 的负不透明度代码，因为这是 Phira 的同一项谱面设置（D314）。所有库按 `MIT OR Apache-2.0` 授权，暂不发布到 crates.io（`publish = false`）。

## 各层职责

### urg-archive

`urg-archive` 只依赖标准库。调用方按各自的编码约定解码文件名，读取时用 `read_name` 统一分隔符，写入时用 `check_path` 检查文档中的路径。把文件列表交给 `first_conflict`，检查重复文件和同时用作文件、文件夹的名字。每个比较键只保存一次完整路径。设计与边界见 [RFC 0001](../rfcs/0001-archive-paths.md)（D394、D450）。模板包经 `urg-urc` 使用相同规则。

### urg-core

- `Rational`：`i128` 分子分母的精确有理数，所有运算检查溢出，序列化为 `"n/d"` 或有限小数字符串。`to_f64` 换成最接近的浮点数（平局取偶数）；分子分母都不超过 2^53 时直接做浮点除法，结果与逐位长除法相同，其余情况用长除法（D295）。
- `TempoMap`：从第 0 拍开始的分段恒定 BPM 表，在拍位和秒之间换算。
- `Span`：按拍（随 BPM）、按秒、按固定 BPM 三种时长。
- `Diagnostic`：级别、稳定的点分代码（如 `simai.unreadable_note`）、英文说明和位置（文本行列、JSON 路径或谱面对象 ID）。

### urg-urc

`animation::Poser::judge_motion_spans` 返回判定位置或旋转可能连续变化的半开拍位区间。它和 `judge_pose_still_until` 共用判定轨道及父线遍历，按后一个事件的起点截断重叠事件，合并同时运动的区间。瞬时跳变仍由 `judge_pose_still_until` 给出下一次需要检查的拍位。

- 数据模型：文档、元数据、资源、谱面、圆环式与判定线式两种玩法区域、扩展字段。见 [URC 0.1 规范草案](../specifications/urc/README.md)。
- `validate`：结构校验，不修改文档。
- `IdAllocator::allocate()` 从 1 或传给 `after` 的旧对象 ID 之后递增，返回 `Result<ObjectId, IdExhausted>`。`urg_converter::transform::change_notes` 也改为返回 `Result`。更新 Rust 调用方时请处理错误或用 `?` 传递。格式导入、编辑、转换和变换都可检测编号耗尽（D434）。
- `meter`：拍号与小节位置（D230），对应[时间系统](../../VISION.md#时间系统)中“小节位置：演出固定在第 8 小节第 3 拍开始”。`Timing.meters` 是拍号表；`position` 和 `Timing::bar_position` 给出拍位所在的小节、小节内的拍数和小节长度（被下一个拍号截短的小节给出实际长度，D240），`beat_at` 和 `Timing::beat_at_bar` 反过来换算，`bar_lines` 列出一段拍位内的小节线（最多 `MAX_BAR_LINES` 条），`problems` 列出 `validate` 报告为 `urc.invalid_meter` 的拍号。没有拍号的格式（RPE、PEC、官方 Phigros 和 PBC）写出时用 `loss` 给出 `<格式>.export.meters` 警告（D237），只有开头一个 4/4 时不报告。小节和拍都从 0 起计。
- `rights`：作品授权与署名（D179），对应[作品授权与署名](../../VISION.md#作品授权与署名)和[授权检查与争议处理](../../VISION.md#授权检查与争议处理)。`Rights` 记录许可证（CC0、六种 CC、保留所有权利、自定义）、CC 版本、自定义条款、作者、来源、原始链接、修改说明和另行取得的许可，可设在 `Metadata.rights`（谱面数据的授权，同时是没有单独授权的资源的默认值）和每个 `Resource.rights` 上；新文档两者都为空。`credits` 与 `credits_text` 生成署名清单；`check(document, Use)` 按用途（是否商用、是否再分发）列出提示：谱面数据未选授权、资源授权未知、音乐曲绘视频只有工程默认授权、修改了禁止演绎的素材、修改了相同方式共享的素材而工程授权不同、商用非商用素材、再分发保留所有权利的素材、需要阅读的自定义条款；有许可说明的素材不再提示相应问题。`not_distributable` 列出打包分享时应排除、改由玩家自备的资源。检查结果只是提示，不阻止任何操作。
- `package`：`urc.json` 读写，`.urc`（ZIP）打包与带安全限制的解包；没有 UTF-8 标记的非 ASCII 文件名按 UTF-8、GBK 或 Shift-JIS 读取（D369），文件名中分隔文件夹的 `\` 按 `/` 读取（D372）；忽略大小写后会成为同一个文件的条目整包拒绝（`ClashingEntries`，D377）；`check_entry_names` 复用解包的文件名规则，`check_pack` 为批量打包预演做相同检查（D391）。`pack_with` 从函数取资源，供内存中的打包使用，`pack_planned` 只放入计划内嵌的资源。`pack` 和 `pack_folder` 用同目录的临时文件写完再替换，不覆盖源文档和已有资源。 `read_archive` 检查全部条目名称和声明大小，只解压文档。`inspect` 还校验每个资源的内容。`ArchiveFiles::copy_to` 把指定的条目直接写入调用方提供的 `Write`，校验长度与校验和。末次读取仍可能失败，调用方应在成功之后才发布输出（D402）。`unpack` 与 `extract` 分块写入临时目录，校验完成才将文件移入目标目录（D393）。现有空目录按顶层条目分别移入，最终移动时的系统故障不保证整体回滚。
- 已用 `ArchiveFiles::open` 查看过的包可用 `extract_to` 解到新目录或空目录。复用当前读取器和同一份条目计划，逐项解压至临时目录，全部校验成功后才发布。桌面端可直接解开内存中的预览结果，无须另存一份压缩包。
- `bundle`：打包时每项资源内嵌还是保留外部引用（D201）。`plan` 默认全部内嵌，选择 `keep_out` 时把 `rights::not_distributable` 列出的资源改为引用，作者可按 ID 单独选择。多个 ID 共用一个路径时，只要有一个选择引用，整组都保留为引用并提示（D392）。内嵌不可再分发的资源、留在包外的资源和选择中不存在的 ID 都给出提示。`locate` 定下引用的查找顺序：先找包内，再找包或工程所在的文件夹，路径不能离开该文件夹。`missing` 列出找不到的资源，`fallback` 按资源类型给出缺失时的做法：音乐静音，曲绘和视频不显示，音效和贴图用皮肤自带的，其他跳过。带 `_with_diagnostics` 的读取函数另外报告较新的次版本和未知字段。
- `compat` 在读取时定位未知字段，保存时按 ID 和原结构放回对应对象（D388）。`Document.unknown_fields` 只在内存中保存差异，写出的 URC 不增加内部字段。`package` 先按模型读取，保留错误的行列。用固定大小的缓冲区将写入器的结果与原文件逐段比较，完全相同时跳过 JSON 树比对。其他文件逐层比较，诊断数量上限不影响字段保留。对象和无 ID 项的匹配详见[版本兼容](../specifications/urc/README.md#编辑后如何对应未知字段)。
- `text`：GBK 与 Shift-JIS 旧编码。`pick_legacy` 按 MajdataPlay 的规则为一组文本选出能全部读通的编码（含假名且不含半角片假名时 Shift-JIS，否则 GBK，再否则 Shift-JIS），`LegacyEncoding::decode` 严格解码。`read` 依次尝试带 BOM 的 UTF-16、UTF-8 和这两种旧编码，并返回用了哪种（`Source`）。Simai 读取（D368）、Phira 信息文件（D375）、RPE 谱面（D376）和压缩包文件名（D369）共用它们。
- `summary`：文档概要，即元数据、资源，以及每张谱面的 BPM、拍号（D234，没有时省略）、长度、各类音符数量和内容哈希。`urg info` 打印它，`urg-wasm` 的 `chart.info()` 返回同样的 JSON（D67）。
- `content`：谱面内容哈希 `Chart::content_hash()`（D115），按 VISION 的谱面识别规则关联本地成绩。对去掉非游玩内容后的谱面做规范 JSON（键排序、音符排序、对象 ID 换成判定线的位置），前缀版本 `urg-content-1` 后取 SHA-256。不计入：谱面 ID、名称、等级、谱师、音乐、曲绘和视频；对象 ID；Tap 画成圆或星、星星头画成 Tap、Touch 烟花；判定线名称、贴图、绘制顺序、颜色、文字事件，以及判定线音符的显示大小和打击音；拍号（D233）；扩展数据。Hold 和星星的时长统一换算成秒。其余内容（含判定线运动、音符速度和可见性）都计入，宁可让成绩历史多分一份，也不把两张不同谱面的历史合并。
- `matching`：导入时判断新谱包与曲库中已有谱包的关系（D125），对应 VISION 的“重复导入与版本管理”。`compare(existing, incoming)` 先把内容哈希相同的谱面配对（ID 不同也算，改名的难度保留成绩），其余按 ID 配对为“已改动”，剩下的为新增或删除；整体分为 `SameContent`（全部相同，只有元数据或资源可能不同）、`PartlyChanged`（部分难度相同）、`SameTitle`（没有相同谱面但曲名相同，按独立谱包导入，玩家确认是新版本时才替换）和 `Different`，并说明元数据（曲名、曲师、曲绘作者、显示 BPM、标签）和资源（种类与路径）是否不同。文件字节是否相同由宿主用文件哈希判断。
- `media`：按文件开头判断资源文件的格式（D218），对应[外部素材的长期支持范围](../../VISION.md#外部素材的长期支持范围)的 12 类素材。`sniff(head, name)` 按签名识别 PNG、APNG（IDAT 之前有 acTL）、JPEG、WebP 与动态 WebP（VP8X 的动画标志）、AVIF、GIF、MP4、MOV、M4A 等 MP4 音频（按 ftyp 品牌）、WebM（EBML 头且注明 webm）、WAV、Ogg、FLAC、MP3、AAC（ADTS）、GLB、TTF、OTF、WOFF2 和 Live2D 的 `.moc3`；文本格式按前 64 KiB 中的关键字段识别 SVG、glTF、Lottie、Spine、DragonBones 和 Live2D 的 `.model3.json`；WGSL、GLSL 和 Spine 二进制只按扩展名。`fits(kind, format)` 判断格式能否用作某种资源：音乐和打击音要音频（音乐还接受常只含音频的 WebM），曲绘和纹理要静态、矢量或动态图片，视频要视频，其他资源都可以。认不出的文件不算错误。`image_size(bytes)` 从 PNG、GIF、WebP 和 JPEG 的文件头读出图片的像素尺寸（D324）。CLI 读取谱面时，资源内容与用途不符给出 `cli.resource_content` 警告。
- `source`：谱面包附带的原始 URC 数据 `urg-source.json`。`store` 直接借用原文档写入版本 1 包装，并记下写出文件的 SHA-256。读回时先将有类型的结果与原字节分块比较，一致时无需额外展开整份 JSON。遇到未知字段或其他布局时仍走完整的字段保留流程。两条路径都检查记录的文件，只在文件未改动时恢复原稿（D446）。
- `geometry`：圆环式按键、触摸区和星星路径的坐标，以及星星依次经过的判定区。`p`、`q`、`pp`、`qq`、`s`、`z` 按 MajdataPlay 的星星路径用 Slide Code 的圆和节点画出（D300），Slide Code 也按 MajdataPlay 的构造规则计算，判定线与侧圆之间经过与两者相切的过渡圆（D303），只有扇形星星仍标为近似。`touch_area_at` 按 URG 自定的触摸区布局（C 区圆、B 区环、A 区外环，E 区是 A、B 交界处两键之间的菱形，D 区是圆环附近两键之间的窄扇形）给出某点所在的触摸区；`judgment_areas` 沿路径取点，跳过 D、E 区，得到依次经过的 A、B、C 区。布局尺寸按 MajdataPlay 的星星判定表选定，所有标准星星（8 个起点及其镜像）经过的区域都与判定表一致（D304）。`touch_position` 给出的各区中心都落在 `touch_area_at` 划出的同名区域内，D 区中心因此在半径 0.95 处（D306）。 `Path::samples` 按弧长等距连续取点，保存当前线段和累计长度。判定区检测和圆环自动触摸回放都用同一遍历，开销随顶点数与取样数之和增长。 [`slide_sections` 和 `SlideTiming`](../../crates/urc/src/geometry/timing.rs) 负责连接 Slide 的分段与时间、路程比例互换。自动触摸在不同速度的各段分别取点，接点不抬手。见 [RFC 0004](../rfcs/0004-player.md#连接滑条的时间和路径)。
- `animation`：缓动曲线和判定线在某一拍的位置与旋转（各层相加、跟随父线），规则与 Phira 一致。`bake_expressions` 把带数学表达式的事件换成每拍 16 步的线性事件（D220），保留后续事件接管、首个事件之前和最后事件之后的取值；RPE、PEC、官方 Phigros 和 PBC 写出器先调用它，并给出 `<格式>.export.expression` 警告。`Easing::apply_with`、`Track::value_with` 和 `Poser::pose_with` 带上游玩状态 `Inputs` 计算（D223）；`reactive_events` 数出响应游玩的事件，写出器另给 `<格式>.export.reactive` 警告，这些事件按还没有命中、音乐无声时的样子拆分。子线的 `offset_axes`（D226）决定自身坐标沿父线还是屏幕的坐标轴量；`screen_offset_lines` 数出沿屏幕坐标轴跟随父线的子线，RPE 和 PBC 写出器给出 `<格式>.export.offset_axes` 警告。判定线的 `judge_layers`（D227）让判定位置与画面位置分开运动：`Poser::judge_pose` 和 `judge_pose_with` 给出判定位置，下落式分区判定、触屏判定和判定线式转圆环式按屏幕位置选键时用它；`Poser` 保存自己的一份动画事件，不借用谱面（D287），判定器可以一直持有它；`judge_motion_lines` 数出这样的判定线，RPE、PEC、官方 Phigros 和 PBC 写出器只写画面上的动画，并给出 `<格式>.export.judge_motion` 警告。
  - `look(line, beat)` 与 `look_with`（D261）给出判定线在某一拍的外观 `LineLook`，规则按 Phira：各层不透明度之和（与其他基础动画一样，没有事件时为 0；不截断，`opacity()` 截到 0–1）、横纵缩放（没有事件时为 1，第一个事件之前取其 `from`）、颜色（按缓动逐通道混合后取整，没有事件时为 `None`，由播放器决定线色）、文字（D263，按 Phira 的文字过渡 `tween_text`：两端都含 `%P%` 时去掉标记按数字计数，两端都是整数时显示整数，否则保留三位小数；一端为空时逐字打出或擦除；一端以另一端开头时逐字增减；其他情况保持 `from`；进度带缓动，按字符而非字节计；两个事件之间保持上一事件的 `to` 并去掉 `%P%`，最后一个事件之后原样保持 `to`；长度为 0 的事件一开始就是 `to`）和倾斜（没有事件时为 0）。颜色、文字和倾斜的第一个事件在第 0 拍之后开始时，之前分别为白色、空文字和 0，与 Phira 补在开头的默认值相同。`ColorTrack` 和 `TextTrack` 把颜色或文字事件按开始排序后反复取值，非颜色或非文字的值不计；`urg-analyzer` 的闪烁检查也用 `ColorTrack`，并把没有不透明度事件的判定线当作不显示。带贴图的判定线以线的位置为中心，每像素一个画布单位乘以缩放绘制，`LineLook::texture_size` 给出这个尺寸（D267）。
- `scroll`：判定线卷动的距离（D245）。`SPEED_UNIT` 是流速 1 每秒移动的画布单位，转换器也用这一个定义。`Scroll::distance` 按各层流速之和对秒数积分：事件起止、BPM 变化和缓动曲线的急转点（`animation::bends`，即各 in-out 曲线的中点和 Bounce 曲线的每次落地）都是分段点，每段用自适应的三点 Gauss–Legendre 求积，不读取段的端点，BPM 和流速在端点跳变也不受影响；`Scroll::beat_at` 反过来找出卷动到某个距离的第一拍，供编辑器按指针位置放置音符，流速为负时以之后第一次到达为准；每段扫描时也在流速变号的折返点检查，距离只在折返点碰到目标时同样能找到。
- `expression`：缓动用的数学表达式（D220），对应 VISION 视觉效果与动画中“用数学表达式生成周期运动”。变量 `p`（进度 0–1）、`t`（事件开始后的拍数）、`d`（事件长度，拍）；常量 `pi`、`tau`、`e`；运算符 `+ - * / % ^` 和比较（结果为 1 或 0），`%` 取向下取整的余数，`^` 右结合；函数为三角函数、取整与符号、开方与指数对数、`min`、`max`、`clamp`、`lerp`、`step`、`smoothstep` 和 `if`。没有循环、赋值和外部调用，长度、嵌套和节点数都有上限。读不懂的表达式也会保留，校验时给出 `urc.invalid_expression` 警告，播放时退回缓动曲线；结果不是有限数时同样退回。D223 加入 `Inputs`，对应 VISION 视觉效果与动画中“动画既能响应命中、Miss 和连击等游玩事件，也能跟随音量、频谱和节拍变化”：`b`（歌曲拍位）、`combo`、`hit` 与 `miss`（距上一次的拍数，没有时为 `Inputs::NEVER`，即 1000000）、`level`、`low`、`mid`、`high`、`onset`（0–1）。默认值是还没有命中、音乐无声；`Expression::is_reactive` 判断表达式是否依赖游玩（`b` 不算，导出时可以算出）。
- `adapter`：格式适配器接口 `ChartFormat`（`detect`、`import`、`export`），以及把对象 ID 映射回源文件位置的 `SourceMap`。

### 格式适配器

每个格式一个 crate，实现 `ChartFormat`。导入时尽量继续读取，把问题记为诊断，并为每个对象登记源位置；只有整个文件无法读取时才返回错误。源格式中 URC 不能表达的内容放进该格式自己的扩展命名空间，导出时写回。

谱面包格式（Phira 的 `.pez` 和 AstroDX 的 `.adx`）不实现 `ChartFormat`，因为一个包除了谱面还有资源文件。`urg-format-pez` 自身不读写文件：`import` 接收包内的文件名列表和读取单个文件的函数，只读信息文件和谱面；`export` 默认返回 `info.yml` 和 RPE `chart.json` 的内容。`export_with_encoding` 接受 `ChartEncoding`，通过 `chart_file()` 获取所选格式的包内文件名（D397）。解压、写入资源和压缩由调用方完成，CLI 用 `urg_urc::package::ArchiveFiles` 检查目录并按需读取归档。`urg-format-adx` 同样只接收文件名列表和读取函数，`export` 返回关卡文件夹名、`maidata.txt` 的内容和各资源在文件夹中的文件名。这样网页端也能读写内存中的压缩包（D59、D66）。

### urg-converter

只有一份工作文档时可用 `convert_in_place(&mut document, target, &options)`（D445）。转换器借用已有的源玩法，暂存目标玩法和报告。所有难度都成功后才填入原来空着的玩法，已存在的目标玩法保持不变。严格策略失败、时间溢出或对象 ID 耗尽时，整份文档保持原状。需要独立结果时仍可用 `convert` 和 `convert_with`。只转换部分难度时用 `convert_selected_in_place`，未列出的谱面保持原样（D449）。

CLI 单文件转换、批量转换和指定玩法的画面预览复用读入的文档。为 PEZ 或 ADX 指定 `--keep-source` 时，在转换和变换前单独保留原稿，写包时按输出资源的路径更新这份原稿。按原谱打分的流程保留原始音符供核算。

`Report` 只统计玩法映射。调用方完成格式写出后，可用 `FileReport::new` 把读取、变换和写出诊断与映射条目一起保存，调用 `urg_logging::Redactor` 脱敏，省略逐个音符的回放数据。JSON 序列化和 `html::render_file` 使用同一份结果，CLI 与 Web Worker 示例共用（D398）。

`convert(document, target, strategy)` 把每张谱面转换到目标玩法，返回新文档和报告。报告项记录变化类别（近似、丢失、外观）、诊断和生成的对象 ID；报告的 `origins` 记录每个生成的音符来自源玩法的哪个音符（合并的取第一个，D92），`slide_points` 记录每条星星路径转成的 Drag（按路径顺序，D116），两者都不写入 JSON；调用方用导入时的 `SourceMap` 把报告定位到原文件。`html::render` 把报告写成一个独立的网页，CLI 和 `urg-wasm` 都用它。`diff::diff` 忽略对象 ID 比较两份文档，列出新增、删除和改变的条目，供 `urg diff` 使用。`transform::apply` 对谱面做 VISION 谱面变换中的左右镜像、上下镜像和旋转（D95）：圆环式按 45° 一步旋转，镜像时弧线、绕圈、折线和 Slide Code 的转向随之反转；判定线谱面支持两种镜像和半圈旋转，镜像时位置与角度取反，上下镜像把音符移到判定线另一侧。`transform::random` 按种子选一种镜像或旋转，即 VISION 中保持手法可行的随机化（D99）；`transform::shuffle` 是逐音符乱序（S-Random，D185），给每个圆环音符单独选一种镜像或旋转，同一拍和按住 Hold 期间不共用一个键；`transform::phrase_shuffle` 介于两者之间（D271），在没有音符进行中、停顿不短于 `gap` 秒（默认 `DEFAULT_PHRASE_GAP` 为 0.5 秒）的地方分段，每段整体选一种对称，段内的配置和手法与原谱完全相同，不会出现同时按同一个键；判定线谱面的分段跨所有判定线，每段的音符一起左右镜像或保持原样（D272），判定线和假音符不动；`transform::random_types` 是 VISION 趣味玩法中的随机音符类型（D188），按种子和音符 ID 给每个圆环音符随机设绝赞和保护，把判定线谱面的 Tap、Drag、Flick 随机换成三者之一；`transform::sway_lines` 是趣味玩法中的随机判定线运动（D276），给所有没有父线的判定线（以及单独的判定位置）加同一个事件层，每四拍以正弦缓动移到新的位置和角度（最多 `SWAY_SHARE` 即画布宽高的 5%、`SWAY_DEGREES` 即 8°），最后一个音符之后回到原处，子线跟随父线；`transform::dynamic_speed` 是趣味玩法中的动态流速（D277），每四拍按种子取约 0.7 到 1.4 倍（2 的正负 `DYNAMIC_OCTAVES` 即 0.5 次方以内，取到 0.05），圆环式谱面与原有的音符变速相乘、星星变速不变，判定线谱面给每条有音符的判定线加一个事件层，用恒定的速度事件补上差值，最后一个音符之后恢复原速。`transform::change_notes` 做 VISION 音符变换中的 All Break、All EX、All Touch（D96）、无头 Slide 和 Touch 转 Tap（D98），以及难度调整中的简化复杂手势（`NoteChange::Simplify`，D285：同一星星头的多条路径只留第一条，扇形改为直线，删去的路径数记在 `Applied::tracks_removed`），只改圆环式音符。规则见[跨玩法转换](../compatibility/conversion.md)。

### urg-editor

制谱核心的第一部分。`Project` 持有一份文档和整个工程共用的一条撤销与重做历史。`apply(label, edits)` 按顺序执行一组 `Edit`，记为一步：一起撤销、一起重做；其中任何一项失败，文档和历史都保持原样。

- `Edit` 按谱面 ID 和对象 ID 定位，不按列表位置，所以编辑器的选择在其他音符移动后仍然有效。可序列化，便于脚本和以后的工程历史文件使用。
- 新增音符和判定线共用同一谱面内的递增 ID。打开、添加和替换谱面时记下已有的最大编号。删除、撤销和裁剪历史后不降低计数，重做会恢复原 ID。宿主生成整份替换谱面时可用 `Project::last_object_id` 查询已使用的最大编号，为新对象分配更大的 ID。已有 ID 的对应关系由提供替换谱面的调用者决定（D435）。
- 恢复历史时合并已保存的计数、当前谱面的 ID 及校验撤销与重做步骤时看到的 ID。旧历史如果没有保存计数，且已删除对象也不在保留的步骤内，无法推断这些编号。
- 音符始终按拍位排序。拍位改变的音符移到新位置；拍位不变的修改留在原位，同一拍音符的先后不变。撤销时回到原来的列表位置。
- 判定线改属性时保留自己的音符。有子线跟随的判定线不能删除，父线不能形成环。
- 资源用 `SetResource`（按 ID 新增或替换）和 `RemoveResource` 编辑，谱面的名称、等级、定数、颜色、谱师和所用音频、曲绘、视频用 `SetChartInfo` 一并替换，难度的顺序用 `MoveChart` 调整：`index` 按移出后的列表计，超出末尾时放到最后（D269）。谱面只能指向已有的资源，仍被谱面使用的资源不能删除。圆环式的变速（`<HS*x>`、`<SV*x>`）用 `SetSpeedChanges` 整组替换，按拍位排序（D70）。
- 每项编辑在内部拆成带列表位置的基本操作，执行后得到逆操作。撤销和重做都是倒序执行逆操作，因此不需要为每种编辑单独写撤销逻辑。执行后没有改变文档的基本操作不记逆操作，例如把值设为原值、把音符更新为它自己，或先删除再在同一位置放回相同的对象（以及刚插入就删除的对象）；一步中多次改动同一个值或对象时，结束时再核对一遍，改回原样的整步也不记。一步中的编辑都没有改变文档时，不新增撤销步骤（D337）。
- 大量音符的编辑按谱面长度线性完成（D340）。更新音符记为一次“移动”：拍位不变时原地替换，拍位改变时只挪动新旧位置之间的音符，不再整段删除再插入。同一谱面上连续的删除音符一次扫描完成、记为一个批量操作；连续的更新音符先一次找出各自的位置，之后随移动更新，不再逐个从头查找。结果与逐个执行这些编辑相同，报错也与第一个失败的编辑相同；谱面中两个音符同 ID 时更新退回逐个查找，以便和逐个执行一样总找到第一个。`nudge`、`clipboard`、`delete`、`flip`、`properties` 和工作台按 ID 查选区时先为谱面建一次索引。1.2 万个音符全选后移动、删除及其撤销都在几十毫秒内完成，此前移动约 0.6 秒、删除约 0.25 秒，撤销与之相当。
- 历史条数上限可设置，超出时丢弃最早的步骤（D28）。对应[撤销、自动保存与版本历史](../../VISION.md#撤销自动保存与版本历史)中的操作历史（D177）：`position` 是可撤销的步数，`go_to(position)` 连续撤销或重做到指定步骤，用于在历史列表中跳转；`set_history_size_limit` 按步骤保存成 JSON 后的大小限制占用空间，从最早的步骤删起，但总保留最近一步。`save_history` 把撤销和重做两侧的步骤、已分配的对象 ID 和保存时文档 JSON 的 SHA-256 存成 `SavedHistory`（格式版本 `HISTORY_VERSION`，现为 2；版本 2 只新增了 D340 的基本操作，版本 1 的历史仍可读取，更新的版本不读取），`with_history(document, saved)` 在重新打开时取回：文档与保存时不同返回 `DocumentChanged`；还会在副本上先撤销到最早、再重做到最新，检查每个基本操作的列表位置，不合的步骤返回 `Invalid`，这样损坏或伪造的历史在读取时报错，而不是在撤销途中出错。版本之间的对比见下面的 `compare`。
- `versions` 模块对应[撤销、自动保存与版本历史](../../VISION.md#撤销自动保存与版本历史)中的自动保存与备份（D148）。`Autosave` 记下上次保存和第一处未保存改动的时间，`is_due` 在有未保存改动且距上次保存（从未保存过时距第一处改动）满间隔（默认 2 分钟）时为真；`is_repeat` 判断新备份是否与最新版本内容相同；`cleanup` 只轮换自动备份，超过保留数（默认 20）时从最旧的删起，手动保存和命名快照不删；`recovery` 在意外退出后挑出比最近一次手动保存或快照更新且内容不同的自动备份。
- `stress` 模块按设置生成开发者工具基准测试用的压力测试谱（D137）：圆环或判定线、时长、BPM、每秒音符数、多押数、Hold 比例、判定线条数和每拍动作次数。音符等间隔排列，拍位用精确分数；随机选择用 SplitMix64 和给定种子，相同设置在任何平台生成相同谱面。上限为 100 万个音符、1000 条判定线、400 万个判定线事件和 1 小时。`urg stress` 和 WebAssembly 的 `Chart.stress` 都调用它。
- `sync` 模块对应[同一谱面跨玩法的属性同步与冲突处理](../../VISION.md#同一谱面跨玩法的属性同步与冲突处理)（D170）。映射到另一玩法的音符按属性（如拍位、键位、路径）各自保存 `Attribute`：上次映射给出的 `synced` 和当前的 `value`，两者不同即为谱师手动调整过。`sync` 接受新的映射结果：未调整的属性跟随（`Updated`）；调整过且映射结果没变时保留调整（`KeptManual`）；调整过且映射结果变了时返回 `Conflict`，附人工值和新映射值，保留人工值，等谱师用 `resolve` 选择保留调整（`KeepManual`，以新映射值为基准，下次映射再变才再次冲突）或重新生成（`Regenerate`）。对比两个版本由工作台用 `Conflict` 中的两个值展示。`Link` 收集一个音符的全部属性：`sync` 只列出更新和冲突的属性，映射新给出的属性直接加入；`is_unlinked` 表示解除关联、独立编辑，不再同步；`manual` 列出调整过的属性，`Attribute::restore` 恢复为自动映射结果；`on_source_deleted` 在原谱音符删除时，没有调整过则一并删除，有调整则询问谱师，已解除关联则保留。
- `compare` 模块对应[撤销、自动保存与版本历史](../../VISION.md#撤销自动保存与版本历史)中的版本对比（D171）。`compare(old, new)` 比较同一工程的两个版本：曲目信息、文档扩展数据、各资源（按 ID）、难度的顺序（两个版本都有的谱面先后不同时记一条 `ChartOrder`，字段列出这些谱面在新版本中的顺序，D275）、各谱面自身的设置（名称、等级、谱师、资源、时间轴和玩法设置，不含音符和判定线）、圆环式音符和判定线（按对象 ID）以及判定线音符（在谱面内按 ID，换到别的判定线算作 `line` 字段的修改）。整张新增或删除的谱面只记一条。每条 `Difference` 指明对象和变化（`Added`、`Removed` 或 `Modified`，附改动的顶层字段名，如 `beat`），按对象排序；`count` 统计三类数量。与 `urg-converter` 的 `diff`（D52）不同，这里依靠工程内稳定的对象 ID，能指出具体对象供工作台选中和跳转；`diff` 忽略 ID，用于比较不同文件或转换往返的结果。
- `clipboard` 模块对应[工程与难度管理](../../VISION.md#工程与难度管理)中的跨难度复用（D172）。`copy(chart, selection)` 按对象 ID 取出选中的圆环式音符、判定线（连同其动画和音符）和单独选中的判定线音符，生成 `Clip`；选中判定线上的音符不重复复制，选中多次的音符也只复制一次（D339），`start` 记下片段中最早的拍位（音符或判定线事件）。复制的判定线去掉父线和随父线旋转，因为父线 ID 属于源谱面，`unparented` 列出这些判定线。`paste(clip, chart, line, offset)` 生成一组 `Edit`，交给 `Project::apply` 作为一步撤销：所有拍位（音符起止和判定线事件）移动 `offset`，单独的判定线音符放到 `line` 上；移到第 0 拍之前或拍位溢出时报错。粘贴的音符和判定线获得新 ID，与来源没有关联，符合 VISION 中复制后独立编辑的要求。新建难度时复制整张谱面仍用 `Edit::AddChart`。
- `overlay` 模块对应[工程与难度管理](../../VISION.md#工程与难度管理)中的叠加参考（D176）。`overlay(document, chart, others, from, to)` 列出其他谱面落在当前谱面拍位区间 `[from, to)` 内的圆环式音符和判定线音符，每个 `Ghost` 带原谱面中的 ID、所在判定线和在当前谱面中的拍位。时间轴（BPM 和偏移）与当前谱面相同时直接沿用拍位；不同时先按原谱面换算成音频时间，再按当前谱面换算回拍位，这样音符叠在听到它的位置。每个 `Layer` 用 `same_music` 标出是否与当前谱面使用同一音乐资源。叠加只读，不产生编辑。
- `snap` 模块对应[谱面编辑与创作](../../VISION.md#谱面编辑与创作)中仅用触摸也能精确调整音符的要求（D178）。`Grid` 把每拍从第 0 拍起等分为 1 到 `MAX_DIVISIONS`（1920）份，`COMMON_DIVISIONS` 是工作台优先提供的 12 种。`snap` 移到最近的网格线（正中间取后者，第 0 拍之前取 0），`step` 按格移动，不在网格上时第一步先到移动方向一侧的网格线。`Drag` 把指针移动的距离换算成拍位：普通拖动吸附到网格，精细模式移动距离除以 `FINE_FACTOR`（4）并吸附到细四倍的网格，不吸附时按 1/1920 拍。`finest_division` 求所有拍位都落在其上的最粗网格，供打开导入谱面时推荐。`snap_in_bars` 和 `step_in_bars` 按谱面的拍号表从每个小节线起数网格线（D238）：7/8 拍中的四分音符网格在每条小节线处重新开始，小节末尾（包括被新拍号截短的小节）总是一格，按格移动不会跳过小节线；没有拍号或只有 4/4 时与 `snap`、`step` 相同。`retime` 吸附时用新时间设置的拍号表。拍位全程用精确分数。
- `retime` 模块对应[时间系统](../../VISION.md#时间系统)中“编辑 BPM 或拍号时，锚定方式决定哪些值保持不变”（D229）。`retime(chart, timing, rule)` 换上新的偏移和 BPM 表：`Keep::Beats` 让音符和动画留在原拍位，与只替换时间相同；`Keep::Seconds` 让每个拍位留在原来的音频时刻，换算到新拍位，`Span::Beats` 的长度改为新的拍数，`Span::Seconds` 和 `Span::FixedTempo` 不变，`snap` 可把换算后的拍位吸附到网格。编辑步骤 `Edit::Retime` 用它替换整张谱面，一次撤销即可还原；判定线的 `bpm_factor` 不参与换算。
- `shift` 模块提供编辑器的“插入小节”和“删除小节”（D239）。`shift(chart, at, beats)` 在第 `at` 拍插入 `beats` 拍，`beats` 为负时从 `at` 起删去这么多拍：插入时 `at` 及之后的音符和动画后移，跨过 `at` 的 Hold、Slide 和事件变长，正好在 `at` 结束的不变长，Slide 的等待正好在 `at` 结束时等待变长、移动部分整体后移；删除时起点在删去范围内的音符移除（返回其 ID），之后的内容前移，伸进删去范围的长度缩短。BPM 变化、拍号和流速变化按设置处理：插入时正好在 `at` 的设置留在原处，使插入的拍沿用该处的 BPM、拍号和流速；删除时范围内（含终点）的设置收拢到 `at`，同类只保留最后一个，使删去范围之后的 BPM、拍号和流速不变。按秒或固定 BPM 写的长度保持时长，偏移不变。插入后再删去同样的拍可还原谱面。Simai 扩展字段里的结束标记 `E`、注释和拍号的拍位与音符一同移动（D241），`retime` 的按秒保持也一样。编辑步骤 `Edit::ShiftBeats` 一次撤销即可还原；带 `shared` 时同一步也移动与这张谱面 BPM 表相同的其他谱面（`shared::shifting`，D242），BPM 表不同的谱面拍位对应的时刻不同，不跟着移动。
- 编辑步骤 `Edit::ReplaceChart` 把同 ID 的谱面整张换掉，位置不变，一次撤销即可还原（D243），供文本编辑等一次改动整张谱面的功能使用。`urg_format_simai::text` 对应[谱面编辑与创作](../../VISION.md#谱面编辑与创作)中的 Simai 文本编辑：`chart_text` 给出一个难度的音符文本（与导出时 `&inote_N=` 之后的内容相同），`apply_chart_text` 把编辑后的文本读回，替换音符、BPM、拍号、注释和结束标记，偏移、判定线和其他设置不变。同一拍位上相同的音符保留原 ID，其次是同类音符（如改了长度的 Hold），其余分配比谱面中所有 ID 都大的新 ID，使编辑器能保持选中。诊断按文本内的行列定位。
- `draw` 模块对应[谱面编辑与创作](../../VISION.md#谱面编辑与创作)中圆环式的 Slide 路径绘制和 Touch 区域选择（D244），坐标沿用 `urg_urc::geometry` 的圆环坐标。`nearest_key` 按角度给出最近的键位，`touch_area_at` 按 `urg_urc::geometry::touch_area_at` 的判定布局给出该点所在的触摸区（D309）。`fit_slide(start, stroke)` 把从起点键位画出的笔画与候选形状逐一比较：直线（相隔 2 到 6 键）、顺逆时针弧线（含回到起点的整圈）、经过中心（不到起点和对面）、在相隔两键处转折（`V`，终点再隔至少两键）；笔画和每条路径各按长度均匀取 49 个点，取对应点的平均距离，按距离从小到大返回。环绕中心的 `p`、`q`、`pp`、`qq`（到任意键）和折线 `s`、`z`（到对面键）在 D300 之后与 MajdataPlay 的轨迹一致，D301 起也作为候选。
- `line_spot` 模块对应判定线式的点按放置（D246）。`LinePose::local` 把画布上的点换成相对判定线的坐标（沿线位置和离线高度），`spot_on` 给出点在某条线上的位置、一侧和高度，`nearest_line` 按垂直距离找最近的判定线（判定线视为无限长，隐藏的线也参与，编辑器需要时自行排除），`spot_beat` 用 `urg_urc::scroll` 把高度换成判定线卷动到那里的拍位。新音符按流速倍率 1、没有 `y_offset` 计算；吸附网格由编辑器另行调用 `snap`。
- `keyframes` 模块对应判定线式的关键帧和缓动曲线编辑（D247），作用于一条判定线一个事件层的一项属性（`move_x`、`move_y`、`rotate`、`alpha`、`speed`，可选判定层），或判定线不分层的扩展动画 `scale_x`、`scale_y`、`incline`（D251，轨道须指第 0 个绘制层，否则返回 `NotLayered`）。`split` 在某拍加关键帧且不改变任何取值：拆开缓动事件时两半各取原曲线的一段 `Easing::range`，结果完全一致；落在空档或第一个事件之前时补一段保持当时数值的常量事件。`insert` 加关键帧并赋值，空动画上加一个保持数值的事件；`set` 同时改结束于和开始于该拍的事件；`move_to` 只能在前后关键帧之间移动，瞬时事件整体移动；`remove` 把两侧事件合成一段线性事件，首尾的关键帧连同那段事件一起删除；`ease` 改开始于该拍的事件的缓动（D249），两端数值不变，末尾关键帧没有可改的缓动时返回错误。表达式缓动不能拆分，返回错误；Bounce 曲线恰好在切点落地时，切出的一段首尾等高，`Easing::range` 无法表达，同样返回错误。颜色和文字动画 `color`、`text`（D264）同样不分层，用 `split_value`、`insert_value`、`set_value` 和 `value_at` 处理任意类型的值（`split`、`insert`、`set` 仍只处理数值）：颜色在事件中途按缓动取当时的颜色并逐通道取整，拆开后可能差半级；文字事件只有按 Phira 的规则一直显示 `from` 时才能中途拆开，否则返回 `TextChanges`；值的类型与动画不符时返回 `WrongKind`。`edit_line` 给出改好的判定线，由 `Edit::UpdateLine` 写入。
- 按 [D691](../decisions/601-700.md#d691)，[关键帧拆分](../../crates/editor/src/keyframes.rs)在写入曲线分段前检查两侧端点高度差。将切点映射到已有 `range` 时，浮点舍入在弹跳触地点会被放大。高度在误差内重合时返回 `LevelPiece`，事件列表保持原样。播放已有曲线仍用原来的计算方式。
- `import` 模块对应[工程与难度管理](../../VISION.md#工程与难度管理)中“复制已有难度来创建新难度，也可以从其他工程导入谱面”（D265）。`import(project, source, chart, id, files)` 把来源文档中的一张谱面规划为 `Edit`：先为工程中还没有的资源各加一个 `SetResource`，再 `AddChart`，一次撤销即可还原。谱面保留对象 ID，取 `id` 或原 ID，已被占用时加 `-2`、`-3` 等编号。`Files::Shared` 表示来源与工程在同一文件夹（复制难度，或从工程副本导入）：种类和路径相同的资源就是同一文件，优先用 ID 相同的那项，工程中没有的资源按原路径加入，不复制文件。`Files::Separate` 表示来源有自己的文件夹：路径相同也可能是另一个文件，所以谱面用到的每个资源和判定线纹理都复制过来，工程中该路径没被资源或纹理占用时沿用，否则放到 `imported/<谱面>/` 下并在需要时编号（只有大小写不同的路径算作同一位置，因为 Windows 和 macOS 把它们当作同一个文件，D358），纹理路径随之改写。`Import` 列出新谱面 ID、编辑、要由宿主先复制的文件（`files`）和每项资源在来源与工程中的 ID（`resources`）。网页库的 `copyChart` 和 `importChart` 在规划后应用编辑，后者还带上来源持有的文件内容。`extract(source, chart)` 反过来把一张谱面单独做成文档（D266）：曲目信息和格式版本不变，只带这张谱面用到的资源（ID 和路径不变），不带可能属于其他谱面的文档扩展数据，并列出它用到的文件；网页库的 `extractChart` 返回带着这些文件内容的新谱面
- `reparent` 模块对应判定线式的父子线关系（D248）。`reparent(playfield, line, parent, keep_at)` 换父线或取消父线，并把第一个事件层的 `move_x`、`move_y`、`rotate` 整体加上差值（空动画加一个保持差值的事件），使判定线在第 `keep_at` 拍的画面位置和角度不变，其他时刻随新父线运动；有判定层时判定位置也按同样方法保持。差值按 `offset_axes` 和 `rotate_with_parent` 计算。从新父线向上找到这条线本身时拒绝，避免成环。
- `flip` 模块镜像或旋转选中的对象（D250），复用 `urg_converter::transform` 中整张谱面的做法（`transform_ring_note`、`mirror_line`、`mirror_line_note`）：圆环式音符按键位镜像或旋转，原文保留的音符不动并列出；选中的判定线连同所有跟随它的判定线一起镜像，判定线的位置和角度在父线坐标系中，所以父线未选中时以父线为轴镜像；单独选中的判定线音符在线上镜像（左右镜像换到线的另一端，上下镜像换到另一侧）。判定线只能转半圈。结果是一组 `Edit`，作为一步编辑应用；变换后与原来相同的音符和判定线不产生 `Edit`（D336）。
- `nudge` 模块在时间上移动、拉伸选中的对象或把它们吸附到网格（D252、D256）。`move_by` 把选中的一切移动同样的拍数，选中的判定线连同动画和全部音符一起移动，Hold 与 Slide 的长度不变，移到第 0 拍之前时返回 `BeforeStart`；`quantize` 按 `Grid::snap_in_bars` 把选中的音符吸附到从每小节开头数起的网格，选中判定线上的音符一并吸附但不动其动画，判定线音符的结束拍单独吸附且不早于开始拍，只有移动了的音符才生成编辑；`stretch` 以 `anchor` 拍为基准把选中对象的拍位乘以 `factor`（D256），Hold、Touch Hold、Slide 的长度和等待以及选中判定线的动画按同一倍数缩放，倍数不大于 0 时返回 `Factor`。结果是一组 `Edit`，作为一步编辑应用。
- `delete` 模块一步删除选中的对象（D253）。判定线连同音符删除，删除顺序保证子线先于父线；被删除的判定线若有未选中的子线，按 `Followers` 处理：`Refuse` 不删除并返回 `Followed`，`Remove` 连同所有子孙线一起删除，`Release { keep_at }` 保留子线，改为跟随最近的未删除祖先（没有则不跟随），并用 `reparent` 保持它在该拍的位置。
- `area` 模块对应时间轴上的框选（D254）。`select(chart, area)` 列出 `Area` 中的音符：从 `from` 拍起到 `to` 拍之前，`Reach::Starts` 只取在其中开始的音符，`Reach::Overlaps` 还取之前开始、此时仍在持续的 Hold、Touch Hold、Slide（按最慢的一条路径算结束）和判定线 Hold；`ring_notes` 决定是否取圆环式音符，`lines` 只取这些判定线上的音符。结果是按拍位排序的 `clipboard::Selection`，判定线本身从不框选。`Selection::add`、`remove` 和 `toggle` 把新框选与已有选择合并，分别对应按住 Shift、取消和按住 Ctrl 或 ⌘ 的框选。
- `filter` 模块按音符本身的属性选择（D268），与按时间的 `area` 并列。`Filter` 列出条件，留空的项不限制：圆环式的种类（`RingKind`）、键位、触摸区组（`Group`，只设键位时不选 Touch，只设组时不选键上的音符，两者都设时取并集）、绝赞、EX 和地雷；判定线音符的种类、所在判定线、下落的一侧和是否为假音符。只设圆环式条件时不选判定线音符，反之亦然；种类列表为空表示不选这一类玩法的音符。`select(chart, filter, within)` 按拍位给出 `Selection`，可只在已选内容中查找，选中的判定线算作它的全部音符；判定线本身不会被选中。未知字段读取时报错，免得拼错的条件选中全部音符。网页库为 `selectMatching`
- `properties` 模块一次修改所有选中音符的属性（D255），对应属性面板在多选时的批量修改。`Change` 只列出要设定的属性：圆环式的绝赞、EX、地雷、星星路径的绝赞（`slide_break`）、Tap 的画法和 Touch 的烟花，判定线音符的种类、方向、是否假音符、沿线位置、流速、宽度、判定宽度、离线偏移、提前显示时间、不透明度和打击音（`null` 恢复默认）。某种音符没有的属性对它不起作用；改成 Hold 要求音符本来有长度，Hold 改成其他种类时去掉长度。`change(chart, selection, change)` 只为真正改变的音符生成 `UpdateRingNote` 或 `UpdateLineNote`，数值不是有限数、不透明度不在 0 到 255、宽度和时间为负时整体拒绝。`set_length(chart, selection, beats)`（D258）把选中的音符设为同一长度：大于 0 时 Tap 和判定线音符变为 Hold、Touch 变为 Touch Hold，为 0 时 Hold 变回 Tap、Touch Hold 变回 Touch，Slide 和原文保留的音符不变，负长度返回 `NegativeLength`。`adjust(chart, selection, &Adjust)`（D260）按各音符自己的值相对修改选中的判定线音符，保留它们之间的差别：`add` 加到位置、离线距离、不透明度（结果限制在 0 到 255）和出现时间（结果不小于 0），`multiply` 乘到流速、宽度和判定宽度；加的不透明度不在 -255 到 255、宽度或判定宽度的倍数为负、数值不是有限数时整体拒绝。
- `tempo` 模块对应“BPM 与偏移调整”中的打拍测速（D257）。`from_taps` 对跟着音乐每拍点一下的时刻做最小二乘直线拟合，给出 `Estimate`：BPM、偏移（0 秒之后第一个拟合拍，即 URC 第 0 拍所在的音频时间）、第一次点击的拟合拍、跨越拍数、所用和舍弃的点击数及均方根偏差。离上一次点击的拍数多到超过 2³²−1 拍的点击（如一串极密的点击之后很远的点击）也舍弃，不再让拍号溢出（D359）。每次点击是第几拍按间隔的中位数推算，约两拍的间隔算两拍，不足半拍的视为双击舍去；第一次拟合后舍去偏离超过四分之一拍的点击再拟合一次。少于 `MIN_TAPS`（4）次可用点击时返回 `None`。结果是浮点数，由工作台按谱师的选择取整后写入时间设置。
- `shared` 模块对应[工程与难度管理](../../VISION.md#工程与难度管理)中“各难度默认共享 BPM、拍号和时间偏移，谱师可以为某个难度单独覆盖其中任意一项”（D235）。URC 在每张谱面里各存一份时间设置，共享按属性判断：偏移、BPM 表、拍号表分别与另一张谱面相同即视为共享。`follow(old, new, other)` 给出另一张谱面跟随改动后的时间设置，共享的属性换成新值，单独覆盖的保持原样；`sharing` 列出与某张谱面至少共享一项的谱面。`Edit::SetTiming` 和 `Edit::Retime` 的 `shared` 为真时，把改动按属性带到这些谱面，`Retime` 对每张谱面用同一条规则，整体是一步撤销。判定线也按相同的思路共享（D270）：另一张谱面里除 ID、音符和父线 ID 之外完全相同、且父线也共享（或都没有父线）的判定线视为共享，复制到其他难度的判定线在单独修改之前一直共享。同一张谱面里有多条相同的线（如还没有动画的空线）时，按它们在相同线中的先后配对，两张谱面的数量不同就都不配对，以免改到碰巧相同的线。`line_sharing` 列出共享的线，`Edit::UpdateSharedLine` 与 `UpdateLine` 相同，并在同一步里把属性和动画带到这些线，各线保留自己的 ID、音符和父线。
- `workbench` 模块对应[实时预览、试播与试玩](../../VISION.md#实时预览试播与试玩)中退出后恢复工作台的要求（D180）。`View` 记下打开的谱面、选中的对象（与 `clipboard::Selection` 相同）、时间轴光标（歌曲秒数）和缩放比例；`View::preview(mode, start)` 开始试播（`Playback`）或试玩（`Play`），从开头、光标或指定秒数（`Start`）开始，返回带原视图的 `Preview`。`Preview::leave(document)` 按当时的文档恢复视图：选中但已不存在的对象移出选择并列在 `dropped` 中，谱面已删除时不打开谱面（`chart_gone`）。光标为负、缩放不大于 0 或起点为负时报 `WorkbenchError`。

- `templates` 对应[演出模板与导入素材](../../VISION.md#演出模板与导入素材)（D196）。`Template` 把一段动画、特效、判定线组合或演出片段保存为 JSON，并列出制作者开放的 `Param`：数值、整数、拍数、颜色、纹理、音效、文字和开关，各带默认值和可选范围。内容中的 `{"$param": 名称}` 在填写时换成选定的值，数值参数可加 `scale` 和 `offset`，让关键帧随持续时间按比例移动；`{"$literal": …}` 原样保留。`check` 列出版本、参数、占位符和未使用参数的问题，`instantiate` 校验选定的值、补上默认值并返回替换后的内容。占位符只替换整个值，不执行任何表达式。
- `notes` 对应[基础交互与自定义音符](../../VISION.md#基础交互与自定义音符)（D206）。`NoteTemplate` 由若干 `Step` 组成，每步是一种 `Interaction`（Press、Release、Sustain、Contact、Follow、Flick、Direction、Repeat、Avoid、Analog、Motion），带起始拍和持续拍，`after` 列出必须先成功的前面步骤。`Constraints` 限定手指（任意、同一根、不同手指）、左右手和输入设备，`Group` 把两步以上组合为同时、依次或任选其一。Direction 只给前一步的 Flick 或 Follow 规定方向，与它同属一个阶段，其余每步各是一个阶段，`scoring` 是 `urg_gameplay::compound::Note`，阶段数必须一致。`check` 一次列出版本、名称、步数、时间、孤立的方向、角度、次数与模拟量范围、体感名称、触发条件、分组、阶段数和计分设置的问题。音符模板的外观、动画和音效沿用 `templates`，跨音符的约束和放置后的输入判定留待游玩界面。
- `urt` 读写 `.urt` 模板包（D214），对应 VISION [原生文件格式与封装](../../VISION.md#原生文件格式与封装)。包是 ZIP，`template.json` 是 `Description`：格式版本、ID、名称、作者、版本、授权、来源，以及一个 `Item`——带参数的演出模板（`presentation`）、音符模板（`note`）或剪贴板片段（`clip`），按 `{"kind", "body"}` 标记。`read_archive` 经 `urg_urc::package::ArchiveFiles` 读取，与 `.urc` 一样拒绝不安全或超出限制的压缩包，`template.json` 最大 8 MiB；`Contents::check` 列出格式过新、名称为空、模板自身的问题，以及演出模板的纹理和音效参数默认值指向包里没有的文件。规范草案见 [URT 1](../specifications/urt/README.md)。

### urg-playback

`Transport::position(now).has_ended` 表示到达结尾。自然播放结束后直接调用 `play` 就能从头或有效的循环起点重播，无需先调用 `pause`。同一段播放中再次调用 `play` 不改变进度。 `play_with_origin` 可以指定无有效循环时的重播起点。客户端以最早的负时间音符或零点为起始位置，避免重播时跳过前奏。

播放器中只与时间有关的部分，不依赖窗口、图形和声卡，可以单独测试（D77）。

- `Transport` 记录播放、暂停、定位、倍率和 A–B 循环。它不自己读时钟，每个方法都接收宿主当前的时间，只保存最近一次变化，每次按它算出位置，因此逐帧取位置不会累积误差，连续播放到某一时刻与直接定位到该位置一致。宿主时钟回退时位置不动。循环在位置到达终点时回到起点，并在 `Playhead::laps` 中计数，供判定区分第几遍，避免同一音符重复计分；变化时已经越过终点的位置继续播放。回到起点后的播放位置始终落在 `[A, B)`。余数舍入到负数时按当前圈起点处理，位置舍入到 B 时计入下一圈，圈数上限为 `u64::MAX`（D429）。设置歌曲长度后，播放到末尾停住，再次播放从循环起点或开头开始。`RangeEnd::Rewind` 把循环改为练习区间（D122）：到终点后回到起点并停住，`laps` 为 1，宿主据此显示暂停界面；此后任何操作都把这段停留当作停在起点的暂停，`play` 从起点重练一遍。
- `Timeline` 在歌曲秒数、拍和小节之间换算，并按秒、拍、小节或帧前后移动。拍线和小节线先用有理数精确算出再换成浮点数，所以从任意位置移动到同一条线得到同一个值；正好在线上时前进到下一条，后退到上一条。`Timeline::from_timing` 按谱面的拍号表划分小节（D231，规则同 `urg_urc::meter`），没有拍号时每小节 4 拍；`with_beats_per_measure` 改为每小节固定拍数，代替拍号。`Timeline::clicks` 给出一段时间内的节拍器点击（D108），每拍可细分为多下，点击落在精确的拍分数上，经过变速也跟着拍走，小节线、整拍和细分分别标为 `Accent::Measure`、`Beat` 和 `Subdivision`，一次最多给出 `MAX_CLICKS` 个。`Timeline::measures_around` 把一段时间扩到前后的小节线，并可多留几个小节（D111），练习区间因此从小节线开始和结束，前面有预备的时间。`Timeline::tempo_marks` 和 `measure_lines` 给出一段时间内的变速点（含拍 0 的初始速度）和小节线，供进度条标记 BPM 变化和小节线（D123）。 `Timeline::slide_times` 在等待和移动时长上加谱面时间与偏移，各自换算为绝对秒数。索引、判定、自动触摸和圆环绘制共用这对端点。Hold 和 Touch Hold 也直接保留结束时刻，避免浮点加减使最后一帧提前或延后。
- 时间轴先检查估计的索引和相邻线，再按需要二分查找。向前和向后步进都跳过当前位置 1 纳秒内的线。超出 `i64` 索引范围时保持原位，不能扩展到有效小节的区间保留排序后的端点。节拍器和小节线只访问至多 `MAX_CLICKS` 个连续候选，两个相接的半开区间不会重复给出同一个拍点。
- 按 [D583](../decisions/501-600.md#d583)，`Timeline::locate` 在临近边界时用步进的有理数网格复核小节及拍位。1 纳秒只用于筛选需核对的候选。实际位置与边界直接比较，分别检查下一小节、小节内整拍和全曲整拍。其他时刻仍用缓存的变速与拍号区段换算。
- [按玩法选取音符并核对时序](../rfcs/0002-playfield-timing.md)（D422）。`urg_urc::PlayfieldKind` 同时以 `urg_converter::Target` 导出。`NoteIndex::for_playfield` 只索引指定玩法，`timing::TimingProfile::new` 单独收集该玩法的判定起止时间，`compare` 按各自时间位次取最大偏差。缺失玩法返回 `None`，空玩法仍有摘要。跨玩法转换保留的另一套音符不会计入。 `TimingShift::signed_milliseconds()` 供 CLI 和桌面结果页显示带符号的毫秒数。仅精确一致时显示 0，极小的非零差值用科学计数法表示。
- `NoteIndex` 把一张谱面两种玩法的音符换算成歌曲秒数的起止时间：Hold 到松开为止，Slide 从星星头到最后一条路径走完；无法建模的原文音符没有时间，不列入。`overlapping(from, to)` 找出这段时间内的音符，包括之前开始、仍在持续的 Hold，供画面和判定取用；`density(bucket)` 统计每段时间开始的判定音符数，用于进度条上的密度曲线。它不记录已经画过或判过什么，所以定位后和连续播放到同一时刻得到相同的结果（D78）。
- `AutoFingers` 给出自动演示中模拟手指在圆环上的位置（D100），供画面画出触摸轨迹：Tap、星星头和 Touch 在判定时按下 `PRESS_SECONDS`（0.1 秒），Hold 和 Touch Hold 按到结束，Slide 等待结束后按 `geometry::slide_contact_lines` 生成触点，和圆环按键、触摸判定共用路径拆分规则。通常每轨一指，末段为扇形时三指分赴终点及相邻两键，中途的扇形只走中线（D901）。每条支路保留原音符和轨道编号，逐段时长的路径每段按各自的时长匀速移动。位置只取决于所问的时刻，跳转到 Slide 中段和连续播放到那里得到同一位置。地雷、隐藏星星头和原文音符没有手指
- `RingScene` 为逐段计时的连接 Slide 缓存 `Timeline::slide_paths` 给出的结束秒数和累计路程占比。用歌曲时间找到第一个尚未结束的段，再在段内插值。这样星星和箭头使用与模拟手指相同的接点边界（[D766](../decisions/701-800.md#d766)）。
- `AutoFingers::crowded(limit)` 按指定手指数检查手法可行性（D103），找出同时需要超过 `limit` 根手指的时段：Tap、星星头和 Touch 只在判定时刻占一根手指（为画面显示而停留的 0.1 秒不算），Hold、Touch Hold 和移动中的每条 Slide 路径从开始占到结束；`most()` 给出同时需要的最多手指数。
- `AutoFingers::hands()` 给出[练习辅助](../../VISION.md#mod-系统)中的指法提示（D284）：每个按下或移动的手指建议用哪只手。圆环右半边的音符用右手、左半边用左手，正中的用空闲更久的手；同时击打的音符从左到右分给两只手；与上一个单押相隔不到 `ALTERNATE_SECONDS`（0.2 秒）、又在同一侧的单押换另一只手，形成交互；一只手正在按 Hold 或跟着星星路径移动时，新音符交给另一只空闲的手；星星路径留给击打星星头的那只手。
- `Veil` 给出 Hidden、Sudden、渐隐和渐显下音符的不透明度（D110）：接近进度从音符出现的 0 到到达判定点的 1，由宿主按自己的流速用 `approach(appear, judge, now)` 求出；`Cover::Late` 隐藏接近的后段，`Cover::Early` 隐藏前段，`from` 到 `to` 之间线性变化，两者相等时立即出现或消失。预设 `HIDDEN`、`SUDDEN`、`FADE_OUT`、`FADE_IN` 只是默认值，可由玩家调整。
- `ResumeRules { rewind, countdown }` 规划暂停后的恢复（D114）：先倒计时（画面停在回放起点），再从暂停点之前回放，到暂停点恢复判定。两段时长都按现实秒数计，变速练习时准备时间不变；`REPLAY`（回放 3 秒，VISION 的示例）为默认，另有 `COUNTDOWN`（只倒计时 3 秒）和 `IMMEDIATE`（直接继续）。`Resume::phase(elapsed)` 给出倒计时、回放或判定阶段与歌曲位置，`count(elapsed)` 给出要显示的倒计时数字。回放阶段只负责时间，按住的键在恢复判定时交给判定器的 `hold_keys`，不计分也不产生额外的 Miss。
- `Offsets { audio, visual, input, hitsound }` 保存校准中心的四种偏移（D120），单位为真实秒，晚为正：声音晚多久被听到、画面晚多久被看到、输入晚多久到达游戏、打击音比音乐再晚多久被听到。歌曲按音频时钟播放，玩家听到的歌曲时间比播放头晚 `audio`；`heard`、`draw_at`、`input_at` 和 `hitsound_at` 按播放倍率换算成歌曲秒数，分别给出此刻听到的时间、这一帧应绘制的时间、输入交给判定的时间和打击音的开始位置。`plus` 叠加设备配置与单张谱面的调整，不影响其他歌曲和设备；`check` 拒绝非有限值和超过 `MAX_OFFSET`（2 秒）的值。校准建议（D113）的 `offset` 加到 `input` 上即可采纳。
- `Bookmarks` 按位置顺序保存一张谱面的书签（D123），每个书签有歌曲秒数和名称。在已有书签 `SAME_BOOKMARK`（1 毫秒）以内再加一次会改名而不是新增；`next_after` 和 `previous_before` 跳到下一个或上一个书签，跳过正好在当前位置的那个；`get_near` 和 `remove_near` 分别读取和删除容差内最近的书签，等距时取较早者；`in_range` 给出缩放后可见范围内的书签。保存到练习记录由宿主负责，`list` 和 `from_list` 按顺序给出和读回。
- `Waveform` 为进度条和制谱时间轴的音乐波形汇总解码后的音频（D121）：每 `WAVEFORM_BLOCK`（64）帧记一个跨声道的最低和最高采样（`Peak`），每 64 块再汇总一次。`peaks(start, end, buckets)` 把一段时间等分成若干列（如每个像素一列），只读取汇总，任何缩放下都很快，精度为 64 帧（48 kHz 时约 1.3 毫秒）；音频以外的部分为静音，窄于一块的列取它起点所在的块。解码由宿主负责，浏览器用 Web Audio API。
- `Monitor` 从帧时间算出[内置性能监视器](../../VISION.md#内置性能监视器)的流畅度指标（D136）：宿主每帧调用 `record(at, cpu, gpu)`，给出呈现时刻和平台能取得的 CPU、GPU 耗时。`stats()` 给出最近 1 秒的实时 FPS 和平均帧时间、自开始以来的平均 FPS、1% Low（99% 的帧都不超过的帧时间换成的帧率，用 0.1 毫秒一格的直方图统计，超过 1 秒的帧合为一格）、最近帧的平均 CPU 和 GPU 耗时、最长一帧和卡顿次数；卡顿指比前 1 秒平均帧时间长一倍以上的帧，前 1 秒不足 10 帧时不判断。`curve()` 给出最近 10 秒的帧时间曲线。时钟倒退时重新计时并清空最近的帧和曲线，累计数值保留。
- `benchmark` 保存和对比[开发者工具中的基准测试](../../VISION.md#开发者工具中的基准测试)结果（D138）。`Report` 记下场景、设备、版本、影响性能的设置和指标；每个指标标明数值越大还是越小越好，以及是实测还是估算。`Report::frames` 把 `Monitor` 的统计转成平均帧率、1% Low、最长帧、每千帧卡顿数和 CPU、GPU 耗时。`compare` 按名称逐项对比，相对变化在 5% 以内算持平，并列出取值不同的设置，避免把设置不同造成的差异当成版本差异。
- `sync_check` 汇总[延迟与音画同步自检](../../VISION.md#延迟与音画同步自检)（D186）：`Summary::of` 按 `Measure` 给出样本的中位数、平均值、抖动（标准差）和范围，`Drift::fit` 对已播放时间和同步偏差做直线拟合，得出每分钟漂移和偏离直线的程度（不足 10 秒不给结果）。`Measure::is_physical` 标出软件无法单独测准的输入、视觉反馈和打击音延迟，默认记为估算。`metrics` 换成 `benchmark::Metric`，放进基准测试报告保存和对比。
- `moments` 列出谱面中可供音效提示跟随的时刻（D225）：圆环式音符开始为 `note.<种类>`（`tap`、`hold`、`touch`、`touch_hold`、`slide`、`raw`），判定线音符到达判定线为 `note.<种类>`（`tap`、`hold`、`flick`、`drag`），判定线 Hold 结束为 `note_end.hold`，假音符为 `fake.<种类>`，判定线各层和扩展事件开始为 `event.<属性>`，按拍位排序。

### urg-gameplay

**自动触摸回放。** 在 M3 开发分支上，圆环式和下落式的 Rust `TouchJudge::auto_touches()` 改为返回 `Result<Vec<Touch>, JudgeError>`。原先的 `let touches = judge.auto_touches();` 改为 `let touches = judge.auto_touches()?;`，或处理错误后再重放。回放 JSON 不变。两种玩法共用 `replay::MAX_AUTO_TOUCHES`（250,000 个事件），包括抬手和扇形的每条分支。超出后返回 `AutoTouchLimit`，不会交付半段回放。

下落式触屏判定按 `CHECK_INTERVAL` 采样。创建判定器时，先用所有 Hold 的总时长估计开销，必要时按每条线的实际判定动画和 Hold 求交集。估计超过 `MAX_MOVING_HOLD_CHECKS` 时返回 `HoldCheckLimit`。间隔下溢或自动跟随无法产生不同的时间戳时返回 `TouchResolution`。可提高倍率或缩短持续移动的区间。静止的长按仍会跳过不改变判定的检查。播放器按当前歌曲时间查询演示姿态，无需预先生成回放。

`demo::Demo` 按所选视图准备预览用的全完美演示。下落式和键盘、触摸判定共用音符时刻，忽略假音符。圆环式和按键判定共用判定部件，Slide 可见头和各路径分别结算，隐藏头不计。长按和路径在结束时计分。预览不模拟实体按键冲突，不写入成绩。

按歌曲秒数调用 `at`，二分查找已经结算的部件数及其累计得分，包含该时刻的整组同时音符。下落式显示分数，圆环式显示含 Break 加成的达成率。用 `settled` 取相邻帧之间的判定，左开右闭，回退时返回空切片。判定输入接口的 `advance` 则给同一时刻的输入留出处理机会，只结算指定时刻之前的事件。

判定与计分，不读时钟，也不等画面刷新（D80）。每个输入都带有发生时的歌曲秒数，判定只按这些时间推算两次输入之间发生了什么：在输入时、按固定频率或每帧调用 `advance` 都得到相同的判定，满足[判定更新模式与频率](../../VISION.md#判定更新模式与频率)的要求。某一时刻的事件在判定越过这一时刻后才结算，所以正好在 Miss 截止时刻的按键仍能命中。

- `falling::KeyJudge` 是判定线谱面的[全屏按键模式](../../VISION.md#全屏按键模式)，按 Phira 的键盘判定实现：每次新按键尝试命中所有判定线上最早、尚未判定的 Tap 或 Hold 头部，超出窗口则什么也不命中；按住任意键时，±220 毫秒内的 Drag 和 Flick 进入预判定，到时刻按 Perfect 结算；Hold 头部在 ±160 毫秒内触发后，只要有一个键按下即可维持，全部松开超过 50 毫秒且不在最后 220 毫秒内时断开。窗口按真实秒数计算，倍率为 0.5 时只覆盖一半的歌曲时间。假音符不判定。圆环式谱面需先转换为判定线玩法。`KeyJudge::with_zones` 是[分区模式](../../VISION.md#键盘输入)（D91）：屏幕从左到右等分成 1～16 个区域，音符按到达判定时刻与判定线相交处的画布横坐标归入区域，屏幕外的归入最近的边缘区域；每个区域用自己的键、按全屏按键的规则独立判定，Hold 由头部所在区域的键维持。`KeyJudge::with_custom_zones` 由调用方给每个音符指定区域（D92），用于[原谱键位模式和自定义模式](../../VISION.md#键盘输入)；音符也可以属于任意区域：本区域什么也没命中的新按键尝试最早的任意区域音符，任何区域按住的键都能预判定它的 Drag、Flick 和维持它的 Hold。`KeyJudge::with_auto(kinds)` 是[自动辅助](../../VISION.md#mod-系统)中的“指定类型音符自动处理”（D279）：`AutoKinds` 选中的 Tap、Hold、Drag、Flick 由判定替玩家处理，Tap、Drag、Flick 在其时刻、Hold 在结束时判为 Perfect，不受按键影响，按键越过它们去命中下一个音符，它们也不计入 `press_offsets`；`auto_inputs` 不再为它们按键。转换器的 `Report::source_keys(chart)` 按转换来源给出判定线谱面每个音符在原圆环谱中的键位（0～7），Touch 取区域编号，C 区为任意区域。
- `falling::TouchJudge` 是判定线谱面的触屏判定（D286），按 Phira 的触屏判定行为实现（只参照行为，不使用其代码）。触点按触摸时刻判定线的位置和角度换算到线的坐标系，只比较沿线方向的距离，与线的垂直距离不计（即 VISION 的垂直判定）；距离除以画布宽度、音符的 `judge_area` 和判定预设给出的区域倍数（`with_area_scale`，默认 1，D315），不超过 `TOUCH_REACH`（Phira 的 0.21 个 16:9 屏幕高度）算靠近。新触点在靠近且时间合适的音符里选一个：延后 70 毫秒以内算准时、更晚的减去 70 毫秒，Drag 和 Flick 多算一个 Good 窗口，超出音符边缘每个音符宽度加 0.2 秒；Tap 的时间范围为 Bad 窗口，其他音符为 Good 窗口。选中 Tap 按这个时间差评 Perfect、Good 或 Bad，选中 Hold 开始按住，选中 Drag 或 Flick 时这次触摸不命中任何音符。第一次移动之后移动速度达到 `FLICK_SPEED`（每真实秒约 0.57 个画布宽度）的触点算一次滑动，在 Drag 和 Flick 中同样选择，选中 Flick 即预判定并用掉这次滑动。任意触点在 Bad 窗口内靠近 Drag 即预判定；Hold 需有触点靠近才能维持，断开规则同按键判定。Phira 每帧检查一次，结果随帧率变化；URG 在每次输入时检查，有触点按下时另按每真实秒 240 次的固定网格（`CHECK_INTERVAL`）检查，因此结果与宿主多久调用一次 `advance` 无关。网页库通过 `chart.touchJudge` 提供（D287）。触屏输入用 `replay::Touch`（按下、移动、抬起，带触点编号、歌曲时刻和画布坐标）表示，`TouchJudge::take` 接受一个，`replay::play_touches` 按顺序重放一组（D289）。`auto_touches()` 给出全 Perfect 的自动演示触点：每个音符一个触点，位置取该时刻判定线上的音符位置；Tap 和 Hold 头在其时刻按下，Tap 在 1/30 真实秒后抬起，Hold 每 1/60 真实秒跟随音符移动、在尾部抬起；Drag 不按下而是让触点直接移到音符上（相当于已经按住），以免新触摸选中附近的 Tap；Flick 移到音符上后再沿垂直于线的方向快速移动两次。`replay::humanize_touches` 把每一笔（一个触点从按下到抬起）整体平移同一个正态分布偏移，同一编号的后一笔不会早于前一笔结束。`with_auto`、`slide_grade` 和 `slide_check_points` 与按键判定相同（D290）：自动判定的音符不参与触点选择，也不计入 Fast/Late 样本；星星评级改由 `falling::slide_grade` 和 `falling::slide_check_points` 按判定结果计算，两种判定共用。网格上不会改变结果的检查会被跳过（D291）：按住的 Hold 和窗口内的 Drag 只在其判定线运动时、或触点与音符状态不一致时需要检查，滑动中的触点只在可能选中的 Drag 或 Flick 进入范围后需要检查，因此在静止的判定线上按住多久都不增加耗时；判定线是否静止由 `Poser::judge_pose_still_until` 给出。
- `replay` 保存和重放输入（D93）：`Recorder` 包装判定，保留它接受的每个按下、松开和暂停后恢复（`Input`），`play` 把一组输入按顺序交给任一实现 `KeyInput` 的判定。同一组输入在任意帧率和更新方式下重放得到相同的判定，交给另一套规则的判定（例如圆环式的经典规则或不同的判定窗口）即为 VISION 中[实际成绩与模拟成绩](../../VISION.md#实际成绩与模拟成绩)的重新判定，结果是模拟成绩。`simulate` 对比实际与模拟的判定，列出评级变化的音符和变好、变差的数目（D187）。`humanize` 给一组输入的每次按下和对应的松开加同一个正态分布的偏移，即[拟人自动游玩](../../VISION.md#mod-系统)（D189）。输入序列化为带 `kind` 字段的 JSON；回放文件还需要记录谱面、玩法和规则，由播放器决定。
- 两种 `KeyJudge` 的 `auto_inputs()` 给出[自动演示](../../VISION.md#自动演示)的输入（D94）：每个音符在其时刻按下对应的键（下落式另有一个从头按到尾的键接住 Drag 和 Flick，离 0 很远、零点几秒被舍入掉的时刻也保证在首个音符之前按下、末个音符之后抬起，D342），交给 `replay::play` 即得到演示分数。圆环式的星星路径由判定的星星方案处理；谱面要求同一个键在 Hold 期间再次按下时，这个 Hold 可能打不满。
- `falling::Score` 按 Phira 的公式计算连击、准确率（Perfect 记 1，Good 记 0.65）和分数（全 Perfect 为 1 000 000，否则为 900 000 乘准确率加 100 000 乘最大连击占比），并统计 Good 的早晚。`status()` 给出目前全 Perfect、Full Combo 还是已断连，`Status::line_color()` 给出 Phigros 式的判定线颜色（D190）。
- `ring` 按 MajdataPlay 的规则评价圆环式音符并计分（D82）。`Grade::of_tap` 和 `Grade::of_touch` 按 1/60 秒的帧数分档：Tap、Hold 和星星头在 1、2、3、4、5、6、9 帧内依次为 Critical Perfect、两档 Perfect、三档 Great 和 Good；Touch 提前不超过 9 帧或延后不超过 9 帧为 Critical Perfect，延后依次到 10.5、12、13、14、15、18 帧。`Score` 计算达成率（累计值、从 101% 往下掉的剩余值和旧版达成率）、DX 分数、连击、AP+、AP、FC+、FC 和 Great、Good 的早晚，`Rank` 给出 SSS+ 到 D 的评级。每个星星头算一个 Tap（绝赞头算 Break），每条路径算一个 Slide，无头星星只算路径。
- 按原谱计分时，星星转成的 Drag 是它的检查点（D116）：`ring::Grade::of_check_points(hits)` 按 Falling Mode 的综合判定，分别按命中位置（全中为 Critical Perfect，首尾为 Perfect，首点加其他为 Great，有命中为 Good）和命中比例（`x` 个点命中 `max(1, ⌊x⌋)`、`⌊0.75x⌋`、`⌊0.5x⌋`、`⌊0.25x⌋` 个）评级，取较好的一项；`falling::KeyJudge::slide_grade(points)` 用判定线判定的结果给出一条路径的等级，Miss 以外都算命中，所有点判定完之前返回 `None`。
- 混合计分时，每个 Drag 独立计入连击，共同分配原星星的分数（D117）：`ring::check_point_weights(count, end_weight)` 给出首尾权重为 `end_weight`、其余为 1 的份额，`ring::Score::add_check_points(kind, points)` 把每个检查点计为一次判定，按权重加权得分（向下取整）和 DX 失分（向上取整），整条星星在 DX 满分中仍算一个音符；`falling::KeyJudge::slide_check_points(points, end_weight)` 把判定线判定转成检查点，Miss 以外记为 Critical Perfect。
- `ring::KeyJudge` 是圆环式原谱键位模式的按键判定（D83），8 个键对应圆环上的 8 个位置。每个键上的 Tap、Hold 和星星头按时间排队，只有新按下才尝试最早未判定的那个：9 帧内按 `Grade::of_tap` 评价，EX 命中即 Critical Perfect，超出范围的按键不命中任何音符，延后 9 帧仍未命中记 Miss。Hold 在尾部结算：从头部后 6 帧到尾部前 12 帧累计松开时长，头部已判定时不超过 2 帧的松开不计；按住比例 100%、67%、33%、5% 以下依次降低头部评价，头部 Miss 但按住至少 5% 记 Good。地雷在 3 帧内被按下记 Miss，地雷 Hold 在此后到尾部之间按住也记 Miss，否则为 Critical Perfect。`Schemes::buttons` 选 `ButtonScheme::AnyKey` 时为圆环式的[全屏按键模式](../../VISION.md#全屏按键模式)（D90）：不区分键名，新按下尝试所有键位上最早未判定的 Tap、Hold 或星星头，同时出现的两个音符需要两次新按下，按住任意键即可维持已命中的 Hold；评价窗口不变。任意键负责的地雷（全屏按键的按钮地雷、任意键方案和 C 区的 Touch 地雷）只被没有命中音符、也没有推进星星路径的新按下触发，为其他音符按住的键不触发，也不挡住后面的音符。Touch 与 Slide 按 VISION 的[输入方案](../../VISION.md#touch-与-slide-的输入方案)由调用方通过 `Schemes` 选择，不设默认值：`TouchScheme::Auto` 自动命中；`AnyKey` 让没有命中本键音符的新按下去命中最早的 Touch（提前 9 帧到延后 18 帧，按 `Grade::of_touch` 评价），Touch Hold 按住任意键即可；`Keys` 让 A3、B3、D3、E3 只接受 3 号键，没有编号的 C 区仍接受任意键。Touch Hold 从头部后 15 帧开始检查按住。Touch 地雷在提前 9 帧到到点之间被按下记 Miss。`SlideScheme::Auto` 自动完成路径；`HoldAnyKey` 在星星移动期间按住任意键，按住比例像头部为 Critical Perfect 的 Hold 一样降档，不足 5% 记 Miss；`Keys` 按 `urg_urc::geometry::judgment_areas` 求出路径经过的 A、B 区，从星星头前 0.05 秒（真实时间）起依次按下（或按住）对应编号的键（D381），跳过没有编号的 C 区，作为整条 Slide 结尾的扇形（`w`）按 MajdataPlay 拆成三条线，分别通往终点前一键、终点和后一键，三条都走完才算完成；连接 Slide 中间的扇形只取中间一条（D87）。`ring::JudgeMode::Classic` 按 MajdataPlay 的经典判定模式：Hold 在松开时判定，终点前 9 帧到后 14 帧内松开保留头部评价，否则记 Good，过终点 20 帧仍按住时在那时结束；原谱键位的星星路径用固定的 4、8、12 帧 Perfect 和 16、20、24 帧 Great 窗口；Touch Hold 和地雷不受影响（D88）。触摸区用 `press_area`、`release_area` 和 `hold_areas` 传入（D305）：某键的 A 区同时按下该键，用于 Tap、Hold、星星头、按键游玩的 Touch 和按键跟随的星星，键和它的 A 区同时按住算一个键；`TouchScheme::Areas` 让 Touch 只由自己的区域的新按下命中、由按住该区域维持，`SlideScheme::Areas` 让星星按 `judgment_areas` 依次触摸经过的 A、B、C 区，C 区不跳过，按键不算；`auto_inputs()` 按 `Keys` 跟随星星：每条线上的键在星星离开前一个区域时按下，最后一个键在星星到达最后区域时按下，结尾扇形三条线共用的键只按一次；`Areas` 方案经过内圈区域的星星只能用触屏自动演示，不在其中（D380）。`Rules::is_slide_skipping`（默认开启）像 MajdataPlay 的 Slide Skipping 设置一样，允许在触摸下一个区域之后的区域时跳过下一个区域，但不能连续跳过两个，按键跟随的星星不跳过（D311）。`ring::TouchJudge` 是圆环式的触屏判定（D306）：触点是圆环坐标系（`y` 向上，圆环半径为 1）中的点，覆盖其中心和周围 `finger_radius`（默认 `FINGER_RADIUS` 0.05）处 8 个点所在的触摸区。`ContactRadii` 可按 A～E 组独立增加半径（D906），默认增量均为零。正增量在该方向上每隔 0.0125 再采一圈，并取准确终点，只保留命中对应组的点。某区第一次被覆盖时 `press_area`，最后一个触点离开时 `release_area`，因此第二个手指放到已按下的区域不算新触摸，手指滑入新区域算触摸。默认方案 `TouchJudge::SCHEMES` 为按键位的 Tap、按区域的 Touch 和星星，也可以传其他 `Schemes`；`press`、`release` 和 `hold_keys` 同时接受实体键。没有按下过的触点移动时按暂停恢复处理：区域算按住（`hold_areas`），不命中 Tap、星星头或 Touch。`auto_touches()` 给出自动演示触点：Tap、Hold 和星星头按在本键 A 区中心，Touch 按在 `touch_position`（`TouchScheme::Keys` 时按同号 A 区），两帧后或在尾部抬起；`SlideScheme::Areas` 和 `HoldAnyKey` 的星星从开始移动到结束匀速沿路径移动，每帧且每 `AUTO_STEP`（0.02）至少移动一次，结尾扇形用三个触点分别沿三条线；地雷和自动完成的部分没有触点。后一个触点要落在前一个仍停留的区域上时，前一个提前 1 毫秒抬起，后一个沿用前一个的编号，使 `replay::humanize_touches` 不会让两者重叠。`KeyJudge::path_passed(id, track)` 和 `paths_passed()` 给出按键或按区域跟随的星星路径已走过的比例（D310）：完成的最后一个区域离开路径处，结尾扇形取三条线中落后最多的一条，判定后为 1，自动完成和按住任意键的路径为 `None`，`TouchJudge` 同样提供。`replay::play_touches` 改为接受实现 `replay::TouchInput` 的任意触屏判定，圆环式 `TouchJudge` 也实现 `KeyInput`；网页库通过 `chart.ringTouchJudge` 提供（D307）。最后一个键按下的时刻与星星到达最后一个区域的时刻相比评价：3 档 Perfect 的界线为 14 帧加星星在最后区域停留时长的四分之一（最多加 22 帧）的三分之一、三分之二和全部，Great 为 21、25、29 帧，其余为 Good；星星走完全程后 36 帧仍未完成时，只差最后一个键记 Good，否则记 Miss。帧按真实时间计，变速时换算成歌曲秒数；定时事件与 `falling::KeyJudge` 一样只在判定越过该时刻后结算，属性测试确认更新频率不影响结果。
- `ring::Strictness` 是圆环式按键判定的严格判定预设（D101），由 `KeyJudge::with_strictness` 设置：判定窗口不变，MAJI、GACHI、GORI 依次只保留更少的评价，`Grade::under` 把其余评价往下降，GORI 下除 Critical Perfect 外都是 Miss。
- 判定窗口可以放宽或收紧（D107）：圆环式用 `ring::Rules`（判定模式、严格等级和窗口倍数）传给 `KeyJudge::with_rules`，偏差按除以倍数后的值评价，自动 Miss 等计时也按倍数伸缩，判定里记录的仍是实际偏差；下落式用 `falling::Limits::scaled` 伸缩 Perfect、Good 和 Bad 窗口，Hold 允许松开的时间不变。判定器会拒绝非有限、为负或前后颠倒的窗口（`JudgeError::InvalidWindows`、`JudgeError::InvalidLimits`）。
- `challenge::Challenge` 检查挑战模式的失败条件（D102）：出现 Miss、断连、低于指定档位、断连次数超限和生命值耗尽。两种玩法的评价先放到同一组档位 `Tier` 上（Critical、Perfect、Great、Good、Bad、Miss），Bad 和 Miss 断连；逐条加入判定，记下最先失败的条件、判定序号和时刻，失败后生命值和断连次数照常更新，暂停回退后可用 `Challenge::of` 从判定列表重建。失败后的动作由宿主决定。结束时才能判断的目标用 `challenge::Goal`（D112）：`FullCombo`、`AllPerfect`（都不低于 Perfect）、`AllCritical`（圆环式 AP+）和 `Score { at_least }`，评级和个人最佳都写成分数下限，分数取该玩法显示的数值。
- `compound` 是复合音符的判定与计分（D205），对应[复合音符的判定与计分](../../VISION.md#复合音符的判定与计分)。各阶段的判定器给出 `Stage`（得分比例 0～1 和是否命中），`Note` 选择 `Method`：独立判定每个计分阶段各得一个结果；整体判定取平均，最差判定取最低且有阶段漏掉即漏掉，加权判定按权重平均，关键节点判定要求指定阶段命中（不计分的阶段也要命中）、再取平均，自定义判定用 `Rule` 组合最差、最好、加权平均和必须完成，最多嵌套 16 层。每个阶段可设是否计分、是否计入连击；`AfterMiss::End` 让漏掉的阶段之后都算漏掉；全部阶段满分时加上 `bonus`。阶段数为 1～64，设置不合阶段时返回 `CompoundError`。阶段内的时间窗口、空间容差和中途重新接入由各阶段的判定器负责。
- `cross` 把转换后判定线谱面的游玩按原圆环式谱面结算（D118），属于 VISION 的“判定结果换算”，不重新判定：`source_score(source, origins, paths, judgments, scoring)` 按转换记录把每个原谱音符映射到它生成的音符，非 Drag 的第一个已判定音符即该音符或星星头，星星路径取它的 Drag。`Scoring::Source` 每个原谱音符计一次，路径用 `Grade::of_check_points` 评级；`Scoring::Mixed { end_weight }` 每个 Drag 单独计连击并分配路径分数。等级按 `grade_of` 换算（Perfect 为 Critical Perfect，Good 为 1 档 Great，Bad 为 Good），偏差的正负给出 Fast/Late；按判定完成的时刻排序后计入，连击跟随实际游玩顺序；没有生成已判定音符的原谱部分计入 `unplayed`，不计入总分。反方向的 `line_source_score(source, origins, judgments)`（D262）把判定线转成的圆环式游玩按原判定线谱面结算到百万分制：每个非假原谱音符计一个音符，取它生成的各圆环音符所有判定中按 `falling_grade_of` 最差的一个，Fast/Late 跟随这个判定，按最后一个判定的时刻排序计入；转换报告的 `merged` 记下由多个原谱音符合并成的音符的其余来源（如一串 Drag 合成的星星），与 `origins` 一起列出每个来源。
- 同一局可在另一种计分体系下并列展示（D119）：`cross::million_score(part_count, judgments)` 把圆环式游玩换算到百万分制，每个判定部分算一个音符，Critical Perfect 和 Perfect 为 Perfect，Great 和 Good 为 Good；`cross::achievement_score(note_count, judgments)` 把判定线游玩换算为达成率，每个音符按 Tap 计，等级按 `grade_of` 换算。`falling::Score::add_grade(grade, is_early)` 供不带判定线判定的换算使用。
- `calibration` 给出校准中心的输入偏移建议（D113）：`from_taps(beats, taps)` 把跟拍点击与最近的节拍配对，同一节拍只取最近的一次点击；`from_offsets(offsets)` 用多次游玩的按键偏差做历史分析。建议取偏差的中位数，附带偏差到中位数距离的中位数作为离散程度和样本数，少数误点或失误不会明显拉偏结果。只给出建议，不修改设置，符合 VISION“只有玩家手动启动才执行自动校准”。判定线式用 `falling::KeyJudge::press_offsets()` 取样本，排除按住的键接到的 Drag 和 Flick（它们的偏差总是 0）。 `visual(seen, input)` 处理视觉校准（D183）：静音时跟随画面上的提示点击，点击晚到的时间为画面延迟加输入延迟，减去设备的输入偏移即为画面偏移；输入偏移来自只听声音的跟拍且没有设音频偏移时，结果是画面相对声音的偏移，正好用于让画面对齐听到的声音。
- `mods` 把一组 Mod 描述成一个列表（D126），用于保存和分享预设、记录每局启用的 Mod 和判断个人最佳资格。`Mod` 以 `{"mod": "hidden"}`、`{"mod": "rate", "rate": 1.5}` 这样的 JSON 读写，涵盖镜像、旋转、随机、逐音符乱序（`shuffle`，D185）、分段随机（`phrase_shuffle`，D271、D272）、随机音符类型（`random_types`，D188）、判定线晃动（`line_sway`，D276）、动态流速（`dynamic_speed`，D277）、拟人自动游玩（`human_play`，D189）、判定线谱面指定类型音符自动处理（`auto_notes`，`kinds` 与判定预设的 `falling.auto` 相同，D280）、圆环式 Touch 或星星路径自动完成（`ring_auto`，`touches`、`slides`，D283）、Touch 判定区域倍数（`touch_area`，D283）、Auto Pilot（`auto_pilot`，D281：游戏负责移动、玩家负责按下，即圆环式星星路径自动完成，判定线式 Drag 和 Flick 自动处理；`auto_kinds`、`plays_slides` 和 `plays_touches` 汇总成判定器的参数）、判定线随表现变色（`line_color`，D190）、音符缩放（`note_size`，`scale` 只改画面不改判定区域）、Rainbow（`rainbow`）、禁用谱面 Shader（`no_shaders`）、隐藏判定线（`hide_lines`）、隐藏 Slide 轨迹（`hide_slide_tracks`）、触摸位置高亮（`touch_highlight`，以上 D282）、音乐倍率（`nightcore` 让音高跟着变，默认保调）、音符流速、Hidden、Sudden、渐隐、渐显、严格判定、判定窗口倍数、Auto Play、各种音符变换（包括星星头或终点转 Flick 的 `slide_flick`，`at` 为 `head` 或 `end`，D278）、简化复杂手势（`simplify`，D285）和练习，以及从其他播放器迁移来、URG 没有对应项的 Mod（`unknown`，记下原名，D204）；`category` 按 VISION 的 Mod 表分类。`check` 拒绝不是大于 0 的有限数的倍率、流速、窗口倍数、音符大小和拟人偏差；`conflicts` 列出不能同时启用的两项：同一 Mod 两次、隐藏同一端的两个遮罩（Hidden 与渐隐、Sudden 与渐显），以及 All Touch 与 Touch 转 Tap、随机音符类型与 All Break 或 All EX、Auto Play 与拟人自动游玩、无头 Slide 与星星头转 Flick。`best_blockers` 给出让本局不计入个人最佳的 Mod：Auto Play、Auto Pilot、选了至少一种类型的 `auto_notes` 或 `ring_auto`、放大的 Touch 判定区域、练习、慢于原速、放宽判定窗口，让音符更容易或分值更高的音符变换，以及无法判断难度影响的 `unknown`；镜像、旋转、随机、视觉 Mod、加速、调流速和更严格的判定都计入，暂停不影响。`veils` 和 `note_size` 把视觉 Mod 换成渲染用的遮罩和音符缩放（D312）。各 Mod 仍由各自的模块执行。
- `history` 保存游玩历史并算出个人最佳（D127）。`Record` 记下结束时刻（Unix 毫秒）、改动前谱面的内容哈希、玩法（`Playfield::Ring` 或 `Lines`）、计分体系（`System::Achievement` 或 `Million`）、分数、是否 FC 和 AP、是否通关（由宿主判断，D128）、启用的 Mod，以及从其他播放器导入时的来源。`History` 按游玩时间排列，`add` 把导入的旧成绩插到对应位置，新纪录不覆盖旧记录；`best(chart, playfield, system)` 只在同一谱面、同一玩法、同一计分体系中取 `counts_for_best` 的最高分，同分取最早的一次；`Filter` 按谱面、玩法、无 Mod、包含指定 Mod 和只看计入个人最佳的记录筛选。整个历史以 JSON 数组读写，存储位置由宿主决定。
- `migrate::majdataplay` 读取 MajdataPlay 导出的成绩备份（D169），对应[从其他播放器迁移](../../VISION.md#从其他播放器迁移)。备份中每条成绩汇总了一个难度的全部游玩：最高达成率与 DX 分数、最好的 FC/AP、游玩次数和最后一次游玩时间，按 MajdataPlay 自己的难度哈希保存，下落式成绩带 `falling:` 前缀。这个哈希与 URG 的内容哈希不同，由宿主提供两者的对应关系。每条成绩换成一条来源为 `majdataplay` 的 `Record`，时间取最后一次游玩，没有时区的时间按宿主给出的偏移换算，年份超出 .NET 的 1～9999、日期不存在或时区偏移超出 ±14 小时的时间算作无法读取（D357）；达成率 80% 以上算通过。没有难度哈希的旧版备份、找不到对应谱面、没有游玩次数、无法读取和历史中已有的成绩会跳过并说明原因，所以重复导入同一份备份不会重复添加。
- `progress::summary` 汇总一张谱面在某个玩法和计分体系下的历史成绩（D174），对应[谱面详情页](../../VISION.md#谱面详情页)的历史成绩区域：游玩次数（所有游玩，含让谱面变简单的 Mod）、个人最佳、最近 10 局（`RECENT_RUNS`，新的在前）、进步曲线，以及首次通过、首次 FC 和首次 AP 的时间。进步曲线只包含计入个人最佳的游玩，每个 `Point` 带当时的最佳和是否刷新了最佳，宿主可以同时画出成绩和逐步上升的最佳线。
- `results::plan` 决定结算时成绩、输入回放和录像各自保存、丢弃还是询问（D163），对应 VISION 的[结算保存与回放设置](../../VISION.md#结算保存与回放设置)。成绩默认每局自动加入游玩历史，可改为启用不计入个人最佳的 Mod 时询问，或只保存计入个人最佳的成绩；回放和录像默认询问，刷新个人最佳或 Full Combo 时预选保留，也可设为总是保留、只自动保留这两类亮点局或从不保留。Auto Play 的输入回放总是跳过。
- `updates` 对应[判定更新模式与频率](../../VISION.md#判定更新模式与频率)（D217）：`Mode` 为事件驱动（默认）、固定频率（每秒 60～8000 次，默认 1000）或不限频率，`next_wake(now, next_event)` 告诉宿主下一次何时更新：事件驱动在判定的下一个截止时刻（两个判定的 `next_event`，即计时器堆里最早的时刻），没有待结算的事时只等输入；固定频率从歌曲开头按周期对齐；不限频率立即更新。`next_event` 可能指向已无事可做的时刻，只会让宿主多醒一次，不会晚。回放测试在第七种更新方式下只在输入和截止时刻更新，核对判定与其他方式一致，并检查只在截止时刻醒来就能结算全部 Miss。
- `retention` 按玩家的清理策略列出要删除的回放和录像（D130），删除由宿主执行，可先给玩家看清单。`Policy` 设每张谱面保留最近几份、最长保留时间、总大小上限和是否保留个人最佳那局的文件，`None` 为不限；玩家固定的文件从不删除。先删超龄的和超出每谱份数的，再从最旧的开始删到不超过总大小。默认策略：回放每谱保留最近 20 份、总计 500 MB；录像每谱保留最近 2 份、总计 20 GB；都保留个人最佳，不限时间。
- `practice` 为练习辅助定位失误（D104）：`latest_mistake` 给出最近一次失误的时刻，`dense_mistakes` 找出指定秒数内至少有指定次数失误的密集段，重叠的合并。失误指不高于所选 `Tier` 的判定，两种玩法通用；宿主把时段交给 `urg_playback::Transport` 的 A-B 循环即可反复练习。`practice::Pacer` 按 `Pace`（起始与目标倍率、步长、最慢倍率和连续通过次数）在连续通过时提速、失败时降速，在目标倍率下通过足够次数后给出 `Change::Reached`（D109），什么算通过由宿主决定，例如未失败的 `challenge::Challenge`。
- `reactions` 为响应游玩的动画提供输入（D223）。`Reactions` 按拍位记下一局的每次命中（`Outcome::Hit`）和 Miss（`Outcome::Miss`），可乱序记录，`inputs_at` 给出该拍的连击、距上一次命中和 Miss 的拍数，结果只取决于记录本身，拖动定位、暂停回退和回放都不会重复计数；`forget_after` 去掉某拍之后的记录，供从该处重来。`hear` 用 `urg_audio::analysis::Frame` 填上音乐的响度、频段和起始强度，以 `SOUND_FLOOR_DB`（-60 dB）为 0、满幅为 1。
- `presets` 保存玩家的判定预设（D184），对应[玩家自定义判定预设](../../VISION.md#玩家自定义判定预设低优先级)。`Preset` 在一个名称下记录圆环式的判定模式、严格等级、窗口倍数和 Tap 类、Touch、星星各自的游玩方式，判定线式相对 Phira 窗口的倍数和替玩家处理的音符类型（`auto`，D279，新预设不选），按区域跟随的星星能否跳过一个区域（`ring.is_slide_skipping`，默认开启，旧预设读作开启，D313），以及 Touch 的空间容差 `touch_area`（与设备触摸校准的判定区域缩放相乘；`finger_radius(calibrated)` 把乘积换算成圆环式触屏判定的手指半径，D308）。`RingRules::rules`、`RingRules::schemes` 和 `FallingRules::limits`（判定线式的 `auto` 交给 `falling::KeyJudge::with_auto`）换成判定器的参数；`check` 列出超出范围的设置；`mods(playfield)` 给出用这个预设游玩时要记入本局的 Mod（D283）：圆环式记严格等级、不为 1 的窗口倍数和 Touch 判定区域倍数、自动完成的 Touch 或星星路径，判定线式记不为 1 的窗口倍数、触摸区域倍数（D315）和自动处理的音符类型，个人最佳资格因此只看 Mod 列表；`to_json` 与 `from_json` 以带格式号的 JSON 保存和分享，缺省的设置取内置规则，格式号更新时拒绝读取。
- 两种按键判定都提供 `hold_keys`，用于[暂停后的判定恢复](../../VISION.md#暂停后的判定恢复)（D89）：回退重播期间不把输入交给判定，回到暂停点时告诉判定此刻按住了哪些键。新按住的键算作按住，能接上 Hold、Drag 和星星路径，也会触发地雷 Hold，但不算新按下，不命中 Tap、Hold 头、星星头或 Touch；不再按住的键按松开处理。暂停前的判定保持不变。

### urg-analyzer

谱面分析（D124），供谱面详情页的难度雷达、命令行的 `urg analyze` 和服务端检查使用。`analyze(chart)` 只看判定的音符（判定线的假音符和保留原文的音符不算），给出 `Analysis`：音符数、从第一个音符开始到最后一个结束的时长、平均密度（每秒音符数，时长不足 1 秒按 1 秒算）、任意 `PEAK_WINDOW`（2 秒）内最多音符数折成的每秒峰值密度及其起点、开始时间相差不超过 `CHORD_GAP`（1 毫秒）的多押音符占比和最大多押数、Hold 与星星等长音符占比、不在整拍或半拍上的音符占比、BPM 范围，以及首个以外的变速和圆环式流速变化次数。`Analysis::radar` 把它们换成六个 0 到 1 的雷达轴：密度（平均每秒 8 个为满）、爆发（峰值每秒 16 个为满）、多押、长押和节奏（各占一半为满），以及变速（最低到最高 BPM 相差一倍为满）。切换玩法或 Mod 后传入换算后的谱面重新分析。`render` 给出 `urg analyze` 的文字输出。`groups` 模块按种类列出音符 ID（D129），对应详情页“点击某类音符的统计数量，在预览中突出显示该类音符”：音符同时列在本身种类和所带标记（绝赞、保护、地雷）的组中，判定线的假音符只列在“假音符”组，保留原文的音符不列出。`flashes` 模块检查判定线是否闪烁过快（D132），供 VISION [无障碍与辅助设置](../../VISION.md#无障碍与辅助设置)中“减少视觉刺激”的提醒和谱面检查使用：每 1/64 拍取一次每条判定线的亮度（各层透明度之和乘以颜色的 WCAG 相对亮度），亮度相差至少 `LUMINANCE_STEP`（0.1）且较暗一侧低于 `DARK_BELOW`（0.8）的一次反向变化算一次明暗变化，任意 1 秒内超过 `MAX_FLASHES`（3）次闪烁（6 次变化）的段落合并后列出，分析结果的 `flashes` 和 `urg analyze` 的文字输出都会显示。每段还记下 `steady_at`，即第一次变化前最后一个样本的时刻；开启“减少视觉刺激”时，`steady_at(stretches, line, seconds)` 告诉宿主在这段时间里按哪个时刻的透明度和颜色绘制判定线（D133），位置、旋转和音符照常，跳转时不需要额外状态。只在透明度或颜色事件进行时取样，事件之间数值不变，整张谱面最多取 `MAX_SAMPLES`（约 840 万）个样本，超过后余下的判定线不再检查。WCAG 的面积门槛没有计入，细线是否需要提醒由宿主决定。

`sweeps` 模块对应[让手感参与映射验证](../../VISION.md#让手感参与映射验证)（D210）。`presses` 把每条判定线上判定的音符换成 `Press`（开始与松开的歌曲秒数、沿线位置占画布宽度的比例），`find` 按线、按时间让两只手接音符：音符交给空闲（未按住、同一时刻未接其他音符）且离得更近的手，还没接过音符的手不计距离，两只手都被占用时第三个音符跳过。同一只手相邻两次之间移动至少 `Limits::min_distance`（默认半个线宽）且速度超过 `Limits::max_speed`（默认每秒 3 个线宽）时列为 `Sweep`，并标出另一只手在这段时间是否按住或击打音符。判定线移动或旋转时仍按线上位置估算。`ChartAnalysis` 的 `sweeps` 和 `urg analyze` 的文字输出显示这些结果。

### urg-input

键盘绑定（D131），对应 VISION 的[键盘输入](../../VISION.md#键盘输入)。键名按物理键位（Web 的 `KeyboardEvent.code`，如 `KeyW`），换键盘布局也不变。`Bindings` 让每个键对应一个 `Action`：圆环的 1～8 号键、分区模式的分区、全屏按键模式的任意键、暂停或重开；一个动作可以绑多个键，判定会把它们当作不同的手指。预设有 `ring_letters`（`W E D C X Z A Q`，圆环模拟器常见的键位）、`ring_numpad`（小键盘 `8 9 6 3 2 1 4 7`）、`full_screen`（空格和 `D F J K`）和 `zones(n)`（最多 9 个分区，从主键盘行中间向两边排开），都带 `Escape` 暂停和反引号重开。`check` 找出不存在的键号或分区，以及在绑了圆环键或分区时没有绑键的圆环键和中间缺的分区。`Keyboard` 把宿主的按键事件换成动作：按住时系统重复发出的按下不算新按键；每个键记住按下时的动作，松开时返回它，按住期间改绑定也不会让原来的动作一直按着（D363）；`release_all` 在窗口失去焦点时松开所有键，`ring_keys_down` 供暂停恢复时传给判定的 `hold_keys`。为触摸区和星星路径单独绑键要等判定支持后再加。

`shortcuts` 模块对应 VISION 的[手势、快捷键与全界面操作](../../VISION.md#手势快捷键与全界面操作)（D159）。`Shortcut` 把一个 `Trigger`（带修饰键的键盘按键、标准手柄布局的按钮或触摸手势）绑到某个 `Scene`（界面导航、谱面预览、制谱工作台、正式游玩）中的一个 `Command`。修饰键 `primary` 在 Apple 系统上是 Command，其他系统上是 Control。街机控制器在系统中表现为键盘或手柄，沿用这两类触发方式。`Shortcuts::defaults` 让每个场景在键盘和手柄上都有完整的操作，预览和制谱另有触摸手势；正式游玩只给手柄的 Start 绑定暂停，键盘暂停沿用 `Bindings` 的 `Escape`。`check(shortcuts, play)` 找出同一场景中一个触发对应两个命令（`conflict`），键盘或手柄缺少界面导航必需的命令（`unreachable`，即上下左右、确认、返回和菜单），游玩中除暂停以外的手势（`gesture_in_play`），以及游玩场景中与游玩键位重复的按键（`taken_by_play`）。

`focus` 模块对应 VISION 的[无障碍与辅助设置](../../VISION.md#无障碍与辅助设置)中的键盘焦点导航（D165）。`step` 按方向移动焦点：在前方的已启用控件中，先选与当前控件同行或同列（垂直于移动方向有重叠）的，再选“前方距离 + 2 × 侧向偏移”最小的，让焦点沿着行或列走；到达屏幕边缘时返回空，由宿主决定是否循环。`tab_order` 按阅读顺序排列控件：从上到下分行，与上一行首个控件垂直重叠不少于较矮者一半高度的算同一行，行内从左到右。两者都跳过禁用的控件。`Control` 还可以带 `Role`（按钮、开关、滑块、文本框、链接、标签页、菜单项、列表项）和屏幕阅读器朗读的 `label`；`check` 找出重复的 ID、缺少角色或标签的控件，以及宽或高小于 24 CSS 像素（WCAG 2.2 的最小目标尺寸 `MIN_TARGET_SIZE`）的控件（D166），禁用的控件也检查。

`touch` 模块对应[延迟与设备校准](../../VISION.md#延迟与设备校准)中修正触摸坐标与判定区域的要求（D183）。`Calibration` 按设备保存触摸的偏移（±200 CSS 像素以内）和缩放（0.8～1.25），`correct` 按 `(原始坐标 - 偏移) / 缩放` 换算到玩家想点的位置；`area_scale`（0.5～2）缩放判定区域，`border`（0～200 像素）让落在最外圈判定区域外不远处的触摸仍然有效。`fit(samples)` 用玩家点击的目标与实际触点，按每个轴的最小二乘直线求偏移和缩放，并给出修正后剩余的均方根误差；目标在某个轴上没有展开（都在同一处）时只求偏移。结果只作建议，超出范围由 `check` 报告。

### urg-audio

`analysis::WaveformBuilder` 接受交错的解码采样，保留已完成的峰值摘要和未完成的最后一组。即使声道数据跨包，结束后也与一次输入整段数据使用相同的分组和缩放层级。

音频策略（D152），对应 VISION 的[音频加载策略](../../VISION.md#音频加载策略)和[变速与音高](../../VISION.md#变速与音高)。宿主负责解码和播放，这个库决定怎么做。

- `loading::choose(use, sound, limits)` 按用途和长度选择 `Decode`（完整解码）、`Stream`（流式解码）或 `Chunks`（分块缓存）：不超过 10 秒的声音一律完整解码；更长的音效完整解码，游玩和预览用的歌曲流式解码，制谱和练习分块缓存；按 32 位浮点估算的解码后大小超过 64 MiB 时改为流式解码，三个数值都在 `Limits` 里可调。
- `loading::chunks(sound, start, end, margin, limits)` 给出 A-B 循环或制谱视图需要的块号范围（默认每块 2 秒），前后各多留 `margin` 秒，超出音频的部分截掉。
- `speed::Speed` 是播放倍率（0.25–4）加音高设置：`Keep` 保持音高（默认）、`FollowSpeed` 随速度变化、`Shift(半音)` 单独升降（最多 ±12）。`processing()` 给出速度、音高比和是否需要时间伸缩：速度与音高比相同时只需重采样。`cache_key()` 给预处理缓存区分不同倍率与音高，不需处理时为 `None`。
- `stretch::Stretch` 在立体声采样上执行上述选择。音高随速度时做线性重采样，保调或单独变调时按波形相似度重叠相加（WSOLA）。每个片段从绝对播放时间附近寻找对齐点，左右声道共用位置，避免相位抵消或累计偏移。宿主提供整段采样或带重叠区的解码窗口，定位或换源后可显式清空历史。处理单帧不分配内存。
- [D621](../decisions/601-700.md#d621) 让 `Stretch::window` 在原录音的采样坐标中保存两个片段和下一次预期位置。窗口起点只用于读取和搜索，避免窗口滑动时反复加减整数改变小数相位。重叠不足时仍舍弃不可用的片段。
- 对齐时预先计算重叠区的 48 个比较位置，粗搜和细搜共用同一组偏移。各偏移独立截去采样编号的小数部分，比较到任一侧的片段末尾为止。时钟位置已经零误差时直接保留。否则在粗搜范围内试算最靠近上一段延续位置的候选，用它和当前最优分数中较小的值估算允许的最大平方误差。部分和超过上界才停止比较，选择顺序和同分处理不变。扫描范围超过 4,096 帧或采样可能导致浮点溢出时仍完整打分。
- `Stretch::render` 从录音开头连续生成指定数量的帧，回调可直接写入宿主的声道缓冲。每个重叠区的首帧走 `frame`。当步长正好为一、两个片段均从整数位置开始、插值所需样本完整且时钟未到末尾，余下帧直接遍历两个重叠区，再更新下一帧的期望位置。其余情况仍逐帧读取。网页循环选段使用该接口，实时播放继续用 `frame` 和 `window`。
- `devices::select(settings, outputs)` 对应[高级音频设置](../../VISION.md#高级音频设置)（D153）：玩家选择的设备连接时用它，否则用系统默认设备，再否则用第一个；返回该设备保存的 `Profile`（采样率、缓冲区帧数、最多同时发声数默认 64、低延迟模式、独占模式、音频与打击音校准偏移），设备不支持的独占、低延迟或采样率在这次关闭并列在 `dropped`，不改动保存的值；没有保存过的设备标为 `is_new`，供宿主提示校准。`Profile::check` 检查采样率非 0、缓冲区 16–16384 帧、发声数 1–256、偏移不超过 2 秒（与校准中心的上限相同）。
- `keysound` 对应[多音轨与音频事件](../../VISION.md#多音轨与音频事件)中的交互式音乐（D197）：`Rule` 由谱师为每个声音设置，`trigger` 为 `Input`（跟随实际击打，默认）或 `Chart`（理论时刻），`on_miss` 为 `Silent`（默认）或 `Play`（仍在理论时刻播放），`length` 为 `Whole`（完整播放，默认）或 `Held`（Hold 上松手或结束时停下），`fade_out` 为提前停下时的淡出秒数（默认 0.05，最多 2）。`plan(rule, note, outcome)` 给出开始和停止时刻，不播放或时间不是有限数时为 `None`；`Rule::ASSIST` 是正解音，总在理论时刻播放。`Modulation` 按 Slide 进度在两端之间线性改变音高（±12 个半音）、音量（0–1）或声像（-1–1）。
- `mix` 对应[多音轨与音频事件](../../VISION.md#多音轨与音频事件)中制谱工作台的多轨混音（D216）：`Mix` 由音轨、分组和总音量组成，`Track` 有音量、声像、静音、独奏和所属分组，`Clip` 把音源的一段放到时间轴上，带起点、裁剪偏移、长度、循环段、淡入淡出、音量、声像和按分贝直线变化的音量曲线。`voices(seconds)` 列出该时刻发声的片段、从音源的哪里读取，以及左右两侧的增益：音量按分贝把片段、曲线、音轨、分组和总音量相加，声像把片段和音轨相加后截到 -1 到 1，用等功率声像律；静音优先于独奏，只要有音轨或分组独奏，其余都不发声。`check()` 列出非数值或负的长度、超出 -60 到 12 dB 或 -1 到 1 的值、淡入淡出比片段长、过短的循环、乱序的音量曲线、同一音轨上重叠的片段（只是提示）、不存在或重名的分组。
- `cues` 对应[多音轨与音频事件](../../VISION.md#多音轨与音频事件)中“音频事件可以跟随 BPM、音符或其他事件触发”（D225）：`Cue` 在 `Trigger` 触发时播放一个声音，可以每隔若干拍（`Beats`，最短 1/16 拍，可设起止拍）、在指定拍位（`At`）或在标签匹配的时刻（`Tags`）触发，另有偏移拍数、音量（-60 到 12 dB）和声像。标签是点分的词，`note` 匹配 `note.tap` 和 `note.hold`，`note.tap` 只匹配 Tap。`schedule(cues, moments, from, to)` 按拍位顺序列出从 `from` 到 `to`（不含）之间开始的声音，同拍按提示顺序，只取决于所求区间，拖动和循环结果相同；一次最多 65536 个。全部以拍为单位，变速时跟着音乐走，换算成秒由宿主按谱面计时完成。
- `effects` 对应多音轨与音频事件中“滤波、混响和回声”（D222）：`Effect` 有低通、高通（截止频率 10 Hz–22 kHz，Q 值 0.1–20）、回声（延迟 1 ms–4 s、反馈 0–0.95、干湿比）和混响（房间大小、阻尼、干湿比，均为 0–1），`check` 检查范围。`Chain` 按顺序在交错采样上原地运行效果，并在两次调用之间保留状态：滤波器用 Audio EQ Cookbook 的二阶公式，混响按公有领域的 Freeverb 设计（每声道 8 个梳状滤波器和 4 个全通滤波器，延迟按采样率换算，右声道错开 23 个采样）。截止频率超过采样率一半时降到其下；非有限的采样当作静音。`Chain::new` 拒绝高于 `MAX_SAMPLE_RATE`（768 kHz）的采样率和多于 `MAX_CHANNELS`（32）的声道数（D224），以免回声缓冲随采样率无限增长。混音的片段和音轨各有 `effects` 列表，`Mix::check` 同时检查。由库而不是各平台自带的滤波器处理，保证各平台听起来一致。
- `analysis` 分析宿主解码后的声音（D221），对应 VISION 播放与时间轴中的音乐波形，以及视觉效果与动画中“跟随音量、频谱和节拍变化”。`Waveform` 每 256 帧一格，保存跨声道的最小值、最大值和均方根，再每 4 格合并一层。按 [D551](../decisions/501-600.md#d551)，`columns(start, end, n)` 先找出与每列相交的最细格，逐层读取两端无法整组归并的部分，中间完整组直接使用粗格。均方根按实际帧数加权，包含曲尾不足一格的部分。`Features` 每 512 个采样取 2048 个采样加 Hann 窗做 FFT，给出响度（均方根，dBFS）、250 Hz 以下、250 Hz–4 kHz 和 4 kHz 以上三个频段的能量（满刻度正弦为 0 dB，按 Parseval 定理与频率落在哪个频点无关），以及按压缩幅度的频谱通量算出、以全曲最强处为 1 的起音强度；`at(seconds)` 在相邻两帧间插值，`onsets(threshold)` 取 50 ms 内最高且高于周围平均的帧。多声道先取平均，非有限的采样当作静音，超出 -1 到 1 的采样像输出设备那样截掉（D224），波形的均方根用双精度累加，再大的采样也不会变成无穷；`level(db, floor)` 把分贝换成 0–1 的比例。`tempo(start, end, slowest)`（D259）在一段时间里找稳定的拍子，只在 `slowest` 到其两倍（不含）这一个八度里找：先对起音强度在每个延迟和两倍延迟上做自相关，按帧找到周期；再以百分之一帧为步长用一排拍点找出起音加起来最强的周期和相位；最后取每拍附近的起音峰值，用抛物线定到帧与帧之间，按最小二乘拟合直线，丢掉偏离超过八分之一拍的点后再拟合一次。起音峰值比声音开始早约 244 个采样，结果按此推后。返回 `Tempo { bpm, offset, first, strength }`，`strength` 为拍点上的起音平均值与整体平均值之比，没有稳定拍子时约为 1；少于 `slowest` 的 8 拍或没有起音时为 `None`。不依赖 FFT 库。
- 桌面端由 [urg-client](#urg-client) 负责解码、预览混音和设备枚举，保调使用本库的 `stretch`。

### urg-renderer

`batch::Batch` 把矩形、圆、线段与圆弧整理为有序的圆角矩形实例，颜色使用未预乘的 sRGB。五角星（`Batch::star`，D825）用 `-STAR_SHARPNESS` 标记，宿主的着色器按星形距离函数画出。实心三角形（`Batch::triangle`，D903）用 `TRIANGLE`（−1）标记，前六个数依次为起点和两条边向量的坐标。GPU 复用四顶点条带，末顶点与第三点重合。Canvas 将同色、同起点且首尾相接的扇面合并填色，遇到文字分层即结束。每个实例占 12 个单精度数，坐标原点在左上角。单批次最多 65,536 个实例，多出的形状不进入缓冲区，宿主可查询 `is_truncated`。无效数值会在上传 GPU 前过滤。

播放器用 `Preview` 分别设置演示开关与音符流速。`LineScene::preview_frame` 和 `RingScene::preview_frame` 只改变音符的接近过程，保留歌曲时间、判定线演出和 Slide 移动时间。下落式在排序前按画布范围筛选音符，保留两端跨越画面的 Hold 和有机会进入画面的音符。圆环式用 `slide_paths` 按对象和轨道索引借用路径。`frame` 与 `auto_frame` 仍支持画布外的原速分析。

图形渲染（D293），对应 VISION 的[仓库与模块划分](../../VISION.md#仓库与模块划分)中的 `renderer`。这个库只算出每一帧画什么、画在哪里，不依赖显卡；图形后端按皮肤贴图绘制。

- `lines::LineScene` 按 Phira 绘制判定线谱面的行为实现（只参照行为，不使用其代码）。`frame(时刻, 音符状态)` 给出每条判定线的位置、角度、外观和绘制时的不透明度（所有层都无不透明度事件时为 0，独立 PBC 的缺省值由适配器转成显式 255，D440 修订 D299），以及每个音符在屏幕上的中心、角度、是否在线下翻转、宽度、不透明度和 Hold 的长度；`auto_frame` 按自动演示的状态给出。
- 音符离线的距离为线从现在卷动到音符拍位的距离乘音符速度和 `y` 控制曲线，加上 `y_offset` 乘速度；控制曲线按卷动到音符的距离加 `y_offset` 读取。沿线位置为 `position_x` 乘 `position_x` 控制曲线和倾斜系数；宽度为画布宽度的 `NOTE_WIDTH` 倍乘 `size` 与 `size` 控制曲线。
- 不透明度为音符 `alpha` 乘 `alpha` 控制曲线，`visible_time` 秒前为 0。遮挡线下方的音符隐藏；未击打的 Tap、Drag、Flick 在其时刻后 0.16 秒内淡出，假音符在其时刻消失；已击打的不再画出；Hold 从线开始画到结束，漏掉的 Hold 半透明。判定线不透明度小于 0 时不画它的音符。音符按 Hold、Drag、Tap、Flick 的顺序再按线的 `z_order` 排列。
- 一帧只由时刻决定，连续播放和拖动定位到同一时刻得到同一帧，渲染测试无需显卡就能对比。`LineScene` 保存判定线的副本，不借用谱面，网页库的 `chart.lineScene()` 直接持有它（D296）。`LineScene::with_alpha_codes` 按 Phira 读取 PhiEditor 的负不透明度代码（D314）：`-1` 隐藏音符，`-2` 按遮挡下方的线绘制音符，`-100` 到 `-999` 让音符只在其拍位前 (w − 100) ÷ 10 拍内出现；`urg_format_pbc::has_alpha_codes` 判断谱面是否要求这样读，`mark_alpha_codes` 供 PEC 读取器标记。`LineScene::with_partial_hold_cover` 按 Phira 的 Hold 部分遮挡设置绘制（D318）：遮挡下方的判定线上，还没到线的 Hold 要尾部也在线下才隐藏，否则头部在线下就隐藏；`urg_format_pez::has_partial_hold_cover` 先看谱面包信息文件的 `holdPartialCover`，没有时看 PBC 谱面自己的设置（`urg_format_pbc::has_partial_hold_cover`）。与另一个音符（任意判定线上，含假音符）时刻相同的音符标记 `DrawnNote::is_each`，即 Phira 开启“多押提示”时换用高亮贴图的音符；时刻按秒精确比较，与 Phira 相同（D316）。`LineScene::effects(at, rate, hits)` 按 Phira 给出打击特效（D317）：Perfect 或 Good 命中的 Tap、Drag 和 Flick 在判定时刻、其判定线上 `position_x` 处留下一个特效，Hold 在按下时和之后按住期间每 0.15 真实秒（`HOLD_EFFECT_INTERVAL`）留下一个；特效留在原处，不随判定线移动，角度取当时判定线的角度（从下方来的音符再转半圈），持续 0.5 真实秒（`HIT_EFFECT_DURATION`，Phira 默认资源包的时长），`progress` 从 0 到 1；`auto_effects` 给出自动演示的特效，假音符不留特效。`svg::lines_svg` 把一帧和打击特效画成简易 SVG 图片（D319），不用皮肤：判定线按 Phira 无贴图时的样子画成长 4000、粗 6.75 画布单位（乘缩放）的线，有文字的线显示文字；音符画成与绘制宽度相同、厚度为宽度十分之一的色条，Tap 和 Hold 蓝色、Drag 黄色、Flick 红色，多押音符加金色描边；打击特效画成逐渐变大变淡的圆环；完全在画布外的音符不画（D323）。位置、角度或外观超出数值范围（如事件值大到相乘后溢出）的判定线连同其音符不画（乘上横向缩放后长度溢出的也算），`with_line_length` 忽略不是有限数的长度，位置或尺寸不是有限数的音符和打击特效也不画，SVG 中的大数不再因保留两位小数而溢出（D341）。圆环式的 `RingSettings::is_valid` 要求流速和延迟为有限数、Touch 流速和出现速率大于 0，`RingScene::new` 把无效的项按默认值处理（D343）。`svg::lines_animation` 和 `svg::ring_animation` 把一串帧画成循环播放的 SVG 动画，每帧一组，用离散的 `display` 动画轮流显示，不支持动画的查看器显示第一帧（D323）。`svg::ring_svg` 把圆环式谱面的一帧画成正方形图片（D320）：判定圈和八个按键位置为灰色，Tap 和 Hold 粉色，星星、Slide 和 Touch 蓝色，多押黄色、绝赞橙色、地雷灰色，EX 加白色描边；Slide 路径从箭头隐藏到的位置画成虚线，扇形画出三条线，路径由 `RingScene::slide_lines` 给出；Touch 画成向中心合拢的四个点，到时刻后加圆环，Touch Hold 的圆环随按住时间画满。供 `urg frame` 和网页库的 `lineScene().svg()` 使用，用于肉眼对照播放器和附在问题报告里。`svg::line_textures` 读取每条判定线的贴图，`svg::Texture::embedded` 把 PNG、JPEG、GIF 或 WebP 文件写成 `data:` 地址嵌入图片，尺寸由 `urg_urc::media::image_size` 从文件头读出；有贴图且没有文字的线按 D267 的尺寸画出贴图（D324）；线有颜色时按 Phira 把贴图乘上这个颜色，用 `feColorMatrix` 滤镜在 sRGB 中相乘，每种颜色只定义一个滤镜，没有颜色时按白色即原样画（D325）。多帧 GIF 由 `svg::gif_frames` 按处置方式合成为每帧一张 PNG，`lines::GifClock` 按 URC `extended.gif` 算出播放进度，`Texture::frame_at` 换算为帧，图片和动画中每帧贴图只定义一次（D329）。`skew` 控制曲线尚未处理；图形后端尚未实现。
- `ring::RingScene` 按 MajdataPlay 绘制圆环式谱面的行为实现（D297，只参照行为，不使用其代码），距离以判定环半径为 1。`RingScene::new(谱面, RingSettings)` 接收玩家的 Tap 速度、Touch 速度、出现比例（默认 7.5、7.5、0.265）、星星轨迹淡入偏移和是否旋转星星头。`frame` 和 `auto_frame` 给出每个 Tap、Hold、星星头、Touch、Touch Hold、星星轨迹和星星的中心、角度、缩放、不透明度、是否为同时押（each）以及绝赞、保护、地雷标记。
- Tap、Hold 和星星头先在中心附近（`INNER_RADIUS`，即 1.225 ÷ 4.8）长大，再按音符速度沿键位方向移动，在其时刻到达判定环；音符速度为玩家速度换算后乘音符拍位处生效的 `<HS*x>`，由 `RingPlayfield::speed_at` 给出（D351）。Hold 的头停在判定环上，尾从中心附近以同样速度跟上。Touch 先淡入，四片向中心合拢，在其时刻合上并显示边框；Touch Hold 随后按时长填满边框。星星轨迹在星星头前 3.926913 ÷ 音符速度秒开始淡入到半透明，到星星头前 0.05 秒完全显示；星星在等待时间里于起点淡入长大，移动时按长度沿轨迹前进。没有星星头的星星不画星星；`!` 不淡入，在本应开始淡入时直接完全显示。
- 已击打或漏掉的 Tap、Touch、星星头不再画出；Hold 和 Touch Hold 画到结束，漏掉时半透明；星星轨迹和星星画到移动结束。`RingPart::SlidePath` 的 `progress` 是星星走过的比例，`passed` 是轨迹箭头隐藏到哪里：`frame` 与 `auto_frame` 隐藏到星星处，`judged_frame(时刻, played, passed)` 按判定器的 `path_passed` 隐藏到玩家已经走过的区域，与 MajdataPlay 游玩时一致（D310）。绘制顺序为星星轨迹、Hold 与 Tap 与星星头、星星、Touch Hold 与 Touch，同一层里较晚的音符画在下面。`<SV*x>` 与 MajdataPlay 一样不影响画面；轨迹形状来自 `urg-urc` 的几何（D300 起普通星星与 MajdataPlay 一致）；单独一段的扇形星星（`w`）像 MajdataPlay 一样画三颗星，沿直线分别走向终点和它两侧的键，各自朝向自己的方向，`RingPart::SlideStar` 的 `fan` 标出外侧两颗（D302）；同时押连线留给图形后端按 `is_each` 绘制；同一时刻的音符在谱面中不相邻时也标记为同时押，场景先按时刻稳定排序再标记（D352）。
- `Visuals` 是一局的视觉 Mod（D312），由宿主从 Mod 列表得出，`RingScene::with_visuals` 和 `LineScene::with_visuals` 按它绘制，只改画面不改判定。`veils` 按 `urg_playback::Veil` 遮住音符：圆环式的 Tap、Hold 和 Touch 按各自的出现时刻到判定时刻求接近进度，星星轨迹和星星不遮；判定线式按音符离判定线的距离求进度，从画布高度的 `VEIL_REACH`（0.5）处到线上，这个距离是 URG 自定的。`note_size` 乘到圆环式的缩放和判定线式的宽度上，`hides_slide_tracks` 不画星星轨迹（星星照常），`hides_lines` 让判定线的不透明度为 0（位置仍给出，音符照常）。Rainbow、禁用 Shader 和触摸高亮留给图形后端。

### urg-video

视频播放策略（D154），对应 VISION 的[视频播放技术](../../VISION.md#视频播放技术)。各平台的解码后端由宿主接入，这个库决定显示哪一帧。按 [D824](../decisions/801-900.md#d824)，[`mp4`](../../crates/video/src/mp4.rs) 和 [`webm`](../../crates/video/src/webm.rs) 模块不解码，只从容器读取时长、剪辑表、画面时间和 AAC 先导修正，供两端开始、定位和结束播放；模糊测试的 `videos` 目标检查这些读取。

- `sync::Clip` 用歌曲时间 `start` 表示视频第一帧出现的时刻（可为负），加上时长和是否循环。`frame_at(song_time)` 返回 `Before`（尚未开始，显示静态背景或不显示）、`At(视频内秒数)` 或 `After`（不循环时停在最后一帧）；时长不是正数或时间不是有限数时视为不显示。歌曲时间来自音频时钟，所以暂停、拖动和变速时视频自动跟随。
- `sync::action(frame, target, frame_duration, thresholds)` 比较解码器准备好的帧与应显示的位置：早于目标超过半帧时 `Wait`（保留当前画面），晚于目标一帧及以上时 `Drop`（丢弃取下一帧），相差超过 `seek_after`（默认 0.5 秒，至少一帧长）时 `Seek`，其余 `Show`。帧长不是正数时按 1/30 秒。
- `grid::Grid` 将秒数映射到固定帧率的输出帧。默认每秒 30 帧。短距离前进从下一个可用帧起丢帧，回退和远跳从目标所在的整秒重新解码，以保持变帧率源在定位前后的采样相位。负数与精度不足的时间不请求解码。
- 桌面宿主的 [movie 模块](../../apps/client/src/desktop/movie.rs)已接入可选 FFmpeg 后端。解码线程以 30 Hz、最大 1280 × 720 的 RGBA 帧提交结果，由 wgpu 按当前视频层复用同尺寸纹理。交互只等候后台通知，播放可暂用落后至多 0.1 秒的画面，暂停和截图只接受目标帧或片尾。参见[桌面背景视频原型](../rfcs/0004-player.md#桌面背景视频原型)。
- 按 [D675](../decisions/601-700.md#d675)，[播放窗口](../../apps/client/src/desktop/ui/player.rs)用同一次 `Player::sample` 的 `visual` 生成谱面和视频，用 `at` 生成进度、波形和拍位。两种布局的监视器和播放按钮也共用本帧状态。
- 按 [D704](../decisions/701-800.md#d704)，[桌面视频缓存](../../apps/client/src/desktop/movie/cache.rs)以 `Grid` 的帧号划分半开循环，和解码线程共用同一份图像。后台依次记住区间内的帧，按帧号从后往前淘汰。绘制优先取当前帧号完全匹配的图像，未命中时沿用播放中最多落后 100 毫秒、暂停时必须匹配的规则。同步截图独立解码。
- 按 [D705](../decisions/701-800.md#d705)，[桌面视频解码器](../../apps/client/src/desktop/movie/decoder.rs)沿用 `Grid::read` 的整秒起点。[FFmpeg 过滤器](../../apps/client/src/desktop/movie/ffmpeg.rs)用 `fps` 对齐时间网格，按尚需的第一帧设置 `trim=start_frame`，再缩放。连续读取仍沿用打开的管道。越过片尾且没有取得帧时，单独读取尾部，即使整段短于一秒也保持最后一帧。
- 按 [D706](../decisions/701-800.md#d706)，[桌面视频会话](../../apps/client/src/desktop/movie.rs)在循环中分开记录绘制帧和解码目标，连续读取时交付中间帧。管道的两帧队列移到绘制侧，通常保留最近替换的两帧。切换循环边界时清空这组图像，循环开头的缓存仍单独限制在 32 MiB 和 300 帧以内。
- 按 [D707](../decisions/701-800.md#d707)，[场景](../../apps/client/src/desktop/scene.rs)标明哪些图片来自视频。[绘制器](../../apps/client/src/desktop/draw.rs)按当前视频层检查纹理尺寸和图像引用，只复用相同尺寸的可用槽位。未命中视频而退回曲绘时，曲绘仍按普通图片处理。
- 按 [D708](../decisions/701-800.md#d708)，[桌面视频线程](../../apps/client/src/desktop/movie.rs)在普通顺播时记录最近一次绘制请求的帧号。后台交付一帧后自主检查是否还能向前读，复用循环播放的最近帧槽位。图像尚未到达时只请求所需位置，暂停或定位会替换原目标。
- 按 [D709](../decisions/701-800.md#d709)，[视频解码线程](../../apps/client/src/desktop/movie/decoder.rs)在绘制锁外比较相邻的 RGBA 图像。相同时沿用同一个 `Arc`。[循环缓存](../../apps/client/src/desktop/movie/cache.rs)插入和淘汰时只比较引用，在首次保留与最后一项移除时更新字节数。绘制器按 [D707](../decisions/701-800.md#d707) 复用仍显示同一张图像的纹理。
- 按 [D727](../decisions/701-800.md#d727)，[桌面 FFmpeg 后端](../../apps/client/src/desktop/movie/ffmpeg.rs)首次读到空的网格位置后，另从容器末尾前一秒定位，保留到前一个关键帧的预卷。把末段各帧的时间设为半秒，再按一秒一帧向下取整，结束时刻向上取整，只传回最后一张图像。[解码器](../../apps/client/src/desktop/movie/decoder.rs)在会话内保留这张图像和已确认无网格帧的最早位置。更早的请求照常定位，遇到更早的空位再更新边界。
- 按 [D728](../decisions/701-800.md#d728)，[循环缓存](../../apps/client/src/desktop/movie/cache.rs)用一个位置保存已知末帧，覆盖从该位置到循环终点前的所有请求。视频先于循环结束时，更新片尾边界会清理已被覆盖的后续条目。边界之前仍要逐帧命中，最早的缺口仍作为解码目标。
- 按 [D710](../decisions/701-800.md#d710)，[桌面模型](../../apps/client/src/desktop/model.rs)在交互预览开始播放时先发出视频请求，再同步音频设备。按 [D785](../decisions/701-800.md#d785)，[视频会话](../../apps/client/src/desktop/movie.rs)用传输时钟的播放倍率把实际半秒换成歌曲时间。在首图前这段时间可以预读，但仍返回无画面。暂停、同步截图和首图前就结束的循环跳过准备。开始或改变倍率时先按 30 fps 估计步长，两次实际推进后通常只用观测值，循环末尾见下文。
- 按 [D711](../decisions/701-800.md#d711)，[视频会话](../../apps/client/src/desktop/movie.rs)保留本次连续播放的起点，比较相邻的界面请求以识别跳转。[解码器](../../apps/client/src/desktop/movie/decoder.rs)只有在视频流仍打开时才提供下一帧号。该帧在本次连续播放内且距目标未超出追赶范围时，工作线程继续顺序解码。绘制仍使用最新请求，沿用原有的过期帧限制。
- 按 [D746](../decisions/701-800.md#d746)，桌面视频在线性播放时用最近解码帧记录进度，暂停可直接选取仍保留的精确帧。设定区间循环时，把位于区间内的预读图像放入原有的循环缓存。读取在完整帧间中断且已知下个帧号时，保留 FFmpeg 管道。实际跳转仍用 `Grid::read` 选择顺读或重开。
- 按 [D747](../decisions/701-800.md#d747)，[桌面视频会话](../../apps/client/src/desktop/movie.rs)在循环播放中记住刚展示的帧号。缓存未命中时，仍能从缓存取回这张图，和顺读的解码结果一起按原有的时限选帧。它不改变解码目标，也不占用额外的像素缓存。
- 按 [D748](../decisions/701-800.md#d748)，[桌面视频解码线程](../../apps/client/src/desktop/movie.rs)区分当前播放帧、两帧内的预读目标和本次实际要读的帧。循环预读先处理窗口内缺失的中间帧。按这次读取的位置判断是否取消，保留原来的倒退、长距离跳转和暂停规则。
- 按 [D750](../decisions/701-800.md#d750)，[桌面 FFmpeg 后端](../../apps/client/src/desktop/movie/ffmpeg.rs)将普通输出端的 `-thread_queue_size` 设为 1，不改输入缓冲。首帧或正常结束确认参数可用。首次交付前若解码失败就只重试一次默认队列，同一视频后续重开沿用选择。单帧片尾查找不需要该选项。
- 按 [D751](../decisions/701-800.md#d751)，[顺序视频解码器](../../apps/client/src/desktop/movie/decoder.rs)开流时一起记录循环最后一个可见帧号。用 `-frames:v` 限制经过 `fps` 和前端裁剪后的输出帧数。读到旧管道上限或当前循环末帧就释放管道。跨过旧上限的请求重新定位，真正提前遇到片尾时仍查找最后一张源图像。
- 按 [D757](../decisions/701-800.md#d757)，`mp4::video_delay` 与网页共享轨道和剪辑表解析。桌面端只读元数据，不分配逐帧索引。播放时按原始画面秒数判断首图是否到时，再取网格帧号。对有空剪辑的片段，FFmpeg 用 `-copyts` 和 `-seek_timestamp 1` 在绝对整秒定位，`fps` 过滤器从相同秒数取帧。
- 按 [D776](../decisions/701-800.md#d776)，[WebM 索引](../../crates/video/src/webm.rs)只读块头。桌面端通过 `webm::video_delay` 保留首图时间，也接受没有默认帧时长的文件。读完整段并确认后续没有相互冲突的时间戳后，才对延迟首图启用与 MP4 相同的绝对时钟路径。
- 按 [D762](../decisions/701-800.md#d762)，循环中收到当前缺帧的解码结果后，[视频会话](../../apps/client/src/desktop/movie.rs)按最新请求继续向前预读。
- 按 [D784](../decisions/701-800.md#d784) 和 [D786](../decisions/701-800.md#d786)，顺播和循环取最近两次有效步长中的较大值，限制在两至五格。距本圈最后一格不足五格时，预读步长至少为倍率向上取整。接收新图后本圈剩余画面仍完整时，可以额外准备下圈的第一处缺图。预读槽与循环开头的缓存分开，相对常规两格多出的三格若各留一张独立的 720p RGBA 图，合计约 10.55 MiB。

### urg-library

[`local`](../../crates/library/src/local.rs) 描述无主机路径的本地记录。谱包用主文件和随后按 UTF-8 字节顺序排列的配套文件标识。逐个计算原始内容的 SHA-256，按文件名和摘要组成紧凑 JSON 数组，附带可选的读取器难度参数，再计算整个数组的 SHA-256。选择窗口中文件顺序的变化不影响身份。保留原始文件长度，拒绝重复文件名、无效路径、摘要、难度和书签。每个包有一个上次选择的难度，书签按难度 ID 分开。

曲库的检索、筛选、排序和随机选曲（D128），对应 VISION 的[曲库与选曲](../../VISION.md#曲库与选曲)。曲库按谱包组织：`Card` 是一个谱包，记下宿主给的 ID、曲名、曲师、来源、格式、文件夹、标签、是否收藏、添加时间和包内各难度；`Level` 记下内容哈希、难度名、等级原文、定数、颜色、谱师、原生玩法、BPM 范围和长度。`Card::of` 从文档生成卡片，定数和颜色取谱面自己的 `constant` 和 `color`（D274）；谱面没写定数而等级是普通数字（如 `13.7`）时直接当作定数，`13+` 这类写法的定数由宿主补上。`Query` 组合文字搜索（每个词都要出现在曲名、曲师、来源、标签、难度名或谱师中，不分大小写，全角字母数字按半角算，片假名和半角片假名按平假名算（D361、D370）；按名称排序时也这样比较）、谱包条件（来源、格式、文件夹、全部标签、只看收藏、只看给定 ID 的谱包）和难度条件（原生玩法、定数范围、未达到的进度 `Goal`：未游玩、未通关、未 FC、未 AP），以及排序方式和方向；查询能整体存成 JSON，即筛选预设。`search(cards, history, query)` 返回找到的谱包和其中通过难度条件的难度，按难度排序时取通过条件的难度中排在最前的值，没有值的谱包（如从未游玩，或按曲名、曲师、谱师排序时没写曲名、曲师，或通过条件的难度都没写谱师，D338）不论升降序都排最后，同值按曲名再按曲库顺序，没有曲名的排在后面；按名字排序和同值比较曲名时忽略名字前后的空白（D353）。进度 `Progress` 从游玩历史现算：游玩次数和最近游玩时间计入所有记录，通关、FC、AP 和最佳成绩只看计入个人最佳的记录，只选一种玩法时只看这种玩法的记录。`pick(hits, seed)` 按种子随机选一张，相同种子在各平台结果相同。曲单由宿主存为谱包 ID 的有序列表（D134）：查询的 `cards` 只留下这些谱包，排序方式 `Listed` 按列表顺序排。`level_to_open(card, hit, last)` 在点开曲目卡时选难度：上次在这张卡选过的难度仍通过筛选时打开它，否则打开第一个，对应 VISION“应用记住上次选择”；`position(cards, hits, id)` 给出谱包在结果中的位置，返回曲库时用它滚动到原来选中的谱包或算出所在页。

按 [D631](../decisions/601-700.md#d631)，[`search_iter`](../../crates/library/src/lib.rs) 可按原次序借用卡片。`TextIndex` 从同一顺序的卡片生成匹配文本。先用空文本按其余条件查找，随后每次用 `filter` 从同一批候选中筛选，保持曲目和难度编号。文本和单次检索共用字段与字符转换，字段间用空格分开，词内不能跨字段匹配。索引按输入位置关联，条目更换或重排时由宿主重新创建。

按 [D669](../decisions/601-700.md#d669)，桌面在处理曲库操作和后台结果后，对照布局时持有的检索结果与当前共享切片。旧列表没有结果时也检测首个结果出现。文字改动还可能单独改变重置按钮和滚动位置。失效时撤下旧控件并取消未完成的触摸，继续处理检索和排序按键。

按 [D670](../decisions/601-700.md#d670)，桌面清除最近记录采用与备份恢复相同的两步操作。原按钮范围交给取消，确认位于左侧。进入和结束确认时撤下旧控件。清除前先撤销确认状态，读写失败后也需重新确认。

按 [D633](../decisions/601-700.md#d633)，建索引、检索和名称排序共用字符折叠函数。整个字符串都是 ASCII 时直接转成小写。混合文本逐字符处理，遇到 ASCII 字符时清除前一假名的组合状态，单独处理后面的浊点。

`browse` 模块对应[曲库视图与浏览方式](../../VISION.md#曲库视图与浏览方式)（D173）。`Settings` 保存视图（列表、网格、紧凑、表格，默认列表）、分页方式（连续滚动或分页，默认连续滚动）、每页数量（默认 50，可设 10～500）和表格列（默认曲名、曲师、难度、BPM、时长、最佳成绩），`check` 报告超出范围的每页数量、空的表格列和重复的列。`Metrics` 给出各视图的行高和网格的卡片宽度，宿主可以覆盖。`per_row` 算网格每行几张，其他视图每行一张；`window` 是虚拟列表，只返回可见范围前后各多 2 行（`OVERSCAN_ROWS`）的卡片，范围的起止都不超过结果数（D354）；`page_count` 和 `page_cards` 处理分页。离开曲库时宿主保存 `Place`（页码和滚动位置），返回时 `restore` 结合选中卡片在新结果中的位置（`position`）给出页码和滚动位置：选中的卡片仍可见时保持原位，不可见时滚动最少的距离让它露出来，分页模式下跳到它所在的页；找不到时保持原位并限制在新结果的范围内。

`select` 模块对应[曲目操作与返回](../../VISION.md#曲目操作与返回)中的多选（D175）。`Selection` 按卡片 ID 记下已选的卡片和范围选择的锚点，`click` 按文件管理器的惯例处理四种点击：普通点击只选这一张，切换（Ctrl 或 ⌘，或触屏选择模式下的轻点）加入或移除一张，范围（Shift）选中从锚点到这张的所有卡片并替换原有选择，追加范围（Shift 加 Ctrl 或 ⌘）把范围加进去；锚点是上次不按 Shift 点击的卡片。`retain` 在搜索或筛选变化后去掉不再显示的卡片，批量操作不会碰到玩家看不到的谱面；`in_order` 按显示顺序列出已选卡片。`favorite` 决定批量收藏按钮的效果：所选卡片都已收藏时取消收藏，否则收藏。导出、转换和删除等批量操作由宿主逐张调用对应功能，删除仍按 `urg-storage` 的 `removal` 确认。

`imports` 模块对应[重复导入与版本管理](../../VISION.md#重复导入与版本管理)（D181）。`conflict(is_same_file, found)` 把宿主的文件哈希比较和 `urg_urc::matching::compare` 的结果转成要询问的 `Conflict`：文件完全相同，或谱面、元数据和资源都相同为 `SameFile`；谱面相同而元数据或资源不同为 `SameCharts`；部分改动为 `PartlyChanged`；只有曲名相同为 `SameTitle`；无关的谱包不询问，直接独立导入。`Conflict::choices` 按推荐顺序给出 `Choice`（`Skip`、`Update`、`KeepBoth`）：相同文件推荐跳过，相同谱面和部分改动推荐更新（成绩跟随内容哈希，未改动的难度保留成绩），同名谱包推荐两份都保留。`Batch` 记下玩家选了“应用于所有同类冲突”的回答，`remembered` 有值时不再询问；`answer` 拒绝该冲突不提供的选项，读回的批次里记着不提供的选项时 `remembered` 不采用，照常询问（D356）。

`identity` 模块对应[谱面识别与成绩关联](../../VISION.md#谱面识别与成绩关联)（D202）。`Identity` 记下一个难度的谱包 ID、内容哈希、文件哈希和在线来源（服务器与远端谱面 ID）：`shares_history` 只比较内容哈希，`shares_online_scores` 只在同一服务器上的同一谱面时成立，`is_same_file` 比较文件哈希。`Links` 保存“目标谱由源谱生成”的关联（转换或编辑），按内容哈希记录，存为 JSON 数组；内容哈希相同的两张谱共享历史，不加关联。`sources`、`derived` 和 `related` 列出来源、派生谱面和经由关联可达的全部谱面，`retain` 去掉已不保留的谱面的关联。

`migration` 模块对应[从其他播放器迁移](../../VISION.md#从其他播放器迁移)（D204），放各来源共用的规则，各来源的数据格式另行读取（如 `urg_gameplay::migrate::majdataplay`）。`Source::targets` 按 VISION 的表格列出 MajdataPlay、AstroDX 和 Phira 各能迁移什么。`match_chart` 先按内容哈希、再按宿主导入时记下的来源谱面 ID 对应到曲库中的谱面，两者直接采用；曲名、曲师和难度名都相同只作为建议，由玩家确认，同一谱面在多个谱包中只建议一次（D355），找不到时跳过并列出。`merge_favorites` 只添加不删除收藏，`merge_setting` 只在 URG 的设置仍是默认值时采用来源的值，否则保留 URG 的设置并在报告中列出。`map_mod` 把来源的 Mod 名换成 URG 的 Mod，没有对应项的记为 `Mod::Unknown`，成绩照常导入但不计入个人最佳。

### urg-storage

本地数据存储（D135）。`backup` 模块对应 VISION 的[离线备份与恢复](../../VISION.md#离线备份与恢复)。宿主把数据文件列成 `Entry`：相对数据文件夹的路径、所属 `Category`（设置与设备配置、成绩与统计、曲库索引与曲单、谱面文件与素材、回放与录像、皮肤模板与插件、制谱工程，与 VISION 的七项对应）、内容哈希和大小。`plan_backup(id, now, files, categories, chain)` 在没有旧备份时规划完整备份，复制所选类别的全部文件；给出从完整备份开始的备份链时规划增量备份，只复制内容或类别变了的文件，并记下所选类别中已经不在的路径，没选的类别沿用链中的状态。增量备份不能加入完整备份没有的类别，要加就重新做完整备份。宿主复制文件后连同计划给出的 `Manifest` 一起保存。`restore(chain, categories, local)` 读出备份链最后的状态，列出所选类别中每个文件该从哪个备份取，本机已有相同哈希和字节数的文件跳过，所以可以只迁移成绩和曲单而保留新设备的校准。`is_due(last, every, now)` 判断定时自动备份是否到期，时钟被调回到上次备份之前也算到期。每个备份 ID 在链中唯一且非空，路径按 `urg-archive` 的规则核对相对路径、大小写和文件与目录的冲突。断链、清单大小合计溢出、重复 ID、跨所选类别覆盖、移除不存在的文件或同一步既添加又移除同一文件均返回 `BackupError`。

`cache` 模块对应[资源加载与内存管理](../../VISION.md#资源加载与内存管理)和[预编译与缓存](../../VISION.md#预编译与缓存)（D144）。宿主把内存或磁盘缓存中的项目列成 `Entry`：类别、大小、上次使用时间、是否正在使用、是否手动预加载、是否为可重新生成的派生数据，以及它由什么生成（如 `chart:<id>` 对应内容哈希、`algorithm:timing` 对应算法版本）。`release(entries, now, limits)` 先释放超过闲置时长（默认 5 分钟）的项目，再在超过容量上限时从最久未用的开始释放，预加载的项目最后才释放，正在使用的不释放；`stale(entries, current)` 只挑出生成依据变了或已不存在的派生项目；`usage` 按类别统计项目数、总大小和可清理的大小；`clear(entries, categories)` 只清除不在使用中的派生数据，原始谱面、素材和编辑内容不受影响。

`dirs` 模块对应[自定义目录与便携模式](../../VISION.md#自定义目录与便携模式)（D151）。`layout(defaults, settings, program)` 根据宿主给出的平台默认目录、玩家设置和程序所在目录得出数据、缓存、录像和备份四个目录：便携模式下默认放在程序目录的 `data`、`cache`、`recordings`、`backups` 下，相对路径也按程序目录解析，选在程序目录之外的种类列在 `outside_program`；非便携模式只接受完整路径。两类数据不能共用目录，其他目录不能放在缓存目录里（清理缓存会一并删除）；比较路径时忽略多余的分隔符和 `.`，`is_case_insensitive` 为真时不分大小写。没有程序目录的平台不能开启便携模式。`moves(old, new)` 列出目录变化后要移动的数据、录像和备份，缓存不移动。宿主负责实际移动文件和检查目录能否写入。

`launch` 模块对应[错误恢复与崩溃报告](../../VISION.md#错误恢复与崩溃报告)中的异常退出提示和[安全模式](../../VISION.md#安全模式)（D139）。宿主可先用 `check(version)` 只读检查上一次运行，用户取消后原记录保持不变。宿主在磁盘上保存 `Launches`，每次改动后写回：启动时调用 `start(now, version, safe_mode)`，启动过程中用 `reach(stage)` 记下到达的阶段，可以使用时调用 `ready()`，玩家退出时调用 `exit()`。没走到 `exit` 的运行算异常退出，没走到 `ready` 的算启动失败。`start` 返回的 `StartCheck` 说明上次是否异常退出、是否启动失败、停在哪个阶段、连续失败了几次、是否换了版本，启动失败时建议进入安全模式。安全模式下的 `SafeMode` 按顺序记下玩家重新启用的插件、皮肤和图形选项（`Item`），`filter` 从设置中启用的项目里挑出本次运行允许的部分，不改设置本身；安全模式下启动失败时，最后重新启用的一项就是 `suspect`。记录最多保留 20 次运行。
- `removal::plan` 对应[移出曲库与删除文件](../../VISION.md#移出曲库与删除文件)（D167）。移出曲库只删除索引条目、保留文件；引用模式的条目还会标记为扫描时跳过，避免下次刷新又把它加回来。删除托管模式的谱面只删除 URG 管理的副本，保留导入时的原文件，需要确认一次；删除引用模式的谱面会删除玩家自己文件夹里的原文件，先确认删除、再确认这些文件不在 URG 管理的目录里。两种操作都不碰游玩历史和回放，应用内没有回收站，宿主可以改用系统的回收站。
- `sync` 对应[云同步与备份](../../VISION.md#云同步与备份)（D195）。`Target` 为官方服务、自托管或其他同步服务器、WebDAV 或 S3 兼容存储，`check` 要求同步服务器是 `urg_protocol::host::is_host` 认可的主机名（不分大小写），WebDAV 和 S3 地址以 `https://` 开头（否则为 `NotHttps`）、紧接着是同样认可的主机名并且不含空白（否则为 `BadAddress`，D348），S3 填写存储桶。`Category` 是 VISION 列出的十类数据；`Settings::new` 默认同步设置、输入配置、成绩、曲库、练习记录和自定义配置，谱面文件、回放与录像、资源和制谱工程留在本机。`Settings::when(network, asked)` 决定现在同步、等待联网、等待 Wi-Fi 还是不动：手动模式只在玩家按下同步时进行，“仅 Wi-Fi”下玩家主动同步仍可使用移动数据。`is_device_setting` 把音频延迟、校准、屏幕参数和硬件等设置留给各设备。`reconcile(category, base, local, remote)` 按双方上次一致时的内容哈希逐项比较：只有一边改动时复制过去，删除对改动时保留改动，两边改得不同时成绩、回放与录像这类只会增加记录的类别合并，其他类别交给玩家选择。向谱面服务器提交成绩由 `urg-network` 另行决定。

### urg-logging

运行日志（D140），对应 VISION 的[日志与诊断报告](../../VISION.md#日志与诊断报告)和[数据保留策略](../../VISION.md#数据保留策略)。宿主负责写文件，这个库决定写什么、显示什么、留多久。

- `Level` 是 `Error`、`Warn`、`Info`、`Debug`、`Trace` 五级，每级包含更严重的级别；`default_level` 给出正式版 `Info`、开发版 `Debug`。
- `Filter` 供日志查看器按最详细级别、模块（含子模块，`library` 也显示 `library::scan`）、时间段和文字（模块或消息，不分大小写）筛选 `Entry`。
- `Redactor` 在写入、显示或导出前隐藏敏感数据：`/home/`、`/Users/`、`/var/mobile/` 和 Windows `X:\Users\` 后面的用户名换成 `<user>`（`Public`、`Default` 等公用目录不换；路径中间的用户名可含空格，也识别 Windows 的混用分隔符和 JSON 双反斜杠），电子邮件地址（包括常见非 ASCII 字母）换成 `<email>`，`password`、`token`、`secret`、`api_key`、`authorization`、`session` 等键（含 `access_token`、`api-key`、`refreshToken` 等）后的值、`Cookie` 与 `Set-Cookie` 请求或响应头的整行内容及 `Bearer` 后的令牌换成 `<redacted>`。处理引号内的值时包含空格、分隔符和转义引号，先识别键值再隐藏自定义的账号名。宿主用 `hide(text, label)` 加入账号名等字符串，显示为 `<label>`，少于三个字符的不处理。文字中已有的 `<user>` 等标签不会被再次替换，所以结果再处理一次不变，由属性测试和 `logs` 模糊测试目标检查。
- `report::Report` 是崩溃报告和诊断报告（D142）：运行环境键值、崩溃堆栈、玩家写的描述和复现步骤、`attach_log` 按筛选条件附上的最近 500 条日志，以及上传状态（未上传、已上传及服务器编号、上传失败及原因）。`redacted` 用 `Redactor` 处理每段文字，`without` 删去玩家在预览中去掉的部分（某个环境项、堆栈、描述、步骤、某条或全部日志），`to_text` 给出导出用的纯文本。这个库不上传，只记录宿主在玩家选择上传后的结果。
- `statistics` 对应[使用情况统计](../../VISION.md#使用情况统计)（D145）。`Consent` 记录玩家的选择：未询问、同意、拒绝或关闭了提示，只有未询问时才弹提示，关闭提示不算同意；`may_send` 只在同意且不在纯离线模式时为真。`Sample` 只含操作系统、应用版本、硬件类别和按键计数，`check` 只接受 `playfield.`、`feature.`、`format.`、`performance.`、`compatibility.` 开头加不超过 48 个字符的小写名称的键，曲名、路径和账号这类文字因此进不了统计。
- `feedback::Draft` 是[内置反馈中心](../../VISION.md#内置反馈中心)的反馈草稿（D149），宿主保存在本地，离线时也能先写好：类别（Bug、功能建议、兼容性、翻译纠错、其他）、标题、正文、可见性（默认私有）、接收方（URG 官方或自托管服务器地址）、应用填写且玩家可改可删的运行环境，以及附件。`fill_environment` 只补上玩家还没有的键。日志、报告、截图和录像可能含个人信息，`Attachment::new` 把它们设为私有，`set_attachment_visibility` 要宿主传入玩家对这个附件的确认才能改为公开；输入回放和谱面文件跟随反馈。`check` 检查标题（非空、最多 120 个字符）、正文（最多 20000 个字符）和附件（最多 10 个、合计 200 MB）；`public_view` 给出其他玩家可以看到、维护者可以同步到 GitHub 公开议题的内容，私有反馈为 `None`，私有附件去掉。`Status` 记录服务器返回的处理状态，已解决和已关闭的可以重新开启。这里不负责发送和搜索相似问题。
- `retention::plan(files, now, retention)` 列出要删除的文件：运行日志超过 14 天、崩溃报告超过 90 天的删除，日志总量超过 100 MB 时从最旧的删起，正在写的最新日志不因大小删除；基准测试报告只由用户清理。日期晚于现在（时钟被调回）的文件算新文件。

### urg-platform

平台适配接口（D141），对应 VISION 的[兼容模式与功能回退](../../VISION.md#兼容模式与功能回退)。宿主在启动时探测设备能力，这个库决定用什么，各平台的实际渲染、音频和视频实现以后放在这里或各平台宿主中。

- `fallback::plan(device, choices)` 根据 `Capabilities`（成功初始化的渲染后端、GPU 支持的图形特性、视频硬件和软件解码、显示器支持的刷新率、可用的音频后端）和玩家的 `Choices` 给出 `Plan`：所选渲染后端不可用时改用设备最好的一个（网页端 WebGPU 不可用即改用 WebGL 2）；兼容模式关闭标为要求较高的图形特性，设备不支持的特性也关闭；所选刷新率不可用时改用不高于它的最高刷新率，没有则用最低的，相差 0.5 Hz 以内视为相同；所选音频后端不可用时改用系统默认后端；背景视频依次尝试硬件解码、软件解码、静态背景，都不行就跳过。
- 每项回退记为一条 `Measure`（方面、想要的、实际使用的、原因是设备不支持还是兼容模式），供设备兼容性报告和“当前生效的兼容措施”界面列出。
- `background::respond(scene, away, settings)` 决定玩家离开时怎么做（D143），对应[后台运行与中断恢复](../../VISION.md#后台运行与中断恢复)：失焦、最小化、切到后台和锁屏可分别设为不算离开；离开后主界面只降帧，预览默认暂停（可设为继续播放），游玩、练习和制谱暂停，练习保留区间，制谱保存工程；只是失焦时照常渲染，其余情况按后台帧率（默认 10 帧，`None` 或 0 为停止渲染）；回来时主界面和预览自动恢复，其余由玩家继续，游玩走恢复倒计时。`background::interrupt` 处理来电和音频设备断开，不看设置，凡在播放的都暂停并在继续前重新同步。
- `graphics` 对应[画质与帧率设置](../../VISION.md#画质与帧率设置)和[垂直同步模式](../../VISION.md#垂直同步模式)（D147）。`Quality::preset` 给出低、中、高、极高四档的渲染缩放、抗锯齿、纹理过滤、粒子、特效、视频和界面效果，`preset_name` 判断设置属于哪一档，都不符合时为自定义；`clamped` 把渲染缩放限制在 0.25–2，多重采样取 2、4 或 8。`FrameCaps` 有全局上限和主界面、曲库、预览、游玩、制谱各自的上限，没有单独设置的场景用全局值，“不限”表示 URG 不限帧。`present_mode` 把开启、关闭、自适应和快速映射到 wgpu 的 `Fifo`、`Immediate`、`FifoRelaxed` 和 `Mailbox`，设备不支持时自适应和快速改用 `Fifo` 以免撕裂，关闭先试 `Mailbox` 以保持低延迟。画质只由玩家手动选择，运行中不自动调整。
- `network::decide(purpose, settings)` 对应[联网控制](../../VISION.md#联网控制)（D146）：统计上报、检查更新、后台下载、定时云同步和游玩后的成绩上传是 URG 自己发起的请求，纯离线模式下一律不发，关闭非必要联网功能时也不发；玩家刚刚要求的下载、浏览在线曲库、登录、提交反馈或报告，以及网页端打开功能所需的模块，关闭非必要联网功能时照常进行，纯离线模式下返回 `AskToGoOnline`，由宿主先问玩家是否为此联网。统计是否同意、云同步和成绩上传是否开启仍由各自的设置决定。
- 只处理无法使用的功能，不因帧率下降自动降低画质。没有任何渲染后端时 `renderer` 为空，宿主按启动失败处理，交给[安全模式](../../VISION.md#安全模式)的记录（`urg_storage::launch`）。
- `accessibility` 对应 VISION 的[无障碍与辅助设置](../../VISION.md#无障碍与辅助设置)（D161）。`Comfort` 是“减少视觉刺激”开关：开启时限制全部 `Effect`（强闪光、快速颜色变化、镜头与屏幕震动、粒子特效、界面动画），玩家可以逐项重新允许，`set` 只在与开关不同时记为例外；切换开关会清除逐项选择，让开关真正统一生效。`Display` 是字体缩放（0.8～2 倍）、高对比度、音符描边、背景亮度（默认 0.6）、用形状区分音符、节拍和声音的视觉提示；`Haptics` 是振动强度、时长（5～100 毫秒，默认 20）和触发条件（击中、Miss、节拍、界面操作，默认只有界面操作）。`Operation` 是操作辅助（D164）：单手操作把常用控件集中到一侧拇指可及的范围，`hand` 选择左手或右手布局（默认右手），`hold_to_repeat` 让按住调整数值的控件代替连续点击（默认关闭），按住 500 毫秒后开始、每 100 毫秒重复一次，`repeats` 算出按住一段时间后重复了几次。`Settings::check` 找出超出范围的值。
- `locale` 对应[多语言与本地化](../../VISION.md#多语言与本地化)（D162）。`choose` 先用玩家选择的语言，否则按系统偏好语言的顺序，在已有译本中找最接近的一种：同一语言里优先文字与地区都相同的，其次文字相同的，同样接近时取 `available` 中靠前的一种（D350）；都不匹配时用英文。未写文字的中文标签按地区判断，台湾、香港、澳门为繁体，其他为简体。`fallbacks` 给出缺少翻译时的回退顺序：先是同一语言的其他译本（如繁体缺失时用简体），然后是英文，最后是简体中文。`KEPT_TERMS` 列出各语言默认保留原文的音游术语，如 `Tap`、`Slide`、`Perfect`。
- `updates` 对应[发布渠道](../../VISION.md#发布渠道)和[预发布版本号](../../VISION.md#预发布版本号)（D198）。`Stage::of` 按预发布标签区分 Alpha、Beta、RC、Nightly（带 `YYYYMMDD` 日期）、正式版和不认识的标签；`Channel` 为 Stable（默认，只有正式版）、Preview（另加 Alpha、Beta 和 RC）和 Nightly（全部），`Channel::of` 给出运行中版本所属的渠道。`check(current, channel, releases, skipped)` 按语义化版本取渠道中最新且未撤回的版本，结果为 `Update`、`UpToDate`、`Skipped`（只有被跳过的版本或更旧的）、`Ahead`（运行中的版本比渠道里的都新）或 `NoRelease`。`rollbacks` 列出渠道中比运行版本更旧的版本，新的在前，`is_breaking` 标出不在同一兼容范围的版本：主版本不同，`0.x` 时次版本不同，`0.0.x` 时修订号不同（与 Cargo 相同），或从预发布版回到同一版本的更早预发布版。
- `start` 对应[启动与空曲库](../../VISION.md#启动与空曲库)（D168）。`StartPage` 是玩家选择的启动页面：本地曲库（默认）、在线曲库、最近播放、制谱工作台或上次退出时的页面。`start` 在首次启动且曲库为空时给出欢迎页的四个入口（打开文件、导入谱面、浏览在线曲库、新建工程），纯离线模式下去掉在线曲库；其他情况打开设置的页面，没有记录上次页面时打开本地曲库，纯离线模式下用本地曲库代替在线曲库。

### urg-resources

资源与皮肤（D150），对应 VISION 的[皮肤与资源包](../../VISION.md#皮肤与资源包)和[资源优先级](../../VISION.md#资源优先级)。宿主负责读取和绘制文件，这个库决定每个组件用哪里的资源。

- `skin::Component` 是皮肤可以替换的十个组件：音符、特殊音符（如 Break、EX）、轨迹、判定区域、判定文字、特效、打击音、HUD、字体和应用主题。
- `Preset` 按组件记录取自哪个资源包，`Preset::whole` 把一个资源包提供的组件全部选上；`Pack` 只记录资源包提供哪些组件。
- `Assignments::preset_for(chart, playfield)` 按单张谱面、玩法、全局的顺序找出生效的预设。
- `Priority` 是整体偏好（`chart` 或 `player`，默认谱面优先）加上按组件的例外；`strategy()` 给出设置界面显示的谱面优先、玩家优先或自定义。
- `resolve(chart, preset, packs, priority)` 为每个组件给出 `Choice`：谱面资源、预设中的资源包或内置默认。预设指向未安装或不提供该组件的资源包时视为没有；应用主题不取自谱面；两边都没有时用内置默认，谱面照常打开。
- `colors` 对应 VISION [无障碍与辅助设置](../../VISION.md#无障碍与辅助设置)中的色觉辅助（D160）。`Palette` 为每种音符指定 `#RRGGBB` 颜色。`check(palette, background)` 检查每种颜色与背景的 WCAG 对比度（低于 3:1 为 `low_contrast`），并按正常色觉和红色盲、绿色盲、蓝色盲三种全色盲模拟（Machado、Oliveira 与 Fernandes 2009 年的矩阵，在线性 RGB 中计算），用 CIELAB 中的 CIE76 色差比较每两种音符，低于 20 为 `too_similar`，每对只报告第一种分不清的色觉。`Palette::ring` 和 `Palette::falling` 是取自 Okabe–Ito 配色的色盲友好方案，在黑色背景上通过检查。
- `theme` 对应[应用主题与游玩皮肤](../../VISION.md#应用主题与游玩皮肤)中的应用主题（D182），与皮肤分开保存。`Theme` 记下明暗（浅色、深色或跟随系统，默认跟随系统）、主题色（固定颜色或取自当前曲绘，默认取自曲绘）、背景（默认、当前曲绘、自选图片或视频）、面板不透明度（0.3～1，默认 0.85）、背景模糊（0～64 像素，默认 16）、动画速度（0.5～2 倍）和界面缩放（0.75～1.5，文字另有无障碍设置中的缩放），`check` 报告超出范围的值和空路径。`shade` 在系统明暗未知时用深色。`artwork_color` 从曲绘 RGBA 像素取色：跳过半透明、灰和暗的像素，其余按色相分进 12 个 30° 的扇区，按饱和度乘亮度加权，取最重扇区的加权平均色，避免整图平均得到灰褐色；没有这样的像素时用 `DEFAULT_ACCENT`。`readable` 把主题色向白或黑中与面板底色对比度更高的一方逐步混合，直到对比度达到 3:1（D344）；两者之一总能达到约 4.6:1，所以结果一定可读。此前按底色亮度是否低于 0.5 选白或黑，而两者对比度相等的亮度约为 0.18，亮度 0.18～0.5 的灰色底上会混向白色而始终达不到 3:1。
- `phira` 读取 Phira 资源包（D192），是[跨格式皮肤转换](../../VISION.md#跨格式皮肤转换)的第一步。`Info::parse` 按 Phira 文档读取 `info.yml`：`hitFx`（打击特效的列数和行数）、`holdAtlas` 和 `holdAtlasMH`（Hold 图片尾部和头部的高度）必需，其余键缺少时取文档的默认值，不认识的键忽略；颜色 `Tint` 按 `0xAARRGGBB` 读写。`hold_parts` 把 Hold 图片按尾部在上、头部在下切成三段，`hit_fx_frame` 给出打击后某一时刻要画的帧（先行后列，在 `hitFxDuration` 内均匀推进，除不尽的像素不画）。`missing` 列出缺少的音符图片和 `hit_fx.png`；`provides` 按资源包里的文件给出 `Pack`：音符图片对应音符，`hit_fx.png` 对应特效，音效对应打击音，`info.yml` 设置了判定线颜色时还对应判定区域。结算音乐 `ending.ogg` 不属于游玩皮肤，由宿主处理。
- `conversion` 是[跨格式皮肤转换](../../VISION.md#跨格式皮肤转换)的组件匹配与素材布局（D199）。`Part` 比预设的 `Component` 更细，区分 Tap、Hold、Slide、Slide 轨迹、Touch、Drag、Flick、Break、同时音符外观、圆环、判定线、判定文字、打击特效和三种打击音，`component()` 给出所属组件。`Playfield::needs` 列出圆环式和下落式各需要哪些部分。`convert(source, target, choices)` 让每个需要的部分默认取原皮肤的同一部分，没有时用默认皮肤补齐；`choices` 可改为取原皮肤的另一部分、用默认皮肤或留空。为不需要的部分做的选择、取原皮肤没有的部分、用声音代替图片或反过来，都记入 `problems` 并改回自动匹配。`Report` 列出已转换、补齐（含补齐方式）和用不上的部分。`Sheet::pack` 按最大宽度把序列帧排成尽量方正的 Sprite Sheet，`Sheet::cut` 按网格切分图片，`cell` 给出第几帧的位置。`phira::parts` 按 Phira 资源包的文件给出它有哪些部分。
- `urs` 是 `.urs` 资源包（D208），对应[皮肤与资源包](../../VISION.md#皮肤与资源包)和[原生文件格式与封装](../../VISION.md#原生文件格式与封装)。ZIP 或同结构文件夹中的 `pack.json`（`DESCRIPTION_FILE`，格式版本 1，至多 1 MiB）是 `Description`：ID、名称、作者、版本、授权、来源（`based_on`）、按 `conversion::Part` 记录的 `Look`（图片或音效、帧数、缩放、锚点、着色、不透明度）、按 `Widget`（分数、连击、准确率、进度、曲名、难度、暂停）记录的 `Placement`（九个基准点之一、以屏幕短边为单位的偏移、缩放、是否显示），以及可选的 `Theme`。`pack()` 由内容推出提供的组件，`copy_as` 生成新 ID 的副本，保留作者与授权并在 `based_on` 中记下来源。`read_archive` 按 `Limits` 只读说明和文件列表，跳过指向包外的路径；`Contents::check` 列出格式版本、名称、缺失文件、图片与音效用错部件、外观数值、组件位置、主题设置和被跳过的文件。`write_archive` 先写 `pack.json` 再写文件，拒绝空路径、包外路径和重名的 `pack.json`。规范草案见 [URS 1](../specifications/urs/README.md)，`schema` 功能生成 [JSON Schema](../../schemas/urs/pack-1.schema.json)（D213）。
- `skin_edit` 是[内置皮肤编辑器](../../VISION.md#内置皮肤编辑器)的编辑操作（D209）。`Edit` 替换或移除一个部件的 `Look`、一个组件的 `Placement`、主题，或修改名称、作者、版本和授权（ID 与来源不变）；`apply_to` 返回撤销它的编辑。`Session` 保存反向编辑，`apply` 清空重做、不记录没有改变任何东西的编辑，最多保留 `MAX_UNDO`（500）步。`drop_at` 把拖放到某点的组件换成以最近基准点为准的 `Placement`，偏移限制在屏幕内并取到短边的千分之一，保留缩放与显示状态。图片和音效文件由宿主保存，编辑只记录包内路径。
- 写出其他格式的皮肤尚未实现，谱面里哪些资源对应哪个组件也还没有约定，由宿主传入。


### urg-plugin

插件系统（D155），对应 VISION 的[插件与脚本系统](../../VISION.md#插件与脚本系统)和[扩展权限](../../VISION.md#扩展权限)。插件运行时和隔离机制仍待讨论，这个库只读取插件包，决定启用的插件哪些能加载、按什么顺序加载。

- `Permission` 对应 VISION 扩展权限表的九项。谱面修改、文件访问、网络访问和外设访问会影响游戏以外的内容，需要玩家单独授予（`needs_grant`）；其余随启用插件一起生效。
- `Manifest` 是插件包声明的 ID、名称、语义化版本、适用的插件 API 版本范围（`api`，D156）、权限和依赖（ID 到版本范围）。插件 API 按 VISION 的版本管理独立于 URG 版本，当前为 `API_VERSION` 0.1.0。`Installed` 加上是否启用、是否锁定版本和已授予的权限。
- `load_order(installed, app)` 返回 `LoadOrder`：可加载的插件按依赖先后排列，同层按 ID 排序；其余启用的插件各附一条 `Issue`。重复的 ID 全部不加载（`duplicate`）；插件 API 版本不符（`api`）、缺少授权（`ungranted`）、依赖未安装（`missing`）、依赖版本不符（`conflict`）、依赖被禁用或自身无法加载（`unavailable`），以及循环依赖（`cycle`，列出环上的全部插件）都不加载，依赖它们的插件随之不加载。`check` 只返回问题列表。禁用的插件不出现在两者中。
- `versions` 对应 VISION 插件管理的版本管理（D156）。插件源列出 `Release`（版本、适用的插件 API 范围、是否已撤回）。`update(id, installed, releases, api)` 选出适用于当前插件 API 的最新未撤回版本，已安装正式版的插件不提供预发布版（D346）：返回 `Available`，附 `is_breaking`（主版本变化，1.0 之前次版本变化，0.1 之前任何版本号变化，或版本号变小；只比较数字，不看预发布标签，D345）和 `breaks`（依赖要求不再满足的已安装插件）；锁定版本时返回 `Locked`；只有更新的插件 API 才能用的新版本时返回 `NeedsNewerApi`；否则 `UpToDate`。`History` 为每个插件保留最近 2 个离开的旧版本（`KEPT_VERSIONS`），超出的返回给宿主删除；`rollback_targets` 列出比当前旧的保留版本，`roll_back` 换回旧版本并锁定，避免下次检查又更新回去。
- `package` 读取 `.urp` 插件包（ZIP）和结构相同的未打包插件文件夹（D207），不解包也不运行任何内容。`plugin.json`（`MANIFEST_FILE`，至多 1 MiB）是 `Description`：展开的 `Manifest` 加上 `entries`，每个 `Entry` 为 Lua 脚本、WebAssembly 模块或原生库，带包内路径和适用平台（`os-arch`，如 `windows-x86_64`，网页为 `web`，留空表示全部平台）。`read_archive` 和 `read_folder` 按 `Limits`（含显式目录和跳过项的条目数、解包后总大小）读出 `Contents`：说明、全部文件和被跳过的文件（路径指向包外，或文件夹中的链接，不跟随）。`Contents::check` 列出没有入口、入口文件缺失、扩展名与种类不符（原生库按平台为 `.dll`、`.dylib` 或 `.so`）、原生库未写平台或写了网页，以及被跳过的文件；`entries_for(platform, allows_native)` 按顺序给出该平台要加载的入口，原生库只在宿主允许且不是网页时加载。`platform()` 给出当前平台名。规范草案见 [URP](../specifications/urp/README.md)，`schema` 功能生成 [JSON Schema](../../schemas/urp/plugin.schema.json)（D213）。
- 插件源的协议、运行时和权限隔离尚未实现。

### urg-protocol

网络协议与共享数据类型（D157）。模块 `preview` 对应 VISION 的[外部制谱器联动](../../VISION.md#外部制谱器联动)，规定 WebSocket API 上的消息，传输由宿主实现，只监听本机（默认端口 `DEFAULT_PORT` 47620）。

- 制谱器先发 `Hello`：支持的协议版本、名称、想用的 `Feature`（推送、控制、状态、判定、分析、截图）和申请的 `Scope`（读取、控制、编辑）。`negotiate` 取双方都支持的最新版本（`VERSIONS`，现为 1）和功能交集，没有共同版本时返回 `Refusal`。协议版本按 VISION 的版本管理独立于 URG。
- 玩家决定授予哪些 scope，URG 用 `Granted` 事件告知，可以随时再发。`authorize(request, welcome, granted)` 先查功能是否协商过，再查 scope 是否授予，不通过时返回 `Denied`。打开文件、重新加载和推送谱面需要编辑权限，播放控制和切换玩法、皮肤预设需要控制权限，其余只需读取。
- 每条消息是带 `type` 字段的 JSON，`Envelope` 加上可选的 `id`，把 `Done` 和 `Failed` 等回复对应到请求；状态变化和判定等主动推送的事件不带 `id`。推送的谱面为 URC JSON，分析结果与 `urg analyze` 的 JSON 相同，截图为 base64 PNG。
- WebSocket 服务、配对方式和 HTTP API 尚未实现。

模块 `share` 对应 VISION 的[分享链接与谱面可见性](../../VISION.md#分享链接与谱面可见性)（D191）。`Link` 列出歌曲、谱面、游玩（可带玩法和规则名）、练习（起止秒数和可选倍率）、回放、成绩、曲单和资源八种链接；`web_address` 写成 `https://<服务器>/s/<类型>/<ID>?…`，`app_address` 写成同一路径的 `urg://` 地址，由系统交给客户端；`parse` 读回任一种，返回服务器、链接和是否为客户端地址。ID 和设置按 RFC 3986 百分号编码，读取时忽略不认识的设置和 `#` 之后的部分，便于新版本加设置。服务器只能是 `host` 模块认可的主机名加可选端口，写出和读回时都转成小写（D347）。链接只说明打开什么，能否查看由服务器按可见性决定。房间和协作链接暂缓，尚未加入。

模块 `host` 是全项目唯一的服务器主机名格式（D347），分享链接、账号目录和同步目标都用它检查：`is_host` 接受小写字母、数字和 `-` 组成的标签以 `.` 相连（标签非空、不以 `-` 开头或结尾、最长 63 个字符，全名最长 253 个字符），或方括号中标准库能读取的小写 IPv6 地址，后面可带 1～65535 的端口；`normalize_host` 去空白并转小写。

模块 `visibility` 对应同一节的谱面可见性（D194）。`Access` 记下谱师、`Visibility`（`public`、`unlisted`、`users`、`private`）和获授权的用户；`can_open(viewer, via_link)` 按 VISION 的表格判断：谱师总能打开，公开谁都能打开，仅凭链接需要从分享链接进入（游客也可以），指定用户只对获授权的已登录用户打开，私有只有谱师。`is_listed` 只对公开谱面为真。`Review` 是服务器的审核规则：`OnPublic`（默认，与官方服相同，只在改为公开时审核）、`OnOpen`（让其他人能打开之前审核）和 `Never`；`needs_review(from, to, passed)` 对收窄和已通过审核的谱面不要求审核。

`catalog` 对应[在线谱面库](../../VISION.md#在线谱面库)的搜索与筛选（D200）。`Query` 包含搜索文字（最多 200 个字符）、谱面 ID、标签、原始格式、玩法、等级、定数、BPM、时长、音符类型、演出复杂度（0–5）、排序（最新、热门、推荐、评分或带种子的随机）和分页（每页最多 100 条，默认 20）。`to_query_string` 与 `parse` 在搜索和网址查询串之间转换：列表重复参数名，范围写作 `min..max`，留空表示不设限，默认值省略，不认识的参数忽略；属性测试确认任何能发送的搜索写成查询串再读回不变。`check` 检查文字长度、范围、分页和列表数量。`Capabilities` 列出服务器支持的筛选和排序，`unsupported` 给出搜索中这台服务器不支持的筛选，供界面置灰。

`disputes` 模块对应[授权检查与争议处理](../../VISION.md#授权检查与争议处理)（D203）。`handling(Action)` 按 VISION 的表格给出每种操作遇到授权提示时的做法：本地操作和私有同步照常进行，导出逐项提示后允许继续，仅凭链接分享由发布者确认，提交官方公开曲库时把提示交给审核人员，自托管服务器按服主的规则。`Declaration` 是提交上架时的创作者声明和可选的另行许可说明。`Case` 记录对已上架谱面的举报：待审核、审核中、等待补充材料、已处理（可申诉一次）和最终结果；核查期间谱面照常上架，下架决定在申诉期间继续有效，不合当前阶段的步骤返回 `DisputeError`。

### urg-network

网络客户端（D193），对应 VISION 的[账号与多服务器管理](../../VISION.md#账号与多服务器管理)和[多服务器曲库与成绩上传](../../VISION.md#多服务器曲库与成绩上传)。

- `accounts::Directory` 是一个本地档案的服务器列表：`Server` 记下小写的主机名（可带端口，用 `urg-protocol` 的 `is_host` 检查格式、`normalize_host` 去空白并转小写，`accounts` 重新导出这两个函数）、显示名称、是否允许游客、保存的 `Account`（名称和是否自动登录）和当前账号；`default_server` 是默认服务器，`sync_targets` 是额外接收成绩的服务器。各服务器的账号互不关联。
- `add_server`、`remove_server`、`add_account`、`remove_account` 和 `switch_account` 修改列表并保持一致：第一个保存的账号成为当前账号，删除当前账号后没有当前账号，删除服务器时同时从默认服务器和同步目标中去掉。`check` 列出手动编辑后可能出现的问题。
- `sessions` 给出启动时每个服务器做什么：当前账号开启自动登录时用它，否则用第一个开启自动登录的账号，都没有时允许游客的服务器以游客打开，其他保持未登录。
- `upload_targets(source)` 给出一局成绩上传到哪里：先是谱面来源服务器，再是每个额外目标，各用那里的当前账号，没有当前账号时为 `None`，由宿主提示先登录。没有来源服务器的本地谱面不上传，默认服务器不会因此收到成绩。
- 传输、登录流程和服务器 API 尚未实现。

### urg-ui

界面文字（D211），对应 VISION [文字排版与字体渲染](../../VISION.md#文字排版与字体渲染)中富文本的局部样式和卡拉 OK 式歌词。排版、字形和绘制仍按 VISION 交给 cosmic-text 和 glyphon，这个包只决定画什么。

- `markup::parse` 读取 `[b]`、`[i]`、`[u]`、`[color=#RRGGBB]`、`[size=倍数]` 和 `[icon=名称]` 标记，给出带 `Style`（粗体、斜体、下划线、颜色、字号倍数）的 `Piece::Text` 和 `Piece::Icon`。`\[` 和 `\\` 写出方括号和反斜杠。嵌套最多 16 层，字号倍数相乘并限制在 0.25 到 4。未知或取值不对的标记、不配对的结束标记和多余的 `[` 原样当作文字，同时以 `Diagnostic` 记下字节位置和原因，文末仍未结束的标记也会列出。`plain` 去掉标记只留文字，`escape` 给 `[` 和 `\\` 加上反斜杠，把玩家名或曲名放进标记时原样显示。
- `lyrics::parse_lrc` 读取 LRC：行首一个或多个 `[分:秒.百分秒]`，行内 `<分:秒.百分秒>` 逐字时间，以及 `ti`、`ar`、`al`、`by`、`offset` 标签。一行有几个时间时在每个时间各出现一次，`offset` 按 LRC 播放器的惯例把所有时间提前；逐字时间倒退的行、读不懂的时间和不带时间的行跳过并按行号列为 `Problem`，最多读 10000 行。尖括号里不是以数字开头、带冒号的时间的内容（如 `<3`、`<Intro>`）按歌词文字保留，每个 `>` 与它前面最近的 `<` 配对（D382）。行尾单独的 `<时间>` 是这一行的结束时间，早于最后一个字的结束时间也算逐字时间倒退（D349）。与前一行同时开始的行（例如写在每行下面的翻译）与前一行一同显示：`Lyrics::at` 唱文件中靠前的那一行，`Now::shown` 给出从它起一同显示的行数，只有它点亮（D360）。
- `Lyrics::at(秒)` 给出正在唱的行和已点亮的字符数（含正在唱的字的小数部分）。每个字唱到下一个字开始，最后一个字唱到行的结束时间、下一行开始，或者没有下一行时再唱 5 秒。写了结束时间的行在结束后到下一行之前不显示。
- `fonts` 对应[文字排版与字体渲染](../../VISION.md#文字排版与字体渲染)的字体回退（D219）：`Face` 记录字体的家族名、来源（谱面、皮肤、玩家导入、内置、系统）和覆盖的字符范围。`order(faces, use)` 按来源排好尝试顺序：谱面自带的文字（歌词、演出文字）先用谱面字体，其余界面文字（包括曲库中的曲名）不用谱面字体，免得一张谱面改变曲库的外观；同一来源内按宿主给出的顺序。`runs(text, faces, chain)` 把文字切成每段由一个字体绘制的片段，组合附加符号、变体选择符、零宽连接符、肤色修饰和空白跟随前一个字符，没有字体覆盖的字符单独成段，由渲染器画缺字方框；缺字后面的空白不跟随缺字，另找字体，免得也画成方框（D362）。`subsets(text)` 按每 256 个码位一段列出网页端需要下载的字体子集。

### urg-wasm

供网页使用的 WebAssembly 谱面处理库，依赖转换器和各格式适配器，CLI 不依赖它。接口见 [WebAssembly 谱面处理库](wasm.md)。

### urg-client

[`performance::FrameMeter`](../../apps/client/src/performance.rs) 只接收成功提交时的单调时刻和准备本帧的墙钟耗时，复用 [D136](../decisions/101-200.md#d136) 的 `Monitor`，按 [D501](../decisions/501-600.md#d501) 返回统计与曲线快照。每根柱的卡顿标记来自该帧提交时的判断。首帧只建立起点，时间倒退重新开始。桌面在窗口成功提交播放画面后采样，包含等待可用表面的时间。暂停、换谱、显示中断或关闭监视器时清除。统计不参与播放时钟，也不写入日志和备份。

[网页监视器](../../apps/client/web/monitor.mjs)在主线程记录向 Worker 请求绘制和提交画面的时刻。下一次绘制请求顺带传入上一帧的提交时间与用时，只传一次。Worker 复用 `WebPlayer::record_frame`，到刷新时间才返回读数和帧间隔图。控制操作抢先完成时丢弃已过时的绘制回复，暂停、切换渲染器或关闭监视器后不再接受旧会话的读数。

按 [D502](../decisions/501-600.md#d502)，`Stage::draw_with_notes` 可复用 [`NoteCounter`](../../apps/client/src/stage/count.rs)。检查一个音符本次实际追加的实例，按旋转后外接框、透明度筛选，再排序去重。不开启监视器时跳过统计。桌面端在刷新后的下一次成功提交中记录盘面层的 `draw` 及顶点数。网页端在 Worker 返回新读数的同一帧携带音符数，主线程按实际调用统计 WebGL 2 的实例绘制和帧缓冲复制，或 Canvas 2D 的路径。

按 [D511](../decisions/501-600.md#d511)，[桌面绘制器](../../apps/client/src/desktop/draw.rs)只将固定盘面中连续的一组空心圆单独提交。前后实例沿用四个顶点，按原顺序共享同一实例缓冲和裁剪。顶点编号从 4 开始时，[顶点着色器](../../apps/client/src/desktop/draw.wgsl)交替给出内外顶点，首尾顶点对完全重合。按半个分段角的余弦扩大外多边形，保证边中点仍在抗锯齿区之外。片元着色、共享舞台和网页数据不变。

按 [D503](../decisions/501-600.md#d503) 在同一帧提交后再次读音乐时钟。桌面保存选取画面时的圈数和校正位置，在[提交后](../../apps/client/src/desktop/model/monitor.rs)与分段音频时钟对照。[`Output::queued_frames`](../../apps/client/src/audio/device.rs) 只在新一轮已经交付过音频时统计 FIFO 中等待的有效帧。按 [D758](../decisions/701-800.md#d758) 从最后一块扣除补零，回调也只交付到混音器记录的结束时刻。网页 [`Mixer.frameAudio`](../../apps/client/web/media.mjs) 在同步和重新定位之前读取媒体位置与连续缓冲区，分列正在运行的 Web Audio 上下文的 `baseLatency` 和 `outputLatency`。两端在提交跨过循环边界时都不给出时间差，读数不参与后续校正。

按 [D647](../decisions/601-700.md#d647)，`Mixer.frameAudio` 在循环音源活动时用 `loopAudio` 标明两项延迟对应的通路。`FrameMonitor` 按同一帧的标志刷新名称和读数。上下文未运行时省略延迟和循环的画面提前量。

[桌面音频输出](../../apps/client/src/audio/device.rs)按 [D504](../decisions/501-600.md#d504) 在回调缺少混音块和设备报告欠载时各自递增一个原子计数器。监视器用 `Output::underrun_counts` 分别读两项，`Output::underruns` 返回合计。校准沿用合计，设备页按 D729 同时保留分项，只有设备事件更新低延迟重试窗口。按 [D516](../decisions/501-600.md#d516)，后端报告欠载时另用一个原子值记下整块排队的帧数。读队列前查验已送出当前播放序号的音频，读后再次比对序号。尚无可靠读数和队列为空分别处理。

按 [D638](../decisions/601-700.md#d638)，`Output::mixer_padding_frames` 统计当前流在混音欠载时请求帧数减去已写帧数的累计值。回调只在发生欠载时增加原子计数。暂停后宿主保留读数，按输出采样率换算时长。这个读数不进入时钟、校准和低延迟重试判断。

按 [D676](../decisions/601-700.md#d676)，[设备回调](../../apps/client/src/audio/device.rs)在累计补静音帧数时才增加预混目标。按本次回调的整块数递增，目标最多取 100 毫秒向上取整后的块数与现有队列容量的较小值，不降低原有目标。混音线程按此补充，回调不分配、不等待。起播判断仍独立使用当次回调长度，剩余片段更短时仍可播完。

按 [D684](../decisions/601-700.md#d684)，混音线程在校验并应用计划后发布三项音量。单个写入线程在更新前后递增序号，[设备线程](../../apps/client/src/audio/device/faders.rs)只读一次快照，遇到写入中或前后序号不同就沿用本次播放的上一组音量。跳转后的首块有自己的初值。每次设备请求或进入新的播放段时更新一次。音乐解码、变速、定时和声部选择仍在混音线程。

按 [D687](../decisions/601-700.md#d687)，设备线程为三路分别保存目标、每帧增量和剩余帧数。只在目标变动时重算增量，每交付一帧前进一步，在最后一帧达到准确目标。未生成的声部回到零，重新有数据时再淡入。起播和跳转清除上段过渡。

按 [D685](../decisions/601-700.md#d685)，Linux 隔离音量测试让桌面 `Model` 从临时曲库播放合成双声道音乐，以正常设置操作调整三路音量。可选的数字检查复用对私有运行目录、空输出驱动和监听源名称的验证。只在测试进程中分析，播放器不访问录音设备。

按 [D749](../decisions/701-800.md#d749)，私有输出上的循环与音量检查共用双声道低电平区间检测。音量检查在 10 毫秒窗口中同时核对音乐的均方根和间断旁的峰值，保留提示音频带检查。只在验证片段内累计低电平采样帧。

按 [D692](../decisions/601-700.md#d692)，[回环测试](../../apps/client/tests/playback_output.py)按整次抽样查找左右声道同时连续低电平的区间，另记录未通过音乐相关性检查的窗口编号。两者都以抽样第一帧为原点。

按 [D698](../decisions/601-700.md#d698)，[回环测试](../../apps/client/tests/playback_output.py)用原参考频谱和短片段能量计算低电平两侧的归一化互相关。每侧至少达到 0.75，且在最佳位置一毫秒之外没有相差 0.03 以内的候选。用两处最佳位置差减去两段起点相隔的帧数。循环参考取最近的有符号差值，恰好半圈时保留未知。中途独立保调的参考不首尾相接。

按 [D724](../decisions/701-800.md#d724)，[输出测试](../../apps/client/tests/playback_output.py)也定位首个整窗的两端，复用短片段互相关和歧义判断。网页从两次实际调用 `start` 的参数单独推算计划跳转，不把启动前后的等待算作录音时间。

按 [D730](../decisions/701-800.md#d730)，[网页循环输出测试](../../apps/client/tests/playback_output.py)在同一个私有空输出上连续读取定位前 128 毫秒和随后 1.28 秒的音乐。测试线程操纵浏览器，读取线程同时排空管道。若定位前片段有唯一匹配，逐窗比较其后实际音乐进度与继续播放旧音源的差值。只输出帧号与测量结果。

按 [D702](../decisions/701-800.md#d702)，Linux [窗口测试](../../apps/client/src/desktop/window/tests/playback/device.rs)只允许给隔离输出指定采样率与缓冲。低延迟期间多次报告欠载后，分开核对重开前后的时钟、设备键和格式。独立参考用实际采样率渲染，若重开发生在起播或定位参考的首圈，保留已经播放的前段，从原音乐位置重新保调混出余段，不把重开的等待计入参考。

[播放同步自检](../../apps/client/src/performance/sync.rs)按 [D617](../decisions/601-700.md#d617) 在桌面端复用性能监视器的抽样帧。`SyncHistory` 只留最近一段中有效的单调时刻和画面提前量。`finish` 允许在下一次采样前查阅上一段，`clear` 丢弃全部读数。打开校准内的自检页时才用 `Summary` 和 `Drift` 汇总，正负号从播放库的延后量换为界面使用的提前量。桌面复制和另存为共用同一份只含统计量与采样条件的 `SyncReport` 快照。

按 [D653](../decisions/601-700.md#d653)，桌面端 [SyncHistory::observe](../../apps/client/src/performance/sync.rs)返回本次配对是否加入历史。窗口模型在成功时才更新留给[自检页](../../apps/client/src/desktop/ui/sync.rs)的最后一份音频读数。实时监视和回看共用回调、预混队列和预计延迟的格式，原有的同步报告仅序列化统计数据。

按 [D661](../decisions/601-700.md#d661)，桌面在[读取交付位置](../../apps/client/src/desktop/model/monitor.rs)时将同一时刻的预计交付时间和提前量交给 `SyncHistory::observe_with_delivery`。历史只在配对成功后保留这两个值。时长差按最近一段有效样本中首尾两次提交和交付计时各自的跨度计算，不另读设备，也不写入 `SyncReport`。

[输出时钟](../../apps/client/src/audio/device/clock.rs)按 [D620](../decisions/601-700.md#d620) 从同一份回调记录取得播放位置和能否配对的标记。每段使用提交时自己的延迟，区间左闭右开。播放器用 `audible_time` 在空档期间保持末尾位置，监视器用 `delivered_time` 跳过这段时间。预混队列长度和欠载计数继续独立显示。

网页按 [D618](../decisions/601-700.md#d618) 在主线程把提交时刻与同帧的音乐读数写入 [SyncReadings](../../apps/client/web/sync-readings.mjs)，复用播放核心的边界标记。进入[自检页](../../apps/client/web/sync-view.mjs)时按时间顺序导出浮点数对，转交校准 Worker。Wasm 入口 `summarizeSync` 核对输入长度与有效样本数后返回同一份摘要。关闭或切换面板后旧回复不能替换新内容。

按 [D652](../decisions/601-700.md#d652)，[SyncReadings](../../apps/client/web/sync-readings.mjs)在检查单次读数有效性之前比较音乐时钟。即使切换时的首帧无法配对，也不再沿用前一段统计。最后一次成功配对时只复制时钟种类、音乐缓冲和 Web Audio 延迟的数值。[自检页](../../apps/client/web/sync-view.mjs)与实时监视共用读数标签，传给统计 Worker 的数据结构和导出的 JSON 不变。

按 [D660](../decisions/601-700.md#d660)，Web Audio 循环把同一次渲染时钟读数用于提前量和时长计算。仅在监视器采样时按需分配一组与自检数对对齐的时钟值，环形覆盖时同步替换。首末值之差和相对于页面计时的差值只在自检页展示。普通播放不借用提示音的音频上下文。

按 [D701](../decisions/701-800.md#d701)，[混音器](../../apps/client/web/media.mjs)在循环音乐的有效监视采样中读取 `AudioContext.playbackStats`，复制 `underrunEvents` 和以秒为单位的 `underrunDuration`。[同步读数](../../apps/client/web/sync-readings.mjs)首次拿到计数时分配两列数值，按已有样本索引循环写入。仅在连续可用且不递减的计数覆盖整个保留区间时计算首尾差。缺值、权限限制或重置不打断画面提前量统计。计数不传给校准 Worker。

[短循环起播](../../apps/client/web/media.mjs)按 [D619](../decisions/601-700.md#d619) 在片段就绪后保留起播请求的时刻。等待标记区分准备中与已经通知宿主，收到匹配的播放状态后才结束等待，开始用实际音源的时间推进。

按 [D505](../decisions/501-600.md#d505) 在生成帧报告时启动[进程采样](../../apps/client/src/desktop/model/memory.rs)，只在监视期间持有请求通道。画面提交不等系统调用返回。用 [wgpu 计数器](../../apps/client/src/desktop/gpu.rs)分别读取缓冲区和纹理分配，缺项时返回[绘制资源](../../apps/client/src/desktop/draw.rs)的逻辑字节数。桌面图像由上传槽计数，保留的视频帧存储仍占空间。网页 [Worker](../../apps/client/web/worker.mjs) 在抽样帧绘制完成后读取当时的 `memory.buffer.byteLength`，[WebGL](../../apps/client/web/draw.mjs) 取保留的实例缓冲容量，加上当前固定图层的 RGBA8 存储。两端都不读取像素来统计占用。

按 [D506](../decisions/501-600.md#d506) 在[成功提交](../../apps/client/src/desktop/window.rs)时向 `FrameMeter::submit_with_cpu` 传入界面线程时间，复用 `Monitor::stats` 的最近一秒平均值。[桌面计时](../../apps/client/src/desktop/gpu/timing.rs)按抽样帧写一对时间戳，用独立的缓冲区解析和异步映射。后续 `Queue::submit` 驱动回调，先减整数再乘每个时钟单位的纳秒数。回调只持有这次映射的完成标记，不保留窗口或设备。

按 [D507](../decisions/501-600.md#d507) 在 [Worker](../../apps/client/web/worker.mjs) 的抽样请求内用同一时钟计算 `player.draw` 和读取 HUD 的耗时。[WebGL 计时](../../apps/client/web/gpu-timer.mjs)在首个抽样帧检查扩展和计数器位数。有在途查询时，先检查结果可用标记和 `GPU_DISJOINT_EXT`，时钟失效就删除查询。读回毫秒数随本次抽样返回，代表上次完成的绘制。暂停、关闭、切换后端或释放预览时清理，错过当前会话的 Worker 结果不能重启计时。

[`diagnostics`](../../apps/client/src/diagnostics.rs) 向两个宿主提供固定事件词表、级别、保留策略、筛选和诊断报告。持久化只接受时间与事件，不保存任意错误字符串。每条按 128 字节保守核算日志正文容量，不包括数据库索引、空闲页和事务文件。筛选时按事件类型复用 `urg_logging::Filter` 的匹配结果，再按时间取交集。完整日志以 UTC 文本输出，诊断报告按选择包含目标平台、绘制接口种类和最近 500 条匹配事件。问题描述与步骤独立脱敏，生成报告默认未上传。

[`diagnostics::Crash`](../../apps/client/src/diagnostics/crash.rs)是两个宿主共用的本地崩溃记录。原始异常和绝对路径不属于存储模型。运行时间、版本、原因、平台、目标和渲染接口均需校验，帧只允许客户端文件名和数值位置。单条 JSON 最多 8 KiB，历史按 20 条分页。根据历史生成诊断时保留当时的平台和版本，按故障时间排除后续事件。

[桌面日志](../../apps/client/src/desktop/diagnostics.rs)由独立线程合并写入 `diagnostics.sqlite3`。只传递时间和事件，队列满时计数并跳过，不阻塞播放。读请求按入队顺序返回快照。每次事务先读最新记录策略，更改策略时比较快照中的旧值，冲突时不覆盖。无法读取策略时停止写盘，临时记录默认为关闭。诊断草稿只存在于当前页面，生成预览后，另存和复制均取同一文本。

按 [D674](../decisions/601-700.md#d674)，桌面在离开编辑状态或调用系统接口之前用 `Viewer::can_export` 校验操作。日志只在应用筛选后的事件页可用。其他导出限于当前预览。等待读取时停止导出，在取出文本时再次校验。

按 [D678](../decisions/601-700.md#d678)，[日志列表](../../apps/client/src/desktop/ui/diagnostics.rs)中两个清除入口独占一行的左列，确认行复用相同列宽。窗口切到清除确认页时，初始焦点为该页的返回操作。取消按钮和返回箭头共享这个操作，先绑定取消按钮，在同一个键盘停靠点上优先画出按钮的焦点框。

[输入法组字](../../apps/client/src/desktop/preedit.rs)按 [D612](../decisions/601-700.md#d612) 先在原文中核对字节边界，再过滤控制字符。按光标或选区起点保留有限的上下文。曲库与日志编辑器只用这部分生成画面，提交文字单独接收。日志编辑器在输入后重新设置活动字段的焦点，交给现有的键盘滚动逻辑处理。

[桌面文本编辑器](../../apps/client/src/desktop/editor.rs)按 [D613](../decisions/601-700.md#d613) 在扩展字素簇边界保存光标和选区锚点，替换后重新检查相邻字素是否合并。字段负责长度和换行规则，曲库只在提交内容变化后重查。[窗口](../../apps/client/src/desktop/window/text.rs)负责把输入法、剪贴板和按键交给活动字段，只在用户选择复制、剪切或粘贴时连接系统剪贴板。

按 [D662](../decisions/601-700.md#d662)，桌面在切页时撤下旧的点按区域、输入框、Tab 顺序和滚动范围。若下一帧前收到 Tab，先按当前页生成键盘顺序，等正常绘制后才向指针提供新区域。

按 [D664](../decisions/601-700.md#d664)，桌面窗口尺寸和缩放变化与页面切换共用旧控件清理步骤。先撤下命中区域、文本框和滚动范围，再按新的逻辑尺寸清空画面并取消按下中的指针。下一次绘制前的 Tab 用新尺寸计算顺序，不提前开放鼠标或触摸。

按 [D668](../decisions/601-700.md#d668)，窗口失焦、被遮挡、尺寸为零或表面丢弃当前帧时，桌面撤下控件并取消指针操作。布局只在提交成功后留下可点击的区域。尺寸为零时即使平台未报告遮挡，也要等窗口恢复后才继续请求动画帧。表面可恢复错误仍由图形后端请求下一次提交。

[桌面输入框](../../apps/client/src/desktop/ui/text.rs)按 [D615](../decisions/601-700.md#d615) 关联当前场景中的标签序号和[可见字素到原文的映射](../../apps/client/src/desktop/preedit/line.rs)。[字体排版](../../apps/client/src/desktop/font.rs)使用绘制该标签时缓存的字形读出点击的字节位置，在提交画面后提供输入法参考矩形。光标、组字选区和换行标记都可能与原文相同，按生成画面时的位置定位。

[桌面异常边界](../../apps/client/src/desktop/diagnostics/fault.rs)只在使用持久配置的交互进程捕获主线程 panic 位置和回溯，在主调用栈展开完成后再筛选并保存，避免在 panic 钩子里访问存储。窗口或图形错误退出前先等日志线程结束，再保存报告与提示标记。窗口创建成功后按保留期限清理，在同一事务中读取并确认提示。只读截图不消费提示。

[网页日志](../../apps/client/web/journal.mjs)使用独立数据库 `urg-local-diagnostics`。首个播放器 Worker 返回事件表和默认值，页面之前的短队列只在内存中。每批写入同一事务内确认当前记录策略和序号，跨标签页更改策略前核对旧值，按时间和序号裁剪。无法读取策略时关闭记录，用户仍可启用临时日志。[日志页](../../apps/client/web/diagnostics.mjs)用独立 Worker 读取一次快照，重新筛选不访问存储。关闭界面释放快照和报告草稿。

按 [D672](../decisions/601-700.md#d672)，网页诊断按钮在执行前检查当前弹窗仍打开、按钮在弹窗中且可用。附件开关和草稿仅在当前页更新。提交筛选时复制条件，避免搜索框继续改动已应用的条件。异步剪贴板操作在更新提示或选区前再核对原文本框。下载内容取自正在查看的文本。

按 [D679](../decisions/601-700.md#d679)，网页诊断的两种清除操作共用固定两列的按钮行。焦点先移至取消，确认后才发起事务。显示清除提示前复制设置草稿，取消后用副本重建，已撤下的表单不能修改该副本。应用时仍以最近读取的策略判断冲突。

按 [D680](../decisions/601-700.md#d680)，[离线检查](../../apps/client/tests/diagnostics_case.py)使用页面自己的日志接口写入含程序位置、查询参数、函数名和外部路径的合成故障。读取持久记录后再记录一次同名事件。时间上界取自报告本身，比较下载中所有附带事件的毫秒值及顺序。

[`faults.mjs`](../../apps/client/web/faults.mjs)从脚本异常提取同应用路径下的模块名、行列和固定类别，按 Rust 发布的源文件清单过滤。Worker 遇到 WebAssembly 运行时陷阱后结束本次实例并拒绝未完成的请求。报告仅在 `crash` 存储区保留，读取按时间和序号倒序分页，再由 Rust 核对存储键和正文。

[`backup`](../../apps/client/src/backup.rs) 共用完整和增量备份逻辑，分类覆盖播放器已保存的设置、索引与原件。[RFC 0004](../rfcs/0004-player.md#离线迁移)记录选择和合并规则。写入按摘要去重，每次向 ZIP 提供一个完整原件，核验内容后原样存放。读取复用 `ArchiveFiles` 的路径、冲突和解压限制，用清单 ID 串起唯一的链，按需读取所选类别。按 [D513](../decisions/501-600.md#d513)，[合并](../../apps/client/src/backup/merge.rs)时对备份中有托管标记的索引逐包核对可用文件，包含本机已存在的条目。确认恢复后，原件不齐的条目改为需重选文件。合并同包书签在线性时间内保留本机已有名称和其他不重叠的位置。

按 [D771](../decisions/701-800.md#d771)，`backup::companion_files` 仅为与本批原件有交集且待重选的本地记录列出其他文件。桌面备份线程和网页 Worker 均调用这段逻辑，按摘要去重，宿主重新读取并核对可用性。`merge_with_companions` 分开处理原件和配套文件，后者仅能补全已有且与本批原件有交集的条目。

桌面[备份页](../../apps/client/src/desktop/backups.rs)在工作线程校验 ZIP、合并索引、准备原件和写入新文件。预览不持有源文件句柄。增量导出和恢复都再读整条链，核对清单与实际使用的字节。保存前检查目标，最后以不覆盖方式发布。恢复时对每个新原件使用同目录临时文件，全部通过后在写事务内复核旧索引，再发布原件和更新记录。按 [D515](../decisions/501-600.md#d515) 记录本机原件的实际摘要及长度，区分缺失、完好和损坏。只在确认恢复对应原件且再次核验损坏内容后保留旧副本并安装新文件。设置单独复核旧值后写入。取消确认、窗口失焦或离开页面会撤销待确认状态。[窗口事件](../../apps/client/src/desktop/window.rs)按 [D517](../decisions/501-600.md#d517) 在确认时聚焦取消按钮，键盘和指针使用相同的取消操作。

网页[备份绑定](../../apps/client/src/web/backups.rs)与 [Worker](../../apps/client/web/archives.mjs)共用同一套归档和冲突规则。专用 Worker 用 `FileReaderSync` 按范围读取用户选中的文件，缺少该 API 时才在总量不超过单次打开上限的情况下整包读入。输出保留为可回写头部的内存页，完成后组合成 Blob。单次跨 WebAssembly 文件流传输至多 1 MiB，单个待验证的原件和最终归档仍需要相应可用内存。

[网页备份页](../../apps/client/web/backups.mjs)按 [D517](../decisions/501-600.md#d517) 在加载成功、重算摘要及取消后分别聚焦预览区、所选类别与恢复按钮。对话框使用同一会话的事件监听器让焦点控件保持可见，在关闭或重开时一起释放。

按 [D605](../decisions/601-700.md#d605)，先显示读取状态并由本次弹窗接管清理，再异步暂停播放。开始读取前核对本轮是否仍有效。`Transfer.load` 调用 `flushSettings` 等待当前写入。上次事务失败时，在下一次主动读取时重新提交未保存的字段。每次失败保留同一字段最后一次编辑的值。若没有新内容，不重写设置或增加版本号。

按 [D642](../decisions/601-700.md#d642)，只有启动时的 `Library.load` 捕获读取错误并启用内存模式。备份和恢复使用可抛出错误的 `#reload`，准备好两套索引后才替换当前数据。失败时由备份弹窗区分读取重试与恢复后刷新。

按 [D681](../decisions/601-700.md#d681)，网页备份每次绘制新建页都配套生成文件选择器。开始检查时旧表单一起禁用，检查失败或返回新建后由新输入框接收文件。读取前检查活动弹窗、控件归属、忙碌和禁用状态。每次读取仍将完整 ZIP 与增量交给同一 Worker。

按 [D682](../decisions/601-700.md#d682)，备份弹窗的按钮、勾选框和文件输入共用同一检查，只有任务空闲、弹窗仍开着、控件仍在当前内容中且未禁用时才处理事件。表单被替换后，持有旧引用也无法请求写入。

按 [D683](../decisions/601-700.md#d683)，桌面 `Model::can_backup` 用页面、曲库、任务、清单、已选类别、安全模式和确认状态判断按钮是否可用。绘制与窗口分派均检查，在弹出系统文件框或结束当前输入前拒绝无效请求。关闭预览、改变类别和开始任务后让上一帧的点击区域及导航顺序失效。读取清单与写入前的内容检查仍保留。

按 [D643](../decisions/601-700.md#d643)，`Library.prepareBackup` 只在尝试迁移旧记录后重读曲库。恢复后传入当前播放器，用同一份快照更新所选难度的书签、校正及备份清单。导出前 `checkExport` 只读 `meta`，与恢复共用版本比较。所有曲库写入在同一个事务中更新版本。原件仍逐份读取并校验。

按 [D644](../decisions/601-700.md#d644)，备份准备与曲库写入串行执行。有临时记录时复制本页索引并记录版本，跳过偏好写入和 IndexedDB 读取。增加访问、编辑和清除时更新本页版本。`Transfer` 只允许导出这一版的曲库，屏蔽还原、增量、原件和偏好。未产生临时记录时，数据库重新可用即可切回本机曲库。

网页[备份控制器](../../apps/client/web/transfer.mjs)先迁移有原件的旧收藏，列出无法迁移的条数。打开备份时记录清单和本机数据修订号。用户确认后再读 ZIP，原件通过校验才提交索引与偏好。修复本机损坏副本要同时验证输入和旧映射，其他标签页已经换入完好副本时复用该副本。权限错误或临时读取失败不会触发替换。

网页[数据库](../../apps/client/web/database.mjs)在同一 IndexedDB 事务中读取最新记录并应用本次操作。[曲库](../../apps/client/web/library.mjs)分别处理旧版记录和跨端索引，临时预览不持有原件。浏览器用[原件存储](../../apps/client/web/originals.mjs)校验字节数和摘要，OPFS 使用应用生成的名称。按 [D514](../decisions/501-600.md#d514)，IndexedDB 也可用 `ArrayBuffer` 保存被拒写的 Blob。重试沿用内容和写入标识，重新核对之前的映射。设置合并写入有变动的键，单个书签操作保留同一谱面的其他命名书签。

按 [D780](../decisions/701-800.md#d780) 将 OPFS 写入能力检查限制在获取目录、文件句柄和写入器的阶段。只有明确不支持时才回退到 IndexedDB。打开写入器后，写入、关闭、重新读回或发布失败均走原有失败流程。临时文件清理失败也要报告。

按 [D640](../decisions/601-700.md#d640)，`transaction` 在每批的最后一次请求回调中发起后续请求，仅在 `oncomplete` 返回结果。曲库读取按主键递增，每次用上批最后一个主键的开区间继续。清除时核对主键，将相邻的临时记录合成一次区间删除，遇到保留项就结束区间。两张表处理完一起更新版本号。恢复时校验版本后分批提交写请求，设置和记录共用同一事务。

按 [D641](../decisions/601-700.md#d641)，[网页曲库](../../apps/client/web/library.mjs)保存清除状态。按钮以 `aria-disabled` 表明正在等待，回调拒绝再次进入。离开时移除旧页面的状态更新函数，返回时按同一状态初始化。提交后只用当前页面的筛选条件更新列表。

按 [D586](../decisions/501-600.md#d586)，网页曲库用输入时显示的记录区分同页连按与其他页面的修改。同一版记录等待写入的操作共用一份书签与收藏状态。前一笔写入成功后，只把这一笔修改应用到同一谱包仍在排队的记录上。其他页面的修改保留在数据库最新行，失败的操作不影响下一次开关。

按 [D765](../decisions/701-800.md#d765)，异步保存同时核对发起时的 `chartSession` 和谱包 ID。切换难度和重新打开文件会替换会话，切换视图沿用原会话。旧操作可以更新曲库，不能把另一难度的书签和校正写入新预览。

按 [D600](../decisions/501-600.md#d600)，桌面端从玩家所见的列表用 `get_near` 选择要移除的书签，网页端在同页排队的视图中做同样的选择。在 SQLite 或 IndexedDB 的最新记录上，删除按已选中的歌曲秒数精确匹配，添加按容差查重。重复添加保留原名称。

[网页书签列表](../../apps/client/web/settings.mjs)按 [D604](../decisions/601-700.md#d604) 把每次打开时创建的标记按钮作为本次弹窗的标识。跳转回复仅能关闭原弹窗。保存完毕后读取当前列表的刷新操作，以存储位置为键增删行并更新标签，不重建未变的按钮。关闭时通过 `onPanelClose` 解除刷新操作。

按 [D606](../decisions/601-700.md#d606)，`Player.chartSession` 使用本次预览的对象标识。切换视图会更新 `info`，保留标识。更换谱面成功后才替换标识。`chartPanel` 观察打开和结束两个时刻，等 `Library.opened` 读取完当前难度，再为仍在显示的面板建立控件。列表的跳转、标记和移除检查创建控件时的标识。

按 [D607](../decisions/601-700.md#d607)，`Player.select` 在同一轮载入中更新目标难度，等切换视图结束后才发出选择。播放线程已接受的难度会完整交给混音器、时间轴和曲库，再检查最新目标。换文件等前一次选择结束后才读入新谱。暂停和初始化控制可以继续，外部的播放与定位指令在载入期间返回。`Timeline.setSeekEnabled` 停用定位时释放指针捕获，禁用期间不再接受新拖动。

[播放器选项](../../apps/client/web/options.json)统一定义速度列表、帧率上限、最大画面校正、单次打开上限和主谱面扩展名。Rust 直接嵌入，网页打包时生成普通模块，离线启动无须另读 JSON。两端按可选项校验保存的值。

桌面端 [`profile`](../../apps/client/src/desktop/profile.rs) 以版本化 JSON 保存本地设置。启动时只读取普通文件，限制 64 KiB，校验可选值、索引、音量和偏移。文件损坏、字段未知或版本不兼容时保留原件。界面更改延迟 350 ms 合并写入，后台写线程取得独占锁后复核先前读取的完整内容，在同目录同步临时文件后替换。关闭窗口时等待写入并补写最后一次修改。启动参数对语言、主题、图形和视频的覆盖仅在本次会话生效。

[启动记录](../../apps/client/src/desktop/startup.rs)和设置共用文件检查、独立锁和替换逻辑。窗口持有 `.launches.lock` 直到结束。没有取得锁的窗口不读写启动记录。读取曲库和谱面、创建窗口、建立渲染后端、等待首帧分别记录，第一次实际提交后才调用 `ready`。预期的输入错误和用户提前关闭仍调用 `exit`。记录损坏时保留原件，临时模式和截图跳过记录。

桌面[曲库](../../apps/client/src/desktop/library.rs)将内置卡和 SQLite 索引合并，用 `urg_library::search_iter` 借用记录内的卡片，切换筛选或排序时重算候选。首次输入非空搜索词时生成 `TextIndex`，写入或重读曲库时失效。两端从 [official.json](../../apps/client/official.json) 读取《Unary》元数据，测试按实物复核。窗口的命中区域、文字、图像和几何绘制使用相同的滚动视口。索引由应用 ID 和版本标识，每次修改都在写事务内重新读取当前记录，书签按位置合并。后台保存原件先校验再无覆盖落盘，最后更新收藏标志。重新打开时核对长度和摘要，不使用谱面中的路径访问主机文件。按 [D518](../decisions/501-600.md#d518)，[窗口](../../apps/client/src/desktop/window.rs)只在从曲库成功进入播放器时记录键盘打开的谱包和难度标识，返回时由曲库在当前检索结果中重新定位。

按 [D761](../decisions/701-800.md#d761) 处理最近访问未写入的情况。[曲库存储](../../apps/client/src/desktop/library/store.rs)关闭写事务后用只读连接查询同一谱包。保留当前预览难度，按最新已提交的记录恢复收藏、书签与校正。记录不存在和读取失败分别处理，读取成功也不撤销保存失败提示。

按 [D629](../decisions/601-700.md#d629)，桌面[曲库布局](../../apps/client/src/desktop/ui/library.rs)与[检索状态](../../apps/client/src/desktop/library/browse.rs)共享一份不可变的命中列表。重新检索会替换列表，离开页面时释放布局。每行保存累计起点，绘制时二分查找第一行。键盘按谱包索引和原始难度编号反查当前位置，只在首尾与普通 Tab 顺序衔接。调整列数或行高时重新计算起点，优先显示有焦点的难度。

按 [D564](../decisions/501-600.md#d564)，桌面窗口在 `dropped_file` 收齐附件前取消更早的曲库读取，换页和新的选谱会清空本批路径与截止时间。`Library` 只保留一个后台任务和一个待打开的曲目索引与难度 ID。新选择使旧的读取结果失效，写入仍交回保存结果。被取消的读取结束时也通知界面刷新，避免停留在核对原件的提示。

按 [D565](../decisions/501-600.md#d565)，桌面导航仅在尚无预览时把播放器标签绑定到 `Action::OpenPreview`，通过 `Model::preview_paths` 打开所选谱面。页首打开文件和拖放仍由 `Model::open_paths` 按所在页面决定用途。快捷键返回继续使用普通的页面切换。 文件多选返回空列表和取消返回空值共用 `selected_paths` 处理，预览、转换、重选原件和读取备份都在调用业务代码前检查。

按 [D567](../decisions/501-600.md#d567)，交互预览复用 [曲库任务](../../apps/client/src/desktop/library/jobs.rs)。`Request` 保存路径或所选条目与难度，不跨线程保存卡片下标。第一次任务读取文件并核对包标识，托管原件沿用逐件验证过的标识。收到 `Identified` 后在当前索引查难度，再交给后台创建 `Song`。仅有效的 `Prepared` 能进入 `Model::install_song`，读取失败或取消不会改变当前预览和最近记录。换页时待处理的读取失效，写入仍交付结果。

[`urg-player`](../../apps/client/src/desktop) 用 winit 和 Taffy 管理原生窗口和布局，`model` 统一处理控件和快捷键。曲绘与音乐只从内置或明确选中的文件读取。未选择音乐时仍可拖动或自动预览。波形计算支持在换谱时取消。[曲绘解码](../../apps/client/src/desktop/song/artwork.rs)在交互窗口中一次只执行一个任务，新谱只持有自己的待解码数据。完成时按共享输入的身份接收结果，文件名相同也不复用旧请求。曲库官方封面只与字节完全相同的曲绘共用纹理来源。 临时提示在主界面之后排版，避开键盘焦点，优先接收点按（[D519](../decisions/501-600.md#d519)）。

按 [D693](../decisions/601-700.md#d693)，桌面 [Model](../../apps/client/src/desktop/model.rs) 将当前谱面的媒体提示与其他消息分开。[播放器](../../apps/client/src/desktop/ui/player.rs)在普通和紧凑布局中分别利用曲名区显示完整或简短消息。登记关闭区域后，页面跳过浮层。[日志页](../../apps/client/src/desktop/ui/diagnostics.rs)直接从 `MediaIssues` 生成完整说明，独立于历史事件、筛选和导出。

按 [D694](../decisions/601-700.md#d694)，网页混音器的 `mediaStatus` 按当前语言从尚存的问题生成用户说明。`notice` 返回的关闭函数带有 `update` 方法，只修改仍由自己控制的那条消息，不延长显示时间。[日志页](../../apps/client/web/diagnostics.mjs)刷新时从混音器读取说明，日志和导出的数据仍由 Worker 提供。

按 [D695](../decisions/601-700.md#d695)，网页 `Mixer` 从当前媒体问题生成完整说明和可选短文。[提示布局](../../apps/client/web/ui.mjs)使用曲目信息栏、收藏按钮和当前绘图区域的实际位置。保留 `role="status"` 中的完整文字，短文标记为 `aria-hidden`。点按关闭和消息更新仍共用原来的计时器。

按 [D696](../decisions/601-700.md#d696)，网页 [播放器](../../apps/client/web/player.mjs)在绘制成绩时同步谱面区域的 `aria-describedby`。仅在暂停且成绩可见时引用现有 DOM 元素，连击为零时省去 Combo。给 `output` 关联本地化名称并设置 `aria-live="off"`。判定渐隐结束后用 `hidden` 隐藏文字。

按 [D725](../decisions/701-800.md#d725)，网页 `Player` 接受新场景后撤下预览区的 `aria-describedby`，通过 `visibility` 隐藏盘面、文字、成绩和小节信息。保留画布尺寸用于布局和绘制。沿用原有请求版本检查，仅在当前场景对应的图形与文字均更新后恢复可见。

按 [D697](../decisions/601-700.md#d697)，网页 [圆环布局](../../apps/client/web/ring-layout.mjs)根据未调整的预览区和独立控件矩形，按[判定圈](../../apps/client/src/stage/ring.rs)的外缘半径计算圆心可用的纵向范围。若全尺寸放不下，二分查找可用短边。`ResizeObserver` 只观测未调整的容器和控件，调整子层的上下留白，连击随圆心移动。切换到下落式时恢复原有绘制和文字坐标。

按 [D699](../decisions/601-700.md#d699)，网页 [播放器](../../apps/client/web/player.mjs)在绘图区域尺寸或视图变化时，把同一个判定元素移到达成率或连击区域。只读 `ResizeObserver` 提供的尺寸。判定出现、消失均不参与成绩排版。竖屏用[样式表](../../apps/client/web/style.css)为右侧第二行和近似映射按钮留出间隔。

按 [D700](../decisions/601-700.md#d700)，[网页圆环布局](../../apps/client/web/ring-layout.mjs)把可见的帧率栏与音频面板计入障碍区域。[样式表](../../apps/client/web/style.css)为数值变化预留空间。观察到舞台的直接子元素改变时立即更新。仅同画布等深的底栏控件改变时延至下一帧，避免同一轮 `ResizeObserver` 通知中改变同层画布尺寸。

按 [D524](../decisions/501-600.md#d524)，[桌面界面](../../apps/client/src/desktop/ui.rs)先登记可见控件与 Tab 顺序，完成当前页布局后给焦点动作的首个命中区画内外两圈轮廓。两圈使用不同的主题色。提示仍按原命中区和留白选择位置。

按 [D529](../decisions/501-600.md#d529)，[窗口键盘事件](../../apps/client/src/desktop/window.rs)在完成页面切换后，将设备详情、输出列表和设置工具页映射回各自的入口动作。设备设置按当前的端点和本机参数核对是否仍可打开，离线记录被删除时回到设置入口。后续布局负责把该动作滚动到可见区域。

按 [D610](../decisions/601-700.md#d610)，[设备列表](../../apps/client/src/desktop/ui/outputs.rs)在扫描时只保留已选中的刷新按钮的键盘位置。它仍有焦点框，参与提示避让，不加入鼠标与触摸的命中列表。每次重新布局都按当前选择判断，不在异步扫描完成时强行设置焦点。

按 [D608](../decisions/601-700.md#d608)，[设备详情](../../apps/client/src/desktop/ui/tuning.rs)把已显示的上次播放读数区域交给窗口布局。[提示定位](../../apps/client/src/desktop/ui.rs)沿用焦点与换谱提示的避让顺序。读数来自暂停前的实际输出，以设备标识匹配。不会把缓冲请求当作实际回调长度。

按 [D663](../decisions/601-700.md#d663)，设备页的[试音任务](../../apps/client/src/desktop/outputs/check.rs)只传入当前设备键、该设备的参数与音乐音量。单独的工作线程重新解析端点，并与校准共用严格的设备检查。仅在同一设备上允许格式回退。用同一混音器播放校准节拍中的前两声。结束后只在当前页仍处于本次请求时更新设备读数。取消会关闭通知通道，等待中的设备就绪后也不再提交声音。

按 [D665](../decisions/601-700.md#d665)，Linux 的[试音验证](../../apps/client/tests/playback_output.py)在单独的音频服务中连接两个空输出。验证服务路径、空输出名称和监听源，两边都有数据后才通知播放器开始试音。同步读取两份有上限的内存样本，检查默认输出和所选端点。循环检查仍限于单一输出。

按 [D677](../decisions/601-700.md#d677)，桌面端的[私有输出对照](../../apps/client/src/desktop/window/tests/playback/output.rs)在暂停后分别创建两个无设备混音器。都使用原始谱面和同一段循环，关闭打击音和引导音。起播参考在末尾可接回第一帧。定位参考从指定位置开始，相关性计算只看完整落在参考范围内的窗口，向前进度也不对参考长度取余。

按 [D666](../decisions/601-700.md#d666)，桌面将设备回调摘要按实际设备键保留在当前进程。关闭播放流或试音成功时，更新该设备唯一的一条并移到最前面，超过与设备设置相同的数量上限时移除最早更新的一条。枚举和临时改用其他设备不清空先前读数。设备名称、读数和时间顺序均不写入设置或备份。

按 [D667](../decisions/601-700.md#d667)，桌面所有退出或更换播放输出的路径共用同一个取出步骤。先采集旧流的回调摘要，再把它交给同设备自动缓冲重试，或在显式开始前关闭。重开失败仍保留旧读数并暂停。

按 [D703](../decisions/701-800.md#d703)，[设备读数](../../apps/client/src/desktop/outputs.rs)以一次播放或试音为单位。同一输出成功改用自动缓冲后，暂存刚结束的短缓冲读数。替换流关闭时消费这份记录，只在设备键相同时并入对应条目。试音独立更新。历史仍按设备键去重，最多 256 个，关闭应用即丢弃。

按 [D712](../decisions/701-800.md#d712)，[桌面音频输出](../../apps/client/src/audio/device.rs)每次收到非空回调就原子保存相对于播放时钟起点的时刻。收到 `Xrun` 时保存与该时刻的差值，读取时才转为 `Duration`。缺失或倒序的时间无读数。定位不清空同一流的最近记录，重新开流独立计时。

按 [D713](../decisions/701-800.md#d713)，[设备详情](../../apps/client/src/desktop/ui/tuning.rs)按两次输出中可用的间隔确定摘要行数，均用毫秒显示。小窗口有八到九行读数时收窄提示周围的留白，保留缓冲选择器、键盘焦点和底部读数。

按 [D729](../decisions/701-800.md#d729)，[设备历史](../../apps/client/src/desktop/outputs.rs)保存 `UnderrunCounts`，在[设备页](../../apps/client/src/desktop/ui/tuning.rs)按需计算合计。有欠载时另列两种来源的次数。低延迟重试使用同一行箭头分别比较两条流。试音、最近播放、重试历史的选择规则不变。

按 [D714](../decisions/701-800.md#d714)，[混音线程](../../apps/client/src/audio/device.rs)退出时交还可选的 `Track`。`Output::retry_current_track` 使旧队列失效，等待线程退出并检查收尾错误和设备状态，在同一端点按默认缓冲打开新输出。[模型](../../apps/client/src/desktop/model.rs)从原可听位置重置播放计划。显式传入替换音轨的 `retry_default_buffer` 仍沿用原有语义。

按 [D717](../decisions/701-800.md#d717)，[桌面模型](../../apps/client/src/desktop/model.rs)进入设备页时从输出回收一条音轨。复用与自动缓冲重试相同的线程退出检查。输出的回调数据单独记入设备详情，解码器和源采样只在本次预览内暂存。已关闭的输出没有混音线程接收 [D716](../decisions/701-800.md#d716) 的变更，调整加载选项后下次播放按新配置打开。

按 [D739](../decisions/701-800.md#d739)，桌面明确开始或恢复播放时通过 [`OutputRoute`](../../apps/client/src/audio/device.rs) 取得实际端点和设备，供比较与打开共用。标识相同且符合当前格式要求时复用输出，否则从旧混音线程收回源音轨并在原歌曲位置重新建立播放计划。设备回调、混音线程和播放过程都不轮询列表。低延迟自动重试仍要求同一端点。

按 [D609](../decisions/601-700.md#d609)，[播放](../../apps/client/src/desktop/model.rs)和[校准](../../apps/client/src/desktop/calibrate.rs)共用[回退提示](../../apps/client/src/desktop/outputs.rs)。用实际端点的 `Tuning` 对照开流返回的 `StreamFormat`。提示记录到期时间和是否随输出更改而失效，重试成功时无需匹配界面语言或提示文字。

按 [D526](../decisions/501-600.md#d526)，[桌面小窗布局](../../apps/client/src/desktop/ui/player/compact.rs)先分配演示成绩、曲目信息和操作区域，只把中间的可用宽高交给盘面绘制。背景仍铺满预览区。两种玩法沿用同一组坐标，按钮的点击位置与键盘顺序仍由播放器页面登记。

[`Player::for_difficulty`](../../apps/client/src/lib.rs) 共享不可变的 `Chart`，为新难度创建独立的选择、播放时钟与书签容器。桌面端 [`Song`](../../apps/client/src/desktop/song.rs) 先校验原生视图和新难度的资源，复用同包同路径的曲绘与同一份音乐的时长。安装新预览时移交已完成的波形或在途的分析任务。选择失败时保留原来的任务和播放状态。

`ui` 输出图形、文字、图片和点击区域。窗口与离屏快照共用 wgpu 后端，按逻辑像素排版、按设备比例准备 glyphon 字形。控件与舞台共用 `Batch` 图形指令，判定线文字按谱面变换单独绘制。非 sRGB 目标直接接收显示颜色，sRGB 目标由着色器输出线性值。选用软件适配器时沿用相同的着色器。

[图形设备](../../apps/client/src/desktop/gpu/choice.rs)按首选和构建能力逐个申请，最后尝试 CPU。呈现模式由 `urg_platform::graphics::present_mode` 决定。驱动错误通过回调通知窗口，连续的表面失效有重试上限。每个候选在运行中最多重建一次。安全模式和临时会话可在原窗口试用其他后端。

桌面转换页的 `Studio` 把读取、转换与回读、保存和解包交给单个后台任务。更改输入或导出设置时清除旧结果。预览成品使用写出的字节、格式和回读得到的难度 ID。时间偏差按起音和尾音分别排序，使用成品时刻跳转。JSON 只保存 `FileReport`，不包含曲库、目录或界面状态。 按 [D521](../decisions/501-600.md#d521)，转换表单暂时禁用时保留所选命令，窗口层同时阻止重复执行。成功打开成品后记录返回目标，键盘操作还附带原按钮。

按 [D787](../decisions/701-800.md#d787)，[共享错误类型](../../apps/client/src/exchange.rs)从 `ConversionError::NotExact` 借用原诊断。桌面直接用诊断行显示。网页在写出异常上附加 `strictCode`，Worker 转交代码及原始错误，由转换页在绘制时查询[共享中文说明](../../assets/i18n/diagnostics.zh-CN.json)。未识别的代码仍显示原始消息。

按 [D566](../decisions/501-600.md#d566)，`Studio::queued_input` 只在任务期间暂存新路径。桌面窗口收齐拖放或收到文件窗口的返回值后更新它。轮询发现任务结束才读取最新选择。若写入失败，连尚未收齐的拖放一起取消，保留成品和重试入口。离开页面时同时清除等待和拖放。

按 [D568](../decisions/501-600.md#d568)，桌面转换的 `Task::Opening` 使用转换工作区的后台任务读取所选原件。`Studio::accept` 收到文件后启动 `Task::Reading` 校验，按启动成功的结果切换输入。读文件失败透过 `Model::poll_studio` 提示，工作区保留旧报告与写入结果。同步截图和测试需要等到工作区空闲。

按 [D569](../decisions/501-600.md#d569)，`Studio::preview` 给出 `PreviewSource`，包含写出的文件、难度、视图和可选时间。曲库处理 `Task::Output` 时在后台完成视图准备。`Model` 只在成功安装后报告 `Update::OutputOpened`，窗口由此启用返回目标。保存或解包先于预览完成时，保留写入结果并丢弃未完成的预览。

按 [D570](../decisions/501-600.md#d570)，`Input::read` 传给 `PickedFiles::attach_shared` 的是同一份 `Arc<[u8]>`。与 `attach` 共用路径匹配和重复检查。`Chart::set_shared_file` 和 `set_file` 都先检查资源路径、补充声明和更新缺失诊断，最后只替换当前谱面所持的引用。旧引用继续读取原字节。JavaScript 入口仍传入独立的字节数组。

按 [D571](../decisions/501-600.md#d571)，曲库的每个后台任务持有独立的 `ReadControl`。取消标记只用来决定是否继续，任务返回后仍要回收线程、确认结果有效。读取按剩余额度多看一个字节，识别检查大小后又增长的文件。`File::try_describe` 在原件的字节块间检查调用者是否要求停止，`try_sha256_hex` 只在全部块成功后返回与整份文件一致的摘要。读文件与核对原件目前均以 256 KiB 为一块。系统调用和已开始的格式解析可能仍要等到返回。收藏写入和备份恢复不受预览取消影响。

按 [D572](../decisions/501-600.md#d572)，`PreviewSource::prepare` 将检查函数传入 `Song::open_with`。后台请求分别在解析前、拿到谱面后、拿到播放器后检查，需要成品视图时还会在准备媒体后检查。检查失败直接释放本次已准备的对象。命令行、截图和自检继续同步执行。

按 [D573](../decisions/501-600.md#d573)，`Selection::new` 先准备原生视图，复用 `View::notes` 取得该视图的最早开始时间和最晚结束时间。只在另一原生视图存在时再为它建立临时索引。两个视图的假音符都保留在可定位范围内，切到映射视图不会更改端点。

按 [D574](../decisions/501-600.md#d574)，`Player::begin_switch` 直接切换命中默认策略的缓存，未命中时返回仅持有谱包、难度标识和目标玩法的 `ViewRequest`。桌面单独准备视图和密度，窗口用 `Player::finish_switch` 核对谱包实例与难度，再更新当前视图和触发音。撤回可丢弃结果，重新选中同一目标可复用进行中的任务。成功装入另一首曲或难度时让旧任务失效，即使返回同一难度也要重新请求。

按 [D575](../decisions/501-600.md#d575)，桌面 `Mixer::update_mix` 在触发列表变化时取得下一采样的谱面位置。保留上一视图仍在发声的触发项，排除静音声部，延续到原有音长结束。按起音先后和设备复音数上限合并新旧声音。首次定位与当前视图的起音下限分别跟踪，避免改动设备补偿的区间。跨圈即丢弃余音，重新定位则重建混音状态。

按 [D756](../decisions/701-800.md#d756)，在同一提示音列表中切换静音状态也按下一个输出采样划分新旧计划。按原音量判断已经发声的部分，应用新音量后只从分界处及之后选择新声音。

按 [D769](../decisions/701-800.md#d769)，音量快照同时标识使用该组音量生成的预混块。设备回调按声部记录静音时的序号。如果打击音或正解音已经降到零，早于该次静音的块保持静音，后续新块才允许淡入。音乐不受此限制。

按 [D576](../decisions/501-600.md#d576)，桌面 `Layout` 保留与播放器备用视图配对的音符密度和可选 `Plan`。交互切回时交换两份数据。命令行指定的视图可能先于桌面缓存存在，首次切回按需补齐。成功换曲或换难度时与旧请求一起清除。发送播放计划前，`Model::sync` 更新传输状态、混音选项与实际设备配置，混音器沿用正在输出的采样位置。

按 [D577](../decisions/501-600.md#d577)，`urg_library::local::EntryTemplate` 从一份只读文档生成所有难度的摘要和标识。桌面在选谱任务中预先计算，每个难度开始前检查撤回。切换同包难度沿用同一份模板。窗口接收预览后才填写谱包键、来源、所选难度和时间，再按事务读取最新曲库记录。模板不保存个人记录，不改变磁盘或备份格式。

按 [D578](../decisions/501-600.md#d578)，`Player::begin_difficulty` 只捕获共享文档、难度标识和预览参数。桌面 `DifficultySource` 另保留输入、曲库摘要和共享录音，沿用 `Library` 的单个任务和最后一项等候选择。待选序号只指当前不可变文档。任务不碰活动播放器，窗口在接收时按最新参数安装，核对谱包和资源后接续曲绘、录音与扫描。成功换谱时终止旧时间轴的拖动，保留难度按钮焦点和返回成品的路径。

按 [D579](../decisions/501-600.md#d579)，后台 `Store::store_originals` 只有在原件都已校验并无覆盖写入后才交出 `StoredOriginals`。`Model::poll_library` 在启动下一次选谱之前提交收藏。在一次 `Store::edit` 内重新读取记录，只设置托管和收藏标志。与此窗口的书签和校正操作共用同一执行顺序。外部写锁仍按零等待处理，失败时已写入的文件可在重试时重新核对。

按 [D580](../decisions/501-600.md#d580)，曲库首次打开内置样谱时，`Request::Sample` 保存内置包、已知的谱包标识、难度 ID 与音乐加载参数。后台从应用内的文件构造 `Input` 并直接准备 `Event::Prepared`。它与本地选谱共用结果核对和撤回逻辑，不需查询外部原件。已经打开同包时走 `DifficultySource`。命令行初始预览和快照仍由启动流程同步完成。

按 [D581](../decisions/501-600.md#d581)，桌面 `Wake` 将事件循环代理交给曲库与视图准备任务。`Worker` 通过容量为一的通道交出唯一结果，再发空事件。窗口沿用同一轮询入口检查请求并接收结果，接收不依赖线程句柄的结束时机。工作线程异常退出时，原有轮询能将通道断开转成错误。无窗口时无需事件循环。

按 [D582](../decisions/501-600.md#d582)，`App::dispatch` 在暂停选谱和视图准备期间只为额外的等待画面记录最早重绘时间。`about_to_wait` 将它与其他唤醒时间取最早值。结果完成或其他操作请求重绘、系统开始绘制时都清除这次预约。音频、触控、后台准备和结果安装不依赖这个时间。

两端复用 `exchange::Inspection`、`Destination`、`Request::write` 和 `html_report`。诊断说明来自同一份[中文文案](../../assets/i18n/diagnostics.zh-CN.json)，网页构建时放入按需下载的转换模块。说明按稳定代码匹配，原始诊断仍保留在报告中。按 [D790](../decisions/701-800.md#d790)，独立网页转换器也使用同一份词典。分文件版准备样谱时生成模块，单文件版直接嵌入。

按 [D763](../decisions/701-800.md#d763) 和 [D792](../decisions/701-800.md#d792)，桌面、网页播放器和独立转换器读取失败后共用 [`urg_wasm::retry_levels`](../../crates/wasm/src/lib.rs) 查询多曲目 ADX 的目录。客户端保留 `exchange::retry_levels` 的导出。仅在格式匹配、归档目录有效、当前选择可确定且还有其他曲目时提供选择。桌面 `Studio` 与网页转换页分别保存可重试的目录和读取错误，重新选择时清除旧结果。

音频以听到的时刻定位。切换视图只替换尚未准备的提示音。已生成声部的音量也可在交给设备前调整。重定位、改倍率或改变循环区间时从当前听到的位置计算目标，设备改用新的队列版本。时间轴和 HUD 通过 `Timeline::bpm_at` 二分查找当前速度，变速当刻显示新 BPM。

原生目标启用 `desktop` 后，`audio::Track` 通过 Symphonia 读取用户选中的音乐。按 `urg_audio::loading` 选择短音频完整读取、长曲流式读取。流式读取保留原始压缩文件和播放位置附近的采样。跳到窗口外时提前定位，解码后根据包时间戳丢弃多余采样。波形可在独立任务中按包生成，换曲时取消。

按 [D536](../decisions/501-600.md#d536)，`Track::cached` 让滑动窗口先从[分块缓存](../../apps/client/src/audio/track/cache.rs)读取连续可用的采样。窗口足够时不访问索引。解码器的下一帧和窗口的末端分别记录，缺口不在当前解码位置时才重新定位。按最近访问顺序回收整块，回收时清空有效区间。缓存里保留的是变速和循环裁剪之前的样本，改变倍率和 A、B 点不会污染同一音源。

按 [D537](../decisions/501-600.md#d537)，[Recording](../../apps/client/src/audio/track/recording.rs) 以同一压缩文件的引用识别可共享的音源。波形与可选整曲采样按同一绝对帧位置丢掉重叠、补齐短空档。逐包核对容量，超过限额就释放待保留的采样并继续生成波形。扫描结束才通过 `OnceLock` 交出采样，采用共享的 `Vec`，避免再复制整曲。在切换时保留变速器的绝对位置，已经开始的流在下次读取时也可切换。

按 [D538](../decisions/501-600.md#d538)，[桌面加载设置](../../apps/client/src/desktop/model/loading.rs)把 `settings.music_loading` 转为 `Loading`，本机配置省略默认值。`strategy` 缺省时由音源选择，手动值为 `stream`、`chunks` 或 `decode`。`cache_mib` 只接受设置页提供的档位。换策略时保留旧波形，释放过时的播放实例。整曲采样已就绪且仍能容纳时共享原分配。

按 [D539](../decisions/501-600.md#d539)，滑动窗口补数据时先将重叠范围和前读目标约束到循环区间。在不超过一块的区间内只清理 A 之前的数据，从中途定位时不会倒回 A 预读。仍以完整音频包为单位解码，播放时按半开区间裁去多余的帧。

按 [D622](../decisions/601-700.md#d622)，自动加载用 [Reader](../../apps/client/src/audio/track.rs) 的窗口保留已解码的短循环。每次打开时按源采样率将短音频时长、用户缓存预算和一块的下限换算为帧数。已读长度不受歌曲总长驱动。手动流式保留一块，分块与整曲预载不变。

按 [D716](../decisions/701-800.md#d716)，[设备控制通道](../../apps/client/src/audio/device.rs)把流式保留选项发给当前音轨，独立于重定位的混音版本。暂停和预混队列满时仍接收变更。[解码窗口](../../apps/client/src/audio/track.rs)记录上次读取的重叠起点，减少保留量时优先保住该处到后续采样的连续区间。解码器的实际包位置不变，补数据时按需重新定位。

按 [D624](../decisions/601-700.md#d624)，播放窗口比保调所需的前向重叠多留 50 毫秒。按源采样率分别向上取整，至少覆盖当前帧和后续重叠。达到循环右端点即可停下。混音线程分批补充，设备回调只取已经混好的采样。

按 [D625](../decisions/601-700.md#d625)，[桌面混音基准](../../apps/client/benches/mixer.rs)直接向 `Mixer` 交付和设备队列等长的输出块。`MIX_BLOCK_FRAMES` 复用队列的帧数定义，基准不打开输出设备。

按 [D555](../decisions/501-600.md#d555)，[解码窗口](../../apps/client/src/audio/track.rs)对照采样时间找到两个端点对应的首个不早于该端点的采样，排除右端。[变速器](../../crates/audio/src/stretch.rs)在首尾按秒确认是否越界。[桌面混音器](../../apps/client/src/audio/mixer.rs)在连续输出恰逢折返时使用共享时钟纠正的圈数与位置，保持音乐、打击音与正解音使用同一圈。

按 [D752](../decisions/701-800.md#d752)，当循环起点截断解码窗口且当前位置尚早于窗口首个采样时，混音器直接使用该采样，保调算法从原来的采样网格开始。无采样的窗口继续输出静音。

按 [D779](../decisions/701-800.md#d779)，[混音器](../../apps/client/src/audio/mixer.rs)记录本圈开始的输出帧号和上圈越过 B 的余量，最后再除以输出采样率。一次跨越多圈时从播放时钟恢复。仅对宿主时钟及重复区间运算造成的舍入误差使用局部位置，避免把设备真正早到的部分当作时钟误差。

按 [D584](../decisions/501-600.md#d584)，`Transport::use_sample_clock` 在播放期间绑定实际输出采样率。桌面重建音频时间基准和 `Mixer::apply` 均使用设备接受的采样率。回绕判断只在 `Transport::position` 中实现，自动演示、视频目标和音频都读取同一圈的位置。变速、定位保留采样率但重置计圈，暂停后重新播放需要重新绑定。无声预览和网页媒体时钟不启用这项校正。

按 [D540](../decisions/501-600.md#d540)，`Recording::track` 已有选曲时的首包检查结果，流式和分块实例从一个空窗口开始。`Mixer::render` 需要音乐信号时，第一次 `Track::window` 才按当前位置读取数据。音量为零、负时间或已知曲尾之后不会填充播放窗口。独立的 `Track::open` 和 `Track::cached` 仍在打开时检查开头。

按 [D542](../decisions/501-600.md#d542)，`Stream::seek` 定位 AAC 时重新创建解码器，使感知噪声替代的状态与同一预读位置开始的其他定位一致。普通读包和缓存命中仍复用现有实例。

按 [D543](../decisions/501-600.md#d543)，[MP4 时间换算](../../crates/video/src/mp4.rs)只读取所选 AAC 音轨的单段原速编辑。用媒体时间确定首帧，按影片时基计算帧数，兼容末尾向上取整一个影片时间单位以内的差值。定位先加起点再预读，`Stream::next` 先解码再裁掉范围外的采样。后续代码只接触从零开始的乐曲时间。

`View::cues` 为两端提供相同的起音和结算时刻。`audio::Mixer` 以输出帧序号查询 `Transport`，在同一缓冲区内处理循环和结尾。它用 `Stretch` 分离变速和变调，再叠加正解音及自动演示的打击音。音乐、打击音和正解音独立调节。无音乐时仍可生成提示音。

`Plan::set_output_profile` 校验 `urg_audio::devices::Profile`，使用其中的发声数和打击音延迟。音频线程按本段有效范围排程。无打击音校正时复用原起音表，有校正时拆开正解音和打击音。范围和倍率取当前音频时钟的快照，切换音层或视图不接受旧的播放位置。详见 [RFC 0004](../rfcs/0004-player.md)。

`audio::Output` 使用 CPAL 选择系统默认设备或指定端点。设备离线时临时回退。混音线程向有界队列分层写入双声道音乐和两路提示音。声卡回调使用当前音量合并采样、转换输出格式并记录预计送达时间。播放位置等变化时更新序号，使旧音频块及正在播放的剩余部分失效。缺少数据时补静音，记录缓冲不足次数。估计延迟不含扬声器、耳机等设备输出端未报告的延迟。 `Profile` 按实际端点读取采样率、缓冲帧数、剩余声音延迟、打击音延迟和发声数。剩余声音延迟从画面校正中扣除，不移动歌曲时间轴。

[可听时钟](../../apps/client/src/audio/device/clock.rs)通过另一个有界队列接收每次回调交付的播放区间和延迟。宿主持有当前区间，消耗已播完的记录，跨过静音时保持上一段的终点。重新定位使旧记录失效。过载时保留最近的时间戳，回调不等待读取。新序号先等待一个设备周期或剩余的全部采样备齐。

按 [D495](../decisions/401-500.md#d495) 区分两个时间量。`Output::delay` 是当前播放时间轴到预计送达的累计时差，保留起播和缺音空档。`Output::callback_latency` 只读最近一个非空回调中 CPAL 报告的正向时间差，按纳秒原子更新，不依赖混音进度。宽屏设置页显示后者。结束播放后只在内存中为最后一个有标识的端点保留读数和欠载次数。

`audio::OutputFormats` 只查询指定端点，保留默认声道数，按采样率筛选可用缓冲帧数。`Output::open_with_profile` 先选设备，再由宿主取出该设备的设置并重新判断可用组合。开流结果 `StreamFormat` 记录被接受的采样率与固定缓冲请求。`Output::callback_frames` 只报告最近非空回调的每声道帧数。队列预留两次最大可选回调的容量，初始按约 50 毫秒、至少四块和两个设备周期中的最大值准备音频，受队列容量限制。回调不分配内存。

按 [D532](../decisions/501-600.md#d532)，[桌面校准](../../apps/client/src/desktop/calibrate.rs)在打开输出和启动测试音失败时走同一错误处理，保留底层原因，向窗口返回本地化提示。清空声音样本、端点信息和该轮的尝试标记，重新从剩余画面数据计算页面状态。试听和采用都按当前测量重新取建议，不能通过旧控件写入。静音画面测试和采用动作不打开音频流。

按 [D738](../decisions/701-800.md#d738)，桌面点击采用后，在后台通过 [`resolve_output_key`](../../apps/client/src/audio/routes.rs) 按播放相同的优先级重新选路。只比较端点，不协商格式或打开流。校准页持有结果接收端，退出或重测即失效。提交时再比对首选设备、方案、原值和建议，通过后沿用常规设置的变更记录和延迟写入。

按 [D720](../decisions/701-800.md#d720)，[桌面校准](../../apps/client/src/desktop/calibrate.rs)用 `Output::delivered_time` 给声音试验的点击计时，沿用同步自检的交付区间。画面试验使用本机时钟。绘制和结束判断可继续读取 `audible_time`，在回调空档停在上一段末尾。

[`audio::low_latency_buffer`](../../apps/client/src/audio/formats.rs) 根据采样率和可选缓冲帧数计算短周期请求。回退到设备默认采样率时重新计算。库的调用方若同时给出手动帧数和低延迟要求，优先尝试手动帧数。`StreamFormat::differs_from` 对超过短周期上限的开流结果或无法请求的独占模式报告回退。短周期预设发生连续设备欠载时，宿主能用 `Output::needs_default_buffer` 检测，保存可听位置后用 `Output::retry_default_buffer` 关闭旧流并在原端点重新开流。播放序号随播放和定位更新，跨定位的欠载不相加。

[网页播放器](../../apps/client/web)由静态页面、专用 Worker 和 Service Worker 组成。前台处理交互、媒体播放、时间轴和绘制，优先用 WebGL 2，兼容模式使用 Canvas 2D。专用 Worker 持有谱面和 Rust 播放器，按请求返回当前帧，独立的转换任务从成品字节重新读取预览。音频元素提供音乐位置，Web Audio 用于波形和提示音。浏览器曲库通过 IndexedDB 保存元数据、书签及用户收藏的本机文件。

[网页导航](../../apps/client/web/app.mjs)用 `history.pushState` 为新打开的谱面保留后退路径，样例直达链接保留自己的地址。离开[曲库](../../apps/client/web/library.mjs)时只记录一次位置。按 [D518](../decisions/501-600.md#d518) 同时记下用键盘激活且打开成功时仍有焦点的按钮，返回时按谱包和难度标识查找，列表重建后只恢复一次。

按 [D626](../decisions/601-700.md#d626)，[网页曲库网格](../../apps/client/web/song-grid.mjs)在滚动时二分查找首尾组，只在尺寸变化时重建累计高度。组间外边距补足尚未挂载的行。分组不截断文本，按实际高度修正滚动位置，已到底时保留末尾。页面离开或换筛选结果时解除监听。保留当前焦点所在组与其前后各一组，跨越可视区时仍可用 Tab 或 Shift+Tab。

按 [D627](../decisions/601-700.md#d627)，[网页曲库](../../apps/client/web/library.mjs)将卡片快照交给 [SongIndex](../../apps/client/web/catalog.mjs)，按快照对象缓存搜索文本。成功写入单个谱包时替换对应快照并移除排序缓存。重新加载或批量清空、旧标识迁移时丢弃整份索引，避免混用旧条目和新条目。

按 [D632](../decisions/601-700.md#d632)，网页端在同一份卡片缓存内按需生成搜索文本和排序名称。只对全半角字符区段使用兼容规范化，组合浊点时限定可组合的假名。搜索按 Unicode 空白拆词。排序采用与 Rust 一致的 Unicode 标量值顺序，独立于浏览器语言。

按 [D645](../decisions/601-700.md#d645)，`recordView` 在一次遍历中生成难度标签并按出现顺序收集不同谱师。`fold` 优先识别连在一起的假名和浊点，再识别单个需转换的字符。`foldUnit` 只缓存预设字符范围与相邻组合，遇到不能合成单个平假名的组合就保留两个字符。原始字段和显示名称保持不变。

按 [D634](../decisions/601-700.md#d634)，网页曲库在当前搜索框内跟踪组字。用 `compositionstart`、`compositionend` 和 `InputEvent.isComposing` 共同区分候选与提交。已经离开曲库、搜索框已替换或文字未变时跳过更新。

按 [D635](../decisions/601-700.md#d635)，曲库卡片使用 `role="group"` 组织难度。每个按钮独立给出歌曲信息。匹配当前难度 ID 的按钮有 `aria-current="true"`，样式也取自这个属性。导航和焦点恢复继续匹配谱包与难度 ID。

按 [D636](../decisions/601-700.md#d636)，网页搜索快捷键选中文本后检查搜索框边界。部分或全部在视口外时调用 `scrollIntoView` 并尽量居中。焦点本身无法保证输入控件在当前视口内。

按 [D637](../decisions/601-700.md#d637)，`SongGrid` 在同一结果集内用序号保持换列位置。跨页面重建时用原谱包标识重新查找，必要时挂载所在分组。短列表直接查找对应子项。两者都按卡片顶部相对高度还原位置。仅曲库条目使用手动恢复滚动位置，防止浏览器后退时覆盖对齐结果。

按 [D639](../decisions/601-700.md#d639)，[网页曲库](../../apps/client/web/library.mjs)在本地谱包卡片上复用应用外壳的 `icon-512.png`。卡片的占位图沿用曲绘的宽度和纵横比。列表重建时仍由浏览器管理图片解码和缓存。

按 [D522](../decisions/501-600.md#d522)，[按钮事件](../../apps/client/web/ui.mjs)在异步读取前传递无指针点击次数的触发控件。成功打开后再检查焦点。网页[转换页](../../apps/client/web/convert.mjs)还核对输出文件对象，只在同一次回读中用行序号和起终点匹配[时间偏移按钮](../../apps/client/web/results.mjs)。重新渲染结果时保留按钮原有的 Tab 顺序。

[网页临时提示](../../apps/client/web/ui.mjs)按 [D520](../decisions/501-600.md#d520) 读取预览区按钮的位置，在上下或左右两排控件之间排版。只观察提供布局尺寸的元素，避免因提示本身换行而反复触发尺寸通知。曲库和转换页根据焦点与可见高度定位。

[共享舞台](../../apps/client/src/stage/mod.rs)的 `fixed_instances` 指出绘制列表开头有多少个实例不随歌曲位置变化。网页绑定随帧返回 `fixed`。按 [D500](../decisions/401-500.md#d500)，[WebGL 2 绘制器](../../apps/client/web/draw.mjs)用[固定图层](../../apps/client/web/fixed-layer.mjs)保留圆环盘面。计算旋转后包围框时计入抗锯齿余量，按整数像素平移视口，保留原投影。每帧清空画布，复制预绘的盘面，再按原顺序画活动图形。图形或尺寸变化时重新绘制。按 [D523](../decisions/501-600.md#d523) 复用宽高都够用的帧缓冲，重绘前清空整张图，按本次包围框复制，按实际分配的宽高统计内存。分配失败后同一组数据直接走完整绘制，直到缓存失效。Canvas 2D 和桌面继续使用完整列表。

按 [D673](../decisions/601-700.md#d673)，[Canvas 2D 绘制器](../../apps/client/web/draw.mjs)用同一衰减指数处理圆形与长条光晕。圆形按径向渐变插值。圆角矩形按等量不透明度向内取中点轮廓，内缩超过半径后改为直角。叠加每层时扣除已覆盖的部分，恢复全局透明度后再绘制下一个图形。采样时累计实际路径数。

按 [D512](../decisions/501-600.md#d512)，播放时画布需要改尺寸，绘制器先用一个 WebGL 2 同步对象检查上一帧的命令。只在设备报告尚未完成时推迟绘制。[播放器](../../apps/client/web/player.mjs)保持待刷新状态，在下一次动画回调重新读尺寸。就绪后才采样音频并请求 Worker 生成画面。暂停、尺寸改回原值、关闭预览和更换绘制器都结束等待。播放中请求当前尺寸时保留上次已提交帧的状态。若布局命令使该请求过期，下次改变尺寸仍要等上一次实际提交的命令。上下文丢失时由浏览器回收对象。

[网页清单](../../apps/client/web/manifest.webmanifest)按 [D492](../decisions/401-500.md#d492) 采用当前目录作为启动地址和作用范围，省略显式安装标识。Service Worker 按作用范围命名缓存。浏览器的 IndexedDB、OPFS 和本地偏好仍以来源为界。

[播放器操作](../../apps/client/web/settings.mjs)与[网页导航](../../apps/client/web/app.mjs)分别处理预览与页面快捷键。按 [D489](../decisions/401-500.md#d489) 区分被覆盖的导航、预览焦点和对话框内的操作。按 [D490](../decisions/401-500.md#d490) 由[时间轴](../../apps/client/web/timeline.mjs)维护可见区间，按钮、键盘和预览选项共用缩放倍率。 按 [D623](../decisions/601-700.md#d623)，焦点在波形滑块上时，根据 `Timeline.dragging` 和键名决定是否交给预览快捷键。方向键和可见区间的首尾定位仍经滑块的 `input` 事件处理。

网页端按 [D493](../decisions/401-500.md#d493) 将[时间轴](../../apps/client/web/timeline.mjs)的读数和原生滑块更新与画布绘制分开。换谱后立即使用新范围，隐藏时跳过绘制。播放时让浏览器选择是否单独合成背景。判定线文字用同一批可见节点，每帧按次序设置文本和样式，移除多余节点。

按 [D658](../decisions/601-700.md#d658)，[网页时间轴](../../apps/client/web/timeline.mjs)在派发定位之前同步更新可见时间和滑块的无障碍文本。拖动时由当前指针保留目标值，结束后恢复跟随播放器。

按 [D718](../decisions/701-800.md#d718)，[时间轴](../../apps/client/web/timeline.mjs)保存按下时的波形左边界和宽度。移动和抬起时比较新旧布局，避免在窗口变化事件到达前用旧坐标重算位置。窗口变化时也主动结束拖动。重算可见时间区间前释放原有指针。

按 [D550](../decisions/501-600.md#d550)，[桌面控制栏](../../apps/client/src/desktop/ui/controls.rs)和网页时间轴按绘制列的左闭右开时间区间查找所有相交的音符统计段，取最大计数与全曲最高计数之比。网页波形按音乐时长换算采样位置，同样保留每列的最高峰。两端都在取整前消除边界换算的浮点误差。

按 [D688](../decisions/601-700.md#d688)，[网页波形](../../apps/client/web/media.mjs)在去除首尾填充和截取可播放部分后跨声道取绝对峰值。按每秒 200 格向上取整，限制到 2,400 至 38,400 格。若实际帧数更少，按帧数分格。显式指定格数的调用不变。

按 [D689](../decisions/601-700.md#d689)，[桌面曲目](../../apps/client/src/desktop/song.rs)提前取出小节线及发生 BPM 变化的时刻。[网页时间轴](../../apps/client/web/timeline.mjs)从当前谱面的 BPM 序列排除初值和相邻重复值。两端用有序时间跳过视口外和间距过小的标记。只筛选绘制项，节拍和步进逻辑保持不变。

按 [D690](../decisions/601-700.md#d690)，[网页播放器绑定](../../apps/client/src/web.rs)在音频长度改变播放范围时随 `audio` 响应返回 `grid`。它与初次说明共用同一套小节线和 BPM 计算。主线程单独记录已接受的标记版本，迟到的定位结果不会回退播放位置。时间轴另记当前缩放所依据的曲尾，按新范围重新居中。

网页端复用一个原生弹窗。按 [D491](../decisions/401-500.md#d491) 用 `onPanelClose` 把试听、导出链接和任务线程的清理绑定到本次打开。正常关闭或在关闭事件前重开都会结束上一轮，弹窗内部切页仍在同一轮。离线页单独保存正在执行的状态查询、下载或移除操作，只有当前仍显示的页面可以写入结果。

[本谱校正面板](../../apps/client/web/settings.mjs)按 [D601](../decisions/601-700.md#d601) 以本次打开的 `chartSession` 为键，在弱映射中记录最后一次提交的值和回退操作。实际写入顺序由曲库队列决定。重开面板会接手待完成的提交，下一次拖动会解除旧的回退操作。只有当前提交失败时才提示。若滑块尚未再次移动，从播放器取最近写入成功的值，更新滑块、读数与合计。

[网页滑块](../../apps/client/web/ui.mjs)按 [D611](../decisions/601-700.md#d611) 把可见数字与 `aria-valuetext` 绑定到同一次更新。标签只包含一个表单控件。载入小数百分比时先允许任意步长，在首次接收输入时恢复整数步长。

[临时提示](../../apps/client/web/ui.mjs)按 [D602](../decisions/601-700.md#d602) 随新消息进入当前模态框，独占底部一行。控件区可单独滚动，让原先聚焦的控件留在可见范围。关闭时由 `onPanelClose` 把同一状态区域移回页面。失败提示的关闭操作只对该条消息有效。

按 [D530](../decisions/501-600.md#d530)，[网页校准](../../apps/client/web/calibration.mjs)分别记录声音、画面、试听当前值和试听建议值四种动作。更新弹窗后按动作恢复焦点，即使两个试听值相同也能区分。短窗布局只在显示跟拍区时生效。活动期间在按键事件中先中止当前一轮，并保留浏览器触发弹窗取消时的处理。

按 [D531](../decisions/501-600.md#d531)，[混音器](../../apps/client/web/media.mjs)只转发当前音频上下文的 `sinkchange`。校准页在会话内监听，撤销声音样本和旧建议，停止有声测试或试听。静音测试可继续。若 Worker 正在将画面样本与失效的声音组合，返回后只用画面样本重新计算。试听与保存前核对本次结果和弹窗状态，关闭后迟到的计算不会重新打开弹窗。

按 [D533](../decisions/501-600.md#d533)，网页校准在用户操作中调用 `AudioContext.resume()`，与当前一轮的中止信号和音乐启动时限一起等待。失败或取消时解除计时与监听，丢弃仍挂起的上下文和预备节点。迟到的恢复不再调度节拍，也不能影响新上下文。校准页在取得试验时钟后才接收跟拍输入。区分启动及计时失败、主动取消和 Worker 评分阶段，只有声音路径故障撤销旧声音测量。

按 [D721](../decisions/701-800.md#d721)，[声音试验时钟](../../apps/client/web/media.mjs)共用循环监视器对 `playbackStats` 的数值检查。每轮闭包只保留最后取得的有效事件数。次数增加时走已有的中断处理，撤销待播的节拍并返回“听节拍”。静音画面一轮不读取音频统计。

[网页媒体](../../apps/client/web/media.mjs)从已选字节生成本地音视频响应体，异步交给媒体元素。独立的图片、音视频和波形故障不会取消整个预览。每次切歌清理旧的对象 URL，迟到的成功和失败都按加载序号丢弃。未下载的样例在服务不可达时由 Service Worker 返回不缓存的空 503，曲库据此提示恢复。

音乐元素先读取原件，收到元数据或结束首次读取尝试后才开始波形分析。首段加载失败时按 [D479](../decisions/401-500.md#d479) 尝试[临时 PCM](../../apps/client/web/pcm.mjs)。用波形结果预估长度，全速率解码后再核对声道、采样率和实际帧数。分块写入交错采样，块间检查预览是否仍持有同一份资源。成功后只替换播放源，原件和波形仍来自所选文件。

按 [D754](../decisions/701-800.md#d754)，网页混音器在音乐的 `play` 事件和同步曲目时都核对当前播放请求。收到 `ended` 时检查元素确实已结束才撤销请求。没有请求的元素不能提供音乐时钟。

按 [D528](../decisions/501-600.md#d528)，[网页混音器](../../apps/client/web/media.mjs)处理 `stalled` 时核对预览代次、元素的 `src` 和浏览器实际读取的 `currentSrc`。只在加载中且没有元数据、没有错误并已暂停时，对仍持有原始字节或等待确认的临时副本各重读一次。重试记录跟随资源，保留音乐但换难度时不会清零。原件仍停滞时先撤去旧来源，再开始波形分析和受限解码。

按 [D535](../decisions/501-600.md#d535)，音乐解码器出错后先撤去播放请求并暂停元素。只对已经读到有效时长、仍持有同一个地址的资源，在下次有音量的播放操作中恢复。若需重新读取文件头，混音器按已知时长判断是否暂停预览时钟。收到元数据时取最新的播放位置，已暂停、到达尾部、换包或等待超时都不会由旧通知触发播放。重试复用波形，不再次生成本机副本。

按 [D544](../decisions/501-600.md#d544)，Worker 从当前原件提取单音轨 MP4 明确裁短的乐曲时长 `musicEnd`。网页混音器按该上限过滤越界的音乐时钟，先截取有效帧再生成波形或临时 WAV。控制器复用播放边界定时器，只停音乐。若输出读数还差最后一小段，按实际倍率最多再等一次、至多 50 ms，并受循环终点约束。

按 [D545](../decisions/501-600.md#d545)，[网页 MP3 时间换算](../../apps/client/web/mp3.mjs)在加载时只查看可选 ID3v2 后的第一个 MPEG Layer III 帧，读取 Xing 或 Info 中的帧数与 LAME 扩展。媒体元素仍含填充时，定位在歌曲时间上加延迟，读播放位置时减去同一延迟。监视器按原始游标读取可用缓冲，再限制在乐曲以内。波形和临时 WAV 各自核对原始长度，按各自的采样率裁剪。

按 [D546](../decisions/501-600.md#d546)，[网页混音器](../../apps/client/web/media.mjs)在获得元数据后监听音乐时长、首批数据、可播放及开始播放事件。首次有效时长到达前还按启动时限退避复查。同一难度只上报发生变化的有效曲长。共用同一音轨的下一张谱仍需单独设置范围，不重复解码波形。

按 [D547](../decisions/501-600.md#d547)，网页 Worker 在[单轨 AAC-LC 编辑](../../crates/video/src/mp4/aac.rs)中核对媒体时基、采样说明、包长和帧数，给出同宽的替换字段。由[本机离线解码](../../apps/client/web/aac.mjs)检验九包合成信号的长度和噪声所在位置。只有确认多跳过一包才替换预览副本里的两个字段。原始素材保留在 Worker，同一播放器复用探测结果。

按 [D548](../decisions/501-600.md#d548)，网页端独立解码 MP3 时用较低采样率下的 1.5 帧容差检查曲长。结果偏短时，从已校验的首帧末尾到声明的音频区末尾重读。只保留字节范围和波形，不长期保留未压缩采样。两份 12 kHz 单精度采样按一份同声道 48 kHz、16 位副本的大小预检。

按 [D549](../decisions/501-600.md#d549)，独立解码恢复了缺失的 MP3 曲尾时，[混音器](../../apps/client/web/media.mjs)在后台按同一预算生成 WAV。准备期间保留原播放路径。暂停并完成定位后切换，新的元数据到达才释放原件的临时 URL。若副本打开失败，恢复原件并记录 `musicShort`。只有可用音乐完全丢失才报告音乐不可用。

按 [D554](../decisions/501-600.md#d554)，波形分析完成且原始时长符合预算时，再检查 [MP3 音频帧](../../apps/client/web/mp3.mjs)的字节边界、采样总数、采样率和实际码率。完整的变码率文件可沿用临时 WAV 切换。波形解码和 48 kHz 解码各自核对时长与填充。正在播放时保留原音乐，末段输出结束的暂停事件也可接手切换。副本打开成功记录 `musicSeekCopy`，失败时保留原件，提示定位可能有偏差并记录 `musicSeekFallback`。

[网页 Worker](../../apps/client/web/worker.mjs) 只在 `select` 时接收可复用的资源路径。若选择的难度在同一用途上引用相同路径，则只回传用途名。其余资源用可转移缓冲区发回页面。混音器持有当前预览的媒体 URL 和波形任务，保留匹配的资源并注销被替换的 URL。重新打开文件使用新 Worker，不能按路径沿用上一份谱包。

网页循环按 [D480](../decisions/401-500.md#d480) 在下一帧以外安排一次边界检查。计时依据是 Worker 处理该命令时使用的主机时间和 `position`。帧和控制请求都通过 `Player::sample` 取得应用校正后的画面位置。跳过一圈或多圈时，用当前圈号重新定位媒体和提示音。取消循环、改变位置、暂停或换歌会使先前的定时器与待返回的读数失效。绘制结果要求重新同步且仍引用原圈时，若该圈在绘制期间已结束，直接触发同样的停播和读时流程。两处共用[循环终点计算](../../apps/client/web/media-clock.mjs)，避免重新定位到过期的 B 点之前。 按 [D525](../decisions/501-600.md#d525) 与定时器共享本圈的截止时间。画面采样后和 Worker 返回后各检查一次。若已到期，先处理边界，跳过当前画面的请求或提交。

按 [D509](../decisions/501-600.md#d509) 分开设置范围与从起点循环两种语义。`Player::set_loop` 只设范围，`Player::begin_loop` 接收两个顺序任意的端点并从较早点开始，暂停时仍暂停。网页端把后者作为一条 `beginLoop` 命令发送到 Worker。标记、关闭与换难度不再排入延后执行的定位。

按 [D585](../decisions/501-600.md#d585)，网页 `Player` 保存最近一次移动的请求，书签在输入时取得这份请求的回执。绝对定位仍可立即标记循环端点。相对步进依赖 Worker 换算，只有在标记这种端点时才让后续命令等到落点确定。发出 `beginLoop` 后即恢复发送，无需等它返回。

按 [D651](../decisions/601-700.md#d651)，[Player](../../apps/client/web/player.mjs)在等待相对步进的循环标记期间，用停声时的播放时钟限制后续排队的操作。直到暂停命令发给 Worker 前，排在它前面的操作共用这个时刻。再次播放和换曲不沿用旧时刻。

按 [D510](../decisions/501-600.md#d510)，音乐定位中遇到新目标时，混音器撤销旧播放请求并暂停音乐。`seeked` 回调仅在 `seeking` 为假且仍有待处理的目标时读取最新状态。普通画面回复不能结束这段等待。新目标与正在定位的位置一致时可以直接沿用本次定位。 按 [D527](../decisions/501-600.md#d527)，目标超出最后一个音乐采样时取消待定位请求，暂停音乐，不向解码器写入等于时长的时间。视频仍按校正位置显示最后一帧。

按 [D587](../decisions/501-600.md#d587)，网页播放器在混音器之前处理尚未结束的连续操作。主线程用请求序号识别过期回复，保留最后一次成功的状态和配套的媒体采样时间。新位置仍在等待时跳过绘制取样和旧音乐的启动通知，防止把旧播放进度送回 Worker。最后一次移动失败时，仍属于本次播放的成功结果可以恢复媒体和时间轴。

[网页混音器](../../apps/client/web/media.mjs)按 [D481](../decisions/401-500.md#d481) 给绘制、控制和循环检查提供同一时钟。等待音乐起播时固定在 Worker 收到的请求时刻。以发起媒体操作后的实际耗时和倍率检查首个位置读数，忽略定位中和明显属于旧位置的读数。恢复时从累计等待中扣除已播放的部分。准备完成与循环到期共用一次播放状态请求，新操作可使这次请求失效。

[网页音频采样](../../apps/client/web/pcm.mjs)按 [D589](../decisions/501-600.md#d589) 让临时 WAV 和练习选段共用一次解码所需的预算及首尾检查。两个端点都找第一个时间戳不早于它的采样，起点包含、终点排除。传给 [Worker](../../apps/client/web/worker.mjs) 的左右声道均为独立的选段副本。保调时 [Wasm 入口](../../apps/client/src/web.rs)逐帧调用 `urg_audio::stretch::Stretch`，两路共用对齐位置，单声道只返回一路。

[网页练习循环](../../apps/client/web/loop-audio.mjs)按 [D590](../decisions/501-600.md#d590) 只保留最后一次选择，等上一次不可中止的解码返回后再处理新选择。改速保调使用独立 Worker，可复用主 Worker 的编译结果，传递失败时走普通加载。取消或结束后销毁音频 Worker。等待限时结束后不会在半圈中途换源。

按 [D593](../decisions/501-600.md#d593)，`LoopAudio` 分开跟踪原速采样和当前倍率的结果。曲目、媒体 Blob、分析结果和起止时间全部相同才复用原速片段。只改倍率时，即使整曲解码还在进行，截取结果也可以交给最新请求。保调 Worker 取得选段副本的所有权。原速片段开始播放后，以 `AudioBuffer` 取代各声道数组，用 `copyFromChannel` 准备下一次保调的输入。

按 [D594](../decisions/501-600.md#d594)，混音器把准备中、待打开与已确认的临时 WAV 分开。收到 `loadedmetadata` 后才把循环来源换成副本。它已包含剪辑与填充修正，`pcmSamples` 从 44 字节文件头之后按选段直接读取，单次最多 65,536 帧。换选段时丢弃过时读取，换同包难度时仍能使用已确认的副本。

按 [D595](../decisions/501-600.md#d595)，保调 Worker 随结果传回当前 Wasm 线性内存容量，只有首次请求附带可共享的已编译模块。一次成功后容量不超过 8 MiB 才进入空闲状态，五秒内同一选段可以再次使用。接手下一项工作时清除空闲定时器。过时的计算仍终止，防止下一次变速被旧请求阻塞。

按 [D603](../decisions/601-700.md#d603)，`Player.suspend` 在等待暂停回复前通知 `Mixer` 释放空闲实例。`LoopAudio` 只解除线程复用，保留选段与缓冲，正在准备的任务完成后仍能提交音频。不可见期间迟到的波形或暂停回复也可能触发准备，同样不再保留空闲线程。取用前用 `performance.now()` 核对到期时间。普通暂停不触发挂起。

按 [D596](../decisions/501-600.md#d596)，[Vorbis 页索引](../../apps/client/web/vorbis.mjs)在分析波形时核对文件头、页序、声道、采样率和末页时间，仅保留页的字节范围与结束采样。截取时校验涉及的原页，取前一页最后一个完整包作重叠输入。把它的结束位置定为零，重写后续页的位置、序号、末页标记与校验。若只选中第一张音频页，额外保留下一页以区分初始重叠与末尾裁剪。解码后的帧数与末页位置相符才按 `[A, B)` 裁剪。过期任务不再发起整曲重试。

按 [D597](../decisions/501-600.md#d597)，[WAV 选段](../../apps/client/web/pcm.mjs)验证 RIFF 和各块长度、奇数字节填充、格式与声道、字节速率、帧宽和时长，保留数据起点与帧数。原始 WAV 把选定的交错字节和新长度的文件头拼成短文件。解码后共用 Vorbis 的帧数校验、取消和回退。应用生成的临时 WAV 用已知的量化比例直接取样。

按 [D598](../decisions/501-600.md#d598)，原始音频就绪时先从将用于波形的字节提取一份有界索引。低采样率解码器与混音器共享同一份索引。早期请求只允许读取可以核对的片段。低采样率结果验证通过后，仍选中相同 Blob 和区间时沿用正在解码、保调或播放的片段。早期请求失败时记录在当前选段上，撤销循环、换文件和关闭预览都会使旧任务失效。

已就绪的短循环按实际缓冲时长和请求的区间长度换算起播偏移与倍率。渲染经过时间作为播放器时钟，跨圈保留音源，视频和提示音仍由主线程按当前圈同步。暂停和跳出循环时保存该时间后停音，暂停状态下仍将媒体元素移到当前位置。监视器显示整段已备好的歌曲秒数，按音频渲染时钟算画面相对音乐的读数。

首段很短时，[D497](../decisions/401-500.md#d497) 复用起播时的请求位置、倍率和时钟基准。定时检查、绘制和到达边界前读取同一时钟。以实际读数加半个检查间隔为上限扣除后续停顿，保留上次已返回的时间为下限。首拍、音乐播放倍率和定位操作均不等待复核。到期或媒体不再适用时撤销定时器。

[网页时钟](../../apps/client/web/media-clock.mjs)按 [D494](../decisions/401-500.md#d494) 保留最近一次修正的位置和未完成的调整量。将绘制请求时刻、音乐位置和视频读数一起采样。Worker 回复到达时，按请求时刻的宿主时间与歌曲位置求目标偏移，扣除等待期间已经完成的调整。只有连续前进的有效读数会改变走时。循环检查按最快可能速度提前唤醒，达到边界才换圈。已按音乐读数定位的视频和提示音从采样时刻起按实际经过秒数估算，避免重复校正。

网页打击音和正解音按 [D487](../decisions/401-500.md#d487) 以未校正的歌曲位置为准。控制响应和绘制共用同一段已排入范围，按倍率折算真实时间，二分找下一次起音。队列只保留一个等待补充的定时器，投影到本段末尾即停止。预滚结束、音乐就绪与跨圈时重新向 Worker 取样。按 [D488](../decisions/401-500.md#d488) 在开始计时前准备首次发声的节点，后续音符仍按需创建。

按 [D686](../decisions/601-700.md#d686)，网页混音器将每个音符的起落包络送入打击音或正解音的增益节点。修改音量同时影响正在播放和提前安排的音符，丢弃或重建音频上下文时一并清理两个节点。校准音使用音乐音量并直接接入输出。

使用短循环音源时，[提示音窗口](../../apps/client/web/loop-audio.mjs)按 [D591](../decisions/501-600.md#d591) 保存已经排到的音频时刻。先二分确定 A 至 B 的音符索引，再用绝对音频时间定位当前窗口。起点和终点的比较共用同一时间公式，避免时间换算的舍入让相邻窗口重复起音。每个窗口允许跨过多圈，无起音时不唤醒。

按 [D534](../decisions/501-600.md#d534)，提示音和校准使用相同的音频恢复时限。挂起期间可连接发声节点，但不调度起音。只保留最近一次队列请求，恢复后用请求以来的实际时间重新投影歌曲位置，并检查音乐是否已经暂停。定位和换圈撤销旧请求，暂停、换谱及自然结束还会取消未完成的启动。提示音启动失败后释放挂起的上下文，音乐元素与画面时钟继续工作。

[网页视频同步](../../apps/client/web/video-sync.mjs)按 [D483](../decisions/401-500.md#d483) 比较同一次请求中的视频读数与校正后的画面时间。连续播放时只调整视频，幅度较大的跳转直接定位。等待音乐、暂停和跨圈时恢复原倍率。定位结束后留出解码时间。按 [D484](../decisions/401-500.md#d484) 将片尾定位到最后一帧内部，视频自行重启时核对当前播放请求。

[网页混音器](../../apps/client/web/media.mjs)按 [D614](../decisions/601-700.md#d614) 保存上次同步采用的视频时长。`durationchange`、`loadeddata`、`canplay` 和 `seeked` 在时长变化后按最新状态重新定位，仅对当前谱面的有效视频生效。时长不可用时取消待确认的画面，暂停视频并保留音乐时钟。

按 [D715](../decisions/701-800.md#d715)，[视频实测](../../apps/client/tests/browser_check.py)使用 Playwright 旁听样谱启动期间的 Worker、请求和页面崩溃事件。只输出阶段、资源类型和相对时间，在控件就绪或异常退出时移除监听器。

按 [D731](../decisions/701-800.md#d731)，[网页 Worker](../../apps/client/web/worker.mjs)通过 WebAssembly 从已有谱包中[读取 WebM 时间戳](../../crates/video/src/webm.rs)。用簇时间加块内有符号偏移，按段的时间单位换成秒。限定单视频轨、已知默认帧时长、单帧块与递增的显示时间，最多检查 524,288 个元素并向页面转移 131,072 个双精度时间戳。超限、遇到未知长度或无法确认时序时整表放弃。复用同一视频时同时复用时间表。[混音器](../../apps/client/web/media.mjs)只调整静音视频的定位目标，暂停时避开相邻帧舍入重叠的部分。到达最后一张图片后保留它，音乐和谱面继续前进。

按 [D732](../decisions/701-800.md#d732)，[网页视频时钟](../../apps/client/web/video-sync.mjs)在起播和跳转时按 WebM 时间表检查长帧。如果目标落在一块的默认时长与下一块的实际时间之间，先暂停视频并在下一张图的时刻恢复。下一块已越过 Rust 给出的画面上界时保持当前帧，回绕后按新位置判断。已在顺播的解码器保留自己的播放时钟。提前到达的画面可以按已核对的块时间确认，仍须等定位完成且媒体时钟到位。

按 [D733](../decisions/701-800.md#d733)，[网页混音器](../../apps/client/web/media.mjs)在视频时长可用的基础上也检查原生画面宽高。只有元数据时先保留曲绘。读到媒体数据但静音视频任一尺寸仍为零时，暂停该元素并报告视频不可用。保留本地来源，在原生尺寸变化或解码就绪时重新检查。可用尺寸之间的变化不引发跳转。

按 [D734](../decisions/701-800.md#d734)，[MP4 时间表](../../crates/video/src/mp4/video.rs)在 Worker 持有的原始文件上读解码时长和合成偏移，用整数时基排序，按剪辑表切出可见画面。同一层最多检查 4,096 个子框，最多 32 条轨，与 WebM 共用 131,072 帧的传输上限。只索引非分片、单视频轨和可确定起点的正常速度单段剪辑。遇到前导空白时，Worker 在视频预览副本中把两段剪辑换成一段等速剪辑和等长补位，播放时单独等待。原始谱包、导出及外部音乐不变。

按 [D740](../decisions/701-800.md#d740)，在有完整单段剪辑和合成偏移表的可变帧率 AVC 中检查解码时长是否跨到下一张图。若确有重叠或最后一个解码时长为零，[预览副本](../../crates/video/src/mp4/video/preview.rs)按相邻显示时间差在原解码顺序重建 `stts` 与 `ctts`，以同一偏移平移合成时间和 `elst` 起点。只在原有空间内替换，保留其他表、压缩帧和块地址。替换范围最多 4 MiB，超出或空间不足时沿用 [D734](../decisions/701-800.md#d734) 的处理。

按 [D735](../decisions/701-800.md#d735)，[网页视频时钟](../../apps/client/web/video-sync.mjs)另查 `visualEnd` 所在的最后一张图。若到终点需要保留的时间超过普通一帧及定位容差，在该图起点暂停并按歌曲时间选择该图。即使预览没有及时绘制下一帧，也用同一计时器处理提前停止、变速校正和循环终点。常规帧间隔沿用连续解码。

按 [D736](../decisions/701-800.md#d736)，[循环画面](../../apps/client/web/loop-pictures.mjs)只接收浏览器通过视频帧回调确认的暂停画面。实际显示后再检查时间、尺寸、可用性和像素。按原图大小留在本页，用画面时间戳选择。播放位置离开区间、切换视频、暂停、尺寸或区间变化时释放。仅少数长帧组成的循环可按歌曲时间逐帧切换。三个回绕后仍缺图，或读回失败时，恢复普通解码，已确认的边界画面仍可复用。

按 [D737](../decisions/701-800.md#d737)，[暂停定位](../../apps/client/web/video-sync.mjs)有完整帧索引时，旧于目标帧起点的回调不能结束等待。先按编辑列表和浏览器两种时钟核对时间，保留微秒边界处的浮点舍入余量。若重试到期时原定位仍在进行，等媒体可用后先检查已有回调，仍缺图时在原帧内重试一次。沿用原来的呈现期限和新请求取消机制。

按 [D552](../decisions/501-600.md#d552)，[混音器](../../apps/client/web/media.mjs)对同一圈的正常画面更新保留媒体的自然结束状态，主动跳转时允许离开结束位置。播放请求完成后再检查一次当前请求和目标，防止浏览器把靠近曲尾的定位改为从头播放。

按 [D553](../decisions/501-600.md#d553)，网页混音器对原生自然曲尾只设一次停音计时。仍在播放时按已接受的音乐时间计算余量，谱面结束时用媒体当前位置检查最后一块。计时期间后续绘制和提示音沿用谱面时钟，重新定位、暂停、音频失败和切歌清除计时。带剪辑的结尾仍由播放器按边界唤醒。

[画面范围](../decisions/401-500.md#d485)同样来自 `Player::sample`。`visual_wait` 是从当前采样开始还应保持画面的歌曲秒数，`visual_end` 是本段最晚的有效时刻。控制响应和绘制结果都携带这两个值。浏览器按倍率换算等待时间，从请求时刻算起。进入循环起点时重新采样，等待音乐起播、关闭视频和暂停时取消视频定时器。视频有临时调速时，在下次可调整的时刻重新核对。按 [D486](../decisions/401-500.md#d486) 在暂停定位后检查浏览器提交的画面，另一次定位或换源会取消先前的等待。 按 [D588](../decisions/501-600.md#d588)，`VideoSync` 仅为正在等待的请求记录提前提交的帧。收到 `seeked`、`loadeddata` 或 `canplay` 时若画面与媒体位置均符合当前目标，取消等待并重新检查可见性。

按 [D592](../decisions/501-600.md#d592)，视频在播放中变速后可能继续提交画面。`VideoSync` 保存上次请求的播放状态。即使手势已暂停媒体，收到 Worker 回执后仍按最终位置定位一次。在收到 `ratechange` 前及随后一个调速间隔内暂停，`VideoSync` 跟踪最后提交的画面，最多多观察 100 毫秒。定位完成且数据可用时才检查媒体位置和画面时间。普通纠正会更换帧回调，沿用最初的超时。调速后若仍在前进，清除调速状态并重开一次本地视频，交由 `loadedmetadata` 读取最新请求。后续播放、定位到其他位置或换源会取消定时器和帧回调。

[构建脚本](../../apps/client/build_web.py)生成固定路径、文件长度和 SHA-256 摘要清单。Service Worker 只处理本应用清单内的资源，导航时去掉片段标识。离线应用、转换工具、许可和示例谱包分组下载。更新时复用内容相同的文件，新版本激活前保留旧版本。此缓存与个人曲库分开管理。

[Service Worker](../../apps/client/service-worker.js)按 [D482](../decisions/401-500.md#d482) 对照本版清单检查缓存响应。下载仍用 Fetch 的完整性校验。命中缓存后，用 Web Crypto 复核正文。处理页面请求时保留原响应的类型和头字段。管理下载时逐个核对文件，将同一份检查结果用于多个分组。下载结束前再次核对取消信号，避免在回读期间已移除的分组显示为就绪。

按 [D599](../decisions/501-600.md#d599) 分开启动文件的 `urg-shell` 键和下载文件的 `urg-cache` 键。旧启动文件按原键校验后复制，激活前不清理旧键。安装时只从下载键推断需要更新的可选文件和样例。手动移除先删除当前副本，等安装结束后再按清单复核残留。两版并存时，页面转交当前版移除的资源地址，待启用版取与本组清单的交集。用户重新使用的模块和新下载用当前键保存。

[离线面板](../../apps/client/web/offline.mjs)按 [D496](../decisions/401-500.md#d496) 区分下载失败原因。收到网络或文件不匹配的错误后，显式重试才调用注册对象的 `update()`，检查超时或失败仍核对原清单。移除操作以注册目录为范围，通过短期 `BroadcastChannel` 通知正在等候检查或安装的页面取消相应分组。浏览器不提供该接口时，只能由 Service Worker 取消已收到的请求。

按 [D777](../decisions/701-800.md#d777) 将两版的移除请求放在同一个 Web Lock 内。后发起的同组下载先等锁释放，随即释放自己的锁，再发给工作线程。缺少锁或无法获取锁时仍执行原操作。已进入锁内的移除失败只报错，不重放。面板监听 `BroadcastChannel` 的变更通知和注册对象的 `updatefound`，同一时间只执行一次清单核对，期间再有变更会丢弃过时结果并重新读取。关闭面板或进入站点存储时取消监听。

[站点存储页](../../apps/client/web/site-storage.mjs)按 [D498](../decisions/401-500.md#d498) 分别读取 Storage Manager 的 `estimate()` 和 `persisted()`，两者互不等待。只在用户操作内调用 `persist()`。同一页面重新打开弹窗时复用尚未完成的请求，异步结果只更新发起查询的控件。未提供接口或查询失败时给出本地说明，不显示浏览器异常正文。

[安装入口](../../apps/client/web/install.mjs)按 [D499](../decisions/401-500.md#d499) 在应用启动时监听 `beforeinstallprompt` 和 `appinstalled`。仅暂存提供 `prompt()` 的请求。用户操作时先取出再调用，兼容从 `userChoice` 返回结果的浏览器。若已收到安装事件，忽略迟到的确认或取消。以独立显示模式或系统报告的独立窗口状态识别主屏幕启动。离线清单随启动页提供相对路径的 SVG、普通 PNG 及可裁剪 PNG。

`Player::sample` 同时给出时间轴与提示音位置 `at` 和舞台、视频、判定显示位置 `visual`。播放时优先采用同一圈、落在当前范围且与播放时钟误差在容限内的媒体位置。否则按播放时钟取样，通知宿主重新同步。画面校正按实际经过的秒数乘以倍率，仅作用于绘制，不能越过当前循环的端点。暂停、逐帧定位和播完后均直接显示指定位置。

[`calibration`](../../apps/client/src/calibration.rs)提供原生端与网页 Worker 共用的拍点和相对校正建议。仅计入实际显示的静音拍点，迟于目标超过 100 ms 的帧跳过，前两拍热身不计。调用 `urg_gameplay::calibration` 最近拍配对，以两轮点击中位数之差抵消相同的输入延迟。单轮绝对偏差中位数超过 50 ms 提醒重测。任一轮少于 6 个有效拍时不给建议。原生端用 `Plan::calibration` 将节拍交给和音乐相同的采样与输出时钟。

`exchange::Request` 为两个客户端提供同一套转换、打包和成品检查。只容纳单张谱面的格式在输入有多个难度时要求界面明确指定一个难度。读取成品时忽略包内原稿，按实际写出的难度 ID 对照时间。Simai 和 ADX 根据写入器分配的槽位对应，URC 核对所有保留的布局。时间比较按起点和终点分别排序，不推断单个音符的一一对应关系。解包用 `ArchiveFiles` 读取原始目录，包含谱面未引用的文件。

客户端在 `wasm32` 下只引入 `urg-wasm` 的 Rust 接口，使用独立的 `WebDocument`、`WebPlayer`、`WebOutput`、`WebArchive` 绑定。按文件选择器提供的名称关联资源，只在文件名唯一时匹配子目录。独立构建 `urg-wasm` 仍默认启用 `bindings`，保留原网页 SDK 接口。

按 [D562](../decisions/501-600.md#d562)，`WebArchive::verify` 用 `ArchiveFiles::verify` 逐项读取到末尾，只返回相对路径和长度。`ArchiveDownloads` 在转换 Worker 里用请求序号区分清单。`WebArchive::copy_to` 复用备份的 `FileSink` 接口，每次回调传递至多 1 MiB 的临时视图，Worker 在回调返回前复制为 `Blob` 片段。条目校验或写入失败时不传回文件。释放旧清单不会影响后来打开的同名归档。

按 [D656](../decisions/601-700.md#d656)，[文件名处理](../../crates/wasm/examples/worker/model.mjs)分开生成标题和压缩包条目的建议名。标题由写出端附加后缀。解包条目先取最后一级，缩短前留出扩展名和必要的保留名前缀空间。读取和显示仍用完整包内路径。

按 [D563](../decisions/501-600.md#d563)，网页端 `trackPicker` 记录选择窗口的来源，`selectChart` 在读取文件、查询曲库或请求样例前分配取消信号。拖放时立即复制文件列表，保留旧曲库所需的附件顺序，另按 UTF-8 顺序整理当前资源。换页或改选会中止样例请求，丢弃无法中止的旧读取结果。播放器只在新场景就绪后替换原 Worker。转换页保留已有任务，等它结束后再核对请求与页面。

`stage::Stage` 复用绘制列表。圆环从折线路径按弧长安排箭头，箭头恰在折线顶点时取相邻非零段的角平分线，原路折返时保留入射方向，避免两端的浮点舍入使箭头突然转动。下落式使用判定线的位置、旋转、透明度、颜色和文字。文字按纯文本交给宿主排版。模拟手指的尾迹按歌曲时刻倒推采样，回退、换谱、切换视图后不依赖上一帧。

客户端核心位于 `apps/client`。按成品读取时使用 `Chart::read_file` 的 `SourcePolicy::AsWritten` 或 `Chart::read_as_written`，保留媒体。编辑和转换工具如需恢复原谱，可单独使用 `Chart::read`。`Player` 持有不可变源文件和当前难度，共用一个 `Transport`。选择新难度前先尝试准备原生视图，失败时原进度、视图、书签和循环均保留。成功时暂停在新谱起点，保留速率，清空当前预览的书签和循环。

转换页按 [D508](../decisions/501-600.md#d508) 分开记录恢复请求和实际读取结果。两端共用 `exchange::Inspection`，从源格式诊断取得恢复成功、记录不匹配或无效。普通读取和所选目录没有原谱时均省略 `restoration`，界面只在主动恢复且读取完成后解释缺项。转换始终使用已核对的文档。

按 [D648](../decisions/601-700.md#d648)，[网页转换页](../../apps/client/web/convert.mjs)保留轨道宽度文本，用 `inputmode="decimal"` 提示移动键盘。提交时与[转换选项](../../crates/wasm/examples/worker/model.mjs)共用 `validLaneWidth`。仅圆环式目标读取该项。无效输入在调用 Worker 前返回表单，修改后清除失效的成品和错误状态。

按 [D649](../decisions/601-700.md#d649)，网页表单把自定义映射保存在 `options.rules`。换策略时清空该对象，写出前才与导出选择合并并按目标玩法过滤。两端采用 `urg_converter::Options` 提供的策略默认值。桌面在切换时调用 `Options::from`，网页省略未覆盖的字段，由 Rust 反序列化时补全。 重绘前直接读取原有“映射细节”面板的展开状态，避免异步 `toggle` 事件晚到。新输入从收起状态开始。

按 [D671](../decisions/601-700.md#d671)，桌面表单保留轨道宽度原文，预设按钮也修改同一字段。构造转换请求时只对圆环式目标解析非空值，检查有限且大于零，其他目标不传宽度。输入法组字和光标操作保留已有成品，修改文字时撤下成品并取消后台预览。

按 [D650](../decisions/601-700.md#d650)，[离线页面检查](../../apps/client/tests/browser_check.py)从同一份静态目录准备完整应用与样例，关闭服务器与浏览器，再从 Service Worker 导航到转换页。[对照脚本](../../apps/client/tests/conversion_case.py)只在测试时运行显式提供的 CLI，校验包内文件、逐项下载和报告，最后从曲库重新打开下载的成品。

按 [D655](../decisions/601-700.md#d655)，[桌面对照](../../apps/client/src/desktop/convert/tests/downloads.rs)与网页共用[输入与 CLI 参数](../../apps/client/tests/conversion.json)。从窗口模型逐项改变表单，经过后台任务写出成品和 JSON，再用新的临时播放器加载磁盘文件。仅在测试进程明确提供 CLI 的绝对路径时比对该程序的输出。

按 [D719](../decisions/701-800.md#d719)，[转换用例](../../apps/client/tests/conversion.json)在桌面窗口模型和离线网页共用同一组源文件与 CLI 参数。桌面从保存的成品读取 `info.yml`，按内谱字节独立识别格式。网页从下载文件重新选谱，核对包、单独下载的解包结果和同名 JSON 内谱。

按 [D722](../decisions/701-800.md#d722)，[离线网页用例](../../apps/client/tests/conversion_case.py)可在完成 CLI 文件比对后，调用本机指定的 [Phira 核对程序](../../tests/player-checks/probes/inspect_pez.rs)。参考时间用相同参数生成的判定线 URC 推算。PBC 按毫秒起点和单精度长按尾端重建配对顺序，另报原始误差。该工具独立于应用和默认 CI。

按 [D723](../decisions/701-800.md#d723)，[官方谱面读取](../../crates/formats/pgr/src/lib.rs)逐属性识别末尾恒值事件的开放终点。URC 在事件之后保持末值，后续导出无须为占位终点另建时间点。

按 [D726](../decisions/701-800.md#d726)，[整曲离屏核对](../../tests/player-checks/unary.py)使用内置 ADX，调用本地 CLI 生成独立的 PEZ 和从官方 JSON 转出的 PBC。额外绘制 PBC 起点时检查 Phira 读出的长按记录。测试皮肤和参考实现独立于分发包。

按 [D741](../decisions/701-800.md#d741)，[外部判定对照](../../tests/player-checks/autoplay.py)只使用本次生成的测试包。URG 从实际内谱构建 `Demo`，按歌曲时间查分。隔离的 Phira 测试程序按同一频率更新判定和场景，读取长按开始和 Perfect 事件。两条路径分别检查所有连击和分数变化，按线、手势、起点和终点核对事件。

按 [D742](../decisions/701-800.md#d742)，PEC 的第一条 `cv` 晚于零拍时，读取端用该瞬时事件的起值表达之前的静止。写出端显式给出零拍的初始流速，保留更早的指令，之后的速度跳变和渐变区间仍用原拍位。

按 [D753](../decisions/701-800.md#d753)，PEC 写出器在渐变流速覆盖的拍段中二分查找第一个变速拍，逐段计算 `cv`。结束拍若有跳变，平均值使用跳变前的流速。

按 [D743](../decisions/701-800.md#d743)，`urg-format-pez` 仅在写入所选难度时计算[成品的时间原点](../compatibility/pez.md#正偏移与零拍首音)。内谱写入器和 RPE 包偏移使用同一份临时数据。CLI、图形界面和 WebAssembly 不各自修改节奏图，嵌入的原稿继续取自原文档。

按 [D744](../decisions/701-800.md#d744)，`urg-converter` 按歌曲可用的时长向前生成星星和 Touch 的准备动作。`urg-urc` 的 `animation::line_intro` 由写入器按目标时钟选用。PEZ 防止零拍判定提前，PBC 和官方 JSON 防止动画被截在零拍。只复制需要调整的难度。原谱、预览和保留原谱的载荷不用导出副本。

按 [D745](../decisions/701-800.md#d745)，`urg-urc` 的 `animation::appearance_lines` 供 PEC 和官方 JSON 按目标容量临时展开不可见的辅助线。原线按引用传递。每段只复制出现时生效的运动和到下次复用前的变化。输出按线号寻址，诊断仍指向原对象。

按 [D560](../decisions/501-600.md#d560)，PEZ 和 ADX 适配器只在选中目录列出 `urg-source.json` 且请求恢复时调用 `source::restore_listed`。取不到原谱字节时报告 `urc.source.invalid`，给出相对于所选目录的文件名。无效原谱不会替换成品的资源声明，也不阻止打包可读取的成品。

按 [D556](../decisions/501-600.md#d556)，`urg-wasm` 以文档相对路径记录缺失与读取失败，附加文件后只清除匹配路径的相应诊断。播放器可使用其余文件。`exchange::Inspection` 避免将已有读取错误的资源再计为缺失，`Request::write` 输出带资源的谱包时，先检查输入的读取错误，再创建用于换玩法的文档。独立网页转换器在同一阶段检查。单独导出谱面时保留诊断。

按 [D558](../decisions/501-600.md#d558)，`urg_format_pez::import_with_missing` 分开返回导入结果与可补选的声明。`Chart::attachment_paths` 用同一套路径判断子目录中的同名冲突。`missing_resources` 包含未补选声明，`info` 和导出仍按实际文档处理。`set_file` 将相应资源和音乐、曲绘关联放进同一次可撤销的编辑。

按 [D559](../decisions/501-600.md#d559)，桌面 `Input`、网页 `WebDocument` 和独立转换器通过 `urg_wasm::Chart::read_file` 传递原文件名。指定格式时直接按该格式解析，自动识别才使用 `detect_named`。文件名只帮助识别无信息文件的 `.pez`，不用于访问磁盘。网页转换 Worker 传 `catalog = false`，避免为曲库计算文件摘要。

每种视图独立准备场景、演示判定和音符索引。目标布局在原谱中缺失时，才用当前难度生成近似映射。用 `View::report` 区分映射和原生视图，切换转换策略时重新计算映射。切回原视图直接使用缓存。图形宿主可用 `frame` 查询单调时钟对应的帧，也可用 `frame_at` 按实际音频输出位置取得帧。没有音乐时仍可预览到末个音符结束后两秒，音频更长时以音频时长为准。

### urg-cli

`song` 把写出的谱面、信息文件和引用资源列成同一份清单（D402）。读取 `.urc`、`.pez` 和 `.adx` 中的资源时使用 `ArchiveFiles::copy_to`，文件夹输出先暂存全部内容，`.pez` 和 `.adx` 直接流入 ZIP 写入器。预演将资源流向 `io::sink()`，同样检查实际读取错误。缺失文件保留警告，已找到但损坏的文件使任务失败。`output` 检查目标和源文件冲突，已有目录保留计划外的文件。

按 [D557](../decisions/501-600.md#d557)，从 `.urc` 生成新 `.urc` 时，`ArchiveFiles::repack` 按输出文档选择路径，解码后的文件名与归档内索引只建立一次对应关系。写入 ZIP 条目前判断资源是否存在，传输过程中检查实际展开长度和校验和。CLI 在目标旁暂存成品，成功后才替换。`check_repack` 在批量试运行中复用相同规则，读取到 `io::sink()`。两者都保留 `pack_with` 的路径、顺序、重复引用和警告语义。

按 [D561](../decisions/501-600.md#d561)，CLI 读取 PEZ 和 ADX 时直接把 ZIP 文件名和按需读取回调交给适配器。`ArchiveFiles::in_folder` 在整包目录安全检查通过后限定曲目目录，保留原条目索引，去掉目录前缀。`read_prefix` 最多取 `media::SNIFF_LENGTH` 字节供类型探测。`Loaded::validate` 对所选归档中每个不同的引用路径读到结尾。`SourceArchive` 保存文件路径、目录和已报告的缺件路径，写出时重新校验目录，避免批量任务长期打开文件。标准输入保留临时压缩包直到本次操作结束。

命令行入口，`urg analyze` 打印 `urg-analyzer` 的分析结果，`urg credits` 打印署名清单和授权提示（`urg_urc::rights`，D179），`urg inspect` 用 `urg-resources`、`urg-plugin` 和 `urg_editor::urt` 检查资源包、插件和模板包（D215），`urg stress` 用 `urg-editor` 生成压力测试谱，`urg frame` 用 `urg-renderer` 把判定线谱面或圆环式谱面的某一时刻画成 SVG 图片（D319、D320），`--mods` 用 `urg_gameplay::mods` 读出视觉 Mod（D321），`--playfield` 先用 `urg-converter` 按与 `urg convert` 相同的设置转换（D322），`urg judge` 用 `urg_gameplay::falling::KeyJudge` 或 `urg_gameplay::ring::KeyJudge` 判定自动演示、`urg_gameplay::replay::humanize` 的拟人输入或记录下来的输入（`judge` 模块，D326），加 `--playfield` 时先用 `urg-converter` 转换，再用转换报告的 `origins`、`merged` 和 `slide_points` 经 `urg_gameplay::cross::source_score` 或 `line_source_score` 按原谱结算（D328），评价、评级和全连的 JSON 名称来自 `urg-gameplay` 的 `name()`，与网页库相同；`urg frame` 加 `--inputs` 或 `--spread` 时在每一帧的时刻之前把输入交给同一种判定，用判定结果和判定器的 `holding()`（按住中的 Hold，圆环式还包括判定替玩家处理的 Touch Hold）画出这一局，判定线谱面的打击特效取 Perfect 和 Good 的音符，圆环式的箭头取 `paths_passed()`（D327）。负责识别输入（URC 文件或文件夹、Simai 文件夹、RPE JSON、PEC、Phigros 官方 JSON、Phira 谱面包或含信息文件的文件夹、AstroDX 谱面包）、收集资源文件（从 `.urc` 压缩包直接读取资源时经 `urg_urc::package::ArchiveFiles`，按与解包相同的解码后文件名查找，D371）、选择输出形式（`.urc`、`.pez`、`.adx`、单个文件或带资源的文件夹）和打印诊断。`batch` 模块在此之上展开通配符、递归查找谱面（或 URC 文件夹、`.urc` 压缩包），逐张校验、转换、打包或解包，汇总每张的结果，按 `--existing` 处理已有输出或同批重名，并支持预演、遇错停止和 Ctrl+C 取消。`naming` 模块解析 `--name` 的输出命名模板，把谱面元数据清理成安全的路径。`update` 模块只在运行 `urg check-update` 时联网，读取 GitHub Releases 的版本列表。`config` 模块读取 TOML 配置文件，把命令行选项、预设和 `[convert]` 逐层合并成转换选项。错误处理用 `anyhow`，库内用 `thiserror`。

## 时间模型

音频时间 = 谱面 `offset` + `TempoMap` 把拍位换算成的秒数。拍位一律用有理数保存，因此 Simai 的 `{12}`、RPE 的 `[x, n, d]` 三元组和 Simai 的秒数时值都能精确往返。判定线的位置、角度和透明度来自浮点源格式，保留为 `f64`。有理数换成 `f64` 时取最接近的值，因此读取时按最短小数换回的有理数再写出，得到同一个浮点数。

## 测试

| 层级 | 位置 |
| --- | --- |
| 单元测试 | 各 crate 的 `src` 内 `#[cfg(test)]` |
| 包内路径 | `tests/tests/archive_paths.rs` 对四种读取器使用同一份 ZIP，核对文件列表、链接、非法路径、名称冲突和写入前检查 |
| URC 版本兼容 | `tests/tests/compat.rs` 核对各格式导入后没有误报，并检查编辑、换序、删除、换线、撤销、重做和打包后保留的未知字段 |
| 跨格式转换 | `crates/converter/tests/cross.rs` |
| 命令行端到端 | `apps/cli/tests/cli.rs`，使用 `tests/samples` 中手写的 CC0 样谱 |
| Schema | `tests/tests/schema.rs`，检查 `schemas/urc/` 与模型一致，样谱和转换结果都符合 Schema；`tests/tests/edit_schema.rs` 检查 `schemas/editor/` 与 `Edit` 一致，用样谱中的音符、判定线和资源构造每一种编辑都符合 Schema，读不了的编辑 Schema 也不接受 |
| 校验 | `tests/tests/validation.rs`，在样谱副本上逐项制造问题，确认 `validate` 报出对应代码并指向出错的对象 |
| 边界情况 | `tests/tests/edge_cases.rs`，覆盖导出时跳过或近似的内容、损坏的判定线与父线、自定义画布、重叠音符和 BPM 为 0 等样谱碰不到的分支 |
| 列表顺序 | `tests/tests/order.rs`，把样谱中应按拍位排序的音符、变速和事件列表打乱（同一拍位的项目保持原有先后），确认每半秒的画面和自动演示的判定与原谱相同，按原格式写出再读回、转换到另一种玩法后也与样谱的结果相同（D351、D352） |
| 解包安全 | `tests/tests/unpack.rs`，确认越出目标文件夹的条目、超出条目数或大小上限的压缩包、缺少 `urc.json` 的压缩包在写入前就被拒绝 |
| 编辑核心 | `crates/editor/src/tests.rs`，撤销与重做、ID 不复用、失败步骤不留痕迹、跨谱面的历史顺序、历史上限、父线与判定线音符、资源与谱面信息；`crates/editor/src/stress.rs` 检查压力测试谱的音符间隔、多押分键、Hold 比例、判定线动作、种子决定结果和超范围设置 |
| 编辑后往返 | `tests/tests/edit_round_trip.rs`，通过 Rust API 或 `urg-editor` 按 ID 改一个 Tap 或判定线音符与事件，撤销再重做后导出读回，修改生效且其余内容（含相邻 Slide、父线、未知字段）不变 |
| 判定线格式写出 | `tests/tests/line_writers.rs`，用 `proptest` 随机生成线性动画、多个事件层和各种音符的判定线谱面，写成 RPE、PEC、官方谱面和 PBC 再读回，确认音符不变，每个属性在每个时刻的值不变（PBC 的数值是 32 位浮点数，允许千分之一的相对误差）；同一批谱面转成圆环式后须通过校验，写成 Simai 和 MA2 再读回没有错误 |
| 圆环格式写出 | `tests/tests/ring_writers.rs`，用 `proptest` 随机生成带 BPM、分音（含按秒的 `{#秒}`）和变速的 Simai 谱面，含各种 Tap、Hold、Touch、伪双押和一到两段、同头一到两轨的星星，星星时值覆盖 Simai 的六种写法，星星头有星星、圆头、渐显和直接出现四种。写成 Simai 再读回须完全相同；写成 MA2 再读回，每个音符的时刻、时长和星星的等待与移动时间不变，MA2 没有的地雷、旋转星星和直接出现的无头星星按写出警告所说的方式比较。MA2 按刻记时，需要取整时各时间的误差不超过取整可能造成的范围，再写一次不再变化；连接星星分不清接在哪条滑动后面时，以写出的警告为准。同一批谱面还转成判定线式（写成 RPE、PEC、官方谱面和 PBC 再读回）、经 RPE 读回后转回圆环式（写成 Simai 和 MA2 再读回），每一步都须通过校验、没有错误 |
| 转换后游玩 | `tests/tests/play_converted.rs`，Simai 谱面转为判定线后按原谱键位判定，原谱不同键位的音符不能互相击打，C 区 Touch 由任意键演奏 |
| 回放 | `tests/tests/replay.rs`，在样谱上用同一组带时间戳的输入按事件驱动和 30、60、144、240、1000 Hz 的固定频率更新判定，核对每个音符的判定一致；按 VISION 的暂停例子检查暂停点按住时 Hold 与未暂停时判定相同、未按住时断开，暂停前的 Tap 不重复计分，记录下的输入重放后得到同样的结果；触屏判定在每份判定线样谱和转换后的圆环式样谱上，拟人触点（另加一组偏离音符的触点）在各种更新方式下判定一致，自动演示触点在 0.5、1、2 倍速下全部 Perfect（D289、D290） |
| 编辑历史 | `crates/editor/tests/history.rs`，用 `proptest` 随机生成多步编辑，每步含增删改圆环音符、判定线及其音符、资源、谱面信息和变速，也含找不到对象的编辑。成功的步骤之后记下谱面，失败的步骤须让谱面和历史保持原样；音符和变速始终按拍位排序。最后逐步撤销，每一步都须回到之前记下的谱面，再逐步重做回到之后的谱面 |
| 文档 | `tests/tests/docs.rs`，扫描项目文档时跳过根目录的私人资料 `temp/`、构建产物和符号链接。检查 Markdown 围栏代码块都标注了语言，相对链接指向的文件存在，`#` 后的锚点对应目标文档中的标题或 `id`；README 和用户手册的英文译本与中文逐节对应，标题层级、段落数、列表项、代码块语言和链接到的仓库文件都相同 |
| 代码风格 | `tests/tests/style.rs`，按贡献指南和 `.editorconfig` 检查手写的代码文件（Rust、JavaScript、TOML、YAML、着色器等，跳过 `target`、`corpus` 和生成的 `schemas`）：UTF-8 无 BOM、LF 换行、无制表符、无行尾空白、文件末尾有换行、每行不超过 120 个字符（按字符计） |
| 健壮性 | `tests/tests/robustness.rs`，用固定种子随机损坏样谱，确认读取、校验、导出和转换都不崩溃，按原格式写出的文件能再读取，文本格式再读写一次结果不变 |
| 模糊测试 | `fuzz/`，`cargo-fuzz` 目标 `simai`、`rpe`、`pec`、`pgr`、`pbc`、`ma2`、`urc`、`pez_info`、`packages`、`bundles`、`judges`、`logs`、`text`、`expressions`、`audio` 和 `scores`，由每周的 Fuzz 工作流运行；`scores` 读取 MajdataPlay 成绩备份，要求导入的成绩都是有限数、重复导入不再添加（D357）；`judges` 对原谱运行圆环式按键判定，对转换成判定线的谱面运行全屏按键判定和触屏判定（D292），要求每个音符恰好判定一次、在输入之间更新不改变结果、回放和自动演示都能判定每个音符；各格式目标还把转换结果在几个时刻画成 SVG，要求其中只有有限数（D341） |
| 性能基准 | `tests/benches/pipeline.rs`，用 `criterion` 测量生成的 20 和 200 小节谱面的 Simai 与各判定线格式读写、两个方向的转换（含每拍都在移动的判定线）、URC JSON 读写与校验、两种玩法的按键判定，以及判定线谱面每帧绘制内容的准备与 60 帧的计算（D295），和全选音符后整体移动一拍、删除并各自撤销（D340）；两种长度相差十倍，耗时也应大致相差十倍 |
