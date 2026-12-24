## M2 工具链预览版

用 `urg` 在本机检查谱包、转换圆环式与下落式谱面，或导出任意时刻的 SVG 预览。此版本面向谱师和开发者，可游玩的客户端仍在开发计划中。

| 想做什么 | 下载哪个文件 |
| --- | --- |
| 在 Windows 上运行 | `pc-windows-msvc.zip` 结尾的包 |
| 在 macOS 上运行 | `apple-darwin.tar.gz` 结尾的包 |
| 在 Linux 上运行 | `unknown-linux-musl.tar.gz` 结尾的包 |
| 在 Rust 中调用 | `urg-rust.tar.gz`，内含库源码和独立示例 |
| 在浏览器或 Node.js 中调用 | `urg-wasm.tgz`，内含 WebAssembly、ES 模块和 TypeScript 声明 |

Intel 或 AMD 处理器选 `x86_64`，Apple 芯片或其他 ARM64 设备选 `aarch64`。先用 `SHA256SUMS` 校验下载文件，再用 `PROGRAMS.sha256` 核对解压出的程序。macOS 程序尚未公证。两个开发包都从本地文件安装。

解压后运行 `urg --help`。可以下载 [《Unary》](https://github.com/urntt/universal-rhythm-game/tree/main/assets/songs/unary)，用 `urg info Unary.adx --as-written` 查看五张圆环谱，用 `urg validate Unary.pez --as-written` 检查下落谱。

跨玩法转换可能改变手法或演出。请保留原谱，用 `--report report.html` 逐项检查差异。若旧转换包中有悬停的假 Drag，请从原谱重新导出。

[用户手册](https://github.com/urntt/universal-rhythm-game/blob/main/docs/user-guide.md#中文) · [格式兼容性](https://github.com/urntt/universal-rhythm-game/tree/main/docs/compatibility)

## M2 toolchain preview

Use `urg` locally to validate chart packages, convert between ring and falling playfields, or export an SVG preview at a chosen time. This preview is for chart authors and developers. The playable client is planned for a later milestone.

Choose the Windows `pc-windows-msvc.zip`, macOS `apple-darwin.tar.gz` or Linux `unknown-linux-musl.tar.gz` build. Select `x86_64` for Intel or AMD and `aarch64` for Apple silicon or other ARM64 devices. Check downloads against `SHA256SUMS` and the extracted executable against `PROGRAMS.sha256`. The macOS builds are not notarized.

For local development, `urg-rust.tar.gz` includes library sources and a standalone example. The `urg-wasm.tgz` package includes WebAssembly, ES modules and TypeScript declarations for browsers and Node.js.

Run `urg --help` to get started. Try [Unary](https://github.com/urntt/universal-rhythm-game/tree/main/assets/songs/unary) with `urg info Unary.adx --as-written` to list five ring charts or `urg validate Unary.pez --as-written` to check the falling chart.

Conversions may change gestures and visual effects. Keep the original and use `--report report.html` to inspect differences. If decorative Drags linger in an older export, convert the original again.

[User guide](https://github.com/urntt/universal-rhythm-game/blob/main/docs/user-guide.md#english) · [Compatibility](https://github.com/urntt/universal-rhythm-game/tree/main/docs/compatibility)
