import assert from "node:assert/strict";
import test from "node:test";
import { elements } from "./media-fixture.mjs";

const { FrameMonitor } = await import("../web/monitor.mjs");

const report = {
    fps: 59.99, average: 56.27, low: 31.3, stutters: 5, samples: 110, workMs: 8.026, scaleMs: 50,
    graph: [{ ms: 25, stutter: false }, { ms: 68, stutter: true }],
};

function meter(test) {
    let at = 0;
    test.mock.method(performance, "now", () => at);
    const bars = [];
    const context = {
        clearRect() { bars.length = 0; },
        fillRect(...rect) { bars.push([this.fillStyle, ...rect]); },
    };
    for (const id of ["performance", "frameBackend", "frameRate", "frameAverage", "frameWork",
        "frameCopy", "frameGeometry", "frameAudio", "frameBase", "frameOutput", "frameLead", "frameBuffer",
        "frameBaseLabel", "frameOutputLabel", "frameMemory", "frameGraphics", "frameWorker", "frameGpu"]) {
        elements[id] = {
            firstChild: { data: "" },
            get textContent() { return this.firstChild.data; },
        };
    }
    elements.frameCurve = { width: 120, height: 32, getContext: () => context };
    return { monitor: new FrameMonitor(), bars, tick: (value) => { at = value; } };
}

test("only a submitted frame is sent to the worker once, regardless of cancelled requests", (test) => {
    const { monitor, tick } = meter(test);
    monitor.configure(false, true, "WebGL 2");
    const request = {};
    assert.equal(monitor.begin(request), undefined);
    assert.deepEqual(request, {});
    monitor.configure(true, true, "WebGL 2");
    assert.equal(elements.frameRate.textContent, "— FPS");
    tick(18);
    const first = monitor.begin({});
    tick(31);
    monitor.submitted(first);
    const second = {};
    monitor.begin(second);
    assert.deepEqual(second, { frame: [31, 13] });
    const third = {};
    monitor.begin(third);
    assert.deepEqual(third, {});
});

test("only WebGL reports submitted vertices and copies, and zero is a real sample", (test) => {
    const { monitor } = meter(test);
    monitor.configure(true, true, "WebGL 2");
    monitor.submitted(monitor.begin({}), report, { calls: 1, vertices: 16, blits: 1 }, 2);
    assert.equal(elements.frameCopy.textContent, "Blits 1");
    assert.equal(elements.frameGeometry.textContent, "Notes 2   Draws 1   Vertices 16");
    monitor.submitted(monitor.begin({}), report, { calls: 0, vertices: 0, blits: 0 }, 0);
    assert.equal(elements.frameGeometry.textContent, "Notes 0   Draws 0   Vertices 0");
    monitor.configure(true, true, "Canvas 2D", true);
    assert.equal(elements.frameGeometry.textContent, "");
    assert.equal(elements.frameCopy.textContent, "");
    monitor.submitted(monitor.begin({}), report, { paths: 19 }, 3);
    assert.equal(elements.frameGeometry.textContent, "Notes 3   Paths 19");
    assert.equal(elements.frameCopy.textContent, "");
    monitor.configure(true, false, "Canvas 2D");
    assert.equal(elements.frameGeometry.textContent, "");
});

test("audio is sampled only on refresh and cannot leak into the next session", (test) => {
    const { monitor, tick } = meter(test);
    let reads = 0;
    const sample = (submitted) => {
        assert.equal(submitted, 502.5);
        ++reads;
        return { buffered: 0, baseMs: 5.9, outputMs: undefined, leadMs: 3.125 };
    };
    monitor.configure(true, true, "WebGL 2");
    assert.equal(elements.frameAudio.hidden, true);
    const frame = monitor.begin({});
    monitor.submitted(frame, undefined, undefined, undefined, sample);
    assert.equal(reads, 0);
    tick(502.5);
    monitor.submitted(frame, report, { calls: 1, vertices: 4, blits: 0 }, 1, sample);
    assert.equal(elements.frameAudio.hidden, false);
    assert.equal(elements.frameBuffer.textContent, "0.0 s");
    assert.equal(elements.frameLead.textContent, "+3.1 ms");
    assert.equal(elements.frameBase.textContent, "≈5.9 ms");
    assert.equal(elements.frameOutput.textContent, "—");
    for (const enabled of [false, true]) {
        monitor.configure(enabled, true, "WebGL 2");
        monitor.submitted(frame, report, undefined, undefined, sample);
        assert.equal(elements.frameAudio.hidden, true);
        assert.equal(reads, 1);
    }
});

test("label Web Audio estimates for the active loop and restore the cue labels on native playback", (test) => {
    const { monitor } = meter(test);
    monitor.configure(true, true, "Canvas 2D");
    const current = monitor.begin({});
    monitor.submitted(current, report, undefined, 0, () => ({ loopAudio: true, baseMs: 10, outputMs: 32 }));
    assert.equal(elements.frameBaseLabel.textContent, "Loop processing");
    assert.equal(elements.frameOutputLabel.textContent, "Loop output");
    assert.equal(elements.frameOutput.textContent, "≈32.0 ms");
    monitor.submitted(current, report, undefined, 0, () => ({ buffered: 1 }));
    assert.equal(elements.frameBaseLabel.textContent, "Cue processing");
    assert.equal(elements.frameOutputLabel.textContent, "Cue output");
    assert.equal(elements.frameOutput.textContent, "—");
});

