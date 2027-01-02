import { client, frameQueue } from "./client.mjs";
import { EXTENSIONS } from "./convert.mjs";
import { createMessages } from "./messages.mjs";
import { explanations } from "./pkg/explanations.mjs";
import { bytesFromBase64, checkFor, conversion, describe, fileSize, safeTitle } from "./model.mjs";
import { createPlayer } from "./player.mjs";
import { createReport, showCheck } from "./report.mjs";

const $ = (id) => document.getElementById(id);
const form = $("form");
const include = (id) => $(id)?.textContent.trim();
const embedded = include("workerSource");
const script = embedded ? URL.createObjectURL(new Blob([embedded], { type: "text/javascript" })) : "./worker.mjs";
// A file: page has an opaque origin. Chromium can reject even an empty module worker
// at a blob:null URL. The embedded script loads its data URL modules dynamically.
const worker = client(() => embedded ? new Worker(script) : new Worker(script, { type: "module" }), lostPreview);
const samples = document.querySelectorAll("[data-sample]");
const urls = new Map();

let english = false;
const t = (zh, en) => english ? en : zh;
const { explanation, problem } = createMessages(explanations);
const report = createReport($, t, explanation);
const frames = frameQueue(
    (request) => worker.run("frame", request),
    (data) => {
        picture("left", data.left);
        if (output) picture("right", data.right);
    },
    (error) => picture("left", { error: error.message }),
);
const player = createPlayer({
    $, t, render: draw,
    music: () => worker.run("music", { chart: $("difficulty").value }),
});

let file, sample, opened, output;
let sourceStats = {};
const stats = () => sourceStats[$("from").value];
const check = () => checkFor(output?.readback, $("from").value);
let media = [];
let phase = "";
let issue;
let generation = 0;
let demoFiles;
const selected = () => opened?.info.charts.find((chart) => chart.id === $("difficulty").value);
const fieldName = (field) => field === "ring" ? t("圆环式", "Ring") : t("判定线式", "Lines");
const format = () => describe($("to").value, form.elements.field.value);

function release(id) {
    if (!urls.has(id)) return;
    URL.revokeObjectURL(urls.get(id));
    urls.delete(id);
}

function url(id, body, type) {
    const value = URL.createObjectURL(new Blob([body], { type }));
    release(id);
    urls.set(id, value);
    return value;
}

function download(id, name, contents, type) {
    const link = $(id);
    link.href = url(id, contents, type);
    link.download = name;
    link.title = name;
    link.hidden = false;
}

function picture(side, data) {
    const image = $(side + "Image");
    const message = $(side + "Message");
    const label = $(side + "Name");
    label.dataset.field = data?.field ?? "";
    label.textContent = data?.field ? fieldName(data.field) : "";
    image.hidden = !data?.svg;
    message.hidden = !image.hidden;
    if (data?.svg) {
        image.src = url(side, data.svg, "image/svg+xml");
    } else {
        release(side);
        image.removeAttribute("src");
        message.textContent = data?.error || placeholder(side);
    }
}

function placeholder(side) {
    return side === "left" ? t("导入谱面以预览", "Open a chart")
        : t("转换后在此对照", "Convert to compare");
}

function view() {
    return output?.readback?.ok ? $("view").value : "conversion";
}

function draw(at) {
    if (!selected() || !worker.hasChart) return;
    frames.seek({ at, from: $("from").value, chart: $("difficulty").value, view: view() });
}

function labelViews() {
    const mode = view();
    const dual = selected()?.ring && selected()?.lines;
    $("fromRow").hidden = !dual || (mode === "encoding" && !output?.readback?.timings);
    $("viewRow").hidden = !output?.readback?.ok;
    $("previewHint").hidden = !$("viewRow").hidden;
    const before = t("写出前", "Before encoding");
    const left = mode === "encoding" ? before : t("原谱", "Source");
    const right = mode === "conversion" ? before : t("成品", "Export");
    for (const [side, title] of Object.entries({ left, right })) {
        $(side + "Title").textContent = title;
        $(side + "Image").alt = title + t("画面", " frame");
    }
}

