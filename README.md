# Universal Rhythm Game

## 中文

[English](#english) · [快速上手](#快速上手) · [用户手册](docs/user-guide.md#中文) · [开发指南](docs/development/README.md)

**让玩家用自己喜欢的玩法，打自己喜欢的谱。**

Universal Rhythm Game（URG）是本地优先的开源音游。圆环式和下落式同等重要。你可以用两种视图看同一张谱，也可以把它转换成另一种格式，核对每个音符的变化。

**现在可以看谱和转换。** `feat/player` 提供[桌面](docs/user-guide.md#m3-桌面播放器原型)和[网页](docs/user-guide.md#m3-网页播放器原型)试玩构建，支持本地曲库、自动演示和图形化转换。命令行工具 `urg` 和[网页转换示例](docs/user-guide.md#在浏览器中转换谱面)可以单独使用。手动游玩、练习和制谱工作台在[开发路线](VISION.md#开发路线)中。

<p align="center">
    <img src="docs/images/simai.svg" width="38%" alt="Simai 原谱，星星沿圆环内的两条黄色轨迹移动">
    <img src="docs/images/rpe.svg" width="57%" alt="转换后的 RPE 谱面，成串的黄色 Drag 音符落向判定线">
</p>

这是同一张[样谱](tests/samples/simai/features/maidata.txt#L11)的第 6.65 秒。左边是 Simai 原谱，右边是转换后的 RPE。滑星的起点变成 Tap，沿途的判定点变成一串 Drag。

### 快速上手

1. **获取播放器。** 登录 GitHub，在 [Try-out builds](https://github.com/urntt/universal-rhythm-game/actions/workflows/tryout.yml?query=branch%3Afeat%2Fplayer) 选 `feat/player` 最近一次成功的构建。按[试玩说明](docs/development/m3-tryout.md#拿到最新版本)下载 Windows、macOS、Linux 或网页版。测试包未签名，保留 14 天。
2. **打开《Unary》。** 在曲库中选择 AstroDX 的 Re:Master 14 或 Phira 的 IN Lv.14。普通打开停在开头。按空格播放或暂停，有进度时也可以点“续播”直接播放。
3. **切换视图。** 按 `V` 在圆环式与下落式之间切换。音乐和进度保持不变，切回原视图就能对照原谱。拖动波形可反复看同一段。试试《Unary》ADX Re:Master 14 的 1:08.25，在“预览选项”里切换 Slide 的下落方式。
4. **混搭皮肤。** 打开“预览选项 → 游玩皮肤”，安装本地资源包或选择解压后的文件夹。试着只替换下落式的多押 Flick，其他音符保持原样。打开“素材来源”可试听打击音，查看每条判定线使用的是谱面图还是皮肤图。参阅[桌面](docs/user-guide.md#桌面游玩皮肤)或[网页](docs/user-guide.md#网页游玩皮肤)操作。
5. **试试转换。** 打开“转换”，选择样例和目标格式，查看转换报告，再打开成品对照。两端都能校验、打包和解包，详见[转换操作](docs/user-guide.md#在应用中转换谱面)。

### 命令行转换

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

也可以从源码构建[桌面播放器](docs/development/README.md#m3-桌面播放器)或[网页播放器](docs/development/README.md#m3-网页播放器)。

- **桌面。** 启动 `urg-player`，按 `Ctrl+F` 搜索[曲库](docs/user-guide.md#桌面曲库)。在播放器里点爱心保留原件。在设置的[输出设备](docs/user-guide.md#播放控制与设置)中按设备调整采样率和缓冲帧数，点齿轮页的“试音”听两声。设置中按 `K` 打开[音画校准](docs/user-guide.md#桌面音画校准)，可查看性能监视器的播放同步估计。按 `L` 查看[日志](docs/user-guide.md#桌面日志和诊断)。
- **网页。** “音量和同步 → 音画校准”可导出同步自检摘要。“设置 → 离线使用”可安装应用和下载样例。“站点存储”显示估计用量。安装后从新入口核对下载状态。可单独移除可选模块和样例，保留个人曲库。
- **迁移与修复。** [桌面备份](docs/user-guide.md#桌面离线备份)和[网页备份](docs/user-guide.md#网页离线备份)共用 ZIP 格式。可以将曲库迁到另一台设备，也可用备份原件修复损坏的副本。皮肤预设和皮肤包可分开选择，两项默认关闭。若浏览器显示“临时曲库”，请在关闭标签页前导出本页记录。

要在本机制作含《Unary》和许可文件的独立测试包，见[桌面离线包](docs/development/README.md#桌面离线包)。

桌面端可用 FFmpeg 播放 MP4、MOV 和 WebM 背景视频。未安装时，Windows 和 macOS 会尝试系统解码，支持的编码因系统而异。网页端使用浏览器的媒体支持。视频不可用时仍可用曲绘看谱。

### 官方谱面

<img src="assets/songs/unary/cover.png" width="72" align="right" alt="Unary 白底曲绘">

[**《Unary》 · urntt**](assets/songs/unary/README.md#中文) 是一首 102 BPM 的原创曲。[Phira 谱包](assets/songs/unary/Unary.pez) 收录 IN Lv.14，[AstroDX 谱包](assets/songs/unary/Unary.adx) 提供从 Basic 到 Re:Master 的五个难度。两套谱面分别编写，都附带音乐和曲绘。

谱面数据采用 CC0 1.0，音乐和曲绘采用 CC BY-SA 4.0。详见[署名与授权](assets/songs/unary/README.md#署名与授权)。

### 格式与兼容性

| 类型 | 可读写的格式 |
| --- | --- |
| 圆环式 | Simai（`maidata.txt`，含 MajSimai 的 Slide Code 扩展）、MA2、AstroDX 谱面包（`.adx`） |
| 下落式 | RPE、PEC、Phigros 官方谱面、Phira 二进制谱面（`.pbc`）和谱面包（`.pez`） |
| 跨玩法 | [URC](docs/specifications/urc/README.md) 可以把原谱和转换结果保存在同一份文件里 |

MajSimai 的 Slide Code 可读写并在圆环式中预览。下落式预览默认沿轨道跟随整条 Slide，导出判定线谱面时用 Drag 近似路径。反过来，在圆环中预览下落谱时，也可以让 Flick 和 Drag 保留在原判定线或显示在圆环键位上。[路径对照](docs/decisions/801-900.md#d822)已核对几何形状，滑星速度和判定区仍待实机验证。

不同玩法的音符和演出并不总能一一对应。转换报告会标出近似处理和丢失的内容。如果只接受精确转换，加上 `--strategy strict`。详见[兼容性清单](docs/compatibility/README.md)和[转换规则](docs/compatibility/conversion.md)。

### 文档与贡献

- [命令行示例](docs/user-guide.md#转换示例)演示如何比较导出前和重新导入后的谱面。处理整个曲库前可以先[预演批量转换](docs/user-guide.md#批量转换前预演)。
- [网页构建指南](docs/development/README.md#网页转换示例)介绍如何生成单个离线 HTML 文件。自己的应用也可以接入 [WebAssembly 与 TypeScript 开发包](crates/wasm/release/README.md#中文)。
- [项目愿景](VISION.md)记录播放器、制谱工作台和开发路线。欢迎按[贡献指南](CONTRIBUTING.md)提交问题、测试结果和改进。

命令行工具和通用库采用 `MIT OR Apache-2.0`。其他组件、文档和素材见[许可证](LICENSE.md)。

## English

[中文](#中文) · [Quick start](#quick-start) · [User guide](docs/user-guide.md#english) · [Development guide](docs/development/README.md) (Chinese)

**Play the charts you love in the style you prefer.**

Universal Rhythm Game (URG) is an open-source, local-first rhythm game project. Ring and Falling are equal ways to explore the same chart. You can also convert charts between formats and check how each note changes.

**Preview and convert today.** Try the [desktop](docs/user-guide.md#m3-desktop-player-prototype) and [web](docs/user-guide.md#m3-browser-player-prototype) builds on `feat/player` for a local library, auto play and a visual converter. The `urg` CLI and [web converter example](docs/user-guide.md#convert-charts-in-the-browser) work independently. Manual play, practice and chart creation are on the [roadmap](VISION.md#开发路线).

<p align="center">
    <img src="docs/images/simai.svg" width="38%" alt="Original Simai chart with stars tracing two yellow paths inside the ring">
    <img src="docs/images/rpe.svg" width="57%" alt="Converted RPE chart with yellow Drag notes falling toward the judgment line">
</p>

The same [sample chart](tests/samples/simai/features/maidata.txt#L11) at 6.65 seconds. The original Simai chart is on the left and the RPE conversion is on the right. The slide head becomes a Tap, and the checkpoints along its paths become a sequence of Drags.

### Quick start

1. **Get the player.** Sign in to GitHub and open the latest successful `feat/player` run under [Try-out builds](https://github.com/urntt/universal-rhythm-game/actions/workflows/tryout.yml?query=branch%3Afeat%2Fplayer). Follow the [download instructions](docs/development/m3-tryout.md#拿到最新版本) for Windows, macOS, Linux or the web. These unsigned test builds expire after 14 days.
2. **Open Unary.** In the library, choose Re:Master 14 in the AstroDX package or IN Lv.14 in the Phira package. The chart opens paused at the beginning. Press Space to play or pause, or choose Resume to play from a saved position.
3. **Switch views.** Press `V` to switch between Ring and Falling without interrupting the music or changing position. Switch back to compare the original. Drag the waveform to revisit a passage. Try 1:08.25 in Unary ADX Re:Master 14 and change Slide → Falling in View options.
4. **Mix skins.** Open View options → Play skins and install a local pack or select an unpacked folder. Try replacing only the multi-note Flick graphics in Falling. Open Asset sources to audition hit sounds and check which judgment lines use chart or skin images. See the [desktop](docs/user-guide.md#desktop-play-skins) or [browser](docs/user-guide.md#browser-play-skins) instructions.
5. **Try a conversion.** Open Convert, choose a sample and a target format, read the conversion report and open the result to compare. Both players can also validate, pack and unpack charts. See [in-app conversion](docs/user-guide.md#convert-a-chart-in-the-app).

### Command-line conversion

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

You can also build the [desktop player](docs/development/README.md#m3-桌面播放器) or [web player](docs/development/README.md#m3-网页播放器) from source.

- **Desktop.** Start `urg-player`, search the [library](docs/user-guide.md#desktop-library) with `Ctrl+F` and use the heart in the player to keep the originals. In Settings, adjust sample rate and buffer frames per [output device](docs/user-guide.md#playback-controls-and-settings). Select Test sound on the device page to hear two clicks. In Settings, press `K` for [AV calibration](docs/user-guide.md#desktop-av-calibration) and sync estimates from the performance monitor. Press `L` for [logs](docs/user-guide.md#desktop-logs-and-diagnostics).
- **Web.** Export a sync summary from Mixer & sync → Timing calibration. In Settings, use Offline use to install the app and download samples, or Site storage to see estimated usage. Check downloads after opening the installed app. You can remove modules and samples separately and keep your library.
- **Move or repair a library.** [Desktop backups](docs/user-guide.md#desktop-offline-backups) and [browser backups](docs/user-guide.md#browser-offline-backups) share a ZIP format. Transfer a library to another device or repair damaged copies from the original files in a backup. Skin presets and skin packs are separate opt-in choices. If you see Temporary library, export your edits before closing the tab.

To make a local test build with Unary and the license files, see [offline desktop archives](docs/development/README.md#桌面离线包).

Desktop builds can use FFmpeg for MP4, MOV and WebM backgrounds. Without FFmpeg, Windows and macOS try their system decoders. Codec support varies. The web player uses the browser’s media support. Previews can still show the cover art if video is unavailable.

### Official charts

<img src="assets/songs/unary/cover.png" width="72" align="right" alt="Unary cover on a white background">

[**Unary by urntt**](assets/songs/unary/README.md#english) is an original song at 102 BPM. Try IN Lv.14 in the [Phira package](assets/songs/unary/Unary.pez) or choose from five difficulties, Basic through Re:Master, in the [AstroDX package](assets/songs/unary/Unary.adx). The charts were written separately. Both packages include the music and cover art.

The chart data uses CC0 1.0. The music and cover art use CC BY-SA 4.0. See [credits and licensing](assets/songs/unary/README.md#credits-and-licensing).

### Formats and compatibility

| Chart type | Formats you can read and write |
| --- | --- |
| Ring | Simai (`maidata.txt`, including MajSimai Slide Code), MA2 and AstroDX packages (`.adx`) |
| Falling | RPE, PEC, official Phigros charts, Phira binary charts (`.pbc`) and Phira packages (`.pez`) |
| Multiple playfields | [URC](docs/specifications/urc/README.md) can store the original chart and its conversion in one file |

URG reads and writes MajSimai Slide Code and previews its paths in Ring. Falling preview follows each complete path by default. Export to a judgment-line format approximates it with Drags. In a ring preview of a falling chart, you can keep Flicks and Drags on their original lines or place them on ring keys. The [path comparison](docs/decisions/801-900.md#d822) checked geometry. Star speed and judgment areas still need testing on a device.

Some notes and effects have no exact equivalent in another play style. The conversion report lists approximations and losses. Add `--strategy strict` to require an exact conversion. See the [compatibility matrix](docs/compatibility/README.md) and [conversion rules](docs/compatibility/conversion.md) (Chinese).

### Documentation and contributions

- The [CLI examples](docs/user-guide.md#conversion-examples) show how to check for changes after a round trip. [Preview a batch conversion](docs/user-guide.md#preview-a-batch-conversion) before processing your library.
- The [web build guide](docs/development/README.md#网页转换示例) (Chinese) shows how to build a standalone offline HTML file. You can also use the [WebAssembly and TypeScript package](crates/wasm/release/README.md#english) in your own app.
- The [project vision](VISION.md) covers the player, chart editor and roadmap. See the [contributing guide](CONTRIBUTING.md) to report issues, share test results or suggest changes. Both documents are in Chinese.

The CLI and general-purpose libraries use `MIT OR Apache-2.0`. See [licensing by component](LICENSE.md) for other components, documentation and assets.
