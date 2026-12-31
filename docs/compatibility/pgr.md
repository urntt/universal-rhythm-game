# Phigros 官方谱面兼容说明

> 状态：M2，对应 `urg-format-pgr` 0.1.0-alpha.1（读取为暂定决策 D46，写出为 D54）。每个字段和数值的含义参考 Phira 的 `prpr/src/parse/pgr.rs`，只参考行为，不使用其代码。

Phigros 官方谱面是一个 JSON 对象，含 `formatVersion`、`offset` 和 `judgeLineList`。`urg-format-pgr` 把它读成判定线玩法的 URC 谱面，坐标换算为 RPE 单位，所以之后的转换和写出与 RPE 谱面相同。它也能把判定线谱面写成版本 3 的官方谱面，官方格式表达不了的内容逐项报告。

## 读取范围

| 内容 | 字段 | URC |
| --- | --- | --- |
| 版本 | `formatVersion` | 支持 1 和 3，其他值拒绝读取 |
| 偏移 | `offset` | 秒，原样使用 |
| BPM | 每条线的 `bpm` | 谱面 BPM 取第一条线的值。时间单位是线自身 BPM 下的 1/32 拍，换算为谱面拍 = `时间 / 32 × 谱面 BPM / 线 BPM`，所以 BPM 不同的线也对得上 |
| 移动 | `judgeLineMoveEvents` 的 `start`/`end`（x）与 `start2`/`end2`（y） | 版本 3：x = `(2v − 1) × 675`，y = `(2v − 1) × 450`。版本 1 把两个坐标打包为 `x × 1000 + y`，画布 880×520：x = `(2x / 880 − 1) × 675`，y = `(2y / 520 − 1) × 450` |
| 旋转 | `judgeLineRotateEvents` | 取相反数（Phira 对官方角度原样使用，对 RPE 角度取反） |
| 不透明度 | `judgeLineDisappearEvents` | 0–1 乘以 255 |
| 流速 | `speedEvents` 的 `value` | 乘以 4.5，在事件区间内保持不变。第一个流速事件从 0 开始 |
| 音符 | `notesAbove`、`notesBelow` | `type` 1–4 为 Tap、Drag、Hold、Flick；前者在线上方，后者在下方 |
| 音符位置 | `positionX` | `positionX × 0.1125 × 675` |
| Hold | `holdTime` | 结束拍 = `time + holdTime`，两个数按写出的小数精确相加，不按浮点数相加，避免多出 40.4210530000001 这样的尾数，使文件每次保存都变化（D385） |
| 音符流速 | `speed` | 原样使用；Hold 的流速按 Phira 固定为 1 |

