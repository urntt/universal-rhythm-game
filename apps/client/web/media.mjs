import { logEvent } from "./journal.mjs";
import { $, notice, t } from "./ui.mjs";

const music = $("music");
const movie = $("movie");
const cover = $("cover");
const illustration = $("illustration");
const types = {
    ogg: "audio/ogg", opus: "audio/ogg", mp3: "audio/mpeg", wav: "audio/wav", flac: "audio/flac",
    m4a: "audio/mp4", aac: "audio/aac", mp4: "video/mp4", webm: "video/webm", mov: "video/quicktime",
    jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", webp: "image/webp", gif: "image/gif",
};

export function mediaBlob(name, bytes) {
    const type = types[name.split(".").pop().toLowerCase()] || "application/octet-stream";
    return new Blob([bytes], { type });
}

export async function waveform(bytes, count = 2400) {
    const context = new OfflineAudioContext(1, 1, 12000);
    const decoded = await context.decodeAudioData(bytes.slice().buffer);
    const peaks = new Float32Array(count);
    for (let channel = 0; channel < decoded.numberOfChannels; channel++) {
        const data = decoded.getChannelData(channel);
        for (let i = 0; i < data.length; ++i) {
            const index = Math.floor(i * count / data.length);
            peaks[index] = Math.max(peaks[index], Math.abs(data[i]));
        }
    }
    return { duration: decoded.duration, peaks };
}

// Estimate when each scheduled sample reaches the output device. A suspended context or a stale
// timestamp must never turn the trial into a free-running wall clock.
function trialClock(audio, start) {
    const latency = [audio.baseLatency, audio.outputLatency]
        .reduce((sum, value) => sum + (Number.isFinite(value) && value > 0 ? value : 0), 0);
    let previous = start;
    let lastProgress = performance.now();
    let elapsed = 0;
    return () => {
        const now = performance.now();
        const head = audio.currentTime;
        if (head > previous) lastProgress = now;
        if (audio.state !== "running" || head < previous || now - lastProgress > 1000) {
            throw Error(t("音频已中断，请重新开始。", "Audio interrupted. Start the trial again."));
        }
        previous = head;
        const sample = audio.getOutputTimestamp?.();
        const age = now - sample?.performanceTime;
        const fresh = age >= 0 && age < 250 && sample.contextTime > 0 && sample.contextTime <= head;
        const audible = fresh ? Math.min(head, sample.contextTime + age / 1000) : head - latency;
        elapsed = Math.max(elapsed, audible - start);
        return elapsed;
    };
}

// Keep a short lookahead in output time. Re-seeking or changing rate cancels already queued tones.
export class Mixer {
    #audio;
    #queued = new Set();
    #through;
    #urls = [];
    #muted = new Set();
    #laps = 0;
    #state;
    #generation = 0;

    constructor(prefs) {
        this.prefs = prefs;
        this.volume();
    }

    volume() {
        music.volume = this.prefs.music / 100;
        music.preservesPitch = this.prefs.pitch;
        if (!this.prefs.hits && !this.prefs.guide) this.cancel();
    }

