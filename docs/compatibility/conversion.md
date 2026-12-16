# 跨玩法转换规则（M1）

> 状态：**暂定。** 这些是 M1 用来验证转换流程和报告格式的初版映射，目标是“能打、可追溯”，不是最佳手感。规则会随试玩反馈调整。实现见 `crates/converter`。

`urg convert` 在目标格式需要不同玩法时自动转换：导出 Simai 时转为圆环式，导出 RPE 时转为判定线式。转换结果里仍保留源玩法的数据：写成 Simai 或 RPE 时目标格式装不下它，但写成 URC 时两种玩法会并存，可用来核对原始动画。导出 URC 时用 `--playfield ring` 或 `--playfield lines` 指定要补上的玩法。

## 策略

- **尽力转换**（`--strategy best-effort`，默认）：能转的都转，其余写入报告。
- **严格**（`--strategy strict`）：遇到第一个“近似”或“丢失”就停止，不写任何文件。“外观”类变化不会触发停止。

## 报告

报告的每一项包括级别、代码、说明、在源文件中的位置，以及转换后生成的对象 ID（`-> #12 #13`）。末尾的汇总给出源对象数、目标对象数，以及精确、近似、丢失、外观变化各有多少。`--report 路径` 另存一份报告：文件名以 `.html` 或 `.htm` 结尾时写成网页，否则写成 JSON。网页不含脚本、不加载外部资源，可以离线打开或附在问题反馈里；按丢失、近似、外观分节列出条目，跟随系统的浅色或深色外观。批量转换用 `--reports html` 或 `--reports json` 在每个输出旁边各写一份报告。

| 类别 | 含义 |
| --- | --- |
| 精确 | 时间、位置和类型都保留 |
| 近似（Approximated） | 能打，但位置、类型或手法改变 |
| 丢失（Lost） | 内容被丢弃，或效果在目标玩法中不存在 |
| 外观（Cosmetic） | 只影响观感，不影响判定 |

## 圆环式 → 判定线式

