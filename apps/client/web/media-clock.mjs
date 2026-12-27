// Adjust the host's position estimate, never playbackRate or the media cursor.
// A blocked decoder must still accumulate error and reach the player's resync guard.
const MAX_SLEW = 0.125;
export const SEEK_TOLERANCE = 0.002;

// A seek past B leaves the loop inactive until a seek back into it.
// The song may have become shorter since the range was selected.
export function loopEnd({ loop, end, position }) {
    if (!loop) return Infinity;
    const stop = Math.min(loop[1], end);
    return loop[0] < stop && position < stop ? stop : Infinity;
}

export class MediaClock {
    #since = 0;
    #offset = 0;
    #pending = 0;
    #previous;

    read(wall) {
        const limit = Math.max(0, wall - this.#since) * MAX_SLEW;
        return wall + this.#offset + Math.max(-limit, Math.min(limit, this.#pending));
    }

    reset(wall, position = this.read(wall)) {
        this.#offset = position - wall;
        this.#since = wall;
        this.#pending = 0;
        this.#previous = undefined;
    }

    follow(state, { now, wall, audible }, received) {
        const last = this.#previous;
        this.reset(received);
        // Only Rust's accepted, advancing samples in the same lap can steer the clock.
        if (state.resync !== false || !state.playing || state.at !== audible) return;
        this.#previous = state.at;
        if (last == null || state.at <= last) return;
        // Both positions belong to the request. The old correction kept running
        // during the worker round trip, so aim for an absolute offset, not a delta.
        const target = now - wall + (state.at - state.position) / state.rate;
        this.#pending = target - this.#offset;
    }

    // A later observation can bring a pending boundary closer. Wake conservatively
    // and check the actual position before wrapping or starting a track.
    earliest(seconds) {
        return seconds / (1 + MAX_SLEW);
    }
}
