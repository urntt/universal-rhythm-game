// Conversion owns a separate worker. A cancelled job can never dispose the live player.
import { logEvent } from "./journal.mjs";
import { Client, cancelSelection, selectChart } from "./client.mjs";
import { example } from "./library.mjs";
import { explanations } from "./messages.mjs";
import { blockingResource, conversion, describe, entryName, fileSize, safeTitle, validLaneWidth } from "./model.mjs";
import { diagnostics, outcome, unpacked } from "./results.mjs";
import { $, button, choice, download, el, notice, report, row, t, toggle } from "./ui.mjs";

const formats = [
    ["pez", "PEZ"], ["adx", "ADX"], ["urc-archive", "URC"], ["urc", "urc.json"],
    ["rpe", "RPE"], ["pec", "PEC"], ["pbc", "PBC"], ["pgr", "Phigros JSON"],
    ["simai", "Simai / MajSimai"], ["ma2", "MA2"],
];
const suffix = {
    "urc-archive": "urc", urc: "urc.json", rpe: "rpe.json", pgr: "pgr.json", simai: "txt",
};
let host;
let open;
let worker;
let source;
let checked;
let failedLevel;
let selection;
let options;
let result;
let extracted;
let busy;
let failure;
let returnFocus;

export function rememberPreview(file, trigger) {
    // A result is immutable until it is invalidated. Identical labels and
    // chart IDs can occur in both playfields of the same timing report.
    returnFocus = file === result?.file && trigger === document.activeElement ? trigger?.id : undefined;
}

function invalidate() {
    if (extracted) {
        const owner = worker;
        owner.call("closeArchive", { archive: extracted.archive }).catch((error) => {
            if (owner === worker) report(error);
        });
    }
    result = extracted = failure = returnFocus = undefined;
    // Numeric editing retains focus and defers the full redraw until a valid option is committed.
    for (const id of ["converted", "extracted", "job-state"]) $(id)?.remove();
}

function focus(id) {
    if ($("convert").hidden) return;
    const node = $(id);
    if (!node) return;
    if (!node.matches("button")) node.tabIndex = -1;
    node.focus({ preventScroll: true, focusVisible: true });
    node.scrollIntoView({ block: "nearest" });
}

function repaint() {
    if (!$("convert").hidden) render(host, open);
}

function run(label, work, destination) {
    if (busy) return;
    const job = { label };
    busy = job;
    job.done = perform(work, destination);
    return job.done;
}

async function perform(work, destination) {
    failure = undefined;
    repaint();
    const previous = document.activeElement;
    try {
        await work();
    } catch (error) {
        failure = error;
        logEvent("conversionFailed");
    } finally {
        busy = undefined;
        repaint();
        // The disabled form may lose focus. Leave a new selection in the
        // header or a dialog alone if the user moved on during the job.
        if (document.activeElement === previous || document.activeElement === document.body) {
            focus(failure ? "job-state" : destination);
        }
    }
}

function initial(info, id) {
    const first = info.charts.find((item) => item.id === id) ?? info.charts[0];
    return {
        to: first?.ring ? "pez" : "adx", strategy: "best_effort", encoding: "rpe",
        field: "", all: false, chart: first?.id, keep: false, rules: {},
    };
}

export function load(input, prefs = {}) {
    const from = location.hash;
    return selectChart(input, async (next, signal) => {
        // A drop can arrive through the header while the form is inert. Do not discard a newer selection.
        if (busy) await busy.done;
        if (signal.aborted || location.hash !== from) return;
        source = next;
        selection = { format: next.format, level: next.level, restore: false, ...prefs };
        invalidate();
        checked = failedLevel = undefined;
        worker?.dispose();
        worker = new Client();
        await run(t("正在校验…", "Validating…"), async () => {
            const reply = await worker.call("inspect", { files: next.files, ...selection, recoverLevels: true });
            if (reply.failedLevel) {
                failedLevel = reply.failedLevel;
                throw Error(reply.message);
            }
            checked = reply;
            const id = next === host.source ? host.info.id : next.id;
            options = initial(checked.info, id);
        }, "checked");
    });
}

function close() {
    cancelSelection();
    worker?.dispose();
    source = checked = failedLevel = result = extracted = failure = worker = returnFocus = undefined;
    repaint();
}

function change(key, value, fields = options) {
    cancelSelection();
    // Match the desktop form. Reset both target-specific rule sets without changing the export selection.
    if (key === "strategy" && options.strategy !== value) options.rules = {};
    fields[key] = value;
    invalidate();
    const control = document.activeElement;
    const label = control.closest("label")?.querySelector("span")?.textContent;
    repaint();
    if (!label) return;
    for (const row of $("convert").querySelectorAll("label")) {
        if (row.querySelector("span")?.textContent === label) row.querySelector("input, select")?.focus();
    }
}

