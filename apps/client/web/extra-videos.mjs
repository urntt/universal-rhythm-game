// The videos of a package's `extra.json` (D810), placed on the stage as the player's frame says.
//
// The player places each video in the stage's pixels: its middle, half its size, its clockwise turn, the share of
// the picture it shows about its middle (negative to mirror), its opacity and the color it is multiplied by. The
// page shows a playing video as an element under the notes' canvas and, while screen effects draw the stage, as a
// picture in their canvas. Each video plays without sound on its own clock, kept at the time the frame gives.

import { tintFilter } from "./tint.mjs";

const TYPES = { mp4: "video/mp4", m4v: "video/mp4", webm: "video/webm", mov: "video/quicktime" };

// How far a playing video may drift from the frame's time before it is moved, and a paused one, in seconds. A
// smaller drift of a playing video is taken back by playing it a little faster or slower, by at most CORRECTION of
// its rate, over about CATCH_UP seconds, as a seek would stutter.
const PLAYING_DRIFT = 0.25;
const PAUSED_DRIFT = 0.02;
const CORRECTION = 0.1;
const CATCH_UP = 0.5;
const SETTLED = 0.01;

export class ExtraVideos {
    #container;
    #items = [];
    #generation = 0;
    #enabled = true;
    changed = false;

    #redraw;

    // `redraw` asks for another frame, as a paused stage draws only on request.
    constructor(container, redraw = () => {}) {
        this.#container = container;
        this.#redraw = redraw;
    }

    // Keep object URLs to re-enable without re-reading the archive, but release the media decoders.
    set enabled(value) {
        if (this.#enabled === value) return;
        this.#enabled = value;
        for (const item of this.#items) {
            if (!item.video) continue;
            if (value) item.video.src = item.url;
            else this.#detach(item);
        }
        this.changed = true;
    }

    #detach(item) {
        item.clip = null;
        item.frame.hidden = true;
        item.video.pause();
        item.video.removeAttribute("src");
        item.video.load();
    }

