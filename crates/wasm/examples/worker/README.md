# 网页转换示例

一个不依赖框架的静态网页，在 Web Worker 中调用 `urg-wasm` 转换谱面，转换期间页面不会卡住。文件只在浏览器内处理，不会上传。说明见 [WebAssembly 谱面处理库](../../../../docs/architecture/wasm.md#web-worker-示例)。

| 文件 | 作用 |
| --- | --- |
| `index.html` | 选择谱面和资源文件、目标玩法与格式，下载结果并查看转换报告 |
| `worker.mjs` | Worker 入口，加载 WebAssembly 后逐个处理页面发来的请求 |
| `convert.mjs` | 处理一个请求的全部步骤；CI 的 Node.js 冒烟测试直接调用它 |

请求的 `chart` 可选择导出的谱面 ID，`to: "pez"` 可用 `pezFormat` 指定包内的 `rpe`、`pec`、`pgr` 或 `pbc`。`keepSource` 只适用于 `pez` 与 `adx`，即使没有给出 `target` 也可以保留原谱。指定 `target` 时，返回的 `report` 与 `reportHtml` 包含读取和写出诊断的脱敏副本。查看完整本地诊断可用 `readDiagnostics` 和 `writeDiagnostics`，分享前请复核。

### 重用谱面

不指定 `op` 时每条消息独立处理。连续预览时可以创建一个 Worker，依次发送下表中的消息。可选的 `id` 会原样返回，便于页面忽略过期的结果。各步都返回 `ok`，失败时附带 `error`。

| `op` | 请求与效果 |
| --- | --- |
| `open` | 指定 `bytes` 和可选的 `format`、`level`、`files`，得到 `info`、`readDiagnostics`、`validation` 和实际载入的文件路径 `files`。先清空旧会话，失败后也不能操作上一份谱面 |
| `inspect` | 可按 `chart` 选择难度。返回音符数 `count`、从零到末音结束的秒数 `duration`（至少一秒）和按起点计数的判定音符分布 `density`。同时有两种玩法时合并统计。另有引用的媒体路径 `media` |
| `music` | 按 `chart` 取出已载入的音频，返回 `path` 和可转移的 `bytes`。该难度没有音乐或缺少对应文件时返回错误，不影响转换 |
| `convert` | 复用已打开的谱面，按单次请求的其余参数写出。每次先丢弃旧结果，失败后可换选项继续 |
| `frame` | 指定秒数 `at`，可选 `chart` 和原玩法 `from`。返回 `left` 与转换后可用的 `right`，各有 `field` 和 `svg` 或 `error`。右侧显示编码前的 URC 玩法，与导出文件重新读回的画面可能不同 |
| `discard`、`close` | 前者仅丢弃转换结果，后者同时释放原谱 |

两种模式都接受 `files` 为相对路径到字节的映射，或浏览器文件选择器提供的 `{ name, bytes }` 数组。后者按文件名匹配唯一的资源路径，遇到同名文件或多种可能时提示错误。调用者知道完整相对路径时可以改用映射。

### 本地运行

在仓库根目录构建并启动静态文件服务器。

```bash
cargo build -p urg-wasm --target wasm32-unknown-unknown --profile wasm-release
wasm-bindgen --target web --out-dir crates/wasm/examples/worker/pkg \
    target/wasm32-unknown-unknown/wasm-release/urg_wasm.wasm
python3 -m http.server --directory crates/wasm/examples/worker 8000
```

然后在浏览器中打开 `http://localhost:8000/`。模块 Worker 需要通过 HTTP 加载，直接打开本地文件不能运行。`pkg/` 由构建生成，不提交到仓库。
