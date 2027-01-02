# 使用外部解析器复核导出谱面

[播放器核对包](player-checks.md)的 11 份成品已通过独立解析和判定线对照（D437、D438、D442、D443）。核对包用两首公开测试曲。另可[独立回读网页成品](#独立回读网页成品)，检查项目曲目《Unary》。这些脚本不下载参考程序，也不向核对页的“播放器实测”栏填入结果。

## 2026-12-19 的结果

使用 URG `d9c86d7` 重新生成，参考库按固定提交从源码构建，测试进程断网。核对包中 `checks.json` 的 SHA-256 为 `23130b5a34ffdd7923c980e3affcff052274a53df266166e76b56aed86fc73bb`，各项的 `fingerprint` 覆盖实际文件名和内容。

| 成品 | 参考实现 | 读到的事件数（含假音符） | 假音符 | 起点与终点最大绝对误差（毫秒） |
| --- | --- | ---: | ---: | ---: |
| `rpe.pez` | Phira RPE | 8 | 1 | 0.000002682 |
| `rpe-pec.pez` | Phira PEC | 8 | 1 | 0.000386238 |
| `rpe-pgr.pez` | Phira PGR | 7 | 0 | 0.000002682 |
| `rpe-pbc.pez` | Phira PBC | 8 | 1 | 0.499961078 |
| `simai-best.pez`、`simai-gameplay.pez` | Phira RPE | 各 125 | 各 1 | < 0.000000001 |
| `simai-presentation.pez` | Phira RPE | 137 | 13 | < 0.000000001 |
| `simai-again/`、`simai.adx` 内谱 | MajSimai | 各 38 | 0 | < 0.000000001 |
| `rpe-ring/`、`rpe-ring.adx` 内谱 | MajSimai | 各 7 | 0 | < 0.000000001 |

- [Phira 0.8.3 的整包加载入口](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/scene/game.rs#L212-L235)用 `ZipFileSystem` 和 `load_info` 读取信息，从包中按路径读取音乐、曲绘和内谱。核对程序检查三者的长度、选中的编码和判定线数。将谱面偏移和信息文件偏移相加，按判定线编号、种类、上下侧和真假音符分组，逐个对照写出前 URC 的时间和判定时的线内横坐标。PGR 按约定移除假音符。横坐标容差为 0.0001 个画布单位。
- 另外用 [`prpr-pbc` 0.1.0](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr-pbc/src/main.rs)将七份包内谱面逐个转成 PBC，再把结果各读写一次。时间表取自第一次直接加载，避免 PBC 的毫秒精度影响其他格式的测量。旧成品中四份 RPE 的 `alpha` 被写成浮点数，PEC 缺少流速和其他动画轨道，只有 PGR 与 PBC 能载入。D437 修复后七份均能载入并二次读回。
- [MajSimai 3.0.1](https://github.com/TeamMajdata/MajSimai/blob/a0a0c64a3e38ed855201acc7d8ca4b846db2f043/Runtime/SimaiParser.cs)分别以严格、宽松模式解析 `maidata.txt`，要求两次得到同一份非空结果。检查难度、等级、偏移、BPM、变速、键位、触摸区、Break、EX、同押、长按与每条 Slide 分支的出发和结束时间。一个星星头和两条分支算三个事件。出发时间以谱面零点为基准，加一次 `&first` 得到音频时间。ADX 只取包内谱面文本。
- 时间容差沿用[核对包的样例约定](player-checks.md#已经核对的内容)。脚本先比较成品指纹，按上表测量，失败时指出具体文件。这些误差仅适用于本次样谱和参考版本。

### 判定线逐帧对照

七份 PEZ 还通过了独立的动画检查（D441、D442）。每份从谱面零点开始，每 25 毫秒取一次样，直到最后一个音符或长按尾端，含首尾。RPE 组为 0 至 6500 毫秒，Simai 组为 0 至 12900 毫秒。取样终点由手写的提示音和长按表决定。

- URG 按实际内谱读取成品，跳过嵌入的原稿。位置、顺时针角度和不透明度来自 `LineScene`，取帧时补回谱面偏移。累计滚动距离来自 `Scroll`。
- Phira 在同一谱面秒数更新动画，读取各线的局部坐标、`fetch_rot`、透明度和高度。按 [Phira 的父线关系](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/core/line.rs#L211-L237)换算到 1350 × 900 画布，每一级只用一次父线的合成角度。角度以整圈为周期比较，滚动距离按高度相对零点的变化量换算。
- 共 10,877 个判定线样本，包括不可见的辅助线。单轴位置最大误差 0.000059397 个画布单位，角度最大误差 0.000001512°，不透明度相符，滚动距离最大误差 0.006012896 个画布单位。脚本逐项检查，容差分别为 0.0001、0.0001°、0.00001 和 0.01。缺帧、重复帧、丢线或非有限值都会导致复测失败。
- 这项检查比较两个运行时对同一份导出结果的计算。它可以发现跨 BPM 的运动差异，但无法发现双方都读到的导出损失。转换前后的对照另见[核对包的检查内容](player-checks.md#已经核对的内容)。

### Phira 离屏绘制

D443 在上面的 7 个 PEZ 上另做了一次图形测试。使用 [Phira 的 `Chart::update` 与 `Chart::render`](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/core/chart.rs#L140-L196) 实际绘制，在 Xvfb 上读回帧缓冲。Linux 使用 Mesa 26.0.8 的 llvmpipe 软件渲染，测试进程断网。使用程序生成的纯色矩形与静音音效，不使用参考游戏的皮肤或配音。每个包的 Ogg 都由播放器解码，输出使用仅对此进程生效的 ALSA 空设备。未模拟按键，双方均保持未判定状态。

- 分辨率 1350 × 900。按谱面时间从 120 毫秒起每 250 毫秒取帧，另在长按、子线运动和变速附近加密。4 份 RPE 来源的文件各取 31 帧，3 份 Simai 来源的文件各取 56 帧，共 292 帧。
- 每 5 × 5 像素取中心点。以 URG 的 `LineScene::frame` 输出和测试纹理尺寸计算预期区域，检查音符内部的颜色与外部多余的色块。跳过距边缘不超过 1 像素、音符重叠或非完全不透明的位置。
- 音符内部 357,530 个采样点相符，其中 Tap 26,799 个、Hold 247,146 个、Drag 82,433 个、Flick 1,152 个。外部 13,749,288 点未发现多余的测试色块。共排除 84,382 点。这里的“外部”允许出现判定线等其他颜色。
- 本次检查涵盖长按头尾、上下侧、父子线、星星旋转和 Touch 汇聚的画面。这两首样谱未触发烟花，另有[独立小谱](#单独核对烟花)。未验证完整 UI、原生皮肤、判定反馈或真实设备的声音延迟。单点采样也不能保证每个像素都相同。

尚未验证 AstroDX 的实际导入、MajdataPlay 的画面、Phira 或 MajdataPlay 的实际游玩、音画同步、Slide 路径形状以及设备性能。请继续按[实测清单](player-checks.md#核对项目)观察。更换解析器版本后分别记录结果。

## 在本地复测

上面的表格和数量是当时版本的结果。按 D743，重新生成的三个 Simai 来源 PEZ 从歌曲零秒开始计算谱面时间，首音在 0.5 秒。每份取 61 帧和每线 537 个动作采样。RPE 来源的四份仍按各自的原点取帧。见[本次复测](../development/m3-review.md#pez-首音与歌曲前奏)。

先[生成核对包](player-checks.md#生成核对包)。以下步骤在 Ubuntu 26.04 x86_64 的 URG 干净副本上验证过。参考库另行准备，使用可信的构建产物及其对应工具链。使用外部参考库的辅助程序独立于 Cargo 工作区，仅用于本地对照。请将输出目录放在临时位置，不随 URG 分发链接了参考库的程序或参考库本身。

| 环境变量 | 本次验证使用的值 |
| --- | --- |
| `PHIRA_DEBUG` | [Phira `36d2669`](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/Cargo.lock) 按其锁文件单独构建 `prpr-pbc` 后的 debug 目录，含 `prpr-pbc`、`deps/` 下唯一的一组 prpr、tokio、serde_json 的 rlib。使用同一套 nightly-2026-01-01 的 `rustc` 和系统链接依赖 |
| `MAJSIMAI_DLL` | [MajSimai `a0a0c64`](https://github.com/TeamMajdata/MajSimai/blob/a0a0c64a3e38ed855201acc7d8ca4b846db2f043/MajSimai.csproj) 的 `MajSimai.dll` 路径。本次以 .NET 10 的引用程序集和 C# 14 离线编译 `Runtime/` 源码 |
| `DOTNET_ROOT` | .NET 10 SDK 根目录。`dotnet` 也要在 `PATH` 中。脚本默认 SDK 10.0.405、运行时 10.0.16，分别由 `PROBE_SDK_VERSION` 和 `PROBE_RUNTIME_VERSION` 指定 |
| `PROBES` | 一个尚不存在的临时目录的绝对路径。脚本在其中写入两个核对程序、运行时配置和一份 MajSimai 库副本 |

```bash
cargo build --locked -p urg-tests --example line_samples
bash tests/player-checks/probes/build.sh "$PHIRA_DEBUG/deps" "$MAJSIMAI_DLL" "$PROBES"
python3 -B tests/player-checks/probe.py target/player-checks \
    --line-samples target/debug/examples/line_samples \
    --phira "$PROBES/inspect-pez" --prpr-pbc "$PHIRA_DEBUG/prpr-pbc" --majsimai "$PROBES/InspectSimai.dll"
```

如果设置了 `CARGO_TARGET_DIR`，请把 `--line-samples` 的路径改为其中的 `debug/examples/line_samples`。该参数随 `--phira` 使用，结果中的 `line_samples` 是判定线样本数，`peak_errors` 是各属性的最大绝对误差。省略它时无需编译 URG 采样示例。

也可以只传 `--phira` 或 `--majsimai`，检查对应子集。`--prpr-pbc` 随 `--phira` 使用。每个文件输出一行 JSON，`events` 为实读事件数，`peak_ms` 为最大时间误差（毫秒，保留九位小数），`fake` 为假音符数，`pbc_readback` 表示外部工具复读了它写出的 PBC。每个外部进程的超时为 30 秒。只对自己生成且可信的核对包运行。

### 独立回读网页成品

只核对 PEZ 时，可以不准备 .NET 和 MajSimai。按上表准备 `PHIRA_DEBUG`，用构建它的 Rust 工具链运行脚本。按[网页构建步骤](../development/README.md)另行生成 `dist/player`，准备好本机 CLI、Playwright 和浏览器。只传入自己信任的本地程序，`PROBES` 为尚不存在的目录。

```bash
bash tests/player-checks/probes/build.sh --phira-only "$PHIRA_DEBUG/deps" "$PROBES"
python3 -B apps/client/tests/browser_check.py dist/player --compare-cli target/debug/urg \
    --compare-phira "$PROBES/inspect-pez"
```

[网页转换对照](../../apps/client/tests/conversion_case.py)先按相同参数核对浏览器下载内容、单独解包的文件和 CLI 成品，再将四份原始下载交给 `inspect-pez`。它用 Phira 读取曲名、难度、谱师、曲师、音乐、曲绘和指定内谱。参考时间来自按同一策略写成的判定线 URC。检查包含假音符，Phigros JSON 按格式省去假音符。按 [D745](../decisions/701-800.md#d745)，从 URC 的 `star spin` 和 `touch` 组独立推算各音符在成品中的线号。原谱的 45 条线在 PEC 中变为 323 条，官方 JSON 中为 179 条。后者含假音符的辅助线仍占一个线号。直接生成的 RPE 和 PBC 均为 45 条。省略 `--compare-phira` 可只做 URG 对照。

PBC 从谱面原点算起，起点先按精确拍位取到最近毫秒，再按 [Phira 的读法](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/bin.rs#L51-L54)经单精度转为秒。长按尾端直接用单精度秒数。配对时先投影到读取精度，同毫秒的音符仍逐个核对横坐标。每个 PBC 起止时间必须等于投影值。另外用原始时间统计误差。

这首完整曲目的音符误差上限分别取 RPE 和 Phigros JSON 0.001 毫秒、PEC 0.01 毫秒、PBC 0.51 毫秒。后两项包含曲末单精度表示的误差，原有短谱的约束不变。结果与单独转写限制见[四种内谱的独立回读](../development/m3-review.md#四种内谱的独立回读)。

### 可选的图形复测

在上述构建环境外，还需 `xvfb-run`、`xauth`、Mesa 软件 OpenGL、ALSA 空设备和本机的 TrueType 字体。下面复用相同的环境变量，`PROBES` 要指向另一个尚不存在的输出路径。用临时目录生成皮肤、读回 RGB 采样并清理，图形过程只在虚拟屏幕运行。用 `--font` 指定实际存在的字体文件。

```bash
PROBE_RENDER=1 bash tests/player-checks/probes/build.sh "$PHIRA_DEBUG/deps" "$MAJSIMAI_DLL" "$PROBES"
python3 -B tests/player-checks/probe.py target/player-checks \
    --line-samples target/debug/examples/line_samples \
    --render-pez "$PROBES/render-pez" --font /usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf \
    --phira "$PROBES/inspect-pez" --prpr-pbc "$PHIRA_DEBUG/prpr-pbc" --majsimai "$PROBES/InspectSimai.dll"
```

新增的 `frames` 为取帧数，`pixels` 按类型列出已检查的样本数，`excluded` 为排除的样本数。`empty` 表示不应出现任何一种测试音符色块。偏差会显示成品名、谱面毫秒数、从画布左下角量起的坐标和音符类型。

### 整曲和曲末长按

按 [D726](../decisions/701-800.md#d726) 用项目曲《Unary》ADX Re:Master 生成 RPE、PEC、PBC、Phigros JSON 四份 PEZ 和一份从官方 JSON 直接转出的 PBC。前四份保留原谱。第五份用 `--as-written` 读取实际写出的内谱。使用上一节的 Linux 离屏环境，若只检查 Phira，可在新目录单独构建两个参考程序。

```bash
PROBE_RENDER=1 bash tests/player-checks/probes/build.sh --phira-only "$PHIRA_DEBUG/deps" "$PROBES"
cargo build --locked -p urg-cli
cargo build --locked -p urg-tests --example line_samples
python3 -B tests/player-checks/unary.py --urg target/debug/urg \
    --line-samples target/debug/examples/line_samples --render-pez "$PROBES/render-pez" \
    --font /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf
```

[脚本](../../tests/player-checks/unary.py)每份包现检查 200 帧。此前与 Phira 的整曲离屏对照每份为 196 帧。采样点间隔 5 个画布单位，排除色块边缘、重叠和半透明区域。每个文件输出一行 JSON，`pixels` 列出命中的采样点，`excluded` 为排除数。各次构建和绘制只用临时目录。固定版本 Phira 的音频解码结果为 163.388 秒，核对时允许半毫秒误差。原 16 秒短样仍按原来的时长和容差验证。

按 [D744](../decisions/701-800.md#d744)，增加 1,555、1,563、1,961 和 2,161 毫秒四帧。另按原谱 C 区 Touch 的中心位置和预期运动规律独立核对小块到中心的距离。加速度随时间线性增长，位移与经过时间的立方成正比。考虑拍位网格、八段近似和文件精度，允许 0.15 个画布单位误差。按 [D745](../decisions/701-800.md#d745)，五条路径都检查 0 和 1,555 毫秒时画布纵向 ±500 单位内没有可见的 Drag。出现后，直接生成的 RPE、PBC 和 PEC 在中心区域须恰有四块，官方 JSON 及经它转出的 PBC 须恰有上方一块。详见[开场动作复测](../development/m3-review.md#前奏里的-touch-和星星头)。

2027-01-02 另取 1,851、1,859、2,654 和 2,657 毫秒，复查第二个 Touch 的出现和命中。C 区中心为 (0, 37.5)，B7 为 (337.5, −30)，两者相差 102 BPM 下的半拍。在纵向 ±500 内逐个核对所有可见的 Drag，包括远离中心或半透明的多余块。命中后，未判定的画面可以暂留真音符，三块装饰必须消失。五条路径各重建并检查了 200 帧 URG 姿态，新增帧尚待 Phira 离屏复测。

按 [D743](../decisions/701-800.md#d743)，这五份成品的谱面原点都在歌曲零秒。原稿仍在 2.361 秒起拍。保留此前整曲采样的歌曲位置，增加前奏、首音前后和曲末另一处长按。另查七个时间边界。

- PEC 和两份 PBC 在 2,361 毫秒有一个 Drag，直接从圆环式转换的两份还带有假音符。两份 PBC 各在 152,949 和 160,008 毫秒有长按。前者同拍还有一个 Tap。
- 独立测试程序按手势读取实际起点。PEC 用 102 BPM 下的单精度拍位、PBC 用单精度毫秒转秒独立验算。要求整毫秒处与实际起点处的画面都正确。实际起点稍晚时，用 URG 早一纳秒的姿态核对 Phira 在整毫秒处的画面，避开浮点减去可见时长产生的尾差。其余情况直接与整毫秒姿态核对。
- 实际起点处再与 URG 的整毫秒姿态核对，结果计入 `pixels`。`onsets` 逐项给出毫秒位置、存储时刻偏差 `delta_ns` 和两端在整毫秒取样时的差异点数 `different_at_exact_ms`。

见[前奏修复复测](../development/m3-review.md#pez-首音与歌曲前奏)。[此前记录](../development/m3-review.md#整曲和曲末长按的离屏对照)中的 157,647 毫秒是旧谱面原点下的最后一个长按起点。

### 自动演示与结算

按 [D741](../decisions/701-800.md#d741) 使用上节相同的独立构建和隔离环境。更新 `render-pez` 和 `line_samples` 后执行下列命令。程序只接受本机的工具和字体路径，自行生成短样与《Unary》成品。不会打开玩家谱库。

```bash
python3 -B tests/player-checks/autoplay.py --urg target/debug/urg \
    --line-samples target/debug/examples/line_samples --render-pez "$PROBES/render-pez" \
    --font /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf
```

[核对脚本](../../tests/player-checks/autoplay.py)从歌曲零秒起，按 30、60 和 120 Hz 各走一遍。用 `--autoplay` 运行[本地测试程序](../../tests/player-checks/probes/render_pez.rs)，在隔离显示和空声音输出中调用 [Phira 0.8.3 的判定接口](https://github.com/TeamFlos/phira/blob/36d2669e2e3a2c17dba21bf7d1f868d00b1052ce/prpr/src/judge.rs#L873-L945)。另一端用 [URG 的自动演示](../../crates/gameplay/src/demo.rs)直接读取写出的谱面。两端各自检查每次更新的累计分数和连击，按判定线、种类和时间配对长按起点与结算。整首曲子使用相同的原歌曲时钟，两端各自处理格式偏移。没有读取实际音频、模拟手指操作或上传成绩。

每份 PEZ 输出一行 JSON。`kit/` 与 `unary/` 区分同名文件。`hits` 分开统计有效音符，`fake` 是跳过的假音符。`changes` 为 Phira 累计分数改变的次数，`peak_us` 为两端读到的音符时间最大差值（微秒）。本组样谱的容差为 PBC 50 微秒、PEC 12 微秒、其他内谱 1 微秒。帧落点另计。浮点边界使结算或长按起点相隔一次更新时，分别计入 `adjacent` 或 `adjacent_hold_heads`。按 D743 同时检查每份成品首音与原曲首音相差小于一微秒。`early_onsets` 计入前奏提前开始的零时刻音符，本组样谱要求为零。详见[首次对照](../development/m3-review.md#phira-独立自动判定)。

### 单独核对烟花

另有一个临时生成的 Simai 小谱（D444）。第 2 拍是带烟花的中心 Touch，第 3 拍从 120 BPM 切到 150 BPM。脚本借用自制音轨测试解码，不能用其提示音评价这份小谱的节奏。它不改变上述 11 份成品、时间和误差统计。

复用图形复测的环境和程序，另外构建 CLI。下列命令已在同一 Ubuntu 干净副本验证，若自定义了 Cargo 构建目录，请一并调整 `--urg` 与 `--line-samples`。

```bash
cargo build --locked -p urg-cli
python3 -B tests/player-checks/burst.py --urg target/debug/urg --phira "$PROBES/inspect-pez" \
    --line-samples target/debug/examples/line_samples --render-pez "$PROBES/render-pez" \
    --font /usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf
```

- 按 1/192 拍网格手算时间，烟花在 1000 毫秒出现，1062.5 毫秒达到峰值，约 1660.417 毫秒消失。六条线夹角 30°，淡出时按正弦缓动逆时针转 90°。25 个时刻包含 1499、1500、1501 毫秒。共 275 个判定线样本，角度最大偏差 0.000011285°。
- 从实绘帧的 3 × 3 网格读回颜色。在每条线两侧距中心 110、190、270 个画布单位处取样，也检查相邻线的中间位置。900 个线上采样的单通道最大误差为 1.24684（0 至 255），低于允许的 2。900 个间隙采样均为黑色。单独小谱验证了烟花的绘制，未模拟玩家操作。
