# URC 0.1 规范草案（M1）

> 状态：**草案，暂定。** 机器可读的 JSON Schema（draft 2020-12）见 [`schemas/urc/urc-0.1.schema.json`](../../../schemas/urc/urc-0.1.schema.json)，由 Rust 模型生成，测试保证两者一致。 本文描述 M1 实现（`urg-urc` 0.1.0-alpha.1）实际读写的 JSON 结构，供试用和讨论。M2 之前字段名、结构和语义都可能调整；调整时提升 `version` 并在此记录。本规范按 [CC0-1.0](../../../LICENSES/CC0-1.0.txt) 发布。

## 设计目标

- 一个文件同时容纳圆环式（Ring）和判定线式（Lines）谱面，不必先转换。
- 时间精确：节拍、BPM 和偏移用有理数保存，不因浮点误差在往返中漂移。
- 不丢信息：URC 暂时无法表达的源格式内容，放进按命名空间划分的扩展字段，导出原格式时写回。
- 可校验：每个对象有稳定 ID，问题可以定位到对象，再经来源映射定位到原文件的行列或 JSON 路径。

## 容器

| 形式 | 内容 |
| --- | --- |
| 文件夹 | 根目录下的 `urc.json`，资源按其中的相对路径存放 |
| `.urc` 文件 | 上述文件夹的 ZIP 压缩包，`urc.json` 位于包内根目录 |
| 单个 `urc.json` | 只有谱面，没有资源 |

解包时拒绝绝对路径、`..`、符号链接、会成为同一个文件的条目（忽略大小写后同名，或一个文件名同时是另一个条目的文件夹，D377）和超出限制的压缩包（默认最多 10000 个条目、单个文件 1 GiB、合计 4 GiB），目标文件夹必须不存在或为空。资源路径只能是使用 `/` 分隔的相对路径，不能含空字符（NUL）或冒号。ZIP 中旧式 Windows 反斜杠按 `/` 读取（D372、D394）。

打包和解包对路径冲突使用相同的判定规则（D391）。包内根目录的 `urc.json` 留给文档，资源不能占用它或把它当作文件夹。多个资源 ID 可使用完全相同的资源路径，打包时写一份。若其中一个 ID 指定外部引用，文件留在包外，其余指向相同路径的 ID（忽略大小写）也改为外部引用（D392）。两个仅大小写不同的路径若都要内嵌，打包报错，请统一路径或重命名其中一个文件。

只读取谱面的接口也会检查整个压缩包的条目名称和声明大小。打开文档只需解压 `urc.json`，不能据此保证音频等资源完整。解包预演和正式解包都逐个读完文件，核对实际大小和 ZIP 完整性。正式解包在目标目录旁临时存放全部文件，读完后才移入目标目录（D393）。请为全部解压内容预留空间。

### 随其他格式的谱面包附带

`.pez` 和 `.adx` 这类允许包含额外文件的谱面包，可以在谱面旁边放一个 `urg-source.json`，保存转换前的 URC 文档，重新导入时恢复目标格式表达不了的内容。它不是 URC 容器，而是包装：

```json
{
    "format": "urg-source",
    "version": 1,
    "chart": "master",
    "files": {"chart.json": "<SHA-256>", "info.yml": "<SHA-256>"},
    "document": {"format": "urc", "version": "0.1", "...": "..."}
}
```

| 字段 | 含义 |
| --- | --- |
| `format`、`version` | 固定为 `urg-source` 和 `1`，其他值视为无法读取 |
| `chart` | 可选。目标格式一个包只放一张谱面时，写出的是哪一张；恢复时这张谱面排到最前，使默认选第一张的工具再次选中它 |
| `files` | 写出这个包时 URG 生成的每个文件（相对于 `urg-source.json` 所在文件夹）及其 SHA-256，小写十六进制。Phira 谱面包使用实际写出的 `chart.json`、`chart.pec` 或 `chart.pbc` 以及 `info.yml` |
| `document` | 完整的 URC 文档。资源路径已改为这些资源在包内的位置 |

