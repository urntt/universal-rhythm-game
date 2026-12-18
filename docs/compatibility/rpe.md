# RPE 兼容说明

> 状态：M1，对应 `urg-format-rpe` 0.1.0-alpha.1。语义参考 Phira 的读取行为，只参考行为，不使用其代码。

## 读取范围

Re:PhiEdit 导出的 JSON 谱面。

| 内容 | 字段 | 说明 |
| --- | --- | --- |
| 元数据 | `META.name`、`composer`、`charter`、`illustration`、`level` | 分别对应曲名、曲师、谱师、画师、难度 |
| 资源 | `META.song`、`META.background` | 资源 ID `music` 和 `illustration` |
| 偏移 | `META.offset` | 毫秒；URC 偏移 = `offset / 1000` 秒 |
| BPM | `BPMList` | 拍位三元组 `[整数, 分子, 分母]` 换算为有理数 |
| 判定线 | `judgeLineList` | 名称、贴图、`father`、`rotateWithFather`、`zOrder`、`isCover`、`bpmfactor`、`attachUI`（附着的界面元素，D330；Phira 不认识的名称原样存入扩展字段） |
| 事件层 | `eventLayers[].moveX/moveY/rotate/alpha/speedEvents` | 多层相加；空层（`null`）跳过 |
| 扩展事件 | `extended.scaleX/scaleY/color/text/incline/gifEvents` | |
| 控制曲线 | `alphaControl`、`posControl`、`sizeControl`、`yControl`、`skewControl` | 对应 URC 的 `controls`。RPE 在每条线上写的默认曲线（`x` 为 0 和 9999999 两个点，取值不变）读作空曲线；含其他字段或未知缓动的曲线原样存入扩展字段。RPE 中一个点的 `easing` 是从前一个点到这个点的缓动（按 Phira 的播放行为，D294），URC 的 `curve` 是到下一个点的缓动，所以读取时每个点取下一个点的 `easing`，第一个点的 `easing` 不影响画面，不保留；写出时反过来，第一个点写线性。写出时空曲线写成 RPE 的默认曲线 |
| 缓动 | `easingType` 1–29、`easingLeft/Right`、`bezier` + `bezierPoints` | `0` 视为线性 |
| 音符 | `type` 1–4（Tap、Hold、Flick、Drag） | `above` 为 1 时在上方，其他值在下方 |
| 音符属性 | `positionX`、`isFake`、`speed`、`size`、`yOffset`、`judgeArea`、`visibleTime`、`alpha`、`hitsound`、`tint`、`tintHitEffects`（D332；Phira 读不出的颜色原样存入扩展字段） | `judgeArea` 为 1 时导出省略 |

默认贴图 `line.png` 读作“无贴图”。`linkgroup` 为 0 时省略。浮点数按最短十进制表示换算为有理数，避免 `0.1` 之类的数值在往返中变形。

## 写出

- 输出 RPE JSON，`RPEVersion` 默认 150，源文件的版本号会保留。
- 拍位写回三元组，选择最简分母。Phira 按 `[i32, u32, u32]` 读取三元组，分子或分母超过 4294967295 时整张谱无法导入（`invalid value: integer …, expected u32`，旧项目 [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart) 实测遇到过）。这类拍位取到最近的 1/1920 拍并报告 `rpe.export.beat_rounded`，误差不超过 1/3840 拍；整数部分超出 `i32` 时拒绝导出。按秒写时长、BPM 带小数的 Simai 谱转过来时容易出现这种拍位。
- 画布不是 1350×900 时报告 `rpe.export.canvas_size`。
- 判定线长度不是 RPE 的 4000 个画布单位时（如读自官方谱面、PEC 或 PBC 的谱面）报告 `rpe.export.line_length`：RPE 无法记录长度，Phira 一律按 4000 画出（D333）。

## 与 Phira 行为的对照

以下几点按 Phira（prpr）源码核对过行为，2026-12-16 查看 `TeamFlos/phira` 主分支。Phira 采用 GPL-3.0，这里只记录行为，不使用其代码。

