import { $, formatSize, t, updateText } from "./ui.mjs";

const decimal = (value) => Number.isFinite(value) ? value.toFixed(1) : "—";

function geometry(draw, notes) {
    if (!draw) return "";
    const work = draw.paths === undefined ?
        t("绘制 ", "Draws ") + draw.calls + t("   顶点 ", "   Vertices ") + draw.vertices :
        t("路径 ", "Paths ") + draw.paths;
    return t("音符 ", "Notes ") + notes + "   " + work;
}

function storage(bytes) {
    return Number.isFinite(bytes) && bytes >= 0 ? formatSize(bytes) : "—";
}

function duration(ms) {
    if (!Number.isFinite(ms) || ms <= 0) return "—";
    return ms < 0.01 ? "<0.01 ms" : ms.toFixed(2) + " ms";
}

// The paused review and the live monitor must name the same signal path.
export function audioDetails({ buffered, baseMs, outputMs, loopAudio }) {
    const estimate = (ms) => Number.isFinite(ms) ? "≈" + decimal(ms) + " ms" : "—";
    return {
        buffer: Number.isFinite(buffered) ? decimal(buffered) + " s" : "—",
        baseLabel: loopAudio ? t("循环处理", "Loop processing") : t("提示音处理", "Cue processing"),
        outputLabel: loopAudio ? t("循环输出", "Loop output") : t("提示音输出", "Cue output"),
        base: estimate(baseMs),
        output: estimate(outputMs),
    };
}

function details(stats) {
    const shown = stats && (stats.audio || stats.wasmBytes !== undefined);
    $("frameAudio").hidden = !shown;
    if (!shown) return;
    updateText($("frameMemory"), storage(stats.wasmBytes));
    updateText($("frameGraphics"), storage(stats.drawing?.graphicsBytes));
    updateText($("frameWorker"), duration(stats.workerMs));
    updateText($("frameGpu"), duration(stats.drawing?.gpuMs));
    const audio = audioDetails(stats.audio ?? {});
    const leadMs = stats.audio?.leadMs;
    updateText($("frameBaseLabel"), audio.baseLabel);
    updateText($("frameOutputLabel"), audio.outputLabel);
    updateText($("frameBuffer"), audio.buffer);
    updateText($("frameBase"), audio.base);
    updateText($("frameOutput"), audio.output);
    updateText($("frameLead"), Number.isFinite(leadMs) ? (leadMs >= 0 ? "+" : "") + decimal(leadMs) + " ms" : "—");
}

function plot(canvas, timing) {
    canvas.hidden = !timing?.graph.length;
    if (canvas.hidden) return;
    const context = canvas.getContext("2d");
    if (!context) {
        canvas.hidden = true;
        return;
    }
    const { width, height } = canvas;
    context.clearRect(0, 0, width, height);
    const step = Math.min(2, width / timing.graph.length);
    let x = width - step * timing.graph.length;
    for (const { ms, stutter } of timing.graph) {
        const h = height * Math.min(1, ms / timing.scaleMs);
        context.fillStyle = stutter ? "#ff609c" : "#62efcc";
        context.fillRect(x, height - h, step * 0.75, h);
        x += step;
    }
}

// Only one draw can be outstanding. Carry one completed frame on the next request,
// even if that request is later superseded. Never time a cancelled or failed draw.
export class FrameMonitor {
    #session;
    #pending;
    #report;

    configure(enabled, playing, backend, restart = false) {
        const active = Boolean(enabled && playing);
        if (restart || active !== Boolean(this.#session)) {
            if (this.#session) this.#pending = null;
            this.#session = active ? {} : undefined;
            this.#report = undefined;
        }
        $("performance").hidden = !enabled;
        if (!enabled) {
            details();
            return;
        }
        updateText($("frameBackend"), backend);
        this.#render();
    }

    begin(request) {
        if (this.#pending !== undefined) {
            request.frame = this.#pending;
            this.#pending = undefined;
        }
        if (this.#session) this.#session.start = performance.now();
        return this.#session;
    }

    current(session) {
        return Boolean(session && session === this.#session);
    }

    submitted(session, timing, drawing, notes, readAudio) {
        if (!this.current(session)) return;
        const at = performance.now();
        this.#pending = [at, at - session.start];
        if (timing) {
            this.#report = { ...timing, drawing, notes, audio: readAudio?.(at) };
            this.#render();
        }
    }

    #render() {
        const stats = this.#report;
        details(stats);
        const draw = stats?.drawing;
        updateText($("frameCopy"), draw?.blits === undefined ? "" : t("复制 ", "Blits ") + draw.blits);
        updateText($("frameGeometry"), geometry(draw, stats?.notes));
        updateText($("frameRate"), this.#session ? decimal(stats?.fps) + " FPS" : t("暂停", "Paused"));
        updateText($("frameAverage"), stats ?
            t("平均 ", "Avg ") + decimal(stats.average) + "   1% Low " + decimal(stats.low) : "");
        let work = "";
        if (stats) {
            work = stats.workMs === null ?
                t("计时精度不足", "Limited timer precision") :
                t("提交前 ", "To submit ") + decimal(stats.workMs) + " ms   " +
                t("卡顿 ", "Stutters ") + stats.stutters + "/" + stats.samples;
        }
        updateText($("frameWork"), work);
        plot($("frameCurve"), stats);
    }
}
