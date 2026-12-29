import { SEEK_TOLERANCE } from "./media-clock.mjs";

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
const FRAME_RETRY_MS = 100;
const VP9_DEFAULT_PERIOD = 1 / 25;
export const MEDIA_TICK = 0.000001; // HTML media times can round to microseconds.

// Keep the browser's autonomous video clock inside Rust's sampled interval.
// Without a frame index seek slightly inside an exclusive end because
// media clocks round to microseconds. Indexed seeks pick a picture before
// moving the decoder and can use Rust's exact upper bound.
export function videoWindow(state, elapsed, timing, entering = true, sparse = false) {
    const { rate, visualWait = 0, visualEnd } = state;
    const visual = state.visual ?? state.position;
    const limit = !timing && visualEnd < state.end && state.loop
        ? Math.max(state.loop[0], visualEnd - LAST_FRAME_INSET) : visualEnd;
    const progress = Math.max(0, elapsed) * rate;
    const first = timing?.frames[0] ?? 0;
    const begin = visualWait + Math.max(0, first - visual);
    const end = visualWait + Math.max(0, limit - visual);
    if (progress >= end || limit <= visual) {
        if (timing && limit >= first) return { visual: limit, playing: false, held: true };
        return { visual: limit, playing: false };
    }
    if (progress < begin) {
        const hold = { visual, playing: false, after: (Math.min(begin, end) - progress) / rate };
        // An MP4 edit can start the picture track after the song has begun.
        // Its first block may need a seek when playback becomes visible.
        if ((first > 0 || timing?.delay) && visual < first) hold.held = true;
        return hold;
    }
    const at = visual + progress - visualWait;
    let after = (end - progress) / rate;
    if (timing) {
        // A decoder can present the picture after a long hold early. When B
        // is inside that hold, stop as soon as its final picture is due,
        // even if the worker is still busy drawing the preceding frame.
        const { frames, period } = timing;
        const last = frames[videoFrame(frames, limit)];
        if (limit - last > period + SEEK_TOLERANCE) {
            if (at >= last) return { visual: at, playing: false, held: true };
            after = (last - at) / rate;
        }
    }
    if (timing && (entering || sparse)) {
        const { frames, period } = timing;
        // Seeking into the gap after a block can show the next picture
        // immediately. Hold the current one and wake on the song clock.
        // Rust already excludes B from visualEnd, even at a frame boundary.
        const index = videoFrame(frames, at);
        const next = frames[index + 1];
        if (next === undefined || next > visualEnd) return { visual: at, playing: false, held: true };
        const until = frames[index] + period;
        if (sparse || (at >= until - Math.min(SEEK_TOLERANCE, period / 4) && next > until + SEEK_TOLERANCE)) {
            return { visual: at, playing: false, held: true, after: (next - at) / rate };
        }
    }
    return { visual: at, playing: true, after };
}

export function videoFrame(frames, position) {
    let left = 0, right = frames.length;
    while (left + 1 < right) {
        const mid = (left + right) >> 1;
        if (frames[mid] <= position) left = mid;
        else right = mid;
    }
    return left;
}

function pictureRange(timing, index) {
    const { frames, period } = timing;
    const start = frames[index];
    const gap = (frames[index + 1] ?? timing.end ?? Infinity) - start;
    // In variable-rate MP4, GStreamer can apply the 25 fps default to VP9
    // pictures. Seek past the previous picture's overlap, but never into
    // the next one. Short frames retain their actual presentation interval.
    const previous = index ? start - frames[index - 1] : Infinity;
    const overlap = timing.vp9 && Number.isFinite(gap) && gap >= VP9_DEFAULT_PERIOD && previous < VP9_DEFAULT_PERIOD
        && period < VP9_DEFAULT_PERIOD;
    const span = overlap ? VP9_DEFAULT_PERIOD : Math.min(gap, period);
    const inset = Math.min(SEEK_TOLERANCE, span / 4, overlap ? previous / 4 : Infinity);
    const end = start + span - inset;
    const begin = overlap ? start + span - previous + inset : start + inset;
    return { begin, end };
}

// Hold the most recent presentation timestamp, including when a muted
// soundtrack outlasts the pictures. Stay inside both the block's nominal
// duration and the next timestamp. Rounded adjacent blocks can overlap by
// nearly a millisecond. Allow for that overlap on each side of a seek.
export function pausedVideoTime(timing, position, held) {
    if (!timing || position <= 0) return position;
    const { begin, end } = pictureRange(timing, videoFrame(timing.frames, position));
    // While the song advances within a held picture, reuse an already
    // settled seek inside the same safe interval, including clock rounding.
    if (held >= begin - MEDIA_TICK && held <= end + MEDIA_TICK) return held;
    return Math.max(begin, Math.min(position, end));
}

export class VideoSync {
    #pending;
    #nextRate = -Infinity;
    #nextSeek = -Infinity;
    #rateUntil = -Infinity;
    #factor = 1;
    #fixed = false;
    #playing = false;

    get waiting() {
        return !!this.#pending;
    }

    get target() {
        return this.#pending?.target;
    }

