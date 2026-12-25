# 跨玩法转换规则（M1）

> 状态：**暂定。** 这些是 M1 用来验证转换流程和报告格式的初版映射，目标是“能打、可追溯”，不是最佳手感。规则会随试玩反馈调整。实现见 `crates/converter`。

`urg convert` 在目标格式需要不同玩法时自动转换：导出 Simai 时转为圆环式，导出 RPE 时转为判定线式。转换结果里仍保留源玩法的数据：写成 Simai 或 RPE 时目标格式装不下它，但写成 URC 时两种玩法会并存，可用来核对原始动画。导出 URC 时用 `--playfield ring` 或 `--playfield lines` 指定要补上的玩法。

一次只写出一张谱面的格式只转换将要写出的难度。`--chart` 指定该难度；省略时取第一张目标格式能写出的谱面。转换报告、严格模式和 Mod 使用相同的难度范围。`urg frame` 和 `urg judge` 只变换当前难度，即使省略 `--playfield` 也一样。Simai、ADX 和 URC 默认保留所有难度，`--chart` 可以限定为一张。URC 的 JSON、文件夹和压缩包都保留选中难度的已有玩法、曲目级资源与扩展字段。`urg batch convert --to pez` 同样只转换每个谱包将写出的那一张；批量写出 RPE、MA2 等格式时仍转换全部对应难度，因为每张会各写一个文件。

## 策略

生成音符或辅助判定线需要新的对象 ID。当源谱已用到 `u64` 上限，或剩余编号不足以完成转换时，返回错误。整谱变换 `all-touch` 会在修改星星头之前计算需要的所有新 ID，编号不足时保留原谱（D434）。

- **尽力转换**（`--strategy best-effort`，默认）：能转的都转，其余写入报告。
- **严格**（`--strategy strict`）在玩法映射遇到第一项近似或丢失时停止。最终写出前，CLI、批量预演和网页库还检查编码器已报告的时序、音符和难度损失。独立 RPE 若要舍入 BPM 或偏移，严格模式会停止。PEZ 能精确保存偏移余数时仍可通过。外观变化和缺少素材的提示不触发停止。Rust 调用方分开执行转换与写出时，应在发布字节之前调用 `Strategy::check_export` 检查最终编码诊断。
- **玩法优先**（`--strategy gameplay`）：与尽力转换相同，但默认让音符留在目标玩家习惯的位置，不加演出。圆环式转判定线式时 Touch 直接落在判定线上。
- **表现优先**（`--strategy presentation`）：与尽力转换相同，但默认用额外的判定线和假音符还原源谱的演出：星星旋转下落、Touch 从四面汇聚、烟花画成彩虹线。判定数与尽力转换相同，额外的音符都是假音符。
- **自定义转换**：在任一策略上用下面各节的选项逐项改。没有给出的选项取所选策略的默认值；配置文件里的设置也一样，例如 `strategy = "presentation"` 加 `stars = "plain"`。

判定线式转圆环式时，圆环式无法显示判定线动画，玩法优先和表现优先目前与尽力转换的结果相同。

## 报告

报告的每一项包括级别、代码、说明、在源文件中的位置，以及转换后生成的对象 ID（`-> #12 #13`）。汇总给出参与玩法映射的源对象数、目标对象数，以及精确、近似、丢失、外观变化各有多少。`--report 路径` 另存一份报告：文件名以 `.html` 或 `.htm` 结尾时写成网页，否则写成 JSON。网页不含脚本、不加载外部资源，可以离线打开或附在问题反馈里；按丢失、近似、外观分节列出条目，跟随系统的浅色或深色外观。批量转换用 `--reports html` 或 `--reports json` 在每个输出旁边各写一份报告。

终端、HTML 和 JSON 的 `by_code` 分类统计按诊断代码分别列出 `approximated`、`lost` 和 `cosmetic` 条数。同一音符可以触发多项变化，不能把条目数当成源音符数。精确对象数见 `summary.exact`。批量预演的 `jobs[].changes` 仅在有玩法变化时出现。严格模式失败时，单次和批量 JSON 诊断保留具体错误代码和可用的位置。

