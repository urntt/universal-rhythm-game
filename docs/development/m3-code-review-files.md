# M3 代码审查：逐文件检查

本页是 [M3 代码审查](m3-code-review.md)的附录，逐个列出 `feat/player` 相对 `main` 新增或改动的非测试源文件（Rust 和网页脚本，共 245 个），写明每个文件按什么检查、结果如何。这一轮是按下面的几类写法用脚本搜索、再人工看每处命中和附近几行，没有把每个文件从头读完，也没有看逻辑、边界情况和两端是否一致；这些由[第三轮通读](m3-code-review-reading.md)补上。审查时间为 2026-12-31，以提交 `21a56c17` 为准。

## 检查方法

每个文件先用脚本按下面的项目查找，再人工阅读每一处命中，判断是否需要修改。表中“新增行”是相对 `main` 增加的行数，“类别”决定除通用项目外还看什么。

- **通用（Rust）。** `expect`、`panic!`、`unreachable!` 的前提是否在调用前检查过；用 `let _ =` 或 `.ok();` 丢弃的结果是否确实可以忽略；按长度预分配内存时，长度是否来自已经读入的数据而不是文件声明的数字；用 `as usize` 做下标时范围是否受限。
- **不可信输入。** 谱面、谱面包、视频容器、备份和曲库文件的读取：越界读取、长度字段、嵌套和数量上限，以及是否有模糊测试目标覆盖（`fuzz/fuzz_targets`）。
- **线程或子进程。** 每个线程和 FFmpeg 子进程在释放时如何结束与回收，锁中毒时如何处理，通道断开后是否退出。
- **绘制。** GPU 资源和画面缓冲的大小上限、释放时机。
- **界面。** 只检查通用项目；交互行为由窗口测试覆盖。
- **网页端脚本。** 是否用 `innerHTML`、`insertAdjacentHTML`、`eval` 或 `new Function`，是否有空的 `catch`。