function updateView(at) {
    frames.reset();
    picture("left");
    picture("right");
    labelViews();
    if (at === undefined) {
        draw(player.position());
    } else {
        player.pause();
        player.seek(at);
    }
}

function jump(at) {
    $("view").value = "encoding";
    updateView(at);
    $("seek").focus({ preventScroll: true });
    $("left").scrollIntoView({ block: "nearest" });
}

function clearResult() {
    frames.reset();
    for (const id of ["download", "htmlReport", "jsonReport"]) {
        release(id);
        $(id).hidden = true;
        $(id).removeAttribute("href");
        $(id).removeAttribute("download");
    }
    const changedLeft = view() === "encoding";
    output = undefined;
    player.timeline(stats());
    if (changedLeft) {
        picture("left");
        draw(player.position());
    }
    picture("right");
    report.set(opened);
}

function clearChart() {
    opened = undefined;
    sourceStats = {};
    $("difficulty").replaceChildren();
    $("fromRow").hidden = true;
    player.load();
    clearResult();
    picture("left");
}

function updateOptions() {
    const { native, multiple, target, package: packaged } = format();
    const charts = opened?.info.charts ?? [];
    const all = multiple && form.elements.all.checked;
    $("encodingRow").hidden = $("to").value !== "pez";
    $("fieldRow").hidden = !native;
    $("strategyRow").hidden = $("custom").hidden = !target;
    $("linesRules").hidden = target !== "lines";
    $("ringRules").hidden = target !== "ring";
    $("allRow").hidden = !multiple || charts.length < 2;
    $("keepRow").hidden = !packaged;
    form.elements.lane_width.disabled = Boolean(phase) || target !== "ring";
    $("scope").hidden = !charts.length;
    const lines = [];
    if (charts.length > 1) {
        lines.push(all
            ? t("导出全部难度。", "All difficulties will be exported.")
            : t("仅导出所选难度。", "Only the selected difficulty will be exported."));
    }
    const affected = all ? charts : charts.filter((chart) => chart.id === $("difficulty").value);
    if (target && affected.length && affected.every((chart) => chart[target])) {
        lines.push(t("沿用已有玩法，映射选项不生效。", "The target playfield exists. Mapping options have no effect."));
    }
    if (packaged && form.elements.keep.checked) {
        lines.push(t("分享前请复核包内原谱。", "Review the embedded original before sharing."));
    }
    $("scope").textContent = lines.join(" ");
    $("scope").hidden = !lines.length;
}

function updateFiles() {
    $("filename").textContent = file?.name || t("拖入谱面或资源包", "Drop a chart or package");
    $("filename").title = file?.name ?? "";
    $("filesize").textContent = file
        ? fileSize(file.size) + t(" · 拖入文件以替换", " · Drop to replace")
        : "Simai, RPE, URC, PEZ, ADX…";
    for (const button of samples) button.setAttribute("aria-pressed", String(button.dataset.sample === sample));
    $("demoLabel").hidden = !sample;
    $("clearMedia").hidden = !media.length;
    const paths = opened ? new Set(opened.info.resources.map((item) => item.path)) : media.map((item) => item.name);
    $("resources").replaceChildren();
    const present = new Set(opened?.files);
    for (const path of paths) {
        const item = document.createElement("li");
        const missing = opened && !present.has(path);
        item.textContent = missing ? t("缺少 ", "Missing ") + path : path;
        if (missing) item.className = "missing";
        $("resources").append(item);
    }
}

