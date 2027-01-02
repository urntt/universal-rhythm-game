import { skipsAacPacket } from "./aac.mjs";
import { Client } from "./client.mjs";
import { HitFaders, touchMask } from "./hit-levels.mjs";
import { logEvent } from "./journal.mjs";
import { firstCue, HoldCues, LoopAudio } from "./loop-audio.mjs";
import { LoopPictures } from "./loop-pictures.mjs";
import { loopEnd, MediaClock, SEEK_TOLERANCE } from "./media-clock.mjs";
import { MusicLevel } from "./music-level.mjs";
import { mp3Timing, retainedPadding, retryShortMp3, variableMp3, verifiedMp3 } from "./mp3.mjs";
import { fitsPreview, peakCount, previewLayout, temporaryPcm, verifiedLayout, vorbisPcm } from "./pcm.mjs";
import { MAX_HITSOUND_SECONDS, SkinAudio } from "./skin-audio.mjs";
import { keepPitch } from "./speed.mjs";
import { $, clock, notice, t, timerDelay } from "./ui.mjs";
import { LAST_FRAME_INSET, MEDIA_TICK, pausedVideoTime, VideoSync, videoWindow } from "./video-sync.mjs";

const music = $("music");
const movie = $("movie");
const cover = $("cover");
const illustration = $("illustration");
const tracks = { music, video: movie, illustration };
const hasPicture = () => movie.videoWidth > 0 && movie.videoHeight > 0;
const RECOVERY_NOTICE_MS = 750;
const LOCAL_RESPONSE_LIMIT_MS = 1000;
const START_CHECK_MS = 16;
// Allow half a polling interval of rounding before counting a stall.
const START_PRECISION = START_CHECK_MS / 1000 / 2;
const START_TIMEOUT_SECONDS = 3;
// A cold pitch worker can need several hundred milliseconds even with compiled code.
const LOOP_WAIT_SECONDS = 1;
const START_SETTLE_SECONDS = 0.16;
const AUDIO_BLOCK_SECONDS = 0.05;
const CUE_LOOKAHEAD = 0.085;
const CUE_LEAD = 0.060;
const MAX_CUE_LATENESS = 0.035;
const MAX_QUEUED_TONES = 64;
// The app's own hit sounds by the code the worker gives: Tap, slide path, Flick, Drag. Each is a pitch, whether
// it rises instead of falling, and a level (D816).
const HIT_TONES = [[470, false, 1], [740, false, 1], [880, true, 1], [620, false, 0.6]];
// A package's own hit sound plays at most this long, at this level, as on the desktop (D816).
const HITSOUND_GAIN = 0.45;
const types = {
    ogg: "audio/ogg", opus: "audio/ogg", mp3: "audio/mpeg", wav: "audio/wav", flac: "audio/flac",
    m4a: "audio/mp4", aac: "audio/aac", mp4: "video/mp4", webm: "video/webm", mov: "video/quicktime",
    jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", webp: "image/webp", gif: "image/gif",
};

export async function mediaBlob(name, bytes) {
    const extension = name.split(".").pop().toLowerCase();
    const type = Object.hasOwn(types, extension) ? types[extension] : "application/octet-stream";
    // Firefox can suspend large in-memory Ogg blobs before reporting any metadata.
    // Reading a local response gives the browser a seekable media body without fetching a URL.
    if (type.startsWith("audio/") || type.startsWith("video/")) {
        // A browser can also leave that local read pending forever. The original bytes
        // are still available, so never let this optimization block the whole player.
        let timer;
        try {
            const late = new Promise((resolve) => {
                timer = setTimeout(() => resolve(null), LOCAL_RESPONSE_LIMIT_MS);
            });
            const response = new Response(bytes, { headers: { "Content-Type": type } });
            const body = await Promise.race([response.blob(), late]);
            if (body) return body;
        } catch {
            // If direct construction also fails, the caller reports the affected track.
        } finally {
            clearTimeout(timer);
        }
    }
    return new Blob([bytes], { type });
}

export async function waveform(bytes, end = Infinity, count, current = () => true, layout) {
    const context = new OfflineAudioContext(1, 1, 12000);
    const initial = await context.decodeAudioData(bytes.slice().buffer);
    const mp3 = mp3Timing(bytes);
    // Two 12 kHz float buffers cost as much as one 48 kHz 16-bit copy.
    // Bound a retry using the untrimmed frame count, not the short result.
    const retry = mp3 && current() && fitsPreview(initial.numberOfChannels, mp3.raw);
    const raw = retry ? await retryShortMp3(context, bytes, mp3, initial) : undefined;
    const decoded = raw ?? initial;
    // Some MP4 decoders honor the edit start but return the entire remaining
    // track. Exclude the tail before binning to preserve times inside the edit.
    const trim = retainedPadding(mp3, decoded.duration, decoded.sampleRate);
    const first = trim ? Math.round(trim.start * decoded.sampleRate) : 0;
    const duration = trim?.duration ?? Math.min(decoded.duration, end);
    const left = decoded.getChannelData(0);
    const available = left.length - first;
    const frames = duration < decoded.duration
        ? Math.min(available, Math.round(duration * decoded.sampleRate)) : available;
    count ??= peakCount(frames, duration);
    const peaks = new Float32Array(count);
    for (let channel = 0; channel < decoded.numberOfChannels; channel++) {
        const data = channel === 0 ? left : decoded.getChannelData(channel);
        for (let i = 0; i < frames; ++i) {
            const index = Math.floor(i * count / frames);
            peaks[index] = Math.max(peaks[index], Math.abs(data[first + i]));
        }
    }
    return {
        duration, decodedDuration: decoded.duration, end, mp3, framesOnly: !!raw,
        layout: !mp3 && end === Infinity && current()
            ? verifiedLayout(layout ?? previewLayout(bytes), decoded) : undefined,
        // Native VBR seeks can miss notes even when the reported length is correct.
        seekCopy: !!retry && !raw && verifiedMp3(mp3, decoded) && variableMp3(bytes, mp3),
        channels: decoded.numberOfChannels, peaks,
    };
}

function trialAudioError(cause) {
    return Error(t("无法启动校准音，请检查音频输出后重试。",
        "Cannot start test tones. Check the audio output and try again."), { cause });
}

// Firefox can leave resume pending forever when the audio service is absent.
async function resumeOutput(audio, signal) {
    let timer, cancel;
    const stopped = new Promise((_, reject) => {
        cancel = () => reject(signal.reason);
        signal.addEventListener("abort", cancel, { once: true });
        timer = setTimeout(() => reject(Error("Audio startup timed out")), timerDelay(START_TIMEOUT_SECONDS));
    });
    try {
        await Promise.race([audio.resume(), stopped]);
    } finally {
        clearTimeout(timer);
        signal.removeEventListener("abort", cancel);
    }
}

