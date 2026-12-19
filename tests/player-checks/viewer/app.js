"use strict";

// No HTTP server or network access is required. All file paths come from the local build, never a review import.
const el = id => document.getElementById(id);
const data = JSON.parse(el("results").textContent);
const cases = data.cases;
const two = value => String(value).padStart(2, "0");
const audio = el("audio");
const { groups, topics, order, answers, cleanReview, reviewKey } = reviewApi;
const fields = { player: "player", version: "player-version", device: "device", memo: "memo" };
const records = new Map();
const buttons = new Map();
let current;
let source;
let selected = 0;
let looping = false;
let timer;
let tick;
let cacheAvailable = true;

function make(tag, text, className) {
    const node = document.createElement(tag);
    if (text !== undefined) node.textContent = text;
    if (className) node.className = className;
    return node;
}

function icon(id) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    const shape = document.createElementNS(svg.namespaceURI, "use");
    shape.setAttribute("href", "#" + id);
    svg.append(shape);
    return svg;
}

function notify(message) {
    clearTimeout(timer);
    el("feedback").textContent = message;
    el("feedback").hidden = false;
    timer = setTimeout(() => { el("feedback").hidden = true; }, 5500);
}

function indexCases() {
    for (const [title, kind, items] of groups) {
        const group = make("optgroup");
        group.label = title;
        const heading = make("h3");
        heading.append(icon(kind), title);
        el("list").append(heading);
        for (const [id, label] of items) {
            const number = two(order.indexOf(id) + 1);
            const button = make("button");
            button.append(make("span", number, "number"), label, make("span", "", "dot"));
            button.addEventListener("click", () => choose(id));
            buttons.set(id, { button, label, title });
            el("list").append(button);
            const option = make("option", number + " · " + label);
            option.value = id;
            group.append(option);
        }
        el("pick").append(group);
    }
    el("pick").addEventListener("change", event => choose(event.target.value));
}

function describeCase(item) {
    const { label, title } = buttons.get(item.id);
    const position = two(order.indexOf(item.id) + 1);
    el("context").textContent = [position + " / " + order.length, item.player, title].join("   ·   ");
    el("title").textContent = item.source === "simai" && item.format === "pez" ?
        "Simai → RPE · " + label : (item.source === "rpe" ? "RPE" : "Simai") + " → " + label;
    el("filename").textContent = item.path + (item.format === "simai" ? "/" : "   /   " + item.inner);
    el("from").textContent = item.source === "rpe" ? "RPE" : "Simai";
    el("to").textContent = item.codec === "simai" ? "Simai" : item.codec.toUpperCase();
    el("report").href = item.report;
    el("package").href = item.file;
    el("source").href = source.file;
    const folder = item.format === "simai";
    el("package").querySelector("span").textContent = folder ? "查看谱面" : "下载 " + item.format.toUpperCase();
    el("package").toggleAttribute("download", !folder);
    el("package").target = folder ? "_blank" : "_self";
    el("package").querySelector("use").setAttribute("href", folder ? "#link" : "#download");
    el("instruction").textContent = (folder ?
        "请将 " + item.path + " 整个目录放入 MajdataPlay，保留音乐和背景图。" :
        "请将 " + item.path + " 导入 " + item.player + "。") +
        "上方画面来自 URG。请在实际运行后填写播放器版本和四项结果。";
    document.title = el("title").textContent + " · URG 播放器核对";
}

function encoding(item) {
    const { baseline, command, comparison, prepare, tested_embedded_copy } = item.readback;
    const { before, after, starts, ends, tolerance_ms } = comparison;
    const change = shift => {
        const ms = shift.delta_seconds * 1000;
        const nano = ms !== 0 && Math.abs(ms) < 0.001;
        const value = nano ? ms * 1e6 : ms;
        return (ms > 0 ? "+" : "") + Number(value.toPrecision(4)) + (nano ? " ns" : " ms");
    };
    el("judged").textContent = before.judged + " → " + after.judged;
    el("attack").textContent = change(starts);
    el("release").textContent = change(ends);
    el("baseline").href = baseline;
    const messages = [
        "写出前后的起点和终点分别按时间排序，逐项比较，容差为 " + tolerance_ms + " ms。",
        "假音符 " + before.fake + " → " + after.fake + "，不计入判定音符。",
    ];
    for (const [edge, peak] of [["起点", starts], ["终点", ends]]) {
        if (!peak.delta_seconds) continue;
        const from = Number(peak.before_seconds.toFixed(10));
        const to = Number(peak.after_seconds.toFixed(10));
        messages.push(`${edge}偏差最大的是第 ${peak.rank} 位，${from} 秒 → ${to} 秒。`);
    }
    if (tested_embedded_copy) {
        messages.push("已另测含原谱的副本。恢复原谱后内容哈希一致，跳过恢复时谱面和媒体字节不变。");
    }
    el("encoding-notes").textContent = messages.join("");
    el("command").textContent = [item.command, prepare, command].map(parts => parts.join(" ")).join("\n");
}

