# URG 用户手册（User Guide）

## 中文

中文 | [English](#english) | [项目首页](../README.md#中文)

> **设计阶段草案。** 除命令行工具 `urg` 外，以下流程描述计划中的使用体验，尚无可供操作的版本。`urg` 目前只能从源码构建，见[用命令行处理谱面](#用命令行处理谱面)。

## 用命令行处理谱面

`urg` 读写 Simai（`maidata.txt`）、maimai 的 MA2（`.ma2`）、RPE（`.json`）、PhiEdit 的 PEC（`.pec`）、Phigros 官方谱面（`.json`）、Phira 谱面包（`.pez`，或含 `info.yml` 的文件夹）、AstroDX 谱面包（`.adx`）、Phira 二进制谱面（`.pbc`）和 URC（`.urc`），不需要图形环境、音频设备或网络。预编译版本将发布在 [GitHub Releases](https://github.com/urntt/universal-rhythm-game/releases)，提供 Windows、Linux 和 macOS 的 x86_64 与 ARM64 版本：下载对应平台的压缩包，解压后把 `urg`（Windows 上为 `urg.exe`）放到 `PATH` 中的文件夹即可，`SHA256SUMS` 可用来校验下载是否完整。发布之前，或想用最新代码时，安装 [Rust](https://www.rust-lang.org/tools/install) 后从源码安装：

```bash
# 直接从 GitHub 安装
cargo install --locked --git https://github.com/urntt/universal-rhythm-game urg-cli
# 或在克隆的仓库根目录安装
cargo install --locked --path apps/cli
```

1. **查看与校验。** `urg info <谱面>` 显示曲目信息、BPM、拍号、各类音符数量和每张谱面的内容哈希。内容哈希只由音符、时间和影响操作的内容决定，改曲名、换曲绘、重新打包或无损转换格式后不变，URG 用它关联本地成绩。`urg analyze <谱面>` 分析每张谱面的难度来源：平均和最密集处每秒多少个音符、多押和长音符各占多少、多少音符不在整拍或半拍上、BPM 范围和变速次数，并换算成六个 0 到 1 的难度雷达轴，还会列出判定线在任意 1 秒内闪烁超过 3 次的段落，供对闪光敏感的玩家参考，以及一只手要在很短时间内横扫判定线的地方：URG 按两只手估算谁接哪个音符，移动半条线以上、速度超过每秒 3 个线宽时列出，并注明另一只手是否正忙，例如圆环谱的 8 号键和 1 号键转成下落式后分在两端。这是供试玩参考的提示，不代表谱面有错；`--chart <ID>` 只分析一张，`--json` 输出可供程序读取的结果。`urg validate <谱面>` 列出全部问题和位置，有错误时退出码为 1。加 `--fingers <数量>` 时还会提醒圆环谱中同时需要超过这么多根手指的段落，并指出段落第一个音符的位置：Tap、星星头和 Touch 只在判定时刻占一根手指，Hold 和移动中的星星从开始占到结束。这只是提醒，不影响退出码。`urg batch validate` 也接受 `--fingers`。`urg diff <谱面A> <谱面B>` 逐项列出两张谱面的差异，两张可以是不同格式，例如原谱和转换、往返后的结果：对象 ID 不同不算差异，音符按所在位置（圆环，或列表中同一位置的判定线）和拍位比较，小于百万分之一的数值误差忽略；同一拍上一个音符变了只显示变了的字段，例如 `position_x 0.0 -> 0.5`。BPM 不同时，同一时刻的音符因拍位不同会显示为删除加新增。有差异时退出码为 1。AstroDX 谱面包里有多个关卡时，`urg info` 会列出它们并默认读取第一个，`--level <文件夹名>` 改读其他关卡（`.` 表示包的顶层），`urg validate`、`urg import` 和 `urg convert` 同样接受这个选项。
2. **转换。** `urg convert <谱面> --to rpe -o out/ --report report.json` 把 Simai 转为 RPE（报告文件名改为 `report.html` 则写成可在浏览器中查看的网页），反方向用 `--to simai`。默认尽可能还原，并在报告里逐项列出近似处理和损失；加 `--strategy strict` 时，遇到无法准确表达的内容就停止，不写任何文件。`--strategy gameplay`（玩法优先）让音符留在目标玩家习惯的位置，`--strategy presentation`（表现优先）用额外的判定线还原星星旋转、Touch 汇聚和烟花等演出。Simai 转 RPE 时也可以单独选择：`--touches` 选 Touch 的画法（`hover` 悬空、`line` 落在判定线上、`converge` 四面汇聚），`--stars spin` 让星星旋转下落，`--fireworks lines` 把烟花画成彩虹线，`--breaks flick` 把绝赞 Tap 和绝赞星星头改为 Flick；没有给出的选项取所选策略的默认值，详见[跨玩法转换规则](compatibility/conversion.md#演出选项)。RPE 转 Simai 时可以调整映射：`--lanes line` 按音符在判定线上的位置选键（默认 `screen`，按判定时在屏幕上的位置），`--lane-width 150` 指定每条轨道的宽度，`--drags tap` 把每个 Drag 都转为保护 Tap，`--flicks` 选择 Flick 转成什么（`break-ex`、`break`、`ex` 或 `tap`）。`--to ma2` 写出 maimai 的 MA2 谱面：输出名以 `.ma2` 结尾时写成单个文件，否则写成含 `chart.ma2` 的文件夹；一次只写一张谱面，可用 `--chart` 选择，转换前后的差异见 [MA2 兼容说明](compatibility/ma2.md)。`--to pez` 写出 Phira 谱面包：输出名以 `.pez` 结尾时写成压缩包，否则写成文件夹，包内有 `info.yml`、`chart.json` 和资源。读取 `.pez` 时支持其中的 RPE、PEC、Phigros 官方谱面和 PBC。`--to pec` 写出 PhiEdit 的 PEC：输出名以 `.pec` 结尾时写成单个文件，否则写成含 `chart.pec` 的文件夹，一次只写一张谱面；PEC 表达不了的父线、扩展事件和多个事件层等会逐项报告，见 [PEC 兼容说明](compatibility/pec.md#写出)。`--to pgr` 写出 Phigros 官方谱面：输出名以 `.json` 结尾时写成单个文件，否则写成含 `chart.json` 的文件夹；官方事件都是线性的，缓动会切成直线段，BPM 变化按秒换算，见 [官方谱面兼容说明](compatibility/pgr.md#写出)。`--to pbc` 写出 Phira 二进制谱面：输出名以 `.pbc` 结尾时写成单个文件，否则写成含 `chart.pbc` 的文件夹，一次只写一张谱面；数值按 Phira 读 RPE 谱面的方式换算，曲线流速等表达不了的内容会报告，见 [PBC 兼容说明](compatibility/pbc.md#写出)。用数学表达式写的缓动（如 `sin(p * tau)`）在写出 RPE、PEC、官方谱面和 PBC 时拆成每拍 16 段直线，并给出警告；跟随连击、命中、Miss 或音乐的表达式（如 `exp(-hit * 8)`）按还没有命中、音乐无声时的样子写出，并另给一条警告。URC 里可以让子判定线沿屏幕坐标轴跟随父线，父线转动时子线不绕着转；RPE 和 PBC 表达不了，写出时改为随父线转动，同样给出警告。判定线的判定位置也可以与画面上的位置分开运动，例如画面上的线在转，判定区域保持水平；RPE、PEC、官方谱面和 PBC 只能写出画面上的动画，音符改在画面上的位置判定，并给出警告。转换结果还可以加上变换：`--mirror left-right` 或 `--mirror up-down` 左右或上下镜像，`--rotate 2` 顺时针转两格（每格 45°，负数逆时针；判定线谱面只能转半圈，即 4 的倍数），`--random 42` 按种子随机选一种镜像或旋转（同一种子结果相同，不会选到原谱；判定线谱面只在两种镜像和半圈旋转中选），`--shuffle 42` 按种子给每个圆环音符单独换位置（逐音符乱序，同一时刻的音符和按住 Hold 期间的音符不会落在同一个键上，所有键都被占用时留在原处并给出警告；判定线谱面不变），`--notes all-break`、`all-ex` 或 `all-touch` 把每个圆环音符改成绝赞、保护或 Touch，`--notes no-slide-heads` 去掉所有星星头，`--notes touch-to-tap` 把 Touch 改成同号键上的 Tap 或 Hold（C 区没有对应的键，保持不变；落在同一时刻已被占用的键上的会被删除，并给出警告）。音符变换只对圆环式音符生效，输出为 RPE 等判定线格式时给出警告。`--random-types 42` 按种子随机改变每个音符的类型：圆环式音符各自随机成为或不成为绝赞和保护，判定线谱面的 Tap、Drag 和 Flick 随机换成三者之一，Hold 保持不变。依次执行镜像、旋转、随机变换、逐音符乱序、音符变换和随机音符类型，批量转换同样适用。
3. **保留原谱。** `urg import <谱面> -o song.urc` 存成 URC。转换成 URC（`--to urc --playfield ring` 或 `lines`）时，原玩法和转换结果都会保留。转为 Phira 或 AstroDX 谱面包时加 `--keep-source`，包里会多一个 `urg-source.json`，保存转换前的谱面。之后用 `urg` 读取这个包，只要包里的谱面没被其他工具改过，就会恢复原来的谱面，例如 Simai 转成的 `.pez` 读回后仍有全部圆环式难度；谱面改过时照常读取包里的谱面，并提示附带的数据已过期。`urg batch convert` 也支持 `--keep-source`，转为其他格式时这个选项不起作用并会提示。
4. **打包与解包。** `urg import <谱面> -o <文件夹>` 先存成 URC 文件夹，`urg pack <文件夹> -o song.urc` 再把它和音乐、曲绘一起打包，`urg unpack song.urc -o <文件夹>` 解开。缺失的资源会逐项提示并跳过；资源文件的内容与用途不符时（例如名为 `track.mp3` 的文件其实是 PNG 图片）也会提示。资源默认复制进压缩包；`--reference <ID>` 只保留该资源的相对路径，接收者打开时从压缩包旁边找这个文件，`--keep-out` 把授权不允许再分发（含授权未知）的资源都这样留在包外，`--embed <ID>` 仍把指定资源放进去。两个选项都可以写多次。 分享谱面包前，`urg credits <谱面>` 列出谱面数据和每项资源的作者与授权，加 `--redistribute`（再分发）或 `--commercial`（商用）时列出相应的授权提示，`--json` 还会给出应排除、改由玩家自备的资源；提示不影响退出码。
5. **批量处理。** `urg batch validate <路径>...` 校验找到的每张谱面，`urg batch convert <路径>... --to simai -o out/` 把它们转换到 `out/` 下并保持原来的目录结构。直接给出的谱面文件或文件夹算一张；其他文件夹会递归查找，含 `urc.json`、`maidata.txt` 或 Phira 信息文件（`info.yml`、`info.txt`、`info.csv`）的文件夹、每个 `.urc`、`.pez`、`.adx`、`.pec`、`.pbc` 和 `.ma2` 文件、能识别为 URC、RPE 或 Phigros 官方谱面的 `.json` 文件各算一张，以 `.` 开头的条目和符号链接不查找；有多个关卡的 `.adx` 每个关卡算一张，输出以包名下的关卡文件夹命名，如 `collection/Second`，进度和 `--json` 结果中注明关卡。转为 URC 时存成 `.urc`，转为 Phira 谱面包时存成 `.pez`，转为 AstroDX 谱面包时存成 `.adx`，转为 Simai 或 RPE 时各存成一个带资源的文件夹；转为 MA2 时存成一个文件夹，里面是 `chart.ma2`，转为 PEC、官方谱面或 PBC 时同样是含 `chart.pec`、`chart.json` 或 `chart.pbc` 的文件夹；一首曲子有多张判定线谱面时，RPE 和官方谱面每张存为以谱面 ID 命名的 `.json`，PEC 和 PBC 每张存为以谱面 ID 命名的 `.pec` 或 `.pbc`，有多张圆环式谱面时，MA2 每张存为以谱面 ID 命名的 `.ma2`。`--name` 用模板给输出命名，用 `/` 分隔文件夹，可用的值有 `{path}`（默认，即谱面所在的相对路径）、`{dir}`（其中的文件夹部分）、`{stem}`（最后一级名称）、`{title}`（曲名）、`{artist}`（曲师）和 `{to}`（目标格式），例如 `--name "{artist}/{title}"`；曲名或曲师为空时用 `{stem}`，其中不能用于文件名的字符换成 `_`，`{{` 和 `}}` 表示花括号本身。输出已存在时默认算失败，`--existing skip` 跳过，`--existing overwrite` 覆盖同名文件（文件夹里的其他文件保留），`--existing rename` 改名另存为 `名称 (2)`、`名称 (3)` 等；同一批中两张谱面得到相同名称时也按这一设置处理，其余设置下算失败。`--dry-run` 只读取、转换和检查，不写入文件。出错的谱面默认跳过并继续，`--fail-fast` 在第一个失败处停止。转换选项与 `urg convert` 相同，任何一张失败时退出码为 1。`--reports html`（或 `json`）在每个输出旁边写一份转换报告，如 `out/songs/a.report.html`；转为 URC 时只有加 `--playfield` 才会转换玩法并写报告。`urg batch pack <路径>... -o archives/` 把找到的每个 URC 文件夹（含 `urc.json`）打包成 `.urc`，`urg batch unpack <路径>... -o folders/` 把找到的每个 `.urc` 解包到同名文件夹；两者同样支持 `--existing`、`--dry-run` 和 `--fail-fast`，解包时覆盖会保留压缩包里没有的文件。路径可以写成 `songs/*.urc` 这样的通配符，Windows 的命令提示符和 PowerShell 不会展开通配符，由 `urg` 自己展开。按 Ctrl+C 会在当前谱面处理完后停止，其余谱面算未运行，退出码为 130；再按一次立即退出。

6. **接入管道。** 输入写成 `-` 时从标准输入读取，`-o -` 把谱面写到标准输出，例如 `urg convert - --to rpe -o - < maidata.txt > chart.json`。标准输入没有所在文件夹，Simai 和 RPE 谱面不带资源；`.urc` 和 `.pez` 压缩包带着自己的资源。写到标准输出的是单个谱面文件（URC 为 `urc.json` 的内容），资源不会写出并会提示；`--to pez` 时写出的是带资源的整个 `.pez` 压缩包。诊断和报告照常写到标准错误。`-o -` 不能与 `--json` 同时使用，批量命令不读标准输入。
7. **自动补全。** `urg completions <shell>` 输出补全脚本，支持 `bash`、`zsh`、`fish`、`powershell` 和 `elvish`。例如 Bash 下执行 `urg completions bash > ~/.local/share/bash-completion/completions/urg`，重新打开终端后生效。`urg inspect <包>` 检查 `.urs` 资源包、插件包或插件文件夹、`.urt` 模板包，打印名称、作者、文件数和每个问题（例如引用的图片不在包里），有问题时退出码为 1，`--json` 输出同样的内容。`urg --version` 显示版本号，`urg check-update` 到 GitHub Releases 查看是否有新版本。这是 `urg` 唯一会联网的命令，只在你运行它时联网，请求中只带 `urg` 的版本号；预览版默认也看预览版，`--channel stable` 只看正式版，`--channel preview` 包括预览版。
8. **保存常用设置。** 转换设置可以写进 TOML 配置文件，用 `--config urg.toml` 或环境变量 `URG_CONFIG` 指定。`[convert]` 里的设置每次转换都用，`[presets.<名称>]` 是用 `--preset <名称>` 选用的预设。命令行上给出的选项优先于预设，预设优先于 `[convert]`。可用的键与命令行选项同名：`strategy`、`lanes`、`lane-width`、`drags`、`flicks`、`touches`、`stars`、`fireworks`、`mirror`、`rotate`、`random`、`shuffle`、`notes`、`random-types`，以及只对批量转换有效的 `existing` 和 `name`。写错的键或取值会报出所在行。

   ```toml
   [convert]
   strategy = "best-effort"

   [presets.phira]
   lanes = "line"
   lane-width = 150
   flicks = "ex"
   existing = "skip"
   ```

每个命令加 `--json` 时以 JSON 输出结果。退出码：成功为 0；校验或转换出现错误、`urg diff` 发现差异、无法读写文件时为 1；命令行参数有误时为 2；批量任务被 Ctrl+C 取消时为 130。各格式支持到什么程度，见 [Simai](compatibility/simai.md)、[RPE](compatibility/rpe.md)、[PEC](compatibility/pec.md)、[Phigros 官方谱面](compatibility/pgr.md)、[Phira 谱面包](compatibility/pez.md)、[AstroDX 谱面包](compatibility/adx.md)和[跨玩法转换](compatibility/conversion.md)说明。

### 转换示例

下面的命令用仓库 `tests/samples/` 里的样谱演示，换成自己的谱面路径即可。

**把 Simai 谱面转成 RPE，并用浏览器查看报告。** 终端会逐项列出变化，最后一行是汇总，`report.html` 里有同样的内容和原谱中的位置：

```bash
urg convert tests/samples/simai/features --to rpe -o rpe-out --report report.html
# Converted 32 object(s) into 119: 21 exact, 9 approximated, 2 lost, 1 cosmetic change(s).
```

**只在能准确转换时才写出。** 加 `--strategy strict` 后，第一处需要近似的内容会让转换停止，退出码为 1，不写任何文件：

```bash
urg convert tests/samples/simai/features --to rpe -o rpe-out --strategy strict
# error: strict conversion stopped: warning [convert.break_lost] inote_4 9:1: ...
```

**检查往返有没有丢东西。** 先存成 URC，再导出回原格式，最后用 `urg diff` 比较。没有差异时输出 `No differences.`，退出码为 0：

```bash
urg import tests/samples/rpe/features -o song.urc
urg export song.urc --to rpe -o back.json
urg diff tests/samples/rpe/features back.json
```

**看转换改了哪些音符。** `urg diff` 也能比较不同格式和玩法的谱面。转回原玩法后再比较，能看到每个音符的变化：

```bash
urg convert tests/samples/simai/features --to rpe -o rpe-out
urg convert rpe-out --to simai -o back
urg diff tests/samples/simai/features back
# ~ charts[expert->easy].ring.notes at beat 24 (11.900 s): duration {"seconds":"3/2"} -> ...
```

**做成 Phira 谱面包。** 输出名以 `.pez` 结尾时写成压缩包，`urg info` 可以直接读取：

```bash
urg convert tests/samples/rpe/features --to pez -o song.pez
urg info song.pez
```

**先预演一批转换。** `--dry-run` 读取、转换并报告每张谱面，但不写入文件：

```bash
urg batch convert songs/ --to rpe -o out/ --dry-run
```

## 生成压力测试谱

想看设备在多少音符、多少判定线时开始掉帧，可以用 `urg stress` 生成一张没有音乐的压力测试谱，再拿去游玩或预览，同时打开性能监视器。相同的设置在任何设备上都生成完全相同的谱面，便于对比不同设备和版本。

```bash
# 圆环谱：每秒 40 个音符，三押，三成是 Hold，共 2 分钟
urg stress --notes-per-second 40 --chord 3 --holds 0.3 --seconds 120 -o ring-stress.urc
# 判定线谱：200 条判定线，每拍各移动、旋转、改变透明度 4 次
urg stress --playfield lines --lines 200 --moves-per-beat 4 --notes-per-second 60 -o lines-stress.urc
```

音符按固定间隔出现，多押的音符分在不同的键上；判定线谱的音符依次分给各条判定线。键位、位置和判定线的动作由 `--seed` 决定，默认 0。一张压力测试谱最多 100 万个音符、1000 条判定线、400 万次判定线动作（每次移动、旋转和透明度变化各算一次）、1 小时，圆环谱每次最多八押。

## 选择启动后的页面

第一次打开 URG 且曲库还是空的时，会看到四个入口：打开文件、导入谱面、浏览在线曲库和新建工程。开启纯离线模式时不显示在线曲库。

之后，URG 加载完成后直接进入你在设置中选择的页面：本地曲库（默认）、在线曲库、最近播放、制谱工作台，或上次退出时所在的页面。开启纯离线模式时，原本要打开在线曲库的会改为打开本地曲库。

## 打开一张谱面

临时看谱时，直接打开本地谱面文件或谱面包即可。无需账号或上传文件。关闭后，URG 不会为这次预览保留文件副本。

如果想下次从曲库打开，可以收藏谱面。URG 默认保留原始格式。桌面端还可以引用已有谱面目录，直接读取原文件。每张曲目卡对应一个谱包，点击卡片上的难度标签即可切换难度。

## 切换曲库视图

曲库有四种视图：列表每行显示一张曲目卡和各难度，网格突出曲绘，紧凑视图同屏显示更多曲目，表格可以在设置中自选列，默认显示曲名、曲师、难度、BPM、时长和最佳成绩。默认连续滚动，也可以在设置中改为分页，每页 10 到 500 张，默认 50 张。

打开谱面再返回时，URG 会回到原来的位置。如果你改了排序，选中的谱面移到了别处，曲库会滚动到它，分页时会跳到它所在的页。

## 一次处理多首曲目

按住 Ctrl（macOS 上为 ⌘）点击可以逐张选择曲目，按住 Shift 点击可以选中两张之间的所有曲目，同时按住两者则把这一段加进已选的曲目。触屏上长按一张曲目进入选择模式，之后轻点即可加选或取消。选好后可以批量收藏、分类、导出、转换或删除。如果所选曲目都已收藏，收藏按钮会改为取消收藏。更改搜索或筛选条件后，不再显示的曲目会自动取消选择，批量操作只作用于你看得到的曲目。

## 再次导入已有的谱包

导入的谱包已经在曲库中时，URG 会询问怎样处理，推荐的做法排在最前面。

| 情况 | 可选的做法（推荐在前） |
| --- | --- |
| 文件完全相同，或谱面、曲目信息和资源都相同 | 跳过、两份都保留 |
| 谱面相同，曲目信息或配套资源不同 | 更新、两份都保留、跳过 |
| 只有部分难度改动、新增或删除 | 更新、两份都保留、跳过 |
| 没有相同的谱面，但曲名相同 | 两份都保留、更新、跳过 |

更新时，内容没有变化的难度继续关联原有成绩。曲名相同而谱面不同时默认作为独立谱包导入，只有你确认是同一谱包的新版本时才替换，避免同名的另一首曲子覆盖原来的。同一谱面来自不同来源时，各自保留来源信息，按难度共享成绩。批量导入时勾选“将此操作应用于所有同类冲突”，本批次中同一种情况不再询问。

## 移出曲库或删除谱面

**移出曲库**只把谱面从曲库列表中拿掉，文件保持原样。以引用方式加入的谱面移出后，刷新曲库时不会再被加回来。

**删除谱面文件**需要确认。收藏到曲库的谱面只删除 URG 保存的副本，你最初导入的文件不受影响。以引用方式加入的谱面会删除你文件夹里的原文件，URG 会再确认一次。应用内没有回收站；系统有回收站时，文件可能先移到那里。

两种操作都会保留这张谱面的游玩历史和回放，以后重新导入时成绩仍然在。

## 更改存储位置

在桌面端，可以分别为数据、缓存、录像和备份选择目录。两类数据不能共用同一个目录，其他目录也不能放在缓存目录里，因为清理缓存会删除缓存目录下的全部内容。更改目录后，URG 会把数据、录像和备份移到新位置；缓存不移动，会在需要时重新生成。

开启便携模式后，URG 管理的数据保存在程序所在目录下的 `data`、`cache`、`recordings` 和 `backups` 文件夹，复制整个程序目录就能迁移到另一台电脑。便携模式下可以填写相对路径，表示程序目录里的位置；如果某个目录选在程序目录之外，URG 会提示它不会随程序一起迁移。以引用方式加入曲库的谱面仍留在原处，迁移后需要能访问原来的路径。

## 在应用中转换谱面

想生成另一种格式的独立谱面时，在桌面端或网页端打开转换页面。只想换个视角看谱时，直接[切换视图](#对照两种视图)即可。

1. 选择本地谱面并运行校验。若需检查谱面包内的文件，可以先解包。
2. 选择目标格式和转换策略，执行转换。查看报告，核对哪些音符、轨迹或演出发生了变化。
3. 打开导出的谱面，检查结果。需要一起分享音乐和曲绘时，使用打包功能加入配套资源。

## 批量转换前预演

用命令行工具（CLI）批量转换谱面时，可以先检查转换结果。直接预览原谱无需转换。

1. **选择文件。** 指定目录或通配符，按需包含子目录。选择目标格式和转换预设。
2. **运行预演（Dry Run）。** 在终端查看哪些音符、时序或演出会发生变化。预演不写入文件。例如，将 Simai 转为 RPE 时，可以先检查哪些 Slide 会被近似为多个 Drag。
3. **处理差异。** 希望遇到无法准确表达的内容就停止时，选“严格转换”。接受近似处理时，可以选“尽可能还原”。
4. **执行转换。** 确认输出目录、文件命名和同名冲突处理方式，关闭预演后执行。可选择跳过出错文件并继续处理，或取消任务。需要留存结果时，导出 JSON 或 HTML 报告。

## 在网页中嵌入播放器

网站可以用 `<urg-player>` 标签嵌入 URG 播放器，例如：

```html
<urg-player src="song.urc" gameplay="falling" start="30" end="60" controls loop></urg-player>
```

默认用自动演示播放谱面；`mode="play"` 让访客自己游玩，显示判定，但成绩不会保存。`autoplay`、`muted`、`loop` 和 `controls` 的用法与 `<video>` 相同。浏览器通常只允许静音的页面自动播放，需要自动播放时请同时加上 `muted`。写错的属性会被忽略，播放器照常显示，浏览器控制台列出被忽略的属性。全部属性见 [WebAssembly 库说明](architecture/wasm.md#网页嵌入)。播放器组件将在渲染器完成后提供。

## 准备离线使用网页端

网页端默认按需下载，第一次使用某项功能时才获取相应模块。如果准备断网使用，请先联网打开 URG，等应用本体缓存完成。在支持的平台上，也可以将 URG 安装到桌面或手机主屏幕，以独立窗口或全屏运行。

1. **准备功能。** 例如，只想在途中看谱，可以提前下载预览所需的模块。如果还要游玩、制谱或转换，可以选取相应模块，也可以一次性下载完整应用。
2. **准备谱面。** 完整应用包含所有内置功能。要用的谱面和配套素材需另行下载，也可以直接准备本地谱面包。
3. **验证离线使用。** 断网后重新打开 URG，试着打开目标谱面并使用需要的功能。缺少模块或素材时，联网补齐。

可在网页端查看存储占用并按类别清理缓存。清理只删除可以重新生成的数据，如预编译谱面和解码后的封面，不会删除原始谱面、素材和你的编辑内容；正在使用的项目也会保留。新版本可以在后台下载，由你决定何时更新。

## 选择更新渠道和试用新功能

日常看谱和游玩可选 Stable。想参与新功能测试可选 Preview。开发测试可选 Nightly，有代码变更时每天自动构建。你可以检查更新、下载新版或回退到旧版。

每个渠道也会收到更稳定渠道的版本：Preview 同样提供正式版，Nightly 提供所有版本。可以跳过某个版本，之后有更新的版本时再提示。从 Preview 换回 Stable 时，如果你用的版本比最新正式版还新，URG 不会提示更新，等正式版追上来；也可以回退到最新的正式版。回退列表中标出跨越兼容范围的版本（例如从 0.3 回到 0.2，或从同一版本的一个候选版回到更早的候选版），这些版本可能读不了你之后保存的数据，回退前建议先备份。已撤回的版本不会出现在更新和回退列表中。

**在 Stable 中试用单项功能。** 打开设置，查看当前版本提供的实验性功能，只开启想试用的项目。若操作会改变数据格式，URG 会在写入前提示并提供备份选项。例如，用实验性制谱工作台打开旧工程时，如果提示升级格式，建议先备份原工程。

如果设备需要长期使用同一版本，查看该版本是否标有 LTS（长期支持）及其维护期限。历史版本即使仍可下载，也可能已经停止维护。

## 对照两种视图

从曲目详情进入预览，播放或暂停时都可以切换视图。圆环式（Ring）围绕圆盘显示键位和触摸区域，下落式（Falling）使用可以移动和旋转的判定线。切换时，播放位置和暂停状态保持不变。

例如，想看清一条 Slide，可以先在圆环式下暂停，拖到滑条中段，再切到下落式观察同一时刻的手法。遇到近似映射时，查看差异提示。切换视图不会改写原谱。

## 用外部制谱器实时预览

支持 URG 预览接口的制谱器可以把 URG 当作预览窗口：推送尚未保存的修改，从指定位置试播，控制播放、暂停、跳转和变速，切换玩法与皮肤预设。URG 只接受本机上的连接。

制谱器第一次连接时，URG 会显示它的名称和申请的权限，由你决定授予哪些：

- **读取。** 查看播放位置、判定结果、谱面分析和截图。
- **控制。** 播放、暂停、跳转、变速，切换玩法和皮肤预设。
- **编辑。** 打开本机文件，用制谱器推送的谱面替换当前预览。

没有授予的操作不会执行，制谱器会收到原因。之后可以在设置中随时更改。

## 跨玩法编辑时同步属性

在下落式中调整从圆环式映射来的音符后，URG 按属性分别同步。例如只改了 Slide 的下落式路径，之后在原谱中把它提前半拍，下落式也提前半拍，路径保持你的调整。

如果原谱的路径也改了，工作台会标出冲突，先保留你的调整。你可以保留调整、按原谱重新生成、对比两个版本后再决定，或解除关联独立编辑。其他属性照常同步。随时可以查看调整过的属性，并把选定属性恢复为自动映射。删除原谱音符时，没有调整过的映射音符一并删除，调整过的会询问你一并删除还是保留为独立音符。

## 查看操作历史并跳回之前的状态

操作历史按顺序列出整个工程的每一步编辑，所有难度共用一份。点击其中一步，工程回到这一步完成时的样子；之后的步骤仍然保留，可以再跳回去，直到你做出新的编辑。关闭工程后，下次打开仍可接着撤销和重做；如果工程文件在 URG 之外被改动过，旧的历史与谱面对不上，URG 会从空历史开始。在设置中可以限制历史保留的步数和占用空间，超出时从最早的步骤删起，最近一步总会保留。

## 对比工程的两个版本

在版本历史中选中两个版本，可以查看两者之间新增、删除和修改的内容：曲目信息、资源、各难度的设置，以及具体的音符和判定线。修改会注明改了哪一项，例如拍位或键位；点击一条差异可以跳到对应的音符或判定线。整张新增或删除的难度只显示一条。恢复历史版本时，可以选择覆盖当前工程，或另存为副本。

## 在难度之间复制音符和判定线

选中音符或判定线后复制，切到另一个难度，在光标处粘贴。整条判定线会连同它的动画和音符一起复制，单独复制的判定线音符会放到你选中的判定线上。粘贴的内容可以一步撤销，之后与原来的音符互不影响。复制的判定线不保留父线，工作台会列出这些判定线，你可以重新指定父线。新建难度时，也可以直接复制整个已有难度。

## 把音符放在节拍网格上

放置和拖动音符时，音符会吸附到节拍网格上。网格把每拍等分，可在常用的 1、2、3、4、6、8、12、16、24、32、48、64 分之间切换，也可以输入任意细分，例如三连音用 3，十六分音符用 4，五连音用 5。拍位按精确分数保存，不会因为反复移动而偏离。用方向键或微调按钮可以把选中的音符前后移动一格；不在网格上的音符第一下先移到这一侧最近的网格线。谱面有拍号时，网格从每条小节线重新数起：例如 7/8 拍中按四分音符吸附，网格线落在小节线之后每隔一拍处，小节线本身也是一格，按格移动不会跳过小节线。

用手指拖动时，打开精细模式后音符只移动手指距离的四分之一，并吸附到细四倍的网格，便于在小屏幕上准确放置。关闭吸附时，音符按 1/1920 拍放置。打开导入的谱面时，工作台会按谱面中所有音符的拍位推荐最合适的网格。

修改 BPM 或时间偏移时，可以让音符留在原来的拍位，随新的 BPM 提前或推后；也可以让音符留在原来的时刻，换到新的拍位，并可以同时吸附到网格（有拍号时网格从新的小节线数起）。保留时刻时，按拍写的长度换算成新的拍数，按秒写的长度保持不变。整个修改是一步编辑，可以一次撤销。

插入小节时，插入点及之后的音符和动画整体后移，跨过插入点的长条和动画随之变长，新插入的小节沿用插入点的 BPM、拍号和流速。删除小节时，从这段时间开始的音符会被删除，之后的内容前移，伸进这段时间的长条和动画相应缩短，删去部分之后的 BPM、拍号和流速保持不变。两者都是一步编辑，可以一次撤销。

修改时间设置时，可以选择同时应用到其他难度。偏移、BPM 和拍号分别处理：其他难度原来与这张谱面相同的那一项会一起改，单独改过的那一项保持不变。例如某个难度单独调过偏移，改 BPM 时它的 BPM 跟着改，偏移仍是它自己的。插入或删除小节也可以同时应用到其他难度，这时与这张谱面 BPM 相同的难度在同一拍位插入或删除同样长的一段，BPM 单独设置过的难度保持不变。

谱面可以记录拍号变化，例如从第 16 拍起改为 3/4。拍号只决定小节怎么划分，不改变音符的时间。每个拍号都从新的一小节开始。时间轴上的小节线、节拍器每小节第一下的重音、按小节前后跳转和练习片段的小节边界都按拍号划分。Simai 的 `||s3/4` 注释和 MA2 的 `MET` 行都会读成谱面的拍号，写回原格式时保留在原来的拍位，在 Simai 和 MA2 之间转换时也会保留。

## 对照其他难度编辑

编辑一个难度时，可以叠加显示其他难度的音符，对照节奏和手法，比如检查 Expert 的配置是否沿着 Master 的节奏简化。叠加的音符只供参考，不能选中或修改。各难度通常共用 BPM 和时间偏移，音符叠在相同的拍位上；某个难度单独改过 BPM 或偏移时，按音频中实际听到的时间对齐。使用另一首音乐的难度会单独标出，因为它的音符与当前听到的音乐对不上。

## 用手指画 Slide 和选择触摸区

在圆环式编辑区放置音符时，点按处离哪个键位最近，音符就放在哪个键位；放置 Touch 时选中离点按处最近的触摸区。画 Slide 时，从起点键位按住拖动画出路径，松开后放置与笔画最接近的形状，其他相近的形状列为备选，可以一键换成。可选的形状有直线、沿外圈的弧线（包括绕一整圈）、经过中心的折返和在相隔两键处转折的 `V` 形；环绕中心和折线形状需要在属性面板中选择。连续的 Slide 按段画，每段从上一段的终点开始。

## 用 Simai 文本编辑谱面

圆环式谱面可以直接编辑 Simai 文本。文本与导出的 `maidata.txt` 中该难度 `&inote_N=` 之后的内容相同，包括 BPM、拍号、注释和结束标记 `E`。改完后整段文本作为一步编辑生效，一次撤销即可还原；时间偏移和其他难度不受影响。没改的音符和原地改过的音符（如改了长度的 Hold）保持选中，写错的地方按行列标出，读不懂的音符会保留原文。

## 试播和试玩

在工作台中可以随时试播（自动播放，隐藏编辑工具）或试玩（亲自操作音符），使用尚未保存的修改。可以从歌曲开头、时间轴光标处或输入的时间开始。退出后，工作台回到进入前打开的难度、选中的对象、光标位置和缩放比例。试播期间如果在别处删除了选中的音符或判定线，这些对象不再选中，工作台会列出它们；整个难度被删除时，工作台不打开任何难度。

## 保存和复用演出模板

可以把一段动画、特效、判定线组合或完整的演出片段保存为模板，在当前谱面或其他工程中复用，也可以分享给其他谱师。保存时，你决定哪些值可以由使用者调整，例如颜色、持续拍数、重复次数、纹理和音效，并为每一项设置默认值和允许的范围。

复用模板时，只需调整这些值，其余部分保持原样。例如，把副歌演出的持续时间从 8 拍改成 16 拍，原来在第 4 拍转到一半的判定线会改在第 8 拍转到一半。纹理和音效只能引用模板或工程内的文件。模板引用了不存在的参数、默认值超出范围或某个参数从未用到时，URG 会提示；只有从未用到的参数不影响使用。

模板以 `.urt` 文件分享。一个 `.urt` 装一个模板：带可调参数的演出模板、用基础交互制作的新音符，或者从谱面复制的一组音符和判定线，以及它用到的纹理和音效，还写明名称、作者、版本和授权。导入前 URG 只读取说明和文件列表，列出缺少的文件和模板本身的问题；路径指向包外或体积过大的文件会被拒绝。

## 让音符演奏旋律

可以把乐曲中的声音分配给音符，作为按键音：伴奏照常播放，旋律由玩家击打音符奏出。每个按键音可以分别设置：

- **触发时机：** 跟随玩家的实际击打（默认），早按早响、晚按晚响；或者按谱面上的理论时刻播放，节奏始终准确。
- **漏击时：** 不播放（默认），漏掉的音符听起来是空的；或者仍在理论时刻播放，旋律保持完整。
- **持续时间：** 播放完整的声音（默认）；或者在 Hold 上由玩家控制，松手或 Hold 结束时停下，并短暂淡出。

Slide 还可以按滑动的进度逐渐改变声音的音高（最多升降 12 个半音）、音量或左右声像。正解音不受这些设置影响，总在每个音符的理论时刻播放，供你对照自己的击打时机。

谱面还可以加入按节拍或事件触发的音效：每隔几拍响一次（例如每两拍一声牛铃，可以限定开始和结束的拍），在指定的拍上响，或者在每个音符、每个动画开始时响。按种类挑选音符时，“音符”包含所有音符，“Tap”只包含 Tap；假音符不算。每个音效可以提前或推后若干拍（例如让渐强音效正好在拍上结束），并单独设置音量和左右声像。音效以拍计时，BPM 变化时跟着音乐走，拖动进度或循环播放时也不会重复或漏掉。

## 用基础交互制作新音符

谱师可以把几个基础交互组合成自己的音符模板。每一步是一种交互：按下、松开、保持、接触、跟随、轻扫、方向、重复、避开、模拟量或体感，并写明从音符开始算起的拍数和持续拍数。方向不单独判定，它给前一步的轻扫或跟随规定方向和允许的偏差。

还可以给模板加上约束：全程用同一根手指、允许换手或每个动作用不同手指，限定左手、右手或输入设备；把几步编成一组，要求同时完成、依次完成或任选其一；让某一步等前面的步骤成功后才开始。模板列出所有问题后才能保存，例如方向前面没有轻扫或跟随、重复次数少于两次、某一步等待的是后面的步骤，或者判定设置的阶段数和步骤不一致。每一步（方向除外）就是复合音符的一个阶段，判定方式见下一节。

例如，“按下后保持一拍，沿曲线跟随两拍，到终点向右轻扫”由五步组成，判定时是四个阶段。保存后可以在同一张谱或其他工程中再次放置，也可以分享给其他谱师。

## 设置复合音符的判定

一个复合音符由几个阶段组成，例如“按下、保持、跟随、向右轻扫”。谱师可以选择六种方式得出它的结果：**独立判定**让每个阶段分别计分和计连击；**整体判定**取各阶段的平均；**最差判定**取最差的阶段，任一阶段漏掉就算漏掉；**加权判定**按你给的权重计算；**关键节点判定**要求指定的阶段必须完成，否则整个音符算漏掉，其余阶段参与评价；**自定义判定**可以组合“取最差”“取最好”（任选其一的动作）、“加权平均”和“必须完成”。

每个阶段可以设置是否计分、是否计入连击。不计分的阶段如果被设为关键节点，仍然必须完成。还可以选择某个阶段漏掉后，后面的阶段是继续判定还是一并算漏掉，以及所有阶段都完美完成时的额外奖励。例如，把最后的轻扫设为独立判定，漏掉轻扫时仍保留前三个阶段的分数。

## 用自动演示观察手法

在预览中开启自动演示（Auto Play），观察自动击打、模拟触摸轨迹、判定文字和打击特效。画面中的 Combo 和分数来自演示，与自己的游玩成绩分开显示。

想看接近真人的演示时，可以改用拟人自动游玩。它在自动演示的基础上让每次击打随机提前或推迟一点，偏差大小可以调整，同一个种子每次的结果相同。

例如，想看清两条交叉的 Slide，可以在前后设置 A、B 两个端点，开启区间循环，再把播放倍率调到 0.75×。暂停后逐帧前进，观察两条轨迹何时交叉。

## 反复查看或练习难段

| 目标 | 操作 |
| --- | --- |
| 放慢音乐 | 将播放倍率调到 0.75×，默认保持音高 |
| 只改变读谱速度 | 单独调整音符流速，保持音乐倍率不变 |
| 反复看一段 | 在预览时间轴上设置 A、B 两个端点，循环播放选段 |
| 亲自练习 | 从当前位置进入练习，或在曲目详情的密度曲线上拖选区间 |

练习开始时处于暂停状态。调整起止时间和倍率后继续，倒数准备期间不计判定。练到终点时，播放器回到起点并暂停，方便调整后再来一次。

播放倍率可在 0.25× 到 4× 之间调整。除了默认的保持音高，也可以让音高随速度变化（像放慢的唱片），或单独升降音高，最多上下 12 个半音。

## 查看历史成绩和进步曲线

谱面详情页的历史成绩区域按当前选择的玩法和计分体系显示个人最佳、游玩次数、最近 10 局，以及首次通过、首次 FC 和首次 AP 的时间。进步曲线画出每一局的成绩和逐步上升的个人最佳。开启自动演示等让谱面变简单的 Mod 时，这一局仍计入游玩次数和最近成绩，但不进入进步曲线。点击一条成绩可以查看详细判定和关联的回放。

## 导入 MajdataPlay 的成绩

在 MajdataPlay 的“设置 → 备份”中选择 Export Backup，把 `ScoreBackups` 文件夹里的备份文件导入 URG。曲库里有对应谱面的成绩会加入游玩历史，并参与个人最佳统计，标注来自 MajdataPlay。下落式成绩归入判定线玩法。

每个难度导入一条成绩，包含最高达成率、FC/AP 和最后一次游玩的时间。曲库里还没有的谱面、从没玩过的难度，以及已经导入过的成绩会被跳过，导入结束时会说明原因，所以可以放心重复导入。旧版 MajdataPlay 导出的备份无法匹配谱面，请在新版 MajdataPlay 中重新导出。

从其他播放器迁移时，URG 只把内容相同或导入时已对应好的谱面直接对上；只有曲名、曲师和难度名相同的谱面会先请你确认，避免把成绩记到重名的谱面上。收藏只会增加，不会删除。设置只覆盖你在 URG 中还没改过的项，其余保留 URG 的设置，并在报告中列出原播放器的值。URG 没有对应项的 Mod 会记下原名，这些成绩照常保存，但不计入个人最佳。

## 结算时保存成绩、回放和录像

每局的成绩默认自动加入游玩历史，包括 Auto Play 和练习等不计入个人最佳的游玩。也可以改为在启用这类 Mod 时先询问，或者只保存计入个人最佳的成绩。

输入回放和录像分开处理，默认在结算时询问是否保留。刷新个人最佳或 Full Combo 时，结算画面会预先选中“保留”。也可以设为总是保留、总是不保留，或者只自动保留刷新个人最佳和 Full Combo 的那几局。Auto Play 的游玩没有可保存的输入回放。

保存了输入回放的那一局可以按另一套判定规则重新判定，例如收紧判定窗口，看看哪些音符的评级会变好或变差。重新判定的结果单独标为模拟成绩，注明所用规则，不会覆盖实际成绩。

## 暂停与恢复游玩

**手动暂停和自动暂停都不影响个人最佳资格。** 其他 Mod 和游玩设置的计入条件仍然适用。保存输入回放时，暂停和恢复事件也会一并记录。

切到后台时，正式游玩和练习默认暂停，练习区间会保留。来电或当前音频设备断开时也会自动暂停。继续前，URG 会重新同步音频和画面。正式游玩时可以设置回退时长、倒计时长度和提示音，也可以只用倒计时或直接继续。

**暂停时仍在进行的 Hold、Slide、Drag 等音符需要你自己接住。** 可以在准备阶段提前按住或跟上轨迹。回到暂停点时，URG 会按你的实际操作继续判定，不会代按。准备期间不会重复得分或产生额外的 Miss，之前的 Miss 也会保留。

例如，一条 Hold 从第 8 秒持续到第 12 秒。你在第 10 秒暂停并回退 3 秒，可以从第 8 秒起重新按住，确保第 10 秒恢复判定时已按住，再保持到第 12 秒。

如果想在切换应用后继续听谱面预览，可开启后台预览播放。窗口失焦、最小化、切到后台和锁屏时的行为可以分别设置。主界面和曲库在后台默认降到每秒 10 帧，也可以改成其他帧率或完全停止渲染；窗口只是失去焦点时，画面照常绘制。回到 URG 时，主界面和预览自动恢复，正式游玩、练习和制谱由你自己继续。桌面端可最小化到系统托盘，支持的移动设备可从通知栏控制播放。

制谱时切到后台，URG 会自动保存工程并保留编辑状态。制谱时默认每两分钟自动保存一次，没有改动时不保存；自动备份保留最近 20 个版本，你命名的快照不会被轮换清理。应用意外退出后，如果自动备份比你上次手动保存的更新，URG 会提示恢复。平台允许时，下载、转换和视频导出会继续运行，云同步遵循你的设置。应用意外退出后，可在重新启动时恢复未完成的任务。下载支持断点续传。

## 保存和分享判定预设

如果常用某种判定组合，可以把它存成预设。预设分别记录圆环式和判定线式的设置：判定模式、严格判定、判定窗口的宽窄，以及 Tap、Touch 和星星各自怎么游玩，还有 Touch 判定区域的大小。

- **范围。** 判定窗口可以放宽到两倍或收紧到一半，Touch 判定区域可以在一半到两倍之间调整。名称不能为空，最多 64 个字符。超出范围的设置会标出来，改好后才能使用。
- **新预设的默认值。** 新建的预设使用内置规则，Touch 和星星默认按键游玩。想让它们自动完成，需要你自己选择。
- **与触摸校准的关系。** 预设里的 Touch 判定区域在设备的触摸校准基础上再放大或缩小，不会覆盖校准结果。换设备时，校准跟着设备，预设跟着你。
- **分享。** 预设可以复制给其他玩家或导入到另一台设备。旧版本存的预设可以直接读取，缺少的设置按内置规则补齐。更新版本存的预设需要先升级 URG 才能读取。

不用预设也可以自由组合各项判定设置。谱师在谱面里定义的判定方式不受预设影响。

## 混用皮肤与资源包

可以整套应用一款皮肤，也可以按组件分别选用不同的资源包，例如音符和轨迹用一款皮肤，判定文字用另一款，打击音用音效包，再把这个组合保存为预设。可以为每种玩法和每张谱面分别指定预设。打开谱面时，URG 先用为这张谱面指定的预设，没有时用这种玩法的预设，再没有时用全局预设。

谱面自带资源时，在设置中选择优先级：

- **谱面优先。** 默认选项。优先使用谱师随谱面提供的资源，保留原有演出。
- **玩家优先。** 优先使用你的预设，保持熟悉的手感和画面。
- **自定义优先级。** 按组件分别选择，例如普通音符和打击音用你的预设，特殊音符和判定线用谱面资源。

应用主题只来自你的设置，不受谱面影响。某个组件谱面和预设都没有提供，或预设里的资源包已被移除时，改用内置皮肤，谱面照常打开。

Phira 资源包也可以作为资源包使用。URG 读取其中的 `info.yml`，按包里的文件判断它提供了哪些组件：音符图片对应音符，`hit_fx.png` 对应打击特效，`click.ogg` 等音效对应打击音，写明了判定线颜色时还对应判定线。缺少某张音符图片或打击特效图片时，URG 会列出缺少的文件，这些部分改用其他资源包或内置皮肤。结算界面音乐 `ending.ogg` 不属于游玩皮肤。

还可以把一套皮肤转换给其他玩法使用，例如把 Phira 资源包用在圆环式玩法上。URG 自动沿用两边都有的部分，如 Tap、Hold、打击特效和打击音，并列出目标玩法需要而原皮肤没有的部分，如 Slide 和 Touch。你可以为每个缺少的部分改用原皮肤里的另一张图（例如 Touch 也用 Tap 的图片）、用默认皮肤补齐，或者留空。声音只能用声音代替，图片只能用图片代替。导出前的兼容性报告会列出哪些部分已转换、哪些是补齐的、哪些原皮肤里有但用不上。转换时也会按需在序列帧与 Sprite Sheet 之间拆分或合并图片。补齐只用于转换皮肤；打开谱面时，缺少的资源仍按组件改用其他资源包或内置皮肤。

URG 自己的资源包是 `.urs` 文件。包里的 `pack.json` 写明名称、作者、版本和授权，每个皮肤部件用哪张图片或哪段音效，图片的帧数、缩放、锚点、着色和不透明度，分数、连击、准确率、进度条、曲名、难度和暂停按钮放在屏幕的哪个位置，以及可选的应用主题。组件位置按屏幕的九个基准点加偏移记录，偏移以屏幕短边为单位，所以同一套布局在横屏、竖屏和不同比例的屏幕上都能放对。安装前 URG 只读取说明和文件列表，列出缺少的文件、把图片用在音效部件上之类的问题和超出范围的数值。基于别人的资源包制作新包时，副本保留原作者和授权，并记下它来自哪个包。

在内置皮肤编辑器中，可以为每个部件换图片或音效，调整缩放、锚点、着色和不透明度，修改名称、作者、版本和授权，也可以附带一套应用主题。把分数、连击等组件拖到新位置时，URG 以离它最近的屏幕角、边中点或中心为基准记录位置，换成其他比例的屏幕也能留在原来的角落。每次修改都可以撤销和重做，没有改变任何东西的操作不占撤销记录。

### 调整应用主题

应用主题和游玩皮肤分开设置。可以选择浅色、深色或跟随系统，系统没有提供明暗设置时使用深色。主题色可以固定为一种颜色，也可以取自当前曲目的曲绘：URG 选取曲绘中占比最大的鲜艳色调，曲绘几乎没有彩色时使用默认的蓝色。主题色太浅或太深、在面板上看不清时，会自动调深或调浅一些。背景可以用默认背景、当前曲绘，或自选的图片或视频（视频静音循环播放）。还可以调整面板的不透明度、背景模糊程度、动画速度和界面缩放；文字大小在无障碍设置中单独调整。

### 歌词与文字格式

曲目可以附带 LRC 歌词。每行歌词随歌曲进度逐字点亮：歌词文件写了逐字时间（行内的 `<分:秒.百分秒>`）时按每个字的时间点亮，没写时这一行在下一行开始前均匀点亮。同一行写了几个时间时，在每个时间各显示一次；`[offset:毫秒]` 会把所有时间提前相应的毫秒数。读不懂的行会被跳过，URG 会列出它们的行号。

谱面简介、曲目说明等文字可以用方括号标记格式：`[b]粗体[/b]`、`[i]斜体[/i]`、`[u]下划线[/u]`、`[color=#FF8800]颜色[/color]`、`[size=1.5]放大 1.5 倍[/size]`，以及插入图标的 `[icon=名称]`。标记可以嵌套，字号倍数会相乘，范围是 0.25 到 4 倍。要显示方括号本身，写 `\[`。写错的标记会原样显示，不会让其余文字消失。

### 音符配色与色觉辅助

在皮肤设置中可以改用色盲友好配色，也可以为每种音符自选颜色。保存配色前，URG 会检查每种音符颜色在背景上是否足够清楚，并模拟红色盲、绿色盲和蓝色盲三种色觉，提示哪两种音符可能难以区分。这项检查只提示，不阻止你使用自选的颜色。

### 插件的权限与加载

插件可以从 `.urp` 插件包或未打包的插件文件夹安装。安装前 URG 只读取包内的说明和文件列表，不运行其中的任何内容；包里缺少声明的脚本或模块、文件类型不对，或者有路径指向包外的文件时，会先列出这些问题。一个插件可以同时带 Lua 脚本、WebAssembly 模块和几个平台的原生库，URG 只加载适合当前设备的部分，网页版从不加载原生库。

插件需要读取谱面、绘制、播放声音、获取输入或保存自身数据时，启用插件即可使用。修改制谱工程、访问你选择的文件、联网和连接外设需要你单独授予，未授予时插件不加载，其他插件照常运行。

插件按依赖先后加载。依赖的插件未安装、版本不符或被禁用，插件不适用于当前版本的插件接口，两个插件使用相同的 ID，或几个插件互相依赖时，相关插件都不加载，资源页面会说明原因。

检查插件更新时，URG 只提供适用于当前版本的更新。新版本可能不兼容旧数据或其他插件时会特别标出，并列出会受影响的插件；只有更新 URG 后才能用的新版本会提示先更新 URG。锁定版本后不再提供更新。每个插件保留最近两个旧版本，更新后出现问题可以退回，退回后版本自动锁定，需要时再解锁。

## 连接服务器与管理账号

每个本地用户档案有自己的服务器列表，成绩、收藏和设置互不影响。添加服务器时填写它的主机名，需要时加上端口，例如 `urg.example.org` 或 `urg.example.org:8443`。可以同时连接多个服务器，并选择一个作为默认服务器。各服务器的账号彼此独立，使用自托管或社区服务器不需要先注册 URG 官方账号。

同一服务器可以保存多个账号，随时切换。每个账号可以单独开启自动登录。启动时，URG 先用当前账号自动登录；当前账号没有开启自动登录时，改用这个服务器上第一个开启了自动登录的账号；都没有时，允许游客访问的服务器以游客身份打开，其他服务器保持未登录。

成绩默认只上传到谱面来源的服务器，用你在那里的当前账号。你可以另外指定几个服务器同步成绩，它们使用各自的账号。默认服务器不会改变谱面来源；没有服务器来源的本地谱面只保存在本机，不会上传。还没有在某个服务器登录时，URG 会提示你先登录再上传。

## 在线曲库中搜索谱面

在在线曲库中可以按曲名、曲师、谱师和标签搜索，或直接输入谱面 ID。还可以按原始格式、玩法、等级、定数、BPM、时长、包含的音符类型和演出复杂度（0～5）筛选，按最新、热门、推荐、评分或随机排序。随机排序记住一个种子，翻页时顺序不变。搜索条件会写进页面地址，可以收藏或分享，打开后得到同样的搜索；较新版本加入的条件在较旧版本中会被忽略。

第三方服务器可能只支持部分筛选或排序。URG 会把这台服务器不支持的条件显示为灰色，而不是悄悄忽略它们，避免你看到不符合条件的谱面。

## 分享谱面和成绩

分享链接可以指向歌曲、谱面、某种玩法、一段练习区间、回放、成绩、曲单或资源。每个链接有两种写法：`https://` 开头的网页地址可以在浏览器中打开，`urg://` 开头的地址直接打开客户端，两者路径相同。对方能否查看，由服务器在打开时按可见性设置决定，链接本身不带权限。

发布谱面时可以选择四种可见性：**公开**的谱面出现在公开曲库中，所有人都能打开；**仅凭链接访问**的谱面不在曲库中列出，持有链接的人即使没有登录也能打开；**指定用户**的谱面只有你和你授权的用户能打开，转发链接不会让别人获得权限；**私有**的谱面只有你能打开。官方服务器只在谱面改为公开时审核，你可以先用链接邀请朋友试玩。已经通过审核的谱面临时收窄后再改回公开，不需要重新审核。自托管服务器的审核规则由服主决定。

## 首次发布作品

新建工程时不会预选许可证。第一次发布谱面、皮肤或模板时，由你为自己创作的内容选择授权方式。

1. **选择作品授权。** 可选 CC0、六种 Creative Commons 许可、保留所有权利或自定义授权协议。另行设置谁可以访问作品。
2. **核对素材。** 可以设置工程默认授权，也可以逐项指定。没有单独指定的素材沿用工程默认授权；音乐、曲绘和视频通常来自他人，只有默认授权时 URG 会提醒你确认。导入的音乐、曲绘等保留原授权。检查作者、来源链接、修改说明，以及是否允许修改、再发行和商业使用。另行取得的许可可以记在素材的许可说明里，相应的提示随之消失。
3. **检查署名清单。** 打包和导出时，URG 会自动生成清单并提示潜在冲突。发布后，分享页面分别展示作品和各项资源的授权信息。

例如，使用官方 CC0 动画模板时，你仍可为原创谱面选择“保留所有权利”。如果还使用了 CC BY 4.0 曲绘，请核对清单中的署名、许可链接和修改说明。

### 处理授权提示与提交上架

URG 会标记授权未知的素材，并列出潜在冲突及原因。提示不会阻止本地编辑、游玩、保存、导出或私有云同步与备份。你可以补充授权证明、批量替换素材，或一键排除不随包分发的文件，保留外部引用。例如，只上传谱面数据，让玩家按相对路径自行放置音乐文件。

- **仅凭链接分享。** 如有授权提示，核对后确认即可继续。官方服无需上架审核。
- **公开上架官方曲库。** 声明你有权发布谱面及随包素材，提交审核。默认无需逐项上传授权证明，审核通过后上架。
- **自托管服务器。** 按所选服务器的发布与审核规则操作。

如果发现侵权问题，可以向官方服举报。发生争议后，审核人员会核查相关素材的授权。你可以补充证明，也可以对下架等处理结果提出申诉。核查期间谱面照常上架，只有审核人员决定下架时才会撤下。每个处理结果可以申诉一次，申诉期间原结果继续有效；申诉后的结果是最终结果。

## 调整无障碍与辅助设置

打开“减少视觉刺激”后，URG 会同时限制强闪光、快速颜色变化、镜头与屏幕震动、粒子特效和界面动画。之后可以逐项重新开启，例如保留粒子特效。再次切换总开关时，逐项选择会被清除，所有效果统一开启或限制。

其他辅助设置包括：

- **视觉。** 字体放大到最多 2 倍，高对比度界面，音符描边，背景亮度（默认 60%），用形状区分音符种类。
- **听觉。** 在画面上提示节拍，为 Miss、倒计时等声音提供视觉提示。
- **振动。** 调整强度和时长（5～100 毫秒），选择在击中、Miss、节拍或界面操作时振动。默认只在界面操作时振动。
- **操作。** 单手操作会把常用按钮集中到一侧，方便用一只手的拇指够到；可选左手或右手布局（默认右手）。开启“长按代替连续点击”后，按住偏移、倍率等调整按钮 0.5 秒开始连续调整，每 0.1 秒调整一次，等待和间隔都可以修改。

## 选择界面语言

URG 首批提供简体中文和英文界面。没有手动选择语言时，URG 按系统的偏好语言顺序选择最接近的译本，都不匹配时使用英文。繁体与简体中文算作不同的译本，系统为繁体中文而还没有繁体译本时，可以在设置中手动选择简体中文。

某段文字还没有翻译时，URG 先用同一语言的其他版本（例如繁体与简体互相替代），然后用英文，最后用简体中文。`Tap`、`Slide`、`Flick`、`Perfect` 等音游术语在各种语言中默认保留原文。

## 同步到云端

可以把数据同步到 URG 官方服务、自托管或其他同步服务器，也可以直接使用 WebDAV 或 S3 兼容存储，不需要部署完整的 URG 服务端。WebDAV 和 S3 的地址必须以 `https://` 开头。

十类数据可以分别选择是否同步：用户设置、输入配置、游玩成绩、曲库、谱面文件、练习记录、回放与录像、自定义配置、资源和制谱工程。刚开启同步时，谱面文件、回放与录像、资源和制谱工程留在本机，其他类别会同步；你可以随时调整。音频延迟、校准、屏幕参数和硬件设置只属于当前设备，不会被其他设备的同步覆盖。跨设备同步成绩与向谱面服务器上传成绩是两项独立的设置。

同步可以自动进行，也可以只在你按下同步时进行，还可以限制为仅在 Wi-Fi 下同步。开启仅 Wi-Fi 后，你主动按下同步时仍会使用移动数据。离线时的修改会在恢复联网后同步。同一项数据在两台设备上都被修改时：成绩、回放与录像会合并，不会丢失任何一局；其他数据会请你选择保留哪一份，另一份保存为旧版本。一台设备删除了某项数据而另一台修改了它时，URG 保留修改后的版本。

## 管理隐私与数据

URG 会询问你是否开启使用情况统计。**只有明确同意后才会开始收集。** 拒绝或关闭提示都会让统计保持关闭，URG 也不会再次弹出提示。你可以随时在“隐私与数据管理”中更改选择。纯离线模式下，即使已经同意，也不会上报统计。

统计包括操作系统、应用版本、硬件类别、常用玩法、功能使用频率、谱面格式使用比例及性能和兼容性信息。具体曲名、谱面内容、文件路径、输入记录和账号凭据均不纳入统计。

- **报告与日志。** 开启统计不会自动上传崩溃报告或性能测试报告。上传前可预览并删减内容。本地诊断日志会自动隐藏敏感信息，你可以查看、清理或导出日志。
- **个人数据。** 查看或撤销插件权限、导出个人数据、删除云端数据或注销账号。云同步与成绩上传分别设置。
- **联网控制。** 可以关闭非必要联网功能，或开启纯离线模式，停止 URG 主动联网。关闭非必要联网功能后，你自己发起的下载、登录和提交照常进行；纯离线模式下发起这类操作时，URG 会先问你是否为此联网。使用网页端时，建议先[下载所需模块](#准备离线使用网页端)。

### 查看日志与管理保留期限

在开发者设置中选择 `Error`、`Warn`、`Info`、`Debug` 或 `Trace`，也可以关闭运行日志。正式版本默认使用 `Info`，开发版本默认使用 `Debug`。打开日志查看器，搜索关键词或按模块、时间和严重程度筛选。可以复制条目、导出筛选结果或导出全部日志。

本地运行日志默认最多保留 14 天，总量不超过 100 MB。崩溃报告默认在本地保留 90 天，性能测试报告由你自行清理。你可以调整本地保留期限和容量上限。

上传到 URG 官方服务器的诊断报告默认保留 90 天。若你选择参与使用情况统计，原始数据默认保留 30 天，不含个人标识的汇总统计长期保留。

## 提交反馈与查看进度

无需登录或注册 GitHub 账号。离线时可以先保存草稿。

1. **选择接收方。** 在反馈中心选择 URG 官方或提供反馈服务的自托管服务器。搜索相似问题，查看已知问题及临时解决方案。
2. **描述问题。** 选择 Bug 报告、功能建议、兼容性问题、翻译纠错或其他反馈。报告 Bug 时写明复现步骤、预期行为和实际结果。可以修改或删除自动填写的应用版本、操作系统等信息。
3. **选择附件。** 可附上日志、诊断报告、截图、录像、输入回放或谱面文件。诊断报告可一键生成。预览运行环境和崩溃堆栈，删减不想分享的信息，再决定是否上传。也可离线导出。
4. **选择可见性。** 新反馈默认私有，需要时再改为公开。公开反馈可供其他用户查看。私有反馈仅你和负责处理的维护者可见。日志、诊断报告、截图和录像可能含个人信息，默认私有，即使正文公开，也需要你对每个附件单独确认才会公开；输入回放和谱面文件跟随反馈的可见性。

标题最多 120 个字符，正文最多 20000 个字符，每条反馈最多 10 个附件，合计不超过 200 MB。

提交后，在反馈历史中查看进度、订阅通知、回复维护者、补充信息或重新开启问题。维护者可以把问题同步到 GitHub Issues，私有内容不会随之公开。历史崩溃报告的上传状态可单独查看。

## 自定义快捷键和手势

在设置中可以按场景分别更改快捷键和手势：界面导航、谱面预览、制谱工作台和正式游玩。键盘、手柄和街机控制器都能单独操作整个界面，默认用方向键或十字键移动焦点，`Enter` 或 A 键确认，`Esc` 或 B 键返回，`M` 或 Start 键打开菜单。制谱快捷键在 macOS 上用 Command，在其他系统上用 Ctrl，例如撤销为 Command+Z 或 Ctrl+Z。

保存前，URG 会检查以下问题：

- 同一场景中一个按键、按钮或手势对应两种操作。
- 键盘或手柄缺少移动焦点、确认、返回或打开菜单的操作，只用这种设备时无法走完界面。
- 正式游玩中绑定了暂停以外的手势，可能干扰音符判定。
- 游玩时的快捷键与游玩键位重复。

快捷键配置可以保存为预设，随时切换、导入、导出或恢复默认设置。

用方向键或手柄的方向键移动焦点时，焦点会优先移到同一行或同一列中最近的按钮，到达边缘后停住。按 Tab 时，按钮按从上到下、每行从左到右的顺序依次获得焦点。暂时不能使用的按钮会被跳过。屏幕阅读器会读出每个按钮的类型和名称，只显示图标的按钮也有可读的名称。

## 检查延迟和音画同步

在设置中打开校准中心，手动启动自检。自检不会自动更改校准值。

- **按下后反馈慢。** 查看输入事件和判定处理耗时，对比三种判定更新模式。
- **换耳机后打击音变晚。** 查看音频缓冲区和预计输出延迟。切换输出设备后，手动再测一次。
- **越播越不同步。** 运行音画同步测试，比较长时间播放前后的偏差，检查时钟漂移。

每项结果显示中位数、平均值、抖动（多次测量的波动）和范围。时钟漂移按每分钟偏差多少显示，并标出偏差在这条趋势线上下晃动的幅度，至少需要连续播放 10 秒。

可以保存或导出结果，方便对比不同设备和设置。留意标为估算的数值。输入延迟、视觉反馈延迟和打击音延迟从你的实际操作算起，软件无法单独测准，默认标为估算；用麦克风或高速摄影等方式在应用外测得时，可以改为实测。需要确认从按键到屏幕实际显示反馈的时间时，可用高速摄影同时记录按键和屏幕。

### 校准画面和触摸

校准中心还提供两种手动启动的校准，结果只作建议，确认后才保存。

- **画面偏移。** 关掉声音，跟随画面上的提示点击。先用跟拍校准设好输入偏移，再做这一项，URG 会从点击的延迟中扣掉输入偏移，得出画面偏移。
- **触摸位置。** 依次点击屏幕上出现的目标。URG 根据实际触点算出触摸的整体偏移和缩放，并显示修正后仍剩多少误差。也可以调整判定区域的大小，以及最外圈判定区域外多远的触摸仍然有效。每台触摸设备分别保存。

### 输出设备与各自的设置

每个输出设备分别保存采样率、缓冲区大小、最多同时发声数（默认 64）、低延迟模式、独占模式，以及音频和打击音的校准值。你选择的设备断开时，URG 改用系统默认设备，并换成那个设备保存的设置；设备重新连接后再换回来。设备不支持你为它开启的独占模式、低延迟模式或采样率时，这次会暂时关闭这些设置，但不改动保存的值。第一次使用某个设备时，URG 会建议你先校准。

## 排查显示和启动问题

**应用能打开，但画面异常。** 查看设备不支持的功能和当前生效的兼容措施。可以手动开启兼容模式，或切换到另一个可用的渲染后端。设备用不了所选的渲染后端、刷新率、音频后端或背景视频时，URG 会自动改用可用的选项，并列在兼容措施中；帧率下降时不会自动降低画质。需要记录当前环境时，导出设备兼容性报告。

**应用无法启动。** 选择安全模式启动。URG 会暂时禁用第三方插件、自定义皮肤和高级图形选项，保留原有配置。

1. 确认能在安全模式下打开应用。
2. 每次只恢复一个插件、一款皮肤或一个图形选项，再重复之前触发故障的操作。
3. 如果故障重现，记下最后启用的项目。必要时再次进入安全模式，禁用该项，查看日志并复测。

上次启动没有完成时，URG 下次启动会说明停在了哪一步，并提出进入安全模式。如果是在安全模式中重新启用某项后启动失败，URG 会指出最后启用的那一项。

## 常见问题

**旧设备或未验证的浏览器能用吗？** 可以尝试运行。先在官网查看设备与浏览器兼容性列表，遇到显示问题时可试用兼容模式。你可以主动提交测试结果。如果新版无法运行，可以下载与设备兼容的历史版本。项目会提前公告停止官方维护的计划。

**为什么帧率设为“不限”后仍停在 60 FPS？** 用性能监视器查看实际帧率，再核对当前场景的帧率上限和屏幕刷新率。屏幕以 60 Hz 刷新时，开启垂直同步通常每秒最多显示 60 帧。原生端可在支持的设备上尝试关闭垂直同步，但画面可能出现撕裂。网页端的刷新由浏览器控制。

**垂直同步怎么选？** 希望按顺序显示画面并避免撕裂时选“开启”。渲染帧率高于屏幕刷新率，又希望每次刷新都看到最新画面时选“快速”。可以接受偶尔撕裂时，可试试“自适应”。希望新帧一就绪就显示时选“关闭”。可用选项取决于设备和图形后端。设备不支持所选模式时，“快速”和“自适应”改用“开启”以免撕裂，“关闭”先尝试“快速”以保持低延迟。

**判定更新模式怎么选？** 日常游玩建议保留默认的“事件驱动”。URG 收到输入就处理，长按检查和漏击判定也会按时进行。想自己设置更新频率，可选“固定频率”，范围为每秒 60 到 8000 次，默认 1000 次。高级选项中的“不限频率”会持续检查，即使没有输入也可能增加耗电和发热。三种模式都按输入发生的时间判定，无需提高画面帧率。

**应用意外退出后怎么办？** 重新打开 URG，按提示恢复可用的未保存工作。崩溃报告会自动保存在本机。你可以离线导出报告、诊断日志和运行环境信息，也可以主动将报告上传到 URG 官方服务器。恢复工作或导出文件都不会自动上传报告。导出或上传前，报告中路径里的用户名、电子邮件地址和密码等内容已经隐藏，你还可以删去运行环境中的某一项、崩溃堆栈、问题描述或其中几条日志。报告最多附带最近 500 条日志。

**没有音乐或背景视频，还能看谱吗？** 可以。URG 会跳过缺失的素材。缺少音乐时仍可拖动时间轴查看音符。

**背景视频什么时候播放？** 视频按谱面指定的歌曲时间开始，跟随音乐暂停、拖动和变速。开始前显示静态背景；视频比歌曲短且不循环时，结束后停在最后一帧。

**校验时出现 `urc.unknown_field` 是什么意思？** URG 读到了它不认识的字段，通常是字段名拼错，或者文件由更新版本的 URG 写出（这时还会出现 `urc.newer_version`）。警告里的路径指向该字段。目前重新保存会丢弃这些字段，所以先改正拼写，或用更新版本的 URG 编辑该文件。

**macOS 提示无法验证 `urg` 的开发者怎么办？** 预编译版本目前没有经过 Apple 签名和公证。确认压缩包来自本项目的 GitHub Releases，并用 `SHA256SUMS` 核对过之后，在终端对解压出的程序执行 `xattr -d com.apple.quarantine urg` 再运行。

**转换后的谱面和原谱不一样，怎么知道改了什么？** 加 `--report report.html` 再转换一次，用浏览器打开报告。报告逐项列出近似处理、丢失的内容和外观变化，并指出原谱中的位置。只想检查而不写出谱面时，批量转换可以加 `--dry-run`。想逐个音符核对，把结果转回原格式或玩法，再用 `urg diff` 和原谱比较，见[转换示例](#转换示例)。

**为什么一条 Slide 变成了很多 Drag？** 判定线式谱面没有星星，转换时用一个 Tap 表示星星头，再沿路径每隔一段放一个 Drag，让手指跟着路径滑。报告里的 `convert.slide_to_drags` 指出原谱中的位置，并列出生成的音符。转回圆环式时，这些 Drag 会尽量合回一条 Slide。

**`cargo install` 提示 Rust 版本太旧怎么办？** `urg` 需要 Rust 1.88 或更新版本。用 rustup 安装的，运行 `rustup update` 后重试。

**Windows 上提示找不到 `urg` 命令怎么办？** `cargo install` 把程序装在 `%USERPROFILE%\.cargo\bin`，安装 Rust 时通常已加入 `PATH`，重新打开终端即可。下载的预编译版本需要把 `urg.exe` 所在的文件夹加入 `PATH`，或在该文件夹中运行。

**怎样把谱面发给没有配套素材的人？** 打包 `.urc` 时选择内嵌外部资源，这也是默认做法。如果只保留相对路径，接收者需要把对应文件放在压缩包旁边的同一路径上。URG 打开谱面时先在压缩包里找，再到压缩包或工程所在的文件夹里找，不会到这个文件夹以外查找。找不到的资源会逐项提示：缺少音乐时静音播放，缺少曲绘或视频时不显示，缺少音效或贴图时改用皮肤自带的，其余资源跳过，谱面照常打开。

**转换或重新打包后，原来的成绩还在吗？** 本地成绩按每个难度的谱面内容记录。移动文件夹、重新打包、从另一个服务器取得同一张谱，或者无损转换格式后，游玩内容不变，成绩照常共享。如果转换改变了实际操作，例如把星星拆成多个独立判定的 Drag，新谱面单独记录成绩，详情页会注明它由哪张谱面转换而来，可以查看原谱的成绩。在线成绩始终按服务器分开，共享本地成绩不会改变成绩上传到哪里。

## English

[中文](#中文) | English | [Project overview](../README.md#english)

> **Design draft.** Apart from the `urg` command-line tool, this guide describes planned workflows with no runnable version yet. For now `urg` can only be built from source; see [Work with charts on the command line](#work-with-charts-on-the-command-line).

## Work with charts on the command line

`urg` reads and writes Simai (`maidata.txt`), maimai's MA2 (`.ma2`), RPE (`.json`), PhiEdit's PEC (`.pec`), official Phigros charts (`.json`), Phira packages (`.pez`, or a folder with `info.yml`), AstroDX packages (`.adx`), Phira binary charts (`.pbc`) and URC (`.urc`). It needs no display, audio device or network. Prebuilt versions will be published on [GitHub Releases](https://github.com/urntt/universal-rhythm-game/releases) for Windows, Linux and macOS on x86_64 and ARM64: download the archive for your platform, unpack it and put `urg` (`urg.exe` on Windows) in a folder on your `PATH`. Use `SHA256SUMS` to check that the download is complete. Before the first release, or to use the latest code, install [Rust](https://www.rust-lang.org/tools/install) and build from source:

```bash
# Straight from GitHub
cargo install --locked --git https://github.com/urntt/universal-rhythm-game urg-cli
# Or from the root of a cloned repository
cargo install --locked --path apps/cli
```

1. **Inspect and validate.** `urg info <chart>` shows the song details, BPM, time signatures, note counts and the content hash of each chart. The content hash depends only on the notes, their timing and whatever else changes how the chart plays, so it stays the same when the title or cover changes, the chart is repacked, or it goes through a lossless conversion; URG keeps local scores under it. `urg analyze <chart>` measures what makes each chart hard: how many notes come a second on average and at the busiest moment, how many come in chords or last, how many fall off the whole and half beats, the BPM range and the speed changes, and scales these to the six axes of a difficulty radar from 0 to 1. It also lists the stretches where a judgment line flashes more than three times in any second, for players who are sensitive to flashing, and the places where one hand has to sweep across a judgment line in very little time: URG estimates which of two hands takes each note and lists moves of half the line or more faster than three line widths a second, noting whether the other hand is busy, as when ring keys 8 and 1 end up at the two ends of a converted falling chart. These are hints for play testing, not errors. `--chart <ID>` analyses one chart, and `--json` prints results for programs. `urg validate <chart>` lists every problem with its location and exits with status 1 when there are errors. With `--fingers <count>` it also warns about each stretch of a ring chart that needs more than that many fingers at once, at the stretch's first note: a tap, slide head or touch needs a finger only at its time, and a hold or moving slide from its start to its end. These are warnings and do not change the exit status. `urg batch validate` takes `--fingers` too. `urg diff <chart A> <chart B>` lists what differs between two charts, which can be in different formats, such as an original and its converted or round-tripped result. Different object IDs do not count; notes are compared by where they are (the ring, or the judgment line at the same position in the list) and by beat, and numbers less than a millionth apart count as equal. When one note at a beat changed, only the changed fields are shown, as in `position_x 0.0 -> 0.5`. When the BPM differs, notes at the same moment have different beats and show up as removed and added. The exit status is 1 when the charts differ. When an AstroDX package holds several levels, `urg info` lists them and reads the first by default; `--level <folder>` reads another one (`.` stands for the top of the package). `urg validate`, `urg import` and `urg convert` take the same option.
2. **Convert.** `urg convert <chart> --to rpe -o out/ --report report.json` turns a Simai chart into RPE (name the report `report.html` to get a page you can open in a browser); use `--to simai` for the other direction. By default it converts as much as it can and lists each approximation and loss in the report. With `--strategy strict` it stops at anything the target cannot represent exactly and writes nothing. `--strategy gameplay` keeps notes where players of the target game expect them, and `--strategy presentation` adds extra judgment lines to recreate effects such as spinning stars, converging touches and fireworks. When converting Simai to RPE you can also pick each effect: `--touches` chooses how touches are drawn (`hover` above the lane, `line` on the judgment line, `converge` from four sides), `--stars spin` makes stars spin as they fall, `--fireworks lines` draws fireworks as rainbow lines, and `--breaks flick` turns break taps and break slide heads into flicks. Options you leave out take the defaults of the chosen strategy; see the [conversion rules](compatibility/conversion.md#演出选项) (Simplified Chinese). When converting RPE to Simai you can adjust the mapping: `--lanes line` picks keys by where notes are along their line (the default, `screen`, uses where they are on screen when judged), `--lane-width 150` sets the width of each lane, `--drags tap` turns every drag into an EX tap, and `--flicks` chooses what flicks become (`break-ex`, `break`, `ex` or `tap`). `--to ma2` writes a maimai MA2 chart: a single file when the output name ends in `.ma2`, and a folder holding `chart.ma2` otherwise. It writes one chart at a time; pick it with `--chart`. See the [MA2 notes](compatibility/ma2.md) (Simplified Chinese) for what changes. `--to pez` writes a Phira package: a `.pez` archive when the output name ends in `.pez`, and a folder otherwise, holding `info.yml`, `chart.json` and the resources. RPE, PEC, official Phigros and PBC charts inside a `.pez` can be read. `--to pec` writes a PhiEdit PEC chart: a single file when the output name ends in `.pec`, and a folder holding `chart.pec` otherwise. It writes one chart at a time. What PEC cannot hold, such as parent lines, extended events and several event layers, is reported item by item; see the [PEC notes](compatibility/pec.md#写出) (Simplified Chinese). `--to pgr` writes an official Phigros chart: a single file when the output name ends in `.json`, and a folder holding `chart.json` otherwise. Official events are all linear, so easings are cut into straight pieces, and BPM changes are converted by time in seconds; see the [official chart notes](compatibility/pgr.md#写出) (Simplified Chinese). `--to pbc` writes a Phira binary chart: a single file when the output name ends in `.pbc`, and a folder holding `chart.pbc` otherwise. It writes one chart at a time. Values are converted the way Phira reads an RPE chart, and what PBC cannot hold, such as curved speed changes, is reported; see the [PBC notes](compatibility/pbc.md#写出) (Simplified Chinese). Easings written as math expressions, such as `sin(p * tau)`, become 16 straight pieces per beat when writing RPE, PEC, official charts and PBC, with a warning; expressions that follow the combo, hits, misses or the music (such as `exp(-hit * 8)`) are written as they look with nothing hit and the music silent, with a second warning. In URC a child line can follow its parent along the screen's axes, so it doesn't circle the parent when the parent turns; RPE and PBC can't hold that, so such lines are written to circle the parent, also with a warning. A line can also be judged somewhere other than where it is drawn, for example spinning on screen while its judgment stays level; RPE, PEC, official charts and PBC only hold what is drawn, so notes are judged there instead, with a warning. You can also transform the result: `--mirror left-right` or `--mirror up-down` mirrors it, `--rotate 2` turns it clockwise by two steps of 45° (negative numbers turn it the other way; line charts only turn by half a circle, so by multiples of 4), `--random 42` picks a mirror or turn from the seed (the same seed always picks the same one, never the chart as it was; line charts pick from the two mirrors and the half turn), `--shuffle 42` moves each ring note on its own, picked from the seed (notes at the same moment, and notes while a hold is down, never land on the same key; a note with every key taken stays where it is, with a warning; line charts stay as they are), and `--notes all-break`, `all-ex` or `all-touch` makes every ring note a break, an EX note or a touch. `--notes no-slide-heads` removes every slide head, and `--notes touch-to-tap` turns touches into taps or holds on the key of the same number (touches in the C area have no key and stay; those that would land on a key already taken at the same moment are removed, with a warning). Note changes only affect ring notes, so writing a line format such as RPE gives a warning. `--random-types 42` gives each note a type picked from the seed: each ring note is or isn't a break and an EX note, and each Tap, Drag and Flick on judgment lines becomes one of the three, while holds keep their type. The mirror comes first, then the turn, the random pick, the shuffle, the note change and the random types, and batch conversions take the same options.
3. **Keep the original.** `urg import <chart> -o song.urc` saves the chart as URC. When you convert to URC (`--to urc --playfield ring` or `lines`), both the original playfield and the converted one are kept. When you convert to a Phira or AstroDX package, add `--keep-source` to store the chart as it was before conversion in an extra `urg-source.json` file. When `urg` reads the package again, it restores the original chart as long as no other tool has changed the chart in the package. For example, a `.pez` made from a Simai song reads back with all its ring charts. If the chart was changed, `urg` reads the chart in the package and warns that the stored data is out of date. `urg batch convert` takes `--keep-source` too. Other output formats cannot hold the data, and `urg` says so.
4. **Pack and unpack.** `urg import <chart> -o <folder>` saves a URC folder, `urg pack <folder> -o song.urc` bundles it with its music and artwork, and `urg unpack song.urc -o <folder>` extracts it. Missing resources are reported one by one and skipped, and so is a resource whose content doesn't fit its use, such as a file named `track.mp3` that is really a PNG image. Resources are copied into the archive by default. `--reference <ID>` keeps only the relative path of that resource, so the recipient's copy is found next to the package when it opens. `--keep-out` does this for every resource whose terms don't allow passing it on, including unknown terms, and `--embed <ID>` still puts a resource you name inside. You can give both options more than once. Before you share a package, `urg credits <chart>` lists the authors and licences of the chart data and of each resource; with `--redistribute` (passing it on) or `--commercial` (a paid use) it also notes possible licensing problems, and `--json` adds the resources to leave out for players to supply. The notes do not change the exit status.
5. **Process many charts.** `urg batch validate <path>...` checks every chart it finds, and `urg batch convert <path>... --to simai -o out/` converts them into `out/`, keeping their folder structure. A chart file or folder given directly counts as one chart. Other folders are searched recursively: each folder with `urc.json`, `maidata.txt` or a Phira information file (`info.yml`, `info.txt` or `info.csv`), each `.urc`, `.pez`, `.adx`, `.pec`, `.pbc` and `.ma2` file, and each `.json` file that reads as URC, RPE or an official Phigros chart counts as one chart; entries starting with `.` and symbolic links are not searched. Each level of an `.adx` with several levels counts as one chart, named after its level folder inside the package's name, such as `collection/Second`, and the progress lines and `--json` results name the level. URC output is saved as `.urc`, Phira package output as `.pez`, AstroDX package output as `.adx`, and Simai or RPE output as a folder with the resources. MA2 output is a folder holding `chart.ma2`, and PEC, official chart or PBC output a folder holding `chart.pec`, `chart.json` or `chart.pbc`. When a song has several judgment-line charts, RPE and official chart output saves each one as a `.json` named after the chart ID, and PEC and PBC output as a `.pec` or `.pbc`, and when it has several ring charts, MA2 output saves each one as a `.ma2` named after the chart ID. `--name` names the outputs from a template, with `/` between folders. It can use `{path}` (the default: where the chart was found), `{dir}` (the folder part of that), `{stem}` (its last part), `{title}`, `{artist}` and `{to}` (the format written), as in `--name "{artist}/{title}"`. An empty title or artist falls back to `{stem}`, characters that file names cannot hold become `_`, and `{{` and `}}` stand for braces. An existing output counts as a failure by default; `--existing skip` skips it, `--existing overwrite` writes over files with the same names, keeping other files in the folder, and `--existing rename` saves it as `name (2)`, `name (3)` and so on. Two charts in one batch that get the same name are renamed the same way, and fail with the other settings. `--dry-run` reads, converts and checks without writing anything. Failed charts are skipped by default; `--fail-fast` stops at the first one. The conversion options are the same as for `urg convert`, and the exit status is 1 when any chart fails. `--reports html` (or `json`) writes a conversion report next to each output, such as `out/songs/a.report.html`; URC output only changes gameplay style, and so gets a report, with `--playfield`. `urg batch pack <path>... -o archives/` packs every URC folder it finds (one holding `urc.json`) into a `.urc` archive, and `urg batch unpack <path>... -o folders/` unpacks every `.urc` it finds into a folder of the same name. Both also take `--existing`, `--dry-run` and `--fail-fast`; overwriting while unpacking keeps files the archive does not hold. Paths can be patterns such as `songs/*.urc`; the Windows command prompt and PowerShell do not expand them, so `urg` does. Ctrl+C stops the batch once the current chart is done, counts the rest as not run and exits with status 130; press it again to stop at once.

6. **Use pipes.** An input of `-` is read from standard input, and `-o -` writes the chart to standard output, for example `urg convert - --to rpe -o - < maidata.txt > chart.json`. Standard input has no folder around it, so Simai and RPE charts read from it have no resources; a `.urc` or `.pez` archive brings its own. Standard output gets a single chart file (for URC, the contents of `urc.json`); resources are not written, and you are told so. With `--to pez` it gets the whole `.pez` archive, resources included. Diagnostics and the report still go to standard error. `-o -` cannot be combined with `--json`, and batch commands do not read standard input.
7. **Shell completion.** `urg completions <shell>` prints a completion script for `bash`, `zsh`, `fish`, `powershell` or `elvish`. In Bash, for example, run `urg completions bash > ~/.local/share/bash-completion/completions/urg` and open a new terminal. `urg inspect <package>` checks a `.urs` resource pack, a plugin package or folder, or a `.urt` template package. It prints the name, author, file count and each problem, such as an image the pack refers to but doesn't contain, and exits with status 1 when there are problems; `--json` gives the same as JSON. `urg --version` shows the version, and `urg check-update` asks GitHub Releases whether a newer version is out. It is the only `urg` command that goes online, it only does so when you run it, and the request carries nothing but the `urg` version. A preview build looks at previews too by default; `--channel stable` looks only at stable releases and `--channel preview` includes previews.
8. **Save the settings you use often.** Conversion settings can go in a TOML config file, named with `--config urg.toml` or the `URG_CONFIG` environment variable. The `[convert]` table applies to every conversion, and each `[presets.<name>]` table is a preset you pick with `--preset <name>`. Options given on the command line win over the preset, and the preset wins over `[convert]`. The keys have the same names as the options: `strategy`, `lanes`, `lane-width`, `drags`, `flicks`, `touches`, `stars`, `fireworks`, `mirror`, `rotate`, `random`, `shuffle`, `notes`, `random-types`, and `existing` and `name`, which only batch conversions use. A wrong key or value is reported with its line.

   ```toml
   [convert]
   strategy = "best-effort"

   [presets.phira]
   lanes = "line"
   lane-width = 150
   flicks = "ex"
   existing = "skip"
   ```

Add `--json` to any command for JSON output. The exit status is 0 on success, 1 when validation or conversion finds errors, `urg diff` finds differences, or a file cannot be read or written, 2 when the command-line arguments are wrong, and 130 when a batch is cancelled with Ctrl+C. For how much of each format is supported, see the [Simai](compatibility/simai.md), [RPE](compatibility/rpe.md), [PEC](compatibility/pec.md), [official Phigros](compatibility/pgr.md), [Phira package](compatibility/pez.md), [AstroDX package](compatibility/adx.md) and [conversion](compatibility/conversion.md) notes (in Chinese).

### Conversion examples

The commands below use the sample charts in the repository's `tests/samples/`; replace the paths with your own charts.

**Convert a Simai chart to RPE and read the report in a browser.** The terminal lists each change and ends with a summary; `report.html` holds the same entries with their places in the original chart:

```bash
urg convert tests/samples/simai/features --to rpe -o rpe-out --report report.html
# Converted 32 object(s) into 119: 21 exact, 9 approximated, 2 lost, 1 cosmetic change(s).
```

**Write the result only if nothing has to be approximated.** With `--strategy strict`, the first approximation stops the conversion with exit status 1, and nothing is written:

```bash
urg convert tests/samples/simai/features --to rpe -o rpe-out --strategy strict
# error: strict conversion stopped: warning [convert.break_lost] inote_4 9:1: ...
```

**Check that a round trip loses nothing.** Save as URC, export back to the original format, then compare with `urg diff`. It prints `No differences.` and exits with status 0 when the two match:

```bash
urg import tests/samples/rpe/features -o song.urc
urg export song.urc --to rpe -o back.json
urg diff tests/samples/rpe/features back.json
```

**See which notes a conversion changed.** `urg diff` also compares charts of different formats and gameplay styles. Convert back to the original style and compare to see every changed note:

```bash
urg convert tests/samples/simai/features --to rpe -o rpe-out
urg convert rpe-out --to simai -o back
urg diff tests/samples/simai/features back
# ~ charts[expert->easy].ring.notes at beat 24 (11.900 s): duration {"seconds":"3/2"} -> ...
```

**Make a Phira package.** An output name ending in `.pez` gives an archive, which `urg info` reads directly:

```bash
urg convert tests/samples/rpe/features --to pez -o song.pez
urg info song.pez
```

**Preview a batch first.** `--dry-run` reads, converts and reports on every chart without writing files:

```bash
urg batch convert songs/ --to rpe -o out/ --dry-run
```

## Make a stress-test chart

To find how many notes or judgment lines a device can take before frames drop, make a stress-test chart with `urg stress`. It has no music. Play or preview it with the performance monitor on. The same settings make exactly the same chart on every device, so you can compare devices and versions.

```bash
# A ring chart: 40 notes a second in chords of three, three in ten of them holds, for 2 minutes
urg stress --notes-per-second 40 --chord 3 --holds 0.3 --seconds 120 -o ring-stress.urc
# A line chart: 200 judgment lines, each moving, turning and fading 4 times a beat
urg stress --playfield lines --lines 200 --moves-per-beat 4 --notes-per-second 60 -o lines-stress.urc
```

Notes come at an even rate, and the notes of a chord are on different keys; on a line chart the notes go to each line in turn. `--seed` picks the keys, positions and line movements, and is 0 by default. A stress-test chart can have up to a million notes, 1000 judgment lines and four million line events (each move, turn and fade counts once) and last up to an hour, with chords of up to eight notes on the ring.

## Choose where URG opens

The first time you open URG with an empty library, you'll see four ways to start: open a file, import charts, browse the online library, or create a project. Browse the online library isn't shown in offline mode.

After that, once URG has loaded it goes straight to the page you choose in Settings: your local library (the default), the online library, recently played, the chart editor, or wherever you were when you last closed URG. In offline mode, URG opens your local library in place of the online one.

## Open a chart

For a quick preview, open a local chart file or chart package. You won't need an account or have to upload anything. URG won't keep a copy of the file after you close the preview.

To open the chart from your library later, save it to your collection. URG keeps the original format by default. On desktop, you can also link an existing chart folder and read its files in place. Each song card represents one package. Select a difficulty tag on the card to switch difficulties.

## Switch the library view

The library has four views. List shows one song card a row with its difficulties, Grid puts the illustrations first, Compact fits more songs on the screen, and Table shows the columns you pick in Settings: by default the title, artist, difficulties, BPM, length and best score. The library scrolls continuously by default. You can switch to pages of 10 to 500 songs in Settings, 50 by default.

When you open a chart and come back, URG returns to where you were. If you changed the sort and the selected chart moved, the library scrolls to it, or opens its page when you use pages.

## Work on several songs at once

Hold Ctrl (⌘ on macOS) and click to select songs one by one, or hold Shift and click to select every song between two. Hold both to add that run of songs to what you already selected. On a touch screen, long-press a song to start selecting, then tap to add or remove songs. You can then favorite, file, export, convert or delete them together. If every selected song is already a favorite, the favorite button removes them from your favorites instead. When you change the search or the filters, songs that are no longer shown are deselected, so a batch action only reaches songs you can see.

## Import a package that is already in the library

When a package you import is already in the library, URG asks what to do, with the recommended choice first.

| What URG found | Choices, recommended first |
| --- | --- |
| The same file, or the same charts, song details and resources | Skip, keep both |
| The same charts with other song details or resources | Update, keep both, skip |
| Only some difficulties changed, were added or were removed | Update, keep both, skip |
| No chart in common, but the same title | Keep both, update, skip |

When you update, difficulties whose content did not change keep their scores. A package with the same title and other charts is imported on its own unless you confirm that it is a new version of the same package, so another song with the same name never replaces the old one. The same charts from different sources each keep their source and share scores by difficulty. In a batch import, tick "Apply this to all conflicts of the same kind" and URG stops asking about that situation for the rest of the batch.

## Remove a chart from the library or delete it

**Remove from library** only takes the chart off your library list, and its files stay as they are. If you added the chart by reference, refreshing the library won't add it back.

**Delete chart files** asks you to confirm first. For a chart you saved to the library, only URG's copy is deleted, and the file you imported stays. For a chart you added by reference, the original files in your own folder are deleted, so URG asks you to confirm a second time. There's no recycle bin in the app, but if your system has one, the files may go there first.

Both keep the chart's play history and replays, so your scores come back if you import it again.

## Change where URG stores data

On desktop, you can choose separate folders for data, cache, recordings and backups. Two kinds of data can't share a folder, and no other folder can be inside the cache folder, because clearing the cache deletes everything in it. When you change a folder, URG moves your data, recordings and backups to the new location. The cache isn't moved; URG rebuilds it as needed.

In portable mode, URG keeps the data it manages in the `data`, `cache`, `recordings` and `backups` folders next to the program, so you can copy the whole program folder to another computer. In portable mode, a relative path means a location inside the program folder. If you choose a folder outside the program folder, URG tells you that it won't move with the program. Linked charts in your library stay where they are, so the original paths still need to be reachable after a move.

## Convert a chart in the app

To create a separate chart in another format, open the conversion page on desktop or the web. To see the same chart from a different perspective, simply [switch views](#compare-the-two-views).

1. Select a local chart and run validation. To inspect the files in a chart package, unpack it first.
2. Choose a target format and conversion strategy, then run the conversion. Review the report for changes to notes, paths, or effects.
3. Open the exported chart to check the result. To share the music and artwork with the chart, include them when you pack it.

## Preview a batch conversion

Use the command-line tool (CLI) to check a batch conversion before writing files. You can preview the original charts directly without converting them.

1. **Select the files.** Specify a directory or wildcard pattern. Include subdirectories if needed. Choose the target format and a conversion preset.
2. **Run a dry run.** Check the terminal for changes to notes, timing, or effects. A dry run writes no files. For example, when converting Simai to RPE, check which Slides would become sequences of Drags.
3. **Review the differences.** Choose strict conversion to stop when the target format cannot represent something accurately. If approximations are acceptable, you can choose best-effort conversion.
4. **Convert the files.** Confirm the output directory, naming pattern, and how to handle name conflicts. Turn off the dry run and start the conversion. You can skip failed files and continue or cancel the task. Export a JSON or HTML report to keep a record.

## Embed the player in a web page

Websites can embed the URG player with the `<urg-player>` tag, for example:

```html
<urg-player src="song.urc" gameplay="falling" start="30" end="60" controls loop></urg-player>
```

By default, the chart plays as Auto Play. With `mode="play"`, visitors play it themselves and see their judgments, but no score is saved. `autoplay`, `muted`, `loop`, and `controls` work as they do on `<video>`. Browsers usually allow autoplay only while muted, so add `muted` if you need autoplay. Attributes with invalid values are ignored, the player still shows, and the browser console lists what was ignored. For every attribute, see the [WebAssembly library notes](architecture/wasm.md#网页嵌入). The player component will be available once the renderer is ready.

## Prepare the web app for offline use

By default, URG downloads each module when you first use its features. Before going offline, open URG while connected and let it cache the core app. On supported platforms, you can also install URG on your desktop or home screen and run it in a separate window or full screen.

1. **Choose your features.** For example, download the preview modules before a trip. If you also want to play, edit, or convert charts, select those modules or download the full app at once.
2. **Prepare your charts.** The full app includes all built-in features. Download charts and their assets separately or bring local chart packages.
3. **Check your setup.** Disconnect, reopen URG, and try the features you need with your chosen chart. Reconnect to download any missing modules or assets.

You can review storage usage and clear cached data by category. Clearing removes only data URG can rebuild, such as precompiled charts and decoded covers. Your original charts, assets, and edits stay, and so does anything in use. Updates can download in the background. You choose when to apply them.

## Choose an update channel and try new features

Choose Stable for everyday preview and play, Preview to test new features, or Nightly for development testing. Nightly builds run daily when the code changes. You can check for updates, download a new version, or roll back to an earlier one.

Each channel also gets the releases of the steadier channels: Preview offers stable releases too, and Nightly offers everything. You can skip a version, and URG tells you again once a newer one is out. If you move from Preview back to Stable while running a version newer than the latest stable release, URG offers no update until a stable release catches up, and you can roll back to the latest stable release instead. The rollback list marks versions outside your version's compatibility range, such as going from 0.3 back to 0.2, or from one release candidate back to an earlier one of the same version. Those versions may not read data you saved since, so back up before rolling back. Withdrawn releases never appear in the update or rollback lists.

**Try individual features on Stable.** Open Settings, review the experimental features available in your version, and enable the ones you want to try. If an action would change a data format, URG will warn you and offer a backup before writing the changes. For example, if the experimental chart editor asks to upgrade an older project, back up the original first.

If your device needs to stay on a particular version, check whether it has long-term support (LTS) and when that support ends. Older versions may remain available for download after maintenance ends.

## Compare the two views

Open the preview from the song details. You can switch views during playback or while paused. Ring arranges buttons and touch regions around a circle. Falling uses moving, rotating judgment lines. Switching views preserves both the current position and the playback state.

To inspect a Slide, pause in Ring view, seek to the middle of the path, then switch to Falling to see how you would play it at the same instant. Check the mapping notice for any approximations. Switching views leaves the original chart intact.

## Preview live from an external chart editor

A chart editor that supports the URG preview link can use URG as its preview window. It can push unsaved changes, start playback from a chosen point, control playback, pausing, seeking, and speed, and switch play styles and skin presets. URG only accepts connections from the same computer.

The first time an editor connects, URG shows its name and the permissions it asks for, and you choose which to grant:

- **Read.** See the playback position, judgments, chart analysis, and screenshots.
- **Control.** Play, pause, seek, change speed, and switch play styles and skin presets.
- **Edit.** Open files on this computer and replace the current preview with the chart the editor pushes.

URG doesn't carry out anything you haven't granted, and the editor is told why. You can change this later in Settings.

## Keep attributes in sync across playfields

When you adjust a note in Falling that was mapped from Ring, URG syncs each attribute on its own. For example, if you redraw only the Falling path of a Slide and later move the Slide half a beat earlier in the original chart, the Falling note also moves half a beat earlier and keeps your path.

If the original path changes too, the workbench marks a conflict and keeps your adjustment for now. You can keep your adjustment, regenerate it from the original, compare both versions before deciding, or unlink the note to edit it on its own. Other attributes keep syncing. You can list the attributes you adjusted at any time and restore any of them to the automatic mapping. When you delete a note from the original chart, mapped notes you never adjusted are deleted too, and for adjusted ones URG asks whether to delete them or keep them as independent notes.

## Browse the edit history and go back to an earlier state

The edit history lists every edit of the project in order, one list for all difficulties. Select a step to bring the project back to how it was when that step was done; the later steps stay, so you can jump forward again until you make a new edit. When you close the project and open it again, you can keep undoing and redoing; if the project file was changed outside URG, the old history no longer fits the charts and URG starts with an empty history. In Settings you can limit how many steps the history keeps and how much space it takes. The oldest steps go first, and the latest step is always kept.

## Compare two versions of a project

Select two versions in the version history to see what was added, removed and changed between them: the song details, resources, each difficulty's settings, and the individual notes and judgment lines. A change says what was changed, such as the beat or the key, and selecting it takes you to that note or line. A difficulty added or removed as a whole shows as one entry. When you restore an older version, you can replace the current project or save it as a copy.

## Copy notes and judgment lines between difficulties

Select notes or judgment lines, copy them, switch to another difficulty and paste at the cursor. A whole judgment line comes with its animations and notes, and line notes copied on their own go on the judgment line you pick. You can undo a paste in one step, and the pasted notes are edited independently of the originals from then on. Copied judgment lines lose their parent line, and the workbench lists them so you can assign a parent again. To start a new difficulty, you can also copy a whole existing one.

## Place notes on the beat grid

Notes snap to the beat grid while you place and drag them. The grid divides each beat into equal parts; you can switch between the common 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48 and 64 divisions or enter any other, such as 3 for triplets, 4 for sixteenth notes or 5 for quintuplets. Beats are kept as exact fractions, so notes do not drift however often you move them. The arrow keys or the nudge buttons move the selected notes one grid step; a note off the grid first moves to the nearest line on that side. When the chart has time signatures, the grid starts again at every bar line: in 7/8 with a quarter-note grid, the lines fall one beat apart from each bar line, the bar line itself is always a line, and grid steps never skip a bar line.

When you drag with a finger, fine mode moves the note a quarter of the distance your finger moves and snaps to a grid four times as fine, so you can place notes precisely on a small screen. With snapping turned off, notes are placed on 1/1920 beats. When you open an imported chart, the workbench suggests the grid that fits all its notes.

When you change the BPM or the offset, you can keep notes on their beats, so they move earlier or later with the new BPM, or keep them at their times, so they move to new beats, which you can also snap to the grid (counted from the new bar lines when there are time signatures). Keeping times turns lengths written in beats into the new number of beats, while lengths written in seconds stay as they are. The whole change is one step you can undo.

When you insert bars, the notes and animations from that point on move later together, holds and animations that run across the point get longer, and the inserted bars take the BPM, time signature and speed in effect at that point. When you delete bars, the notes that start in them are removed, everything after them moves earlier, holds and animations that run into them get shorter, and the BPM, time signature and speed after the deleted bars stay as they were. Both are one step you can undo.

When you change the timing, you can apply it to the other difficulties too. The offset, the BPM and the time signatures are handled one by one: whatever another difficulty had in common with this chart changes with it, and whatever it set on its own stays. For example, if one difficulty has its own offset, changing the BPM changes its BPM too while its offset stays its own. Inserting or deleting a bar can apply to the other difficulties too: those with the same BPM as this chart get the same beats inserted or deleted at the same place, and those with BPM of their own stay as they are.

A chart can record time signature changes, such as 3/4 from beat 16 on. Time signatures only decide how bars are divided and never move notes in time. Each one starts a new bar. Bar lines on the timeline, the metronome's accent on the first click of each bar, stepping by bars and the bar edges of practice loops all follow them. Simai's `||s3/4` comments and MA2's `MET` lines are read as the chart's time signatures. They are written back at the same beats when you save to the same format, and they carry over when you convert between Simai and MA2.

## Edit against other difficulties

While editing one difficulty, you can show the notes of other difficulties over it to compare rhythms and patterns, for example to check that Expert simplifies Master's rhythm. The overlaid notes are for reference only and cannot be selected or changed. Difficulties usually share the BPM and offset, so their notes sit on the same beats; a difficulty with its own BPM or offset is lined up by the time you hear in the audio. A difficulty that uses other music is marked, because its notes do not match the music you hear.

## Draw slides and pick touch areas with your finger

When you place a note on the ring, it goes on the key nearest to where you tap; a touch note goes in the nearest touch area. To draw a slide, hold on its start key and drag along the path. When you let go, the shape closest to your stroke is placed, and the other close shapes are offered so you can switch with one tap. The shapes you can draw are straight lines, arcs along the outer ring (including a full circle), turns through the center, and `V` shapes that turn two keys away; loops around the center and zigzags are picked in the properties panel. Chained slides are drawn one segment at a time, each from the end of the last.

## Edit a chart as Simai text

You can edit a ring chart directly as Simai text. The text is what the exported `maidata.txt` has after the difficulty's `&inote_N=`, including the BPM, time signatures, comments and the end mark `E`. When you are done, the whole text applies as one edit, and one undo brings the chart back; the offset and the other difficulties stay as they are. Notes you did not change, and notes changed in place such as a hold made longer, stay selected. Mistakes are marked by line and column, and notes that cannot be read are kept as written.

## Test playback and test play

From the workbench you can start a test playback (the chart plays itself and the editing tools are hidden) or a test play (you play the notes) at any time, with your unsaved changes. Start from the beginning of the song, from the timeline cursor or from a time you enter. When you leave, the workbench goes back to the difficulty, the selected objects, the cursor position and the zoom from before. If selected notes or judgment lines were deleted elsewhere meanwhile, they are no longer selected and the workbench lists them; if the whole difficulty was deleted, no difficulty is open.

## Save and reuse presentation templates

You can save an animation, an effect, a group of judgment lines or a whole presentation section as a template, reuse it in this chart or in other projects, and share it with other charters. When you save it, you decide which values others can adjust, such as colors, durations in beats, repeat counts, textures and sounds, and give each a default and an allowed range.

When you reuse a template, you only adjust those values, and everything else stays as it was. For example, if you change a chorus effect from 8 beats to 16, a judgment line that was halfway through its turn at beat 4 is now halfway at beat 8. Textures and sounds can only point to files inside the template or project. URG warns you when a template uses a value it doesn't define, has a default outside its range, or has a value it never uses. Only an unused value still lets you use the template.

Templates are shared as `.urt` files. A `.urt` file holds one template: a presentation template with adjustable values, a new kind of note built from basic interactions, or a set of notes and judgment lines copied from a chart, together with the textures and sounds it uses and its name, author, version and licence. Before importing, URG only reads the description and the list of files, and lists missing files and problems with the template itself. Files whose paths point outside the package, or that are too large, are refused.

## Let notes play the melody

You can assign sounds from the song to notes as key sounds, so the backing track plays as usual and the player's hits play the melody. Each key sound has its own settings:

- **When it plays:** on the player's actual hit (the default), so early and late hits sound early and late; or at the note's time in the chart, so the rhythm always stays exact.
- **On a miss:** nothing plays (the default), so a missed note is heard as a gap; or it plays at the chart time anyway, so the melody stays whole.
- **How long it lasts:** the whole sound plays (the default); or, on a Hold, the player controls it, and it stops with a short fade when they let go or the Hold ends.

A Slide can also change the sound's pitch (up to 12 semitones up or down), volume or left-right pan as it moves along. The assist sound ignores these settings and always plays at each note's chart time, so you can compare it with your own timing.

A chart can also add sounds that follow the beat or events: every few beats (such as a cowbell every second beat, between a first and a last beat if you like), on given beats, or at each note or the start of each animation. When you pick notes by kind, "notes" covers every note and "Tap" only Taps; fake notes don't count. Each sound can come some beats early or late (so a riser ends right on the beat), with its own volume and left-right pan. These sounds are timed in beats, so they keep to the music when the BPM changes, and seeking or looping never repeats or skips one.

## Make new notes from basic interactions

You can combine basic interactions into a note template of your own. Each step is one interaction: press, release, hold, contact, follow, flick, direction, repeat, avoid, analog or motion, with the beat it starts at from the note's start and how many beats it lasts. A direction isn't judged on its own. It gives the flick or follow before it a direction and how far off it may be.

You can also add constraints: one finger throughout, changing hands allowed, or a different finger for each action, and the left hand, the right hand or a particular input device. Steps can be grouped to be done together, in order, or any one of them, and a step can wait until earlier steps succeed. A template lists every problem before it can be saved, such as a direction with no flick or follow before it, a repeat of fewer than two actions, a step waiting for a later one, or judgment settings whose stages don't match the steps. Each step except a direction is one stage of a compound note, judged as the next section describes.

For example, "press, hold for one beat, follow a curve for two beats, then flick right at the end" has five steps and is judged as four stages. Once saved, you can place it again in the same chart or another project, or share it with other charters.

## Set how a compound note is judged

A compound note is made of stages, such as press, hold, follow and flick right. You can choose from six ways to get its result. **Independent** scores each stage on its own, with its own combo. **Whole** takes the average of the stages. **Worst** takes the worst stage, so missing any stage misses the note. **Weighted** uses weights you set. **Key nodes** requires the stages you choose, and the note is missed without them; the other stages count toward the result. **Custom** combines "worst of", "best of" (for a choice of actions), "weighted average" and "must be done".

Each stage can count for score, for combo, or for neither. A key stage that doesn't count for score still has to be done. You can also choose whether the later stages are still judged after a missed stage or missed with it, and set a bonus for doing every stage perfectly. For example, if the final flick is judged on its own, missing it keeps the score from the first three stages.

## Study a pattern with Auto Play

Turn on Auto Play in the preview to see automated hits, simulated touch paths, judgment text, and hit effects. The preview shows the demo's combo and score separately from your own results.

For a demo closer to a real player, use human-like auto play instead. It moves each hit of Auto Play a little early or late at random. You can set how far, and the same seed always plays the same way.

For example, set points A and B around two intersecting Slides, loop the section, and slow playback to 0.75×. Pause and step forward one frame at a time to see when the paths cross.

## Review or practice a difficult section

| Goal | Action |
| --- | --- |
| Slow down the music | Set playback speed to 0.75×. Pitch stays the same by default. |
| Change only the note speed | Adjust scroll speed independently of music playback speed. |
| Watch a section repeatedly | Set points A and B on the preview timeline to loop the section. |
| Practice the section yourself | Enter practice at the current position or drag across the note density graph in song details to select a range. |

Practice starts paused. Adjust the start, end, and speed, then resume. The countdown gives you time to prepare without judging your inputs. At the end of the section, the player returns to the start and pauses so you can make adjustments before trying again.

Playback speed ranges from 0.25× to 4×. Besides keeping the pitch, which is the default, you can let the pitch follow the speed, like a slowed-down record, or raise or lower the pitch on its own by up to 12 semitones.

## View past scores and the progress curve

The history area of the chart details page shows, for the playfield and scoring system you picked, your personal best, how many times you played, your latest 10 runs, and when you first cleared, got a full combo and got an all perfect. The progress curve shows each run's score and your personal best rising over time. Runs with a mod that makes the chart easier, such as Auto Play, still count as plays and appear among the latest runs, but are left off the curve. Select a run to see its judgments and any saved replay.

## Import scores from MajdataPlay

In MajdataPlay, choose Export Backup under Settings → Backup, then import the backup file from the `ScoreBackups` folder into URG. Scores for charts in your library go into your play history, count toward your personal bests, and are marked as coming from MajdataPlay. Falling mode scores count as judgment line play.

Each difficulty imports as one score with your best achievement, FC/AP, and the time of your last play. Scores for charts not in your library yet, difficulties you never played, and scores you've already imported are skipped, and URG tells you why when it's done, so importing again is safe. Backups from older versions of MajdataPlay can't be matched to charts, so export them again from a current version.

When you migrate from another player, URG only links a chart directly when its content is the same or it was linked when you imported it. A chart that only has the same title, artist and difficulty name is shown to you to confirm first, so scores don't go to another chart with the same name. Favourites are only added, never removed. Settings only replace the ones you haven't changed in URG; the rest keep URG's values, and the report lists the other player's values. Mods that URG has no counterpart for keep their original names. Those scores are saved as usual but don't count toward your personal best.

## Save scores, replays and recordings at the results screen

By default, every run's score goes into your play history, including runs with Auto Play, practice and other mods that don't count toward your personal best. You can choose to be asked first when such a mod is on, or to keep only scores that count toward your personal best.

Input replays and recordings are handled separately. By default, the results screen asks whether to keep each one, with Keep selected first when you set a new personal best or a Full Combo. You can also always keep them, never keep them, or keep them automatically only for new personal bests and Full Combos. Runs with Auto Play have no input replay to save.

A run with a saved input replay can be judged again under other judgment rules, for example with narrower windows, to see which notes would get a better or worse grade. The result is shown separately as a simulated score that names the rules it used, and never replaces the real score.

## Pause and resume a playthrough

**Both manual and automatic pauses preserve eligibility for a personal best.** The usual rules for active mods and gameplay settings still apply. Saved input replays include pause and resume events.

By default, switching away pauses gameplay and practice, keeping your practice range intact. Incoming calls and disconnections of the active audio device also pause playback. URG resynchronizes audio and visuals before resuming. You can customize the rewind duration, countdown length, and cue sound, use just the countdown, or resume immediately.

**You need to pick up any ongoing Hold, Slide, or Drag yourself.** You can start holding or following the path during the lead-in. At the pause point, URG resumes judgment using your actual inputs. It won't hold notes for you. The lead-in awards no extra points, adds no new misses, and leaves previous misses intact.

For example, suppose a Hold runs from 8 to 12 seconds. If you pause at 10 seconds and rewind by 3 seconds, you can start holding again at 8 seconds. Make sure you're holding when judgment resumes at 10 seconds, then keep holding until 12 seconds.

To keep listening to a chart preview while using another app, enable background preview playback. You can choose separate behaviors for loss of window focus, minimizing, switching apps, and locking the screen. In the background, the main menu and library drop to 10 frames per second by default. You can pick another frame rate or stop rendering entirely. A window that has only lost focus keeps drawing normally. When you return, the main menu and previews pick up on their own, while gameplay, practice, and the editor wait for you to continue. On desktop, you can minimize URG to the system tray. On supported mobile devices, you can control playback from the notification panel.

When you switch away from the editor, URG saves your project and keeps your editing session intact. While you edit, URG autosaves every two minutes by default, and only when something changed. It keeps the 20 most recent automatic backups. Named snapshots are never rotated out. If the app closes unexpectedly and an automatic backup is newer than your last manual save, URG offers to restore it. Where the platform allows, downloads, conversions, and video exports continue in the background. Cloud sync follows your settings. If the app closes unexpectedly, you can recover unfinished tasks when you reopen it. Interrupted downloads can resume where they left off.

## Save and share judgment presets

If you often play with the same judgment settings, save them as a preset. A preset keeps separate settings for ring and judgment-line play: the judge mode, strict judgment, how wide the judgment windows are, and how you play Taps, Touches, and slides. It also keeps the size of the Touch judgment areas.

- **Ranges.** Judgment windows can be up to twice as wide or as narrow as half. Touch judgment areas can range from half to twice their size. A name can't be empty and can be up to 64 characters long. URG marks any setting that is out of range, and you need to fix it before using the preset.
- **Defaults for a new preset.** A new preset starts with the built-in rules, and you play Touches and slides with keys. Letting URG complete them for you is your own choice.
- **Touch calibration.** The preset's Touch area size scales the result of your device's touch calibration rather than replacing it. When you switch devices, the calibration stays with the device and the preset goes with you.
- **Sharing.** You can copy a preset to other players or import it on another device. Presets saved by older versions open directly, with any missing settings filled in from the built-in rules. To open a preset saved by a newer version, update URG first.

You can still combine judgment settings freely without a preset. Presets don't change the judgment rules that chart designers define in their charts.

## Mix skins and resource packs

You can apply a whole skin or mix resource packs by component. For example, take the notes and tracks from one skin, the judgment text from another, and the hit sounds from a sound pack. Save the combination as a preset. You can assign presets to each play style and to individual charts. When you open a chart, URG uses the preset assigned to that chart, then the one for its play style, then your global preset.

When a chart includes its own resources, choose a priority in Settings:

- **Chart first.** The default. Uses the resources the charter included, keeping the original presentation.
- **Player first.** Uses your preset, keeping the look and feel you're used to.
- **Custom priority.** Choose per component. For example, use your preset for regular notes and hit sounds, and the chart's resources for special notes and judgment lines.

The app theme always comes from your settings, never from a chart. If neither the chart nor your preset provides a component, or a pack in your preset was removed, URG uses the built-in skin and the chart still opens.

You can also use a Phira resource pack as a resource pack. URG reads its `info.yml` and works out from the pack's files which components it provides: note images give notes, `hit_fx.png` gives the hit effect, sounds such as `click.ogg` give hit sounds, and a judgment line color set in the pack gives the judgment line. If a note image or the hit effect image is missing, URG lists the missing files, and those parts come from another pack or the built-in skin. The results music `ending.ogg` isn't part of the play skin.

You can also convert a skin for another playfield, for example to use a Phira resource pack on the ring playfield. URG keeps the parts both have, such as Tap, Hold, the hit effect and hit sounds, and lists the parts the target playfield needs that the skin lacks, such as Slide and Touch. For each missing part, you can use another image from the same skin (for example the Tap image for Touch notes too), fill it from the default skin, or leave it out. Sounds can only stand in for sounds, and images for images. The compatibility report before export lists which parts were converted, which were filled in and which the skin has but the target can't use. Conversion also splits or joins images between frame sequences and sprite sheets as needed. Filling in is only for converting skins; when a chart opens, missing resources still come from another pack or the built-in skin, component by component.

URG's own resource packs are `.urs` files. The `pack.json` inside names the pack, its author, version and licence, the image or sound each skin part uses, each image's frames, scale, anchor, tint and opacity, where the score, combo, accuracy, progress bar, title, difficulty and pause button go on screen, and optionally an app theme. Each position is one of nine points of the screen plus an offset measured in the screen's shorter side, so one layout fits landscape, portrait and any screen shape. Before installing, URG only reads the description and the list of files, and lists missing files, problems such as an image used for a sound part, and values out of range. When you make a pack from someone else's, the copy keeps the original author and licence and records which pack it came from.

In the built-in skin editor, you can change the image or sound of each part, adjust its scale, anchor, tint and opacity, change the name, author, version and licence, and include an app theme. When you drag the score, combo or another widget to a new place, URG records the place from the nearest corner, edge middle or center of the screen, so the widget stays in its corner on screens of other shapes. Every change can be undone and redone, and actions that change nothing don't take up the undo history.

### Adjust the app theme

The app theme is set apart from the play skin. Choose light, dark or following the system; when the system has no brightness setting, URG uses dark. The accent color can be a color you pick or come from the current song's artwork: URG picks the colorful hue that covers the most of it, and uses the default blue when the artwork has hardly any color. An accent too pale or too dark to see on the panels is made a little darker or lighter. The background can be the default one, the current artwork, or an image or video you pick (videos play muted on a loop). You can also adjust how opaque panels are, how much the background is blurred, how fast animations run and how large the interface is; text size has its own setting under accessibility.

### Lyrics and text formatting

A song can come with LRC lyrics. Each line lights up word by word as the song plays: by each word's time when the file has word times (written `<minutes:seconds.hundredths>` inside the line), and evenly until the next line starts when it doesn't. A line with several times shows at each of them, and `[offset:milliseconds]` moves every time that many milliseconds earlier. Lines URG can't read are skipped and listed by line number.

Text such as chart descriptions and song notes can be formatted with tags in square brackets: `[b]bold[/b]`, `[i]italic[/i]`, `[u]underline[/u]`, `[color=#FF8800]color[/color]`, `[size=1.5]1.5 times larger[/size]`, and `[icon=name]` to insert an icon. Tags can be nested, and sizes multiply, from 0.25 to 4 times. To show a bracket itself, write `\[`. A mistyped tag is shown as written and doesn't hide the rest of the text.

### Note colors and color vision

In skin settings, you can switch to a color-blind-friendly palette or choose a color for each note type. Before you save, URG checks that each note color stands out against the background. It also simulates three kinds of color blindness (missing red, green, or blue cones) and warns you which note types might be hard to tell apart. The check only warns you, and you can still use the colors you chose.

### Plugin permissions and loading

You can install a plugin from a `.urp` package or from an unpacked plugin folder. Before installing, URG only reads the package's description and list of files and runs nothing in it. If a declared script or module is missing, a file has the wrong type, or a path points outside the package, URG lists these problems first. A plugin can carry Lua scripts, WebAssembly modules and native libraries for several platforms, and URG loads only the parts that suit your device. The web version never loads native libraries.

Enabling a plugin lets it read the chart, draw, play sound, receive input, and keep its own data. Changing an editor project, opening files you choose, going online, and talking to devices each need a separate grant from you. Until you grant them, the plugin stays unloaded and other plugins keep running.

Plugins load after the plugins they depend on. A plugin stays unloaded when a plugin it needs is missing, the wrong version, or disabled, when it does not support this version of the plugin interface, when two plugins share the same ID, or when several plugins depend on each other in a loop. The Resources page says why.

When you check for plugin updates, URG only offers updates that work with your current version. Updates that may not work with your old data or other plugins are marked, with a list of the plugins they affect. If a new version needs a newer URG, you're asked to update URG first. Locking a plugin's version stops update offers. URG keeps each plugin's two most recent earlier versions, so you can go back if an update causes problems. Going back locks the version until you unlock it.

## Connect to servers and manage accounts

Each local profile has its own list of servers, and keeps its scores, favorites and settings separate. To add a server, enter its host name, with a port if needed, such as `urg.example.org` or `urg.example.org:8443`. You can connect to several servers at once and choose one as your default. Accounts on different servers are independent, so you don't need an official URG account to use a self-hosted or community server.

You can save several accounts on the same server and switch between them. Each account can sign in automatically. At startup, URG signs in with your current account if it signs in automatically. Otherwise it uses the first account on that server that does. If none does, a server that allows guests opens as a guest, and other servers stay signed out.

Scores upload only to the server the chart came from, with your current account there. You can add other servers to sync scores to, each with its own account. Your default server doesn't change where a chart came from, and a local chart with no server source stays on your device. If you aren't signed in to a server yet, URG asks you to sign in before uploading.

## Search the online library

In the online library you can search by title, artist, charter and tag, or enter a chart ID directly. You can also filter by original format, playfield, level, chart constant, BPM, length, the note types a chart has and how elaborate its presentation is (0 to 5), and sort by latest, popular, recommended, rating or random. A random order keeps its seed, so the order stays the same as you turn pages. The search goes into the page address, so you can bookmark or share it and get the same search when you open it; conditions added in newer versions are ignored by older ones.

Third-party servers may offer only some filters or orders. URG greys out the conditions a server doesn't support instead of quietly dropping them, so you don't see charts that don't match.

## Share charts and scores

A share link can point to a song, a chart, a way to play it, a practice section, a replay, a score, a playlist or a resource. Each link comes in two forms with the same path: an address starting with `https://` opens in a browser, and one starting with `urg://` opens the client. The server decides whether someone can view it when they open it, based on its visibility settings. The link itself carries no permissions.

When you publish a chart, choose one of four visibility levels. **Public** charts are listed in the public library and anyone can open them. **Link only** charts aren't listed, and anyone with the link can open them, even without signing in. **Chosen users** charts open only for you and the users you grant access to, and forwarding the link gives no one else access. **Private** charts open only for you. The official server reviews a chart only when you make it public, so you can invite friends to try it by link first. If a chart already passed review and you narrow its visibility for a while, making it public again doesn't need another review. Self-hosted servers set their own review rules.

## Publish a work for the first time

New projects start with no license selected. When you first publish a chart, skin, or template, you choose the terms for the content you created.

1. **Choose the terms for your work.** Select CC0, one of the six Creative Commons licenses, All Rights Reserved, or custom terms. Choose who can access the work separately.
2. **Check each asset.** You can set project defaults and specify terms for individual assets. Assets without their own terms use the project defaults; music, artwork, and videos usually come from others, so URG asks you to confirm them when they only have the defaults. Imported music and artwork keep their original terms. Review the credits, source links, changes, and permissions for modification, redistribution, and commercial use. You can note permission you obtained separately on the asset, and the warnings it answers go away.
3. **Review the credits.** URG generates a credits list when you package or export a work and flags potential conflicts. After publication, the sharing page shows the terms for your work and for each included asset.

For example, you can choose All Rights Reserved for your original chart even if you used an official CC0 animation template. If you also included CC BY 4.0 artwork, check the attribution, license link, and description of any changes.

### Review licensing warnings and submit a chart

URG flags assets with unknown terms and explains potential conflicts. Warnings do not block local editing, play, saving, export, private cloud sync, or backups. You can add proof of permission, replace assets in bulk, or exclude files from the package in one step while keeping external references. For example, you can upload just the chart and let players supply the music file at the specified relative path.

- **Link-only sharing.** Review and confirm any warnings. The official server requires no listing review for link-only charts.
- **Public listing on the official server.** Confirm that you have permission to publish the chart and distribute the bundled assets, then submit it for review. You normally do not need to upload proof for each asset. The chart appears in the public library after approval.
- **Self-hosted servers.** Follow the publishing and review rules of the server you choose.

You can report suspected infringement to the official server. If a dispute arises, reviewers will check permissions for the assets in question. You can provide supporting documents or appeal a decision such as a takedown. The chart stays listed while it is checked and comes down only if the reviewers decide to take it down. You can appeal each decision once. The decision stays in effect during the appeal, and the result of the appeal is final.

## Adjust accessibility settings

Turning on Reduce Visual Stimulation limits strong flashes, rapid color changes, camera and screen shake, particle effects, and interface animations all at once. You can then turn individual effects back on, such as particles. Switching the main toggle again clears those individual choices, so every effect is either on or limited.

Other assistance settings include:

- **Vision.** Text up to 2× larger, a high-contrast interface, note outlines, background brightness (60% by default), and different shapes for each note type.
- **Hearing.** An on-screen beat cue and visual cues for sounds such as misses and countdowns.
- **Vibration.** Adjust strength and length (5–100 ms), and choose whether to vibrate on hits, misses, beats, or interface actions. By default, only interface actions vibrate.
- **Operation.** One-handed mode gathers the most-used buttons on one side, within reach of one thumb. Choose a left- or right-handed layout (right-handed by default). With Hold Instead of Repeated Taps on, holding a button that steps a value, such as the offset or rate, starts repeating after 0.5 seconds and then steps every 0.1 seconds. You can change both times.

## Choose the interface language

URG first ships in Simplified Chinese and English. If you haven't picked a language, URG follows your system's preferred languages in order and uses the closest translation, or English if none matches. Traditional and Simplified Chinese count as different translations, so if your system uses Traditional Chinese before a Traditional translation exists, you can pick Simplified Chinese in Settings.

When a piece of text isn't translated yet, URG uses another form of the same language first (for example, Traditional and Simplified Chinese stand in for each other), then English, then Simplified Chinese. Rhythm game terms such as `Tap`, `Slide`, `Flick`, and `Perfect` stay in their original form in every language by default.

## Sync to the cloud

You can sync data to URG's official service, a self-hosted or other sync server, or straight to WebDAV or S3-compatible storage, without running a full URG server. WebDAV and S3 addresses must start with `https://`.

You choose each of ten kinds of data separately: settings, input configuration, scores, library, chart files, practice records, replays and recordings, custom presets, resources and editor projects. When you first turn on sync, chart files, replays and recordings, resources and editor projects stay on the device, and the rest syncs. You can change this at any time. Audio latency, calibration, screen parameters and hardware settings belong to each device, so syncing never overwrites them from another device. Syncing scores between your devices and uploading scores to chart servers are separate settings.

Sync can run automatically or only when you press sync, and you can limit it to Wi-Fi. With Wi-Fi only on, pressing sync yourself still uses mobile data. Changes you make offline sync once you're back online. If the same item changed on two devices, scores, replays and recordings are merged so no play is lost. For anything else, URG asks which version to keep and saves the other as an earlier version. If one device deleted an item and another changed it, URG keeps the changed version.

## Manage privacy and data

URG asks whether you want to share usage statistics. **Collection starts only if you agree.** Declining or dismissing the prompt leaves collection off, and URG won't show the prompt again. You can change your choice at any time under Privacy and Data. In offline mode, URG sends no statistics even if you agreed.

Statistics cover the operating system, app version, hardware category, common play modes, feature usage frequency, usage by chart format, performance, and compatibility. They exclude song titles, chart contents, file paths, input records, and account credentials.

- **Reports and logs.** Enabling statistics does not upload crash or benchmark reports. You can preview a report and remove details before sending it. URG automatically redacts sensitive information in local diagnostic logs. You can view, clear, or export them.
- **Personal data.** Review or revoke plugin permissions, export personal data, delete cloud data, or close your account. Cloud sync and score uploads have separate controls.
- **Network access.** Turn off optional network features or enable offline-only mode to stop URG from initiating network requests. With optional features off, downloads, sign-ins, and submissions you start yourself still work. In offline-only mode, URG asks before going online for something you start. On the web, [download the modules you need](#prepare-the-web-app-for-offline-use) first.

### View logs and manage retention

In developer settings, choose `Error`, `Warn`, `Info`, `Debug`, or `Trace`, or turn off logging. Release builds default to `Info` and development builds to `Debug`. In the log viewer, search by keyword or filter by module, time, and severity. You can copy entries, export filtered results, or export the full log.

By default, local logs cover up to 14 days and use at most 100 MB. Local crash reports are kept for 90 days. Benchmark reports stay on your device until you delete them. You can adjust local retention periods and storage limits.

The official URG server keeps uploaded diagnostic reports for 90 days by default. If you opt in to usage statistics, raw data is kept for 30 days by default. Aggregate statistics without personal identifiers are kept long term.

## Submit and track feedback

You can submit feedback without signing in or creating a GitHub account. If you're offline, save a draft.

1. **Choose a recipient.** Select URG or a self-hosted server that accepts feedback. Search for similar reports and check known issues for workarounds.
2. **Describe the issue.** Report a bug, suggest a feature, flag a compatibility problem, correct a translation, or send other feedback. For bugs, include the steps to reproduce, expected behavior, and actual result. You can edit or remove prefilled details such as app version and operating system.
3. **Choose attachments.** You can include logs, diagnostic reports, screenshots, videos, input replays, or chart files. Generate a diagnostic report in one step, review the system information and available crash stack trace, and remove details before deciding whether to upload it. You can also export it offline.
4. **Choose visibility.** Other users can read public feedback. Only you and the maintainers handling your report can see private feedback. New feedback starts private, and you can make it public. Logs, diagnostic reports, screenshots and recordings may contain personal information, so they stay private by default. Sharing one publicly requires a separate confirmation for that attachment, even for a public report. Input replays and chart files follow the report's visibility.

A title can be up to 120 characters and the text up to 20,000. Each report can carry up to 10 attachments, 200 MB in total.

Open your feedback history to check progress, subscribe to updates, reply to maintainers, add details, or reopen an issue. Maintainers can sync issues to GitHub Issues without making private content public. You can check the upload status of past crash reports separately.

## Customize shortcuts and gestures

In Settings, you can change shortcuts and gestures separately for each scene: interface navigation, chart preview, the chart editor, and gameplay. A keyboard, a gamepad, or an arcade controller can each operate the whole interface on its own. By default, the arrow keys or D-pad move the focus, `Enter` or A confirms, `Esc` or B goes back, and `M` or Start opens the menu. Editor shortcuts use Command on macOS and Ctrl elsewhere, so Undo is Command+Z or Ctrl+Z.

Before saving, URG checks for these problems:

- One key, button, or gesture does two things in the same scene.
- The keyboard or gamepad can't move the focus, confirm, go back, or open the menu, so you couldn't get around with that device alone.
- A gesture other than Pause is bound during gameplay, where it could get in the way of notes.
- A gameplay shortcut uses a key that's already bound for playing.

You can save shortcut setups as presets, then switch, import, export, or restore the defaults at any time.

When you move the focus with the arrow keys or a gamepad's directional pad, it goes to the nearest button in the same row or column first, and stops at the edge. With Tab, buttons take the focus from top to bottom, and left to right within each row. Buttons you can't use right now are skipped. Screen readers announce each button's type and name, including buttons that only show an icon.

## Check latency and audio sync

Open the calibration center in Settings and start a test manually. Tests leave your calibration offsets unchanged.

- **Feedback feels slow after a tap.** Check input event timing and judgment processing time. Compare the three judgment update modes.
- **Hit sounds seem late after switching headphones.** Check the audio buffer and estimated output latency. Run the test again manually after switching outputs.
- **Audio and visuals drift apart.** Run the sync test and compare the offset at the start and end of a long playback session to check for clock drift.

Each result shows the median, the mean, the jitter (how much repeated measurements vary) and the range. Clock drift shows how far audio and visuals move apart each minute, and how much they wander around that trend. It needs at least 10 seconds of continuous playback.

Save or export results to compare devices and settings. Look for values marked as estimates. Input latency, visual feedback latency and hit sound latency start from your actual action, so software alone can't measure them exactly. They're marked as estimates unless you measured them outside the app, such as with a microphone or a high-speed camera. To measure the time from a keypress to visible feedback, record the key and screen together using a high-speed camera.

### Calibrate the picture and touches

The calibration center also has two calibrations you start yourself. Their results are suggestions, saved only when you confirm them.

- **Picture offset.** With the sound off, tap along with a cue on screen. Set the input offset with tap-along calibration first; URG takes it away from how late your taps land to find the picture offset.
- **Touch position.** Tap each target that appears on screen. From where your touches land, URG works out how far and how much touches are shifted and stretched, and shows how far off they still are after the correction. You can also change how large the judgment areas are and how far outside the outermost ones a touch still counts. Each touch device keeps its own settings.

### Output devices and their settings

Each output device keeps its own sample rate, buffer size, maximum simultaneous sounds (64 by default), low-latency mode, exclusive mode, and audio and hit sound calibration. If the device you chose disconnects, URG switches to the system default device and uses that device's saved settings. When your device reconnects, URG switches back. If a device doesn't support the exclusive mode, low-latency mode, or sample rate you set for it, URG turns that setting off for now without changing what's saved. The first time you use a device, URG suggests calibrating it.

## Troubleshoot display and startup issues

**The app opens, but the graphics look wrong.** Check which features your device lacks and which fallbacks are active. Try enabling Compatibility Mode or switching to another available rendering backend. When your device cannot use the chosen rendering backend, refresh rate, audio backend, or background video, URG switches to one that works and lists it among the active fallbacks. URG does not lower your graphics quality on its own when the frame rate drops. Export a device compatibility report to keep a record of your setup.

**The app won't start.** Start in Safe Mode. URG temporarily disables third-party plugins, custom skins, and advanced graphics options while preserving your settings.

1. Confirm that the app opens in Safe Mode.
2. Re-enable one plugin, skin, or graphics option at a time. Repeat the steps that triggered the problem after each change.
3. If the problem returns, note the last item you enabled. Return to Safe Mode if needed, disable that item, check the logs, and test again.

When the last start did not finish, URG says at the next start which step it stopped at and offers Safe Mode. If a start fails after you re-enabled something in Safe Mode, URG names the item you enabled last.

## Frequently asked questions

**Can I try URG on an older device or an unverified browser?** Yes. First, check the device and browser compatibility list on the official website. If you encounter graphics issues, try Compatibility Mode. You can submit your test results or download an older release that works on your device. We will announce plans to end official support in advance.

**Why am I still seeing 60 FPS with the frame rate set to Unlimited?** Check your FPS in the performance monitor, then verify the limit for the current scene and your display's refresh rate. With VSync on, a 60 Hz display normally shows at most 60 frames per second. In the native app, you can try turning off VSync on supported devices, though you may see screen tearing. On the web, the browser controls when frames appear.

**Which VSync mode should I choose?** Choose On to show frames in order without tearing. If the app renders faster than your display refreshes, choose Fast to show the newest frame at each refresh. Try Adaptive if you can tolerate occasional tearing. Choose Off to present frames as soon as they are ready. Available modes depend on your device and graphics backend. If your device lacks the chosen mode, Fast and Adaptive fall back to On to avoid tearing, and Off tries Fast first to keep latency low.

**Which judgment update mode should I use?** For everyday play, keep the default Event-driven mode. URG processes inputs as they arrive and checks holds and missed notes on schedule. Choose Fixed rate to set the update frequency yourself, from 60 to 8000 times a second; it starts at 1000. The advanced Unlimited mode checks continuously, which can increase power use and heat even when you're idle. All three modes use the time of each input for judgment. You don't need to raise the frame rate.

**What should I do if the app closes unexpectedly?** Reopen URG and follow the prompt to recover any available unsaved work. URG saves the crash report on your device. You can export the report, diagnostic logs, and system information offline. You can also choose to send the report to the official URG server. Recovering your work or exporting files won't upload the report. Before you export or upload a report, URG hides user names in file paths, email addresses, passwords, and similar details. You can also remove any system detail, the crash stack, your description, or individual log entries. A report includes at most the 500 most recent log entries.

**Can I preview a chart without its music or background video?** Yes. URG skips missing assets. You can still scrub through the chart without audio.

**When does the background video play?** The video starts at the song time the chart sets and follows the music when you pause, seek, or change speed. Before it starts, URG shows the static background. If the video is shorter than the song and doesn't loop, it holds its last frame after it ends.

**What does `urc.unknown_field` mean when I validate a chart?** URG found a field it does not know. Usually the field name is misspelled, or the file was written by a newer version of URG, in which case `urc.newer_version` appears too. The path in the warning points at the field. Saving the file currently drops these fields, so fix the spelling first, or edit the file with a newer version of URG.

**macOS says it cannot verify the developer of `urg`. What now?** The prebuilt versions are not yet signed or notarized by Apple. Once you have checked that the archive comes from this project's GitHub Releases and matches `SHA256SUMS`, run `xattr -d com.apple.quarantine urg` on the unpacked program in Terminal, then run it.

**The converted chart differs from the original. How do I see what changed?** Convert again with `--report report.html` and open the report in a browser. It lists every approximation, loss and change in looks, with where each one is in the original chart. To check without writing charts, add `--dry-run` to a batch conversion. To check note by note, convert the result back to the original format or gameplay style and compare it with the original using `urg diff`; see the [conversion examples](#conversion-examples).

**Why did one slide become many drags?** Judgment-line charts have no stars. The conversion marks the star's head with a tap and places drags along the path at short intervals, so the finger follows it. The `convert.slide_to_drags` entry in the report points at the slide in the original chart and lists the notes made from it. Converting back to the ring joins those drags into one slide where it can.

**`cargo install` says my Rust is too old. What now?** `urg` needs Rust 1.88 or newer. If you installed Rust with rustup, run `rustup update` and try again.

**Windows says it cannot find the `urg` command. What now?** `cargo install` puts the program in `%USERPROFILE%\.cargo\bin`, which the Rust installer usually adds to `PATH`; open a new terminal. For a downloaded prebuilt version, add the folder holding `urg.exe` to `PATH`, or run it from that folder.

**How do I share a chart with someone who doesn't have the assets?** Include external assets when packaging the `.urc` file, which is the default. If you keep only relative paths, the recipient needs to put each file at the same path next to the package. When URG opens the chart, it looks inside the package first and then in the folder that holds the package or project, and never outside that folder. Each missing resource is reported: without the music the chart plays silently, without artwork or video nothing is shown, without sound effects or textures the skin's own are used, and other resources are skipped. The chart still opens.

**Do my scores stay after converting or repacking a chart?** Local scores are kept for the content of each level. If you move the folder, repack the chart, get the same chart from another server, or convert it without loss, it plays the same and shares its scores. If a conversion changes how the chart plays, for example by splitting a slide into Drags judged one by one, the new chart keeps its own scores, and its details page says which chart it was converted from so you can see that chart's scores. Online scores always stay separate for each server, and sharing local scores never changes where scores are uploaded.
