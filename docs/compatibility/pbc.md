# Phira 二进制谱面兼容说明

> 状态：M2，对应 `urg-format-pbc` 0.1.0-alpha.1（暂定决策 D48、D56）。每个字节的含义参考 Phira 的 `prpr/src/bin.rs`，单位和默认值参考 `prpr/src/core/` 与 `prpr/src/parse/rpe.rs`，只参考行为，不使用其代码。

PBC（`.pbc`）是 Phira 读入 RPE、PEC 或官方谱面后保存的二进制谱面，直接记录播放器内部的判定线，时间以秒为单位，坐标以半个屏幕为单位。文件没有文件头和版本号。`urg-format-pbc` 把它读成判定线玩法的 URC 谱面，坐标换算为 RPE 单位，BPM 固定为 60（一拍就是一秒），所以之后的转换和写出与 RPE 谱面相同。写出时按 Phira 读入 RPE 谱面的方式把判定线谱面换算回播放器的单位，见[写出](#写出)。

## 识别

格式没有文件头，所以识别时完整解码一遍，只有正好在谱面结束处结束的文件才算 PBC。命令行按扩展名 `.pbc` 识别，其他扩展名和标准输入依次按内容尝试 Simai、RPE、官方谱面和 PEC，最后才尝试 PBC。

## 读取范围

| 内容 | PBC 中的数据 | URC |
| --- | --- | --- |
| 偏移 | 开头的 `offset` | 秒，原样使用 |
| 时间 | 每个关键帧和音符的毫秒时间 | 拍 = 秒（60 BPM） |
| 不透明度 | 判定线的 `alpha` 动画 | 0–1 乘以 255。没有关键帧时与 Phira 一样完全不透明 |
| 旋转 | `rotation` | 取相反数 |
| 移动 | `translation` | x 乘以 675，y 乘以 450 |
| 流速 | 判定线的 `height` 动画（音符已经走过的高度） | 由高度的变化率算出：速度 = 高度差 / 时长 × 缓动斜率 / (10 / 45 / 0.83175)。线性缓动得到恒定流速；Phira 由流速变化生成的 quadIn、quadOut 缓动（含截取区间）得到线性变化的流速，与原谱一致。高度是单精度数，越高误差越大，算出的流速最多保留 6 位有效数字，并按两端高度的误差取整到合适的小数位，例如 8.99999 读作 9，这样再次写出时高度不变，文件保存多次也不会变化（D384）。最后一个关键帧之后流速为 0 |
| 缩放 | `scale` | 扩展事件 `scale_x`、`scale_y`。图片线的单位是 RPE 的 2/1350，换算时乘以 675 |
| 颜色、倾斜、文字 | `color`、`incline`、文字线的文字 | 扩展事件 `color`、`incline`、`text` |
| 图片线 | 线种类 1 与图片路径 | `texture` |
| 父线与随父线旋转 | `parent`、标志位 | `parent`、`rotate_with_parent` |
| 显示线下方的音符 | 标志位 | `is_cover` 取反 |
| 层级 | `z_index` | `z_order` |
| 附着的界面元素 | `attach_ui` | URC 判定线的 `attach_ui`（D330）：`pause`、`combo_number`、`combo`、`score`、`bar`、`name`、`level`，对应 1 到 7 |
| 音符控制曲线 | 不透明度、大小、位置、y 四条 | `controls`，距离为关键帧时间 / 1000 |
| 音符 | Tap、Hold、Flick、Drag，上方或下方，是否假音符，流速 | 同名种类和字段。起点用整数毫秒。Hold 的结束时间是单精度秒，按能还原该值的最短十进制小数读取，保留超过 7 位有效数字的时刻（[D768](../decisions/701-800.md#d768)） |
| 音符位置与大小 | 音符自身的 `translation` 与 `scale` | x 乘以 675；`y_offset` = y × 450 / 流速（Phira 读入时乘上了流速）；大小取 `scale.x` |
| 音符提前出现 | 不透明度动画“从 0 开始、在 `time − visibleTime` 变为可见” | `visible_time` |
| 谱面设置 | 文件末尾的 `pe_alpha_extension`、`hold_partial_cover`、`line_reference_y_axis`、`line_length_scale` | `line_length_scale` 读成 URC 的判定线长度 `line_length`（D333）：Phira 把判定线画到中心两侧各 6 × `line_length_scale` 个半屏宽，`line_reference_y_axis` 开启时改为半屏高，所以长度 = `line_length_scale` × 8100 个画布单位，开启时 × 5400。其余三项与默认值不同时写入谱面的扩展字段 `pbc`（`peAlphaExtension`、`holdPartialCover`、`lineReferenceYAxis`）。`peAlphaExtension` 开启时，渲染把负的判定线不透明度按 PhiEditor 的代码读取（D314），读入的 PEC 谱面用到这些代码时也会记下它；`holdPartialCover` 开启时，从遮挡判定线下方来的 Hold 要整条都在线下才隐藏（D318），[谱面包](pez.md#信息文件)使用包的设置，省略时按关闭处理。独立 PBC 仍用自己的值（D396）。写出时 `line_length_scale` 由 `line_length` 换算；长度为 RPE 的 4000 且没有开启 `lineReferenceYAxis` 时写 Phira 给 RPE 谱面用的 4000 / 1350 / 6 |

- 缓动编号 0 保持起始值、1 立即跳到终值，2–32 依次是线性和 sine…bounce 的 in、out、inout，对应 URC 的缓动曲线。截取区间写入 `range`，贝塞尔曲线写入 `bezier`。
- 一段动画可以有多层（RPE 的事件层）。移动、旋转、不透明度和流速按层读取；缩放、颜色、倾斜、文字和音符控制曲线在 URC 中不分层，只读第一层。
- 同一判定线的音符按时间排序，时间相同时保持原顺序。来源映射的路径是 `lines[i]` 和 `lines[i].notes[j]`，`j` 是文件中的顺序。
- 动画开头保持不变的一段与随后第一个事件的起始值相同时省略，因为 URC 在第一个事件之前本来就取它的起始值。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `format.unreadable` | 错误 | 文件提前结束、数字或数量超出范围、缓动字节或音符种类、线种类无法识别、文字不是 UTF-8 等；消息给出出错的字节位置 |
| `pbc.trailing_data` | 警告 | 谱面结束后还有多余字节；忽略 |
| `pbc.invalid_number` | 警告 | 数字是 NaN 或无穷；按 0 处理 |
| `pbc.unknown_easing` | 警告 | 缓动编号超出 0–32；按线性处理 |
| `pbc.extra_layers` | 警告 | 不分层的动画有多层；只保留第一层 |
| `pbc.height_jump` | 警告 | 音符高度瞬间变化或倒退，流速无法表示；跳过这一段 |
| `pbc.approximate_speed` | 警告 | 高度按其他缓动变化，流速事件无法还原；改用这一段的平均流速 |
| `pbc.approximate_control` | 警告 | 音符控制曲线用了截取区间、贝塞尔或保持类缓动；按线性处理 |
| `pbc.note_animation` | 警告 | 音符自身有移动、旋转、拉伸或不透明度动画，URC 音符没有这些；保留第一个值 |
| `pbc.reversed_hold` | 警告 | Hold 结束早于开始；按立即结束处理 |
| `pbc.invalid_parent` | 警告 | 父线编号不存在；忽略 |
| `pbc.unknown_ui` | 警告 | 附着的界面元素编号未知；忽略 |

GIF 判定线的数据 Phira 本身无法写入 PBC，遇到这种线种类时整张谱面无法读取。

## 写出

PBC 的事件时间是无符号毫秒。按 [D744](../decisions/701-800.md#d744)，圆环式转判定线时，如果有动画早于第零拍，且歌曲有正偏移，写出时采用[前奏规则](pez.md#正偏移与零拍首音)并提示 `pbc.export.lead_in`。遇到独立时钟等无法平移的情况，提示 `pbc.export.early_start`。只有零拍音符时，单独写出保留原偏移。PEZ 另按包规则处理，已移动的原点不会再移动。

`--to pbc` 写出判定线玩法的谱面：输出名以 `.pbc` 结尾时写成单个文件，否则写成含 `chart.pbc` 的文件夹。一次只写一张谱面，可用 `--chart` 选择，批量转换时每张判定线谱面各写一个文件。写出的数值与 Phira 读入同一张 RPE 谱面后生成的一致：

| URC | PBC |
| --- | --- |
| 拍 | 按谱面的 BPM 表换算为毫秒。不是整毫秒的时间四舍五入 |
| 移动、旋转、不透明度 | 换算单位后每个事件层写成动画的一段，各段相加；中间没有事件的层写成一个 0，因为 Phira 不接受中间的空段 |
| 缓动 | 写成同号的 Phira 缓动，截取区间写成 Clamped，整段贝塞尔写成 Bezier。跨过 BPM 变化的事件在变化处切开，每一段用截取区间保留曲线对应的部分，所以按拍计算的数值不变 |
| 流速 | 与 Phira 读 RPE 时一样，换算成音符已经走过的高度：恒定流速写成线性，线性变化的流速写成 quadIn 或 quadOut 的截取区间，流速经过 0 时在该处切开。曲线变化的流速切成 16 段直线。最后一个流速延续到最后一个音符或动画结束后 1 秒 |
| 音符 | 时间、高度、流速、上下方、假音符、位置、大小和提前出现时间。Hold 的结束时间用单精度秒写出，并附上该时刻的高度 |
| 缩放、颜色、倾斜、文字、控制曲线 | 只有一层，取 URC 中的扩展事件和 `controls` |
| 图片线、文字线、父线、随父线旋转、显示线下方的音符、层级、附着的界面元素、谱面设置 | 写回对应字段；谱面设置取扩展字段 `pbc` 和判定线长度，没有时用 Phira 给 RPE 谱面的值。URC 中沿屏幕坐标轴跟随父线的子线（`offset_axes: screen`，D226）按父线坐标轴写出，并给出 `pbc.export.offset_axes` 警告 |

按 [D768](../decisions/701-800.md#d768)，Hold 的起点先按整数毫秒写出，终点保留单精度秒。若起点进位后超过原终点，就把终点移到写出的起点。假如单精度数无法准确表示这个起点，选不早于起点的最近可表示值。例如起止为 1.0006 和 1.0008 秒时，写出后均为 1.001 秒。起点为 2.0004 秒、终点为 2.00045 秒时，起点写成 2 秒，终点仍为 2.00045 秒。真假 Hold 采用相同规则。

结束高度和末段流速使用实际写出的尾秒，取最近的毫秒采样。毫秒字段和高度采样位置限于 0 至 4,294,967,295 毫秒。结束时间超过上限时，只把采样位置移到上限，独立存储的尾秒仍可更晚。若 BPM 表换算超出有理数范围，写出返回 `format.overflow`，避免把拍数当作秒数。

PBC 表达不了的内容每种只报告一次：

| 代码 | 含义 |
| --- | --- |
| `pbc.export.time_rounded` | 有时间取整到毫秒，或 Hold 终点受单精度与写出的起点限制而调整 |
| `pbc.export.noise_areas` | 谱面有噪域（D830），PBC 没有对应写法，已去掉 |
| `pbc.export.time_range` | 有时刻超出无符号毫秒范围，音符起点、动画关键帧和高度采样限于边界，Hold 尾秒单独存储 |
| `pbc.export.easing` | 跨过 BPM 变化的事件用了贝塞尔，或用了截取区间的贝塞尔，切成 16 段直线 |
| `pbc.export.speed_curve` | 流速按曲线变化，切成 16 段直线 |
| `pbc.export.skew` | 判定线有 `skew` 控制曲线，PBC 没有，丢弃 |
| `pbc.export.gif` | 判定线有 GIF 贴图进度事件（`extended.gif`），Phira 的二进制谱面不支持播放 GIF 贴图，丢弃后贴图只显示第一帧 |
| `pbc.export.text` | 判定线同时有图片和文字，只写图片 |
| `pbc.export.paint` | 判定线同时有图片和画笔事件（`extended.paint`），Phira 不会用带图片的线作画，只写图片 |
| `pbc.export.paint_text` | 判定线同时有画笔事件和文字，Phira 作画的线不显示文字，只写画笔 |
| `pbc.export.line_looks` | 判定线的名称、BPM 系数或其他扩展字段丢弃 |
| `pbc.export.note_looks` | 音符的判定宽度、打击音、染色或扩展字段丢弃 |

## Phira 谱面包中的 PBC

`info.yml` 的 `format` 为 `pbc`，或没有写 `format` 而谱面内容是 PBC 时，[Phira 谱面包](pez.md)用本适配器读取谱面。写回谱面包时谱面写成 RPE。

## 已知限制

- 写出的文件尚未用 Phira 实际打开核对；测试只确认它能按 Phira 的读法读回同一张谱面，见 `tests/tests/line_writers.rs`。
- 音符自身的动画（RPE 中很少见，主要来自 PEC 的特殊写法）只保留第一个值。
- 第一个关键帧不在 0 秒时，开头一小段的值可能与 Phira 不同。
- 附着的界面元素与 RPE 的 `attachUI` 共用 URC 的 `attach_ui`，PBC 与 RPE 互转时保留（D330）。
- 尚未用 Phira 实际保存的文件逐项核对；样谱 `tests/samples/pbc/features/chart.pbc` 由测试中按 Phira 写法实现的写入器生成。
