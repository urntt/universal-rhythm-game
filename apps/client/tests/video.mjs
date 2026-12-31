// Browser-only. Mounted by storage_server.py --video next to a fresh static player build.
import { Mixer } from "./media.mjs";
import { $, el } from "./ui.mjs";

const movie = $("movie");
const still = $("illustration");
const prefs = { music: 0, hits: 0, guide: 0, pitch: true, video: true, brightness: 18 };
const mixer = new Mixer(prefs);
const canvas = document.createElement("canvas");
canvas.width = 64;
canvas.height = 36;
const context = canvas.getContext("2d", { willReadFrequently: true });

function check(ok, description) {
    if (!ok) throw Error(description);
    $("results").append(el("li", description));
}

async function waitFor(ready, reason) {
    const start = performance.now();
    while (!ready()) {
        if (movie.error) throw Error(movie.error.message || "The browser rejected the WebM test clip.");
        if (performance.now() - start > 5000) throw Error(reason);
        await new Promise((resolve) => setTimeout(resolve, 20));
    }
}

function position(visual, playing = false) {
    mixer.sync({ visual, position: visual, playing, rate: 1, laps: 0 }, true);
}

async function followVideo() {
    // While a frame is being prepared, playback can move a few video frames ahead.
    // The old observation still describes the right instant for the returned frame.
    const follow = (sample, drift) => {
        const visual = sample + drift;
        mixer.sync({ visual, position: visual, playing: true, rate: 1, laps: 0 }, false, mixer.time, sample);
    };
    const initial = mixer.videoTime;
    await waitFor(() => movie.currentTime > initial + 0.12, "Playback stopped before a slow frame");
    follow(initial, 0);
    check(!movie.seeking && movie.currentTime > initial + 0.1 && movie.playbackRate === 1,
        "A delayed frame does not rewind synchronized video");
    const start = mixer.time;
    await waitFor(() => mixer.time - start > 0.15, "Playback clock stopped");
    follow(mixer.videoTime, 0.12);
    check(movie.playbackRate > 1 && !movie.seeking && !movie.hidden, "Small video errors adjust rate without seeking");
    const corrected = mixer.time;
    await waitFor(() => mixer.time - corrected > 0.15, "Video correction stalled");
    follow(mixer.videoTime, 0);
    check(movie.playbackRate === 1 && !movie.seeking, "The video returns to normal speed after correction");
}

async function read(seconds, expected) {
    await waitFor(() => movie.readyState >= 2 && !movie.hidden && !movie.seeking, "No frame after seek");
    // WebKit can leave drawImage untouched until the first paint after removing hidden.
    // Cross that paint before taking a single pixel sample, regardless of its value.
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    context.clearRect(0, 0, 64, 36);
    context.drawImage(movie, 0, 0);
    const [red, green, blue] = context.getImageData(32, 18, 1, 1).data;
    // A browser can convert through YUV on presentation. Allow one 8-bit step per component.
    const close = (a, b) => Math.abs(a - b) <= 1;
    if (!close(red, expected) || !close(green, 250 - expected) || !close(blue, 65 + 16 * (expected % 4))) {
        throw Error(`At ${seconds}s expected frame ${expected}, decoded RGB (${red}, ${green}, ${blue})`);
    }
    check(movie.paused && !movie.seeking && !movie.hidden && still.hidden,
        `At ${seconds}s the video holds frame ${expected} above the cover`);
}

async function videoBoundaries() {
    const state = {
        position: 0.55, playing: true, rate: 1.5, loop: [0.55, 2], end: 6, laps: 0, visualEnd: 2 - Number.EPSILON,
    };
    // No repeated sync calls here. The muted video must respect the stage's
    // clamped time even if the next frame arrives after either boundary.
    mixer.sync({ ...state, visual: 1.15, visualWait: 0 }, true);
    await waitFor(() => movie.paused && movie.currentTime > 1.99, "Video ran past the loop");
    check(movie.currentTime < 2, "An early video stops before B");
    await read(movie.currentTime, 47);
    mixer.sync({ ...state, visual: 0.55, visualWait: 1.2, laps: 1 }, true);
    await read(0.55, 13);
    // currentTime can be the destination of a pending seek, even while the
    // previous frame is still being replaced. Require a usable moving decoder.
    await waitFor(() => mixer.videoTime > 0.6, "Video never resumed after A");
    check(!movie.hidden, "Delayed video resumes on its own after holding A");
}