function metrics(item) {
    const area = el("metrics");
    area.replaceChildren();
    const add = (label, value, warning) => {
        const section = make("div");
        section.append(make("span", label), make("strong", value, warning ? "notice" : ""));
        area.append(section);
    };
    add("原谱起点匹配", item.timing.count + " / " + source.onsets.length);
    const delta = item.timing.max_ms;
    add("原谱起点最大偏差", (delta > 0 && delta < .001 ? "<0.001" : delta) + " ms");
    add("自动判定数", item.judgments.length);
    if (item.summary.source_objects) {
        add("近似 / 丢失", item.summary.approximated + " / " + item.summary.lost, item.summary.lost > 0);
    } else {
        add("格式诊断", item.diagnostics.length + " 项", item.diagnostics.length > 0);
    }
    const text = [];
    if (item.grades.great_2) {
        text.push("5 号键的长按与同键 Tap 重叠，自动判定为 37 个 Critical Perfect 和 1 个 Great 2。");
    } else if (item.source === "simai") {
        const { lines, fake, drags } = item.chart.lines;
        text.push(`读回 ${lines} 条判定线、${drags} 个 Drag、${fake} 个假音符。假音符不计入判定。`);
        text.push("滑动路径会生成额外的 Drag。起点核对只统计原谱中不同的真实音符起点。");
    } else {
        text.push("原谱包含 7 个真实音符和 1 个假音符。核对了真实音符的起点、种类和位置。");
    }
    text.push("核对了 " + item.timing.holds + " 个长按的起止时刻。转换报告分别列出玩法映射与格式读写的差异。");
    el("notes").textContent = text.join(" ");
    el("warnings").replaceChildren(...item.diagnostics.map(d => make("li", d.code + " · " + d.message)));
    encoding(item);
}

function choose(id, remember = true) {
    if (!buttons.has(id)) return;
    audio.pause();
    // Replacing src can discard the queued pause event for the old track.
    syncTransport();
    current = cases.find(item => item.id === id);
    const previous = source;
    source = data.sources[current.source];
    const cue = previous === source ? selected : (current.source === "simai" ? 3 : 2);
    for (const [key, entry] of buttons) entry.button.setAttribute("aria-current", String(key === id));
    el("pick").value = id;
    if (remember) {
        try {
            history.replaceState(null, "", "#" + id);
        } catch {
            // Some local file viewers disallow history changes. Navigation works without a URL fragment.
        }
    }
    if (source !== previous) {
        el("music").href = source.music;
        audio.src = source.music;
        el("cues").replaceChildren(...source.cues.map((point, i) => {
            const choice = make("button", point.label);
            choice.title = point.at.toFixed(4) + " s";
            choice.addEventListener("click", () => jump(i));
            return choice;
        }));
    }
    describeCase(current);
    metrics(current);
    jump(cue);
    showReview();
}

// The pictures are fixed reference frames, not a continuous re-render of the audio.
function frame(index) {
    selected = index;
    const point = source.cues[index];
    el("left").src = el("zoom-a").href = source.frames[index];
    el("right").src = el("zoom-b").href = current.frames[index];
    el("timestamp").textContent = "URG 定格 " + (point.at - data.lead).toFixed(4) +
        " s · 提前 " + Math.round(data.lead * 1000) + " ms";
    el("beat").textContent = "第 " + point.beat + " 拍 · " + point.at.toFixed(4) + " s";
    el("hint").textContent = point.hint;
    el("prev").disabled = index === 0;
    el("next-cue").disabled = index === source.cues.length - 1;
    const list = el("cues");
    Array.from(list.children).forEach((node, n) => node.setAttribute("aria-pressed", String(n === index)));
    revealCue();
}

function revealCue() {
    const list = el("cues");
    const box = list.children[selected].getBoundingClientRect();
    const view = list.getBoundingClientRect();
    if (box.left < view.left || box.right > view.right) {
        list.scrollLeft += (box.left + box.right - view.left - view.right) / 2;
    }
}

