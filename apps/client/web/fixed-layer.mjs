// At most one single-sample RGBA8 image (16 MiB). A larger stage can still
// draw the original list, with no reduction in resolution or effects.
const MAX_SIDE = 2048;
export const BOX_MARGIN = 1;
export const TRIANGLE = -1;

function bounds(data, stride, width, height) {
    let left = width, right = 0, top = height, bottom = 0;
    for (let i = 0; i < data.length; i += stride) {
        const x = data[i], y = data[i + 1];
        if (data[i + 6] === TRIANGLE) {
            left = Math.min(left, x, x + data[i + 2], x + data[i + 4]);
            right = Math.max(right, x, x + data[i + 2], x + data[i + 4]);
            top = Math.min(top, y, y + data[i + 3], y + data[i + 5]);
            bottom = Math.max(bottom, y, y + data[i + 3], y + data[i + 5]);
            continue;
        }
        const c = Math.abs(data[i + 2]), s = Math.abs(data[i + 3]);
        // Include the vertex shader's antialias margin before rotating each box.
        const w = data[i + 4] + BOX_MARGIN, h = data[i + 5] + BOX_MARGIN;
        const dx = c * w + s * h, dy = s * w + c * h;
        left = Math.min(left, x - dx);
        right = Math.max(right, x + dx);
        top = Math.min(top, y - dy);
        bottom = Math.max(bottom, y + dy);
    }
    const x = Math.max(0, Math.floor(left));
    // WebGL viewport and blit coordinates start at the lower left.
    const y = Math.max(0, height - Math.ceil(bottom));
    const w = Math.min(width, Math.ceil(right)) - x;
    const h = height - Math.max(0, Math.floor(top)) - y;
    return { x, y, w, h };
}

function matches(saved, data, length, width, height) {
    if (!saved || saved.width !== width || saved.height !== height || saved.prefix.length !== length) return false;
    for (let i = 0; i < length; ++i) {
        if (data[i] !== saved.prefix[i]) return false;
    }
    return true;
}

export function fixedLayer(gl, stride, submit) {
    let saved;

    function clear() {
        if (saved?.target) {
            gl.deleteFramebuffer(saved.target.framebuffer);
            gl.deleteRenderbuffer(saved.target.image);
        }
        saved = undefined;
    }

    function prepare(prefix, width, height) {
        const { x, y, w, h } = bounds(prefix, stride, width, height);
        // Resizing the player invalidates the pixels, but the attachment is
        // still complete. Rechecking it can stall playback on the GPU.
        const cacheable = w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE;
        const previous = saved?.target;
        const reuse = cacheable && previous && w <= previous.w && h <= previous.h;
        if (!reuse) clear();
        saved = { prefix, width, height, x, y, w, h };
        if (!cacheable) return;
        const framebuffer = reuse ? previous.framebuffer : gl.createFramebuffer();
        const image = reuse ? previous.image : gl.createRenderbuffer();
        try {
            if (!framebuffer || !image) {
                console.warn("Static stage buffer unavailable. Drawing the full list.");
                return;
            }
            gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
            if (!reuse) {
                gl.bindRenderbuffer(gl.RENDERBUFFER, image);
                gl.renderbufferStorage(gl.RENDERBUFFER, gl.RGBA8, w, h);
                gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, image);
                if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
                    console.warn("Static stage buffer incomplete. Drawing the full list.");
                    return;
                }
            }
            // Shift the viewport by whole pixels. Keep the shader's original
            // projection and coverage, including at odd viewport sizes.
            gl.viewport(-x, -y, width, height);
            gl.clear(gl.COLOR_BUFFER_BIT);
            submit(prefix);
            saved.target = reuse ? previous : { framebuffer, image, w, h };
        } finally {
            if (!reuse) gl.bindRenderbuffer(gl.RENDERBUFFER, null);
            gl.bindFramebuffer(gl.FRAMEBUFFER, null);
            gl.viewport(0, 0, width, height);
            // Keep the key even after failure. Do not allocate again on every frame.
            if (!saved.target) {
                if (framebuffer) gl.deleteFramebuffer(framebuffer);
                if (image) gl.deleteRenderbuffer(image);
            }
        }
    }

    return {
        bytes() {
            const target = saved?.target;
            return target ? target.w * target.h * 4 : 0;
        },
        draw(data, count, width, height, counts) {
            if (!count) {
                clear();
                return data;
            }
            const length = count * stride;
            if (!matches(saved, data, length, width, height)) {
                prepare(data.slice(0, length), width, height);
            }
            const { target, x, y, w, h } = saved;
            if (!target) return data;
            gl.bindFramebuffer(gl.READ_FRAMEBUFFER, target.framebuffer);
            gl.blitFramebuffer(0, 0, w, h, x, y, x + w, y + h, gl.COLOR_BUFFER_BIT, gl.NEAREST);
            if (counts) counts.blits++;
            gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null);
            return data.subarray(length);
        },
        clear,
    };
}
