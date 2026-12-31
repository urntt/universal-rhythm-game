# RPE 兼容说明

> 状态：M2 预览验收，对应 `urg-format-rpe` 0.1.0-alpha.1。语义参考 Phira 的读取行为，只参考行为，不使用其代码。

## 读取范围

Re:PhiEdit 导出的 JSON 谱面。

| 内容 | 字段 | 说明 |
| --- | --- | --- |
| 元数据 | `META.name`、`composer`、`charter`、`illustration`、`level` | 分别对应曲名、曲师、谱师、画师、难度 |
| 资源 | `META.song`、`META.background` | 资源 ID `music` 和 `illustration` |
| 偏移 | `META.offset` | 毫秒；URC 偏移 = `offset / 1000` 秒 |
| BPM | `BPMList` | 拍位三元组 `[整数, 分子, 分母]` 换算为有理数 |
| 判定线 | `judgeLineList` | 名称、贴图、`father`、`rotateWithFather`、`zOrder`、`isCover`、`bpmfactor`、`attachUI`（附着的界面元素，D330，播放器按 Phira 让连击、分数和曲名随线移动、旋转、缩放和淡出，D808；Phira 不认识的名称原样存入扩展字段） |
| 事件层 | `eventLayers[].moveX/moveY/rotate/alpha/speedEvents` | 多层相加，末尾没有事件和附加字段的空层可以省略。中间的 `null` 留出层号，写为无事件的层。空属性不写，层对象及其附加字段仍保留（D440） |
| 扩展事件 | `extended.scaleX/scaleY/color/text/incline/gifEvents/paintEvents` | `paintEvents` 读成 URC 的画笔事件（D815） |
| 控制曲线 | `alphaControl`、`posControl`、`sizeControl`、`yControl`、`skewControl` | 对应 URC 的 `controls`。RPE 在每条线上写的默认曲线（`x` 为 0 和 9999999 两个点，取值不变）读作空曲线；含其他字段或未知缓动的曲线原样存入扩展字段。RPE 中一个点的 `easing` 是从前一个点到这个点的缓动（按 Phira 的播放行为，D294），URC 的 `curve` 是到下一个点的缓动，所以读取时每个点取下一个点的 `easing`，第一个点的 `easing` 不影响画面，不保留；写出时反过来，第一个点写线性。写出时空曲线写成 RPE 的默认曲线 |
| 缓动 | `easingType` 1–29、`easingLeft/Right`、`bezier` + `bezierPoints` | `0` 视为线性 |
| 音符 | `type` 1–4（Tap、Hold、Flick、Drag） | `above` 为 1 时在上方，其他值在下方 |
| 音符属性 | `positionX`、`isFake`、`speed`、`size`、`yOffset`、`judgeArea`、`visibleTime`、`alpha`、`hitsound`（D816；其他名字的文件列为打击音资源）、`tint`、`tintHitEffects`（D332；Phira 读不出的颜色原样存入扩展字段） | `judgeArea` 为 1 时导出省略 |