function meter(time) {
    const canvas = el("wave");
    const ctx = canvas.getContext("2d");
    const x = t => Math.round(canvas.width * t / data.seconds);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = "#344257";
    for (const y of [22, 58]) ctx.fillRect(0, y, 1200, 2);
    if (looping) {
        const at = source.cues[selected].at;
        ctx.fillStyle = "#ffffff19";
        ctx.fillRect(x(at - .65), 0, x(1.5), 80);
    }
    ctx.fillStyle = "#6de1bd";
    source.beats.forEach((t, i) => ctx.fillRect(x(t) - 2, i % 4 === 0 ? 6 : 13, 4, i % 4 === 0 ? 32 : 18));
    ctx.fillStyle = "#ffb974";
    source.onsets.forEach(t => ctx.fillRect(x(t) - 2, 46, 4, 25));
    ctx.fillStyle = "#fff";
    ctx.fillRect(x(time) - 2, 0, 4, 80);
    ctx.fillRect(x(time) - 6, 0, 12, 5);
    el("clock").textContent = time.toFixed(3);
    el("seek").value = String(time);
    el("seek").setAttribute("aria-valuetext", time.toFixed(3) + " 秒");
}

function moveTo(value) {
    const t = Math.max(0, Math.min(value, data.seconds));
    audio.currentTime = t;
    meter(t);
}

function jump(index) {
    if (index < 0 || index >= source.cues.length) return;
    audio.pause();
    frame(index);
    moveTo(source.cues[index].at - .65);
}

function selectTime(t) {
    const index = source.cues.reduce((last, point, i) => point.at - data.lead <= t ? i : last, 0);
    if (selected !== index) frame(index);
}

function update() {
    if (audio.paused) return;
    const t = audio.currentTime;
    const cue = source.cues[selected].at;
    if (looping && (t >= cue + .85 || t < cue - .66)) {
        moveTo(cue - .65);
    } else {
        if (!looping && t >= cue - data.lead) selectTime(t);
        meter(t);
    }
    tick = requestAnimationFrame(update);
}

function syncTransport() {
    const toggle = el("toggle");
    toggle.replaceChildren(icon(audio.paused ? "play" : "pause"));
    toggle.setAttribute("aria-label", audio.paused ? "播放" : "暂停");
    cancelAnimationFrame(tick);
    if (!audio.paused) update();
}

function transport() {
    el("duration").textContent = " / " + data.seconds + " s";
    el("seek").max = String(data.seconds);
    const toggle = el("toggle");
    audio.addEventListener("play", syncTransport);
    audio.addEventListener("pause", syncTransport);
    audio.addEventListener("ended", () => {
        syncTransport();
        meter(data.seconds);
    });
    toggle.addEventListener("click", async () => {
        if (!audio.paused) {
            audio.pause();
            return;
        }
        if (audio.ended) jump(0);
        try {
            await audio.play();
        } catch (error) {
            if (error.name === "AbortError" && audio.paused) return;
            notify("音频未能播放。请检查是否完整解压，或用支持 Ogg Vorbis 的播放器打开音频。");
        }
    });
    el("mute").addEventListener("click", () => {
        audio.muted = !audio.muted;
        el("mute").setAttribute("aria-pressed", String(audio.muted));
        el("mute").replaceChildren(icon(audio.muted ? "silent" : "speaker"));
    });
    el("prev").addEventListener("click", () => jump(selected - 1));
    el("next-cue").addEventListener("click", () => jump(selected + 1));
    el("repeat").addEventListener("click", () => {
        looping = !looping;
        el("repeat").setAttribute("aria-pressed", String(looping));
        if (looping) moveTo(source.cues[selected].at - .65);
    });
    el("seek").addEventListener("input", event => {
        const value = event.target.valueAsNumber;
        looping = false;
        el("repeat").setAttribute("aria-pressed", "false");
        selectTime(value);
        moveTo(value);
    });
    const grid = () => document.body.classList.toggle("with-grid", el("grid").checked);
    el("grid").addEventListener("change", grid);
    grid();
}

function refreshProgress() {
    let done = 0;
    for (const item of cases) {
        const review = reviewApi.status(records.get(item.id));
        if (review.done) done++;
        const { button, label } = buttons.get(item.id);
        button.querySelector(".dot").className = "dot " + review.className;
        button.setAttribute("aria-label", label + "，" + review.text);
        if (item === current) {
            el("status").className = review.className;
            el("status").textContent = review.text;
        }
    }
    el("count").textContent = done + " / " + cases.length;
    el("progress").max = cases.length;
    el("progress").value = done;
    el("storage").textContent = cacheAvailable ? "记录只保存在本机" : "请在关闭前导出记录";
}