    cancelFrame() {
        if (!this.#pending) return;
        const { video, id, timer, delay, retry } = this.#pending;
        this.#pending = undefined;
        if (id !== undefined) video.cancelVideoFrameCallback(id);
        clearTimeout(delay);
        clearTimeout(retry);
        clearTimeout(timer);
    }

    rateChanged(now) {
        // A blocking native rate change can take longer than the correction
        // interval. Start the interval when the browser acknowledges it.
        if (this.#rateUntil === Infinity) this.#rateUntil = now + RATE_INTERVAL;
    }

    mediaReady() {
        this.#pending?.ready();
    }

    // seeked describes the media clock. The browser may still present an
    // earlier picture, a blank surface, or even a later keyframe on first load.
    seekPaused(video, target, now, present, failed, timing) {
        if (this.#pending?.target === target) return this.mediaReady();
        this.cancelFrame();
        if (!video.requestVideoFrameCallback || !video.cancelVideoFrameCallback) {
            video.currentTime = target;
            return;
        }
        const transition = Math.min(RATE_INTERVAL, this.#rateUntil - now);
        const frame = this.#pending = { video, target, at: target };
        // Chromium may only deliver one callback before seeked with the
        // block timestamp, even if the clock was set inside that picture.
        const index = timing && videoFrame(timing.frames, target);
        const expected = timing ? timing.frames[index] : target;
        // Subtracting an MP4 edit offset can put a one-tick difference a
        // fraction of an ulp over the limit. Allow for both subtractions.
        const tick = MEDIA_TICK + 2 * Number.EPSILON * Math.max(1, target, Math.abs(timing?.offset ?? 0));
        const distance = (time) => Math.min(Math.abs(time - frame.at), Math.abs(time - expected));
        const done = (confirmed = false) => {
            if (this.#pending !== frame) return;
            this.cancelFrame();
            present(confirmed && timing ? expected : undefined);
        };
        const watch = () => {
            const id = video.requestVideoFrameCallback((_, { mediaTime }) => {
                if (this.#pending !== frame || frame.id !== id) return;
                // An exact frame can arrive before seeked and never arrive again.
                frame.early = video.seeking || video.readyState < 2;
                // Some MP4 decoders report the media clock before the edit
                // list was applied. Match only this picture or this exact seek.
                const shifted = mediaTime - (timing?.offset ?? 0);
                frame.time = distance(shifted) <= tick ? shifted : mediaTime;
                // The clock can settle before WebKit reports a queued picture
                // from the previous seek. With an index we know its interval
                // has already ended. Keep listening and preserve the retry.
                if (timing && frame.time < expected - tick) frame.time = undefined;
                if (frame.early || frame.delay !== undefined || frame.time === undefined) watch();
                else frame.ready();
            });
            frame.id = id;
        };
        const seek = () => {
            if (frame !== this.#pending) return;
            try {
                video.currentTime = frame.at;
                watch();
            } catch {
                this.cancelFrame();
                failed();
            }
        };
        frame.ready = () => {
            if (frame.delay !== undefined || video.seeking || video.readyState < 2) return;
            const drift = Math.abs(video.currentTime - frame.at);
            // Playback can catch up gradually. A paused picture whose presentation
            // timestamp lies beyond the target can never cover that instant.
            const late = frame.time > frame.at + tick;
            const tolerance = transition > 0 ? tick : SEEK_TOLERANCE;
            if (video.paused && !frame.retried && (late || drift > tolerance)) {
                if (transition > 0) {
                    // Another seek can leave the same running decoder in place.
                    // Reopen this local source once. The metadata handler reads
                    // the latest position, including any newer user request.
                    this.#rateUntil = -Infinity;
                    this.cancelFrame();
                    try {
                        video.load();
                    } catch {
                        failed();
                    }
                    return;
                }
                frame.retried = true;
                frame.time = undefined;
                video.cancelVideoFrameCallback(frame.id);
                seek();
                return;
            }
            const exact = distance(frame.time) <= tick && drift <= tick;
            if (frame.time !== undefined && (!frame.early || exact)) done(exact);
            else frame.deferred?.();
        };
        // After a rate change WebKit can keep advancing the decoder behind a
        // frozen clock. Check the latest picture once the rate transition ends.
        if (transition > 0) {
            frame.delay = setTimeout(() => {
                if (frame !== this.#pending) return;
                frame.delay = undefined;
                frame.ready();
            }, Math.ceil(transition * 1000));
        }
        seek();
        // WebKit can finish a seek near the end of a reordered MP4 track
        // without ever decoding the requested picture. An identical seek
        // can be ignored. Retry once inside this same picture, keeping the
        // original song position and the presentation deadline.
        if (this.#pending === frame && timing?.offset && transition <= 0) {
            const retry = () => {
                if (frame !== this.#pending || frame.retried || !video.paused) return;
                // Never overlap a slow seek. Give an exact callback that
                // arrived early priority when seeked finally arrives.
                if (video.seeking) {
                    frame.deferred = retry;
                    return;
                }
                frame.deferred = undefined;
                const { begin, end } = pictureRange(timing, index);
                const step = Math.min(SEEK_TOLERANCE / 2, (end - begin) / 2);
                const at = target > (begin + end) / 2 ? target - step : target + step;
                if (step <= MEDIA_TICK || at < begin || at > end || at >= video.duration) return;
                frame.retried = true;
                frame.at = at;
                frame.time = undefined;
                video.cancelVideoFrameCallback(frame.id);
                seek();
            };
            frame.retry = setTimeout(retry, FRAME_RETRY_MS);
        }
        // Some engines suppress callbacks while the cover is visible.
        if (this.#pending === frame) frame.timer = setTimeout(done, PRESENT_TIMEOUT_MS);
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
    adjust(video, target, rate, observed, now, playing, jumped) {
        // Pause may have run inside the gesture before the worker replied. A
        // queued picture can still advance even after currentTime has frozen.
        const verifyPause = !playing && (this.#playing || now < this.#rateUntil);
        this.#playing = playing;
        const continuous = playing && !jumped;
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
                if (!video.paused) this.#rateUntil = Infinity;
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
        return { seek, limited, verifyPause };
    }
}
