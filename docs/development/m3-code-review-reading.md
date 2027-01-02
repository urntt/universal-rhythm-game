# M3 代码审查：第三轮通读

本页是 [M3 代码审查](m3-code-review.md)的第三轮记录，2026-12-31 起逐个文件阅读代码本身。第二轮（[逐文件检查](m3-code-review-files.md)）实际是用脚本搜索九类写法、再人工看每处命中，没有把文件从头读完，本轮补上。

## 范围和顺序

范围是仓库里的全部代码：

1. D828 到 D833 新增和改动的代码（提交 `244c73d5` 到 `fdc5b53a`），先读其中唯一允许 `unsafe` 的 `crates/video-system`。
2. 第二轮列出的 245 个文件（相对 `main` 改动过的非测试 Rust 和网页脚本）。
3. 其余代码：相对 `main` 没改的 172 个 Rust 源文件（含 `fuzz/fuzz_targets/` 的 16 个入口和 `tools/rust_consumer.rs`）、第二轮之后才改动的 3 个 Rust 文件（`apps/cli/src/config.rs`、`apps/client/src/desktop/ui/popup.rs`、`crates/renderer/src/svg/gif_frames.rs`）、全部测试代码和 Python 构建工具。网页脚本都改动过，已在第二部分。

每个文件除了崩溃和内存，也看逻辑错误、边界情况、两端行为不一致、重复或没用的代码、错误处理、测试缺口，以及与 VISION 和决策记录不符的地方。表中“读过”写明读的是全文还是某次提交的改动；没读的写“未读”。

## 进度

| 部分 | 文件 | 已读 | 查出 | 已修 | 记为已知限制 |
| --- | ---: | ---: | ---: | ---: | ---: |
| D828 到 D833 | 45 | 45 | 12 | 10 | 2 |
| 第二轮的 245 个文件 | 245 | 245 | 15 | 15 | 0 |
| 其余代码中的 Rust 源文件 | 175 | 175 | 13 | 13 | 0 |
| 其余代码中的 Rust 测试文件 | 164 | 164 | 19 | 19 | 0 |
| 其余代码中写在源文件里的测试模块 | 142 | 142 | 5 | 5 | 0 |
| 其余代码中的 Python 构建和发布工具 | 16 | 16 | 0 | 0 | 0 |
| 其余代码中的网页端和 Python 测试 | 82 | 82 | 22 | 22 | 0 |

以 2026-12-31 的清单为准。网页端测试脚本已读 55/55，Python 测试文件已读 27/27，合计查出并修好 22 处。这轮清单已全部读完。后续改动单独复核，不重复计入上表。

### 已读模块复核