    unlock() {
        if (!window.AudioContext) return;
        this.#audio ??= new AudioContext();
        if (this.#audio.state === "suspended") this.#audio.resume().catch(() => {
            notice(t("浏览器暂时无法播放打击音", "Hit sounds are unavailable in this browser"));
        });
    }

    // A paused chart can redraw while the dialog is open. Keep its cue queue separate so that a
    // resize, a late waveform, or a video metadata update cannot silently cancel the trial.
    async calibration(beats, signal) {
        if (!this.prefs.music) {
            throw Error(t("请先调高音乐音量。", "Turn up Music first."));
        }
        if (!window.AudioContext) {
            throw Error(t("此浏览器无法播放校准音。", "This browser cannot play the calibration tones."));
        }
        const audio = this.#audio ??= new AudioContext();
        if (audio.state !== "running") await audio.resume();
        signal.throwIfAborted();
        const start = audio.currentTime;
        const elapsed = trialClock(audio, start);
        elapsed();
        const queue = new Set();
        const stop = () => {
            for (const tone of queue) tone.stop();
            queue.clear();
        };
        signal.addEventListener("abort", stop, { once: true });
        try {
            for (const beat of beats) this.#tone(start + beat, 1410, this.prefs.music, "sine", queue);
            return elapsed;
        } catch (error) {
            stop();
            throw error;
        }
    }

    cancel() {
        for (const tone of this.#queued) tone.stop();
        this.#queued.clear();
        this.#through = undefined;
    }

    pause() {
        this.#state = undefined;
        this.cancel();
        music.pause();
        movie.pause();
    }

    clear() {
        ++this.#generation;
        this.pause();
        this.#muted.clear();
        this.#laps = 0;
        for (const element of [music, movie, illustration, cover]) {
            element.onloadedmetadata = element.onerror = null;
            element.removeAttribute("src");
            if (element instanceof HTMLMediaElement) element.load();
        }
        for (const url of this.#urls) URL.revokeObjectURL(url);
        this.#urls.length = 0;
        cover.src = "./icon.svg";
        movie.hidden = illustration.hidden = true;
    }

    load(info, media, duration, peaks) {
        this.clear();
        const generation = this.#generation;
        for (const [key, target] of [["music", music], ["video", movie], ["illustration", illustration]]) {
            const bytes = media[key];
            if (!bytes) continue;
            const url = URL.createObjectURL(mediaBlob(info.media[key], bytes));
            this.#urls.push(url);
            target.onerror = () => {
                if (generation !== this.#generation) return;
                this.#muted.add(target);
                if (target !== music) target.hidden = true;
                if (target === illustration) cover.src = "./icon.svg";
                logEvent("mediaSkipped");
                notice(t("媒体解码失败，继续看谱。", "Unsupported media. Preview continues. ") + info.media[key]);
            };
            if (target === music) {
                music.onloadedmetadata = () => {
                    if (Number.isFinite(music.duration)) duration(music.duration);
                };
                waveform(bytes).then((data) => {
                    if (generation === this.#generation) peaks(data);
                }).catch(() => {
                    if (generation === this.#generation) {
                        notice(t("无法生成波形，已保留音符密度", "Waveform unavailable. Note density is still shown."));
                    }
                });
            } else {
                target.hidden = false;
                if (target === illustration) cover.src = url;
                if (target === movie) {
                    movie.onloadedmetadata = () => {
                        if (generation === this.#generation && this.#state) this.#syncTrack(movie, this.#state, true);
                    };
                }
            }
            target.src = url;
        }
        if (!media.music) {
            logEvent("mediaSkipped");
            notice(t("找不到音乐，已启用无声预览", "Music unavailable. Silent preview enabled."));
        }
    }

    audible() {
        if (music.paused || music.seeking || music.readyState < 2 || this.#muted.has(music)) return undefined;
        return music.currentTime;
    }

    sync(state, force = false) {
        const wrapped = this.#laps !== state.laps;
        const jumped = force || wrapped || state.resync;
        this.#laps = state.laps;
        this.#state = state;
        if (jumped || !state.playing) {
            this.cancel();
            if (state.playing) {
                // A lap can begin between two frames. Include A even if the first frame is just after it.
                const looped = wrapped && !force && state.loop && state.laps > 0;
                this.#through = looped ? state.loop[0] : state.at ?? state.position;
            }
        }
        this.#syncTrack(music, state, jumped);
        this.#syncTrack(movie, state, jumped);
    }

    #syncTrack(track, state, jumped) {
        if (!track.hasAttribute("src") || this.#muted.has(track) || !Number.isFinite(track.duration)) return;
        const position = track === movie ? state.visual ?? state.position : state.position;
        const where = Math.min(Math.max(0, position), track.duration);
        const playing = state.playing && position >= 0 && position < track.duration;
        if (track.playbackRate !== state.rate) track.playbackRate = state.rate;
        const drift = Math.abs(track.currentTime - where);
        const starting = playing && track.paused;
        // The Rust clock rejects stale audio observations. Only the independent video needs a drift check here.
        const late = track === movie && drift > 0.04 * state.rate;
        if (drift > 0.002 && (jumped || (!track.seeking && (!playing || starting || late)))) {
            track.currentTime = where;
        }
        if (!playing) track.pause();
        else if (track.paused) {
            const generation = this.#generation;
            track.play().catch((error) => {
                if (generation !== this.#generation || error.name === "AbortError") return;
                this.#muted.add(track);
                logEvent("mediaSkipped");
                notice(t("媒体无法播放，继续无声预览", "Playback unavailable. Silent preview enabled."));
            });
        }
    }

    cues(state, sounds, elapsed = 0) {
        const audio = this.#audio;
        if (!audio || !state.playing || (!this.prefs.hits && !this.prefs.guide)) return;
        const at = state.at + Math.max(0, elapsed) * state.rate;
        const end = state.loop && state.at < state.loop[1] ? state.loop[1] : state.end;
        const to = Math.min(end, at + 0.085 * state.rate);
        const floor = state.laps && state.loop ? state.loop[0] : -Infinity;
        const from = Math.max(this.#through ?? state.at, at - 0.035 * state.rate, floor);
        if (to <= from) return;
        this.#through = to;
        let first = 0;
        let last = sounds.length;
        while (first < last) {
            const mid = (first + last) >>> 1;
            if (sounds[mid][0] < from) first = mid + 1;
            else last = mid;
        }
        for (let i = first; i < sounds.length && sounds[i][0] < to; i++) {
            const [start, , path] = sounds[i];
            if (i > first && start === sounds[i - 1][0] && path === sounds[i - 1][2]) continue;
            const when = audio.currentTime + Math.max(0, (start - at) / state.rate);
            if (state.auto) this.#tone(when, path ? 740 : 470, this.prefs.hits, "triangle");
            this.#tone(when, 1410, this.prefs.guide, "sine");
        }
    }

    #tone(at, pitch, volume, type, queue = this.#queued) {
        if (!volume || queue.size >= 64) return;
        const audio = this.#audio;
        const source = audio.createOscillator();
        const gain = audio.createGain();
        source.type = type;
        source.frequency.setValueAtTime(pitch * 1.25, at);
        source.frequency.exponentialRampToValueAtTime(pitch * 0.75, at + 0.035);
        gain.gain.setValueAtTime(0, at);
        gain.gain.linearRampToValueAtTime(volume * 0.0018, at + 0.0015);
        gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.055);
        source.connect(gain).connect(audio.destination);
        source.onended = () => queue.delete(source);
        source.start(at);
        queue.add(source);
        source.stop(at + 0.06);
    }
}