`files` 的键必须是包内相对路径。默认读取时，必须收录本次选中的谱面文件，且每一项的文件名和哈希都要与这次解析使用的谱面或信息文件相符，才使用 `document` 并报告 `urc.source.restored`。兼容只记录当前谱面的旧清单。换了谱面、文件改动或清单包含无法核实的其他文件时，保留本次读取结果并报告 `urc.source.outdated`。路径无效或原稿无法解析时报告 `urc.source.invalid`。核对导出结果时可选择跳过附带文档（CLI 使用 `--as-written`），仅读取目标格式的谱面及包元数据，不检查原稿是否过期。如何合并外部工具的修改仍待讨论。

## 数值约定

- **有理数**写成字符串：整数 `"120"`、分数 `"1/3"`，或有限小数 `"0.12"`、`"-1.5"`。分母为正，读取后约分。
- 判定线的坐标、角度、透明度等表现数值使用 JSON 数字（浮点），因为它们来自浮点源格式，不参与时间计算。

## 时长（Span）

`Span` 是以下三种写法之一：

```json
{"beats": "3/2"}
{"seconds": "1.5"}
{"fixed_tempo": {"beats": "1", "bpm": "120"}}
```

`beats` 随谱面的 BPM 变化计算，`seconds` 不受 BPM 影响，`fixed_tempo` 按指定 BPM 换算成秒，用于 Simai 中按当前 BPM 写死的时值。

## 顶层结构

```json
{
  "format": "urc",
  "version": "0.1",
  "metadata": {"title": "…", "artist": "…", "illustrator": "…", "display_bpm": "…", "tags": []},
  "resources": [{"id": "music", "kind": "music", "path": "track.mp3"}],
  "charts": [],
  "extensions": {}
}
```