| 类别 | 含义 |
| --- | --- |
| 精确 | 时间、位置和类型都保留 |
| 近似（Approximated） | 能打，但位置、类型或手法改变 |
| 丢失（Lost） | 内容被丢弃，或效果在目标玩法中不存在 |
| 外观（Cosmetic） | 只影响观感，不影响判定 |

写入前先检查报告路径（D399）。例如 `-o song.pez --report song.pez` 会失败，原文件保持不变。报告单独写入同目录的临时文件，转换完成后才替换旧报告。批量转换为输出与报告一起选名，即使只有旧报告也按 `--existing` 处理。预演使用相同的选名规则。两份文件分别写入，写报告时发生磁盘故障仍可能留下已经写好的谱面。

保存的报告分开记录玩法变化和文件诊断（D398）。同一玩法在不同文件格式间转换时，玩法映射可为零。即使如此，目标格式仍可能对时间取整、丢失演出或跳过资源。HTML 单列读取、变换和写出诊断。JSON 在 `entries` 和 `summary` 之外增加 `diagnostics` 数组，各项包含 `severity`、`code`、`message` 和可用的 `location`。例如 RPE 转 PBC 的 `pbc.export.time_rounded` 在此数组中，不计为丢失一个音符。

`--json` 标准输出和批量结果仍在原位置提供未删改的诊断。保存的报告会隐藏常见的账号路径、邮箱和密钥值，网页会转义动态文本。分享前仍应检查标题、文件名、谱面内容和其他个人信息。

## 圆环式 → 判定线式

