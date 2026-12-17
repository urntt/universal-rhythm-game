# WebAssembly 谱面处理库

> 状态：**暂定**（D30）。接口随 M2 的网页转换工具和 JavaScript / TypeScript SDK 调整，尚未发布到 npm。

`crates/wasm`（`urg-wasm`）把读取、校验、比较、编辑、跨玩法转换和导出提供给网页。它只处理内存中的字节和 JSON 文本，不访问文件系统和网络。资源文件（音频、曲绘、视频）随谱面包读入，或由网页用 `setFile` 交给库，写出谱面包时一并放入（D66）。

## 构建

```bash
rustup target add wasm32-unknown-unknown
cargo build -p urg-wasm --target wasm32-unknown-unknown --profile wasm-release
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/wasm-release/urg_wasm.wasm
```

`wasm-bindgen` 命令行工具（`wasm-bindgen-cli`）的版本必须与 `Cargo.lock` 中 `wasm-bindgen` 库的版本一致。在 Node.js 中使用时把 `--target web` 换成 `--target nodejs`。`wasm-release` 是工作区为网页准备的构建配置：在 `release` 的基础上按体积优化，并做整体链接时优化，gzip 压缩后比 `--release` 小约五分之一（D72）。CI 的 `wasm` 任务按这个流程构建，在运行摘要中记下 `.wasm` 文件压缩前后的大小，再用 Node.js 运行 `crates/wasm/tests/smoke.mjs`。

## JavaScript 接口

有结构的结果一律以 JSON 文本返回，由网页决定如何解析；这样接口不随 `wasm-bindgen` 的版本变化。诊断的字段与 CLI `--json` 输出中的 `diagnostics` 相同，转换报告与 `urg convert --report` 写出的 JSON 相同。

```javascript
import init, { Chart, detectFormat, version } from "./pkg/urg_wasm.js";

await init();
const bytes = new Uint8Array(await file.arrayBuffer());

detectFormat(bytes);              // "urc"、"simai"、"ma2"、"rpe"、"pec"、"pgr"、"pbc"、"pez"、"adx" 或 undefined
const chart = Chart.read(bytes);  // 第二个参数可指定格式，第三个参数可选 AstroDX 包中的关卡
chart.format;                     // 读取时的格式，转换结果为 "urc"
chart.packageRoot;                // 谱面包中谱面所在的文件夹，如 "Song/"；不是谱面包时为 undefined
JSON.parse(chart.levels());       // AstroDX 包中的全部关卡文件夹，如 ["A/", "B/"]
JSON.parse(chart.diagnostics());  // 读取时发现的问题，尽量定位到源文件的行列
JSON.parse(chart.validate());     // 结构校验
JSON.parse(chart.info());         // 谱面概要，同 urg info --json
JSON.parse(chart.analyze());      // 谱面分析与难度雷达，同 urg analyze --json 的一项
JSON.parse(chart.toUrcJson());    // URC 文档

JSON.parse(chart.diff(other));    // 与另一张谱面比较，同 urg diff --json
chart.diffText(other);            // 同样的差异写成文本，同 urg diff

const conversion = chart.convert("lines", JSON.stringify({ flicks: "tap" }));
JSON.parse(conversion.report);    // 报告条目指回源文件位置
conversion.reportHtml(file.name); // 同一份报告写成网页
const converted = conversion.takeChart();

const exported = converted.export("rpe");  // 第二个参数可按 ID 选谱面
exported.bytes;                            // Uint8Array
JSON.parse(exported.diagnostics);          // 导出时跳过或近似的内容

const first = JSON.parse(chart.toUrcJson()).charts[0];
chart.edit("删除音符", JSON.stringify([{ edit: "remove_ring_note", chart: first.id, id: first.ring.notes[0].id }]));
chart.undo();                              // "删除音符"；之后 export 等写出的又是原来的谱面
JSON.parse(chart.history());               // { undo: [], redo: ["删除音符"] }
```

