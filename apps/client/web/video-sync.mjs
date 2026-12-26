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

export class VideoSync {
    #nextRate = -Infinity;
    #nextSeek = -Infinity;
    #factor = 1;
    #fixed = false;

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
