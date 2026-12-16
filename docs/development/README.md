# 开发指南

本页记录在干净的工作副本中验证过的开发命令。验证环境：Linux x86_64，Rust 1.97.0（stable）和 1.88.0（最低支持版本）。

## 准备工具链

用 [rustup](https://rustup.rs/) 安装 stable 工具链即可。仓库没有固定工具链版本，工作区在 `Cargo.toml` 中声明的最低支持版本（MSRV）是 Rust 1.88。

## 构建与运行

```bash
# 构建全部包
cargo build --workspace

# 运行命令行工具 urg
cargo run -p urg-cli -- --help
cargo run -p urg-cli -- info tests/samples/simai/features

# 构建发布版 CLI，输出 target/release/urg
cargo build --release -p urg-cli
```

## 测试与检查

```bash
# 格式检查（rustfmt，行宽 120）
cargo fmt --all --check

# Lint，CI 中把警告视为错误
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked

# 全部测试，包括文档测试
cargo test --workspace --locked
```

CI（`.github/workflows/ci.yml`）在 Linux、Windows 和 macOS 上运行格式检查、Clippy、`cargo nextest run` 和文档测试，另用 Rust 1.88 运行 `cargo check` 确认最低支持版本。本地没有安装 `cargo-nextest` 时，用 `cargo test` 代替即可，两者运行同一批测试。

## 工作区结构

| 包 | 路径 | 作用 |
| --- | --- | --- |
| `urg-core` | `crates/core` | 精确有理数、BPM 与时间换算、诊断信息 |
| `urg-urc` | `crates/urc` | URC 数据模型、校验、JSON 序列化、`.urc` 打包与解包、格式适配器接口 |
| `urg-format-simai` | `crates/formats/simai` | Simai（`maidata.txt`）读写 |
| `urg-format-rpe` | `crates/formats/rpe` | Re:PhiEdit（RPE JSON）读写 |
| `urg-converter` | `crates/converter` | 圆环式与判定线玩法互转，生成可定位的转换报告 |
| `urg-cli` | `apps/cli` | 命令行工具 `urg` |
| `urg-tests` | `tests` | 跨包集成测试；手写的 CC0 样例在 `tests/samples` |

## 命令行工具速查

```bash
urg info <输入>                       # 谱面概要
urg validate <输入>                   # 列出全部问题，有错误时退出码为 1
urg import <输入> -o song.urc         # 任意格式转为 URC
urg export song.urc --to simai -o out/  # URC 按原玩法导出
urg convert <输入> --to rpe -o out/ --report report.json  # 跨格式、跨玩法转换
urg convert <输入> --to simai -o out/ --strategy strict   # 有近似或丢失即停止
urg pack folder/ -o song.urc
urg unpack song.urc -o folder/
```

`<输入>` 可以是 `.urc` 文件、含 `urc.json` 的文件夹、含 `maidata.txt` 的文件夹、`maidata.txt` 或 RPE 的 `.json` 文件。加 `--json` 时结果以 JSON 输出到标准输出，诊断信息仍然完整。

## 提交前检查

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
git diff --cached --check
```
