# Universal Rhythm Game 项目交接

更新于 2026-12-27。**M3 已在 `feat/player` 开始开发，M2 工具链预览版保持 GitHub 草稿，尚未发布。** 按维护者决定，播放器和工具链在该分支上并行推进，无需等待 M2 公开。M2 候选提交 `68e3ede` 的主 CI 和草稿流程均已通过，六个 CLI 归档均已在对应平台和架构运行，详见 [M2 逐项验收记录](development/m2-review.md#草稿候选构建)。

## M3 进展

- 目标见 [M3 验收标准](../VISION.md#m3-验收标准)，设计和验证计划见 [RFC 0004](rfcs/0004-player.md)。分批推送到 `feat/player` 并运行与 `main` 相同的 CI。该分支上的推送不触发发布工作流。
- [网页安装与独立窗口](development/m3-review.md#网页安装与独立窗口)按 [D492](decisions/401-500.md#d492) 修复同一来源的安装标识冲突。Chromium 156 临时资料下通过双目录安装、关服断网启动与分别卸载。离线应用缓存按目录区分，浏览器同源数据仍可能共享。
- [网页安装入口](development/m3-review.md#网页安装入口)按 [D499](decisions/401-500.md#d499) 只在用户操作时发起浏览器安装。三种引擎验证了模拟确认与取消。Chromium 两份独立安装核对了下载状态和离线图标。手机系统菜单和实际主屏幕启动待测。
- [网页连续播放与换谱](development/m3-review.md#网页连续播放与换谱)按 [D493](decisions/401-500.md#d493) 分开合成背景，复用分数与判定线文本，跳过隐藏波形。换谱及缩放立即同步滑块，避免首帧前的定位沿用旧范围。
- [网页盘面缓存](development/m3-review.md#网页盘面缓存)按 [D500](decisions/401-500.md#d500) 在 WebGL 2 中复用圆环的固定图形。上限为单张 2,048 × 2,048，超出或分配失败时保留完整绘制。
- [复用网页盘面的颜色附件](development/m3-review.md#复用网页盘面的颜色附件)按 [D523](decisions/501-600.md#d523) 保留能容纳当前盘面的单张图像。指定软件合成时，反复切换两种尺寸每轮只分配两次，仍有超过一秒的画面请求间隔。
- [回调先于循环定时器](development/m3-review.md#回调先于循环定时器)时按 [D525](decisions/501-600.md#d525) 在请求或提交旧画面前处理到期循环。三种引擎已验证故意延迟定时器后先暂停音乐并读时。主线程停顿仍会延后响应。
- [播放性能监视器](development/m3-review.md#播放性能监视器)按 [D501](decisions/501-600.md#d501) 复用播放库的帧率、1% Low 和卡顿统计。已修复取整时钟少计同刻提交，两端按可用空间显示提交前耗时与帧间隔图。网页控制栏隐藏时仍显示实时帧率。 按 [D502](decisions/501-600.md#d502) 加入抽样帧的音符估算和盘面绘制统计，区分提交顶点、缓存复制与 Canvas 2D 路径。 按 [D503](decisions/501-600.md#d503) 在提交画面后观测音乐位置。桌面另列混音队列、回调与欠载，网页分开显示已加载的音乐时长和提示音延迟。 按 [D504](decisions/501-600.md#d504) 分列混音与设备欠载，校准和设备详情仍看合计。 按 [D516](decisions/501-600.md#d516)，设备页另列[上次设备欠载时的队列](development/m3-review.md#设备报告欠载时的队列)，不改变缓冲默认值。
- [D505](decisions/501-600.md#d505) 分别统计进程驻留内存、后端图形分配或绘制资源，以及网页 Wasm 容量与 WebGL 缓冲和缓存。已在 Linux 软件设备上走过 Vulkan 计数和 OpenGL 缺项两条路径。
- [D506](decisions/501-600.md#d506) 增加桌面界面线程 CPU 时间和异步 GPU 绘制查询。按最近一秒平均线程时间，绘制时间单列最近返回的抽样帧。OpenGL 仍使用提交前耗时。
- [D507](decisions/501-600.md#d507) 单列网页 Worker 帧准备耗时和支持 WebGL 计时扩展时的 GPU 盘面耗时。两者计时范围均与桌面端不同。
- [原谱与成品](development/m3-review.md#嵌入原谱的成品回读)按 [D508](decisions/501-600.md#d508) 在两端分别显示恢复成功、原谱不匹配、损坏或缺失。修复网页切换输入格式仍恢复原谱的问题。17 组成品分别以两种方式读取，34 份摘要与 CLI 一致。
- [循环连续操作](development/m3-review.md#循环连续操作)按 [D509](decisions/501-600.md#d509) 把设区间与定位合并为一次，解决网页迟到的定位覆盖新输入、换难度后跳到旧起点和提示残留的问题。
- [网页连续定位](development/m3-review.md#连续定位中的音乐解码)按 [D510](decisions/501-600.md#d510) 避免音乐解码器在定位未结束时再次跳转，解决了恢复的 WAV 在快速设置循环时不再就绪的问题。
- [桌面圆环绘制](development/m3-review.md#桌面圆环绘制)按 [D511](decisions/501-600.md#d511) 跳过细圆环中间的空白区域。软件 Vulkan 与 OpenGL 各对比 11 种尺寸，单通道最多相差 1。监视器按实际分批统计顶点数和绘制次数。
- [网页画布尺寸与循环边界](development/m3-review.md#网页画布尺寸与循环边界)按 [D512](decisions/501-600.md#d512) 在播放时分帧查询上一帧的图形命令。强制软件合成的两轮测试中，循环定位晚于目标超过 100 ms 的次数从 15 次降至 0 次。仍有画面请求间隔超过一秒。 现在切换布局导致请求失效时，仍会按最后一次实际提交判断是否需要等待。
- [Linux 桌面测试覆盖率](development/m3-review.md#linux-桌面测试覆盖率)已纳入私有音频输出、软件绘制和视频测试。常规测试和两组隔离测试合并到一次报告中，系统默认音频输出测试仍手动运行。
- [监视器开销和连续播放](development/m3-review.md#监视器开销和连续播放)记录 1.5 倍速、定位、换视图的两端软件设备实测。桌面两个后端各播放 305 秒，均完成 60 次切换。浏览器的媒体位置可能超过 B，需结合页面响应、声音输出和时钟读数继续查。
- [网页播放时钟](development/m3-review.md#网页播放时钟)按 [D494](decisions/401-500.md#d494) 在音乐前进时逐渐校正宿主时间。Chromium 软件绘制整曲重新定位从 5 次减少到 0 次。保留停滞和跨圈保护。
- [M3 验收记录](development/m3-review.md)按范围记录测试结果和待验证环境。已接入独立音符流速、圆环路径索引及下落式画布筛选，附《Unary》帧数据基准测试。 圆环转下落式时按递增 ID 查找 Flick 目标，用区间最小值查找首个空闲的辅助判定线组。见[Flick 和演出判定线](development/m3-review.md#flick-和演出判定线)。
- 两端共用 `urg_client::stage::Stage` 和 `urg_renderer::batch::Batch` 输出绘制实例，包含扇形分支、滑条星星、Hold、打击特效和模拟轨迹。已验证绘制列表的定位一致性。CI 已覆盖九项兼容目标和两种 URC 的[原生与网页绘制对照](development/m3-review.md#原生与网页绘制对照)，已修复箭头恰在折线顶点时的方向分歧，以及 Advanced 和 Expert 的直径滑条落在判定区边界时 Drag 时间相差一格的问题。
- 判定线 Hold 的打击特效改为按序号定位，已复现并修复松手多闪一次的问题，覆盖极小倍率（[D462](decisions/401-500.md#d462)）。
- [演示判定](architecture/README.md#urg-gameplay)已支持按歌曲秒数查询两种玩法的判定、Combo、分数或达成率。已对照下落式全自动判定，覆盖同时音符、假音符、重叠按键、隐藏 Slide 头和多路径。修复了自然播完后直接重播无效的问题。
- [客户端核心](architecture/README.md#urg-client)已接入双视图、难度切换、时间轴步进、变速与循环。用《Unary》验证原生 PEZ 的 1,024 个判定、ADX Re:Master 的 1,111 个判定及演出策略导出的 PEZ 的 1,770 个判定。转换后的 234 个假音符不计分，已检查五个时刻的 Touch 图形数量。
- [桌面同包切换](development/m3-review.md#桌面同包换难度)按 [D477](decisions/401-500.md#d477) 复用原谱、共用曲绘和音乐分析，切换到不同资源时单独处理。选择失败不替换旧预览。
- `urg_client::exchange` 与 WebAssembly 客户端绑定已接入原始成品回读，覆盖显式选择难度、四种 PEZ 编码、打包、解包及外置资源。分支 CI 已扩至 17 组转换，按相同输入对照 CLI 与网页绑定的报告、包内文件和成品时间，见 [M3 验收记录](development/m3-review.md#转换和网页绑定)。
- [网页播放器](development/README.md#m3-网页播放器)已可从源码构建。WebGL 2 和 Canvas 2D 共用相同绘制列表。专用 Worker 负责解析、预览及转换。已接入本机曲库、书签、混音、时间轴、分组离线下载和图形化转换，已实测停止服务器后重新打开曲库及转换页。操作见[用户手册](user-guide.md#m3-网页播放器原型)。
- [Firefox 与 WebKit 离线回读](development/m3-review.md#firefox-与-webkit-离线回读)已覆盖关闭服务、退出浏览器后重开、定位、下载与成品预览。按 [D475](decisions/401-500.md#d475) 解决 Firefox 大文件音乐不就绪，按 [D476](decisions/401-500.md#d476) 避免 WebKit 把离线缺样例报告为页面错误。移动真机与系统菜单仍待验证。
- [网页同包换难度](development/m3-review.md#网页同包换难度)按 [D478](decisions/401-500.md#d478) 保留相同媒体的加载和波形任务。浏览器检查增加五个难度连续切换、重新选择原件及定位到音乐最后一秒。
- 网页端按 [D479](decisions/401-500.md#d479) 在音乐元素首次加载失败、独立解码成功时使用有大小限制的本机临时 WAV。重新选择原件仍会优先读取原始音频。见[网页音乐恢复](development/m3-review.md#网页音乐恢复)。
- [网页音乐结束与重新播放](development/m3-review.md#网页音乐结束与重新播放)按 [D527](decisions/501-600.md#d527) 修复 WebKit 中临时 WAV 跳到谱面结尾后无法重播。继续重复曲库操作时，第 119 次打开 ADX 触发 `stalled`，45 秒仍未读到元数据。
- [网页音乐首次读取停滞](development/m3-review.md#网页音乐首次读取停滞)按 [D528](decisions/501-600.md#d528) 在加载元数据之前对本机音源重读一次。连续停滞才转为临时 WAV 或不带音乐的预览，同包共享音源不重复尝试。 Linux WebKit 连续打开 250 次均收到元数据，其中 ADX 和 PEZ 各有一次停滞后成功重读原件。
- [网页音乐输出恢复](development/m3-review.md#网页音乐输出恢复)按 [D535](decisions/501-600.md#d535) 允许在输出恢复后暂停再播放，重试已读过的音乐。Firefox 空输出下已核对连续拖动、暂停、换谱和等待超时。
- [网页 M4A 曲尾](development/m3-review.md#网页-m4a-曲尾)按 [D544](decisions/501-600.md#d544) 在单轨 MP4 声明裁短时约束播放、波形和临时 WAV，防止 Firefox 在音乐结束后播出被裁去的部分。
- [网页 MP3 首尾填充](development/m3-review.md#网页-mp3-首尾填充)按 [D545](decisions/501-600.md#d545) 只补偿确实保留填充的解码器。Linux WebKit 的 14 份带标签文件均对齐。Firefox 低采样率单声道变码率音频的独立解码可能偏短。
- [网页音乐时长晚到](development/m3-review.md#网页音乐时长晚到)按 [D546](decisions/501-600.md#d546) 在启动时限内复查，之后继续接收媒体事件。Linux WebKit 用短谱打开无 Xing 的 MP3 共 72 次，均读到完整时长。
- [网页 AAC 起点](development/m3-review.md#网页-aac-起点)按 [D547](decisions/501-600.md#d547) 仅在本机离线探测确认重复扣除一包后调整 AAC-LC 预览副本。三种浏览器的 48 kHz 剪辑均恢复为 2.6 秒。
- [网页 MP3 独立解码](development/m3-review.md#网页-mp3-独立解码)按 [D548](decisions/501-600.md#d548) 校验解码偏短的音频。Firefox 中两组共 82 份文件只有 20 份重读，均找回曲尾。
- [网页 MP3 曲尾播放](development/m3-review.md#网页-mp3-曲尾播放)按 [D549](decisions/501-600.md#d549) 仅在暂停且定位完成后采用验证过的副本。Firefox 空设备的 12 次定位录音都保留了两个曲尾标记，副本被拒绝时能恢复原件。
- [时间轴缩放与稀疏音符](development/m3-review.md#时间轴缩放与稀疏音符)按 [D550](decisions/501-600.md#d550) 修复窄屏漏画。三种浏览器各检查 640 个波峰和 640 个密度标记，均完整显示。桌面已覆盖跨零、末列和小数边界。
- [桌面波形的最后一帧](development/m3-review.md#桌面波形的最后一帧)按 [D551](decisions/501-600.md#d551) 保留曲尾并按实际帧数加权。覆盖短音频、流式 WAV、WebAssembly 分析接口和负时间缩放。
- [网页媒体结束后收到旧画面](development/m3-review.md#网页媒体结束后收到旧画面)按 [D552](decisions/501-600.md#d552) 防止重复曲尾。三种引擎各三次延迟回执试验，均只播放一次。
- [网页音乐最后一段输出](development/m3-review.md#网页音乐最后一段输出)按 [D553](decisions/501-600.md#d553) 给自然曲尾限时输出，谱面和提示音继续。Firefox 两种谱面长度共 32 次定位均录到四个标记。
- [网页变码率 MP3 定位](development/m3-review.md#网页变码率-mp3-定位)按 [D554](decisions/501-600.md#d554) 用核实过的本机 WAV 预览。三种引擎录到四个标记的次数从 40/48 提升到 48/48，原文件、收藏和导出不变。
- `Player::sample` 分开处理音乐时间和画面校正，已修复循环读取上一圈音频、提示音越界、暂停后视频元数据晚到和重播跳过负时间前奏的问题。见[时钟测试](development/m3-review.md#双视图与时钟)。
- 网页端按 [D480](decisions/401-500.md#d480) 在没有画面回调时检查 A–B 循环边界，位置与视频校正仍由 Rust 播放器给出。[网页循环边界](development/m3-review.md#网页循环边界)记录三种引擎的媒体进度。
- [网页音乐起播](development/m3-review.md#网页音乐起播)按 [D481](decisions/401-500.md#d481) 等待音乐实际前进，再恢复视频、提示音和循环计时。无音乐时仍可直接播放。Firefox 短循环能播到接近终点。
- [网页短循环](development/m3-review.md#网页短循环)按 [D497](decisions/401-500.md#d497) 修复起播后音乐再次停住导致漏播后半圈的问题。首拍仍可及时排队，复核有时限。浏览器主线程长时间占用时仍可能延后回环。
- [循环到期后的重新定位](development/m3-review.md#循环到期后的重新定位)沿用 [D480](decisions/401-500.md#d480) 的停播和读时流程，避免迟到的绘制结果把音乐拉回已结束的一圈。
- [网页视频定位](development/m3-review.md#网页视频定位)按 [D483](decisions/401-500.md#d483) 和 [D484](decisions/401-500.md#d484) 减少小偏差引发的反复定位。用带编号的视频验证三种浏览器，修复 WebKit 跳到片尾后停留在旧画面和暂停后自行重启的问题。
- [循环内的视频](development/m3-review.md#循环内的视频)按 [D485](decisions/401-500.md#d485) 保持校正后的边界帧。使用 Rust 采样给出的等待时长和最晚位置，视频在没有新一帧时也能停下和恢复。另按 [D486](decisions/401-500.md#d486) 在暂停定位后等待浏览器提交新画面。
- [网页提示音](development/m3-review.md#网页提示音)按 [D487](decisions/401-500.md#d487) 在没有画面回调时继续按音乐进度排队，处理预滚、视图切换和循环。按 [D488](decisions/401-500.md#d488) 提前准备首拍节点，失败时仍可播放音乐。
- [网页提示音等待输出](development/m3-review.md#网页提示音等待输出)按 [D534](decisions/501-600.md#d534) 在声音时钟运行后才排入打击音和正解音。Firefox 中缺失音频服务时原来约 5 秒内有 31 次无效起音，现在为 0，接回后可以暂停再播放。
- [变速保调](architecture/README.md#urg-audio)已实现立体声重采样和 WSOLA，支持在重叠解码窗口中接续。采用已有 `Speed` 设置，网页端仍用浏览器的变速保调功能。
- 原生目标的 `desktop` 功能已接入 Symphonia 流式解码、增量波形、CPAL 系统输出和同一缓冲区内的循环混音。[桌面音频检查](development/m3-review.md#桌面音频)使用实际谱包和模拟输出，无须声卡。桌面时钟已限制到实际送出的采样。收到设备断开、改道或回调超时后暂停。网页端拦截系统暂停、音频挂起、输出变更和进入后台时仍在途的播放请求。桌面“输出设备”可跟随系统或固定端点，已在 Windows 与 Mac mini 实机用静音核对两种路径。保留首选，离线时只对播放做临时回退。 桌面端按实际端点保存声音延迟、打击音延迟和发声数，见[桌面音画校准](user-guide.md#桌面音画校准)。未实测物理延迟和热拔插。
- [桌面音频加载与缓存](development/m3-review.md#桌面音频加载与缓存)按 [D536](decisions/501-600.md#d536) 提供有预算的分块读取。《Unary》重复定位和循环预热后不再解码。已核对跨块混音。
- [D537](decisions/501-600.md#d537) 让自动预加载复用波形任务，混音期间可从流式切入完整采样。用《Unary》0.75 倍速循环逐帧验证，另测扫描取消、曲目复用和预算回退。
- [桌面音乐加载设置](development/m3-review.md#桌面音乐加载设置)按 [D538](decisions/501-600.md#d538) 显示本机偏好、预算、整曲估算和实际状态。切换时必要的暂停保留当前位置，默认自动、64 MiB。已测小窗交互、重启、备份、安全模式及四种选择的虚拟输出。
- [流式短循环和欠载](development/m3-review.md#流式短循环和欠载)按 [D539](decisions/501-600.md#d539) 在滑动窗口保留不超过 2 秒的循环。调试版虚拟输出实测两段循环的混音不足从 20 和 43 次降到 0，设备仍会在有排队数据时报告欠载。
- [桌面循环的采样边界](development/m3-review.md#桌面循环的采样边界)按 [D555](decisions/501-600.md#d555) 保留起点、排除终点。五组速度和输出采样率各连续核对 32 圈，主动定位到 B 之前仍可听到最后一个采样。
- [包内资源损坏与缺失](development/m3-review.md#包内资源损坏与缺失)按 [D556](decisions/501-600.md#d556) 分别处理。已核对 URC、PEZ 和 ADX。校验失败时仍可看谱或导出单独谱面。写出带资源的谱包前须更换谱包或一并选择对应文件，重新导出后已核对替换内容。
- [URC 重打包与完整解包](development/m3-review.md#urc-重打包与完整解包)按 [D557](decisions/501-600.md#d557) 对齐 CLI 和图形界面。单次、管道和批量重打包只复制引用文件，试运行与正式转换给出一致的缺件警告。完整解包仍检查附加文件。
- [PEZ 缺件补选](development/m3-review.md#pez-缺件补选)按 [D558](decisions/501-600.md#d558) 保留缺失声明供补选。按路径核对部分修复、同名冲突、解锁视频与成品回读。
- [无信息文件的 PEZ](development/m3-review.md#无信息文件的-pez)按 [D559](decisions/501-600.md#d559) 在 ZIP 缺少明确格式标识时参考 `.pez` 扩展名。已核对桌面播放、独立转换器、网页 Worker 和 CLI 成品。
- [包内原谱校验失败](development/m3-review.md#包内原谱校验失败)按 [D560](decisions/501-600.md#d560) 在请求恢复时提示原谱无效并保留成品。未请求恢复时，PEZ 和 ADX 读取器不读附带原谱。
- [CLI 按曲目读取谱包](development/m3-review.md#cli-按曲目读取谱包)按 [D561](decisions/501-600.md#d561) 选读 PEZ 和 ADX。两种原谱策略均用网页与 CLI 对照。文件与管道输入另核对多关卡选择、资源损坏、批量试运行和正式写出。
- [网页解包与单文件下载](development/m3-review.md#网页解包与单文件下载)按 [D562](decisions/501-600.md#d562) 读完所有条目再显示清单，按需分块保存所选文件。三种浏览器已核对末项损坏、翻页、空文件及同名不同目录。
- [网页连续选谱](development/m3-review.md#网页连续选谱)按 [D563](decisions/501-600.md#d563) 让改选和换页取消待处理的输入。首次从转换页点播放器可直接预览，转换页会保留原输入。临时曲库重选区分文件不匹配与本机原件损坏。
- [桌面起播前的解码](development/m3-review.md#桌面起播前的解码)按 [D540](decisions/501-600.md#d540) 跳过播放实例用不到的曲首窗口。已测不同采样率、流式、分块、曲中起播和静音。
- [AAC 重复定位](development/m3-review.md#aac-重复定位)按 [D542](decisions/501-600.md#d542) 重建 AAC 解码器，消除相同定位时前一段音频对感知噪声替代的影响。
- [M4A 音乐起止位置](development/m3-review.md#m4a-音乐起止位置)按 [D543](decisions/501-600.md#d543) 对齐单段原速 AAC 的桌面播放与波形。16 秒变频信号与原件对照，三处均由晚 1,024 帧变为无偏移。缺少声明时保留原始采样。
- 2026-12-26 按 [D463](decisions/401-500.md#d463) 接入桌面输出参数协商与本机存储。已修复大回调必然耗尽待播队列的问题，见[桌面音频](development/m3-review.md#桌面音频)。在[输出设备的齿轮页](user-guide.md#播放控制与设置)可设置采样率和缓冲帧数，查看上次播放采用的参数与最近回调长度。校准开流前核对端点，试听发现设备或参数改变时仅清除声音测量。
- “缓冲帧数”按 [D473](decisions/401-500.md#d473) 增加低延迟选项，保存预设并按实际采样率重算。只在有合适请求时提供，继续区分请求、回调和实测延迟。当前桌面后端不请求独占访问。
- 低延迟播放遇到接连欠载时按 [D474](decisions/401-500.md#d474) 在同一端点暂用自动缓冲，从可听位置继续。设备失效或无法确认时暂停，不向其他设备自动送音。Linux 隔离输出已覆盖两种采样率、连续欠载、断开和手动重开。
- Linux 声音启动恢复见 [D464](decisions/401-500.md#d464)。[虚拟输出检查](development/m3-review.md#桌面音频)通过私有 PulseAudio 空输出和 ALSA 验证正常开流、断开、临时回退和重连。未接入真实声卡。
- 按 [D465](decisions/401-500.md#d465) 修复后一个缓冲区延迟变化导致画面倒退的问题。可听时钟逐段前进，播放和定位时先备齐首个周期。验证见[桌面音频](development/m3-review.md#桌面音频)。
- [桌面输出延迟](development/m3-review.md#桌面输出延迟)按 [D495](decisions/401-500.md#d495) 单独显示回调的预计输出等待时间和欠载次数。最后一次播放的结果保留在对应设备页，累计时差仍用于播放同步。
- [桌面窗口中的设备选择与校准](development/m3-review.md#桌面窗口中的设备选择与校准)实测两台虚拟输出，核对重启、离线回退、校准拒绝替代设备与采用建议。按 [D529](decisions/501-600.md#d529) 在从详情页用键盘返回时聚焦原设备，选中后可接着调整校正方案。
- [桌面试听时设备离线](development/m3-review.md#桌面试听时设备离线)按 [D532](decisions/501-600.md#d532) 撤销旧声音测量及建议。已用虚拟输出核对接回后仅测声音、主动采用及重启读回。
- 播放中切换视图和调音可用 `Output::update_mix`，不重设播放时钟或清空待播队列。定位、变速和改变循环区间用 `Output::apply` 开始新的输出。混音器已接入 `Plan::set_output_profile` 的打击音延迟与发声数，见[桌面音频](development/m3-review.md#桌面音频)。
- [桌面播放器](development/README.md#m3-桌面播放器)已接入 winit、Taffy、wgpu、glyphon 和原生音频。可打开《Unary》及本地文件，支持双视图、自动演示、时间轴、设置和离屏 PNG。已验证 Windows Vulkan 独显与 DX12 软件渲染，检查范围见[桌面画面与操作](development/m3-review.md#桌面画面与操作)。
- [桌面转换页](user-guide.md#桌面转换页)已接入本地异步读取、检查、打包和解包、报告导出、成品回读和跳转。与网页共用诊断解释和转换流程。覆盖《Unary》两个方向和失败后恢复，见[验收记录](development/m3-review.md#桌面转换)。
- 两端[按回读结果定位](rfcs/0004-player.md#成品定位)到相应难度、玩法和成品时间。已核对双玩法 URC 的负时间前奏和零偏移。桌面和网页用相同的 11 组输入与 CLI 核对包内文件和报告，见[实际转换界面对照](development/m3-review.md#实际转换界面对照)。
- [时间轴](architecture/README.md#urg-playback)在小节、拍和帧的边界查找用二分法兜底。已覆盖密集网格的双向步进、节拍器分段和超出整数范围的时间值。
- [触摸回放](architecture/README.md#urg-gameplay)已限制极慢倍率下的事件数和移动 Hold 的采样量。Rust 调用者需要处理 `auto_touches()` 的 `Result`。Wasm 已覆盖拒绝超大回放后保留原输入。 主 CI 另行编译检查 `fuzz/` 下所有目标，避免遗漏主工作区之外的调用者。
- [桌面输入](development/m3-review.md#桌面画面与操作)已接入手指滚动、滑块水平拖动和时间轴实时定位，Tab 可自动滚到屏外控件。已验证窗口事件路径，仍需触摸屏真机验收。
- 桌面端[本地设置](user-guide.md#m3-桌面播放器原型)已接入 `settings.json`、自定义目录、便携和临时模式。后台合并写入，检测并发冲突。截图默认隔离，显式目录只读。
- 桌面垂直同步支持开启、关闭、自适应和快速。按当前窗口的能力选择呈现模式，保留用户选择，兼容旧开关和备份。Windows 软件设备已完成隐藏窗口呈现测试，详见[桌面画面与操作](development/m3-review.md#桌面画面与操作)。
- 桌面端支持指定渲染后端、初始化失败后重试和手动兼容模式。“当前运行环境”可导出设备类别、图形能力及失败步骤。恢复设置时保留本次的图形和视频覆盖值。已验证设备失联后在原窗口重建并保留谱面位置，重试次数有上限。 Mac mini 在 `d4bd39d` 上通过工作区测试和 Metal 回退快照，注意[图形依赖的 Rust 兼容性警告](development/m3-review.md#桌面画面与操作)。
- 桌面曲绘按 [D471](decisions/401-500.md#d471) 在后台按需解码，切换谱面时丢弃过期结果。离屏快照和安装自检仍同步载入所需图片。[软件绘制首帧实测](development/m3-review.md#桌面首帧实测)中，曲库中位数从 593 降至 226 毫秒。后台资源此时可能仍在加载。
- 两端都按 [D472](decisions/401-500.md#d472) 汇总当前曲目缺失或损坏的音乐、曲绘和视频，保留看谱和定位。按 [D541](decisions/501-600.md#d541) 区分音乐不可用与整个音频输出不可用。桌面端已实测[缺音乐时的提示音](development/m3-review.md#缺音乐时的提示音)和静音。安装自检保留原始错误。见[缺损媒体](development/m3-review.md#缺损媒体)。
- [桌面曲库](user-guide.md#桌面曲库)使用 SQLite 保存谱包索引。支持搜索、筛选、排序、各难度书签、最近记录、重选临时文件和主动收藏原件。两端共用内置包元数据和散装媒体排序，见[验收记录](development/m3-review.md#桌面曲库)。 Mac mini 实测已修复系统临时目录别名使 SQLite 拒绝打开曲库的问题，保留数据库文件本身的链接检查。
- `urg-storage` 的完整、增量和部分恢复规划已校验清单 ID、总大小、路径和类别范围，Rust 与 WebAssembly 共用。[播放器备份模块](development/m3-review.md#离线备份)已接入[桌面设置页](user-guide.md#桌面离线备份)，可按类别导出、预览和恢复。[网页端](user-guide.md#网页离线备份)已接入同一套 ZIP 规则、旧库迁移和分项恢复。已验证 IndexedDB 和 OPFS、并发冲突、修复损坏的浏览器副本，以及原生完整包与网页增量包互导。
- [桌面归档](development/m3-review.md#桌面归档)已在 Debian 13 复核来源、锁文件、自检和离屏快照。[Linux 文件对话框](development/m3-review.md#linux-文件对话框)已通过 GTK 门户验证读取、保存、增量、多选、取消、确认恢复和重启后再导出。无门户时已用 Zenity 保存和读取完整包。两端的恢复预览均以谱包计待补原件，桌面端另修正了备份、转换和音频设置的英文单复数。
- [已有谱包缺件](development/m3-review.md#已有谱包缺件)按 [D513](decisions/501-600.md#d513) 核对当前可用文件，修正匹配记录漏报缺件、不能重选文件的问题。预览后补回的原件也会使预览失效。三种浏览器的持久资料目录各通过 79 项存储检查。
- [WebKit 临时会话](development/m3-review.md#webkit-临时会话)按 [D514](decisions/501-600.md#d514) 处理 IndexedDB 拒绝 Blob 的情况。三种浏览器各用三种存储环境通过 86 项检查，包含拒绝写入和并发修复。
- [桌面原件修复](development/m3-review.md#桌面原件修复)按 [D515](decisions/501-600.md#d515) 预告可修复的损坏文件数。确认恢复原件后保留损坏副本，复查时发现文件内容变化则要求重新预览。仅恢复曲库和日常收藏都不替换损坏文件。
- [桌面窗口和网页离线互导](development/m3-review.md#桌面窗口和网页离线互导)已验证 Linux GTK 导出的 ADX 备份在未下载样谱的三个浏览器中重开，桌面端可读取网页完整包和网页增量。新增 [CI 检查](development/README.md#m3-网页播放器)从 Rust 原生 ZIP 开始，经过实际网页界面和下载流程。
- [桌面键盘恢复](development/m3-review.md#桌面键盘恢复)按 [D517](decisions/501-600.md#d517) 在确认时聚焦取消。320 × 280 的中英文窗口已用键盘选包、预览、取消、确认并核对修复前后的文件。
- [网页键盘恢复](development/m3-review.md#网页键盘恢复)按 [D517](decisions/501-600.md#d517) 聚焦预览摘要，重算后保留类别焦点，取消后回到恢复按钮。已在三种浏览器的 320 × 280 视口验证按键、按钮边界和离线恢复。
- [网页备份的打开和重试](development/m3-review.md#网页备份的打开和重试)按 [D605](decisions/601-700.md#d605) 处理暂停未完成时关闭弹窗、存储恢复后重试和多个标签页的独立设置。
- [换视图和换谱时的曲库操作](development/m3-review.md#换视图和换谱时的曲库操作)按 [D606](decisions/601-700.md#d606) 保留同一难度正在保存的书签和校正，隔离先前难度的操作。
- [网页曲库键盘返回](development/m3-review.md#网页曲库键盘返回)按 [D518](decisions/501-600.md#d518) 修复地址变化导致的焦点丢失。三种引擎已核对原难度、谱包卡片、排序变化、空筛选和触摸返回。
- [桌面曲库键盘返回](development/m3-review.md#桌面曲库键盘返回)按 [D518](decisions/501-600.md#d518) 区分打开时的难度与之后切换到的难度。已核对内置 ADX、后台读取 Simai、收藏筛选与触摸重开。
- [桌面连续选谱](development/m3-review.md#桌面连续选谱)按 [D564](decisions/501-600.md#d564) 让换页和改选取消未收齐的拖放。曲库后台读取时只保留最新的待选曲目，正在写入的收藏仍可完成。 按 [D565](decisions/501-600.md#d565)，首次点击播放器标签可直接选谱预览，返回后保留转换页输入。
- [桌面转换时改选文件](development/m3-review.md#桌面转换时改选文件)按 [D566](decisions/501-600.md#d566) 保留最后一组选取路径。保存或解包失败不切换输入。Linux 上已验证在校验含 9 万音符的自制 Simai 谱面时再拖入两份文件。
- [桌面后台准备预览](development/m3-review.md#桌面后台准备预览)按 [D567](decisions/501-600.md#d567) 把本地原件读取、核对及播放器准备移到后台。保留上次难度，取消不记入最近记录。Linux 窗口已实测大谱面打开时切页、改选、取消和关闭。
- [转换页读取原件](development/m3-review.md#转换页读取原件)按 [D568](decisions/501-600.md#d568) 在后台读齐文件再开始校验。缺少附件时保留旧成品，解析失败时保留新文件供改选格式。
- [转换成品后台预览](development/m3-review.md#转换成品后台预览)按 [D569](decisions/501-600.md#d569) 复用后台场景准备。核对选中难度、原生视图、负时间定位、键盘返回和保存或解包期间留在转换页。
- [桌面共用配套文件](development/m3-review.md#桌面共用配套文件)按 [D570](decisions/501-600.md#d570) 在预览、转换与输入之间共用附件内容。替换资源后旧引用仍可用。
- [桌面预览中途改选](development/m3-review.md#桌面预览中途改选)按 [D571](decisions/501-600.md#d571) 在读取和核对原件的分块之间停止被替代的任务。旧预览不更新历史，收藏写入继续完成。
- [桌面准备过程中改选](development/m3-review.md#桌面准备过程中改选)按 [D572](decisions/501-600.md#d572) 在开始解析、建立索引、准备媒体或切到成品指定视图之前检查取消。单次解析仍可能运行到结束。
- [同包准备难度与时间范围](development/m3-review.md#同包准备难度与时间范围)按 [D573](decisions/501-600.md#d573) 复用首个视图的索引，双原生视图继续共用完整时间范围。
- [桌面后台切换视图](development/m3-review.md#桌面后台切换视图)按 [D574](decisions/501-600.md#d574) 在准备期间保留原视图，可定位或撤回。4 万音符样谱中打开设置更快，首次映射本身耗时增加。
- [切换视图时的打击音](development/m3-review.md#切换视图时的打击音)按 [D575](decisions/501-600.md#d575) 从下一采样交接。已经响起的声音可自然结束，不补响已错过或原来静音的声音。
- [复用桌面视图的密度与触发音](development/m3-review.md#复用桌面视图的密度与触发音)按 [D576](decisions/501-600.md#d576) 保留当前难度两个视图的密度和已用播放计划。换难度后清空，使用前仍更新音量和设备配置。
- [桌面同包曲库摘要](development/m3-review.md#桌面同包曲库摘要)按 [D577](decisions/501-600.md#d577) 在准备预览时计算，换难度复用。个人记录仍在安装预览时按最新曲库数据读取。
- [桌面同包难度切换](development/m3-review.md#桌面同包难度切换)按 [D578](decisions/501-600.md#d578) 进入选谱队列。按 `D`、`Shift+D` 或点难度名改选。切回当前项、按 `Esc` 或切页可撤回。完成时才暂停换谱并记录访问。
- [桌面收藏时编辑书签](development/m3-review.md#桌面收藏时编辑书签)按 [D579](decisions/501-600.md#d579) 在后台校验与保存原件，窗口接收后再提交收藏标志，避免同窗写锁冲突。
- [网页连续编辑书签和收藏](development/m3-review.md#网页连续编辑书签和收藏)按 [D586](decisions/501-600.md#d586) 让同页连按依次生效。另一个标签页先添加同位置书签时，本页的添加不会误删其名称。
- [多窗口编辑相邻书签](development/m3-review.md#多窗口编辑相邻书签)按 [D600](decisions/501-600.md#d600) 处理添加与删除。两个窗口同时操作时，桌面端保留已有的名称。两端只删除输入时选中的保存位置，另一窗口移动后的书签会保留。
- [网页书签弹窗的连续操作](development/m3-review.md#网页书签弹窗的连续操作)按 [D604](decisions/601-700.md#d604) 避免保存、删除和跳转完成后重开或关闭其他面板。保留列表焦点，长标签不再把窄窗口撑宽。
- [从曲库打开内置样谱](development/m3-review.md#从曲库打开内置样谱)按 [D580](decisions/501-600.md#d580) 与外部选谱共用撤回和改选流程。启动参数与快照的初始预览仍在首帧前完成。
- [桌面后台预览完成通知](development/m3-review.md#桌面后台预览完成通知)按 [D581](decisions/501-600.md#d581) 先交出选谱或视图结果再唤醒窗口。接收时仍检查撤回，异常退出可由定时检查发现。
- [短任务的等待画面](development/m3-review.md#短任务的等待画面)按 [D582](decisions/501-600.md#d582) 在暂停选择时暂缓额外的提示重绘。快速完成时直接显示结果，改选不重置等待时间。
- [跨端循环与回退对照](development/m3-review.md#跨端循环与回退对照)在原生和 WebAssembly 各核对 1,872 帧。覆盖上一圈和本圈音频位置、变速、回退与自动演示。
- [步进后的小节和拍位](development/m3-review.md#步进后的小节和拍位)按 [D583](decisions/501-600.md#d583) 修复到达小节线仍显示上一小节的问题。原生和网页双向检查《Unary》PEZ 的 70 条小节线。
- [桌面回绕时的画面与计圈](development/m3-review.md#桌面回绕时的画面与计圈)按 [D584](decisions/501-600.md#d584) 统一设备混音、自动演示与视频目标的回绕时刻。复核歌曲中段的短循环、半速至四倍速、主动定位和暂停。
- [网页步进后标记](development/m3-review.md#网页步进后标记)按 [D585](decisions/501-600.md#d585) 用步进返回的位置设置端点、添加或删除书签。已在三种浏览器核对同一轮事件内完成两次步进与标记。
- [网页连续定位的音视频输出](development/m3-review.md#网页连续定位的音视频输出)按 [D587](decisions/501-600.md#d587) 保留各次步进和书签位置，跳过已过期的媒体跳转与提示音。三种浏览器已用 Simai 谱面、WAV 和编号 WebM 对照。
- [首次视频定位](development/m3-review.md#首次视频定位)按 [D588](decisions/501-600.md#d588) 接受早于定位完成事件的目标帧，实测 WebKit 不再为这类回调等满 250 毫秒。视频测试等过一次绘制后再核对编号像素。
- [网页播放中的音视频回环](development/m3-review.md#网页播放中的音视频回环)已用分段测试音确认三种浏览器都会播出 B 后的声音。按 [D589](decisions/501-600.md#d589) 准备裁剪和保调，先通过采样与实际 Worker 测试。
- [网页短循环的实际输出](development/m3-review.md#网页短循环的实际输出)按 [D590](decisions/501-600.md#d590) 在音频线程重复截取的音乐，支持变速保调、暂停、改速、失效回退和换谱。实测三种浏览器的 36 圈中未检出区间外测试音。虚拟输出仍出现过短暂静音。
- [网页短循环的跨圈提示音](development/m3-review.md#网页短循环的跨圈提示音)按 [D591](decisions/501-600.md#d591) 预排下一圈起音。动画帧暂停且回执延后 96 毫秒时，三种浏览器已核对五次回环的提示音时刻。
- [视频调速后的暂停画面](development/m3-review.md#视频调速后的暂停画面)按 [D592](decisions/501-600.md#d592) 同时核对时钟与最后提交的画面。调速后仍在前进时，重开一次本地视频并在元数据就绪后读取最新位置。编号视频已能区分相邻帧。
- [网页长曲循环变速](development/m3-review.md#网页长曲循环变速)按 [D593](decisions/501-600.md#d593) 在原速和不同保调速度间复用同一选段的采样。《Unary》在三种引擎连续改速四次，整曲解码从五次降至一次。
- [网页临时音乐的分段读取](development/m3-review.md#网页临时音乐的分段读取)按 [D594](decisions/501-600.md#d594) 复用浏览器已接受的 WAV。三种引擎用《Unary》在三个难度选四段，共 4.75 秒，均只读取对应采样。
- [保调搜索开销](development/m3-review.md#保调搜索开销)已加入 `pipeline` 基准。桌面与网页共用的变速器在同一重叠区复用采样位置，原生移动窗口对照 504 组，输出逐采样一致。
- [长选段首次保调](development/m3-review.md#长选段首次保调)通过预先试算粗搜候选、提前排除已经超出误差上界的位置加速。在 Firefox 里用《Unary》做 12 轮半速对照，15 秒选段在一秒内返回的次数从 2 次增至 7 次。实际播放超时后仍用原生音乐，保调完成后重新播放无需重算。
- [整段保调与单帧对照](development/m3-review.md#整段保调与单帧对照)已接入网页短循环。三种引擎各 96 对结果逐位一致，15 秒音乐半速的返回耗时中位数均降低。Firefox 仍可能先用原生音乐。暂停后可直接使用已完成的片段。
- [网页连续变速时复用工作线程](development/m3-review.md#网页连续变速时复用工作线程)按 [D595](decisions/501-600.md#d595) 在同一选段短期保留一个小实例。三种浏览器均验证了实际复用、超时、长片段和离开循环时的释放。
- [离开网页播放器时释放保调线程](development/m3-review.md#离开网页播放器时释放保调线程)按 [D603](decisions/601-700.md#d603) 处理页面隐藏、返回曲库、迟到的暂停回复和被延后的定时器。三种引擎均在换回播放器后复用了原速选段。
- [网页 Vorbis 选段](development/m3-review.md#网页-vorbis-选段)按 [D596](decisions/501-600.md#d596) 从原始音乐读取附近的完整页。三种引擎核对了首尾、页边界和非适用格式，WebKit 在部分曲尾多解出一帧时重读原件。
- [网页原始 WAV 选段](development/m3-review.md#网页原始-wav-选段)按 [D597](decisions/501-600.md#d597) 保留原始采样字节，交回同一浏览器解码。三种引擎均核对了 24 份合成信号的首尾及长曲改速时的实际读取。
- [波形生成期间设循环](development/m3-review.md#波形生成期间设循环)按 [D598](decisions/501-600.md#d598) 允许提前读取可核实的选段。三种浏览器的 Ogg 和 WAV 均在波形返回前启动短循环。片段失败时仍等完整分析才重试整曲。
- [桌面临时提示与焦点](development/m3-review.md#桌面临时提示与焦点)按 [D519](decisions/501-600.md#d519) 避开选中项并防止点按穿透。中英文小窗口已实测，触摸中途重绘有事件测试。 按 [D524](decisions/501-600.md#d524) 为键盘焦点加一圈对比色，已选难度和主按钮保留原点击区域。
- [桌面小窗预览](development/m3-review.md#桌面小窗预览)按 [D526](decisions/501-600.md#d526) 将标题、成绩和按钮移到盘面外。320 × 280 仍可点按同包难度与两种视图，竖屏下 Combo 不再挡住下落音符。
- [网页缩放与临时提示](development/m3-review.md#网页缩放与临时提示)按 [D520](decisions/501-600.md#d520) 保留时间轴和播放栏，点按可关闭。已实测 Chromium 100% 至 250% 缩放。
- [网页本谱校正和弹窗提示](development/m3-review.md#网页本谱校正和弹窗提示)按 [D601](decisions/601-700.md#d601) 和 [D602](decisions/601-700.md#d602) 修复快速调节、重置和重开面板时显示旧校正的问题。保存失败后可在弹窗里看到提示，重试成功可清除。
- [桌面转换与键盘回读](development/m3-review.md#桌面转换与键盘回读)按 [D521](decisions/501-600.md#d521) 保留后台任务与成品预览的焦点。GTK 和 Zenity 已分别走通 ADX 转 PEZ 和 PEZ 转 ADX，包内文件与 CLI 逐件一致。
- [网页转换与键盘回读](development/m3-review.md#网页转换与键盘回读)按 [D522](decisions/501-600.md#d522) 返回原成品或对应玩法的起终点按钮。三种引擎已核对点按和键盘交替操作。校验结束后保留已移到导航的焦点。
- `urg-tests` 的文档、样谱与 Schema 从运行时工作副本读取。修复了共用 Cargo 缓存时误查另一副本的问题，已用原错误复现中英文手册章节错位。
- 桌面和网页从同一份 [options.json](../apps/client/web/options.json) 读取倍率、帧率、偏移与选谱限制，浏览器切换到不可选的旧值时恢复默认选项。
- [音画校准](development/m3-review.md#音画校准)的双轮计算、原生混音和 WebAssembly 绑定已通过模拟时序测试，已接入[桌面校准页](user-guide.md#桌面音画校准)和网页端的“音量和同步”。两端允许手动切换全局和四种本机输出方案，校准只在主动采用时写入当前方案。离线备份保留全局校正，不迁移输出方案和端点参数。单谱面画面校正按谱包和难度独立保存，清除最近记录仍保留。两端完整及增量备份已互读，合并时本机非零值优先。
- [网页校准窗口与键盘返回](development/m3-review.md#网页校准窗口与键盘返回)按 [D530](decisions/501-600.md#d530) 让短窗的停止按钮保持可见。三种浏览器共 342 组检查覆盖听节拍、看过线和试听。长按 Esc 不再连带关闭弹窗。
- [网页校准中更换输出](development/m3-review.md#网页校准中更换输出)按 [D531](decisions/501-600.md#d531) 清除旧声音结果和建议。三种浏览器均用模拟输出变更和定时按键核对保留画面、重测声音及保存。
- [网页校准等待声音启动](development/m3-review.md#网页校准等待声音启动)按 [D533](decisions/501-600.md#d533) 限时约 3 秒。Firefox 无音频服务时超时或主动取消，接回私有空输出后均在同页重测、采用并刷新读回。
- [本地诊断](../apps/client/src/diagnostics.rs)的固定事件、筛选、完整日志、可删减报告及保留策略已共用。已修复带引号密钥、JSON Windows 路径和非 ASCII 邮箱的脱敏。[桌面日志页](user-guide.md#桌面日志和诊断)和[网页日志页](user-guide.md#网页日志和诊断)分别使用独立的 SQLite 和 IndexedDB。多窗口写入、筛选导出和报告预览见[验收](development/m3-review.md#本地日志和诊断)。
- [桌面崩溃历史](user-guide.md#桌面日志和诊断)已接入。主线程 panic、致命窗口和图形错误尽力保存在本地，支持单独清理、预览删减、根据原报告生成诊断。未实现异常中止后恢复未保存的工作。
- [网页崩溃历史](user-guide.md#网页日志和诊断)已接入独立 IndexedDB，运行日志与报告分开清理。已验证 68 项浏览器存储检查和历史删减。两端均可单独导出运行环境，不实现自动上传。 已修复桌面与网页旧窗口在新增书签时恢复已清除历史和校正的问题。
- [桌面背景视频](development/m3-review.md#桌面背景视频)已接入可选 FFmpeg 后端，使用共享只读资源和固定取帧网格。默认亮度两端共用，可从备份恢复。已检查 Windows MP4、WebM、GPU 纹理复用与无视频回退。平台原生后端和硬件解码实测尚未完成。
- [网页下载与移除](development/m3-review.md#网页下载与移除)已修复缓存访问失败时不能在线预览、移除后旧请求又写回的问题。样例与可选模块可分别取消，提示随界面语言变化。按 [D468](decisions/401-500.md#d468) 和 [D469](decisions/401-500.md#d469) 处理并发下载和等待启用的新版。已在 Chromium 中核对更新后断网重开的文件。
- [移除中断更新的文件](development/m3-review.md#移除中断更新的文件)按 [D599](decisions/501-600.md#d599) 清理失败更新遗留的副本。启动文件独立保存。三种引擎已核对多标签页移除、连续更新和原缓存迁移，Chromium 另验证两份独立应用关闭服务器后重开。
- [安装后按需下载](development/m3-review.md#已安装窗口中的更新)按 [D496](decisions/401-500.md#d496) 在下载遇到网络或校验错误后，点“重试”检查新版，保留旧窗口。已在 Chromium 156 验证两种安装顺序、等待期间跨窗口移除和关服后的断网启动。
- [站点存储](development/m3-review.md#站点存储)按 [D498](decisions/401-500.md#d498) 展示浏览器给出的用量、额度和持久存储状态，仅在用户主动选择时申请。Chromium、Firefox、WebKit 已核对中英文断网访问和受限时的提示。权限批准和拒绝使用模拟接口。
- 按 [D482](decisions/401-500.md#d482) 核对离线缓存的内容。损坏的文件可以按组补齐，移除下载会取消正在回读的操作，丢失首页或启动脚本时显示恢复说明。见[离线文件回读](development/m3-review.md#离线文件回读)。
- [官方样例链接](decisions/401-500.md#d467)现在可在已有页面打开，刷新和后退时保持链接。未缓存样例时提示在设置中下载。已核对断网重开及缺少可选模块后的恢复。
- [网页离线冷启动](development/m3-review.md#网页离线冷启动)已通过 Chromium 的安装条件检查、关闭服务器和浏览器后重新载入、触控、离线转换与缺失媒体验证。该检查在临时资料目录中运行，不会安装应用。
- [网页背景视频](development/m3-review.md#双视图与时钟)前奏和定位保留曲绘，失败后继续音乐。两端均可关闭视频。已通过 HTML Video 取帧检查和备份恢复后保留设备开关的测试。
- [网页小屏验收](development/m3-review.md#网页播放器实测)已修复进度条和播放按钮超出视口、映射报告入口被盖住与判定文字重叠。Chromium 中两种语言共 544 组布局在 WebGL 2 与 Canvas 2D 下分别通过，仍需手机真机复核。按 [D466](decisions/401-500.md#d466) 修复透明滑块导致的定位偏差和多指干扰，见[触摸定位与浏览器仿真](development/m3-review.md#触摸定位与浏览器仿真)。
- [小屏键盘与弹窗](development/m3-review.md#小屏键盘与弹窗)按 [D489](decisions/401-500.md#d489) 和 [D490](decisions/401-500.md#d490) 保持全屏与弹窗焦点，补齐横屏触摸缩放和 `Z`、`End` 快捷键，核对控件遮挡与长按。
- [快速重开弹窗](development/m3-review.md#快速重开弹窗)按 [D491](decisions/401-500.md#d491) 修复新任务被旧关闭事件取消、试听未及时停止和下载中重开离线页无响应的问题。
- `--safe-mode` 可临时停用图形特性、试调设置及当场切换后端，保护原有偏好。已接入[启动阶段记录](development/m3-review.md#桌面设置保存)与故障后提示。[滑条采样基准](development/m3-review.md#滑条采样与转换耗时)已验证线性遍历并核对全部原生帧输出。
- 滑条、Hold 和 Touch Hold 已按绝对结束时间绘制，同拍的星星头和滑条结尾同时判定。分段滑条的判定、演示、触摸回放和转换已采用[逐段时值](rfcs/0004-player.md#连接滑条的时间和路径)。超长轨迹已覆盖[每条 256 个 Drag 上限](compatibility/conversion.md)、扇形终点和 RPE 导出回读。[变速样谱](../tests/samples/simai/tempo/maidata.txt)已覆盖 Slide 途中升降速的 Drag 间距和三分支终点。极短轨迹舍入后保持原起止范围和终点 Flick 方向。桌面端已分别显示起止时间的最大偏移、位次和假音符变化。[安装自检](development/m3-review.md#安装自检)已覆盖六个难度和两套谱包的成品素材。已实现输出分组和单谱面画面校正，仍需真机检查触摸区域与物理延迟。
- [桌面离线包](development/README.md#桌面离线包)已验证 Windows x64、macOS ARM64、WSL Ubuntu x64 的本机构建、解包自检与渲染。CI 核对六份依赖清单，不创建发布。macOS 只做本机 ad hoc 签名。已补[内置界面字体](development/m3-review.md#界面字体)，在无中文系统字体的 Linux 上重验转换截图。新增界面文字时按[开发指南](development/README.md#更新界面字体子集)核对字表。

## 当前状态

| 部分 | 状态 |
| --- | --- |
| [M1 功能范围](../VISION.md#m1-功能范围) | URC 模型与序列化、时间系统、Simai、RPE、资源打包解包、原格式往返、跨玩法转换（严格与尽力）、校验、错误定位、转换报告、CLI 的 `info`、`validate`、`import`、`export`、`convert`、`pack`、`unpack` 均已实现 |
| [M1 验收的四条路径](../VISION.md#m1-验收标准) | 均有自动化测试，见[跨玩法转换](compatibility/conversion.md#验证) |
| 文档 | [URC 0.1 规范草案](specifications/urc/README.md)、[架构概览](architecture/README.md)、[开发指南](development/README.md)、[兼容性清单](compatibility/README.md)、[Simai](compatibility/simai.md)、[RPE](compatibility/rpe.md)、[PEC](compatibility/pec.md)、[Phigros 官方谱面](compatibility/pgr.md)、[Phira 二进制谱面](compatibility/pbc.md)、[MA2](compatibility/ma2.md)、[Phira 谱面包](compatibility/pez.md) 和 [AstroDX 谱面包](compatibility/adx.md)兼容说明 |
| 播放器实测 | 《Unary》的[工具链结果](compatibility/README.md#unary)和 [Windows 播放器记录](compatibility/player-checks.md#unary)分开维护。待测 AstroDX 直接导入、人工音画同步与手感、两张手写样谱 |
| 规范与验证 | JSON Schema、属性测试、往返测试、模糊测试和基准测试见[已实现功能索引](decisions/progress.md#规范与测试)。 |
| M2 已开始的部分 | 制谱、回放、判定、曲库、插件、命令行与 WebAssembly 等库和工具的实现，见[按功能分组的记录](decisions/progress.md)。 |

## M2 进展

- 文档测试排除仓库根目录的私人 `temp/`，Windows 本地全量测试和 GitHub Actions 三平台检查通过。
- URC 读取并保存未知字段（D388）。已验证改拍位、跨线移动、换序、删除、撤销与打包。没有独立 ID 的事件和 Slide 片段仍有[对应限制](specifications/urc/README.md#编辑后如何对应未知字段)。
- RPE 往返保留 BPM 和事件层的附加字段，替换未知音符、缓动和控制曲线后能正确写回。已用编辑器验证撤销与重做（D389、D390）。
- URC 打包提前检查路径冲突并保护旧文件（D391），同一路径上的外部引用不再被另一个 ID 意外内嵌（D392）。已覆盖 CLI、批量预演和 WebAssembly。
- `read_archive`、解包预演和解包统一检查目录，预演校验每个文件的完整性，解包分块写临时目录（D393）。
- 包内路径校验已提取到仅依赖标准库的 `urg-archive`（D394）。四种格式共用样本验证。[依赖边界](rfcs/0001-archive-paths.md)已采用（D450）。
- 已在 macOS arm64 核对 `0123bf7` 的工作区覆盖率。1,737 项测试通过，行覆盖率 97.77%，区域覆盖率 96.26%。测试卷不区分大小写。
- D1 至 D394 已按编号分卷，保留每项的理由和原有状态。当前进展、验证缺口和待确认事项分别维护。
- CLI 发布打包已改为逐文件验证（D395）。在 macOS arm64 实包中复现并修复旧文件混入，两次独立打包结果一致。Windows ZIP 与 tar.gz 的模拟测试通过。Windows 覆盖率测试产物曾被安全软件拦截，[原因待复核](development/security-alerts.md#已知观察)。
- 修正 [Phira 包的长按遮挡设置](compatibility/pez.md#信息文件)在省略时的处理。独立 PBC 入包时保留启用状态（D396）。
- CLI、Rust 与网页库可以[指定 Phira 包内谱面格式](compatibility/pez.md#写出)（D397），四种编码均有往返测试。待用真实播放器核对。
- 保存的 [HTML 与 JSON 报告](compatibility/conversion.md#报告)已补齐格式读写诊断并脱敏，覆盖同玩法导出、批量和 Web Worker 示例（D398）。
- 报告路径与源谱、资源及目标冲突时在写入前失败，批量转换对输出与报告一起执行 `--existing`，预演也检查同名冲突（D399）。
- 批量多难度导出不再临时写入再删除通用谱面。不同 ID 清理后同名会自动编号并报告，预演也检查谱面与资源冲突（D400）。
- 转换、导入导出、帧预览和录制共用源文件检查，单文件写入先暂存，原封不动复用同一份音乐仍可行（D401）。
- 转换预演和实写都能区分缺失与损坏的媒体，URC 资源流式复制，文件夹及 PEZ、ADX 输出在校验后发布（D402）。
- 批量解包覆盖已有文件夹时，预演与实写先核对原包和目标路径，避免已知冲突时改写其他内容（D403）。
- [离线播放器核对包](compatibility/player-checks.md)可生成 11 份输出、报告和 104 张定格图。两条音轨的 98 个起音均已解码核对，外部播放器表现待实测（D404）。
- 批量转换、打包和解包保护同批其他原谱和资源，预演与实写均覆盖路径别名。修复了只写 `maidata.txt` 时漏掉同层媒体的问题（D405、D406）。
- 批量预演也跟踪上级目录与包内文件，阻止嵌套导出互相改写，拒绝经过输出根目录下的链接（D407）。
- 网页库也识别 `Track.OGG` 等混合大小写的 Simai 素材，Web Worker 的 `keepSource` 在只换格式时同样生效（D408）。
- Web Worker 可复用已读谱面、分难度统计音符并按秒对照编码前的两种玩法，换谱和出错后清除过期结果（D409）。
- 网页库可通过 `mediaPaths` 定位当前难度的媒体，再按需用 `fileBytes` 取得已经加载的文件，Worker 支持单独请求音乐（D410）。
- 浏览器转换示例已接入双向预览、按需音轨、转换选项与诊断报告，见[操作手册](user-guide.md#在浏览器中转换谱面)。真实 Web 绑定在工作线程中读回两首样谱的十种输出（D411）。
- 网页转换器可以[构建为独立离线文件](development/README.md#单文件离线版)，附第三方许可说明，打包前检查本机路径。已验证单个 HTTP 响应就能完成两种样谱的双向转换，仍需核对各浏览器的本地文件限制（D412）。
- CLI [发布脚本](development/README.md#发布-cli)自行编译并在打包前检查已知本机目录。已验证 Windows x64 和 macOS arm64 两种包，其他发布目标仍需在各自环境核对（D413）。
- CLI 探测格式时不再整包读入 ZIP，管道输入的压缩包按块暂存。已核对 URC、PEZ、ADX 的资源与格式优先级，以及文件和管道输入的一致性（D414）。
- `--as-written` 可核对带 `--keep-source` 的成品谱，支持单包、管道、比较、批量校验和批量转换。默认仍恢复未过期的原稿。PEZ 自动寻找谱面时跳过 `urg-source.json`（D415）。
- 文档和风格检查已共用扫描规则，排除根目录的私人文件和网页绑定生成物，并覆盖新增的手写脚本和网页文件（D416）。
- Wasm `Chart.readAsWritten` 支持和 CLI 一样读取包内实际谱面，另有不加载媒体的预览选项。普通 `Chart.read` 的恢复规则不变（D417）。
- Wasm 可用 `Chart.compareTiming` 比较写出前后同一玩法的可判定音符起止时刻，另列假音符和未解析文本。已核对四种 PEZ 内部编码（D418）。
- Simai 和 ADX 导出可查询写出后的难度编号和读回 ID，Wasm 的 `Export.preview()` 直接读回编码后的内容，`takeBytes()` 可一次性取走字节（D419）。
- Worker 支持核对成品，原谱、写出前目标和成品可任取一对预览。两种样谱共 20 份导出已将缓存画面与独立打开文件的帧对照（D420）。
- 网页示例对照原谱、写出前和成品（D421），点击起点或终点偏差可跳到对应位置。PEZ、ADX 可忽略随附原谱重新打开。读回诊断只在页面显示，未加入下载报告。
- D422 和 [RFC 0002](rfcs/0002-playfield-timing.md) 集中单一玩法的索引和时间比较。`urg_playback::timing::TimingProfile` 可复用于多次比较，`chart.notes(chartId?, field?)` 不传玩法时行为不变。
- D423 `urg diff --timing` 已在 Windows 和 macOS 干净副本核对过。内置 Simai 表现优先转 PBC 的第 68 个起点和终点晚 0.5 毫秒，CLI 两端 JSON 相同，四项时间结果与 Wasm 一致。
- D424 核对包已附 11 份写出前 URC 与时序结果，9 个包还核对了随附原谱的临时副本。原谱起点、判定音符、自动判定条数分别记录。实测记录仍须来自目标播放器。
- D425 固定 CC0 测量网格和校验清单顺序。Windows、Mac mini 干净副本的 11 个文件指纹、`checks.json`、`SHA256SUMS` 与网页 `samples.json` 完全一致。Windows 旧版核对包的实测记录仍可按文件指纹关联。
- D426 修正未打包插件目录遍历和 `plugin.json` 读取上限。Windows 插件与归档 27 项测试、3 个文档示例，WSL Ubuntu 的大小写敏感临时目录 29 项测试通过，覆盖同名、文件与目录冲突、符号链接及条目预算。
- D427 网页原谱统计按视图分开，未指定目标玩法的双玩法 URC 支持同步切换成品和时序核对。浏览器实测同一下载链接下圆环 3 个音符、1 秒与判定线 4 个音符、3.5 秒可来回切换，固定 PEZ 核对仍为判定线式。
- D428 预览保留短音轨，越过末尾和回拖时切换时钟，手动暂停优先于异步载入。新增的 6 项播放控制测试已在干净副本运行，命令纳入 CI。
- D429 修正 `Transport` 回绕时的位置、圈数和极大计数溢出。Windows 的 `urg-playback` 76 项测试和 9 个文档示例通过，加入 Wasm 短循环回归。
- D430 网页 A–B 循环支持设置标记、越界暂停循环和短音轨回拖，已在浏览器中实测 320 像素与桌面布局。13 项控制测试、14 项网页转换与时序测试通过，含 72000 个静音时刻与 Wasm `Transport` 的逐帧核对。音乐按帧跳转，未验证声音无缝衔接。
- D431 打包器核对 ZIP 权限，压缩包替换失败时恢复程序摘要。Windows x64、Linux x64 musl 与 macOS arm64 干净副本均通过 12 项打包测试，同平台连续两次构建的归档一致。三端实跑压缩包内的 CLI 生成核对包，158 个文件逐字节相同。尚未发布。
- `urg-wasm` 可构建[本地 npm 包](development/README.md#本地-npm-包)供浏览器和 Node.js 离线安装（[RFC 0003](rfcs/0003-wasm-package.md)、D432、D452）。预览包名为 `urg-wasm`，版本随 Rust 库，面向 Node.js 22 与 ES 模块。尚未向 npm 发布。
- CLI 更新检查同时识别 GitHub 预发布标记与版本后缀，忽略构建信息差异。多页共用请求预算，超限或中途失败会明确报错（D433）。测试在本机模拟 GitHub 响应，未发布新版本。
- D434 修复对象编号到达 `u64` 上限时的解析、编辑和转换溢出。Rust 的 `IdAllocator::allocate()` 与 `transform::change_notes` 现在返回 `Result`。已覆盖 Simai 原位修改、跨玩法双向转换、辅助线、整谱 Touch 变换和编辑失败回滚。
- D435 修复导入后先删除再新增、撤销后改写 Simai 文本等操作下的 ID 复用。读旧历史时合并可见的最大编号。Rust 宿主做多步文本编辑时用 `apply_chart_text_after` 传入 `Project::last_object_id`。
- D436 修复 Simai 最后一个音符与 `E` 同拍时写成未知音符的问题。尾注经 Simai、URC、编辑器和 ADX 写出流程保留，测试覆盖多难度、编辑、更改小节和随机内容。声明为尾注的拍号文本不改变谱面拍号。
- D437 修复 Phira 无法加载的 RPE 数值类型和 PEC 空动画、空流速轨道。修复前 7 份 PEZ 中仅 2 份通过，修复后 7 份均通过 `prpr-pbc` 转写、二次读回和 `GameScene::load_chart` 整包加载。需重建旧核对包。
- D438 [固定版本外部核对](compatibility/player-probes.md)覆盖 11 份成品，Phira 按位置、种类、时刻等匹配 400 个有效音符和 18 个假音符，MajSimai 两种模式均匹配 90 个事件。参考库只在本地独立编译，干净副本复测通过。实际游玩和有授权的复杂样谱仍需核对。
- D439 [RPE 包偏移](compatibility/pez.md#偏移)按内谱整数毫秒与信息文件余数拆开，8 组正负偏移通过独立加载实测。精确可表示的余数经三次打包读回不漂移，单独 RPE 仍按毫秒取整。
- D440 修正无透明度事件的判定线与稀疏 RPE 动画层。以 Phira 加载后采样为准，空属性省略但不删层。重新生成的 11 份成品均通过外部核对，动画定格图及部分指纹随之更新。
- D441 修正跨 BPM 的星星、Touch 和烟花演出。3 项回归从失败变为通过，7 个 PEZ 共 10,877 次判定线采样与 Phira 对照，原先约 41 个画布单位的落差已消除。
- D442 [逐帧核对](compatibility/player-probes.md#判定线逐帧对照)已在 Ubuntu 干净副本复测。参考播放器不随仓库分发，离线核对包不包含外部测试程序。
- D443 [Phira 离屏绘制](compatibility/player-probes.md#phira-离屏绘制)在断网的 Ubuntu 干净副本中通过，292 帧的 357,530 个音符内部点和 13,749,288 个外部点相符。实际游玩、设备延迟和烟花特效仍待核对。
- D444 [烟花小谱](compatibility/player-probes.md#单独核对烟花)已补测。在 1500 毫秒变速前后分别按手算的角度、亮度和颜色核对 900 个线上点与 900 个间隙点。
- D445 [原地转换](architecture/README.md#urg-converter)减少大谱面的内存开销。各难度一起生效，保留原稿时仍保存转换和镜像等变换前的谱面。
- D446 简化包内原稿的读写，版本 1 文件布局不变。4 万音符 ADX 恢复峰值内存中位数下降约 58%，PEZ 的主要开销仍在解析内部谱面。
- D447 修复多谱面包误恢复原稿的问题。PEZ 和 ADX 使用实际选中并解析的谱面核对原稿，保留旧版仅记录谱面的清单。
- D448 用 MajSimai 3.0.1 的严格和宽松模式对照了 17 组拍号与段落注释。修复 `||sabi` 丢失和拍号误改，带说明的错误拍号修正后保留原文。上一个提交 `75eac39` 在 macOS 上全工作区 1,857 项测试通过，行覆盖率 97.83%。
- 收录 urntt 的《Unary》为官方谱面和公开样例。两份成品包原样保存，展示图使用 PEZ 内的白底曲绘。作者已更新[分项授权](../assets/songs/unary/README.md#署名与授权)，音乐和两张曲绘采用 CC BY-SA 4.0，两套谱面数据采用 CC0 1.0，采样保留各自许可。首次发布时已授出的许可继续有效。六张谱面的[往返结果](compatibility/README.md#unary)和[回归测试](../apps/cli/tests/cli/unary.rs)已记录。
- 用《Unary》复核了 M2 工具链：`info`、`validate`、`import`、`export`、原格式往返、四种转换策略、`diff --timing`、`frame`、`pack`/`unpack` 和 `--keep-source`。发现一次只写出一张谱面时仍转换全部难度，报告和严格转换会混入未写出的曲目，已改为只转换将写出的难度（D449）。MA2 仍不保存 `&first` 偏移。
- 采用 [RFC 0001](rfcs/0001-archive-paths.md) 的 `urg-archive` 依赖边界（D450）、[RFC 0002](rfcs/0002-playfield-timing.md) 的按玩法时间比较（D451）、[RFC 0003](rfcs/0003-wasm-package.md) 的预览包约定（D452），以及 M2 预览沿用的常规功能与复杂特性划分（D453）。
- [D454](decisions/401-500.md#d454) 补齐 D449 的难度选择。CLI 的转换、Mod、绘图和判定只处理选中难度，网页转换器按导出范围生成报告。URC 的 JSON、文件夹和压缩包均支持只写一个难度。已用《Unary》和双难度小谱覆盖严格模式、原稿恢复和未选难度干扰，见 [CLI 测试](../apps/cli/tests/cli/selection.rs) 和 [Web Worker 测试](../crates/wasm/tests/web-worker.test.mjs)。
- [M2 发布前审查](development/m2-review.md)已完成本地部分。修正编码阶段漏检的严格转换、批量预演与错误恢复、JSON 诊断、Simai 多行命令、RPE 偏移与 BPM 精度提示，补齐按变化代码和等级汇总的报告。新增 30 个 Rust 库的独立消费验证，macOS 发布工作流补齐 LLVM 工具，详见 [D455 至 D458](decisions/401-500.md#d455)。
- 在 Windows 上用 Phira 0.8.3 和 MajdataPlay 2.1.5 核对《Unary》。修正 Phira 曲库把 Re:Master 显示为 `14 Lv.14` 的问题（[D460](decisions/401-500.md#d460)）。[CLI 回归测试](../apps/cli/tests/cli/unary.rs)按播放器结算总数核对写出后实际内谱的模拟判定。
- [D461](decisions/401-500.md#d461) 修复 Touch 汇聚后假 Drag 悬停的问题，同时修正自动预览误判假音符。已用 Phira 0.8.3 对比[《Unary》修复前后的画面](compatibility/player-checks.md#unary)。已有转换包需要重新导出。
- Rust 1.101.0 的 Clippy 在 [`2d83690` 的 CI](https://github.com/urntt/universal-rhythm-game/actions/runs/51635214554) 检出四处告警。已去掉速度采样闭包的多余借用，PBC 二次缓动在除法前显式检查分母。加速与减速退化时均有测试核对平均速度。

## 下一步从哪里继续

**继续在 `feat/player` 修复网页快速换难度。** Chromium、Firefox 和 WebKit 中，打开《Unary》ADX，从 Basic 连续选择 Advanced、Expert 和 Master，界面与曲库最后都停在 Advanced。选 Master 后立即改回 Basic，仍停在 Master。另在选择请求发往播放线程后立即按播放，三个引擎都会从新谱开始播放。先核对最后一次选择、暂停起点、共享媒体、弹窗和曲库记录，再验收载入失败与切换视图重叠时的表现。

- 另用真机核对热插拔、声画延迟、手机浏览器触控与离线安装，结果记入 [M3 验收记录](development/m3-review.md)。低延迟和独占模式按后端能力分别验证。

[M3 分支检查记录](development/m3-review.md#分支检查记录)保留历史失败、重试与运行器容量记录。 `81c3711` 的[挂起时回收保调线程与书签面板](https://github.com/urntt/universal-rhythm-game/actions/runs/52084280433)五项通过，macOS Arm64 因托管运行器容量不足未启动。

### 其他跟进事项

1. 维护者可在 [GitHub Releases](https://github.com/urntt/universal-rhythm-game/releases) 审阅 `urg 0.1.0-alpha.1` 的现有草稿和 10 个附件。按本次决定暂不公开，保留 Cargo 发布限制与 npm 的私有标记。见[公开前清单](development/m2-review.md#公开前仍需完成)。
2. 草稿对应 `68e3ede`，后续文档提交不改变附件。不要为这份草稿另推同名标签或重复创建草稿。若需要更换候选构建，先核对[手动草稿流程](development/README.md#发布-cli)和既有的人工修改。
3. 按[待确认事项](decisions/review.md)分批核对仍待试玩或设备确认的暂定决策。改动较大的条目（如容器形式、Slide 方向、跨玩法映射）需要同步修改代码和规范。
4. 处理 Fuzz 工作流发现的崩溃。CI 覆盖率任务列出未覆盖的行，优先补充联网、溢出和 I/O 失败分支。
5. M3 双视图、时间轴、自动演示及图形化转换已有原型。按[验收记录](development/m3-review.md)对照九项兼容目标及 URC，继续补齐桌面设备、手机浏览器、导出回读与离线分发测试。另用 AstroDX 直接打开 ADX 原包与成品，补测 Phira 的 PEC、官方谱面和 PBC 内谱，按[已有记录](compatibility/player-checks.md#unary)记录版本和观察。滑条与触摸手感留到 M4 可游玩时验证。
6. MajSimai 的 `c` 标记、`||s` 拍号和 Slide Code 已经支持。Slide Code 路径还没有用 MajdataPlay 的实际画面核对。MA2 第 0 小节对应的时间待用游戏实际数据核实。
7. 宿主解压皮肤和插件时继续使用 `urg-archive`（D394、D450），按 D383 只接受 UTF-8 文件名。

## 暂定决策记录

D1 记录了早期的推送方式，不代表对后续操作的授权。

- [D1 至 D100](decisions/001-100.md) 涵盖初期架构、转换、格式与玩法。
- [D101 至 D200](decisions/101-200.md) 涵盖判定、曲库、偏好、平台与内容服务。
- [D201 至 D300](decisions/201-300.md) 涵盖资源、编辑、演出与触屏玩法。
- [D301 至 D400](decisions/301-400.md) 涵盖路径、渲染、格式兼容、资源包和转换报告。
- [D401 至 D500](decisions/401-500.md) 涵盖 CLI 写入保护、格式兼容和 M3 播放器原型。
- [D501 至 D600](decisions/501-600.md) 涵盖播放性能监视器、循环播放和书签并发编辑等工作。
- [D601 起](decisions/601-700.md) 涵盖网页本谱校正的保存、弹窗提示及后续工作。

新增决策在最后一卷按序追加，以 `## D编号` 为标题，在决定后写明理由。每卷最多 100 项，开新卷时更新本节与相邻卷的导航。

## 参考项目

用户允许参考以下项目（2026-12-16）。对照结果和后续计划：

- [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart)：作者的旧 TypeScript 项目，未附许可证，可参考。圆环式转判定线式的布局已按其实测参数修订（D23）。判定线式转圆环式的规则也已移植（D25）。其通用中间表示（trigger、contact、release、hold、follow 等交互部件）不取代 URC 的玩法原生存储，留作 M2–M4 玩法模块的派生交互层参考（D26）；其“等价”保真级别可在转换报告中考虑。
- [mai-falling-mode](https://github.com/urntt/mai-falling-mode)：作者为 MajdataPlay 写的 Falling Mode 的干净代码（`new-files/`），未附许可证。`patches/` 是对 GPL 文件的修改，不参考。`docs/FALLING-MODE.md` 的 Touch 高度顺序与 D23 一致；按 Slide 判定点判定、按位置比例评级等规则留给以后的下落式玩法模块。
- [MajdataPlay](https://github.com/urntt/MajdataPlay) 与 Phira：GPL-3.0，只参考行为，不复制代码。Phira 的偏移、旋转、父线和判定宽度已核对并写入 [RPE 兼容说明](compatibility/rpe.md#与-phira-行为的对照)。
- 汇聚型 Touch、星星头旋转和烟花彩虹线已作为表现优先的演出选项实现（D39），Touch、星星和烟花已完成 URG 输出与 Phira 的离屏绘制对照，实际游玩待核对。路径中途的缓动形状仍按直线处理，见[跨玩法转换](compatibility/conversion.md#暂缓的布局)。

## 需要用户处理

- [待确认事项](decisions/review.md)按试玩、设备、授权、存储和制谱等场景分组，记录了哪些参数和取舍仍待确认。
- M2 暂不公开。后续有条件时用 AstroDX 补测《Unary》原包和成品，有试玩界面后再核对触摸判定与手感。

## 工作区与交接

- 本次交接时 Git 已初始化。接手时用 `git status --short --branch` 和 `git remote` 核对最新状态。已有提交时再用 `git log -1` 查看最近的变更。
- 根目录 `temp/` 存放私人参考资料，已通过 `.gitignore` 排除。文档测试在扫描前跳过这个目录。手动打包或上传文件夹时也应排除该目录。继续设计所需的结论见 [VISION.md](../VISION.md)，无需读取私人记录。
- 按[贡献指南](../AGENTS.md)维护文档。确认后的长期决策写入 [VISION.md](../VISION.md)，在本页更新讨论位置、待确认事项和下一步。README 和用户手册的中英文内容各自保存在同一文件中。
