# URG Rust 库预览版 / URG Rust library preview

解压后进入 `consumer/`，使用 Rust 1.88 或更新版本运行 `cargo run --locked`。示例会读取一份 Simai 谱面，移动音符，撤销、重做并转换成 RPE。首次构建需要下载第三方依赖。已缓存依赖时可以加 `--offline`。

`packages/` 是各个库从 Cargo 包解出的源码。要在自己的项目中使用，请从 `consumer/Cargo.toml` 复制需要的依赖，并将完整的 `[patch.crates-io]` 表放在工作区根清单中，按实际目录调整路径。保留该表可让间接依赖也使用本地的 URG 库。仓库的集成测试和样谱不在这个包中。

After unpacking, enter `consumer/` and run `cargo run --locked` with Rust 1.88 or later. The example imports Simai, moves a note, undoes and redoes the edit, then converts to RPE. The first build downloads third-party dependencies. Add `--offline` when they are cached.

`packages/` contains the sources unpacked from Cargo packages. Copy the dependencies you need from `consumer/Cargo.toml` and put the entire `[patch.crates-io]` table in your workspace root manifest. Adjust the paths so indirect URG dependencies also resolve locally. Repository integration tests and chart fixtures are separate.

[Universal Rhythm Game](https://github.com/urntt/universal-rhythm-game) · urntt

代码 / Code — MIT OR Apache-2.0. 文档 / Documentation — CC BY 4.0. 示例数据 / Sample data — CC0 1.0.
