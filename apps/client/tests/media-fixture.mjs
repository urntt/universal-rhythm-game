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

function mediaElements() {
    return {
        music: new Track(),
        movie: Object.assign(new Track(), { videoWidth: 64, videoHeight: 36, hidden: true, muted: true }),
        illustration: Object.assign(new Track(), { hidden: true }),
        cover: Object.assign(new Track(), { src: "./icon.svg" }),
        notice: { hidden: true, textContent: "" },
        player: {},
    };
}

const elements = mediaElements();
const { music, movie } = elements;

// The mixer binds DOM nodes when its module loads. Reset their state without replacing those references.
export function resetMedia() {
    elements.notice.onclick?.();
    for (const [id, values] of Object.entries(mediaElements())) {
        const node = elements[id];
        for (const key of Object.keys(node)) delete node[key];
        Object.assign(node, values);
    }
    tones.length = 0;
}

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
