# Phigros 官方谱面兼容说明

> 状态：M2，对应 `urg-format-pgr` 0.1.0-alpha.1（暂定决策 D46）。每个字段和数值的含义参考 Phira 的 `prpr/src/parse/pgr.rs`，只参考行为，不使用其代码。

Phigros 官方谱面是一个 JSON 对象，含 `formatVersion`、`offset` 和 `judgeLineList`。`urg-format-pgr` 把它读成判定线玩法的 URC 谱面，坐标换算为 RPE 单位，所以之后的转换和写出与 RPE 谱面相同。写出官方格式尚不支持，`--to pgr` 会报错并建议写成 RPE 或 Phira 谱面包。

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
| Hold | `holdTime` | 结束拍 = `time + holdTime` |
| 音符流速 | `speed` | 原样使用；Hold 的流速按 Phira 固定为 1 |

- 移动、旋转和不透明度在事件区间内线性变化，与 Phira 一致。负的时间按 0 处理，官方谱面常用 `-999999` 表示“从头开始”。
- `floorPosition` 是官方游戏预先算好的音符高度，Phira 不使用，URG 也忽略，音符高度由流速事件算出。
- 其他字段（如 `numOfNotes`）静默忽略。
- 判定线都设为 `isCover`（遮挡下方音符）。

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

Phira 遇到不认识的音符种类、字段缺失或类型不对时整张谱面无法读取。URG 跳过出问题的部分，尽量读出其余内容并逐项报告。

## Phira 谱面包中的官方谱面

`info.yml` 的 `format` 为 `pgr`，或没有写 `format` 而谱面内容是官方 JSON 时，[Phira 谱面包](pez.md)用本适配器读取谱面。写回谱面包时谱面写成 RPE。

## 已知限制

- 尚不支持写出官方格式。
- Phira 把官方谱面的判定线画成 RPE 的 5.75/6 长，并以判定线所在的 y 轴为音符高度的参照。URC 没有对应设置，转为 RPE 后判定线略长。
- 尚未用官方游戏的真实谱面逐项核对；样谱 `tests/samples/pgr/features/chart.json` 是手写的。