function refresh() {
    const chart = selected();
    $("title").textContent = opened?.info.title || file?.name || t("选择谱面", "Choose a chart");
    const field = chart?.ring && chart?.lines ? fieldName($("from").value) + " " : "";
    $("meta").textContent = chart ? [
        opened.info.source_format.toUpperCase(),
        opened.info.artist,
        chart.bpm_min === chart.bpm_max ? chart.bpm_min + " BPM" : chart.bpm_min + "–" + chart.bpm_max + " BPM",
        stats() && field + stats().count + t(" 个音符", " notes"),
    ].filter(Boolean).join("   ·   ") : t("支持单文件和资源包", "Chart files and packages");
    $("version").textContent = opened?.version ?? "WebAssembly";
    $("message").hidden = !phase && !issue;
    $("message").classList.toggle("error", Boolean(issue));
    $("cancel").hidden = !phase;
    const rejectedDrop = issue?.action === "drop";
    $("retry").hidden = !issue || (!file && !rejectedDrop);
    $("retry").textContent = rejectedDrop ? t("重新选择谱面", "Choose a chart") : t("重试", "Retry");
    const busy = phase === "write" ? t("正在转换…", "Converting…") : t("正在读取…", "Loading…");
    $("status").textContent = issue ? problem(issue, t) : busy;
    for (const control of document.querySelectorAll("aside button, aside input, aside select")) {
        control.disabled = Boolean(phase);
    }
    $("convert").disabled = Boolean(phase) || !opened;
    $("addMedia").disabled = Boolean(phase) || !file;
    $("difficulty").disabled = Boolean(phase) || !chart;
    $("from").disabled = Boolean(phase);
    if (output) $("downloadText").textContent = t("下载 ", "Download ") + output.label;
    labelViews();
    const current = check();
    showCheck($, t, current, jump);
    $("checkField").textContent = current?.ok ? fieldName(current.field) : "";
    updateFiles();
    updateOptions();
}

function localize() {
    document.documentElement.lang = english ? "en" : "zh-Hans";
    for (const node of document.querySelectorAll("[data-en]")) {
        node.dataset.zh ??= node.textContent.trim();
        node.textContent = t(node.dataset.zh, node.dataset.en);
    }
    $("language").textContent = t("English", "中文");
    $("language").lang = t("en", "zh-Hans");
    $("zhHelp").hidden = english;
    $("enHelp").hidden = !english;
    $("closeHelp").setAttribute("aria-label", t("关闭", "Close"));
    for (const side of ["left", "right"]) {
        const label = $(side + "Name");
        const field = label.dataset.field;
        if (field) label.textContent = fieldName(field);
        else $(side + "Message").textContent = placeholder(side);
    }
    player.labels();
    report.refresh();
    refresh();
}

// A cancelled read may still finish its File.arrayBuffer() promise. Never send these bytes to a replacement worker.
function begin(action) {
    if (phase) worker.close();
    phase = action;
    issue = undefined;
    player.pause();
    return ++generation;
}

function finish(id, error, action = phase) {
    if (id !== generation) return;
    phase = "";
    issue = error ? { action, message: error.message, strictCode: error.strictCode } : undefined;
    refresh();
}

function lostPreview(error) {
    // Reads and exports have their own recovery actions. A frame or music request can fail
    // while the form is idle, in which case the completed download is still usable.
    if (phase || !opened) return;
    player.pause();
    frames.reset();
    finish(generation, error, "preview");
}

async function inspect(id, start = 0, preferred) {
    const chart = selected();
    if (!chart) return;
    const fields = ["ring", "lines"].filter((field) => chart[field]);
    $("from").value = fields.includes(preferred) ? preferred : fields[0] ?? "lines";
    const results = await Promise.all((fields.length ? fields : [undefined]).map(async (field) => [
        field ?? "lines", await worker.run("inspect", { chart: chart.id, field }),
    ]));
    if (id !== generation) return;
    sourceStats = Object.fromEntries(results);
    player.load(stats(), start, opened.files.includes(stats().media.music));
}

function options(select, rows, preferred) {
    select.replaceChildren();
    for (const [value, label] of rows) select.add(new Option(label, value));
    if (rows.some(([value]) => value === preferred)) select.value = preferred;
}

function showLevels(levels = [], active) {
    // Chart.info displays the archive root as ".", but the reader selects it with an empty string.
    const value = (path) => path === "." ? "" : path;
    $("levelRow").hidden = levels.length <= 1;
    options($("level"), levels.map((path) => [value(path), path || "."]), value(active));
}

function resetSettings() {
    form.reset();
    const first = selected();
    $("to").value = first?.lines && !first.ring ? "adx" : "pez";
    if (sample === "simai") form.elements.strategy.value = "presentation";
}

