# 离线播放器核对包

用[手写样谱](../samples/README.md)构建一套可带到其他设备的测试文件。[播放器实测清单](../../docs/compatibility/player-checks.md)说明如何生成和使用。生成只需本机的 `urg` 与 Python 3.9 以上版本的标准库，不需要 FFmpeg、音频设备或网络。日常测试命令见[开发指南](../../docs/development/README.md#播放器核对包)。

## 参考数据

- `reference.py` 分别手记 Simai 与 RPE 谱面的偏移、速度变化、起点、长按和关键位置。修改样谱时从谱面文本重新核算这些数值，不要从待测导入器复制结果。
- `audio/` 中两段音轨均为 16 秒、48 kHz 双声道 Ogg Vorbis。左声道 920 Hz 拍点在变速处升至 1840 Hz，右声道用 554 Hz 标出音符起点。对应的 SHA-256 固定在 `audio/SHA256SUMS`。
- `grid.png` 是 `grid.py` 生成的 1350 × 900 校准图，以中央为原点，每 45 个单位一格。蓝色纵轴与橙色横轴用于观察缩放及画面裁切。
- `verify.py` 用分数积分计算实际起点，第 0 拍之前按初始 BPM 反推。`synthesize.py --check` 核对解码后的实际采样数、有限性、峰值和两声道起点。PBC 的毫秒取整允许半毫秒误差，其他几种样例允许一微秒。脚本还核对指定键位、长按、假音符、自动判定和媒体字节。阈值仅用于当前样例。另直接检查包中 RPE 的偏移和音符透明度是否为整数、是否误写了空的动画数组，以及 PEC 两条线在第 0 拍的 `cp`、`cd`、`ca` 和 `cv` 参数是否齐全，四个 PEZ 资源字段是否唯一，避免宽松导入掩盖播放器拒绝的写法。
- `build.py` 调用本地 CLI，在新目录中生成谱面、诊断、定格图和离线核对页。每个项目的记录按项目 ID 与文件指纹关联。计算指纹时按相对文件名排序，依次取文件名的 UTF-8 字节、零字节和文件内容的 SHA-256 原始摘要，再对拼合结果取 SHA-256。ZIP 内的时间戳不影响关联。

## 外部解析器

`probe.py` 和 `probes/` 提供外部解析器对照。`motion.py` 配合 [`line_samples`](../examples/line_samples.rs) 比较 URG 与 Phira 的判定线位置、旋转、透明度和滚动距离。参见[参考版本、实测结果和复测步骤](../../docs/compatibility/player-probes.md)。`pixels.py` 和 `probes/render_pez.rs` 可另用纯色测试皮肤在虚拟显示器上核对音符画面。`burst.py` 另行生成[跨 BPM 的烟花小谱](../../docs/compatibility/player-probes.md#单独核对烟花)，按手算的角度和透明度复查帧缓冲。还可用 `--phira-only` 单独构建 Phira 核对程序，供[《Unary》网页下载检查](../../docs/compatibility/player-probes.md#独立回读网页成品)使用。这套工具只处理本地生成的样例，不纳入离线核对包。`test_build.py` 对比对逻辑的测试不需要外部播放器或 .NET。

`unary.py` 用内置 ADX 生成五份 PEZ，逐份检查 200 帧，核对开头 C 和 B7 两个 Touch 的进场、命中和多余 Drag，以及全曲抽帧和曲末长按。PBC 另核对单精度起点两侧的色块，见[整曲复测命令](../../docs/compatibility/player-probes.md#整曲和曲末长按)。

## 写出前后的时间

`before/` 存放以相同策略生成的 11 份 URC 文档，只包含谱面数据。比较用的目标玩法和导出一致。`checks.json` 中各项的 `readback` 记录写出前文件、生成与核对命令、`urg diff --timing` 的判定时序结果和是否另测含原谱的副本。命令以核对包根目录为工作目录。

- `timing.count` 是手记的不同起点数，`timing.judged` 是读回的判定音符数，`judgments` 是自动判定的实际记录。同押和分段滑动会让三者不同，圆环样谱分别为 31、32、38。
- 建包时会对 9 个 PEZ、ADX 另写带原稿的临时副本。普通读取须恢复原谱并匹配原内容哈希，包内只允许增加一份 `urg-source.json`，使用 `--as-written` 时的核对结果必须和最终提供的普通包相同。临时副本不收进核对目录。
- 手记起点与长按检查独立保留。新增的位次比较覆盖转换生成的全部额外 Drag。相同时间并不能说明每个键位和演出效果都正确。播放器实测应填在单独的记录中。

## 核对网格

生成测试包和网页样例时共用已提交的 CC0 文件 `grid.png`，先核对字节摘要，再解压并逐行比对生成算法。不同版本的 zlib 对同一像素阵列会生成不同的压缩流，直接使用本机生成的图像会改变包内文件指纹，使另一台设备无法匹配已有记录。校验清单按忽略大小写的路径分段排序，大小写相同时再比较原名。

需要重新生成一份对照图时，在仓库根目录执行以下命令，确保 `target/` 已存在且目标文件尚不存在。它会打印新文件的 SHA-256。即使摘要不同，像素也可能完全相同。若有意调整图案，请检查基准图和摘要，记录已有播放器实测是否仍适用。

```powershell
python -B tests/player-checks/grid.py target/grid.png
```

## 重新生成音轨

只有这一步需要 Python 包 SoundFile，已验证版本为 0.13.1。下列第一行会解码已提交的音轨，检查声道数、时长、峰值和每个起音位置。第二行生成新副本，通过检查后才写出目录。Ogg 流序号可能变化，确认后将两个音轨与校验清单一起更新。

```powershell
python -B tests/player-checks/synthesize.py --check
python -B tests/player-checks/synthesize.py -o target/new-audio
```

## 来源和许可

以上校准信号、测量网格与样谱均由 URG 贡献者创作，作为通用测试数据按 [CC0 1.0](../../LICENSES/CC0-1.0.txt) 提供。工具与核对页代码按 [MIT](../../LICENSES/MIT.txt) 或 [Apache-2.0](../../LICENSES/Apache-2.0.txt) 提供，说明文字按 [CC BY 4.0](../../LICENSES/CC-BY-4.0.txt) 提供。生成目录包含 [NOTICE.txt](NOTICE.txt) 和完整许可文本。
