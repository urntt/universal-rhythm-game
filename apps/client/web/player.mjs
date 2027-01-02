import { journal, logEvent } from "./journal.mjs";
import { Client } from "./client.mjs";
import { CoverBackdrop } from "./cover.mjs";
import options from "./options.mjs";
import { createGradePainter, createPainter } from "./draw.mjs";
import { LocalSkins } from "./skins.mjs";
import { activeFeedback, followsRing } from "./catalog.mjs";
import { screenFilter } from "./screen-effects.mjs";
import { playbackRate } from "./speed.mjs";
import { Mixer } from "./media.mjs";
import { hitKeys, playbackCues } from "./hit-levels.mjs";
import { ExtraVideos } from "./extra-videos.mjs";
import { tintFilter } from "./tint.mjs";
import { loopEnd } from "./media-clock.mjs";
import { FrameMonitor } from "./monitor.mjs";
import { SyncReadings } from "./sync-readings.mjs";
import { Timeline, tempoAt } from "./timeline.mjs";
import { outputOffset } from "./offsets.mjs";
import { $, act, el, format, icon, notice, report, t, timerDelay, tip, updateText } from "./ui.mjs";

const INITIAL = { playing: false, position: 0, at: 0, rate: 1, scroll: 1, auto: true };
// Keep sub-frame loops from starving the UI. A late wake gets the current lap from Rust.
const MIN_LOOP_INTERVAL_MS = 16;
const cssColor = rgb => "#" + rgb.toString(16).padStart(6, "0");
const PLAYBACK_OPTIONS = ["rate", "scroll", "ringSpeeds", "auto", "effects", "screenEffects", "contacts"];