- 移动、旋转和不透明度在事件区间内线性变化，与 Phira 一致。负的时间按 0 处理，官方谱面常用 `-999999` 表示“从头开始”。
- 每组事件最后一项的 `endTime` 如果等于 `1000000000`，起止值相同的属性从起点开始一直保持。URC 用起止拍相同的事件表示，避免转写 PBC 时把结束标记当成很远的时间点。移动的 x 和 y 分开判断，渐变保留原终点（[D723](../decisions/701-800.md#d723)）。
- `floorPosition` 是官方游戏预先算好的音符高度，Phira 不使用，URG 也忽略，音符高度由流速事件算出。
- 其他字段（如 `numOfNotes`）静默忽略。
- 判定线都设为 `isCover`（遮挡下方音符）。
- 判定线长度 `line_length` 取 5175 个画布单位（D333）：Phira 把官方谱面的判定线画到中心两侧各 5.75 个半屏高，比 RPE 的 4000 个单位长。Phira 按屏幕高度量这个长度，URG 的画布固定为 1350 × 900，所以在其他宽高比的屏幕上，Phira 画出的线占屏幕宽度的比例与 URG 的图片不同。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `format.unreadable` | 错误 | 不是 JSON 对象、缺少或不认识 `formatVersion`、没有 `judgeLineList`，或判定线超过 10000 条 |
| `pgr.invalid_offset` | 警告 | `offset` 不是数字，按 0 处理 |
| `pgr.missing_bpm` | 警告 | 没有一条线有可用的 BPM，按 120 处理 |
| `pgr.invalid_line_bpm` | 警告 | 某条线没有可用的 BPM，使用谱面 BPM |
| `pgr.invalid_line` | 警告 | 判定线不是对象，读成空线 |
| `pgr.invalid_event` | 警告 | 事件列表或事件不是对象、缺少时间或数值；跳过 |
| `pgr.reversed_event` | 警告 | 事件结束早于开始；与 Phira 一样跳过 |
| `pgr.unknown_note_type` | 警告 | `type` 不是 1–4；跳过 |
| `pgr.invalid_note` | 警告 | 音符不是对象或缺少 `time`；跳过 |
| `pgr.negative_hold` | 警告 | `holdTime` 为负，按 0 处理 |
| `pgr.invalid_noise_area` | 警告 | `blockAreaList` 不是列表，或其中的噪域缺少角点或四个时间；跳过 |
| `pgr.noise_area_motion` | 警告 | 噪域带移动、旋转、缩放事件或 `isSubtract`；只保留起始位置 |

Phira 遇到不认识的音符种类、字段缺失或类型不对时整张谱面无法读取。URG 跳过出问题的部分，尽量读出其余内容并逐项报告。

## 写出

写出是读取的逆过程，数值按上表反向换算。官方谱面写出后再读回，音符和每个时刻的位置、角度、不透明度与流速都不变，但相同的相邻事件会合并，所以 `urg diff` 可能列出事件列表的变化。

- 写出版本 3，通常保留 `offset`。按 [D744](../decisions/701-800.md#d744)，圆环式转判定线后，正偏移且动画在第零拍前开始时，采用[前奏规则](pez.md#正偏移与零拍首音)避免动画被裁掉，给出 `pgr.export.lead_in` 信息。遇到独立时钟等无法平移的情况，提示 `pgr.export.early_start`。每条线的 `bpm` 都是谱面的第一个 BPM，时间以它的 1/32 拍为单位。谱面有 BPM 变化时，按秒换算为这个 BPM 下的时间，播放时机不变，并报告 `pgr.export.tempo`。
- 按 [D745](../decisions/701-800.md#d745)，用 `judgeLineDisappearEvents` 从 −1 切到 0，保留[辅助线的出现时间](conversion.md#辅助线的出现时间)。Phira 在 −1 时连音符一起隐藏。官方 JSON 仍会丢弃假音符。只在动画实际变化的区间内补上变速点。
- 选中难度已有超过 10,000 条判定线时，写出前返回 `format.overflow`，避免生成 URG 无法回读的文件。可保留 URC 或改用 RPE。恰好 10,000 条时仍可写出，容量不足的辅助线保持原样，按原规则报告外观损失。此限制也适用于 PEZ 内的官方 JSON。
- 起始值恒定时，第一个事件从 `-999999` 开始，流速事件和从零拍就开始的渐变从 0 开始。末项固定以 `1000000000` 表示持续至曲末（[D723](../decisions/701-800.md#d723)）。末项可恰在该时刻开始，若起点更晚则写出返回 `format.overflow`，避免回读时丢掉末项。
- URC 的每个属性可能有多个事件层，官方谱面只有一层，写出时把各层的值相加。移动事件同时写 x 和 y，两者的事件起止不一致时在所有起止拍处切开。
- 官方事件都是线性的。带缓动的事件先切成 16 段直线，再把中点偏离曲线超过 0.5 个 RPE 单位、0.1° 或 255 中的 0.5 的段对半切开，最细到事件的 1/1024，指数缓动这类陡峭的曲线在弯曲处切得更密，并报告 `pgr.export.easing`（[D821](../decisions/801-900.md#d821)）。
- 官方流速事件在区间内不变。渐变的流速切成 16 段，每段改为这一段的平均值，走过的距离与线性渐变相同，并报告 `pgr.export.speed_tween`，计数按渐变统计（D821）。
- 音符和流速事件的 `floorPosition` 从 0 秒起按写出的时刻和流速累积。写出器沿时间轴计算各段起点的累计值，按音符时刻二分查找所在区间。只在填入字段时将累计值保留到小数点后十位，避免反复舍入引起漂移。`numOfNotes`、`numOfNotesAbove` 和 `numOfNotesBelow` 按写出的音符计数。
- 按 [D764](../decisions/701-800.md#d764) 将时间写成小数。能准确读回的时间保留原值，其余通常保留 6 位小数，并报告 `pgr.export.time_rounded`。所有判定线的音符起止、移动、旋转、不透明度和流速共用时间换算，包含变速点和缓动的分段点。若不同时间保留 6 位小数会重合，就在这一组内增加必要的小数位，让每次舍入移动的距离小于组内最小间隔的一半，并保持在原来的舍入范围内。比如恒定 BPM 下，第 1/100000000 和 1/90000000 拍分别写为 0.00000032 和 0.00000036 个时间单位，避免后一个时间舍入为 0，导致回读时跳过整段。
- Hold 长度按写出的结束时间减去开始时间，用十进制小数精确作差。比如恒定 BPM 下第 1/3 拍到第 2/3 拍的 Hold，起点 10.666667，长度 10.666666，回读时与终点处的 Tap 同为 21.333333。若长度本身还需取近似值，也报告 `pgr.export.time_rounded`。
- 偏移写出后读不回原值时（如 1/3 秒，或小到写成小数后位数太多的值），保留 6 位小数并报告 `pgr.export.offset_rounded`。变速换算超出有理数范围、不同拍位无法用浮点数区分、时间超出回读范围（如超过约 10^38 个单位）时，写出返回 `format.overflow`。Hold 还会按读取规则检查起点加长度后的拍位。
- 官方谱面只有谱面本身，曲名、曲师等信息和音乐、曲绘不写入其中；`urg convert` 写成文件夹时资源文件放在旁边。需要保留信息时写成 Phira 谱面包。
- 一首曲子有多张判定线谱面时只写一张，用 `--chart` 选择，默认为第一张判定线谱面。没有判定线谱面时报错，先用 `--playfield lines` 转换。

- 谱面有噪域（D830）时写成 `blockAreaList`：角点按画面宽高的比例从左下角量起，时间是从第 0 拍算起的秒数，不带移动、旋转和缩放事件。读取时把官方谱面里的噪域读进 URC，重新写出时原样保留，见下文“已知限制”。

### 写出时的诊断代码

除了 `pgr.export.appearance` 是信息提示，其余代码都是警告。每种只报告一次，指向第一个受影响的对象，并给出数量。

| 代码 | 含义 |
| --- | --- |
| `pgr.export.tempo` | 谱面有 BPM 变化，时间按秒换算为第一个 BPM 下的时间 |
| `pgr.export.time_rounded` | 时间或 Hold 长度取了近似值，时间通常保留 6 位小数，极近时刻按需增加精度 |
| `pgr.export.offset_rounded` | 偏移写出后读不回原值，已保留 6 位小数 |
| `pgr.export.layers` | 判定线有多个事件层，已把值相加 |
| `pgr.export.easing` | 带缓动的事件切成了直线段 |
| `pgr.export.speed_tween` | 渐变流速切成 16 段，每段取平均值 |
| `pgr.export.parent` | 判定线有父线，写出后不再跟随父线 |
| `pgr.export.extended` | 丢失缩放、颜色、文字、倾斜、GIF 贴图进度或画笔（`extended.paint`）事件 |
| `pgr.export.controls` | 丢失按位置变化的音符控制曲线 |
| `pgr.export.line_looks` | 丢失判定线名称、贴图、附着的界面元素、绘制顺序、遮挡设置、BPM 倍率或扩展字段 |
| `pgr.export.line_length` | 判定线长度不是官方谱面的 5175 个单位（如来自 RPE 的 4000），官方谱面无法记录，Phira 按官方谱面的长度画出 |
| `pgr.export.fake_notes` | 官方谱面没有假音符，已删除 |
| `pgr.export.appearance` | 已用单独的判定线保留音符出现时间。线数可能增加 |
| `pgr.export.note_looks` | 丢失音符的大小、判定宽度、高度偏移、可见时间、不透明度、打击音效、Hold 流速、染色或扩展字段 |

## Phira 谱面包中的官方谱面

`info.yml` 的 `format` 为 `pgr`，或没有写 `format` 而谱面内容是官方 JSON 时，[Phira 谱面包](pez.md)用本适配器读取谱面。写回谱面包时谱面写成 RPE。

## 已知限制

- [Phira 0.8.3](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/parse/pgr.rs#L268-L294) 用最后一个音符起点后 1 秒作为高度动画的末尾。若最后一次流速切换更晚，独立的 `prpr-pbc` 再转写可能遇到非递增时间。已用[《Unary》四份导出](../development/m3-review.md#四种内谱的独立回读)复现，直接读取 PEZ 正常。需要 PBC 时可在 URG 导出时直接选 PBC。

- Phigros 4.0 的噪域（`blockAreaList`）读入后保留，重新写出官方谱面或 RPE 谱面包时写回，但播放时不显示也不判定。URC 的噪域不会动，带移动、旋转、缩放事件或 `isSubtract` 的噪域只保留起始位置，并报告 `pgr.noise_area_motion`（2026-12-31 起，此前读取时直接忽略）。
- 写出时父线、扩展事件和控制曲线直接丢弃，尚不能把父线的运动合并到子线上。缓动切成的直线段与原曲线有少量误差。
- 官方谱面转为 RPE 后，判定线按 RPE 的 4000 个单位画出，比原来短，并报告 `rpe.export.line_length`；写成 Phira 谱面包或 PBC 时保留原长度。
- `floorPosition` 的算法按官方谱面的数值推断，尚未用官方游戏验证。尚未用官方游戏的真实谱面逐项核对；样谱 `tests/samples/pgr/features/chart.json` 是手写的。
