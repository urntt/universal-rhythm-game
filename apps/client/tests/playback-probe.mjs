// Installed by browser_check only, after navigating to the cached player.
// A second worker draws the same chart without sharing the live stage or its effect clock.
async (test) => {
    const { Client } = await import("./client.mjs");
    const { LoopAudio } = await import("./loop-audio.mjs");
    const { Mixer } = await import("./media.mjs");
    const { default: options } = await import("./options.mjs");
    const get = (id) => document.getElementById(id);
    const seek = (at) => {
        const input = get("seek");
        input.valueAsNumber = at;
        input.dispatchEvent(new Event("input", { bubbles: true }));
    };
    const reference = new Client();
    const call = Client.prototype.call;
    const check = (type, args) => call.call(reference, type, args);
    const response = await fetch("./samples/Unary.adx");
    if (!response.ok) throw Error("No offline ADX sample");
    const data = new Uint8Array(await response.arrayBuffer());
    const opened = await check("open", { files: [{ name: "Unary.adx", data }], id: test.chart });
    if (opened.info.id !== test.chart) throw Error("Wrong reference difficulty");
    await check("control", { command: "rate", a: test.rate, now: 0 });
    let view = opened.info.field;
    let settings;
    let generation = 0;
    let directGeneration = -1;
    const updates = [];
    let pending;
    let next = 0;
    const stats = {
        frames: 0, starts: 0, stops: 0, layouts: 0, laps: 0, verified: 0, ring: 0, lines: 0, sources: [],
        maxGapMs: 0, maxError: 0, clock: 0, audioSeconds: 0, activeSeconds: 0, last: 0, problem: null,
    };
    const fail = (message) => {
        stats.problem ??= message;
    };
    async function compare(field, size, { hud, data }, epoch, mapping, times) {
        if (epoch !== directGeneration) {
            if (mapping) await check("layout", { field, settings: mapping });
            await check("control", { command: "seek", now: 0, a: test.start });
            await check("control", { command: "play", now: 0 });
            directGeneration = epoch;
        }
        // D839: a seek reconstructs a steady-rate Hold. Reproduce the actual display updates
        // on the independent clock, using the visual timestamp as a direct feed, without audio.
        for (const at of times) await check("draw", { size, now: (at - test.start) / test.rate });
        const result = await check("draw", { size, now: (hud.visual - test.start) / test.rate });
        const same = result.data.length === data.length && data.every((x, i) => x === result.data[i]);
        const keys = ["visual", "labels", "grade", "fixed", "combo", "last", "score"];
        if (!same || keys.some((key) => JSON.stringify(hud[key]) !== JSON.stringify(result.hud[key]))) {
            fail(`Different direct draw on ${field} at ${hud.visual}s`);
            return;
        }
        stats.verified++;
        stats[field]++;
    }

    // Count every usable paired observation on the live output, independently of report collection.
    // A layout change must preserve these, and the deliberate seek must discard the first run.
    const pairs = [];
    const readAudio = Mixer.prototype.frameAudio;
    Mixer.prototype.frameAudio = function(state, sample) {
        const reading = readAudio.call(this, state, sample);
        if (active && Number.isFinite(reading.leadMs) && !state.resync &&
            state.visual === state.at + state.rate * (test.offset_ms / 1000)) {
            if (pairs.length === options.syncSamples) pairs.shift();
            // Read the context independently of the mixer's copy of the counters.
            let counts;
            try {
                const stats = active.audio.playbackStats;
                if (stats) counts = [stats.underrunEvents, stats.underrunDuration];
            } catch {
                counts = null;
            }
            pairs.push([reading.leadMs, reading.clockSeconds, counts]);
        }
        return reading;
    };
    const select = LoopAudio.prototype.select;
    const play = LoopAudio.prototype.play;
    const stop = LoopAudio.prototype.stop;
    let clip;
    let active;
    let seeking = false;

    // The draw counter stops at the last completed request. Separately sample
    // the audio context and wall clock across the lifetime of each loop voice.
    function elapsed() {
        const { audioSeconds, activeSeconds } = stats;
        if (!active) return { audioSeconds, activeSeconds };
        return {
            audioSeconds: audioSeconds + (active.audio.currentTime - active.audioStart),
            activeSeconds: activeSeconds + (performance.now() - active.wallStart) / 1000,
        };
    }

    LoopAudio.prototype.select = function(...args) {
        clip = select.apply(this, args);
        return clip;
    };
    // Preparing a buffer takes time. Observe the actual loop source, independently of the chart cursor.
    const start = AudioBufferSourceNode.prototype.start;
    let scheduled;
    let initial;
    let seekDeltaFrames = null;
    AudioBufferSourceNode.prototype.start = function(...args) {
        if (this.loop) {
            const [when, offset = 0, duration] = args;
            scheduled = { source: this, when, offset, duration, wall: performance.now() };
        }
        return start.apply(this, args);
    };
    function checkSource(cut, audio, before, anchor) {
        const { source, when, offset, duration } = scheduled;
        const { buffer, loopStart, loopEnd, playbackRate } = source;
        if (source.context !== audio || buffer !== cut.buffer || loopStart !== 0 || duration !== undefined ||
            (loopEnd !== 0 && loopEnd !== buffer.duration) || (source.detune?.value ?? 0) !== 0 ||
            !(before <= when && when <= audio.currentTime)) {
            fail("Unexpected loop source, bounds or start time");
        }
        const rate = buffer.sampleRate;
        const speed = playbackRate.value;
        const offsetFrames = offset * rate;
        const periodFrames = buffer.length / speed;
        stats.sources.push({ rate, offsetFrames, periodFrames });
        // Compare the two schedules at the same context time. The output sample may start after the jump.
        if (!initial) {
            initial = { audio, buffer, when, offset, speed };
        } else if (audio === initial.audio && buffer === initial.buffer && speed === initial.speed) {
            seekDeltaFrames = (offset - initial.offset - (when - initial.when) * speed) * rate;
        }
        const at = (anchor - test.start) / test.rate;
        const lap = (test.stop - test.start) / test.rate;
        if (!(Math.abs(offsetFrames / speed - at * rate) <= 1 && Math.abs(periodFrames - lap * rate) <= 1)) {
            fail("Loop source offset or period disagrees with the requested chart position");
        }
    }
    LoopAudio.prototype.play = function(cut, audio, level, state, now, ...args) {
        scheduled = undefined;
        const before = audio.currentTime;
        const result = play.call(this, cut, audio, level, state, now, ...args);
        if (result) {
            if (cut.start !== test.start || cut.stop !== test.stop || cut.tempo !== test.rate) {
                fail("Unexpected loop or stretch rate");
            }
            const anchor = stats.starts ? test.seek : test.start;
            if (Math.abs(state.position - anchor) > 0.000001) {
                fail(`Loop started at ${state.position}s instead of ${anchor}s`);
            }
            if (stats.starts && !seeking) fail("Unexpected restart");
            if (scheduled) checkSource(cut, audio, before, anchor);
            else fail("No Web Audio loop source started");
            const audioStart = scheduled?.when ?? before;
            const wallStart = scheduled?.wall ?? performance.now();
            scheduled = undefined;
            seeking = false;
            generation++;
            updates.length = 0;
            stats.starts++;
            pairs.length = 0;
            active = {
                now, position: state.position, laps: state.laps, last: now, previous: state.laps,
                audio, audioStart, wallStart,
            };
        }
        return result;
    };
    LoopAudio.prototype.stop = function() {
        if (this.active) {
            Object.assign(stats, elapsed());
            active = undefined;
            stats.stops++;
        }
        return stop.call(this);
    };

    function observe(request, result, voice) {
        const { now, offset, size } = request;
        const { hud } = result;
        const { start, stop, rate } = test;
        if (!hud.playing || hud.ended || hud.rate !== rate || hud.position < start || hud.position >= stop) {
            fail("Unexpected playback state");
        }
        if (now < voice.last || hud.laps < voice.previous) fail("Loop clock regressed");
        const delta = hud.position - voice.position + (hud.laps - voice.laps) * (stop - start);
        const error = Math.abs(delta - (now - voice.now) * rate);
        stats.maxError = Math.max(stats.maxError, error);
        if (!(error < 0.000001)) fail(`Clock disagreement of ${error}s`);
        const expected = Math.min(stop, hud.position + rate * test.offset_ms / 1000);
        if (offset !== test.offset_ms / 1000 || !(Math.abs(expected - hud.visual) < 0.000001)) {
            fail("Unexpected visual timestamp");
        }
        stats.laps += hud.laps - voice.previous;
        stats.clock += now - voice.last;
        voice.previous = hud.laps;
        voice.last = now;
        stats.frames++;
        const time = performance.now();
        if (stats.last) stats.maxGapMs = Math.max(stats.maxGapMs, time - stats.last);
        stats.last = time;
        // Retain only timestamps between comparisons. A layout change or seek starts a fresh history.
        if (!pending && time >= next && !stats.problem) {
            next = time + 1000;
            const checked = compare(view, size, result, generation, settings, updates.splice(0));
            pending = checked.catch((error) => fail(error.message)).finally(() => {
                pending = undefined;
            });
        } else if (view === "lines" && !stats.problem) {
            updates.push(hud.visual);
        }
    }
    Client.prototype.call = async function(type, params, ...rest) {
        const voice = active;
        const result = await call.call(this, type, params, ...rest);
        if (type === "layout") {
            view = result.info.field;
            settings = params.settings;
            generation++;
            updates.length = 0;
            stats.layouts++;
        }
        if (type === "draw" && voice && voice === active) observe(params, result, voice);
        return result;
    };
    window.playback = {
        ready: () => !!clip && !clip.pending && !!(clip.buffer || clip.samples),
        seek() {
            seeking = true;
            seek(test.seek);
        },
        read: () => ({
            ...stats, ...elapsed(), view, online: navigator.onLine, nodes: document.querySelectorAll("*").length,
        }),
        sync: () => ({
            leads: pairs.map(([lead]) => lead),
            counters: pairs.map(([, , counts]) => counts ?? null),
            span: pairs.at(-1)?.[1] - pairs[0]?.[1],
        }),
        // Read the prepared samples only after pausing. Transfer one mono period, not the whole song.
        reference() {
            const buffer = clip.buffer;
            const left = buffer.getChannelData(0);
            const right = buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : left;
            const mono = left.map((value, i) => (value + right[i]) / 2);
            const bytes = new Uint8Array(mono.buffer);
            let raw = "";
            const chunk = 8192;
            for (let i = 0; i < bytes.length; i += chunk) {
                raw += String.fromCharCode(...bytes.subarray(i, i + chunk));
            }
            return { rate: buffer.sampleRate, mono: btoa(raw), seekDeltaFrames };
        },
        finish: async () => {
            await pending;
            AudioBufferSourceNode.prototype.start = start;
            reference.dispose();
            return window.playback.read();
        },
    };
    seek(test.start);
    get("loop").click();
    seek(test.stop);
    get("loop").click();
}
