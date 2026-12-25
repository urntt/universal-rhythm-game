# 许可证 / License

URG 按组件和内容分别授权，详见[分组件授权](VISION.md#分组件授权)。项目许可证全文保存在 [`LICENSES/`](LICENSES/) 目录，第三方字体的许可随字体保存。

| 组件或内容 | 许可证 | 全文 |
| --- | --- | --- |
| CLI、通用基础库、谱面解析与转换库、SDK、官方插件代码 | `MIT OR Apache-2.0` | [MIT](LICENSES/MIT.txt)、[Apache-2.0](LICENSES/Apache-2.0.txt) |
| 客户端（`apps/client/`） | `GPL-3.0-or-later` | [GPL v3](LICENSES/GPL-3.0-or-later.txt) |
| 服务端 | `AGPL-3.0-or-later` | 随服务端代码一同添加 |
| 格式规范、Schema、格式示例数据（含[手写测试样谱](tests/samples/README.md)）、官方模板和通用素材 | `CC0-1.0` | [CC0 1.0](LICENSES/CC0-1.0.txt) |
| [《Unary》](assets/songs/unary/README.md#署名与授权) 的原创音乐、编曲和两张曲绘，© 2026 urntt | `CC-BY-SA-4.0` | [CC BY-SA 4.0](LICENSES/CC-BY-SA-4.0.txt) |
| [《Unary》](assets/songs/unary/README.md#署名与授权) 的 Phira 和 Simai 谱面数据，作者 urntt | `CC0-1.0` | [CC0 1.0](LICENSES/CC0-1.0.txt) |
| [URG Interface 字体子集](assets/fonts/README.md)，源自 Noto Sans SC | `OFL-1.1` | [字体署名与授权](assets/fonts/NOTICE.txt) |
| README、用户手册和设计文档正文，以及未另行标注的官方皮肤、主题、插画、音乐和视频 | `CC-BY-4.0` | [CC BY 4.0](LICENSES/CC-BY-4.0.txt) |
| 文档中的示例代码、官方 Shader 和脚本 | `MIT OR Apache-2.0` | [MIT](LICENSES/MIT.txt)、[Apache-2.0](LICENSES/Apache-2.0.txt) |

每个 Rust 包在 `Cargo.toml` 的 `license` 字段中声明 SPDX 表达式。第三方资源保留原始授权，在资源旁记录作者、来源和修改说明。

URG licenses each component separately. The table above lists the SPDX expression for each part of the repository. Full license texts are in [`LICENSES/`](LICENSES/).

The desktop and browser players include URG Interface subsets of Noto Sans SC. The [font credits and SIL Open Font License 1.1](assets/fonts/NOTICE.txt) accompany both subsets.

For [Unary](assets/songs/unary/README.md#credits-and-licensing) © 2026 urntt, the music, arrangement and both covers use [CC BY-SA 4.0](LICENSES/CC-BY-SA-4.0.txt). Only the Phira and Simai chart data is dedicated to the public domain under [CC0 1.0](LICENSES/CC0-1.0.txt). The instrument samples retain their own licenses, listed with the song.
