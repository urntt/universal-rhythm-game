# Universal Rhythm Game

## 中文

[English](#english) · [快速上手](#快速上手) · [用户手册](docs/user-guide.md#中文) · [开发指南](docs/development/README.md)

**让玩家用自己喜欢的玩法，打自己喜欢的谱。**

Universal Rhythm Game（URG）是一个开源音游项目。我们的目标是让你打开本地谱面，就能在圆环式和下落式玩法之间切换。

目前可以从源码构建命令行工具 `urg`、[M3 桌面播放器](docs/user-guide.md#m3-桌面播放器原型)、[网页播放器](docs/user-guide.md#m3-网页播放器原型)和[网页转换示例](docs/user-guide.md#在浏览器中转换谱面)。播放器可自动演示谱面，尚未发布可游玩的客户端。

<p align="center">
    <img src="docs/images/simai.svg" width="38%" alt="Simai 原谱，星星沿圆环内的两条黄色轨迹移动">
    <img src="docs/images/rpe.svg" width="57%" alt="转换后的 RPE 谱面，成串的黄色 Drag 音符落向判定线">
</p>

这是同一张[样谱](tests/samples/simai/features/maidata.txt#L11)的第 6.65 秒。左边是 Simai 原谱，右边是转换后的 RPE。滑星的起点变成 Tap，沿途的判定点变成一串 Drag。

### 快速上手

安装 [Rust](https://rustup.rs/) 1.88 或更高版本和 Git，然后从源码构建并安装 `urg`。

```bash
git clone https://github.com/urntt/universal-rhythm-game.git
cd universal-rhythm-game
cargo install --locked --path apps/cli
```

在仓库根目录转换自带的样谱，生成上面两张图。

```bash
urg convert tests/samples/simai/features --to rpe -o demo.json --report report.html
urg frame tests/samples/simai/features --at 6.65 -o simai.svg
urg frame demo.json --at 6.65 -o rpe.svg
```

用浏览器打开 `simai.svg` 和 `rpe.svg` 对照画面。在 `report.html` 里搜索 `inote_4 11:5`，可以看到原谱第 11 行的一颗双轨滑星如何变成 30 个音符。转换后的谱面保存在 `demo.json`。

样谱没有配乐，出现 `simai.missing_music` 提示是正常的。换成自己的谱面时，请为结果另选文件名。

### 预览播放器

桌面端按[构建说明](docs/development/README.md#m3-桌面播放器)生成 `urg-player`，启动后在《Unary》的卡片上选择难度。按 `Ctrl+F` 搜索[桌面曲库](docs/user-guide.md#桌面曲库)，在播放器里点爱心保留原件。在设置的[输出设备](docs/user-guide.md#播放控制与设置)里调整各设备的采样率和缓冲帧数，点齿轮页的“试音”可先听两声。在设置中按 `K` 打开[音画校准](docs/user-guide.md#桌面音画校准)，可查看开启性能监视器后的播放同步估计。按 `L` 查看[日志](docs/user-guide.md#桌面日志和诊断)。打开[离线备份](docs/user-guide.md#桌面离线备份)，可将曲库迁到另一台设备，也可用备份原件修复损坏的本机副本。也可以按[网页构建说明](docs/development/README.md#m3-网页播放器)在浏览器中打开。在“音量和同步 → 音画校准”中也可导出同步自检摘要。在“设置 → 离线使用”查看安装方式、下载应用和样例，或在“站点存储”查看浏览器估计的用量。安装后从新入口打开，再核对下载状态。可分别移除可选模块和样例，保留个人曲库。网页端的[离线备份](docs/user-guide.md#网页离线备份)和桌面端共用 ZIP 格式。若浏览器显示“临时曲库”，请在关闭标签页前导出本页记录。空格播放，`V` 切换圆环式和下落式。两端均可在“转换”里校验、转换、打包、解包并打开成品。

要在本机制作含《Unary》和许可文件的独立测试包，见[桌面离线包](docs/development/README.md#桌面离线包)。

桌面端可选配 FFmpeg 预览 MP4、MOV 和 WebM 背景视频。未安装时仍可用曲绘看谱。网页端使用浏览器的媒体支持。

### 官方谱面

<img src="assets/songs/unary/cover.png" width="72" align="right" alt="Unary 白底曲绘">

[**《Unary》 · urntt**](assets/songs/unary/README.md#中文) 是一首 102 BPM 的原创曲。[Phira 谱包](assets/songs/unary/Unary.pez) 收录 IN Lv.14，[AstroDX 谱包](assets/songs/unary/Unary.adx) 提供从 Basic 到 Re:Master 的五个难度。两套谱面分别编写，都附带音乐和曲绘。

谱面数据采用 CC0 1.0，音乐和曲绘采用 CC BY-SA 4.0。详见[署名与授权](assets/songs/unary/README.md#署名与授权)。

### 格式与兼容性

| 类型 | 可读写的格式 |
| --- | --- |
| 圆环式 | Simai（`maidata.txt`）、MA2、AstroDX 谱面包（`.adx`） |
| 判定线式 | RPE、PEC、Phigros 官方谱面、Phira 二进制谱面（`.pbc`）和谱面包（`.pez`） |
| 跨玩法 | [URC](docs/specifications/urc/README.md) 可以把原谱和转换结果保存在同一份文件里 |

不同玩法的音符和演出并不总能一一对应。转换报告会标出近似处理和丢失的内容。如果只接受精确转换，加上 `--strategy strict`。详见[兼容性清单](docs/compatibility/README.md)和[转换规则](docs/compatibility/conversion.md)。

### 文档与贡献

- [命令行示例](docs/user-guide.md#转换示例)演示如何比较导出前和重新导入后的谱面。处理整个曲库前可以先[预演批量转换](docs/user-guide.md#批量转换前预演)。
- [网页构建指南](docs/development/README.md#网页转换示例)介绍如何生成单个离线 HTML 文件。自己的应用也可以接入 [WebAssembly 与 TypeScript 开发包](crates/wasm/release/README.md#中文)。
- [项目愿景](VISION.md)记录播放器、制谱工作台和开发路线。欢迎按[贡献指南](CONTRIBUTING.md)提交问题、测试结果和改进。

命令行工具和通用库采用 `MIT OR Apache-2.0`。其他组件、文档和素材见[许可证](LICENSE.md)。

## English

[中文](#中文) · [Quick start](#quick-start) · [User guide](docs/user-guide.md#english) · [Development guide](docs/development/README.md) (Chinese)

**Play the charts you love in the style you prefer.**

Universal Rhythm Game (URG) is an open-source rhythm game project. Our goal is to let you open a local chart and switch between Ring and Falling modes.

Build the `urg` CLI, [M3 desktop player](docs/user-guide.md#m3-desktop-player-prototype), [browser player](docs/user-guide.md#m3-browser-player-prototype) and [web converter example](docs/user-guide.md#convert-charts-in-the-browser) from source. The players support automatic previews. A playable game has yet to be released.

<p align="center">
    <img src="docs/images/simai.svg" width="38%" alt="Original Simai chart with stars tracing two yellow paths inside the ring">
    <img src="docs/images/rpe.svg" width="57%" alt="Converted RPE chart with yellow Drag notes falling toward the judgment line">
</p>

The same [sample chart](tests/samples/simai/features/maidata.txt#L11) at 6.65 seconds. The original Simai chart is on the left and the RPE conversion is on the right. The slide head becomes a Tap, and the checkpoints along its paths become a sequence of Drags.

### Quick start

Install [Rust](https://rustup.rs/) 1.88 or later and Git, then build and install `urg` from source.

```bash
git clone https://github.com/urntt/universal-rhythm-game.git
cd universal-rhythm-game
cargo install --locked --path apps/cli
```

From the repository root, convert the bundled sample and render the two frames above.

```bash
urg convert tests/samples/simai/features --to rpe -o demo.json --report report.html
urg frame tests/samples/simai/features --at 6.65 -o simai.svg
urg frame demo.json --at 6.65 -o rpe.svg
```

Open `simai.svg` and `rpe.svg` in a browser to compare the frames. Search `report.html` for `inote_4 11:5` to see how a two-track slide on line 11 became 30 notes. The converted chart is in `demo.json`.

The sample has no audio, so expect a `simai.missing_music` warning. Choose fresh output names when trying your own charts.

### Preview the player

Follow the [desktop build instructions](docs/development/README.md#m3-桌面播放器), launch `urg-player` and choose a difficulty on a Unary card. Search the [desktop library](docs/user-guide.md#desktop-library) with `Ctrl+F` and use the heart in the player to keep the original files. In Settings, use [Output device](docs/user-guide.md#playback-controls-and-settings) to adjust sample rate and buffer frames per device. Choose Test sound on the device page to hear two clicks. In Settings, press `K` for [AV calibration](docs/user-guide.md#desktop-av-calibration) and playback sync estimates from the performance monitor. Press `L` for [logs](docs/user-guide.md#desktop-logs-and-diagnostics). Open [Backups](docs/user-guide.md#desktop-offline-backups) in Settings to move your library to another device or repair damaged files from a backup. You can also [start the browser player](docs/development/README.md#m3-网页播放器). Open Mixer & sync → Timing calibration to export the same playback sync summary. Open Settings → Offline use for installation options and app and sample downloads. Choose Site storage to check the browser’s usage estimate. After installation, open URG from its new icon and check your downloads. You can remove optional modules and samples separately while keeping your library. [Browser backups](docs/user-guide.md#browser-offline-backups) use the same ZIP format. If you see Temporary library, export your edits before closing the tab. Press Space to play and `V` to switch between ring and falling views. In either player, use Convert to validate, convert, pack, unpack and reopen a chart.

To make a local test build with Unary and the license files, see [offline desktop archives](docs/development/README.md#桌面离线包).

The desktop player can use an optional FFmpeg installation for MP4, MOV and WebM backgrounds. Without it, previews keep the cover art. The web player uses the browser’s media support.

### Official charts

<img src="assets/songs/unary/cover.png" width="72" align="right" alt="Unary cover on a white background">

[**Unary by urntt**](assets/songs/unary/README.md#english) is an original song at 102 BPM. Try IN Lv.14 in the [Phira package](assets/songs/unary/Unary.pez) or choose from five difficulties, Basic through Re:Master, in the [AstroDX package](assets/songs/unary/Unary.adx). The charts were written separately. Both packages include the music and cover art.

The chart data uses CC0 1.0. The music and cover art use CC BY-SA 4.0. See [credits and licensing](assets/songs/unary/README.md#credits-and-licensing).

### Formats and compatibility

| Chart type | Formats you can read and write |
| --- | --- |
| Ring | Simai (`maidata.txt`), MA2 and AstroDX packages (`.adx`) |
| Judgment lines | RPE, PEC, official Phigros charts, Phira binary charts (`.pbc`) and Phira packages (`.pez`) |
| Multiple playfields | [URC](docs/specifications/urc/README.md) can store the original chart and its conversion in one file |

Some notes and effects have no exact equivalent in another play style. The conversion report lists approximations and losses. Add `--strategy strict` to require an exact conversion. See the [compatibility matrix](docs/compatibility/README.md) and [conversion rules](docs/compatibility/conversion.md) (Chinese).

### Documentation and contributions

- The [CLI examples](docs/user-guide.md#conversion-examples) show how to check for changes after a round trip. [Preview a batch conversion](docs/user-guide.md#preview-a-batch-conversion) before processing your library.
- The [web build guide](docs/development/README.md#网页转换示例) (Chinese) shows how to build a standalone offline HTML file. You can also use the [WebAssembly and TypeScript package](crates/wasm/release/README.md#english) in your own app.
- The [project vision](VISION.md) covers the player, chart editor and roadmap. See the [contributing guide](CONTRIBUTING.md) to report issues, share test results or suggest changes. Both documents are in Chinese.

The CLI and general-purpose libraries use `MIT OR Apache-2.0`. See [licensing by component](LICENSE.md) for other components, documentation and assets.
