// Decode only the selected clips. Previously scheduled sources own their original AudioBuffer (D850).
export const MAX_HITSOUND_SECONDS = 2;

async function decode(bytes) {
    const context = new OfflineAudioContext(1, 1, 48000);
    const audio = await context.decodeAudioData(bytes.buffer);
    if (!audio.length || !audio.numberOfChannels) throw Error("empty recording");
    // Retain at most two seconds of mono PCM, independently of how long the selected file was.
    const length = Math.min(audio.length, MAX_HITSOUND_SECONDS * audio.sampleRate);
    const result = context.createBuffer(1, length, audio.sampleRate);
    const out = result.getChannelData(0);
    const left = audio.getChannelData(0);
    const right = audio.numberOfChannels > 1 ? audio.getChannelData(1) : left;
    for (let i = 0; i < length; i++) out[i] = (left[i] + right[i]) * 0.5;
    return result;
}

export class SkinAudio {
    #roles = new Map();
    #playerFirst;
    ready;

    constructor({ sounds = [], soundPriority } = {}, previous, decoder = decode) {
        this.#playerFirst = soundPriority === "player";
        this.ready = Promise.all(sounds.map(async (sound) => {
            const { code, id, bytes } = sound;
            delete sound.bytes;
            this.#roles.set(code, sound);
            if (!id || sound.problem) return;
            const cached = previous?.#roles.get(code);
            try {
                // A priority or graphics change need not decode the same clip again. A repaired
                // archive may have the original ID, so failed decodes are always retried.
                sound.pending = cached?.id === id && !cached.problem ? cached.pending : decoder(bytes);
                sound.buffer = await sound.pending;
                if (!sound.buffer) throw Error("no recording");
            } catch {
                sound.problem = "invalid";
            }
        }));
    }

    // The caller passes only a decoded chart buffer. A reserved Phira name changes the requested
    // role and never pretends to be a file in the chart.
    resolve(code, chart) {
        const sample = this.#roles.get(code);
        if (sample?.buffer && (this.#playerFirst || !chart)) return sample;
        return chart ? { buffer: chart, gain: 1 } : undefined;
    }

    report(cues, recordings) {
        const rows = new Map();
        for (const [, , code, index] of cues) {
            const sample = this.#roles.get(code);
            if (!sample) continue;
            const row = rows.get(code) ?? { code, chart: 0, player: 0, builtin: 0, damaged: 0 };
            const chart = index >= 0 ? recordings[index] : undefined;
            const result = this.resolve(code, chart);
            if (result === sample) row.player++;
            else if (result) row.chart++;
            else row.builtin++;
            if (index >= 0 && !chart) row.damaged++;
            rows.set(code, row);
        }
        return [...rows.values()];
    }
}