默认贴图 `line.png` 读作“无贴图”。其他贴图文件按文件名排序，列为贴图资源 `texture_0`、`texture_1` 等，转换、打包和导出时随谱面一起带上（[D821](../decisions/801-900.md#d821)）。`linkgroup` 为 0 时省略。浮点数按最短十进制表示换算为有理数，避免 `0.1` 之类的数值在往返中变形。

## 写出

- 输出 RPE JSON，`RPEVersion` 默认 150，源文件的版本号会保留。
- [Phira 的 RPE 读取器](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/parse/rpe.rs#L144-L205)要求 `META.offset` 是有符号 32 位整数毫秒，音符 `alpha` 是无符号 16 位整数。即使数值相同，`255.0` 也会被拒绝。写出时两者都取最近整数，正好一半时向正方向取整，偏移误差至多 0.5 毫秒。保留 256 之类能表示的整数。偏移取整后越界、音符透明度不在 0 至 65535 之间或不是有限数时拒绝写出。判定线透明度事件和控制曲线仍可使用小数（D437）。[PEZ 导出](pez.md)会将可保存的偏移余数写入信息文件（D439）。
- 拍位写回最简三元组。[Phira 0.8.3](https://github.com/TeamFlos/phira/blob/v0.8.3/prpr/src/core.rs#L88-L101) 按 `[i32, u32, u32]` 读取，先以双精度计算分数，再加上整数部分。分子或分母超过 4,294,967,295 会导致整张谱无法导入（旧项目 [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart) 实测）。整数部分超出 `i32` 时拒绝导出。可直接表示的拍位保持原值。
- 对分母超限的拍位，通常取最近的 1/1920 拍。变速点、所有判定线的事件起止点、音符和 Hold 尾点共用同一套拍位映射。如果取整会颠倒或合并不同的时刻，就在两侧可直接表示的拍位之间改用 1/4,294,967,295 拍的网格。误差仍不超过 1/3840 拍，并报告 `rpe.export.beat_rounded`（D778）。例如第 0 拍后的第一个变速点若在 1/4,294,967,296 拍，会写成 1/4,294,967,295 拍，避免读回时丢失这次变速。
- 拍位的整数部分很大时，相邻几个分数在 Phira 里可能读成同一个双精度数。此时跳过重合的格点。若固定网格放不下，还会尝试分母不超过上限的相邻分数。例如在 1/4,294,967,295 和 1/4,294,967,293 拍之间，可以用 1/4,294,967,294 拍。若这些方法仍无法在误差范围内保持 URG 和 Phira 读回的先后顺序，导出会报告 `format.overflow` 并停止（D778）。
- 起止在同一拍的事件（如 PEC 的 `cp` 读入后的瞬时跳变）不原样写出。Phira 用事件长度做除数，恰在这一拍会算出无效值，判定线在那一帧消失。写出时，同一拍上还有后写的事件则省略它；否则改成从这一拍保持新值、到下一个事件开始为止（没有下一个事件时保持一拍）的事件；轨道以跳变开头时，另写一个从第 0 拍（或提前一拍）到跳变处保持原值的事件。Phira 显示的数值与原来相同（D821）。
- BPM 写成 JSON 数字后若无法再读为正有理数，导出会报告 `format.overflow` 并停止，避免整条变速丢失。可读的近似值仍会写出并提示舍入（D778）。
- [Phira 合并事件层](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/parse/rpe.rs#L650-L669)时，属性缺省和属性值为空数组可能得到不同的动画。例子为第一层只移动、第二层透明度为 102，第一层省略 `alphaEvents` 时线的不透明度为 40%，写成 `[]` 则读到 100%。URG 按有内容的轨道相加，写出时省略空属性。所有层都没有透明度事件时，线本身不可见，音符仍显示。需要显示线时显式添加不透明度事件，例如从第 0 拍起保持 255。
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

## RPE-Next 的噪域写法

[RPE-Next](https://github.com/Phira-Pro/rpe-next) 是在 RPE 基础上重写的第三方制谱器，按 PolyForm Noncommercial 1.0.0 授权。它把 Phigros 4.0 官谱的噪域写进 RPE 谱面。下面按 2026-11-10 的 `7b02a7b` 记录，URG 目前不读也不写这种写法，读到时按未知字段原样保留（D830）。

- 谱面根对象的 `blockAreaList` 列出噪域，每项用 `bottomLeft`、`topRight` 两个角点给出初始矩形，坐标是 RPE 的画布单位（1350 × 900，原点在中心）。官方谱面用的是 `bottomLeftPercentage` 和 `topRightPercentage` 两个比例坐标，两种写法靠字段名区分。
- `appearTime`、`disappearTime` 是噪域出现和消失的拍位三元组，按整张谱面的 BPM 计算，不跟随判定线。`activeIntervals` 列出生效区间，可以有多段，每段可用 `readyFlash` 设置生效前的预警时长。
- `moveXEvents`、`moveYEvents`、`rotateEvents`、`scaleXEvents`、`scaleYEvents` 是 RPE 式的事件，带起止拍位、起止值、缓动编号（1 至 29）、可选的贝塞尔曲线和缓动截取范围；旋转和缩放事件还带锚点。
- `isInvert` 为真时是反转噪域。`noiseAreaLayers` 把噪域分到不同的层，每层可指定 `shader/` 下的皮肤，噪域用 `layerId` 指向所在的层。`noiseAreaOptions.ignoreTripleInversion` 调整多层反转的合成规则。
- 含噪域时 `META.RPEVersion` 至少写 220，有显式的层时至少写 230。Phira 0.8.3 对 170 以上的版本改用另一种流速算法，所以 URG 写出 RPE 时不采用这种写法。
- 支持噪域的 Phira 改版 Phira Pro 读这种写法，也读 RPE 谱面里官方写法的 `blockAreaList`，以及谱面旁边的 `<谱面文件名>.blockAreaList.json` 或 `blockAreaList.json`。URG 写 Phira 谱面包时用最后一种，见 [Phira 谱面包](pez.md#写出)。

## 未知字段

URG 保留根对象、`META`、有效 BPM 条目、判定线、事件层、`extended`、事件和音符中不认识的字段。导出 RPE 时写回，不参与播放和跨玩法映射。

- 同一拍位只取文件中第一个有效的 BPM 条目和它自己的附加字段。读入时换算为最简分数，首个变速点若调整到第 0 拍，附加字段随之移动。改 BPM 值或在前面插入变速点不会影响对应关系。改动变速点拍位或重排事件层时，请保留原件，这两类对象没有独立 ID。
- 未知的音符类型和缓动编号分别按 Tap 和线性曲线处理。只改位置等其他属性时，写回原编号。改成 Flick 等其他音符或选用非线性曲线后，写出新编号。读不懂的控制曲线在设置新的非空曲线后也会被替换。若要明确改用 Tap、线性或空曲线，需一并移除对应的原始扩展字段，否则仍会写回原值。

## 扩展字段

命名空间 `rpe`，版本 1。谱面的 `data.root` 和 `data.meta` 分别保留根对象和 `META` 的附加字段。`data.tempo` 以读入后的有理数拍位字符串为键，例如 `"9/2"`。判定线的 `data.eventLayers` 以从 0 开始的层号字符串为键，`data.extended` 保留未识别的扩展事件。以上映射只记录有附加字段的条目。判定线的其他附加字段以及事件和音符的附加字段直接使用原键名。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `format.unreadable` | 错误 | 不是合法 JSON，附行列位置 |
| `format.overflow` | 错误 | 拍位、BPM、偏移或音符透明度超出可写范围，或取整无法保持相邻时刻顺序 |
| `rpe.missing_meta` / `rpe.missing_bpm` / `rpe.missing_lines` | 警告 | 缺少必要部分，按默认值继续 |
| `rpe.late_first_bpm` | 警告 | 第一个 BPM 不在第 0 拍，指出排序前的源位置 |
| `rpe.duplicate_bpm` | 警告 | 该拍位已有有效 BPM，跳过后来的重复条目 |
| `rpe.invalid_offset` | 警告 | `META.offset` 存在但无法换算为秒，按零偏移读入。省略该字段时不警告 |
| `rpe.invalid_bpm` / `rpe.invalid_time` / `rpe.invalid_event` / `rpe.invalid_event_value` | 警告 | 数值无法读取，跳过该项 |
| `rpe.invalid_line` / `rpe.invalid_note` / `rpe.invalid_father` | 警告 | 判定线、音符或父线引用无效 |
| `rpe.unknown_easing` / `rpe.unknown_note_type` | 警告 | 未知的缓动或音符类型。起止值相同的事件用不到缓动，不报告未知的缓动编号，原编号照样写回（D797） |
| `rpe.reversed_hold` | 警告 | Hold 的结束早于开始，按立即结束读取（D374） |
| `rpe.legacy_encoding` | 警告 | 谱面不是 UTF-8，按 GBK 或 Shift-JIS 读取（消息中注明，规则与 Simai 相同），写出时改为 UTF-8。Phira 把无效字节替换后照常读取，曲名等文字会成乱码（D376） |
| `rpe.invalid_utf8` / `rpe.invalid_utf16` | 警告 | 谱面既不是有效的 UTF-8，也不能按 GBK 或 Shift-JIS 读取（或以 BOM 开头却不是有效的 UTF-16）；无效字节被替换后照常读取 |
| `rpe.export.canvas_size` | 警告 | 画布不是 1350×900，坐标未缩放 |
| `rpe.export.line_length` | 警告 | 判定线长度不是 4000 个单位，RPE 无法记录 |
| `rpe.export.noise_areas` | 警告 | 谱面有噪域（D830），单独的 RPE 谱面不写；写成 Phira 谱面包时另存一个文件 |
| `rpe.export.bpm_rounded` | 警告 | BPM 写成 JSON 数字后无法精确读回，列出拍位、原值、写出值和 `BPMList` 位置 |
| `rpe.export.beat_rounded` | 警告 | 有拍位超出 Phira 能读的 32 位分数，按 1/1920 拍或更精细的分数取整 |
| `rpe.export.offset_rounded` | 警告 | 谱面偏移已取到最近的整数毫秒，附原值和写出值 |
| `rpe.export.alpha_rounded` | 警告 | 有音符透明度取到最近整数，附音符数 |

诊断中的位置写成 JSON 路径，例如 `judgeLineList[0].notes[3]`。
