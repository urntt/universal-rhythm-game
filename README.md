# Universal Rhythm Game

## 中文

中文 | [English](#english)

**让玩家用自己喜欢的玩法，打自己喜欢的谱。**

Universal Rhythm Game（URG）是一个开发中的跨平台谱面播放器与创作工具。目标是让玩家直接打开本地谱面，在圆环式（Ring）和下落式（Falling）之间切换，无需先转换文件。两种玩法都能保留原谱的特色音符，也可以按目标玩法重新映射。

## 当前进度

首个内部版本（M1）的功能已经完成，正在推进 M2，尚未发布可下载的版本。Cargo 工作区已经建立，命令行工具 `urg` 可以读取、校验、分析、打包和批量转换 URC、Simai、MA2、RPE、PEC、Phigros 官方谱面和 Phira 二进制谱面（PBC），以及 Phira 和 AstroDX 谱面包，安装方法见[用户手册](docs/user-guide.md#用命令行处理谱面)。构建和测试命令见[开发指南](docs/development/README.md)。如果构建或运行时收到[安全软件告警](docs/development/security-alerts.md)，请暂停使用相关文件并保留记录。

也可以从源码运行[网页转换示例](docs/user-guide.md#在浏览器中转换谱面)，或构建[单个离线 HTML 文件](docs/development/README.md#单文件离线版)。用内置样谱或自己的文件在本机转换、对照两种玩法、核对成品时序、试听音乐并下载谱面与差异报告。开发者可以[构建本地 npm 包](docs/development/README.md#本地-npm-包)，在浏览器和 Node.js 中使用同一个 Wasm 库及 TypeScript 声明。尚未发布到 npm。

按[开发路线](VISION.md#开发路线)，我们将先规划 URC 的完整架构。[首个内部版本（M1）](VISION.md#m1-功能范围)优先实现 Simai 和 RPE 所需的部分，用独立 Rust 库和命令行工具（CLI）离线验证原格式往返与双向转换，再用现有播放器核对导出结果。仓库提供一套[离线核对包生成工具](docs/compatibility/player-checks.md)，可生成带校准音轨的样谱和原谱、读回结果的定格对照图。11 份成品已用 [Phira 和 MajSimai](docs/compatibility/player-probes.md)独立读取并核对音符时间，实际游玩仍待验证。

[工具链公开预览版（M2）](VISION.md#m2-工具链公开预览)将同时提供 Rust 库、供网页调用的 WebAssembly 谱面处理库，以及 Windows、Linux 和 macOS 的预编译 CLI。M2 要求完整支持 Simai 和 RPE 的常规功能，并公开复杂特性的已知限制。谱师可以在[批量转换前预演](docs/user-guide.md#批量转换前预演)，先检查哪些内容会发生变化。

M2 发布后即可启动播放器开发。工具链稳定版需满足[全部九项兼容目标](VISION.md#最低兼容目标)中适用于工具链的要求，与播放器独立发布。

[首个公开的播放器版本（M3）](VISION.md#m3-首个公开播放器版本)面向 Windows、Linux、macOS 和网页端。预览范围覆盖上述九项兼容目标和 URC，部分复杂特性可能存在已知限制。玩家可以播放、暂停、拖动进度条、变速、循环选段和切换视图。开启[自动演示](docs/user-guide.md#用自动演示观察手法)可查看击打和模拟触摸轨迹。[图形化转换工具](docs/user-guide.md#在应用中转换谱面)支持转换、校验、打包和解包。

[制谱工作台](VISION.md#制谱工作台的开发顺序)与工具链、播放器并行开发。M1 设计编辑能力，M2 开始开发 Rust 编辑核心，M3 开始开发图形化工作台原型。工作台的公开发布时间另行确定。

首轮播放器测试覆盖手机浏览器和 WebGL 2。[M4 至 M8](VISION.md#客户端里程碑) 将逐步加入两种原生玩法、跨玩法游玩、练习和成绩管理，并完善性能与兼容性。M4 开始在移动端真机上验证多点触摸和判定延迟，M7 完成 Android、iOS 和 iPadOS 原生应用适配。

[客户端 1.0](VISION.md#客户端正式版目标) 的目标是让玩家在桌面端、网页端和移动端原生应用中预览本地谱面，用圆环式或下落式游玩同一张谱，练习难段并查看成绩。部分[长期功能](VISION.md#长期开发方向)可在 1.0 前提供实验版本。另有六项[扩展平台与设备适配](VISION.md#扩展平台与设备适配)列为低优先级的长期目标。

网页端计划支持安装为渐进式 Web 应用（PWA）。默认按需下载，也可以提前下载指定模块或一次性下载完整应用，方便[离线使用](docs/user-guide.md#准备离线使用网页端)。

## 分发计划

[官方网站](VISION.md#官方网站)计划独立开源，支持自托管。网站将提供下载中心、网页版客户端、文档与格式规范、在线曲库、资源市场、更新日志和开发路线。用户还可以查看设备兼容性与服务状态，提交反馈。

以下是[计划中的分发渠道](VISION.md#官方分发渠道)。目前尚无可下载的版本，应用商店和系统包管理器将逐步验证和接入。

- **桌面与网页。** 桌面客户端通过 GitHub Releases 和官网下载。网页端可直接在官网运行，也可用静态文件包自行部署。
- **移动端。** Android 计划提供 APK、Google Play 和 F-Droid 版本。iOS 与 iPadOS 计划通过 App Store 发布，通过 TestFlight 测试。
- **开发工具。** CLI 通过 GitHub Releases、Cargo 和系统包管理器分发。Rust 库、JavaScript / TypeScript SDK 和 Python SDK 分别发布到 crates.io、npm 和 PyPI。
- **服务端。** 计划通过 GitHub Releases 提供可执行文件，同时提供 Docker 镜像。

## 更新与长期支持

各组件按需独立发布。日常使用可选 Stable，想提前试用新功能可选 Preview，开发测试可选 Nightly。部分[实验性功能](docs/user-guide.md#选择更新渠道和试用新功能)也可在 Stable 中手动开启。

客户端、服务端和 SDK 分别按需选择[长期支持版本（LTS）](VISION.md#长期支持版本)，每个版本单独确定维护期限。

## 隐私与联网

URG 会询问是否开启使用情况统计，只有你明确同意后才开始收集。报告上传和云同步分别控制。启用纯离线模式后，URG 不主动联网。详见[管理隐私与数据](docs/user-guide.md#管理隐私与数据)。

## 设备与浏览器兼容性

URG 将尽可能长期兼容旧设备。项目计划公开设备与浏览器兼容性列表，按[正式支持、尽力支持和未验证](VISION.md#最低运行要求与兼容性维护)三个等级维护。具体最低配置和版本范围将在原型实测后确定。

## 分组件授权

客户端选用 `GPL-3.0-or-later`，服务端选用 `AGPL-3.0-or-later`。CLI、通用基础库、谱面解析与转换库、SDK 和官方插件代码选用 `MIT OR Apache-2.0`，使用者可任选其一。

自有格式规范、Schema、示例数据、官方创作模板和通用素材采用 [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/deed.zh-hans)。文档正文、官方皮肤与主题、原创插画、音乐和视频采用 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/deed.zh-hans)。文档示例代码、官方 Shader 和脚本采用 `MIT OR Apache-2.0`。第三方资源保留原授权，详见[分组件授权方案](VISION.md#分组件授权)。

创作者在[首次发布作品](docs/user-guide.md#首次发布作品)时自行选择授权方式。

## 品牌使用

Fork 和第三方发行版只需清楚注明“非官方”，即可沿用 URG 名称、原版 Logo 和应用图标。允许修改 Logo、制作衍生图标和创作吉祥物同人作品。

**商业周边注明“非官方”即可自由制作和销售。品牌联名需要单独授权。** 不得冒充官方或暗示未经授权的官方背书。详见[品牌与名称使用规则](VISION.md#品牌与名称使用规则)。

## 参与贡献

计划提供[内置反馈中心](docs/user-guide.md#提交反馈与查看进度)。用户可以免登录向 URG 官方或提供反馈服务的自托管服务器提交公开或私有反馈，选择是否附上诊断报告，并跟踪处理进度。

欢迎提交代码、测试结果、文档、翻译和资源。新功能先讨论需求，架构调整通过 `docs/rfcs/` 提交设计提案。可以使用 AI 辅助开发，也可以提交经贡献者检查和测试的 AI 生成代码。详见[社区贡献与协作流程](VISION.md#社区贡献与协作流程)。

## 阅读指南

- [用户手册草案](docs/user-guide.md#中文)介绍如何打开本地谱面、对照两种视图和练习难段。
- [项目愿景](VISION.md)记录功能范围、架构决策和待讨论的设计问题。
- [贡献指南](AGENTS.md)说明仓库结构、Rust 代码风格和文档约定。

## English

[中文](#中文) | English

**Play the charts you love in the style you prefer.**

Universal Rhythm Game (URG) is a cross-platform rhythm chart player and editor in development. The goal is to let players open a local chart and switch between Ring and Falling modes without converting the file first. In either mode, players can keep distinctive notes from the original chart or map them to the selected play style.

## Project status

The features of the first internal milestone (M1) are done and work on M2 is under way. No downloadable release has been published yet. The Cargo workspace is in place, and the `urg` command-line tool can read, validate, analyze, pack and batch-convert URC, Simai, MA2, RPE, PEC, official Phigros and Phira binary (PBC) charts and Phira and AstroDX packages. See the [user guide](docs/user-guide.md#work-with-charts-on-the-command-line) for installation. See the [development guide](docs/development/README.md) (in Chinese) for build and test commands. If your [security software flags a file](docs/development/security-alerts.md) during a build or run, stop using the file and keep the alert details.

You can also run the [example web converter](docs/user-guide.md#convert-charts-in-the-browser) from source or build a [standalone offline HTML file](docs/development/README.md#单文件离线版). Convert built-in samples or your own files locally, compare the playfields, check timing in the exported file, listen to the music, and download the charts and reports. Developers can [build a local npm package](docs/development/README.md#本地-npm-包) with the same Wasm library and TypeScript declarations for browsers and Node.js. The package is unpublished.

Our [roadmap](VISION.md#开发路线) (Simplified Chinese) starts with the overall URC architecture. The [first internal milestone (M1)](VISION.md#m1-功能范围) focuses on the features Simai and RPE need. We will use standalone Rust libraries and a command-line tool (CLI) to test round trips and two-way conversion offline, then check the exported charts in existing players. The repository includes an [offline player check kit builder](docs/compatibility/player-checks.md) (in Chinese) that pairs the charts with calibration tracks and renders the originals alongside their reimported versions. [Independent checks with Phira and MajSimai](docs/compatibility/player-probes.md) (in Chinese) verified note timing in all 11 exports. Gameplay still needs testing.

The [first public toolchain preview (M2)](VISION.md#m2-工具链公开预览) will include Rust libraries, a WebAssembly chart processing library for web apps, and prebuilt CLI binaries for Windows, Linux, and macOS. M2 requires full support for common Simai and RPE features and a public list of known limitations for complex features. Chart creators can [preview a batch conversion](docs/user-guide.md#preview-a-batch-conversion) to see what will change before writing files.

Player development can start after M2. The first stable toolchain release must meet the applicable requirements for [all nine compatibility targets](VISION.md#最低兼容目标) and ships independently of the player.

The [first public player release (M3)](VISION.md#m3-首个公开播放器版本) will run on Windows, Linux, macOS, and the web. It will preview local charts and packages across all nine compatibility targets plus URC. Some complex features may have documented limitations. Players can play, pause, seek, change speed, loop sections, switch views, and use [Auto Play](docs/user-guide.md#study-a-pattern-with-auto-play) to follow hits and simulated touch paths. The [built-in converter](docs/user-guide.md#convert-a-chart-in-the-app) will let users convert, validate, pack, and unpack charts.

We will develop the [chart editor](VISION.md#制谱工作台的开发顺序) alongside the toolchain and player. We plan to design editing support in M1, start building the Rust editing core in M2, and begin a graphical editor prototype in M3. The editor's public release date is still open.

Early player tests will cover mobile browsers and WebGL 2. [M4 through M8](VISION.md#客户端里程碑) will add hands-on play in both modes, cross-mode mapping, practice, and score tracking, alongside performance and compatibility improvements. We plan to test multitouch and judgment latency on physical mobile devices starting in M4 and complete the native apps for Android, iOS, and iPadOS in M7.

With [client 1.0](VISION.md#客户端正式版目标), we aim to let players preview local charts, play the same chart in Ring or Falling mode, practice difficult sections, and review scores on desktop, on the web, and in native mobile apps. Some [long-term features](VISION.md#长期开发方向) may be available experimentally before 1.0. Support for [six additional platform and device targets](VISION.md#扩展平台与设备适配) is a lower-priority, long-term goal.

We plan to offer the web version as an installable progressive web app (PWA). It will download modules on demand by default. For [offline use](docs/user-guide.md#prepare-the-web-app-for-offline-use), you can download selected modules in advance or get the full app in one go.

## Distribution plans

We plan to open-source the [official website](VISION.md#官方网站) separately and support self-hosting. The site will offer downloads, the web app, documentation and format specifications, an online chart library, a resource marketplace, release notes, and the roadmap. Visitors will also be able to check device compatibility and service status and submit feedback.

The following [distribution channels](VISION.md#官方分发渠道) are planned. No builds are available for download yet. We will evaluate and add app stores and system package managers in stages.

- **Desktop and web.** We plan to offer desktop builds on GitHub Releases and the official site. The web app will run on the site, with a static file package available for self-hosting.
- **Mobile.** We plan to distribute the Android app as an APK and through Google Play and F-Droid. For iOS and iPadOS, we plan to use the App Store for releases and TestFlight for testing.
- **Developer tools.** We plan to offer the CLI through GitHub Releases, Cargo, and system package managers. Rust libraries will go to crates.io, the JavaScript / TypeScript SDK to npm, and the Python SDK to PyPI.
- **Server.** We plan to provide executables through GitHub Releases and publish Docker images.

## Updates and long-term support

Components will ship independently as needed. Choose Stable for everyday use, Preview for early access to new features, or Nightly for development testing. You can also enable selected [experimental features](docs/user-guide.md#choose-an-update-channel-and-try-new-features) on Stable.

The client, server, and SDKs may each offer [long-term support (LTS)](VISION.md#长期支持版本) for selected stable versions. Each LTS release will have its own support period.

## Privacy and network access

URG will ask whether you want to share usage statistics. Collection starts only if you agree. Report uploads and cloud sync have separate controls. In offline-only mode, URG makes no outgoing network requests. See [Manage privacy and data](docs/user-guide.md#manage-privacy-and-data).

## Device and browser compatibility

We aim to keep URG running on older devices for as long as possible. The planned compatibility list will label each device and browser as officially supported, supported on a best-effort basis, or unverified. The [compatibility policy](VISION.md#最低运行要求与兼容性维护) (Simplified Chinese) explains how we maintain each level. We will set minimum requirements and supported versions after testing the prototype.

## Licensing by component

We selected `GPL-3.0-or-later` for the client and `AGPL-3.0-or-later` for the server. For the CLI, core libraries, chart parsers and converters, SDKs, and official plugin code, you may choose either license in `MIT OR Apache-2.0`.

URG format specifications, schemas, sample data, official templates, and general-purpose assets use [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). Documentation text, official skins and themes, original illustrations, music, and videos use [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Code examples in the documentation, official shaders, and scripts use `MIT OR Apache-2.0`. Third-party assets retain their original terms. See the [component licensing policy](VISION.md#分组件授权) (Simplified Chinese).

Creators choose terms for their work [when they first publish it](docs/user-guide.md#publish-a-work-for-the-first-time).

## Brand use

Forks and third-party distributions may keep the URG name, original logo, and app icon as long as they clearly label the release as unofficial. You may modify the logo, create alternative icons, and make fan art of the mascot.

**You may freely make and sell merchandise clearly labeled as unofficial. Brand collaborations require separate authorization from the URG project.** Do not claim official status or imply endorsement without permission. See the [brand and naming guidelines](VISION.md#品牌与名称使用规则) (Simplified Chinese).

## Contributing

The planned [in-app feedback center](docs/user-guide.md#submit-and-track-feedback) will let you send public or private feedback to URG or a participating self-hosted server without signing in. You can attach a diagnostic report and track progress.

We welcome code, test results, documentation, translations, and assets. Discuss new features before implementing them. Submit proposals for architectural changes in `docs/rfcs/`. AI assistance is welcome, including AI-generated code you have reviewed and tested. See the [contribution workflow](VISION.md#社区贡献与协作流程) (Simplified Chinese).

## Documentation

- The [draft user guide](docs/user-guide.md#english) covers opening local charts, comparing views, and practicing difficult sections.
- The [project vision](VISION.md) (Simplified Chinese) covers planned features, architecture decisions, and open questions.
- The [contributor guide](AGENTS.md) (Simplified Chinese) explains the repository layout, Rust coding style, and documentation conventions.
