# MA2 谱面兼容说明

> 状态：M2，对应 `urg-format-ma2` 0.1.0-alpha.1（暂定决策 D49）。记录的字段顺序参考 MaiConverter（MIT），连接星星和时间换算的行为另参考 Neskol 的 MaiLib（GPL-2.0，只参考行为，不使用其代码）。

MA2（`.ma2`）是 maimai 街机谱面使用的文本格式，每行一条记录，字段之间用制表符分隔。文件开头是文件头（`VERSION`、`FES_MODE`、`BPM_DEF`、`MET_DEF`、`RESOLUTION`、`CLK_DEF`、`COMPATIBLE_CODE`），然后是 BPM 与拍号变化、每行一个音符，最后是 `T_REC_TAP` 这类统计行。`urg-format-ma2` 把它读成圆环式玩法的 URC 谱面，也能把圆环式谱面写回 MA2，所以 MA2 与 Simai、RPE 之间可以互相转换。

## 识别

第一条非空记录是 `VERSION` 的文本算 MA2，开头的 UTF-8 BOM 会被忽略。命令行按扩展名 `.ma2` 识别，其他扩展名和标准输入在 Simai 之后、RPE 之前按内容尝试 MA2。文件夹里没有 `urc.json`、`maidata.txt` 或 Phira 信息文件时，`.ma2` 文件排在 `.json`、`.pec` 和 `.pbc` 之后尝试。

## 时间

- 位置写成“小节、刻”。一小节有 `RESOLUTION` 刻（通常是 384），无论拍号是什么都等于 4 拍，所以拍位 = (小节 × 分辨率 + 刻) × 4 / 分辨率。刻等于分辨率时算作下一小节的开头。
- 第 0 小节第 0 刻是谱面的第 0 拍，与 MaiLib 一致。MaiConverter 写 Simai 时把第 1 小节作为开头，两者差一小节；这一点尚未用游戏实际数据核实。
- 时值（Hold 长度、星星等待和滑动时间）同样按刻记录，随谱面的 BPM 变化，读成以拍计的时长。
- `MET` 拍号行不影响时间，读入谱面的拍号表 `timing.meters`（D232），所以与 Simai 互转时拍号随之保留；只有一行开头的 4/4 时等于没有拍号。写出时按拍号表写 `MET`，第一个拍号不在第 0 小节开头时先写一行 4/4。D232 之前的文件把拍号存在扩展字段 `ma2.meters`，谱面没有拍号表时仍读取它写出。

## 读取范围

| 内容 | MA2 记录 | URC |
| --- | --- | --- |
| 版本 | `VERSION` 的两个版本号 | 扩展字段 `ma2.version`，写出时保留第一个 |
| 节日模式 | `FES_MODE` 为 1 | 扩展字段 `ma2.fesMode` |
| 分辨率、时钟、兼容代码、默认拍号 | `RESOLUTION`、`CLK_DEF`、`COMPATIBLE_CODE`、`MET_DEF` | 与默认值不同时存入 `ma2.resolution`、`ma2.clock`、`ma2.compatibleCode`、`ma2.meterDefault` |
| BPM | `BPM 小节 刻 数值` | 速度表 |
| 拍号 | `MET 小节 刻 分子 分母` | 拍号表 |
| Tap、星星 | `TAP`、`STR` | Tap，星星为 `star` 样式 |
| Hold | `HLD` | Hold |
| Touch、Touch Hold | `TTP`、`THO` 的区域、烟花和大小 | Touch、TouchHold；区域 A–E 与编号对应，C 区不看编号；大小不是 `M1` 时存入音符的扩展字段 `ma2.size` |
| 修饰符 | 1.04 起的前缀 `NM`、`BR`（绝赞）、`EX`（保护）、`BX`（绝赞加保护） | `is_break`、`is_ex` |
| 旧版记录名 | 1.02、1.03 的 `BRK`、`XTP`、`BST`、`XST`、`XHO` 和不带前缀的名称 | 同上 |
| 滑动 | 十三种滑动代码，起点、等待、时长、终点 | 星星的一条轨迹；见下表 |
| 星星头 | 与滑动同一刻、同一键的 `STR` | 滑动的星星头，修饰符取自这一行；没有 `STR` 但有 `TAP` 时为 Tap 头，都没有时为渐显的无头星星 |
| 连接星星 | `CN` 前缀的滑动，开始于上一段结束的刻和键 | 同一条轨迹的下一段，每段各有时长 |
| 统计行 | `T_REC_*`、`T_NUM_*`、`T_JUDGE_*`、`TTM_*`，以及 `BPM_DEF`、`CLK` | 由音符推算，不读取 |
| 不认识的记录 | 其他记录名 | 原文存入 `ma2.records` 并报告，写出时追加在音符之后 |