function select(key, label, choices, fields = options) {
    return choice(label, choices, fields[key] ?? "", (v) => change(key, v, fields));
}

function checkWidth(input) {
    const valid = !input.value || validLaneWidth(input.value);
    const error = $("laneWidthError");
    error.hidden = valid;
    input.setAttribute("aria-invalid", String(!valid));
    if (valid) input.removeAttribute("aria-describedby");
    else input.setAttribute("aria-describedby", error.id);
    return valid;
}

function extra(field, updateHint) {
    const box = el("details");
    box.id = "mappingDetails";
    box.open = options.expanded;
    box.append(el("summary", t("映射细节", "Mapping details")));
    const preset = ["", t("跟随策略", "Default")];
    const add = (key, label, ...choices) => box.append(select(key, label, [preset, ...choices], options.rules));
    if (field === "ring") {
        add("lanes", t("按键位置", "Lane source"), ["screen", t("画面", "Screen")], ["line", t("判定线", "Line")]);
        add("drags", "Drag", ["slide", "Slide"], ["tap", "Tap"]);
        add("flicks", "Flick", ["break_ex", "Break EX"], ["break", "Break"], ["ex", "EX"], ["tap", "Tap"]);
        // Number inputs expose an incomplete exponent as "", indistinguishable from Auto after a redraw.
        const width = el("input");
        width.id = "laneWidth";
        width.type = "text";
        width.inputMode = "decimal";
        width.autocomplete = "off";
        width.spellcheck = false;
        width.placeholder = t("自动", "Auto");
        width.value = options.rules.lane_width ?? "";
        const error = el("p", t(
            "轨道宽度必须大于零。留空时自动设置。",
            "Enter a positive lane width or leave it blank for Auto.",
        ), "job-state");
        error.id = "laneWidthError";
        error.setAttribute("role", "alert");
        error.hidden = true;
        width.oninput = () => {
            cancelSelection();
            options.rules.lane_width = width.value;
            updateHint();
            invalidate();
            if (!error.hidden) checkWidth(width);
        };
        box.append(row(t("轨道宽度", "Lane width"), width), error);
    } else {
        add("touches", "Touch", ["hover", t("悬停", "Hover")], ["line", t("落到判定线", "On the line")],
            ["converge", t("汇聚", "Converge")]);
        add("stars", t("星星", "Stars"), ["plain", t("静止", "Plain")], ["spin", t("旋转", "Spin")]);
        add("fireworks", t("烟花", "Fireworks"), ["none", t("省略", "None")], ["lines", t("彩虹线", "Rainbow lines")]);
        add("breaks", "Break", ["marker", t("标记", "Marker")], ["flick", "Flick"]);
        add("slide_flicks", t("Slide 转 Flick", "Slide flicks"),
            ["none", t("省略", "None")], ["head", t("起点", "Head")], ["end", t("终点", "End")]);
        // Gray fake mines are only for the preview (D828); an exported chart drops them or covers them (D830).
        add("mines", t("地雷", "Mines"), ["drop", t("省略", "Drop")], ["block", t("噪域", "Noise areas")]);
        box.append(el("p", t(
            "选“噪域”时，噪域只写进官方谱面和含 RPE 谱面的 Phira 谱面包。官方 Phira 会忽略噪域，地雷就等于省略；"
                + "支持噪域的版本里，碰到噪域不算 Miss，只是手指抬起前不再判定。",
            "With noise areas, they are written only to official charts and to Phira packages with an RPE chart. "
                + "Official Phira ignores them, so the mines are simply gone; in builds that read them, touching one "
                + "is not a miss, but the finger stops judging until it lifts.",
        ), "job-state"));
    }
    return box;
}

function execute() {
    cancelSelection();
    invalidate();
    const width = $("laneWidth");
    if (width && !checkWidth(width)) {
        width.closest("details").open = true;
        width.focus();
        return;
    }
    return run(t("正在写出并回读…", "Writing and checking…"), async () => {
        const plan = conversion({ ...options, ...options.rules });
        const { to, chart, target, options: rules, keepSource, pezFormat } = plan;
        const settings = { to, chart, field: target, options: rules, keep_source: keepSource, pez_format: pezFormat };
        logEvent("conversionStarted");
        const damaged = blockingResource(to, checked.read);
        if (damaged) {
            const hint = t(explanations[damaged.code], "Choose an intact package or add a replacement file.");
            throw Error(damaged.location.path + " · " + hint);
        }
        const output = await worker.call("write", { settings });
        const name = safeTitle(checked.info.title, source.name) + "." + (suffix[to] ?? to);
        logEvent("converted");
        result = { ...output, file: { name, format: output.format, files: [{ name, data: output.data }] } };
    }, "converted");
}