function save(item, record) {
    records.set(item.id, record);
    try {
        localStorage.setItem(reviewKey(item), JSON.stringify(record));
    } catch {
        cacheAvailable = false;
    }
    refreshProgress();
    el("saved").textContent = cacheAvailable ? "已在本机保存，建议导出备份" : "本地存储不可用，请导出记录";
}

function edit() {
    const review = { id: current.id, fingerprint: current.fingerprint, answers: {} };
    for (const [key, id] of Object.entries(fields)) review[key] = el(id).value;
    for (const key of topics) review.answers[key] = document.querySelector(`input[name="${key}"]:checked`).value;
    save(current, review);
}

function showReview() {
    const review = records.get(current.id);
    for (const [key, id] of Object.entries(fields)) {
        el(id).value = review?.[key] ?? (key === "player" ? current.player : "");
    }
    const lines = current.format === "pez";
    const descriptions = {
        time: ["时间与变速", "首拍偏移、变速点以及最后一个音符的到达时刻"],
        notes: lines ? ["音符与位置", "长按时值、音符在线的哪一侧、假音符是否参与判定"] :
            ["音符与位置", "键位、长按、触摸、星星路径与绝赞保护"],
        motion: lines ? ["判定线与演出", "旋转、流速、父子线、透明度与控制曲线"] :
            ["路径与演出", "星星出发时间、滑动路径、悬停与倍速"],
        media: ["资源与信息", "配乐、曲绘、曲名、谱师和难度"],
    };
    el("ratings").replaceChildren(...topics.map(key => {
        const row = make("div", undefined, "rating");
        const title = make("div");
        title.append(make("b", descriptions[key][0]), make("small", descriptions[key][1]));
        const group = make("div", undefined, "choices");
        group.setAttribute("role", "radiogroup");
        group.setAttribute("aria-label", descriptions[key][0]);
        for (const [value, text] of answers) {
            const label = make("label");
            const radio = make("input");
            radio.type = "radio";
            radio.name = key;
            radio.value = value;
            radio.checked = value === (review?.answers[key] ?? "pending");
            radio.addEventListener("change", edit);
            label.append(radio, text);
            group.append(label);
        }
        row.append(title, group);
        return row;
    }));
    el("saved").textContent = review ? "可随时导出这份记录" : "仅记录实际观察到的结果";
    refreshProgress();
}

function exportReviews() {
    const blob = new Blob([reviewApi.encode(data.version, records)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = make("a");
    a.href = url;
    a.download = "urg-player-review.json";
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1500);
    notify("已生成 " + records.size + " 份记录。分享前请检查备注中是否含有私人信息。");
}

async function importReviews(file) {
    if (!file) return;
    try {
        if (file.size > reviewApi.maxBytes) throw new Error("记录文件超过 512 KiB");
        const input = JSON.parse(await file.text());
        const { added, kept } = reviewApi.merge(input, cases, records, save);
        showReview();
        notify(`导入 ${added} 份，保留 ${kept} 份已有记录。`);
    } catch (error) {
        notify(error instanceof SyntaxError ? "无法读取 JSON 文件" : error.message);
    } finally {
        el("import-file").value = "";
    }
}

function setupReviews() {
    for (const item of cases) {
        try {
            const saved = localStorage.getItem(reviewKey(item));
            if (saved) records.set(item.id, cleanReview(item, JSON.parse(saved)));
        } catch {
            cacheAvailable = false;
        }
    }
    for (const [key, id] of Object.entries(fields)) {
        el(id).maxLength = reviewApi.limits[key];
        el(id).addEventListener("input", edit);
    }
    el("export-button").addEventListener("click", exportReviews);
    el("import-button").addEventListener("click", () => el("import-file").click());
    el("import-file").addEventListener("change", event => importReviews(event.target.files[0]));
    el("advance").addEventListener("click", () => {
        choose(order[(order.indexOf(current.id) + 1) % order.length]);
        window.scrollTo(0, 0);
    });
}

el("version").textContent = data.version.replace(/^urg /, "v");
indexCases();
transport();
setupReviews();
const requested = location.hash.slice(1);
choose(buttons.has(requested) ? requested : order[0], false);
window.addEventListener("resize", revealCue);
