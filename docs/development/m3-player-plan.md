# M3 开发与验收顺序

这里记录从 `dc4868f6` 继续开发的范围和复测方法。[项目愿景](../../VISION.md#开发路线)定义交付条件，[当前进展](m3-status.md)记录实际能力，[试玩说明](m3-tryout.md)说明怎样取得测试包。下列目标均需以测试或实测记录验收。一个参考入口可能同时对应多个阶段。

## 交付顺序

| 顺序 | 范围 | 复测方法 |
| --- | --- | --- |
| 1 | 打开、续播、暂停、控制栏、解码与导入 | 两端分别打开《Unary》ADX Re:Master 14。起点 0:00，点续播才直接播放。覆盖切难度、后退、缓存重开、失焦和另外一个窗口清除记录。对照 [WebKit 和系统视频记录](m3-review.md) |
| 2 | 设置来源、界面过渡和提示 | 完成下面的跨难度操作。再查明暗主题、窄屏、键盘、触控、减少动态效果、旧设置与旧备份 |
| 3 | 双向预览、Mod 和来源记录 | 在《Unary》两份谱包上切换视图、定位、变速和循环。核对原谱恢复、落点、每个结果对应的动作与声音。用同一输入核对转换页与 CLI |
| 4 | 判定、原创特效、皮肤与预设 | 从 PEZ 第 45½ 拍跨线的 Tap 和 Flick 双押开始，核对播放、拖回、循环三种途径的命中和消退，再查长按、连打、分支、缺件和离线恢复 |
| 5 | 全量补齐和复核 | 逐项关闭两张对照表中的差异，完成[遗留审查](m3-code-review-reading.md)、跨平台与真机复测。用同一提交提供试玩包、实测条件、差异与限制，维护者复核后再开始 M4 |

## 已定行为

- 控件默认常显，开启隐藏后空闲 3 秒隐藏。快捷面板保持播放，离开播放器自动暂停。进入完整设置也暂停。回到同一张谱保持原进度和暂停状态。重新打开从头开始。
- 每项设置独立跟随玩法全局值或只对当前谱包、难度和玩法生效。操作前看得见来源，快捷调整写回当前来源。单谱值与全局值相等时仍保留覆盖。恢复跟随只清除此项。清除最近记录保留单谱偏好、书签和校正，同时移除续播点。
- 下落式容纳自由判定线和固定轨道。优先显示原谱编排，只有缺少目标布局才生成近似布局。Touch 和 Slide 独立设置。Touch 默认原位汇聚，可把 Touch 和 Touch Hold 落到判定线。带标记的彩虹烟花始终保留，Touch Hold 只在结束时触发一次。
- Slide 默认沿轨下落，允许保留原样、悬浮下落或转为独立 Drag。按映射提供适用的 Flick 选项。星星头与路径分别处理，按整条或独立点反馈，避免一条动作重复判定。反向默认把 Flick 映射成 Break EX Tap，Drag 沿用自动合并。
- 圆环式默认各命中点分别显示判定，同键替换并重新播放文字动画。下落式默认隐藏判定文字，保留特效、Combo 和分数。等级默认全部，Break 分值开启，独立 Critical Perfect、Fast/Late 和 Hold 起点文字关闭。普通、Touch、Slide、Break 分开筛选。演示不伪造早晚，不写玩家成绩。
- 两套原创特效分别设计。下落式普通 Hold 按 Phira 的实际倍率规则检查触发时刻，粒子发出后留在命中位置。皮肤支持整套、组件大类、具体类型、素材变体及预设。更换父级时仅有冲突才询问，用户调整按新组件原始参数等比计算。按单谱、玩法、全局选择预设。默认谱面资源优先，允许设置例外，缺失时尝试另一来源，最后回退到内置资源并显示原因。

## 设置来源的验收样例

将下落式全局流速设为 1.00×。只在 ADX Re:Master 14 上将流速设为 1.25×、Touch 设为落到判定线。在快捷面板把流速改到 1.50×，把仍跟随全局的 Slide 改为独立 Drag。

| 打开下落式预览 | 流速 | Touch | Slide |
| --- | --- | --- | --- |
| Re:Master 14 | 1.50×，仅此谱面 | 落到判定线，仅此谱面 | 独立 Drag，跟随全局 |
| Master 13 | 1.00×，跟随全局 | 原位汇聚，跟随全局 | 独立 Drag，跟随全局 |
| Re:Master 14 只恢复流速继承 | 1.00×，跟随全局 | 落到判定线，仅此谱面 | 独立 Drag，跟随全局 |

重新启动、临时曲库和跨端恢复各做一遍。写入期间切难度，确认未改动后来打开的谱面。恢复旧备份时缺字段保持原值。无历史值的项目才取初值。

### 圆环转下落的 Slide 回归

播放器的整条预览通过 `urg_converter::preview_lines` 生成临时布局。每条轨迹用源音符 ID 和轨迹序号区分，单独关联判定对象。路径经过的区域与导出时采样 Drag 共用算法，经过的时刻按原谱各段的速度计算。导出和独立 Drag 仍用 `ring_to_lines`，不会把临时布局写进谱面。

- 《Unary》ADX Re:Master 14 的 `1bw5[8:1]b` 约在 1:07.66 判定星星头，1:08.24 开始移动，三路抵达 4、5、6，只在 5 号位约 1:08.54 结算一次，保留路径的 Break 属性。
- `8-5[8:1]*-3[8:1]` 约在 1:14.71 共用一个星星头，两条路径分别在 5、3 号位结算。连续转弯按最后一段的终点结算。无头 Slide 不补头。
- 沿轨和悬浮共用整条转 Flick 的选择，起点取开始滑动时，终点取末段中央。独立 Drag 另存星星头或末个 Drag 转 Flick 的选择。原样保留时两者都不生效。用 1:08.25 定位区分起点已过、终点未到，检查不补响、不多算连击。

### 下落转圆环回归

桌面与网页共用 `apps/client/web/options.json` 的预览选项顺序，首项为默认值。由下落谱生成圆环时，Flick 可选 Break EX Tap、Break Tap、EX Tap 或普通 Tap，Drag 可选自动合并或逐个 EX Tap。两者也可各自选择把动作保留在圆环键位或原判定线，见 [D855](../decisions/801-900.md#d855)。圆环落点可选判定时的屏幕坐标或判定线局部坐标。预览只改变缺少的目标布局。已有目标布局、谱面原件和导出设置保持原样。

- 《Unary》Phira 第 22½ 拍的 Tap 与右移 Drag 默认合为一条 Slide。改为逐个 EX Tap 后，第 22¾、23、23½ 拍各有一次 EX Tap。第 53½ 拍默认 3 键普通 Tap 和 6 键 Break EX Tap 同时出现。
- 桌面测试覆盖原谱恢复、位置、默认映射、切换覆盖后重新合并、非当前玩法设置不触发无关重建。离线浏览器测试检查该谱的演示连击、反复切换和单项继承。两类动作都保留时，《Unary》共 1,024 次判定，其中 49 个 Flick，46 个为多押。第 53½ 拍选择原判定线后，透明的 Answer 线仍有可见 Flick，3 号键 Tap 同样标为多押。[画面与声音检查](../../apps/client/tests/preview.rs)还检查倒退定位和两类动作的起音时刻。[原生与 Wasm 对照](../../apps/client/tests/stage.mjs)覆盖两种混搭、原谱与两种 URC 回读，共 2,232 帧，含 2,052 帧播放中切换。

## MajdataPlay 对照

固定 [urntt/MajdataPlay dev 的 d8ebb343](https://github.com/urntt/MajdataPlay/tree/d8ebb343fad10378f9c795f699445baeb57eaa86)。已核对 [设置目录](https://github.com/urntt/MajdataPlay/tree/d8ebb343fad10378f9c795f699445baeb57eaa86/Assets/Scripts/Misc/Settings) 和 [分支说明](https://github.com/urntt/MajdataPlay/blob/d8ebb343fad10378f9c795f699445baeb57eaa86/README.md)的入口。以下按入口跟踪，需要继续核对逐项默认值、显隐条件和实机操作。

| 入口 | 对照与差异 | 验收 |
| --- | --- | --- |
| 选曲、Common、ChartSetting | 已有多难度、收藏、原件管理和转换。[单谱视频](../decisions/901-1000.md#d913)与[音乐音量](../decisions/901-1000.md#d915)已接入。复查列表样式、分页与试听、图包导入导出 | 1–2，含重复导入、同名歌曲、断网和只读目录 |
| User/Game、Display | 已有独立流速、[单谱亮度与视频](../decisions/901-1000.md#d913)、[曲绘模糊](../decisions/901-1000.md#d927)和 HUD 布局。[四项音符尺寸](../decisions/801-900.md#d889)已接入，含星形起点、长按端帽、叠层边框和扇形条带。[连锁箭头三档](../decisions/801-900.md#d891)已验证圆弧和混合路径。[圆环三处信息](../decisions/801-900.md#d892)可独立选达成率、DX、目标余量和连击。[星星头自转](../decisions/801-900.md#d897)与引导星分开设置。[音符出现速度和 Slide 淡入偏移](../decisions/801-900.md#d898)支持直接输入。已补圆环 33 区模拟接触图、三种样式与不透明度，已接入[触区反馈](../decisions/901-1000.md#d905)，继续核对跨模式信息层与副屏 | 2–4，横竖屏、安全区、紧凑窗口和等比缩放 |
| System/Falling | [分道线和按列高亮](../decisions/801-900.md#d890)已接入八轨演示。[主副线颜色](../decisions/801-900.md#d886)可按谱覆盖。[沿用圆环读数](../decisions/801-900.md#d893)能跟随原谱和显示开关。[难度配色](../decisions/801-900.md#d894)尊重 URC 指定色。[分数着色](../decisions/801-900.md#d895)独立于判定线。继续核对路径样式。手势高度、扫键、Slide 保护分开验收 | 3–4 演示可见反馈，M4–M5 验证输入 |
| System/Mod | 已接入[引导星与轨迹](../decisions/801-900.md#d878)及[全 Break、全 EX、全 Touch](../decisions/801-900.md#d879)。已接入[下落 Break 转 Flick](../decisions/801-900.md#d880)。已按 [D883](../decisions/801-900.md#d883) 处理落线 Touch 同列冲突。继续核对自动、变速、判定样式与分级及遮挡 | 3，逐项及组合，切回原谱无残留。M6 验证成绩影响 |
| User/Judge、Touch | 已接入[触点半径与八点采样](../decisions/901-1000.md#d904)。[各组附加半径](../decisions/901-1000.md#d906)可单独设置。继续核对各类偏移、内外判定距离、文字筛选、排序与早晚 | 2–4 演示与校准，M4–M5 真实时序与多指 |
| Volume、Sound、Decoding、Rendering | [D919](../decisions/901-1000.md#d919) 与 [D920](../decisions/901-1000.md#d920) 已接入七组动作的相对音量、同拍去重和单谱覆盖。[D921](../decisions/901-1000.md#d921) 已实现独立烟花音效。[D922](../decisions/901-1000.md#d922) 已接入 Touch Hold 持续音。[D934](../decisions/901-1000.md#d934) 已接入带采样峰值限制的音乐响度调节。[D935](../decisions/901-1000.md#d935) 已接入桌面单声道和按设备编号分组的音量。继续验收网页声道能力、缓冲、解码器、画质、同步、缩放、全屏与方向 | 2–5，输出切换、丢帧与热插拔，区分平台能力 |
| Skin、Debug、IO、Encoding、Score、Network | 逐类核对皮肤、帧诊断、输入输出设备、录制、成绩与联网。先验证本地可用部分 | 4–5，硬件输入按 M4–M5，实玩成绩按 M6，联网依赖另列 |

### 判定与打击参数复测

[D861](../decisions/801-900.md#d861) 接入分玩法的判定大小、不透明度、时长与打击强度、时长、附加粒子。用《Unary》ADX 的 28.21 秒测试隐藏文字后连击仍为 152。将打击时长单独存为 100%，改动全局后当前难度保持不变，再恢复继承。桌面与网页的导出备份都要保留显式 100%、0% 和关闭状态。内置圆环 340 毫秒、下落 500 毫秒，换到带时长的素材按实际来源重算。打击尺寸沿用皮肤预设，回退时也乘一次倍率。换肤不能重置播放时钟或重排长按的发出时间，见 [D860](../decisions/801-900.md#d860)。

[D863](../decisions/801-900.md#d863) 和 [D864](../decisions/801-900.md#d864) 将打击与屏幕效果、分数与连击分开。用旧存档关闭所有效果，再单开打击，画面滤镜应保持关闭。分别切换圆环和下落式的分数、连击和判定，检查桌面常规、紧凑布局和网页暂停时的读屏文字。

### 判定文字复测

[D918](../decisions/901-1000.md#d918) 用《Unary》ADX Re:Master 14 在 68.25 秒复测明亮背景。两端上方的 Perfect 应有深色描边，字旁仍看得见扇形 Slide，连击为 441。

对照 [JudgeOptions](https://github.com/urntt/MajdataPlay/blob/d8ebb343fad10378f9c795f699445baeb57eaa86/Assets/Scripts/Misc/Settings/User/JudgeOptions.cs) 和 [JudgeDisplayOption](https://github.com/urntt/MajdataPlay/blob/d8ebb343fad10378f9c795f699445baeb57eaa86/Assets/Scripts/Misc/Settings/Enums/JudgeDisplayOption.cs)。以下项目在桌面和网页的预览选项与完整设置中都能分别保存全局值与当前难度覆盖。

| 参考项 | URG 初值与范围 | 回归与后续 |
| --- | --- | --- |
| NoteJudgeType、TouchJudgeType、SlideJudgeType、BreakJudgeType | 各自默认全部。另有低于 Critical Perfect、低于 Perfect、低于 Great、仅失误和关闭 | 《Unary》ADX Re:Master 14 在 28.21 秒将普通改为低于 Critical Perfect，两个 Perfect 消失，连击仍为 152。撤掉本谱覆盖后恢复。混合谱另查星星头、路径、Touch 与 Break 分值 |
| DisplayCriticalPerfect、DisplayBreakScore、DisplayHoldHeadJudgeResult | 分别默认简写、显示分值、仅结束 | 对照带 Break 与 Touch Hold 的同时命中，显示起点时连击不多算。筛选后才简写 |
| FastLateType、BreakFastLateType | 分别默认关闭，与普通筛选具有相同六档 | 已查真实等级和可选方向的组合。自动演示不产生偏差，方向文字留待 M4 接入实际输入 |
| OuterJudgeDistance、InnerJudgeDistance | 100% 为 URG 的默认落点，向下调时离打击点更远。0% 隐藏该组，连击旁不受影响 | 按键与 Touch 同时命中时分别调节。已验桌面键盘与拖动数据、网页 0% 本谱覆盖与恢复、双向备份 |
| 下落判定 | 位置默认隐藏，筛选默认全部。只按 Perfect、Good、Bad、Miss 分级 | 切换玩法不迁移筛选。先打开落点显示，再选低于 Perfect，自动演示的文字消失 |

见[等级与显示测试](../../apps/client/tests/preview.rs)、[桌面作用范围测试](../../apps/client/src/desktop/model/layout.rs)、[网页操作测试](../../apps/client/tests/browser_check.py)和[双向备份测试](../../apps/client/tests/worker.mjs)。

## Phira 对照

固定 [Phira 0.8.3 的 e6b2a0ba](https://github.com/TeamFlos/phira/tree/e6b2a0ba48456b7b3805d1c8c20e0b340cf93e23)。从[用户设置](https://github.com/TeamFlos/phira/blob/e6b2a0ba48456b7b3805d1c8c20e0b340cf93e23/phira/src/page/settings.rs)、[引擎配置](https://github.com/TeamFlos/phira/blob/e6b2a0ba48456b7b3805d1c8c20e0b340cf93e23/prpr/src/config.rs)及[资源包](https://github.com/TeamFlos/phira/blob/e6b2a0ba48456b7b3805d1c8c20e0b340cf93e23/phira/src/page/respack.rs)交叉核对。

| 入口 | 对照与差异 | 验收 |
| --- | --- | --- |
| 曲库、导入、离线 | 复查导入失败、重复包、搜索、筛选、收藏、排序、重装、单谱配置及资源恢复 | 1–2，PEZ 和缺音频、曲绘、视频的变体 |
| 音频和画面 | [判定线编号](../decisions/901-1000.md#d908)已覆盖透明线、重合线和镜像。[网页 Vorbis 恢复](../decisions/901-1000.md#d910)已复测《Unary》的曲尾、定位和短循环。[画布](../decisions/901-1000.md#d924)已读取 PEZ 的比例和固定比例开关。[手动比例](../decisions/901-1000.md#d925)支持原始画布、适应可用区域及五档固定比例。复查音频缓冲、采样率、自动与手动偏移、音乐、背景音、效果音、全屏、抗锯齿、帧率与调试信息 | 2–5，桌面和手机浏览器分开记录 |
| 自动演示和 Mod | [渐隐和渐显](../decisions/801-900.md#d875)按谱面时间作用于音符。已接入[下落镜像](../decisions/801-900.md#d876)与[圆环镜像和旋转](../decisions/801-900.md#d877)。[彩虹效果](../decisions/801-900.md#d884)跟随谱面时间，独立于谱面着色器。[Nightcore](../decisions/801-900.md#d885) 在基础倍速上乘以 1.5，音高随速度变化。[判定线颜色](../decisions/801-900.md#d886)已区分 AP/FC、白色、跟随达成率和跟随判定，实际失误留给游玩验证 | 3–4 可见与可听效果，M6 实玩失败与记录 |
| 谱面与资源包 | [多押高亮](../decisions/801-900.md#d874)可按玩法和难度开关。[AP/FC 配色](../decisions/801-900.md#d886)可分开混搭。[实时准确率和可达上限](../decisions/801-900.md#d887)可独立显示。[下落音符尺寸](../decisions/801-900.md#d888)支持半个百分点。[预览圆环谱时](../decisions/801-900.md#d896)，下落的 Slide 和汇聚的 Touch 同步缩放。[D912](../decisions/901-1000.md#d912) 已测网页附加视频开关、零亮度与暂停恢复。继续核对父子线、贴图、视频、着色器、打击音、粒子与判定线运动 | 3–4，同位置比较默认、整包、单类和变体，定位后不补响 |
| 输入和暂停 | [双击暂停](../decisions/901-1000.md#d909)已覆盖鼠标、触摸、空格和离开页面。[实际触点](../decisions/901-1000.md#d911)已在两端验证多指与鼠标。真机再查触控，核对键盘、交互与练习的可预览部分 | 2–5 播放器控制，M4–M6 实际游玩 |

## 皮肤混搭验收

按 [RFC 0005](../rfcs/0005-player-skins.md) 分层验证。网页端可按[游玩皮肤](../user-guide.md#网页游玩皮肤)安装、选择、移除和重装，见 [D847](../decisions/801-900.md#d847)、[D848](../decisions/801-900.md#d848)。[离线检查](../../apps/client/tests/skin_checks.py)使用两份自制彩色样包，在 0:26.66 验证冲突、继承、刷新、重装和位置保留。另测同一谱面调换伴随文件的选择顺序后恢复单谱预设。[桌面端](../user-guide.md#桌面游玩皮肤)复用选择和继承逻辑，见 [D849](../decisions/801-900.md#d849)。Windows 本地用 wgpu 软件适配器回读原始画面、面板让位后、关闭面板后和移除后的像素。测试另覆盖 320 × 280 翻页、中文输入、跨窗口写入冲突、损坏重装和异步切换玩法。两端已按 [D850](../decisions/801-900.md#d850)、[D851](../decisions/801-900.md#d851) 接入打击音、试听和来源检查。[D853](../decisions/801-900.md#d853) 将预设与安装包分开纳入跨端备份。用 [ZIP 交换样例](../../apps/client/examples/backup_cases.rs) 验证完整包和只更改预设的增量，另测过时预览、跨窗口冲突、保留本地包与当前谱面刷新。

[桌面混音测试](../../apps/client/src/audio/device/tests/levels.rs)与[浏览器离线采样](../../apps/client/tests/browser_check.py)检查谱内录音、保留名称、无指定和损坏录音。交替使用两种优先级，逐段检查振幅和静音区间。另用只有 Tap 可播的自制包检查 Drag 解码失败、Flick 缺件、组件例外、弹窗操作和重启。还要用真实设备听辨。

判定区按 [D852](../decisions/801-900.md#d852) 逐线选图。[六条线测试](../../apps/client/tests/preview.rs)让两条线共用 GIF，一条播放、一条固定首帧，另配普通线、坏图、缺图和文字。检查原始尺寸、时间边界、回跳及玩家优先。[网页检查](../../apps/client/tests/skin_checks.py)核对来源切换、移除和 WebGL 2、Canvas 2D 的实际像素。[桌面检查](../../apps/client/src/desktop/gpu.rs)对照同坐标两张图、遮挡顺序及切谱后像素。

- 《Unary》PEZ 实测整类音符 1,024 个，Flick 49 个，多押 Flick 46 个。仅给多押 Flick 指定另一套皮肤，换 Flick 时应提示 1 项、46 个音符。取消、保留和一起替换分别检查选择与继承。
- 如果 Flick 和多押 Flick 已分别指定两套皮肤，再把音符大类换成多押 Flick 的皮肤，只需替换 3 个单押 Flick。即使一起替换也保留多押的显式选择。
- 单独提供 `flick_mh.png` 的包只提供一种图。另测单音符自定义声音、优先级例外、未安装、缺件、解码失败和不兼容。切换来源时保留原选择。菜单主题不参与游玩皮肤的替换。

[D868](../decisions/801-900.md#d868) 的混搭测试用同一张小谱覆盖单押和多押 Touch Hold、普通滑条和扇形。缺右角时，替代清单应分别显示普通和多押的 Touch 图各一次；第 11 段缺图时应显示实际的普通滑条箭头。恢复内置后清单消失。Chromium、Firefox、WebKit 共用这条回归。

### 已验证的资源读取

[共享读取器](../../crates/resources/src/pack.rs)只在用户选中的归档或目录内查找，见 [D846](../decisions/801-900.md#d846)。[D854](../decisions/801-900.md#d854) 为桌面和支持目录选择的网页接入[文件夹导入](../../crates/resources/src/pack/folder.rs)。用自制数据逐一验证了以下映射。下表只列读取范围。共享绘制层已对接部分圆环、判定线、音符、箭头、判定文字与打击动画。按实际渲染结果逐项验收，识别出文件不表示该素材或参数已显示或播放。

| 来源 | 已读内容 | 后续核对 |
| --- | --- | --- |
| URG `.urs` | `pack.json` 中的署名、授权、部件，含横向帧数、倍率、锚点、颜色与透明度 | 多押、Break 等通用部件与实际音符的关系，HUD 布局 |
| [Phira 0.8.3](https://github.com/TeamFlos/phira/tree/e6b2a0ba48456b7b3805d1c8c20e0b340cf93e23/prpr) | `info.yml`、四类普通与多押图、三种击打音、打击动画及 Hold 分片参数 | 同图裁切、颗粒、色调、重复纹理、实际设备的试听输出 |
| [MajdataPlay dev](https://github.com/urntt/MajdataPlay/blob/d8ebb343fad10378f9c795f699445baeb57eaa86/Assets/Scripts/Scenes/Game/Misc/Notes/Skins/CustomSkin.cs) | 核对 nightly 默认目录和 dev 读取路径。区分 Tap、Hold、Touch、星形头、轨迹箭头、外圈和七类基础判定或时机文字。[EX 叠层](../decisions/801-900.md#d856)可与各类底图分开选包。[双星、地雷与 Hold 状态](../decisions/801-900.md#d857)按实际部件分开处理。[Touch 中心和 Touch Hold 四角、外圈](../decisions/801-900.md#d865)接入两种视图。[扇形的 11 段](../decisions/801-900.md#d867)按起点旋转。[重叠 Touch 边框和到点图](../decisions/801-900.md#d870)按流速和演示状态检查。[分数、组合文字与高光](../decisions/801-900.md#d871)已接入落点和[连击旁](../decisions/801-900.md#d872)显示 | 实际输入的中途松开和地雷触发 |
| [AstroDX 2.1 起的皮肤](https://wiki.astrodx.com/en/skin-creation) | [清单](https://wiki.astrodx.com/en/skin-creation/manifest) 中的设计者、默认及指定图片、圆环、上述五种音符和箭头的适用变体，保留 PPU 和切边，纵向锚点翻转。另读地雷、Hold 按住图及 Touch Hold 四角与底圈 | 参照授权样包验证实际尺寸、扇形、滑动 Hold 和导引颜色 |

## 记录方法

每个设置分别记录来源、默认值、可选值、依赖、保存范围、URG 的实际差异、样谱与时间点、两端结果、证据和后续阶段。上面的入口索引用来查漏，不能代替逐项验收。对照功能和可观察效果，界面、皮肤与特效使用 URG 自己的设计。故障复现、已知限制、尚未实测及产品选择分别记录。