| 接口 | 说明 |
| --- | --- |
| `detectFormat(bytes)` | ZIP 压缩包中有 `urc.json` 时为 URC，否则含 Phira 谱面时为 `pez`、含 `maidata.txt` 时为 `adx`，都不是时仍按 URC 处理；含 `"format": "urc"` 的 JSON 为 URC，其次依次尝试 Simai、MA2、RPE、Phigros 官方 JSON、PEC 和 PBC |
| `veilOpacity(veil, approach, from?, to?)` | 视觉 Mod 下音符的不透明度，0 到 1（`urg_playback::Veil`，D110）。`veil` 为 `hidden`（接近到 0.6 时立即消失）、`sudden`（接近到 0.4 时立即出现）、`fade_out`（0.4 到 0.8 间渐隐）或 `fade_in`（0.2 到 0.6 间渐显）；`approach` 为接近进度，音符出现时为 0，到达判定点时为 1；`from` 和 `to` 改变开始和结束变化的进度，相等时立即变化。未知名称抛出异常 |
| `checkMods(mods)` | 检查一组 Mod（`urg_gameplay::mods`，D126），`mods` 为 `[{"mod": "hidden"}, {"mod": "rate", "rate": 1.5}]` 这样的 JSON 数组。返回 `{conflicts, blockers, counts_for_best, categories}`：`conflicts` 每项给出不能同时启用的两项的序号 `first`、`second` 和原因 `clash`（`twice`、`same_cover` 或 `opposite`），`blockers` 为让本局不计入个人最佳的 Mod 序号，`categories` 为每项的类别。不是这样的 JSON，或倍率、流速、窗口倍数不是大于 0 的有限数时抛出异常 |
| `calibrateTaps(beats, taps)` | 跟拍校准的偏移建议（`urg_gameplay::calibration`，D113），两者都是歌曲秒数。每次点击与最近的节拍配对，同一节拍有多次点击时只取最近的一次，返回 JSON `{"offset", "spread", "count"}`：`offset` 为点击晚于节拍的秒数的中位数（早为负），`spread` 为各次偏差到它的距离的中位数，`count` 为参与计算的节拍数；没有可配对的点击时返回 `null`。节拍可取自 `timeline.clicks`。只给出建议，不修改任何设置 |
| `checkPointWeights(count, endWeight)` | 混合计分时一条星星路径上 `count` 个检查点的权重（`Uint32Array`），首尾为 `endWeight`，其余为 1（D117） |
| `calibrateOffsets(offsets)` | 从按键偏差（秒，早为负）给出偏移建议，如多次游玩判定的 `offset` 或 `keyJudge` 的 `pressOffsets()`，返回值同 `calibrateTaps`（D113） |
| `Chart.stress(settings)` | 生成没有音乐的压力测试谱，用来测量设备的承受能力（D137）。`settings` 是 JSON 对象，可含 `playfield`（`ring` 或 `lines`）、`seconds`、`bpm`、`notes_per_second`、`chord`、`holds`（Hold 比例，0 到 1）、`lines`、`moves_per_beat` 和 `seed`，未给的字段取默认值。相同设置在任何平台生成相同谱面。超出范围时抛出异常，例如超过 100 万个音符、400 万个判定线事件或圆环谱超过八押 |
| `Chart.read(bytes, format?, level?)` | 读取 URC 文本或 `.urc` 压缩包、Simai、MA2、RPE、PEC、Phigros 官方 JSON、PBC，以及 Phira（`.pez`）和 AstroDX（`.adx`）谱面包。从压缩包读取时，文档列出的资源文件一并读入，路径相对于 `packageRoot`；压缩包里没有的资源报告 `wasm.missing_resource`。压缩包的检查与 CLI 解包相同，但上限按 WebAssembly 的内存收紧为单个文件 512 MiB、合计 1 GiB（`urg_wasm::LIMITS`），超出时抛出异常而不是耗尽内存（D69）。`level` 按文件夹名选 AstroDX 包里的关卡，规则同 `urg --level`，不给时读第一个；用在其他格式上时抛出异常。这六种格式中读不懂的部分记为诊断，URC 中不认识的字段和较新的次版本也记为诊断，不抛出异常；完全无法读取时抛出 `Error` |
| `chart.info()` | 谱面概要，JSON 与 `urg info --json` 相同：曲名、曲师、资源，以及每张谱面的 BPM、偏移、长度、各类音符数量和内容哈希 `content_hash`（D115）；AstroDX 包另有 `package_levels` 和 `package_level`，顶层关卡写作 `.` |
| `chart.compareImport(incoming)` | 正在导入的 `incoming` 与这个谱包的关系（`urg_urc::matching`，D125），JSON 为 `{case, charts, metadata_differs, resources_differ}`：`case` 为 `same_content`、`partly_changed`、`same_title` 或 `different`；`charts` 每项的 `kind` 为 `same`、`changed`、`added` 或 `removed`，带有配对双方的序号 `existing`、`incoming` 和 ID `existing_id`、`incoming_id` |
| `chart.analyze(chartId?)` | 按 ID 或第一张谱面的分析（`urg_analyzer`，D124），JSON 与 `urg analyze --json` 的一项相同：`{chart, analysis, radar, flashes}`。`analysis` 含音符数、时长、平均与峰值密度、多押、长音符和不在半拍上的音符占比、BPM 范围和变速次数，`radar` 为 `stream`、`burst`、`chords`、`holds`、`rhythm`、`tempo` 六个 0 到 1 的轴，`flashes` 为判定线闪烁过快的段落 `[{line, start, end, steady_at, flashes}]`（D132），`start`、`end` 是歌曲秒数，`flashes` 是其中任意 1 秒内最多的闪烁次数；开启“减少视觉刺激”时，宿主在 `start` 到 `end` 之间按 `steady_at` 时刻的透明度和颜色绘制这条判定线（D133） |
| `chart.convert(target, options?)` | `target` 为 `ring` 或 `lines`。`options` 是 JSON，字段与 Rust 的 `urg_converter::Options` 相同：`strategy`（`best_effort`、`strict`、`gameplay`、`presentation`）、`lanes`（`screen`、`line`）、`lane_width`、`drags`（`slide`、`tap`）、`flicks`（`break_ex`、`break`、`ex`、`tap`）、`touches`（`hover`、`line`、`converge`）、`stars`（`plain`、`spin`）、`fireworks`（`none`、`lines`）、`breaks`（`marker`、`flick`，D106），缺少的字段取所选策略的默认值。严格转换遇到无法准确表达的内容时抛出异常 |
| `chart.diff(other)`、`chart.diffText(other)` | 列出从 `chart` 到 `other` 的差异，忽略对象 ID，规则见[用户手册](../user-guide.md#用命令行处理谱面)中的 `urg diff`。`diff` 返回含 `entries` 和 `summary` 的 JSON，与 `urg diff --json` 相同；`diffText` 返回与 `urg diff` 相同的文本 |
| `conversion.reportHtml(source)` | 转换报告写成独立的网页，与 `urg convert --report 报告.html` 相同；`source` 显示在标题中 |
| `conversion.sourceKeys(chartId?)` | 圆环式转判定线后，每个音符在原圆环谱中的键位，JSON 数组 `[{"id", "zone"}]`，键位从 0 起，Touch 取区域编号，C 区为 `null`；传给 `keyJudge` 的 `noteZones` 即为原谱键位模式（D92）。需在 `takeChart()` 之前调用 |
| `conversion.scorePlan(chartId?)` | 转换把原谱各音符变成了什么，JSON `{"chart", "origins", "paths"}`：`[note, source]` ID 对和每条星星路径的 Drag，交给 `keyJudge` 的 `sourceScore` 按原谱结算（D118）。需在 `takeChart()` 前调用 |
| `conversion.slidePoints(chartId?)` | 圆环式转判定线后，每条星星路径转成的 Drag，JSON 数组 `[{"chart", "source", "track", "points"}]`：源星星的 ID、第几条路径（从 0 起）和按路径顺序排列的 Drag ID，交给 `keyJudge` 的 `slideGrade` 按原谱给星星评级（D116）。需在 `takeChart()` 前调用 |
| `conversion.takeChart()` | 取出转换后的谱面，只能取一次 |
| `chart.files()` | 谱面持有的资源文件路径，JSON 数组，如 `["track.mp3"]`。转换后的谱面沿用原谱面的文件 |
| `chart.setFile(path, bytes)`、`chart.removeFile(path)` | 交给谱面某个资源的文件内容，或去掉已有的内容（`removeFile` 返回是否有过）。`path` 相对于文档、用 `/` 分隔，不能是绝对路径或跳出文件夹。文档中没有资源用这个路径时，`track.*`、`bg.*`、`pv.*` 按 Simai 歌曲文件夹的约定成为音频、曲绘和视频（文档里还没有同类或同 ID 的资源时），链接到每张还没有该资源的谱面；其他路径抛出异常。例如网页读入单独的 `maidata.txt` 后再交给库 `track.mp3`。这样新增资源算一步编辑，可以撤销，撤销后文件内容仍在 `files()` 中 |
| `chart.edit(label, edits)` | 把 `edits` 作为名为 `label` 的一步编辑执行，返回新建音符和判定线的 ID（JSON 数组）。`edits` 是 JSON 数组，每项是 `urg_editor::Edit` 的序列化形式，如 `[{"edit": "remove_ring_note", "chart": "master", "id": 3}]`，完整结构见 JSON Schema [`schemas/editor/edits.schema.json`](../../schemas/editor/edits.schema.json)；任何一项失败时抛出异常，谱面不变。此后 `export`、`info`、`convert` 等都使用编辑后的文档，`diagnostics()` 仍是读取时的结果（D70） |
| `chart.copy(selection, chartId?)` | 从谱面复制选中的音符和判定线（`urg_editor::clipboard`，D172）。`selection` 为 `{ring_notes, lines, line_notes}`，各为对象 ID 列表，均可省略；选中的判定线连同其音符一起复制。返回片段 `{ring_notes, lines, line_notes, start, unparented}`，`start` 为片段中最早的拍位，`unparented` 列出复制后失去父线的判定线。无法读取的选择或谱面中没有的 ID 抛出异常 |
| `chart.paste(label, clip, offset, chartId?, lineId?)` | 把 `chart.copy` 的片段粘贴到谱面，作为名为 `label` 的一步编辑，可撤销（D172），返回新建音符和判定线的 ID。所有拍位移动 `offset`（如 `"2"`、`"-3/2"`）；粘贴到光标处时传光标拍位减去片段的 `start`。单独复制的判定线音符放到 `lineId` 指定的判定线上。粘贴的内容获得新 ID，此后独立编辑。片段或偏移无法读取、判定线音符没有目标线、粘贴到第 0 拍之前或编辑失败时抛出异常，谱面保持原样 |
| `chart.overlay(others, from, to, chartId?)` | 其他难度在当前谱面拍位 `[from, to)` 内的音符，供编辑时叠加参考（`urg_editor::overlay`，D176）。`others` 为谱面 ID 数组，`from`、`to` 为 `"3/2"` 这样的拍位，返回按 `others` 顺序排列的 `[{chart, same_music, notes: [{id, line?, beat}]}]`，`beat` 为当前谱面中的拍位，时间轴不同的谱面按音频时间换算；`line` 只在判定线音符上出现。拍位无法解析或谱面不存在时抛出错误 |
| `chart.transform(label, transform, chartId?)` | 把谱面左右镜像、上下镜像或旋转，作为名为 `label` 的一步编辑，可撤销（D95）。`transform` 是 JSON：`{"kind": "mirror_left_right"}`、`{"kind": "mirror_up_down"}` 或 `{"kind": "rotate", "steps": 2}`（顺时针转 `steps` 个 45°，判定线谱面只能转半圈的整数倍）。只有改变的音符和判定线记为编辑，什么也没变时不新增步骤。返回 `{"raw_notes"}`，即作为原文保留、没有移动的圆环式音符数。格式错误和谱面不支持的旋转抛出异常 |
| `chart.randomize(label, seed, chartId?)` | 按种子（32 位无符号整数）随机选一种镜像或旋转，作为名为 `label` 的一步编辑，可撤销（D99）。同一种子结果相同，不会选到原谱；圆环式在 15 种对称中选，判定线谱面在两种镜像和半圈旋转中选。返回 `{"transforms", "raw_notes"}`，`transforms` 按执行顺序列出所选变换，写法与 `chart.transform` 相同 |
| `chart.changeNotes(label, change, chartId?)` | 把谱面的所有圆环式音符改为 Break、EX 或 Touch，作为名为 `label` 的一步编辑（D96）。`change` 是 JSON：`{"kind": "all_break"}`、`{"kind": "all_ex"}`、`{"kind": "all_touch"}`、`{"kind": "no_slide_heads"}`（去掉星星头）或 `{"kind": "touch_to_tap"}`（Touch 转为同号键的 Tap，D98）。返回 `{"raw_notes", "added", "removed", "skipped"}`：`added` 是新增音符（All Touch 中替代星星头的 Touch）的 ID，`removed` 是删除的音符（落在已占用键上的 Touch）的 ID，`skipped` 是无法转换而保持原样的音符数（C 区 Touch），没有时省略。判定线音符和地雷不变 |
| `chart.undo()`、`chart.redo()`、`chart.history()` | 撤销或重做一步，返回它的名称，没有可撤销或重做的步骤时返回 `undefined`。`history()` 返回 JSON `{"undo": [...], "redo": [...]}`，撤销列表从最早的一步开始，重做列表从下一步开始。转换得到的谱面从空历史开始 |
| `chart.export(format, chartId?)` | `urc` 写出 `urc.json` 文本，`simai`、`ma2`、`rpe`、`pec`、`pgr` 和 `pbc` 写出对应文件。`pez` 和 `adx` 写出谱面包，布局与 `urg convert` 相同：Phira 谱面包保留资源路径，AstroDX 谱面包只有一个以曲名命名的关卡文件夹，音频、曲绘和视频改名为 `track`、`bg`、`pv`。没有内容的资源报告 `wasm.export.missing_resource` 后跳过，路径不安全的报告 `wasm.export.unsafe_resource` |
| `chart.exportWithSource(format, source, chartId?)` | 与 `export` 相同，只用于 `pez` 和 `adx`：把 `source`（转换前的谱面）存进包里的 `urg-source.json`，同 `urg convert --keep-source`（D55）。包里的谱面没被改过时，再读取就恢复转换前的文档。其他格式抛出异常 |
| `chart.pack()` | 把文档和持有的资源文件写成 `.urc` 压缩包，同 `urg pack`；没有内容的资源报告 `urc.pack.missing_resource`。结果与 `export` 一样有 `bytes` 和 `diagnostics` |
| `chart.timeline(chartId?)` | 按 ID 或第一张谱面的时间轴（`urg_playback::Timeline`，D79）。`secondsAt(beat)` 和 `beatAt(seconds)` 在歌曲秒数与拍之间换算；`locate(seconds)` 返回 JSON `{"seconds", "beat", "measure", "beat_in_measure"}`，小节从第 0 拍起算，默认 4 拍一小节，可用 `setBeatsPerMeasure(n)` 修改；`step(position, unit, count, framesPerSecond?)` 按 `seconds`、`beats`、`measures` 或 `frames`（默认每秒 60 帧）前后移动，拍、小节和帧移到下一条或上一条线；`clicks(from, to, perBeat?)` 返回从 `from` 到 `to`（不含）的节拍器点击 JSON `[{"at", "beat", "accent"}]`（D108），每拍 `perBeat` 下（默认 1），`accent` 为 `measure`（小节线）、`beat`（其余整拍）或 `subdivision`（拍内细分），最多 100000 个；`measuresAround(from, to, before?, after?)` 返回把这段时间扩到前后小节线、再各多留 `before` 和 `after` 个小节后的 `[start, end]`（D111），至少一个小节长。谱面 ID 不存在时抛出异常。`tempoMarks(from, to)` 返回 `[{at, beat, bpm}]` 形式的变速点（D123），`measureLines(from, to)` 返回小节线的歌曲秒数，供进度条标记 |
| `chart.notes(chartId?)` | 每个音符的起止时间（`urg_playback::NoteIndex`，D78）。`count` 和 `end`（最后一个音符结束的时间）是属性；`overlapping(from, to)` 返回这段时间内的音符，JSON 数组，每项为 `{"id", "line", "start", "end", "judged"}`，`line` 是判定线序号，圆环式为 `null`；`density(bucket)` 返回每 `bucket` 秒开始的判定音符数（`Uint32Array`） |
| `chart.fingers(chartId?)` | 自动演示中模拟手指在圆环上的位置（`urg_playback::AutoFingers`，D100）。`end`（最后一根手指抬起的时间）是属性；`at(seconds)` 返回此刻按下的手指，JSON 数组，每项为 `{"note", "track", "x", "y"}`，按音符开始的顺序排列。`track` 是手指沿着的 Slide 路径序号，其他音符为 `null`；坐标以圆环为单位圆，`y` 向上。`most` 是谱面同时需要的最多手指数，`crowded(limit)` 返回同时需要超过 `limit` 根手指的时段，JSON 数组，每项为 `{"start", "end", "fingers", "notes"}`（D103）：Tap、星星头和 Touch 只在判定时刻占一根手指，Hold、Touch Hold 和移动中的 Slide 路径从开始占到结束 |
| `new Transport()` | 播放、暂停、定位、倍率和 A–B 循环（`urg_playback::Transport`，D77）。每个方法的第一个参数 `now` 是页面当前时间（秒），如 `audioContext.currentTime` 或 `performance.now() / 1000`，库本身不读时钟。`play(now)`、`pause(now)`、`seek(now, position)`、`setRate(now, rate)`、`setLoop(now, start?, end?)`（缺少任一端时取消循环）、`setLength(now, length?)`、`setRangeEnd(now, end)`（`repeat` 为默认的 A–B 循环；`rewind` 为练习区间，到终点后回到起点停住，`laps` 为 1，再次 `play` 重练一遍，D122）；`position(now)`、`laps(now)`、`hasEnded(now)` 读取状态，`isPlaying`、`rate` 和 `rangeEnd` 是属性。无效的倍率、位置或循环抛出异常 |
| `new Resume(pausedAt, rate, rewind?, countdown?, earliest?)` | 暂停后的恢复（`urg_playback::Resume`，D114）：先倒计时 `countdown` 秒（默认 0，期间画面停在回放起点），再从暂停点之前回放 `rewind` 秒（默认 3），到暂停点恢复判定。两者都是现实秒数，变速时回放覆盖的歌曲长度随倍率变化；回放不早于 `earliest`（默认 0），除非暂停点本身更早。`from`、`pausedAt` 和 `length`（到恢复判定的总时长）是属性；`phase(elapsed)` 按玩家选择继续后经过的现实秒数返回 JSON `{"phase", "position", "left"}`，`phase` 为 `countdown`、`replay` 或 `judging`，`left` 为距恢复判定的秒数，恢复后为 `null`；`count(elapsed)` 返回向上取整的剩余秒数，恢复判定后为 `undefined`，数字变化时可播放提示音。回放期间的输入交给判定器的 `holdKeys` 处理。时长为负数或不是有限数、倍率无效时抛出异常 |
| `new Offsets(audio?, visual?, input?, hitsound?)` | 校准中心的四种偏移（`urg_playback::Offsets`，D120），单位为真实秒，晚为正，省略为 0，超出 ±2 秒或不是有限数时抛出异常。属性 `audio`、`visual`、`input`、`hitsound`；`plus(other)` 叠加设备与单谱面的调整；`heard(position, rate)` 是玩家此刻听到的歌曲时间，`drawAt(position, rate)` 是这一帧应绘制的歌曲时间，`inputAt(position, rate)` 是到达游戏的输入应交给判定的歌曲时间，`hitsoundAt(at, rate)` 是为让打击音与歌曲时间 `at` 同时被听到而开始播放的播放头位置。采纳校准建议时把建议的 `offset` 加到 `input` 上 |
| `new Waveform(samples, channels, sampleRate)` | 音乐波形（`urg_playback::Waveform`，D121）：`samples` 为按声道交错的 `Float32Array`，传单声道（如 `AudioBuffer.getChannelData(0)`）最快；声道数为 0 或采样率不是大于 0 的有限数时抛出异常。`duration` 为时长（秒），`peaks(start, end, buckets)` 把这段时间等分成 `buckets` 列，返回 `min, max` 交替排列的 `Float32Array`，音频以外为 0 |
| `new Bookmarks(saved?)` | 一张谱面的书签（`urg_playback::Bookmarks`，D123）。`saved` 为 `toJson()` 保存的 `[{position, label}]` 数组，顺序不限，`label` 可省略；不是这样的 JSON 或位置不是有限数时抛出异常。`add(position, label?)` 新增书签并返回 `true`，在已有书签 1 毫秒以内时改名并返回 `false`；`count` 为书签数；`nextAfter(position)` 和 `previousBefore(position)` 返回下一个或上一个书签的 JSON，没有时为 `undefined`；`removeNear(position, tolerance)` 删除并返回最近的书签；`inRange(start, end)` 返回范围内的书签 |
| `chart.noteGroups(chartId?)` | 按种类分组的音符（`urg_analyzer::groups`，D129），返回 `[{kind, notes}]`，`notes` 为按拍位排列的音符 ID，供预览中突出显示某类音符。`kind` 为 `tap`、`hold`、`slide`、`touch`、`touch_hold`、`flick`、`drag`、`break`、`ex`、`mine` 或 `fake`；音符同时列在本身种类和所带标记（绝赞、保护、地雷）的组中，判定线的假音符只列在 `fake` 组，没有音符的种类不列出 |
| `chart.libraryCard(id, addedAt)` | 文档的曲库卡片 JSON（`urg_library::Card`，D128）：`{id, title, artist, source, format, folder, tags, favorite, added_at, levels}`，每个难度为 `{hash, name, level, constant, designer, playfields, bpm_min, bpm_max, length}`。`id` 是宿主给谱包的 ID，`addedAt` 为 Unix 毫秒；来源、文件夹、标签、收藏，以及等级不是普通数字时的定数由宿主补上 |
| `searchLibrary(cards, query, history)` | 在曲库卡片的 JSON 数组中按查询检索（`urg_library::search`，D128），`history` 为 `History` 对象，返回 `[{card, levels}]`：谱包在数组中的序号和其中通过难度条件的难度序号。查询 JSON 可含 `text`、`sources`、`formats`、`folder`、`tags`、`favorites_only`、`cards`（谱包 ID 列表，如一个曲单，D134）、`playfields`、`constant_min`、`constant_max`、`goal`（`unplayed`、`uncleared`、`no_full_combo` 或 `no_all_perfect`）、`system`、`sort`（`title`、`artist`、`designer`、`level`、`bpm`、`length`、`added`、`last_played`、`plays`、`best` 或 `listed`（按 `cards` 的顺序））和 `descending`，`{}` 按曲名列出全部。JSON 不对时抛出异常 |
| `pickCard(hits, seed)` | 从 `searchLibrary` 的结果中按 32 位种子随机选一张，返回 `{card, levels}`，没有结果时返回 `undefined`；相同种子和结果在各平台选中同一张 |
| `libraryWindow(count, settings, viewport, metrics?)` | 曲库要绘制哪些卡片（`urg_library::browse`，D173），返回 `{per_row, first, end}`：`count` 个结果中的第 `first` 到 `end`（不含）张，每行 `per_row` 张。`settings` 为 `{view, paging, page_size, columns}`，`view` 为 `list`、`grid`、`compact` 或 `table`，`paging` 为 `scroll` 或 `pages`，各项可省略；`viewport` 为 `{width, height, scroll}`；`metrics` 为 `{row_height, cell_width}`，省略时用视图的默认尺寸。分页时传当前页的卡片数，结果加上该页的起始位置 |
| `restoreLibraryPlace(place, selected, count, settings, viewport, metrics?)` | 返回曲库时回到哪里（D173），返回 `{page, scroll}`。`place` 为离开时保存的 `{page, scroll}`，`selected` 为选中卡片在新结果中的位置，找不到时传 `undefined`；其余参数同 `libraryWindow`。选中卡片仍可见时保持原位，否则移动最少的距离让它露出来 |
| `new LibrarySelection(saved?)` | 曲库多选（`urg_library::select`，D175），`toJson()` 保存。`click(shown, id, click)` 中 `shown` 为当前显示的卡片 ID 数组（按显示顺序），`click` 为 `only`（普通点击）、`toggle`（Ctrl 或 ⌘，或选择模式下的轻点）、`range`（Shift，从上次不按 Shift 点击的卡片选到这张）或 `add_range`（Shift 加 Ctrl 或 ⌘，追加范围）；`selectAll(shown)`、`clear()`、`retain(shown)`（搜索或筛选变化后只保留仍显示的卡片）、`selected(shown)`（按显示顺序列出已选 ID）、`count`、`has(id)`；`favorite(cards)` 给出批量收藏按钮的效果：所选卡片都已收藏时为 `false`（取消收藏），否则为 `true` |
| `new PerformanceMonitor()` | 性能监视器的帧时间统计（`urg_playback::monitor`，D136）。`record(at, cpu?, gpu?)` 每帧记录一次呈现时刻（秒，如 `performance.now() / 1000`）和已知的 CPU、GPU 耗时；`stats()` 返回 `{fps, average_fps, low_fps, frame_time, cpu_time, gpu_time, longest, stutters, frames}`，时间单位为秒，没有 CPU 或 GPU 耗时时为 `null`；`curve()` 返回最近 10 秒的帧时间数组；`metrics()` 把基准测试结束时的统计转为报告的指标数组（D138）；`reset()` 清空 |
| `compareBenchmarks(before, after)` | 对比两次基准测试（`urg_playback::benchmark`，D138）。两个参数是 JSON 报告 `{scene, device, version, settings, recorded_at, metrics}`，`metrics` 的每项为 `{name, value, unit, higher_is_better, is_estimate}`。返回 `{same_scene, same_device, changes, settings}`：每个指标的前后值、相对变化和 `verdict`（`better`、`worse`、5% 以内为 `same`，缺值、单位或方向不一致为 `unknown`），以及取值不同的设置。JSON 不对时抛出异常 |
| `new KeyBindings(preset)` | 键盘绑定与当前按住的键（`urg_input`，D131）。键名按 `KeyboardEvent.code`，如 `KeyW`、`Numpad8`。`preset` 为预设名或保存的 JSON 数组 `[{code, action, ...}]`：`ring_letters`（圆环 1～8 号键为 `W E D C X Z A Q`）、`ring_numpad`（小键盘 `8 9 6 3 2 1 4 7`）、`full_screen`（空格和 `D F J K`，全屏按键模式）、`zones:N`（1～9 个分区，从主键盘行中间向两边排开，奇数个时中间为空格），都带 `Escape` 暂停和反引号重开。动作为 `{action: "ring", key}`、`{action: "zone", zone}`（从 0 起）、`{action: "any"}`、`{action: "pause"}` 或 `{action: "retry"}`。`bind(code, action)` 和 `unbind(code)` 返回原动作，`action(code)` 查询，`check()` 返回 `[{problem, ...}]`（`no_such_ring_key`、`no_such_zone`、`ring_key_unbound`、`zone_unbound`），`toJson()` 供保存。`press(code)` 和 `release(code)` 返回动作或 `undefined`，按住时系统重复发出的按下不算新按键；页面失去焦点时调用 `releaseAll()` 松开所有键；`ringKeysDown()` 给出当前按住的圆环键，供暂停恢复时传给 `holdKeys`。预设名或 JSON 不对时抛出异常 |
| `defaultShortcuts()` | 默认的界面快捷键与手势（D159），JSON 数组 `[{scene, trigger, command}]`。`scene` 为 `navigation`、`preview`、`editor` 或 `play`；`trigger` 为 `{device: "keyboard", code, modifiers}`（修饰键 `primary`、`shift`、`alt`）、`{device: "gamepad", button}`（标准手柄布局，如 `a`、`start`、`up`）或 `{device: "touch", gesture}` |
| `checkShortcuts(shortcuts?, bindings)` | 检查快捷键（省略时为默认值）与游玩键位 `bindings`（同 `new KeyBindings` 的参数），返回 `[{problem, ...}]`：`conflict`、`unreachable`、`gesture_in_play` 或 `taken_by_play` |
| `startPage(setting, context)` | 启动后打开的页面（`urg_platform::start`，D168）：`{start: "page", with}`，`with` 为页面名（`library`、`online`、`recent`、`editor`、`tools`、`resources`、`profile`、`settings`）；或 `{start: "welcome", with}`，`with` 为欢迎页入口（`open_file`、`import`、`browse_online`、`new_project`）。`setting` 为 `library`、`online`、`recent`、`editor` 或 `last`，`context` 为 `{last, is_first_launch, is_library_empty, is_offline}`，各项可省略 |
| `compareVersions(older, newer)` | 比较同一工程的两个保存版本（`urg_editor::compare`，D171），参数为 `toUrcJson` 写出的 URC JSON，返回 `{differences, counts}`。与 `Chart.diff` 不同，音符和判定线按对象 ID 对应，每条差异指明对象：`{item, chart, id, line, change, fields}`，`item` 为 `metadata`、`extensions`、`resource`、`chart`、`ring_note`、`line` 或 `line_note`，`change` 为 `added`、`removed` 或 `modified`（附改动的字段名）；`counts` 为 `{added, removed, modified}` |
| `syncNote(link, mapped)` | 把映射到另一玩法的音符与新的映射结果同步（`urg_editor::sync`，D170），返回 `{link, outcomes}`。`link` 为 `{attributes: {名称: {synced, value}}, is_unlinked}`，`mapped` 为 `{名称: 值}`，值可以是任意 JSON；`outcomes` 只列出更新（`{outcome: "updated"}`）和冲突（`{outcome: "conflict", manual, mapped}`）的属性 |
| `resolveNote(link, name, mapped, resolution)` | 处理音符某个属性的冲突并返回音符（D170）：`resolution` 为 `keep_manual`（保留调整，以新映射值 `mapped` 为基准）、`regenerate`（采用新映射值）或 `restore`（恢复为上次的映射结果，忽略 `mapped`）；音符没有该属性时原样返回 |
| `planRemoval(entry, action)` | 移出曲库或删除谱面文件时的处理（`urg_storage::removal`，D167）：`{unlist, delete, keep, confirmations, exclude_from_scans}`。`entry` 为 `{id, mode, path, original}`，`mode` 为 `managed`（托管）或 `referenced`（引用），`original` 是托管谱面导入时的原文件，可省略；`action` 为 `unlist`（只移出曲库）或 `delete`。删除 `delete` 中的文件前，按顺序询问 `confirmations` 中的 `delete_files` 和 `delete_outside_urg` |
| `focusStep(controls, current, direction)` | 焦点从 `current` 向 `direction`（`up`、`down`、`left`、`right`）移到的控件 ID（D165），到屏幕边缘时为 `undefined`。`controls` 为 `[{id, rect: {x, y, width, height}, is_enabled}]`，`is_enabled` 可省略，默认启用 |
| `tabOrder(controls)` | 已启用控件按阅读顺序（逐行、从左到右）排列的 ID 数组（D165） |
| `checkControls(controls)` | 检查屏幕阅读器和触控会遇到的问题（D166）：`[{problem, id}]`，`problem` 为 `duplicate_id`、`no_role`、`no_label` 或 `too_small`（宽或高小于 24 CSS 像素）。`controls` 同 `focusStep`，每项可另带 `role`（`button`、`toggle`、`slider`、`text_field`、`link`、`tab`、`menu_item`、`list_item`）和 `label` |
| `planCleanup(files, policy, now)` | 自动清理时要删除的回放或录像（`urg_gameplay::retention`，D130），返回键名的 JSON 数组，从旧到新。`files` 为同一种文件的 JSON 数组 `[{key, chart, kind, played_at, bytes, is_best, is_pinned}]`，`kind` 为 `replay` 或 `video`；`policy` 为 `{keep_latest, max_age, max_bytes, keep_bests}`（`null` 表示不限，`max_age` 为毫秒），或 JSON 字符串 `"replay"`、`"video"` 表示该种文件的默认策略；`now` 为 Unix 毫秒。玩家固定的文件，以及策略保留个人最佳时个人最佳那局的文件，不会列出。JSON 不对时抛出异常 |
| `planBackup(id, now, files, categories, chain)` | 离线备份的计划（`urg_storage::backup`，D135），返回 `{copy, bytes, manifest}`：要复制的路径、总字节数，以及复制完成后与文件一同保存的清单。`files` 为数据文件的 JSON 数组 `[{path, category, hash, bytes}]`，`category` 为 `settings`、`scores`、`library`、`charts`、`recordings`、`skins` 或 `projects`；`categories` 为要备份的类别数组；`chain` 为此前备份的清单数组（从完整备份开始），`[]` 表示做完整备份。`now` 为 Unix 毫秒。备份链断开、同一路径出现两次或增量备份加入新类别时抛出错误 |
| `planRestore(chain, categories, local)` | 从备份链恢复所选类别时要取的文件，返回按路径排序的 `[{entry, backup}]`：文件和保存它的备份 ID；`local` 为本机现有数据文件的数组，哈希相同的文件跳过。错误与 `planBackup` 相同 |
| `new LaunchRecord(saved?)` | 运行记录（`urg_storage::launch`，D139），用来发现页面上次异常退出或启动失败，以及安全模式。`saved` 是上次 `toJson()` 的结果，不给时新建；每次调用后把 `toJson()` 存起来，例如存到 `localStorage`。`start(now, version, safe)` 开始一次运行并返回上次的情况 `{stopped_unexpectedly, failed_to_start, stage, failed_starts_in_a_row, offer_safe_mode, suspect, version_changed}`；`reach(stage)`、`ready()` 和 `exit()` 记下启动阶段、启动完成和正常退出；`enable(kind, id)` 在安全模式下重新启用一项，`kind` 为 `plugin`、`skin` 或 `graphics`。JSON 或种类不对时抛出异常 |
| `filterLog(entries, filter)` | 日志查看器的筛选（`urg_logging`，D140）。`entries` 是 `{at, level, module, message}` 数组，`level` 为 `error`、`warn`、`info`、`debug` 或 `trace`；`filter` 可含 `level`（显示的最详细级别）、`modules`（含子模块）、`from`、`to` 和 `text`（不分大小写）。返回符合条件的条目下标数组 |
| `redactLog(text, hidden)` | 隐藏日志和报告中的敏感数据（D140）：路径中的用户名换成 `<user>`，电子邮件地址换成 `<email>`，密码、令牌等的值换成 `<redacted>`。`hidden` 是 `{text, label}` 数组，例如玩家的账号名，显示为 `<label>` |
| `releaseCache(entries, now, limits?)` | 列出要释放的缓存项目（D144）。`entries` 为 `{key, category, bytes, last_used, is_in_use, is_preloaded, is_derived, made_from}` 数组，`limits` 为 `{bytes, idle}`，`null` 表示不限，不给时不限大小、闲置 5 分钟释放。返回按释放顺序排列的键 |
| `staleCache(entries, current)` | 列出生成依据已变的派生缓存（D144）。`current` 是从生成依据（如 `chart:<id>`）到当前版本的对象 |
| `cacheUsage(entries)` | 按类别统计缓存（D144），返回从类别到 `{items, bytes, clearable_bytes}` 的对象 |
| `clearCache(entries, categories)` | 清理所选类别（`[]` 为全部）时要删除的键（D144），只含不在使用中的派生数据 |
| `autosaveDue(state, now, policy?)` | 是否该自动保存工程（D148）。`state` 为 `{last_saved_at, first_unsaved_edit_at}`，`policy` 为 `{interval, keep_auto}`，`interval` 为 `null` 表示关闭自动保存，不给时每 2 分钟保存、保留 20 个自动备份 |
| `cleanupVersions(versions, policy?)` | 要删除的自动备份 ID，从旧到新（D148）。`versions` 为 `{id, saved_at, kind, name, content_hash}` 数组，`kind` 为 `auto`、`manual` 或 `snapshot`，手动保存和快照不删 |
| `isRepeatVersion(versions, contentHash)` | 新备份是否与最新版本内容相同，相同时可以跳过（D148） |
| `recoveryVersion(versions)` | 意外退出后要提示恢复的自动备份 ID，上次保存已是最新时返回 `undefined`（D148） |
| `planLogCleanup(files, now, retention?)` | 按保留策略列出要删除的日志和报告（D140）。`files` 是 `{name, kind, created_at, bytes}` 数组，`kind` 为 `log`、`crash_report` 或 `benchmark`；`retention` 为 `{log_age, log_bytes, crash_report_age}`，`null` 表示不限，不给时日志保留 14 天和 100 MB，崩溃报告 90 天，基准测试报告不自动删除。返回按时间从旧到新的文件名数组 |
| `answerStatisticsPrompt(saved?, answer?, now)` | 记录玩家对使用情况统计的选择（D145），返回要保存的 JSON：`{state: "not_asked"}`、`{state: "granted", at}`、`{state: "declined", at}` 或 `{state: "dismissed", at}`。`answer` 为 `true`、`false`，不给表示关闭了提示；已作答后再关闭不改变选择 |
| `statisticsAllowed(saved?, isOffline)` | 是否可以收集和上报统计（D145）：只有同意且不在纯离线模式时为 `true` |
| `checkStatistics(sample)` | 检查统计样本 `{os, app_version, hardware_class, counts}` 是否只含允许的内容（D145），不符合时抛出错误 |
| `audioLoading(use, sound, limits?)` | 声音的加载方式（D152）：`decode`、`stream` 或 `chunks`。`use` 为 `effect`、`play`、`preview`、`editor` 或 `practice`，`sound` 为 `{seconds, sample_rate, channels}`，`limits` 为 `{decode_seconds, decode_bytes, chunk_seconds}`，省略时为 10 秒、64 MiB 和 2 秒 |
| `audioChunks(sound, start, end, margin, limits?)` | 从 `start` 到 `end` 秒、前后各多留 `margin` 秒需要的首末块号 `[first, last]`（D152），区间为空时返回 `undefined` |
| `audioProcessing(speed)` | 某个倍率与音高设置下音频引擎要做的处理 `{tempo, pitch_ratio, needs_stretching}`（D152）。`speed` 为 `{rate, pitch}`，`pitch` 为 `{mode: "keep"}`（默认）、`{mode: "follow_speed"}` 或 `{mode: "shift", semitones}`；倍率不在 0.25–4 或升降超过 12 个半音时抛出错误 |
| `audioCacheKey(speed)` | 预处理音频缓存的名称（D152），不需要处理或设置无效时返回 `undefined` |
| `selectAudioOutput(settings?, outputs)` | 要使用的输出设备（D153），返回 `{id, is_preferred, is_new, profile, dropped}`，没有设备时返回 `undefined`。`settings` 为 `{preferred, profiles}`，`outputs` 为 `{id, name, is_system_default, supports_exclusive, supports_low_latency, sample_rates}` 数组；玩家选择的设备连接时优先，其次系统默认，再次第一个；设备不支持的设置列在 `dropped` |
| `checkAudioProfile(profile)` | 补齐默认值后的设备设置（D153）；采样率为 0、缓冲区不在 16–16384 帧、同时发声数不在 1–256 或偏移超过 2 秒时抛出错误 |
| `videoFrameAt(clip, songTime)` | 某个歌曲时间对应的视频位置（D154）：`{frame: "before"}`、`{frame: "at", at}` 或 `{frame: "after"}`。`clip` 为 `{start, duration, loops}`，`start` 是第一帧出现的歌曲时间 |
| `videoAction(frame, target, frameDuration, thresholds?)` | 解码好的帧该怎么处理（D154）：`{action: "show" \| "wait" \| "drop"}` 或 `{action: "seek", to}`；`thresholds` 为 `{seek_after}`，省略时为 0.5 秒 |
| `pluginLoadOrder(installed, apiVersion?)` | 启用的插件哪些能加载、按什么顺序（D155）：`{load, issues}`，`load` 为依赖在前的插件 ID，`issues` 说明其余插件为何不加载（`duplicate`、`api`、`ungranted`、`missing`、`conflict`、`unavailable`、`cycle`）；`installed` 为 `[{manifest, is_enabled, is_locked, grants}]`，`apiVersion` 省略时为本库的插件 API 版本 |
| `pluginUpdate(id, installed, releases, apiVersion?)` | 插件 `id` 的更新（D156）：`{update: "up_to_date"}`、`{update: "available", version, is_breaking, breaks}`、`{update: "locked", version}` 或 `{update: "needs_newer_api", version}`；`releases` 为 `[{version, api, is_withdrawn}]` |
| `embedOptions(attributes)` | 嵌入式播放器 `<urg-player>` 的选项（D158），见下方[网页嵌入](#网页嵌入)：`{options, warnings}`，没有 `src` 时 `options` 为 `null` |
| `directoryLayout(defaults, settings?, program?)` | 数据、缓存、录像和备份目录（D151），返回 `{directories, outside_program}`。`defaults` 为 `{directories, is_case_insensitive}`，`settings` 为 `{is_portable, directories}`，便携模式需要程序目录 `program`；便携模式缺少程序目录、路径不完整、两类共用目录或目录在缓存目录里时抛出错误 |
| `directoryMoves(old, new)` | 目录变化后要移动的 `{kind, from, to}` 列表（D151），不含缓存 |
| `resolveSkin(chart, preset?, packs, priority?)` | 每个皮肤组件的资源来源（D150），返回 `{组件: {source: "chart" \| "player" \| "default", pack?}}`。`chart` 是谱面自带资源的组件数组，`preset` 为 `{components: {组件: 资源包 ID}}`，`packs` 为 `{资源包 ID: {provides: [组件]}}`，`priority` 为 `{prefer, components}`，省略时谱面优先 |
| `skinPresetFor(assignments, chart?, playfield)` | 一张谱面在某种玩法下生效的预设名（D150），按谱面、玩法、全局的顺序查找，都没有时返回 `undefined` |
| `notePalette(style)` | 色盲友好的音符配色（D160），`style` 为 `ring` 或 `falling`，返回 `{kind: "#RRGGBB"}` |
| `checkNoteColors(palette, background)` | 检查音符配色（D160）：`[{problem: "low_contrast", kind, contrast}]`（与背景对比度低于 3:1）或 `[{problem: "too_similar", first, second, vision, difference}]`（某种色觉下色差低于 20，`vision` 为 `normal`、`protanopia`、`deuteranopia` 或 `tritanopia`） |
| `newFeedbackDraft(category, now)` | 新的私有反馈草稿 JSON（D149），`category` 为 `bug`、`feature`、`compatibility`、`translation` 或 `other`，`now` 为 Unix 毫秒时间 |
| `checkFeedback(draft)` | 草稿不能提交时抛出错误（D149）：标题为空或超过 120 个字符、正文超过 20000 个字符、附件超过 10 个或合计超过 200 MB |
| `setFeedbackAttachmentVisibility(draft, index, visibility, confirmed)` | 返回第 `index` 个附件改为 `public` 或 `private` 后的草稿 JSON（D149）；可能含个人信息的附件改为公开时，`confirmed` 不为 `true` 就抛出错误 |
| `publicFeedback(draft)` | 其他玩家可以看到的内容（D149），去掉私有附件；私有反馈返回 `undefined` |
| `previewReport(report, hidden?, removed?)` | 玩家导出或上传前预览的崩溃或诊断报告（D142）。`report` 为 `{id, kind, created_at, version, environment, stack, description, steps, log, upload}`，`kind` 为 `crash` 或 `diagnostic`，`log` 是 `filterLog` 所用的日志条目，`upload` 为 `{state: "not_uploaded"}`、`{state: "uploaded", at, id}` 或 `{state: "failed", at, error}`。每段文字按 `redactLog` 脱敏，`hidden` 同 `redactLog`；`removed` 是要删去的部分，如 `[{"environment": "gpu"}, "stack", "description", "steps", {"log_entry": 3}, "log"]`。返回处理后的报告 JSON |
| `reportText(report)` | 报告的纯文本，用于导出或复制（D142） |
| `planFallbacks(device, choices)` | 按设备能力和玩家选择给出实际使用的设置（D141）。`device` 为 `{renderers, features, hardware_video, software_video, refresh_rates, audio_backends}`，渲染后端写作 `webgpu`、`webgl2`、`vulkan`、`metal`、`d3d12` 或 `opengl`，好的在前；`choices` 为 `{renderer, compatibility_mode, features: [{name, is_demanding}], refresh_rate, audio_backend, background_video, has_still_background}`，缺省的项按默认处理。返回 `{renderer, features, refresh_rate, audio_backend, video, measures}`，`video` 为 `hardware`、`software`、`still_background` 或 `none`，`measures` 为 `{area, wanted, used, reason}` 数组，`reason` 为 `unavailable` 或 `compatibility_mode` |
| `qualityPreset(name)` | 画质预设 `low`、`medium`、`high` 或 `ultra` 的设置（D147），返回 `{render_scale, anti_aliasing, texture_filtering, particles, effects, video, blur, shadows, transparency}`；`anti_aliasing` 为 `"off"`、`"fxaa"` 或 `{msaa: n}`，`texture_filtering` 为 `"linear"`、`"trilinear"` 或 `{anisotropic: n}`，粒子等为 `off`、`low`、`medium` 或 `high` |
| `accessibility(settings)` | 无障碍设置（D161）：`{effects, problems}`。`settings` 为 `{comfort: {reduce_stimulation, exceptions}, display: {...}, haptics: {strength, duration_ms, on}, operation: {one_handed, hand, hold_to_repeat, repeat_delay_ms, repeat_interval_ms}}`，各部分可省略，`operation` 为操作辅助（D164）；`effects` 给出 `flashes`、`color_changes`、`camera_shake`、`particles`、`animations` 是否显示，`problems` 列出超出范围的 `text_scale`、`background_brightness`、`vibration_strength`、`vibration_length`、`repeat_delay` 或 `repeat_interval` |
| `chooseLanguage(chosen, preferred, available)` | 界面语言（D162）：`{language, fallbacks}`。`chosen` 是玩家选择的语言，可省略；`preferred` 是系统偏好语言（如 `navigator.languages`）的 JSON 数组，`available` 是已有译本标签的 JSON 数组；`fallbacks` 是缺少翻译时依次使用的语言 |
| `matchQualityPreset(quality)` | 画质设置属于哪一档，都不符合时为 `custom`（D147） |
| `frameCap(caps, screen)` | 某个场景的帧率上限（D147）。`caps` 为 `{global, menu, library, preview, play, editor}`，每项为 `{limit: fps}` 或 `"unlimited"`，场景项可省略；返回帧率，不限时返回 `undefined` |
| `presentMode(vsync, supported)` | 垂直同步选择 `on`、`off`、`adaptive` 或 `fast` 对应的呈现模式（D147），`supported` 为设备支持的 `fifo`、`fifo_relaxed`、`immediate`、`mailbox` 数组，不支持时按规则回退 |
| `respondToLeaving(scene, away, settings?)` | 玩家离开时怎么做（D143）。`scene` 为 `menu`、`preview`、`play`、`practice` 或 `editor`，`away` 为 `focus_lost`、`minimized`、`background` 或 `locked`；`settings` 为 `{on_focus_lost, on_minimized, on_background, on_locked, frame_rate, preview_keeps_playing}`，缺省的项按默认（都算离开、后台 10 帧、预览暂停）。返回 `{pause, keep_practice_range, save_project, rendering, resumes_on_return, resync}`，`rendering` 为 `{mode: "unchanged"}`、`{mode: "limit", frame_rate}` 或 `{mode: "stopped"}` |
| `respondToInterruption(scene, interruption)` | 来电（`call`）或音频设备断开（`audio_device_lost`）时怎么做（D143），返回值同上 |
| `networkDecision(purpose, settings?)` | 联网请求能否发出（D146）。`purpose` 为 `statistics`、`update_check`、`background_download`、`cloud_sync`、`score_upload`、`download`（玩家刚要求的操作）或 `web_module`；`settings` 为 `{is_offline, allows_optional}`，不给时不离线、允许非必要功能。返回 `{decision: "allowed"}`、`{decision: "blocked", reason}`（`offline_mode` 或 `optional_off`）或 `{decision: "ask_to_go_online"}` |
| `new History(saved?)` | 游玩历史（`urg_gameplay::history`，D127）。每条记录为 `{played_at, chart, playfield, system, score, full_combo, all_perfect, cleared, mods, source}`，`played_at` 为 Unix 毫秒，`chart` 为改动前谱面的内容哈希，`playfield` 为 `ring` 或 `lines`，`system` 为 `achievement` 或 `million`，`cleared` 是宿主判断的是否通关（D128），`mods` 同 `checkMods`。`add(record)` 按时间插入，`count` 为记录数，`list(filter)` 按 `{chart, playfield, no_mods, with_mods, best_only}` 筛选，`best(chart, playfield, system)` 返回个人最佳或 `undefined`，`toJson()` 供保存。JSON 不对时抛出异常 |
| `History.importMajdataPlay(backup, matches, localOffsetMinutes)` | 读取 MajdataPlay 成绩备份（`urg_gameplay::migrate`，D169），不直接加入历史：`{scores, skipped}`，`scores` 每项为 `{record, plays, dx_score}`，可逐条 `add`；`skipped` 每项为 `{hash, reason}`，`reason` 为 `legacy`（旧版备份，需在新版 MajdataPlay 中重新导出）、`unmatched`、`not_played`、`unreadable` 或 `duplicate`。`matches` 为 MajdataPlay 难度哈希（不含 `falling:` 前缀）到 URG 内容哈希的 JSON 对象，`localOffsetMinutes` 是没有写时区的时间所用的 UTC 偏移 |
| `History.planResults(record, settings, hasReplay, hasVideo)` | 结算时如何处理刚结束的一局（`urg_gameplay::results`，D163），在加入历史之前调用：`{is_new_best, score, replay, video}`，后三项为 `{choice: "save"}`、`{choice: "skip"}` 或 `{choice: "ask", suggested}`。`settings` 为 `{score, replay, video}`，各项可省略：`score` 为 `always`（默认）、`ask_with_easier_mods` 或 `only_counting`；`replay` 和 `video` 为 `ask`（默认）、`always`、`always_for_highlights` 或 `never` |
| `History.summary(chart, playfield, system)` | 谱面详情页显示的历史成绩（`urg_gameplay::progress`，D174），返回 `{plays, best, recent, progress, first_clear_at, first_full_combo_at, first_all_perfect_at}`：所有游玩都计入次数，`recent` 为最近 10 局（新的在前），`progress` 为计入个人最佳的每一局的 `{played_at, score, best, is_new_best}`，用于画进步曲线；三个 `first_*_at` 为首次通过、首次 FC 和首次 AP 的时间。玩法或计分体系不对时抛出异常 |
| `new Pacer(pace)` | 练习时自动变速（`urg_gameplay::practice::Pacer`，D109）。`pace` 为 JSON `{"start", "target", "step", "slowest", "passes"}`：起始倍率、目标倍率、每次变化的步长、失败时最低降到的倍率，以及连续通过多少次提速、在目标倍率下通过多少次算完成（0 按 1 计）。`pass()` 记一次通过，返回 `same`、`faster` 或 `reached`；`fail()` 记一次失败，返回 `slower` 或 `same`（已是最慢倍率）；`rate` 和 `streak` 是属性。倍率或步长不是大于 0 的有限数、或不满足最慢 ≤ 起始 ≤ 目标时抛出异常 |
| `chart.keyJudge(rate, chartId?, zones?, noteZones?, windows?)` | 判定线谱面的全屏按键判定（`urg_gameplay::falling::KeyJudge`，D81），`rate` 是播放倍率。`windows` 把 Perfect、Good 和 Bad 窗口放宽或收紧为原来的这么多倍（默认 1，D107），按住 Hold 时允许松开的时间不变；不是大于 0 的有限数时抛出异常。传入 `zones`（1～16）时为分区模式（D91）：屏幕从左到右等分成 `zones` 个区域，用 `pressZone(zone, at)`、`releaseZone(zone, at)` 和 `holdZoneKeys(at, counts)` 指明按键所属的区域（从 0 起），`zoneCount` 是区域数，`zones()` 返回每个判定音符所属区域的 JSON 数组 `[{"id", "zone"}]`，任意区域的音符 `zone` 为 `null`。传入 `noteZones`（同样形状的 JSON，例如 `conversion.sourceKeys()` 的结果）时按它指定区域（D92）：未列出或 `zone` 为 `null` 的音符由任意区域的键演奏，未传 `zones` 时区域数为最大区域号加一；格式错误或区域号超出区域数时抛出异常；`press`、`release` 和 `holdKeys` 作用于 0 号区域。`press(at)` 和 `release(at)` 传入按键发生时的歌曲秒数，需按时间顺序；`holdKeys(at, count)` 在暂停后回到暂停点时设置按住的键数（D89），按住的键不算新按下；`advance(now)` 结算 `now` 之前发生的事，可每帧调用；`finish()` 结算整张谱面。`judgments(from)` 返回第 `from` 条起的判定 JSON 数组 `[{"id", "line", "grade", "at", "offset"}]`，`grade` 为 `perfect`、`good`、`bad` 或 `miss`，传入上次的 `judgedCount` 即只取新增的判定；`score()` 返回 JSON `{"score", "accuracy", "combo", "max_combo", "perfect", "good", "bad", "miss", "early", "late"}`；`noteCount`、`judgedCount` 和 `keysDown` 是属性。没有判定线的谱面（圆环式谱面需先 `convert("lines")`）、无效倍率和早于已结算时刻的输入抛出异常。判定会保留它接受的每个输入（D93）：`inputs()` 返回 JSON 数组，元素为 `{"kind": "press", "key", "at"}`、`{"kind": "release", "key", "at"}` 或 `{"kind": "resume", "at", "held"}`，`key` 是区域号，`held` 按按住的键数重复列出区域号（每个区域最多计 256 个键）；`replay(inputs)` 把这样的 JSON 依次交给判定，用于重放或换一套规则重新判定，格式错误或某个输入被拒绝时抛出异常，异常信息写明第几个输入。`autoInputs()` 返回同样形状的自动演示输入（D94），交给同一谱面的新判定的 `replay` 即为自动演示。`challenge(conditions)` 用到目前为止的判定检查挑战失败条件（`urg_gameplay::challenge`，D102），`conditions` 为 JSON 数组，元素为 `{"kind": "no_miss"}`（出现 Miss 即失败）、`{"kind": "no_combo_break"}`（断连即失败）、`{"kind": "at_least", "tier"}`（低于 `tier` 即失败，`tier` 为 `critical`、`perfect`、`great`、`good`、`bad` 或 `miss`）、`{"kind": "max_misses", "count"}`（断连超过 `count` 次失败）或 `{"kind": "life", "start"?, "max"?, "changes"?}`（生命值归零失败，省略的字段取默认值：开局与上限 100，按上述六档依次 +1、+1、0、−2、−5、−10），返回 `{"failure", "judged", "misses", "life"}`，`failure` 为 `null` 或 `{"condition", "judgment", "at"}`（最先失败的条件序号、使其失败的判定序号和歌曲秒数），没有生命条件时 `life` 为 `null`；JSON 格式错误时抛出异常。`goals(goals)` 检查结束时的目标（D112），`goals` 为 JSON 数组，元素为 `{"kind": "full_combo"}`、`{"kind": "all_perfect"}`（都不低于 Perfect）、`{"kind": "all_critical"}`（都为 Critical，判定线谱面只有空判定满足）或 `{"kind": "score", "at_least"}`（判定线谱面比较 1000000 分制的分数，圆环式比较达成率百分数，评级和个人最佳都写成分数下限），返回同样长度的布尔数组，应在结束后调用；JSON 格式错误时抛出异常。`slideGrade(points)` 按原谱给一条星星路径评级（D116），`points` 为转换得到的 Drag ID 的 JSON 数组（如 `conversion.slidePoints()` 的 `points`），返回 `ringJudge` 的评价名称，按命中位置和命中比例各评一次取较好者，Miss 以外的 Drag 算命中，所有点判定完之前返回 `undefined`，JSON 格式错误时抛出异常。`slideShare(points, endWeight?)` 按混合计分给出这条路径赢得原星星分数的比例（0～1，D117），每个 Drag 单独计连击，首尾权重为 `endWeight`（默认 1），其余为 1，Miss 以外算满分，所有点判定完之前返回 `undefined`。`sourceScore(source, plan, endWeight?)` 用 `conversion.scorePlan()` 把目前的判定按原谱 `source` 结算（D118），返回与 `ringJudge` 的 `score()` 相同的 JSON，另有 `unplayed`（没有生成已判定音符、未计入的原谱音符、星星头和路径数）；不传 `endWeight` 时按原谱计分，每个原谱音符计一次，传入时按混合计分，Drag 各自计连击并分配路径分数；Perfect、Good、Bad 分别换算为 Critical Perfect、Great、Good；计划 JSON 错误或原谱没有对应谱面时抛出异常。`achievementScore()` 把目前的判定换算为达成率（D119），返回与 `ringJudge` 的 `score()` 相同的 JSON，每个音符按 Tap 计，Perfect、Good、Bad 分别算 Critical Perfect、Great、Good。`pressOffsets()` 返回已击中的 Tap 和 Hold 头的偏差（秒，早为负），不含按住的键接到的 Drag 和 Flick，用于 `calibrateOffsets`（D113）。`mistakes(mistake, window, count)` 定位失误（`urg_gameplay::practice`，D104）：`mistake` 档位及更差的判定算作失误（档位名同上，判定线谱面没有 Critical 和 Great），返回 `{"latest", "stretches"}`，`latest` 为最近一次失误的歌曲秒数或 `null`，`stretches` 为 `window` 秒内至少有 `count` 次失误的密集段 `[{"start", "end", "mistakes"}]`，从段内第一次失误到最后一次，重叠的合并；未知档位名抛出异常 |
| `chart.ringJudge(rate, touch, slide, chartId?, mode?, buttons?, strictness?, windows?)` | 圆环式谱面的按键判定（`urg_gameplay::ring::KeyJudge`，D84）。`buttons` 为 `keys`（默认，原谱键位）或 `any`（全屏按键模式，任意键打最早的 Tap、Hold 和星星头，D90）。`touch` 为 `auto`、`any`（任意键）或 `keys`（按触摸区编号对应的键），`slide` 为 `auto`、`hold`（星星移动时按住任意键）或 `keys`（依次按下路径经过区域对应的键），两者都由玩家选择，没有默认值；`mode` 为 `modern`（默认）或 `classic`（经典判定，D88）。`strictness` 为 `normal`（默认）、`maji`、`gachi` 或 `gori`（严格判定预设，D101），判定窗口不变，更严格的等级把不保留的评价往下降。`windows` 把所有判定窗口放宽或收紧为原来的这么多倍（默认 1，D107），各档评价占窗口的比例不变，判定里的 `offset` 仍是实际偏差，不是大于 0 的有限数时抛出异常。`press(key, at)` 和 `release(key, at)` 的 `key` 为 1～8，其余用法与 `keyJudge` 相同；`isDown(key)` 查询按键状态，`holdKeys(at, keys)` 在暂停后回到暂停点时设置按住的键（如 `[1, 5]`，D89），`partCount` 是 Tap、Hold、Touch、Touch Hold、星星头和每条星星路径的总数。`judgments(from)` 返回 `[{"id", "part", "path", "kind", "grade", "timing", "at", "offset"}]`，`part` 为 `note`、`head` 或 `path`，`kind` 为 `tap`、`touch`、`hold`、`slide` 或 `break`，`grade` 为 `critical_perfect`、`perfect_2`、`perfect_3`、`great_1`、`great_2`、`great_3`、`good` 或 `miss`，`timing` 为 `fast`、`late` 或 `null`；`score()` 返回 `{"achievement", "achievement_left", "classic_achievement", "dx_score", "max_dx_score", "combo", "max_combo", "rank", "full_combo", "counts", "fast", "late"}`，`rank` 如 `sss_plus`、`aaa`、`d`，`full_combo` 为 `all_perfect_plus`、`all_perfect`、`full_combo_plus`、`full_combo` 或 `null`，`counts` 按评价名称计数；`millionScore()` 把同一局换算到百万分制（D119），返回与 `keyJudge` 的 `score()` 相同的 JSON，每个判定部分算一个音符，Critical Perfect 和 Perfect 为 Perfect，Great 和 Good 为 Good。没有圆环音符的谱面（判定线谱面需先 `convert("ring")`）、未知的输入方案、判定模式或严格等级、无效倍率、1～8 以外的键和早于已结算时刻的输入抛出异常。与 `keyJudge` 一样有 `inputs()` 和 `replay(inputs)`（D93），`key` 为 1～8，例如把现代规则下的输入交给 `mode` 为 `classic` 的判定即为按经典规则重新判定；`autoInputs()` 同样给出自动演示的输入，星星路径由 `slide` 方案处理（D94）；`challenge(conditions)`、`goals(goals)` 和 `mistakes(mistake, window, count)` 与 `keyJudge` 相同（D102、D112、D104） |
| `version()` | 库的版本号 |

## 网页嵌入

VISION 的[网页嵌入](../../VISION.md#网页嵌入)计划提供 Web Component `<urg-player>`（D158）。渲染器完成前组件本身还不能使用，`embed` 模块先确定它读取的属性：

| 属性 | 含义 |
| --- | --- |
| `src` | 谱面文件或谱面包的地址，唯一必填的属性 |
| `chart` | 谱面包中的谱面 ID，省略时为第一张 |
| `gameplay` | 显示的玩法，如 `ring` 或 `falling`，省略时为原谱玩法 |
| `mode` | `demo`（默认，自动演示）或 `play`（访客自己游玩，显示判定，成绩不保存） |
| `start`、`end` | 播放的起止时间（秒），`end` 必须晚于 `start` |
| `rate` | 播放倍率，0.25～4，默认 1 |
| `autoplay`、`muted`、`loop`、`controls` | 布尔属性，与 `<video>` 相同：出现即为开启，不论取值 |

属性名不区分大小写。读不出的值和未知的属性被忽略并各给出一条 `warning`，播放器照常显示；`data-*`、`aria-*` 和 `class`、`id` 等全局属性交给浏览器处理。

## Web Worker 示例

[`crates/wasm/examples/worker`](../../crates/wasm/examples/worker/README.md) 是一个静态网页示例：页面把谱面、可选的资源文件和转换设置发给 Web Worker，Worker 读取、转换、写出后把文件和报告传回，大谱面转换时页面不会卡住。请求和应答都是可以用 `postMessage` 复制的普通对象，格式写在 `convert.mjs` 开头；`to` 为 `urc-archive` 时写出 `.urc`，`keepSource` 对应 `exportWithSource`。`convert.mjs` 在用完后释放 `wasm-bindgen` 生成的对象，长时间运行的 Worker 不会累积占用 WebAssembly 内存。CI 的冒烟测试在 Node.js 中直接调用 `convert.mjs`，网页本身暂时没有浏览器中的自动测试。

## Rust 接口

在非 WebAssembly 目标上，同样的功能以普通 Rust 接口 `urg_wasm::Chart` 提供，JavaScript 层只是它的薄封装。单元测试在本机运行这套接口，Node.js 冒烟测试检查生成的 JavaScript 绑定。

## 暂缓

- 生成并发布 npm 包、TypeScript 类型说明。`wasm-bindgen` 已生成 `.d.ts`，打包方式随 JavaScript SDK 确定。
- 网页示例在浏览器中的自动测试。
