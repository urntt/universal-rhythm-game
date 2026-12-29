import { $, format, updateText } from "./ui.mjs";

export const ZOOM_LEVELS = [1, 2, 4, 8, 16];
const COLUMN_WIDTH = 3;

// Near the end of pre-roll, cancellation can put a boundary just to
// either side of zero. Scale the tolerance by the original time span.
function bucketIndex(index, tolerance) {
    const nearest = Math.round(index);
    return Math.abs(index - nearest) <= tolerance ? nearest : index;
}

// Every bucket intersecting [start, end) contributes, including a
// partial last bucket. Pre-roll has no audio or note buckets.
function columnPeak(values, start, end, rate, error) {
    const first = Math.max(0, Math.floor(bucketIndex(start * rate, error * rate)));
    const last = Math.min(values.length, Math.ceil(bucketIndex(end * rate, error * rate)));
    let peak = 0;
    for (let i = first; i < last; ++i) peak = Math.max(peak, values[i]);
    return peak;
}

// Include the boundary itself and keep the first BPM throughout pre-roll.
export function tempoAt(tempo, at) {
    let lo = 0, hi = tempo.length;
    while (lo < hi) {
        const mid = Math.floor((lo + hi) / 2);
        if (tempo[mid][0] <= at) lo = mid + 1;
        else hi = mid;
    }
    return tempo[Math.max(0, lo - 1)];
}

// Jump to the next visible mark without traversing an entire cluster on every frame.
function* visibleTicks(times, start, end, width, spacing) {
    const gap = (end - start) * Math.max(spacing / width, 1 / 1024);
    let index = 0;
    let previous = -Infinity;
    let target = start;
    while (index < times.length) {
        if (times[index] < target || times[index] <= previous) {
            let high = times.length;
            while (index < high) {
                const mid = Math.floor((index + high) / 2);
                if (times[mid] < target || times[mid] <= previous) index = mid + 1;
                else high = mid;
            }
        }
        if (index >= times.length || times[index] >= end) break;
        previous = times[index++];
        target = previous + gap;
        yield previous;
    }
}

function showTime(range, seconds) {
    const elapsed = format(seconds, true);
    if (range.getAttribute("aria-valuetext") !== elapsed) range.setAttribute("aria-valuetext", elapsed);
    updateText($("elapsed"), elapsed);
}

export class Timeline {
    #canvas = $("wave").querySelector("canvas");
    #start = 0;
    #end = 1;
    #zoom = 1;
    #pointer;
    #changes = [];
    marks = [];
    audio;
    pending;
    #info;
    #songEnd;

    constructor(prefs) {
        this.prefs = prefs;
    }

    get info() {
        return this.#info;
    }

    set info(info) {
        this.#info = info;
        // The first BPM sets the readout but does not change the tempo.
        this.#changes = (info.tempo ?? [])
            .filter(([, bpm], i, values) => i > 0 && values[i - 1][1] !== bpm)
            .map(([at]) => at);
    }

    get dragging() {
        return this.#pointer != null;
    }