这次人工阅读所有命中后没有发现需要修改的地方。审查中发现并修复的问题记在[主页面](m3-code-review.md#发现并修复的问题)。

## 桌面端（`apps/client/src/desktop`）

| 文件 | 新增行 | 类别 | 检查结果 |
| --- | ---: | --- | --- |
| `apps/client/src/desktop/backups.rs` | 377 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/backups/io.rs` | 298 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/backups/settings.rs` | 241 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/calibrate.rs` | 390 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/convert.rs` | 468 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果、全选文字的返回值）；线程都有结束和回收方式 |
| `apps/client/src/desktop/convert/files.rs` | 107 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/convert/form.rs` | 262 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/convert/labels.rs` | 162 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/database.rs` | 58 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/diagnostics.rs` | 474 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/diagnostics/fault.rs` | 82 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；取不到锁时不附调用栈（在崩溃处理中） |
| `apps/client/src/desktop/diagnostics/input.rs` | 148 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果、全选文字的返回值） |
| `apps/client/src/desktop/diagnostics/recorder.rs` | 181 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果）；预分配都按已读入的集合或常量；线程都有结束和回收方式 |
| `apps/client/src/desktop/diagnostics/store.rs` | 259 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/draw.rs` | 680 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/editor.rs` | 154 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/font.rs` | 487 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/gpu.rs` | 803 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（接收端已退出的通道）；预分配都按已读入的集合或常量 |
| `apps/client/src/desktop/gpu/choice.rs` | 388 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/gpu/recovery.rs` | 110 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/gpu/sync.rs` | 70 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/gpu/timing.rs` | 155 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/icon.rs` | 187 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/keys.rs` | 135 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/library.rs` | 351 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/library/browse.rs` | 178 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/library/jobs.rs` | 249 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/library/store.rs` | 405 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/main.rs` | 182 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/model.rs` | 2249 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（预取视频帧）；预分配都按已读入的集合或常量 |
| `apps/client/src/desktop/model/layout.rs` | 422 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/model/loading.rs` | 106 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/model/memory.rs` | 103 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；线程都有结束和回收方式 |
| `apps/client/src/desktop/model/menu.rs` | 286 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/model/monitor.rs` | 139 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/model/recovery.rs` | 335 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/model/speed.rs` | 237 | 逻辑 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；3 处有意忽略的结果（全选文字的返回值） |
| `apps/client/src/desktop/movie.rs` | 590 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（释放时结束线程或进程）；线程都有结束和回收方式；锁中毒时取回内容继续 |
| `apps/client/src/desktop/movie/cache.rs` | 283 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/movie/decoder.rs` | 256 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/movie/ffmpeg.rs` | 522 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；3 处有意忽略的结果（释放时结束线程或进程）；预分配都按已读入的集合或常量；线程都有结束和回收方式；外部程序参数逐项传入；下标来自枚举或已限定的范围 |
| `apps/client/src/desktop/outputs.rs` | 470 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/outputs/check.rs` | 146 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/outputs/probe.rs` | 203 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/preedit.rs` | 87 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/preedit/line.rs` | 147 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/profile.rs` | 415 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果）；线程都有结束和回收方式 |
| `apps/client/src/desktop/profile/devices.rs` | 108 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/profile/offsets.rs` | 81 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/reading.rs` | 127 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/scene.rs` | 341 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/screen.rs` | 471 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!`；下标来自枚举或已限定的范围 |
| `apps/client/src/desktop/self_check.rs` | 197 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；只锁标准输入输出 |
| `apps/client/src/desktop/song.rs` | 678 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（接收端已退出的通道）；预分配都按已读入的集合或常量；线程都有结束和回收方式 |
| `apps/client/src/desktop/song/artwork.rs` | 141 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/startup.rs` | 227 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/startup/prompt.rs` | 64 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui.rs` | 606 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!`；下标来自枚举或已限定的范围 |
| `apps/client/src/desktop/ui/backups.rs` | 397 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/calibration.rs` | 319 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/controls.rs` | 381 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/convert.rs` | 534 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/convert/result.rs` | 152 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/diagnostics.rs` | 620 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/library.rs` | 530 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `apps/client/src/desktop/ui/menu.rs` | 100 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/outputs.rs` | 219 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/pages.rs` | 400 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/player.rs` | 1018 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量；下标来自枚举或已限定的范围 |
| `apps/client/src/desktop/ui/player/compact.rs` | 262 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/shortcuts.rs` | 160 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/sync.rs` | 217 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/text.rs` | 40 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/ui/tuning.rs` | 342 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/window.rs` | 1309 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/window/finger.rs` | 98 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/window/logs.rs` | 38 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/window/text.rs` | 270 | 界面 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/desktop/worker.rs` | 108 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；2 处有意忽略的结果（接收端已退出的通道）；线程都有结束和回收方式 |

## 客户端共用部分（`apps/client/src`）

| 文件 | 新增行 | 类别 | 检查结果 |
| --- | ---: | --- | --- |
| `apps/client/src/attach.rs` | 119 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/device.rs` | 1761 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（接收端已退出的通道）；线程都有结束和回收方式 |
| `apps/client/src/audio/device/clock.rs` | 287 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/device/faders.rs` | 171 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/formats.rs` | 224 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `apps/client/src/audio/mixer.rs` | 682 | 逻辑 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证 |
| `apps/client/src/audio/mod.rs` | 16 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/routes.rs` | 321 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/track.rs` | 565 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/track/cache.rs` | 113 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/audio/track/recording.rs` | 314 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/backup.rs` | 270 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/backup/export.rs` | 197 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/backup/import.rs` | 176 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/backup/merge.rs` | 213 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `apps/client/src/backup/preferences.rs` | 131 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/calibration.rs` | 182 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/choices.rs` | 232 | 逻辑 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；下标来自枚举或已限定的范围 |
| `apps/client/src/diagnostics.rs` | 156 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（写入 `String`）；下标来自枚举或已限定的范围 |
| `apps/client/src/diagnostics/crash.rs` | 342 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/diagnostics/events.rs` | 98 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/diagnostics/reports.rs` | 128 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/exchange.rs` | 488 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/hud.rs` | 635 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；下标来自枚举或已限定的范围 |
| `apps/client/src/lib.rs` | 645 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/performance.rs` | 243 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/performance/sync.rs` | 187 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/screen.rs` | 237 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/stage/count.rs` | 102 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/stage/lines.rs` | 206 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/stage/mod.rs` | 325 | 绘制 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证 |
| `apps/client/src/stage/ring.rs` | 406 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/videos.rs` | 193 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/view.rs` | 487 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/web.rs` | 809 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果）；预分配都按已读入的集合或常量 |
| `apps/client/src/web/backups.rs` | 173 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/web/diagnostics.rs` | 189 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/src/web/transport.rs` | 99 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |

## 网页端脚本（`apps/client/web`）

| 文件 | 新增行 | 类别 | 检查结果 |
| --- | ---: | --- | --- |
| `apps/client/service-worker.js` | 266 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/aac.mjs` | 65 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/app.mjs` | 249 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/archives.mjs` | 239 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/backups.mjs` | 367 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/calibration.mjs` | 305 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/catalog.mjs` | 249 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/client.mjs` | 171 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/convert.mjs` | 425 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/database.mjs` | 276 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/diagnostics.mjs` | 381 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/draw.mjs` | 349 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/extra-videos.mjs` | 170 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/faults.mjs` | 68 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/fixed-layer.mjs` | 115 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/gpu-timer.mjs` | 44 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/hud-layout.mjs` | 429 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/install.mjs` | 102 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/journal.mjs` | 319 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/library.mjs` | 610 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/loop-audio.mjs` | 284 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/loop-pictures.mjs` | 159 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/media-clock.mjs` | 50 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/media.mjs` | 1661 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/monitor.mjs` | 132 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/mp3.mjs` | 114 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/offline.mjs` | 387 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/offsets.mjs` | 35 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/options.mjs` | 4 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/originals.mjs` | 153 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/pcm.mjs` | 234 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/player.mjs` | 1024 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/results.mjs` | 139 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/ring-layout.mjs` | 71 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/screen-effects.mjs` | 609 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/settings.mjs` | 805 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/site-storage.mjs` | 107 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/song-grid.mjs` | 198 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/speed.mjs` | 168 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/sync-readings.mjs` | 105 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/sync-view.mjs` | 133 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/timeline.mjs` | 301 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/tint.mjs` | 29 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/transfer.mjs` | 123 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/ui.mjs` | 378 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/video-sync.mjs` | 329 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/vorbis.mjs` | 141 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |
| `apps/client/web/worker.mjs` | 262 | 网页 | 没有 `innerHTML`、`eval`、`new Function`；没有空 `catch` |

## CLI（`apps/cli`）

| 文件 | 新增行 | 类别 | 检查结果 |
| --- | ---: | --- | --- |
| `apps/cli/src/batch.rs` | 7 | 逻辑 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；预分配都按已读入的集合或常量 |
| `apps/cli/src/diff.rs` | 1 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/cli/src/load.rs` | 242 | 不可信输入 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；1 处有意忽略的结果（有意转成 `Option` 的结果）；预分配都按已读入的集合或常量；只锁标准输入输出 |
| `apps/cli/src/main.rs` | 1 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；线程都有结束和回收方式 |
| `apps/cli/src/song.rs` | 8 | 线程或子进程 | 没有 `expect`、`panic!` 或 `unreachable!`；只锁标准输入输出 |

## 格式适配器（`crates/formats`）

| 文件 | 新增行 | 类别 | 检查结果 |
| --- | ---: | --- | --- |
| `crates/formats/adx/src/lib.rs` | 2 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/formats/ma2/src/write.rs` | 181 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；9 处有意忽略的结果（写入 `String`）；预分配都按已读入的集合或常量 |
| `crates/formats/pbc/src/decode.rs` | 3 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/formats/pbc/src/encode.rs` | 4 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/formats/pbc/src/lib.rs` | 26 | 不可信输入 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；预分配都按已读入的集合或常量 |
| `crates/formats/pbc/src/write.rs` | 131 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果） |
| `crates/formats/pec/src/lib.rs` | 34 | 不可信输入 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；预分配都按已读入的集合或常量；下标来自枚举或已限定的范围 |
| `crates/formats/pec/src/write.rs` | 594 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；11 处有意忽略的结果（写入 `String`） |
| `crates/formats/pez/src/extra.rs` | 630 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/formats/pez/src/extra/shader.rs` | 661 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/formats/pez/src/lib.rs` | 611 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/formats/pez/src/preroll.rs` | 48 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/formats/pgr/src/lib.rs` | 52 | 不可信输入 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；预分配都按已读入的集合或常量 |
| `crates/formats/pgr/src/write.rs` | 733 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/formats/rpe/src/lib.rs` | 361 | 不可信输入 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；预分配都按已读入的集合或常量 |
| `crates/formats/rpe/src/triples.rs` | 230 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/formats/simai/src/parse.rs` | 2 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |

## 其他基础库（`crates`）

| 文件 | 新增行 | 类别 | 检查结果 |
| --- | ---: | --- | --- |
| `crates/audio/src/analysis.rs` | 181 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/audio/src/lib.rs` | 2 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/audio/src/stretch.rs` | 681 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/converter/src/lib.rs` | 4 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/converter/src/presentation.rs` | 104 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/converter/src/presentation/pool.rs` | 107 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/converter/src/ring_to_lines.rs` | 83 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/converter/src/ring_to_lines/drags.rs` | 205 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/editor/src/clipboard.rs` | 2 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/editor/src/keyframes.rs` | 9 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/editor/src/retime.rs` | 1 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/gameplay/src/demo.rs` | 129 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/gameplay/src/falling.rs` | 80 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量；下标来自枚举或已限定的范围 |
| `crates/gameplay/src/falling/touch.rs` | 112 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/gameplay/src/lib.rs` | 18 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/gameplay/src/replay.rs` | 42 | 逻辑 | 2 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；预分配都按已读入的集合或常量 |
| `crates/gameplay/src/ring/keys.rs` | 123 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/gameplay/src/ring/touch.rs` | 47 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/library/src/lib.rs` | 100 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量；下标来自枚举或已限定的范围 |
| `crates/library/src/local.rs` | 335 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/logging/src/lib.rs` | 112 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/logging/src/retention.rs` | 11 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/playback/src/bookmarks.rs` | 20 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/playback/src/fingers.rs` | 16 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/playback/src/moments.rs` | 2 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/playback/src/monitor.rs` | 49 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/playback/src/notes.rs` | 4 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/playback/src/timeline.rs` | 447 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/playback/src/timing.rs` | 19 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/playback/src/transport.rs` | 165 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/renderer/src/batch.rs` | 242 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/renderer/src/lib.rs` | 36 | 绘制 | 3 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证 |
| `crates/renderer/src/lines.rs` | 222 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/renderer/src/lines/paint.rs` | 237 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/renderer/src/ring.rs` | 374 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/renderer/src/svg.rs` | 42 | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!`；25 处有意忽略的结果（写入 `String`）；预分配都按已读入的集合或常量；下标来自枚举或已限定的范围 |
| `crates/storage/src/backup.rs` | 107 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/storage/src/launch.rs` | 23 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/urc/src/adapter.rs` | 1 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/urc/src/animation.rs` | 97 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（有意转成 `Option` 的结果） |
| `crates/urc/src/animation/appearance.rs` | 176 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/urc/src/animation/intro.rs` | 150 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/urc/src/document.rs` | 15 | 逻辑 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证 |
| `crates/urc/src/geometry.rs` | 162 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/urc/src/geometry/timing.rs` | 149 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/urc/src/line.rs` | 9 | 逻辑 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/urc/src/package.rs` | 317 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；1 处有意忽略的结果（已改名的临时目录）；预分配都按已读入的集合或常量 |
| `crates/urc/src/source.rs` | 50 | 不可信输入 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证 |
| `crates/video/src/grid.rs` | 131 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/video/src/lib.rs` | 8 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/video/src/mp4.rs` | 412 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/video/src/mp4/aac.rs` | 107 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/video/src/mp4/video.rs` | 784 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/video/src/mp4/video/preview.rs` | 175 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!`；预分配都按已读入的集合或常量 |
| `crates/video/src/sync.rs` | 11 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/video/src/webm.rs` | 251 | 不可信输入 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `crates/wasm/src/bindings.rs` | 94 | 逻辑 | 1 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证 |
| `crates/wasm/src/lib.rs` | 179 | 逻辑 | 2 处 `expect` 或 `unreachable!`，前提已在调用前检查或由类型保证；1 处有意忽略的结果（有意转成 `Option` 的结果） |

## 之后的改动

`21a56c17` 之后到 `cc53447d` 的改动（[D825](../decisions/801-900.md#d825) 至 [D827](../decisions/801-900.md#d827)）按同样的项目检查，并在桌面窗口和浏览器里实际操作过。新增的 `expect` 都在测试里。

| 文件 | 类别 | 检查结果 |
| --- | --- | --- |
| `apps/client/src/desktop/ui/popup.rs` | 界面 | 新文件。窗口最矮 280 像素时，“预览选项”的行被压到约 12 像素，开关互相重叠；已改为行高最低压到 80%，再放不下就在面板里滚动，滚出面板的行不响应点击（`0630c621`） |
| `apps/client/src/desktop/startup/prompt.rs` | 逻辑 | Linux 上缺少 `zenity` 时询问框被当成“取消”，程序直接退出；已改为说明原因并以安全模式启动。终端提示原来用了界面字体子集没有的三个字，网页构建测试因此失败，已换掉（`cc53447d`） |
| `apps/client/src/desktop/ui.rs`、`ui/controls.rs`、`model.rs`、`model/menu.rs`、`keys.rs`、`window.rs` | 界面 | 没有 `expect`、`panic!` 或 `unreachable!`；临时提示改为避开打开的面板 |
| `crates/renderer/src/batch.rs`、`apps/client/src/desktop/draw.wgsl`、`apps/client/web/draw.mjs` | 绘制 | 星形只增加一种形状编码，不新增 GPU 资源；naga 25 代入覆盖值后的检查另有测试 |
| `apps/client/src/stage/ring.rs`、`stage/lines.rs` | 绘制 | 没有 `expect`、`panic!` 或 `unreachable!` |
| `apps/client/web/style.css` | 网页端脚本 | 只改了面板遮罩的颜色 |
