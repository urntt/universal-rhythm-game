# 离线播放器核对包

用[手写样谱](../samples/README.md)构建一套可带到其他设备的测试文件。[播放器实测清单](../../docs/compatibility/player-checks.md)说明如何生成和使用。生成只需本机的 `urg` 与 Python 3.9 以上版本的标准库，不需要 FFmpeg、音频设备或网络。日常测试命令见[开发指南](../../docs/development/README.md#播放器核对包)。

## 参考数据

- `reference.py` 分别手记 Simai 与 RPE 谱面的偏移、速度变化、起点、长按和关键位置。修改样谱时从谱面文本重新核算这些数值，不要从待测导入器复制结果。
- `audio/` 中两段音轨均为 16 秒、48 kHz 双声道 Ogg Vorbis。左声道 920 Hz 拍点在变速处升至 1840 Hz，右声道用 554 Hz 标出音符起点。对应的 SHA-256 固定在 `audio/SHA256SUMS`。
- `grid.py` 生成 1350 × 900 的 PNG，以中央为原点，每 45 个单位一格。蓝色纵轴与橙色横轴用于观察缩放及画面裁切。
- `verify.py` 用分数积分计算实际起点。PBC 的毫秒取整允许半毫秒误差，其他几种样例允许一微秒。脚本还核对指定键位、长按、假音符、自动判定和媒体字节。阈值仅用于当前样例。
- `build.py` 调用本地 CLI，在新目录中生成谱面、诊断、定格图和离线核对页。每个项目的记录按项目 ID 与文件指纹关联。计算指纹时按相对文件名排序，依次取文件名的 UTF-8 字节、零字节和文件内容的 SHA-256 原始摘要，再对拼合结果取 SHA-256。ZIP 内的时间戳不影响关联。

## 写出前后的时间

`before/` 存放以相同策略生成的 11 份 URC 文档，只包含谱面数据。比较用的目标玩法和导出一致。`checks.json` 中各项的 `readback` 记录写出前文件、生成与核对命令、`urg diff --timing` 的判定时序结果和是否另测含原谱的副本。命令以核对包根目录为工作目录。

- `timing.count` 是手记的不同起点数，`timing.judged` 是读回的判定音符数，`judgments` 是自动判定的实际记录。同押和分段滑动会让三者不同，圆环样谱分别为 31、32、38。
- 建包时会对 9 个 PEZ、ADX 另写带原稿的临时副本。普通读取须恢复原谱并匹配原内容哈希，包内只允许增加一份 `urg-source.json`，使用 `--as-written` 时的核对结果必须和最终提供的普通包相同。临时副本不收进核对目录。
- 手记起点与长按检查独立保留。新增的位次比较覆盖转换生成的全部额外 Drag。相同时间并不能说明每个键位和演出效果都正确。播放器实测应填在单独的记录中。

## 重新生成音轨

只有这一步需要 Python 包 SoundFile，已验证版本为 0.13.1。下列第一行会解码已提交的音轨，检查声道数、时长、峰值和每个起音位置。第二行生成新副本，通过检查后才写出目录。Ogg 流序号可能变化，确认后将两个音轨与校验清单一起更新。

```powershell
python -B tests/player-checks/synthesize.py --check
python -B tests/player-checks/synthesize.py -o target/new-audio
```

## 来源和许可

以上校准信号、测量网格与样谱均由 URG 贡献者创作，作为通用测试数据按 [CC0 1.0](../../LICENSES/CC0-1.0.txt) 提供。工具与核对页代码按 [MIT](../../LICENSES/MIT.txt) 或 [Apache-2.0](../../LICENSES/Apache-2.0.txt) 提供，说明文字按 [CC BY 4.0](../../LICENSES/CC-BY-4.0.txt) 提供。生成目录包含 [NOTICE.txt](NOTICE.txt) 和完整许可文本。