async function read({ fresh = false, level, demo, field, at = 0, retryExport = false } = {}) {
    const requested = fresh ? undefined : $("difficulty").value;
    const id = begin("read");
    clearChart();
    if (fresh) {
        $("levelRow").hidden = true;
        $("format").value = "";
        $("asWrittenRow").hidden = true;
        $("asWritten").checked = false;
    }
    refresh();
    try {
        if (demo) {
            const bundle = await loadSamples();
            if (generation !== id) return;
            const asFile = ([name, encoded]) => new File([bytesFromBase64(encoded)], name);
            const [source, ...extras] = bundle[demo].map(asFile);
            file = source;
            media = extras;
            sample = demo;
        }
        const bytes = new Uint8Array(await file.arrayBuffer());
        const files = [];
        for (const resource of media) {
            if (generation !== id) return;
            files.push({ name: resource.name, bytes: new Uint8Array(await resource.arrayBuffer()) });
        }
        if (generation !== id) return;
        const format = $("format").value || undefined;
        const transfer = [bytes.buffer, ...files.map((item) => item.bytes.buffer)];
        const asWritten = $("asWritten").checked;
        const result = await worker.run("open", { bytes, format, level, files, asWritten, name: file.name }, transfer);
        if (generation !== id) return;
        opened = result;
        $("asWrittenRow").hidden = !asWritten && !result.readDiagnostics.some((d) => d.code === "urc.source.restored");
        const { charts, package_levels: levels = [], package_level: active } = opened.info;
        showLevels(levels, active);
        const rows = charts.map((chart) => [
            chart.id, [chart.name || chart.id, chart.level].filter(Boolean).join(" · "),
        ]);
        options($("difficulty"), rows, requested);
        report.set(opened);
        if (fresh) resetSettings();
        await inspect(id, demo === "simai" ? 6.33 : demo ? 3.3 : at, field);
        if (generation !== id) return;
        finish(id);
        if (demo || retryExport) await convert();
    } catch (error) {
        if (generation !== id) return;
        if (!opened && !error.disconnected) showLevels(error.failedLevel?.levels, error.failedLevel?.root);
        finish(id, error);
    }
}

function reopen(retryExport) {
    // A replacement worker has neither the document nor its attachments. Re-read the retained
    // File objects before retrying the requested action, keeping the current form and ADX folder.
    const level = $("levelRow").hidden ? undefined : $("level").value;
    return read({ level, field: $("from").value, at: player.position(), retryExport });
}

async function changeDifficulty() {
    if (opened && !worker.hasChart) return reopen(false);
    const id = begin("read");
    sourceStats = {};
    player.load();
    clearResult();
    picture("left");
    refresh();
    try {
        await worker.run("discard");
        if (id !== generation) return;
        await inspect(id);
        finish(id);
    } catch (error) {
        finish(id, error, "preview");
    }
}

async function convert() {
    if (!opened || phase) return;
    if (!worker.hasChart) return reopen(true);
    const id = begin("write");
    clearResult();
    let settings;
    try {
        const fields = Object.fromEntries(new FormData(form));
        settings = conversion({ ...fields, chart: selected()?.id, name: file.name });
        refresh();
        const readback = { chart: selected()?.id, from: $("from").value || undefined };
        const data = await worker.run("convert", { ...settings, readback });
        if (id !== generation) return;
        const { to } = settings;
        const title = safeTitle(opened.info.title, file.name);
        const name = to === "simai" ? "maidata.txt" : title + "." + EXTENSIONS[to];
        download("download", name, data.bytes, "application/octet-stream");
        $("downloadSize").textContent = fileSize(data.bytes.byteLength);
        if (data.report) {
            download("htmlReport", title + ".report.html", data.reportHtml, "text/html;charset=utf-8");
            download("jsonReport", title + ".report.json", JSON.stringify(data.report), "application/json");
        }
        const label = to === "urc-archive" ? "URC" : to.toUpperCase();
        output = { label, readback: data.readback };
        $("view").value = data.readback?.ok ? "export" : "conversion";
        player.timeline(stats(), check()?.timing);
        report.set(opened, {
            report: data.report, writeDiagnostics: data.writeDiagnostics, readback: data.readback,
        });
        finish(id);
        draw(player.position());
    } catch (error) {
        if (id !== generation) return;
        clearResult();
        finish(id, error);
    }
}

