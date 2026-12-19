// Playback is silent until the listener explicitly asks for this difficulty's music. Read the media clock while
// audio is active. In silent mode anchor each play, seek or speed change to a monotonic timestamp.
import { clock } from "./model.mjs";

export function createPlayer({ $, t, render, music, env = globalThis }) {
    const { document, performance } = env;
    let position = 0;
    let duration = 0;
    let anchor = 0;
    let playing = false;
    let animation;
    let audio;
    let hasMusic = false;
    let loading = false;
    let resumeAfterLoad = false;
    let silentTail = false;
    let epoch = 0;

    function label(id, caption, icon) {
        const control = $(id);
        control.title = caption;
        control.setAttribute("aria-label", caption);
        if (icon) control.querySelector("use").setAttribute("href", "#i-" + icon);
    }

    function labels() {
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
    const startClock = () => { anchor = performance.now() - position * 1000 / rate(); };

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
        if (!audio || silentTail) show((performance.now() - anchor) * rate() / 1000);
        else if (audio.readyState) show(audio.currentTime);
        if (position >= duration) pause();
        else animation = env.requestAnimationFrame(tick);
    }

    function seek(at) {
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
        $("mediaError").hidden = true;
        timeline(stats);
        labels();
        show(at);
    }

    function timeline(stats, timing) {
        const source = stats?.duration ?? 0;
        duration = Math.max(source, timing?.before.last_end_seconds ?? 0, timing?.after.last_end_seconds ?? 0);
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
        if (event.code === "Space") toggle();
        else if (event.key === "ArrowLeft") step(-0.08);
        else if (event.key === "ArrowRight") step(0.08);
        else return;
        event.preventDefault();
    });
    return { load, pause, labels, timeline, seek, position: () => position };
}
