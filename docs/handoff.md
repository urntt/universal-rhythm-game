# Universal Rhythm Game 项目交接

更新于 2026-12-17。**项目进入 M1 开发。** 按 [16.11 正式开发前的准备工作](../VISION.md#正式开发前的准备工作)中暂定的方案 C，URC 0.1 草案与代码同步编写。Cargo Workspace、Simai 与 RPE 适配器、跨玩法转换和命令行工具 `urg` 已经可用，CI 在三个平台上通过。没有可下载的版本。

## 当前状态

| 部分 | 状态 |
| --- | --- |
| [M1 功能范围](../VISION.md#m1-功能范围) | URC 模型与序列化、时间系统、Simai、RPE、资源打包解包、原格式往返、跨玩法转换（严格与尽力）、校验、错误定位、转换报告、CLI 的 `info`、`validate`、`import`、`export`、`convert`、`pack`、`unpack` 均已实现 |
| [M1 验收的四条路径](../VISION.md#m1-验收标准) | 均有自动化测试，见[跨玩法转换](compatibility/conversion.md#验证) |
| 文档 | [URC 0.1 规范草案](specifications/urc/README.md)、[架构概览](architecture/README.md)、[开发指南](development/README.md)、[兼容性清单](compatibility/README.md)、[Simai](compatibility/simai.md)、[RPE](compatibility/rpe.md)、[PEC](compatibility/pec.md)、[Phigros 官方谱面](compatibility/pgr.md)、[Phira 二进制谱面](compatibility/pbc.md)、[MA2](compatibility/ma2.md)、[Phira 谱面包](compatibility/pez.md) 和 [AstroDX 谱面包](compatibility/adx.md)兼容说明 |
| 尚未开始 | 用现有播放器核对导出结果、真实复杂样谱 |
| 其他已完成 | 由模型生成的 [URC JSON Schema](../schemas/urc/urc-0.1.schema.json)和[编辑步骤 JSON Schema](../schemas/editor/edits.schema.json)；固定种子的随机损坏测试（`tests/tests/robustness.rs`）；编辑后往返测试（`tests/tests/edit_round_trip.rs`）；转换后 URC 保留源玩法（D21）；CI 中的 `cargo-llvm-cov` 覆盖率报告；`fuzz/` 中的 `cargo-fuzz` 目标（含谱面包，D61）与每周运行的 Fuzz 工作流；`criterion` 性能基准（D62）；Simai、MA2 和 RPE 写出的属性测试（`tests/tests/ring_writers.rs`、`tests/tests/line_writers.rs`，D63–D65）；编辑历史的属性测试（`crates/editor/tests/history.rs`） |
| M2 已开始的部分 | 判定线式转圆环式的转换选项（D27）；制谱核心 `urg-editor`，按 ID 编辑并提供工程级撤销与重做（D28）；播放控制、时间轴与音符时间 `urg-playback`（D77、D78）；CLI 批量校验与转换（D29）、批量处理时按关卡拆分 AstroDX 压缩包（D60）；WebAssembly 谱面处理库 `urg-wasm`（D30）；HTML 转换报告（D31）；CLI 标准输入输出、Shell 补全与退出码约定（D32）；CLI 配置文件与转换预设（D33）；批量打包解包、通配符与 Ctrl+C 取消（D34）；URC 版本兼容规则与未知字段警告（D35）；批量转换逐张写报告（D36）；兼容性清单与常规功能、复杂特性的暂定划分（D37）；库的可运行示例与 API 文档检查（D38）；玩法优先与表现优先两种转换策略（D39）；预编译 CLI 的构建与草稿发布流程（D40）；批量转换的输出命名模板与改名另存（D41）；RPE 控制曲线读作 URC 的 `controls`（D42）；CLI 手动检查更新（D43）；Phira `.pez` 谱面包读写（D44）；PEC 读取（D45）；Phigros 官方 JSON 读取（D46）；AstroDX `.adx` 谱面包读写（D47）；Phira 二进制谱面 PBC 读取（D48）；maimai MA2 读写（D49）；MajSimai 的 `c` 标记与 `||s` 拍号（D50）；MajSimai Slide Code（D51）；终端查看谱面差异 `urg diff`（D52）；PEC 写出（D53）；Phigros 官方谱面写出（D54）；谱面包随附转换前的 URC 数据（D55）；PBC 写出（D56）；命令行选择 AstroDX 包中的关卡（D57）；WebAssembly 库读取谱面包（D59）、写出带资源的谱面包（D66）、谱面概要（D67）、网页转换示例（D68）、编辑与撤销（D70）；用户手册的[转换示例](user-guide.md#转换示例)和命令行常见问题 |

## 下一步从哪里继续

1. 确认下表的暂定决策。改动较大的条目（如容器形式、Slide 方向、跨玩法映射）需要同步修改代码和规范。
2. 收集真实复杂样谱，确认来源与授权后放入 `tests/samples/`，用 `urg validate` 和往返测试检查，记录结果到 `docs/compatibility/`。
3. 用 Phira 和 MajdataPlay 等现有播放器打开 `urg convert` 的输出，核对时间、位置和动画，其中包括 `--to pbc` 写出的 PBC（D56）。生成输出的命令和逐项核对内容见[播放器实测清单](compatibility/player-checks.md)（D71）。表现优先（D39）的汇聚、旋转和烟花参数沿用旧项目的试玩结果，在 URG 的输出上还没有实测。
4. 处理 Fuzz 工作流发现的崩溃。CI 覆盖率任务在运行页面列出未覆盖的行，目前行覆盖约 96%（区域覆盖约 94%），剩下的主要是溢出和 I/O 失败分支。
5. 根据样谱结果修订 URC 0.1，再讨论 M2 常规功能与复杂特性的界线。
6. MajSimai 的 `c` 标记、`||s` 拍号（D50）和 Slide Code（D51）已经支持。Slide Code 的估算路径需要和 MajdataPlay 的画面逐项比对，判定线与侧圆之间的过渡差别最大。MA2 第 0 小节对应的时间（D49）待用游戏实际数据核实。

## 暂定决策记录

以下决策在用户不在场时按推荐方案先行采用，均可推翻。确认后改为长期约定写入 [VISION.md](../VISION.md)。

| 编号 | 决策 | 理由 |
| --- | --- | --- |
| D1 | 直接推送到 `main`，不开 PR | 单人开发早期，减少流程开销 |
| D2 | 采用开始实现时机的方案 C，接受仓库准备清单和文档拆分建议 | 用代码和样谱尽早检验规范 |
| D3 | 所有 crate 暂不发布（`publish = false`），版本 `0.1.0-alpha.1`，MSRV Rust 1.88，Edition 2024 | M1 是内部版本；1.88 已用 CI 验证 |
| D4 | 拍位、BPM、偏移、时长用 `i128` 有理数，所有运算检查溢出，JSON 中写成字符串 | 保证往返精确，避免浮点漂移 |
| D5 | BPM 表从第 0 拍开始、分段恒定；Simai 的 `[d:n]` 时值记为“固定 BPM 时长” | 与 Simai 语义一致，BPM 变化后时值不变 |
| D6 | Simai 往返比较语义而不是文本，导出使用规范写法 | 原文排版不承载游玩信息，逐字还原代价高 |
| D7 | Slide 方向存绝对方向：`>` 对 1、2、7、8 键为顺时针，对 3 至 6 键为逆时针；`p` 逆时针，`q` 顺时针 | 跨格式时不必再看起点键 |
| D8 | 无法识别的音符保留原文（`raw`），只有同一格式导出时写回 | 不因个别写法丢弃整张谱 |
| D9 | 判定线坐标沿用 RPE 画布单位（1350×900，原点居中，顺时针为正），表现数值保留浮点 | 与主要来源格式一致，降低转换误差 |
| D10 | 源格式的未知字段放进按格式划分的扩展命名空间，导出时写回 | 满足“原始数据可选保留”，兼容新版 RPE |
| D11 | URC 容器：文件夹 + `urc.json`；`.urc` 是同结构的 ZIP；解包防路径穿越、符号链接和超大压缩包 | 便于手工编辑和版本控制，也方便分享 |
| D12 | 诊断使用稳定的点分代码和英文说明，位置可以是文本行列、JSON 路径或对象 ID | 方便脚本处理和以后翻译 |
| D13 | Simai 难度 1 至 7 对应谱面 ID `easy` 至 `original`，原编号、`E` 的位置、未知命令存入扩展字段 | 导出时恢复原编号和未知命令 |
| D14 | Simai 伪双押记录真实时间（每个后续音符晚 1/32 拍）并保存序号 | 跨格式转换时时间正确，导出 Simai 时恢复写法 |
| D15 | RPE 的 `META.song`、`META.background` 成为资源 `music`、`illustration`；Simai 适配器不管资源，CLI 扫描 `track.*`、`bg.*`、`pv.*` | 适配器只处理谱面文本，文件系统交给调用方 |
| D16 | 圆环式转判定线式：一条静止线，8 条轨道，Slide 拆成 Tap 加 Drag，HS 转流速事件。布局参数已由 D23 修订 | M1 只验证流程与报告，手感留待试玩 |
| D17 | 判定线式转圆环式：假音符删除，动画按线报告丢失。选键和音符种类的映射已由 D25 修订 | 同上 |
| D18 | 严格模式遇到“近似”或“丢失”即停止且不写文件，“外观”变化不算 | 严格模式用于确认无损 |
| D19 | GPL 与 AGPL 许可证全文随客户端、服务端代码加入 | 目前没有这两类代码 |
| D20 | CI 用 `cargo-nextest` 运行测试，另跑文档测试；Clippy 警告视为错误 | 遵循测试约定；nextest 不运行文档测试 |
| D21 | 跨玩法转换保留源玩法，URC 输出可同时含两种玩法；`urg convert --to urc --playfield …` 触发转换 | M1 验收要求核对 URC 中保留的原始动画；Simai、RPE 导出只取目标玩法，不受影响 |
| D22 | 覆盖率报告只在 Linux 上生成，不设门槛；`cargo-fuzz` 目标放在主工作区之外，每周一与改动 `fuzz/` 时运行，每个目标 5 分钟 | 遵循“不设硬性门槛”；nightly 与 sanitizer 不影响主构建，也不拖慢每次提交的 CI |
| D23 | 圆环式转判定线式改用旧项目在 Phira 上试玩过的布局：轨道宽 135、判定线 y = -300、音符宽为轨道的 95%、按种类设判定宽度、Touch 悬空在所在轨道上方（A < D < E < B < C）、Slide 沿判定区生成 Drag（不超过 1/8 拍、3/4 轨道一个，每条轨迹最多 256 个）、绝赞加假 Drag 标记。URC 判定线音符新增 `judge_area`，对应 RPE `judgeArea` | 用户允许参考旧项目；旧参数经过六轮试玩，原 M1 映射音符重叠、Slide 断档。标记用假音符，避免装饰改变连击和分数（[愿景](../VISION.md)） |
| D24 | 导出时把超出播放器读取范围的数值对齐到网格：RPE 拍位三元组超出 i32/u32 时对齐到 1/1920 拍，Simai 分音或时值超出 i32 时对齐到 1/384 拍，并报告警告 | Phira 和 MajSimai 遇到超范围数字会报错或静默跳过音符 |
| D25 | 判定线式转圆环式改用旧项目的规则：按判定时的屏幕横坐标选键（判定线动画按 Phira 的规则求值，新增 `urg_urc::animation`），轨道宽按谱面拟合但不窄于 D23 的 135；Flick 转绝赞保护 Tap；相继的 Drag 连成沿外圈的星星、在折返处拆开，前面的 Tap 作星星头；不离开轨道的路径转 Hold，单独的 Drag 转保护 Tap；按键被占用时改用最近的空键，已被按住的按键上的 Drag 不再写出 | 旧规则经过试玩；按沿线位置选键会把移动、旋转的判定线上的音符放错。下限保证圆环式谱面往返后按键不变 |
| D26 | URC 继续以玩法原生数据（圆环式、判定线式）为权威存储；旧项目的通用交互部件（trigger、contact、hold、follow 等）留作 M2–M4 玩法模块的派生交互层参考，不替换存储格式 | 原生数据便于编辑和无损往返；交互层适合判定和跨玩法规则，可以从原生数据推导 |
| D27 | 判定线式转圆环式中有多种合理做法的规则做成选项（选键依据、轨道宽、Drag 和 Flick 的映射），库中为 `Options` 和 `convert_with`，CLI 为 `--lanes`、`--lane-width`、`--drags`、`--flicks`；默认值即 D25 | 对应 VISION 中“自定义转换”策略的第一步；“玩法优先”“表现优先”见 D39 |
| D28 | 制谱核心先做成独立的 `urg-editor` 库：`Project` 持有文档和一条工程级撤销与重做历史，`Edit` 按谱面 ID 和对象 ID 定位，一次 `apply` 为一步，失败时整步回滚；新 ID 在本次编辑中不复用；拍位改变的音符按拍位重新排序 | 对应 VISION“制谱工作台的开发顺序”中 M2 的编辑核心。逆操作由基本操作自动生成，以后加新编辑只需写正向部分。历史的持久化、自动保存和版本对比留到工作台原型时再做 |
| D29 | 批量处理做成 `urg batch validate` 和 `urg batch convert` 两个子命令：递归查找谱面，输出按输入的目录结构放进一个文件夹；已有输出默认算失败，可选跳过或覆盖同名文件（不删除其他文件）；默认遇错继续，`--fail-fast` 停止；`--dry-run` 在内存中导出检查但不写文件；转 RPE 时每张判定线谱面一个文件 | 对应 VISION M2 的“CLI 批量处理”和“CLI 输出控制”。覆盖时不清空文件夹，避免误删用户文件。暂缓：Windows 下自行展开通配符（Unix shell 已展开）、Ctrl+C 时停在两张谱面之间、批量打包解包、配置文件与转换预设、逐张写报告文件 |
| D30 | WebAssembly 库为独立的 `urg-wasm`：本机上是普通 Rust 接口（便于测试），只在 `wasm32` 目标上通过 `wasm-bindgen` 导出 `Chart` 类、`detectFormat` 和 `version`；有结构的结果以 JSON 文本返回；`.urc` 只读 `urc.json`，不处理资源 | 对应 VISION M2 的 WebAssembly 谱面处理库。JSON 文本让接口不依赖 `wasm-bindgen` 的类型映射，以后的 JS / TS SDK 可以在其上封装。CI 用 Node.js 跑冒烟测试。npm 包、带资源打包和 Worker 示例暂缓（后两项已由 D66、D68 补上） |
| D31 | HTML 转换报告由 `urg_converter::html::render` 生成：单个文件，不含脚本和外部资源，英文文本并转义，按丢失、近似、外观分节，跟随浅色或深色外观；CLI 按 `--report` 的扩展名选 HTML 或 JSON，`urg-wasm` 提供 `reportHtml` | 对应 VISION M2“导出 JSON、HTML 报告”。离线可读、可附在反馈里；同一份报告总是得到同一个页面，便于对比。界面语言跟随的本地化留到有翻译框架时再做 |
| D32 | CLI 的输入写成 `-` 时读标准输入，`-o -` 写标准输出（单个谱面文件，资源不写出并警告）；标准输入的 `.urc` 先存入临时文件以便复制资源；`-o -` 与 `--json` 冲突时报错；批量命令不读标准输入。`urg completions <shell>` 用 `clap_complete` 生成补全脚本。退出码：0 成功，1 出错，2 参数有误 | 对应 VISION M2“CLI 集成与维护”。`-` 是命令行工具的通行写法；JSON 结果和谱面混在标准输出里无法解析，所以直接拒绝。“检查更新”见 D43 |
| D33 | 转换设置可写进 TOML 配置文件（`--config` 或 `URG_CONFIG`，不自动搜索）：`[convert]` 为每次转换的默认值，`[presets.<名称>]` 用 `--preset` 选用；优先级为命令行 > 预设 > `[convert]` > 内置默认值；键名与命令行选项相同，未知的键和取值报错 | 对应 VISION M2“CLI 输出控制”中的配置文件和转换预设。TOML 与仓库其他配置一致，便于手写；不自动搜索当前目录或用户目录，避免结果因所在目录不同而悄悄改变。输出文件命名模板见 D41 |
| D34 | 补齐 D29 暂缓的批量功能：`urg batch pack` 只收集含 `urc.json` 的文件夹，`urg batch unpack` 只收集 `.urc` 文件，输出同样按输入的目录结构放置并支持 `--existing`、`--dry-run`、`--fail-fast`；解包覆盖时先解到同一位置的临时文件夹再逐个复制，保留压缩包外的文件；预演解包用新增的 `urg_urc::package::inspect` 做全部检查但不写文件。不存在且含 `*`、`?`、`[` 的输入按通配符展开（`glob`），没有匹配时报错。Ctrl+C（`ctrlc`）在当前谱面完成后停止，退出码 130，再按一次立即退出 | 对应 VISION M2“CLI 批量处理”的打包解包、通配符和任务取消。已存在的路径不当作通配符，避免 `[1].urc` 这类文件名被误解。在谱面之间停止，不会留下写了一半的输出。逐张写报告文件仍暂缓 |
| D35 | URC 版本兼容：次版本只新增可选字段；读取器接受次版本更高的文件并警告 `urc.newer_version`，拒绝主版本不同的文件；读取时用 `urg_urc::compat` 把输入 JSON 与重新写出的文档对比，按 JSON 路径报告 `urc.unknown_field`（最多逐条列出 20 个，其余合并计数），CLI 和 `urg-wasm` 读取 URC 时都会报告；重新保存暂时丢弃未知字段；主版本升级由新读取器负责迁移 | 规范原先要求拒绝次版本更高的文件，与 VISION“尽可能读取已知内容”矛盾，现按 VISION 修正。原来 serde 静默丢弃未知字段，手写拼错的字段名不会有任何提示。`serde_ignored` 测不到音符等嵌套标签枚举里的字段，逐个结构体加 `flatten` 改动面太大，所以用对比 JSON 的方法。保留未知字段留待出现 0.2 时再做，届时才知道需要保留哪些位置 |
| D36 | `urg batch convert --reports html` 或 `--reports json` 在每个输出旁写 `<名称>.report.html` 或 `.report.json`，凡是经过转换器的谱面都写（没有变化时页面写明“Nothing changed.”），预演不写；跳过的谱面不写报告，覆盖时一并覆盖。批量输出名改为在原名后追加扩展名，`a.b.json` 与 `a.c.json` 不再都写成 `a.urc` 而互相冲突 | 补上 D29、D34 暂缓的逐张报告。每张都写，比只在有变化时写更容易预料，也能证明某张谱面确实没有变化。报告放在输出旁边而不是谱面文件夹里，避免混进要分发的谱面包 |
| D37 | 常规功能与复杂特性的暂定划分：决定音符何时何处出现、怎样判定，且大多数谱面都会用到的内容算常规；主要用于演出、只有部分播放器支持或含义随播放器而不同的内容算复杂。按此在[兼容性清单](compatibility/README.md)中逐项列出原格式往返和跨玩法转换的等级。整理时发现 Simai 星星轨迹上的 `c` 标记读取时被丢弃，已改为按轨迹序号存入扩展字段 `ignore_speed_tracks` 并写回；`c` 的含义尚未按 MajSimai 核实，跨玩法转换暂不处理（D50 已按 MajSimai 核实） | 对应 VISION M2 验收标准中的“按格式和版本公开兼容性清单，区分常规功能与复杂特性”，VISION 写明划分仍待讨论。等级来自格式说明、参考播放器源码和自动化测试，还没有用播放器实测，清单中写明了这一点。确认后把划分标准写入 VISION |
| D38 | `urg-core`、`urg-urc`、`urg-converter` 和两个格式适配器的 crate 文档各附一段可运行示例，作为文档测试运行；CI 在 Linux 上用 `RUSTDOCFLAGS=-D warnings` 生成 API 文档，失效的文档内链接会让 CI 失败 | 对应 VISION M2“完整的 API 文档和调用示例”。示例跟着文档测试一起跑，接口改了而示例没改时会直接报错。`urg-editor` 和 `urg-wasm` 原已附示例 |
| D39 | 补齐 VISION 的五种转换策略：`Strategy` 增加 `Gameplay`（玩法优先）和 `Presentation`（表现优先），两者与尽力转换一样只报告不停止，区别在 `Options` 的默认值，由 `Options::from(strategy)` 给出；JSON、配置文件和命令行中没有写的选项取所选策略的默认值，写了的选项优先（即“自定义转换”）。圆环式转判定线式新增 `touches`（`hover`、`line`、`converge`）、`stars`（`plain`、`spin`）、`fireworks`（`none`、`lines`）：玩法优先让 Touch 落在判定线上，表现优先用辅助判定线做 Touch 四面汇聚、星星旋转下落和烟花彩虹线，额外的音符都是假音符，判定数不变。尽力转换与严格转换的结果不变。判定线式转圆环式暂时不受这两种策略影响 | D27 留下的两种策略。旧项目已在 Phira 试玩六轮，确认过汇聚、旋转和烟花的参数，直接沿用比凭空定义更可靠；“表现优先”正对应这些演出，“玩法优先”对应下落式的“Touch 转 Tap”。默认仍是尽力转换，不改变已有输出。圆环式无法表达判定线动画，判定线式转圆环式的两种策略待试玩反馈后再区分 |
| D40 | 预编译 CLI：`release.yml` 为 Linux（musl 静态链接）、Windows（MSVC）和 macOS 的 x86_64 与 ARM64 构建 `urg`，压缩包附两份许可证、简短说明和 `cargo-about` 生成的第三方许可证清单。推送 `cli-v<版本号>` 标签时生成 `SHA256SUMS` 并创建标为预发布的草稿 Release，由维护者检查后手动发布；改动发布相关文件时在 `main` 上只构建不发布 | VISION M2 的“预编译 CLI”。musl 版本不依赖发行版的 glibc 版本；草稿加人工发布避免误推标签就公开版本。尚未推送任何标签，首次发布待维护者决定 |
| D41 | `urg batch convert --name <模板>`（配置键 `name`）给输出命名：`{path}`（默认，保持原目录结构）、`{dir}`、`{stem}`、`{title}`、`{artist}`、`{to}`，`/` 分隔文件夹，`{{` `}}` 为花括号；曲名或曲师为空时用 `{stem}`，元数据中的路径分隔符、Windows 禁用字符和控制字符换成 `_`，首尾空格和句点去掉，结果中的 `.` 和 `..` 文件夹报错。`--existing` 新增 `rename`，在输出已存在或同一批中名称相同时依次试 ` (2)`、` (3)`，报告跟随新名称，预演也按真实运行的结果显示名称。未知占位符在命令行上报参数错误（退出码 2），在配置文件中报出所在行 | 对应 VISION M2“CLI 输出控制”的文件命名和同名冲突处理，补完 D33 暂缓的部分。占位符只取各格式都有的字段，避免依赖某一格式；元数据来自谱面内容，必须清理后才能用作路径，防止写到输出文件夹之外。按曲名命名时同名很常见，所以提供改名另存而不是只能报错 |
| D42 | 判定线新增 `controls`（`alpha`、`position_x`、`size`、`y`、`skew` 五条曲线，点为 `distance`、`value`、`curve`），对应 RPE 的五种 Control 字段。RPE 默认曲线读作空，写出时空曲线还原为默认曲线；读不准的曲线（多余字段、未知缓动）仍原样保留。判定线式转圆环式遇到非默认曲线时报告 `convert.line_controls_lost` | 这些字段原先只作为扩展数据往返，转换时不报告，结果看起来比实际更完整；建成类型化数据后，后续播放器和编辑器可以直接使用。RPE 每条线都写默认曲线，读作空可让 URC 文档不带样板数据。`distance` 的单位和各曲线在 Phira 中的具体效果尚未对照源码核对，规范中只写沿用 RPE 的单位，待播放器实现时确认 |
| D43 | `urg check-update [--channel stable\|preview]` 读取 GitHub Releases 中非草稿的 `cli-v*` 版本，按语义化版本比较；预览版默认看预览渠道，正式版默认只看正式版。只在运行该命令时联网，请求只带 `User-Agent: urg/<版本>`，不自动检查。HTTP 用 `ureq`，TLS 用 rustls 的 ring 后端和系统证书（`rustls-platform-verifier`），以便系统信任的代理也能用 | 完成 VISION M2“CLI 集成与维护”中的检查更新，D40 有了发布渠道。手动触发符合“纯离线模式下应用不主动联网”和隐私约定。ring 在 rustls 中标为弃用只因缺少后量子密钥交换，读取公开版本列表不受影响；aws-lc-rs 在部分发布目标上需要更重的 C 工具链。若以后客户端需要自动检查，另按隐私设置设计 |
| D44 | 新包 `urg-format-pez` 读写 Phira `.pez` 谱面包，也接受含 `info.yml`、`info.txt` 或 `info.csv` 的文件夹。读取顺序、字段默认值、单一顶层文件夹和无信息文件时的推断按 Phira 源码核对；信息文件的 `offset`（秒）与谱面偏移合并，写出时只写在 `chart.json` 中；URC 没有对应字段的信息存入扩展字段 `pez`。包内只支持 RPE 谱面，其他格式拒绝读取。YAML 用 `serde_norway`（与 Phira 的 `serde_yaml` 同为 libyaml，`MIT OR Apache-2.0`）。该包不实现 `ChartFormat`、不做文件读写，解压由新函数 `urg_urc::package::extract` 负责 | VISION 最低兼容目标要求验证 `.pez` 的导入导出、包内格式识别、元数据、偏移和资源引用。偏移合并后播放效果不变，又避免两处偏移在转换中被误读。PEC、官方 JSON 和 PBC 适配器较大，按格式单独做；实测谱面包核对仍待真实样谱 |
| D45 | 新包 `urg-format-pec` 把 PhiEdit 的 PEC 读成判定线谱面，坐标换算为 RPE 单位，之后的转换和写出与 RPE 相同；写出见 D53。命令和数值的含义按 Phira `prpr/src/parse/pec.rs` 核对：偏移提前 0.15 秒、`cv` 除以 5.85、重叠事件按结束拍排序后截断、`#`/`&` 可写在音符同一行、负不透明度原样保留。Phira 整张拒绝的情况（未知命令、参数错误、第一个事件就是动画）改为跳过该行或保持终值并逐项警告。缓动编号借用 `urg-format-rpe` 的表。`.pez` 按 `format` 或谱面内容选择 RPE 或 PEC；CLI、批量查找、`urg-wasm` 和 Fuzz 同步支持 | VISION 的 Phigros 系最低兼容目标包含 PEC，Phira 谱面包里也常见 PEC。写出 PEC 用处较小且会丢失 RPE 的扩展事件，暂缓；按“尽量读出并报告”的原则，坏行不让整张谱面失败 |
| D46 | 新包 `urg-format-pgr` 把 Phigros 官方 JSON（`formatVersion` 1 和 3）读成判定线谱面，坐标换算为 RPE 单位；写出见 D54。字段和数值按 Phira `prpr/src/parse/pgr.rs` 核对：时间为线自身 BPM 的 1/32 拍、版本 1 的打包坐标、旋转取反、流速乘 4.5、Hold 流速固定为 1、`floorPosition` 忽略。谱面 BPM 取第一条线，其他线的时间按 BPM 比例换算，避免 RPE 的 `bpmfactor`（Phira 忽略它）。Phira 整张拒绝的情况改为跳过并逐项警告。`.pez` 的 `format: pgr` 或内容为官方 JSON 时也能读取；CLI、批量查找、`urg-wasm` 和 Fuzz 同步支持 | VISION 的 Phigros 系最低兼容目标包含官方 JSON。写出官方格式需要把 RPE 的缓动、多层事件和父线烘焙成线性事件，工作量较大，暂缓 |
| D47 | 新包 `urg-format-adx` 读写 AstroDX `.adx` 谱面包。包结构按 AstroDX 安装说明：zip 内一个或多个关卡文件夹，每个含 `maidata.txt`、`track.mp3`/`track.ogg`，可选 `bg.*` 和 `pv.mp4`。读取第一个关卡并报告其余关卡（库函数可指定关卡）；写出时只放一个以曲名命名的关卡文件夹，因为说明示例中压缩包包含关卡文件夹。Simai 文件夹的资源命名（`track`、`bg`、`pv`）移到 `urg_format_simai::folder` 统一定义，CLI 的 `cli.missing_music` 改为 `simai.missing_music`；同类资源多于一个时只改名第一个，其余保留原路径并报告 `simai.extra_resource`，避免互相覆盖。合集（`collections`、`manifest.json`）暂不处理 | 九项兼容目标之一；AstroDX 的详细包说明页面需要 JavaScript，没能读到，按安装说明的示例和旧项目的做法确定 |
| D48 | 新包 `urg-format-pbc` 只读 Phira 二进制谱面（`.pbc`）。字节布局按 Phira `prpr/src/bin.rs` 核对，只参考行为。BPM 固定为 60，一拍即一秒；坐标、旋转、不透明度换算为 RPE 单位；流速由音符高度动画反推，线性和 Phira 由流速生成的二次缓动（含截取区间）准确还原，其他缓动用平均流速并报告；缩放、颜色、倾斜、文字和音符控制曲线只保留第一层；音符自身的动画只保留第一个值；`attachUi` 和谱面设置存入扩展字段 `pbc`。格式没有文件头，识别时完整解码且要求正好结束，命令行在其他格式之后才按内容尝试。`.pez` 中的 PBC 改为可读。写出 PBC 不支持（已由 D56 改为支持） | 九项兼容目标之一。PBC 是 Phira 内部缓存的格式，写出它对其他播放器没有用处；需要给 Phira 用时写 RPE 或谱面包即可。样谱由测试中的写入器生成，尚未用 Phira 实际保存的文件核对 |
| D49 | 新包 `urg-format-ma2` 读写 maimai MA2（`.ma2`）。记录的字段顺序参考 MaiConverter（MIT），连接星星和时间换算的行为参考 MaiLib（GPL-2.0，只参考行为）。一小节恒为 4 拍，拍号行不影响时间、存入扩展字段 `ma2` 写回；第 0 小节第 0 刻为第 0 拍（与 MaiLib 一致，MaiConverter 差一小节）；时值按刻记录、随 BPM 变化。读取 1.02–1.05 的记录名，写出 1.04 的记录名；同一刻同一键的 `STR` 作为星星头，`CN` 连接星星并入上一段的轨迹；统计行读取时忽略、写出时不生成；不认识的记录原文保留写回。只有总时长的多段星星按路径长度分配时间。CLI、批量查找（多张圆环式谱面各存一个 `.ma2`）、`urg-wasm` 和 Fuzz 同步支持 | 九项兼容目标中最后一项。两份参考实现在时间原点上不一致，选与 MaiLib 相同的做法，因为它把 MA2 与 Simai 的第一小节对齐；统计行的算法两者也不一致，生成错误的统计不如不写。尚未用游戏实际数据核对 |
| D50 | 按 MajSimai 3.0.1 的 API 文档和 MajdataPlay 的调用方式核对 Simai 语法差异（GPL，只参考行为）。`c` 表示音符不跟随 `<SV*x>` 的星星速度倍率，扩展字段 `ignore_speed` 沿用原名，转换时因为 `<SV*x>` 已丢失而不处理；`\|\|s3/4` 读作拍号，存入谱面扩展字段 `signatures` 并写回，读不出的部分按 4 处理并报告 `simai.invalid_signature`；`E` 后面跳过空白再看是否为数字，与 MajSimai 相同。Slide Code（`1A357K1[2:1]`）留到下一步 | MajSimai 文档写明 `UsingSV` 在没有 `c` 时为真；MajdataPlay 目前不在游玩中使用 SV。拍号只影响编辑器画小节线，写回可以避免往返后丢失；按 MajSimai 的回退值处理，结果与 MajdataPlay 一致 |
| D51 | URC 新增段形状 `code`，用 `steps`（走到 A、B、C 节点，或绕圆 0–9）表示 MajSimai 的 Slide Code。Simai 适配器读写 `1A357K1[2:1]` 这类写法，MajdataPlay 画不出的路径（从圆内的节点进出该圆、相邻两次绕圆方向相反、圆 0 与圆 9 相邻）保留为原文；URC 校验报告 `urc.invalid_path_step` 和 `urc.impossible_path`。几何按切线和圆弧自行计算，判定线与侧圆之间的过渡是估算；MA2 导出按经过的按键写成直线并报告 `ma2.export.slide_code` | 节点位置与圆的大小参考 MajdataPlay 的 SlideGeo 和 MajSimai 文档（GPL，只参考行为，代码自己写）。把命令列表放进形状而不是另加字段，这样不会出现形状与命令不一致的段；代价是 `SlideShape` 和 `SlideSegment` 不再是 `Copy` |
| D52 | 新增 `urg diff <A> <B>` 和库函数 `urg_converter::diff::diff`，在终端逐项列出两份 URC 文档的差异，`--json` 输出同样的条目。忽略对象 ID；曲目信息、资源（按 ID）和扩展字段逐键比较；谱面先按 ID 配对，剩下的按顺序配对；判定线按列表中的位置配对，父线按位置比较；音符在同一位置内按内容（去掉 ID）做多重集合比较，同一拍上删除和新增的音符依次配成“改变”，文本输出只列出改变的字段；数值误差小于 1e-6 视为相同。音符按拍位而不是秒比较。有差异时退出码为 1。WebAssembly 库提供同样的 `chart.diff(other)`（JSON）和 `chart.diffText(other)`（文本） | 对应 VISION M2“在终端查看差异”。跨格式、往返后对象 ID 会重新分配，按 ID 比较会把每个音符都算作改变；按拍位比较能保持精确，BPM 不同的情况较少，并在手册中说明。退出码沿用 `diff` 的习惯，与 D32 中“出错为 1”共用 |
| D53 | `urg-format-pec` 支持写出 PEC，PEC 谱面写出后读回与原谱面一致（`urg diff` 无差异）。数值按读取换算反推；多个事件层相加；x、y 起止不一致时在所有起止拍处切开；只由一个事件覆盖的动画保留缓动编号，其余改为线性；渐变流速改为该段的平均值（距离与线性渐变相同）；拍位最多 6 位小数，写不准时四舍五入。父线、扩展事件、控制曲线和外观属性丢弃，十种 `pec.export.*` 警告每种只报告一次并给出数量。CLI 在输出名以 `.pec` 结尾时写成文件，否则写成含 `chart.pec` 的文件夹；WebAssembly 库的 `export` 同样支持 | VISION 要求验证每种格式的读取和写出，D45 暂缓的写出补上后，PEC 谱面可以原格式往返。PhiEdit 用户可以把 RPE 谱面转为 PEC 继续编辑；父线合并到子线涉及旋转与位置的复合，结果误差较大，先丢弃并报告 |
| D54 | `urg-format-pgr` 支持写出版本 3 的 Phigros 官方谱面。每条线的 `bpm` 都用谱面的第一个 BPM，时间按秒换算为它的 1/32 拍，所以 BPM 变化不改变播放时机；各属性的事件从 `-999999` 覆盖到 `1000000000`（流速从 0 开始），多个事件层相加，在所有起止拍处切开，相同的相邻事件合并；缓动切成 16 段直线；渐变流速取平均值；`floorPosition` 按写出的流速事件重新计算；假音符删除。十一种 `pgr.export.*` 警告每种只报告一次。CLI 批量转换时，PEC 和官方谱面与 RPE 一样每张判定线谱面各写一个文件。PEC 写出用的事件求值 `Track` 移到 `urg_urc::animation`，与 `number_at` 共用一份实现。`tests/tests/line_writers.rs` 用随机生成的谱面验证 PEC 和官方谱面写出再读回后音符和每 1/16 拍的线状态不变；它发现并修复了首个事件处跳变前的取值错误 | VISION 要求验证每种格式的读取和写出。官方格式没有 BPM 变化，按秒换算是唯一能保持时机的做法；16 段在常见的 1–4 拍缓动上误差很小，又不会让文件过大。`floorPosition` 按官方谱面的数值推断（累积流速 × 秒），Phira 不使用它，需用官方游戏核实 |
| D55 | `urg convert` 和 `urg batch convert` 新增 `--keep-source`：写出 `.pez` 或 `.adx` 时在谱面旁放 `urg-source.json`，保存转换前的 URC 文档、写出的谱面文件（`.pez` 为 `chart.json` 和 `info.yml`，`.adx` 为 `maidata.txt`）的 SHA-256，以及 `.pez` 写出的谱面 ID。读取谱面包时，这些文件的哈希都不变就整份恢复原文档（资源路径已改为包内位置，写出的谱面排到最前），报告 `urc.source.restored`；有改动时照常读取包内谱面，报告 `urc.source.outdated`。逻辑在 `urg_urc::source`，两个格式库直接调用，网页端以后也能用。转为其他格式时提示 `cli.source_not_kept`。新增依赖 `sha2` | 对应 VISION“可选保留原始 URC 数据”，默认关闭。VISION 中“外部工具修改后如何识别差异、选择版本或合并”仍待讨论，这里先只做识别：哈希不同时不合并、不让用户选择，只用包内谱面并提示，避免旧数据悄悄覆盖别人的修改。哈希用 VISION 谱面识别中定下的 SHA-256。文件名不用 `urc.json`，否则整个包会被当成 URC。Phira 和 AstroDX 是否忽略多出的文件尚未实测 |
| D56 | `urg-format-pbc` 支持写出 PBC，`--to pbc` 写成 `.pbc` 文件或含 `chart.pbc` 的文件夹，批量转换时每张判定线谱面一个文件，网页端 `export("pbc")` 也可用。写出的值按 Phira 读入 RPE 谱面后生成的数据计算：时间按 BPM 表换算为毫秒；事件层保持为相加的动画段，中间的空层写成 0；跨 BPM 变化的事件在变化处切开，用 Clamped 截取区间保留曲线对应部分；流速换成音符高度，线性变化写成 Phira 自己生成的 quadIn/quadOut 截取区间，曲线流速和截取的贝塞尔切成 16 段直线；Hold 附上结束时的高度。表达不了的内容按八种 `pbc.export.*` 每种报告一次。读取端随之调整：`lineLengthScale` 的默认值改为 Phira 给 RPE 谱面的 4000/1350/6（此前按 1.0），开头与第一个事件起始值相同的稳定段不再读成单独事件。`tests/tests/line_writers.rs` 增加 PBC 的随机往返测试，它发现了两处读取端与 URC 取值规则不一致的地方，已修复 | 推翻 D48 中“写出没有用处”的判断：VISION 的兼容目标要求分别验证每种格式的读写，PBC 写出也能让用户把转换结果直接交给只认缓存格式的工具。按 Phira 读 RPE 的方式生成，保证读回后与 RPE 路径播放一致；16 段与 PGR 写出（D54）一致。尚未用 Phira 实际加载写出的文件 |
| D57 | 命令行用 `--level <文件夹名>` 选择 AstroDX 包里的关卡，适用于 `info`、`validate`、`import` 和 `convert`；`.` 表示包的顶层，末尾 `/` 可省略，不是 AstroDX 包时报错。`urg info` 在包里有多个关卡时列出全部关卡和正在读取的那个（JSON 为 `package_levels`、`package_level`）。直接包含的子文件夹里有 `maidata.txt` 的文件夹按解包后的 `.adx` 读取，修复 `-o` 写成的文件夹读不回来的问题。`diff` 暂不加这个选项；批量处理见 D60 | 选项名沿用 AstroDX 的“关卡”说法，和谱面难度的 Level 字段区分在于输出里写作 Package levels；`diff` 有两个输入，一个选项对应哪个输入不明确，等有需要再定。多关卡的包写出时仍只有一个关卡，往返仍是近似支持 |
| D58 | Simai 谱面在第一个 `(bpm)` 之前就有音符时，这些音符按 `&wholebpm` 的数值计，`&wholebpm` 没有或不是正数时仍按 120，并照常报告 `simai.missing_bpm`。以前只有整段没有 `(bpm)` 的难度才用 `&wholebpm`，有音符的难度一律按 120，两处规则不一致 | `&wholebpm` 是整首歌的 BPM，比固定的 120 更接近作者本意；补测试时发现这处不一致。MajdataPlay 对这种写法的处理还没有核对 |
| D59 | `urg-wasm` 读取 Phira（`.pez`）和 AstroDX（`.adx`）谱面包：`detectFormat` 返回 `pez`、`adx`，`Chart.read` 的第三个参数选 AstroDX 关卡，`chart.packageRoot` 和 `chart.levels()` 说明谱面在包里的位置。只读谱面和信息文件，资源留给网页从压缩包取；这两种包暂不写出，`export` 报错（已由 D66 改为随谱面读入资源并支持写出）。为此 `urg_urc::package` 新增 `ArchiveFiles`，按与 `extract` 相同的检查逐个读取内存中压缩包的文件 | 网页转换工具最常见的输入就是谱面包；没有资源的谱面包无法游玩，写出等网页能把资源交给库时再做 |
| D60 | `urg batch` 把有多个关卡的 `.adx` 压缩包拆成每个关卡一项，输出名为包名下的关卡文件夹名（如 `collection/Second`，顶层关卡沿用包名），进度行写 `(level Second/)`，`--json` 结果的每项多一个 `level` 字段。只有一个关卡的包不变 | 解包后的文件夹在批量查找时本来就逐个关卡处理，压缩包应当一致；按关卡文件夹命名不会和其他输出重名 |
| D61 | 新增模糊测试目标 `packages`：把任意字节当作压缩包，依次按 URC 归档、Phira 谱面包和 AstroDX 谱面包（每个关卡）读取，再走完共用的校验、导出和转换。解包上限收紧到 256 个文件、单个 1 MiB、合计 8 MiB；种子由 CI 用样谱现场写出 `.adx`、`.pez` 和 `.urc` | 谱面包是用户最常直接打开的文件，压缩包结构、路径检查和关卡查找此前只有单元测试；收紧上限让压缩炸弹在模糊测试内存上限内被拒绝，而不是误报为内存不足 |
| D62 | 新增 `criterion` 性能基准 `tests/benches/pipeline.rs`，覆盖读写、双向转换和 URC JSON。基准发现两处耗时随谱面变长成倍增加，已从根本上修复：`TempoMap` 每次换算都把之前的每段 BPM 累加一遍，现在构造时算好每段的起始时间，查找改为二分；判定线式转圆环式时，查找空闲按键和星星头要扫描已放置的全部音符，现在按时间排序后二分查找；计算判定线位置的 `Poser` 每个音符都重新排序该线的全部事件，现在创建时排好一次。800 小节、每 8 小节变一次 BPM 的生成谱面，圆环式转判定线式从约 0.96 秒降到约 0.3 秒，判定线式转圆环式从约 4.3 秒降到约 0.05 秒；两条判定线每拍都移动的 800 小节 RPE 谱面转圆环式从约 3.2 秒降到约 0.06 秒。输出不变 | AGENTS.md 要求用 `criterion` 测量算法耗时；真实谱面多在 1000 个音符左右，此前不明显，但长谱、BPM 变化频繁的谱面和批量处理会被放大。基准只比较同一台机器上的提交，不设耗时门槛 |
| D63 | 统一星星时长的起算点：`wait` 从星星头算起，`duration` 从开始移动（星星头加等待）算起，`per_segment` 的每段从上一段结束处算起。`SlideDuration::total_seconds` 改为按这个约定计算并逐段接续，新增 `SlideTrack::seconds` 一并返回等待和移动的秒数；圆环式转判定线式、`urg info` 和 Simai 写出的后续段改用它，规范写明这一约定 | 原先 MA2 读写、判定线式转圆环式和 Simai 写出的第一段从开始移动处算，`total_seconds` 与 `urg info` 却从星星头算，两者在星星头和移动之间有 BPM 变化时结果不同。属性测试把 Simai 谱面写成 MA2 再读回时发现了这处不一致；从开始移动处算与 MA2 的刻记法和 Simai 的写法一致 |
| D64 | MA2 写出时，若连接星星开始的刻和键上另有一段滑动结束，报告 `ma2.export.ambiguous_connection`。MA2 不记录连接星星接在哪条滑动后面，这种情况下读取方可能把后续段接到另一条滑动上 | 属性测试找到的格式本身的歧义，无法靠改写法消除；按其他导出损失的惯例给出警告，不改动谱面 |
| D65 | Simai 写出时，两个时间之间的间隔只能用比 1/384 拍更细的分音写准、又需要超过 64 个逗号时，与超出 MajSimai 范围的数一样取到最近的 1/384 拍并报告 `simai.export.rounded` | 属性测试把 Simai 谱面转成判定线、经 RPE 读回再转成圆环式时，拍位的分母可达上百万，原样写出要上百万个逗号，超过上限后整张谱面写不出。只在分音过细且间隔很长时取整，短间隔仍按原分音准确写出 |
| D66 | `urg-wasm` 写出带资源的谱面包：读取 `.pez`、`.adx` 和 `.urc` 压缩包时把文档列出的资源文件一并读入（缺少的报告 `wasm.missing_resource`），转换后的谱面沿用；`chart.setFile`、`chart.removeFile` 和 `chart.files()` 让网页交给库或去掉资源文件，文档中没有资源用该路径时，`track.*`、`bg.*`、`pv.*` 按 Simai 歌曲文件夹的约定加为资源，其他路径报错；`export("pez")`、`export("adx")` 按 CLI 的布局写出谱面包，`chart.pack()` 写出 `.urc`，`chart.exportWithSource` 与 `--keep-source`（D55）一样随包存入转换前的谱面。`urg_urc::package` 为此新增 `pack_with`（从函数取资源）和 `write_entries`。修订 D59 中“暂不写出” | 网页转换工具最常见的用途是谱面包互转（如 `.adx` 转 `.pez`），没有资源的谱面包无法游玩。资源由库持有，网页不必自己从压缩包取出再放回；只认 Simai 的三种文件名，避免猜测其他格式的资源种类 |
| D67 | `urg info` 的谱面概要从 CLI 移到库中的 `urg_urc::summary`（`document_info`、`render`），`urg-wasm` 新增 `chart.info()`，返回与 `urg info --json` 相同的 JSON；AstroDX 包的关卡同样以 `.` 表示顶层。CLI 的输出不变 | 网页转换工具在转换前需要显示谱面概要；放进库中，两端结果一致，不必在 JavaScript 里重写计数规则。概要只依赖 URC 模型，所以放在 `urg-urc` 而不是转换器 |
| D68 | 新增网页转换示例 `crates/wasm/examples/worker`：静态页面加模块 Web Worker，不依赖框架和打包工具；处理逻辑放在 `convert.mjs`，请求和应答是可复制的普通对象，用完即释放 `wasm-bindgen` 对象；CI 冒烟测试在 Node.js 中直接调用它。浏览器中的自动测试暂缓 | 补齐 D30 暂缓的 Worker 示例，作为 M3 图形化转换工具和 JavaScript SDK 的起点。把逻辑和 Worker 分开，无需浏览器也能在 CI 中验证；浏览器测试需要额外安装浏览器，暂不引入 |
| D69 | `urg-wasm` 读取压缩包时用自己的上限 `LIMITS`：最多 10000 个文件，单个解压后 512 MiB，合计 1 GiB；CLI 仍用默认的 1 GiB 与 4 GiB | WebAssembly 最多 4 GiB 内存，浏览器常给得更少，压缩包本身和读出的资源（D66）都在其中。按默认上限，一个小小的压缩炸弹就能让模块因内存耗尽而中止，整个页面的库随之失效；收紧后改为普通的错误。上限覆盖带视频的谱面包 |
| D70 | `urg-wasm` 的 `Chart` 改为持有 `urg_editor::Project`：新增 `chart.edit(label, edits)`（JSON 形式的 `Edit` 列表）、`undo()`、`redo()` 和 `history()`；`setFile` 新增资源时也记为可撤销的一步。`urg-editor` 补上 `SetResource`、`RemoveResource`、`SetChartInfo`（名称、等级、谱师和所用资源）和 `SetSpeedChanges`（圆环式变速），谱面只能指向已有资源，被使用的资源不能删除 | 对应 VISION M2 的 Web SDK 与“编辑核心”，为 M3 网页工作台原型准备。复用编辑核心而不是在网页库里另写一套修改接口，撤销规则只有一份。`Edit` 原本就能序列化，JSON 形式与 Rust 类型一一对应。资源、谱面信息和变速原先无法通过编辑核心修改，网页添加音频时必须绕过历史，现在补齐；资源少，整表替换作为逆操作足够简单。文件内容不进历史，避免撤销时复制大文件 |
| D71 | 新增[播放器实测清单](compatibility/player-checks.md)：用样谱加静音音频生成原格式往返、三种跨玩法策略和其他判定线格式的输出，按判定线式、圆环式和跨玩法列出核对项目，结果写回兼容说明 | 播放器实测只能由维护者完成，事先写好命令和检查项可以缩短这一步，也让结果可比较。命令已在干净的目录中运行验证 |
| D72 | WebAssembly 库用专门的构建配置 `wasm-release`（继承 `release`，`opt-level = "s"`、`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`）；CLI 的发布构建不变。CI 在运行摘要中记录 `.wasm` 的大小 | 网页每次打开都要下载这个文件。实测 gzip 后由约 1.12 MB 降到约 0.88 MB；`opt-level = "z"` 没有更小，`3` 加 LTO 只到 1.05 MB。按体积优化可能稍慢，尚未在浏览器中测量，谱面处理的计算量一般不大。记录大小便于以后发现体积突然变大 |
| D73 | 编辑步骤的 JSON Schema 由 `urg-editor` 的 `Edit` 生成（`schema` 功能），放在 `schemas/editor/edits.schema.json`，描述 `Edit` 列表并内嵌所需的 URC 定义；文件名不带版本号，随 `urg-editor` 的版本变化 | 网页和脚本调用 `chart.edit` 时可以先校验或生成类型；编辑接口还在 alpha，单独编号版本为时过早。URC 本身的 Schema 仍按格式版本命名 |
| D74 | Simai 中没有闭合的 `[` 在下一个逗号处结束，报告 `simai.unclosed_bracket` 警告；原先一直读到 `]` 或文件末尾 | 时值里不会出现逗号。原先少写一个 `]` 会把后面整张谱面吞进一个原文音符，写出后逗号也被吞进去，每次读写原文都变长。Fuzz 新加的“写出后再读写结果不变”检查发现了这个问题 |
| D75 | Simai 的 `||` 注释存入扩展字段 `comments`（拍位和内容），写出时在该拍位前另起一行写回；原先除 `||s` 拍号外都丢弃 | 谱师常在注释里标段落和备忘，导入、编辑后再写出不应丢失。按拍位而非原文位置保存，与 D6“比较语义”一致，编辑移动音符后注释仍在原拍位 |
| D76 | `Rational::to_f64` 改为正确舍入（最接近的 `f64`，平局取偶数），原先整数部分加上浮点除法的余数，会两次舍入 | 浮点格式写出偏移和时间时先换成 `f64`，再由读取端的最短小数换回有理数。只有正确舍入才能保证读回的值再写出时末位不变。Fuzz 发现 RPE 的偏移每次读写末位都在变 |
| D77 | 新建 `urg-playback`（`crates/playback`）：`Transport` 管播放、暂停、定位、倍率、A–B 循环和歌曲长度，`Timeline` 管秒、拍、小节的换算和按秒、拍、小节、帧移动。位置用 `f64` 秒，由宿主传入当前时间；循环中越过终点回到起点并计圈；变化时已越过终点的位置继续播放；播放到末尾停住，再播放从循环起点或开头开始；小节默认 4 拍 | 对应 VISION M3“播放与时间轴”和“定位与同步”验收：位置总从最近一次变化算出，连续播放与直接定位一致，且不依赖图形和音频，可在 CLI 测试和网页中复用。音频时钟本身是浮点数，播放位置用 `f64`；拍线和小节线用有理数算出，保证落点稳定。URC 0.1 没有拍号，加入拍号需要修订规范，暂由调用方指定每小节拍数 |
| D78 | `urg-playback` 的 `NoteIndex` 给出每个音符的起止时间（歌曲秒数）：Tap 和 Touch 起止相同，Hold 到结束，Slide 到最后一条路径走完；原文音符不列入；判定线的假音符列入但标为不判定。按时间段查询包括仍在持续的长条；密度曲线只数判定音符的开始 | VISION 的播放器示例“长按从第 8 秒到第 12 秒，拖到第 10 秒应看到剩余两秒”和“音符密度曲线”。无状态的查询让定位与连续播放天然一致，画面和判定可以共用。何时出现在屏幕上取决于流速和玩法，留给渲染决定，这里只给判定时刻 |

## 参考项目

用户允许参考以下项目（2026-12-16）。对照结果和后续计划：

- [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart)：作者的旧 TypeScript 项目，未附许可证，可参考。圆环式转判定线式的布局已按其实测参数修订（D23）。判定线式转圆环式的规则也已移植（D25）。其通用中间表示（trigger、contact、release、hold、follow 等交互部件）不取代 URC 的玩法原生存储，留作 M2–M4 玩法模块的派生交互层参考（D26）；其“等价”保真级别可在转换报告中考虑。
- [mai-falling-mode](https://github.com/urntt/mai-falling-mode)：作者为 MajdataPlay 写的 Falling Mode 的干净代码（`new-files/`），未附许可证。`patches/` 是对 GPL 文件的修改，不参考。`docs/FALLING-MODE.md` 的 Touch 高度顺序与 D23 一致；按 Slide 判定点判定、按位置比例评级等规则留给以后的下落式玩法模块。
- [MajdataPlay](https://github.com/urntt/MajdataPlay) 与 Phira：GPL-3.0，只参考行为，不复制代码。Phira 的偏移、旋转、父线和判定宽度已核对并写入 [RPE 兼容说明](compatibility/rpe.md#与-phira-行为的对照)。
- 汇聚型 Touch、星星头旋转和烟花彩虹线已作为表现优先的演出选项实现（D39），参数沿用旧项目的试玩结果，尚未在 URG 的输出上实测。路径中途的缓动形状仍按直线处理，见[跨玩法转换](compatibility/conversion.md#暂缓的布局)。

## 需要用户处理

- 在 GitHub 仓库设置中开启 Discussions（需要管理员权限）。
- 逐项确认上面的暂定决策。
- 提供或指定可以使用的真实样谱及其授权。

## 工作区与交接

- 本次交接时 Git 已初始化。接手时用 `git status --short --branch` 和 `git remote` 核对最新状态。已有提交时再用 `git log -1` 查看最近的变更。
- 根目录 `temp/` 存放私人参考资料，已通过 `.gitignore` 排除。手动打包或上传文件夹时也应排除该目录。继续设计所需的结论见 [VISION.md](../VISION.md)，无需读取私人记录。
- 按[贡献指南](../AGENTS.md)维护文档。确认后的长期决策写入 [VISION.md](../VISION.md)，在本页更新讨论位置、待确认事项和下一步。README 和用户手册的中英文内容各自保存在同一文件中。
