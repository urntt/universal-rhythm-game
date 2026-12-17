# 网页转换示例

一个不依赖框架的静态网页，在 Web Worker 中调用 `urg-wasm` 转换谱面，转换期间页面不会卡住。文件只在浏览器内处理，不会上传。说明见 [WebAssembly 谱面处理库](../../../../docs/architecture/wasm.md#web-worker-示例)。

| 文件 | 作用 |
| --- | --- |
| `index.html` | 选择谱面和资源文件、目标玩法与格式，下载结果并查看转换报告 |
| `worker.mjs` | Worker 入口，加载 WebAssembly 后逐个处理页面发来的请求 |
| `convert.mjs` | 处理一个请求的全部步骤；CI 的 Node.js 冒烟测试直接调用它 |

在仓库根目录构建并启动任意静态文件服务器：

```bash
cargo build -p urg-wasm --target wasm32-unknown-unknown --profile wasm-release
wasm-bindgen --target web --out-dir crates/wasm/examples/worker/pkg \
    target/wasm32-unknown-unknown/wasm-release/urg_wasm.wasm
python3 -m http.server --directory crates/wasm/examples/worker 8000
```

然后在浏览器中打开 `http://localhost:8000/`。模块 Worker 需要通过 HTTP 加载，直接打开本地文件不能运行。`pkg/` 由构建生成，不提交到仓库。
