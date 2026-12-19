# 使用外部解析器复核导出谱面

[播放器核对包](player-checks.md)的 11 份成品已通过独立解析和判定线对照（D437、D438、D442）。下面的脚本只处理本仓库生成的两首公开测试曲。它既不下载参考程序，也不向核对页的“播放器实测”栏填入结果。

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

尚未验证 AstroDX 的实际导入、MajdataPlay 或 Phira 的画面和操作、音频解码同步、Slide 路径形状以及设备性能。请继续按[实测清单](player-checks.md#核对项目)观察。更换解析器版本后分别记录结果。

## 在本地复测

先[生成核对包](player-checks.md#生成核对包)。以下步骤在 Ubuntu 26.04 x86_64 的 URG 干净副本上验证过。参考库另行准备，使用可信的构建产物及其对应工具链。两份辅助程序独立于 Cargo 工作区，仅用于本地对照。请将输出目录放在临时位置，不随 URG 分发链接了参考库的程序或参考库本身。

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