- `format` 固定为 `"urc"`。`version` 为 `主版本.次版本`，读取规则见[版本兼容](#版本兼容)。
- `resources[].kind`：`music`、`illustration`、`video`、`hitsound`、`texture`、`other`。资源 ID 在文件内唯一。
- `metadata.rights` 与 `resources[].rights`：可选的授权与署名，见[授权与署名](#授权与署名)。
- 空字符串和空数组字段在写出时省略。

## 授权与署名

`metadata.rights` 是谱面数据的授权，同时是没有 `rights` 的资源的默认授权；资源自己的 `rights` 总是优先。新建的文档两者都省略，由创作者首次发布时选择。

```json
{
  "license": "cc_by",
  "version": "4.0",
  "authors": ["Painter"],
  "source": "Album booklet",
  "link": "https://example.org/cover",
  "changes": "cropped",
  "permission": ""
}
```

- `license`：`cc0`、`cc_by`、`cc_by_sa`、`cc_by_nc`、`cc_by_nc_sa`、`cc_by_nd`、`cc_by_nc_nd`、`all_rights_reserved`、`custom`。
- `version`：Creative Commons 许可的版本，省略时为 `4.0`；CC0 固定为 1.0。
- `terms`：`custom` 的名称或条款文字。
- `authors`、`source`、`link`、`changes`：署名清单列出的作者、来源、原始链接和修改说明，`changes` 为空表示未修改。
- `permission`：在许可证之外另行取得的许可说明，例如作曲者的书面同意。

授权检查只给出提示，不影响读取、校验和游玩。

## 谱面（chart）

```json
{
  "id": "expert",
  "name": "Expert",
  "level": "7",
  "designer": "…",
  "music": "music",
  "illustration": "bg",
  "timing": {
    "offset": "1/2",
    "tempo": [{"beat": "0", "bpm": "120"}, {"beat": "18", "bpm": "150"}],
    "meters": [{"beat": "16", "numerator": 3, "denominator": 4}]
  },
  "ring": {},
  "lines": {},
  "extensions": {}
}
```

- `music`、`illustration`、`video` 引用资源 ID。
- `constant`：可省略的定数，精确有理数，写法与拍位相同，如 `"147/10"`；读取时也接受 `"14.7"`。`color`：可省略的难度颜色 `[r, g, b]`，各 0–255，供选曲界面和难度标签使用。二者与 `name`、`level`、`designer` 一样不影响游玩，不计入内容哈希（D269）。
- `charts` 数组的顺序就是难度的显示顺序。
- 两种玩法的音符和判定线在同一难度内共用对象 ID。参考实现以 `u64` 表示 ID，新建对象从 1 开始递增，已有最大编号 `18446744073709551615` 时，再申请新编号会失败。读取、保存和不需要新编号的编辑仍可进行（D434）。
- `timing.offset`：第 0 拍对应的音频时间（秒）。音频时间 = `offset` + 按 `tempo` 从第 0 拍算出的秒数。
- `timing.tempo`：分段恒定的 BPM 表，第一项必须在第 0 拍，拍位严格递增，BPM 为正。
- `timing.meters`：拍号表，可省略（D230）。每项从 `beat` 起生效，`numerator` 为每小节的拍数，`denominator` 为以几分音符为一拍，取 1–64 中 2 的幂。拍位按四分音符计，所以 `n/d` 的一小节是 `4n/d` 拍：3/4 和 6/8 都是 3 拍。第一个拍号之前按 4/4；每个拍号都从它的拍位开始新的一小节，上一小节不满也一样，与 Simai 和多数编辑器相同。小节从第 0 拍起计为第 0 小节，第 0 拍之前按第一小节的长度往前数。开头在第 0 拍或之前的拍号决定第一小节的长度；拍位不在前一项之后的拍号被跳过，无效的拍号仍开始新小节但按 4/4 计；这些和第 0 拍之前的拍号都报告 `urc.invalid_meter` 警告。拍号只影响小节的划分，不改变时间。
- `ring` 和 `lines` 至少有一个，也可以同时存在。
- 同一谱面内所有对象（音符、判定线）的 `id` 是正整数且互不重复。

## 圆环式（ring）

```json
{
  "notes": [
    {"id": 1, "beat": "0", "type": "tap", "key": 1},
    {"id": 2, "beat": "1", "type": "hold", "key": 5, "duration": {"beats": "2"}, "modifiers": {"is_break": true}},
    {"id": 3, "beat": "2", "type": "touch", "area": "B1", "firework": true},
    {"id": 4, "beat": "3", "type": "touch_hold", "area": "C", "duration": {"beats": "1"}},
    {"id": 5, "beat": "4", "type": "slide", "key": 1, "head": {"kind": "star"}, "tracks": [
      {"segments": [{"kind": "straight", "end": 5}],
       "wait": {"fixed_tempo": {"beats": "1", "bpm": "120"}},
       "duration": {"total": {"fixed_tempo": {"beats": "1", "bpm": "120"}}}}
    ]},
    {"id": 6, "beat": "5", "type": "raw", "format": "simai", "text": "2*3"}
  ],
  "speed_changes": [{"beat": "20", "target": "notes", "multiplier": "2"}]
}
```

- `key`：外圈按键 1–8，从正上方偏右开始顺时针编号。
- `area`：触摸区 `A1`–`A8`、`B1`–`B8`、`C`、`D1`–`D8`、`E1`–`E8`。
- `modifiers`：`is_break`、`is_ex`、`is_mine`，默认均为 `false`。
- `tap.style`：`ring`（默认）、`star`、`rotating_star`。
- `slide.head.kind`：`star`（默认）、`tap`、`hidden`（附 `fade_in` 布尔值）。
- `slide.tracks`：共用同一个星星头的多条轨迹。每条轨迹由首尾相接的 `segments` 组成，第一段从 `key` 出发。
- 段的 `kind`：`straight`、`arc`（`clockwise`）、`through_center`、`center_loop`（`clockwise`）、`wide_loop`（`clockwise`）、`zigzag`（`mirrored`）、`via_key`（附 `via` 中间键）、`fan`、`code`（附 `steps`）。方向一律是玩家视角的绝对方向；Simai 中依赖起点的 `<`、`>`、`^` 由适配器换算。
- `code` 段对应 MajSimai 的 Slide Code（如 `1A357K1`），`steps` 从起点键依次走到段的 `end`。每一步是 `{"step": "node", "area": "B3"}`（直线走到节点）或 `{"step": "turn", "circle": 0, "clockwise": true}`（绕圆，`clockwise` 为 `false` 对应 `P`，为 `true` 对应 `Q`）。以判定线为半径 1：节点 `A1`–`A8` 就是同号按键，`B1`–`B8` 在同号按键方向、半径 √2 − 1 处，`C` 是圆心；圆 0 是以圆心为中心、半径 cos 67.5° 的小圆，圆 9 是判定线，圆 1–8 半径 (cos 22.5°) / 2，圆心距中心同样远、圆 n 在正上方顺时针 45° × (n − 1) 处，都经过圆心。节点只能是 A、B 和 C，圆只能是 0–9。路径沿切线进出圆，在两个圆之间走外公切线；判定线与侧圆之间经过一个同时从内侧与两者相切的过渡圆，它与判定线相切于侧圆方向沿行进方向再转 45° 处；绕圆转过的角度不足 0.002 弧度时多绕一整圈。这些规则与 MajdataPlay 的画法一致（D303）。
- `duration`：`{"total": Span}` 或 `{"per_segment": [Span, …]}`。`wait` 是星星头到开始移动的时间，从星星头的拍位算起；`duration` 从开始移动的拍位算起，`per_segment` 的每段从上一段结束的拍位算起。以拍为单位的时长因此按各自所在区间的 BPM 换算成秒。
- `raw`：导入器无法建模的源格式原文。只有同一格式的导出器会写回它，其他格式报告丢失。
- `speed_changes`：`target` 为 `notes` 或 `slides`，`multiplier` 是相对基础流速的倍数（对应 Simai `<HS*x>` 和 `<SV*x>`）。列表应按拍位排序；某一拍生效的倍数来自拍位不晚于它的最晚一次变化，同一拍有几次时取列在最后的一次，第一次变化之前为 1。读取方不依赖列表顺序，未排序的列表结果相同（D351）。

音符按 `beat` 非递减排列。

## 判定线式（lines）

```json
{
  "canvas_width": 1350.0,
  "canvas_height": 900.0,
  "lines": [
    {
      "id": 10,
      "name": "main",
      "texture": "textures/line.png",
      "parent": null,
      "rotate_with_parent": false,
      "z_order": 0,
      "is_cover": true,
      "bpm_factor": 1.0,
      "layers": [{"move_x": [], "move_y": [], "rotate": [], "alpha": [], "speed": []}],
      "extended": {"scale_x": [], "scale_y": [], "color": [], "text": [], "incline": []},
      "controls": {"alpha": [{"distance": 0.0, "value": 0.0}, {"distance": 300.0, "value": 1.0, "curve": "quad_out"}]},
      "notes": []
    }
  ]
}
```

- 坐标单位是画布像素，原点在画布中心，x 向右、y 向上；角度单位是度，顺时针为正；透明度 0–255。
- `line_length` 是没有贴图的判定线从一端到另一端的长度（画布单位），再乘以 `extended` 的 `scale_x`（D333）。省略时为 4000，即 Phira 画 RPE 判定线的长度。Phira 给每种格式的判定线不同的长度：官方谱面 5175、PEC 5278.5、PBC 由谱面的 `line_length_scale` 决定，适配器读入时写下这个值，写出到无法记录长度的格式时报告丢失。内容哈希不计这一项。
- `texture` 是代替默认线条的图片，写资源路径；省略时用默认线条。图片以判定线位置为中心，每个像素占一个画布单位，再乘以 `extended` 的 `scale_x`、`scale_y`（没有缩放事件时为 1），随判定线旋转（D267）。这与 Phira 在 RPE 的 1350 × 900 画布上绘制贴图的方式相同。`extended.gif` 只用于 GIF 动图贴图，值是播放进度，0 为第一帧开头，1 为最后一帧结尾（D329）：写了这一项（即使是空数组）时动图按自身速度循环播放，事件期间按事件给出的进度，事件结束后从事件的 `to` 接着按自身速度播放；不写时动图只显示第一帧。这与 Phira 播放 RPE 的 `gifEvents` 相同。`extended.paint` 是画笔大小（D815）：写了这一项（即使是空数组）且没有 `texture` 的线不画线条，改为用画笔作画。大小大于 0 时，线在自己的位置留下一个实心圆，半径按 1920 个画布单位宽的屏幕换算为大小那么多个单位，乘以线的缩放，颜色为线的颜色，不透明度为线的不透明度乘以 2.55；这些圆留在一张覆盖整个画布的画上。大小不大于 0 时清空这张画；第一个事件晚于第 0 拍时，在它之前大小为 −1。这与 Phira 播放 RPE 的 `paintEvents` 相同；URG 按每秒 60 次重建笔迹，拖动和暂停时画面一致。`parent` 引用另一条判定线的 `id`，不能成环。`rotate_with_parent` 为真时子线随父线旋转。`offset_axes` 说明子线自身的坐标沿哪组坐标轴量：默认 `parent` 沿父线的坐标轴，父线转动时子线绕父线转（与 RPE 和 Phira 相同）；`screen` 沿屏幕坐标轴，父线怎么转，子线与父线的相对位置都不变。默认值不写出，没有父线时不起作用（D226）。`attach_ui` 是这条线附着的界面元素（D330）：`pause`（暂停按钮）、`combo_number`（连击数）、`combo`（连击数下方的文字）、`score`（分数）、`bar`（进度条）、`name`（曲名）或 `level`（难度与等级）。与 Phira 播放 RPE 的 `attachUI` 相同，界面元素随这条线移动、旋转、缩放、淡入淡出并乘上线的颜色，这条线本身和它的音符不画出。省略表示不附着。
- `layers`：多层事件。同一属性的各层数值相加。
- 流速 `speed` 与 RPE 使用相同的单位：在默认画布上，流速 1 时音符每秒移动约 120.23 个画布单位（Phira 的 `SPEED_RATIO`）。判定线从一拍到另一拍卷动的距离是这段时间内各层流速之和对秒数的积分（D245），音符画在判定线上方，与判定线相隔它所在拍与当前拍之间的这段距离。没有流速事件的判定线不卷动。
- `judge_layers`：可选，判定线在判定中所处的位置，与画面上的位置不同时使用（D227）。写法与 `layers` 相同，只读取 `move_x`、`move_y` 和 `rotate`。省略时按画面上的位置判定。子线的判定位置跟随父线的判定位置。例如画面上的判定线旋转，判定位置保持水平；或判定区域移开，画面不动。
- 事件：

  ```json
  {"start": "8", "end": "12", "from": 0.0, "to": -200.0,
   "easing": {"curve": "quad_out", "range": [0.25, 0.75], "bezier": [0.1, 0.2, 0.3, 0.4]}}
  ```

  `start` 和 `end` 是拍位，`end` 不小于 `start`。`from` 和 `to` 是数字、RGB 数组 `[r, g, b]` 或文本。`range` 截取缓动曲线的一段，`bezier` 存在时代替 `curve`，均可省略。`bezier` 为 `[x1, y1, x2, y2]`，曲线在进度 0 和 1 处精确取 0 和 1；两个控制点的 x 超出 0 到 1 时按 0 到 1 截取计算，使每个进度只对应一个值，与 CSS 的 `cubic-bezier` 一致，y 可以超出 0 到 1（D386）。
- `expression`：可省略的数学表达式，存在时代替 `curve`、`range` 和 `bezier`，给出缓动后的进度，例如 `{"curve": "linear", "expression": "(1 - cos(p * tau * 4)) / 2"}` 在事件中来回四次。变量为 `p`（进度，0 到 1）、`t`（事件开始后的拍数）和 `d`（事件长度，拍）；常量为 `pi`、`tau` 和 `e`；运算符为 `+`、`-`、`*`、`/`、`%`（向下取整的余数）、`^`（乘方，右结合）以及 `<`、`<=`、`>`、`>=`、`==`、`!=`（成立为 1，否则为 0）；函数为 `sin`、`cos`、`tan`、`asin`、`acos`、`atan`、`atan2(y, x)`、`abs`、`sign`、`floor`、`ceil`、`round`、`fract`、`sqrt`、`exp`、`ln`、`log10`、`min`、`max`（一个或多个值）、`clamp(x, low, high)`、`lerp(a, b, f)`、`step(edge, x)`、`smoothstep(low, high, x)` 和 `if(条件, 成立时, 否则)`。表达式最长 1024 字节、最多嵌套 32 层、最多 256 个部分。读不懂或结果不是有限数时，读取器按其余缓动字段计算，并应提示谱师。事件开始之前取 `from`，结束之后取 `to`，与曲线缓动相同。不支持表达式的格式在导出时把事件拆成每拍 16 步的线性事件。表达式还可以读游玩和音乐的状态，让动画响应命中、Miss、连击和音乐（D223）：`b` 为歌曲的拍位，`combo` 为当前连击，`hit` 和 `miss` 为距上一次命中和上一次 Miss 的拍数（还没有时为 1000000），`level`、`low`、`mid`、`high` 和 `onset` 为音乐的响度、低中高三个频段（以 250 Hz 和 4 kHz 为界）和新声音起始的强度，都在 0 到 1 之间，响度和频段以低于满幅 60 dB 为 0。没有游玩可跟随时（如编辑器预览之外的导出），这些值取还没有命中、音乐无声时的值：`combo`、`level` 等为 0，`hit` 和 `miss` 为 1000000；用到 `combo`、`hit`、`miss` 或音乐变量的表达式在导出时按这些值拆成线性事件，并应提示谱师，`b` 按事件所在拍位计算。
- `curve`：`linear`，以及 `sine`、`quad`、`cubic`、`quart`、`quint`、`expo`、`circ`、`back`、`elastic`、`bounce` 各自的 `_in`、`_out`、`_in_out`。每条曲线（截取了 `range` 的也一样）在进度 0 处精确取 0、在进度 1 处精确取 1，事件的起点和终点恰为 `from` 和 `to`（D387）。
- `controls`：按音符到判定线的距离改变音符外观的控制曲线，对应 RPE 的 `alphaControl`、`posControl`、`sizeControl`、`yControl` 和 `skewControl`，分别为 `alpha`（透明度倍数）、`position_x`（沿判定线位置的倍数）、`size`（大小倍数）、`y`（到判定线距离的倍数）和 `skew`（倾斜）。每个点有 `distance`、`value` 和可省略的 `curve`（到下一个点的缓动，默认 `linear`），按 `distance` 排列。`distance` 沿用 RPE 的单位。空曲线和省略的曲线不改变外观；整个 `controls` 可以省略。
- 音符：

  ```json
  {"id": 3, "kind": "hold", "beat": "3", "end_beat": "5", "position_x": -75.0, "side": "above",
   "is_fake": false, "speed": 1.0, "size": 1.0, "y_offset": 0.0, "visible_time": 999999.0, "alpha": 255.0, "judge_area": 2.0}
  ```

  `kind`：`tap`、`hold`、`flick`、`drag`。`side`：`above` 或 `below`。`size` 只改变显示宽度；`judge_area` 是沿判定线的判定宽度倍数，与 `size` 无关，对应 RPE 的 `judgeArea`，省略时为 1。`hitsound` 是自定义打击音的资源路径，文件应列为 `hitsound` 资源；`tap.mp3`、`flick.mp3` 和 `drag.mp3` 与 Phira 相同，表示播放器自带的 Tap、Flick 和 Drag 打击音（D816）。`tint` 是音符绘制时乘上的颜色 `[r, g, b]`（0～255），`hit_effect_tint` 是击中时打击特效的颜色，代替按判定给出的颜色，分别对应 RPE 的 `tint` 和 `tintHitEffects`，省略时不染色（D332）。只有 `hold` 的 `end_beat` 可以晚于 `beat`。

## 扩展字段

文档、谱面、判定线、事件和音符都可以带 `extensions`：

```json
"extensions": {
  "simai": {"version": 1, "data": {"difficulty": 4, "end_beat": "27"}},
  "rpe": {"version": 1, "data": {"tint": [255, 255, 255]}}
}
```

- 键是命名空间，每个格式适配器、插件和编辑器只写自己的命名空间。
- `version` 是该扩展自身的数据版本，与 URC 版本无关。
- 不认识的命名空间必须原样保留，再次保存时写回。

M1 使用的命名空间见 [Simai 兼容说明](../../compatibility/simai.md#扩展字段) 和 [RPE 兼容说明](../../compatibility/rpe.md#扩展字段)。

## 版本兼容

- 次版本只新增可选字段，旧读取器忽略这些字段后仍能正确读取并游玩。改变已有字段的含义、新增必填字段或删除字段时升主版本。
- 读取器拒绝主版本不同的文件（`urc.unsupported_version`）。次版本更高的文件照常读取已知内容，并报告 `urc.newer_version`。
- 读取时报告文档里所有不认识的字段（`urc.unknown_field`，位置为 JSON 路径，如 `charts[0].ring.notes[3].lenght`），既能提示较新版本新增的内容，也能发现手写时拼错的字段名。写出时省略的默认值（`null`、`false`、空字符串、空数组、空对象）不算未知字段。
- 新建文档写入当前版本号。读回已有文档再保存为 URC 时，保留读入的版本号和未知字段（D388）。未知字段不参与判定和渲染。保留的是 JSON 值，排版、对象字段顺序和数值写法可能改变。未被逐条报告的字段也保留，包括值为 `false`、`null` 或空数组的未知字段。
- 主版本升级时，由新版本的读取器把旧主版本的文件迁移到新结构，并在转换报告中列出改动。旧读取器不需要读取新主版本。

### 编辑后如何对应未知字段

保存时先写出当前已知数据，再把未知字段放回对应对象。谱面与资源按各自的 ID 对应。音符与判定线按所在谱面和对象 ID 对应，同一谱面内的音符换线后仍能找回原字段。删除对象后不会把它的字段写到邻居上。更换音符种类后，新种类已经定义的属性以当前编辑结果为准，包括省略的默认值。

没有 ID 的项只能按现有结构对应。BPM 和拍号按拍位，变速按拍位与对象，动画事件按起止拍位，控制点按距离，同一位置的多项按出现次序。事件层和 Slide 的各段按序号。改变这些定位信息、重排没有 ID 的项或复制为新 ID 时，无法保证未知字段仍跟着原项。需要修改这些部分时请保留原件。导出其他格式时，目标格式不会自动获得这些字段。允许随包保存原谱时，可使用 [`urg-source.json`](#随其他格式的谱面包附带)。

## 校验

`urg validate` 报告的问题码与含义：

| 代码 | 含义 |
| --- | --- |
| `urc.unsupported_version` | 主版本不受支持 |
| `urc.newer_version` | 次版本比读取器更高，较新的字段被忽略（读取时报告） |
| `urc.unknown_field` | 不认识的字段，保存 URC 时放回对应对象（读取时报告） |
| `urc.source.restored` / `urc.source.outdated` / `urc.source.invalid` | 谱面包附带的原始 URC 数据已恢复、已过期或无法读取，见[随其他格式的谱面包附带](#随其他格式的谱面包附带)（读取时报告） |
| `urc.duplicate_resource` / `urc.duplicate_chart` / `urc.duplicate_object` | ID 重复 |
| `urc.unsafe_resource_path` | 资源路径不是安全的相对路径 |
| `urc.unknown_resource` | 引用了不存在的资源 |
| `urc.empty_chart` | 谱面既没有 `ring` 也没有 `lines` |
| `urc.negative_beat` / `urc.unsorted_notes` | 拍位为负或音符未排序 |
| `urc.empty_slide` / `urc.missing_via_key` / `urc.slide_duration_count` | 星星轨迹不完整 |
| `urc.invalid_path_step` | `code` 段的节点不是 A、B、C，或圆号大于 9 |
| `urc.impossible_path`（警告） | `code` 段从圆内的节点进出该圆、相邻两次绕圆方向相反、或圆 0 与圆 9 相邻；MajdataPlay 画不出这样的路径 |
| `urc.unknown_parent` / `urc.parent_cycle` | 父判定线不存在或成环 |
| `urc.reversed_event` / `urc.reversed_note` / `urc.length_on_short_note` | 时间区间颠倒（包括圆环式 Hold、Touch Hold 的长度和星星的等待、移动时间为负），或非 Hold 音符带了长度 |

## 待讨论

- 是否加入下落式（Falling）玩法的原生结构，还是沿用判定线式表达。
- 判定线表现数值是否也改用有理数。
- 资源完整性校验（哈希）和多音频轨。
- Schema 只检查结构；ID 唯一、父线成环、音符排序等跨字段规则仍由 `urg validate` 检查。
