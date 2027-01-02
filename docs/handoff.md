# Universal Rhythm Game 项目交接

更新于 2027-01-02，开头的[接手须知](#接手须知)写给下一位接手人。**M3 已在 `feat/player` 开始开发，M2 工具链预览版保持 GitHub 草稿，尚未发布。** 按维护者决定，播放器和工具链在该分支上并行推进，无需等待 M2 公开。M2 候选提交 `68e3ede` 的主 CI 和草稿流程均已通过，六个 CLI 归档均已在对应平台和架构运行，详见 [M2 逐项验收记录](development/m2-review.md#草稿候选构建)。

## 接手须知

维护者已确认先全面完善 M3，再经真机试玩进入 M4。后续细节按推荐方案实现并记下理由。只推送 `feat/player`，不合并、不发版、不打标签。

- **单谱音乐**　[D915](decisions/901-1000.md#d915) 两端的混音器按当前难度保存相对音乐音量，含循环与跨端备份。全局静音优先，合计上限 100%，超过原始音量的放大仍需独立设计。
- **谱面视频**　[D912](decisions/901-1000.md#d912) 已让网页的背景开关和零亮度同时停用 Phira 附加视频，恢复时按当前谱面时间定位。[D913](decisions/901-1000.md#d913) 已接入单谱亮度和停用视频，设备开关仍优先。
- **播放与映射**　已按 [D883](decisions/801-900.md#d883) 处理落线 Touch 的同拍冲突并独立排定烟花。首批改动统一两端的默认打开、控件和离开播放器时的暂停行为，见 [D834](decisions/801-900.md#d834)。两端的主动续播按谱包和难度保存，清除最近记录会清除续播点。按 [M3 开发与验收顺序](development/m3-player-plan.md)继续。三项音符流速、Touch 映射以及圆环预览的 Flick、Drag 和落点选择已在桌面与网页接入全局继承、单谱覆盖与跨端备份。已用《Unary》Phira 第 22½ 拍和第 53½ 拍验证转换与恢复。[D855](decisions/801-900.md#d855) 允许独立保留圆环键位或原判定线的 Flick 和 Drag，已核对跨布局多押与音效。[D877](decisions/801-900.md#d877) 加入圆环镜像和逐键旋转，覆盖原生和转换视图。[D878](decisions/801-900.md#d878) 允许按玩法分别隐藏 Slide 引导星和轨迹。[D879](decisions/801-900.md#d879) 支持叠加全 Break、全 EX 和全 Touch。[D880](decisions/801-900.md#d880) 加入下落 Break 转 Flick。
- **界面与跨玩法预览**　预览选项已按 [D881](decisions/801-900.md#d881) 和 [D907](decisions/901-1000.md#d907) 统一分组，标题栏可直接跳转。完整设置和圆环预览八组，下落预览省去圆环触点。桌面完整设置页复用同一批控件，见 [D882](decisions/801-900.md#d882)。两端已有快捷面板让位、开关过渡、减少界面动效和常用控件的悬停及键盘提示，见 [D835](decisions/801-900.md#d835)。网页竖屏面板也会为盘面留空间，面板开合时连击数跟随盘面中心，见 [D836](decisions/801-900.md#d836)。转换器已单独提供整条 Slide 预览，覆盖扇形、共头、无头与起终点 Flick。两端的四种 Slide 样式与两组 Flick 选择已接入单谱设置，见 [D837](decisions/801-900.md#d837)。两种 Touch 映射均按命中落点显示彩虹烟花，关闭演示后生成的 Touch 不再残留，见 [D838](decisions/801-900.md#d838)。[D869](decisions/801-900.md#d869) 同时修复圆环普通 Touch 的残留和重叠。
- **网页音频**　[D910](decisions/901-1000.md#d910) 为缺少 Vorbis 的浏览器提供离线解码。Windows 上的 Playwright WebKit 连独立的静音 WAV 也无法载入，可验证失败提示，音频恢复验收另用 Chromium、Firefox 和 CI 中的 WebKit。
- **触控调试**　[D911](decisions/901-1000.md#d911) 的实际触点独立于演示轨迹，两端均可在暂停时查看。仍需真机复测多点触控。
- **暂停操作**　[D909](decisions/901-1000.md#d909) 可全局启用双击暂停，只影响指针点击暂停按钮，不延迟键盘或离开播放器时的暂停。[D914](decisions/901-1000.md#d914) 已修复网页触摸后按空格偶尔无效。
- **下落调试**　[D908](decisions/901-1000.md#d908) 可在下落预览中标出判定线编号，镜像时保持可读。
- **判定与打击**　下落式 Hold 已按 Phira 的更新顺序发粒子，见 [D839](decisions/801-900.md#d839)。双玩法已分别实现首版原创打击特效，见 [D840](decisions/801-900.md#d840)。判定筛选、内外圈文字距离已接入两端与备份，见 [D843](decisions/801-900.md#d843)、[D844](decisions/801-900.md#d844)。[D871](decisions/801-900.md#d871) 支持 MajdataPlay 的 Break 分数、快慢组合图和落点高光。[D872](decisions/801-900.md#d872) 让连击旁的判定也能换图。[D873](decisions/801-900.md#d873) 把判定与打击目标计入换肤范围。[D874](decisions/801-900.md#d874) 接入分玩法多押高亮和混搭恢复。[D875](decisions/801-900.md#d875) 接入下落音符渐显和渐隐。[D876](decisions/801-900.md#d876) 接入下落镜像，修复网页快速切换单谱设置时误写全局的问题。
- **游玩皮肤**　已按 [D845](decisions/801-900.md#d845) 实现皮肤分层选择、冲突影响数与来源回退规则。已按 [D846](decisions/801-900.md#d846) 读取四种格式的首批素材和参数，见[映射范围](development/m3-player-plan.md#已验证的资源读取)。已按 [D847](decisions/801-900.md#d847)、[D848](decisions/801-900.md#d848) 接入音符等图像绘制和网页安装、混搭、预设的本地保存，见[网页游玩皮肤](user-guide.md#网页游玩皮肤)。桌面端也已接入操作、后台解码和保存，见 [D849](decisions/801-900.md#d849)。
- **声音、判定线与备份**　[D850](decisions/801-900.md#d850)、[D851](decisions/801-900.md#d851) 已接入逐音符的皮肤声音优先级、来源统计和试听。[D852](decisions/801-900.md#d852) 已接入逐线静态图、GIF、双来源优先级与明细。[D853](decisions/801-900.md#d853) 已接入跨端备份，预设和皮肤包可分别导出、增量更新和恢复。[D854](decisions/801-900.md#d854) 已可在桌面和支持目录选择的浏览器中导入解压后的单个皮肤。
- **圆环皮肤**　[D856](decisions/801-900.md#d856) 已接入 MajdataPlay 的 EX 分层和冲突去重。[D857](decisions/801-900.md#d857) 已接入共头双星、地雷和 Hold 的按住图及替代来源。[D865](decisions/801-900.md#d865) 接入 Touch 中心、Touch Hold 四角和外圈，下落汇聚视图共用。MajdataPlay 角图的方向和尺寸按 [D866](decisions/801-900.md#d866) 验证。扇形已支持 [11 段分图](decisions/801-900.md#d867)。添加播放器部件改 `mix::Part`，保留 `conversion::Part` 与 URS 1 格式，验证 `pack_schemas`。两端的[替代素材清单](decisions/801-900.md#d868)按实际图源分别计数。[D870](decisions/801-900.md#d870) 让圆环 Touch 按当前流速与演示状态选取重叠边框和到点图，已覆盖缓存视图切换。
- **音符尺寸**　[下落式滑条](decisions/801-900.md#d888)支持 0.5 个百分点及单谱覆盖。[圆环四项尺寸](decisions/801-900.md#d889)各为 0% 至 200%，可单独隐藏，换肤计数随之变化。[星星头自转](decisions/801-900.md#d897)和两项圆环尺寸也适用于下落预览保留的原圆环 Slide。[连锁 Slide 的三种排布](decisions/801-900.md#d891)已按原始分段接入。[下落 Slide 和 Touch](decisions/801-900.md#d896)跟随下落音符尺寸，四角在按住时连续汇合。
- **预览读数**　[实时准确率和剩余达成率](decisions/801-900.md#d887)默认关闭。[圆环三处读数](decisions/801-900.md#d892)各自支持 13 项内容和单谱覆盖。试把中央改为 DX 星级余量，回到开头仍应可见。
- **八轨布局**　[分道线与按列高亮](decisions/801-900.md#d890)仅在生成的八轨生效。可在《Unary》ADX 的 Re:Master 14 切下落式、打开按列高亮，定位 1:08.25 看第一列亮起，再看扇形分叉。原生 PEZ 不叠加轨道。[沿用圆环读数](decisions/801-900.md#d893)默认关闭，打开后按含音符修改的原谱计分。
- **触区**　[D900](decisions/801-900.md#d900) 在两端加入可选的 33 区模拟接触图。[D901](decisions/901-1000.md#d901) 统一末段扇形的三路演示与手指数统计。[D902](decisions/901-1000.md#d902) 补上触区不透明度。[D903](decisions/901-1000.md#d903) 可选红绿轮廓、明暗和经典填色。[D904](decisions/901-1000.md#d904) 统一触点半径采样和跨区显示。[D905](decisions/901-1000.md#d905) 按触点中心进入分区显示反馈。[D906](decisions/901-1000.md#d906) 可按谱面调整基础和 A～E 组附加半径。后续核对跨玩法显示与 Phira 选项。
- **配色**　[难度标签](decisions/801-900.md#d894)使用谱面颜色或自动选色，两个玩法能分别关闭。[分数配色](decisions/801-900.md#d895)默认关闭，主副项独立计算。
- **下落判定线**　[线色和皮肤混搭](decisions/801-900.md#d886)已接入。M3 演示只有 Perfect，非满判颜色使用合成数据测试，实玩时仍需连接判定统计。
- **出现时机**　[音符出现速度和 Slide 淡入偏移](decisions/801-900.md#d898)已连通快捷面板、完整设置和跨端备份。试在 Re:Master 把出现速度键入 0.345、淡入设为 -149 毫秒，换到 Master 再切回，分别恢复全局。
- **播放速度**　[Nightcore](decisions/801-900.md#d885) 在两端共用基础倍率与保调偏好，已测切换难度、循环区间和旧备份。实际倍率最高 4×。
- **浏览器兼容与显示设置**　已接入按玩法独立设置的[彩虹效果](decisions/801-900.md#d884)。[D858](decisions/801-900.md#d858) 修复 WebKit 临时配置无法保存皮肤包的问题，安装与恢复均已测试。[D899](decisions/801-900.md#d899) 处理慢速皮肤操作结束时覆盖新页面的问题，在 Chrome 的 CI 失败点补了稳定复现。网页性能监视器的低精度时钟分支见 [D859](decisions/801-900.md#d859)。下落式长按在暂停换肤后按实际发出记录恢复粒子，见 [D860](decisions/801-900.md#d860)。[D861](decisions/801-900.md#d861) 接入按玩法和难度分别调节的判定与打击参数，特效尺寸沿用皮肤预设。WebKit 的文件夹选择检查区分真实目录事件与测试提供的文件列表，见 [D862](decisions/801-900.md#d862)。[D863](decisions/801-900.md#d863) 分开控制打击与屏幕特效，[D864](decisions/801-900.md#d864) 分开控制判定、分数与连击，保留旧存档关闭状态。

接下来补格式细节、资源范围与真机检查。按 MajdataPlay 的 dev 分支和 Phira 分别逐项验收，实际游玩相关内容留给后续里程碑。

### 最近的回归检查

- `f750de35` 的[桌面试玩包](https://github.com/urntt/universal-rhythm-game/actions/runs/53297657112)通过。[Linux 和覆盖率任务](https://github.com/urntt/universal-rhythm-game/actions/runs/53297656979)均在 FFmpeg 的附着视频测试中使用了 D886 以前的线色预期。Windows 上用同一 VP9 片段复现后，测试改读默认 AP 色，增加同一暂停帧切成白色再切回时的位置、时间、颜色和透明度检查。

- `c03d6bf8`、`6fac77bd` 和 `9c56cee2` 的主 CI 与试玩构建均通过。
- `1ee12653` 的试玩构建通过，主 CI 只有网页变速后文字对照失败。Windows 本机已复现并修正对照倍率，见[跨端循环与回退对照](development/m3-review.md#跨端循环与回退对照)。
- `55399ded` 的主 CI 和试玩构建均通过。`e4b680c5` 的试玩构建通过，Linux 循环、覆盖率和网页持续播放在对照帧上失败。D839 后，持续 Hold 的粒子取决于更新顺序，网页对照还缺少当前 Slide 映射。两端的独立播放器已按实际更新时刻重绘，见[持续播放与独立定位](development/README.md#持续播放与独立定位)。请按最新提交核对 Actions。
- Chromium 触屏返回曲库偶尔下移一行。长标题在图标解码前会把占位宽度从 84 挤到 23.5 像素，解码后标题多一行。已固定封面占位，加入无图片尺寸时的回归。离线音效测试也会等到英文偏好生效再核对原文。这两项与之前 WebKit 选文件后偶尔没进入播放器是独立问题。
- 两端已用《Unary》Re:Master 14 在 27.95 至 28.17 秒的 4、5、4、5 键验证[判定标记的逐键更新](decisions/801-900.md#d841)。28.21 秒圆环显示两个清晰的 Perfect，连击 152。下落默认隐藏文字。[位置、最高判定、Break 分值、长按起点](decisions/801-900.md#d842)可分别设为全局偏好或当前难度覆盖。[分类型筛选](decisions/801-900.md#d843)已在两端接入。自动演示按实际最高等级筛选，Fast/Late 只保存偏好。[内外判定距离](decisions/801-900.md#d844)已分别接入单谱设置，0% 可单独隐藏对应落点。接着完善皮肤来源、混搭与特效分层。

### 上轮交接背景

2026-12-31 晚上，前一位助手按维护者要求停下，交给其他助手继续。本节写给只能看到仓库的接手人：看不到之前的聊天、助手的工作笔记和那台云端机器。先读本节，再用 `git status --short --branch`、`git log --oneline -15` 和 GitHub Actions 核对实际状态，以仓库和 CI 为准。

### 上轮交接时的状态

- **分支。** 全部 M3 工作在 `feat/player`，`main` 只有 M1 和 M2。交接时代码停在 `c462d821`，随后只有本页等文档提交。之前最后一次推送是 `11d0f358`，`cf608586` 到 `c462d821` 的 7 个提交和本页一起推送。
- **CI。** `11d0f358` 的主 CI（[运行 53034378509](https://github.com/urntt/universal-rhythm-game/actions/runs/53034378509)）中，三个系统的格式、Lint 和测试、最低 Rust 版本和覆盖率均通过；“WebAssembly library”在 WebKit 检查失败，见下面的“未查清的 WebKit 失败”。这一项重跑到一半，被交接时的推送取消（CI 对同一分支会取消进行中的运行），没有结果。之后的 CI 会重新跑这项检查，先看最新一次。
- **试玩包。** `11d0f358` 的试玩构建（[运行 53034378426](https://github.com/urntt/universal-rhythm-game/actions/runs/53034378426)）通过，产物保留 14 天，这是维护者现在可以拿去试的版本，怎么下载和试什么见 [M3 试玩说明](development/m3-tryout.md)。本页推送后会再生成一次试玩构建，只多了测试和文档改动。
- **M3 进度。** 按 VISION 逐项的现状、已知限制、待真机确认和待用户决定的事项见 [M3 目标对照](development/m3-status.md)。按 VISION 全文核对 M1 至 M3 的缺口见 [VISION 对照表](development/vision-audit.md)。

### 未查清的 WebKit 失败

- **现象。** `11d0f358` 的 CI 在 “Check offline media and conversion in WebKit” 一步失败，位置是 `apps/client/tests/browser_check.py` 的 `chart_selection`（约第 3120 行）：在没有歌曲时点导航里的“播放器”，会打开文件选择框；转换页已选 `Convert.txt`，这时选择 `Preview.txt`，30 秒内 `#player` 一直没有显示，“打开文件”按钮保持禁用。这说明 `apps/client/web/app.mjs` 的 `open()` 已调用 `player.open`，却一直没有返回。
- **已知情况。** 上一次推送 `af4ae23a` 的同一检查通过，用时约 3 秒。`af4ae23a` 到 `11d0f358` 之间没改网页代码、Wasm 代码和这个检查脚本，只改了 Rust 测试和文档。所以可能是 WebKit 偶尔卡住，也可能是本来就有、偶尔才出现的问题，**还没查清**。前一位助手所在的云端机器不能下载 Playwright 浏览器，没在本机复现过。
- **下一步。** 先看之后提交的 CI 结果。再失败就当作真问题，从 `app.mjs` 的 `open()` 查到 `apps/client/web/player.mjs` 的 `open`，再查 `#replace`、`#read`、`#present`，重点看 `mixer.load`、`onopen` 和 `library.opened` 有没有在转换页已有文件时等不到结果。修好后在 [M3 分支检查记录](development/m3-review.md#分支检查记录)记一笔。

### 没读完的代码审查

第三轮审查逐个文件从头读代码，记录在[第三轮通读](development/m3-code-review-reading.md)，进度表在页首。功能代码、Python 构建工具和全部 Rust 测试已读完；按维护者要求停在以下文件之前：

- 网页端测试脚本 8 个：`apps/client/tests/` 下的 `loop-mixer.test.mjs`、`video-sync.test.mjs`、`storage.mjs`、`player.test.mjs`、`media.test.mjs`，`crates/wasm/tests/smoke.mjs`，`tests/player-checks/viewer/app.js` 和 `tests/player-checks/viewer/reviews.js`。
- Python 测试 27 个：
  - `apps/client/tests/` 下的 `browser_check.py`、`conversion_case.py`、`diagnostics_case.py`、`library_case.py`、`playback_case.py`、`playback_output.py`、`pwa_check.py`、`storage_server.py`、`test_build_desktop.py`、`test_build_web.py`、`test_playback_output.py`；
  - `tests/player-checks/` 下的 `autoplay.py`、`build.py`、`burst.py`、`grid.py`、`motion.py`、`pixels.py`、`probe.py`、`reference.py`、`synthesize.py`、`test_build.py`、`unary.py`、`verify.py`；
  - `apps/cli/release/test_package.py`、`crates/wasm/examples/worker/test_bundle.py`、`crates/wasm/release/test_npm_package.py`、`crates/wasm/tests/offline_converter.py`。

接着记的方法：每读完一个文件（或一组同类小文件），在逐文件表格里加一行，三列分别是文件、发现的问题、处理结果，没问题也写“读完，无问题”和保留的理由。新行放在 `crates/renderer/src/svg/gif_frames.rs` 那一行之前。同时更新进度表“其余代码中的网页端和 Python 测试”一行的已读、查出和已修，以及 [M3 代码审查](development/m3-code-review.md)、[M3 目标对照](development/m3-status.md#用户反馈的问题2026-12-30)和本页里的数字。确定的问题直接修并补测试；会改变用户看到的行为的，先列出来问维护者。

### 维护者定过的事

- **分支和发布。** 只推 `feat/player`，不合并到 `main`，不打标签，不建拉取请求，不发布。M2 草稿保持草稿。**M4 等维护者在真机上试过 M3 再开始。**
- **云端机器。** 在开发用的云端机器上安装工具不用问。遇到打不开的网络地址，先把地址告诉维护者，同时做别的部分。
- **提交身份。** 沿用仓库已有的作者身份，不加 AI 署名、`Co-Authored-By` 或会话链接，见[贡献指南](../AGENTS.md#提交与拉取请求)。
- **授权。** 维护者提供的参考谱面没有授权，不能放进仓库。Phira 和 MajdataPlay 是 GPL-3.0，RPE-Next 是 PolyForm Noncommercial，只参考行为，不复制代码。
- **已选定的样式和行为。** 星星头用实心五角星加原来的箭头（[D825](decisions/801-900.md#d825)）；地雷灰色、不画叉，下落 Hold 的身体有圆角（[D828](decisions/801-900.md#d828)）；导出到 Phira 时可选给地雷盖噪域，默认关闭（[D830](decisions/801-900.md#d830)）；音量和预览选项是弹出面板，放在画面右边（[D826](decisions/801-900.md#d826)、[D829](decisions/801-900.md#d829)）；连击不加描边（[D809](decisions/801-900.md#d809)）；判定线音符保留三种打击音（[D816](decisions/801-900.md#d816)）；流速和倍速点开弹出滑条或列表，也能手动输入（[D813](decisions/801-900.md#d813)、[D814](decisions/801-900.md#d814)）；画面布局可拖动、吸附，可停靠在谱面外（[D819](decisions/801-900.md#d819)）；“Touch 落到判定线”保留、默认关闭（[D800](decisions/701-800.md#d800)）；桌面背景视频先用 FFmpeg，没有就用系统解码，再缺就提示（[D833](decisions/801-900.md#d833)）。

### 剩下的事

1. 等维护者按 [M3 试玩说明](development/m3-tryout.md)和 [M3 目标对照](development/m3-status.md#需要你在真机上确认)的七项在真机上试，把结果记进 [M3 验收记录](development/m3-review.md)。
2. 查清上面的 WebKit 失败，读完上面列出的测试文件。
3. [需要维护者决定](development/m3-status.md#需要你决定)的事项：悬空 Touch 的默认值和视频循环多占的内存。
4. [VISION 对照表](development/vision-audit.md)列出的缺口和没法核实的内容，等维护者看过再定先补哪些。
5. [已知限制](development/m3-status.md#已知限制)和[待确认事项](decisions/review.md)。
6. M4 只在 VISION 里定了交付目标（[客户端里程碑](../VISION.md#客户端里程碑)：圆环式与下落式均可手动游玩，支持标准判定、计分和基础结算），还没有详细计划或 RFC。维护者同意开始后，先在 `docs/rfcs/` 提交设计提案。

### 编译、测试和推送

常用命令见[开发指南](development/README.md#测试与检查)。推送前在仓库根目录跑：

```bash
cargo fmt --all --check
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked
RUSTFLAGS="-D warnings" cargo clippy -p urg-client --features desktop --all-targets --locked
cargo test -p urg-tests
cargo test --workspace --locked
cargo test -p urg-client --features desktop --lib
cargo test -p urg-client --features desktop --bin urg-player
node --test apps/client/tests/*.test.mjs
python3 -B -m pytest -q apps/client/tests/
git diff --cached --check
```

- `cargo test -p urg-tests` 检查文档和代码风格：每行最多 120 个字符（`.mjs` 等网页脚本也算），Markdown 结尾只能有一个换行，每条决策记录要有 `**理由**` 段，页内链接要能找到标题。
- `python3 -B -m pytest -q apps/client/tests/` 里的 `test_build_web.py` 检查界面文字是否都在内置字体子集里。加了新汉字就按[更新界面字体子集](development/README.md#更新界面字体子集)重新生成，`NotoSansSC.ttf` 本身不提交。
- CI 对同一分支取消进行中的运行，连续推送会让前一次结果作废。要看某个提交的结果就等它跑完再推下一个。浏览器检查（`browser_check.py`）需要 Playwright 的 Chromium、Firefox 和 WebKit，不能装浏览器的机器上只能看 CI。
- 不加 `--snapshot` 运行 `urg-player` 会打开窗口，在没有显示器的机器上要加 `--snapshot` 或用 Xvfb。

踩过的坑：

- 最低 Rust 版本是 1.88：可以用 `let` 链，不能用 `if let` 守卫。
- 公开 API 的 rustdoc 不能链接私有条目，CI 用 `RUSTDOCFLAGS=-D warnings` 生成文档。
- 在非 `mod.rs` 文件里的内联 `mod tests` 上写 `#[path]`，会按不存在的子目录解析，要把带 `#[path]` 的模块声明放到文件顶层。同一个 crate 里用 `#[path]` 两次加载同一文件会触发 Clippy 的 `duplicate_mod`，要在上级模块声明一次再共用，例子见 `tests/support/wav.rs` 在 `apps/client/src/audio/mod.rs` 的用法。
- 桌面端默认语言跟随系统区域，测试要固定语言，否则在不同机器上结果不同。
- Linux CI 曾因磁盘耗尽失败。本地磁盘紧张时用 `CARGO_INCREMENTAL=0`，并定期清理 `target/`。

### 只在前一台机器上、已经丢失的东西

前一位助手在云端机器的 `local-ref/` 目录放了一些只在本地用的核对程序，没有进仓库，接手时已经没有了。结论都写在对应的决策记录和兼容说明里，需要重做时按下面的说明自己重建，不要把第三方 GPL 代码复制进仓库：

- **Phira 读谱对照**（[D821](decisions/801-900.md#d821)）：一个依赖 Phira 0.8.3 源码里 `prpr` 包的小 Rust 程序，每 0.05 秒采样判定线和音符再与 URG 比较。Phira 源码从 [Phira 仓库](https://github.com/TeamFlos/phira) 取得，用兼容说明里引用的 0.8.3 提交 `36d2669e`，程序用路径依赖引用 `prpr`。这个程序链接 GPL 代码，只能留在本地。另见[使用外部解析器复核导出谱面](compatibility/player-probes.md#在本地复测)，仓库里已有的离屏对照步骤在那里。
- **MajdataPlay 路径对照**（[D822](decisions/801-900.md#d822)）：把 MajdataPlay 计算 Slide 路径的 C# 代码单独编译成 .NET 小程序，和 URG 的 `slide_path` 各取 201 个点比较。MajdataPlay 源码从其 GitHub 仓库取得。
- **WGSL 检查**：用固定版本的 `naga`（25.0.1）把 Phira 着色器转成的 WGSL 编成 SPIR-V，确认能编译。需要时可以写成仓库内的测试。
- **审查辅助脚本和截图脚本**：统计第三轮进度、给两端逐页截图的一次性脚本。进度以[第三轮通读](development/m3-code-review-reading.md)的表格为准，两端截图对照的结论见 [D803](decisions/801-900.md#d803)。

## M3 进展

- 目标见 [M3 验收标准](../VISION.md#m3-验收标准)，设计和验证计划见 [RFC 0004](rfcs/0004-player.md)。分批推送到 `feat/player` 并运行与 `main` 相同的 CI。该分支上的推送不触发发布工作流。 Linux 的工作区检查因磁盘耗尽中断过，现保留调试行号并在结束时记录构建占用，见[分支检查记录](development/m3-review.md#分支检查记录)。
- [连续播放与独立定位](development/m3-review.md#连续播放与独立定位)按 [D616](decisions/601-700.md#d616) 在桌面和离线网页共用 Re:Master 播放条件，独立生成直接定位的画面。已记录两端初测各 61 分钟。桌面单独长测 61 分钟的 7,105 次对照全部一致，虚拟输出仍有欠载。 [离线 Chromium 单独复测](development/m3-review.md#网页单独播放复测)也已跑满 61 分钟，3,588 次独立定位全部一致。音频时钟比页面少走 14.122 秒，另已抽查两段数字输出。
- [桌面播放同步自检](development/m3-review.md#桌面播放同步自检)按 [D617](decisions/601-700.md#d617) 在音画校准中查看最近一段的画面提前量和每分钟变化，可清除、复制或另存本地 JSON 摘要。关闭监视器会清除读数。
- [网页播放同步自检](development/m3-review.md#网页播放同步自检)按 [D618](decisions/601-700.md#d618) 从媒体元素和短循环音源取样，在校准 Worker 中调用同一份 Rust 统计。浏览器拒绝剪贴板写入时可手动复制。
- 按 [D619](decisions/601-700.md#d619) 修复了网页短循环首次起播时跳过开头的问题。[离线复现](development/m3-review.md#网页短循环首次起播)在 Firefox 观察到等待期间的时间被计入进度。
- 按 [D620](decisions/601-700.md#d620) 在桌面同步监视和摘要中排除[音频回调空档](development/m3-review.md#桌面音频回调空档)。保留时间轴等待时的位置。用合成时钟和独立 PulseAudio 空输出核对预混队列、回调交付和中断。
- 按 [D621](decisions/601-700.md#d621) 在保调算法内保留原音频的绝对采样位置。修复[移动解码窗口](development/m3-review.md#保调时的解码窗口移动)时循环小数相位被舍入到相邻帧的问题。
- 按 [D622](decisions/601-700.md#d622) 让桌面自动加载模式[保留短循环](development/m3-review.md#自动模式下的短循环)，默认最多十秒。四秒循环第二圈不再重新定位和解码。手动流式仍保留两秒，长区间可选分块缓存。
- 按 [D623](decisions/601-700.md#d623) 修复[网页波形定位后的快捷键](development/m3-review.md#网页波形定位后的快捷键)。点按或结束拖动后可直接按 B、L、空格或逐帧键，滑块保留焦点与原生导航。
- 按 [D624](decisions/601-700.md#d624) 减少桌面流式播放一次[补充的采样量](development/m3-review.md#桌面流式解码批量)。保留 200 毫秒的保调重叠，额外多读 50 毫秒。首批解码和后续峰值均下降。
- 按 [D625](decisions/601-700.md#d625) 增加[桌面混音基准](development/m3-review.md#桌面混音基准)。按真实队列的块大小分别测首次定位和四种加载模式的后续循环，CI 用测试模式检查。
- 按 [D626](decisions/601-700.md#d626) 限制[网页曲库](development/m3-review.md#网页曲库长列表)同时创建的卡片，显示完整结果数。万条数据已核对滚动、长标签换行、横竖屏切换和键盘返回。
- 按 [D627](decisions/601-700.md#d627) 在[网页曲库检索](development/m3-review.md#网页曲库检索)复用排序结果和搜索文本。已检查收藏、换难度、清除最近记录后切换筛选与返回。
- 按 [D628](decisions/601-700.md#d628) 增加[万条曲库测量](development/README.md#网页曲库测量)，复用键盘、移动布局、返回和记录更新检查。
- 按 [D629](decisions/601-700.md#d629) 缓存[桌面曲库行高与位置](development/m3-review.md#桌面曲库长列表)，只处理当前视口附近的卡片。调整窗口时保留可见谱包，已核对连续按键与筛选后返回。
- 按 [D630](decisions/601-700.md#d630) 分开测量网页循环音源的实际时长、音频上下文进度与已绘制的进度。两端 Re:Master 的[连续播放检查](development/m3-review.md#连续播放与独立定位)已各跑 61 分钟，保留高负载下的欠载和时钟差异。
- 按 [D631](decisions/601-700.md#d631) 复用桌面端的候选顺序和[搜索文本](development/m3-review.md#桌面曲库检索)，在整库恢复或单条写入后更新。已核对筛选、排序、空查询和相同 ID 下的内容替换。
- 按 [D632](decisions/601-700.md#d632) 对齐[网页曲库搜索与名称排序](development/m3-review.md#网页曲库字符匹配)。已核对标签、全半角、日文假名、组合浊点、缺失曲师和相同曲名的顺序。
- 按 [D633](decisions/601-700.md#d633) 加快[首次建立搜索索引](development/m3-review.md#首次建立搜索索引)。分别核对英文和混排字段，筛选后没有候选时跳过索引。
- 按 [D634](decisions/601-700.md#d634) 修复[网页搜索组字](development/m3-review.md#网页搜索组字)期间反复切换空列表的问题。已核对取消、选词提交和重复输入事件。
- 按 [D635](decisions/601-700.md#d635) 补充[网页难度按钮的无障碍名称](development/m3-review.md#网页难度按钮的无障碍名称)。每组用同一属性标记并高亮当前难度，已核对预览返回。
- 按 [D636](decisions/601-700.md#d636) 修复[长列表的搜索快捷键](development/m3-review.md#长列表的搜索快捷键)。首次和再次使用都要让搜索框可见。
- 按 [D637](decisions/601-700.md#d637) 修复[触摸返回后的曲库位置](development/m3-review.md#触摸返回后的曲库位置)，按原可见谱包定位。键盘返回仍优先让焦点可见。
- 按 [D638](decisions/601-700.md#d638) 在最近播放的设备读数中列出[混音缺口](development/m3-review.md#桌面混音缺口)，只累计回调没拿到混音数据时实际补静音的帧数。
- 按 [D639](decisions/601-700.md#d639) 在网页曲库复用已有的 PNG 图标。已分开测量[卡片绘制和滚动](development/m3-review.md#网页曲库卡片绘制)，内置样例保留曲绘。
- 按 [D640](decisions/601-700.md#d640) 在同一事务内[分批读写网页曲库](development/m3-review.md#网页曲库分批读写)，合并连续的删除请求。已查新旧两种索引、备份恢复末批失败、清除时回滚和索引异常。
- 按 [D641](decisions/601-700.md#d641) 修复[网页连续清除和切页](development/m3-review.md#清除期间切换页面)时重复提交或显示已删除记录的问题。新旧页面共享进行中的状态，失败后可重试。
- 按 [D642](decisions/601-700.md#d642) 修复[备份读取失败](development/m3-review.md#网页备份读取失败)后，新增书签和清除最近记录只在当前页面生效的问题。
- 按 [D643](decisions/601-700.md#d643) 复用[网页离线备份的曲库快照](development/m3-review.md#网页离线备份的曲库快照)。万条曲库无需迁移时，准备备份读取一遍，检查导出版本不再读取谱包列表。
- 按 [D644](decisions/601-700.md#d644) 保留[网页临时曲库](development/m3-review.md#网页临时曲库导出)。启动时拒绝存储后，用户可以单独下载本页记录，已有曲库保持不变。
- 按 [D645](decisions/601-700.md#d645) 减少[网页曲库首次显示与检索](development/m3-review.md#网页曲库首次显示与检索)的重复处理。万条检查增加混排数据和各步结果数。已对照 Rust 的搜索和名称排序。
- 按 [D646](decisions/601-700.md#d646) 增加[网页循环的数字输出检查](development/m3-review.md#网页循环的数字输出)。Linux 临时空输出分别核对起播和定位后的音乐。原有的时钟与画面对照不检查是否真的输出音乐。
- 按 [D647](decisions/601-700.md#d647) 修复[网页短循环的延迟读数](development/m3-review.md#网页短循环的延迟读数)。关闭提示音也可查看正在播放的循环音乐的处理与输出延迟，退回普通音乐后恢复提示音标签。
- 按 [D648](decisions/601-700.md#d648) 修复[网页转换的轨道宽度](development/m3-review.md#网页转换的轨道宽度)。未输完的数字不再当作自动宽度，重新绘制和展开映射细节后仍可继续修改。
- 按 [D649](decisions/601-700.md#d649) 统一[桌面和网页切换转换策略](development/m3-review.md#桌面和网页切换转换策略)的行为。切换时重置两个方向的自定义映射，保留难度、编码等导出选择。 已修复展开后立刻改动导致面板收起和焦点丢失的问题。
- 按 [D650](decisions/601-700.md#d650) 把[离线网页转换与命令行对照](development/m3-review.md#离线网页转换与命令行对照)纳入 Chrome 检查，逐项核对成品、解包和报告，再重新打开下载的文件。
- 按 [D651](decisions/601-700.md#d651) 修正[网页等待循环标记时暂停](development/m3-review.md#网页等待循环标记时暂停)的落点。等待相对步进结果时已经停声的时间不会再推进歌曲。
- 按 [D652](decisions/601-700.md#d652) 分开统计[网页同步自检中的音乐时钟](development/m3-review.md#网页同步自检中的音乐时钟)切换前后的样本，同时显示提前量范围和最后一次配对的缓冲与延迟。
- 按 [D653](decisions/601-700.md#d653) 补齐[桌面同步自检中的输出读数](development/m3-review.md#桌面同步自检中的输出读数)和提前量范围。暂停后可查看最后一对有效样本的回调、队列和延迟，JSON 保持兼容。
- 按 [D654](decisions/601-700.md#d654) 加强[网页数字输出的播放顺序](development/m3-review.md#网页数字输出的播放顺序)检查。跳过没有匹配的窗口时仍按实际经过的时间核对进度，能发现单段重复或倒序。
- 按 [D655](decisions/601-700.md#d655) 补齐[桌面转换成品与命令行对照](development/m3-review.md#桌面转换成品与命令行对照)。与网页共用转换参数，通过桌面后台任务保存、解包，再从空白窗口模型重新打开。
- 按 [D656](decisions/601-700.md#d656) 修正[网页解包的长文件名](development/m3-review.md#网页解包的长文件名)丢失扩展名的问题。按 UTF-8 字节缩短前保留常用谱面和媒体后缀。
- 按 [D657](decisions/601-700.md#d657) 在[网页循环的音源参数](development/m3-review.md#网页循环的音源参数)中核对起播和定位后两次实际调用，排除缓冲准备耗时。
- 按 [D658](decisions/601-700.md#d658) 修正[网页定位时的时间读数](development/m3-review.md#网页定位时的时间读数)，让可见时间和读屏文本一起跟随拖动及键盘操作。
- 按 [D659](decisions/601-700.md#d659) 在[桌面循环的数字输出](development/m3-review.md#桌面循环的数字输出)中用独立渲染的音乐核对起播和定位后的两次抽样。仅在 Linux 测试自己的空输出上启用。
- 按 [D660](decisions/601-700.md#d660) 在[网页循环的时钟进度](development/m3-review.md#网页循环的时钟进度)中对照自检所用的页面时长和 Web Audio 时长。时长差不含画面偏移，仅在本机显示。
- 按 [D661](decisions/601-700.md#d661) 在[桌面同步自检中的音频时长](development/m3-review.md#桌面同步自检中的音频时长)中对照相同样本的本机计时和设备交付进度，保留原有导出格式。
- 按 [D662](decisions/601-700.md#d662) 修复[桌面切页后的输入](development/m3-review.md#桌面切页后的输入)仍命中旧按钮及旧 Tab 顺序的问题，重绘前的键盘操作使用当前页布局。
- 按 [D663](decisions/601-700.md#d663) 在[桌面设备试音](development/m3-review.md#桌面设备试音)中直接检查齿轮页对应的端点。播放两个提示音，保留原有首选设备，输出离线时拒绝改用其他设备。
- 按 [D664](decisions/601-700.md#d664) 复核[桌面缩放后的输入](development/m3-review.md#桌面缩放后的输入)。窗口大小或系统缩放改变后撤下旧坐标，重绘前的 Tab 采用最新的逻辑尺寸。
- 按 [D665](decisions/601-700.md#d665) 在[试音的两路数字输出](development/m3-review.md#试音的两路数字输出)中分别核对默认输出静音、另一个端点的提示音数量和间隔。
- 按 [D666](decisions/601-700.md#d666) 让[不同设备的上次读数](development/m3-review.md#不同设备的上次读数)各自保留在本次运行的内存中。临时改用其他输出时能保留原设备的读数。
- 按 [D667](decisions/601-700.md#d667) 在[自动缓冲重试时的读数](development/m3-review.md#自动缓冲重试时的读数)中记录被替换的旧流。若同设备重开失败，保留最后的回调和暂停位置。
- 按 [D668](decisions/601-700.md#d668) 在[桌面窗口恢复前的输入](development/m3-review.md#桌面窗口恢复前的输入)中核对失焦、遮挡和图形设备重建。未提交的画面不再接受点击、触摸或滚动。
- 按 [D669](decisions/601-700.md#d669) 在[桌面曲库检索后的输入](development/m3-review.md#桌面曲库检索后的输入)中核对键入、输入法提交、按住卡片和后台收藏完成后的连续操作。
- 按 [D670](decisions/601-700.md#d670) 将[桌面清除最近记录的确认](development/m3-review.md#桌面清除最近记录的确认)与取消分开。再次点击原位置或连续按回车会取消，清除失败后需要重新确认。
- 按 [D671](decisions/601-700.md#d671) 在[桌面转换的轨道宽度](development/m3-review.md#桌面转换的轨道宽度)中同时保留常用值和精确输入。提交无效宽度会回到输入框。修改内容时撤下旧成品并取消其预览。
- 按 [D672](decisions/601-700.md#d672) 在[网页诊断预览与下载](development/m3-review.md#网页诊断预览与下载)中核对脱敏内容、筛选结果和附件。关闭或换页时停用原按钮，迟到的剪贴板拒绝也不再选中旧文本。
- 按 [D673](decisions/601-700.md#d673) 在[网页兼容模式下的光晕](development/m3-review.md#网页兼容模式下的光晕)中按圆角矩形边缘衰减。修正判定线和按住 Hold 时长边两端提前变暗、短边截断的现象。
- 按 [D674](decisions/601-700.md#d674) 在[桌面诊断导出与编辑](development/m3-review.md#桌面诊断导出与编辑)中核对当前页和筛选。等待刷新、返回编辑时不再沿用旧页面的复制或另存为按钮。
- 按 [D675](decisions/601-700.md#d675) 统一[播放窗口](../apps/client/src/desktop/ui/player.rs)的取样时刻。[桌面视频与时间轴取样](development/m3-review.md#桌面视频与时间轴取样)已对照循环、变速、暂停定位和缺损视频下的曲绘。
- 按 [D676](decisions/601-700.md#d676) 调整[桌面混音不足后的预混量](development/m3-review.md#桌面混音不足后的预混量)。只在交付过音频且混音不足时多备一个回调，受约 100 毫秒限制。定位仍可在首个完整周期就绪后恢复。
- [自适应预混的桌面长测](development/m3-review.md#自适应预混的桌面长测)在 `b66942b` 上完成 61 分钟，7,129 次独立定位画面一致。混音欠载 3 次、补零 750 帧、设备欠载 160 次。同期有低优先级构建和私有输出短测。
- [分轨音量过渡后的桌面长测](development/m3-review.md#分轨音量过渡后的桌面长测)在 `caab911` 上完成 61 分钟和 1,367 圈。7,101 次独立定位画面一致。混音欠载 3 次、补零 638 帧、设备报告欠载 159 次。同期有低优先级构建和浏览器测试。
- 按 [D677](decisions/601-700.md#d677) 修正[桌面保调定位的参考音乐](development/m3-review.md#桌面保调定位的参考音乐)。三轮都用相同的定位回录对照两种起点，按实际跳转位置重建后每轮十个窗口全部按顺序匹配。仍单独统计低电平。
- 按 [D678](decisions/601-700.md#d678) 修复[桌面日志清除确认](development/m3-review.md#桌面日志清除确认)的误触。清除入口和最终确认分列，重绘后在同一位置连点不会删除。焦点先落到取消，按 Tab 才选择确认。
- 按 [D679](decisions/601-700.md#d679) 修复[网页日志清除确认](development/m3-review.md#网页日志清除确认)的误触风险。取消清除运行日志后保留尚未应用的选项。已核对仅删除指定类别以及离线键盘操作。
- 按 [D680](decisions/601-700.md#d680) 检查[网页崩溃报告与日志截止时间](development/m3-review.md#网页崩溃报告与日志截止时间)。离线对照完整、删减和附带说明的三份下载，按发生时间逐条核对附件，再次查看原始报告。
- 按 [D681](decisions/601-700.md#d681) 修复[读取失败后不能再选文件](development/m3-review.md#网页重新选择备份)的问题。三种浏览器均可在同一弹窗里重试，取消预览后也能再次选择。
- 按 [D682](decisions/601-700.md#d682) 阻止[网页取消恢复后的迟到事件](development/m3-review.md#网页取消恢复后的迟到事件)操作新一轮恢复。确认和类别选择都只接受当前表单中的可用控件。
- 按 [D683](decisions/601-700.md#d683) 在[桌面备份关闭预览和切换类别](development/m3-review.md#桌面备份关闭预览和切换类别)后清除上一帧的点击区域和导航顺序。切到其他页面或后台任务执行期间，旧备份命令也不能打开文件选择器。
- 按 [D684](decisions/601-700.md#d684) 改进[桌面预混后的音量调整](development/m3-review.md#桌面预混后的音量调整)。音乐、打击音和正解音在交付时分别应用音量。已经交给设备的片段不受影响，之前没有生成的声部仍从新块开始。
- 按 [D685](decisions/601-700.md#d685) 核对[桌面三路音量的数字输出](development/m3-review.md#桌面三路音量的数字输出)。使用临时空输出分离音乐和居中提示音，检查调低、静音和恢复的实际顺序。
- 按 [D686](decisions/601-700.md#d686) 修正[网页已排程的提示音音量](development/m3-review.md#网页已排程的提示音音量)。打击音和正解音各自调节，校准仍使用音乐音量。三种浏览器均用真实音频节点逐样本核对。
- 按 [D687](decisions/601-700.md#d687) 为[桌面音量过渡](development/m3-review.md#桌面音量过渡)增加逐帧检查。三路独立变化，起播和定位使用新段的初值。
- 按 [D688](decisions/601-700.md#d688) 提高[网页波形放大后的短音](development/m3-review.md#网页波形放大后的短音)的时间精度。三种浏览器离线解码四分钟双声道 WAV，放大后可以分开相隔 50 毫秒的两个短音，曲尾最后一帧仍可见。
- 按 [D689](decisions/601-700.md#d689) 在桌面和网页补齐[时间轴的小节线与变速点](development/m3-review.md#时间轴的小节线与变速点)。浅色细线标记小节，底部琥珀色短标记表示 BPM 变化。缩放时重新筛选，保留实际节拍网格。
- 按 [D690](decisions/601-700.md#d690) 在音乐时长更新后补齐[网页曲尾的小节线](development/m3-review.md#网页曲尾的小节线)和变速点。迟到的音频元数据可以更新标记，保留随后定位的位置和切换后的视图。
- 按 [D691](decisions/601-700.md#d691) 修复了[连续拆分弹跳曲线](development/m3-review.md#连续拆分弹跳曲线)时把触地点误当成有效切点的问题。收录 `caab911` 的 Linux CI 种子，保持原属性测试误差上限。
- 按 [D692](decisions/601-700.md#d692) 补充[桌面和网页的输出分析](../apps/client/tests/playback_output.py)，可以核对[数字输出的低电平位置](development/m3-review.md#数字输出的低电平位置)与未匹配音乐的窗口。仅报告位置和统计量。
- 按 [D693](decisions/601-700.md#d693) 调整[桌面媒体提示与谱面](development/m3-review.md#桌面媒体提示与谱面)的位置。播放器暂用曲目信息区列出不可用的媒体，点按或到期后恢复。完整说明可在“设置 → 日志”查看。
- 按 [D694](decisions/601-700.md#d694) 修复[重试输出](development/m3-review.md#网页重试后保留其他媒体提示)时误关其他媒体说明的问题。离线网页的“设置 → 日志与诊断”可查看当前谱面的媒体状态。
- 按 [D695](decisions/601-700.md#d695) 调整[网页媒体提示与谱面](development/m3-review.md#网页媒体提示与谱面)的位置。普通缺失提示暂用曲目信息区，弹窗和操作建议保留完整说明。
- 按 [D696](decisions/601-700.md#d696) 让[网页暂停时的成绩和连击](development/m3-review.md#网页暂停时的成绩和连击)随视图、语言和显示选项更新。播放时关闭成绩的自动播报，判定淡出后移出无障碍树。
- 按 [D697](decisions/601-700.md#d697) 在[网页圆环与预览控件](development/m3-review.md#网页圆环与预览控件)中核对小窗口的难度、收藏和视图切换按钮。圆环优先利用空余高度，必要时再缩小，连击跟随圆心。
- 按 [D698](decisions/601-700.md#d698) 测量[低电平段前后的音乐进度](development/m3-review.md#低电平段前后的音乐进度)。只分析原有两段私有空输出，邻近音乐太短或有多种相近匹配时保留未知。
- 按 [D699](decisions/601-700.md#d699) 调整[小圆环的判定文字](development/m3-review.md#小圆环的判定文字)。画面横向空间充足时放在达成率下方，连击留在圆心。
- 按 [D700](decisions/601-700.md#d700) 调整[网页监视器与判定圈](development/m3-review.md#网页监视器与判定圈)的间距，隐藏控制栏时继续显示性能读数。
- 按 [D701](decisions/701-800.md#d701) 在[网页循环的同步自检](development/m3-review.md#网页循环的欠载读数)显示浏览器报告的欠载次数和总时长。没有连续计数时显示 `—`，不写入 JSON。
- 按 [D702](decisions/701-800.md#d702) 复核了八组[桌面循环的设备参数](development/m3-review.md#桌面循环的设备参数)。固定请求和实际回调帧数不同。两次低延迟播放均在原设备改用自动缓冲，重开前后音乐位置相同。
- 按 [D703](decisions/701-800.md#d703) 支持在设备详情里[对照自动重开前后的读数](development/m3-review.md#暂停后对照重试前后的输出)，分别保留采样率、缓冲请求、回调帧数和欠载次数。重开失败仍只显示中断前的一组。
- 按 [D704](decisions/701-800.md#d704) 复核了[桌面交互播放的循环视频](development/m3-review.md#桌面交互播放的循环视频)。循环起点附近优先复用已解码帧，暂停时回到已保留位置也能立即取图。较大画面仍有解码空档。
- 按 [D705](decisions/701-800.md#d705) 减少了[FFmpeg 重开时传给播放器的画面](development/m3-review.md#桌面视频重开时的帧传输)。在显示已保留的循环开头时，后台从第一个缺少的帧继续。复测了跨秒定位和短视频片尾。
- 按 [D706](decisions/701-800.md#d706) 让[解码器在显示循环末尾时提前重开](development/m3-review.md#桌面循环视频的提前解码)，保留尚在绘制的画面。复核了向后跳两帧和暂停，720p 起播及定位后仍有画面空档。
- 按 [D707](decisions/701-800.md#d707) 修复[循环视频随缓存增加纹理](development/m3-review.md#循环视频的纹理复用)的问题。保留九帧 720p 图像时，绘制器复用一张视频纹理。两种软件图形后端均核对了同时显示的曲绘和视频。
- 按 [D708](decisions/701-800.md#d708) 完成[桌面视频的顺播预读](development/m3-review.md#桌面视频的顺播预读)。单次绘制可提前准备后两帧，验证了跨秒、片尾和回退。720p 首次出现画面的等待仍有波动。
- 按 [D709](decisions/701-800.md#d709) 让相邻显示时刻[共用完全相同的视频图像](development/m3-review.md#桌面视频重复帧的存储和上传)。720p 编号视频的前九张图像可覆盖 12 个网格位置，仍保留独立的帧号。
- 按 [D710](decisions/701-800.md#d710) 在预览页开始播放时[提前准备视频](development/m3-review.md#桌面视频的首帧准备)。零秒前最后半秒可以预读首帧，负时间仍显示曲绘。另复现了高负载时连续重开解码器的问题。
- 按 [D711](decisions/701-800.md#d711) 修复交互播放在首帧较慢时不断重开 FFmpeg 的问题。[顺播可从现有解码位置追赶](development/m3-review.md#桌面视频在慢启动后的追赶)，主动跳转、倒退和暂停仍按新目标读取。
- 按 [D712](decisions/701-800.md#d712) 在每次输出中保留[设备欠载通知与上次回调的间隔](development/m3-review.md#桌面欠载通知距上次回调的时间)，隔离播放测试分别输出短缓冲与自动重开后的结果。
- 按 [D713](decisions/701-800.md#d713) 在设备详情里[对照欠载通知与音频回调的间隔](development/m3-review.md#设备详情中的欠载通知间隔)。低延迟自动重试前后分别显示各自的读数。
- 按 [D714](decisions/701-800.md#d714) 让桌面低延迟自动重试[沿用同一份音轨和已解码的采样](development/m3-review.md#默认缓冲重试沿用已解码的音乐)。按最后可听位置重新混音，设备不可用时仍保持暂停。
- 按 [D715](decisions/701-800.md#d715) 在[网页视频样谱加载检查](development/m3-review.md#网页视频样谱的加载阶段)中分开记录文件选择、Worker、Wasm 请求、标题和控件就绪。WebKit 首次超时的原因待复现。
- 按 [D716](decisions/701-800.md#d716) 修复[播放中更改循环保留范围](development/m3-review.md#桌面播放中更改循环保留范围)只影响下次打开的问题。流式与自动之间切换时同步更新已打开的解码器，保留混音队列。
- 按 [D717](decisions/701-800.md#d717) 在[查看输出和试音时保留原曲采样](development/m3-review.md#桌面设备试音后继续原曲)。旧输出会关闭，从设备页返回仍需手动继续。改换曲目、加载设置或进入曲库等页面会释放音轨。
- 按 [D718](decisions/701-800.md#d718) 修复[网页端拖动波形时切换横竖屏](development/m3-review.md#拖动网页波形时切换横竖屏)后松手跳到另一处的问题，缩放或波形移动后也会结束旧拖动。
- 按 [D719](decisions/701-800.md#d719) 用同一《Unary》输入[连续导出四种 PEZ 内谱](development/m3-review.md#四种-pez-内谱的连续导出)。桌面和离线网页逐项核对 CLI 报告、包内文件、解包和重新打开的视图。独立播放器实测仍待补充。
- 按 [D720](decisions/701-800.md#d720) 修正[桌面校准与回调空档](development/m3-review.md#桌面校准与回调空档)中的跟拍计数。起播等待和无交付时的点击不再占用“听节拍”的样本。保留画面试验和试听的时钟。
- 按 [D721](decisions/701-800.md#d721) 在[网页声音校准中的欠载](development/m3-review.md#网页声音校准中的欠载)出现后停止当前声音测试或试听，保留静音画面结果，引导重新跟拍。浏览器没有统计接口也能测试。
- 按 [D722](decisions/701-800.md#d722) 用 Phira 0.8.3 核对网页成品，[四种内谱的独立回读](development/m3-review.md#四种内谱的独立回读)均通过。独立 `prpr-pbc` 从 Phigros JSON 再转写时有高度时间限制。实机游玩仍待检查。
- 按 [D723](decisions/701-800.md#d723) 修复[官方谱面转写的末尾恒值事件](development/m3-review.md#官方谱面转写的末尾恒值事件)。用 `--as-written` 将《Unary》官方 JSON 转成 PBC 时不再报告 405 次无效越界，1,770 个音符起止在半毫秒内一致。记录了 Phira 两种读取路径在曲末的采样差异。
- 按 [D724](decisions/701-800.md#d724) 增加[数字输出首窗的音乐位置](development/m3-review.md#数字输出首窗的音乐位置)。Chromium 本地复现定位后首窗未匹配，窗内的跳转量与音源计划一致，未发现持续低电平。较早的 CI 没有分段数据，原因未定。
- 按 [D725](decisions/701-800.md#d725) 修复[网页切谱和换视图的首帧](development/m3-review.md#网页切谱和换视图的首帧)就绪前仍可看到和读到旧成绩的问题。保留画布尺寸，只有新场景确认可用后才撤下旧内容。
- 按 [D726](decisions/701-800.md#d726) 核对[整曲和曲末长按的离屏对照](development/m3-review.md#整曲和曲末长按的离屏对照)。五份 PEZ 共抽查 915 帧。PBC 末次长按起点的约 3 微秒差异分两次绘制验证，保留整毫秒差异。
- 按 [D727](decisions/701-800.md#d727) 修复[桌面视频的最后一帧](development/m3-review.md#桌面视频的最后一帧)。MP4 与 WebM 在 30 Hz 网格结束后保留实际末帧，跳到较长的内嵌音轨范围也能取到图像。回拖时仍按原网格取样。
- 按 [D728](decisions/701-800.md#d728) 修复[跨片尾暂停和回绕](development/m3-review.md#桌面循环跨过视频结束位置)时的短暂缺图。已缓存的末帧覆盖到 B 点前，保留早于片尾的缺口和现有缓存上限。
- 按 [D729](decisions/701-800.md#d729) 在[设备页](development/m3-review.md#设备页的两类欠载次数)保留混音和设备欠载次数。试音和播放分别核对，低延迟切到自动缓冲时对照前后变化。Linux 实测中后端可以在混音未补零时报告欠载。
- 按 [D730](decisions/701-800.md#d730) 核对[网页跨定位的实际音乐位置](development/m3-review.md#网页数字输出跨定位的连续取样)。从定位前的 128 毫秒开始连续取样，识别全程仍播放旧位置的情况。三种网页引擎均测到与计划一致或相近的跳转。
- 按 [D731](decisions/701-800.md#d731) 修复[网页暂停定位时长帧提前跳过和片尾退回首帧](development/m3-review.md#网页可变帧率视频的暂停定位与片尾)。网页为可核对时间戳的 WebM 选择覆盖目标时刻的画面。已在三种引擎用相同的可变帧率文件核对音乐位置与实际像素。
- 按 [D732](decisions/701-800.md#d732) 修复[循环从长帧中间起播](development/m3-review.md#网页循环起点位于长帧内部)时提前显示下一帧、重复跳转和已经收到画面仍等到超时的问题。整圈只有一张图时，三种引擎均可两次回绕而不重启或重新定位视频。
- 按 [D733](decisions/701-800.md#d733) 修复[浏览器能读出音轨却没有画面](development/m3-review.md#网页视频只能读出音轨)时曲绘被空白取代的问题。恢复图片尺寸后，视频跟到最新位置并移除对应提示。
- 按 [D734](decisions/701-800.md#d734) 修复[网页 MP4 的可变帧率和起播延迟](development/m3-review.md#网页-mp4-的可变帧率和起播延迟)。网页可定位到重排帧，长音轨不再把画面带过片尾。前导空白由播放器计时，只改浏览器使用的预览副本。
- 按 [D735](decisions/701-800.md#d735) 修复[网页循环终点前的长帧](development/m3-review.md#网页循环终点前的长帧)被下一帧提前取代的问题。三种浏览器还检查了切换难度后保留同一预览和画面延迟。
- 按 [D736](decisions/701-800.md#d736) 让[网页循环复用静止画面](development/m3-review.md#网页循环复用静止画面)，减少每圈重新定位时闪过曲绘的次数。只保留当前区间内确认过的图片，最多四张，合计不超过 4,194,304 像素。暂停或关闭视频后释放。
- 按 [D737](decisions/701-800.md#d737) 修复网页[暂停定位完成后收到旧画面](development/m3-review.md#暂停定位完成后收到旧画面)时过早结束等待的问题。WebKit 连续 510 次读取正确，保留 250 毫秒等待上限，另测从第 161 帧定位到第 174 帧。
- 按 [D738](decisions/701-800.md#d738) 在桌面[采用校准建议前复查输出](development/m3-review.md#采用校准建议前复查输出)。所选设备离线、系统默认已换到另一端点或无法核实时，只撤销声音测量和建议。用两路虚拟端点复现了直接采用旧值的问题。
- 按 [D739](decisions/701-800.md#d739) 在桌面[暂停后重新核对播放输出](development/m3-review.md#暂停后重新核对播放输出)。保留旧流时也会发现指定设备离线与接回，按实际输出选择采样率和校正。十二轮切换均保留四秒循环已有的 154,528 帧。
- 按 [D740](decisions/701-800.md#d740) 修复[网页暂停定位与重叠的解码时长](development/m3-review.md#网页暂停定位与重叠的解码时长)导致的旧帧问题。已用 CI 同版解码库复现并核对两种 FFmpeg 的输出。三种浏览器各检查 57 次 MP4 定位，21 个视频共 1,425 个显示时间戳保持一致。
- 按 [D741](decisions/701-800.md#d741) 增加[Phira 独立自动判定](development/m3-review.md#phira-独立自动判定)。在 30、60、120 Hz 对照七份短样和五份《Unary》成品，27,750 次结算均为 Perfect。八份成品的谱面零秒音符在前奏提前开始，另有两份 PBC 的部分结算相差一次更新。
- 按 [D742](decisions/701-800.md#d742) 修复[PEC 前奏流速](development/m3-review.md#pec-前奏流速)。读取晚到的第一条 `cv` 时，音符在这之前保持静止。反向写出时，原来从头就在滚动的线从第零拍写入流速。
- 按 [D743](decisions/701-800.md#d743) 修复[PEZ 首音与歌曲前奏](development/m3-review.md#pez-首音与歌曲前奏)。圆环式转 PEZ 时，给正偏移的第零拍判定音符留出前奏，嵌入的原稿仍用原拍位。独立 Phira 自动判定复测 36 次，首音提前从 24 次降到零。
- 按 [D744](decisions/701-800.md#d744) 补齐[圆环式转出的开场动作](compatibility/conversion.md#演出选项)。[前奏里的 Touch 和星星头](development/m3-review.md#前奏里的-touch-和星星头)已用《Unary》核对首两组 Touch 的出现、汇聚和消失。单独导出 PBC 和官方 JSON 时也为提前的动画留出前奏。
- 按 [D745](decisions/701-800.md#d745) 修正 PEC 和官方 JSON 中提前出现的 Touch。[辅助线复用时的音符出现时间](development/m3-review.md#辅助线复用时的音符出现时间)已用原谱、独立 Phira 画面和判定核对。官方 JSON 仍舍弃假音符，安装版和低性能设备待查。
- 按 [D746](decisions/701-800.md#d746) 修复[桌面视频暂停后的重复解码](development/m3-review.md#桌面视频暂停后保留预读帧)。从顺播切到暂停再恢复时保留当前帧与已准备好的后两帧，设为短循环时可继续使用。首次打开耗时仍须单独看。
- 按 [D747](decisions/701-800.md#d747) 在[循环缓存用完时](development/m3-review.md#循环视频缓存末端的画面)允许刚显示过的图像短暂留在屏幕上。仍请求缺少的帧，暂停时只显示精确画面。长时间重开和顺播误退仍要分开检查。
- 按 [D748](decisions/701-800.md#d748) 修正[循环预读时的顺序](development/m3-review.md#循环预读按播放顺序取帧)，缩短预读目标时保留正在打开的对应管道，跨整秒时也先取上一秒的最后一个网格帧。
- 按 [D749](decisions/701-800.md#d749) 修正[三路音量数字检查](development/m3-review.md#三路音量检查中的跨窗静音)。用实际低电平帧数核对间断，拒绝间歇大音量伪装的稳定小音量。未改变播放器缓冲和音量策略。
- 按 [D750](decisions/701-800.md#d750) 缩短[FFmpeg 的输出队列](development/m3-review.md#桌面视频的输出队列)。普通读取只让封装器排队一个图像包，较旧的 FFmpeg 可沿用默认值。已分开核对四版选帧和 720p 内存。
- 按 [D751](decisions/701-800.md#d751) 限定[桌面循环的最后一帧](development/m3-review.md#桌面循环的最后一帧)。新开的 FFmpeg 管道按剩余帧数输出。实测中途开启、缩短、延长和关闭循环，已区分循环终点与真正片尾。
- 按 [D752](decisions/701-800.md#d752) 修复[桌面循环的采样边界](development/m3-review.md#桌面循环的采样边界)。A 落在两个采样之间时，慢放不再每圈补一段静音。
- 按 [D753](decisions/701-800.md#d753) 修复[PEC 渐变流速跨越变速拍](development/m3-review.md#pec-渐变流速跨越变速拍)时的位移偏差，回读后在分段终点核对累计距离。
- 按 [D754](decisions/701-800.md#d754) 修复[浏览器自行恢复音乐](development/m3-review.md#浏览器自行恢复音乐)时谱面仍暂停的问题。已检查旧事件晚于新定位到达的情况。
- 按 [D755](decisions/701-800.md#d755) 拦截超过[判定线数量上限](development/m3-review.md#判定线数量上限)的 PEC 与官方 JSON 输出，避免回读丢音符。
- 按 [D756](decisions/701-800.md#d756) 修复[重新启用提示音](development/m3-review.md#切换视图时的打击音)时从声音中间开始播放的问题，保留其他声部的余音。
- 按 [D757](decisions/701-800.md#d757) 修复[桌面 MP4 首帧提前显示](development/m3-review.md#桌面-mp4-首帧提前显示)。带或不带内嵌音轨都保持歌曲时钟，等待期间显示曲绘。
- 按 [D758](decisions/701-800.md#d758) 修复[桌面曲终的有效采样](development/m3-review.md#桌面曲终的有效采样)计数。最后一块的补零不再推进时钟，正好填满时也不会多排一块。
- 按 [D759](decisions/701-800.md#d759) 加快[官方 JSON 的滚动距离计算](development/m3-review.md#官方-json-的滚动距离计算)。密集谱面导出改用累计值和二分查找。
- 按 [D760](decisions/701-800.md#d760) 修复[网页曲库打开失败后的书签](development/m3-review.md#网页曲库打开失败后的书签)提示和保存。区分可重试写入、需要重新打开与无索引预览。
- 按 [D761](decisions/701-800.md#d761) 修复[桌面曲库写入冲突后的预览](development/m3-review.md#桌面曲库写入冲突后的预览)。访问未保存时再查已提交的记录，避免漏读或重新显示已删除的书签。
- 按 [D762](decisions/701-800.md#d762) 修复[循环缺帧后的自动预读](development/m3-review.md#循环缺帧后的自动预读)。一次绘制会先取缺少的画面，再向前准备最多两帧，暂停与循环末帧均有限制。
- 按 [D763](decisions/701-800.md#d763) 在桌面和网页转换页[保留多曲目 ADX 的目录选择](development/m3-review.md#多曲目-adx-的错误恢复)。首个或中间目录损坏时可换曲继续，已对照 CLI 和三种浏览器。
- 按 [D764](decisions/701-800.md#d764) 修复[官方 JSON 的极近拍位与长按尾拍](development/m3-review.md#官方-json-的极近拍位与长按尾拍)。变速换算或末段时刻超限时不再生成倒序事件。
- 按 [D765](decisions/701-800.md#d765) 隔离[网页换难度时仍在保存的书签](development/m3-review.md#网页曲库打开失败后的书签)。旧操作不会使读取失败的新预览进入可编辑状态。
- 按 [D766](decisions/701-800.md#d766) 修复[连接 Slide 的瞬移接点](development/m3-review.md#原生与网页绘制对照)。正负歌曲偏移下，圆环的星星、箭头与模拟手指同时换段。
- 按 [D767](decisions/701-800.md#d767) 改进[网页转换列表的分页](development/m3-review.md#网页转换列表的分页)。触屏和键盘都能从第一条新增结果继续浏览。
- 按 [D768](decisions/701-800.md#d768) 修复 [PBC 长按尾秒](development/m3-review.md#pbc-长按尾秒与高度)。《Unary》五个难度 172 个 Hold 转换后都能还原尾秒，异常变速不再写出错误时刻。
- 按 [D769](decisions/701-800.md#d769) 处理[完全静音后已预混的提示音](development/m3-review.md#桌面预混后的音量调整)，补测虚拟输出从 8,192 Hz 切换到 48 kHz。
- 按 [D770](decisions/701-800.md#d770) 修复[网页切换难度时迟到的音乐时长](development/m3-review.md#网页曲尾的小节线)，保留成功和失败两种情况下的时间轴范围。
- 按 [D771](decisions/701-800.md#d771) 让桌面和网页[分批补回散装谱面的原件](development/m3-review.md#分批补回散装谱面的原件)。核验配套媒体后再激活原条目，预览后媒体变化则拒绝提交。
- 按 [D772](decisions/701-800.md#d772) 修复 [MA2 连接 Slide 的跨变速写出](development/m3-review.md#ma2-连接-slide-的变速接点)。展开路径保留原分段，接点按实际移动秒数分配。
- 按 [D773](decisions/701-800.md#d773) 修复[网页离开预览时误重播](development/m3-review.md#网页离开预览时的播放操作)，并记录 `d63672b2` 的[两种原生架构与网页逐帧对照](development/m3-review.md#原生与网页绘制对照)。
- 按 [D774](decisions/701-800.md#d774) 统一[桌面触屏与鼠标点空白处的处理](development/m3-review.md#桌面点按与候选窗定位)，保留滚动与取消手势的编辑状态。
- 按 [D775](decisions/701-800.md#d775) 核对 [MA2 的位置、持续时间与 BPM](compatibility/ma2.md#写出)，阻止导出后读回会丢音符或丢变速的数值。《Unary》五档导出内容未变。
- 按 [D776](decisions/701-800.md#d776) 让桌面和网页共用 [WebM 时间戳读取](development/m3-review.md#桌面和网页的-webm-首帧)。Windows 已用两版 FFmpeg 和两种浏览器核对延迟首图、稀疏帧和回退。
- 按 [D777](decisions/701-800.md#d777) 处理[多窗口下载与移除](development/m3-review.md#跨窗口更新和重新下载)。Firefox 有更新等待时，直接退出浏览器再断网重开的失败已在新旧版复现，先关本站窗口完成切换可恢复。
- 按 [D778](decisions/701-800.md#d778) 在 [RPE 写出前核对相邻拍位](development/m3-review.md#rpe-相邻变速点和动画)。极近变速点不再和零拍合并，同拍动画、真假 Hold 和计分已用 CLI 回读复测。
- 按 [D779](decisions/701-800.md#d779) 修复[桌面保调重复播放](development/m3-review.md#桌面保调循环的采样相位)。内存中模拟 61 分钟、7,320 圈，两声道 2,928 万帧和参考完全一致，未测实体声卡。
- 按 [D780](decisions/701-800.md#d780) 补齐[网页收藏原件的存储回退](development/m3-review.md#网页原件存储的写入能力)。明确不支持 OPFS 写入时使用 IndexedDB，权限与容量错误仍然提示，已有原件不可读时不覆盖。
- 按 [D781](decisions/701-800.md#d781) 保留 [PEC 相邻时刻、偏移和 BPM](development/m3-review.md#pec-时间数值的回读)。对无法准确表示的时序，独立 PEC 与 PEZ 内谱都遵守严格转换策略。
- 按 [D782](decisions/701-800.md#d782) 只核对 [PEC 实际写出的时间键](development/m3-review.md#pec-时间数值的回读)。不同拍位在 Phira 中合并时提示发生冲突的两个数值，严格模式停止导出。
- 按 [D783](decisions/701-800.md#d783) 保持 [PEZ 扩展字段顺序](development/m3-review.md#pez-信息文件的重复写出)。复核《Unary》四种内谱的信息文件与媒体。
- 按 [D784](decisions/701-800.md#d784) 复测 [30 fps 高倍率视频](development/m3-review.md#高倍率播放和循环末尾)。稳定绘制时顺播与循环按需预读两到四格，回绕前保留本圈仍要显示的画面。
- 按 [D785](decisions/701-800.md#d785) 复核[不同倍率下准备视频的时间](development/m3-review.md#变速下的首图准备)，同时覆盖前奏中途改速。
- 按 [D786](decisions/701-800.md#d786) 复测[绘制间隔波动时的高速循环](development/m3-review.md#绘制间隔波动时的高速循环)。遇到五格步长时临时多留一张图。实际调度下仍可能等解码。
- 按 [D787](decisions/701-800.md#d787) 补齐[严格写出失败的中文诊断](development/m3-review.md#严格写出失败的中文诊断)。桌面和网页保留原始数值，允许切换语言后查看或改策略重试。
- 按 [D788](decisions/701-800.md#d788) 统一网页对无曲名谱面的下载命名，复测严格停止后切换策略并下载同格式成品。
- 按 [D789](decisions/701-800.md#d789) 修复[独立转换器从磁盘启动](development/m3-review.md#独立转换器从磁盘启动)。CI 构建单文件后从 `file:` 打开，不依赖本地服务器。
- 按 [D790](decisions/701-800.md#d790) 让独立转换器和两端播放器共用[中文诊断词典](../assets/i18n/diagnostics.zh-CN.json)。更换旧版分文件示例时重新生成浏览器绑定和 `pkg/` 下的样谱、说明模块。
- 按 [D791](decisions/701-800.md#d791) 区分独立转换器的文件重选、读取、难度预览和写出重试。拒绝多份谱面后保留当前结果，取消重选不重复导出。
- 按 [D792](decisions/701-800.md#d792) 将多曲目 ADX 恢复逻辑移到 `urg-wasm`，保留客户端原调用路径。独立转换器也可在读取失败后重新选曲，并正确切回包顶层。
- 按 [D793](decisions/701-800.md#d793) 在近似的下落视图中标出悬空 Touch 的判定位置，打击特效留在该高度。用户看到的《Unary》Master 13 约 37 秒处“提前消失”的 Drag 就是这些 Touch。
- 按 [D794](decisions/701-800.md#d794) 把桌面端循环切换的按钮改为下拉列表，开关类设置改为开关，转换页的分页改用左右箭头。设置中增加“音符流速”。
- 按 [D795](decisions/701-800.md#d795) 在圆环视图的自动演示中显示 Touch 烟花（彩虹环和火花，1.5 秒）。
- 按 [D796](decisions/701-800.md#d796) 读取并显示 Phira `extra.json` 的十种内置屏幕特效，自定义着色器和 `videos` 暂不绘制。
- 按 [D797](decisions/701-800.md#d797) 不再为起止值相同的 RPE 事件报告未知缓动，播放器按 `backgroundDim` 调整背景遮罩。
- 按 [D798](decisions/701-800.md#d798) 统一桌面与网页的连击位置和步进单位按钮位置，下落视图的 Hold 改为实心。
- 按 [D799](decisions/701-800.md#d799) 放大并延长圆环烟花，连击数下加底色。
- 按 [D800](decisions/701-800.md#d800) 增加“Touch 落到判定线”设置，两端默认关闭，是否默认开启待用户决定。
- 按 [D801](decisions/801-900.md#d801) 在视频循环快到 B 点时提前打开下一圈的解码，满载 4 倍速回到 A 点不再无图。
- 按 [D802](decisions/801-900.md#d802) 绘制 Phira 谱面包自带的着色器，两端的特效都覆盖背景。`global` 和 `extra.json` 视频仍未实现。
- 按 [D803](decisions/801-900.md#d803) 两端逐页截图后统一圆环连击、开关样式、样例按钮、曲库难度按钮宽度和 BPM 写法。
- 按 [D825](decisions/801-900.md#d825) 把星星头改为实心五角星、下落视图的 Hold 尾部改为细边封口，并做了每种音符的样式总表。判定线音符没有尾判字段，加入判定尾部的格式时再补。
- 按 [D826](decisions/801-900.md#d826) 把桌面端的音量和预览选项改为和网页端一样的弹出面板，`M` 在播放页弹出“音量和同步”。Linux 上缺少 `zenity` 时，启动询问不再被当成取消而直接退出，改为以安全模式启动。
- 按 [D827](decisions/801-900.md#d827) 去掉网页端面板遮罩的模糊，两端都只把画面调暗。
- 按 [D828](decisions/801-900.md#d828) 补上旋转星形 Tap、烟花 Touch 和下落视图保护音符的样式，地雷改为灰色，预览的下落视图显示不判定的地雷，Hold 身体改为圆角。用户还要求导出到 Phira 时可选给地雷盖噪域（默认关闭），已按 D830 实现。
- 按 [D829](decisions/801-900.md#d829) 把两端的音量和预览选项面板移到画面右边，宽 360 像素，遮罩调暗 20%；网页端手机竖屏时贴底。
- 按 [D830](decisions/801-900.md#d830) 在圆环谱转判定线谱时可选给地雷盖噪域，默认关闭。官方 Phira 忽略噪域，Phira Pro 读 RPE 谱面包旁的噪域文件，带第 901 号合并请求的版本读官方谱面里的。还没在支持噪域的 Phira 里实际打开。
- 按 [D831](decisions/801-900.md#d831) 让桌面播放器和网页端一样播放 3 秒后隐藏控件，面板、列表、布局编辑打开或正在操作时不隐藏，网页端在布局编辑时也不再隐藏。
- 第三轮代码审查逐个文件通读全部代码，进度和发现记在 [第三轮通读](development/m3-code-review-reading.md)；功能代码和 Python 构建工具已读完，Rust 测试代码也已读完，网页端测试脚本读了 47 个；2026-12-31 按维护者要求停下，没读的文件见[接手须知](#没读完的代码审查)。
- [M3 试玩说明](development/m3-tryout.md)讲怎样从 CI 产物拿到最新构建、要在真机上试什么、这一轮的改动在哪里看。
- 按 [D833](decisions/801-900.md#d833) 让桌面视频在没有 FFmpeg 时改用系统解码器（Media Foundation、AVFoundation、GStreamer），FFmpeg 中途出错也换过去；都不行时提示缺什么、怎么装，`extra.json` 视频同样提示。Windows 和 macOS 只在 CI 上测过。
- 按 [D832](decisions/801-900.md#d832) 新增试玩构建工作流，推送到 `feat/player` 后在 Actions 的产物里下载三个系统的桌面包和网页。网页端在纯 HTTP 的局域网地址下也能打开谱面了。
- 按 [D804](decisions/801-900.md#d804) 让两端都能打开解包后的 Phira 文件夹。参考谱面的试播结果记在 [M3 目标对照](development/m3-status.md#参考谱面试播)。
- 按 [D805](decisions/801-900.md#d805) 修好代码审查发现的问题，审查范围、结论和缺口记在 [M3 代码审查](development/m3-code-review.md)。
- 按 [D806](decisions/801-900.md#d806) 至 [D812](decisions/801-900.md#d812) 重画 Touch，补上 Phira 的 `global` 特效、`attachUI`、`extra.json` 视频和连击层次，以及 MajdataPlay 的双押连线和 Touch 叠加边框。
- 按 [D813](decisions/801-900.md#d813) 和 [D814](decisions/801-900.md#d814) 让流速和播放倍速既能选也能手动输入；按 [D815](decisions/801-900.md#d815) 和 [D816](decisions/801-900.md#d816) 画出 RPE 画笔线、播放谱面自带的打击音；按 [D817](decisions/801-900.md#d817) 统一两端快捷键、设置名称和字体；按 [D818](decisions/801-900.md#d818) 画出绝赞闪烁和保护光晕。
- 按 [D819](decisions/801-900.md#d819) 让两端都能拖动曲名、难度、分数、连击和状态五块并自动对齐，拖到边缘可停靠在谱面外，布局随设置和备份保存。用户选定连击不加描边（记在 D809）。待办：Tap、Hold、Slide 和下落音符的外形方案需先给用户挑选。
- 按 [D820](decisions/801-900.md#d820) 让桌面端直接打开谱面文件夹：启动参数、拖入文件夹，或按住 `Shift`、右键点“打开文件”、按 `Ctrl+Shift+O` 选择文件夹。
- 按 [D821](decisions/801-900.md#d821) 用 Phira 自己的读谱代码核对导出包：贴图随转换带上，RPE 不写起止同拍的事件，PEC 和官方谱面的曲线按误差切段。
- 按 [D822](decisions/801-900.md#d822) 用 MajdataPlay 自己的路径计算核对 Slide Code：约 4400 个随机路径形状一致，不离开起点的路径改为保留原文。
- 按 [D823](decisions/801-900.md#d823) 统一两端的标题栏标签、收藏位置、设置和步进图标，桌面端补上快捷键列表。待用户确认：桌面端是否也要“预览选项”弹出面板。
- 已分开复测[桌面混音](development/m3-review.md#桌面混音基准)与[桌面持续播放](development/m3-review.md#桌面单独播放复测)。305 秒内 588 次独立定位均一致，混音欠载 0 次，设备报告 23 次。
- [网页单独播放复测](development/m3-review.md#网页单独播放复测)中，Chromium 跑 305 秒，Firefox 与 WebKit 各跑 60 秒，共 417 次独立定位都一致。前两者音频时钟落后于页面时间，WebKit 的空输出仍报告写入失败。
- 没有并行编译时又测了两轮[万条曲库](development/m3-review.md#单独滚动复测)。六次均滚动 240 帧，最多同时挂载 22 张卡片。三种引擎各有超过 100 毫秒的刷新间隔。
- [Firefox 的搜索后滚动](development/m3-review.md#搜索后立即滚动)复现了原生编辑结束时的光标回跳。检查结果数并在下一帧发起手势后，60 次均到达末尾。保留焦点和位置断言。
- [网页安装与独立窗口](development/m3-review.md#网页安装与独立窗口)按 [D492](decisions/401-500.md#d492) 修复同一来源的安装标识冲突。Chromium 156 临时资料下通过双目录安装、关服断网启动与分别卸载。离线应用缓存按目录区分，浏览器同源数据仍可能共享。
- [网页安装入口](development/m3-review.md#网页安装入口)按 [D499](decisions/401-500.md#d499) 只在用户操作时发起浏览器安装。三种引擎验证了模拟确认与取消。Chromium 两份独立安装核对了下载状态和离线图标。手机系统菜单和实际主屏幕启动待测。
- [网页连续播放与换谱](development/m3-review.md#网页连续播放与换谱)按 [D493](decisions/401-500.md#d493) 分开合成背景，复用分数与判定线文本，跳过隐藏波形。换谱及缩放立即同步滑块，避免首帧前的定位沿用旧范围。
- [网页盘面缓存](development/m3-review.md#网页盘面缓存)按 [D500](decisions/401-500.md#d500) 在 WebGL 2 中复用圆环的固定图形。上限为单张 2,048 × 2,048，超出或分配失败时保留完整绘制。
- [复用网页盘面的颜色附件](development/m3-review.md#复用网页盘面的颜色附件)按 [D523](decisions/501-600.md#d523) 保留能容纳当前盘面的单张图像。指定软件合成时，反复切换两种尺寸每轮只分配两次，仍有超过一秒的画面请求间隔。
- [回调先于循环定时器](development/m3-review.md#回调先于循环定时器)时按 [D525](decisions/501-600.md#d525) 在请求或提交旧画面前处理到期循环。三种引擎已验证故意延迟定时器后先暂停音乐并读时。主线程停顿仍会延后响应。
- [播放性能监视器](development/m3-review.md#播放性能监视器)按 [D501](decisions/501-600.md#d501) 复用播放库的帧率、1% Low 和卡顿统计。已修复取整时钟少计同刻提交，两端按可用空间显示提交前耗时与帧间隔图。网页控制栏隐藏时仍显示实时帧率。 按 [D502](decisions/501-600.md#d502) 加入抽样帧的音符估算和盘面绘制统计，区分提交顶点、缓存复制与 Canvas 2D 路径。 按 [D503](decisions/501-600.md#d503) 在提交画面后观测音乐位置。桌面另列混音队列、回调与欠载，网页分开显示已加载的音乐时长和提示音延迟。 按 [D504](decisions/501-600.md#d504) 分列混音与设备欠载，校准看合计，设备详情按 D729 同时保留分项。 按 [D516](decisions/501-600.md#d516)，设备页另列[上次设备欠载时的队列](development/m3-review.md#设备报告欠载时的队列)，不改变缓冲默认值。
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
- [M3 代码审查](development/m3-code-review.md)记录 2026-12-30 按模块审查 `feat/player` 全部改动的范围、修复和剩下的缺口；2026-12-31 的复查补上了视频容器模糊测试（D824）和两端共用的偏好样例，每个文件的检查结果在[逐文件检查](development/m3-code-review-files.md)。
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
- [桌面设备参数与实际回调](development/m3-review.md#桌面设备参数与实际回调)补上 Linux 隔离测试，覆盖设备探测、重开、离线回退和再次使用原偏好。按 [D608](decisions/601-700.md#d608) 让提示避开可见的采样率、缓冲请求、实际回调与欠载记录。
- [桌面参数回退提示](development/m3-review.md#桌面参数回退提示)按 [D609](decisions/601-700.md#d609) 区分部分回退和全部自动。重选输出或重试成功后清除旧警告，保留其他操作的反馈。
- [刷新输出列表时的键盘焦点](development/m3-review.md#刷新输出列表时的键盘焦点)按 [D610](decisions/601-700.md#d610) 保留。查找期间可继续用 Tab 切换，不能点按刷新或重复发起扫描。
- [桌面播放和校准中断](development/m3-review.md#桌面播放和校准中断)已验证断开服务后暂停、保留位置、重新选择原输出及手动续播。指定耳机离线时不向其他设备播测试音，静音测试仍可用。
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
- [桌面窗口和网页离线互导](development/m3-review.md#桌面窗口和网页离线互导)已验证 Linux GTK 导出的 ADX 备份在未下载样谱的三个浏览器中重开，桌面端可读取网页完整包和网页增量。新增 [CI 检查](development/README.md#m3-网页播放器)从 Rust 原生 ZIP 开始，经过实际网页界面和下载流程。另用原生示例 ZIP 在三个引擎中只恢复偏好，核对语言、播放与步进设置、曲库版本号及本机校正，再退出并断网重开。
- [桌面键盘恢复](development/m3-review.md#桌面键盘恢复)按 [D517](decisions/501-600.md#d517) 在确认时聚焦取消。320 × 280 的中英文窗口已用键盘选包、预览、取消、确认并核对修复前后的文件。
- [网页键盘恢复](development/m3-review.md#网页键盘恢复)按 [D517](decisions/501-600.md#d517) 聚焦预览摘要，重算后保留类别焦点，取消后回到恢复按钮。已在三种浏览器的 320 × 280 视口验证按键、按钮边界和离线恢复。
- [网页备份的打开和重试](development/m3-review.md#网页备份的打开和重试)按 [D605](decisions/601-700.md#d605) 处理暂停未完成时关闭弹窗、存储恢复后重试和多个标签页的独立设置。
- [换视图和换谱时的曲库操作](development/m3-review.md#换视图和换谱时的曲库操作)按 [D606](decisions/601-700.md#d606) 保留同一难度正在保存的书签和校正，隔离先前难度的操作。
- [网页连续选择难度](development/m3-review.md#网页连续选择难度)按 [D607](decisions/601-700.md#d607) 跟随最后一次选择，载入期间停止播放和拖动输入，保留可继续操作的难度菜单。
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
- [网页视频时长晚到](development/m3-review.md#网页视频时长晚到)按 [D614](decisions/601-700.md#d614) 等待有效时长并恢复到最新位置。已经复现并修正暂停后仍停在开头的情况。原 CI 超时没有留下两个解码器的状态，后续失败会列出最近的事件。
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
- [网页设置滑块的读数](development/m3-review.md#网页设置滑块的读数)按 [D611](decisions/601-700.md#d611) 直接包含百分比或毫秒单位，重置与保存失败回退同步更新。导入的小数百分比首次调节后才取整。
- [桌面转换与键盘回读](development/m3-review.md#桌面转换与键盘回读)按 [D521](decisions/501-600.md#d521) 保留后台任务与成品预览的焦点。GTK 和 Zenity 已分别走通 ADX 转 PEZ 和 PEZ 转 ADX，包内文件与 CLI 逐件一致。
- [网页转换与键盘回读](development/m3-review.md#网页转换与键盘回读)按 [D522](decisions/501-600.md#d522) 返回原成品或对应玩法的起终点按钮。三种引擎已核对点按和键盘交替操作。校验结束后保留已移到导航的焦点。
- `urg-tests` 的文档、样谱与 Schema 从运行时工作副本读取。修复了共用 Cargo 缓存时误查另一副本的问题，已用原错误复现中英文手册章节错位。
- 桌面和网页从同一份 [options.json](../apps/client/web/options.json) 读取倍率、帧率、偏移与选谱限制，浏览器切换到不可选的旧值时恢复默认选项。
- [音画校准](development/m3-review.md#音画校准)的双轮计算、原生混音和 WebAssembly 绑定已通过模拟时序测试，已接入[桌面校准页](user-guide.md#桌面音画校准)和网页端的“音量和同步”。两端允许手动切换全局和四种本机输出方案，校准只在主动采用时写入当前方案。离线备份保留全局校正，不迁移输出方案和端点参数。单谱面画面校正按谱包和难度独立保存，清除最近记录仍保留。两端完整及增量备份已互读，合并时本机非零值优先。
- [网页校准窗口与键盘返回](development/m3-review.md#网页校准窗口与键盘返回)按 [D530](decisions/501-600.md#d530) 让短窗的停止按钮保持可见。三种浏览器共 342 组检查覆盖听节拍、看过线和试听。长按 Esc 不再连带关闭弹窗。
- [网页校准中更换输出](development/m3-review.md#网页校准中更换输出)按 [D531](decisions/501-600.md#d531) 清除旧声音结果和建议。三种浏览器均用模拟输出变更和定时按键核对保留画面、重测声音及保存。
- [网页校准等待声音启动](development/m3-review.md#网页校准等待声音启动)按 [D533](decisions/501-600.md#d533) 限时约 3 秒。Firefox 无音频服务时超时或主动取消，接回私有空输出后均在同页重测、采用并刷新读回。
- [本地诊断](../apps/client/src/diagnostics.rs)的固定事件、筛选、完整日志、可删减报告及保留策略已共用。已修复带引号密钥、JSON Windows 路径和非 ASCII 邮箱的脱敏。[桌面日志页](user-guide.md#桌面日志和诊断)和[网页日志页](user-guide.md#网页日志和诊断)分别使用独立的 SQLite 和 IndexedDB。多窗口写入、筛选导出和报告预览见[验收](development/m3-review.md#本地日志和诊断)。
- [桌面输入法与编辑焦点](development/m3-review.md#桌面输入法与编辑焦点)按 [D612](decisions/601-700.md#d612) 在曲库与日志中显示组字光标和选区。小窗口滚动后继续输入能回到当前字段。
- [桌面文本选区与剪贴板](development/m3-review.md#桌面文本选区与剪贴板)按 [D613](decisions/601-700.md#d613) 统一曲库和诊断的键盘编辑。移动和删除保留完整字素。超长粘贴或取消组字时保留原文和选区。
- [桌面点按与候选窗定位](development/m3-review.md#桌面点按与候选窗定位)按 [D615](decisions/601-700.md#d615) 复用已排版的字形。支持点击和轻触定位、鼠标拖选及 Shift 点击扩选。系统输入法的候选窗仍需真机复核。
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

**先读本页开头的[接手须知](#接手须知)，再继续在 `feat/player` 验收 M3。** [M3 目标对照与已知限制](development/m3-status.md)按 VISION 的功能范围和验收标准逐项列出现状，并列出需要真机确认和需要用户决定的事项（2026-12-30，12-31 逐行重新核对，并按用户 12-30 反馈的每一项和两端每个播放控件列出结果）。 桌面 MP4、WebM 和长循环已用编号片复测，收藏与备份已覆盖 Windows、Mac mini 和网页间的迁移。已验证[变速下的首图准备](development/m3-review.md#变速下的首图准备)和[不同版本网页共存时的离线升级](development/m3-review.md#跨窗口更新和重新下载)。Windows 离屏端已测 30 和 60 fps 下的变速、定位与循环。下一步在实际显示器和音频设备上核对绘制间隔、回绕时的解码等待和声画偏移。Firefox 有更新等待时，先关闭本站所有窗口再退出浏览器。

- 另用真机核对热插拔、声画延迟、手机浏览器触控与离线安装，结果记入 [M3 验收记录](development/m3-review.md)。低延迟和独占模式按后端能力分别验证。

[M3 分支检查记录](development/m3-review.md#分支检查记录)保留历史失败、重试与运行器容量记录。`40cda5fc` 的[视频时间戳、多窗口更新和格式回读检查](https://github.com/urntt/universal-rhythm-game/actions/runs/52624870394)六项通过。2026-12-30 打磨后的 `07b8b80d` 六项检查全部通过（含 macOS、Windows、Linux、网页库和覆盖率）。后续提交的结果另行核对。

### 其他跟进事项

1. 维护者可在 [GitHub Releases](https://github.com/urntt/universal-rhythm-game/releases) 审阅 `urg 0.1.0-alpha.1` 的现有草稿和 10 个附件。按本次决定暂不公开，保留 Cargo 发布限制与 npm 的私有标记。见[公开前清单](development/m2-review.md#公开前仍需完成)。
2. 草稿对应 `68e3ede`，后续文档提交不改变附件。不要为这份草稿另推同名标签或重复创建草稿。若需要更换候选构建，先核对[手动草稿流程](development/README.md#发布-cli)和既有的人工修改。
3. 按[待确认事项](decisions/review.md)分批核对仍待试玩或设备确认的暂定决策。改动较大的条目（如容器形式、Slide 方向、跨玩法映射）需要同步修改代码和规范。
4. 处理 Fuzz 工作流发现的崩溃。CI 覆盖率任务列出未覆盖的行，优先补充联网、溢出和 I/O 失败分支。
5. M3 双视图、时间轴、自动演示及图形化转换已有原型。按[验收记录](development/m3-review.md)对照九项兼容目标及 URC，继续补齐桌面设备、手机浏览器、导出回读与离线分发测试。另用 AstroDX 直接打开 ADX 原包与成品，补测 Phira 的 PEC、官方谱面和 PBC 内谱，按[已有记录](compatibility/player-checks.md#unary)记录版本和观察。滑条与触摸手感留到 M4 可游玩时验证。
6. MajSimai 的 `c` 标记、`||s` 拍号和 Slide Code 已经支持。Slide Code 路径已与 MajdataPlay 的路径计算逐点比较（D822），星星移动快慢和经过的判定区还没有对照。MA2 第 0 小节对应的时间待用游戏实际数据核实。
7. 宿主解压皮肤和插件时继续使用 `urg-archive`（D394、D450），按 D383 只接受 UTF-8 文件名。

## 暂定决策记录

D1 记录了早期的推送方式，不代表对后续操作的授权。

- [D1 至 D100](decisions/001-100.md) 涵盖初期架构、转换、格式与玩法。
- [D101 至 D200](decisions/101-200.md) 涵盖判定、曲库、偏好、平台与内容服务。
- [D201 至 D300](decisions/201-300.md) 涵盖资源、编辑、演出与触屏玩法。
- [D301 至 D400](decisions/301-400.md) 涵盖路径、渲染、格式兼容、资源包和转换报告。
- [D401 至 D500](decisions/401-500.md) 涵盖 CLI 写入保护、格式兼容和 M3 播放器原型。
- [D501 至 D600](decisions/501-600.md) 涵盖播放性能监视器、循环播放和书签并发编辑等工作。
- [D601 至 D700](decisions/601-700.md) 涵盖本谱校正、同步自检与预览布局。
- [D701 至 D800](decisions/701-800.md) 涵盖网页音频欠载读数、M3 打磨中的控件、特效与布局。
- [D801 至 D900](decisions/801-900.md) 涵盖 M3 播放控制、皮肤、玩法映射和信息显示。
- [D901 起](decisions/901-1000.md) 涵盖模拟接触、演示设置和后续打磨。

新增决策在最后一卷按序追加，以 `## D编号` 为标题，在决定后写明理由。每卷最多 100 项，开新卷时更新本节与相邻卷的导航。

## 参考项目

用户允许参考以下项目（2026-12-16）。对照结果和后续计划：

- [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart)：作者的旧 TypeScript 项目，未附许可证，可参考。圆环式转判定线式的布局已按其实测参数修订（D23）。判定线式转圆环式的规则也已移植（D25）。其通用中间表示（trigger、contact、release、hold、follow 等交互部件）不取代 URC 的玩法原生存储，留作 M2–M4 玩法模块的派生交互层参考（D26）；其“等价”保真级别可在转换报告中考虑。
- [mai-falling-mode](https://github.com/urntt/mai-falling-mode)：作者为 MajdataPlay 写的 Falling Mode 的干净代码（`new-files/`），未附许可证。`patches/` 是对 GPL 文件的修改，不参考。`docs/FALLING-MODE.md` 的 Touch 高度顺序与 D23 一致；按 Slide 判定点判定、按位置比例评级等规则留给以后的下落式玩法模块。
- [MajdataPlay](https://github.com/urntt/MajdataPlay) 与 Phira：GPL-3.0，只参考行为，不复制代码。Phira 的偏移、旋转、父线和判定宽度已核对并写入 [RPE 兼容说明](compatibility/rpe.md#与-phira-行为的对照)。
- 汇聚型 Touch、星星头旋转和烟花彩虹线已作为表现优先的演出选项实现（D39），Touch、星星和烟花已完成 URG 输出与 Phira 的离屏绘制对照，实际游玩待核对。路径中途的缓动形状仍按直线处理，见[跨玩法转换](compatibility/conversion.md#暂缓的布局)。

## 需要用户处理

- [VISION 对照表](development/vision-audit.md)按 VISION 全文逐条核对了 M1 至 M3，列出缺口、没法核实的内容和影响较大的暂定决定，等用户看过再定先补哪些（2026-12-31）。
- [M3 目标对照与已知限制](development/m3-status.md#需要你在真机上确认)列出打磨后需要真机确认的七项，以及[需要用户决定](development/m3-status.md#需要你决定)的音符造型、桌面端“预览选项”面板、悬空 Touch 默认值和视频循环的内存取舍。
- [待确认事项](decisions/review.md)按试玩、设备、授权、存储和制谱等场景分组，记录了哪些参数和取舍仍待确认。
- M2 暂不公开。后续有条件时用 AstroDX 补测《Unary》原包和成品，有试玩界面后再核对触摸判定与手感。

## 工作区与交接

- 本次交接时 Git 已初始化。接手时用 `git status --short --branch` 和 `git remote` 核对最新状态。已有提交时再用 `git log -1` 查看最近的变更。
- 根目录 `temp/` 存放私人参考资料，已通过 `.gitignore` 排除。文档测试在扫描前跳过这个目录。手动打包或上传文件夹时也应排除该目录。继续设计所需的结论见 [VISION.md](../VISION.md)，无需读取私人记录。
- 按[贡献指南](../AGENTS.md)维护文档。确认后的长期决策写入 [VISION.md](../VISION.md)，在本页更新讨论位置、待确认事项和下一步。README 和用户手册的中英文内容各自保存在同一文件中。
