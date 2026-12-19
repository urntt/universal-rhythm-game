# URS 1 资源包规范草案

> 状态：**草案，暂定。** 机器可读的 JSON Schema（draft 2020-12）见 [`schemas/urs/pack-1.schema.json`](../../../schemas/urs/pack-1.schema.json)，由 `urg_resources::urs::Description` 生成，测试保证两者一致（D213）。本文描述 `urg-resources` 0.1.0-alpha.1 实际读写的 `pack.json`（D208），供皮肤作者试用和讨论。字段名和取值范围在正式发布前都可能调整；不兼容的调整会提升 `format` 并在此记录。本规范按 [CC0-1.0](../../../LICENSES/CC0-1.0.txt) 发布。

## 容器

| 形式 | 内容 |
| --- | --- |
| `.urs` 文件 | ZIP 压缩包，根目录下有 `pack.json`，图片和音效按其中的相对路径存放 |
| 文件夹 | 与压缩包相同的布局 |

- 路径使用 `/` 分隔，相对于包的根目录，区分大小写。指向包外的路径（绝对路径、`..`）、含 NUL 或冒号的路径及符号链接在读取时被跳过，并列为问题（D394）。压缩包中用 `\` 分隔文件夹的文件名按 `/` 读取；两个文件忽略大小写后同名，或一个文件名同时是另一个文件的文件夹时，整个包以 `PackError::ClashingFiles` 拒绝，因为它们在 Windows 和 macOS 上解压后会成为同一个文件（D379）。文件名按 UTF-8 读取，无论压缩包是否标记了 UTF-8；不是 UTF-8 的文件名不猜测旧编码，直接跳过并列为问题（D383）。
- 读取时只读 `pack.json` 和文件列表，不解压其他文件。默认最多 10000 个文件、解压后合计 1 GiB，`pack.json` 最大 1 MiB，超出时拒绝读取。
- 写出时 `pack.json` 放在最前面。文件名不能为空，不能是 `pack.json`，不能含 `\`、冒号、NUL、空的路径段、`.` 或 `..`。写入前检查描述文件大小及全部名称冲突，`PACK.JSON`、`pack.json/image` 等也会与 `pack.json` 冲突。

## `pack.json`

```json
{
    "format": 1,
    "id": "neon",
    "name": "Neon",
    "author": "Someone",
    "version": "2.0",
    "license": "CC-BY-4.0",
    "based_on": "Made from Default",
    "parts": {
        "tap": { "image": "notes/tap.png", "frames": 4, "scale": 1.5, "anchor": [0.5, 1.0], "tint": "#FF8800" },
        "tap_sound": { "sound": "sounds/tap.wav", "opacity": 0.8 }
    },
    "hud": {
        "combo": { "anchor": "top", "offset": [0.0, 0.05], "scale": 1.2 },
        "pause": { "anchor": "top_right", "is_shown": false }
    },
    "theme": { "brightness": "dark", "accent": { "from": "fixed", "color": "#3366FF" } }
}
```

| 字段 | 必填 | 含义 |
| --- | --- | --- |
| `format` | 否 | 格式版本，省略时为 1。比读取方支持的版本新时列为问题 |
| `id` | 是 | 跨版本不变的标识，不能为空 |
| `name` | 是 | 显示名称，不能为空 |
| `author`、`version` | 否 | 作者和资源包自己的版本号，格式由作者决定 |
| `license` | 否 | 授权，SPDX 表达式或作者的原话 |
| `based_on` | 否 | 基于别的包制作时，原包的来源和修改说明 |
| `parts` | 否 | 皮肤部件到外观的映射，见下文 |
| `hud` | 否 | 游玩界面组件到位置的映射，见下文 |
| `theme` | 否 | 附带的应用主题，见下文 |

### 皮肤部件

`parts` 的键是部件名：`tap`、`hold`、`slide`（Slide 的星星头）、`slide_path`（Slide 路径上的箭头或纹理）、`touch`、`drag`、`flick`、`break`、`simultaneous`（与其他音符同时出现的音符）、`ring`（圆环及按键）、`judgement_line`、`judgement_text`、`hit_effect`，以及三种音效 `tap_sound`、`drag_sound` 和 `flick_sound`。其他键在读取时报错。

| 字段 | 默认值 | 含义 |
| --- | --- | --- |
| `image` | 无 | 包内图片，用于需要绘制的部件 |
| `sound` | 无 | 包内音效，用于三种音效部件 |
| `frames` | 1 | 图片中横向排列的帧数，1 到 1024 |
| `scale` | 1 | 绘制大小，大于 0、不超过 8 |
| `anchor` | `[0.5, 0.5]` | 图片上与音符位置对齐的点，`[0, 0]` 为左上，`[1, 1]` 为右下 |
| `tint` | 无 | 与图片相乘的颜色，写作 `#RRGGBB` |
| `opacity` | 1 | 不透明度，0 到 1；用于音效时表示音量 |

需要绘制的部件只能有 `image`，音效部件只能有 `sound`，两者都没有也是问题。引用的文件必须在包内。

### 游玩界面组件

`hud` 的键是组件名：`score`（分数）、`combo`（连击）、`accuracy`（准确率）、`progress`（歌曲进度）、`title`（曲名和曲师）、`level`（难度和等级）和 `pause`（暂停按钮）。

| 字段 | 默认值 | 含义 |
| --- | --- | --- |
| `anchor` | `center` | 屏幕上和组件上对齐的点：`top_left`、`top`、`top_right`、`left`、`center`、`right`、`bottom_left`、`bottom`、`bottom_right` |
| `offset` | `[0, 0]` | 从基准点向右、向下的偏移，以屏幕短边为单位，-1 到 1 |
| `scale` | 1 | 绘制大小，大于 0、不超过 8 |
| `is_shown` | `true` | 是否显示 |

组件在宽 `w`、高 `h` 的屏幕上的位置是基准点坐标加上 `offset × min(w, h)`。同一份布局因此在横屏、竖屏和不同比例的屏幕上都留在原来的角落。没有列出的组件使用游戏的默认位置。

### 应用主题

| 字段 | 默认值 | 含义 |
| --- | --- | --- |
| `brightness` | `system` | `light`、`dark` 或 `system` |
| `accent` | `{"from": "artwork"}` | 主题色取自曲绘，或 `{"from": "fixed", "color": "#RRGGBB"}` |
| `backdrop` | `{"kind": "default"}` | 背景：`default`、`artwork`，或 `{"kind": "image" 或 "video", "path": "..."}` |
| `panel_opacity` | 0.85 | 面板不透明度，0.3 到 1 |
| `blur` | 16 | 背景模糊程度，0 到 64 |
| `animation_speed` | 1 | 界面动画速度，0.5 到 2 |
| `ui_scale` | 1 | 界面缩放，0.75 到 1.5 |

## 校验

读取成功后，`urg_resources::urs::Contents::check` 按说明中的顺序列出问题：格式版本过新、`id` 或 `name` 为空、文件缺失、部件用错了图片或音效、部件或组件的数值超出范围、主题设置超出范围，最后是被跳过的文件。有问题的包仍可读取和编辑，安装前由界面提示。

## 待讨论

- 游玩界面组件暂定七种，结算页等其他页面的布局尚未纳入（D208）。
- 资源包是否需要声明适用的玩法，以及部件的动画节奏和音效的多个候选，尚未决定。