// Estimate when each scheduled sample reaches the output device. A suspended context or a stale
// timestamp must never turn the trial into a free-running wall clock.
function trialClock(audio, start, invalidated) {
    const latency = [audio.baseLatency, audio.outputLatency]
        .reduce((sum, value) => sum + (Number.isFinite(value) && value > 0 ? value : 0), 0);
    let previous = start;
    let underruns;
    let lastProgress = performance.now();
    let elapsed = 0;
    return () => {
        const now = performance.now();
        const head = audio.currentTime;
        if (head > previous) lastProgress = now;
        if (invalidated() || audio.state !== "running" || head < previous || now - lastProgress > 1000) {
            throw Error(t("音频已中断，请重新开始。", "Audio interrupted. Start the trial again."));
        }
        // A running context can still drop samples. Compare only events seen
        // during this trial. Counters can predate it, reset or become unavailable.
        const events = outputUnderruns(audio)?.events;
        if (events !== undefined) {
            if (underruns !== undefined && events > underruns) {
                throw Error(t("声音输出发生欠载，请重测声音。", "Audio underrun. Repeat Listen."));
            }
            underruns = events;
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

// PlaybackStats counters are live and cumulative for the context. Copy only
// the two useful numbers, never the browser object or device information.
function outputUnderruns(audio) {
    try {
        const stats = audio.playbackStats;
        if (!stats) return;
        const { underrunEvents: events, underrunDuration: seconds } = stats;
        if (Number.isSafeInteger(events) && events >= 0 && Number.isFinite(seconds) &&
            seconds >= 0 && Number.isFinite(seconds * 1000)) return { events, seconds };
    } catch {
        // Availability can change with browser permissions. The review displays
        // missing readings separately so that playback and timing stay usable.
        return undefined;
    }
}

// Read a single TimeRanges snapshot. Never include a later range across a gap.
function bufferedSeconds(ranges, at) {
    if (!ranges || !Number.isFinite(at)) return undefined;
    for (let i = 0; i < ranges.length; ++i) {
        if (ranges.start(i) > at) break;
        const end = ranges.end(i);
        if (end > at) return end - at;
    }
    return 0;
}

// WebKit can report zero through canplaythrough for a local MP3 and
// later supply the duration without dispatching another durationchange.
function watchDuration(publish) {
    const deadline = clock() + START_TIMEOUT_SECONDS;
    let timer, stopped;
    let delay = START_CHECK_MS;
    const check = () => {
        if (stopped) return;
        clearTimeout(timer);
        if (music.error) return;
        const seconds = music.duration;
        if (Number.isFinite(seconds) && seconds > 0) {
            publish(seconds);
            return;
        }
        const remaining = deadline - clock();
        if (remaining > 0) {
            timer = setTimeout(check, Math.min(delay, timerDelay(remaining)));
            delay *= 2;
        }
    };
    music.ondurationchange = music.onloadeddata = music.oncanplay = music.onplaying = check;
    return () => {
        stopped = true;
        clearTimeout(timer);
        music.ondurationchange = music.onloadeddata = music.oncanplay = music.onplaying = null;
    };
}

// Keep a short lookahead in output time. Re-seeking or changing rate cancels already queued tones.
export class Mixer extends EventTarget {
    #audio;
    #primed = new Map();
    #cueGains = new Map();
    #hitFaders = new HitFaders();
    #toneFailure = false;
    #queued = new Set();
    #hitsounds = [];
    #accents = new WeakMap();
    #holdCues;
    #riser;
    skinAudio = new SkinAudio();

    skinSoundReport(cues) {
        return this.skinAudio?.report(cues, this.#hitsounds) ?? [];
    }
    #hitsoundLoad = 0;
    #through;
    #cueTimer;
    #cueStart;
    #assets = new Map();
    #aacProbe;
    #meter;
    #muted = new Set();
    #laps = 0;
    #state;
    #generation = 0;
    #attempts = new Map();
    #issues = new Set();
    #dismissNotice;
    #starting;
    #deferredMusicSeek = false;
    #tailTimer;
    #stopDuration;
    #settling;
    #video = new VideoSync();
    #pictures = new LoopPictures();
    #movieState;
    #movieDuration;
    #movieTimer;
    #pictureTimer;
    #sampled;
    #mediaWall;
    #clock = new MediaClock();
    #loop = new LoopAudio();
    #loopTimer;
    onReady;

    #route = 0;
    #stopTrial;
    #onInterrupt;
    #viewValue;

    constructor(prefs, onInterrupt, viewValue = key => prefs[key]) {
        super();
        this.prefs = prefs;
        this.#onInterrupt = onInterrupt;
        this.#viewValue = viewValue;
        this.volume();
        music.onpause = () => {
            if (!this.#checkPause()) this.#usePreparedMusic();
        };
        music.onplay = () => this.#stopUnrequestedMusic();
        music.onended = () => {
            if (music.ended) this.#attempts.delete(music);
        };
        music.onseeked = () => {
            this.#usePreparedMusic();
            if (music.seeking || !this.#deferredMusicSeek) return;
            this.#deferredMusicSeek = false;
            if (this.#state) this.#syncTrack(music, this.#state, true);
        };
        movie.onratechange = () => this.#video.rateChanged(clock());
        movie.onplay = () => {
            // WebKit can resume after a rate change completes. A newer play
            // request owns its own attempt, so stale events must leave it alone.
            if (movie.paused || this.#attempts.has(movie)) return;
            movie.pause();
            if (this.#movieState && this.#movieState.picture === undefined) {
                this.#syncTrack(movie, { ...this.#movieState, playing: false }, true);
            }
        };
    }

    #stopUnrequestedMusic() {
        // Native playback can resume independently of the chart, even after
        // a pause or an output interruption. A new Play owns its own request.
        if (!music.paused && !this.#attempts.has(music)) music.pause();
    }

    #checkPause() {
        // Our own pauses retire the play attempt first. A queued event from a previous
        // song can also arrive after the current track is already playing.
        if (!this.#attempts.has(music) || !music.paused || music.ended || music.error) return false;
        this.#interrupt();
        return true;
    }

    #interrupt() {
        ++this.#route;
        this.#stopTrial?.();
        this.pause();
        this.#onInterrupt?.();
    }

    #context() {
        if (this.#audio && this.#audio.state !== "closed") return this.#audio;
        this.#stopCueStart();
        this.#primed.clear();
        this.#cueGains.clear();
        const audio = this.#audio = new AudioContext();
        let running = audio.state === "running";
        audio.onstatechange = () => {
            if (audio !== this.#audio) return;
            const wasRunning = running;
            running = audio.state === "running";
            if (wasRunning && !running) this.#interrupt();
        };
        // Use only the output events exposed by this browser. No device enumeration or input permission.
        audio.onsinkchange = () => {
            if (audio !== this.#audio) return;
            this.#interrupt();
            this.dispatchEvent(new Event("sinkchange"));
        };
        return audio;
    }

    get musicLevel() {
        if (!this.#viewValue("normalizeMusic")) return { state: "off" };
        const level = this.#meter;
        if (!level?.reading) return { state: level?.state ?? "unavailable" };
        const raw = this.#baseMusic();
        const db = raw ? 20 * Math.log10(this.musicPercent() / raw) : 0;
        return { state: "ready", lufs: level.reading.lufs, db };
    }

    // A chart can trim only the backing track. Calibration still uses the unmodified profile.
    #baseMusic(offset = this.#viewValue("musicOffset") ?? 0) {
        return this.prefs.music ? Math.min(100, Math.max(0, this.prefs.music + offset)) : 0;
    }

    musicPercent(offset) {
        const gain = this.#viewValue("normalizeMusic") && this.#meter?.reading?.gain;
        return Math.min(100, this.#baseMusic(offset) * (gain || 1));
    }

    #musicVolume() {
        music.volume = this.musicPercent() / 100;
        this.#loop.volume = music.volume;
        this.dispatchEvent(new Event("musiclevel"));
    }

    #releaseLevel() {
        if (this.#meter?.pause()) this.#musicVolume();
    }

    volume() {
        if (this.#viewValue("normalizeMusic")) {
            this.#meter?.enable(() => Boolean(this.#state?.playing || this.#starting), () => this.#musicVolume());
        } else this.#meter?.disable();
        this.#musicVolume();
        music.preservesPitch = keepPitch(this.prefs);
        if (!this.#hasMusic) {
            this.#stopLoop();
            this.#endSettling();
            this.#clock.reset(clock());
        }
        this.#attachMovie();
        // Update the two buses, including the notes already scheduled in the lookahead.
        for (const [key, node] of this.#cueGains) node.gain.value = this.prefs[key] / 100;
        this.#hitFaders.change(this.#viewValue, this.#audio?.currentTime);
        if (!this.prefs.hits && !this.prefs.guide) this.cancel();
    }

    unlock() {
        this.#resolveIssue("tones");
        this.#toneFailure = false;
        this.#retryMusic();
        if (!window.AudioContext) {
            if (this.prefs.hits || this.prefs.guide) this.#disableTones();
            return;
        }
        try {
            const audio = this.#context();
            if (audio.state !== "running" && !this.#cueStart) this.#startCues(audio);
            // WebKit can spend an entire lookahead connecting its first nodes.
            // Prepare them in the play gesture, before sampling the transport.
            for (const [type, level] of [["triangle", this.prefs.hits], ["sine", this.prefs.guide]]) {
                if (level && !this.#primed.has(type)) this.#primed.set(type, this.#voice(type));
            }
        } catch {
            this.#disableTones();
        }
    }

    #retryMusic() {
        // A device failure can surface as a decode error even after the whole header
        // was valid. Only a new Play gesture may retry it, never a seek or a loop.
        const asset = this.#assets.get("music");
        if (!asset?.duration || !this.#muted.has(music) || music.src !== asset.url || music.muted || !music.volume) {
            return;
        }
        this.#muted.delete(music);
        this.#resolveIssue("music");
        // An intact decoder will not send another header after a rejected
        // play request. Reattach its duration observer without reloading.
        if (!music.error && Number.isFinite(music.duration) && music.duration > 0) {
            music.onloadedmetadata?.();
            return;
        }
        asset.reopening = true;
        try {
            music.load();
        } catch {
            this.#failed(music);
        }
    }

    #startCues(audio) {
        const pending = this.#cueStart = { audio, controller: new AbortController() };
        const finish = () => {
            if (pending !== this.#cueStart) return;
            this.#cueStart = undefined;
            if (audio.state !== "running") {
                this.#releaseSuspended(audio);
                if (this.prefs.hits || this.prefs.guide) this.#disableTones();
                return;
            }
            pending.refill?.();
        };
        // Another gesture can unlock this context before an older request rejects.
        // Its actual state decides whether the current queue can start.
        resumeOutput(audio, pending.controller.signal).then(finish, finish);
    }

    #stopCueStart() {
        const pending = this.#cueStart;
        if (!pending) return;
        this.#cueStart = undefined;
        pending.controller.abort();
        this.#releaseSuspended(pending.audio);
    }

    #releaseSuspended(audio) {
        // Retrying on the same suspended context can still hang after the output returns.
        if (this.#audio !== audio || audio.state === "running") return;
        this.#audio = undefined;
        this.#primed.clear();
        this.#cueGains.clear();
        if (audio.state !== "closed") {
            audio.close().catch((error) => console.warn("Could not close suspended audio", error?.name));
        }
    }

    #disableTones() {
        if (this.#toneFailure) return;
        this.#toneFailure = true;
        this.#stopCueStart();
        this.cancel();
        this.#mediaNotice("tones");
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
        signal.throwIfAborted();
        const route = this.#route;
        let audio;
        try {
            audio = this.#context();
            if (audio.state !== "running") await resumeOutput(audio, signal);
        } catch (cause) {
            if (audio) this.#releaseSuspended(audio);
            signal.throwIfAborted();
            throw trialAudioError(cause);
        }
        signal.throwIfAborted();
        const start = audio.currentTime;
        const elapsed = trialClock(audio, start, () => route !== this.#route);
        elapsed();
        const queue = new Set();
        const stop = () => {
            if (this.#stopTrial === stop) this.#stopTrial = undefined;
            for (const tone of queue) tone.stop();
            queue.clear();
        };
        this.#stopTrial = stop;
        signal.addEventListener("abort", stop, { once: true });
        try {
            for (const beat of beats) this.#tone(start + beat, 1410, this.prefs.music, "sine", queue);
            return elapsed;
        } catch (error) {
            stop();
            throw trialAudioError(error);
        }
    }

    cancel() {
        this.#loop.cues?.cancel();
        this.#holdCues?.cancel();
        if (this.#cueStart) this.#cueStart.refill = undefined;
        clearTimeout(this.#cueTimer);
        this.#cueTimer = undefined;
        for (const tone of this.#queued) tone.stop();
        this.#queued.clear();
        this.#hitFaders.clear();
        this.#through = undefined;
    }

    pause() {
        this.#stopLoop();
        this.#cancelTail();
        this.#stopCueStart();
        this.#finishStart();
        this.#clock.reset(clock());
        this.#cancelMovie();
        this.#state = undefined;
        this.#releaseLevel();
        this.#deferredMusicSeek = false;
        this.#attempts.clear();
        this.cancel();
        music.pause();
        movie.pause();
    }

    // A media element can be "playing" for hundreds of milliseconds before the
    // output starts advancing. Do not repeatedly seek it back into that wait.
    get time() {
        return this.#timeAt(clock(), this.#settling && this.audible());
    }

    #timeAt(wall, audible) {
        if (this.#loop.active) return this.#loop.time;
        if (this.#starting) return this.#starting.now;
        const now = this.#clock.read(wall);
        const start = this.#settling;
        if (!start) return now;
        const progress = (audible - start.position) / start.rate;
        if (!Number.isFinite(progress) || progress < 0 || wall >= start.until) {
            this.#endSettling();
            return now;
        }
        // Some decoders report the first block immediately, then wait for the
        // output. Keep the first hit prompt without running a short loop past B.
        const limited = Math.max(start.last, Math.min(now, start.now + progress + START_PRECISION));
        if (limited < now) this.#clock.reset(wall, limited);
        start.last = limited;
        return limited;
    }

    #endSettling() {
        clearTimeout(this.#settling?.timer);
        this.#settling = undefined;
    }

    #settle(start, wall) {
        const check = () => {
            if (start !== this.#settling) return;
            // There may be no render or boundary read until well after startup.
            this.#timeAt(clock(), this.audible());
            if (start === this.#settling) start.timer = setTimeout(check, START_CHECK_MS);
        };
        start.last = this.#clock.read(wall);
        start.until = wall + START_SETTLE_SECONDS;
        this.#settling = start;
        start.timer = setTimeout(check, START_CHECK_MS);
    }

    boundaryDelay(seconds) {
        return this.#waitsForMusic ? this.#clock.earliest(seconds) : seconds;
    }

    get starting() {
        return Boolean(this.#starting);
    }

    #finishStart(played = 0) {
        this.#endSettling();
        if (!this.#starting) return;
        clearTimeout(this.#starting.timer);
        const wall = clock();
        this.#clock.reset(wall, Math.min(this.#clock.read(wall), this.#starting.now + played));
        if (played > 0 && played < AUDIO_BLOCK_SECONDS && !music.ended) this.#settle(this.#starting, wall);
        this.#starting = undefined;
    }

    get #hasMusic() {
        return !music.muted && music.volume > 0 && music.hasAttribute("src") && !this.#muted.has(music);
    }

    get #waitsForMusic() {
        return this.#hasMusic && Boolean(this.onReady);
    }

    #waitForStart(state, now) {
        this.#finishStart();
        if (!this.#waitsForMusic) return;
        // The worker may have taken time to reply. Budget the full wait from the
        // actual play/seek request, but hold the clock at the requested position.
        const wait = this.#starting = { now, since: clock(), position: state.position, rate: state.rate };
        const poll = () => {
            if (this.#starting !== wait || this.#checkPause()) return;
            const elapsed = clock() - wait.since;
            const ended = music.ended || (!music.seeking && music.currentTime >= this.musicEnd + this.#musicStart);
            const position = ended ? Math.min(music.duration, this.musicEnd) : this.audible();
            const progress = Number.isFinite(position) ? Math.max(0, position - wait.position) : 0;
            const played = progress / wait.rate;
            if (music.error || !this.#hasMusic) {
                this.#finishStart();
            } else if (ended || (progress > SEEK_TOLERANCE && played <= elapsed + AUDIO_BLOCK_SECONDS)) {
                this.#finishStart(played);
            } else if (elapsed >= START_TIMEOUT_SECONDS) {
                this.#finishStart();
                this.#failed(music);
            } else {
                wait.timer = setTimeout(poll, START_CHECK_MS);
                return;
            }
            this.onReady();
        };
        wait.timer = setTimeout(poll, START_CHECK_MS);
    }

    // The clipped source wraps on the audio thread. Only native streams need
    // holding at B while the worker resolves the current lap.
    holdLoop() {
        if (this.#checkPause()) return false;
        if (this.#loop.active) {
            this.#cancelMovie();
            this.#attempts.delete(movie);
            movie.pause();
        } else {
            this.pause();
        }
        return true;
    }

    get #musicStart() {
        return this.#assets.get("music")?.start ?? 0;
    }

    get musicEnd() {
        return this.#assets.get("music")?.end ?? Infinity;
    }

    // The transport can reach an edit while the last audio block is still
    // advancing. Allow this block to finish once, never wait for a stale clock.
    get editTail() {
        if (!Number.isFinite(this.musicEnd)) return 0;
        const seconds = (this.musicEnd - this.audible()) / music.playbackRate;
        return seconds > 0 && seconds <= AUDIO_BLOCK_SECONDS ? seconds : 0;
    }

    #cancelTail() {
        if (this.#tailTimer === undefined) return;
        clearTimeout(this.#tailTimer);
        this.#tailTimer = undefined;
    }

    #allowTail(state, duration) {
        // An explicit edit has its own boundary wake and must not leak into the cut section.
        if (Number.isFinite(this.musicEnd)) {
            return state.playing && state.position < duration + AUDIO_BLOCK_SECONDS * state.rate && this.editTail > 0;
        }
        if (music.paused || music.seeking) return false;
        if (this.#tailTimer !== undefined) return true;
        if (this.#mediaWall === undefined) return false;
        // During playback the worker bounds the accepted lag. At the end
        // of the chart it no longer validates audio, so allow one block only.
        let wait = AUDIO_BLOCK_SECONDS;
        if (state.playing) {
            if (!(state.at < duration)) return false;
            wait = Math.max(wait, (duration - state.at) / state.rate);
        } else if (state.position < state.end || duration - music.currentTime > wait * state.rate) {
            return false;
        }
        // The last block can outlive the final draw. Don't extend its deadline on redraw.
        this.#tailTimer = setTimeout(() => {
            this.#tailTimer = undefined;
            if (!music.paused) this.finishMusic();
        }, timerDelay(wait));
        return true;
    }

    // Only the music has ended. Let the chart, video and queued cues run on.
    finishMusic() {
        this.#cancelTail();
        if (this.#checkPause()) return false;
        this.#attempts.delete(music);
        this.#deferredMusicSeek = false;
        music.pause();
        return true;
    }

    get reusable() {
        const paths = {};
        for (const [key, asset] of this.#assets) {
            if (!this.#muted.has(tracks[key]) && !this.#issues.has(key)) paths[key] = asset.name;
        }
        return paths;
    }

    clear(keep = []) {
        ++this.#generation;
        this.#pictures.clear();
        this.pause();
        this.#loop.clear();
        this.#stopDuration?.();
        this.#stopDuration = undefined;
        this.#dismissNotice?.();
        this.#dismissNotice = undefined;
        this.#issues.clear();
        this.#laps = 0;
        if (!keep.includes("music")) {
            this.#meter?.disable();
            this.#meter = undefined;
        }
        for (const [key, element] of Object.entries(tracks)) {
            const asset = this.#assets.get(key);
            if (asset && keep.includes(key) && !this.#muted.has(element)) continue;
            this.#muted.delete(element);
            if (element === music) music.onstalled = null;
            if (element === movie) {
                movie.onresize = movie.ondurationchange = null;
                movie.onloadeddata = movie.onseeked = movie.oncanplay = null;
            }
            if (element === illustration) cover.src = "./icon.svg";
            element.onloadedmetadata = element.onerror = null;
            element.removeAttribute("src");
            if (element instanceof HTMLMediaElement) element.load();
            asset?.decoder?.dispose();
            if (asset) URL.revokeObjectURL(asset.url);
            if (asset?.fallback) URL.revokeObjectURL(asset.fallback.url);
            if (asset?.prepared) URL.revokeObjectURL(asset.prepared.url);
            this.#assets.delete(key);
        }
        this.#showMovie(false);
    }

    #resolveIssue(kind) {
        if (this.#issues.delete(kind)) this.#dismissNotice?.update(this.mediaStatus, this.#previewSummary);
    }

    #mediaNotice(kind) {
        // Audio decoding and waveform analysis can fail in either order. Do not let
        // a secondary waveform error hide why the music is unavailable.
        const issues = this.#issues;
        if (issues.has(kind) || (kind === "waveform" && issues.has("music"))) return;
        if (kind === "music") {
            issues.delete("waveform");
            issues.delete("shortMusic");
            issues.delete("seekMusic");
            issues.delete("recovered");
        }
        if (kind === "music" || kind === "recovered") issues.delete("recovering");
        if (kind === "video") {
            issues.delete("videoRate");
            issues.delete("videoPending");
        }
        issues.add(kind);
        if (kind === "videoRate") logEvent("videoRateLimited");
        else if (kind === "shortMusic") logEvent("musicShort");
        else if (kind === "seekMusic") logEvent("musicSeekFallback");
        else if (kind !== "recovering" && kind !== "videoPending") {
            logEvent(kind === "recovered" ? "musicRecovered" : "mediaSkipped");
        }
        this.#dismissNotice = notice(this.mediaStatus, undefined, this.#previewSummary);
    }

    get #previewSummary() {
        const issues = this.#issues;
        // Retain the full instructions for output recovery, seeking and temporary copies.
        if ([...issues].some((key) => !["music", "illustration", "video", "videoPending", "waveform"].includes(key)) ||
            (issues.has("music") && this.#assets.get("music")?.duration)) return;
        const lines = [];
        if (issues.has("music")) lines.push(t("音乐不可用", "No music"));
        else if (issues.has("waveform")) lines.push(t("波形不可用", "No waveform"));
        if (issues.has("illustration")) {
            lines.push(issues.has("video") ? t("缺曲绘和视频", "No art/video") : t("曲绘不可用", "No artwork"));
        } else if (issues.has("video")) lines.push(t("视频不可用", "No video"));
        if (issues.has("videoPending")) lines.push(t("等待视频画面", "Waiting for video"));
        if (issues.has("music")) lines.push(t("仍可看谱", "Chart ready"));
        else if (issues.has("waveform")) lines.push(t("显示音符密度", "Note density"));
        return lines.join("\n");
    }

    get mediaStatus() {
        const issues = this.#issues;
        const messages = [];
        if (issues.has("music")) messages.push(t("音乐不可用，仍可看谱。", "Music unavailable. Chart preview still works."));
        if (issues.has("failedCopy")) messages.push(t(
            "浏览器也未能读取临时 WAV。请尝试其他浏览器或桌面版。",
            "The temporary WAV also failed to load. Try a different browser or the desktop player.",
        ));
        if (issues.has("tones")) messages.push(t("提示音不可用。", "Hit sounds unavailable."));
        if (issues.has("hitsounds")) messages.push(t(
            "谱面的部分打击音无法播放，改用皮肤或内置音。", "Some of the chart's hit sounds can't play. Using skin or built-in sounds.",
        ));
        if (issues.has("tones") || (issues.has("music") && this.#assets.get("music")?.duration)) {
            messages.push(t("请检查输出后暂停再播放。", "Check the output, then pause and play again."));
        }
        if (issues.has("recovering")) messages.push(t(
            "正在本机重新读取音乐。", "Preparing a local copy of the music.",
        ));
        if (issues.has("recovered")) messages.push(t(
            "音乐已改用本机临时副本，原文件未改动。", "Using a temporary local copy for music. The original is unchanged.",
        ));
        if (issues.has("shortMusic")) messages.push(t(
            "已保留原音乐，曲尾可能缺音。可换用 WAV。",
            "Keeping the original music. The end may be cut short. Try a WAV file.",
        ));
        if (issues.has("seekMusic")) messages.push(t(
            "已保留原 MP3，定位后声音可能有偏差。可换用 WAV。",
            "Keeping the original MP3. Audio may be out of sync after seeking. Try a WAV file.",
        ));
        if (issues.has("illustration")) messages.push(t("曲绘不可用。", "Artwork unavailable."));
        if (issues.has("videoRate")) messages.push(t(
            "视频变速受限，已改用定位同步。音乐不受影响。",
            "Fine video speed control is unavailable. Using seeks to sync video. Music is unchanged.",
        ));
        if (issues.has("videoPending")) messages.push(t(
            "正在等待视频画面，暂用静态背景。", "Waiting for video. Using a static background for now.",
        ));
        if (issues.has("video")) messages.push(t("视频不可用，改用静态背景。", "Video unavailable. Using a static background."));
        if (issues.has("waveform")) messages.push(t(
            "无法生成波形，已保留音符密度。", "Waveform unavailable. Note density is still shown.",
        ));
        return messages.join(t("", " "));
    }

    async load(info, media, duration, peaks, retained = [], readMusic) {
        // Playback can fail between asking which assets are reusable and accepting the worker's
        // reply. The same immutable music is still available for measurement without a decoder.
        this.clear(retained.filter(key => {
            const name = this.#assets.get(key)?.name ?? (key === "music" ? this.#meter?.name : undefined);
            return name && name === info.media[key];
        }));
        // The selected source survives a failed or replaced playback copy. Only retain a
        // function to read a fresh, bounded transfer from the original package on demand.
        if (media.music && readMusic) this.#meter = new MusicLevel(media.music.byteLength, readMusic, info.media.music);
        const generation = this.#generation;
        for (const [key, target] of Object.entries(tracks)) {
            let bytes = media[key];
            const cached = this.#assets.get(key);
            if (!bytes && !cached) {
                if (key === "music" || info.media[key]) this.#mediaNotice(key);
                continue;
            }
            let asset = cached;
            if (!asset) {
                try {
                    const name = info.media[key];
                    let limit = info.musicEnd ?? Infinity;
                    if (key === "music" && info.aacEdit) {
                        const compensate = await (this.#aacProbe ??= skipsAacPacket());
                        if (generation !== this.#generation) return;
                        if (compensate) {
                            // The worker has validated a single AAC-LC edit. Only
                            // the preview copy gets its replacement segment.
                            const { offset, segment, duration } = info.aacEdit;
                            bytes = bytes.slice();
                            bytes.set(segment, offset);
                            limit = duration;
                        }
                    }
                    const blob = await mediaBlob(name, bytes);
                    if (generation !== this.#generation) return;
                    asset = { name, url: URL.createObjectURL(blob) };
                    if (key === "music") Object.assign(asset, { limit, blob });
                    if (key === "video") asset.timing = info.videoTiming;
                    this.#assets.set(key, asset);
                } catch {
                    if (generation !== this.#generation) return;
                    this.#mediaNotice(key);
                    continue;
                }
            }
            target.onerror = () => {
                if (this.#assets.get(key) !== asset || !target.hasAttribute("src")) return;
                if (asset.recovering) return;
                if (target === music) {
                    const original = asset.bytes;
                    this.#analyze(asset, generation, peaks);
                    // Only try a local decode before the first metadata. Never work
                    // around a denied play request or restart after a mid-song error.
                    if (original && [3, 4].includes(music.error?.code)) {
                        this.#recoverMusic(asset, original);
                        return;
                    }
                    this.#rejectMusic(asset);
                    return;
                }
                this.#attempts.delete(target);
                this.#muted.add(target);
                if (target === movie) {
                    this.#pictures.clear();
                    this.#cancelMovie();
                    this.#showMovie(false);
                }
                if (target !== music) target.hidden = true;
                if (target === illustration) cover.src = "./icon.svg";
                this.#mediaNotice(key);
            };
            if (target === music) {
                if (!cached) {
                    asset.end = asset.limit;
                    asset.mp3 = mp3Timing(bytes);
                    music.preload = "auto";
                    asset.bytes = bytes;
                }
                music.onstalled = () => {
                    if (generation !== this.#generation || music.src !== asset.url || music.currentSrc !== asset.url) {
                        return;
                    }
                    if (music.readyState !== 0 || music.networkState !== HTMLMediaElement.NETWORK_LOADING ||
                        !music.paused || music.error || (!asset.bytes && !asset.pendingPcm)) return;
                    // WebKit can stop reading a local Blob before the first header
                    // without reporting an error. Retry each URL once, even across
                    // difficulty changes that share the same pending decoder.
                    if (asset.retriedUrl !== asset.url) {
                        asset.retriedUrl = asset.url;
                        music.load();
                        return;
                    }
                    // Retire the stalled decoder before starting an independent
                    // one. A stalled PCM copy must never produce another copy.
                    music.removeAttribute("src");
                    music.load();
                    const original = asset.bytes;
                    if (!original) return this.#rejectMusic(asset);
                    this.#analyze(asset, generation, peaks);
                    this.#recoverMusic(asset, original);
                };
                let reported;
                music.onloadedmetadata = () => {
                    if (generation !== this.#generation) return;
                    if (asset.pendingPcm) {
                        // Only commit the crop source once the decoder accepts our
                        // own PCM file. A rejected copy leaves the original intact.
                        asset.blob = asset.pendingPcm;
                        asset.pcm = true;
                        asset.pendingPcm = undefined;
                        if (asset.fallback) URL.revokeObjectURL(asset.fallback.url);
                        asset.fallback = undefined;
                        if (asset.copyIssue === "seekMusic") logEvent("musicSeekCopy");
                        else this.#mediaNotice("recovered");
                    }
                    this.#stopDuration?.();
                    this.#stopDuration = watchDuration((seconds) => {
                        const trim = retainedPadding(asset.mp3, seconds);
                        asset.start = trim?.start ?? 0;
                        asset.end = trim?.duration ?? asset.limit;
                        asset.duration = Math.min(seconds, asset.end);
                        if (reported !== asset.duration) {
                            reported = asset.duration;
                            duration(reported);
                        }
                        if (asset.reopening) {
                            asset.reopening = false;
                            if (this.#state && (!this.#state.playing || this.#starting)) {
                                this.#syncTrack(music, this.#state, true);
                            }
                        }
                        this.#prepareLoop();
                    });
                    music.ondurationchange();
                    this.#analyze(asset, generation, peaks);
                };
                // A newly selected chart has a fresh transport and timeline. Give it the
                // duration and peaks even if decoding completed before the switch.
                if (cached && music.readyState >= 1) music.onloadedmetadata();
                else if (cached && asset.waveform) this.#analyze(asset, generation, peaks);
            } else if (target === movie) {
                movie.onloadedmetadata = () => {
                    if (generation === this.#generation && this.#state) this.#syncMovie(true);
                };
                // A paused seek has no more draws after the worker settles.
                // Revisit the latest target when duration or pictures become
                // available. A positive-to-positive resize needs no new seek.
                const updateVideo = () => {
                    if (generation !== this.#generation || !this.#state) return;
                    if (movie.duration !== this.#movieDuration || !hasPicture()) this.#syncMovie(true);
                };
                movie.onresize = movie.ondurationchange = updateVideo;
                // Rebuffering can leave a seeked video without a frame until canplay.
                // loadeddata only covers the first frame of this source.
                movie.onloadeddata = movie.onseeked = movie.oncanplay = (event) => {
                    if (generation !== this.#generation) return;
                    if (event?.type === "seeked") this.#video.settled(this.time);
                    // Some decoders update duration by loadeddata or canplay
                    // without a second durationchange.
                    updateVideo();
                    this.#video.mediaReady();
                    if (this.#movieState) this.#presentMovie(this.#movieState);
                };
                continue;
            } else if (!cached) {
                target.hidden = false;
                cover.src = asset.url;
            }
            if (!cached) target.src = asset.url;
        }
        this.#attachMovie();
    }

    #analyze(asset, generation, peaks) {
        // Give the media element priority. Only start the second decoder once the
        // header has loaded or the element has failed and we still need a waveform.
        if (asset.waveformGeneration === generation) return;
        asset.waveformGeneration = generation;
        const original = asset.bytes;
        if (!asset.waveform) {
            const active = () => this.#assets.get("music") === asset;
            const layout = !asset.mp3 && asset.end === Infinity && previewLayout(original);
            if (layout) {
                asset.early = { channels: layout.channels, layout, sectionOnly: true };
                this.#prepareLoop();
            }
            asset.waveform = waveform(original, asset.end, undefined, active, layout ?? false).catch(async error => {
                // Leave a working media element alone. Only its initial failure starts recovery.
                if (!active() || !asset.recovering || !layout?.vorbis) throw error;
                const decoder = asset.decoder = new Client();
                try {
                    const result = await decoder.call("decodeVorbis", { bytes: original });
                    if (!active()) throw error;
                    asset.recoveredPcm = vorbisPcm(result);
                    const { duration, channels, peaks } = result;
                    return { duration, channels, peaks, layout };
                } finally {
                    decoder.dispose();
                    asset.decoder = undefined;
                }
            });
        }
        asset.bytes = undefined;
        asset.waveform.then((data) => {
            asset.analysis = data;
            asset.early = undefined;
            // Only the first analysis owns the input bytes. Shared difficulties
            // reuse its pending result. Preserve playable audio until the copy opens.
            const issue = data.framesOnly ? "shortMusic" : data.seekCopy ? "seekMusic" : undefined;
            if (original && issue && !asset.recovering) this.#recoverMusic(asset, original, issue);
            if (generation === this.#generation) {
                peaks(data);
                this.#prepareLoop();
            }
        }).catch(() => {
            asset.early = undefined;
            if (generation === this.#generation) {
                this.#prepareLoop();
                this.#mediaNotice("waveform");
            }
        });
    }

    async #recoverMusic(asset, original, copyIssue) {
        asset.copying = true;
        const optional = !!copyIssue;
        const current = () => this.#assets.get("music") === asset &&
            (!optional || (!music.error && !this.#muted.has(music)));
        let progress;
        if (!optional) {
            asset.recovering = true;
            progress = setTimeout(() => {
                if (current() && asset.recovering) this.#mediaNotice("recovering");
            }, RECOVERY_NOTICE_MS);
        }
        try {
            const analysis = await asset.waveform;
            if (!current()) return;
            const pcm = asset.recoveredPcm ?? await temporaryPcm(original, analysis, current);
            asset.recoveredPcm = undefined;
            if (pcm) {
                const blob = await mediaBlob("preview.wav", pcm);
                if (!current()) return;
                const copy = { url: URL.createObjectURL(blob), blob };
                if (optional) {
                    asset.prepared = copy;
                    asset.copyIssue = copyIssue;
                    this.#usePreparedMusic();
                } else {
                    URL.revokeObjectURL(asset.url);
                    this.#attachPcm(asset, copy);
                }
                return;
            }
        } catch {
            // The original file and its object URL stay private to this preview.
            // Use the same localized recovery as a failed native decoder.
        } finally {
            clearTimeout(progress);
            asset.copying = false;
            if (!optional) asset.recovering = false;
            if (current()) this.#prepareLoop();
        }
        if (!current()) return;
        if (optional) this.#mediaNotice(copyIssue);
        else this.#failed(music);
    }

    #attachPcm(asset, { url, blob }) {
        this.#stopDuration?.();
        this.#stopDuration = undefined;
        asset.url = url;
        asset.mp3 = undefined;
        asset.start = 0;
        asset.end = asset.limit;
        asset.pendingPcm = blob;
        // With PCM the header alone gives the exact length, including the last second.
        music.preload = "metadata";
        music.src = url;
    }

    #usePreparedMusic() {
        const asset = this.#assets.get("music");
        if (!asset?.prepared || this.#state?.playing || !music.paused || music.seeking ||
            music.error || this.#muted.has(music)) return;
        // Keep the playable stream until the local copy has opened. A pending
        // seek must finish on its original decoder before we change sources.
        this.#cancelTail();
        const { url, mp3, start, end } = asset;
        asset.fallback = { url, mp3, start, end };
        asset.reopening = true;
        this.#attachPcm(asset, asset.prepared);
        asset.prepared = undefined;
    }

    #rejectMusic(asset) {
        if (!asset.fallback) {
            if (asset.pendingPcm) {
                // A host can reject even a standard PCM WAV. Drop both large Blobs and never retry this copy.
                this.#issues.add("failedCopy");
                URL.revokeObjectURL(asset.url);
                this.#assets.delete("music");
                asset.pendingPcm = asset.blob = undefined;
                music.removeAttribute("src");
                music.load();
            }
            return this.#failed(music);
        }
        URL.revokeObjectURL(asset.url);
        Object.assign(asset, asset.fallback);
        asset.fallback = undefined;
        asset.pendingPcm = undefined;
        music.preload = "auto";
        music.src = asset.url;
        this.#mediaNotice(asset.copyIssue);
    }

    get videoEnabled() {
        return this.prefs.video !== false && !this.#viewValue("skipVideo") && this.#viewValue("brightness") !== 0;
    }

    #attachMovie() {
        const video = this.#assets.get("video");
        if (!video) return;
        const enabled = this.videoEnabled;
        if (enabled === movie.hasAttribute("src")) return;
        this.#cancelMovie();
        this.#video = new VideoSync();
        this.#pictures.clear();
        this.#attempts.delete(movie);
        this.#muted.delete(movie);
        this.#showMovie(false);
        if (enabled) {
            movie.src = video.url;
        } else {
            movie.pause();
            movie.removeAttribute("src");
            movie.load();
        }
    }

    #showMovie(visible, pending) {
        const cached = this.#pictures.show(pending);
        movie.hidden = !visible;
        illustration.hidden = visible || cached || !illustration.hasAttribute("src") || this.#muted.has(illustration);
    }

    // WebKit can read dimensions and duration but never produce a picture or report an error.
    // Keep the decoder attached. Repeated syncs must not postpone the notice indefinitely.
    #watchPicture(waiting) {
        if (!waiting) {
            if (this.#pictureTimer !== undefined) clearTimeout(this.#pictureTimer);
            this.#pictureTimer = undefined;
            this.#resolveIssue("videoPending");
            return;
        }
        if (this.#pictureTimer !== undefined || this.#issues.has("videoPending") || this.#issues.has("video")) return;
        this.#pictureTimer = setTimeout(() => {
            this.#pictureTimer = undefined;
            this.#mediaNotice("videoPending");
        }, timerDelay(START_TIMEOUT_SECONDS));
    }

    #presentMovie(state, confirmed) {
        const visual = state.visual ?? state.position;
        const ready = movie.hasAttribute("src") && !this.#muted.has(movie) && !this.#video.waiting &&
            Number.isFinite(movie.duration) && movie.readyState >= 2 && !movie.seeking && hasPicture();
        if (ready) this.#resolveIssue("video");
        const started = visual >= (this.#assets.get("video")?.timing?.frames[0] ?? 0);
        this.#watchPicture(started && !ready && state.picture === undefined);
        const hold = started && state.held && state.loop;
        this.#showMovie(ready && started && state.picture === undefined, state.picture);
        if (hold && ready && confirmed !== undefined) this.#pictures.remember(movie, confirmed);
    }

    audible() {
        if (this.#loop.active || !this.#attempts.has(music)) return;
        if (!this.#hasMusic || music.paused || music.seeking || music.readyState < 2) return;
        const at = music.currentTime - this.#musicStart;
        return at >= 0 && at < this.musicEnd ? at : undefined;
    }

    get videoTime() {
        if (movie.paused || movie.seeking || movie.readyState < 2) return undefined;
        return movie.currentTime;
    }

    // Keep all readings tied to the worker request, even if decoding advances before its reply.
    sampleFrame() {
        const wall = clock();
        // A decoder can sit on the last sample until the end event. Let the chart run on.
        const audible = this.starting || this.#tailTimer !== undefined ? undefined : this.audible();
        return { wall, now: this.#timeAt(wall, audible), videoAt: this.videoTime, audible };
    }

    // Sample after submission, before syncFrame can move either cursor. Reading the
    // HTML media buffer or the Web Audio render clock cannot measure hardware latency.
    frameAudio(state, sample) {
        const running = this.#audio?.state === "running";
        if (this.#loop.active) {
            // One render-clock reading for both the lead and elapsed audio, including complete laps.
            const clockSeconds = this.#loop.time;
            const elapsed = clockSeconds - sample.now;
            const end = loopEnd(state);
            const same = running && !state.resync && elapsed >= 0 && this.#laps === state.laps &&
                state.position + elapsed * state.rate < end;
            const leadMs = same ? ((state.visual - state.position) / state.rate - elapsed) * 1000 : undefined;
            // Loop music itself uses Web Audio, even with both kinds of cue turned off.
            const buffered = end - state.loop[0];
            const underruns = same ? outputUnderruns(this.#audio) : undefined;
            return { buffered, leadMs, loopAudio: true, clockSeconds, underruns, ...this.#latency(running) };
        }
        const present = music.hasAttribute("src") && !music.error && !this.#muted.has(music) && !music.seeking;
        const cursor = present ? music.currentTime : undefined;
        const at = cursor - this.#musicStart;
        const available = present ? bufferedSeconds(music.buffered, cursor) : undefined;
        const remaining = Math.max(0, this.musicEnd - Math.max(0, at));
        const buffered = available == null ? undefined : Math.min(available, remaining);
        const sameLap = this.#laps === state.laps && at < Math.min(state.end, loopEnd(state), this.musicEnd);
        const valid = sameLap && !state.resync && this.#hasMusic && !this.starting && !music.paused &&
            music.readyState >= 2 && !music.ended && Number.isFinite(sample.audible) && at >= sample.audible;
        const leadMs = valid ? (state.visual - at) * 1000 / state.rate : undefined;
        const cues = !this.#toneFailure && ((state.auto && this.prefs.hits) || this.prefs.guide);
        return { buffered, leadMs, ...this.#latency(running && cues) };
    }

    #latency(active) {
        const ms = (seconds) => Number.isFinite(seconds) && seconds > 0 ? seconds * 1000 : undefined;
        const baseMs = active ? ms(this.#audio.baseLatency) : undefined;
        const outputMs = active ? ms(this.#audio.outputLatency) : undefined;
        return { baseMs, outputMs };
    }

    syncFrame(state, sample) {
        // The worker can reject a music cursor just over B while the host is still
        // before B. If the lap has since ended, don't seek into its last few
        // milliseconds and start another decoder wait ahead of the boundary timer.
        if (state.resync && state.playing && state.laps === this.#laps && this.onReady &&
            this.time >= sample.now + (loopEnd(state) - state.position) / state.rate) {
            if (this.holdLoop()) this.onReady();
            return;
        }
        const measured = this.#hasMusic && Number.isFinite(sample.audible) && !state.resync;
        if (measured) this.#clock.follow(state, sample, clock());
        else this.#clock.reset(clock());
        this.sync(state, false, sample.now, sample.videoAt, measured ? sample.wall : undefined);
    }

    // An accepted observation already includes the music's lead or lag. Project
    // cues and video from it in real seconds, without applying the correction twice.
    get elapsed() {
        return this.#mediaWall === undefined ? this.time - this.#sampled : clock() - this.#mediaWall;
    }

    sync(state, force = false, now = this.time, videoAt, mediaWall) {
        // A frame can run between a native media pause and its queued DOM event.
        if (state.playing && this.#checkPause()) return;
        const wrapped = this.#laps !== state.laps;
        const jumped = force || wrapped || state.resync;
        this.#laps = state.laps;
        this.#state = state;
        if (!state.playing) {
            this.#releaseLevel();
            this.#usePreparedMusic();
        }
        this.#sampled = now;
        this.#mediaWall = mediaWall;
        const selected = this.#prepareLoop();
        const clip = state.playing && selected && state.position >= selected.start && state.position < selected.stop
            ? selected : undefined;
        if (this.#loop.active && (force || state.resync || !this.#loop.matches(clip, state.rate))) this.#stopLoop();
        if (jumped || !state.playing) {
            if (!state.playing) this.#stopCueStart();
            this.#endSettling();
            this.#clock.reset(clock());
            // A continuing Web Audio source already owns the next lap's cues.
            if (!this.#loop.active) this.cancel();
            if (state.playing && !this.#loop.active) {
                // A lap can begin between two frames. Include A even if the first frame is just after it.
                const looped = wrapped && !force && state.loop && state.laps > 0;
                this.#through = looped ? state.loop[0] : state.at ?? state.position;
            }
        }
        // A reloaded stream has no duration until its next metadata event. Hold the
        // transport only inside the previously known music interval, with the same
        // startup timeout as an ordinary seek. A late header reads the latest state.
        const asset = this.#assets.get("music");
        if (this.#loop.active || this.#syncLoop(clip, state, now, jumped)) {
            this.#syncMovie(jumped, videoAt);
            return;
        }
        const opening = asset?.reopening && state.playing && this.#waitsForMusic &&
            state.position >= 0 && state.position < asset.duration;
        const start = opening ? jumped || !this.#starting : this.#syncTrack(music, state, jumped);
        if (start) this.#waitForStart(state, now);
        else if (!state.playing || !this.#hasMusic || (music.paused && !opening && !this.#deferredMusicSeek)) {
            this.#finishStart();
        } else if (this.#starting) this.#starting.rate = state.rate;
        this.#syncMovie(jumped, videoAt);
    }

    releasePitchWorker() {
        this.#loop.releaseWorker();
    }

    #prepareLoop() {
        const asset = this.#assets.get("music");
        if (!this.#hasMusic || !window.AudioContext || !this.#state?.loop ||
            asset?.copying || asset?.pendingPcm || asset?.reopening) return this.#loop.clear();
        const clip = this.#loop.select(asset, this.#state, keepPitch(this.prefs));
        // A late pause reply or waveform can trigger preparation after the player was hidden.
        if (clip?.pending && (document.hidden || $("player").hidden)) this.releasePitchWorker();
        return clip;
    }

    #stopLoop() {
        clearTimeout(this.#loopTimer);
        this.#loopTimer = undefined;
        const time = this.#loop.stop();
        if (time !== undefined) {
            this.cancel();
            this.#clock.reset(clock(), time);
        }
    }

    #watchLoop() {
        const last = this.#loop.time;
        this.#loopTimer = setTimeout(() => {
            if (!this.#loop.active) return;
            // Some devices stop advancing while the context still reports running.
            if (this.#loop.time > last) this.#watchLoop();
            else this.#interrupt();
        }, timerDelay(START_TIMEOUT_SECONDS));
    }

    #waitForLoop(clip, now) {
        this.#finishStart();
        const wait = this.#starting = { loop: clip, now, since: clock() };
        const poll = () => {
            if (this.#starting !== wait) return;
            if (this.#hasMusic && (clip.pending || this.#cueStart) && clock() - wait.since < LOOP_WAIT_SECONDS) {
                wait.timer = setTimeout(poll, START_CHECK_MS);
                return;
            }
            // Only delay startup once. A slow decode can join on the next return to A.
            clip.waited = clip.pending || this.#audio?.state !== "running";
            // The ready notification, the worker's clock read and the reply can span
            // several ticks. Keep the original anchor until sync consumes the reply.
            // Releasing it here would skip the first samples and cues on a cold start.
            wait.ready = true;
            this.onReady();
        };
        wait.timer = setTimeout(poll, START_CHECK_MS);
    }

    #syncLoop(clip, state, now, jumped) {
        if (this.#starting?.loop) {
            if (!jumped && this.#starting.loop === clip && !this.#starting.ready) return true;
            this.#finishStart();
        }
        // Avoid doubling a playing native decoder, even when a background
        // decode finishes halfway through a lap. Switch at a new start or seek.
        if (!clip || !this.#audio || (!jumped && !music.paused)) return false;
        if (this.#audio.state !== "running" && !this.#cueStart) return false;
        if (clip.pending || this.#audio.state !== "running") {
            if (!this.onReady || clip.waited) return false;
            this.finishMusic();
            this.#waitForLoop(clip, now);
            return true;
        }
        if (!this.#loop.play(clip, this.#audio, music.volume, state, now, this.#through)) return false;
        this.#finishStart();
        this.finishMusic();
        this.#mediaWall = undefined;
        this.#watchLoop();
        return true;
    }

    #cancelMovie() {
        this.#watchPicture(false);
        this.#video.cancelFrame();
        clearTimeout(this.#movieTimer);
        this.#movieTimer = this.#movieState = this.#movieDuration = undefined;
    }

    #syncMovie(jumped, observed, timed = false) {
        clearTimeout(this.#movieTimer);
        if (!movie.hasAttribute("src") || this.#muted.has(movie)) return;
        // A browser can accept an audio track with no decodable video,
        // report HAVE_ENOUGH_DATA and never dispatch an error.
        if (!hasPicture() || !Number.isFinite(movie.duration) || movie.duration <= 0) {
            if (!hasPicture() && movie.readyState >= 2 && !movie.seeking) this.#mediaNotice("video");
            this.#attempts.delete(movie);
            if (!movie.paused) movie.pause();
            this.#pictures.clear();
            this.#cancelMovie();
            this.#showMovie(false);
            return;
        }
        this.#movieDuration = movie.duration;
        const timing = this.#assets.get("video")?.timing;
        let state = this.#state;
        // The preview has no empty MP4 edit. Use its local clock for all
        // decoder operations and leave the chart and music clocks untouched.
        if (timing?.delay) state = {
            ...state, visual: (state.visual ?? state.position) - timing.delay,
            visualEnd: state.visualEnd == null ? undefined : state.visualEnd - timing.delay,
        };
        this.#pictures.select(movie, timing, state);
        let current = state;
        let after = Infinity;
        if (state.playing && Number.isFinite(state.visualEnd)) {
            // Let a running decoder cross ordinary holds. The last long
            // picture in the loop still needs its own stop deadline.
            const sparse = this.#pictures.sparse(state);
            const frame = videoWindow(state, this.elapsed, timing, jumped || movie.paused, sparse);
            if (frame.playing && this.#movieState?.held) jumped = true;
            // Compare a running decoder to the position at observation time. When
            // it starts or stops here, place it at the current projected position.
            if (!frame.playing || jumped || timed || movie.paused) current = { ...state, ...frame };
            if (!this.starting && frame.after > 0 && (timing || !frame.playing || state.visualEnd < movie.duration)) {
                after = frame.after;
            }
        }
        if (current.held) current.picture = this.#pictures.picture(current.visual);
        this.#movieState = current;
        if (current.picture !== undefined) {
            this.#watchPicture(false);
            this.#video.cancelFrame();
            this.#attempts.delete(movie);
            if (!movie.paused) movie.pause();
            this.#video.settled(clock());
            this.#showMovie(false, current.picture);
        } else this.#syncTrack(movie, current, jumped, observed);
        if (!this.#movieState || !state.playing || !Number.isFinite(state.visualEnd)) return;
        // A short speed correction must expire even if drawing stalls. Use
        // the same timer for this check, starting at A and stopping before B.
        const correction = this.#video.nextCorrection - clock();
        const delay = Math.min(after, correction);
        if (Number.isFinite(delay)) {
            const stop = after <= correction && current.playing;
            this.#movieTimer = setTimeout(() => this.#syncMovie(stop, undefined, true), timerDelay(delay));
        }
    }

    #failed(track) {
        this.#attempts.delete(track);
        this.#muted.add(track);
        track.pause();
        if (track === music) {
            this.#stopLoop();
            this.#cancelTail();
            this.#stopDuration?.();
            this.#stopDuration = undefined;
            this.#deferredMusicSeek = false;
            const asset = this.#assets.get("music");
            if (asset) asset.reopening = false;
        }
        if (track === movie) {
            this.#pictures.clear();
            this.#cancelMovie();
            this.#showMovie(false);
        }
        this.#mediaNotice(track === movie ? "video" : "music");
    }

    async #playTrack(track, state, where) {
        // Only the latest request owns a rejection or a position correction.
        const attempt = Symbol();
        this.#attempts.set(track, attempt);
        try {
            await track.play();
            // WebKit can acknowledge a seek just before the end, then start
            // at zero. Reapply the target once while that request still owns
            // playback. Seeking while already playing does not call play() again.
            const current = track === music ? this.#state : this.#movieState;
            if (this.#attempts.get(track) !== attempt || current !== state || track.paused || track.seeking) return;
            if (track.duration - where <= AUDIO_BLOCK_SECONDS * state.rate && where > SEEK_TOLERANCE &&
                track.currentTime <= SEEK_TOLERANCE) track.currentTime = where;
        } catch (error) {
            if (this.#attempts.get(track) !== attempt || error?.name === "AbortError") return;
            this.#failed(track);
        }
    }

    #syncTrack(track, state, jumped, videoAt) {
        // A frame, a new header or a deferred seek can beat a queued play
        // event. Let the current request start the decoder at its own position.
        if (track === music) this.#stopUnrequestedMusic();
        if (!track.hasAttribute("src") || this.#muted.has(track) || !Number.isFinite(track.duration)) return;
        const position = track === movie ? state.visual ?? state.position : state.position;
        // The end timestamp lies outside the final frame. WebKit can report a
        // completed seek there while still presenting the previous image.
        const duration = track === music ? Math.min(track.duration, this.musicEnd) : track.duration;
        const timing = track === movie ? this.#assets.get("video")?.timing : undefined;
        const first = timing?.frames[0] ?? 0;
        const playing = state.playing && position >= first && position < duration &&
            (track !== movie || (!this.starting && position < (timing?.frames.at(-1) ?? Infinity)));
        const last = track === movie ? Math.max(0, duration - LAST_FRAME_INSET) : duration;
        const start = track === music ? this.#musicStart : 0;
        // Hold the requested seek across a rounded currentTime readback,
        // so the matching frame callback still belongs to this picture.
        const held = state.held && track.paused ? this.#video.target ?? track.currentTime : undefined;
        const target = playing ? position : pausedVideoTime(timing, position, held);
        const where = Math.min(Math.max(0, target), last) + start;
        const finished = track.ended || (track.paused && track.currentTime >= duration + start);
        // A worker reply can arrive after the decoder reached its natural
        // end. Replaying from that stale position repeats the tail (or
        // restarts at zero). A seek, resync or loop can still start a new pass.
        if (playing && finished && !jumped) {
            this.#attempts.delete(track);
            if (track === movie) {
                this.#video.settled(clock());
                this.#presentMovie(state);
            }
            return false;
        }
        const drift = Math.abs(track.currentTime - where);
        const starting = playing && track.paused;
        try {
            // At or beyond the end there is no audio sample to seek to. On a
            // local WAV, WebKit can report a network error and lose the decoder.
            // Pause in place and let the next in-range seek choose the sample.
            const pastMusic = track === music && position >= duration;
            if (pastMusic && !jumped && this.#allowTail(state, duration)) return false;
            if (track === music) this.#cancelTail();
            // Some decoders never finish overlapping seeks (notably A, B, A on a
            // local WAV). Hold the music and let seeked read the latest state.
            const defer = track === music && !pastMusic && track.seeking && drift > SEEK_TOLERANCE
                && (jumped || this.#deferredMusicSeek);
            if (track === music) this.#deferredMusicSeek = defer;
            // A decoder that was playing when the seek began can resume after
            // seeked, even if pause() was called immediately after setting currentTime.
            if (!playing || defer) {
                this.#attempts.delete(track);
                if (!track.paused) track.pause();
                if (pastMusic) return false;
                if (defer) return playing && (jumped || !this.#starting);
            }
            let seek = jumped || (!track.seeking && (!playing || starting));
            let verifyPause = false;
            if (track === movie) {
                if (playing || position < 0 || this.#video.target !== where) this.#video.cancelFrame();
                const action = this.#video.adjust(track, where, state.rate, videoAt, clock(), playing, jumped);
                if (action.limited) this.#mediaNotice("videoRate");
                if (playing && !jumped) seek = action.seek;
                verifyPause = position >= 0 && action.verifyPause && !track.seeking;
            } else if (track.playbackRate !== state.rate) {
                track.playbackRate = state.rate;
            }
            // A decoder inside the correct picture can be past the end of
            // a sub-frame loop. Repeating the same seek cannot move it back.
            const beyond = track === movie && !playing && track.currentTime > state.visualEnd && drift > MEDIA_TICK;
            // Adjacent pictures can be closer than the tolerance for a running
            // clock. An explicit paused seek must be able to reach either one.
            const tolerance = timing && !playing && jumped ? MEDIA_TICK : SEEK_TOLERANCE;
            // Even a sub-tolerance seek must leave the ended state before play().
            seek = verifyPause || (seek && (beyond || drift > tolerance || (finished && position < duration)));
            if (seek) {
                if (track === movie && !playing && position >= 0) {
                    this.#video.seekPaused(movie, where, clock(), (confirmed) => {
                        if (this.#movieState) this.#presentMovie(this.#movieState, confirmed);
                    }, () => this.#failed(movie), timing);
                } else track.currentTime = where;
                if (track === movie) this.#video.settled(clock());
            }
            if (playing && track.paused) this.#playTrack(track, state, where);
            if (track === movie) this.#presentMovie(state);
            return playing && (seek || starting);
        } catch {
            this.#failed(track);
        }
    }

    setTouchHolds({ touchHolds, riser }) {
        this.#riser = riser;
        this.#holdCues = riser && new HoldCues(touchHolds);
    }

    #sustain(state, clock, now) {
        if (!this.#holdCues || !state.auto || !this.prefs.hits) return;
        const available = Math.max(0, MAX_QUEUED_TONES - this.#queued.size);
        return this.#holdCues.fill(clock, now, now + CUE_LOOKAHEAD, available,
            (at, age, finish) => {
                const { buffer } = this.#accent(this.#riser);
                this.#sample(at, buffer, 1, this.#queued, touchMask, { age, finish });
            });
    }

    cues(state, sounds, elapsed = 0) {
        clearTimeout(this.#cueTimer);
        this.#cueTimer = undefined;
        if (this.#cueStart) this.#cueStart.refill = undefined;
        const audio = this.#audio;
        if (!audio || this.#toneFailure || this.starting || !this.#state?.playing || !state.playing) return;
        if ((!state.auto || !this.prefs.hits) && !this.prefs.guide) return;
        const now = clock();
        if (audio.state !== "running") {
            // Audio time is frozen. Only remember how to fill the current window once
            // it runs, even when no more animation frames arrive during startup.
            if (this.#cueStart) this.#cueStart.refill = () => {
                if (!this.#checkPause()) this.cues(state, sounds, elapsed + (clock() - now));
            };
            return;
        }
        // Distinct custom IDs can now resolve to the same pack sound. Queue it once per chord.
        const chord = new Map();
        let onset;
        const flush = () => {
            for (const { when, sample, sound, groups } of chord.values()) {
                if (state.auto && sample) this.#sample(when, sample.buffer, sample.gain, this.#queued, groups);
                else if (state.auto) {
                    const [pitch, rises, level] = HIT_TONES[sound] ?? HIT_TONES[0];
                    this.#tone(when, pitch, this.prefs.hits, "triangle", this.#queued, rises, level, groups);
                }
                if (!sound?.pcm) this.#tone(when, 1410, this.prefs.guide, "sine");
            }
            chord.clear();
        };
        const play = (when, sound, custom, start, group = sound ?? 0) => {
            if (when !== onset?.when || start !== onset?.start) {
                flush();
                onset = { when, start };
            }
            const chart = custom >= 0 ? this.#hitsounds[custom] : undefined;
            if (sound?.pcm && (!state.auto || !this.prefs.hits)) return;
            const sample = sound?.pcm ? this.#accent(sound)
                : this.skinAudio?.resolve(sound, chart) ?? (chart && { buffer: chart, gain: 1 });
            const voice = sample?.buffer ?? sound;
            const shared = chord.get(voice);
            if (shared) shared.groups |= 1 << group;
            else if (chord.size < MAX_QUEUED_TONES) {
                chord.set(voice, { when, sample, sound, groups: 1 << group });
            }
        };
        if (this.#loop.active) {
            const base = audio.currentTime;
            let next;
            try {
                next = this.#loop.cues.fill(
                    sounds, base, MAX_CUE_LATENESS, base + CUE_LOOKAHEAD, MAX_QUEUED_TONES, play,
                );
                flush();
                if (this.#holdCues) {
                    const held = this.#sustain(state, this.#loop.cues.holdClock(), base);
                    if (held !== undefined && (next === undefined || held < next)) next = held;
                }
            } catch {
                this.#disableTones();
                return;
            }
            if (next !== undefined) this.#refill(next - base, () => this.cues(state, sounds));
            return;
        }
        const projected = state.at + Math.max(0, elapsed) * state.rate;
        const observed = this.#tailTimer === undefined ? this.audible() : undefined;
        // Only refine the next short queue. An old media position must not
        // move a new lap, cross zero or override the worker's transport.
        const edge = state.loop && state.at < state.loop[1] ? Math.min(state.loop[1], state.end) : state.end;
        const floor = state.laps && state.loop ? state.loop[0] : -Infinity;
        const tolerance = CUE_LOOKAHEAD * state.rate;
        const current = state.at >= 0 && observed >= floor && observed < edge && observed <= projected + tolerance
            && (observed >= state.at || projected - observed <= tolerance);
        const at = current ? observed : projected;
        // Do not let pre-roll queue a hit across the pending music start at zero.
        const end = state.at < 0 && this.#waitsForMusic ? Math.min(edge, 0) : edge;
        const to = Math.min(end, at + CUE_LOOKAHEAD * state.rate);
        const from = Math.max(this.#through ?? state.at, at - MAX_CUE_LATENESS * state.rate, floor);
        if (from >= end || projected >= end) return;
        this.#through = Math.max(from, to);
        const first = firstCue(sounds, from);
        let i = first;
        const base = audio.currentTime;
        let held;
        try {
            for (; i < sounds.length && sounds[i][0] < to; i++) {
                const [start, , sound, custom, group] = sounds[i];
                const before = sounds[i - 1];
                if (i > first && start === before[0] && sound === before[2] &&
                    custom === before[3] && group === before[4]) continue;
                const when = base + Math.max(0, (start - at) / state.rate);
                play(when, sound, custom, start, group);
            }
            flush();
            if (this.#holdCues) {
                held = this.#sustain(state, { start: at, stop: end, rate: state.rate, origin: base }, base);
            }
        } catch {
            this.#disableTones();
            return;
        }
        // Sleep through rests. If the next render is late, refill from the same
        // uncorrected observation, without asking the worker for another drawing.
        const sustainAt = held === undefined ? Infinity : at + (held - base) * state.rate;
        const next = Math.min(sounds[i]?.[0] ?? Infinity, sustainAt);
        if (next < end) {
            // Revisit the earlier deadline if a temporarily lagging decoder
            // catches up. Never poll faster than one refill interval.
            const until = (next - Math.max(at, projected)) / state.rate;
            this.#refill(until, () => this.cues(state, sounds, elapsed + (clock() - now)));
        }
    }

    #refill(until, fill) {
        const delay = Math.max(CUE_LOOKAHEAD - CUE_LEAD, until - CUE_LEAD);
        const timer = this.#cueTimer = setTimeout(() => {
            if (timer !== this.#cueTimer || this.#checkPause()) return;
            fill();
        }, timerDelay(delay));
    }

    #cueOutput(type) {
        const key = type === "triangle" ? "hits" : "guide";
        if (!this.#cueGains.has(key)) {
            const node = this.#audio.createGain();
            node.gain.value = this.prefs[key] / 100;
            node.connect(this.#audio.destination);
            this.#cueGains.set(key, node);
        }
        return this.#cueGains.get(key);
    }

    #voice(type, playback = true) {
        const audio = this.#audio;
        const source = audio.createOscillator();
        const gain = audio.createGain();
        source.type = type;
        // Calibration uses the music setting and must stay independent of the timing guide.
        const trim = playback && type === "triangle" ? audio.createGain() : undefined;
        source.connect(gain);
        if (trim) gain.connect(trim);
        (trim ?? gain).connect(playback ? this.#cueOutput(type) : audio.destination);
        return { source, gain, trim };
    }

    // A trial uses the same gain as the active preset without touching the transport's cue queue.
    async previewSkinSound(sample, signal) {
        if (!this.prefs.hits) throw Error(t("请先调高打击音音量。", "Turn up Hit sounds first."));
        signal.throwIfAborted();
        let audio;
        try {
            audio = this.#context();
            if (audio.state !== "running") await resumeOutput(audio, signal);
            signal.throwIfAborted();
            const queue = new Set();
            this.#sample(audio.currentTime, sample.buffer, sample.gain, queue);
            signal.addEventListener("abort", () => {
                for (const source of queue) source.stop();
                queue.clear();
            }, { once: true });
        } catch (cause) {
            if (signal.aborted) return;
            if (audio && !this.#cueStart) this.#releaseSuspended(audio);
            throw Error(t("无法试听，请检查音频输出。", "Check the audio output and try again."), { cause });
        }
    }

    #accent(sound) {
        if (!this.#accents.has(sound)) {
            const { pcm, rate } = sound;
            const buffer = this.#audio.createBuffer(1, pcm.length, rate);
            buffer.getChannelData(0).set(pcm);
            this.#accents.set(sound, { buffer, gain: 1 });
        }
        return this.#accents.get(sound);
    }

    #sample(at, buffer, volume, queue = this.#queued, groups, span) {
        if (!this.prefs.hits || queue.size >= MAX_QUEUED_TONES) return;
        const audio = this.#audio;
        const source = audio.createBufferSource();
        const gain = audio.createGain();
        source.buffer = buffer;
        gain.gain.value = HITSOUND_GAIN * volume;
        const scheduled = Math.max(at, audio.currentTime);
        if (span && scheduled >= span.finish) return;
        source.connect(gain);
        if (queue === this.#queued) {
            const trim = audio.createGain();
            gain.connect(trim).connect(this.#cueOutput("triangle"));
            this.#hitFaders.add(source, trim, groups, scheduled, Boolean(span));
        } else gain.connect(this.#cueOutput("triangle"));
        source.onended = () => this.#ended(source, queue);
        if (span) {
            const { sustain, release } = this.#riser;
            const cycle = buffer.duration - sustain;
            const age = span.age + (scheduled - at);
            source.loop = true;
            source.loopStart = sustain;
            source.loopEnd = buffer.duration;
            const time = Math.max(scheduled, span.finish - release);
            const fraction = Math.min(1, (span.finish - time) / release);
            gain.gain.setValueAtTime(HITSOUND_GAIN * volume * fraction, time);
            gain.gain.linearRampToValueAtTime(0, span.finish);
            source.start(scheduled, age < sustain ? age : sustain + (age - sustain) % cycle);
        } else source.start(scheduled);
        queue.add(source);
        source.stop(span?.finish ?? scheduled + Math.min(buffer.duration, MAX_HITSOUND_SECONDS));
    }

    // Decode the package's own hit sounds, by their place in `names` (D816). A failed decode
    // falls back per note to a skin recording or the app's own sound, with a notice.
    async hitsounds(names = [], files = []) {
        const load = ++this.#hitsoundLoad;
        this.#hitsounds = [];
        this.#resolveIssue("hitsounds");
        if (!names.length) return;
        let context;
        try {
            context = new OfflineAudioContext(2, 1, 48000);
        } catch {
            context = undefined;
        }
        const decoded = await Promise.all(names.map(async (_, i) => {
            const bytes = files[i];
            if (!bytes || !context) return null;
            try {
                return await context.decodeAudioData(bytes.slice().buffer);
            } catch {
                return null;
            }
        }));
        if (load !== this.#hitsoundLoad) return;
        this.#hitsounds = decoded;
        if (decoded.some((buffer) => !buffer)) this.#mediaNotice("hitsounds");
    }

    #ended(source, queue) {
        queue.delete(source);
        this.#hitFaders.end(source);
    }

    #tone(at, pitch, volume, type, queue = this.#queued, rises = false, level = 1, groups) {
        if (!volume || queue.size >= MAX_QUEUED_TONES) return;
        const playback = queue === this.#queued;
        const primed = playback && this.#primed.get(type);
        if (primed) this.#primed.delete(type);
        const { source, gain, trim } = primed || this.#voice(type, playback);
        at = Math.max(at, this.#audio.currentTime);
        if (trim) this.#hitFaders.add(source, trim, groups, at);
        source.frequency.setValueAtTime(pitch * (rises ? 0.85 : 1.25), at);
        source.frequency.exponentialRampToValueAtTime(pitch * (rises ? 1.35 : 0.75), at + 0.035);
        gain.gain.setValueAtTime(0, at);
        gain.gain.linearRampToValueAtTime((playback ? 100 : volume) * 0.0018 * level, at + 0.0015);
        // A soft sound also fades sooner, as the desktop's Drag does.
        gain.gain.exponentialRampToValueAtTime(0.0001, at + (level < 1 ? 0.035 : 0.055));
        source.onended = () => this.#ended(source, queue);
        source.start(at);
        queue.add(source);
        source.stop(at + 0.06);
    }
}
