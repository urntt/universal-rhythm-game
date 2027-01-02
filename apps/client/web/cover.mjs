import options from "./options.mjs";

// The original image owns decoding, the header thumbnail and the fallback for unavailable video.
// Only the softened backdrop is a canvas. Use the player's worker for the same filter as desktop.
export class CoverBackdrop {
    #image;
    #filter;
    #changed;
    #fail;
    #pending;
    #canvas;
    #mode;

    constructor(image, filter, changed, fail) {
        this.#image = image;
        this.#filter = filter;
        this.#changed = changed;
        this.#fail = fail;
        image?.addEventListener?.("load", () => this.set(this.#mode));
    }

    get source() {
        return this.#canvas ?? this.#image;
    }

    set(mode) {
        this.#mode = mode;
        const image = this.#image;
        const src = image?.getAttribute?.("src");
        if (src && this.#pending?.src === src && this.#pending.mode === mode) return;
        this.#pending = undefined;
        if (this.#canvas) {
            this.#canvas.remove();
            this.#canvas.width = this.#canvas.height = 0;
            this.#canvas = undefined;
            this.#changed();
        }
        if (!src || !mode || mode === "off" || !image.complete || !image.naturalWidth || !image.naturalHeight) return;
        const job = this.#pending = { src, mode };
        this.#prepare(job).catch(() => {
            // Stay on the unfiltered cover. Retry only on a new selection or an explicit mode change.
            if (this.#current(job)) this.#fail();
        });
    }

    #current(job) {
        return this.#pending === job && this.#image.getAttribute("src") === job.src;
    }

    async #prepare(job) {
        const image = this.#image;
        const scale = options.coverEdge / Math.max(image.naturalWidth, image.naturalHeight);
        const width = Math.max(1, Math.round(image.naturalWidth * scale));
        const height = Math.max(1, Math.round(image.naturalHeight * scale));
        const canvas = image.ownerDocument.createElement("canvas");
        Object.assign(canvas, { width, height, className: "soft-artwork" });
        canvas.setAttribute("aria-hidden", "true");
        const context = canvas.getContext("2d");
        context.drawImage(image, 0, 0, width, height);
        const pixels = new Uint8Array(context.getImageData(0, 0, width, height).data.buffer);
        const result = await this.#filter({ width, height, mode: job.mode, pixels });
        if (!this.#current(job)) return;
        const output = context.createImageData(width, height);
        if (result.length !== output.data.length) throw Error("Invalid blurred artwork");
        output.data.set(result);
        context.putImageData(output, 0, 0);
        image.after(canvas);
        this.#canvas = canvas;
        this.#changed();
    }
}