布局沿用作者旧项目 [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart) 在 Phira 上试玩调整过的落键参数（见[来源](#来源)），代码为重新实现。

- 生成一条静止判定线，位于 y = -300。8 个按键映射为 8 条轨道，x = (按键 − 4.5) × 135。
- 音符显示宽度为轨道宽的 95%（RPE `size` ≈ 0.72），相邻轨道的音符不会重叠。
- 判定宽度（RPE `judgeArea`）按 Phira 的判定距离（约 159.5 × `judgeArea` 画布单位）换算：Tap、Hold、Break 约 2 条轨道宽，Touch 3 条（C 区 4 条），Slide 的 Drag 5 条。
- Tap、Hold 保持类型和时间，属于精确转换。
- Touch、Touch Hold 转为所在轨道上方悬空的 Drag、Hold（近似，`convert.touch_to_line_note`）。A1–A8、B1–B8 和 D、E 区对应同序号的轨道，C 区在中间。悬空高度按判定线到画面顶部距离的比例：A 12%、D 20%、E 28%、B 36%、C 45%，越靠圆心越高。Phira 只按沿判定线方向的距离判定，悬空只影响显示。
- Slide 转为星星头位置的 Tap，加上沿判定区的 Drag（近似，`convert.slide_to_drags`）。轨迹依次经过的 A、B、C 判定区作为折点，以每 1/8 拍和每 3/4 条轨道宽至少一个 Drag 为采样目标。两个折点间若有变速，按各段 BPM 分别计算达到这两个目标所需的密度，按累计密度放置中间点。变速点只改变密度，不额外插入判定。中间点的时间对齐到 1/1920 拍，舍入超出轨迹起止拍位时收回到最近的端点。同一拍位内按原轨迹经过的顺序排列，扇形各分支的并行点按轨道从左到右排列，保留最后一个点作为终点。有逐段时值的连接 Slide 在每一段内按路径长度匀速移动，经过判定区的时刻按该段用时计算。只给出总时长时按整条路径长度分配。扇形星星（`w`）拆成到终点及两侧的三条直线分支。MajSimai Slide Code 的路径按 MajdataPlay 的几何计算（D303）。计算判定区时，恰在圆周上的采样点归入外侧区域，直径在所有方向上都按 1,000 等份采样，避免原生与 WebAssembly 的 Drag 时间相差一个网格。
- 每条轨迹最多生成 256 个 Drag，起终点计入上限。同一星星的多条轨迹分别计数，扇形的三个分支共用一份限额。超出时报告 `convert.slide_thinned`，列出该轨迹生成的点。先保留折点，按原采样密度分配其余点。折点本身已超限时，保留每个分支的端点，按采样进度在整条折线上取点。间距可能变大，重合点和与星星头重合的起点仍会合并。
- 绝赞的 Tap 或星星头上方加一个假 Drag 作为标记（`is_fake`，不影响连击和分数），绝赞本身的计分差异仍报告丢失（`convert.break_lost`）。加 `--breaks flick`（`Options::breaks` 为 `flick`，D106）时，绝赞的 Tap 和星星头改为 Flick，不加标记（近似，`convert.break_to_flick`）；绝赞保护的保护标记仍报告丢失。绝赞的 Hold、Touch 和星星路径不受影响。
- 加 `--slide-flicks head`（`Options::slide_flicks` 为 `head`，D278）时，每条可见星星头的 Tap 改为 Flick；加 `--slide-flicks end` 时，每条轨迹的最后一个 Drag 改为 Flick（近似，`convert.slide_flick`）。对应 VISION 音符变换中的“Slide 起点或终点转 Flick”，默认 `none` 不改。隐藏星星头没有 Tap，不受 `head` 影响；已经因 `--breaks flick` 改为 Flick 的绝赞星星头不重复报告。
- 保护（EX）标记丢失；地雷删除（`convert.mine_dropped`）；烟花丢失（`convert.firework_lost`）。
- `<HS*x>` 转为判定线流速事件，基础流速为 10（`convert.note_speed_mapped`）；`<SV*x>` 丢失。
- 无法识别的原文音符删除（`convert.raw_dropped`）。

### 演出选项

以下选项决定是否加入额外的判定线。表中“表现优先”一列是 `--strategy presentation` 的默认值，“玩法优先”一列是 `--strategy gameplay` 的默认值，其余策略的默认值与“尽力转换”一列相同。

| 选项 | 取值 | 尽力转换 | 玩法优先 | 表现优先 |
| --- | --- | --- | --- | --- |
| `--touches` | `hover`、`line`、`converge` | `hover` | `line` | `converge` |
| `--stars` | `plain`、`spin` | `plain` | `plain` | `spin` |
| `--fireworks` | `none`、`lines` | `none` | `none` | `lines` |

- `--touches line`：Touch 转为所在轨道上的普通 Tap，Touch Hold 转为 Hold，与下落式的“Touch 转 Tap”相同（近似，`convert.touch_to_line_note`）。
- `--touches converge`：每个 Touch 用四条不可见的辅助判定线围成正方形，中心在悬空位置，边长为小块宽度的 90%，四块落定时在角上稍有交叠。小块宽为轨道的 60%。上边一块是真音符（Touch 为 Drag，Touch Hold 为 Hold），判定宽度与悬空时相同；下、左、右三块是假 Drag，只用于显示，所以仍只判定一次（近似，`convert.touch_converge`）。四块在 Touch 前 0.8 秒出现，离各自的边小块宽度的 20%，先静止，再越来越快地落到边上：加速度从 0 线性增大，速度随时间平方增长，用 8 段线性速度事件逼近，最高速度按折线下的面积反算，使起点距离准确。Touch Hold 期间保持最高速度。时间不重叠（前一个结束后再留 0.25 秒）的 Touch 共用一组线。下、左、右三条辅助线启用遮挡（RPE 的 `isCover: 1`），假 Drag 在汇聚到位时消失，不会留在画面上或跟着辅助线移动到下一个 Touch（[D461](../decisions/401-500.md#d461)）。 旋转星星、汇聚 Touch 和烟花各自复用辅助线。在同类效果中，若有多组可用，优先选择最早创建的一组，保持输出的编号和绘制顺序。
- `--stars spin`：画成星星的 Tap（`$`、`$$`）和星星头各放在一条专属的不可见判定线上。这条线不滚动，自身从画面顶端外按主判定线的基础流速下落，到判定时刻正好落到主判定线上，同时每秒顺时针转 360°，在判定前 0.25 秒停转并回到水平；Phira 最宽的判定窗口是 ±0.22 秒，整个窗口内与普通 Tap 相同（外观，`convert.star_spin`）。主判定线有 `<HS*x>` 变速时，旋转星星仍按基础流速下落，与其他音符不同步。
- `--fireworks lines`：带烟花的 Touch 在其时刻（Touch Hold 取结束时刻）加 6 条半透明的彩虹色判定线，都穿过 Touch 的位置，初始角度相差 30°；0.06 秒内淡入到透明度 128（满值 255），再用 0.6 秒逆时针转 90°（先快后慢）并淡出。RPE 无法按判定结果触发，所以无论是否击中都会播放（外观，`convert.firework_lines`）。

星星的下落和旋转、Touch 的收拢、烟花的旋转和淡入淡出都按经过的秒数计算。URC 按拍位插值，[Phira 读取 RPE 时先将起止拍位换成秒](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/parse/rpe.rs#L306-L329)。为使两者一致，生成的事件在内部 BPM 变化处切开。Touch 加速的 8 段等长时间也按秒划分，烟花旋转的每段只用原缓动曲线的对应区间（D441）。已有谱面里的事件不随此转换规则拆分。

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
- 真音符最多的那条判定线的流速转为 `<HS*x>`（D273）：各层流速相加，每个流速事件的起点和终点开始一段，每段取起点的流速，事件中途变化的取中点并报告近似；以该线第一个音符到达时的流速为 1，所以圆环式谱面转成判定线再转回来时流速变化不变。流速不大于 0 的段省去。报告 `convert.line_speed_mapped`，有近似、省去，或其他判定线流速不同时为近似类，否则为外观类。
- 音符的上下方、流速、大小、透明度和染色丢失，按判定线汇总报告（`convert.note_looks_lost`，外观类）。
- 判定线有音符且带非默认控制曲线时，按判定线报告一次（`convert.line_controls_lost`，外观类）。

## 暂缓的布局

旧项目还试过以下做法，暂未实现，留待试玩反馈：

- 路径中途的缓动形状：目前 RPE 的 Drag 之间按直线处理。

汇聚型 Touch、星星旋转和烟花彩虹线已作为[演出选项](#演出选项)实现，参数沿用旧项目 2026-11 的六轮 Phira 试玩结果；[Phira 离屏绘制](player-probes.md#phira-离屏绘制)已核对 URG 输出中的 Touch 汇聚和星星旋转，另有[烟花小谱](player-probes.md#单独核对烟花)检查颜色、旋转和淡出，仍需在实际游戏中验证手感。

## 来源

- 圆环式 → 判定线式的参数来自作者旧项目 universal-rhythm-chart（TypeScript，未附许可证，作者本人授权参考）中经过六轮 Phira 试玩的落键布局；Touch 高度顺序与 [mai-falling-mode](https://github.com/urntt/mai-falling-mode) 的 `docs/FALLING-MODE.md` 一致。只参考规则和数值，代码为重新实现。
- Phira 的判定距离、坐标和偏移行为按 Phira 源码核对（GPL-3.0，只参考行为），详见 [RPE 兼容说明](rpe.md#与-phira-行为的对照)。

## 验证

`crates/converter/tests/cross.rs` 和 `apps/cli/tests/cli.rs` 覆盖 M1 要求的四条路径：

1. Simai → URC → Simai：语义不变。
2. RPE → URC → RPE：语义不变，未知字段保留。
3. Simai → RPE：报告能定位到原 `maidata.txt` 中的星星。
4. RPE → Simai：报告列出丢失的判定线事件。

《Unary》的真实谱面核对见[兼容性清单](README.md#unary)。其中 `--chart remaster --to pez` 的报告只含 `inote_6`，默认 `--to pez` 只含 Basic 的 `inote_2`。网页转换器遵循相同规则。`--keep-source` 或网页的“在包内保留原谱”仍会附带含全部难度的原文档。
