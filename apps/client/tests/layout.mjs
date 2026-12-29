// Exercise the distributed page, including its own navigation, fonts and renderer.
const viewports = [
    [320, 480], [320, 568], [340, 610], [360, 640], [370, 645], [371, 645], [375, 667], [390, 844], [430, 932],
    [320, 280], [320, 320], [320, 390], [320, 425], [350, 440], [360, 320], [400, 400], [401, 320], [431, 320],
    [479, 320], [320, 455], [320, 456], [390, 680], [390, 681], [400, 280], [480, 280], [620, 280], [816, 319],
    [900, 280], [480, 320], [500, 350], [540, 320], [568, 320], [640, 360], [667, 375], [755, 420], [756, 420],
    [620, 320], [621, 320], [640, 540], [680, 620], [681, 670], [768, 1024], [780, 900], [781, 900], [800, 700],
    [610, 605], [621, 497], [755, 610], [756, 610], [781, 781], [959, 1160], [960, 1160], [1001, 360],
    [844, 390], [1024, 768], [1031, 680], [1079, 280], [1080, 280], [1080, 359], [1080, 360], [1080, 720],
    [959, 700], [960, 619], [960, 620], [960, 679], [960, 680], [960, 1200], [1000, 1200], [1280, 720],
    [960, 719], [960, 720], [1440, 620], [1440, 900], [1920, 620], [1920, 679], [1920, 680],
    [1920, 719], [1920, 720],
];

const result = document.getElementById("result");
const run = document.getElementById("run");
const results = document.getElementById("results");
const nextFrame = () => new Promise((resolve) => requestAnimationFrame(resolve));

function verify(doc, width, height) {
    const issues = [];
    const root = doc.documentElement;
    if (root.scrollWidth > width + 1 || root.scrollHeight > height + 1) {
        issues.push(`document ${root.scrollWidth}×${root.scrollHeight}`);
    }
    const graphics = doc.getElementById("graphics").getBoundingClientRect();
    if (graphics.width < 100 || graphics.height < 100) issues.push("preview too small");
    if (!doc.getElementById("stage").classList.contains("falling")) {
        const x = graphics.left + graphics.width / 2;
        const y = graphics.top + graphics.height / 2;
        // Match the outside of the disc in stage/ring.rs, including mapped ring previews.
        const rim = Math.min(graphics.width, graphics.height) * 0.402 * 1.095;
        const overlays = doc.querySelectorAll("#stage button, #chart, #performance, #frameAudio");
        for (const control of overlays) {
            const r = control.getBoundingClientRect();
            if (!r.width || !r.height) continue;
            const distance = Math.hypot(Math.max(0, r.left - x, x - r.right), Math.max(0, r.top - y, y - r.bottom));
            if (distance < rim) issues.push(control.id + "/ring rim");
        }
    }
    const notice = doc.getElementById("notice");
    const message = notice.getBoundingClientRect();
    const transport = doc.getElementById("controls").getBoundingClientRect();
    if (!message.width || message.left < 0 || message.right > width || message.top < 0 ||
        message.bottom > transport.top) issues.push("notice outside");
    if (notice.scrollHeight > notice.clientHeight + 1) issues.push("notice clipped");
    const monitor = doc.getElementById("performance");
    if (monitor.scrollWidth > monitor.clientWidth + 1 || monitor.scrollHeight > monitor.clientHeight + 1) {
        issues.push("timings clipped");
    }
    const icons = doc.querySelectorAll(".speeds .chip svg");
    if (icons.length !== 2 || [...icons].some((icon) => !icon.getBoundingClientRect().width)) {
        issues.push("indistinguishable speed controls");
    }
    const panel = doc.getElementById("frameAudio").getBoundingClientRect();
    if (panel.height) {
        const memory = doc.getElementById("frameMemory");
        if (Boolean(memory.getBoundingClientRect().height) !== (height >= 680)) issues.push("memory visibility");
        const timer = doc.getElementById("frameGpu");
        if (Boolean(timer.getBoundingClientRect().height) !== (height >= 720)) issues.push("timing visibility");
        const stage = doc.getElementById("stage");
        const top = stage.getBoundingClientRect().top + stage.clientTop;
        if (stage.classList.contains("falling") && panel.bottom + 8 > top + stage.clientHeight * 5 / 6) {
            issues.push("panel covers the default judgment line");
        }
    }
    const controls = doc.querySelectorAll("#top :is(button, a), #player :is(button, select, input)");
    const visible = [];
    for (const control of controls) {
        const rect = control.getBoundingClientRect();
        if (!rect.width || !rect.height) continue;
        const label = control.id || control.getAttribute("href");
        visible.push({ label, rect });
        if (rect.left < -1 || rect.top < -1 || rect.right > width + 1 || rect.bottom > height + 1) {
            issues.push(label + " outside");
            continue;
        }
        const at = doc.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
        if (!at || !control.contains(at)) issues.push(label + " covered");
    }
    for (const id of ["play", "seek", "display", "rate", "scroll", "lines", "ring", "audio", "unit", "fullscreen"]) {
        if (!visible.some(({ label }) => label === id)) issues.push(id + " missing");
    }
    const labels = ["song", "artist", "score", "grade", "combo", "performance", "frameAudio", "tempo", "location"];
    for (const label of labels) {
        const node = doc.getElementById(label);
        const rect = node.getBoundingClientRect();
        if (!rect.width || !rect.height || !Number(getComputedStyle(node).opacity)) continue;
        visible.push({ label, rect });
        if (rect.left < -1 || rect.top < -1 || rect.right > width + 1 || rect.bottom > height + 1) {
            issues.push(label + " outside");
        }
    }
    for (const [i, { label, rect: a }] of visible.entries()) {
        for (const { label: other, rect: b } of visible.slice(i + 1)) {
            if (Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 &&
                Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1) issues.push(label + "/" + other);
        }
    }
    // A narrower reading must not trigger a new canvas size in the middle of playback.
    const before = monitor.getBoundingClientRect();
    for (const id of ["frameRate", "frameAverage", "frameWork", "frameGeometry", "frameGraphics", "frameMemory"]) {
        doc.getElementById(id).textContent = "1";
    }
    if (before.width !== monitor.getBoundingClientRect().width ||
        panel.width !== doc.getElementById("frameAudio").getBoundingClientRect().width) {
        issues.push("monitor width depends on counters");
    }
    return issues;
}