export class Player {
    #client = new Client();
    #revision = 0;
    #confirmed = 0;
    #gridRevision = 0;
    #motion;
    #intent;
    #pauseRequest;
    #switchingViews;
    #layoutIntent;
    #choice;
    #badge;
    #dirty = false;
    #tick = 0;
    #lastTick;
    #monitor = new FrameMonitor();
    #painter;
    #sideGrade = false;
    #timer;
    #pendingSync;
    #destination;
    #marking;
    #pauseAt;
    #loopChange;
    #loopNotice;
    #hasTruncated = false;
    #lastDraw;
    #words;
    #extras = new ExtraVideos($("extras"), () => this.invalidate());
    #backdrop = new CoverBackdrop($("illustration"),
        params => this.#client.call("cover", params, [params.pixels.buffer]), () => this.invalidate(),
        () => notice(t("曲绘模糊不可用。已显示原图，可重新选择模糊强度重试。",
            "Artwork blur unavailable. Showing the original. Change the blur setting to retry.")));
    #gradeOpacity = 1;
    #gradePainter = createGradePainter();
    #song = {};
    #played = false;
    openingChart = false;
    info;
    source;
    chartOffsetMs;
    #viewOverrides;
    skins;
    #chartSheet;

    get viewOverrides() {
        return this.#viewOverrides;
    }

    set viewOverrides(values) {
        const before = this.#viewOverrides;
        this.#viewOverrides = values;
        // Apply pending edits immediately and roll back the media as well as the controls on a failed save.
        if (!this.openingChart && (before?.musicOffset !== values?.musicOffset ||
            before?.normalizeMusic !== values?.normalizeMusic ||
            hitKeys.some(key => before?.[key] !== values?.[key]) ||
            before?.brightness !== values?.brightness || before?.coverBlur !== values?.coverBlur ||
            before?.skipVideo !== values?.skipVideo)) this.appearance();
    }

    viewValue(key) {
        if (key === "rate") return playbackRate(this.prefs);
        return this.viewOverrides?.[key] ?? this.prefs[key];
    }
    state = INITIAL;
    prefs;
    timeline;
    mixer;
    syncReadings = new SyncReadings();

    constructor(prefs) {
        this.prefs = prefs;
        $("resume").onclick = act(async () => {
            const at = this.#resumePoint();
            if (at === undefined) return;
            // One command keeps seeking and playback ordered against Pause and a new chart selection.
            await this.control("resume", at);
        });
        this.timeline = new Timeline(prefs);
        this.mixer = new Mixer(prefs, () => {
            if (!this.#playing) return;
            logEvent("outputLost");
            this.suspend().catch(report);
            notice(t("音频输出中断，已暂停。检查设备后按播放继续",
                "Audio interrupted. Check the output, then press Play to resume."));
        }, key => this.viewValue(key));
        this.mixer.addEventListener("sinkchange", () => this.syncReadings.finish());
        this.mixer.onReady = () => {
            if (this.#playing && !this.#motion) this.#readHead();
        };
        this.createPainter();
        new ResizeObserver(([{ contentRect: { width, height } }]) => {
            // A small disc cannot contain the full judgment below the combo.
            // Leave a column wide enough for two short lines beside the disc.
            this.#sideGrade = height < 300 && width >= height + 100;
            this.#placeGrade();
            this.invalidate();
        }).observe($("graphics"));
        new ResizeObserver(() => this.invalidate()).observe($("wave"));
        this.appearance();
    }

    createPainter() {
        this.#painter?.dispose();
        this.#painter = createPainter($("graphics"), this.prefs.compatibility, (event) => {
            event.preventDefault();
            this.prefs.compatibility = true;
            this.createPainter();
            logEvent("deviceLost");
            notice(t("图形设备已断开，已切换到兼容模式", "Graphics device lost. Using compatibility mode."));
        });
        this.#painter.programs(this.info?.screenPrograms);
        this.#painter.skin(this.skins?.sheet, this.#chartSheet);
        journal.renderer = this.#painter.name;
        this.#configureMonitor(true);
        logEvent("rendererReady");
        if (!this.prefs.compatibility && this.#painter.name !== "WebGL 2") {
            logEvent("fallback");
            notice(t("WebGL 2 不可用，已切换到兼容模式", "WebGL 2 unavailable. Using compatibility mode."));
        }
        this.invalidate();
    }

    get backend() {
        return this.#painter.name;
    }

    #configureMonitor(restart = false) {
        if (!this.prefs.monitor) this.syncReadings.clear();
        else if (restart || !this.state.playing || !this.mixer.musicPercent()) this.syncReadings.finish();
        if (!this.prefs.monitor || !this.state.playing) this.#painter.clearTiming();
        this.#monitor.configure(this.prefs.monitor, this.state.playing, this.backend, restart);
    }

    appearance() {
        $("backdrop").style.setProperty("--brightness", this.viewValue("brightness") / 100);
        this.#backdrop.set(this.viewValue("brightness") > 0 ? this.viewValue("coverBlur") : "off");
        $("stage").classList.toggle("no-hud", !this.prefs.hud);
        $("stage").classList.toggle("mark-input", Boolean(this.prefs.inputMarkers));
        this.#configureMonitor();
        this.mixer.volume();
        this.#extras.enabled = this.mixer.videoEnabled;
        this.invalidate();
    }

    get #busy() {
        return this.openingChart || Boolean(this.#switchingViews);
    }

    // Layout changes replace info, but pending library edits still belong to the same chart.
    // A successful open or difficulty change starts a fresh session, even for the same file.
    get chartSession() {
        return this.#song;
    }

    async open(source, id, at, field, signal) {
        if (this.#choice) await Promise.allSettled([this.#choice.done]);
        signal?.throwIfAborted();
        const { files, format, level } = source;
        await this.#replace(async () => {
            const data = await this.#read({ files, format, level, id, field }, source, signal);
            await this.#present(data, source, at);
        }, signal);
    }

    async select(id) {
        // The worker owns a single mutable preview. Finish an accepted selection,
        // then use only the most recent input, including a return to the original.
        if (this.#choice) {
            this.#choice.id = id;
            return this.#choice.done;
        }
        if (this.openingChart || id === this.info.id) return;
        const choice = this.#choice = { id };
        choice.done = this.#replace(async () => {
            while (choice.id !== this.info.id) {
                const target = choice.id;
                const pending = choice.pending = {};
                let data;
                try {
                    data = await this.#client.call("select", { id: target, reusable: this.mixer.reusable });
                } catch (error) {
                    if (pending.duration != null) this.control("audio", pending.duration).catch(report);
                    if (target === choice.id) throw error;
                    logEvent("loadFailed");
                    continue;
                } finally {
                    choice.pending = undefined;
                }
                await this.#present(data, this.source);
                if (target === choice.id) break;
            }
        });
        return choice.done;
    }

    #loading(active) {
        this.cancelPauseRequest();
        this.openingChart = active;
        $("loading").hidden = !active;
        this.#chartControl();
        this.onloading?.(active);
        this.onchartchange?.();
        this.#resumeButton();
    }

    async #replace(change, signal) {
        if (this.openingChart) throw Error(t("请等待当前谱面载入", "Please wait for the current chart to finish loading."));
        try {
            this.#loading(true);
            if (this.#switchingViews) await Promise.allSettled([this.#switchingViews]);
            await this.suspend();
            ++this.#revision;
            await change();
        } catch (error) {
            if (!signal?.aborted) logEvent("loadFailed");
            throw error;
        } finally {
            this.#choice = undefined;
            this.#loading(false);
            this.invalidate();
        }
    }

    #accented;
    #acceptView(info) {
        this.#chartSheet = info.chartSheet;
        delete info.chartSheet;
        this.info = info;
        this.#accented = info.firework ? playbackCues(info) : undefined;
        this.mixer.setTouchHolds(info);
        if (info.skin) this.skins.accept(info.skin);
        this.mixer.skinAudio = this.skins?.audio;
        this.#painter?.skin(this.skins?.sheet, this.#chartSheet);
        $("backdrop")?.style.setProperty("--shade", String(this.#shade()));
        this.#painter?.programs(info.screenPrograms);
        // The new title and score label can appear before the worker returns its first draw.
        // Discard the old frame only after a successful switch. Keep the canvas measurable.
        const stage = $("stage");
        stage.classList.add("awaiting-frame");
        stage.removeAttribute("aria-describedby");
    }

    async #present({ info, media, retained, extras, hitsounds }, source, at) {
        this.#song = {};
        this.#played = false;
        const generation = this.#song;
        this.#acceptView(info);
        this.source = source;
        this.chartOffsetMs = undefined;
        this.viewOverrides = undefined;
        this.#hasTruncated = false;
        this.#destination = undefined;
        this.#motion = undefined;
        this.#marking = undefined;
        this.#pauseAt = undefined;
        this.#loopChange = undefined;
        this.#loopNotice?.();
        this.#loopNotice = undefined;
        this.timeline.set(info);
        // Resolve this difficulty before assigning a source to any of its video elements.
        await this.onopen?.();
        if (generation !== this.#song) return;
        await this.#extras.load(info.videos, extras, this.mixer.videoEnabled);
        if (generation !== this.#song) return;
        await this.mixer.hitsounds(info.hitsounds, hitsounds);
        if (generation !== this.#song) return;
        if (!retained?.includes("illustration")) this.#backdrop.set("off");
        const sourceWorker = this.#client;
        const musicName = info.media?.music;
        await this.mixer.load(info, media, (duration) => {
            if (generation !== this.#song) return;
            // An audio command queued behind select would extend the next chart and discard
            // its new grid with the old reply. A retained decoder reports again on success.
            if (this.#choice?.pending) this.#choice.pending.duration = duration;
            else this.control("audio", duration).catch(report);
        }, (peaks) => {
            this.timeline.audio = peaks;
            this.invalidate();
        }, retained, () => sourceWorker.call("musicSource", { name: musicName }));
        if (generation !== this.#song) return;
        this.appearance();
        // Per-difficulty settings become available only after the library opens the visit.
        // The initial worker view is native or a default conversion from a preview link.
        const settings = this.mappingSettings();
        const changed = settings.ring.mirror !== "off" || settings.ring.rotation ||
            Object.values(settings.mods).some(Boolean);
        if (info.mapping || (info.field === "ring" && changed)) {
            await this.#loadLayout(info.field, settings);
        }
        for (const key of PLAYBACK_OPTIONS) {
            if (key === "ringSpeeds") {
                await this.control(key, this.viewValue("ringSpeed"), this.viewValue("touchSpeed"));
            } else await this.control(key, Number(this.viewValue(key)));
        }
        if (Number.isFinite(at)) await this.#control("seek", at);
        this.timeline.render(this.state, false);
        this.details();
        logEvent("loaded");
        if (info.mapping) logEvent("approximation");
    }

    async #read(data, source, signal) {
        signal?.throwIfAborted();
        // Keep the last preview alive until the next worker has a valid scene and media manifest.
        // A fresh module also releases the old Wasm heap, which cannot shrink after a large package.
        const candidate = new Client();
        const cancel = () => candidate.dispose(signal.reason);
        signal?.addEventListener("abort", cancel, { once: true });
        try {
            let result = await candidate.call("open", data);
            if (data.id === undefined && result.info.record) {
                const record = result.info.record;
                const id = await this.preferred?.(record, source);
                signal?.throwIfAborted();
                if (id && id !== result.info.id) {
                    // Reuse the first transfer before attaching any URLs to the page.
                    const { media, info } = result;
                    result = await candidate.call("select", { id, reusable: info.media });
                    for (const key of result.retained) result.media[key] = media[key];
                    if (result.retained.includes("video")) result.info.videoTiming = info.videoTiming;
                    result.retained = [];
                    result.info.record = record;
                }
            }
            signal?.throwIfAborted();
            const skins = new LocalSkins(candidate, (current) => {
                if (this.skins !== current) return;
                this.#revision++;
                this.mixer.skinAudio = current.audio;
                this.#painter?.skin(current.sheet, this.#chartSheet);
                this.invalidate();
            }, () => JSON.stringify(this.#grades()));
            try {
                await skins.restore(signal);
            } catch (error) {
                signal?.throwIfAborted();
                notice(t("部分皮肤无法恢复，保留原设置并使用默认外观",
                    "Could not restore the skin. Using built-in art and keeping your settings."));
            }
            signal?.throwIfAborted();
            this.skins = skins;
            this.#client.dispose();
            this.#client = candidate;
            return result;
        } catch (error) {
            if (!signal?.aborted) candidate.dispose();
            throw error;
        } finally {
            signal?.removeEventListener("abort", cancel);
        }
    }

    // Keep the preview independent from the converter's export settings.
    mappingSettings(strategy = this.prefs.strategy) {
        const style = this.viewValue("slideStyle");
        return {
            strategy,
            slide_style: style,
            ...(style === "independent" ? { slide_flicks: this.viewValue("dragFlick") } : {}),
            ...(style === "track" || style === "floating" ? { path_flick: this.viewValue("pathFlick") } : {}),
            touches: this.viewValue("touchLine") ? "line" : "converge",
            breaks: this.viewValue("breakFlick") ? "flick" : "marker",
            fireworks: "lines", mines: "fake",
            flicks: this.viewValue("ringFlicks"),
            drags: this.viewValue("ringDrags"),
            lanes: this.viewValue("ringLanes"),
            ring: { mirror: this.viewValue("ringMirror"), rotation: this.viewValue("ringRotation") },
            mods: {
                all_break: this.viewValue("allBreak"),
                all_ex: this.viewValue("allEx"),
                all_touch: this.viewValue("allTouch"),
            },
        };
    }

    async refreshNoteMods() {
        const target = this.#layoutIntent?.field ?? this.info?.field;
        if (target && (this.#layoutIntent || target === "ring" || this.info.mapping)) await this.layout(target);
    }

    async refreshMapping(target, native = false) {
        const field = this.#layoutIntent?.field ?? ((native || this.info?.mapping) && this.info?.field);
        if (field === target) await this.layout(field);
    }

    async layout(field, strategy = this.prefs.strategy) {
        if (!this.info || this.openingChart) return;
        // The worker owns one mutable view. Let it finish its current request, then resolve the
        // newest settings for this difficulty. Earlier queued requests must not replace them.
        const intent = this.#layoutIntent = { field, session: this.chartSession };
        if (this.#switchingViews) {
            await Promise.allSettled([this.#switchingViews]);
            if (intent !== this.#layoutIntent) return;
            if (this.openingChart || this.chartSession !== intent.session) {
                this.#layoutIntent = undefined;
                return;
            }
        }
        try {
            await this.#loadLayout(field, this.mappingSettings(strategy));
            logEvent("layout");
            if (this.info.mapping) logEvent("approximation");
            this.mixer.cancel();
            if (this.#playing && !this.mixer.starting) this.#readHead();
            this.details();
        } finally {
            if (this.#layoutIntent === intent) this.#layoutIntent = undefined;
            this.invalidate();
        }
    }

    async #loadLayout(field, settings) {
        const revision = ++this.#revision;
        try {
            this.#switchingViews = this.#client.call("layout", { field, settings });
            const { info } = await this.#switchingViews;
            // A longer track may already have supplied an updated grid for this same chart.
            if (revision < this.#gridRevision) {
                const { end, bars, tempo } = this.info;
                Object.assign(info, { end, bars, tempo });
            } else {
                this.#gridRevision = revision;
            }
            this.#acceptView(info);
            this.timeline.info = info;
        } finally {
            this.#switchingViews = undefined;
        }
    }

    #chartControl() {
        const chart = $("chart");
        if (this.info) {
            chart.value = this.#choice?.id ?? this.info.id;
            // Selection can be pending while the first worker still has no chart list.
            const badge = this.info.charts?.find(item => item.id === chart.value)?.badge;
            if (badge !== this.#badge) {
                const tier = chart.closest(".tier");
                tier.style.setProperty("--tier-ink", badge ? cssColor(badge.ink) : "");
                tier.style.setProperty("--tier-edge", badge ? cssColor(badge.accent) + "b8" : "");
                this.#badge = badge;
            }
        }
        chart.disabled = (this.openingChart && !this.#choice) || !(this.info?.charts?.length > 1);
    }

    #placeGrade() {
        const grade = $("grade");
        const group = $(this.info?.field === "ring" && this.#sideGrade ? "result" : "streak");
        if (grade.parentElement !== group) group.append(grade);
    }

    details() {
        const info = this.info;
        if (!info) return;
        document.title = (info.title || this.source.name) + " · URG";
        $("song").textContent = info.title || this.source.name;
        $("song").title = $("song").textContent;
        $("artist").textContent = info.artist || "—";
        $("chart").replaceChildren();
        for (const chart of info.charts) {
            const level = chart.level ? "  " + chart.level : "";
            const label = chart.name || (chart.level ? "" : chart.id);
            $("chart").add(new Option((label + level).trim(), chart.id));
        }
        this.#chartControl();
        for (const field of ["ring", "lines"]) {
            $(field).setAttribute("aria-pressed", String(info.field === field));
        }
        $("stage").classList.toggle("falling", info.field === "lines");
        // A chart shown as written draws its combo over the notes, as Phira does (D809).
        $("stage").classList.toggle("written", info.field === "lines" && !info.mapping);
        this.#placeGrade();
        $("mapped").hidden = !info.mapping;
        this.onspeeds?.();
        this.invalidate();
    }

    get #playing() {
        return this.#intent?.pending ?? this.state.playing;
    }

    #grades() {
        return {
            hud: this.prefs.hud,
            ringGrade: this.viewValue("ringGrade"),
            lineGrade: this.viewValue("lineGrade"),
            perfectLabel: this.viewValue("perfectLabel"),
            breakLabel: this.viewValue("breakLabel"),
            holdLabel: this.viewValue("holdLabel"),
            noteFilter: this.viewValue("noteFilter"),
            touchFilter: this.viewValue("touchFilter"),
            slideFilter: this.viewValue("slideFilter"),
            breakFilter: this.viewValue("breakFilter"),
            fastLate: this.viewValue("fastLate"),
            breakFastLate: this.viewValue("breakFastLate"),
            lineFilter: this.viewValue("lineFilter"),
            lineFade: this.viewValue("lineFade"),
            areaFeedback: this.viewValue("areaFeedback"),
            touchRadius: this.viewValue("touchRadius"),
            sensorStyle: this.viewValue("sensorStyle"),
            ringPrimary: this.viewValue("ringPrimary"),
            ringSecondary: this.viewValue("ringSecondary"),
            ringCenter: this.viewValue("ringCenter"),
            slideSpacing: this.viewValue("slideSpacing"),
            lineIndicator: this.viewValue("lineIndicator"),
            lineMirror: this.viewValue("lineMirror"),
            lineAspect: this.viewValue("lineAspect"),
            outerDistance: this.viewValue("outerDistance"),
            innerDistance: this.viewValue("innerDistance"),
            appearRate: this.viewValue("appearRate"),
            slideFadeMs: this.viewValue("slideFadeMs"),
            feedback: activeFeedback(this),
        };
    }

    async suspend() {
        this.mixer.releasePitchWorker();
        if (this.#playing) await this.control("pause");
        this.#painter?.release();
    }

    #offset() {
        return ((outputOffset(this.prefs) ?? 0) + (this.chartOffsetMs ?? 0)) / 1000;
    }

    #cancelPendingSync() {
        clearTimeout(this.#pendingSync?.timer);
        this.#pendingSync = undefined;
    }

    #readHead() {
        this.#cancelPendingSync();
        const request = this.#pendingSync = {};
        this.control("state").catch((error) => {
            if (request !== this.#pendingSync) return;
            this.#cancelPendingSync();
            this.mixer.pause();
            this.state.playing = false;
            this.controls();
            report(error);
        });
    }

    #holdExpiredLoop(now) {
        const stop = this.#pendingSync?.stop;
        if (!Number.isFinite(stop) || !this.#playing || this.mixer.starting || (now ?? this.mixer.time) < stop) {
            return false;
        }
        if (this.mixer.holdLoop()) this.#readHead();
        return true;
    }

    #watchClock(state, now) {
        this.#cancelPendingSync();
        if (!this.#playing || this.mixer.starting) return;
        const end = loopEnd(state);
        const active = Number.isFinite(end);
        // position is the transport at request time. The audible and visual samples can
        // be offset, and waiting for a frame can let both media elements play past B.
        // Playing into A from an earlier seek changes the lower visual bound.
        // Refresh that sample without pausing either stream on the way in.
        // A negative lead-in must also wake at the music start, even without a loop.
        let boundary = active ? (state.position < state.loop[0] ? state.loop[0] : end) : Infinity;
        if (state.position < 0) boundary = Math.min(0, boundary);
        const musicEnd = this.mixer.musicEnd;
        if (state.position < musicEnd) boundary = Math.min(musicEnd, boundary);
        if (!Number.isFinite(boundary)) return;
        const deadline = now + (boundary - state.position) / state.rate;
        const stop = active ? now + (end - state.position) / state.rate : Infinity;
        const wake = this.#pendingSync = { stop };
        const check = () => {
            if (wake !== this.#pendingSync || !this.#playing || this.mixer.starting) return;
            const at = this.mixer.time;
            const remaining = deadline - at;
            if (remaining > 0) {
                wake.timer = setTimeout(check, timerDelay(this.mixer.boundaryDelay(remaining)));
                return;
            }
            if (this.#holdExpiredLoop(at)) return;
            if (boundary === musicEnd) {
                const tail = Math.min(this.mixer.editTail, stop - at);
                if (!wake.finishing && tail > 0) {
                    wake.finishing = true;
                    wake.timer = setTimeout(check, timerDelay(tail));
                    return;
                }
                if (!this.mixer.finishMusic()) return;
            }
            this.#readHead();
        };
        const delay = timerDelay(this.mixer.boundaryDelay(deadline - this.mixer.time));
        wake.timer = setTimeout(check, Math.max(boundary === end ? MIN_LOOP_INTERVAL_MS : 0, delay));
    }

    control(command, a, b) {
        // Never enqueue a transport command behind a worker selection. Only the new
        // preview's own starting position may seek while controls are unavailable.
        if (this.openingChart && command !== "pause" && command !== "audio" && !PLAYBACK_OPTIONS.includes(command)) {
            return Promise.resolve();
        }
        return this.#control(command, a, b);
    }

    async #control(command, a = 0, b = 0) {
        if (!this.info) return;
        const loop = ["loop", "beginLoop", "clearLoop"].includes(command);
        const starting = command === "play" || command === "resume";
        const transport = starting || command === "pause";
        const step = ["seconds", "beats", "measures", "frames"].includes(command);
        const reposition = step || command === "seek" || command === "resume" || command === "beginLoop";
        const moving = reposition || loop || transport || command === "rate";
        if (moving) this.cancelPauseRequest();
        // Pause must also supersede a pending play (or seek) before the worker has replied.
        // Keep the token after settlement so even an out-of-order reply stays obsolete.
        if (transport) this.#intent = { pending: starting };
        const intent = this.#intent;
        const generation = this.#song;
        const wake = command === "state" ? this.#pendingSync : undefined;
        let now, state, videoAt, revision;
        try {
            if (moving) this.mixer.cancel();
            if (starting) this.mixer.unlock();
            if (command === "pause") {
                this.mixer.pause();
                // A relative step can hold up the whole queue. Its mark and any other commands ahead
                // of this pause must not advance the song through time the output spent silent.
                if (this.#marking) this.#pauseAt ??= this.mixer.time;
            }
            // Unlock and pause inside the gesture. Only dispatch waits for a loop endpoint
            // whose position depends on a step the worker hasn't finished yet.
            while (this.#marking) {
                await this.#marking;
                if (generation !== this.#song || (this.#busy && command !== "pause")) return;
                if (starting && intent !== this.#intent) return;
                if (wake && wake !== this.#pendingSync) return;
            }
            if (!wake) this.#cancelPendingSync();
            revision = ++this.#revision;
            if (moving) this.#motion = { revision, fallback: this.#motion?.fallback };
            now = this.#pauseAt ?? this.mixer.time;
            if (command === "pause") this.#pauseAt = undefined;
            videoAt = this.mixer.videoTime;
            const reply = this.#client.call("control", { command, now, a, b, offset: this.#offset() });
            if (reposition) this.#destination = { revision, reply, step, at: command === "seek" ? a : undefined };
            state = await reply;
        } finally {
            if (transport) intent.pending = undefined;
            if (this.#destination?.revision === revision) this.#destination = undefined;
            if (this.#motion && this.#motion.revision === revision) {
                const { fallback } = this.#motion;
                this.#motion = undefined;
                if (!state && generation === this.#song && intent === this.#intent) {
                    // A failed final move leaves the worker at its last accepted position.
                    if (fallback && fallback.intent === intent) this.#syncControl(fallback, revision);
                    else this.invalidate();
                }
            }
        }
        if (generation !== this.#song) return;
        if (state.grid) {
            // A seek or pause supersedes the returned position but still uses the
            // duration accepted by the worker. Order grid updates independently.
            const { grid, ...transport } = state;
            state = transport;
            if (revision > this.#gridRevision) {
                this.#gridRevision = revision;
                Object.assign(this.info, { bars: grid.bars, tempo: grid.tempo, end: state.end });
                this.timeline.info = this.info;
                this.invalidate();
            }
        }
        if (intent !== this.#intent || (wake && wake !== this.#pendingSync)) return;
        if ((intent?.pending === false && state.playing) || revision < this.#confirmed) return;
        this.#confirmed = revision;
        this.state = { ...state, at: state.position };
        if (command === "auto") this.mixer.cancel();
        if (!this.#busy) {
            if (transport) logEvent(starting ? "play" : "pause");
            else if (command === "rate") logEvent("speed");
            else if (loop) logEvent("loop");
            else if (moving) logEvent("seek");
        }
        // Keep the reply available to marks and later relative steps, but never seek the
        // decoders, schedule hits or arm a loop timer for an already superseded position.
        const sample = { state, moving, now, videoAt, intent };
        if (this.#motion && this.#motion.revision > revision) {
            sample.moving ||= Boolean(this.#motion.fallback?.moving);
            this.#motion.fallback = sample;
        } else {
            // A later observation includes the move even if its own reply was delayed.
            if (this.#motion) {
                this.#motion = undefined;
                sample.moving = true;
            }
            this.#syncControl(sample, revision);
        }
        return state;
    }

    #syncControl({ state, moving, now, videoAt }, revision) {
        // Only accepted moves split the review. Ordinary loop wraps and layout changes keep the clock.
        if (moving) this.syncReadings.finish();
        this.mixer.sync(state, moving, now, videoAt);
        this.mixer.cues(this.state, this.#accented ?? this.info.sounds, this.mixer.elapsed);
        // The next draw can arrive much later. Leave a newer pointer or keyboard seek alone.
        if (!this.#busy && moving && revision === this.#revision && !this.timeline.dragging) {
            this.timeline.render(this.state, false);
        }
        this.controls();
        this.invalidate();
        this.#watchClock(state, now);
    }

    async bookmarkPosition() {
        const generation = this.#song;
        while (this.#marking) await this.#marking;
        if (generation !== this.#song || this.#busy) return;
        const target = this.#destination;
        if (!target) return this.state.at;
        // Capture this request even if another move arrives before its reply.
        const state = await target.reply;
        if (generation === this.#song && !this.#busy) return state.position;
    }

    async toggleLoop() {
        const generation = this.#song;
        while (this.#marking) await this.#marking;
        if (generation !== this.#song || this.#busy) return;
        // A third press can arrive before the worker acknowledges B.
        const active = this.#loopChange?.enabled ?? Boolean(this.state.loop);
        const target = this.#destination;
        let at = target?.at ?? this.state.at;
        if (!active && target?.step) {
            // A slider has an absolute target. Only Rust knows where a relative step lands.
            // Release later commands once we can enqueue beginLoop, without waiting for its reply.
            const marking = this.#marking = target.reply.then((state) => state.position, () => undefined);
            at = await marking;
            if (this.#marking !== marking) return;
            this.#marking = undefined;
            if (at == null || this.#busy) return;
        }
        const first = this.timeline.pending;
        this.timeline.pending = undefined;
        if (!active && first == null) {
            this.timeline.pending = at;
            this.#loopNotice = notice(t("已设置 A，再按一次设置 B", "A set. Press again to set B."));
        } else if (!active && Math.abs(at - first) < this.info.bookmarkTolerance) {
            this.#loopNotice = notice(t("已取消设置 A", "A cleared"));
        } else {
            const prompt = this.#loopNotice;
            prompt?.();
            const change = this.#loopChange = { enabled: !active };
            try {
                const result = active ? await this.control("clearLoop") : await this.control("beginLoop", first, at);
                if (result && this.#loopChange === change && this.#loopNotice === prompt) {
                    this.#loopNotice = notice(active ? t("已关闭循环", "Loop cleared") : t("已开启循环", "Loop enabled"));
                }
            } catch (error) {
                if (this.#loopChange === change && this.#loopNotice === prompt) this.timeline.pending = first;
                throw error;
            } finally {
                if (this.#loopChange === change) this.#loopChange = undefined;
            }
            return;
        }
        this.controls();
        this.invalidate();
    }

    cancelPauseRequest() {
        if (!this.#pauseRequest) return;
        clearTimeout(this.#pauseRequest.timer);
        this.#pauseRequest = undefined;
        delete $("play").dataset.confirm;
    }

    // Measure in real time, independent of the speed, a loop wrap or a worker response.
    #confirmPause() {
        const now = performance.now();
        const confirmed = this.#pauseRequest && now <= this.#pauseRequest.until;
        this.cancelPauseRequest();
        if (confirmed) return true;
        $("play").dataset.confirm = t("再点一次暂停", "Press again to pause");
        const until = now + options.pauseConfirmMs;
        const expire = () => {
            const remaining = until - performance.now();
            if (remaining <= 0) this.cancelPauseRequest();
            else this.#pauseRequest.timer = setTimeout(expire, Math.ceil(remaining));
        };
        this.#pauseRequest = { until, timer: setTimeout(expire, options.pauseConfirmMs) };
        return false;
    }

    async toggle(pointer = false) {
        if (pointer && this.prefs.doublePause && this.#playing && !this.#confirmPause()) {
            this.reveal();
            return;
        }
        await this.control(this.#playing ? "pause" : "play");
        this.reveal();
    }

    #resumePoint() {
        if (this.#busy || this.#playing || !this.info || this.state.loop || this.state.at !== this.info.start) return;
        return this.resumePosition?.();
    }

    #resumeButton() {
        // Changing the width of the range mid-gesture cancels the seek.
        if (this.timeline.dragging) return;
        const button = $("resume");
        const at = this.#resumePoint();
        button.hidden = at === undefined;
        if (button.hidden) return;
        const clock = format(at, true).replace(/\.00$/, "");
        updateText(button, t("从 " + clock + " 续播", "Resume " + clock));
    }

    controls() {
        const state = this.state;
        if (this.#played && !state.playing) {
            this.oncheckpoint?.(state.at).catch(() => notice(t(
                "播放进度未保存，请检查存储空间和权限",
                "Progress not saved. Check browser storage and permissions.",
            )));
        }
        this.#played = state.playing;
        if (!state.playing) this.cancelPauseRequest();
        this.#resumeButton();
        this.#configureMonitor();
        const symbol = state.playing ? "pause" : "play";
        $("backdrop").classList.toggle("playing", state.playing);
        if ($("play").dataset.icon !== symbol) icon($("play"), symbol);
        tip($("play"), state.playing ? t("暂停 空格", "Pause Space") : t("播放 空格", "Play Space"));
        $("autoFlag").hidden = !state.auto;
        $("loop").setAttribute("aria-pressed", String(Boolean(state.loop) || this.timeline.pending != null));
        this.onrate?.();
        if (!state.playing) this.reveal();
    }

    reveal() {
        clearTimeout(this.#timer);
        if ($("player").classList.contains("quiet")) this.invalidate();
        $("player").classList.remove("quiet");
        // An open panel or layout editor, a dragged timeline and a control the keyboard is on keep them (D831).
        const open = () => $("panel").open || $("stage").classList.contains("editing-layout");
        if (this.state.playing && this.prefs.hide && !open()) {
            this.#timer = setTimeout(() => {
                const focused = $("player").querySelector(":is(button, select, input):focus-visible");
                if (this.state.playing && !this.timeline.dragging && !open() && !focused) {
                    $("player").classList.add("quiet");
                }
            }, 3000);
        }
    }

    invalidate() {
        this.#dirty = true;
        if (!this.#tick && !this.#lastDraw) this.#tick = requestAnimationFrame((time) => this.#update(time));
    }

    async #update(time) {
        this.#tick = 0;
        if (!this.info || this.#busy || this.#motion || $("player").hidden) return;
        if (!this.#dirty && !this.state.playing) return;
        const fps = Number(this.prefs.fps);
        if (!this.#dirty && fps && this.#lastTick !== undefined && time - this.#lastTick < 1000 / fps - 1) {
            this.#tick = requestAnimationFrame((next) => this.#update(next));
            return;
        }
        const revision = this.#revision;
        this.#lastDraw = true;
        this.#dirty = false;
        try {
            const viewport = this.#painter.size(this.state.playing ? time : undefined);
            if (!viewport) {
                // Sample the audio clock and the latest viewport together on the retry.
                this.#dirty = true;
                return;
            }
            const sample = this.mixer.sampleFrame();
            const { now, audible } = sample;
            // An animation callback or worker reply can beat an overdue timer.
            // Stop the old lap before queuing or submitting another expensive frame.
            if (this.#holdExpiredLoop(now)) return;
            const offset = this.#offset();
            const laps = this.state.laps;
            const grades = this.#grades();
            const request = { now, audible, offset, laps, size: viewport, grades: JSON.stringify(grades) };
            // What the page knows of the package's videos, once it changes (D810).
            if (this.#extras.changed) request.clips = this.#extras.clips(this.info.videos);
            const session = this.#monitor.begin(request);
            const msg = await this.#client.call("draw", request);
            if (revision !== this.#revision || this.#holdExpiredLoop()) return;
            const { data, hud, size } = msg;
            const measure = msg.timing && hud.playing && this.#monitor.current(session);
            // The page's text over the stage is current before the screen effects copy it (D807).
            const scale = hud.labels.length ? $("labels").clientWidth / size[0] : 1;
            this.#hud(hud, size, scale, grades.feedback);
            this.#extras.render(hud.videos, this.info.videos, ($("graphics")?.clientWidth || size[0]) / size[0], hud);
            let covered = [];
            const drawing = this.#painter.draw(data, ...size, hud.playing ? hud.fixed : 0, measure, hud.screen,
                () => this.#backdropScene(size), (effects) => {
                    const words = this.#stageText(hud, size, effects);
                    covered = words?.covered ?? [];
                    return words;
                }, hud.fixed);
            this.#screenFilter(hud.screen);
            this.#coverText(covered);
            if (hud.playing) {
                const readAudio = measure ? (submitted) => {
                    const audio = this.mixer.frameAudio(hud, sample);
                    this.syncReadings.observe(submitted, hud, offset, this.mixer.musicPercent() ? audio : undefined);
                    return audio;
                } : undefined;
                this.#monitor.submitted(session, msg.timing, drawing, hud.visibleNotes, readAudio);
            }
            this.#lastTick = time;
            const changed = hud.playing !== this.state.playing;
            this.state = hud;
            if (changed) this.controls();
            this.mixer.syncFrame(hud, sample);
            if (changed || hud.laps !== laps || ((hud.loop || hud.position < 0) && !this.#pendingSync)) {
                this.#watchClock(hud, now);
            }
            this.mixer.cues(hud, this.#accented ?? this.info.sounds, this.mixer.elapsed);
            this.timeline.render(hud, !$("player").classList.contains("quiet"));
        } catch (error) {
            if (revision !== this.#revision) return;
            this.#cancelPendingSync();
            this.mixer.pause();
            this.state.playing = false;
            this.controls();
            report(error);
        } finally {
            this.#lastDraw = false;
            if (this.#dirty || (this.state.playing && !this.mixer.starting)) {
                this.#tick = requestAnimationFrame((next) => this.#update(next));
            }
        }
    }

    // The text that the page draws with the stage, in 2D canvases of the stage's pixels (D807, D809). `under`
    // holds the combo: on the ring, always, drawn over the disc and under the notes (`floor`); in a falling view
    // approximated from a ring chart, under the whole stage while screen effects run, as the effects make the canvas
    // opaque. `over` holds, while effects run, the chart's own text and for a global effect the song's title, cover
    // and score, and the combo of a chart shown as written. Returns the elements it copied, which the page then
    // hides, or nothing.
    #stageText(hud, [width, height], effects) {
        const graphics = $("graphics")?.getBoundingClientRect();
        if (!graphics?.width || !graphics.height) return undefined;
        const place = this.info.field === "ring" ? "floor" : this.info.mapping ? "under" : "over";
        const shown = (ids) => ids.map((id) => $(id)).filter((element) => element && !element.closest("[hidden]"));
        // The judgment joins the combo only while it is under it; a narrow stage puts it beside the score.
        const streak = shown(["combo", "comboLabel", "grade"]).filter((element) => element.closest("#streak"));
        const beneath = place === "floor" || (place === "under" && effects) ? streak : [];
        const global = effects && hud.screen?.global;
        const above = global
            ? shown(["cover", "song", "artist", "scoreLabel", "scoreValue", "scoreUnit", "scoreProgress"])
            : [];
        if (global && place === "over") above.push(...streak);
        const labels = effects ? hud.labels : [];
        this.#words ??= [document.createElement("canvas"), document.createElement("canvas")];
        const scale = width / graphics.width;
        const covered = [];
        // Only the part of the stage that `elements` cover, with a margin, when `fit`; otherwise all of it.
        const area = (elements, fit) => {
            if (!fit) return { x: 0, y: 0, w: width, h: height };
            const boxes = elements.map((element) => element.getBoundingClientRect()).filter((box) => box.width);
            if (!boxes.length) return undefined;
            const margin = 8;
            const x = Math.max(0, Math.floor((Math.min(...boxes.map((b) => b.left)) - graphics.left - margin) * scale));
            const y = Math.max(0, Math.floor((Math.min(...boxes.map((b) => b.top)) - graphics.top - margin) * scale));
            const right = Math.ceil((Math.max(...boxes.map((b) => b.right)) - graphics.left + margin) * scale);
            const bottom = Math.ceil((Math.max(...boxes.map((b) => b.bottom)) - graphics.top + margin) * scale);
            const w = Math.min(width, right) - x, h = Math.min(height, bottom) - y;
            return w > 0 && h > 0 ? { x, y, w, h } : undefined;
        };
        const paint = (canvas, elements, labels, fit) => {
            if (!elements.length && !labels.length) return undefined;
            const rect = area(elements, fit);
            if (!rect) return undefined;
            if (canvas.width !== rect.w || canvas.height !== rect.h) {
                Object.assign(canvas, { width: rect.w, height: rect.h });
            }
            const context = canvas.getContext("2d");
            context.setTransform(1, 0, 0, 1, 0, 0);
            context.clearRect(0, 0, rect.w, rect.h);
            context.setTransform(1, 0, 0, 1, -rect.x, -rect.y);
            if (labels.length) {
                const family = getComputedStyle($("labels")).fontFamily;
                context.textAlign = "center";
                context.textBaseline = "middle";
                for (const label of labels) {
                    context.save();
                    context.translate(label.x, label.y);
                    context.rotate(label.angle * Math.PI / 180);
                    context.scale(...label.scale);
                    context.globalAlpha = Math.max(0, Math.min(1, label.opacity));
                    context.font = `${label.grade ? 800 : 400} ${label.size}px ${family}`;
                    if (label.grade) {
                        context.lineWidth = Math.max(2, Math.min(12, label.size * .2));
                        context.lineJoin = "round";
                        context.strokeStyle = "#100e26";
                        context.strokeText(label.text, 0, 0);
                    }
                    context.fillStyle = "rgb(" + label.color.join(",") + ")";
                    context.fillText(label.text, 0, 0);
                    context.restore();
                }
                covered.push($("labels"));
            }
            let drawn = labels.length > 0;
            for (const element of elements) {
                if (!this.#paintElement(context, element, graphics, scale, hud.inset)) continue;
                covered.push(element);
                drawn = true;
            }
            return drawn ? { canvas, rect: fit ? rect : undefined } : undefined;
        };
        const under = paint(this.#words[0], beneath, [], true);
        const over = paint(this.#words[1], above, labels, false);
        // The package's videos lie between the background and the notes, so they go under the effects too (D810).
        let videos;
        if (effects && hud.videos?.length) {
            this.#words[2] ??= document.createElement("canvas");
            const canvas = this.#words[2];
            if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
            const context = canvas.getContext("2d");
            context.clearRect(0, 0, width, height);
            if (this.#extras.paint(context, hud.videos, this.info.videos)) videos = { canvas };
        }
        return { under, over, videos, covered, floor: place === "floor" };
    }

    // Copy one element of the page into `context`, in the stage's pixels, if it lies inside the stage's canvas. An
    // element a line carries (D808) is drawn turned, scaled and tinted as the page shows it.
    #paintElement(context, element, graphics, scale, [dx, dy] = [0, 0]) {
        const box = element.getBoundingClientRect();
        // Only what lies inside the stage's canvas can go under its effects. The rest stays on the page.
        if (!box.width || box.left < graphics.left + dx / scale || box.top < graphics.top + dy / scale ||
            box.right > graphics.right - dx / scale || box.bottom > graphics.bottom - dy / scale) return false;
        const style = getComputedStyle(element);
        if (style.visibility === "hidden" && !element.classList.contains("in-canvas")) return false;
        let opacity = 1;
        let carrier;
        for (let node = element; node && node.id !== "stage"; node = node.parentElement) {
            opacity *= Number(getComputedStyle(node).opacity) || 0;
            if (node.dataset.carried != null) carrier = node;
        }
        // The carrier's transform in page pixels; the element is drawn where the page lays it out, then moved by it.
        let matrix = new DOMMatrix();
        let tint;
        if (carrier) {
            const rest = carrier.getBoundingClientRect();
            const look = getComputedStyle(carrier);
            const [dx = 0, dy = 0] = look.translate === "none" ? [] : look.translate.split(" ").map(parseFloat);
            const own = new DOMMatrix(look.transform === "none" ? undefined : look.transform);
            const transform = new DOMMatrix().translate(dx, dy).multiply(own);
            // The transform turns about its origin, which lies where the page lays it out. The middle of the
            // carrier's box stays the middle of what is drawn, so the origin is that middle less where the transform
            // takes the way from the origin to the middle.
            const [ox, oy] = look.transformOrigin.split(" ").map(parseFloat);
            const middle = [rest.left + rest.width / 2, rest.top + rest.height / 2];
            const way = new DOMPoint(carrier.offsetWidth / 2 - ox, carrier.offsetHeight / 2 - oy);
            const moved = transform.transformPoint(way);
            const origin = [middle[0] - moved.x, middle[1] - moved.y];
            matrix = new DOMMatrix().translate(...origin).multiply(transform).translate(-origin[0], -origin[1]);
            tint = carrier.dataset.carried.split(",").map(Number);
        }
        const unmoved = matrix.inverse();
        const center = unmoved.transformPoint(new DOMPoint(box.left + box.width / 2, box.top + box.height / 2));
        context.save();
        context.scale(scale, scale);
        context.translate(-graphics.left, -graphics.top);
        context.transform(matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f);
        context.globalAlpha = opacity;
        if (element.id === "grade" && element.firstElementChild instanceof HTMLCanvasElement) {
            context.translate(center.x, center.y);
            this.#gradePainter.paint(context, element.offsetWidth, element.offsetHeight, tint);
        } else if (element instanceof HTMLImageElement) {
            if (element.complete && element.naturalWidth) {
                const [w, h] = [element.offsetWidth, element.offsetHeight];
                context.drawImage(element, center.x - w / 2, center.y - h / 2, w, h);
            }
        } else {
            const range = document.createRange();
            range.selectNodeContents(element);
            const text = range.getBoundingClientRect();
            const middle = unmoved.transformPoint(new DOMPoint(text.left + text.width / 2, text.top + text.height / 2));
            context.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
            if ("letterSpacing" in context) context.letterSpacing = style.letterSpacing === "normal" ? "0px"
                : style.letterSpacing;
            context.fillStyle = tint ? tinted(style.color, tint) : style.color;
            context.textAlign = "center";
            context.textBaseline = "middle";
            context.fillText(element.textContent, middle.x, middle.y);
        }
        context.restore();
        return true;
    }

    // Hide the page's copy of the text that the screen effects drew this frame (D807), and show the rest again.
    #coverText(covered) {
        for (const element of document.querySelectorAll("#stage .in-canvas")) {
            if (!covered.includes(element)) element.classList.remove("in-canvas");
        }
        for (const element of covered) element.classList.add("in-canvas");
    }

    #shade() {
        const dim = this.info?.backgroundDim;
        return dim == null ? 1 : Math.min(1, dim / 0.6);
    }

    // The background as #backdrop shows it, in the canvas's pixels, for screen effects that cover it (D802).
    #backdropScene([width]) {
        const graphics = $("graphics")?.getBoundingClientRect();
        const backdrop = $("backdrop");
        const box = backdrop?.getBoundingClientRect();
        if (!graphics || !box || !graphics.width) return undefined;
        const scale = width / graphics.width;
        const shown = [...backdrop.children].filter((element) => !element.hidden &&
            element.matches("img, video, canvas:not(.soft-artwork)"));
        const current = shown.at(-1);
        return {
            source: current === $("illustration") ? this.#backdrop.source : current ?? null,
            brightness: this.viewValue("brightness") / 100,
            shade: this.#shade(),
            box: [(box.left - graphics.left) * scale, (box.top - graphics.top) * scale,
                box.width * scale, box.height * scale],
        };
    }

    // WebGL draws the screen effects over the shapes and the background. Grayscale also reaches the background
    // picture, and every shape when the canvas cannot run them (D796).
    #screenFilter(screen) {
        const filter = screenFilter(screen);
        const shapes = this.#painter.name === "WebGL 2" ? "" : filter;
        for (const [id, value] of [["backdrop", filter], ["graphics", shapes]]) {
            const style = $(id)?.style;
            if (style && style.filter !== value) style.filter = value;
        }
    }

    #hud(hud, [width, height], scale, feedback) {
        const stage = $("stage");
        // Clip the chart's three layers together. Keep the backdrop and HUD in their usual positions.
        const [left, top] = hud.inset ?? [0, 0];
        const field = $("playfield");
        const clip = left || top ? `inset(${top * 100 / height}% ${left * 100 / width}%)` : "";
        if (field && field.dataset.viewport !== clip) {
            field.style.clipPath = clip;
            field.dataset.viewport = clip;
        }
        const editing = stage.classList.contains("editing-layout");
        stage.classList.toggle("plain-tier", feedback.difficulty_color === false);
        const score = editing || feedback.show_score !== false;
        const progress = feedback.show_progress && hud.progress != null;
        const combo = editing || feedback.show_combo !== false;
        const grade = $("grade");
        // A compact ring layout can host the grade in either group. Keep its anchor even when
        // the host's own numeric readout is hidden, including on a Hold before the first combo.
        $("result").hidden = hud.score == null;
        const ready = Boolean(hud.readings?.ready);
        $("streak").hidden = !ready && !(hud.grade && grade.parentElement === $("streak"));
        for (const id of ["scoreLabel", "score"]) {
            if ($(id).hidden === score) $(id).hidden = !score;
        }
        const secondary = $("scoreProgress");
        if (secondary.hidden === progress) secondary.hidden = !progress;
        const count = combo && (editing || ready);
        for (const id of ["combo", "comboLabel"]) {
            if ($(id).hidden === count) $(id).hidden = !count;
        }
        if (hud.readings) {
            const { center, scores: [primary, detail] } = hud.readings;
            updateText($("combo"), center.number + center.unit);
            $("combo").classList.toggle("long-reading", center.number.length + center.unit.length > 6);
            updateText($("comboLabel"), t(center.zh, center.en).toUpperCase());
            tintStat($("score"), hud.readings.colors?.[0]);
            tintStat(secondary, hud.readings.colors?.[1]);
            updateText($("scoreLabel"), t(primary.zh, primary.en));
            updateText($("scoreValue"), primary.number);
            updateText($("scoreUnit"), primary.unit);
            if (progress) {
                const value = detail.number + detail.unit;
                const label = t(detail.zh, detail.en);
                updateText(secondary, label.toUpperCase() + " " + value);
                const accessible = this.info.field === "lines" && !followsRing(this)
                    ? t("实时准确率", "Live accuracy")
                    : this.viewValue("ringSecondary") === "maximum" ? t("剩余达成率", "Max achievement") : label;
                tip(secondary, accessible + " " + value);
            }
            this.#gradePainter.update(grade, hud.grade, this.skins?.sheet);
            const opacity = hud.grade?.opacity ?? 0;
            // Opacity alone leaves a faded judgment in the accessibility tree.
            if (grade.hidden !== (opacity <= 0)) grade.hidden = opacity <= 0;
            this.#gradeOpacity = opacity;
            if (opacity > 0) {
                grade.style.opacity = opacity;
                grade.style.setProperty("--grade-scale", hud.grade.scale ?? 1);
            }
        }
        // A paused stage can describe the last drawn score on focus. Never reference hidden
        // values: aria-describedby follows its targets even when CSS hides their ancestors.
        const describe = !hud.playing && this.prefs.hud && hud.score != null;
        const description = describe && [
            score && "scoreLabel scoreValue scoreUnit",
            progress && "scoreProgress",
            combo && ready && "combo comboLabel",
        ].filter(Boolean).join(" ") || null;
        if (stage.getAttribute("aria-describedby") !== description) {
            if (description) stage.setAttribute("aria-describedby", description);
            else stage.removeAttribute("aria-describedby");
        }
        const tempo = tempoAt(this.info.tempo, hud.at);
        updateText($("tempo"), tempo ? Number(tempo[1].toFixed(2)) + " BPM" : "");
        updateText($("location"), t("小节 ", "Bar ") + (hud.measure + 1) + " · " + (Math.floor(hud.beat) + 1));
        if (hud.truncated && !this.#hasTruncated) {
            this.#hasTruncated = true;
            notice(t("这一帧的图形过多，已省略部分图形", "Frame limit reached. Some shapes were omitted."));
        }
        const layer = $("labels");
        while (layer.childElementCount > hud.labels.length) layer.lastElementChild.remove();
        for (let i = 0; i < hud.labels.length; i++) {
            const label = hud.labels[i];
            const span = layer.children[i] ?? layer.appendChild(el("span"));
            span.classList.toggle("impact-grade", Boolean(label.grade));
            updateText(span, label.text);
            Object.assign(span.style, {
                left: label.x / width * 100 + "%",
                top: label.y / height * 100 + "%",
                fontSize: label.size * scale + "px",
                color: "rgb(" + label.color.join(",") + ")",
                opacity: label.opacity,
                transform: "translate(-50%, -50%) rotate(" + label.angle + "deg) scale(" + label.scale + ")",
            });
        }
        this.#carry(hud.carried ?? [], width);
        if (stage.classList.contains("awaiting-frame")) stage.classList.remove("awaiting-frame");
    }

    // Parts of the HUD that lines carry (D808), as the desktop places them: each turns and scales about its pivot,
    // moves with the line, fades with it and takes its color. A part no line carries goes back to the page's layout.
    // `width` is the stage's width in its own pixels, which the offsets count.
    #carry(carried, width) {
        const parts = new Map(carried.map((part) => [part.element, part]));
        const css = ($("graphics")?.clientWidth || width) / width;
        const name = parts.get("name");
        const cover = $("cover");
        // Phira's song name is text alone, so a carried one leaves the cover out.
        if (cover.classList.contains("carried") !== Boolean(name)) cover.classList.toggle("carried", Boolean(name));
        const track = document.querySelector(".now .track");
        const song = $("song");
        const grade = $("grade");
        // Each part: its element, the line carrying it, the point it turns about, the transform the page already
        // gives it, and its own opacity.
        const inStreak = grade.parentElement === $("streak");
        const places = [
            [$("combo"), parts.get("combo_number"), "50% 50%", ""],
            [$("comboLabel"), parts.get("combo"), "50% 50%", ""],
            [grade, inStreak ? parts.get("combo") : undefined, "50% 50%", "translateX(-50%) ", this.#gradeOpacity],
            [$("result"), parts.get("score"), "100% 0", ""],
            [track, name, `0 ${song.offsetTop + song.offsetHeight / 2}px`, ""],
        ];
        for (const [element, part, origin, own, opacity] of places) {
            if (!element) continue;
            if (!part) {
                if (element.dataset.carried == null) continue;
                delete element.dataset.carried;
                Object.assign(element.style, releasedStyle);
                element.style.opacity = opacity ?? "";
                continue;
            }
            element.dataset.carried = part.color.join(",");
            Object.assign(element.style, carriedStyle(part, origin, own, opacity, css));
        }
    }
}

/**
 * The style of a HUD part that a judgment line carries: moved by `part.offset` chart pixels, `css` CSS pixels each,
 * then turned and scaled about `origin`, with the page's own transform `own`, which centers the judgment, before the
 * turn and scale. The move goes into `transform`, as the HUD layout's `translate` puts the part where the user
 * placed it and the carry starts from there, as on the desktop (D808, D819).
 */
export function carriedStyle(part, origin, own, opacity, css) {
    const [x, y] = part.offset.map((value) => value * css);
    return {
        transformOrigin: origin,
        transform: `translate(${x}px, ${y}px) ${own}rotate(${part.angle}deg) scale(${part.scale.join(", ")})`,
        opacity: String(Math.max(0, Math.min(1, part.opacity)) * (opacity ?? 1)),
        filter: part.color.every((channel) => channel === 255) ? "" : `url(#${tintFilter(part.color)})`,
    };
}

/** The style a part takes back when no line carries it. It leaves the HUD layout's `translate` alone. */
export const releasedStyle = Object.freeze({ transform: "", transformOrigin: "", filter: "" });

function tintStat(element, rgb) {
    const ink = rgb == null ? "" : cssColor(rgb);
    if (element.style.getPropertyValue("--stat-ink") !== ink) element.style.setProperty("--stat-ink", ink);
}

// The CSS color `color` multiplied by `rgb`.
function tinted(color, rgb) {
    const channels = color.match(/[\d.]+/g)?.map(Number) ?? [255, 255, 255];
    const [r, g, b] = rgb.map((channel, i) => Math.round(channels[i] * channel / 255));
    return `rgba(${r}, ${g}, ${b}, ${channels[3] ?? 1})`;
}
