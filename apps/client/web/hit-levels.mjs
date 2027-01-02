// Relative hit gains in the same worker order as HitGroup::ALL. A chord can share one sample (D919).
import options from "./options.mjs";

export const hitKeys = options.hitGroups.map(({ id }) => "hitLevels." + id);

// Build one ordered schedule per view. Keep the chart's note count and sound-source report intact.
const fireworkGroup = hitKeys.indexOf("hitLevels.firework");
export const touchMask = 1 << hitKeys.indexOf("hitLevels.touch");
export function playbackCues({ sounds, firework, fireworkTimes }) {
    if (!firework || !fireworkTimes.length) return sounds;
    const bursts = fireworkTimes.map(at => [at, at, firework, -1, fireworkGroup]);
    return sounds.concat(bursts).sort((a, b) => a[0] - b[0]);
}

export class HitFaders {
    #gains = [];
    #voices = new Map();

    change(viewValue, now) {
        const gains = hitKeys.map(key => (viewValue(key) ?? 100) / 100);
        if (gains.every((value, i) => value === this.#gains[i])) return;
        this.#gains = gains;
        for (const voice of this.#voices.values()) {
            // A queued note still follows all changes. Once heard, a group that was silent at its
            // onset cannot revive the tail of a long clip, even if another action shared the clip.
            if (!voice.sustained && voice.when <= now) voice.groups &= voice.active;
            this.#apply(voice, now);
        }
    }

    add(source, trim, groups, when, sustained = false) {
        const voice = { trim, groups, when, sustained };
        this.#apply(voice);
        this.#voices.set(source, voice);
    }

    #apply(voice, now) {
        let gain = 0;
        voice.active = 0;
        for (let i = 0; i < this.#gains.length; ++i) {
            const bit = 1 << i;
            if ((voice.groups & bit) && this.#gains[i]) {
                voice.active |= bit;
                gain = Math.max(gain, this.#gains[i]);
            }
        }
        const param = voice.trim.gain;
        if (gain === voice.gain) return;
        voice.gain = gain;
        if (now === undefined || now < voice.when || !param.cancelScheduledValues) {
            param.value = gain;
            return;
        }
        // Match the native two-millisecond ramp. Retargeting mid-ramp keeps the instantaneous gain.
        const current = param.value;
        param.cancelScheduledValues(now);
        param.setValueAtTime(current, now);
        param.linearRampToValueAtTime(gain, now + 0.002);
    }

    end(source) {
        this.#voices.delete(source);
    }

    clear() {
        this.#voices.clear();
    }
}