async function sample(kind) {
    const frame = document.createElement("iframe");
    frame.title = "Preview";
    frame.width = 800;
    frame.height = 600;
    frame.src = "./index.html#unary-" + kind;
    const loaded = new Promise((resolve) => frame.addEventListener("load", resolve, { once: true }));
    document.getElementById("target").replaceChildren(frame);
    await loaded;
    const doc = frame.contentDocument;
    const errors = [];
    frame.contentWindow.addEventListener("error", (event) => errors.push(event.message));
    const start = performance.now();
    while (!doc.getElementById("loading")?.hidden || !doc.querySelector("#graphics canvas")) {
        if (performance.now() - start > 15000) throw Error("No player for " + kind);
        await nextFrame();
    }
    const fonts = await doc.fonts.load('16px "URG Interface"', "谱面转换 Playback 1.00");
    if (fonts.length !== 1 || fonts[0].status !== "loaded") throw Error("The interface font did not load");
    await doc.fonts.ready;
    // Keep a long message present throughout resizing. Controls must remain
    // reachable even though the message itself now accepts a tap to dismiss.
    const notice = doc.getElementById("notice");
    notice.textContent = "Temporary notification while using the playback controls";
    notice.hidden = false;
    // Check the widest active readouts on a static frame without waiting for
    // several hundred submissions at each viewport size.
    const showTiming = () => {
        doc.getElementById("performance").hidden = false;
        doc.getElementById("frameAudio").hidden = false;
        doc.getElementById("frameBuffer").textContent = "163.4 s";
        doc.getElementById("frameBase").textContent = "≈10.0 ms";
        doc.getElementById("frameOutput").textContent = "≈123.4 ms";
        doc.getElementById("frameLead").textContent = "-234.5 ms";
        doc.getElementById("frameMemory").textContent = "1023.99 MiB";
        doc.getElementById("frameGraphics").textContent = "1023.9 KiB";
        doc.getElementById("frameWorker").textContent = "1023.99 ms";
        doc.getElementById("frameGpu").textContent = "<0.01 ms";
        doc.getElementById("frameBackend").textContent = "Canvas 2D";
        doc.getElementById("frameRate").textContent = "120.0 FPS";
        const english = doc.documentElement.lang === "en";
        doc.getElementById("frameBaseLabel").textContent = english ? "Loop processing" : "提示音处理";
        doc.getElementById("frameOutputLabel").textContent = english ? "Loop output" : "提示音输出";
        doc.getElementById("frameCopy").textContent = english ? "Blits 1" : "复制 1";
        doc.getElementById("frameGeometry").textContent = english ?
            "Notes 65536   Draws 2   Vertices 262144" : "音符 65536   绘制 2   顶点 262144";
        doc.getElementById("frameAverage").textContent = (english ? "Avg " : "平均 ") + "119.5   1% Low 100.1";
        doc.getElementById("frameWork").textContent = english ?
            "To submit 12.0 ms   Stutters 100/10000" : "提交前 12.0 ms   卡顿 100/10000";
        doc.getElementById("frameCurve").hidden = false;
    };
    let failures = 0;
    for (const view of ["native", "mapped"]) {
        if (view === "mapped") {
            doc.getElementById(kind === "adx" ? "lines" : "ring").click();
            const begin = performance.now();
            while (doc.getElementById("mapped").hidden) {
                if (performance.now() - begin > 5000) throw Error("No approximate mapping for " + kind);
                await nextFrame();
            }
        }
        // Keep the widest mapped difficulty beside a visible ring judgment.
        const mappedRing = view === "mapped" && kind === "pez";
        if (mappedRing) doc.getElementById("chart").selectedOptions[0].text = "Extra long chart name 15+";
        for (const [width, height] of viewports) {
            frame.width = width;
            frame.height = height;
            showTiming();
            await nextFrame();
            await nextFrame();
            // The compatibility renderer can dismiss its startup message
            // midway through the run. Keep the test text visible.
            if (notice.hidden) {
                notice.hidden = false;
                await nextFrame();
            }
            showTiming();
            if (mappedRing) {
                doc.getElementById("streak").hidden = false;
                const grade = doc.getElementById("grade");
                grade.hidden = false;
                grade.style.opacity = 1;
                grade.textContent = "CRITICAL PERFECT";
            }
            const issues = verify(doc, width, height);
            if (width === 844 && height === 390 && !doc.getElementById("stage").classList.contains("falling")) {
                // Toggling just the monitor must notify the canvas without a ResizeObserver loop.
                const monitor = doc.getElementById("performance");
                const graphics = doc.getElementById("graphics");
                const fitted = graphics.clientHeight;
                monitor.hidden = true;
                await nextFrame();
                await nextFrame();
                await nextFrame();
                if (graphics.clientHeight <= fitted) issues.push("monitor kept space after hiding");
                showTiming();
                await nextFrame();
                await nextFrame();
                await nextFrame();
                if (graphics.clientHeight !== fitted) issues.push("monitor toggle shifted ring");
            }
            issues.push(...errors.splice(0));
            const row = document.createElement("li");
            row.textContent = kind + " " + view + " " + width + "×" + height + " " + (issues.join(", ") || "OK");
            if (issues.length) {
                row.dataset.error = "true";
                ++failures;
            }
            results.append(row);
        }
    }
    return failures;
}

run.onclick = async () => {
    run.disabled = true;
    results.replaceChildren();
    result.textContent = "Running…";
    try {
        const failures = await sample("adx") + await sample("pez");
        result.textContent = failures ? "Failed: " + failures + " layouts" : "All browser layout tests passed";
    } catch (error) {
        result.textContent = "Failed: " + error.message;
    } finally {
        run.disabled = false;
    }
};