function configure() {
    // A change may rebuild the form before the details toggle event runs. Read the old panel directly,
    // but never inherit the panel from a different input on the first render.
    if (options.expanded === undefined) options.expanded = false;
    else options.expanded = $("mappingDetails")?.open ?? options.expanded;
    const column = el("section", undefined, "surface job");
    column.append(el("h2", t("输出", "Output")), select("to", t("格式", "Format"), formats));
    const format = describe(options.to, options.field);
    const charts = checked.info.charts.map((c) => [c.id, [c.name, c.level].filter(Boolean).join(" ") || c.id]);
    if (format.multiple && charts.length > 1) {
        column.append(toggle(t("全部难度", "All difficulties"), options.all, (v) => change("all", v)));
    }
    if (charts.length && !(format.multiple && options.all)) {
        column.append(select("chart", t("难度", "Difficulty"), charts));
    }
    if (format.native) {
        column.append(select("field", t("附加玩法", "Add playfield"), [
            ["", t("保留现有玩法", "Keep existing")], ["ring", t("圆环", "Ring")], ["lines", t("下落", "Falling")],
        ]));
    }
    if (options.to === "pez") {
        column.append(select("encoding", t("包内格式", "Inner format"),
            formats.filter(([key]) => ["rpe", "pec", "pgr", "pbc"].includes(key))));
    }
    if (format.target) {
        const strategy = select("strategy", t("转换策略", "Strategy"), [
            ["best_effort", t("尽力还原", "Best effort")], ["strict", t("严格", "Strict")],
            ["gameplay", t("玩法优先", "Gameplay")], ["presentation", t("演出优先", "Presentation")],
        ]);
        const input = strategy.querySelector("select");
        const hint = el("small", t("切换策略会重置全部映射细节。", "Changing the strategy resets all mapping details."));
        hint.id = "strategyHint";
        function updateHint() {
            hint.hidden = !Object.values(options.rules).some(Boolean);
            if (hint.hidden) input.removeAttribute("aria-describedby");
            else input.setAttribute("aria-describedby", hint.id);
        }
        column.append(strategy, extra(format.target, updateHint), hint);
        updateHint();
    }
    if (format.package) {
        column.append(toggle(t("附带转换前原谱", "Keep original chart"), options.keep, (v) => change("keep", v)));
    }
    const label = options.to === "urc-archive" ? t("打包并检查", "Pack and check") :
        t("转换并检查", "Convert and check");
    column.append(button(label, execute, "convert", "primary"));
    return column;
}

function unpack(file) {
    if (busy) return;
    cancelSelection();
    extracted = undefined;
    return run(t("正在解包…", "Unpacking…"), async () => {
        const checked = await worker.call("unpack", { data: file.files[0].data });
        extracted = { name: file.name, ...checked };
    }, "extracted");
}

// Preserve the expanded list and keyboard focus. A new input or changed option retires pending downloads.
async function saveEntry(list, name) {
    if (list !== extracted || list.saving || busy) return;
    list.saving = true;
    const dismiss = notice(t("正在准备下载…", "Preparing download…"));
    try {
        const file = await worker.call("archiveFile", { archive: list.archive, name });
        if (list === extracted) download(entryName(name), file);
    } catch (error) {
        if (list === extracted) {
            throw Error(t("无法保存文件。请重新解包后重试。", "Could not save the file. Unpack it again and retry. "),
                { cause: error });
        }
    } finally {
        list.saving = false;
        dismiss();
    }
}

function restoration(status) {
    if (status === "restored") return t("已恢复包内原谱。", "Restored the embedded original.");
    if (status === "outdated") {
        return t("原谱与成品不符，已读取成品。", "Original does not match. Using the exported chart.");
    }
    if (status === "invalid") {
        return t("包内原谱无效，已读取成品。", "Invalid embedded original. Using the exported chart.");
    }
    return t("未找到可读原谱，已读取成品。", "No readable original found. Using the exported chart.");
}

