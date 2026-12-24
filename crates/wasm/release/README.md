# urg-wasm

[中文](#中文) · [English](#english)

## 中文

Universal Rhythm Game 的 WebAssembly 谱面处理库。本地预览包名为 `urg-wasm`，版本跟随对应 Rust 库，采用 ES 模块并包含 TypeScript 声明，面向 Node.js 22 与支持 ES 模块的浏览器。尚未发布到 npm。将压缩包放到现有项目目录，在该目录运行以下命令。若文件名不同，替换为实际相对路径。

```bash
npm install --offline --ignore-scripts --no-audit --no-fund ./urg-wasm.tgz
```

在 Node.js 22 的 `.mjs` 文件中从磁盘载入模块。谱面字节只在内存中处理。

```javascript
import init, { Chart, version } from "urg-wasm/node";

await init();
const chart = Chart.read(new TextEncoder().encode("&inote_4=(120){4}1,2,3,E"));
try {
    console.log(version(), chart.format, JSON.parse(chart.info()).charts[0].id);
} finally {
    chart.free();
}
```

在网页或模块 Worker 里，从 `urg-wasm` 导入相同的接口并调用 `await init()`。把 `urg_wasm.js` 和 `urg_wasm_bg.wasm` 部署到同一目录，或显式指定 `await init({ module_or_path: url })`。不使用打包器或导入映射时直接从相对路径 `./urg_wasm.js` 导入。Web 服务器应以 `application/wasm` 提供模块。

初始化和 API 调用使用同一个入口。浏览器会先加载模块文件。处理谱面不需要上传文件。跨玩法转换前请检查诊断和媒体授权。用完后释放持有的 Wasm 对象。生成的声明使用 `Symbol.dispose`，TypeScript 的 `lib` 可选 `ES2022`、`ESNext.Disposable` 和 `DOM`，Worker 可将最后一项换成 `WebWorker`。

[接口参考与转换示例](https://github.com/urntt/universal-rhythm-game/blob/main/docs/architecture/wasm.md)以仓库对应版本为准。代码按 MIT 或 Apache-2.0 授权，说明文档按 CC BY 4.0 授权。第三方声明见包内 `THIRD-PARTY-NOTICES.txt`。

## English

Universal Rhythm Game's WebAssembly chart library. The local preview package is named `urg-wasm`, follows the matching Rust crate version, and contains ES modules and TypeScript declarations for Node.js 22 and browsers with ES modules. It is unpublished on npm. Place the tarball in your project directory and run the command below. Adjust the relative path if you renamed the file.

```bash
npm install --offline --ignore-scripts --no-audit --no-fund ./urg-wasm.tgz
```

Load the bundled module from disk in a Node.js 22 `.mjs` file. Chart bytes stay in memory.

```javascript
import init, { Chart, version } from "urg-wasm/node";

await init();
const chart = Chart.read(new TextEncoder().encode("&inote_4=(120){4}1,2,3,E"));
try {
    console.log(version(), chart.format, JSON.parse(chart.info()).charts[0].id);
} finally {
    chart.free();
}
```

In a browser or module worker, import the same API from `urg-wasm` and call `await init()`. Serve `urg_wasm.js` and `urg_wasm_bg.wasm` together or pass the module URL to `await init({ module_or_path: url })`. Without a bundler or import map, import directly from `./urg_wasm.js`. Use the `application/wasm` MIME type for the module.

Use the same entry for initialization and API calls. The browser loads the module first. Processing charts requires no upload. Review diagnostics and media rights before converting. Release Wasm objects when done. The generated types use `Symbol.dispose`. For TypeScript, include `ES2022`, `ESNext.Disposable` and `DOM` in `lib`, replacing `DOM` with `WebWorker` for a worker.

See the [API reference and conversion examples](https://github.com/urntt/universal-rhythm-game/blob/main/docs/architecture/wasm.md) at the corresponding revision. Code is available under MIT or Apache-2.0 and documentation under CC BY 4.0. See `THIRD-PARTY-NOTICES.txt` for dependency notices.
