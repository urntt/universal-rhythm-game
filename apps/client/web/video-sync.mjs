// Time errors are in output seconds unless stated otherwise. A browser can spend
// longer seeking a keyframe than playing through a small difference in position.
const BEGIN_CORRECTION = 0.025;
const END_CORRECTION = 0.008;
const RATE_INTERVAL = 0.1;
const MIN_RATE_CHANGE = 0.03;
const SETTLE_TIME = 0.35;
const CATCH_UP_TIME = 0.5;
const MAX_CORRECTION = 0.16;
const SEEK_THRESHOLD = 0.25;
const MAX_SONG_DRIFT = 0.5;
export const LAST_FRAME_INSET = 0.001;
const PRESENT_TIMEOUT_MS = 250;
const MEDIA_TICK = 0.000001; // HTML media times can round to microseconds.

// Keep the browser's autonomous video clock inside Rust's sampled interval.
// Seek slightly inside an exclusive end because media clocks round to whole
// microseconds. Even a shorter loop must stay on its own side of A.
export function videoWindow(state, elapsed) {
    const { rate, visualWait = 0, visualEnd } = state;
    const visual = state.visual ?? state.position;
    const limit = visualEnd < state.end && state.loop
        ? Math.max(state.loop[0], visualEnd - LAST_FRAME_INSET) : visualEnd;
    const progress = Math.max(0, elapsed) * rate;
    const begin = visualWait + Math.max(0, -visual);
    const end = visualWait + Math.max(0, limit - visual);
    if (progress >= end || limit <= visual) return { visual: limit, playing: false };
    if (progress < begin) return { visual, playing: false, after: (begin - progress) / rate };
    return { visual: visual + progress - visualWait, playing: true, after: (end - progress) / rate };
}

export class VideoSync {
    #pending;
    #nextRate = -Infinity;
    #nextSeek = -Infinity;
    #factor = 1;
    #fixed = false;

    get waiting() {
        return !!this.#pending;
    }

    cancelFrame() {
        if (!this.#pending) return;
        const { video, id, timer } = this.#pending;
        this.#pending = undefined;
        video.cancelVideoFrameCallback(id);
        clearTimeout(timer);
    }

    // A paused decoder may submit the target before seeked or canplay and never
    // submit it again. Require the clock and the submitted frame to agree.
    acceptEarlyFrame() {
        const frame = this.#pending;
        if (!frame?.matched) return;
        const { video, target } = frame;
        if (!video.seeking && video.readyState >= 2 && Math.abs(video.currentTime - target) <= MEDIA_TICK) {
            this.cancelFrame();
        }
    }

    // seeked describes the media clock. The browser may still present an
    // earlier picture, a blank surface, or even a later keyframe on first load.
    watchFrame(video, target, present, failed) {
        this.cancelFrame();
        if (!video.requestVideoFrameCallback || !video.cancelVideoFrameCallback) return;
        const frame = this.#pending = { video, target };
        const done = () => {
            if (this.#pending !== frame) return;
            this.cancelFrame();
            present();
        };
        const check = (_, { mediaTime }) => {
            if (this.#pending !== frame) return;
            frame.matched = Math.abs(mediaTime - target) <= MEDIA_TICK;
            if (!video.seeking && video.readyState >= 2) {
                if (mediaTime <= target + SEEK_THRESHOLD || frame.retried || !video.paused) return done();
                frame.retried = true;
                try {
                    video.currentTime = target;
                } catch {
                    this.cancelFrame();
                    failed();
                    return;
                }
            }
            frame.id = video.requestVideoFrameCallback(check);
        };
        frame.id = video.requestVideoFrameCallback(check);
        // Some engines suppress callbacks while the cover is visible.
        frame.timer = setTimeout(done, PRESENT_TIMEOUT_MS);
    }

    get nextCorrection() {
        return this.#factor === 1 ? Infinity : this.#nextRate;
    }

    settled(now) {
        this.#nextSeek = now + SETTLE_TIME;
        this.#nextRate = now;
        this.#factor = 1;
    }

    // Compare clocks sampled together, before the worker prepared the frame.
    // Keep the current position for small errors and always honor explicit jumps.
    adjust(video, target, rate, observed, now, continuous) {
        const error = target - (observed ?? video.currentTime);
        const drift = error / rate;
        const late = Math.abs(drift) > SEEK_THRESHOLD || Math.abs(error) > MAX_SONG_DRIFT;
        const seek = continuous && !video.seeking && late && now >= this.#nextSeek;
        if (!continuous || seek || video.seeking) {
            this.#nextRate = now;
            this.#factor = 1;
        } else if (now >= this.#nextRate && !this.#fixed) {
            // Changing speed can interrupt a decoder briefly. Keep a correction until
            // the clocks nearly agree, unless the error grows or changes direction.
            const change = Math.max(-MAX_CORRECTION, Math.min(MAX_CORRECTION, drift / CATCH_UP_TIME));
            const active = this.#factor - 1;
            if (Math.abs(drift) <= END_CORRECTION || drift * active < 0) this.#factor = 1;
            const stronger = Math.abs(change) >= Math.abs(this.#factor - 1) + MIN_RATE_CHANGE;
            if (Math.abs(drift) > BEGIN_CORRECTION && stronger) {
                this.#factor = 1 + change;
            }
            this.#nextRate = now + RATE_INTERVAL;
        }

        const corrected = rate * this.#factor;
        let limited = false;
        if (video.playbackRate !== corrected) {
            try {
                video.playbackRate = corrected;
            } catch (error) {
                if (this.#factor === 1 || error.name !== "NotSupportedError") throw error;
                // Some decoders only support a subset of playback rates. Keep the
                // user's original rate and fall back to occasional position changes.
                this.#fixed = true;
                limited = true;
                this.#factor = 1;
                if (video.playbackRate !== rate) video.playbackRate = rate;
            }
        }
        return { seek, limited };
    }
}
