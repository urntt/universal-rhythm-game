# 开发指南

准备发布预览版时，先核对 [M2 逐项验收记录](m2-review.md)，再检查本次候选版本的产物。

本页记录在干净的工作副本中验证过的开发命令。验证环境：Linux x86_64，Rust 1.97.0（stable）和 1.88.0（最低支持版本）。

## 准备工具链

用 [rustup](https://rustup.rs/) 安装 stable 工具链即可。仓库没有固定工具链版本，工作区在 `Cargo.toml` 中声明的最低支持版本（MSRV）是 Rust 1.88。

## 构建与运行

```bash
# 构建全部包
cargo build --workspace

# 运行命令行工具 urg
cargo run -p urg-cli -- --help
cargo run -p urg-cli -- info tests/samples/simai/features

# 构建发布版 CLI，输出 target/release/urg
cargo build --release -p urg-cli
```

## 测试与检查

```bash
# 格式检查（rustfmt，行宽 120）
cargo fmt --all --check

# Lint，CI 中把警告视为错误
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked

# 全部测试，包括文档测试
cargo test --workspace --locked
```

CI（`.github/workflows/ci.yml`）在 Linux、Windows 和 macOS 上运行格式检查、Clippy、`cargo nextest run` 和文档测试，在 Linux 上把[性能基准](#性能基准)各运行一次，用 `RUSTDOCFLAGS=-D warnings` 生成 API 文档，另用 Rust 1.88 运行 `cargo check` 确认最低支持版本。`wasm` 任务把 `urg-wasm` 编译为 `wasm32-unknown-unknown`，用 `wasm-bindgen` 生成 Node.js 与浏览器绑定，运行冒烟测试和[网页转换示例](#网页转换示例)测试。覆盖率任务在 Ubuntu 用 `cargo-llvm-cov` [合并常规测试与独立的桌面测试](#linux-桌面覆盖率)，摘要和每个文件未覆盖的行号写在 CI 运行页面和日志里，`lcov.info` 作为构件上传。覆盖率只用来找遗漏的分支，不阻止合并。本地没有安装 `cargo-nextest` 时，用 `cargo test` 代替即可，两者运行同一批测试。

Linux 的 `check` 和 `wasm` 任务在还原缓存前设置 `CARGO_PROFILE_DEV_DEBUG=line-tables-only`，让原生测试、样例生成器与 CLI 保留回溯所需的源文件和行号，减少构建文件占用。测试配置继承这一设置，调试断言仍开启。两项任务结束时记录 `target` 大小和剩余空间，网页任务另在装好浏览器后记录一次。其他任务、本地构建和发行配置不变。

桌面测试无窗口时，曲库和布局辅助函数按后台任务逐个等待结果。文件识别和预览准备各有独立的 60 秒超时保护，防止并行构建期间忙轮询占用处理器，也避免多个步骤共用一次计时。超时日志中的 `urg-library` 或布局线程名称标识未返回的任务。窗口事件循环仍非阻塞地读取结果，两种路径共用取消和完成处理。相关用例见[后台任务](../../apps/client/src/desktop/worker.rs)和[转换包重新打开](../../apps/client/src/desktop/convert/tests/downloads.rs)。

文档和代码风格测试共用[工作区扫描规则](../../tests/src/lib.rs)。扫描时不跟随符号链接，跳过根目录下的 `temp/`、`dist/` 和网页示例的 `crates/wasm/examples/worker/pkg/`，以及各级 `target/`、`.git/`、`node_modules/` 和 `corpus/`。风格测试还跳过 `schemas/`，检查的[源码类型](../../tests/tests/style.rs)包括手写的 Python、Shell、HTML、CSS 和 Handlebars 文件。 集成测试从 Cargo 或 nextest 运行时的 `tests/` 目录定位当前工作副本。多个工作副本共用 `CARGO_TARGET_DIR` 时，编译期写入的绝对路径可能仍指向先前的副本。若怀疑复用了旧的编译产物，可在独立构建目录复验。

如果安全软件拦截构建产物，请暂停运行相关文件，按[安全软件告警排查](security-alerts.md)核对文件、工具链与构建阶段。

### Linux 桌面覆盖率

另装 `cargo-nextest`、`cargo-llvm-cov` 和匹配 Rust 工具链的 `llvm-tools-preview` 组件。还需要[桌面播放器](#m3-桌面播放器)的构建依赖、Mesa 软件绘制、字体、FFmpeg、Xvfb、xauth 和[虚拟音频输出](#m3-桌面音频)的依赖。Ubuntu 软件包见 [CI](../../.github/workflows/ci.yml)。以下 Bash 命令从仓库根目录运行。首步清除当前工作区的旧覆盖率数据，需保留的报告请先另存。

```bash
cargo llvm-cov clean --workspace
measure=(cargo llvm-cov nextest --workspace --locked --features urg-client/desktop --no-report)
"${measure[@]}"
"${measure[@]}" --test audio --run-ignored only
xvfb-run -a "${measure[@]}" --bin urg-player --run-ignored only
cargo llvm-cov report --lcov --output-path lcov.info
cargo llvm-cov report --summary-only
```

在 Debian 13 x86_64 的干净副本中用 Rust 1.101.0、cargo-nextest 0.9.154 和 cargo-llvm-cov 0.9.4 验证。前三组测试共用原始数据，最后生成报告。不要对整个工作区使用 `--run-ignored only`，其中还包括需要连接系统默认音频输出的手动检查。见[覆盖率验收记录](m3-review.md#linux-桌面测试覆盖率)。

桌面测试中的[剪贴板用例](../../apps/client/src/desktop/window/tests/clipboard.rs)会单独启动 Xvfb，使用临时主目录并移除继承的图形会话变量，避免读写当前桌面的剪贴板。

## 验证独立 Rust 库

在干净的工作副本中执行。已在 Windows x64、Rust 1.100.1 和 Python 3.14.3 上验证。第一步准备锁定的依赖，第二步在离线状态下运行，不需要发布权限。

```powershell
cargo fetch --locked
python -B tools/check_rust_packages.py
```

[验证脚本](../../tools/check_rust_packages.py) 将 `crates/` 下的库分别打包。由于库之间尚不能通过公开注册表解析，脚本在独立项目里用原工作区的锁文件和本地解包的库解析依赖。它会编译归档中的源码，并[从外部调用 API](../../tools/rust_consumer.rs) 修改音符、撤销、重做、严格转换和重新读取。此检查不更改 `publish` 配置，也不验证注册表名称或发布权限。

脚本把库源码、示例、示例的锁文件、[说明](../../tools/rust_bundle.md)和许可文件打成归档，再解压并用 `--locked --offline` 运行示例。默认只验证。要保留通过检查的归档，指定一个尚不存在的文件。以下命令已在 Windows x64 的干净副本上用 Rust 1.101.0 和 Python 3.14.3 验证。

```powershell
python -B tools/check_rust_packages.py --bundle urg-rust.tar.gz
```

## M3 桌面播放器

在仓库根目录构建。已在 Windows x86_64 的干净副本上用 Rust 1.101.0 验证。Linux 上需安装 ALSA 开发包（Ubuntu 为 `libasound2-dev`）和可用的图形驱动。X11 窗口还需要 `libxkbcommon-x11.so.0`（Ubuntu 为 `libxkbcommon-x11-0`），仅在离屏渲染时无需 X11。Linux 文件选择使用 XDG Desktop Portal。构建后直接运行 Cargo 输出目录的 `debug/urg-player`（Windows 上为 `debug/urg-player.exe`）。

```sh
cargo build --locked -p urg-client --features desktop --bin urg-player
cargo run --locked -p urg-client --features desktop --bin urg-player -- --help
cargo run --locked -p urg-client --features desktop --bin urg-player -- --self-check
cargo run --locked -p urg-client --features desktop --bin urg-player -- --demo adx --snapshot unary.png
cargo run --locked -p urg-client --features desktop --bin urg-player -- --convert --demo adx --snapshot check.png
cargo run --locked -p urg-client --features desktop --bin urg-player -- --settings --data-dir profile --snapshot settings.png
cargo run --locked -p urg-client --features desktop --bin urg-player -- --backups --language zh-CN --snapshot backups.png
cargo run --locked -p urg-client --features desktop --bin urg-player -- --calibrate --language zh-CN --snapshot sync.png
cargo run --locked -p urg-client --features desktop --bin urg-player -- --diagnostics --language zh-CN --snapshot logs.png
cargo run --locked -p urg-client --features desktop --bin urg-player -- --safe-mode --settings --snapshot safe.png
```

`--self-check` 在内存中检查内置谱包、两个视图、双向转换和媒体回读，向标准输出写入 JSON。它不需要图形设备、显示器或声卡。该命令已在干净的 Windows 副本中验证，见[安装自检](m3-review.md#安装自检)。

最后七条命令分别渲染播放器、转换检查页、设置页、离线备份页、音画校准页、日志页和安全模式设置页，只向新路径写入 PNG，不打开窗口和声卡。设置页示例只读 `profile/settings.json`，不存在时采用默认值。其他六张快照不接触本机设置。快照中的备份按钮禁用。日志快照只在显式指定配置目录时查阅已有的 `diagnostics.sqlite3`。`--calibrate` 只打开校准页，测试需手动启动。省略 `--snapshot` 及文件名即可打开窗口。`--renderer` 可指定首选后端，`--compatibility` 暂停视频、打击特效和触点轨迹。`--software` 只尝试系统软件适配器。后端不可用时，截图会在标准错误中给出回退原因，成功时在标准输出给出实际接口和设备类别。参数和操作见[用户手册](../user-guide.md#m3-桌面播放器原型)。

背景视频优先用可选的 FFmpeg 程序，可通过 `URG_FFMPEG` 指定绝对路径；没有时用系统解码器（[D833](../decisions/801-900.md#d833)），Linux 上需要 GStreamer 及 `gstreamer1.0-plugins-base`、`gstreamer1.0-plugins-good`、`gstreamer1.0-libav`。两者都没有时仍可构建，预览使用曲绘。`movie::tests::system` 中的测试不需要 FFmpeg，读仓库里 `apps/client/tests/video/` 的两段小视频，在三个系统的 CI 上运行。用 `--no-video` 单次禁用，`--software` 也会关闭硬件视频解码。下列测试需要软件适配器及带 libx264rgb 和 libvpx-vp9 编码器的 FFmpeg。检查[桌面视频的最后一帧](m3-review.md#桌面视频的最后一帧)还要用 FFmpeg 的 `select` 滤镜、`lavfi` 输入、`anullsrc` 和 AAC 编码器。[延迟起播的 WebM](m3-review.md#桌面和网页的-webm-首帧)还需 libopus 编码器。已在 Windows DX12 软件设备和 FFmpeg 9.0.2 上用干净副本验证，窗口呈现测试在 Windows 和 Linux 上还需要显示环境。Linux CI 使用 Xvfb、Mesa 的 Vulkan 驱动及 FFmpeg。测试会临时合成视频，检查[变速和回绕后的帧号与时间轴](m3-review.md#桌面视频与时间轴取样)、暂停定位、纹理复用、着色器、曲绘、文字、像素回读、视图切换和四种垂直同步模式。窗口呈现测试创建隐藏窗口，不打开声卡。Linux 上这组测试还会检查[设备选择与回调](m3-review.md#桌面设备参数与实际回调)和[播放与校准中断](m3-review.md#桌面播放和校准中断)，需安装下文[虚拟音频输出](#m3-桌面音频)所列的 PulseAudio 及 ALSA 插件。

```sh
cargo nextest run --locked -p urg-client --features desktop --bin urg-player --run-ignored only
```

### 桌面离线包

在仓库根目录运行。需要上述桌面构建环境、Python 3.9 以上版本、cargo-about 0.9.3 和 Rust 的 `share/doc/rust/COPYRIGHT-library.html`。macOS 还需要系统的 `codesign`。首次取依赖时不要限制目标平台，cargo-about 在离线分析依赖时还会读取其他平台的元数据。

```sh
cargo fetch --locked
python -B apps/client/tests/test_build_desktop.py
python -B apps/client/build_desktop.py --check-licenses
python -B apps/client/build_desktop.py --render
```

命令在 Windows x86_64 干净副本上用 Rust 1.101.0、Python 3.14.3 验证。macOS 与 Linux 用 `python3`。第三步分别核对 Windows MSVC、Linux GNU 和 macOS 的 x86_64 与 aarch64 清单，CI 也运行这一步。第四步只构建当前宿主的 release 程序，核对路径、归档成员、权限和内容，再在空目录运行从归档读回的程序。省略 `--render` 仍运行版本检查和内置谱包自检，适合没有图形设备的环境。

输出目录 `dist/desktop/` 必须尚不存在，也可以用 `--output` 另选新目录。通过全部检查后才写出最终目录。Windows 生成 ZIP，Linux 和 macOS 生成 tar.gz。相邻的 `.sha256` 对应整个归档，`self-check.json` 记录运行结果，`--render` 还生成圆环和转换页的 1280 × 800 PNG，并核对两份 RGBA8 快照的块校验值、压缩流、逐行数据与文件结尾。截图构图另行目检。程序、文件清单和署名见[随包说明](../../apps/client/release/README.txt)。在干净的 Git 工作区中，`SOURCES.txt` 会给出精确的源码提交，否则明确标注为本地源码。

这些命令只用于本机测试，不上传产物。macOS 在临时副本中为应用包制作不含证书的 ad hoc 签名，并复核归档中的完整应用。公开发行前仍需核对对应源码、平台签名、公证和运行要求。Linux 包动态链接系统库，构建环境会影响可用的发行版范围。跨平台实测见[安装自检](m3-review.md#安装自检)。

### 试玩构建

每次推送到 `feat/player`，[试玩构建工作流](../../.github/workflows/tryout.yml)用上面的打包器在 Windows、macOS 和 Linux 上各打一个桌面包，再构建一份离线网页，作为工作流产物保留 14 天（[D832](../decisions/801-900.md#d832)）。桌面包和本机打包的内容相同，并在对应系统上运行从归档读回的程序做自检；Linux 还在 Xvfb 和软件渲染下截取圆环和转换页。网页产物里有 [README.txt](../../apps/client/release/TRYOUT-WEB.txt)，说明怎样在本机或局域网里打开。这个工作流不创建发布、标签或部署，产物没有发行签名。也可以在 Actions 页手动运行。

## M3 桌面音频

已在 Windows x86_64 的干净副本上用 Rust 1.101.0 验证。启用 `desktop` 可编译原生音频后端，测试使用合成信号、实际谱包及模拟设备回调，无须连接声卡。Linux 上需安装 ALSA 开发包（Ubuntu 为 `libasound2-dev`）。默认 CLI 和公共 Wasm SDK 不依赖 CPAL 或 Symphonia。网页播放器不使用 CPAL，与桌面共享 Symphonia 音频读取和响度分析，另有浏览器解码失败时的 Vorbis 恢复路径。两端的播放器清单按依赖逐项列出许可证和版本源码链接，见 [D910](../decisions/901-1000.md#d910) 和 [D932](../decisions/901-1000.md#d932)。

```bash
cargo clippy --locked -p urg-client -p urg-audio --features desktop --all-targets -- -D warnings
cargo nextest run --locked -p urg-client -p urg-audio --features desktop
```

有可用的默认输出且设备有稳定标识时，可再做一次真实回调检查。以下命令在 Windows x86_64 干净副本中验证过。它先跟随系统再指定同一个设备，只向共享输出写入静音。它不录音、不改变系统音量，也不测量声学延迟。没有声卡的环境跳过本条。

```bash
cargo nextest run --locked -p urg-client --features desktop --lib --run-ignored only system_and_pinned_output
```

以下命令还会从 `PATH` 运行带原生 AAC 编码器的 `ffmpeg`，在临时目录编码变频信号，验证 M4A 的时长、定位和波形。在 Linux 上，即使没有声卡也可用私有虚拟输出测试断开和重连。需要支持 `module-null-sink` 的 `norewinds` 参数的 `pulseaudio` 和 ALSA 的 PulseAudio 插件（Debian 的 `libasound2-plugins`）。以下命令在 Debian 13 x86_64 的干净源码副本中验证过。测试进程只加载临时的 ALSA 配置，向私有服务的空输出发送静音，结束并重建该服务，不控制用户的音频服务。实际回调帧数可能与请求不同。

```bash
cargo nextest run --locked --workspace --features urg-client/desktop --test audio --run-ignored only
```

Linux、Windows 和 macOS 的工作区检查、最低 Rust 版本检查与覆盖率任务都启用 `urg-client/desktop`。详见[音频验证范围](m3-review.md#桌面音频)。

## M3 网页播放器

在仓库根目录执行。需要 Rust 的 `wasm32-unknown-unknown` 目标、与 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`、带标准库许可文件的 Rust 工具链、cargo-about 0.9.3 和 Python 3.9 以上版本。首次获取依赖需要联网。以下构建、静态服务和测试已在 Windows x86_64 的干净副本中验证，使用 Rust 1.101.0、Python 3.14.3 和 Node.js 22。

```bash
cargo fetch --locked
python -B apps/client/build_web.py
python -u -m http.server 47626 --bind 127.0.0.1 --directory dist/player
```

打开 [曲库](http://127.0.0.1:47626/) 或直接进入[《Unary》圆环预览](http://127.0.0.1:47626/#unary-adx)。用 Ctrl+C 结束服务。构建只写入新目录，已存在时可用 `--output` 指定别的路径，启动命令的 `--directory` 也要相应更改。更新离线版本时，先关闭此服务下的所有页面，再重新打开。切换端口会使用独立的浏览器存储。

```bash
python -B -m unittest discover -s apps/client/tests
node --test apps/client/tests/*.test.mjs
cargo run --locked -p urg-client --example backup_cases -- write dist/backup-cases
node apps/client/tests/worker.mjs dist/player dist/backup-cases
cargo run --locked -p urg-client --example backup_cases -- check dist/backup-cases
node apps/client/tests/browser.mjs dist/player/pkg
cargo build --locked -p urg-cli
node apps/client/tests/parity.mjs dist/player/pkg target/debug/urg
```

上述命令用《Unary》在原生端生成含书签和偏好的完整备份，再用打包后的网页 Worker 读取、修改书签和偏好、生成完整包和增量包，最后回到原生端核对两种恢复结果。`dist/backup-cases` 必须为新目录，重复测试时同时替换三条命令中的路径。最后两条命令与 CI 一样，在 17 组转换中对照网页与 CLI 的报告、包内文件和成品时间。每组还分别检查直接读取成品和恢复包内原谱时的谱面摘要。设置了 `CARGO_TARGET_DIR` 时，最后一个参数改为该目录下的 `debug/urg`。上述 Node.js 测试不启动浏览器，界面、断网和真机检查见 [M3 验收记录](m3-review.md)。

在同一干净副本中可另起随机端口验证浏览器存储升级。运行下列命令，打开输出的回环地址，在空白来源中点 Run tests。页面会写入模拟的旧版收藏和设置，运行 IndexedDB、OPFS、备份、日志保留、崩溃历史与并发测试，留下 1 份合成报告并提供测试曲库链接。遇到现有数据会停止，重新运行命令可换用其他端口。按回车结束服务。测试页不打入正式静态目录。

同一服务输出的 `layout.html` 可独立检查屏幕布局。点击 Test layout，用内置《Unary》的 ADX 和 PEZ，依次核对原生与映射视图在[各测试尺寸](../../apps/client/tests/layout.mjs)下的按钮命中、文字重叠、滚动范围，以及圆环外缘与控件的距离。测试会打开两份内置谱包并留下最近记录，使用新的测试端口。测试页用合成的性能读数检查播放中最长一行的空间，以及资源、Worker 和 GPU 耗时在不同高度下的显示，不改监视器开关。在测试站点的播放器里更改语言，再回到该页重测另一个界面。 长提示在测试期间保持可见，同时检查提示文字、播放栏位置和布局过程中的窗口错误。

已安装与[桌面视频测试](#m3-桌面播放器)相同的 FFmpeg 时，还可加 `--video`。打开输出的 `video.html` 地址，点 Test video，浏览器会先用只有音频的文件核对曲绘和提示，再读取临时生成的无声 WebM 并核对解码像素。测试使用浏览器自身的视频支持，FFmpeg 只负责生成测试文件。

```bash
python -B apps/client/tests/storage_server.py dist/player
python -B apps/client/tests/storage_server.py dist/player --video
```

在 Linux 上可用 Chromium 或 Google Chrome 和 Playwright 的 Python 包自动检查触摸与离线启动。已验证 Python 3.12.14、Playwright 1.62.0 与系统 Chromium 156。测试需要在 `PATH` 中找到 `chromium` 或 `google-chrome`，无需安装 Playwright 自带的浏览器。以下命令使用已构建的静态目录。

```bash
python -B apps/client/tests/browser_check.py dist/player
```

测试先用独立的临时浏览器资料目录运行 `storage.html`，检查迁移、分项恢复、同一条目缺件和原件修复。WebKit 还会在临时会话中再运行同一组存储测试，覆盖 IndexedDB 写入 Blob 失败时的恢复。离线测试换一个空白资料目录打开子路径下的应用。下载完整应用和样例后，关闭浏览器与本机服务器，重新启动浏览器并设为断网。检查导航来自 Service Worker，再用软件 WebGL 2 运行[触摸定位、转换和成品回读](m3-review.md#网页离线冷启动)。测试只核对浏览器报告的安装条件，不创建系统快捷方式，不读取已有浏览器资料。另用模拟接口检查[站点存储](m3-review.md#站点存储)申请、拒绝和返回下载列表的流程，保留浏览器的实际权限设置。另用模拟安装请求检查触摸、键盘和取消后的[安装提示](m3-review.md#网页安装入口)。

按上面的步骤构建 `target/debug/urg` 后，可单独运行[离线网页转换与命令行对照](m3-review.md#离线网页转换与命令行对照)。浏览器下载完整应用和样例，离线重启并转换《Unary》。脚本在临时目录里运行指定的本机 CLI，比较成品内每份文件、逐项解包下载和 JSON 报告，再用播放器重新打开保存的成品。

```bash
python -B apps/client/tests/browser_check.py dist/player --compare-cli target/debug/urg
```

已单独准备可信 Phira 构建时，可增加 `--compare-phira` [独立回读四种 PEZ 下载成品](../compatibility/player-probes.md#独立回读网页成品)。此选项需要 `--compare-cli`。

在 Linux 上也可用同一份 CLI 运行[桌面转换成品与命令行对照](m3-review.md#桌面转换成品与命令行对照)。以下命令需要桌面开发依赖。测试使用临时文件，不打开系统文件选择器。省略 `URG_TEST_CLI` 时，仍检查保存、解包和重新打开。

```bash
URG_TEST_CLI="$PWD/target/debug/urg" cargo nextest run --locked -p urg-client \
  --features desktop --bin urg-player -E 'test(saved_conversion_cases)'
```

如已按上面的 `backup_cases` 步骤生成 `dist/backup-cases/native.zip`，用以下命令单独运行[网页离线恢复检查](m3-review.md#桌面窗口和网页离线互导)。它只下载完整应用，断网后在 320 × 280 视口中用键盘从原生 ZIP 恢复《Unary》，核对书签、偏好选择和谱面校正，再检查触摸取消、增量和完整包下载，最后退出浏览器重开。只在临时目录内保存下载，不修改输入备份。CI 也在 Firefox 和 WebKit 上运行这项检查。 另用一个独立浏览器资料目录模拟曲库数据库拒绝访问，检查[临时曲库](m3-review.md#网页临时曲库导出)的下载内容、焦点与返回。

```bash
python -B apps/client/tests/browser_check.py dist/player --backup-only dist/backup-cases/native.zip
```

在支持 DevTools Protocol 的 `PWA` 安装命令的 Linux 版 Chromium 或 Google Chrome 中，还可用相同的 Playwright 环境运行[独立窗口检查](m3-review.md#网页安装与独立窗口)。以下命令已在 Chromium 156、带 `xdg-utils` 的 Debian 13 上验证。测试只在临时 HOME、XDG 和浏览器资料目录中安装两份应用。第一份从独立窗口补下载，核对[安装中断后的移除](m3-review.md#移除中断更新的文件)和[更新期间的失败与重试](m3-review.md#已安装窗口中的更新)。第二份在安装前下载。停止本机服务、退出浏览器后，分别断网启动、核对内容并卸载。离线启动时也会解码安装图标，检查尺寸和裁剪安全区。

```bash
python -B apps/client/tests/pwa_check.py dist/player
```

另在同一干净副本中验证了 Playwright 1.62.0 配套的 Firefox 153 和 WebKit 26.5。运行下列命令前，按 Playwright 的安装说明准备对应的引擎和系统依赖。CI 的网页任务会自动安装。 安装、Firefox 和 WebKit 各有独立步骤。两项浏览器检查各限 20 分钟，超时按失败处理。Python 直接输出已经完成的检查，便于定位卡住的阶段。

在 Linux 上运行这两项完整检查时，脚本在 `PATH` 找到 `pulseaudio` 就为离线重开阶段启动独立的空输出，退出时关闭。CI 安装该程序。没有安装时使用浏览器原有的音频环境。Firefox 若一直没有运行的声音输出，将无法通过循环中打击音的时钟检查。仅检查视频或备份时不启动虚拟输出。

```bash
python -B apps/client/tests/browser_check.py dist/player --engine firefox
python -B apps/client/tests/browser_check.py dist/player --engine webkit
```

两者都检查重开后的导航确实来自 Service Worker、触摸与键盘定位、样例链接和成品回读。WebKit 只关闭本机服务器并禁用普通 HTTP 缓存，Playwright 的强制断网开关会拦截 Service Worker 导航。多触点输入和安装条件检查使用 Chromium 专有接口。各引擎的图形后端与待验证项见[验收记录](m3-review.md#firefox-与-webkit-离线回读)。

常规浏览器检查另用独立临时资料运行[曲库长列表用例](../../apps/client/tests/library_case.py)。合成 512 个本地谱包，与两套内置样谱一起验证多列与单列切换、长标签、过滤和清空、滚到底、跨组切换焦点及预览后返回。合成数据只写入临时资料。 另对照收藏前后的结果数，清除最近记录后检查临时条目移除与收藏保留。

在同一环境安装有 libvpx-vp9、libopus、libx264 和 AAC 编码器的 FFmpeg 后，可分别自动检查真实的视频解码、变速同步、定位和暂停。每次生成带帧序号的固定帧率 WebM、[带静音长音轨的可变帧率 WebM](m3-review.md#网页可变帧率视频的暂停定位与片尾)和[延迟出现画面的 MP4](m3-review.md#网页-mp4-的可变帧率和起播延迟)，另生成同一段无等待的 MP4。[逐张核对两份 MP4 的解码像素](m3-review.md#网页暂停定位与重叠的解码时长)，包括完全落在另一帧解码时长内的画面。浏览器须能播放 VP9、Opus、H.264 和 AAC。测试只用临时目录和本机回环地址，无需准备音频设备。结果和测试范围见[网页视频定位](m3-review.md#网页视频定位)。

```bash
python -B apps/client/tests/browser_check.py dist/player --engine chromium --video-only
python -B apps/client/tests/browser_check.py dist/player --engine firefox --video-only
python -B apps/client/tests/browser_check.py dist/player --engine webkit --video-only
```

### 网页曲库测量

在上述网页构建和浏览器测试环境下运行。以下命令已在 Debian 13 x86_64 的干净副本中用 Chromium 验证。

```bash
python -B apps/client/tests/browser_check.py dist/player --library-only
```

脚本使用独立临时资料，写入 10,000 条由《Unary》ADX 五个难度派生的本地索引，另有两个内置谱包。合成条目没有原件。测试结束后释放临时资料。首次打开和造数据不计时。检查程序还会滚到远处、切换列数、试用键盘返回，核对输入法选词和取消、收藏和清除最近记录。Chromium 使用浏览器组字接口，Firefox 和 WebKit 回放组字和输入事件。

`--library-only` 用两个独立的浏览器资料目录各跑一次测量。`mixed` 为 `false` 的数据以英文为主，保留长曲名和一条含假名及全角字符的曲目。`mixed` 为 `true` 时，所有合成曲目都有中日文、全半角和假名字段。每次输入后核对结果数。`inputMs.kana` 用同一组词搜索曲师和标签，两轮应分别命中一条和一万条。交互检查用第一份曲库。

输出中的 `reloadMs` 从重新加载页面开始，直到结果数、首张卡片和字体就绪。`inputMs` 逐次记录分发输入或选择事件到读完文档高度的同步耗时。随后每次刷新滚动半个视口，持续 240 帧。`frameMs` 给出浏览器动画回调间隔的分位数和最大值，`maxMounted` 是这些回调中同时挂载的卡片数峰值。耗时单位均为毫秒。记录设备、浏览器、视口与并行负载后再对照[初测](m3-review.md#万条曲库连续滚动)。

### 持续播放与独立定位

在 Debian 13 x86_64 干净副本中验证。两端使用同一份[播放条件](../../apps/client/tests/playback.json)和《Unary》ADX 样例。用 15 秒快速复查，也可以把秒数改为 3660 进行 61 分钟长测。每次在播放中间主动定位一次。时长不到 8 分钟时按四等分切换视图，长测每 120 秒切换。

网页端在已有的 `dist/player` 上运行。下载应用和样例后关闭测试服务器与浏览器，再从离线缓存启动。除了 Chromium，也可按上文选择 Firefox 或 WebKit。

```bash
python -B apps/client/tests/browser_check.py dist/player --playback-seconds 15
```

桌面端另需[隔离音频输出](#m3-桌面音频)、Xvfb、xauth 和软件 OpenGL。只在隐藏的测试窗口内运行，音乐发往临时空输出。测试结束后在终端查看每 30 秒和最后一次的记录。

```bash
URG_PLAYBACK_SECONDS=15 xvfb-run -a cargo test --release --locked -p urg-client --features desktop \
    --bin urg-player -- --ignored --exact window::tests::playback::live_loops_keep_their_view_clock_and_direct_frames --nocapture
```

两端用独立播放器按相同的显示时刻对照绘制数据。桌面端逐帧重绘，网页端在两次抽查之间记录下落视图的显示时刻，交给第二个 Worker 重放。切换视图和主动定位都重新开始记录。下落式 Hold 的持续粒子依赖实际更新顺序，暂停后单独定位的重建规则见 [D839](../decisions/801-900.md#d839)。只比较每次定位后同一段内的时钟增量。桌面分别报告混音和设备欠载，暂停后输出为补足混音缺口而填入的静音帧数。网页记录最长绘制回复间隔。用[验收记录](m3-review.md#连续播放与独立定位)中的测量范围解读这些数值。 现在还会在暂停后读取[播放同步自检](m3-review.md#桌面播放同步自检)摘要。网页测试从实际读数独立核对下载的 JSON，再用普通音乐检查关闭监视器时清除记录。定位后样本跨度不足十秒时，导出文件中的趋势和残差均为 `null`。

网页输出的 `wall` 从首次收到三帧后开始计时，包含后续切换、定位与暂停操作。`sources` 列出起播和定位后两次 Web Audio 启动的采样率、缓冲起点和按播放速度折算的单圈帧数。`activeSeconds` 累计循环音源从调用 `start` 到停止的实际时长，排除创建与复制循环缓冲的时间。`audioSeconds` 累计相同区间内音频上下文前进的时间，`clock` 则计到每段最后一个完成绘制的请求。三者单位均为秒，不乘播放倍率。音源会在开始等待第三帧前启动，`activeSeconds` 可以大于 `wall`。先对比相同区间的 `activeSeconds` 与 `audioSeconds`，再查画面还有多久未更新。

在 Linux 单独检查实际交给虚拟输出的音乐。需要 PulseAudio、`pulseaudio-utils` 中的 `pactl` 与 `parec`、ALSA 的 PulseAudio 插件和 NumPy。用 Debian 13 x86_64、PulseAudio 17、NumPy 2.3.5 和 Chromium 156 在干净副本验证了以下命令。

```bash
python -B apps/client/tests/browser_check.py dist/player --playback-seconds 15 --check-output
```

此选项只监听脚本自己启动的空输出 `urg.monitor`。起播时读取 1.28 秒。中途定位前先读 128 毫秒，发起定位时从同一个监听流接着读 1.28 秒。两次的 1.28 秒音频分别在内存中按 128 毫秒分段，与准备好的循环音乐比对。两行结果中，`matches` 是匹配段数，`best` 是最高相关系数。`forwardWindows` 记录延伸到后半段、按时间间隔向前播放的最长匹配序列，至少要有三段。跳过未匹配的段时仍计入经过的时间，每次向前进度容许有半段的偏差。两声道在首末有效信号之间同时连续至少 5 毫秒低于或等于满幅的 0.5% 时，计入 `quietRuns` 和 `quietFrames`。`quietIntervals` 按每段的首帧和结束后的第一帧成对列出，跨窗口的连续区间只算一段。帧数按 `monitorRate` 换算时长。`unmatchedWindows` 列出最高相关系数低于 0.75 的窗口。帧号和窗口编号均从每次抽样的零开始，例如 `[6000, 6240]` 是跨第 0 和第 1 个窗口的 240 帧。详见[低电平位置](m3-review.md#数字输出的低电平位置)。这些数值只代表两次抽样，见[数字输出验收记录](m3-review.md#网页循环的数字输出)。不加此选项时，浏览器可能保持静音，仍可核对时钟和画面。

与每个 `quietIntervals` 条目对应的 `quietShiftFrames`，给出低电平段前后参考音乐的进度差。扣除经过的帧数后，正值表示音乐多前进了相应帧数，负值表示少前进了相应帧数。仅为相对位置估计，零也可能出现在音乐被静音但播放位置继续前进时。各取相邻 20 毫秒，若片段太短、相关系数不足 0.75、相隔超过 1 毫秒的候选与最佳值相差不超过 0.03，或无法区分循环方向，返回 `null`。周期参考只取最近一圈的差值。详见[低电平前后的进度](m3-review.md#低电平段前后的音乐进度)。

首个 128 毫秒窗口的 `openingPhases` 是开头和末尾各 20 毫秒片段在参考音乐中的起点帧号。`openingShiftFrames` 从这两个位置的差值中扣除 108 毫秒的进度，歧义处理同上。网页定位后另列出 `scheduledShiftFrames`。它根据同一音频上下文中同一缓冲、相同播放速度的两次启动时间和偏移，计算新音源相对旧音源的计划跳转量。采样可能早于或晚于实际切换，详见[首窗的音乐位置](m3-review.md#数字输出首窗的音乐位置)。首窗两端的估计值不参与通过判定。

网页定位前一窗在循环音乐中的起点为 `preSeekPhase`。`seekWindowShifts` 逐窗列出定位后各窗相对该位置的实际跳转帧数，已扣除经过的时间，不能唯一定位时记为 `null`。若计划跳转超过 64 毫秒，十窗均可定位却全部仍在原进度前后一毫秒内，脚本报告仍在播放旧位置。其他差异保留逐窗读数供复核。见[跨定位的连续取样](m3-review.md#网页数字输出跨定位的连续取样)。

桌面测试可用同一组工具对照[数字输出](m3-review.md#桌面循环的数字输出)。另需让 `python3` 能导入 NumPy。默认运行 15 秒。启用后只读本次测试创建的 `urg.monitor`。[桌面参考音乐](m3-review.md#桌面保调定位的参考音乐)分别从起播和中途定位的位置按实际打开的采样率独立保调混出，再换算到 48,000 Hz。两份参考均覆盖一圈的时长。定位参考经过循环终点后回到循环起点，不能把参考末尾再接回定位点。两次抽样的各项读法与网页相同。省略 `URG_PLAYBACK_OUTPUT` 可单独检查时钟和画面。

```bash
URG_PLAYBACK_OUTPUT=1 xvfb-run -a cargo nextest run --locked -p urg-client --features desktop \
    --bin urg-player --run-ignored only --success-output immediate -E 'test(live_loops_keep_their_view_clock)'
```

可用 `URG_PLAYBACK_DEVICE` 复核[不同采样率和缓冲](m3-review.md#桌面循环的设备参数)。不设置时仍请求 44,100 Hz 和 1,024 帧。JSON 中省略的项按自动处理，`{}` 表示两项都自动。`buffer_frames` 可填帧数或 `"low"`。低延迟多次欠载后，检查同一设备自动重开前后的时钟和音乐位置。若重开落在任一参考的首圈，重新生成交接点之后的参考音乐，不再首尾相接。参数只用于测试私有输出。

```bash
URG_PLAYBACK_DEVICE='{"sample_rate":48000,"buffer_frames":256}' URG_PLAYBACK_OUTPUT=1 \
    xvfb-run -a cargo nextest run --locked -p urg-client --features desktop \
    --bin urg-player --run-ignored only --success-output immediate -E 'test(live_loops_keep_their_view_clock)'
```

复查[交互播放的循环视频](m3-review.md#桌面交互播放的循环视频)时，在上述 Linux 环境中另装带 `libx264rgb` 的 FFmpeg。测试以私有空输出驱动播放，直接核对绘制场景，无需显示器和录音。先验证循环，再用新实例验证[顺播预读](m3-review.md#桌面视频的顺播预读)。输出中的 `mode` 区分循环和顺播，`first_ms` 是每段观测开始到首次取得视频画面的时间，不含屏幕呈现延迟。默认生成 64 × 36 的编号片，可用 `URG_LOOP_VIDEO_SIZE=360p` 或 `720p` 比较不同画幅。

```bash
URG_LOOP_VIDEO_SIZE=720p cargo nextest run --locked -p urg-client --features desktop --bin urg-player \
    --run-ignored only --success-output immediate -E 'test(movie::tests::interactive::)'
```

为减少并行测量相互影响，[nextest 配置](../../.config/nextest.toml)让交互视频、循环音乐、设备试音去向与三路音量四项测试在 `playback` 组中依次运行。其他测试可并行。

另可单独核对[设备试音的实际去向](m3-review.md#试音的两路数字输出)。沿用上面的 Linux 环境和 Python 工具，无需图形窗口。仅当设置 `URG_OUTPUT_ROUTES=1` 时，同时读取本次测试创建的 `urg.monitor` 和 `urg_headphones.monitor`。每路先读取 50 毫秒确认就绪，随后各取 4 秒，在内存中检查默认输出和所选耳机的信号。每个试音都要在所选端点的左右声道同时同相出现，详见[双声道核对](m3-review.md#试音的两路数字输出)。测试不访问系统默认录音源。

```bash
URG_OUTPUT_ROUTES=1 cargo nextest run --locked -p urg-client --features desktop --bin urg-player \
    --run-ignored only --success-output immediate -E 'test(testing_an_output_neither_pins_it)'
```

沿用同一环境和 `URG_OUTPUT_ROUTES=1`，也可检查[桌面三路音量的数字输出](m3-review.md#桌面三路音量的数字输出)。这一项只使用临时 `urg.monitor`，读取 50 毫秒准备信号再取 5 秒。查看各阶段的音乐音量、提示音种类、开始窗口和峰值。在核对的非静音片段内，`gapFrames` 和 `gapMs` 分别表示两声道同时低电平至少 5 毫秒的总采样帧数与时长。它们仅统计完整落在片段内的区间，不能单独判断欠载原因。未启用时仍检查操作和播放时钟。

```bash
URG_OUTPUT_ROUTES=1 cargo nextest run --locked -p urg-client --features desktop --bin urg-player \
    --run-ignored only --success-output immediate -E 'test(outputs::tests::levels)'
```

## 更新网页安装图标

网页安装图标沿用项目的 [SVG 源文件](../../apps/client/web/icon.svg)。更新图形后，在仓库根目录用 librsvg 的 `rsvg-convert`（已验证 2.60.0）重新导出下列三个 PNG，随源码提交。普通网页构建直接打包这些文件。可裁剪图标用源图的底色填满四角，主要图形应落在以图像中心为圆心、边长的 40% 为半径的安全区内。

```bash
rsvg-convert --width 192 --height 192 -o apps/client/web/icon-192.png apps/client/web/icon.svg
rsvg-convert --width 512 --height 512 -o apps/client/web/icon-512.png apps/client/web/icon.svg
rsvg-convert --width 512 --height 512 -b '#ff508f' -o apps/client/web/icon-maskable.png apps/client/web/icon.svg
```

## 更新界面字体子集

普通构建直接使用[内置字体](../../assets/fonts/README.md)。界面文字增加后若 `test_build_web.py` 报告缺字，在仓库根目录准备[指定版本的 Noto Sans SC](../../assets/fonts/README.md#来源与修改)，保存为 `NotoSansSC.ttf`。只有重新生成时需要 fontTools 和 Brotli。以下命令已在 Windows x86_64 干净副本用 Python 3.14.3、fontTools 4.63.0、Brotli 1.2.0 验证。

```sh
python -B tools/player_font.py NotoSansSC.ttf
python -B tools/player_font.py NotoSansSC.ttf --output dist/fonts
```

第一条命令逐字节核对现有 TTF、WOFF2 和 `coverage.json`，字表改变时预期会报告差异。第二条命令在新目录中生成三份文件。核对变动后，将这三份文件一起更新到 `assets/fonts/`，再运行第一条命令、播放器打包测试和桌面排版测试。不要提交原始大字体。变更上游版本时同步检查摘要、授权和署名。

## 网页转换示例

需要 Rust 的 `wasm32-unknown-unknown` 目标、与 `Cargo.lock` 的 `wasm-bindgen` 同版本的 `wasm-bindgen-cli`、Python 3.9 以上版本和 Node.js 22。以下命令在仓库根目录运行，`python` 在部分系统上叫 `python3`。如果设置了 `CARGO_TARGET_DIR`，把 `target/` 换成实际目录。

```bash
cargo build -p urg-wasm --target wasm32-unknown-unknown --profile wasm-release --locked
wasm-bindgen --target web --out-dir crates/wasm/examples/worker/pkg \
    target/wasm32-unknown-unknown/wasm-release/urg_wasm.wasm
python -B crates/wasm/examples/worker/samples.py
node --test crates/wasm/tests/converter.test.mjs crates/wasm/tests/web-worker.test.mjs
node --test crates/wasm/tests/player.test.mjs
python -m http.server --bind 127.0.0.1 --directory crates/wasm/examples/worker 8000
```

更新源码后重新生成绑定，再运行 `samples.py`，以便 `pkg/` 里的 Wasm、样谱和 `explanations.mjs` 与当前版本一致。旧版绑定可能缺少新诊断代码，缺失的说明模块会阻止页面载入。

在浏览器打开 `http://127.0.0.1:8000/`，按[浏览器转换说明](../user-guide.md#在浏览器中转换谱面)操作。用完后在终端按 Ctrl+C 停止本地服务器。样谱生成器校验两段 CC0 音轨后写入 `pkg/samples.json`，不会修改样谱源文件。测试使用 Node.js 工作线程载入真实的 Web 模块和绑定，核对全部目标格式与媒体读回，并将网页静音循环的逐帧位置与 Rust `Transport` 对照。`player.test.mjs` 在可控的媒体和动画帧时钟下检查播放、暂停、定位与音轨切换。两组测试均不操作浏览器界面。

### 单文件离线版

除了上述依赖，打包需要 `cargo-about`，已验证 0.9.3，和 Rust 工具链提供的 `share/doc/rust/COPYRIGHT-library.html`。先取齐锁定的依赖，供许可证清单离线解析。生成器会自行构建浏览器模块和样谱，输出文件必须尚不存在。

```bash
cargo fetch --locked
python -B -m unittest discover -s crates/wasm/examples/worker
python -B crates/wasm/examples/worker/bundle.py URG-Converter.html
```

生成器在编译时映射源码、用户目录、Cargo 缓存和工具链的路径，打包前检查原始 Wasm、绑定和许可说明。它只收录列出的静态模块、样谱、音频、网格和许可正文。单文件版需要浏览器支持经典 Worker 内的动态导入、WebAssembly 和 `DecompressionStream`。分文件示例需要模块 Worker。[浏览器回归测试](../../crates/wasm/tests/offline_converter.py)在 Chromium、Firefox、WebKit 中从磁盘直接打开生成的 HTML，阻止网络访问并核对实际下载。单文件版内嵌全部资产，通过内容安全策略禁用网络请求。在“帮助”中下载 `URG-NOTICES.txt` 查看许可证。

### 本地 npm 包

要把谱面库接入其他项目，可以构建[本地预览包](../../crates/wasm/release/README.md#中文)。需要与[单文件离线版](#单文件离线版)相同的构建工具。以下命令还使用 npm 和 TypeScript 5.9.3，首次准备 Rust 依赖及 TypeScript 需要联网。在仓库根目录运行，选择尚不存在的输出文件名。

```bash
mkdir -p target
cargo fetch --locked
python3 -B -m unittest discover -s crates/wasm/release
python3 -B crates/wasm/release/npm_package.py target/urg-wasm.tgz
npm install --prefix target/sdk-tools --ignore-scripts --no-audit --no-fund \
    --no-save --no-package-lock typescript@5.9.3
python3 -B crates/wasm/release/check_install.py target/urg-wasm.tgz \
    --tsc target/sdk-tools/node_modules/typescript/bin/tsc
```

Windows PowerShell 下用 `python`、`npm.cmd` 并将以反斜杠续行的命令各写到一行。首次创建 `target` 可以用 `New-Item -ItemType Directory -Path target`。已在 Windows、macOS 和 WSL Ubuntu 的干净工作副本验证。测试脚本在临时目录中用空缓存离线安装本地包，禁用安装脚本，检查两个入口、初始化失败后重试、转换读回以及 DOM 和 WebWorker 类型声明。CI 不向 npm 发布。不同平台可能生成不同的 Wasm 字节，每个包单独核对摘要。

## 播放器核对包

在 Windows 的干净副本中用 Rust 1.100.1、Python 3.14.3 和 Node.js 22.21.0 验证。生成与自动检查用 Python 标准库，最后两项用 Node.js。Linux CI 验证生成与记录处理。Windows 与 macOS 在同一版本上生成的样例、核对数据和校验清单已逐字节核对（D425）。如何放入外部播放器、核对拍点与填写记录见[播放器实测清单](../compatibility/player-checks.md)。

```powershell
cargo build --locked -p urg-cli
python -B tests/player-checks/build.py --urg target/debug/urg.exe -o target/player-checks
python -B tests/player-checks/test_build.py
node --check tests/player-checks/viewer/app.js
node --test tests/player-checks/reviews.test.cjs
```

第二行生成的目录必须尚不存在。第三行另在临时目录构建并核对，支持通过 `URG_BIN` 指定其他 CLI。设置 `URG_CHECKS_JSON` 为生成的 `checks.json` 路径后，最后一行还会对照实际目录检查菜单是否有遗漏。定位网格的跨平台一致性见[核对网格](../../tests/player-checks/README.md#核对网格)。校准信号的独立解码检查和再生成见[工具说明](../../tests/player-checks/README.md#重新生成音轨)。

[可选的外部解析复测](../compatibility/player-probes.md#在本地复测)直接使用 Phira 加载 PEZ，并用 MajSimai 的严格与宽松模式读取圆环式谱面。Linux 还可用 Xvfb 在[虚拟屏幕上复测音符位置](../compatibility/player-probes.md#可选的图形复测)。上方的常规测试不需要这些依赖。

## 更新 URC Schema

修改 `crates/urc` 或 `crates/core` 中会序列化的类型后，重新生成 Schema 并检查差异：

```bash
URG_UPDATE_SCHEMA=1 cargo test -p urg-tests --test schema
git diff schemas/
```

不更新时，`cargo test` 会因 Schema 与模型不一致而失败。同一测试还用 Schema 检查六个格式的样谱读入后的文档，以及它们按三种非严格策略转换到两种玩法后的结果。

编辑步骤的 Schema `schemas/editor/edits.schema.json` 描述 `urg-editor` 的 `Edit` 列表，即 WebAssembly 库 `chart.edit` 接受的 JSON。它内嵌了 URC 的音符、判定线等定义，所以修改 `Edit` 或 URC 模型后都要重新生成：

```bash
URG_UPDATE_SCHEMA=1 cargo test -p urg-tests --test edit_schema
```

`.urs` 资源包说明的 Schema `schemas/urs/pack-1.schema.json` 和插件清单的 Schema `schemas/urp/plugin.schema.json` 分别由 `urg-resources` 和 `urg-plugin` 的 `schema` 功能生成（D213），规范正文见 [URS 1](../specifications/urs/README.md) 和 [URP](../specifications/urp/README.md)。测试还检查两份 Schema 接受读取器能读的说明、拒绝读取器拒绝的说明。修改 `urs::Description`、主题或 `package::Description` 后重新生成：

```bash
URG_UPDATE_SCHEMA=1 cargo test -p urg-tests --test pack_schemas
```

## 健壮性测试

`tests/tests/robustness.rs` 用固定种子随机损坏样谱，默认每种格式 1500 轮。可以用环境变量加大轮数或复现单个种子：

```bash
URG_FUZZ_ROUNDS=40000 cargo test -p urg-tests --test robustness
URG_FUZZ_SEED=520 URG_FUZZ_TRACE=1 cargo test -p urg-tests --test robustness -- --nocapture
```

主 CI 在 Linux 上用稳定版 Rust 编译检查独立的模糊测试工作区。改动基础库 API 时，在仓库根目录用以下命令检查全部调用方。这个步骤不运行模糊测试。

```bash
cargo check --manifest-path fuzz/Cargo.toml --all-targets --locked
```

长时间模糊测试在 `fuzz/` 中，用 `cargo-fuzz` 和 nightly 工具链运行，不属于主工作区。目标有 `simai`、`rpe`、`pec`、`pgr`、`pbc`、`ma2`、`urc`（URC JSON，额外检查保留未知字段后写出的文档可读，读回再保存逐字节不变）、`pez_info`（Phira 谱面包的信息文件）和 `packages`（`.urc`、`.pez` 和 `.adx` 压缩包），每个都走完读取、校验、概要、曲库卡片、谱面分析（含音符分组和闪烁检测）、导出和按四种策略的双向转换，转换结果与原文档比较差异，再写成 Simai、MA2、RPE、PEC、官方谱面和 PBC。除了崩溃、卡死和耗尽内存，写出的文件读不回来也算缺陷：读取得到的文档按原格式写出后，以及通过校验的文档转换后写成各格式后，都必须能用同一格式再读取。每种格式还要求写出的结果稳定：第一次写出可以取整或规范化，把读回的文档再写一次、读回后再写第三次，第二次和第三次的文件必须相同，存浮点数的官方谱面和 PBC 也不例外（D384–D387）。另有 `judges` 目标：输入在第一个零字节前是 Simai 谱面，之后每两个字节是一次按键（键号、按下或松开、与上一次的间隔），用随机选择的倍率、Touch 和 Slide 方案及判定模式对原谱运行圆环式按键判定、对转换成判定线的谱面运行全屏按键判定，要求每个部分恰好判定一次、额外在输入之间更新判定也不改变结果。`logs` 目标对任意文字做日志脱敏（第一行是要隐藏的名字），要求不崩溃、名字不再出现、再脱敏一次结果不变。`text` 目标把任意文字当作富文本标记和 LRC 歌词读取，要求字号倍数不超出范围、转义后的文字读回不变且没有标记、歌词按时间排序、任何时刻点亮的字符数不超过这一行（D212）。`bundles` 目标把任意输入当作插件包、`.urs` 资源包和 `.urt` 模板包（D214）读取并检查，读到的资源包和模板说明必须能重新写出并读回（D212）。`expressions` 目标把任意文字当作缓动表达式（D224），要求任何变量下的值都是有限数或没有值、不依赖游玩的表达式在不同游玩状态下取值相同、经 JSON 读回后文字和解析结果不变，用它的事件拆成线性事件后不再含表达式。`audio` 目标把输入当作声音（前两个字节是声道数，接着四个字节是采样率，其余是 32 位浮点采样，可以不是数），要求波形和响度、频段、起始强度都是有限数且在范围内；同样的字节再选出一串效果，能建立的效果链处理 -1 到 1 的采样后仍是有限数（D224）。`shaders` 目标把任意输入当作 Phira 谱面包里的着色器检查，要求不崩溃，通过检查的着色器参数不超过 29 个、两端文本以正确的版本行开头、每个循环都带次数保护，同一输入两次结果相同（D805）。`videos` 目标把任意输入当作 MP4 和 WebM 文件读取时长、剪辑表和画面时间，要求不崩溃，读出的时间都是有限数（没有终点时为无穷大）、画面时间严格递增且早于终点，替换字节和 AAC 修正不越出文件，音频剪辑落在解码器报告的帧数之内；工作流先用 FFmpeg 生成四个小视频作种子（D824）。GitHub 上的 Fuzz 工作流每周一运行，也可以手动运行并指定时长；发现崩溃时，输入作为构件上传。本地运行：

```bash
cd fuzz
cargo +nightly fuzz run simai -- -max_total_time=60
```

## 性能基准

`tests/benches/pipeline.rs` 用 `criterion` 测量 Simai、RPE、PEC、官方谱面和 PBC 的读写、两个方向的转换，URC JSON 的序列化、读取、带诊断读取（`parse_diagnostics`）、含未知字段时的带诊断读取（`parse_unknown`）和校验，以及用两种按键判定游玩整张谱面（`judge` 组：每帧按下一个键，八个键轮流，圆环式用原谱键位的 Touch 和 Slide 方案）。谱面是生成的：Simai 谱面每小节 16 个音符，含 Tap、双押、Hold、多种 Slide、Touch、绝赞和 EX，每 8 小节变一次 BPM；另有一张 RPE 谱面，两条判定线每拍都移动、旋转和变速，第二条跟随第一条。谱面分 20 和 200 小节两种长度。`slide_areas` 另用一圈和十圈的连续圆弧，检查判定区采样在路径顶点数和采样数同时增大时的开销。结果只用来比较同一台机器上的不同提交，不代表真实谱面或目标设备。

保调基准 `stretch` 使用左右声道频率不同的合成立体声，每次输出一秒 48 kHz 音频。48 kHz 输入分别测 0.5 和 1.5 倍速，44.1 kHz 输入测 0.75 倍速，同时包含重采样。计时不含设备、解码和音源合成。同一份输入分别测量单帧调用和以 `render_` 开头的整段输出。

```bash
cargo bench -p urg-tests --bench pipeline
# 只运行名字里含 convert 的项
cargo bench -p urg-tests --bench pipeline -- convert
```

两种谱面长度相差十倍，耗时也应大致相差十倍。明显多于十倍时，说明某一步的耗时随谱面变长而成倍增加，应当找出原因。CI 不测量耗时，只在 Linux 上用 `cargo test -p urg-tests --bench pipeline` 把每项运行一次，确认生成的谱面仍能读写、转换和判定，并运行音频保调。

### 桌面曲库检索

按[桌面音频](#m3-桌面音频)准备编译依赖，在工作区根目录运行。不打开窗口或音频设备。

```bash
cargo test --locked -p urg-client --features desktop --bench library
cargo bench --locked -p urg-client --features desktop --bench library
```

[基准](../../apps/client/benches/library.rs)用内置 ADX 的元数据生成 10,000 张卡片，混合一项与五项难度。单独计初次排序和搜索文本索引的构建时间。`text-index` 使用英文标题，`text-index-mixed` 在同一批曲名后追加中文和半角片假名，并先用平假名检索核对命中。再比较每次完整检索与复用已有排序和文本索引的查询，分全部命中、命中一项、无结果三种情形。第一条命令只执行正确性检查，第二条命令使用 Criterion 计时。速度不作为 CI 的通过条件。测量范围见[记录](m3-review.md#桌面曲库检索)。

### 桌面混音

按[桌面音频](#m3-桌面音频)准备编译依赖。在工作区根目录运行以下命令，无需打开音频设备。

```bash
cargo test --locked -p urg-client --features desktop --bench mixer
cargo bench --locked -p urg-client --features desktop --bench mixer
```

第一条用测试模式逐项检查，第二条用 Criterion 计时。使用[连续播放样例](../../apps/client/tests/playback.json)和内置《Unary》ADX 的实际音乐，输出 44,100 Hz 双声道。首块每次从新的播放游标开始，包含定位和首次解码。四种加载方式各自预热一圈，随后每次测完整一圈。整曲预载在计时前完成。对比耗时时请使用同一设备和编译设置，另记系统负载，见[初测记录](m3-review.md#桌面混音基准)。

## 工作区结构

| 包 | 路径 | 作用 |
| --- | --- | --- |
| `urg-archive` | `crates/archive` | 包内相对路径、分隔符和跨平台文件名冲突检查，仅依赖标准库 |
| `urg-core` | `crates/core` | 精确有理数、BPM 与时间换算、诊断信息 |
| `urg-urc` | `crates/urc` | URC 数据模型、校验、JSON 序列化、`.urc` 打包与解包、打包时内嵌或保留引用与缺失资源的处理、格式适配器接口、作品授权与署名清单 |
| `urg-format-simai` | `crates/formats/simai` | Simai（`maidata.txt`）读写 |
| `urg-format-ma2` | `crates/formats/ma2` | maimai MA2（`.ma2`）读写 |
| `urg-format-rpe` | `crates/formats/rpe` | Re:PhiEdit（RPE JSON）读写 |
| `urg-format-pec` | `crates/formats/pec` | PhiEdit（PEC）读写 |
| `urg-format-pgr` | `crates/formats/pgr` | Phigros 官方 JSON 读写 |
| `urg-format-pbc` | `crates/formats/pbc` | Phira 二进制谱面（PBC）读写 |
| `urg-format-pez` | `crates/formats/pez` | Phira 谱面包（`.pez`）的信息文件与包内谱面读写 |
| `urg-format-adx` | `crates/formats/adx` | AstroDX 谱面包（`.adx`）的关卡文件夹读写 |
| `urg-converter` | `crates/converter` | 圆环式与判定线玩法互转，生成可定位的转换报告 |
| `urg-editor` | `crates/editor` | 按 ID 编辑谱面，整个工程共用的撤销与重做历史，自动保存、备份轮换与恢复，压力测试谱生成，跨玩法属性同步，版本对比，跨难度复制与粘贴，其他难度的叠加参考，操作历史的跳转、大小上限与关闭后保留，节拍网格吸附，试播与试玩后恢复工作台，带参数的演出模板，由基础交互组成的音符模板 |
| `urg-playback` | `crates/playback` | 播放、暂停、定位、倍率和 A–B 循环，按秒、拍、小节或帧移动，查找某段时间内的音符，性能监视器的帧率统计，基准测试报告的保存与对比，供音效提示跟随的音符与动画时刻 |
| `urg-analyzer` | `crates/analyzer` | 谱面分析：音符密度、多押、长音符、节奏和变速，汇总为难度雷达 |
| `urg-renderer` | `crates/renderer` | 图形渲染：判定线谱面在某一时刻每条判定线与每个音符的位置、角度、宽度、不透明度和 Hold 长度 |
| `urg-video` | `crates/video` | 视频播放策略：背景视频在歌曲时间轴上的位置、固定帧率取样、循环与结束，以及解码帧显示、等待、丢弃或重新定位的规则 |
| `urg-video-system` | `crates/video-system` | 系统自带的视频解码器：Windows 的 Media Foundation、macOS 的 AVFoundation 和运行时加载的 Linux GStreamer，统一为打开、定位和逐帧读取 RGBA 图像（[D833](../decisions/801-900.md#d833)）。工作区里只有这个包允许 `unsafe`，每处都写明为何安全 |
| `urg-plugin` | `crates/plugin` | 插件系统：读取插件包与文件夹、插件包清单、需要单独授予的权限、依赖版本检查与加载顺序、更新检查、版本锁定与回退 |
| `urg-protocol` | `crates/protocol` | 网络协议与共享数据类型：外部制谱器实时预览的消息、协议版本协商与按权限授权，分享链接的网页与客户端地址，谱面可见性与审核规则，在线曲库的搜索与服务器能力，授权提示的处理与争议流程 |
| `urg-network` | `crates/network` | 网络客户端：每个本地档案的服务器与账号、启动时的登录、默认服务器和成绩上传目标 |
| `urg-audio` | `crates/audio` | 音频策略：按用途和长度选择完整解码、流式解码或分块缓存，循环区间需要的块，变速保调、音高随速度或单独升降时引擎要做的处理，输出设备的选择和每个设备各自的设置与校准，按键音与正解音何时开始和停止，制谱工作台的多轨混音，滤波、回声与混响，波形、短时响度、[整曲综合响度与采样峰值](../decisions/901-1000.md#d931)、频段与起音分析，按拍、按音符或其他时刻触发的音效 |
| `urg-input` | `crates/input` | 键盘绑定：预设、检查，并把按键事件换成游戏动作；按场景的界面快捷键与手势及其冲突检查；键盘与手柄的焦点导航，控件语义标签与触控尺寸检查 |
| `urg-library` | `crates/library` | 曲库：谱包卡片、文字搜索、筛选、排序和随机选曲，四种视图的布局、虚拟列表与返回位置，批量操作的多选，谱面标识与成绩关联，从其他播放器迁移的共用规则 |
| `urg-logging` | `crates/logging` | 运行日志：级别、筛选、隐藏用户名和密钥、崩溃与诊断报告的预览删减和导出、日志与报告的保留期限、使用情况统计的同意与内容检查、反馈草稿与附件可见性 |
| `urg-resources` | `crates/resources` | 资源与皮肤：按组件混用资源包的预设、按谱面和玩法指定预设、谱面优先、玩家优先或按组件选择的资源优先级；音符配色的对比度与色觉检查、色盲友好配色；应用主题与曲绘取色；读写 `.urs` 资源包与皮肤编辑器的编辑、撤销和组件拖放；读取 Phira 资源包；跨玩法皮肤转换的部分匹配与 Sprite Sheet 布局 |
| `urg-platform` | `crates/platform` | 平台适配：兼容模式与设备不支持时的自动回退，切到后台和来电时暂停、保存与降帧，纯离线模式与非必要联网功能的开关，画质预设、帧率上限与垂直同步，“减少视觉刺激”开关与其他无障碍设置（含操作辅助），界面语言的选择与回退，启动时打开的页面，更新渠道、更新检查与回退列表 |
| `urg-storage` | `crates/storage` | 本地数据存储：规划完整和增量的离线备份，以及全部或部分恢复；缓存的自动释放、失效与按类别清理；数据、缓存、录像和备份目录与便携模式；发现异常退出和启动失败，安全模式；移出曲库与删除文件时删除、保留哪些文件以及需要哪些确认；云同步的目标、类别、时机和逐项比对 |
| `urg-ui` | `crates/ui` | 界面文字：富文本标记的解析与样式，LRC 歌词的逐字时间与按进度点亮，逐字选择字体的回退顺序与网页端字体子集 |
| `urg-gameplay` | `crates/gameplay` | 判定与计分：下落式全屏按键模式，按输入时间戳判定，与更新频率无关；圆环式的评价、计分与原谱键位模式的按键判定；结算时保存成绩、回放和录像的规则；导入 MajdataPlay 的成绩备份；详情页的历史成绩与进步曲线；复合音符各阶段的结果合成；响应游玩的动画所读的连击、命中、Miss 与音乐状态 |
| `urg-wasm` | `crates/wasm` | 供网页调用的 WebAssembly 谱面处理库，见[接口说明](../architecture/wasm.md) |
| `urg-cli` | `apps/cli` | 命令行工具 `urg` |
| `urg-client` | `apps/client` | M3 播放器与图形化转换工具，见[构建方法](#m3-网页播放器) |
| `urg-tests` | `tests` | 跨包集成测试、Schema 一致性和健壮性测试；手写的 CC0 样例在 `tests/samples` |

## 命令行工具速查

```bash
urg info <输入>                       # 谱面概要
urg validate <输入>                   # 列出全部问题，有错误时退出码为 1
urg diff <输入A> <输入B>              # 列出两张谱面的差异，有差异时退出码为 1
urg diff before.json after.pez --timing lines --as-written --tolerance-ms 0.5  # 按判定时间检查成品
urg import <输入> -o song.urc         # 任意格式转为 URC
urg export song.urc --to simai -o out/  # URC 按原玩法导出
urg convert <输入> --to rpe -o out/ --report report.json  # 跨格式、跨玩法转换
urg convert <输入> --to simai -o out/ --strategy strict   # 有近似或丢失即停止
urg convert <输入> --to urc --playfield ring -o out.urc   # URC 里同时保留源玩法与转换结果
urg pack folder/ -o song.urc
urg pack folder/ -o song.urc --keep-out --embed music  # 授权不允许再分发的资源留在包外（D201）
urg unpack song.urc -o folder/
urg stress --chord 3 --notes-per-second 40 -o stress.urc  # 程序生成的压力测试谱（D137）
urg convert - --to rpe -o - < maidata.txt > chart.json  # 标准输入输出
urg completions bash                  # 输出 Shell 补全脚本
urg batch pack songs/ -o archives/     # 把找到的每个 URC 文件夹打包
urg batch unpack 'archives/*.urc' -o folders/  # 通配符由 urg 展开时需加引号
urg convert <输入> --to simai -o out/ --config urg.toml --preset phira  # 使用配置文件中的预设
```

`<输入>` 可以是 `.urc` 文件、含 `urc.json` 的文件夹、含 `maidata.txt` 的文件夹、`maidata.txt` 或 RPE 的 `.json` 文件。输入写成 `-` 时读标准输入，`-o -` 写标准输出。加 `--json` 时结果以 JSON 输出到标准输出，诊断信息仍然完整。退出码 0 为成功，1 为出错，2 为参数有误。

## 提交前检查

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
git diff --cached --check
```

## 发布 CLI

[主 CI](../../.github/workflows/ci.yml) 在 Apple Silicon 上原生运行 macOS 测试。[发布工作流](../../.github/workflows/release.yml) 使用 [GitHub 托管的 Intel Mac](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) 构建 x64 包和交叉编译 arm64 包，分散两条工作流的排队压力。上传前从每个压缩包中读出 `urg`，用 `lipo` 核对可执行文件的架构与目标是否一致。此项检查不运行程序。

macOS 发布任务安装与当前 Rust 工具链配套的 `llvm-tools-preview`。如果编译日志显示 `rust-objcopy` 找不到 `libLLVM.dylib`，链接后的程序可能残留本机路径。补齐该工具链的 LLVM 组件，换用新的目标目录重新构建，以免复用清理调试信息失败的程序。路径检查仍失败时，继续检查程序和许可文件，不要发布该包。

`.github/workflows/release.yml` 为以下目标构建预编译的 `urg`：`x86_64` 与 `aarch64` 的 `unknown-linux-musl`（静态链接，不依赖系统 glibc 版本）、`pc-windows-msvc` 和 `apple-darwin`。每个压缩包含程序、`LICENSE-MIT.txt`、`LICENSE-APACHE.txt`、`README.txt`，以及用 `cargo-about` 按 `about.toml` 生成的 `THIRD-PARTY-LICENSES.html`（编译进程序的每个依赖的许可证）。打包入口 `apps/cli/release/package.sh` 调用仅使用 Python 标准库的 `package.py`。打包脚本直接用锁定的依赖编译指定目标，读取 Cargo 报告的目标目录，逐个读取上述五个文件并验证归档内的路径、类型、权限和字节。归档校验通过后，先备份并替换包内 CLI 的 SHA-256 摘要，再替换压缩包。第二步出错时会尝试恢复原摘要。两个文件无法一次原子替换，若被强制中断、发生并发写入或提示回滚失败，请重建并再次核对（D431）。构建工作流只上传指定归档和对应摘要。摘要有助于判断文件是否相同，无法代替代码签名或恶意软件分析。

CLI 和单文件网页共用 [构建路径映射](../../tools/release_paths.py)。脚本保留已有的 Rust 编译选项，并为用户目录、工作区、Cargo 缓存、工具链和目标目录附加 `--remap-path-prefix`。打包前在未压缩内容中检查这些目录的常见 UTF-8 和 UTF-16LE 写法。发现残留时停止并保留旧包。检查范围限于这些已知路径，不能保证找出所有个人信息。平时直接用 Cargo 构建不启用这组映射。

以下命令在 macOS arm64 的干净副本中用 Rust 1.100.1、cargo-about 0.9.3 和 Python 3.9.6 验证过。第一行的打包测试只需要 Python 3，Windows 上也用 Python 3.14.3 验证过，覆盖 ZIP 和 tar.gz 两种归档。

```bash
python3 -B apps/cli/release/test_package.py
apps/cli/release/package.sh aarch64-apple-darwin
```

Windows x64 上也可以从仓库根目录直接运行 Python 入口。以下命令已在干净副本中验证。

```powershell
python -B apps/cli/release/package.py x86_64-pc-windows-msvc
```

Linux x86_64 的静态包需要 Rust 的 `x86_64-unknown-linux-musl` 目标和 musl C 工具链。以下命令已在 WSL Ubuntu 26.04 的干净副本用 Rust 1.100.1、musl 1.2.5、`rust-lld`、cargo-about 0.9.3 和 Python 3.14.4 验证。解出程序后用 `readelf` 检查，无动态加载器和动态库依赖，已跑通[播放器核对包](../compatibility/player-checks.md)。

```bash
apps/cli/release/package.sh x86_64-unknown-linux-musl
```

归档和单个目标的程序摘要写入 `dist/`。测试使用模拟数据，不执行受测程序。实际构建需安装目标平台的 Rust 工具链和 `cargo-about`。

推送打包脚本改动到 `main` 或手动运行默认设置时只构建、验证和上传 Actions 构件。工作流在对应架构的运行器上逐项核对归档成员的普通文件类型、权限和名称唯一性。它只读出约定路径下的非空程序，核对程序摘要和版本，再实际读取和校验《Unary》的两个包。Windows 和 macOS 的 ARM64 程序在各自的 ARM64 运行器上单独运行。公开仓库的 Actions 构件与 Release 草稿的可见范围不同，构件中只能包含可公开的项目文件。

按[版本管理与兼容策略](../../VISION.md#版本管理与兼容策略)核对组件版本和对应提交的 CI。以下两种方式任选其一，均只创建标为预发布的草稿。

- **CLI 和开发包**。在 [Release CLI](https://github.com/urntt/universal-rhythm-game/actions/workflows/release.yml) 选择 Run workflow、`main`，勾选 `Prepare a draft with CLI and SDKs from main`。工作流从 `urg-cli` 读取版本，以本次提交为目标，无需先推送公开标签。附加的 `urg-rust.tar.gz` 和 `urg-wasm.tgz` 分别通过独立项目验证，不向 crates.io 或 npm 上架。检查[说明模板](../../apps/cli/release/preview.md)是否仍适用。
- **只发 CLI**。推送公开标签 `cli-v<版本号>`。标签与 `urg-cli` 的版本号不一致时工作流失败。

工作流生成归档清单 `SHA256SUMS` 与程序清单 `PROGRAMS.sha256`，上传后比对 GitHub 记录的每个附件摘要。已有同标签草稿或发布时会中止，避免覆盖人工编辑。若上传或检查失败，请先查看已有草稿。维护者核对附件和说明后再决定是否手动发布。正式版需使用无预发布后缀的版本号，并在发布时取消 GitHub 的预发布标记，否则 `urg check-update --channel stable` 会跳过它。
