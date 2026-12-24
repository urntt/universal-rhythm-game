import { $, format } from "./ui.mjs";

export class Timeline {
    #canvas = $("wave").querySelector("canvas");
    #start = 0;
    #end = 1;
    #zoom = 1;
    dragging = false;
    marks = [];
    audio;
    pending;
    info;

    constructor(prefs) {
        this.prefs = prefs;
    }

    set(info, marks = []) {
        this.info = info;
        this.marks = marks;
        this.audio = undefined;
        this.pending = undefined;
        this.#zoom = 1;
        this.#start = info.start;
        this.#end = info.end;
        this.dragging = false;
        $("zoom").setAttribute("aria-pressed", "false");
    }

    zoom(at) {
        this.#zoom = this.#zoom >= 16 ? 1 : this.#zoom * 2;
        this.#center(at);
        $("zoom").setAttribute("aria-pressed", String(this.#zoom !== 1));
        return this.#zoom;
    }

    #center(at) {
        const { start, end } = this.info;
        const span = (end - start) / this.#zoom;
        this.#start = Math.max(start, Math.min(end - span, at - span / 2));
        this.#end = this.#start + span;
    }

    render(state) {
        const info = this.info;
        const seconds = state.at;
        const range = $("seek");
        if (state.end !== info.end) {
            info.end = state.end;
            this.#center(seconds);
        }
        if (!this.dragging) {
            if (seconds < this.#start || seconds > this.#end) this.#center(seconds);
            range.min = this.#start;
            range.max = this.#end;
            range.value = seconds;
            range.setAttribute("aria-valuetext", format(seconds, true));
        }
        $("elapsed").textContent = format(seconds, true);
        $("duration").textContent = format(info.end, true);

        const canvas = this.#canvas;
        const width = canvas.clientWidth;
        const height = canvas.clientHeight;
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
        for (const time of info.bars) {
            if (time >= this.#start && time <= this.#end) ctx.fillRect(x(time), 3, 1, height - 6);
        }
        const peaks = this.prefs.wave && this.audio;
        const half = height * 0.5;
        const highest = Math.max(...info.density, 1);
        for (let i = 0; i < width; i += 3) {
            const time = this.#start + i / width * span;
            const amount = info.density[Math.floor(time / info.bucket)] || 0;
            const power = peaks && peaks.peaks[Math.floor(time / peaks.duration * peaks.peaks.length)];
            const wave = 1 + Math.sqrt(power || 0) * (half - 5);
            const density = this.prefs.density ? (amount / highest) * (half - 3) : 0;
            ctx.fillStyle = i <= cursor ? color : idle;
            if (peaks) {
                ctx.fillRect(i, half - wave, 1.9, wave * 2);
                ctx.globalAlpha = 0.43;
            }
            if (density || !peaks) ctx.fillRect(i, half - density - 1, 1.9, (density + 1) * 2);
            ctx.globalAlpha = 1;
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
