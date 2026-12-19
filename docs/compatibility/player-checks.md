# 播放器实测清单

> 状态：暂定（D71）。本页是[项目交接](../handoff.md#下一步从哪里继续)第 3 步的操作清单，需要维护者在真实播放器上完成。

自动化测试只能确认 URG 按格式说明和参考实现的读法读回同一张谱面，不能确认播放器的画面和手感。本页列出用现有样谱生成输出、放进播放器核对的步骤，以及每项要看什么。核对结果写回各格式的兼容说明，必要时修改[兼容性清单](README.md)中的等级。

## 准备

1. 安装 `urg`，见[用户手册](../user-guide.md#用命令行处理谱面)。
2. 样谱不带音频和曲绘，播放器通常要求有音频。复制样谱文件夹，放进一段足够长的音频和一张图片，文件名按各格式的约定：

```bash
mkdir -p work out
cp -r tests/samples/simai/features work/simai
cp -r tests/samples/rpe/features work/rpe
# 两分钟的静音和一张纯色图片，内容不影响核对
ffmpeg -f lavfi -i anullsrc=r=44100:cl=stereo -t 120 work/simai/track.mp3
ffmpeg -f lavfi -i color=c=gray:s=1280x720 -frames:v 1 work/simai/bg.png
cp work/simai/track.mp3 work/rpe/music.ogg
cp work/simai/bg.png work/rpe/illustration.png
```

`work/rpe/music.ogg` 的扩展名与内容不符，若播放器拒绝，用 `ffmpeg` 另转一份 Ogg 音频。

## 生成输出

加了 `--report` 的命令会同时生成 HTML 转换报告。除玩法变化外，注意核对报告中单列的格式写出诊断。

```bash
# 原格式往返：写回原玩法，核对与原谱是否一致
urg convert work/rpe --to pez -o out/rpe.pez
urg convert work/simai --to adx -o out/simai.adx
urg convert work/simai --to simai -o out/simai-again

# 圆环式转判定线式，三种策略各一份（D23、D39）
urg convert work/simai --to pez -o out/simai-best.pez --report out/simai-best.html
urg convert work/simai --to pez -o out/simai-gameplay.pez --strategy gameplay --report out/simai-gameplay.html
urg convert work/simai --to pez -o out/simai-presentation.pez --strategy presentation --report out/simai-presentation.html

# 判定线式转圆环式（D25）
urg convert work/rpe --to adx -o out/rpe-ring.adx --report out/rpe-ring.html
urg convert work/rpe --to simai -o out/rpe-ring --report out/rpe-ring-simai.html

# 同一张谱面使用其他编码，直接输出带资源的 Phira 谱面包（D397）
urg convert work/rpe --to pez --pez-format pec -o out/rpe-pec.pez --report out/rpe-pec.html
urg convert work/rpe --to pez --pez-format pgr -o out/rpe-pgr.pez --report out/rpe-pgr.html
urg convert work/rpe --to pez --pez-format pbc -o out/rpe-pbc.pez --report out/rpe-pbc.html
```

四个 `rpe*.pez` 谱面包均可直接交给 Phira 测试。它们的音频和曲绘相同，内嵌的谱面编码不同。检查目标格式的读回结果时不要加 `--keep-source`，否则 URG 会优先恢复原始谱面。

## 核对项目

每一项记录播放器名称、版本、所用文件和结果（一致、可以接受的差异、错误）。

### 判定线式（Phira）

| 项目 | 看什么 |
| --- | --- |
| 时间 | 音符到达判定线的时刻与音频对齐；偏移、BPM 变化后的音符没有整体提前或推后 |
| 音符种类与位置 | Tap、Hold、Flick、Drag 的种类、横向位置、在线的哪一侧；Hold 的长度 |
| 判定线动画 | 移动、旋转、不透明度、流速变化，以及缓动曲线的形状；父线带动子线 |
| 音符属性 | 大小、流速倍率、`yOffset`、可见时间、不透明度、假音符不计入判定；大小只加宽音符，信息文件开启 `noteUniformScale` 时也加高（D335） |
| 判定线长度 | 没有贴图的判定线长度：RPE 4000 个画布单位，官方谱面 5175，PEC 5278.5，PBC 按谱面设置，再乘谱面包的 `lineLength` / 6（D333、D334）；官方谱面在非 3:2 屏幕上按屏幕高度量，占屏幕宽度的比例会与 `urg frame` 的图片不同 |
| 扩展事件与控制曲线 | 缩放、颜色、文字、倾斜；`alphaControl` 等控制曲线 |
| PEC、官方谱面、PBC | 除判定线长度外，与同一张谱面的 RPE 输出逐项相同；PBC 尤其注意流速和 Hold 长度 |

### 圆环式（MajdataPlay、AstroDX）

| 项目 | 看什么 |
| --- | --- |
| 时间 | 音符到达判定圈的时刻与音频对齐；`&first` 偏移正确 |
| 音符 | Tap、Hold、Touch、Touch Hold、Slide 的位置和时值；绝赞、保护（EX）、伪双押 |
| Slide | 各种路径的形状、星星出发时间和移动时长；MajSimai Slide Code 的路径（与 MajdataPlay 的画面差别最大的是判定线与侧圆之间的过渡） |
| 变速 | `<HS*x>` 与 `<SV*x>` |
| 关卡 | `.adx` 中的关卡名、难度和等级 |

### 跨玩法转换

| 项目 | 看什么 |
| --- | --- |
| 圆环式转判定线式的布局 | 8 条轨道的宽度与位置、判定线高度、Touch 的悬空高度、Slide 生成的 Drag 是否连续、音符是否重叠（D23） |
| 玩法优先与表现优先 | 玩法优先时 Touch 落在判定线上；表现优先时 Touch 四面汇聚、星星旋转下落、烟花彩虹线的效果，且这些额外的音符不计入判定（D39） |
| 判定线式转圆环式 | 选键是否符合音符在判定时的屏幕位置；Flick 转绝赞保护 Tap；相继的 Drag 连成的星星；被占用按键的处理（D25） |
| 报告 | HTML 报告列出的丢失和近似项与实际画面一致，没有漏报 |

## 记录结果

- 发现差异时，先确认是播放器的行为还是 URG 的问题：用同一份输出在另一个播放器或同一播放器的另一个版本上对比。
- URG 的问题写成 GitHub Issue，附上命令、输出文件和播放器版本。修复时按[开发规范](../../AGENTS.md#测试)补充回归测试。
- 核对通过的项目写进对应格式的兼容说明，去掉“尚未用播放器核对”的说明，并在[兼容性清单](README.md)中更新等级。
