# 网页转换示例

一个不依赖框架的静态网页，在 Web Worker 中调用 `urg-wasm` 转换谱面，预览和转换共用已读的谱面。文件只在浏览器内处理，不会上传。说明见 [WebAssembly 谱面处理库](../../../../docs/architecture/wasm.md#web-worker-示例)。

一次拖入一份谱面及其配套媒体。无法确定唯一谱面时，页面保留当前结果并提供“重新选择谱面”。取消选择不会重新转换。读取、预览和写出失败分别重试对应的操作，见 [D791](../../../../docs/decisions/701-800.md#d791)。如果原 Worker 已停止，重试会先恢复谱面和媒体，再回到选中的曲目、难度和预览位置。仅预览中断时，重试前仍可下载已有结果，见 [D917](../../../../docs/decisions/901-1000.md#d917)。

| 文件 | 作用 |
| --- | --- |
| `index.html`、`style.css`、`app.mjs` | 中英文页面、难度和 ADX 曲目切换、取消任务与下载 |
| `client.mjs`、`model.mjs` | Worker 消息配对、定位请求合并、格式与选项约束、可移植文件名 |
| `player.mjs` | 静音时和短音轨结束后使用单调时钟，回到音轨内继续跟随音乐。加载期间暂停会取消自动续播（D428） |
| `report.mjs`、`messages.mjs` | 分类和分页查看诊断，按完整代码匹配[共享中文说明](../../../../assets/i18n/diagnostics.zh-CN.json)并保留原文 |
| `samples.py` | 生成试用样谱 `pkg/samples.json` 和界面说明 `pkg/explanations.mjs` |
| `worker.mjs` | Worker 入口，加载 WebAssembly 后逐个处理页面发来的请求 |
| `convert.mjs` | 单次转换与会话操作，用完后释放 Wasm 对象 |

请求的 `chart` 同时指定玩法转换和写出的谱面 ID。省略时，Simai、ADX 和两种 URC 输出处理全部难度，其他格式只处理第一张能写出的谱面。严格模式和转换统计使用同一范围，`readback.chart` 仅选择核对对象。`to: "pez"` 可用 `pezFormat` 指定包内的 `rpe`、`pec`、`pgr` 或 `pbc`。`keepSource` 只适用于 `pez` 与 `adx`，即使没有给出 `target` 也可以保留原谱。指定 `target` 时，返回的 `report` 与 `reportHtml` 包含读取和写出诊断的脱敏副本，`report.by_code` 按代码和还原等级统计变化。严格模式会在实际编码丢失时序或玩法信息时停止，例如把偏移取整到毫秒的独立 RPE。查看完整本地诊断可用 `readDiagnostics` 和 `writeDiagnostics`，分享前请复核。

### 重用谱面

不指定 `op` 时每条消息独立处理。连续预览时可以创建一个 Worker，依次发送下表中的消息。可选的 `id` 会原样返回，便于页面忽略过期的结果。各步都返回 `ok`，失败时附带 `error`。严格转换或编码因丢失信息而停止时另附 `strictCode`。客户端把它保存在拒绝请求的 `Error` 上，切换语言时可直接使用。

| `op` | 请求与效果 |
| --- | --- |
| `open` | 指定 `bytes` 和可选的 `format`、`level`、`files`、`asWritten`，得到 `info`、`readDiagnostics`、`validation` 和实际载入的文件路径 `files`。先清空旧会话，失败后也不能操作上一份谱面 |
| `inspect` | 可按 `chart` 选择难度。返回音符数 `count`、从零到末音结束的秒数 `duration`（至少一秒）和按起点计数的判定音符分布 `density`。默认合并统计，可用 `field: "ring"` 或 `field: "lines"` 只统计一种玩法。另有引用的媒体路径 `media` |
| `music` | 按 `chart` 取出已载入的音频，返回 `path` 和可转移的 `bytes`。该难度没有音乐或缺少对应文件时返回错误，不影响转换 |
| `convert` | 复用已打开的谱面，按单次请求的其余参数写出。每次先丢弃旧结果，失败后可换选项继续 |
| `frame` | 指定秒数 `at`，可选 `chart` 和原玩法 `from`。返回 `left` 与转换后可用的 `right`，各有 `field` 和 `svg` 或 `error`。默认 `view: "conversion"` 对比原谱与编码前的目标玩法。成功核对后，`view: "export"` 对比原谱和成品，`view: "encoding"` 对比编码前后的同一种玩法 |
| `discard`、`close` | 前者仅丢弃转换结果，后者同时释放原谱 |

两种模式都接受 `files` 为相对路径到字节的映射，或浏览器文件选择器提供的 `{ name, bytes }` 数组。后者按文件名匹配唯一的资源路径，遇到同名文件或多种可能时提示错误。调用者知道完整相对路径时可以改用映射。

单次转换和 `open` 可传入所选文件的 `name`。没有手选 `format`，且 ZIP 中没有 URC、PEZ 或 ADX 标识时，`.pez` 扩展名可让读取器找到省略信息文件的 Phira 谱包。未传文件名时仍只检查文件内容。

多曲目 ADX 中某一曲目损坏时，读取失败响应可含 `failedLevel: { root, levels }`。保留原错误，并用新的 `level` 再次发送输入文件。顶层传空字符串，其他目录传如 `Song/` 的路径。只在选中曲目读取成功后才能继续转换。见 [D792](../../../../docs/decisions/701-800.md#d792)。

若包内引用的资源解压或校验失败，`open` 的读取诊断含 `wasm.unreadable_resource`，仍可预览其余内容。单次请求和会话的 `convert` 都停止写出 `urc-archive`、`pez` 和 `adx`，仍可导出不带媒体的单独谱面。请重新选取完好的包，或在重新打开包时通过 `files` 提供对应文件。补充该路径后只清除该项的读取错误。包内没有的资源仍按缺失处理。

PEZ 读取时跳过的缺失媒体会列入 `missingResources()`。文件选择器会同时检查这些路径和已读入的路径。一个文件名对应多条不同路径时，请用相对路径映射明确指定。

### 循环预览

用“设 A 点”和“设 B 点”标记当前位置，按 `L` 切换是否重复。设置 B 时若 A 已存在，自动回到 A，保持播放或暂停状态。定位到 `[A, B)` 外时停用循环并保留标记，换难度或端点越出可用范围会清除标记（D430）。浏览器按帧检查音轨进度并定位，不保证采样级无缝拼接。

### 核对成品

页面默认对照原谱和成品，另可单看玩法变化或写出变化。点击起点或终点偏差会切换到“写出前 → 成品”，以较早的时刻向前留出 80 毫秒。判定数不同时不比较位次。音乐仍取自原谱。重新打开含原谱的包时，可以切换是否恢复原谱。详见[用户手册](../../../../docs/user-guide.md#在浏览器中转换谱面)。

读取带原稿的 PEZ 或 ADX 时，可用 `asWritten: true` 跳过原稿恢复。单次转换或会话的 `convert` 可另外指定 `readback: { chart, from }`，在传出目标字节前读回实际文件。这里的 `chart` 为要预览的原难度 ID，顶层 `chart` 仍表示导出选择。导出一份多难度文件时可只指定前者。顶层 `chart` 已选中单个难度时可简写为 `readback: true`。原生 URC 保留两种玩法且未指定 `target` 时，`from` 选择初始比较的玩法。此时 `readback.timings` 分别提供 `ring` 和 `lines` 的时序，`frame` 也可用 `from` 同步切换成品与写出前的画面，无需再次编码。指定目标玩法时，原谱视图不改变核对目标。

请求恢复后，若包内列出 `urg-source.json` 但解压、校验或解析失败，`readDiagnostics` 报告 `urc.source.invalid`，仍可预览和转换成品。未附原谱时没有该警告。

`readback.ok` 为真时，`chart`、`writtenChart` 和 `field` 标识这次核对的原 ID、读回 ID 和玩法。`timing` 来自 `compareTiming`，`diagnostics` 和 `validation` 为读回诊断和结构校验。此步骤跳过媒体内容和原稿恢复，只保留当前核对的成品与场景，不会把本地诊断附加到分享报告。核对失败时 `readback.ok` 为假并附带 `error`，写出的 `bytes` 仍可用。

### 本地运行

可以按[单文件离线版](../../../../docs/development/README.md#单文件离线版)生成 `URG-Converter.html`。此文件内含全部脚本、样谱、Wasm 与许可说明，使用时无需开发工具。直接打开时由经典 Worker 动态导入内嵌模块，压缩字节在内存中解压。启动后应能下载试用样谱的转换结果。若浏览器限制本地文件的 Worker，请通过下面的开发服务器运行。

构建、生成试用样谱、测试与启动本地服务器的命令见[开发指南](../../../../docs/development/README.md#网页转换示例)。直接打开源码目录的 `index.html` 无法加载模块 Worker。生成的 `pkg/` 不提交到仓库。实际操作见[中文手册](../../../../docs/user-guide.md#在浏览器中转换谱面)和 [English guide](../../../../docs/user-guide.md#convert-charts-in-the-browser)。

页面代码按 MIT 或 Apache-2.0 授权。试用输入由 URG 贡献者制作，来自[测试样例](../../../../tests/samples/README.md)与[播放器核对包](../../../../tests/player-checks/README.md)，按 CC0-1.0 授权。生成器核对音频和[网格](../../../../tests/player-checks/README.md#核对网格)的字节摘要，改用各格式的资源文件名并内嵌数据。