| 方面 | Phira 的行为 | URG 的处理 |
| --- | --- | --- |
| `META.offset` | 谱面时间 = 音乐时间 − `offset / 1000` | 与 URC 的 `timing.offset`（第 0 拍对应的音频时间）同号，直接换算 |
| 旋转 | 读入时取反，即 RPE 中顺时针为正 | URC 沿用 RPE 的方向（顺时针为正） |
| 父线 | 子线位置 = 父线位置 + 按父线角度旋转后的子线坐标；子线角度只在 `rotateWithFather` 为真时加上父线角度 | 判定线式转圆环式求屏幕位置时按此计算。URC 中 `offset_axes` 为 `screen` 的子线（D226）RPE 表达不了，写出时仍按父线坐标轴写，并给出 `rpe.export.offset_axes` 警告 |
| 流速事件的缓动 | 默认不看缓动，流速在事件起止值之间线性变化；谱面设置中打开“RPE 1.7 流速”后，`RPEVersion` ≥ 170 时按缓动后的流速积分，低于 170 时按旧版 RPE 的算法（卷动距离沿缓动曲线变化，起止处的流速与事件值相同）；`easingType` 为 0 时取起始值不变 | 按缓动后的流速积分，与打开“RPE 1.7 流速”的 Phira 播放 `RPEVersion` ≥ 170 的谱面相同，也与 RPE 1.7 起的编辑器一致（D331）。线性流速事件三种算法相同。旧版算法未实现；`easingType` 0 读作线性 |
| `bpmfactor` | 不处理（源码中为 TODO） | 读写时保留，计算位置时同样忽略 |
| 判定宽度 | 按触点到音符沿判定线方向的距离判定，阈值约为 159.5 × `judgeArea` 个 RPE 单位，与音符大小 `size` 无关 | 见[跨玩法转换](conversion.md#圆环式--判定线式) |

## 未知字段

所有不认识的字段（根、`META`、判定线、事件、音符）都存入扩展字段 `rpe`，导出时写回原位置。新版 RPE 增加的字段因此可以无损往返，但 URG 不理解其含义，跨玩法转换时不会处理。

## 扩展字段

命名空间 `rpe`，版本 1。各对象的 `data` 是该对象中未识别字段组成的 JSON 对象，键名保持 RPE 原文。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `format.unreadable` | 错误 | 不是合法 JSON，附行列位置 |
| `rpe.missing_meta` / `rpe.missing_bpm` / `rpe.missing_lines` | 警告 | 缺少必要部分，按默认值继续 |
| `rpe.late_first_bpm` | 警告 | 第一个 BPM 不在第 0 拍 |
| `rpe.invalid_bpm` / `rpe.invalid_time` / `rpe.invalid_event` / `rpe.invalid_event_value` | 警告 | 数值无法读取，跳过该项 |
| `rpe.invalid_line` / `rpe.invalid_note` / `rpe.invalid_father` | 警告 | 判定线、音符或父线引用无效 |
| `rpe.unknown_easing` / `rpe.unknown_note_type` | 警告 | 未知的缓动或音符类型 |
| `rpe.reversed_hold` | 警告 | Hold 的结束早于开始，按立即结束读取（D374） |
| `rpe.legacy_encoding` | 警告 | 谱面不是 UTF-8，按 GBK 或 Shift-JIS 读取（消息中注明，规则与 Simai 相同），写出时改为 UTF-8。Phira 把无效字节替换后照常读取，曲名等文字会成乱码（D376） |
| `rpe.invalid_utf8` / `rpe.invalid_utf16` | 警告 | 谱面既不是有效的 UTF-8，也不能按 GBK 或 Shift-JIS 读取（或以 BOM 开头却不是有效的 UTF-16）；无效字节被替换后照常读取 |
| `rpe.export.canvas_size` | 警告 | 画布不是 1350×900，坐标未缩放 |
| `rpe.export.line_length` | 警告 | 判定线长度不是 4000 个单位，RPE 无法记录 |
| `rpe.export.beat_rounded` | 警告 | 有拍位超出 Phira 能读的 32 位分数，已取整 |

诊断中的位置写成 JSON 路径，例如 `judgeLineList[0].notes[3]`。
