# 跨玩法转换规则（M1）

> 状态：**暂定。** 这些是 M1 用来验证转换流程和报告格式的初版映射，目标是“能打、可追溯”，不是最佳手感。规则会随试玩反馈调整。实现见 `crates/converter`。

`urg convert` 在目标格式需要不同玩法时自动转换：导出 Simai 时转为圆环式，导出 RPE 时转为判定线式。转换结果里仍保留源玩法的数据：写成 Simai 或 RPE 时目标格式装不下它，但写成 URC 时两种玩法会并存，可用来核对原始动画。导出 URC 时用 `--playfield ring` 或 `--playfield lines` 指定要补上的玩法。

## 策略

- **尽力转换**（`--strategy best-effort`，默认）：能转的都转，其余写入报告。
- **严格**（`--strategy strict`）：遇到第一个“近似”或“丢失”就停止，不写任何文件。“外观”类变化不会触发停止。

## 报告

报告的每一项包括级别、代码、说明、在源文件中的位置，以及转换后生成的对象 ID（`-> #12 #13`）。末尾的汇总给出源对象数、目标对象数，以及精确、近似、丢失、外观变化各有多少。`--report 路径` 另存为 JSON。

| 类别 | 含义 |
| --- | --- |
| 精确 | 时间、位置和类型都保留 |
| 近似（Approximated） | 能打，但位置、类型或手法改变 |
| 丢失（Lost） | 内容被丢弃，或效果在目标玩法中不存在 |
| 外观（Cosmetic） | 只影响观感，不影响判定 |

## 圆环式 → 判定线式

- 生成一条静止判定线，位于 y = -250。8 个按键映射为 8 条轨道，x = (按键 − 4.5) × 150。
- Tap、Hold 保持类型和时间，属于精确转换。
- Touch、Touch Hold 放到离触摸区角度最近的轨道，转为 Tap、Hold（近似，`convert.touch_to_line_note`）。
- Slide 转为星星头位置的 Tap，加上沿轨迹每拍 4 个 Drag，每条轨迹最多 64 个（近似，`convert.slide_to_drags`）。曲线轨迹按折线简化。
- 绝赞、保护（EX）标记丢失（`convert.break_lost`）；地雷删除（`convert.mine_dropped`）；烟花丢失。
- `<HS*x>` 转为判定线流速事件，基础流速为 10（`convert.note_speed_mapped`）；`<SV*x>` 丢失。
- 无法识别的原文音符删除（`convert.raw_dropped`）。

## 判定线式 → 圆环式

- 按 `position_x` 选择最近的 8 条轨道之一，多条判定线合并到同一圆环（`convert.lines_merged`）。
- Tap、Hold 保持类型；不在轨道正中的音符报告 `convert.position_to_key`。
- Flick 转为 Tap（`convert.flick_to_tap`）；Drag 转为对应按键外侧的 Touch `A1`–`A8`（`convert.drag_to_touch`）。
- 假音符删除（`convert.fake_dropped`）。同一时刻同一位置的重叠音符只保留一个（`convert.overlap_dropped`）。
- 判定线移动、旋转、透明度等动画在圆环式中不存在，按判定线报告一次（`convert.line_animation_lost`）。
- 音符的上下方、流速、大小和透明度丢失，按判定线汇总报告（`convert.note_looks_lost`，外观类）。

## 验证

`crates/converter/tests/cross.rs` 和 `apps/cli/tests/cli.rs` 覆盖 M1 要求的四条路径：

1. Simai → URC → Simai：语义不变。
2. RPE → URC → RPE：语义不变，未知字段保留。
3. Simai → RPE：报告能定位到原 `maidata.txt` 中的星星。
4. RPE → Simai：报告列出丢失的判定线事件。
