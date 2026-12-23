# Unary

<img src="cover.png" width="188" align="right" alt="Unary · urntt">

## 中文

[English](#english) · [返回项目首页](../../../README.md#中文)

**Arity / 01**　·　urntt　·　102 BPM　·　2 分 43 秒

《Unary》是 URG 的官方曲目，也是完整的公开测试样例。urntt 为这首音乐分别制作了 Phira 判定线谱和 maimai 风格的圆环谱。两套谱面各有自己的音符编排，共用同一份立体声音轨。

### 下载谱包

| 玩法 | 原始谱包 | 难度 |
| --- | --- | --- |
| Phira · RPE | [下载 Unary.pez](https://raw.githubusercontent.com/urntt/universal-rhythm-game/main/assets/songs/unary/Unary.pez) | IN Lv.14 |
| 圆环式 · Simai | [下载 Unary.adx](https://raw.githubusercontent.com/urntt/universal-rhythm-game/main/assets/songs/unary/Unary.adx) | Basic 3、Advanced 7、Expert 10+、Master 13、Re:Master 14 |

将 [Unary.pez](Unary.pez) 导入 Phira，或将 [Unary.adx](Unary.adx) 导入 AstroDX。两份成品都包含音乐和白底曲绘，可单独使用。也可以在 [URG 网页转换器](../../../docs/user-guide.md#在浏览器中转换谱面)中打开谱包并选择难度。

### 对照两套原谱

在仓库根目录运行以下命令，检查两个包并截取同一时刻的画面。用浏览器打开生成的两个 SVG 文件，可以看到歌曲第 60 秒的 IN 和 Re:Master。

```bash
urg validate assets/songs/unary/Unary.pez --as-written
urg validate assets/songs/unary/Unary.adx --as-written
urg frame assets/songs/unary/Unary.pez --as-written --at 60 -o unary-in.svg
urg frame assets/songs/unary/Unary.adx --as-written --chart remaster --at 60 -o unary-remaster.svg
```

第一个音符都在约 2.361 秒处。Phira 从第 0 拍计时，偏移 8 毫秒，首个音符在第 4 拍。Simai 直接把第 0 拍放在 2.361 秒。两个偏移量应分别保留。[查看兼容性测试结果](../../../docs/compatibility/README.md#测试样谱与结果)。

### 署名与授权

[《Unary》](https://github.com/urntt/universal-rhythm-game/tree/main/assets/songs/unary) © 2026 urntt。音乐、编曲、两套谱面与曲绘由 urntt 创作，采用 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/deed.zh-hans)。两个谱包按作者提供的原文件收录。本页的[白底曲绘](cover.png)直接取自 PEZ 包内的 `bg.png`。

音轨中的采样保留各自的许可。以下署名也随音轨保存在 `track.ogg` 的 `DESCRIPTION` 中。

- [Salamander Grand Piano v3](https://github.com/sfzinstruments/SalamanderGrandPiano) 由 Alexander Holm 录制，kinwie 制作 SFZ/FLAC 版本，采用 [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)。采样经裁剪、重采样、移调、音色处理与混音。
- [Shinyguitar](https://shop.karoryfer.com/pages/free-shinyguitar) 由 Karoryfer Samples 制作，采用 [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/)。
- [VSCO 2 CE](https://github.com/sgossner/VSCO-2-CE) 由 Versilian Studios 制作，采用 [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/)。

## English

[中文](#中文) · [Project home](../../../README.md#english)

**Arity / 01** · urntt · 102 BPM · 2 min 43 s

Unary is an official URG song and a full-length public test case. urntt charted it separately for Phira judgment lines and maimai-style Ring play. Both sets of charts share the same stereo recording.

### Download the packages

| Play style | Original package | Difficulty |
| --- | --- | --- |
| Phira · RPE | [Download Unary.pez](https://raw.githubusercontent.com/urntt/universal-rhythm-game/main/assets/songs/unary/Unary.pez) | IN Lv.14 |
| Ring · Simai | [Download Unary.adx](https://raw.githubusercontent.com/urntt/universal-rhythm-game/main/assets/songs/unary/Unary.adx) | Basic 3, Advanced 7, Expert 10+, Master 13, Re:Master 14 |

Import [Unary.pez](Unary.pez) into Phira or [Unary.adx](Unary.adx) into AstroDX. Each package includes the music and the cover with a white background. You can also open either package in the [URG web converter](../../../docs/user-guide.md#convert-charts-in-the-browser) and select a difficulty.

### Compare the original charts

Run these commands from the repository root to validate the packages and render both charts at the same instant. Open the two SVG files in a browser to see IN and Re:Master at 60 seconds.

```bash
urg validate assets/songs/unary/Unary.pez --as-written
urg validate assets/songs/unary/Unary.adx --as-written
urg frame assets/songs/unary/Unary.pez --as-written --at 60 -o unary-in.svg
urg frame assets/songs/unary/Unary.adx --as-written --chart remaster --at 60 -o unary-remaster.svg
```

The first notes land at about 2.361 seconds. In Phira, beat 0 has an 8 ms offset and the first notes are on beat 4. In Simai, beat 0 itself falls at 2.361 seconds. Keep the two offsets as written. See the [compatibility results](../../../docs/compatibility/README.md#测试样谱与结果) (Chinese).

### Credits and licensing

[Unary](https://github.com/urntt/universal-rhythm-game/tree/main/assets/songs/unary) © 2026 urntt. Music, arrangement, both sets of charts and cover art by urntt, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Both packages are distributed unchanged. The [white-background cover](cover.png) on this page is the original `bg.png` from the PEZ package.

The samples retain their own licenses. These credits are also in the `DESCRIPTION` tag of `track.ogg`.

- [Salamander Grand Piano v3](https://github.com/sfzinstruments/SalamanderGrandPiano) by Alexander Holm, SFZ/FLAC by kinwie, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). Samples were trimmed, resampled, transposed, shaped and mixed.
- [Shinyguitar](https://shop.karoryfer.com/pages/free-shinyguitar) by Karoryfer Samples, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
- [VSCO 2 CE](https://github.com/sgossner/VSCO-2-CE) by Versilian Studios, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
