# URG Interface

桌面播放器将 `urg-interface.ttf` 编译进程序，作为缺字时的备用字体。除界面用字外，还收录上游支持的 GB 2312 一级汉字、假名及部分拉丁字符和符号。网页播放器的 `urg-interface.woff2` 只收录中英文界面所需的字符。离线缓存包含这份子集及[署名与许可证](NOTICE.txt)。其他语言和用户谱面上的任意字符仍可能需要系统字体。

## 来源与修改

原始字体为 [Noto Sans SC 2.004](https://github.com/google/fonts/tree/a85815a42757630ce188fdad368c2dfc444d4773/ofl/notosanssc)，版权归 Adobe，设计与工程人员见字体元数据。文件为 `NotoSansSC[wght].ttf`，SHA-256 为 `a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da`。保留原始版权声明和 SIL Open Font License 1.1。

URG 贡献者将可变字体固定为常规字重 400，裁剪字形和排版表，改名为 URG Interface，分别输出 TTF 和 WOFF2。两个子集均沿用原许可。打包时保留随附的 `NOTICE.txt`。

[生成脚本](../../tools/player_font.py)从两个宿主和共享提示文字提取界面字符。`coverage.json` 保存界面字表和两个字体的 SHA-256。重建步骤见[开发指南](../../docs/development/README.md#更新界面字体子集)。
