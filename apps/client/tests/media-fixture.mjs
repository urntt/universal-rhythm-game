// Set up the mock DOM before importing modules that bind media elements at startup.
class Track {
    static NETWORK_LOADING = 2;
    currentTime = 0;
    duration = NaN;
    paused = true;
    readyState = 3;
    removeAttribute(key) { delete this[key]; }
    hasAttribute(key) { return key in this; }
    pause() { this.paused = true; }
    play() { this.paused = false; return Promise.resolve(); }
    load() { this.duration = NaN; this.currentTime = 0; }
}

const tones = [];
class Audio {
    state = "running";
    currentTime = 2;
    createOscillator() {
        const source = {
            frequency: { setValueAtTime() {}, exponentialRampToValueAtTime() {} },
            connect(node) { this.output = node; return node; },
            start(when) { tones.push({ when, source }); },
            stop(when) { this.stopAt = when; },
        };
        return source;
    }
    createGain() {
        return {
            gain: {
                value: 1,
                setValueAtTime() {},
                linearRampToValueAtTime(peak) { this.peak = peak; },
                exponentialRampToValueAtTime() {},
            },
            connect(node) { this.output = node; return node; },
        };
    }
}

const music = new Track();
const movie = Object.assign(new Track(), { videoWidth: 64, videoHeight: 36 });
const elements = { music, movie, illustration: new Track(), cover: new Track(), notice: {}, player: {} };
globalThis.HTMLMediaElement = Track;
globalThis.document = { documentElement: { lang: "en" }, getElementById: (id) => elements[id] };
globalThis.window = globalThis;
globalThis.AudioContext = Audio;
const prefs = { music: 70, hits: 20, guide: 0, pitch: true };
const frame = { playing: true, position: 5.25, at: 5.25, visual: 5.5, auto: true, rate: 2, end: 12, laps: 0 };

// Peak of the existing envelope after downstream volume controls, without starting another source.
export function tonePeak(source) {
    let stage = source.output;
    let level = stage.gain.peak;
    while (stage.output?.gain) {
        stage = stage.output;
        level *= stage.gain.value;
    }
    return level;
}

export { Audio, elements, frame, movie, music, prefs, tones };
