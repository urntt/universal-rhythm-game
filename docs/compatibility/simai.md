# Simai 兼容说明

> 状态：M2 预览验收，对应 `urg-format-simai` 0.1.0-alpha.1。语义参考社区文档和 MajSimai 的读取行为，只参考行为，不使用其代码。

## 读取范围

`maidata.txt`（UTF-8，可带 BOM；带 BOM 的 UTF-16 也能读，与 MajSimai 一样按 BOM 判断编码，D364；不是 UTF-8 时与 MajdataPlay 一样按 GBK 或 Shift-JIS 读取，D368；`\n` 或 `\r\n` 换行）中的以下内容会转为 URC。写出时总是 UTF-8。

| 内容 | 写法 | 说明 |
| --- | --- | --- |
| 元数据 | `&title`、`&artist`、`&des`、`&wholebpm` | `&des` 作为没有 `&des_N` 的难度的谱师 |
| 难度 | `&inote_1` 至 `&inote_7`，`&lv_N`、`&des_N` | 谱面 ID 依次为 `easy`、`basic`、`advanced`、`expert`、`master`、`remaster`、`original` |
| 偏移 | `&first`、`&first_N` | 秒，`&first_N` 优先 |
| 注释 | `\|\|` 到行尾 | 记下所在拍位和内容，写出时在该拍位前另起一行写回 |
| 拍号注释 | `\|\|s3/4` | MajSimai 的写法，只影响编辑器画小节线，不影响时间；读入谱面的拍号表 `timing.meters`（D230），写出时在对应拍位前另起一行写回；无 `/` 时是普通注释，格式有误时保留原文并报告 `simai.invalid_signature`（D448） |
| 拍号与 BPM | `(bpm)`、`{n}`、`{#秒}` | `{#秒}` 按秒推进，换算成有理数拍位 |
| 分隔 | `,`、`E` | `E` 后的双竖线注释保留为尾注，其余非空白文本报告 `simai.text_after_end`；`E` 后面跳过空白和换行仍是数字时（如 `E 3`）读作触摸区 E3，与 MajSimai 相同 |
| 双押 | `/`，以及两位数简写如 `15` | |
| 伪双押 | `` ` `` | 每个后续音符晚 1/32 拍，原写法存入扩展字段 |
| Tap | `1`–`8`，`b`、`x`、`$`、`$$`、`m` | 绝赞、保护（EX）、星星样式、旋转星星、地雷 |
| Hold | `h[d:n]`、`h[#秒]`，`h` 无时值 | 无时值的 Hold 长度为 0；时值为负（如 `h[#-1]`、`h[8:-1]`）时保留为原文（D373） |
| Touch | `A1`–`E8`、`C`，`f` 烟花 | |
| Touch Hold | `Ch[d:n]` 等 | |
| Slide | `-` `^` `v` `<` `>` `V` `p` `q` `pp` `qq` `s` `z` `w` | `<`、`>`、`^` 换算为绝对方向的圆弧。轨迹形状与 MajdataPlay 的星星路径一致（D300）：`p`、`q` 沿切线绕半径 cos 67.5° 的中心小圆；`pp`、`qq` 绕经过圆心、圆心在起点逆向转 67.5° 方向的侧圆（`pp` 从 1 号键绕右侧的圆），不足 90° 时多绕一圈；`s`、`z` 先沿弦走到起点两侧隔两键的 B 区节点，穿过圆心到另一侧的 B 区节点，再到终点 |
| Slide 时值 | `[d:n]`、`[B#d:n]`、`[B#秒]`、`[等待##秒]`、`[等待##d:n]`、`[等待##B#d:n]` | 默认等待 1 拍；连写多段时后续括号只提供时长；等待或时长为负时保留为原文（D373） |
| Slide 头 | `@`（圆头）、`?`（无头渐显）、`!`（无头直接出现） | |
| 同头多轨 | `*` | |
| Slide Code | `1A357K1[2:1]`、`1B3Q05K6[2:1]` | MajSimai 的自定义路径：`A`、`B` 后跟 1–8 走到节点，`C` 走到圆心，`P`、`Q` 后跟 0–9 逆时针或顺时针绕圆，`K` 后跟终点键；数字连写时重复前一个字母。可以和普通形状串联。MajdataPlay 画不出的路径（如从圆内的节点进出该圆，或 `1A1K1` 这样不离开起点的路径）保留为原文。路径形状已与 MajdataPlay 的计算逐点比较（[D822](../decisions/801-900.md#d822)） |
| 变速 | `<HS*x>`、`<SV*x>` | 记为 `speed_changes` |
| 不跟随星星变速 | `c` | 按 MajSimai，`c` 表示音符不跟随 `<SV*x>` 的星星速度倍率。存入扩展字段，星星轨迹上的标记按轨迹序号记录 |

## 写出

导出时按规范格式重写，而不是逐字还原原文件：

- 每个难度写成 `&inote_N=`，每 4 拍换行，自动选择能精确表示拍位的最小 `{n}`。
- 优先保留原难度编号，也能从已知难度 ID 推断编号。未获得编号的谱面按文档顺序使用 1 至 7 中的空闲编号并报告 `simai.export.assigned_difficulty`，用完时跳过并报告 `simai.export.too_many_charts`。`urg_format_simai::export_difficulties` 和 `Chart.simaiDifficulties` 可查询当前选择对应的编号与读回 ID，ADX 也按此分配。
- 未知的 `&key=value` 命令原样写回。
- 星星时值优先写成 `[B#d:n]` 等与原写法相同的形式；无法用有限小数写出的秒数报告 `simai.export.inexact_number`。
- 谱面的结束标记 `E` 早于最后一个音符、事件、拍号或注释，或与要写出的音符同拍时，把 `E` 写在最后一项之后并报告 `simai.export.end_moved`。这样音符 `1` 与结束标记不会被读成 `1E`。保留的尾注跟在新的结束标记之后（D241、D436）。
- `||sabi` 和 `||s7` 没有 `/`，沿用当前拍号。`||s7 / 8` 读作 7/8。参照 [MajSimai 3.0.1 的拍号解析](https://github.com/TeamMajdata/MajSimai/blob/a0a0c64a3e38ed855201acc7d8ca4b846db2f043/Runtime/Parsing/ChartScanner.cs#L491-L538)，宽松模式取前两段完整整数，额外的段会告警。`||s7/8 verse` 在严格模式下报错，宽松模式读作 7/4。URG 写成单独的 `||s7/4` 和 `|| s7/8 verse` 两行。MajSimai 可以读入零或负数，URG 的拍号要求正数，遇到非正数或超出 32 位有符号整数范围的部分按 4 处理。
- `{n}` 和 `[d:n]` 里的数不超过 2147483647。MajdataPlay 2.1 使用的 MajSimai 3.0 读不了更大的数，会不声不响地跳过整个音符（旧项目 [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart) 按其源码核对）。需要更大的数时，时间和长度取到最近的 1/384 拍并报告 `simai.export.rounded`，误差不超过 1/768 拍。两个时间之间的间隔只能用比 1/384 拍更细的分音写准、又要写超过 64 个逗号时也这样取整，否则一个分母上百万的拍位就要写出上百万个逗号（暂定决策 D65）。分母很大的拍位通常来自从 RPE 转换过来的谱面。

因此往返测试比较的是读取后的语义（音符、拍位、时值、修饰符），不比较文本。

读取 Simai 文件夹或文件时，`maidata.txt` 旁边的 `track.*`、`bg.*`、`pv.*` 成为音频、曲绘和视频资源。在当前目录直接指定 `maidata.txt` 与指定 `./maidata.txt` 一样，均只查找同一层的文件（D406）。与 MajdataPlay 一样，这些文件名不分 ASCII 大小写，`Maidata.TXT`、`Track.MP3` 也能找到，有大小写完全一致的文件时优先用它（D365）。网页库的 `chart.setFile` 逐个添加这三类文件时也忽略主名的 ASCII 大小写，保留实际路径。已有同类资源时须按登记的路径更新，不能用不同路径替换（D408）。写出到文件夹时，第一个音频、曲绘和视频改名为这三个名字，其余资源保留原路径。AstroDX 的 `.adx` 包用同一套规则，见 [AstroDX 谱面包兼容说明](adx.md)。

## 文本编辑

直接读写单个难度时，`parse_chart` 返回的 `trailing_comments` 可原样传给 `write_chart_with_trailing_comments`。`write_chart` 仍用于不带尾注的内容。

编辑器可以把一个难度当作 Simai 文本编辑（D243）。`urg_format_simai::text::chart_text` 给出的文本与导出时写在 `&inote_N=` 之后的内容相同；`apply_chart_text` 读回编辑后的文本，替换该难度的音符、BPM、拍号（`||s3/4`）、其他注释和结束标记 `E`，`&first` 偏移、`&lv_N` 等其他命令和其他难度不变。文本里没有 `(bpm)` 时按该难度原来的第一个 BPM 读，与导入时用 `&wholebpm` 的做法一致。

- 同一拍位上与原来完全相同的音符保留原 ID；其次是同类音符，如改了长度的 Hold 或改了路径的 Slide；其余音符分配比谱面中所有 ID 都大的新 ID。Tap 改成 Hold 等换了类型的音符算新音符。
- 多步编辑时，用 `apply_chart_text_after` 传入 `Project::last_object_id` 提供的最大已用编号。只根据当前谱面分配编号的 `apply_chart_text` 适用于独立调用。Wasm 的 `editSimaiText` 自动使用工程记录（D435）。
- 诊断的位置从文本第 1 行第 1 列算起，分区为该难度的 `inote_N`。
- 读不出的音符与导入时一样保留为原文（`raw`）并报告；BPM 无效或新增对象需要的 ID 超过 `u64` 范围时整段文本不生效。只改已有音符且能沿用 ID 时不需要新编号。

## 已知限制

- 无法识别的音符保留为原文（`raw`），导出 Simai 时写回，转换到其他玩法时报告丢失。
- 触摸区坐标是估算值，只用于跨玩法转换时选择最近的轨道。
- 不解释 `&smsg`、`&freemsg` 等命令。写回时保留重复项、消息内部的换行和空行，统一使用 LF。编辑后若续行去掉前导空白后以 `&` 开始，写出时将该行接到上一行，避免它变成新命令。
- 谱中注释按拍位写回，尾注按原顺序写在 `E` 后面。两类注释都不保留原来的行内位置和行尾空白。`E` 后没有用 `||` 标记的文字不写回。

## 扩展字段

命名空间 `simai`，版本 1。

| 位置 | 字段 | 含义 |
| --- | --- | --- |
| 文档 | `commands` | 未识别的 `&key=value` 命令，按原顺序 |
| 谱面 | `difficulty` | 原难度编号 1–7 |
| 谱面 | `end_beat` | `E` 所在拍位；编辑器插入或删除小节、按秒保持重排时间时随拍位移动（D241） |
| 谱面 | `trailing_comments` | `E` 后每个 `\|\|` 到行末的文本，按原顺序存入字符串数组。没有拍位，`\|\|s3/4` 等写法也不改变拍号。读写编辑扩展中的换行时用空格替代，避免产生新命令（D436） |
| 谱面 | `signatures` | D230 之前存放 `\|\|s` 拍号的位置，每项含 `beat`（拍位）、`numerator`、`denominator`。现在读入 `timing.meters`，不再写这个字段；谱面没有拍号表时，写出仍读取旧文件里的这个字段 |
| 谱面 | `comments` | 其他 `\|\|` 注释，按出现顺序，每项含 `beat`（拍位）和 `text`（`\|\|` 之后到行尾的内容，去掉行尾空白）；写出时在拍号之后、同一拍位的音符之前各占一行，换行换成空格，以 `s` 开头且含 `/` 的内容前加一个空格，免得被读成拍号；编辑器移动拍位时 `beat` 一同移动，删除小节时落在删去范围内的注释收拢到删除点并保留（D241） |
| 音符 | `pseudo_each` | 伪双押中的序号 |
| 音符 | `ignore_speed` | 音符本身的 `c` 标记，即不跟随 `<SV*x>` |
| 音符 | `ignore_speed_tracks` | 带 `c` 标记的星星轨迹序号（从 0 开始） |

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `simai.invalid_utf8` / `simai.invalid_utf16` | 警告 | 文件既不是有效的 UTF-8，也不能按 GBK 或 Shift-JIS 读取（或以 BOM 开头却不是有效的 UTF-16），无效的字节被替换 |
| `simai.legacy_encoding` | 警告 | 文件不是 UTF-8，按 GBK 或 Shift-JIS 读取（消息中注明），写出时改为 UTF-8。能被 Shift-JIS 读通且含平假名或全角片假名、不含半角片假名时按 Shift-JIS，否则能被 GBK 读通时按 GBK，再否则按 Shift-JIS；只有汉字的日文标题会被当作 GBK，读错时先把文件另存为 UTF-8 |
| `simai.missing_bpm` / `simai.late_first_bpm` | 警告 | 第一个 `(bpm)` 之前就有音符，这些音符按 `&wholebpm` 的数值计（没有或无法读取时按 120）；或第一个 BPM 出现在音符之后 |
| `simai.invalid_bpm` / `simai.invalid_division` / `simai.invalid_speed` | 错误 | BPM、拍号或变速数值无法读取 |
| `simai.invalid_offset` | 警告 | `&first` 无法读取，按 0 处理 |
| `simai.invalid_signature` | 警告 | `\|\|s` 后面不是 `3/4` 这样的拍号，读不出的部分按 4 处理，多出的部分不参与拍号计算，原文另存为普通注释 |
| `simai.unreadable_note` / `simai.unknown_note` | 警告 | 音符无法读取，保留原文 |
| `simai.unclosed` | 错误 | 括号未闭合 |
| `simai.unclosed_bracket` | 警告 | `[` 在下一个逗号之前没有闭合，在逗号处结束；缺了 `]` 的音符通常按原文保留，后面的音符照常读取 |
| `simai.text_after_end` | 信息 | `E` 之后有非注释、非空白的文字，提示首次忽略的位置 |
| `simai.duplicate_difficulty` | 警告 | 同一难度出现多次 |
| `simai.overflow` | 错误 | 时间超出可精确表示的范围 |
| `simai.ids_exhausted` | 错误 | 调用 `parse_chart` 时提供的 ID 分配器已耗尽，解析在第一个无法分配 ID 的音符处停止 |
| `simai.missing_music` | 警告 | 歌曲文件夹里没有 `track.*` 音频 |
| `simai.extra_resource` | 警告 | 写出到文件夹时同类资源多于一个，多出的保留原路径 |
| `simai.export.end_moved` | 警告 | 结束标记与音符同拍或过早，已移到最后一项之后 |
| `simai.export.end_added` | 警告 | 编辑后只留下尾注而缺少有效的结束拍位，已在尾注前补上 `E` |
| `simai.export.too_long` | 错误 | 谱面需要超过 1048576 个逗号（通常是某个音符时间异常地晚），拒绝导出 |
| `simai.export.*` | 各级 | 其他导出提示，见上文 |

诊断中的位置写成 `inote_4 11:5`，即命令名加命令内的行和列。