    #release() {
        if (!this.dragging) return;
        const { range, id } = this.#pointer;
        this.#pointer = undefined;
        if (range.hasPointerCapture(id)) range.releasePointerCapture(id);
    }

    setSeekEnabled(enabled) {
        if (!enabled) this.#release();
        $("seek").disabled = !enabled;
    }

    bindSeek(seek, invalidate) {
        const range = $("seek");
        const request = (at) => {
            // Native controls can announce the value before a worker has even received the seek.
            showTime(range, at);
            seek(at);
        };
        // The native thumb leaves a platform-dependent inset at each end. Map pointer
        // coordinates to the same full span as the canvas, including when zoomed in.
        const finish = () => {
            if (!this.dragging) return;
            this.#release();
            invalidate();
        };
        const move = (event) => {
            if (!this.dragging || event.pointerId !== this.#pointer.id) return;
            const { left, width } = range.getBoundingClientRect();
            // A rotation or reflow can move the waveform before pointerup, even
            // before the resize event. Keep the last seek in the original span.
            const origin = this.#pointer.origin ??= { left, width };
            if (!width || left !== origin.left || width !== origin.width) return finish();
            const ratio = Math.max(0, Math.min(1, (event.clientX - left) / width));
            const at = this.#start + ratio * (this.#end - this.#start);
            if (at === this.#pointer.at) return;
            this.#pointer.at = at;
            range.valueAsNumber = at;
            request(at);
        };
        const stop = (event) => {
            if (!this.dragging || (event.pointerId != null && event.pointerId !== this.#pointer.id)) return;
            if (event.type === "pointerup") move(event);
            finish();
        };
        range.addEventListener("pointerdown", (event) => {
            if (event.button !== 0) return;
            event.preventDefault();
            // Disabled native ranges still receive pointer events in some browsers.
            if (range.disabled || !event.isPrimary || this.dragging || !this.info) return;
            range.focus({ preventScroll: true });
            range.setPointerCapture(event.pointerId);
            this.#pointer = { range, id: event.pointerId };
            move(event);
        });
        range.addEventListener("pointermove", move);
        for (const name of ["pointerup", "pointercancel", "lostpointercapture", "blur"]) {
            range.addEventListener(name, stop);
        }
        window.addEventListener("blur", stop);
        // A release outside the resized viewport might never reach the range.
        window.addEventListener("resize", finish);
        document.addEventListener("visibilitychange", (event) => { if (document.hidden) stop(event); });
        // Some touch browsers still dispatch native range input after a cancelled pointerdown.
        // Keep the native control for keyboard and assistive technology.
        range.addEventListener("touchstart", (event) => {
            if (this.dragging || event.touches.length > 1) event.preventDefault();
        }, { passive: false });
        range.addEventListener("input", () => {
            if (range.disabled) return;
            // Firefox can round Home or End just outside the window and trigger a spurious recenter.
            if (!this.dragging) request(Math.max(this.#start, Math.min(this.#end, range.valueAsNumber)));
            else if (this.#pointer.at != null) range.valueAsNumber = this.#pointer.at;
        });
    }

    set(info, marks = []) {
        this.#release();
        this.info = info;
        this.marks = marks;
        this.audio = undefined;
        this.pending = undefined;
        this.#zoom = 1;
        this.#start = info.start;
        this.#end = info.end;
        this.#songEnd = info.end;
        // Native keyboard input is clamped by the browser before the input
        // event reaches us. The previous viewport must not survive until draw.
        this.#readout(info.start);
        $("zoom").setAttribute("aria-pressed", "false");
    }

    get scale() {
        return this.#zoom;
    }

    zoom(at, scale) {
        const next = ZOOM_LEVELS.indexOf(this.#zoom) + 1;
        this.#zoom = scale ?? ZOOM_LEVELS[next] ?? ZOOM_LEVELS[0];
        this.#center(at);
        this.#readout(at);
        $("zoom").setAttribute("aria-pressed", String(this.#zoom !== 1));
        return this.#zoom;
    }

    #center(at) {
        this.#release();
        const { start, end } = this.info;
        const span = (end - start) / this.#zoom;
        this.#start = Math.max(start, Math.min(end - span, at - span / 2));
        this.#end = this.#start + span;
    }

    #readout(seconds) {
        const range = $("seek");
        if (!this.dragging) {
            if (seconds < this.#start || seconds > this.#end) this.#center(seconds);
            if (Number(range.min) !== this.#start) range.min = this.#start;
            if (Number(range.max) !== this.#end) range.max = this.#end;
            range.value = seconds;
            showTime(range, seconds);
        }
        updateText($("duration"), format(this.info.end, true));
    }

    render(state, visible = true) {
        const info = this.info;
        const seconds = state.at;
        // Read layout before changing the range or its neighboring time labels.
        const canvas = this.#canvas;
        const width = visible ? canvas.clientWidth : 0;
        const height = visible ? canvas.clientHeight : 0;
        // A layout or metadata reply can replace info before the next draw.
        if (state.end !== this.#songEnd || state.end !== info.end) {
            this.#songEnd = state.end;
            info.end = state.end;
            this.#center(seconds);
        }
        this.#readout(seconds);
        if (!width || !height) return;
        const scale = Math.min(devicePixelRatio || 1, 2);
        const ctx = canvas.getContext("2d");
        const span = this.#end - this.#start;
        const x = (at) => (at - this.#start) * width / span;
        const light = document.documentElement.classList.contains("light");
        const color = light ? "#b61458" : "#ff609c";
        const idle = light ? "#a2a2b9" : "#666982";
        const cursor = x(seconds);
        const pixels = [Math.round(width * scale), Math.round(height * scale)];
        if (canvas.width !== pixels[0]) canvas.width = pixels[0];
        if (canvas.height !== pixels[1]) canvas.height = pixels[1];
        ctx.setTransform(scale, 0, 0, scale, 0, 0);
        ctx.clearRect(0, 0, width, height);
        if (state.loop) {
            const [a, b] = state.loop;
            ctx.fillStyle = "#ff609c21";
            ctx.fillRect(x(a), 0, x(b) - x(a), height);
        }
        ctx.fillStyle = idle + "55";
        for (const time of visibleTicks(info.bars, this.#start, this.#end, width, 6)) {
            ctx.fillRect(x(time), 3, 1, height - 6);
        }
        const peaks = this.prefs.wave && this.audio;
        const half = height * 0.5;
        const highest = this.prefs.density ? Math.max(...info.density, 1) : 1;
        const densityRate = this.prefs.density ? 1 / info.bucket : 0;
        const audioRate = peaks?.duration > 0 ? peaks.peaks.length / peaks.duration : 0;
        const error = 4 * Number.EPSILON * Math.max(Math.abs(this.#start), Math.abs(this.#end));
        let start = this.#start;
        for (let i = 0; i < width; i += COLUMN_WIDTH) {
            const end = this.#start + Math.min(i + COLUMN_WIDTH, width) * span / width;
            const amount = densityRate ? columnPeak(info.density, start, end, densityRate, error) : 0;
            const density = (amount / highest) * (half - 3);
            ctx.fillStyle = i <= cursor ? color : idle;
            if (peaks) {
                const power = columnPeak(peaks.peaks, start, end, audioRate, error);
                const wave = 1 + Math.sqrt(power) * (half - 5);
                ctx.fillRect(i, half - wave, 1.9, wave * 2);
                ctx.globalAlpha = 0.43;
            }
            if (density || !peaks) ctx.fillRect(i, half - density - 1, 1.9, (density + 1) * 2);
            ctx.globalAlpha = 1;
            start = end;
        }
        // The foot stays visible below the loop handles and bookmarks.
        ctx.fillStyle = light ? "#924600" : "#ffbe62";
        for (const time of visibleTicks(this.#changes, this.#start, this.#end, width, 8)) {
            ctx.fillRect(x(time) - 1, height - 8, 2, 8);
            ctx.fillRect(x(time) - 3, height - 2, 6, 2);
        }
        for (const at of this.marks) {
            ctx.fillStyle = light ? "#057e76" : "#67f4db";
            ctx.fillRect(x(at), 3, 1.5, height - 6);
            ctx.fillRect(x(at), 3, 5, 5);
        }
        for (const at of state.loop || (this.pending == null ? [] : [this.pending])) {
            ctx.fillStyle = color;
            ctx.fillRect(x(at), 0, 2, height);
            ctx.fillRect(x(at) - 2, 0, 6, 5);
        }
        ctx.fillStyle = light ? "#1d1d32" : "#ffffff";
        ctx.fillRect(cursor - 1, 0, 2, height);
        ctx.beginPath();
        ctx.arc(cursor, half, 4, 0, Math.PI * 2);
        ctx.fill();
    }
}