布局沿用作者旧项目 [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart) 在 Phira 上试玩调整过的落键参数（见[来源](#来源)），代码为重新实现。

- 生成一条静止判定线，位于 y = -300。8 个按键映射为 8 条轨道，x = (按键 − 4.5) × 135。
- 音符显示宽度为轨道宽的 95%（RPE `size` ≈ 0.72），相邻轨道的音符不会重叠。
- 判定宽度（RPE `judgeArea`）按 Phira 的判定距离（约 159.5 × `judgeArea` 画布单位）换算：Tap、Hold、Break 约 2 条轨道宽，Touch 3 条（C 区 4 条），Slide 的 Drag 5 条。
- Tap、Hold 保持类型和时间，属于精确转换。
- Touch、Touch Hold 转为所在轨道上方悬空的 Drag、Hold（近似，`convert.touch_to_line_note`）。A1–A8、B1–B8 和 D、E 区对应同序号的轨道，C 区在中间。悬空高度按判定线到画面顶部距离的比例：A 12%、D 20%、E 28%、B 36%、C 45%，越靠圆心越高。
- Slide 转为星星头位置的 Tap，加上沿判定区的 Drag（近似，`convert.slide_to_drags`）。轨迹依次经过的 A、B、C 判定区作为折点，相邻 Drag 的间隔不超过 1/8 拍，也不超过 3/4 条轨道宽；时间对齐到 1/1920 拍。过长的星星每条轨迹最多 256 个 Drag，均匀抽稀。扇形星星（`w`）拆成到终点及两侧的三条直线轨迹。
- 绝赞的 Tap 或星星头上方加一个假 Drag 作为标记（`is_fake`，不影响连击和分数），绝赞本身的计分差异仍报告丢失（`convert.break_lost`）。
- 保护（EX）标记丢失；地雷删除（`convert.mine_dropped`）；烟花丢失。
- `<HS*x>` 转为判定线流速事件，基础流速为 10（`convert.note_speed_mapped`）；`<SV*x>` 丢失。
- 无法识别的原文音符删除（`convert.raw_dropped`）。

## 判定线式 → 圆环式

规则同样沿用 universal-rhythm-chart 的设计，代码为重新实现。下面写的是默认做法，以下几项可以在 `urg convert` 中更改（库中为 `urg_converter::Options`）：

| 选项 | 取值 | 作用 |
| --- | --- | --- |
| `--lanes` | `screen`（默认）、`line` | 按判定时的屏幕位置，或按音符在判定线上的位置选键 |
| `--lane-width` | 正数 | 每条轨道的宽度（画布单位），不再按谱面拟合 |
| `--drags` | `slide`（默认）、`tap` | 相继的 Drag 连成星星，或每个 Drag 都转为保护 Tap |
| `--flicks` | `break-ex`（默认）、`break`、`ex`、`tap` | Flick 转成绝赞保护、绝赞、保护或普通 Tap |

- 按音符**判定时在屏幕上的横坐标**选键：计算判定线在该拍的位置和旋转（各层相加，子线跟随父线，规则见 [`urg_urc::animation`](../../crates/urc/src/animation.rs)），再取音符沿线位置在屏幕上的 x。音符的 `y_offset` 只影响显示，不参与选键。
- 屏幕从左到右分成 8 条轨道，第 n 条对应按键 n。轨道宽度按谱面拟合，使最外侧的音符落在第 1、8 条轨道正中；但不窄于[圆环式 → 判定线式](#圆环式--判定线式)使用的轨道宽（1350 宽画布上为 135），最宽为画布宽的 1/7（最外侧音符在画布边缘时）。旧项目的下限是画布宽的 1/14；这里提高下限，让圆环式谱面转过去再转回来仍在原来的按键上，代价是只用画面中间的谱面不会被拉开到全部 8 个按键。多条判定线合并到同一圆环（`convert.lines_merged`）。
- Tap、Hold 保持类型；不在轨道正中的音符报告 `convert.position_to_key`，说明中给出拟合后的轨道总宽。
- Flick 转为绝赞保护（Break EX）Tap（`convert.flick_to_tap`）。
- 相继出现的 Drag（间隔不超过 1/2 拍、相距不超过 1.5 条轨道）连成路径。路径起点之前 1/2 拍内、1.5 条轨道内（同一拍时 0.75 条内）最近的 Tap 成为它的星星头。
  - 路径跨越轨道时转为沿外圈的星星（`convert.drags_to_slide`）：按键号增大为顺时针。路径回头超过半条轨道算一次折返，在折返处拆成多条星星；只有第一条带星星头，其余隐藏星星头并提前一拍出现。没有星星头的路径同样隐藏星星头。
  - 路径不离开一条轨道时转为 Hold（持续 1/2 拍以上）或 Tap（`convert.drags_to_hold`）；没有星星头时加保护（EX）。
  - 单独的 Drag 转为保护 Tap（`convert.drag_to_ex_tap`）。
- 按时间顺序分配按键；同一拍先放带星星头的星星，再放 Hold、Tap、无星星头的星星。按键在该时刻已被占用（同时的音符或未结束的 Hold）时改用最近的空闲按键（`convert.key_taken`），8 个都被占用时删除（`convert.no_free_key`）。由 Drag 转来、按键在这段时间内已被按住的音符不再写出（`convert.drag_covered`），因为那次按压已满足它的要求。
- 假音符删除（`convert.fake_dropped`）。
- 判定线的 `bpm_factor` 与 Phira 一样被忽略，音符按写下的拍位放置（`convert.bpm_factor_ignored`）。
- 判定线移动、旋转、透明度等动画在圆环式中不存在，按判定线报告一次（`convert.line_animation_lost`）；音符已按判定时的屏幕位置放置。
- 音符的上下方、流速、大小和透明度丢失，按判定线汇总报告（`convert.note_looks_lost`，外观类）。

## 暂缓的布局

旧项目还试过以下做法，暂未实现，留待试玩反馈：

- 路径中途的缓动形状：目前 RPE 的 Drag 之间按直线处理。
- 汇聚型 Touch 用四条辅助判定线从两侧汇向目标位置。
- 星星头旋转用的独立旋转判定线。
- 烟花用的彩虹判定线演出。

## 来源

- 圆环式 → 判定线式的参数来自作者旧项目 universal-rhythm-chart（TypeScript，未附许可证，作者本人授权参考）中经过六轮 Phira 试玩的落键布局；Touch 高度顺序与 [mai-falling-mode](https://github.com/urntt/mai-falling-mode) 的 `docs/FALLING-MODE.md` 一致。只参考规则和数值，代码为重新实现。
- Phira 的判定距离、坐标和偏移行为按 Phira 源码核对（GPL-3.0，只参考行为），详见 [RPE 兼容说明](rpe.md#与-phira-行为的对照)。

## 验证

`crates/converter/tests/cross.rs` 和 `apps/cli/tests/cli.rs` 覆盖 M1 要求的四条路径：

1. Simai → URC → Simai：语义不变。
2. RPE → URC → RPE：语义不变，未知字段保留。
3. Simai → RPE：报告能定位到原 `maidata.txt` 中的星星。
4. RPE → Simai：报告列出丢失的判定线事件。
