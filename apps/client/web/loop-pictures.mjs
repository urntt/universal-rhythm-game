import { videoFrame } from "./video-sync.mjs";

// Reuse confirmed, stationary pictures only within the current A-B loop.
// Store the actual canvas backing pixels, never an encoded file or a
// nearby picture from a different presentation interval.
const MAX_PICTURES = 4;
const MAX_PIXELS = 4 * 1024 * 1024; // At most 16 MiB of RGBA across all pictures.
const MIN_HOLD = 0.04; // At least 40 ms on screen at the requested rate.
const WARMUP_LAPS = 3;
const MAX_BLANK_DRAWS = 3;
const MAX_EDGE = 4096;

function release(canvas) {
    canvas.oncontextlost = null;
    canvas.remove();
    canvas.width = canvas.height = 0;
}

export class LoopPictures {
    #frames = new Map();
    #drawing;
    #visible;
    #blanks = 0;
    #disabled = false;
    #start;
    #end;
    #timing;
    #width;
    #height;
    #capacity = 0;
    #first;
    #last;
    #minimum;
    #lap;

    clear() {
        if (this.#drawing !== undefined) cancelAnimationFrame(this.#drawing);
        for (const canvas of this.#frames.values()) release(canvas);
        this.#frames.clear();
        this.#visible = this.#drawing = this.#start = this.#end = undefined;
        this.#disabled = false;
        this.#blanks = 0;
        this.#timing = this.#minimum = undefined;
        this.#capacity = 0;
    }

    select(video, timing, state) {
        const { loop, position, visualEnd, playing } = state;
        if (!timing || !loop || !playing || !(position >= loop[0] && position < loop[1]) ||
            !Number.isFinite(visualEnd)) {
            if (this.#timing) this.clear();
            return;
        }
        // The mixer has already projected visualEnd (exclusive B) onto
        // the decoder clock. Project A the same way for a delayed MP4.
        const start = loop[0] - (timing.delay ?? 0);
        const { videoWidth: width, videoHeight: height } = video;
        if (this.#timing === timing && this.#start === start && this.#end === visualEnd &&
            this.#width === width && this.#height === height) return;
        this.clear();
        this.#timing = timing;
        this.#start = start;
        this.#end = visualEnd;
        this.#lap = state.laps;
        this.#width = width;
        this.#height = height;
        if (!video.parentNode || !width || !height || width > MAX_EDGE || height > MAX_EDGE ||
            !video.requestVideoFrameCallback || !video.cancelVideoFrameCallback ||
            !globalThis.requestAnimationFrame || !globalThis.cancelAnimationFrame) return;
        const { frames, period } = timing;
        const first = this.#first = videoFrame(frames, start);
        const last = this.#last = videoFrame(frames, visualEnd);
        if (last <= first) return;
        this.#capacity = Math.min(MAX_PICTURES, Math.floor(MAX_PIXELS / (width * height)));
        if (this.#capacity < last - first + 1) return;
        let shortest = Infinity;
        for (let i = first; i <= last; ++i) {
            const from = Math.max(frames[i], start);
            const to = Math.min(frames[i + 1] ?? Infinity, visualEnd);
            shortest = Math.min(shortest, to - from);
        }
        if (shortest >= 2 * period) this.#minimum = shortest;
    }

    // Step through a few long pictures on the song clock. If the browser
    // withholds callbacks, return to ordinary decoding after a few laps.
    sparse({ rate, laps }) {
        if (this.#disabled || !(this.#minimum >= MIN_HOLD * rate)) return false;
        return this.#frames.size === this.#last - this.#first + 1 || laps - this.#lap < WARMUP_LAPS;
    }

    picture(visual) {
        const frames = this.#timing?.frames;
        if (!this.#capacity || !(visual >= frames[0] && visual >= this.#start && visual <= this.#end)) return;
        const picture = frames[videoFrame(frames, visual)];
        if (this.#frames.has(picture)) return picture;
    }

    remember(video, picture) {
        if (this.#disabled || this.#frames.size >= this.#capacity ||
            this.#frames.has(picture) || this.#drawing !== undefined) return;
        const { videoWidth: width, videoHeight: height, currentTime } = video;
        const { frames } = this.#timing;
        if (width !== this.#width || height !== this.#height ||
            picture < frames[this.#first] || picture > frames[this.#last] ||
            frames[videoFrame(frames, currentTime)] !== picture) return;
        if (this.#last - this.#first + 1 > this.#capacity &&
            frames[this.#first] !== picture && frames[this.#last] !== picture) return;
        // A frame callback can arrive before drawing a previously hidden
        // video works. Wait until presentation, checking the same seek again.
        this.#drawing = requestAnimationFrame(() => {
            this.#drawing = undefined;
            if (video.hidden || !video.paused || video.seeking || video.readyState < 2 ||
                video.currentTime !== currentTime || video.videoWidth !== width || video.videoHeight !== height) {
                return;
            }
            let canvas;
            try {
                canvas = document.createElement("canvas");
                canvas.width = width;
                canvas.height = height;
                canvas.hidden = true;
                canvas.setAttribute("aria-hidden", "true");
                const context = canvas.getContext("2d");
                context.drawImage(video, 0, 0);
                // Some engines silently draw a blank surface while waking.
                if (!context.getImageData(width >> 1, height >> 1, 1, 1).data[3]) {
                    if (++this.#blanks >= MAX_BLANK_DRAWS) this.#disabled = true;
                    return;
                }
                canvas.oncontextlost = () => {
                    if (this.#frames.get(picture) !== canvas) return;
                    this.#disabled = true;
                    this.#frames.delete(picture);
                    if (this.#visible === canvas) this.#visible = undefined;
                    release(canvas);
                };
                video.after(canvas);
                this.#frames.set(picture, canvas);
            } catch {
                // Canvas allocation and local readback are optional. Let
                // the regular video and cover continue without retrying.
                this.#disabled = true;
            } finally {
                if (canvas && !this.#frames.has(picture)) release(canvas);
            }
        });
    }

    show(picture) {
        const next = this.#frames.get(picture);
        if (next !== this.#visible) {
            if (this.#visible) this.#visible.hidden = true;
            if (next) next.hidden = false;
            this.#visible = next;
        }
        return !!next;
    }
}
