# 测试样例

这里的谱面全部由 URG 贡献者手写，用于测试格式读写、转换和播放，按 [CC0-1.0](../../LICENSES/CC0-1.0.txt) 发布。
不要把来源不明或许可不允许再分发的谱面放进这里。
批量命令按[CLI 测试清单](../../apps/cli/tests/cli.rs)中的 `BATCH_SAMPLES` 逐个核对输入、镜像输出、重名处理和报告路径。增删可被自动发现的谱面时一并更新该清单。`broken/` 含 `maidata.txt`，按一个目录谱面计入。

需要带音乐和曲绘的完整谱面时，见[官方谱面《Unary》](../../assets/songs/unary/README.md#中文)。两套谱面数据采用 CC0 1.0，音乐和曲绘采用 CC BY-SA 4.0。采样许可见[署名与授权](../../assets/songs/unary/README.md#署名与授权)。

| 路径 | 内容 |
| --- | --- |
| `simai/features/` | 一张 Simai 谱面，覆盖 Tap、Hold、Touch、Touch Hold、Slide、Each、伪双押、变速、HS 和秒数时值 |
| `simai/tempo/` | 直线和扇形 Slide 途中在 120 与 480 BPM 间变速，另有一条需要抽稀的长扇形、同时和重复出现的 Touch、带烟花的 Touch Hold、绝赞和星星 |
| `majsimai/features/` | 一张 MajSimai 扩展样谱，包含负时间前奏、3/4 转 4/4、六个 Slide 和七条轨迹，覆盖 Slide Code、同头多轨、每段时长不同的连接 Slide、`c`、HS 和 SV |
| `ma2/features/` | 一张 MA2 谱面（1.04 版记录名），按 `crates/formats/ma2` 写出的格式手写，覆盖 BPM 变化、Tap、绝赞、保护、绝赞保护星星、Hold、中心 Touch 与烟花、Touch Hold、带连接星星的两段滑动和 Tap 头的绝赞滑动 |
| `rpe/features/` | 一张 RPE 谱面，覆盖父子判定线、缓动事件、四种 Note、假 Note、下方 Note、BPM 变化和未知字段 |
| `pec/features/` | 一张 PEC 谱面，覆盖两条判定线（第二条为零流速）、瞬时与缓动事件、淡入淡出、变速、四种 Note、假 Note、下方 Note、同一行和单独一行的 `#` 与 `&`、BPM 变化 |
| `pgr/features/` | 一张 Phigros 官方 JSON 谱面（`formatVersion` 3），覆盖两条 BPM 不同的判定线、移动、旋转、淡入、变速、四种 Note、上方与下方 Note |
| `pbc/features/` | 一张 Phira 二进制谱面，由 `crates/formats/pbc` 的测试按 Phira 的写法生成（设置 `URG_WRITE_SAMPLES` 后运行测试即可重新生成），覆盖两层事件、截取区间与贝塞尔缓动、减速的流速、颜色、Tap、假 Hold、下方 Note、提前出现、音符控制曲线、图片线与父线、附着的界面元素、文字线和谱面设置 |
| `broken/` | 故意写坏的文件，用来确认读取时报告问题而不崩溃 |

样例没有附带音频和图片，读取时会提示缺少资源。需要资源的测试在临时目录里自己生成。要在播放器中试听 Simai 与 RPE 两张样谱，可用[离线核对工具](../player-checks/README.md)为副本添加校准音轨和定位网格。
