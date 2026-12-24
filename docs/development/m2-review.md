# M2 工具链预览版验收记录

2026-12-24，基线 `f2100f2` 加本轮修复。CLI、格式库和 `urg-wasm` 仍为 `0.1.0-alpha.1`，URC 为 0.1 草案。**三个桌面平台的本地构建和核心转换路径已通过，可准备预览候选版。尚未完成公开分发。**

## 按 VISION 验收

范围取自 [M2 工具链公开预览](../../VISION.md#m2-工具链公开预览)、[M2 验收标准](../../VISION.md#m2-验收标准)和[编辑核心的开发顺序](../../VISION.md#制谱工作台的开发顺序)。复杂特性按 [D453](../decisions/401-500.md#d453) 分类。下表中的“通过”仅指列出的验证范围。

| 要求 | 结果与证据 |
| --- | --- |
| URC 规范、Schema、参考实现和版本兼容 | 通过。[规范](../specifications/urc/README.md)、[Schema 一致性](../../tests/tests/schema.rs)、[兼容性测试](../../tests/tests/compat.rs)覆盖新版提示、未知字段保留、修改和换序。无独立 ID 的嵌套项仍受[对应规则](../specifications/urc/README.md#编辑后如何对应未知字段)限制。 |
| Simai 常规功能 | [常规行](../compatibility/README.md#simai)的原格式语义往返通过。覆盖元数据、难度偏移、BPM、分拍、同时与伪同时、Tap、Hold、Touch、Touch Hold、Slide、绝赞和 EX。手写样谱往返 `urg diff` 无差异。《Unary》五个难度另有[零容差时间检查](../../apps/cli/tests/cli/unary.rs)。 |
| RPE 常规功能 | [常规行](../compatibility/README.md#rpe)的原格式语义往返通过。覆盖 META、BPM 和拍位、四种音符及属性、假音符、父线、事件层、缓动和贝塞尔曲线。手写样谱往返无差异。带小数毫秒的偏移和超出写出精度的 BPM 见[编码限制](../compatibility/rpe.md#诊断代码)。 |
| 复杂特性保留与定位 | 有已知差异。Simai 的多行命令、注释、未解析音符及 RPE 的附加字段有保留测试。Slide 转 Drag、判定线动画丢失等按[转换规则](../compatibility/conversion.md)报告。外部播放器的复杂演出仍需实测。 |
| 编辑后往返 | 通过。[编辑测试](../../tests/tests/edit_round_trip.rs)核对按 ID 改动、撤销、重做、相邻滑条和其他判定线。[独立项目](../../tools/rust_consumer.rs)另从归档调用编辑与转换 API。 |
| 严格、尽力、玩法优先、表现优先、自定义 | 通过。自定义沿用[策略默认值](../compatibility/conversion.md#策略)并逐项覆盖。用《Unary》双向检查，见下表。严格模式同时检查映射和最终编码。 |
| 终端、JSON、HTML 报告 | 通过。[回归](../../apps/cli/tests/cli/preview.rs)核对逐项代码、源位置、分级计数、跨难度合并和旧文件保护。文件诊断与玩法变化分别统计。[HTML](../../crates/converter/src/html.rs)和[分享报告](../../crates/converter/src/file_report.rs)另测转义和脱敏。 |
| 批量转换、校验、打包与解包 | 通过。[批量实现及单测](../../apps/cli/src/batch.rs)和[CLI 集成测试](../../apps/cli/tests/cli.rs)覆盖递归扫描、通配符、进度、继续处理与首错停止。Linux 实跑 80 项校验，看到进度后发送一次 SIGINT，2 项完成、78 项未运行，退出码 130。 |
| 配置、命名、输出与冲突 | 通过。[配置](../../apps/cli/src/config.rs)按默认值、配置文件、预设、参数逐层覆盖。[命名模板](../../apps/cli/src/naming.rs)和 CLI 测试覆盖输出目录、重名报错、跳过、改名、覆盖及报告冲突。预演检查输出并显示具体变化。 |
| 标准流、机器可读结果、退出码 | 通过。两种手写样谱经 URC 归档管道双向转换后从标准输入校验通过。成功、失败、参数错误和取消分别为 0、1、2、130。严格失败无谱面字节输出，JSON 保留错误代码和可用位置。 |
| Shell 补全、版本与更新检查 | 通过。Bash、Elvish、Fish、PowerShell 和 Zsh 脚本均能生成。实际查询 Stable 和 Preview 均无已发布版本。[模拟分页测试](../../apps/cli/src/update.rs)覆盖版本筛选、超时预算及失败响应。 |
| 双语安装、手册、示例、FAQ 和 API | 通过。[README](../../README.md)、[用户手册](../user-guide.md)、[开发指南](README.md)有链接和译本结构检查。API 文档按警告即错误生成，文档示例可运行。安装验证使用本地候选产物。 |
| 独立 Rust 库 | 30 个库通过[离线归档消费测试](README.md#验证独立-rust-库)。为验证尚未上架的库间依赖，测试项目用本地解包目录替代注册表来源。工作区仍为 `publish = false`。 |
| 第三方网页可调用的 WebAssembly 库 | 本地包通过。Node.js 22、Web Worker、TypeScript DOM 和 WebWorker 类型检查通过。用临时网页从本机 HTTP 服务导入打包后的 JS 和 Wasm，在 Chrome 159、Edge 159 无界面模式核对严格失败、PEZ 读回和统计。[npm 预览包](../../crates/wasm/release/README.md)仍标记为私有。 |
| Windows、Linux、macOS 预编译 CLI | 三个架构已解包运行，另三个目标通过交叉编译检查，待验证实际发布包。尚未创建标签或发布 Release。 |

## Unary 双向实测

使用[官方成品包](../../assets/songs/unary/README.md)。ADX 只选 Re:Master，PEZ 选择其唯一难度。严格模式预期在不精确的第一处停止。其余行给出转换报告的源对象数和目标对象数，包含辅助演出对象，不能直接当作判定音符数。

| 策略 | ADX → PEZ | PEZ → ADX |
| --- | --- | --- |
| 严格 | 停在 `convert.touch_to_line_note` | 停在 `convert.line_animation_lost` |
| 尽力 | 1,022 → 1,833 | 1,024 → 932 |
| 玩法优先 | 1,022 → 1,833 | 1,024 → 932 |
| 表现优先 | 1,022 → 2,004 | 1,024 → 932 |
| 自定义 | `--touches line --breaks flick`，1,022 → 1,770 | `--drags tap --flicks tap`，1,024 → 1,024 |

八份成品均通过 `validate --as-written`。按难度 ID 比较，`--keep-source` 恢复的各谱面内容哈希与原包一致。两份原包分别导入、解包、重新打包后也保持内容哈希。PEZ 恢复时会把选中的难度排在前面。

## 构建和回归

| 环境 | 本轮结果 |
| --- | --- |
| Windows x64 | Rust 1.100.1，Nextest 1,876 项和文档测试 165 项通过。工作区格式、Clippy、Wasm Clippy、API 文档和流水线基准冒烟通过。用最低支持的 Rust 1.88.0 执行 `cargo check --workspace --all-targets --locked --offline` 也通过。 |
| Linux x64（WSL）、macOS arm64（Mac mini） | Rust 1.100.1，分别用 `cargo test --workspace` 运行 2,045 项，含文档示例和平台特定测试。 |
| Windows arm64、Linux arm64 musl、macOS x64 | 在 Windows x64 上用 Rust 1.88.0 和 Zig 0.14.1 提供的 Clang 交叉检查 `urg-cli`，三个目标的 `cargo check --release` 均通过。未链接或运行这三个目标的程序。 |
| 发布包 | Windows x64 MSVC、Linux x64 musl、macOS arm64 的打包测试各 12 项通过。每端实际解压运行，校验《Unary》两包并通过 34 项[离线核对包测试](../../tests/player-checks/test_build.py)。macOS 首次打包因 LLVM 动态库缺失被路径检查拦下，补齐组件后重新构建通过。 |
| 网页与 SDK | Wasm 冒烟、34 项 Node 测试、网页示例和 SDK 打包各 5 项 Python 测试通过，临时 npm 消费项目离线安装通过。 |

## 公开前仍需完成

1. 按[独立版本策略](../../VISION.md#版本管理与兼容策略)确定要公开的库、版本及渠道，同步依赖版本。验证包名和权限，按发布范围处理保护开关。本轮没有向 crates.io、npm 或 GitHub Releases 上传产物。
2. 在最终提交上运行 CI（含 Linux 最低 Rust 版本检查）和[发布工作流](../../.github/workflows/release.yml)。补齐 Windows arm64、Linux arm64 musl 和 macOS x64 的验证，核对程序、归档摘要和第三方许可。CLI 标签只会发起 CLI 构建及草稿流程。
3. 用 AstroDX 直接导入《Unary》ADX 原包与成品，补测音画偏移、滑条与触摸手感。已记录 [Phira 和 MajdataPlay 的 Windows 实测](../compatibility/player-checks.md#unary)。另有[参考库与离屏对照](../compatibility/player-probes.md)，仅覆盖手写样谱。