function inputPanel() {
    const column = el("section", undefined, "surface job");
    column.id = "checked";
    column.append(el("h2", t("输入", "Input")));
    const { info, read, validation, missing, credits } = checked ?? {};
    const size = source.files.reduce((sum, f) => sum + f.data.length, 0);
    const caption = el("strong", info?.title || source.name);
    column.append(caption, el("p", [source.name, fileSize(size), info?.artist].filter(Boolean).join(" · ")));
    const reload = (changes) => load(source, { ...selection, ...changes });
    const names = formats.filter(([id]) => id !== "urc-archive").map(([id, name]) => [id, id === "urc" ? "URC" : name]);
    column.append(choice(t("输入格式", "Source format"), [
        ["", t("自动识别", "Auto-detect")], ...names,
    ], selection.format ?? "", (v) => load(source, { format: v || undefined, level: undefined })));
    const folders = info?.package_levels ?? failedLevel?.levels;
    if (folders?.length > 1) {
        const selected = info?.package_level ?? failedLevel?.root;
        const levels = folders.map((name) => [name === "." ? "" : name, name || "."]);
        column.append(choice(t("曲目目录", "Level folder"), levels, selected === "." ? "" : selected,
            (level) => reload({ level })));
    }
    if (selection.restore || ["pez", "adx"].includes(info?.source_format ?? selection.format)) {
        column.append(toggle(t("恢复包内原谱", "Restore embedded original"), selection.restore,
            (restore) => reload({ restore })));
        if (selection.restore && checked) {
            const status = el("p", restoration(checked.restoration));
            status.setAttribute("role", "status");
            column.append(status);
        }
    }
    if (info) {
        const issues = [...read, ...validation];
        const problems = issues.filter((issue) => issue.severity === "error").length;
        const count = (n, single, plural = single + "s") => n + " " + (n === 1 ? single : plural);
        column.append(el("p", t(
            `${info.charts.length} 个难度 · ${problems} 个错误 · 缺少 ${missing.length} 个资源`,
            [
                count(info.charts.length, "difficulty", "difficulties"),
                count(problems, "error"),
                count(missing.length, "missing resource"),
            ].join(" · "),
        )));
        if (missing.length) column.append(el("p", missing.map((r) => r.path).join(", ")));
        if (issues.length) column.append(diagnostics(t("读取和校验", "Reading and validation"), issues));
        if (credits) {
            const note = el("details");
            note.append(el("summary", t("署名与授权", "Credits and licenses")), el("pre", credits));
            column.append(note);
        }
    }
    const actions = el("div", undefined, "row");
    actions.append(button(t("重新校验", "Validate"), () => reload({})));
    if (source.files[0].data[0] === 80 && source.files[0].data[1] === 75) {
        actions.append(button(t("解包", "Unpack"), () => unpack(source), "folder", "secondary"));
    }
    actions.append(button(t("移除", "Remove"), close, "close"));
    column.append(actions);
    return column;
}

export function render(player, launch) {
    host = player;
    open = launch;
    const root = $("convert");
    const title = el("h1", t("谱面转换", "Chart converter"));
    const bar = el("div", undefined, "row sources");
    if (player.source && source !== player.source) {
        bar.append(button(t("使用正在预览的谱面", "Use current chart"), () => load(player.source), "disc", "secondary"));
    }
    bar.append(button(t("选择谱面和资源", "Choose chart and media"), () => $("open").click(), "folder", "secondary"));
    for (const type of ["adx", "pez"]) {
        // Styled like the other sources, so the samples read as choices rather than captions (D803).
        const sample = () => load((signal) => example(type, signal));
        bar.append(button("Unary · " + type.toUpperCase(), sample, "", "secondary"));
    }
    const work = el("div", undefined, "exchange");
    if (source) work.append(inputPanel());
    if (checked) work.append(configure());
    if (!source) {
        const empty = el("section", undefined, "surface no-source");
        empty.append(el("h2", t("拖入谱面或谱包", "Drop a chart or package here")), el("p", t(
            "可一起选中配套音乐、曲绘和视频。读取、校验和转换均在本机完成。",
            "Select matching music, artwork and video together. Validation and conversion stay on this device.",
        )));
        work.append(empty);
    }
    if (result) work.append(outcome(result, open, unpack));
    if (extracted) work.append(unpacked(extracted, saveEntry));
    for (const node of [bar, work]) node.inert = Boolean(busy);
    root.replaceChildren(title, bar);
    if (busy || failure) {
        const code = failure?.strictCode;
        const hint = code && Object.hasOwn(explanations, code) && t(explanations[code], "");
        const reason = hint ? hint + " " + failure.message : failure?.message;
        const status = el("p", busy?.label ?? t("操作未完成。", "Could not finish. ") + reason, "job-state");
        status.id = "job-state";
        status.setAttribute("role", busy ? "status" : "alert");
        root.append(status);
    }
    root.append(work);
    if (returnFocus) {
        focus(returnFocus);
        returnFocus = undefined;
    }
}
