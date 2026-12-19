// Playback is silent until the listener explicitly asks for this difficulty's music. Read the media clock while
// audio is active. In silent mode anchor each play, seek or speed change to a monotonic timestamp.
import { clock } from "./model.mjs";

export function createPlayer({ $, t, render, music, env = globalThis }) {
    const { document, performance } = env;
    let position = 0;
    let duration = 0;
    let since = 0;
    let from = 0;
    let playing = false;
    let animation;
    let audio;
    let hasMusic = false;
    let loading = false;
    let resumeAfterLoad = false;
    let silentTail = false;
    let epoch = 0;

    let start, end;
    let looping = false;
    let rangeError = false;
    const complete = () => start != null && end != null;
    const outside = (at) => at < start || at >= end;

    function rangeLabels() {
        const locked = !duration || loading;
        const a = start == null ? t("设 A 点", "Set A") : "A " + clock(start, 3);
        const b = end == null ? t("设 B 点", "Set B") : "B " + clock(end, 3);
        $("markA").textContent = a;
        $("markB").textContent = b;
        label("markA", a + t(" · 设置循环起点 [", " · Set loop start ["));
        label("markB", b + t(" · 设置循环终点 ]", " · Set loop end ]"));
        label("loop", t("切换 A–B 循环 (L)", "Toggle A–B loop (L)"));
        label("clearLoop", t("清除循环区间", "Clear loop markers"));
        $("markA").disabled = $("markB").disabled = locked;
        $("loop").disabled = locked || !complete();
        $("loop").setAttribute("aria-pressed", String(looping));
        const marked = start != null || end != null;
        $("clearLoop").disabled = locked || !marked;
        const band = $("range");
        band.hidden = !marked;
        if (marked) {
            band.setAttribute("data-active", String(looping));
            band.style.left = 100 * ((start ?? end) / duration) + "%";
            band.style.width = (complete() ? 100 * ((end - start) / duration) : 0) + "%";
        }
        $("rangeError").hidden = !rangeError;
        $("rangeError").textContent = t("A 点必须早于 B 点，请移动进度条后再设置。",
            "A must come before B. Move the playhead and try again.");
    }

    function clearLoop() {
        if (looping) startClock();
        start = end = undefined;
        looping = rangeError = false;
        rangeLabels();
    }

    function switchLoop() {
        if (!complete()) return;
        looping = !looping;
        rangeError = false;
        if (looping && outside(position)) seek(start);
        else startClock();
        rangeLabels();
    }

    function mark(first) {
        const valid = first ? position < (end ?? duration) : position > (start ?? 0);
        rangeError = !valid;
        if (valid) {
            if (first) start = position;
            else end = position;
            looping = complete();
            if (looping && outside(position)) seek(start);
            else startClock();
        }
        rangeLabels();
    }

    // The worker owns Wasm. Keep the UI clock synchronous and carry the overshoot across laps, like
    // urg_playback::Transport with RangeEnd::Repeat. An explicit seek is handled separately below.
    function advance(at) {
        if (looping && at >= end) {
            // Retain the original silent clock anchor. Re-anchoring each lap accumulates scheduling error.
            const span = end - start;
            const past = at - end;
            const next = start + (past - Math.floor(past / span) * span);
            show(next >= start && next < end ? next : start);
            alignAudio();
        } else {
            show(at);
        }
    }

    function label(id, caption, icon) {
        const control = $(id);
        control.title = caption;
        control.setAttribute("aria-label", caption);
        if (icon) control.querySelector("use").setAttribute("href", "#i-" + icon);
    }

    function labels() {
        rangeLabels();
        const play = playing ? t("暂停", "Pause") : t("播放", "Play");
        label("play", play, playing ? "pause" : "play");
        label("previous", t("后退 80 毫秒", "Back 80 ms"));
        label("next", t("前进 80 毫秒", "Forward 80 ms"));
        label("speed", t("播放速度", "Playback speed"));
        label("seek", t("谱面时间", "Chart time"));
        const muted = !audio;
        const offer = muted ? t("载入音乐", "Load music") : t("静音", "Mute");
        label("audio", hasMusic ? offer : t("没有音轨", "No audio track"), muted ? "mute" : "audio");
        $("audio").setAttribute("aria-pressed", String(!muted));
        $("audio").disabled = !hasMusic || loading;
        for (const id of ["play", "previous", "next", "speed", "seek"]) $(id).disabled = !duration || loading;
    }

    const rate = () => Number($("speed").value);
    const now = () => performance.now() / 1000;
    function startClock() {
        since = now();
        from = position;
    }

    function updateClock() {
        $("seek").value = String(position);
        $("seek").style.setProperty("--progress", (duration ? 100 * position / duration : 0) + "%");
        $("seek").setAttribute("aria-valuetext", clock(position));
        $("now").textContent = clock(position);
    }

    function show(seconds) {
        position = Math.max(0, Math.min(seconds, duration));
        updateClock();
        if (duration) render(position);
    }

    function pause() {
        playing = false;
        resumeAfterLoad = false;
        audio?.pause();
        env.cancelAnimationFrame(animation);
        labels();
    }

    function removeAudio() {
        if (!audio) return;
        audio.onerror = null;
        audio.onloadedmetadata = null;
        silentTail = false;
        audio.pause();
        URL.revokeObjectURL(audio.src);
        audio.removeAttribute("src");
        audio.load();
        audio = undefined;
    }

    function soundError() {
        pause();
        removeAudio();
        $("mediaError").hidden = false;
        $("mediaError").textContent = t("音频无法播放，仍可静音预览。", "Audio unavailable. Silent preview is available.");
        labels();
    }

    function alignAudio() {
        if (!audio) return;
        const track = audio;
        silentTail = position >= track.duration;
        if (silentTail) {
            track.pause();
            return;
        }
        track.currentTime = position;
        if (playing && track.paused) {
            track.play().catch((error) => {
                if (track === audio && error.name !== "AbortError") soundError();
            });
        }
    }

    function tick() {
        if (!playing) return;
        if (audio?.ended && !silentTail) {
            // Keep a short track available for a later seek. Start the silent clock at the actual clip end.
            position = Math.min(duration, Math.max(position, audio.currentTime));
            silentTail = true;
            startClock();
        }
        if (!audio || silentTail) advance(from + Math.max(0, now() - since) * rate());
        else if (audio.readyState) advance(audio.currentTime);
        if (position >= duration) pause();
        else animation = env.requestAnimationFrame(tick);
    }

    function seek(at) {
        if (rangeError || (looping && outside(at))) {
            rangeError = false;
            if (looping && outside(at)) looping = false;
            rangeLabels();
        }
        show(at);
        startClock();
        alignAudio();
    }

    function toggle() {
        if (!duration || loading) return;
        if (playing) return pause();
        if (position >= duration) seek(0);
        playing = true;
        labels();
        startClock();
        alignAudio();
        animation = env.requestAnimationFrame(tick);
    }

    async function toggleAudio() {
        if (loading || !hasMusic) return;
        const active = playing;
        const generation = epoch;
        pause();
        resumeAfterLoad = active;
        $("mediaError").hidden = true;
        if (audio) {
            removeAudio();
        } else {
            loading = true;
            labels();
            try {
                const { bytes } = await music();
                if (generation !== epoch) return;
                const track = new env.Audio();
                audio = track;
                track.onerror = () => { if (track === audio) soundError(); };
                track.onloadedmetadata = () => { if (track === audio) alignAudio(); };
                track.src = URL.createObjectURL(new Blob([bytes]));
                track.defaultPlaybackRate = track.playbackRate = rate();
                alignAudio();
            } catch {
                if (generation === epoch) soundError();
            } finally {
                if (generation === epoch) loading = false;
            }
        }
        if (generation !== epoch) return;
        labels();
        if (resumeAfterLoad && !document.hidden) toggle();
        resumeAfterLoad = false;
    }

    function load(stats, at = 0, available = false) {
        epoch++;
        pause();
        removeAudio();
        hasMusic = available;
        loading = false;
        clearLoop();
        $("mediaError").hidden = true;
        timeline(stats);
        labels();
        show(at);
    }

    function timeline(stats, timing) {
        const source = stats?.duration ?? 0;
        duration = Math.max(source, timing?.before.last_end_seconds ?? 0, timing?.after.last_end_seconds ?? 0);
        if (start >= duration || end > duration) clearLoop();
        else rangeLabels();
        $("seek").max = String(duration || 1);
        $("end").textContent = clock(duration);
        // The final instant can fall exactly on the next bucket boundary. Show it in the last visible column.
        const bins = Array(100).fill(0);
        stats?.density.forEach((value, i) => {
            // Keep the source histogram aligned if the exported notes extend past the original last note.
            const slot = duration === source ? i : Math.floor(i * (source / duration));
            bins[Math.min(slot, bins.length - 1)] += value;
        });
        const peak = Math.max(...bins, 1);
        $("bars").setAttribute("d", bins.map((count, i) => {
            const height = count ? Math.round(6 + count * 25 / peak) : 2;
            return `M${10 * i} 32v-${height}h7v${height}z`;
        }).join(""));
        if (position > duration) seek(duration);
        else updateClock();
    }

    function step(amount) {
        pause();
        seek(position + amount);
    }

    $("markA").onclick = () => mark(true);
    $("markB").onclick = () => mark(false);
    $("loop").onclick = switchLoop;
    $("clearLoop").onclick = clearLoop;
    $("previous").onclick = () => step(-0.08);
    $("next").onclick = () => step(0.08);
    $("play").onclick = toggle;
    $("audio").onclick = toggleAudio;
    $("seek").oninput = () => seek(Number($("seek").value));
    $("speed").onchange = () => {
        startClock();
        if (audio) audio.defaultPlaybackRate = audio.playbackRate = rate();
    };
    document.addEventListener("visibilitychange", () => { if (document.hidden) pause(); });
    document.addEventListener("keydown", (event) => {
        if (!duration || loading || event.altKey || event.ctrlKey || event.metaKey || $("help").open) return;
        if (event.target !== document.body && event.target !== $("seek")) return;
        if (event.repeat && event.code !== "ArrowLeft" && event.code !== "ArrowRight") return;
        if (event.code === "BracketLeft") mark(true);
        else if (event.code === "BracketRight") mark(false);
        else if (event.code === "KeyL") switchLoop();
        else if (event.code === "Space") toggle();
        else if (event.key === "ArrowLeft") step(-0.08);
        else if (event.key === "ArrowRight") step(0.08);
        else return;
        event.preventDefault();
    });
    return { load, pause, labels, timeline, seek, position: () => position };
}
