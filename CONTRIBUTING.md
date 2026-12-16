# 参与贡献

感谢你愿意参与 Universal Rhythm Game（URG）。本页说明从哪里开始。完整的仓库约定以[贡献指南](AGENTS.md)为准，协作方式见[社区贡献与协作流程](VISION.md#社区贡献与协作流程)。

## 开始之前

- 先读[项目交接](docs/handoff.md)，了解当前阶段和下一步。
- 构建、测试和发布命令见[开发指南](docs/development/README.md)。
- 设计方向和已确认的决策记录在 [VISION.md](VISION.md)。

## 按贡献类型选择方式

| 贡献类型 | 怎么做 |
| --- | --- |
| 缺陷修复 | 先在 Issues 中报告问题。提交修复时附上复现步骤、根因说明和回归测试 |
| 新功能 | 先开 Issue 或 Discussion 讨论使用场景和需求，再提交实现 |
| 架构调整 | 在 `docs/rfcs/` 提交设计提案，说明要解决的问题和对现有组件的影响 |
| 新谱面格式 | 提交独立的格式适配器和兼容性测试，样谱需注明来源和授权 |
| 翻译 | 提交界面翻译文件或文档译本 |
| 美术与音频 | 提交资源时一并提供来源、作者、授权和修改说明 |
| 文档 | 可直接提交修改 |

## 提交前检查

1. 运行[开发指南](docs/development/README.md#提交前检查)列出的格式、静态检查和测试命令。
2. 运行 `git diff --cached --check`，确认暂存内容没有空白错误和冲突标记。
3. 提交信息遵循 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/v1.0.0/)，例如 `fix(simai): keep slide wait after bpm change`。
4. 改动影响已记录的行为、配置或流程时，同步更新相关文档和英文译本。

允许使用 AI 辅助开发。提交前由贡献者检查改动并运行相关测试，在拉取请求中说明验证步骤和结果。

## 授权

提交即表示你同意按改动所在组件的许可证授权你的贡献。各组件的许可证见[分组件授权](VISION.md#分组件授权)，许可证全文在 [`LICENSES/`](LICENSES/) 目录中。