| 滑动代码 | 形状 | Simai |
| --- | --- | --- |
| `SI_` | 直线 | `-` |
| `SCL`、`SCR` | 沿外圈逆时针、顺时针 | `<`、`>`（随起点所在半圈而定） |
| `SUL`、`SUR` | 绕中心逆时针、顺时针 | `p`、`q` |
| `SSL`、`SSR` | 闪电形与其镜像 | `s`、`z` |
| `SV_` | 经过中心 | `v` |
| `SXL`、`SXR` | 大圈逆时针、顺时针 | `pp`、`qq` |
| `SLL`、`SLR` | 经过起点逆时针、顺时针第二个键的折线 | `V` |
| `SF_` | 扇形 | `w` |

- 同一刻、同一键开始的几条滑动共用一个星星头。
- 音符按时间排序，时间相同时保持文件中的顺序。来源映射记录每个音符所在的行，星星记录星星头或第一条滑动中较早的一行。

## 写出

- 写出 1.04 版的记录名，`VERSION` 的第二个版本号原来是 1.05 或更新时保留。文件头、BPM 与拍号、音符三部分之间各空一行，换行为 LF，不写统计行。
- 分辨率默认 384，读入时记录了其他分辨率则沿用。不落在刻上的时间取最近的刻并报告一次。
- BPM 写三位小数；`BPM_DEF` 依次写第一个 BPM、持续最久的 BPM、最大值和最小值。
- 一张谱面写成一个文件。`urg convert` 写 `--chart` 选中的谱面（默认第一张圆环式谱面）；`urg batch convert --to ma2` 遇到有多张谱面的曲子时，每张存为以谱面 ID 命名的 `.ma2`。
- 只有总时长的多段星星（如 Simai 的 `1-3-5[2:1]`）按每段路径的长度分配时间，各段之和与原时长相等，并报告 `ma2.export.split_duration`。
- MA2 不记录连接星星接在哪条滑动后面，读取时接到同一刻在同一键结束的滑动上。写出时若另有一段滑动恰好在连接星星开始的刻和键结束，读取方可能接错，报告 `ma2.export.ambiguous_connection`（暂定决策 D64）。

## 诊断代码

| 代码 | 级别 | 含义 |
| --- | --- | --- |
| `format.unreadable` | 错误 | 第一条记录不是 `VERSION`，或速度表无效 |
| `ma2.invalid_utf8` | 警告 | 文件不是有效的 UTF-8；无效字节被替换 |
| `ma2.missing_resolution` | 警告 | 没有 `RESOLUTION`；按 384 处理 |
| `ma2.invalid_resolution` | 警告 | 分辨率不是 1 到 1000000 的整数；按 384 处理 |
| `ma2.missing_bpm` | 警告 | 没有 BPM 行；按 120 BPM 处理 |
| `ma2.late_bpm` | 警告 | 第一个 BPM 不在开头；从开头起使用这个 BPM |
| `ma2.duplicate_bpm` | 警告 | 两行 BPM 在同一时间；使用后一行 |
| `ma2.invalid_record` | 警告 | 记录缺少字段或数值无效（如键不在 0–7、区域不是 A–E）；跳过这一行 |
| `ma2.unknown_record` | 警告 | 不认识的记录；原文保留并写回 |
| `ma2.unattached_connection` | 警告 | 连接星星接不上任何滑动；读成单独的无头星星 |
| `ma2.export.rounded` | 警告 | 有时间不在刻上；取最近的刻 |
| `ma2.export.bpm_rounded` | 警告 | BPM 无法用三位小数准确写出；四舍五入 |
| `ma2.export.split_duration` | 警告 | 多段星星只有总时长；按路径长度分配 |
| `ma2.export.ambiguous_connection` | 警告 | 连接星星开始的刻和键上还有另一段滑动结束；读取时可能接到那段滑动上 |
| `ma2.export.bend` | 警告 | 折线星星的拐点不在起点旁第二个键；写成两段直线 |
| `ma2.export.slide_code` | 警告 | MA2 没有 Slide Code；按路径经过的 A 节点（即按键）写成几段直线，不经过其他按键又回到起点时写成一整圈 |
| `ma2.export.mine` | 警告 | MA2 没有地雷音符；写成普通音符 |
| `ma2.export.ex_slide` | 警告 | MA2 没有保护滑动；去掉保护 |
| `ma2.export.rotating_star` | 警告 | MA2 没有旋转星星；写成普通星星 |
| `ma2.export.hidden_head` | 警告 | 不渐显的无头星星写成渐显的 |
| `ma2.export.raw` | 警告 | 来自其他格式、保留原文的音符无法写出；跳过 |
| `ma2.export.empty_slide` | 警告 | 没有任何路径段的轨迹；跳过 |
| `ma2.export.negative_beat` | 警告 | 第 0 拍之前的音符；跳过 |
| `ma2.export.speed_changes` | 警告 | MA2 没有变速；不写出 |
| `ma2.export.offset` | 警告 | MA2 没有音频偏移；不写出 |

## 已知限制

- 第 0 小节对应的时间、`MET` 是否影响游戏中的小节线，都还没有用游戏实际数据核实。
- 不写统计行。游戏是否需要这些行、各项的算法，参考实现之间并不一致，所以暂不生成。
- 尚未用游戏实际使用的文件逐项核对；样谱 `tests/samples/ma2/features/chart.ma2` 由贡献者按参考实现的写法手写。