- 对照 `apps/client/web/player.mjs`、`client.mjs` 和 Wasm 工作线程，复现并修复丢失答复时的挂起，见 [D916](../decisions/901-1000.md#d916)、[D917](../decisions/901-1000.md#d917)。原 WebKit 超时的原因仍待现场记录验证。
- 对照网页 `settings.mjs`、`speed.mjs` 和 `library.mjs`，用两笔相邻的真实 IndexedDB 事务检查存储、流速和视图。第二笔失败时已能恢复第一笔结果，见 [D928](../decisions/901-1000.md#d928)。
- 对照 `player.mjs` 的 `#paintElement`、`#coverText` 和 `browser_check.py` 的 `grade_clearance`。画布绘制沿用布局框和文字范围，隐藏的网页副本保留几何信息。窄视口下另检查移到分数旁的可见文字。
- 对照两端共用的画布和裁切，使用同一时刻的舞台样例比较 2,232 帧、380,328 个图形，见 [D926](../decisions/901-1000.md#d926)。

## D828 到 D833

| 文件 | 读过 | 发现 | 处理 |
| --- | --- | --- | --- |
| `crates/video-system/src/lib.rs` | 全文 | 定位到视频末尾之后，各平台表现不同：GStreamer 重放最后一个关键帧之后的画面，Media Foundation 在 Windows CI 上报错，播放器跳到末尾之后因此读不到最后一帧 | 已修：定位到时长末尾或之后时不再交给系统，直接读不到画面，与 FFmpeg 一致；新增 `crates/video-system/tests/clip.rs`，在三个系统的 CI 上核对顺序读取、回跳和越过末尾 |
| `crates/video-system/src/gstreamer.rs` | 全文 | 结构体布局、常量和引用计数与 GStreamer 1.x 的头文件一致；播放途中定位失败被报成“系统不支持这种编码”，会提示装 FFmpeg | 已修：开头预读失败仍报编码问题，之后的定位失败报解码失败 |
| `crates/video-system/src/media_foundation.rs` | 全文 | COM 和 Media Foundation 的初始化与释放成对，读取器先于会话释放；锁定缓冲区时检查了行距；末尾之后的问题见 `lib.rs` | 无需另改 |
| `crates/video-system/src/av_foundation.rs` | 全文 | 画面缓冲区的长度用未检查的乘法算出 | 已修：改为检查溢出的乘法 |
| `crates/video-system/tests/clip.rs` | 全文 | 本轮新增 | — |
| `apps/client/src/desktop/movie/system.rs` | 全文 | 临时文件夹随 `Source` 删除，读取线程可能还开着文件；Windows 删不掉打开的文件，会留下临时文件 | 已修：每个读取线程持有文件夹，最后一个结束时才删除 |
| `apps/client/src/desktop/movie/system.rs` | 全文 | FFmpeg 会按视频的旋转标记转正画面，三种系统解码器都不转；不带编辑列表、第一帧时间不为 0 的 MP4，FFmpeg 把时间移到 0，系统解码器保留原时间，可能差一两格 | 记为已知限制：谱面视频很少带旋转标记或这种时间，按平台分别处理的代价大 |
| `apps/client/src/desktop/movie/backend.rs` | 全文 | 失败后换系统解码、只在没装 FFmpeg 时提示装 FFmpeg，逻辑与 D833 一致 | 无需修改 |
| `apps/client/src/desktop/movie/decoder.rs` | 全文 | 硬件解码失败先换软件解码，再换系统解码，顺序与 D833 一致 | 无需修改 |
| `apps/client/src/desktop/movie/ffmpeg.rs` | `edfe1ad6` 的改动 | 测试用的失败程序只在测试中编译 | 无需修改 |
| `apps/client/src/desktop/movie.rs` | `edfe1ad6` 的改动 | 三个平台的提示都写明缺什么、怎么装 | 无需修改 |
| `apps/client/src/desktop/model.rs` | `244c73d5`、`24cc147d`、`edfe1ad6` 的改动 | `extra.json` 视频的第一次失败提示一次，之后不再重复；控件隐藏的条件与网页端一致 | 无需修改 |
| `apps/client/src/desktop/ui.rs` | `24cc147d` 的改动 | 隐藏控件时谱面占用控制栏的位置，提示条避开右侧面板 | 无需修改 |
| `apps/client/src/desktop/window.rs` | `24cc147d` 的改动 | 每种输入都会让控件重新出现，按住拖动时不隐藏 | 无需修改 |
| `apps/client/src/desktop/ui/popup.rs` | `1c6fd614`、`5768ebd6`、`24cc147d` 的改动 | 说明文字最多显示两行；现有的中英文说明在 360 像素宽的面板里都是两行以内 | 无需修改 |
| `apps/client/src/desktop/ui/player.rs` | `5768ebd6`、`24cc147d` 的改动 | 谱面让出面板的宽度，空间不够时保持原样 | 无需修改 |
| `apps/client/src/desktop/ui/player/compact.rs`、`ui/pages.rs`、`backups/settings.rs`、`window/text.rs` | `24cc147d` 的改动 | 新设置项在设置页、预览选项和备份中一致 | 无需修改 |
| `apps/client/web/ui.mjs` | `1c6fd614`、`5768ebd6` 的改动 | 直接引用全局的 `matchMedia`，没有它的环境会抛出引用错误 | 已修：改为 `globalThis.matchMedia?.()` |
| `apps/client/web/settings.mjs`、`web/player.mjs` | `1c6fd614`、`244c73d5`、`24cc147d` 的改动 | 两个面板都开在右侧，布局编辑时不隐藏控件 | 无需修改 |
| `apps/client/web/sha256.mjs` | 全文 | 按 FIPS 180-4 实现，补位和长度字段正确，有标准向量测试 | 无需修改 |
| `apps/client/web/originals.mjs` | `8f6c696b` 的改动 | 只有摘要需要安全上下文，随机数在普通 HTTP 下也可用 | 无需修改 |
| `apps/client/src/stage/lines.rs` | `244c73d5` 的改动 | 保护 Hold 的光晕函数返回一个没人用的值 | 已修：只返回颜色 |
| `apps/client/src/stage/ring.rs`、`stage/mod.rs`、`crates/renderer/src/ring.rs` | `244c73d5`、`1c6fd614` 的改动 | 网页端共用这些绘制代码，两端一致；`urg-wasm` 的 `ring_frame` 接口不带烟花标记，网页播放器不用这个接口 | 无需修改 |
| `apps/client/src/view.rs` | `244c73d5` 的改动 | 保护和烟花标记按来源音符找到所有生成的音符 | 无需修改 |
| `crates/converter/src/ring_to_lines.rs` | `244c73d5`、`8f0d64bb` 的改动 | 对每个地雷和每个生成的音符线性查找，地雷多时耗时按乘积增长；报告条目的来源没有按谱面过滤，与其他几处不一致 | 已修：改用哈希表查找，来源按谱面过滤 |
| `crates/converter/src/lib.rs` | `244c73d5`、`8f0d64bb` 的改动 | 新选项在三种策略下的默认值都是省略地雷 | 无需修改 |
| `crates/urc/src/noise.rs` | 全文 | 坐标和时间换算有测试 | 无需修改 |
| `crates/formats/pgr/src/write.rs` | `8f0d64bb` 的改动 | 噪域的时间按未取整的偏移换算，而谱面写入的是取整后的偏移 | 已修：用写入的偏移 |
| `crates/formats/pez/src/lib.rs`、`rpe`、`pec`、`pbc` | `8f0d64bb` 的改动 | 不能写噪域的格式都会警告，RPE 谱面包写出旁边的文件 | 无需修改 |
| `apps/cli/src/main.rs`、`config.rs`、`load.rs`，`apps/client/src/desktop/convert/*`、`ui/convert.rs`、`web/convert.mjs`、`crates/wasm/src/lib.rs` | `8f0d64bb` 的改动 | 命令行、桌面端和网页端都只提供省略和噪域两种 | 无需修改 |

## 第二轮的 245 个文件

按库分组，表中列出已读的文件。读的是全文，测试模块另在第三部分读。

| 文件 | 发现 | 处理 |
| --- | --- | --- |
| `crates/video/src/grid.rs`、`sync.rs`、`webm.rs`、`mp4.rs`、`mp4/aac.rs`、`mp4/video.rs`、`mp4/video/preview.rs`、`lib.rs` | 长度和偏移都先检查再切片，按文件大小限制样本数，补丁保持原有盒子大小 | 无需修改 |
| `crates/audio/src/analysis.rs`、`stretch.rs`、`lib.rs` | 自相关的取样长度有足够的余量，音频回调中不分配内存 | 无需修改 |
| `crates/storage/src/backup.rs`、`launch.rs` | 增量备份和恢复的类别检查与文档一致 | 无需修改 |
| `crates/logging/src/lib.rs`、`retention.rs` | 隐去用户名、邮箱和密钥时按原文的字节位置复制，小写化不改变长度 | 无需修改 |
| `crates/library/src/lib.rs`、`local.rs` | 假名和全角折叠、排序和搜索索引一致 | 无需修改 |
| `crates/playback/src/moments.rs` | 圆环谱的地雷和普通音符一样标成 `note.*`，跟随每个音符的提示音也会在地雷上响，而判定线谱的假音符另标为 `fake.*` | 已修：地雷标为 `mine.*`，补了测试 |
| `crates/playback/src/bookmarks.rs`、`fingers.rs`、`monitor.rs`、`notes.rs`、`timeline.rs`、`timing.rs`、`transport.rs` | 滑条分段至少有一段，空的拍速表不会出现 | 无需修改 |
| `crates/gameplay/src/lib.rs`、`demo.rs`、`replay.rs`、`ring/keys.rs`、`ring/touch.rs`、`falling.rs`、`falling/touch.rs` | 遍历等待列表时，判定不会改动正在遍历的列表；自动演示里地雷按避开记完美，与实际判定一致 | 无需修改 |
| `crates/editor/src/keyframes.rs` | 两端文字相同的文字事件（一段时间里显示同一句话）不能在中途加关键帧，报“文字在变化” | 已修：两端相同时允许拆开，补了测试，D264 同步更新 |
| `crates/editor/src/clipboard.rs`、`retime.rs` | 粘贴时检查最早的拍不早于 0，所有动画层都随偏移移动 | 无需修改 |
| `crates/renderer/src/batch.rs`、`lib.rs`、`lines.rs`、`ring.rs`、`svg.rs` | 圆环的出现时间、Touch 收拢和多押连线按 D811 到 D813 算，画图只读场景、不改状态 | 无需修改 |
| `crates/renderer/src/lines/paint.rs` | 画笔事件从歌曲开头之前很远处开始时，场景从那一刻起逐点取样，谱面可以让构建一直算下去 | 已修：最多从开头前 20 分钟算起，补了测试，D815 同步更新 |
| `crates/urc/src/adapter.rs`、`animation.rs`、`animation/appearance.rs`、`animation/intro.rs`、`document.rs`、`geometry.rs`、`geometry/timing.rs`、`line.rs`、`package.rs`、`source.rs` | 开头前移时音符、所有事件层和噪域的时间一起换算；解包先查条目数和大小再解压，按声明大小限制实际读出的字节 | 无需修改 |
| `crates/converter/src/lib.rs`、`presentation.rs`、`presentation/pool.rs`、`ring_to_lines.rs`、`ring_to_lines/drags.rs` | 辅助线池的最小堆在扩容时正确重建；滑条取样的配额单调不减，不会出现除以零 | 无需修改 |
| `crates/formats/adx/src/lib.rs`、`crates/formats/ma2/src/write.rs` | 越界的小节和分辨率都先检查，舍入在乘积溢出时改用逐位比较 | 无需修改 |
| `crates/formats/pbc/src/decode.rs`、`encode.rs`、`write.rs` | 计数不超过剩余字节，时间增量检查溢出，读写两端对称 | 无需修改 |
| `crates/formats/pbc/src/lib.rs` | 每个动画段的序号都建成一个事件层，中间的空段也算；文件里一长串空段会变成同样多的空层，播放时每帧逐层计算 | 已修：只保留有关键帧的层，按原顺序排列，补了测试，D48 同步更新 |
| `crates/formats/pec/src/lib.rs`、`write.rs` | 重叠事件按结束时间排好再顺延，写出前核对每个拍号能被读回且彼此可分 | 无需修改 |
| `crates/formats/pez/src/lib.rs`、`preroll.rs`、`extra.rs` | 谱面包偏移拆成谱面内整毫秒和包内余数，噪域文件按合计偏移换算 | 无需修改 |
| `crates/formats/pez/src/extra/shader.rs` | 循环或 `if` 是着色器文件最后一个词时，检查读到末尾之外，带这种着色器的谱面包一读入就崩溃 | 已修：当作括号不配对拒绝，补了测试，D802 同步更新 |
| `crates/formats/pgr/src/lib.rs` | 读入时忽略 `blockAreaList`，官方谱面的噪域不报告就丢掉，重新写出也没有；用户此前要求带噪域的谱面要能读入 | 已修：读进 URC 的噪域扩展，写回时原样保留，会动的噪域只保留起始位置并报告，补了往返测试，D830 和 PGR 兼容说明同步更新；播放时仍不显示、不判定 |
| `crates/formats/pgr/src/write.rs`、`crates/formats/rpe/src/triples.rs` | 拍位取整在乘积溢出时改为逐个比较半格，相邻时刻不会合并或颠倒 | 无需修改 |
| `crates/formats/rpe/src/lib.rs` | 瞬时事件需要取整时，为它补写的保持事件按原拍位加减一拍，结尾的分母超出 Phira 能读的范围，Phira 打不开这样的谱面 | 已修：按取整后的拍位推算，补了测试，D778 同步更新 |
| `crates/formats/simai/src/parse.rs` | 分音 `{0}`、零 BPM 和负长度都报错，换算拍数时检查溢出；括号没闭合只影响到下一个逗号为止，读不懂的音符保留原文并报告位置 | 无需修改 |
| `crates/wasm/src/lib.rs`、`bindings.rs` | 网页接口只转换参数和结果，名称不认识时报出可选的值；变换后的差异按 ID 对圆环音符、按位置对判定线，变换都不增减判定线和线上音符；判定结果按起始序号取新增部分时先截到长度以内 | 无需修改 |
| `apps/cli/src/batch.rs`、`diff.rs`、`load.rs`、`main.rs`、`song.rs` | 批量转换先登记所有输出路径，输出撞上输入、两份谱面写同一个文件或文件挡住文件夹都会报错；写出先放进临时文件再改名；`frame` 和 `judge` 的输出同样核对不覆盖输入 | 无需修改 |
| `apps/cli/src/config.rs`、`inspect.rs`、`judge.rs`、`naming.rs`、`output.rs`、`update.rs`（不在 245 个之列，计入其余代码） | 命名模板拒绝 `.`、`..` 和反斜杠，标题里不能放进文件名的字符换成下划线；检查更新只按页码自己拼地址，不跟随回应里的链接，限制总字节数和总时长 | 无需修改 |
| `apps/client/src/lib.rs`、`view.rs`、`hud.rs`、`screen.rs`、`stage/*`（4 个） | 切换难度后两端都重新按音乐长度设定播放长度；布局吸附推回面板后去掉不再对齐的参考线；画面统计的音符按 ID 去重 | 无需修改 |
| `apps/client/src/audio/*`（10 个） | 混音线程只在队列有空位时写入，设备线程一次只读一组完整的音量；跳转后旧块不会混进新的播放；解码按包头估计预留内存，超过上限就停止 | 无需修改 |
| `apps/client/src/attach.rs`、`calibration.rs`、`choices.rs`、`videos.rs`、`exchange.rs`、`performance.rs` | 校准只把落在提示窗口内的敲击算进去；导出前先检查包里的资源能否读出 | 无需修改 |
| `apps/client/src/performance/sync.rs`、`web/sync-readings.mjs` | D814 起倍速可以手动输入列表之外的值，同步检查两端仍只接受列表中的档位，输入 0.83× 这类倍速时一直没有读数 | 已修：按倍速范围和两位小数判断，两端都补了测试，D814 同步更新 |
| `apps/client/src/backup.rs`、`backup/*`（4 个）、`diagnostics.rs`、`diagnostics/events.rs`、`diagnostics/reports.rs` | 备份链按基准逐个接上，每个文件按清单核对大小和哈希；合并书签按位置线性归并；诊断报告的描述和步骤先脱敏 | 无需修改 |
| `apps/client/src/diagnostics/crash.rs` | 崩溃堆栈只保留列表里的源文件，列表停在早先的版本，之后新增的 56 个 Rust 模块和 16 个网页脚本的堆栈帧都会被丢掉，崩溃报告看不出出错位置 | 已修：补全两份列表，补了测试，以后新增文件没列进去时测试会失败 |
| `apps/client/src/web.rs`、`web/*`（3 个） | 网页接口按块读写本地文件，偏移不超过 2⁵³；备份和合并只转发给共用代码 | 无需修改 |
| `apps/client/src/desktop/movie.rs`、`movie/cache.rs`、`movie/decoder.rs`、`movie/ffmpeg.rs`、`desktop/song.rs`、`song/artwork.rs`、`desktop/scene.rs` | FFmpeg 中途失败时从同一位置改用系统解码；只在 PATH 的绝对路径里找 FFmpeg；循环缓存按图片共享计数内存 | 无需修改 |
| `apps/client/src/desktop/screen.rs`、`web/screen-effects.mjs` | 谱面着色器的缓存满 32 个后，编译下一个时清空全部，同一帧里前面的特效在桌面端改用内置效果的程序、读到错误的参数，网页端要重新编译 | 已修：先清掉这一帧用不到的再编译，两端一致，补了测试，D802 同步更新 |
| `apps/client/src/desktop/draw.rs`、`font.rs`、`gpu.rs`、`gpu/*`（4 个） | 每帧只保留用到的图片和一张备用的；文字缩短时只在字形边界切开；设备丢失两次才换下一个后端；截图读回按行对齐 | 无需修改 |
| `apps/client/src/desktop/main.rs`、`worker.rs`、`database.rs`、`reading.rs`、`editor.rs`、`icon.rs`、`keys.rs`、`preedit.rs`、`preedit/line.rs` | 数据库只解析数据目录本身的链接，库文件不跟随链接；读文件分块检查取消；编辑后光标落在字形边界 | 无需修改 |
| `apps/client/src/desktop/convert.rs`、`convert/*`（3 个） | 换格式、换难度、开始转换时都关掉宽度输入框；保存先写临时文件再改名，不覆盖已有文件 | 无需修改 |
| `apps/client/src/desktop/diagnostics.rs`、`diagnostics/*`（4 个） | 日志写入和读取都在同一个事务里重读记录策略；数据库打不开时改用内存，不再写盘；崩溃钩子只处理主线程 | 无需修改 |
| `apps/client/src/desktop/backups.rs`、`backups/*`（2 个）、`calibrate.rs` | 恢复前重新打开备份并核对清单和本机原件；设备相关的设置不随备份恢复；校准建议只在输出没变时采用 | 无需修改 |
| `apps/client/src/desktop/profile.rs`、`profile/*`（2 个）、`self_check.rs`、`startup.rs`、`startup/prompt.rs` | 设置写入前核对文件没有被别的窗口改过；启动记录不认识的字段就不改写文件 | 无需修改 |
| `apps/client/src/desktop/library.rs`、`library/*`（3 个）、`outputs.rs`、`outputs/*`（2 个） | 打开新谱面时取消还没完成的读取；曲库恢复核对整张表没变；试音不在替代设备上出声 | 无需修改 |
| `apps/client/src/desktop/model/loading.rs`、`memory.rs`、`monitor.rs`、`speed.rs`、`menu.rs`、`recovery.rs` | 手动输入的倍速不在列表里时列表不选中任何一项；内存读数在后台线程合并请求 | 无需修改 |
| `apps/client/src/desktop/model/layout.rs` | 桌面端显示近似视图时，连按两次“Touch 落到判定线”，或者另一个视图还在准备时切换它，准备好的视图仍按切换前的设置画，画面和设置对不上 | 已修：准备中改了设置就丢掉那个结果再准备一次，补了测试，D800 同步更新 |
| `apps/client/src/desktop/model.rs`、`profile.rs` | 桌面端读设置文件时不检查 HUD 布局的比例，手动改成超出盘面的块被压到盘面边上；网页端读设置时会去掉这样的块，两端不一致 | 已修：桌面端读设置时也去掉不在盘面上的块，补了测试，D819 同步更新 |
| `apps/client/src/desktop/window.rs`、`window/*`（3 个） | 拖入的文件按 85 毫秒合成一次选择；窗口失去焦点或被遮住时暂停并收起确认框；写文件时不让关窗；输入法预编辑时把按键留给输入法 | 无需修改 |
| `apps/client/src/desktop/ui.rs`、`ui/*`（17 个，`ui/popup.rs` 不在 245 个之列） | 列表放不下时行高最小 22 像素并贴在按钮上下；提示框避开键盘焦点和打开的面板；曲库换列数时保持第一张可见的卡片；快捷键列表和 `keys.rs` 的按键一一对应 | 无需修改 |
| `apps/client/web/tint.mjs` | 颜色滤镜满 16 个后总是去掉最早建的那个，一条线逐帧变色时，颜色不变的元素的滤镜也会被去掉，那一帧没有颜色 | 已修：改为去掉最久没用到的，补了测试，D808 同步更新 |
| `apps/client/web/options.mjs`、`offsets.mjs`、`gpu-timer.mjs`、`media-clock.mjs` | 计时查询只在上一次的结果可读时开始下一次，GPU 断续时丢弃；媒体时钟每秒最多追 12.5% | 无需修改 |
| `apps/client/web/draw.mjs` | 圆环视图的连击画在固定图形之后、音符之前；Canvas 2D 后备渲染只在循环走到第一个音符时贴连击图片，画面上只有固定图形（如长间奏）时连击不见，WebGL 照常显示 | 已修：循环结束时若还没贴过就补贴，补了测试，D809 一段同步更新 |
| `apps/client/web/player.mjs` | 判定线带着分数走时（D808），网页端用 `translate` 移动分数，覆盖了布局编辑放置分数用的同一个 `translate`：附着期间分数从默认位置出发，附着结束后清空 `translate`，用户放好的位置也没了，要等窗口变化才恢复；桌面端从放置后的位置出发 | 已修：附着的位移改放进 `transform`，结束时只清它；把样式抽成可测的函数并补了测试，D819 同步更新 |
| `apps/client/web/` 下的 `ring-layout`、`fixed-layer`、`install`、`faults`、`aac`、`mp3`、`vorbis`、`pcm`、`loop-audio`、`loop-pictures`、`site-storage`、`transfer`、`originals`、`database`、`journal`、`archives`、`client`、`catalog`、`song-grid`、`timeline`、`monitor`、`results`、`sync-view`、`ui`、`speed`、`app`、`extra-videos`、`video-sync`、`hud-layout`、`backups`、`calibration`、`convert`、`diagnostics`（均为 `.mjs`） | 全文；重点核对了时间轴拖动与缩放、流速步进与倍速列表的取整、视频跟随的纠偏、布局编辑的吸附与停靠、备份的确认流程和日志筛选 | 无需修改 |
| `apps/client/web/` 下的 `worker`、`screen-effects`、`offline`、`library`、`settings`、`media`（均为 `.mjs`）和 `apps/client/service-worker.js` | 全文；重点核对了工作线程里文档对象的释放、屏幕特效的程序缓存上限和帧缓冲切换、离线下载与移除的并发、曲库的编辑队列与旧记录迁移、倍速和流速输入的提交与撤销、音乐启动等待、循环音频和提示音排程 | 无需修改 |
| `crates/core/src/rational.rs`（不在 245 个之列，计入其余代码） | 化简分数时求最大公约数先取相反数，分子是 `i128::MIN` 时（相乘恰好得到 −2¹²⁷ 也会这样）调试构建直接因溢出崩溃，发行构建靠回绕碰巧算对；文档只说分母是 `i128::MIN` 时报溢出 | 已修：按绝对值的无符号数求公约数，补了测试 |
| `crates/core/src/tempo.rs`、`time.rs`（不在 245 个之列，计入其余代码） | 全文；节拍和秒互换在中间某段溢出时截断变速表，之后的时间统一报溢出 | 无需修改 |
| `crates/core/src/diagnostics.rs`、`lib.rs`，`crates/gameplay/src/` 下的 `calibration`、`challenge`、`compound`、`cross`、`history`、`migrate`、`mods`、`practice`、`presets`、`progress`、`reactions`、`results`、`retention`、`ring/mod`、`simulate`、`updates`（不在 245 个之列，计入其余代码） | 全文；重点核对了判定窗口按帧的边界、检查点按比例和按位置取较差者、分数与 DX 分的扣分、成绩迁移的日期换算和重复判断、保留策略的按大小清理 | 无需修改 |
| `crates/formats/simai/src/lib.rs`、`write.rs`（不在 245 个之列，计入其余代码），连带 `crates/core/src/rational.rs` 的 `round_to` | 写出 Simai 时把拍的分母乘 4 求分割数，分母大于 i128 最大值的四分之一时溢出（调试构建崩溃，发行构建得出错的分割数）；本该改为按 1/384 拍取整，但 `round_to` 先把整个数乘上步数，同样溢出后原样返回，于是写出一个超出 MajSimai 范围的巨大分割数 | 已修：乘 4 改为检查溢出、溢出时走取整；`round_to` 只放大小数部分，仍溢出时用浮点商决定落在哪一步；两处都补了测试 |
| `crates/formats/ma2/src/read.rs`、`lib.rs`（不在 245 个之列，计入其余代码） | 给每组 Slide 找星星头、给每条接续线找它接的 Slide 时，都把全部音符或全部 Slide 从头找一遍，读取时间随音符数平方增长：4 万条 Slide 加 4 万个 Tap 的文件在发行构建里要 6 秒 | 已修：按时间、按键和样式先建索引，结果和原来一样（补了锁定先后顺序的测试），同样的文件降到 0.13 秒 |
| `crates/urc/src/media.rs`（不在 245 个之列，计入其余代码） | 判断 PNG 是否带动画时，把块长度加 12 的那一步没有检查溢出；在 32 位的 WebAssembly 里，长度接近 2³² 的块会让调试构建崩溃，发行构建回绕后跳错位置 | 已修：加法改为检查溢出，溢出时停止查找；已有测试用的正是这种块长度 |
| `crates/formats/simai/src/maidata.rs`、`text.rs`、`folder.rs`，`crates/formats/rpe/src/easing.rs`，`crates/formats/pez/src/info.rs`，`crates/urc/src/` 下的 `extension`、`id`、`version`、`text`、`compat`、`meter`、`matching`、`scroll`、`content`（不在 245 个之列，计入其余代码） | 全文；核对了命令和行列号的切分、旧编码的选择、info 三种写法的读取、小节线的换算、速度积分的分段和自适应深度、内容哈希只看可玩部分 | 无需修改 |
| `crates/urc/src/validate.rs`（不在 245 个之列，计入其余代码） | 检查判定线父子关系有没有成环时，每条线都沿父线走到头，线多且链长时是平方级：20 万条线连成一串要几分钟 | 已修：每条线只走一次，走到已有答案的线就停，结果和原来一样；补了测试，同样的文件约 1 秒 |
| `crates/urc/src/ring.rs`（不在 245 个之列，计入其余代码） | 按键转动 `steps` 步时先相加再取余，步数接近 `i32` 上下限时调试构建溢出崩溃；目前的调用方都先取余或只用小常数 | 已修：先对步数取余，补了测试 |
| `crates/urc/src/expression.rs`、`bundle.rs`（不在 245 个之列，计入其余代码） | 全文；表达式的长度、深度和节点数都有上限，函数参数个数在解析时检查，求值不会越界 | 无需修改 |
| `crates/urc/src/` 下的 `rights`、`summary`、`compat/preserve`、`animation/look`、`animation/bake`（不在 245 个之列，计入其余代码） | 全文；核对了授权检查只看资源自己的授权、未知字段按对象 ID 和拍位保留并写回、文字补间按字符而不是字节截取、表达式烘焙的步数上限 | 无需修改 |
| `crates/playback/src/` 下的 `lib`、`veil`、`offsets`、`waveform`、`resume`、`sync_check`、`benchmark`（不在 245 个之列，计入其余代码） | 全文；核对了恢复播放的回退不早于开头、波形按块和粗块取峰值时不越界、漂移拟合要求至少 10 秒跨度、基准对比在 0 起点和单位不同时的判断 | 无需修改 |
| `crates/audio/src/` 下的 `cues`、`devices`、`effects`、`keysound`、`loading`、`mix`、`speed`（不在 245 个之列，计入其余代码） | 全文；`cues::schedule` 把节拍提示结束之后的拍子也算进 65536 个的上限，一个只到第 10 拍的提示在很长的区间里会被误报为声音太多 | 已修复：按提示自己的结束拍封顶计数；新增测试 `a_cue_that_ends_early_fits_in_a_long_stretch`，修复前失败 |
| `crates/editor/src/` 下未改动的 25 个文件（`lib`、`area`、`compare`、`delete`、`draw`、`filter`、`flip`、`import`、`line_spot`、`lookup`、`notes`、`nudge`、`overlay`、`properties`、`reparent`、`shared`、`shift`、`snap`、`stress`、`sync`、`templates`、`tempo`、`urt`、`versions`、`workbench`；不在 245 个之列，计入其余代码） | 全文；核对了撤销记录的批量删除和移动在恢复时下标一致、读回历史前先在副本上整段重放、换父线时检查循环、删除被跟随的判定线时按深度从下往上删、插入和删减拍子时设置合并、按小节吸附和跨小节步进 | 无需修改 |
| `crates/platform/src/` 下的 9 个文件（`lib`、`accessibility`、`background`、`fallback`、`graphics`、`locale`、`network`、`start`、`updates`；不在 245 个之列，计入其余代码） | 全文；核对了离线时只有玩家自己发起的下载会询问联网、语言标签按语种和书写系统匹配、更新渠道只提供该渠道的版本、退回旧版本时按语义化版本判断是否不兼容 | 无需修改 |
| `crates/resources/src/` 下的 8 个文件（`lib`、`colors`、`conversion`、`phira`、`skin`、`skin_edit`、`theme`、`urs`；不在 245 个之列，计入其余代码） | 全文；查出两处：`conversion::Sheet::pack` 用 `u32` 乘帧宽帧高，网页端 `packSheet` 传入很大的帧时会溢出（调试版崩溃，发布版算出错误的排布）；`skin_edit::drop_at` 在网页端 `dropWidget` 传入负数或不是数字的画面尺寸时 `clamp` 会崩溃 | 已修复：排布改用 64 位计算，整张图高过 `u32` 时返回无法排布；放置时把无效尺寸当作 0、把不是数字的坐标当作 0。新增测试 `huge_frames_pack_without_wrapping_around` 和 `a_screen_with_no_usable_size_puts_the_widget_in_its_corner`，修复前都失败 |
| `crates/protocol/src/` 下的 7 个文件（`lib`、`catalog`、`disputes`、`host`、`preview`、`share`、`visibility`；不在 245 个之列，计入其余代码） | 全文；分享链接的百分号解码用 `u8::from_str_radix` 读两位十六进制，它也接受带正负号的写法，`%+F` 会被当成合法转义 | 已修复：先确认两个字符都是十六进制数字；`share` 的测试加上 `%+F` 一例，修复前通过解析 |
| `crates/storage/src/` 下的 5 个文件（`lib`、`cache`、`dirs`、`removal`、`sync`）与 `crates/library/src/` 下的 5 个文件（`browse`、`identity`、`imports`、`migration`、`select`；都不在 245 个之列，计入其余代码） | 全文；核对了缓存先按闲置时间再按容量清理且正在用的不动、便携模式下各目录不能相同也不能在缓存目录里、同步按三方比较决定上传下载或冲突、虚拟列表在最后一行不满时停在最后一张卡片 | 无需修改 |
| `crates/converter/src/` 下的 `diff`、`file_report`、`html`、`lines_to_ring`、`transform`（不在 245 个之列，计入其余代码） | 全文；查出两处：`transform::sway_lines` 和 `dynamic_speed` 按每 4 拍一段一直生成到最后一个音符，文件里一个拍位大得离谱的音符会让它们生成上千亿个事件，`dynamic_speed` 查每段倍率时还逐段遍历；`lines_to_ring` 把结束早于开始的 hold 变成负长度的 hold | 已修复：两者最多处理 10 万小节（40 万拍），查倍率改为二分；反向的 hold 长度按 0 处理。新增测试 `sways_and_speed_changes_stop_at_a_bar_limit_for_a_note_at_an_absurd_beat` 与 `a_reversed_hold_becomes_a_hold_of_no_length`，后者修复前失败；前者在修复前按代码推算要生成约 7500 亿个事件，没有实际运行 |
| `crates/ui/src/`、`crates/input/src/`、`crates/analyzer/src/` 下各 4 个文件，`crates/plugin/src/`、`crates/logging/src/` 下各 3 个，`crates/network/src/`、`crates/wasm/src/embed.rs` 与 `timing.rs`，`crates/archive/src/lib.rs`，`tools/rust_consumer.rs` 和 `fuzz/fuzz_targets/` 下的 16 个入口（不在 245 个之列，计入其余代码） | 全文；核对了字体按覆盖范围分段且组合字符跟着前一个字、标记文字的嵌套层数和尺寸上限、歌词按时间排序和逐字点亮、键位冲突和导航可达性检查、插件按依赖顺序加载并报出循环、插件和资源包的大小和路径检查、压缩包里大小写不同的同名文件和文件夹冲突、统计只在同意且在线时发送 | 无需修改 |
| Python 构建与发布工具：`tools/release_*.py`、`build_web.py`、`build_desktop.py`、`web_bindings.py`、`npm_package.py`、`check_install.py`、`check_rust_packages.py`、`test_rust_bundle.py`、`player_font.py`，`apps/cli` 的 `package.py`、`smoke.py`，`crates/wasm/examples/worker` 的 `bundle.py`、`samples.py`、`apps/client/release_files.py`（测试代码和 Python 工具） | 全文；`build_web.py` 列出的网页文件与 `apps/client/web/` 实际文件一致 | 无需修改 |
| `crates/core` 与 `crates/gameplay` 的测试：各模块内联测试，`compound`、`reactions`、`replay`、`ring/keys`、`ring/touch`、`falling/touch` 的 `tests.rs`（测试代码） | 全文；`rational` 测试模块的 `use` 不在开头 | 已修：把导入移到测试模块开头 |
| `tests/` 下的集成测试、`src/lib.rs`、`support/unary_touch.rs`、`examples/line_samples.rs`、`benches/pipeline.rs`（测试代码） | 全文；查出四处：`order.rs` 在一种顺序能转换、另一种不能时直接跳过，会掩盖与顺序有关的转换错误；`robustness.rs` 的 `URG_FUZZ_SEED` 大于轮数时一个种子也不跑，测试却算通过；`docs.rs` 解码链接里的 `%` 转义时，`from_str_radix` 会把 `%+F` 当成转义（与 `protocol::share` 同类）；三个 schema 测试各自复制了一份写 schema 和读样谱的代码。另有一处基准测试的文档注释断行 | 已修：`order.rs` 改为两种顺序必须同时能转换或同时不能；单独给的种子总会运行；`%` 后必须是两位十六进制数字，补了修复前会失败的测试；schema 写入改用共用的 `tests/support/schema_file.rs`，样谱改用 `urg_tests::sample`，重写后三个 schema 文件不变 |
| `crates/analyzer`、`archive`、`audio`、`converter`、`editor` 的测试文件，`crates/formats` 下 `simai/text`、`pez/extra`、`pez/extra/shader`、`ma2`、`pbc` 的 `tests.rs`（测试代码） | 全文；`converter::transform` 测试在 `for beat in 0..12` 里检查 `beat >= 12`，这一句永远不会执行 | 已修：删掉这条走不到的检查 |
| `crates/input`、`library`、`logging`、`network`、`playback`、`plugin`、`protocol`、`resources`、`storage`、`ui`、`urc`、`video`、`video-system`、`renderer` 的测试文件（`tests.rs` 与 `tests/`，测试代码） | 全文；查出四处：`playback::fingers` 检查隐藏星头的滑条时，断言对任何结果都成立；`storage::backup` 的属性测试把分类数写死成 7；`video-system` 的视频测试在系统没有解码器时提前返回，临时目录留在系统临时文件夹里（Linux 上每次都会留下）；客户端桌面测试 `a_line_carries_the_score…` 的临时目录只在测试通过时删除。另外 `plugin` 和 `resources` 的压缩包测试各有一份相同的改名辅助代码，分属两个包，保留 | 已修：滑条测试改为检查只剩一根手指、在第二条路径上且到达 5 号键；分类数改用 `Category::ALL.len()`；视频测试的临时目录在离开作用域时删除；桌面测试改用 `tempfile` |
| `crates/wasm/src/tests.rs`（测试代码） | 全文；网页接口的测试覆盖读谱、转换、导出、判定、成绩和各类错误，用到的样谱都在 `tests/samples/` 里 | 无需修改 |
| `apps/`、`crates/` 下 142 个写在源文件里的测试模块（`core` 和 `gameplay` 的已在上面），按大小从 `crates/editor/src/stress.rs` 读到 `crates/formats/pez/src/lib.rs`（测试代码） | 全文；查出四处：`hud.rs` 的共用吸附用例在一个测试里写了两遍读参考线的代码；`urc::geometry` 的注释说 MajdataPlay 对 `1V75` 接受两种判定区，测试里却只有 `1V72`；`urc::animation` 的测试清空一条本来就没有音符的判定线；`simai::parse` 的 `seconds_division_uses_current_bpm` 与上一个测试的第一种情况完全相同 | 已修：参考线改用同一个辅助函数；补了 `1V75` 的判定区（`A1 A8 A7 A6 A5`，与注释一致）；删掉多余的清空和重复的测试 |
| `apps/cli/tests/cli.rs` 与 `cli/` 下的 5 个文件（测试代码） | 全文；查出三处：已有 `checked` 辅助函数，却有一百多处各自写一遍“运行 `urg` 再断言成功并打印错误输出”，另有二十多处只断言成功、失败时看不到错误；`convert_mirrors_rotates_and_changes_notes` 等测试比较两次运行的输出前没有检查运行成功，两次都失败时输出同为空，断言照样通过（`--rotate -4` 对比两次镜像、`--phrase-shuffle` 找变化的种子都是这样）；`judge` 测试自己拼了一段管道输入代码，没有清掉 `URG_CONFIG`，开发者本机的配置会混进测试。另外两处局部变量名和 `checked` 重名，MA2 与判定线格式的“每谱一个文件”测试重复 | 已修：成功检查统一改用 `checked`，管道输入新增 `checked_with_stdin`；被比较的运行全部先检查成功；`judge` 改用共用的管道函数；两个变量改名；MA2 并入另一个测试 |
| `apps/client/src/desktop/window/tests.rs` 与 `tests/` 下的 21 个文件（测试代码） | 全文；查出一处：找出画面中谱面区域的代码在 `hud.rs`、`quiet.rs`、`popup.rs`、`layout.rs` 和 `playback.rs` 各写了一遍，逐字输入一段文字的代码在 `menu.rs` 的两个测试和 `popup.rs` 里各写了一遍，`menu.rs` 还连着画了两次同一帧；`sync.rs` 在返回 `Result` 的测试里用 `unwrap()` | 已修：`stage` 和 `type_in` 移到 `tests.rs` 共用，去掉重复的一帧，`unwrap()` 改为带说明的 `?` |
| `apps/client/src/desktop/movie/tests.rs`（测试代码） | 全文；查出一处：不带后台线程的视频会话在 11 个测试里各写一遍，经 FFmpeg 读片的解码器在 7 个测试里各写一遍 | 已修：改用 `idle_session` 和 `ffmpeg_decoder` 两个辅助函数；本机装有 FFmpeg，连同默认忽略的 29 个测试全部重跑通过 |
| `apps/client/tests/` 下的 `audio.rs`、`exchange.rs`、`preview.rs` 与 `audio/` 下的 4 个文件（测试代码） | 全文；查出一处：16 位 PCM 的 WAV 文件头在 `tests/audio.rs`、`src/audio/device/tests/levels.rs`（两处）、`src/audio/track/recording.rs` 和 `src/desktop/outputs/tests/levels.rs` 各手写一遍 | 已修：改用 `tests/support/wav.rs` 的 `pcm16`；`preview.rs` 顺手去掉一处多余的 `PlayfieldKind` 引入；默认忽略的 ALSA 输出测试也重跑通过 |
| `apps/client/src/` 下其余 25 个测试文件：输出设备、预编辑、校准、编辑器、视频、转换与下载、同步读数、启动、音频格式、音轨、设备混音、曲库界面、曲库、诊断、歌曲、备份与恢复、档案、桌面诊断、桌面窗口外的界面测试和视频会话的系统与交互测试（测试代码） | 全文；查出两处：找出画面中谱面区域的代码在 `desktop/tests.rs` 和窗口测试里各写一遍，拆开示例谱包的代码在两个背景视频测试里各写一遍；等曲库后台工作结束的循环在 `library/tests.rs` 和 `convert/tests.rs` 各写一遍。另看过而保留：几处在画面文字里查找某句话的短写法，各处判断方式不同；`profile` 的错误类型不实现标准错误接口，所以测试里对它用 `unwrap` | 已修：改用 `Scene::stage_area`、`unpacked_demo` 和 `Model::wait_for_library`；桌面端测试连同默认忽略的视频测试全部重跑通过 |
| `apps/client/src/desktop/backups/settings.rs` 的测试模块（重读，计入写在源文件里的测试模块） | 两端共用的偏好样例只检查桌面端备份恢复后每项还在，没有检查样例和恢复前的值不同；桌面端默认语言跟随系统，样例的语言正好等于起点时，即使桌面端丢掉这一项测试也能通过 | 已修：起点固定为中文，先断言样例每一项都和起点不同；样例的说明同步改写 |
| 首批网页端测试脚本 47 个，包括 `apps/client/tests/` 下除另列的 5 个以外的 39 个，`crates/wasm/tests/` 下除 `smoke.mjs` 以外的 6 个，`crates/wasm/release/test_consumer.mjs`，`tests/player-checks/reviews.test.cjs` | `preferences.test.mjs` 只核对共用偏好样例能经网页备份往返，没检查样例是否包含每一项偏好、是否与网页默认值不同，样例漏项或等于默认值时测试照样通过；`mp3.test.mjs` 有一处连续两个空行 | 已修：两端都补上“样例包含每一项偏好且每项不同于默认值”的检查（`1bf33a7e`），删掉多余空行（`c462d821`）。`wave.test.mjs` 和 `loop-audio.test.mjs` 各有一个 `decoder()`，读后确认两者模拟的解码结果不同，保留 |
| `tests/player-checks/viewer/app.js`、`reviews.js` | 全文，核对 11 个入口、定格图和循环、文件指纹、草稿恢复、记录导入导出 | 读完，无问题。导入先校验整批记录，已有草稿不会被覆盖，链接只使用本地构建结果 |
| `tests/player-checks/build.py`、`reference.py`、`verify.py`、`test_build.py` | 全文，独立时钟把负拍算成第 0 拍，PEC 只检查指令存在，PEZ 的声明与另一行冲突时仍会通过 | 已修，按首段 BPM 反向积分，检查两条线四组初值的时刻和字段数，四个固定资源字段各仅一次。复现原先漏掉的 13 个反例后重建全部样例 |
| `tests/player-checks/autoplay.py`、`burst.py`、`grid.py`、`motion.py`、`pixels.py`、`probe.py` | 全文，核对判定时刻、烟花、校准图、父子线、像素与独立读回。两处 `zip(strict=True)` 需要 Python 3.10 | 已修，配对前已有等长检查，保留检查并恢复 Python 3.9 可用的调用 |
| `tests/player-checks/unary.py` | 全文，C 区之外多一块透明度为 0.1 的 Drag，五种转换都漏报 | 已修，覆盖 C 和 B7 的重叠与收尾，在纵向 ±500 内逐个排除多余块。五条路径均核对了 URG 的 200 帧 |
| `tests/player-checks/synthesize.py` | 全文，解码后少 1,200 个采样或中间有非有限值也能通过音轨检查 | 已修，独立核对实际采样数和有限性，补两个反例，复查两条音轨的 98 个起点 |
| `apps/client/tests/storage_server.py` | 全文，核对回环地址、进程回收、帧编号、稀疏时间轴与音频尾段 | 读完，无问题。四段自制视频和存储检查都只写入临时目录，服务随浏览器检查结束 |
| `apps/cli/release/test_package.py` | 全文，同一程序名写两次时，打包会拒绝，运行前却只检查最后一项 | 已修，两步共用归档成员检查。分别用 ZIP 和 tar.gz 验证重名、链接、错误权限、空文件与缺项 |
| `crates/wasm/examples/worker/test_bundle.py`、`crates/wasm/release/test_npm_package.py` | 全文，核对单文件页面的模块引用和内嵌声明、路径映射、包清单、导出和归档 | 读完，无问题。原有测试覆盖外部资源、许可、路径泄漏、重复项与已有文件，10 项通过 |
| `crates/wasm/tests/offline_converter.py` | 全文，原测试只覆盖发送时同步报错。Chromium 丢失消息时挂起，其他浏览器重试时没有原谱，单独预览中断时无重试入口 | 已修，按 [D917](../decisions/901-1000.md#d917) 真实分发事件。三个引擎从磁盘验证读入、切换难度、定位、转换重试和下载包内的曲目及音轨 |
| `apps/client/tests/conversion_case.py`、`diagnostics_case.py`、`library_case.py` | 全文，对照成品逐项读回、诊断脱敏与筛选、曲库输入法、键盘和触摸返回 | 读完，无问题。转换下载和逐项解包均与 CLI 比较，报告不接触真实剪贴板，曲库数据在独立配置构造 |
| `apps/client/tests/playback_case.py`、`playback_output.py`、`test_playback_output.py` | 全文，核对循环时钟、定位前后连续采样、低电平段、音量和路由。只取两声道较大值会把单边耳机当作正常的居中试音 | 已修，按每一声分别核对双声道同时同相的帧数。修复前漏报的五组反例均已拒绝，保留量化误差容限 |
| `apps/client/tests/pwa_check.py`、`test_build_web.py` | 全文，检查两处安装、更新失败与离线重启、模块分组、资源清单和许可 | 读完，无问题。静态检查另有浏览器实际解码图标和旧窗口升级的回归测试，Linux 使用临时桌面配置 |
| `apps/client/tests/test_build_desktop.py` | 全文，核对可执行文件、授权、签名、目录、自检报告和快照。只检查 PNG 开头会接收没有像素的文件 | 已修，核对固定 RGBA8 输出的块、校验值、结束位置、解压长度和逐行滤镜。九个漏报反例现均失败，实际播放器两张图均通过 |
| `apps/client/tests/player.test.mjs` | 全文，逐个核对切谱取消、异步指令乱序、定点续播、A–B 端点、负前奏、音视频唤醒、晚到画面、快速暂停 | 读完。模拟音源先带结束时刻排队，立即中止时再无参数调用 `stop()`，与暂停和拖动后的断言相符。未发现新问题。 |
| `apps/client/tests/loop-mixer.test.mjs` | 全文，核对换歌、裁切、解码取消、变速 Worker 回收、音频时钟和 A–B 跨圈补排。换歌用例的两首歌产生相同样本，只检查解码次数与片段长度，错播第一次的结果也会通过 | 已修，两次解码返回不同幅度，检查播放缓冲的每个样本。加测同一烟花跨圈复用、端点与暂停 |
| `apps/client/tests/video-sync.test.mjs` | 全文，核对 WebM、MP4 的编辑延迟、稀疏循环、播放速率、解码器漂移、提前回调和过期画面。循环缓存用例说会更换视频，实际仅离开循环和关掉视频 | 已补同帧时间、同尺寸的第二段视频。切换时同时持有已缓存画面和待截取画面，核对取消截取、释放像素并重新等待首帧。46 项通过 |
| `apps/client/tests/storage.mjs` | 全文，核对旧库迁移、书签与设置并发、历史清理、原件修复、日志保留、拒写和配额不足。既有用例只检查单次失败后的设置，未覆盖两次连续写入中后一次失败时的引擎 | 复现流速和旋转回退不完整，修复见 [D928](../decisions/901-1000.md#d928)。在 `browser_check.py` 验证真实事务、引擎参数、重开面板和新草稿 |
| `apps/client/tests/media.test.mjs` | 全文，核对解码回退、共享音轨、波形、端点、延迟定位、设备中断、校准、视频与打击音。单独运行时有 5 项假定更早的用例已经隐藏提示 | 按页面还原媒体节点的默认属性，每个用例开始前保留节点引用并清理状态，收紧晚到媒体的断言。文件内 97 项及共享夹具的另 8 组 203 项均逐项在独立进程通过 |
| `crates/wasm/tests/smoke.mjs` | 全文，核对 JS 绑定、转换回读、交互、双玩法、校准、音频特征及资源管理。原起音断言对任意可迭代结果都成立，测试结束时还有 118 个绑定对象依赖回收器释放 | 复用只读谱面并显式释放对象，临时统计注册与注销后剩余 0 个。10 秒 120 BPM 点击声逐项核对 20 个起音及静音无误报，模拟空返回已从通过变为失败。补非空轨迹与可见音符检查 |
| `apps/client/tests/browser_check.py` | 全文，跟踪离线启动、曲库、面板、键盘与触屏、播放时钟、混音、视频定位、转换、备份和皮肤。扩展混音后滑条顺序变化，重开流速浮层后有两个同名作用域按钮 | 按可访问名称核对音乐和单谱偏移，限定面板内的作用域按钮。`c2653013`、`b0160f30` 修复，Chromium 和 Firefox 完整离线流程通过。WebKit 偶发选谱失败的调查单列在[项目交接](../handoff.md#未查清的-webkit-失败) |
| `crates/renderer/src/svg/gif_frames.rs`（不在 245 个之列，计入其余代码） | 判定线的 GIF 贴图拆成每帧 PNG 时不限帧数，长动图会让 `urg frame` 占满内存 | 已修：所有帧合计超过 2²⁵ 个像素时直接嵌入 GIF 本身，补了测试，D329 同步更新 |