async function run() {
    const response = await fetch("./numbered.webm");
    if (!response.ok) throw Error("Start storage_server.py with --video.");
    const bytes = new Uint8Array(await response.arrayBuffer());
    context.fillStyle = "white";
    context.fillRect(0, 0, 64, 36);
    const cover = await new Promise((done) => canvas.toBlob(done));
    const illustration = new Uint8Array(await cover.arrayBuffer());
    const audio = await fetch("./audio-only.wav");
    const empty = { media: { video: "audio-only.wav", illustration: "cover.png" } };
    await mixer.load(empty, { video: new Uint8Array(await audio.arrayBuffer()), illustration });
    position(0.25, true);
    await waitFor(() => movie.readyState >= 2 && !movie.seeking && still.naturalWidth, "No audio-only metadata");
    check(!movie.videoWidth && !movie.videoHeight && movie.paused && movie.hidden && !still.hidden,
        "A playable file without pictures leaves the cover visible");
    // `readyState` can change before the queued `loadeddata` or `canplay` event that reports the missing picture.
    await waitFor(() => mixer.mediaStatus.includes("Video unavailable"), "The missing video is reported");
    check(mixer.mediaStatus.includes("Video unavailable"), "The missing video is reported");
    const info = { media: { video: "numbered.webm", illustration: "cover.png" } };
    await mixer.load(info, { video: bytes, illustration });
    position(-1);
    await waitFor(() => movie.readyState >= 2 && still.naturalWidth, "Video or cover did not load");
    check(movie.hidden && !still.hidden && movie.paused, "Pre-roll keeps the cover visible");
    check(!mixer.mediaStatus.includes("Video unavailable"), "The next movie clears the old video warning");
    for (const [time, index] of [[1.3, 31], [3.65, 87], [0.1, 2], [12, 89], [1.3, 31]]) {
        position(time);
        await read(time, index);
    }
    position(1.3, true);
    await waitFor(() => movie.currentTime > 1.34, "Muted playback did not advance");
    check(!movie.paused, "Playback advances from the sampled position");
    await followVideo();
    position(1.3);
    await read(1.3, 31);
    // A native play event can arrive after the seek and the first correct frame.
    await new Promise((resolve) => setTimeout(resolve, 150));
    check(movie.paused && Math.abs(movie.currentTime - 1.3) < 0.01, "A paused seek stays still after a rate change");
    // A paused clock can stay fixed even while the decoder advances.
    await read(1.3, 31);
    await videoBoundaries();
    prefs.video = false;
    mixer.volume();
    check(movie.hidden && !still.hidden && !movie.hasAttribute("src"), "Turning video off detaches the source");
    position(0.8);
    prefs.video = true;
    mixer.volume();
    await read(0.8, 19);
    prefs.brightness = 0;
    mixer.volume();
    check(!movie.hasAttribute("src"), "Zero brightness releases the decoder");
    mixer.clear();
    check(!movie.hasAttribute("src") && !still.hasAttribute("src"), "Close releases the media");
}

$("run").onclick = async () => {
    $("run").disabled = true;
    $("results").replaceChildren();
    $("result").textContent = "Running…";
    try {
        await run();
        $("result").textContent = "All browser video tests passed";
    } catch (error) {
        $("result").textContent = "Failed: " + error.message;
    } finally {
        mixer.clear();
        prefs.video = true;
        prefs.brightness = 18;
        $("run").disabled = false;
    }
};