function invalidate() {
    if (phase) return;
    if (output) {
        clearResult();
        const id = generation;
        worker.run("discard").catch((error) => finish(id, error, "preview"));
    }
    if (opened) issue = undefined;
    refresh();
}

async function loadSamples() {
    if (!demoFiles) {
        const included = include("sampleData");
        if (included) demoFiles = JSON.parse(included);
        else {
            const response = await fetch("./pkg/samples.json");
            if (!response.ok) throw new Error("samples");
            demoFiles = await response.json();
        }
    }
    return demoFiles;
}

function choose(files) {
    if (!files.length || phase) return;
    const candidates = files.filter((item) => /\.(?:pez|adx|urc|json|txt|ma2|pec|pbc|zip)$/i.test(item.name));
    if (files.length > 1 && candidates.length !== 1) {
        issue = { action: "drop" };
        refresh();
        return;
    }
    file = candidates[0] ?? files[0];
    media = files.filter((item) => item !== file);
    sample = undefined;
    read({ fresh: true });
}

function updateMedia(next) {
    media = next;
    sample = undefined;
    read({ level: $("levelRow").hidden ? undefined : $("level").value });
}

$("drop").onclick = () => $("chart").click();
$("drop").ondragover = (event) => {
    event.preventDefault();
    $("drop").classList.add("hover");
};
$("drop").ondragleave = () => $("drop").classList.remove("hover");
$("drop").ondrop = (event) => {
    event.preventDefault();
    $("drop").classList.remove("hover");
    choose(Array.from(event.dataTransfer.files));
};
$("chart").onchange = () => {
    choose(Array.from($("chart").files));
    $("chart").value = "";
};
$("addMedia").onclick = () => $("files").click();
$("files").onchange = () => {
    if ($("files").files.length) updateMedia(media.concat(Array.from($("files").files)));
    $("files").value = "";
};
$("clearMedia").onclick = () => updateMedia([]);
$("format").onchange = () => {
    if (file) {
        $("levelRow").hidden = true;
        read();
    }
};
$("asWritten").onchange = () => read({ level: $("levelRow").hidden ? undefined : $("level").value });
$("view").onchange = () => updateView();
$("level").onchange = () => read({ level: $("level").value });
$("difficulty").onchange = changeDifficulty;
$("from").onchange = () => {
    player.timeline(stats(), check()?.timing);
    refresh();
    updateView();
};
$("resetSettings").onclick = () => {
    resetSettings();
    invalidate();
};
form.oninput = invalidate;
form.onchange = invalidate;
form.onsubmit = (event) => {
    event.preventDefault();
    convert();
};
$("language").onclick = () => {
    english = !english;
    localize();
};
$("helpButton").onclick = () => {
    player.pause();
    $("help").showModal();
};
$("cancel").onclick = () => {
    generation++;
    worker.close();
    clearChart();
    finish(generation, new Error("cancel"), "cancel");
};
$("retry").onclick = () => {
    // A rejected drop keeps the previous chart open. Only a failed export should convert it again.
    if (!issue || phase) return;
    if (issue.action === "drop") $("chart").click();
    else if (issue.action === "write") convert();
    else if (issue.action === "preview") changeDifficulty();
    else read({ level: $("levelRow").hidden ? undefined : $("level").value });
};
for (const button of samples) {
    button.onclick = () => read({ fresh: true, demo: button.dataset.sample });
}
window.addEventListener("pagehide", (event) => {
    player.pause();
    if (event.persisted) return;
    generation++;
    worker.close();
    player.load();
    for (const id of urls.keys()) release(id);
    if (embedded) URL.revokeObjectURL(script);
});

const notices = include("licenseText");
if (notices) download("licenses", "URG-NOTICES.txt", JSON.parse(notices), "text/plain;charset=utf-8");

localize();
read({ fresh: true, demo: "simai" });
