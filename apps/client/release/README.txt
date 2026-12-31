Universal Rhythm Game · 桌面播放器
本地验证构建

完整解压后，在 Windows 打开 urg-player.exe，在 macOS 打开 Universal Rhythm Game.app，
在 Linux 终端运行 ./urg-player。请使用本机编译的版本。此测试包未做公开发行签名或公证。
若系统阻止启动，请从源码构建，保留原有系统防护。

打开曲库即可离线试听 urntt 的《Unary》。也可拖入自己的谱包，或用转换页预览和导出。
音频和曲绘随播放器提供。背景视频优先用另行安装的 FFmpeg，本包不含 FFmpeg；没有时用系统自带的解码器，
Linux 上需要 GStreamer 及其解码插件。
Linux 版需要与构建环境兼容的 glibc、ALSA、桌面环境和图形驱动。使用 X11 时还需要 libxkbcommon-x11。
选择本地文件还需可用的桌面门户。

在终端运行 urg-player --self-check 可核对内置音频、谱面、画面数据和转换结果。
如需试用且不读写个人资料，可用 --temporary。遇到图形问题可尝试 --safe-mode。
macOS 的可执行文件在应用包的 Contents/MacOS 内，资源在 Contents/Resources 内。

SOURCES.txt 记录源码信息。客户端采用 GPL-3.0-or-later，共享库采用 MIT 或 Apache-2.0。
许可全文见 LICENSES，第三方许可见 THIRD-PARTY-NOTICES.txt。本说明采用 CC BY 4.0。
内置 URG Interface 字体子集采用 SIL OFL 1.1，详见 fonts/NOTICE.txt。其他文字可使用系统字体。
《Unary》的音乐与两张曲绘采用 CC BY-SA 4.0，谱面数据采用 CC0 1.0。
音乐采样、原作者和授权细节见 Unary/CREDITS.md，转发作品时请保留这些信息。

Universal Rhythm Game · Desktop player
Local verification build

Extract the full archive. Open urg-player.exe on Windows or Universal Rhythm Game.app on macOS.
On Linux, run ./urg-player in a terminal. Use a native build. This test package has no distribution
signature or notarization. If your OS blocks it, build from source and keep system protections enabled.

Open the library to play Unary by urntt offline. Drop your own charts into the window or open the
converter to preview and export them. The player includes the music and cover art. Video backgrounds
use a separately installed FFmpeg first; this archive does not include it. Without FFmpeg the player uses
the system's own decoder, which on Linux needs GStreamer and its decoder plugins.
On Linux, use a compatible glibc, ALSA, desktop environment and graphics drivers. X11 needs libxkbcommon-x11.
File pickers also need a desktop portal.

Run urg-player --self-check from a terminal to check the built-in music, charts, scene data and exports.
Use --temporary to try the player without reading or writing a profile. Try --safe-mode for graphics issues.
On macOS the executable is under Contents/MacOS and the resources are under Contents/Resources in the app.

See SOURCES.txt for source information. The client uses GPL-3.0-or-later. Shared libraries use MIT
or Apache-2.0. See LICENSES and THIRD-PARTY-NOTICES.txt for full terms. This guide uses CC BY 4.0.
The URG Interface font subset uses SIL OFL 1.1. See fonts/NOTICE.txt. System fonts can supply other glyphs.
The music and both covers for Unary use CC BY-SA 4.0. The chart data uses CC0 1.0.
Keep the authorship, sample credits and licenses in Unary/CREDITS.md with the work.

© 2026 Universal Rhythm Game contributors · https://github.com/urntt/universal-rhythm-game
