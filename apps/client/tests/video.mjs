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

async function read(seconds, expected) {
    await waitFor(() => movie.readyState >= 2 && !movie.hidden && !movie.seeking, "No frame after seek");
    context.drawImage(movie, 0, 0);
    const [red, green, blue] = context.getImageData(32, 18, 1, 1).data;
    // A browser can convert through YUV on presentation. Allow one 8-bit step per component.
    const close = (a, b) => Math.abs(a - b) <= 1;
    if (!close(red, expected) || !close(green, 250 - expected) || !close(blue, 65)) {
        throw Error(`At ${seconds}s expected frame ${expected}, decoded RGB (${red}, ${green}, ${blue})`);
    }
    check(movie.paused && still.hidden, `At ${seconds}s the video holds frame ${expected} above the cover`);
}

async function run() {
    const response = await fetch("./numbered.webm");
    if (!response.ok) throw Error("Start storage_server.py with --video.");
    const bytes = new Uint8Array(await response.arrayBuffer());
    context.fillStyle = "white";
    context.fillRect(0, 0, 64, 36);
    const cover = await new Promise((done) => canvas.toBlob(done));
    const info = { media: { video: "numbered.webm", illustration: "cover.png" } };
    await mixer.load(info, { video: bytes, illustration: new Uint8Array(await cover.arrayBuffer()) });
    position(-1);
    await waitFor(() => movie.readyState >= 2 && still.naturalWidth, "Video or cover did not load");
    check(movie.hidden && !still.hidden && movie.paused, "Pre-roll keeps the cover visible");
    for (const [time, index] of [[1.3, 31], [3.65, 87], [0.1, 2], [12, 89], [1.3, 31]]) {
        position(time);
        await read(time, index);
    }
    position(1.3, true);
    await waitFor(() => movie.currentTime > 1.34, "Muted playback did not advance");
    check(!movie.paused, "Playback advances from the sampled position");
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
