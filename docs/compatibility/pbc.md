# Phira 二进制谱面兼容说明

> 状态：M2，对应 `urg-format-pbc` 0.1.0-alpha.1（暂定决策 D48）。每个字节的含义参考 Phira 的 `prpr/src/bin.rs`，单位和默认值参考 `prpr/src/core/` 与 `prpr/src/parse/rpe.rs`，只参考行为，不使用其代码。

PBC（`.pbc`）是 Phira 读入 RPE、PEC 或官方谱面后保存的二进制谱面，直接记录播放器内部的判定线，时间以秒为单位，坐标以半个屏幕为单位。文件没有文件头和版本号。`urg-format-pbc` 把它读成判定线玩法的 URC 谱面，坐标换算为 RPE 单位，BPM 固定为 60（一拍就是一秒），所以之后的转换和写出与 RPE 谱面相同。写出 PBC 尚不支持，`--to pbc` 会报错并建议写成 RPE 或 Phira 谱面包。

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
| 流速 | 判定线的 `height` 动画（音符已经走过的高度） | 由高度的变化率算出：速度 = 高度差 / 时长 × 缓动斜率 / (10 / 45 / 0.83175)。线性缓动得到恒定流速；Phira 由流速变化生成的 quadIn、quadOut 缓动（含截取区间）得到线性变化的流速，与原谱一致。最后一个关键帧之后流速为 0 |
| 缩放 | `scale` | 扩展事件 `scale_x`、`scale_y`。图片线的单位是 RPE 的 2/1350，换算时乘以 675 |
| 颜色、倾斜、文字 | `color`、`incline`、文字线的文字 | 扩展事件 `color`、`incline`、`text` |
| 图片线 | 线种类 1 与图片路径 | `texture` |
| 父线与随父线旋转 | `parent`、标志位 | `parent`、`rotate_with_parent` |
| 显示线下方的音符 | 标志位 | `is_cover` 取反 |
| 层级 | `z_index` | `z_order` |
| 附着的界面元素 | `attach_ui` | 判定线的扩展字段 `pbc.attachUi`：`pause`、`combonumber`、`combo`、`score`、`bar`、`name`、`level` |
| 音符控制曲线 | 不透明度、大小、位置、y 四条 | `controls`，距离为关键帧时间 / 1000 |
| 音符 | Tap、Hold、Flick、Drag，上方或下方，是否假音符，流速 | 同名种类和字段；Hold 的结束时间直接是秒 |
| 音符位置与大小 | 音符自身的 `translation` 与 `scale` | x 乘以 675；`y_offset` = y × 450 / 流速（Phira 读入时乘上了流速）；大小取 `scale.x` |
| 音符提前出现 | 不透明度动画“从 0 开始、在 `time − visibleTime` 变为可见” | `visible_time` |
| 谱面设置 | 文件末尾的 `pe_alpha_extension`、`hold_partial_cover`、`line_reference_y_axis`、`line_length_scale` | 与默认值不同的写入谱面的扩展字段 `pbc`（`peAlphaExtension`、`holdPartialCover`、`lineReferenceYAxis`、`lineLengthScale`） |

- 缓动编号 0 保持起始值、1 立即跳到终值，2–32 依次是线性和 sine…bounce 的 in、out、inout，对应 URC 的缓动曲线。截取区间写入 `range`，贝塞尔曲线写入 `bezier`。
- 一段动画可以有多层（RPE 的事件层）。移动、旋转、不透明度和流速按层读取；缩放、颜色、倾斜、文字和音符控制曲线在 URC 中不分层，只读第一层。
- 同一判定线的音符按时间排序，时间相同时保持原顺序。来源映射的路径是 `lines[i]` 和 `lines[i].notes[j]`，`j` 是文件中的顺序。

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
| `pbc.paint_line` | 警告 | 绘画线读成普通判定线 |
| `pbc.invalid_parent` | 警告 | 父线编号不存在；忽略 |
| `pbc.unknown_ui` | 警告 | 附着的界面元素编号未知；忽略 |

GIF 判定线的数据 Phira 本身无法写入 PBC，遇到这种线种类时整张谱面无法读取。

## Phira 谱面包中的 PBC

`info.yml` 的 `format` 为 `pbc`，或没有写 `format` 而谱面内容是 PBC 时，[Phira 谱面包](pez.md)用本适配器读取谱面。写回谱面包时谱面写成 RPE。

## 已知限制

- 尚不支持写出 PBC。
- 音符自身的动画（RPE 中很少见，主要来自 PEC 的特殊写法）只保留第一个值。
- 第一个关键帧不在 0 秒时，开头一小段的值可能与 Phira 不同。
- `attachUi` 只保存在 `pbc` 扩展中，写成 RPE 时不写回。
- 尚未用 Phira 实际保存的文件逐项核对；样谱 `tests/samples/pbc/features/chart.pbc` 由测试中按 Phira 写法实现的写入器生成。
