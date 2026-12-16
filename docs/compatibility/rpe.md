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
| 判定线 | `judgeLineList` | 名称、贴图、`father`、`rotateWithFather`、`zOrder`、`isCover`、`bpmfactor` |
| 事件层 | `eventLayers[].moveX/moveY/rotate/alpha/speedEvents` | 多层相加；空层（`null`）跳过 |
| 扩展事件 | `extended.scaleX/scaleY/color/text/inclineEvents` | |
| 缓动 | `easingType` 1–29、`easingLeft/Right`、`bezier` + `bezierPoints` | `0` 视为线性 |
| 音符 | `type` 1–4（Tap、Hold、Flick、Drag） | `above` 为 1 时在上方，其他值在下方 |
| 音符属性 | `positionX`、`isFake`、`speed`、`size`、`yOffset`、`visibleTime`、`alpha`、`hitsound` | |

默认贴图 `line.png` 读作“无贴图”。`linkgroup` 为 0 时省略。浮点数按最短十进制表示换算为有理数，避免 `0.1` 之类的数值在往返中变形。

## 写出

- 输出 RPE JSON，`RPEVersion` 默认 150，源文件的版本号会保留。
- 拍位写回三元组，选择最简分母。
- 画布不是 1350×900 时报告 `rpe.export.canvas_size`。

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

诊断中的位置写成 JSON 路径，例如 `judgeLineList[0].notes[3]`。