    // Open the videos `paths`, by their place in the file, from their bytes `files`.
    async load(paths = [], files = [], enabled = this.#enabled) {
        this.clear();
        this.#enabled = enabled;
        const generation = this.#generation;
        for (const [index, path] of paths.entries()) {
            const bytes = files[index];
            if (!bytes) {
                this.#items.push({ path });
                continue;
            }
            const extension = path.split(".").pop().toLowerCase();
            const blob = new Blob([bytes], { type: TYPES[extension] ?? "application/octet-stream" });
            if (generation !== this.#generation) return;
            const frame = document.createElement("div");
            const video = document.createElement("video");
            Object.assign(video, { muted: true, playsInline: true, preload: "auto", disablePictureInPicture: true });
            video.setAttribute("aria-hidden", "true");
            const item = { path, url: URL.createObjectURL(blob), frame, video, clip: null };
            video.addEventListener("loadedmetadata", () => {
                if (!this.#enabled || generation !== this.#generation) return;
                const duration = Number.isFinite(video.duration) && video.duration > 0 ? video.duration : null;
                item.clip = [duration, video.videoWidth, video.videoHeight];
                this.changed = true;
                this.#redraw();
            });
            // A picture that arrives while the song is paused shows on the next frame.
            for (const event of ["loadeddata", "seeked"]) {
                video.addEventListener(event, () => {
                    if (this.#enabled && generation === this.#generation && video.paused) this.#redraw();
                });
            }
            if (this.#enabled) video.src = item.url;
            frame.hidden = true;
            frame.append(video);
            this.#container.append(frame);
            this.#items.push(item);
        }
        this.changed = true;
    }

    clear() {
        this.#generation++;
        for (const item of this.#items) {
            if (item.video && this.#enabled) this.#detach(item);
            item.frame?.remove();
            if (item.url) URL.revokeObjectURL(item.url);
        }
        this.#items = [];
        this.changed = true;
    }

    // What the page knows of each video the shown chart plays, by `paths`, its place in the file, for the player.
    clips(paths = []) {
        this.changed = false;
        return paths.map((path) => this.#items.find((item) => item.path === path)?.clip ?? null);
    }

    // Show the videos placed by `placed` on a stage `width` stage pixels wide whose canvas is `css` page pixels
    // per stage pixel, at playback `rate` while `playing`. Every other video is hidden and paused.
    render(placed = [], paths = [], css, { playing, rate }) {
        if (!this.#enabled) return;
        const shown = new Set();
        for (const place of placed) {
            const item = this.#items.find((item) => item.path === paths[place.index]);
            if (!item?.video) continue;
            shown.add(item);
            this.#follow(item.video, place.elapsed, playing, rate);
            const ready = item.video.readyState >= 2;
            if (item.frame.hidden === ready) item.frame.hidden = !ready;
            const [w, h] = place.half.map((half) => 2 * half * css);
            const [cx, cy] = place.center.map((value) => value * css);
            Object.assign(item.frame.style, {
                width: w + "px",
                height: h + "px",
                transform: `translate(${cx - w / 2}px, ${cy - h / 2}px) rotate(${place.angle}deg)`,
                opacity: String(place.opacity),
            });
            const [vw, vh] = [w / Math.abs(place.uv[0]), h / Math.abs(place.uv[1])];
            const rgb = place.color.map((channel) => Math.round(channel * 255));
            Object.assign(item.video.style, {
                width: vw + "px",
                height: vh + "px",
                left: (w - vw) / 2 + "px",
                top: (h - vh) / 2 + "px",
                transform: `scale(${Math.sign(place.uv[0])}, ${Math.sign(place.uv[1])})`,
                filter: rgb.every((channel) => channel === 255) ? "" : `url(#${tintFilter(rgb)})`,
            });
        }
        for (const item of this.#items) {
            if (!item.video || shown.has(item)) continue;
            if (!item.frame.hidden) item.frame.hidden = true;
            if (!item.video.paused) item.video.pause();
        }
    }

    // Paint the videos placed by `placed` into `context`, in the stage's pixels, for screen effects (D810).
    // Returns whether any was painted.
    paint(context, placed = [], paths = []) {
        if (!this.#enabled) return false;
        let painted = false;
        for (const place of placed) {
            const video = this.#items.find((item) => item.path === paths[place.index])?.video;
            if (!video || video.readyState < 2 || !video.videoWidth) continue;
            const [hw, hh] = place.half;
            context.save();
            context.translate(...place.center);
            context.rotate(place.angle * Math.PI / 180);
            context.beginPath();
            context.rect(-hw, -hh, 2 * hw, 2 * hh);
            context.clip();
            context.globalAlpha = place.opacity;
            const rgb = place.color.map((channel) => Math.round(channel * 255));
            if (!rgb.every((channel) => channel === 255)) context.filter = `url(#${tintFilter(rgb)})`;
            context.scale(Math.sign(place.uv[0]), Math.sign(place.uv[1]));
            const [vw, vh] = [2 * hw / Math.abs(place.uv[0]), 2 * hh / Math.abs(place.uv[1])];
            context.drawImage(video, -vw / 2, -vh / 2, vw, vh);
            context.restore();
            painted = true;
        }
        return painted;
    }

    // Keep `video` at `elapsed` seconds: playing at `rate` while the song plays, and still otherwise.
    #follow(video, elapsed, playing, rate) {
        const error = video.currentTime - elapsed;
        const drift = Math.abs(error);
        if (playing) {
            if (drift > PLAYING_DRIFT) video.currentTime = elapsed;
            const correction = drift > PLAYING_DRIFT || drift < SETTLED ? 0
                : Math.max(-CORRECTION, Math.min(CORRECTION, error / CATCH_UP));
            const target = rate * (1 - correction);
            if (Math.abs(video.playbackRate - target) > rate * SETTLED / 2) video.playbackRate = target;
            if (video.paused) video.play().catch(() => {});
        } else {
            if (!video.paused) video.pause();
            if (drift > PAUSED_DRIFT && !video.seeking) video.currentTime = elapsed;
        }
    }
}