test("display the Wasm capacity separately from WebGL storage and clear it on fallback", (test) => {
    const { monitor } = meter(test);
    const sample = () => ({ buffered: 3 });
    const timing = { ...report, wasmBytes: 23 * 1048576 };
    monitor.configure(true, true, "WebGL 2");
    const current = monitor.begin({});
    const draw = { calls: 2, vertices: 16, blits: 1, graphicsBytes: 65536 };
    monitor.submitted(current, timing, draw, 1, sample);
    assert.equal(elements.frameMemory.textContent, "23.00 MiB");
    assert.equal(elements.frameGraphics.textContent, "64.0 KiB");
    monitor.submitted(current, timing, { ...draw, graphicsBytes: 256 }, 1, sample);
    assert.equal(elements.frameGraphics.textContent, "256 B");
    monitor.configure(true, true, "Canvas 2D", true);
    monitor.submitted(monitor.begin({}), timing, { paths: 4 }, 2, sample);
    assert.equal(elements.frameMemory.textContent, "23.00 MiB");
    assert.equal(elements.frameGraphics.textContent, "—");
    monitor.submitted(monitor.begin({}), report, { paths: 4 }, 2, sample);
    assert.equal(elements.frameMemory.textContent, "—");
});

test("worker elapsed time and a previous GPU query are optional and independent", (test) => {
    const { monitor } = meter(test);
    monitor.configure(true, true, "WebGL 2");
    const active = monitor.begin({});
    assert.equal(monitor.current(active), true);
    const show = (workerMs, gpuMs) => {
        const stats = { ...report, workerMs, wasmBytes: 65536 };
        monitor.submitted(active, stats, { calls: 1, vertices: 4, gpuMs }, 1);
        return [elements.frameWorker.textContent, elements.frameGpu.textContent];
    };
    assert.deepEqual(show(1.251, 0.0015), ["1.25 ms", "<0.01 ms"]);
    assert.deepEqual(show(0, 2.54), ["—", "2.54 ms"]);
    assert.deepEqual(show(2, undefined), ["2.00 ms", "—"]);
    assert.deepEqual(show(Infinity, -1), ["—", "—"]);
    monitor.configure(false, true, "WebGL 2");
    assert.equal(monitor.current(active), false);
    assert.equal(monitor.current(undefined), false);
    monitor.configure(true, true, "WebGL 2");
    assert.equal(monitor.current(active), false);
});

test("a previous session cannot replace the paused or restarted display", (test) => {
    const { monitor, tick } = meter(test);
    for (const [enabled, playing, backend] of [[true, false, "WebGL 2"], [false, true, "WebGL 2"],
        [true, true, "Canvas 2D"]]) {
        monitor.configure(true, true, "WebGL 2");
        const late = monitor.begin({});
        tick(500);
        monitor.configure(enabled, playing, backend, backend === "Canvas 2D");
        monitor.submitted(late, report);
        assert.equal(elements.performance.hidden, !enabled);
        if (enabled) {
            assert.equal(elements.frameRate.textContent, playing ? "— FPS" : "Paused");
            assert.equal(elements.frameCurve.hidden, true);
        }
        const request = {};
        monitor.begin(request);
        assert.deepEqual(request, { frame: null });
        const next = {};
        monitor.begin(next);
        assert.deepEqual(next, {});
    }
});

test("graph order and stutter flags match the worker even at the height limit", (test) => {
    const { monitor, bars } = meter(test);
    monitor.configure(true, true, "Canvas 2D");
    monitor.submitted(monitor.begin({}), report);
    assert.equal(elements.frameRate.textContent, "60.0 FPS");
    assert.equal(elements.frameAverage.textContent, "Avg 56.3   1% Low 31.3");
    assert.equal(elements.frameWork.textContent, "To submit 8.0 ms   Stutters 5/110");
    assert.deepEqual(bars, [["#62efcc", 116, 16, 1.5, 16], ["#ff609c", 118, 0, 1.5, 32]]);
    monitor.submitted(monitor.begin({}), { ...report, graph: [], workMs: null, low: null, stutters: null });
    assert.equal(elements.frameCurve.hidden, true);
    assert.equal(elements.frameAverage.textContent, "Avg 56.3   1% Low —");
    assert.equal(elements.frameWork.textContent, "Limited timer precision");
    monitor.configure(true, false, "Canvas 2D");
    assert.equal(elements.frameWork.textContent, "");
    monitor.configure(true, true, "Canvas 2D");
    monitor.submitted(monitor.begin({}), report);
    assert.equal(elements.frameCurve.hidden, false);
    assert.equal(elements.frameWork.textContent, "To submit 8.0 ms   Stutters 5/110");
    elements.frameCurve.getContext = () => null;
    monitor.submitted(monitor.begin({}), report);
    assert.equal(elements.frameCurve.hidden, true);
    assert.equal(elements.frameRate.textContent, "60.0 FPS");
});
