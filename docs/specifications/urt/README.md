# URT 1 模板包规范草案

> 状态：**草案，暂定。** 本文描述 `urg-editor` 0.1.0-alpha.1 实际读写的 `.urt` 模板包（D214），供谱师试用和讨论。字段名和结构在正式发布前都可能调整；不兼容的调整会提升 `format` 并在此记录。暂无机器可读的 JSON Schema。本规范按 [CC0-1.0](../../../LICENSES/CC0-1.0.txt) 发布。

## 容器

`.urt` 文件是 ZIP 压缩包，根目录下有 `template.json`，模板用到的纹理和音效按相对路径放在包内。

- 路径使用 `/` 分隔，不能为空，不能含 `\`、`:`、NUL、空的路径段、`.` 或 `..`。写入前检查描述文件大小及全部文件名，包括根目录的 `template.json`。忽略大小写的重名以及文件与目录重名均会报错（D394）。
- 读取时与 `.urc` 采用同样的安全检查：指向包外的条目和符号链接使整个包被拒绝；默认最多 10000 个条目、单个文件 1 GiB、合计 4 GiB。`template.json` 最大 8 MiB，先检查声明大小，再限量解压。
- 读取时只读 `template.json` 和文件列表，不解压其他文件。

## `template.json`

```json
{
    "format": 1,
    "id": "chorus-spin",
    "name": "Chorus spin",
    "author": "Someone",
    "version": "1.0",
    "license": "CC-BY-4.0",
    "based_on": "",
    "item": {
        "kind": "presentation",
        "body": {
            "name": "Chorus spin",
            "params": [
                { "name": "beats", "label": "Duration", "kind": { "type": "beats", "default": 8 } },
                { "name": "flash", "label": "Flash", "kind": { "type": "texture", "default": "art/flash.png" } }
            ],
            "content": { "image": { "$param": "flash" }, "beats": { "$param": "beats" } }
        }
    }
}
```

| 字段 | 必填 | 含义 |
| --- | --- | --- |
| `format` | 否 | 格式版本，省略时为 1。比读取方支持的版本新时列为问题 |
| `id` | 是 | 跨版本不变的标识，不能为空 |
| `name` | 是 | 显示名称，不能为空 |
| `author`、`version` | 否 | 作者和模板自己的版本号，格式由作者决定 |
| `license` | 否 | 授权，SPDX 表达式或作者的原话 |
| `based_on` | 否 | 基于别的模板制作时，原模板的来源和修改说明 |
| `item` | 是 | 模板内容，`{"kind": 种类, "body": 内容}` |

### 内容种类

| `kind` | `body` | 说明 |
| --- | --- | --- |
| `presentation` | 演出模板（D196） | 名称、说明、参数和带 `{"$param": 名称}` 占位符的 JSON 内容。参数类型为 `number`、`integer`、`beats`、`color`、`texture`、`sound`、`text` 和 `toggle`，各带默认值 |
| `note` | 音符模板（D206） | 由基础交互组成的步骤、分组、约束和复合音符的计分 |
| `clip` | 剪贴板片段（D172） | 从谱面复制的圆环式音符、判定线和判定线音符，以及最早的拍位；粘贴时按目标拍位平移 |

## 校验

`urg_editor::urt::Contents::check` 依次列出：格式版本过新、`id` 或 `name` 为空、演出模板或音符模板自身的问题，以及演出模板中纹理和音效参数的默认值指向包里没有的文件或包外的路径。剪贴板片段在粘贴时检查。

## 待讨论

- 一个包暂定只装一项；是否允许一个包装多个模板或组合多种内容待定。
- 剪贴板片段中判定线引用的纹理暂不检查是否在包内。
- 是否为 `template.json` 生成 JSON Schema 待定：演出模板的内容是任意 JSON，剪贴板片段连带整个 URC 模型。
