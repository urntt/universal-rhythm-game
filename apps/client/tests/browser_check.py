"""Exercise storage migration, a clean install, emulated touch and a cold restart in a real browser."""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
import wave
from contextlib import contextmanager
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from playwright.sync_api import Page, expect, sync_playwright

from playback_output import Output, PRIVATE_SINK
from skin_checks import check_line_sources, check_ring_skin, check_skins, check_texture_pixels
from storage_server import SPARSE_FRAMES, Handler, loopback, storage_case, video_case

SAMPLES = Path(__file__).resolve().parents[3] / "tests" / "samples"


class NoStore(Handler):
    def end_headers(self):
        # Ordinary HTTP caching must not turn a missing offline module into a passing test.
        self.send_header("Cache-Control", "no-store")
        super().end_headers()


def button(page: Page, name: str):
    return page.get_by_role("button", name=name, exact=True)


def damaged_download(page: Page):
    # Keep the original key, headers and length. Listing the cache or checking
    # Content-Length alone must not make this revision look ready.
    page.evaluate("""async () => {
        const cacheNames = await caches.keys();
        if (cacheNames.length !== 1) throw Error("Expected one cache on the clean origin");
        const cache = await caches.open(cacheNames[0]);
        const key = (await cache.keys()).find(request => new URL(request.url).pathname.endsWith("/convert.mjs"));
        const response = await cache.match(key);
        const body = new Uint8Array(await response.arrayBuffer());
        body[0] ^= 1;
        await cache.put(key, new Response(body, { headers: response.headers }));
    }""")
    page.locator("#close").tap()
    page.locator("#settings").tap()
    button(page, "Offline use").tap()
    expect(button(page, "Ready Both Unary samples")).to_be_disabled()
    expect(button(page, "Ready Player")).to_be_disabled()
    button(page, "Download Full app").tap()
    expect(button(page, "Ready Full app")).to_be_disabled(timeout=60000)
    print("Verified detection and repair of a same-size damaged converter before disconnecting.")


def site_storage(page: Page):
    # The browser owns the permission prompt. Verify user activation and the UI
    # for both decisions without granting permissions to any real origin.
    panel = page.locator("#panel")
    page.evaluate("""() => {
        const probe = window.storageProbe = { calls: 0, allowed: false };
        Object.defineProperty(navigator, "storage", { configurable: true, value: {
            async estimate() { return { usage: 1048576, quota: 2147483648 }; },
            async persisted() { return probe.allowed; },
            async persist() {
                ++probe.calls;
                probe.active = navigator.userActivation?.isActive;
                if (probe.calls === 1) return false;
                return new Promise(resolve => {
                    probe.grant = () => { probe.allowed = true; resolve(true); };
                });
            },
        } });
    }""")
    try:
        button(page, "Site storage").tap()
        expect(panel).to_contain_text("1.00 MiB")
        expect(panel).to_contain_text("2.00 GiB")
        request = button(page, "Request persistent storage")
        expect(request).to_be_enabled()
        assert page.evaluate("storageProbe.calls") == 0
        request.tap()
        expect(panel).to_contain_text("The browser did not grant")
        assert page.evaluate("storageProbe.calls === 1 && storageProbe.active !== false")
        button(page, "Refresh").tap()
        request.press("Enter")
        expect(panel).to_contain_text("Waiting for the browser")
        button(page, "Back to downloads").tap()
        button(page, "Site storage").tap()
        expect(panel).to_contain_text("Waiting for the browser")
        page.evaluate("storageProbe.grant()")
        expect(panel).to_contain_text("Persistent storage is on")
        button(page, "Back to downloads").tap()
        expect(button(page, "Ready Full app")).to_be_disabled()
        button(page, "Site storage").tap()
        expect(panel).to_contain_text("Persistent storage is on")
        expect(request).to_be_hidden()
        assert page.evaluate("storageProbe.calls") == 2
        page.evaluate("""() => {
            navigator.storage.estimate = () => { throw Error("private"); };
            navigator.storage.persisted = () => Promise.reject(Error("private"));
        }""")
        button(page, "Refresh").tap()
        expect(panel).to_contain_text("Estimate unavailable")
        expect(panel).to_contain_text("Persistence status unavailable")
        expect(panel).not_to_contain_text("private")
        expect(request).to_be_hidden()
    finally:
        page.evaluate("() => { delete navigator.storage; delete window.storageProbe; }")
    button(page, "Back to downloads").tap()
    expect(button(page, "Ready Both Unary samples")).to_be_disabled()
    print("Verified site storage estimates, explicit requests and recovery from blocked storage APIs.")


def installation_guide(page: Page):
    options = page.locator("#installOptions")
    expect(options).to_contain_text("check your downloads")
    request = button(page, "Install app")
    # An actual offer can arrive between the initial render and this assertion.
    expect(options).to_contain_text(re.compile("Add to Home Screen|Install app"))
    # Drive only our synthetic offers. The installed-window test uses the real
    # Chromium installer in a separate, isolated Linux environment.
    page.evaluate("""() => {
        const probe = window.installProbe = { calls: 0 };
        probe.stop = event => { if (event.isTrusted) event.stopImmediatePropagation(); };
        window.addEventListener("beforeinstallprompt", probe.stop, true);
        probe.offer = () => {
            const event = new Event("beforeinstallprompt", { cancelable: true });
            event.prompt = () => {
                ++probe.calls;
                probe.active = navigator.userActivation?.isActive;
                return new Promise(resolve => { probe.finish = outcome => resolve({ outcome }); });
            };
            window.dispatchEvent(event);
        };
        probe.offer();
    }""")
    try:
        expect(request).to_be_visible()
        assert page.evaluate("installProbe.calls") == 0
        request.tap()
        expect(options).to_contain_text("Confirm installation")
        assert page.evaluate("installProbe.calls === 1 && installProbe.active !== false")
        page.evaluate("installProbe.finish('dismissed')")
        expect(options).to_contain_text("Installation cancelled")
        expect(button(page, "Ready Full app")).to_be_disabled()
        page.evaluate("installProbe.offer()")
        request.press("Enter")
        expect(options).to_contain_text("Confirm installation")
        page.evaluate("installProbe.finish('accepted')")
        expect(options).to_contain_text("Installation accepted")
        page.evaluate("dispatchEvent(new Event('appinstalled'))")
        expect(options).to_contain_text("App installed")
        expect(request).to_have_count(0)
        assert page.evaluate("installProbe.calls") == 2
    finally:
        page.evaluate("""() => {
            window.removeEventListener("beforeinstallprompt", installProbe.stop, true);
            delete window.installProbe;
        }""")
    print("Verified install guidance, deferred prompts, cancellation and acceptance without system changes.")


def cache_player(page: Page, url: str):
    page.goto(url)
    page.locator("#library").wait_for()
    page.locator("#settings").tap()
    button(page, "Offline use").tap()
    for name in ["Full app", "Both Unary samples"]:
        button(page, "Download " + name).tap()
        expect(button(page, "Ready " + name)).to_be_disabled(timeout=60000)


def shared_downloads(page: Page, url: str):
    if not page.evaluate("() => typeof BroadcastChannel === 'function'"):
        return
    other = page.context.new_page()
    try:
        other.goto(url)
        other.locator("#library").wait_for()
        other.locator("#settings").tap()
        button(other, "Offline use").tap()
        expect(button(other, "Ready Both Unary samples")).to_be_disabled()
        storage = button(page, "Site storage")
        storage.focus()
        button(other, "Remove sample cache").tap()
        for tab in (other, page):
            expect(button(tab, "Download Both Unary samples")).to_be_enabled()
            expect(button(tab, "Remove sample cache")).to_be_hidden()
            expect(button(tab, "Ready Full app")).to_be_disabled()
        expect(storage).to_be_focused()
        button(page, "Download Both Unary samples").tap()
        for tab in (page, other):
            expect(button(tab, "Ready Both Unary samples")).to_be_disabled(timeout=60000)
            expect(button(tab, "Remove sample cache")).to_be_enabled()
    finally:
        other.close()
    print("Verified removal and redownload across two open offline dialogs without moving focus.")


def download(page: Page, url: str, chromium: bool):
    cache_player(page, url)
    shared_downloads(page, url)
    damaged_download(page)
    site_storage(page)
    installation_guide(page)
    if not chromium:
        print("Verified download on a fresh profile.")
        return
    # Only Chromium exposes installability and raw multi-touch input through CDP.
    session = page.context.new_cdp_session(page)
    manifest = session.send("Page.getAppManifest")
    assert manifest["url"] == url + "manifest.webmanifest" and not manifest["errors"], manifest
    app = manifest["manifest"]
    assert app["id"] == app["scope"] == app["startUrl"] == url, app
    issues = session.send("Page.getInstallabilityErrors")["installabilityErrors"]
    assert not issues, issues
    print("Verified download and installability on a fresh profile.")


def wait_for_player(page: Page):
    # The library can still be saving the visit with the whole player hidden.
    # In that state the loading overlay also counts as hidden and synthetic input is ignored.
    page.locator("#seek:enabled").wait_for()
    page.locator("#loading").wait_for(state="hidden")


def preview(page: Page, field: str):
    page.locator("#graphics canvas").wait_for()
    wait_for_player(page)
    expect(page.locator("#song")).to_have_text("Unary")
    expect(page.locator("#" + field)).to_have_attribute("aria-pressed", "true")
    expect(page.locator("#mapped")).to_be_hidden()
    page.wait_for_function("() => document.getElementById('music').readyState >= 1")


def rainbow_pixels(page: Page, chromium: bool):
    result = page.evaluate("""async () => {
        const { screenEffects, screenFilter } = await import("./screen-effects.mjs");
        const frame = phase => ({ time: 0, passes: [[-1, [phase, 0, 0, 0, 0, 0, 0, 0]]] });
        const css = screenFilter(frame(2));
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 8;
        const gl = canvas.getContext("webgl2", { antialias: false });
        if (!gl) return { css };
        const effects = screenEffects(gl);
        const samples = [];
        try {
            const color = data => {
                gl.clearColor(...data.map(byte => byte / 255));
                gl.clear(gl.COLOR_BUFFER_BIT);
            };
            for (const [rgb, phase] of [[[200, 40, 40], 2], [[200, 40, 40], 4], [[80, 80, 80], 1.5]]) {
                const screen = frame(phase);
                if (phase === 2) screen.passes.unshift(...Array(16).fill([4, Array(8).fill(0)]));
                if (!effects.run(() => color([...rgb, 255]), 8, 8, screen, () => {})) throw Error("rainbow pass");
                if (screenFilter(screen)) throw Error("double CSS filter");
                const pixel = new Uint8Array(4);
                gl.readPixels(4, 4, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
                samples.push([...pixel]);
            }
        } finally {
            effects.dispose();
            gl.getExtension("WEBGL_lose_context")?.loseContext();
        }
        return { samples, css };
    }""")
    assert result["css"] == "hue-rotate(120.000deg)"
    if chromium or "samples" in result:
        expected = [[40, 200, 40, 255], [40, 40, 200, 255], [80, 80, 80, 255]]
        for sample, target in zip(result["samples"], expected, strict=True):
            assert all(abs(a - b) <= 1 for a, b in zip(sample, target, strict=True)), result


def stage_glow(page: Page, chromium: bool):
    rainbow_pixels(page, chromium)
    check_texture_pixels(page, chromium)
    # Check the same point in the rounded box on Canvas 2D and in the fragment shader.
    # The second, solid marker catches any opacity left over from the glow.
    errors = page.evaluate("""async chromium => {
        const { createPainter } = await import("./draw.mjs");
        const size = 201, mid = 100;
        const errors = {};
        for (const fallback of chromium ? [true, false] : [true]) {
            const box = document.createElement("div");
            const painter = createPainter(box, fallback, () => { throw Error("Lost graphics context"); });
            const ctx = box.firstChild.getContext(fallback ? "2d" : "webgl2");
            let fills = 0;
            if (fallback) {
                const fill = ctx.fill.bind(ctx);
                ctx.fill = (...args) => { fills++; fill(...args); };
            }
            try {
                // Half-transparent cells must not leave a seam or blend twice along a shared diagonal.
                const triangles = new Float32Array([
                    20, 20, 160, 0, 160, 160, -1, 0, 1, 0, 0, 0.5,
                    20, 20, 160, 160, 0, 160, -1, 0, 1, 0, 0, 0.5,
                ]);
                for (const fixed of [0, 2, 2]) {
                    painter.draw(triangles, size, size, fixed, true);
                    let bytes;
                    if (fallback) {
                        bytes = ctx.getImageData(0, 0, size, size).data;
                    } else {
                        bytes = new Uint8Array(size * size * 4);
                        ctx.readPixels(0, 0, size, size, ctx.RGBA, ctx.UNSIGNED_BYTE, bytes);
                    }
                    for (let y = 0; y < size; y++) {
                        for (let x = 0; x < size; x++) {
                            const pixel = ((fallback ? y : size - y - 1) * size + x) * 4;
                            const expected = 20 <= x && x < 180 && 20 <= y && y < 180 ? 128 : 0;
                            if (Math.abs(bytes[pixel + 3] - expected) > 1) {
                                throw Error(`${painter.name} triangle alpha at ${x},${y} was ${bytes[pixel + 3]}`);
                            }
                        }
                    }
                }
                for (const [label, w, h, r, a, c, s, paint = -1] of [
                    ["line", 80, 20, 8, 0.16, 1, 0],
                    ["hold", 80, 20, 14, 1, 0.6, 0.8],
                    ["vertical", 20, 80, 14, 0.7, 1, 0],
                    ["circle", 32, 32, 32, 0.7, 1, 0],
                    ["lane", 20, 80, 0, 0.22, 1, 0, -2],
                    ["mirrored lane", 20, 80, 0, 0.22, -1, 0, -2],
                ]) {
                    const data = new Float32Array([
                        mid + 0.5, mid + 0.5, c, s, w, h, r, paint, 1, 0.3, 0.2, a,
                        8.5, 8.5, 1, 0, 3, 3, 0, 0, 1, 1, 1, 1,
                    ]);
                    fills = 0;
                    const stats = painter.draw(data, size, size, 0, true);
                    let bytes;
                    if (fallback) {
                        if (stats.paths !== fills) throw Error("Canvas path count differs for " + label);
                        bytes = ctx.getImageData(0, 0, size, size).data;
                    } else {
                        bytes = new Uint8Array(size * size * 4);
                        ctx.readPixels(0, 0, size, size, ctx.RGBA, ctx.UNSIGNED_BYTE, bytes);
                    }
                    const alpha = (x, y) => bytes[((fallback ? y : size - y - 1) * size + x) * 4 + 3] / 255;
                    if (alpha(8, 8) !== 1) throw Error("Faded marker after " + label);
                    let worst = 0;
                    for (let y = -84; y <= 84; y += 3) {
                        for (let x = -84; x <= 84; x += 3) {
                            const dx = Math.abs(c * x + s * y) - w + r;
                            const dy = Math.abs(c * y - s * x) - h + r;
                            const d = Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(0, Math.max(dx, dy)) - r;
                            const expected = paint === -2
                                ? (d > 0 ? 0 : a * (0.5 + 0.5 * c * y / h) ** 2)
                                : a * (Math.max(0, -d) / Math.min(w, h)) ** 2.2;
                            worst = Math.max(worst, Math.abs(expected - alpha(mid + x, mid + y)));
                        }
                    }
                    errors[painter.name + " " + label] = worst;
                }
            } finally {
                painter.dispose();
            }
        }
        return errors;
    }""", chromium)
    print("Maximum stage glow alpha errors", errors)
    for key, error in errors.items():
        # Allow for antialiasing, 8-bit blending and the stepped approximation on Canvas.
        limit = 0.004 if key.startswith("WebGL") else 0.025 if key.endswith("circle") else 0.08
        if key.startswith("Canvas") and key.endswith("lane"):
            # Canvas quantizes both the gradient stops and the final pixel. A quadratic over
            # eight linear segments adds at most one quarter of the squared step at peak alpha.
            limit = 2 / 255 + 0.22 / (4 * 8**2)
        assert error < limit, (key, error)


def stage_star(page: Page, chromium: bool):
    # A negative corner radius draws a five-pointed star (D825). Canvas 2D must match the shader's star, both as a
    # solid and as the band inside its edge that draws the white rim of a star head.
    errors = page.evaluate("""async chromium => {
        const { createPainter } = await import("./draw.mjs");
        const size = 201, mid = 100;
        const masks = {};
        for (const fallback of chromium ? [true, false] : [true]) {
            const box = document.createElement("div");
            const painter = createPainter(box, fallback, () => { throw Error("Lost graphics context"); });
            const ctx = box.firstChild.getContext(fallback ? "2d" : "webgl2");
            try {
                for (const [label, band] of [["solid", 0], ["edge", 12]]) {
                    const data = new Float32Array([mid + 0.5, mid + 0.5, 1, 0, 80, 80, -3.0725, band, 1, 1, 1, 1]);
                    painter.draw(data, size, size, 0, true);
                    let bytes;
                    if (fallback) {
                        bytes = ctx.getImageData(0, 0, size, size).data;
                    } else {
                        bytes = new Uint8Array(size * size * 4);
                        ctx.readPixels(0, 0, size, size, ctx.RGBA, ctx.UNSIGNED_BYTE, bytes);
                    }
                    const alpha = (x, y) => bytes[((fallback ? y : size - y - 1) * size + x) * 4 + 3] / 255;
                    // The star points up: its top point is covered, the bottom between two points is not.
                    if (alpha(mid, mid - 75) < 0.5 || alpha(mid, mid + 75) > 0.1) throw Error("Star turned: " + label);
                    if (label === "edge" && alpha(mid, mid) > 0.1) throw Error("Star band filled its middle");
                    const mask = [];
                    for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) mask.push(alpha(x, y));
                    masks[painter.name + " " + label] = mask;
                }
            } finally {
                painter.dispose();
            }
        }
        const errors = {};
        for (const label of ["solid", "edge"]) {
            const canvas = masks["Canvas 2D " + label];
            const shader = Object.entries(masks).find(([key]) => key !== "Canvas 2D " + label && key.endsWith(label));
            if (!shader) continue;
            let difference = 0, cover = 0;
            for (let i = 0; i < canvas.length; i++) {
                difference += Math.abs(canvas[i] - shader[1][i]);
                cover += shader[1][i];
            }
            errors[label] = difference / cover;
        }
        return errors;
    }""", chromium)
    print("Star area differences between Canvas 2D and WebGL", errors)
    for key, error in errors.items():
        assert error < 0.05, (key, error)


def fixed_stage(page: Page):
    # Use a detached canvas in the offline app. Compare complete, transparent
    # buffers before presentation. The second frame moves just the last note.
    page.evaluate("""async () => {
        const { createPainter } = await import("./draw.mjs");
        const box = document.createElement("div");
        const painter = createPainter(box, false, () => { throw Error("Lost graphics context"); });
        const gl = box.firstChild.getContext("webgl2");
        const ext = gl.getExtension("EXT_disjoint_timer_query_webgl2");
        const timer = ext && gl.getQuery(ext.TIME_ELAPSED_EXT, ext.QUERY_COUNTER_BITS_EXT) > 0;
        let pending;
        const begin = gl.beginQuery.bind(gl);
        gl.beginQuery = (target, query) => {
            if (!timer || pending || target !== ext.TIME_ELAPSED_EXT) throw Error("Unexpected stage query");
            pending = query;
            begin(target, query);
        };
        const remove = gl.deleteQuery.bind(gl);
        gl.deleteQuery = query => {
            if (!pending || pending !== query) throw Error("Unexpected query deletion");
            pending = undefined;
            remove(query);
        };
        const other = document.createElement("div");
        const fallback = createPainter(other, true, () => {});
        const ctx = other.firstChild.getContext("2d");
        let calls, vertices, copies, paths;
        let cached = 0, allocations = 0, checks = 0;
        const check = gl.checkFramebufferStatus.bind(gl);
        gl.checkFramebufferStatus = target => {
            checks++;
            return check(target);
        };
        const storage = gl.renderbufferStorage.bind(gl);
        gl.renderbufferStorage = (...args) => {
            storage(...args);
            if (args[1] !== gl.RGBA8) throw Error("Expected an RGBA8 layer");
            allocations++;
            cached = 4 * args[2] * args[3];
        };
        const discard = gl.deleteRenderbuffer.bind(gl);
        gl.deleteRenderbuffer = image => {
            discard(image);
            cached = 0;
        };
        const blit = gl.blitFramebuffer.bind(gl);
        gl.blitFramebuffer = (...args) => { copies++; blit(...args); };
        const submit = gl.drawArraysInstanced.bind(gl);
        gl.drawArraysInstanced = (...args) => {
            calls++;
            vertices += args[2] * args[3];
            submit(...args);
        };
        for (const key of ["fill", "stroke"]) {
            const render = ctx[key].bind(ctx);
            ctx[key] = (...args) => { paths++; render(...args); };
        }
        const draw = (w, h, fixed, turn) => {
            const data = new Float32Array([
                w/2, h/2, 1, 0, 33, 33, 33, -1, 0.4, 0.2, 1, 0.45,
                w/2, h/2, 1, 0, 28, 28, 28, 1, 1, 1, 1, 0.7,
                w/2 + turn, h/2, 0.6, 0.8, 40, 4, 4, 0, 1, 0.5, 0.2, 0.8,
            ]);
            calls = vertices = copies = paths = 0;
            const stats = painter.draw(data, w, h, fixed, true);
            if (stats.calls !== calls || stats.vertices !== vertices || stats.blits !== copies) {
                throw Error("Submission counts differ from WebGL calls");
            }
            const capacity = gl.getBufferParameter(gl.ARRAY_BUFFER, gl.BUFFER_SIZE);
            if (capacity !== 256 || Boolean(cached) !== Boolean(fixed) || stats.graphicsBytes !== capacity + cached) {
                throw Error("WebGL buffer or fixed layer size differs from reported storage");
            }
            const reused = fixed && turn === 31;
            if (copies !== Number(Boolean(fixed)) || calls !== (fixed && !reused ? 2 : 1)
                || vertices !== (reused ? 4 : 12)) throw Error("Unexpected cache behavior");
            const cpu = fallback.draw(data, w, h, fixed, true);
            if (paths !== 3 || cpu.paths !== paths || "vertices" in cpu || "graphicsBytes" in cpu) {
                throw Error("Unexpected canvas counters");
            }
            const bytes = new Uint8Array(w * h * 4);
            gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, bytes);
            if (gl.getError() !== gl.NO_ERROR || !bytes.some(Boolean)) throw Error("Empty stage or WebGL error");
            return bytes;
        };
        try {
            const frames = [
                [191, 117, 0], [191, 117, 31], [120, 189, -27], [90, 70, 13], [60, 49, -12], [191, 117, 0],
            ];
            const baseline = frames.map(([w, h, turn]) => draw(w, h, 0, turn));
            for (const [i, [w, h, turn]] of frames.entries()) {
                const current = draw(w, h, 2, turn);
                if (current.some((byte, j) => byte !== baseline[i][j])) throw Error("Changed stage pixels: " + i);
            }
            if (allocations !== 1 || checks !== 1) throw Error("The existing stage buffer still fits");
            draw(90, 70, 0, 13);
            if (timer) {
                if (!pending) throw Error("No sampled WebGL query");
                painter.clearTiming();
                if (pending) throw Error("A query escaped its session");
                draw(90, 70, 0, 13);
            }
            for (const renderer of [painter, fallback]) {
                if (renderer.draw(new Float32Array(), 90, 70) !== undefined) throw Error("Unexpected sampling");
            }
            painter.release();
            if (pending) throw Error("A query escaped its preview");
        } finally {
            painter.dispose();
            fallback.dispose();
        }
    }""")
    print("Verified fixed layer reuse, moving notes and resized pixels against full WebGL draws.")


@contextmanager
def pending_frame(page: Page, command: str):
    # Hold a real draw after the worker accepts the replacement. An older frame can still finish first.
    page.evaluate("""async command => {
        const { Client } = await import("./client.mjs");
        const call = Client.prototype.call;
        let accepted, release;
        const gate = new Promise(resolve => { release = resolve; });
        window.pendingFrame = { restore() {
            Client.prototype.call = call;
            release();
        } };
        Client.prototype.call = async function(type, ...args) {
            const pending = type === "draw" && accepted === this;
            const reply = await call.call(this, type, ...args);
            if (type === command) accepted = this;
            if (pending) {
                window.pendingFrame.ready = true;
                await gate;
            }
            return reply;
        };
    }""", command)
    try:
        yield
        page.wait_for_function("() => pendingFrame.ready")
        # Keep the canvas measurable so that a first frame can actually be drawn.
        size = page.locator("#graphics").evaluate("node => [node.clientWidth, node.clientHeight]")
        assert min(size) > 0, size
        visible = [key for key in ["playfield", "labels", "result", "streak", "tempo", "location"]
                   if page.locator("#" + key).is_visible()]
        description = page.locator("#stage").get_attribute("aria-describedby")
        assert not visible and not description, (command, visible, description)
    finally:
        page.evaluate("() => { pendingFrame.restore(); delete window.pendingFrame; }")
    expect(page.locator("#playfield")).to_be_visible()


def paused_score(page: Page, label: str):
    score = page.locator("#score")
    expect(score).to_have_accessible_name(label)
    expect(score).to_have_attribute("aria-live", "off")
    value = page.locator("#scoreValue").text_content()
    unit = page.locator("#scoreUnit").text_content()
    combo = page.locator("#combo").text_content()
    assert value and combo
    parts = [label, value, unit, combo, "COMBO"] if unit else [label, value, combo, "COMBO"]
    expect(page.locator("#stage")).to_have_accessible_description(" ".join(parts))


def hidden_score(page: Page):
    display = page.locator("#display")
    stage = page.locator("#stage")
    # With a real combo showing, watch both the destination and the transition as the sheet closes.
    size = page.viewport_size
    page.set_viewport_size({"width": 390, "height": 844})
    display.press("Enter")
    page.wait_for_function("""() => document.getElementById("playfield").getBoundingClientRect().bottom + 10
        <= document.getElementById("panel").getBoundingClientRect().top""")
    check_ring_overlays(page, expect_combo=True)
    page.keyboard.press("Escape")
    expect(page.locator("#panel")).to_be_hidden()
    drift = page.evaluate("""async () => {
        const center = id => {
            const r = document.getElementById(id).getBoundingClientRect();
            return r.top + r.height / 2;
        };
        let drift = 0;
        for (let i = 0; i < 12; i++) {
            await new Promise(requestAnimationFrame);
            drift = Math.max(drift, Math.abs(center("streak") - center("graphics")));
        }
        return drift;
    }""")
    assert drift <= 1, drift
    page.set_viewport_size(size)
    for label in ["Judgment and score", "Auto play"]:
        for enabled in [False, True]:
            display.press("Enter")
            page.locator("#panel").get_by_role("switch", name=label, exact=True).set_checked(enabled)
            page.keyboard.press("Escape")
            expect(page.locator("#panel")).to_be_hidden()
            if enabled:
                expect(page.locator("#score")).to_be_visible()
                paused_score(page, "Achievement")
            else:
                expect(page.locator("#score")).to_be_hidden()
                expect(stage).to_have_accessible_description("")
    print("Verified the paused stage exposes only the current visible score and combo.")


def wait_for_canvas(page: Page):
    page.wait_for_function("""() => {
        const view = document.getElementById("graphics");
        const canvas = view.querySelector("canvas");
        const ratio = Math.min(2, devicePixelRatio, 4096 / Math.max(view.clientWidth, view.clientHeight));
        return canvas.width === Math.round(view.clientWidth * ratio) &&
            canvas.height === Math.round(view.clientHeight * ratio);
    }""")


def set_rate(page: Page, value: str):
    """Type a music speed into its field, as its list also allows (D814)."""
    field = page.locator("#rate")
    field.click()
    expect(page.locator("#ratePop")).to_be_visible()
    field.fill(value)
    field.press("Enter")
    expect(page.locator("#ratePop")).to_be_hidden()
    expect(field).to_have_value(value)


def check_ring_overlays(page: Page, *, expect_combo=False):
    wait_for_canvas(page)
    page.evaluate("""expectCombo => {
        const field = document.getElementById("graphics").getBoundingClientRect();
        const x = field.left + field.width / 2;
        const y = field.top + field.height / 2;
        const rim = 0.402 * 1.095 * Math.min(field.width, field.height);
        const combo = document.getElementById("streak").getBoundingClientRect();
        if (expectCombo && (!combo.width || Math.abs(combo.top + combo.height / 2 - y) > 1)) {
            throw Error("Off-center combo at " + innerWidth + " × " + innerHeight + ", offset " +
                (combo.top + combo.height / 2 - y));
        }
        const selectors = ".difficulty, #favorite, .fields, #fullscreen, #performance, #frameAudio";
        for (const node of document.querySelectorAll(selectors)) {
            const r = node.getBoundingClientRect();
            if (!r.width || !r.height || getComputedStyle(node).visibility !== "visible") continue;
            const dx = Math.max(0, r.left - x, x - r.right);
            const dy = Math.max(0, r.top - y, y - r.bottom);
            if (Math.hypot(dx, dy) < rim) throw Error((node.id || node.className) + " on disc");
        }
    }""", expect_combo)


def ring_layout(page: Page):
    # Verify the actual paused canvas and combo, not just the CSS boxes in layout.html.
    for width, height in [(320, 425), (681, 670), (320, 280)]:
        page.set_viewport_size({"width": width, "height": height})
        check_ring_overlays(page, expect_combo=True)
        # The ring's combo is drawn into the canvas over the disc and under the notes (D809).
        expect(page.locator("#combo")).to_have_class(re.compile(r"\bin-canvas\b"))
    print("Verified the paused canvas, centered combo drawn on the disc and clear ring controls after resizing.")


def touch(page: Page, chromium: bool):
    preview(page, "ring")
    expect(page.locator("#chart")).to_have_value("remaster")
    expect(page.locator("#seek")).to_have_value("0")
    if chromium:
        assert page.locator("#graphics canvas").evaluate("node => Boolean(node.getContext('webgl2'))")
        fixed_stage(page)
    stage_glow(page, chromium)
    stage_star(page, chromium)
    seek = page.locator("#seek")
    page.wait_for_function("() => Number(document.getElementById('seek').max) > 120")
    box = seek.bounding_box()
    assert box
    y = box["y"] + box["height"] / 2
    session = page.context.new_cdp_session(page) if chromium else None

    def x(ratio):
        return box["x"] + ratio * box["width"]

    def drag(event, *positions):
        assert session
        points = [{"x": x(value), "y": y, "id": index} for index, value in enumerate(positions, 1)]
        session.send("Input.dispatchTouchEvent", {"type": "touch" + event, "touchPoints": points})

    def position(ratio):
        # Verify delivery to the media element as well as the range under the finger.
        page.wait_for_function("""ratio => {
            const range = document.getElementById("seek");
            const music = document.getElementById("music");
            const expected = Number(range.min) + ratio * (range.max - range.min);
            const [min, sec] = document.getElementById("elapsed").textContent.split(":").map(Number);
            return Math.abs(range.valueAsNumber - expected) < 0.01 && Math.abs(min * 60 + sec - expected) < 0.01
                && !music.seeking && Math.abs(music.currentTime - expected) < 0.01;
        }""", arg=ratio)

    def tap(ratio):
        # WebKit and Firefox deliver integer CSS pixels. Compare against the pixel sent,
        # since even half a pixel can represent hundreds of milliseconds on a phone.
        point = x(ratio) if chromium else round(x(ratio))
        page.touchscreen.tap(point, round(y))
        target = (point - box["x"]) / box["width"]
        position(target)
        return target

    # Rotate with the finger still down. The same pixel now means a different song time.
    # Some browsers drop the release outside the resized viewport, so also test the next tap.
    portrait = page.viewport_size
    expected = 0.75 if chromium else (round(x(0.75)) - box["x"]) / box["width"]
    if chromium:
        drag("Start", expected)
    else:
        page.mouse.move(round(x(0.75)), round(y))
        page.mouse.down()
    position(expected)
    page.set_viewport_size({"width": 844, "height": 390})
    page.wait_for_function("w => document.getElementById('seek').getBoundingClientRect().width > w", arg=box["width"])
    if chromium:
        drag("End")
    else:
        page.mouse.up()
    position(expected)
    page.set_viewport_size(portrait)
    page.wait_for_function("""([left, width]) => {
        const rect = document.getElementById("seek").getBoundingClientRect();
        return Math.abs(rect.left - left) < 0.01 && Math.abs(rect.width - width) < 0.01;
    }""", arg=[box["x"], box["width"]])
    tap(0.2)
    print("Verified that resizing during a seek preserves its target and releases the pointer.")
    if chromium:
        drag("Start", 0.25)
        drag("Start", 0.25, 0.9)
        drag("Move", 0.38, 0.8)
        drag("End")
        current = 0.38
        position(current)
    else:
        current = tap(0.38)
    # The slider and decoder can reach the target before the next animation frame.
    # On this sample bar 26 spans about 37.45% to 38.9%. 38% stays inside it when Firefox and WebKit round the tap
    # to a whole pixel; 37.5% lay only 15 ms after the bar line. The bar and score update in the same frame.
    location = page.locator("#location")
    expect(location).to_contain_text("Bar 26 ·")
    score = page.locator("#score")
    page.wait_for_function("() => document.getElementById('score').textContent.endsWith('%')")
    original = score.text_content()
    paused_score(page, "Achievement")
    with pending_frame(page, "layout"):
        page.locator("#lines").tap()
        page.locator("#mapped").wait_for()
        position(current)
    page.wait_for_function(r"() => /^\d{7}$/.test(document.getElementById('score').textContent)")
    paused_score(page, "Score")
    page.locator("#ring").tap()
    preview(page, "ring")
    position(current)
    expect(location).to_contain_text("Bar 26 ·")
    expect(score).to_have_text(original)
    paused_score(page, "Achievement")
    hidden_score(page)
    # A resize or a zoom redraw must not repeatedly announce an unchanged score via the output element.
    score.evaluate("""node => {
        window.scoreChanges = 0;
        window.watchScore = new MutationObserver(() => window.scoreChanges++);
        watchScore.observe(node, { childList: true, subtree: true, characterData: true });
    }""")
    ring_layout(page)
    page.set_viewport_size({"width": 844, "height": 390})
    page.locator("#zoom").tap()
    page.wait_for_function("() => Number(document.getElementById('seek').min) > 0")
    page.wait_for_function("""() => {
        const canvas = document.querySelector("#graphics canvas");
        return canvas.width > canvas.height;
    }""")
    assert page.evaluate("() => { watchScore.disconnect(); return scoreChanges; }") == 0
    expect(score).to_have_text(original)
    box = seek.bounding_box()
    assert box
    y = box["y"] + box["height"] / 2
    if chromium:
        drag("Start", 0.25)
        drag("Move", 0.75)
        drag("End")
        position(0.75)
    else:
        tap(0.75)
    limits = seek.evaluate("node => [node.min, node.max]")
    page.mouse.move(x(0.8), y)
    page.mouse.down()
    page.keyboard.press("l")
    expect(page.locator("#loop")).to_have_attribute("aria-pressed", "false")
    page.mouse.move(x(1.05), y)
    page.mouse.up()
    position(1)
    for key, edge in (("Home", 0), ("End", 1)):
        # Observe inside the same native event, before the player worker can respond.
        seek.evaluate("""node => {
            delete node.reading;
            node.addEventListener("input", () => {
                node.reading = [node.getAttribute("aria-valuetext"), document.getElementById("elapsed").textContent];
            }, { once: true });
        }""")
        page.keyboard.press(key)
        position(edge)
        expected = page.locator("#elapsed").inner_text()
        assert seek.evaluate("node => node.reading") == [expected, expected]
    assert seek.evaluate("node => [node.min, node.max]") == limits
    point = round(x(0.375))
    page.mouse.click(point, y)
    position((point - box["x"]) / box["width"])
    timeline_shortcuts(page)
    hud_layout(page)
    print("Verified touch, switching views, rotation, zoom, pointer capture and keyboard seeking.")


def hud_layout(page: Page):
    # The layout editor moves a part of the HUD, snaps it, leaves the buttons under it alone and puts it back (D819).
    size = page.viewport_size
    page.set_viewport_size({"width": 1280, "height": 800})
    edit = page.locator("#layoutEdit")
    expect(edit).to_be_visible()
    edit.click()
    expect(page.locator("#hudEditor")).to_be_visible()
    expect(page.locator(".hud-outline:not([hidden])")).to_have_count(5)
    field = page.evaluate("document.getElementById('stage').classList.contains('falling')")
    view = page.locator("#lines" if not field else "#ring").bounding_box()
    page.mouse.click(view["x"] + view["width"] / 2, view["y"] + view["height"] / 2)
    assert page.evaluate("document.getElementById('stage').classList.contains('falling')") == field
    score = page.locator("#result").bounding_box()
    start = (score["x"] + score["width"] / 2, score["y"] + score["height"] / 2)
    page.mouse.move(*start)
    page.mouse.down()
    page.mouse.move(start[0] - 400, start[1] + 160, steps=8)
    expect(page.locator(".hud-outline.held")).to_have_count(1)
    page.mouse.up()
    moved = page.locator("#result").bounding_box()
    assert abs(moved["x"] - (score["x"] - 400)) <= 8 and abs(moved["y"] - (score["y"] + 160)) <= 8, moved
    page.keyboard.press("Escape")
    expect(page.locator("#hudEditor")).to_be_hidden()
    assert page.locator("#result").bounding_box() == moved
    edit.click()
    page.locator("#hudReset").click()
    page.wait_for_function("() => !document.getElementById('result').style.translate")
    # The combo shows a sample count in the editor, and a part pulled to the stage's right edge docks there, with
    # the chart drawn beside it.
    assert page.locator("#streak").bounding_box()["height"] > 10
    stage = page.locator("#stage").bounding_box()
    whole = page.locator("#playfield").bounding_box()
    score = page.locator("#result").bounding_box()
    page.mouse.move(score["x"] + score["width"] / 2, score["y"] + score["height"] / 2)
    page.mouse.down()
    page.mouse.move(stage["x"] + stage["width"] - 4, score["y"] + 200, steps=8)
    page.mouse.up()
    docked = page.locator("#result").bounding_box()
    chart = page.locator("#playfield").bounding_box()
    assert chart["x"] + chart["width"] <= docked["x"] + 0.5, (chart, docked)
    page.locator("#hudReset").click()
    page.locator("#hudDone").click()
    page.wait_for_function("() => !document.getElementById('result').style.translate")
    assert page.locator("#playfield").bounding_box() == whole
    page.set_viewport_size(size)


def timeline_shortcuts(page: Page):
    seek = page.locator("#seek")
    notice = page.locator("#notice")
    loop = page.locator("#loop")
    play = page.locator("#play")
    expect(seek).to_be_focused()
    # The native control still owns navigation. Other form fields, composition
    # and modified keystrokes must not activate playback shortcuts.
    assert seek.evaluate("""node => {
        const allowed = (target, key, extra = {}) => target.dispatchEvent(new KeyboardEvent("keydown", {
            key, bubbles: true, cancelable: true, ...extra,
        }));
        return ["Home", "End", "ArrowLeft", "ArrowRight"].every(key => allowed(node, key))
            && allowed(node, "l", { isComposing: true }) && allowed(node, "l", { ctrlKey: true })
            && allowed(document.getElementById("chart"), "l");
    }""")
    expect(loop).to_have_attribute("aria-pressed", "false")
    at = seek.evaluate("node => node.valueAsNumber")
    elapsed = page.locator("#elapsed").inner_text()
    # Mark and clear without changing focus after a real pointer seek.
    page.keyboard.press("b")
    expect(notice).to_have_text("Bookmark saved " + elapsed)
    page.keyboard.press("b")
    expect(notice).to_have_text("Bookmark removed " + elapsed)
    page.keyboard.down("l")
    page.keyboard.down("l")
    page.keyboard.up("l")
    expect(loop).to_have_attribute("aria-pressed", "true")
    page.keyboard.press("l")
    expect(loop).to_have_attribute("aria-pressed", "false")
    page.keyboard.press(".")
    page.wait_for_function("""at => {
        const range = document.getElementById("seek");
        const next = (Math.floor((at + 1e-9) * 60) + 1) / 60;
        return Math.abs(range.valueAsNumber - next) < 0.00001;
    }""", arg=at)
    # The desktop's R, S, D, U and Shift+B, each with Shift going the other way (D817).
    rate = page.locator("#rate")
    before = rate.input_value()
    page.keyboard.press("r")
    expect(rate).not_to_have_value(before)
    page.keyboard.press("Shift+R")
    expect(rate).to_have_value(before)
    speed = page.locator("#speedChip input")
    original = speed.input_value()
    page.keyboard.press("s")
    expect(speed).not_to_have_value(original)
    page.keyboard.press("Shift+S")
    expect(speed).to_have_value(original)
    unit = page.locator("#unit")
    first = unit.input_value()
    page.keyboard.press("u")
    expect(unit).not_to_have_value(first)
    page.keyboard.press("Shift+U")
    expect(unit).to_have_value(first)
    page.keyboard.press("Shift+B")
    expect(notice).to_have_text("Press B to set a bookmark.")
    seek.focus()
    page.keyboard.press("Space")
    expect(play).to_have_accessible_name("Pause Space")
    expect(page.locator("#stage")).to_have_accessible_description("")
    page.keyboard.press("Space")
    expect(play).to_have_accessible_name("Play Space")
    expect(page.locator("#stage")).to_have_accessible_description(re.compile(r"Achievement .+ COMBO"))
    expect(seek).to_be_focused()
    print("Verified shortcuts on the focused waveform after a pointer seek.")


def seek_music(page: Page, at: float):
    page.locator("#seek").evaluate("""(node, at) => {
        node.valueAsNumber = at;
        node.dispatchEvent(new Event("input", { bubbles: true }));
    }""", at)
    page.wait_for_function("""at => {
        const track = document.getElementById("music");
        return !track.seeking && Math.abs(track.currentTime - at) < 0.01;
    }""", arg=at)


def difficulties(page: Page):
    # A new object URL or emptied event would discard a loaded decoder on every change.
    page.evaluate("""() => {
        const music = document.getElementById("music");
        window.discarded = 0;
        music.addEventListener("emptied", () => ++window.discarded);
    }""")
    chart = page.locator("#chart")
    music = page.locator("#music")
    artwork = page.locator("#illustration")
    assets = [music.get_attribute("src"), artwork.get_attribute("src")]
    assert all(assets)
    for key in ["basic", "advanced", "expert", "master", "remaster"]:
        if key == "advanced":
            # Change the difficulty before the worker can reply to B. A deferred
            # seek to A would run on the new chart and move it away from the start.
            seek_music(page, 68.25)
            page.locator("#loop").tap()
            seek_music(page, 69.75)
            chart.evaluate("""(node, id) => {
                document.getElementById("loop").click();
                node.value = id;
                node.dispatchEvent(new Event("change", { bubbles: true }));
            }""", key)
        else:
            chart.select_option(value=key)
        preview(page, "ring")
        expect(page.locator("#loop")).to_have_attribute("aria-pressed", "false")
        expect(chart).to_have_value(key)
        page.wait_for_function("""() => {
            const music = document.getElementById("music");
            const seek = document.getElementById("seek");
            return music.paused && !music.seeking && music.currentTime < 0.01
                && Math.abs(seek.valueAsNumber - Number(seek.min)) < 0.01 && Number(seek.max) > 120;
        }""")
        assert [music.get_attribute("src"), artwork.get_attribute("src")] == assets
        assert page.evaluate("window.discarded") == 0
    print("Verified independent paused selections with shared music and artwork across all five difficulties.")


def chart_cover_blur(page: Page):
    chart = page.locator("#chart")
    current = chart.input_value()
    another = "basic" if current != "basic" else "advanced"
    control = page.get_by_role("combobox", name="Artwork blur", exact=True)
    scope = page.locator('.view-scope[data-key="coverBlur"]')
    artwork = page.locator("#illustration")
    canvas = page.locator("#backdrop .soft-artwork")
    src = artwork.get_attribute("src")
    assert src

    def switch(value):
        page.locator("#close").tap()
        chart.select_option(value)
        wait_for_player(page)
        expect(chart).to_have_value(value)
        page.locator("#display").tap()

    page.locator("#display").tap()
    expect(control).to_have_value("soft")
    expect(scope).to_have_text("Global")
    expect(canvas).to_be_visible()
    expect(artwork).to_have_css("opacity", "0")
    soft = canvas.evaluate("el => el.toDataURL()")
    control.select_option("light")
    expect(canvas).to_be_visible()
    light = canvas.evaluate("el => el.toDataURL()")
    assert light != soft
    scope.tap()
    expect(scope).to_have_text("This chart")
    control.select_option("off")
    expect(canvas).to_have_count(0)
    expect(artwork).not_to_have_css("opacity", "0")
    switch(another)
    expect(control).to_have_value("light")
    expect(scope).to_have_text("Global")
    expect(canvas).to_be_visible()
    assert canvas.evaluate("el => el.toDataURL()") == light
    switch(current)
    expect(control).to_have_value("off")
    expect(scope).to_have_text("This chart")
    expect(canvas).to_have_count(0)
    control.select_option("strong")
    expect(canvas).to_be_visible()
    assert canvas.evaluate("el => el.toDataURL()") not in (light, soft)
    scope.tap()
    expect(control).to_have_value("light")
    control.select_option("soft")
    expect(canvas).to_be_visible()
    assert canvas.evaluate("el => el.toDataURL()") == soft
    expect(artwork).to_have_attribute("src", src)
    expect(page.locator("#cover")).to_have_attribute("src", src)
    page.locator("#close").tap()
    print("Verified distinct backdrop pixels, shared sharp covers and independent blur settings by difficulty.")


def chart_music_levels(page: Page):
    chart = page.locator("#chart")
    current = chart.input_value()
    another = "basic" if current != "basic" else "advanced"
    music = page.get_by_role("slider", name="Music", exact=True)
    trim = page.get_by_role("slider", name="Chart music", exact=True)
    reset = page.get_by_role("button", name="Reset chart music", exact=True)

    def level(value):
        page.wait_for_function("v => Math.abs(document.getElementById('music').volume * 100 - v) < 0.01", arg=value)

    def set_value(slider, value):
        slider.evaluate("""(node, value) => {
            node.valueAsNumber = value;
            node.dispatchEvent(new Event("input", { bubbles: true }));
            node.dispatchEvent(new Event("change", { bubbles: true }));
        }""", value)

    def switch(value):
        page.locator("#close").tap()
        chart.select_option(value)
        wait_for_player(page)
        expect(chart).to_have_value(value)
        page.locator("#audio").tap()

    page.locator("#audio").tap()
    original = int(music.input_value())
    group = page.get_by_role("slider", name="Break", exact=True)
    scope = page.locator('.view-scope[data-key="hitLevels.break"]')
    expect(group).to_have_value("100")
    expect(scope).to_have_text("Global")
    set_value(group, 150)
    scope.tap()
    expect(scope).to_have_text("This chart")
    group.press("Home")
    expect(group).to_have_value("0")
    expect(trim).to_have_value("0")
    set_value(music, 75)
    set_value(trim, -35)
    level(40)
    expect(trim).to_have_attribute("aria-valuetext", "-35%, total 40%")
    switch(another)
    expect(scope).to_have_text("Global")
    expect(group).to_have_value("150")
    group.press("End")
    expect(group).to_have_value("200")
    expect(trim).to_have_value("0")
    level(75)
    set_value(music, 60)
    switch(current)
    expect(group).to_have_value("0")
    scope.tap()
    expect(scope).to_have_text("Global")
    expect(group).to_have_value("200")
    set_value(group, 100)
    expect(trim).to_have_value("-35")
    level(25)
    set_value(trim, 100)
    level(100)
    viewport = page.viewport_size
    page.set_viewport_size({"width": 320, "height": 400})
    try:
        expect(reset).to_be_visible()
        assert page.locator("#panelContent").evaluate("p => p.scrollWidth <= p.clientWidth + 1")
        assert trim.evaluate("n => n.getBoundingClientRect().width >= 130")
        widths = page.locator("#panelContent .hit-level input").evaluate_all(
            "inputs => inputs.map(n => n.getBoundingClientRect().width)"
        )
        assert len(widths) == 8 and min(widths) >= 130 and max(widths) - min(widths) < 1, widths
    finally:
        page.set_viewport_size(viewport)
    set_value(music, 0)
    level(0)
    set_value(music, original)
    reset.tap()
    level(original)
    expect(trim).to_have_value("0")

    normalize = page.get_by_role("switch", name="Normalize music", exact=True)
    source = page.locator('.view-scope[data-key="normalizeMusic"]')
    reading = page.locator("#panelContent .music-level")
    expect(normalize).not_to_be_checked()
    expect(source).to_have_text("Global")
    expect(reading).to_be_hidden()
    set_value(music, 75)
    normalize.tap()
    expect(reading).to_have_text("-13.9 LUFS · +1.2 dB")
    level(86.3824)
    expect(trim).to_have_attribute("aria-valuetext", "0%, total 86.38%")
    set_value(trim, -20)
    level(63.347)
    reset.tap()
    set_value(music, 100)
    level(100)
    expect(reading).to_have_text("-13.9 LUFS · 0.0 dB")
    set_value(music, 0)
    level(0)
    set_value(music, 75)
    source.tap()
    expect(source).to_have_text("This chart")
    normalize.tap()
    expect(reading).to_be_hidden()
    level(75)
    switch(another)
    expect(normalize).to_be_checked()
    expect(source).to_have_text("Global")
    level(86.3824)
    switch(current)
    expect(normalize).not_to_be_checked()
    level(75)
    source.tap()
    expect(normalize).to_be_checked()
    level(86.3824)
    normalize.tap()
    set_value(music, original)
    level(original)
    page.locator("#close").tap()
    print("Verified music normalization, chart trim, hit groups, global mute and a narrow mixer with shared media.")


def chart_panels(page: Page):
    # Same time, different labels. A button rendered from one difficulty must never edit the other.
    result = page.evaluate("""async () => {
        const $ = id => document.getElementById(id);
        const db = await import("./database.mjs");
        const chart = $("chart");
        const start = chart.value;
        const other = start === "basic" ? "advanced" : "basic";
        const select = id => {
            chart.value = id;
            return chart.onchange();
        };
        const entry = (await db.snapshot()).entries.find(e => e.card.format === "adx");
        await db.update(entry, row => {
            row.marks = {
                [other]: [{ position: 25, label: "Original level" }],
                [start]: [{ position: 25, label: "Target level" }],
            };
            row.visual_offsets_ms = { [other]: 32, [start]: -45 };
            return row;
        });
        await select(other);
        const content = $("panelContent");
        $("marks").click();
        const oldRemove = content.querySelector("button.square");
        $("close").click();
        const changing = select(start);
        $("marks").click();
        const results = { waiting: content.textContent, active: Boolean(content.querySelector("button")) };
        await changing;
        results.target = content.textContent;
        results.focus = document.activeElement === $("close");
        await oldRemove.onclick();
        const current = (await db.snapshot()).entries.find(e => e.card.id === entry.card.id);
        results.saved = current.marks[start]?.[0]?.label;
        $("close").click();
        const back = select(other);
        $("audio").click();
        results.mixer = content.textContent;
        await back;
        // Hit group faders follow the chart offset. Address the chart's own labeled control.
        const offset = [...content.querySelectorAll("label.row")]
            .find(label => label.firstElementChild.textContent === "This chart")?.control;
        results.offset = offset?.value;
        results.reading = offset?.getAttribute("aria-valuetext");
        $("close").click();
        await db.update(entry, row => ({ ...row, marks: entry.marks, visual_offsets_ms: entry.visual_offsets_ms }));
        const final = select(start);
        $("marks").click();
        $("close").click();
        $("settings").click();
        await final;
        results.title = $("panelTitle").textContent;
        $("close").click();
        return results;
    }""")
    assert result["waiting"] == result["mixer"] == "Opening chart…" and not result["active"], result
    assert "Target level" in result["target"] and "Original level" not in result["target"], result
    assert result.get("saved") == "Target level" and result["focus"], result
    assert result.get("offset") == "32" and result.get("reading") == "32 milliseconds", result
    assert result["title"] == "Settings", result
    print("Verified chart-specific bookmarks and offsets in dialogs opened during a difficulty change.")


def rapid_difficulties(page: Page):
    # Hold back the library write while the user keeps choosing with the keyboard.
    chart = page.locator("#chart")
    chart.select_option(value="basic")
    preview(page, "ring")
    page.evaluate("""async () => {
        const db = await new Promise((resolve, reject) => {
            const opening = indexedDB.open("urg-local-player");
            opening.onsuccess = () => resolve(opening.result);
            opening.onerror = () => reject(opening.error);
        });
        let waiting = true;
        const tx = db.transaction("records", "readwrite");
        const hold = () => {
            if (waiting) tx.objectStore("records").get("probe").onsuccess = hold;
        };
        hold();
        window.finishVisit = () => { waiting = false; db.close(); };
    }""")
    try:
        chart.focus()
        for _ in range(3):
            page.keyboard.press("ArrowDown")
        expect(chart).to_have_value("master")
        expect(page.locator("#loading")).to_be_visible()
        expect(page.locator("#play")).to_be_disabled()
        expect(page.locator("#seek")).to_be_disabled()
        assert chart.evaluate("""node => {
            const { x, y, width, height } = node.getBoundingClientRect();
            return document.elementFromPoint(x + width / 2, y + height / 2) === node;
        }""")
        page.locator("#stage").press("Space")
        page.keyboard.press("ArrowRight")
        seek = page.locator("#seek")
        box = seek.bounding_box()
        assert box
        page.mouse.click(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
        assert seek.evaluate("node => Math.abs(node.valueAsNumber - Number(node.min)) < 0.01")
        page.locator("#marks").press("Enter")
        expect(page.locator("#panelContent")).to_have_text("Opening chart…")
    finally:
        page.evaluate("() => { finishVisit(); delete window.finishVisit; }")
    preview(page, "ring")
    expect(page.locator("#panelContent button").first).to_have_text("Bookmark this position")
    page.keyboard.press("Escape")
    expect(page.locator("#play")).to_be_enabled()
    expect(page.locator("#seek")).to_be_enabled()
    result = page.evaluate("""async () => {
        const $ = id => document.getElementById(id);
        const db = await import("./database.mjs");
        const current = async () => {
            const { entries } = await db.snapshot();
            const entry = entries.find(e => e.card.format === "adx");
            return [$("chart").value, entry.selected, $("music").paused,
                Math.abs($("seek").valueAsNumber - Number($("seek").min)) < 0.01];
        };
        const select = id => {
            $("chart").value = id;
            return $("chart").onchange();
        };
        const results = [await current()];
        await Promise.all([select("advanced"), select("master")]);
        results.push(await current());
        await Promise.all([$("lines").onclick(), select("remaster")]);
        results.push(await current());
        return results;
    }""")
    assert result == [[key, key, True, True] for key in ("master", "master", "remaster")], result
    preview(page, "ring")
    print("Verified rapid difficulty changes with delayed library writes, keyboard input and a view switch.")


def nightcore_speed(page: Page):
    rate = page.locator("#rate")
    panel = page.locator("#panel")
    nightcore = panel.get_by_label("Nightcore", exact=True)
    pitch = panel.get_by_label("Keep pitch (normal)", exact=True)
    set_rate(page, "1.37")
    page.locator("#audio").tap()
    expect(nightcore).not_to_be_checked()
    nightcore.check()
    expect(rate).to_have_value("2.055")
    expect(pitch).to_be_checked()
    page.locator("#close").tap()
    rate.click()
    expect(rate).to_have_value("1.37")
    rate.press("ArrowUp")
    expect(rate).to_have_value("1.5")
    rate.press("Escape")
    expect(rate).to_have_value("2.055")
    assert rate.evaluate("node => node.scrollWidth <= node.clientWidth + 1")
    for difficulty in ("master", "remaster"):
        page.locator("#chart").select_option(difficulty)
        wait_for_player(page)
        expect(rate).to_have_value("2.055")
        expect(page.locator("#seek")).to_have_value("0")
    seek_music(page, 12)
    play = page.locator("#play")
    play.tap()
    expect(play).to_have_attribute("data-icon", "pause")
    page.wait_for_function("""() => {
        const music = document.getElementById("music");
        return Math.abs(music.playbackRate - 2.055) < 0.001 && !music.preservesPitch && music.currentTime > 12;
    }""")
    page.locator("#audio").tap()
    nightcore.uncheck()
    expect(rate).to_have_value("1.37")
    expect(panel.get_by_label("Keep pitch", exact=True)).to_be_checked()
    page.wait_for_function("""() => {
        const music = document.getElementById("music");
        return Math.abs(music.playbackRate - 1.37) < 0.001 && music.preservesPitch && !music.paused;
    }""")
    expect(play).to_have_attribute("data-icon", "pause")
    page.locator("#close").tap()
    play.tap()
    expect(play).to_have_attribute("data-icon", "play")
    set_rate(page, "1")
    print("Verified Nightcore playback, base-rate editing, difficulty changes and pitch restoration.")


def leave_preview(page: Page):
    seek_music(page, 42)
    play_button = page.locator("#play")
    play_button.tap()
    expect(play_button).to_have_attribute("data-icon", "pause")
    for quick in ("#audio", "#display"):
        page.locator(quick).tap()
        expect(page.locator("#panel")).to_be_visible()
        expect(play_button).to_have_attribute("data-icon", "pause")
        page.locator("#close").tap()
    page.locator("#settings").tap()
    expect(play_button).to_have_attribute("data-icon", "play")
    page.locator("#close").tap()
    expect(play_button).to_have_attribute("data-icon", "play")
    seek_music(page, 42)
    # Hold the pause acknowledgement. Count requests without allowing a stale Play to make sound.
    page.locator("#stage").focus()
    play = page.locator("#play").bounding_box()
    assert play
    page.evaluate("""async () => {
        const { Player } = await import("./player.mjs");
        const { suspend, toggle } = Player.prototype;
        let release;
        const gate = new Promise(resolve => { release = resolve; });
        window.leaving = { attempts: 0, restore() {
            Object.assign(Player.prototype, { suspend, toggle });
            release();
        } };
        Player.prototype.suspend = async function() {
            await suspend.call(this);
            leaving.waiting = true;
            await gate;
        };
        Player.prototype.toggle = () => { ++leaving.attempts; };
        location.hash = "#library";
    }""")
    try:
        page.wait_for_function("() => leaving.waiting")
        page.keyboard.press("Space")
        page.touchscreen.tap(play["x"] + play["width"] / 2, play["y"] + play["height"] / 2)
        assert page.evaluate("() => leaving.attempts") == 0
    finally:
        page.evaluate("() => { leaving.restore(); delete window.leaving; }")
    page.locator("#library").wait_for()
    page.go_back()
    preview(page, "ring")
    expect(page.locator("#seek")).to_have_value("42")
    expect(play_button).to_have_attribute("data-icon", "play")
    page.locator("#stage").focus()
    expect(page.locator("#stage")).to_be_focused()
    print("Verified that leaving the preview blocks playback until the next visit.")


def resume_preview(page: Page):
    # leave_preview played past 42 seconds, then returned to the current (paused) preview.
    chart = page.locator("#chart")
    resume = page.locator("#resume")
    play = page.locator("#play")
    expect(resume).to_be_hidden()
    chart.select_option("master")
    wait_for_player(page)
    expect(resume).to_be_hidden()
    chart.select_option("remaster")
    wait_for_player(page)
    expect(page.locator("#seek")).to_have_value("0")
    expect(play).to_have_attribute("data-icon", "play")
    expect(resume).to_be_visible()
    expect(resume).to_have_text(re.compile(r"Resume \d+:\d\d"))
    assert resume.evaluate("node => node.parentNode.scrollWidth <= node.parentNode.clientWidth + 1")
    # The resume button shares the timeline. Removing it halfway through a drag
    # would resize the slider and cancel the rest of the gesture.
    seek = page.locator("#seek")
    box = seek.bounding_box()
    y = round(box["y"] + box["height"] / 2)
    page.mouse.move(round(box["x"] + box["width"] / 4), y)
    page.mouse.down()
    page.wait_for_function("() => document.getElementById('music').currentTime > 1")
    assert seek.bounding_box() == box
    page.mouse.move(round(box["x"] + box["width"] * 0.75), y)
    page.mouse.up()
    expect(resume).to_be_hidden()
    page.wait_for_function("""() => {
        const range = document.getElementById("seek");
        return Math.abs(range.valueAsNumber / Number(range.max) - 0.75) < 0.025;
    }""")
    seek_music(page, 0)
    expect(resume).to_be_visible()
    resume.tap()
    expect(play).to_have_attribute("data-icon", "pause")
    expect(resume).to_be_hidden()
    page.wait_for_function("() => document.getElementById('seek').valueAsNumber >= 42")
    play.tap()
    expect(play).to_have_attribute("data-icon", "play")
    print("Verified per-difficulty progress, an ordinary open at zero and one-tap resume.")


def view_sections(page: Page):
    """The header links remain reachable at either end of the list and leave the chart alone."""
    at = page.locator("#seek").input_value()
    page.locator("#display").tap()
    panel = page.locator("#panel")
    menu = panel.get_by_role("combobox", name="Jump to section")
    expect(menu).to_be_visible()
    rainbow = panel.get_by_role("switch", name="Ring rainbow")
    scope = panel.locator(".view-scope[data-key='ringFeedback.rainbow']")
    expect(rainbow).not_to_be_checked()
    expect(panel.get_by_role("switch", name="Falling rainbow")).to_have_count(0)
    expect(panel.get_by_role("slider", name="Falling note size")).to_have_count(0)
    scope.tap()
    rainbow.check()
    expect(scope).to_have_text("This chart")
    scope.tap()
    expect(rainbow).not_to_be_checked()
    labels = panel.get_by_role("heading", level=3)
    expect(labels).to_have_text([
        "Playback & speed", "Display & controls", "Ring contacts", "Ring mapping", "Note modifiers", "Judgments",
        "Hit feedback", "Falling mapping",
    ])
    for key, label in [
        ("falling", "Falling mapping"), ("contacts", "Ring contacts"),
        ("feedback", "Hit feedback"), ("playback", "Playback & speed"),
    ]:
        menu.select_option(key)
        heading = panel.get_by_role("heading", name=label, exact=True)
        expect(heading).to_be_focused()
        expect(heading).to_be_in_viewport(ratio=0.95)
        expect(menu).to_be_in_viewport(ratio=0.95)
        expect(menu).to_have_value("")
    assert panel.evaluate("node => node.scrollWidth <= node.clientWidth + 1")
    page.locator("#close").tap()
    expect(page.locator("#seek")).to_have_value(at)
    page.locator("#marks").tap()
    expect(page.locator("#panelSections")).to_be_hidden()
    page.locator("#close").tap()
    print("Verified view section jumps, focus and other panels.")


def chart_override_rollback(page: Page):
    """A previous save can see later, still uncommitted overrides. Check the worker as well as the controls."""
    page.locator("#scroll").tap()
    speed = page.locator("#speedPop .view-scope")
    speed.tap()
    expect(speed).to_have_text("This chart")
    run = """async field => {
        const db = await import("./database.mjs");
        const { Library } = await import("./library.mjs");
        const { Client } = await import("./client.mjs");
        const save = Library.prototype.setOverride;
        const call = Client.prototype.call;
        const put = IDBObjectStore.prototype.put;
        const saves = [], calls = [], applied = [];
        const setting = field === "ring_speed" ? "ringSpeed" : "ringRotation";
        const chart = document.getElementById("chart").value;
        const read = entry => entry.view_overrides?.[chart]?.[field];
        const failed = field === "ring_speed" ? 9 : 2;
        Library.prototype.setOverride = function (...args) {
            const promise = save.apply(this, args);
            if (args[1] === setting) saves.push(promise);
            return promise;
        };
        Client.prototype.call = function (type, args) {
            const request = call.apply(this, arguments);
            if (type === "control" && args.command === "ringSpeeds" && field === "ring_speed") {
                calls.push(request);
                applied.push(args.a);
            } else if (type === "layout" && field === "ring_rotation") {
                calls.push(request);
                applied.push(args.settings.ring.rotation);
            }
            return request;
        };
        IDBObjectStore.prototype.put = function (row) {
            if (this.name === "records" && read(row) === failed) {
                throw new DOMException("Synthetic full disk", "QuotaExceededError");
            }
            return put.apply(this, arguments);
        };
        try {
            const slider = document.querySelector("#speedPop input[type=range]");
            const input = document.getElementById("scroll");
            const rotation = () => document.querySelector(".view-scope[data-key=ringRotation]").parentNode
                .querySelector("select");
            const choose = value => {
                if (field === "ring_speed") {
                    slider.value = value;
                    slider.dispatchEvent(new Event("input"));
                } else {
                    rotation().value = value;
                    return rotation().onchange();
                }
            };
            const actions = [choose(field === "ring_speed" ? 6 : 1), choose(failed)];
            if (field === "ring_rotation") {
                document.getElementById("close").click();
                document.getElementById("display").click();
            }
            const results = await Promise.allSettled(saves);
            await Promise.all(actions);
            const row = (await db.snapshot()).entries.find(entry => entry.card.format === "adx");
            await Promise.all(calls);
            const visible = field === "ring_speed" ? [slider.valueAsNumber, Number(input.value)] :
                [Number(rotation().value)];
            if (field === "ring_speed") {
                // The next draft is already visible when the preceding typed change fails.
                input.focus();
                input.value = failed;
                input.onchange();
                input.value = "7.25";
                input.dispatchEvent(new Event("input"));
                await Promise.allSettled(saves);
                await Promise.all(calls);
                visible.push(input.value, slider.valueAsNumber, slider.getAttribute("aria-valuetext"));
            }
            return [results.map(item => item.reason?.name ?? "OK"), read(row), applied.at(-1), visible];
        } finally {
            IDBObjectStore.prototype.put = put;
            Library.prototype.setOverride = save;
            Client.prototype.call = call;
        }
    }"""
    page.locator("#scroll").tap()
    page.locator("#speedPop input[type=range]").focus()
    first = page.evaluate(run, "ring_speed")
    page.locator("#scroll").press("Escape")
    expect(page.locator("#scroll")).to_have_value("6.00")
    page.locator("#scroll").tap()
    speed.tap()
    expect(speed).to_have_text("Global")
    page.locator("#display").tap()
    rotation = page.locator("#panelContent .view-scope[data-key=ringRotation]")
    rotation.tap()
    expect(rotation).to_have_text("This chart")
    second = page.evaluate(run, "ring_rotation")
    expect(page.locator("#notice")).to_contain_text("Chart setting not saved.")
    page.locator("#notice").tap()
    rotation.tap()
    expect(rotation).to_have_text("Global")
    page.locator("#close").tap()
    outcome = ["OK", "QuotaExceededError"]
    assert first == [outcome, 6, 6, [6, 6, "7.25", 7.25, "7.25"]], first
    assert second == [outcome, 1, 1, [1]], second
    print("Verified speed and rotation after the last of two rapid chart edits could not be saved.")


def chart_view_scopes(page: Page):
    chart = page.locator("#chart")
    content = page.locator("#panelContent")
    speed = content.get_by_role("textbox", name="Falling speed", exact=True)
    touch = content.get_by_role("switch", name="Touches on the line", exact=True)
    speed_scope = content.locator(".view-scope[data-key=scroll]")
    growth = content.get_by_role("textbox", name="Ring note growth", exact=True)
    growth_scope = content.locator(".view-scope[data-key=appearRate]")
    fade = content.get_by_role("textbox", name="Slide fade offset", exact=True)
    fade_scope = content.locator(".view-scope[data-key=slideFadeMs]")
    fade_slider = content.get_by_role("slider", name="Slide fade offset", exact=True)
    touch_scope = content.locator(".view-scope[data-key=touchLine]")
    mirror = content.get_by_role("combobox", name="Ring mirror", exact=True)
    rotation = content.get_by_role("combobox", name="Ring rotation", exact=True)
    all_touch = content.get_by_role("switch", name="All Touch", exact=True)
    all_touch_scope = content.locator(".view-scope[data-key=allTouch]")
    mirror_scope = content.locator(".view-scope[data-key=ringMirror]")
    rotation_scope = content.locator(".view-scope[data-key=ringRotation]")
    spacing = content.get_by_role("combobox", name="Chained Slide arrows", exact=True)
    spacing_scope = content.locator(".view-scope[data-key=slideSpacing]")
    primary = content.get_by_role("combobox", name="Primary ring stat", exact=True)
    primary_scope = content.locator(".view-scope[data-key=ringPrimary]")

    def options():
        page.locator("#display").tap()
        expect(speed_scope).to_be_visible()
        assert content.evaluate("node => node.scrollWidth <= node.clientWidth + 1")

    def change_level(level):
        page.locator("#close").tap()
        chart.select_option(level)
        wait_for_player(page)
        expect(chart).to_have_value(level)
        options()

    expect(chart).to_have_value("remaster")
    expect(chart).to_have_css("color", "rgb(255, 192, 229)")
    options()
    colors = content.get_by_role("switch", name="Ring difficulty color", exact=True)
    color_scope = content.locator(".view-scope[data-key='ringFeedback.difficulty_color']")
    expect(colors).to_be_checked()
    color_scope.tap()
    expect(color_scope).to_have_text("This chart")
    colors.uncheck()
    expect(chart).to_have_css("color", "rgb(255, 255, 255)")
    expect(speed_scope).to_have_text("Global")
    expect(speed).to_have_value("1.00")
    speed_scope.tap()
    expect(speed_scope).to_have_text("This chart")
    speed.fill("1.25")
    speed.press("Enter")
    expect(growth).to_have_value("0.265")
    expect(fade).to_have_value("0")
    expect(fade_slider).to_have_attribute("aria-description", re.compile("earlier.*later"))
    expect(fade_scope.locator("..")).to_contain_text("(ms)")
    growth_scope.tap()
    expect(growth_scope).to_have_text("This chart")
    growth.fill("0,344")
    growth.press("ArrowUp")
    expect(growth).to_have_value("0.345")
    fade_scope.tap()
    expect(fade_scope).to_have_text("This chart")
    fade.fill("-150")
    fade.press("Enter")
    expect(fade_slider).to_have_attribute("aria-valuetext", "-150 ms")
    fade.press("ArrowUp")
    expect(fade).to_have_value("-149")
    expect(spacing).to_have_value("classic")
    spacing_scope.tap()
    expect(spacing_scope).to_have_text("This chart")
    spacing.select_option("arc_fill")
    primary_scope.tap()
    primary.select_option("dx_rank")
    expect(page.locator("#scoreLabel")).to_have_text("DX 5 STARS")
    touch_scope.tap()
    expect(touch_scope).to_have_text("This chart")
    touch.check()
    all_touch_scope.tap()
    all_touch.check()
    mirror_scope.tap()
    mirror.select_option("horizontal")
    rotation_scope.tap()
    rotation.select_option("-2")
    expect(mirror_scope).to_have_text("This chart")
    expect(rotation_scope).to_have_text("This chart")
    change_level("master")
    expect(growth).to_have_value("0.265")
    expect(fade).to_have_value("0")
    expect(colors).to_be_checked()
    expect(chart).to_have_css("color", "rgb(214, 174, 255)")
    expect(primary).to_have_value("achievement")
    expect(page.locator("#scoreLabel")).to_have_text("Achievement")
    expect(spacing).to_have_value("classic")
    expect(all_touch).not_to_be_checked()
    expect(mirror).to_have_value("off")
    expect(rotation).to_have_value("0")
    expect(speed_scope).to_have_text("Global")
    expect(speed).to_have_value("1.00")
    expect(touch).not_to_be_checked()
    change_level("remaster")
    expect(growth).to_have_value("0.345")
    expect(fade).to_have_value("-149")
    fade_slider.press("Home")
    expect(fade).to_have_value("-5000")
    fade_slider.press("End")
    expect(fade).to_have_value("5000")
    fade_scope.tap()
    expect(fade).to_have_value("0")
    expect(growth).to_have_value("0.345")
    growth_scope.tap()
    expect(growth).to_have_value("0.265")
    expect(colors).not_to_be_checked()
    expect(chart).to_have_css("color", "rgb(255, 255, 255)")
    color_scope.tap()
    expect(colors).to_be_checked()
    expect(chart).to_have_css("color", "rgb(255, 192, 229)")
    expect(primary).to_have_value("dx_rank")
    primary_scope.tap()
    expect(primary).to_have_value("achievement")
    expect(spacing).to_have_value("arc_fill")
    spacing.select_option("continuous")
    expect(spacing).to_have_value("continuous")
    spacing_scope.tap()
    expect(spacing).to_have_value("classic")
    expect(all_touch).to_be_checked()
    all_touch_scope.tap()
    expect(all_touch).not_to_be_checked()
    expect(mirror).to_have_value("horizontal")
    expect(rotation).to_have_value("-2")
    mirror_scope.tap()
    expect(mirror).to_have_value("off")
    expect(rotation).to_have_value("-2")
    rotation_scope.tap()
    expect(rotation).to_have_value("0")
    expect(speed).to_have_value("1.25")
    expect(touch).to_be_checked()
    page.locator("#close").tap()
    page.locator("#lines").tap()
    expect(page.locator("#lines")).to_have_attribute("aria-pressed", "true")
    options()
    expect(primary).to_have_count(0)
    follow = content.get_by_role("switch", name="Use ring stats", exact=True)
    follow_scope = content.locator(".view-scope[data-key='lineFeedback.follow_ring']")
    accuracy = content.get_by_role("switch", name="Live accuracy", exact=True)
    expect(follow).not_to_be_checked()
    expect(accuracy).to_be_visible()
    expect(page.locator("#scoreLabel")).to_have_text("Score")
    follow_scope.tap()
    expect(follow_scope).to_have_text("This chart")
    follow.check()
    expect(primary).to_have_value("achievement")
    expect(page.locator("#scoreLabel")).to_have_text("Achievement")
    expect(page.locator("#scoreUnit")).to_have_text("%")
    expect(accuracy).to_have_count(0)
    primary_scope.tap()
    expect(primary_scope).to_have_text("This chart")
    primary.select_option("ss_border")
    expect(page.locator("#score")).to_have_text("2.0000%")
    primary_scope.tap()
    expect(primary).to_have_value("achievement")
    follow_scope.tap()
    expect(follow).not_to_be_checked()
    expect(primary).to_have_count(0)
    expect(accuracy).to_be_visible()
    expect(page.locator("#scoreLabel")).to_have_text("Score")
    expect(page.locator("#scoreUnit")).to_be_empty()
    expect(content.get_by_role("heading", name="Ring contacts")).to_have_count(0)
    expect(page.locator("#panel option[value='contacts']")).to_have_count(0)
    expect(content.get_by_role("switch", name="Line numbers", exact=True)).not_to_be_checked()
    boundaries = content.get_by_role("switch", name="Eight-lane dividers", exact=True)
    highlight = content.get_by_role("switch", name="Lane highlights", exact=True)
    lane_scope = content.locator(".view-scope[data-key='lineFeedback.lane_highlight']")
    expect(boundaries).to_be_checked()
    expect(highlight).not_to_be_checked()
    lane_scope.tap()
    expect(lane_scope).to_have_text("This chart")
    highlight.check()
    boundaries.uncheck()
    expect(highlight).to_be_checked()
    page.locator("#close").tap()
    options()
    expect(boundaries).not_to_be_checked()
    expect(highlight).to_be_checked()
    boundaries.check()
    lane_scope.tap()
    expect(highlight).not_to_be_checked()
    page.locator("#close").tap()
    chip = page.locator("#scroll")
    expect(chip).to_have_value("1.25")
    chip.tap()
    expect(page.locator("#speedPop .view-scope")).to_have_text("This chart")
    chip.fill("1.50")
    chip.press("Enter")
    page.locator("#ring").tap()
    expect(page.locator("#ring")).to_have_attribute("aria-pressed", "true")
    options()
    expect(speed).to_have_value("1.50")
    speed_scope.tap()
    expect(speed_scope).to_have_text("Global")
    expect(speed).to_have_value("1.00")
    expect(touch).to_be_checked()
    touch_scope.tap()
    expect(touch_scope).to_have_text("Global")
    expect(touch).not_to_be_checked()
    page.locator("#close").tap()
    print("Verified independent view settings, the speed shortcut and restoring one field at a time.")


def slide_preview_modes(page: Page):
    """Use the short gap between the start and the end of Unary's first Break fan."""
    seek = page.locator("#seek")
    saved = float(seek.input_value())
    seek_music(page, 68.25)
    page.locator("#lines").tap()
    expect(page.locator("#mapped")).to_be_visible()
    combo = page.locator("#combo")
    expect(combo).to_have_text("441")
    panel = page.locator("#panelContent")
    page.locator("#display").tap()
    style = panel.get_by_role("combobox", name="Slide → Falling")
    path = panel.get_by_role("combobox", name="Replace path")
    drag = panel.get_by_role("combobox", name="Replace part")
    scope = panel.locator(".view-scope[data-key=pathFlick]")
    breaks = panel.get_by_role("switch", name="Falling Break to Flick", exact=True)
    break_scope = panel.locator(".view-scope[data-key=breakFlick]")
    expect(style).to_have_value("track")
    expect(path).to_have_value("none")
    expect(drag).to_have_count(0)
    expect(breaks).not_to_be_checked()
    break_scope.tap()
    breaks.check()
    expect(break_scope).to_have_text("This chart")
    # A Break changes the head's sound. Only replacing the path start adds an early judgment.
    expect(combo).to_have_text("441")
    scope.tap()
    expect(scope).to_have_text("This chart")
    path.select_option("start")
    expect(combo).to_have_text("442")
    break_scope.tap()
    expect(breaks).not_to_be_checked()
    expect(combo).to_have_text("442")
    expect(seek).to_have_value("68.25")
    style.select_option("independent")
    expect(drag).to_have_value("none")
    expect(path).to_have_count(0)
    expect(combo).not_to_have_text("442")
    count = combo.text_content()
    drag.select_option("head")
    expect(drag).to_have_value("head")
    style.select_option("original")
    expect(combo).to_have_text("441")
    expect(drag).to_have_count(0)
    expect(path).to_have_count(0)
    style.select_option("floating")
    expect(path).to_have_value("start")
    expect(scope).to_have_text("This chart")
    expect(combo).to_have_text("442")
    path.select_option("end")
    expect(combo).to_have_text("441")
    scope.tap()
    expect(scope).to_have_text("Global")
    expect(path).to_have_value("none")
    style.select_option("independent")
    expect(drag).to_have_value("head")
    expect(combo).to_have_text(count)
    drag.select_option("none")
    style.select_option("track")
    expect(path).to_have_value("none")
    expect(combo).to_have_text("441")
    expect(seek).to_have_value("68.25")
    assert panel.evaluate("node => node.scrollWidth <= node.clientWidth + 1")
    page.locator("#close").tap()
    page.locator("#ring").tap()
    expect(page.locator("#mapped")).to_be_hidden()
    seek_music(page, saved)
    print("Verified independent slide modes, Flick choices, chart overrides and fan timing.")


def grade_modes(page: Page):
    """The four alternating taps update their own keys while the settings panel stays open."""
    saved = float(page.locator("#seek").input_value())
    seek_music(page, 28.21)
    combo = page.locator("#combo")
    expect(combo).to_have_text("152")
    score = page.locator("#score").text_content()
    labels = page.locator("#labels .impact-grade")
    expect(labels.filter(has_text="PERFECT")).not_to_have_count(0)
    edge = labels.first.evaluate("""element => {
        const style = getComputedStyle(element);
        return [style.paintOrder, parseFloat(style.webkitTextStrokeWidth), style.webkitTextStrokeColor];
    }""")
    assert edge[0].startswith("stroke") and edge[1] >= 2 and edge[2] == "rgb(16, 14, 38)", edge
    active = labels.evaluate_all("""labels => labels.filter(label => Number(label.style.opacity) > 0.5)
        .map(label => [label.textContent, label.getBoundingClientRect().x])""")
    assert len(active) == 2 and active[0][1] != active[1][1], active
    expect(page.locator("#grade")).to_be_hidden()
    panel = page.locator("#panelContent")
    page.locator("#display").tap()
    ring = panel.get_by_role("combobox", name="Ring judgments", exact=True)
    scope = panel.locator(".view-scope[data-key=ringGrade]")
    expect(ring).to_have_value("hit")
    key = panel.get_by_role("combobox", name="Key grades", exact=True)
    key_scope = panel.locator(".view-scope[data-key=noteFilter]")
    expect(key).to_have_value("all")
    expect(panel.get_by_role("combobox", name="Fast / Late", exact=True)).to_have_value("off")
    expect(panel.get_by_role("combobox", name="Break Fast / Late", exact=True)).to_have_value("off")
    key_scope.tap()
    expect(key_scope).to_have_text("This chart")
    key.select_option("below_cp")
    expect(labels).to_have_count(0)
    expect(combo).to_have_text("152")
    expect(page.locator("#score")).to_have_text(score)
    expect(panel.get_by_role("combobox", name="Touch grades", exact=True)).to_have_value("all")
    key_scope.tap()
    expect(key).to_have_value("all")
    expect(labels).not_to_have_count(0)
    distance = panel.get_by_role("slider", name="Key distance", exact=True)
    local = panel.locator(".view-scope[data-key=outerDistance]")
    expect(distance).to_have_value("100")
    local.tap()
    expect(local).to_have_text("This chart")
    distance.press("End")
    distance.press("Home")
    expect(distance).to_have_value("0")
    expect(labels).to_have_count(0)
    expect(combo).to_have_text("152")
    expect(panel.get_by_role("slider", name="Touch distance", exact=True)).to_have_value("100")
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(distance).to_have_value("0")
    local.tap()
    expect(local).to_have_text("Global")
    expect(distance).to_have_value("100")
    expect(distance).to_have_attribute("aria-valuetext", "100%")
    expect(labels).not_to_have_count(0)
    time_control = panel.get_by_role("slider", name="Ring hit time", exact=True)
    hit_scope = panel.locator('.view-scope[data-key="ringFeedback.hit_duration"]')
    expect(time_control).to_have_attribute("aria-valuetext", "100% · 340 milliseconds")
    hit_scope.tap()
    expect(hit_scope).to_have_text("This chart")
    time_control.press("Home")
    expect(time_control).to_have_attribute("aria-valuetext", "25% · 85 milliseconds")
    particles = panel.get_by_role("switch", name="Ring particles", exact=True)
    expect(particles).to_be_checked()
    particles.tap()
    expect(particles).not_to_be_checked()
    opacity = panel.get_by_role("slider", name="Ring label opacity", exact=True)
    opacity.press("Home")
    expect(labels).to_have_count(0)
    expect(combo).to_have_text("152")
    expect(page.locator("#score")).to_have_text(score)
    opacity.press("End")
    expect(labels).not_to_have_count(0)
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(time_control).to_have_value("25")
    expect(particles).not_to_be_checked()
    particles.tap()
    hit_scope.tap()
    expect(time_control).to_have_value("100")
    assert panel.evaluate("node => node.scrollWidth <= node.clientWidth + 1")
    scope.tap()
    expect(scope).to_have_text("This chart")
    ring.select_option("hidden")
    expect(labels).to_have_count(0)
    expect(combo).to_have_text("152")
    expect(page.locator("#score")).to_have_text(score)
    scope.tap()
    expect(ring).to_have_value("hit")
    expect(labels).not_to_have_count(0)
    page.locator("#close").tap()
    page.locator("#lines").tap()
    expect(page.locator("#mapped")).to_be_visible()
    expect(labels).to_have_count(0)
    page.locator("#display").tap()
    falling = panel.get_by_role("combobox", name="Falling judgments", exact=True)
    expect(falling).to_have_value("hidden")
    expect(time_control).to_have_count(0)
    line_time = panel.get_by_role("slider", name="Line hit time", exact=True)
    expect(line_time).to_have_attribute("aria-valuetext", "100% · 500 milliseconds")
    expect(panel.get_by_role("switch", name="Line particles", exact=True)).to_be_checked()
    falling.select_option("hit")
    expect(labels).not_to_have_count(0)
    band = panel.get_by_role("combobox", name="Falling grades", exact=True)
    expect(band.locator("option[value=below_cp]")).to_have_count(0)
    band.select_option("below_perfect")
    expect(labels).to_have_count(0)
    band.select_option("all")
    expect(labels).not_to_have_count(0)
    falling.select_option("hidden")
    expect(labels).to_have_count(0)
    page.locator("#close").tap()
    page.locator("#ring").tap()
    expect(page.locator("#mapped")).to_be_hidden()
    expect(labels).not_to_have_count(0)
    seek_music(page, saved)
    print("Verified independent ring and falling judgments, scoped overrides and unchanged combo and score.")


def interface_feedback(page: Page):
    """A paused preview can show hints, animate its layout and return to the same frame."""
    play = page.locator("#play")
    hint = page.locator("#controlHint")
    seek = page.locator("#seek").input_value()
    play.hover()
    expect(hint).to_have_text("Play · Space")
    expect(play).to_have_attribute("aria-describedby", "controlHint")
    assert hint.evaluate("""tip => {
        const r = tip.getBoundingClientRect();
        const p = document.getElementById("play").getBoundingClientRect();
        return r.left >= 0 && r.right <= innerWidth && (r.bottom <= p.top || r.top >= p.bottom);
    }""")
    page.mouse.move(1, 1)
    expect(hint).to_have_count(0)
    expect(play).not_to_have_attribute("aria-describedby", "controlHint")
    page.locator("#back").focus()
    page.keyboard.press("Tab")
    expect(play).to_be_focused()
    expect(hint).to_have_text("Play · Space")
    page.keyboard.press("Escape")
    expect(hint).to_have_count(0)
    page.locator("#audio").hover()
    expect(hint).to_have_text("Mixer & sync · M")
    page.locator("#audio").tap()
    expect(hint).to_have_count(0)
    size = page.viewport_size
    for width, height in [(390, 844), (320, 568)]:
        page.set_viewport_size({"width": width, "height": height})
        page.wait_for_function("""() => {
            const field = document.getElementById("playfield").getBoundingClientRect();
            const panel = document.getElementById("panel").getBoundingClientRect();
            return field.height >= 160 && field.bottom + 10 <= panel.top;
        }""", timeout=4000)
    # Rotating with the panel open releases the bottom reservation and allocates only a side strip.
    page.set_viewport_size({"width": 1280, "height": 800})
    page.wait_for_function("""() => {
        const field = document.getElementById("playfield").getBoundingClientRect();
        const panel = document.getElementById("panel").getBoundingClientRect();
        const stage = document.getElementById("stage").getBoundingClientRect();
        return field.right + 10 <= panel.left && stage.bottom - field.bottom < 3;
    }""", timeout=4000)
    page.locator("#close").tap()
    page.set_viewport_size(size)
    page.locator("#speedChip").hover()
    expect(hint).to_contain_text("Note speed · S · Global")
    page.locator("#settings").tap()
    reduce_motion = page.get_by_role("switch", name="Reduce interface motion")
    expect(reduce_motion).not_to_be_checked()
    reduce_motion.check()
    expect(page.locator("html")).to_have_class(re.compile("reduce-motion"))
    assert play.evaluate("button => getComputedStyle(button).transitionDuration") == "0s"
    page.locator("#close").tap()
    page.set_viewport_size({"width": 1280, "height": 800})
    field = page.locator("#playfield")
    whole = field.bounding_box()
    page.locator("#display").tap()
    card = page.locator("#panel").bounding_box()
    scope = page.locator("#panelContent .view-scope[data-key=ringSpeed]")
    scope.hover()
    expect(hint).to_have_text("Save separately for this difficulty")
    assert scope.evaluate("""node => {
        const rect = node.closest(".scope-label").getBoundingClientRect();
        const tip = document.getElementById("controlHint").getBoundingClientRect();
        return tip.bottom <= rect.top || tip.top >= rect.bottom;
    }""")
    beside = field.bounding_box()
    assert beside["x"] + beside["width"] <= card["x"], (beside, card)
    page.locator("#close").tap()
    page.locator("#settings").tap()
    reduce_motion.uncheck()
    page.locator("#close").tap()
    page.locator("#display").tap()
    page.wait_for_function("""() => {
        const field = document.getElementById("playfield").getBoundingClientRect();
        return field.right <= document.getElementById("panel").getBoundingClientRect().left;
    }""")
    page.locator("#close").tap()
    page.wait_for_function("width => document.getElementById('playfield').getBoundingClientRect().width === width",
                           arg=whole["width"])
    expect(page.locator("#seek")).to_have_value(seek)
    page.set_viewport_size(size)
    print("Verified mouse and keyboard hints, reduced motion and the paused chart beside quick panels.")


def input_markers(page: Page):
    """Input markers track actual contacts while paused, without changing the song or triggering a judgment."""
    score = page.locator("#score").inner_text()
    at = page.locator("#seek").input_value()
    page.locator("#display").tap()
    toggle = page.get_by_role("switch", name="Input markers", exact=True)
    expect(toggle).not_to_be_checked()
    toggle.check()
    page.locator("#close").tap()
    layer = page.locator("#inputMarkers")
    marks = layer.locator("span")
    expect(marks).to_have_count(0)
    result = layer.evaluate("""layer => {
        const stage = document.getElementById("stage");
        const {left, top, width, height} = layer.getBoundingClientRect();
        const x = left + width / 2, y = top + height / 2;
        const send = (type, id, offset, node = stage) => node.dispatchEvent(new PointerEvent(type, {
            pointerType: "touch", bubbles: true, pointerId: id, clientX: x + offset, clientY: y, button: 0,
        }));
        const positions = () => [...layer.children].filter(m => !m.hidden).map(m => {
            const r = m.getBoundingClientRect();
            return Math.round(r.left + r.width / 2 - x);
        });
        send("pointerdown", 7, -50);
        send("pointerdown", 9, 50);
        send("pointerdown", 8, 0, document.getElementById("favorite"));
        const first = positions();
        send("pointermove", 7, -25);
        send("pointermove", 9, width);
        const second = positions();
        send("pointermove", 9, 32);
        send("pointercancel", 7, -25);
        const third = positions();
        send("pointerup", 9, 32);
        return [first, second, third, positions()];
    }""")
    for actual, expected in zip(result, [[-50, 50], [-25], [32], []], strict=True):
        assert len(actual) == len(expected) and all(abs(x - y) <= 1 for x, y in zip(actual, expected)), result
    box = layer.bounding_box()
    page.mouse.move(box["x"] + box["width"] / 2, box["y"] + box["height"] * 0.55)
    page.mouse.down()
    expect(marks).to_have_count(1)
    page.evaluate("window.dispatchEvent(new Event('blur'))")
    expect(marks).to_have_count(0)
    page.mouse.up()
    expect(page.locator("#score")).to_have_text(score)
    expect(page.locator("#seek")).to_have_value(at)
    page.locator("#display").tap()
    expect(toggle).to_be_checked()
    toggle.uncheck()
    page.locator("#close").tap()
    print("Verified live markers follow separate contacts, ignore controls and clear on interruption.")


def double_pause(page: Page):
    """The optional pointer guard never delays a keyboard or navigation pause."""
    play = page.locator("#play")
    music = page.locator("#music")
    muted = music.evaluate("node => node.muted")
    original = page.locator("#seek").input_value()
    music.evaluate("node => node.muted = true")
    page.locator("#display").tap()
    option = page.get_by_role("switch", name="Double-tap to pause")
    expect(option).not_to_be_checked()
    option.check()
    page.locator("#close").tap()
    play.tap()
    expect(play).to_have_attribute("data-icon", "pause")
    # Observe a real tap during its dispatch, even when a slow runner takes longer than the prompt to return.
    play.evaluate("""node => node.addEventListener("click", () => {
        node.promptSeen = node.dataset.confirm;
    }, { once: true })""")
    play.tap()
    assert play.evaluate("node => node.promptSeen") == "Press again to pause"
    expect(play).to_have_attribute("data-icon", "pause")
    play.focus()
    # The focused Play button must act on keydown even when a browser drops its native click after touch.
    page.keyboard.down("Space")
    try:
        expect(play).to_have_attribute("data-icon", "play")
        page.keyboard.down("Space")
    finally:
        page.keyboard.up("Space")
    expect(play).to_have_attribute("data-icon", "play")
    play.tap()
    expect(play).to_have_attribute("data-icon", "pause")
    # Coalesce clicks into one task to remove automation latency from the 700 ms user interval.
    assert play.evaluate("""node => {
        const click = () => node.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
        click();
        const prompt = node.dataset.confirm;
        click();
        return prompt && !node.dataset.confirm;
    }""")
    expect(play).to_have_attribute("data-icon", "play")
    play.tap()
    expect(play).to_have_attribute("data-icon", "pause")
    page.locator("#settings").tap()
    expect(play).to_have_attribute("data-icon", "play")
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(option).to_be_checked()
    option.uncheck()
    page.locator("#close").tap()
    music.evaluate("(node, value) => node.muted = value", muted)
    seek_music(page, float(original))
    print("Verified pointer pause confirmation, single-key pause and immediate pause when leaving the player.")


def frame_monitor(page: Page):
    def setting(enabled):
        page.locator("#display").tap()
        hide = page.get_by_role("switch", name="Hide controls during playback")
        if enabled:
            expect(hide).not_to_be_checked()
        hide.set_checked(enabled)
        page.locator("#close").tap()
        page.locator("#settings").tap()
        toggle = page.get_by_role("switch", name="Performance monitor")
        toggle.set_checked(enabled)
        page.locator("#close").tap()

    output = page.locator("#performance")
    rate = page.locator("#frameRate")
    expect(output).to_be_hidden()
    setting(True)
    expect(rate).to_have_text("Paused")
    muted = page.locator("#music").evaluate("node => node.muted")
    page.locator("#music").evaluate("node => node.muted = true")
    # A browser may round two real submission timestamps to the same value. A hidden
    # graph is correct only when the meter was actually fed such a pair (D859).
    output.evaluate("""node => {
        const send = Worker.prototype.postMessage;
        let previous;
        node.stopClockCheck = () => { Worker.prototype.postMessage = send; };
        Worker.prototype.postMessage = function(message, ...args) {
            const result = send.call(this, message, ...args);
            if (message.type === "draw" && message.frame) {
                const at = message.frame[0];
                if (at === previous) node.equalTimes = true;
                previous = at;
            }
            return result;
        };
    }""")
    page.locator("#play").tap()
    page.evaluate("() => document.activeElement?.blur()")
    expect(rate).to_have_text(re.compile(r"\d+\.\d FPS"))
    expect(page.locator("#frameAverage")).to_contain_text("1% Low")
    work = page.locator("#frameWork")
    expect(work).to_contain_text(re.compile(r"Stutters|Limited timer precision"))
    clock = output.evaluate("""node => ({
        repeated: !!node.equalTimes,
        work: document.getElementById("frameWork").textContent,
        visible: document.getElementById("frameCurve").getBoundingClientRect().width > 0,
    })""")
    if clock["work"] == "Limited timer precision":
        assert clock["repeated"] and not clock["visible"], clock
        expect(page.locator("#frameAverage")).to_contain_text("1% Low —")
    else:
        assert clock["visible"], clock
    page.locator("#player.quiet").wait_for()
    expect(output).to_be_visible()
    expect(page.locator("#fullscreen")).to_be_hidden()
    geometry = page.locator("#frameGeometry")
    audio = page.locator("#frameAudio")
    expect(geometry).to_be_hidden()
    expect(audio).to_be_hidden()
    check_ring_overlays(page)
    # Hold a request at the current size, then supersede it with a layout command
    # before its Worker response. The last submitted frame still needs a fence.
    canvas = page.locator("#graphics canvas")
    fenced = canvas.evaluate("""node => {
        const gl = node.getContext("webgl2");
        if (!gl) return false;
        const send = Worker.prototype.postMessage;
        Worker.prototype.postMessage = function(message, ...rest) {
            if (message.type !== "draw" || message.size[0] !== node.width || message.size[1] !== node.height) {
                return send.call(this, message, ...rest);
            }
            Worker.prototype.postMessage = send;
            node.resumeDraw = () => send.call(this, message, ...rest);
        };
        return true;
    }""")
    if fenced:
        page.wait_for_function("() => Boolean(document.querySelector('#graphics canvas').resumeDraw)")
    page.set_viewport_size({"width": 1280, "height": 720})
    if fenced:
        canvas.evaluate("""node => {
            const gl = node.getContext("webgl2");
            const wait = gl.clientWaitSync;
            gl.clientWaitSync = (sync, flags, timeout) => {
                gl.clientWaitSync = wait;
                node.resizePoll = [flags, timeout];
                return gl.TIMEOUT_EXPIRED;
            };
            node.resumeDraw();
            delete node.resumeDraw;
            document.getElementById("ring").click();
        }""")
    expect(geometry).to_be_visible()
    expect(audio).to_be_visible()
    expect(page.locator("#frameBuffer")).to_have_text(re.compile(r"\d+\.\d s"))
    # The media file can be buffered while muted. There is no audible music clock.
    expect(page.locator("#frameLead")).to_have_text("—")
    expect(page.locator("#frameMemory")).to_have_text(re.compile(r"\d+\.\d+ (?:MiB|GiB)"))
    graphics = page.locator("#frameGraphics")
    worker = page.locator("#frameWorker")
    gpu = page.locator("#frameGpu")
    duration = re.compile(r"(?:<0\.01|\d+\.\d{2}) ms")
    expect(worker).to_be_visible()
    # Even when submission intervals are distinct, an individual very fast Worker
    # task can round to zero. Wait for a measurable task or a confirmed coarse session.
    worker_clock = page.wait_for_function("""() => {
        const elapsed = document.getElementById("frameWorker").textContent;
        const work = document.getElementById("frameWork").textContent;
        const repeated = !!document.getElementById("performance").equalTimes;
        if (work === "Limited timer precision" || (elapsed && elapsed !== "—")) {
            return { elapsed, work, repeated };
        }
    }""").json_value()
    if worker_clock["work"] == "Limited timer precision":
        assert worker_clock["repeated"] and worker_clock["elapsed"] == "—", worker_clock
    else:
        assert duration.fullmatch(worker_clock["elapsed"]), worker_clock
    expect(gpu).to_be_visible()
    expect(geometry).to_have_text(re.compile(r"Notes \d+\s+(Draws \d+\s+Vertices|Paths) \d+"))
    if fenced:
        page.wait_for_function("""() => {
            const box = document.getElementById("graphics");
            const node = box.querySelector("canvas");
            const ratio = Math.min(devicePixelRatio, 2);
            return node.resizePoll && node.width === Math.round(box.clientWidth * ratio)
                && node.height === Math.round(box.clientHeight * ratio);
        }""")
        assert canvas.evaluate("node => node.resizePoll") == [0, 0]
        expect(page.locator("#frameCopy")).to_have_text("Blits 1")
        expect(graphics).to_have_text(re.compile(r"\d+\.\d+ (?:KiB|MiB)"))
        has_timer = page.locator("#graphics canvas").evaluate("""node => {
            const gl = node.getContext("webgl2");
            const ext = gl.getExtension("EXT_disjoint_timer_query_webgl2");
            return Boolean(ext && gl.getQuery(ext.TIME_ELAPSED_EXT, ext.QUERY_COUNTER_BITS_EXT));
        }""")
        if has_timer:
            expect(gpu).to_have_text(duration)
        else:
            expect(gpu).to_have_text("—")
    else:
        expect(geometry).to_contain_text("Paths")
        expect(graphics).to_have_text("—")
        expect(gpu).to_have_text("—")
    page.set_viewport_size({"width": 960, "height": 1160})
    expect(audio).to_be_visible()
    check_ring_overlays(page)
    page.set_viewport_size({"width": 960, "height": 620})
    expect(page.locator("#frameBuffer")).to_be_visible()
    expect(page.locator("#frameMemory")).to_be_hidden()
    expect(graphics).to_be_hidden()
    page.set_viewport_size({"width": 960, "height": 680})
    expect(page.locator("#frameMemory")).to_be_visible()
    expect(graphics).to_be_visible()
    expect(worker).to_be_hidden()
    expect(gpu).to_be_hidden()
    page.set_viewport_size({"width": 900, "height": 280})
    expect(geometry).to_be_hidden()
    expect(audio).to_be_hidden()
    assert output.evaluate("node => node.scrollWidth <= node.clientWidth + 1")
    page.set_viewport_size({"width": 844, "height": 390})
    page.keyboard.press("Space")
    expect(rate).to_have_text("Paused")
    assert audio.evaluate("node => node.hidden")
    expect(page.locator("#frameAverage")).to_be_empty()
    expect(geometry).to_be_empty()
    expect(page.locator("#frameCurve")).to_be_hidden()
    page.locator("#music").evaluate("(node, muted) => node.muted = muted", muted)
    output.evaluate("node => { node.stopClockCheck(); delete node.stopClockCheck; delete node.equalTimes; }")
    setting(False)
    expect(output).to_be_hidden()
    assert audio.evaluate("node => node.hidden")
    print("Verified frame timing, resizing, control auto-hide, pause and opt-out in the offline player.")


def falling_to_ring_choices(page: Page):
    """Use the actual offline worker. Changing how Drags are grouped must change the playable count."""
    original = page.locator("#seek").input_value()
    page.locator("#ring").tap()
    expect(page.locator("#mapped")).to_be_visible()
    page.locator("#seek").press("End")
    combo = page.locator("#combo")
    expect(combo).to_have_text(re.compile("[1-9][0-9]+"))
    before = int(combo.text_content())
    end = page.locator("#seek").input_value()
    panel = page.locator("#panelContent")
    drags = panel.get_by_role("combobox", name="Drag → Ring")
    flicks = panel.get_by_role("combobox", name="Flick → Ring")
    lanes = panel.get_by_role("combobox", name="Ring keys")
    scope = panel.locator(".view-scope[data-key=ringDrags]")
    page.locator("#display").tap()
    expect(drags).to_have_value("slide")
    expect(flicks).to_have_value("break_ex")
    expect(lanes).to_have_value("screen")
    scope.tap()
    expect(scope).to_have_text("This chart")
    drags.select_option("tap")
    page.wait_for_function("n => Number(document.getElementById('combo').textContent) > n", arg=before)
    expect(page.locator("#seek")).to_have_value(end)
    expect(panel.locator(".view-scope[data-key=ringFlicks]")).to_have_text("Global")
    for choice in ("key", "line"):
        drags.select_option(choice)
        expect(drags).to_have_value(choice)
        flicks.select_option(choice)
        expect(flicks).to_have_value(choice)
        expect(combo).to_have_text("1024")
        expect(page.locator("#seek")).to_have_value(end)
    button(page, "Play skins").tap()
    expect(page.locator("#skinScope")).to_contain_text("Flick · Multi · 46")
    button(page, "Back").tap()
    expect(drags).to_have_value("line")
    drags.select_option("tap")
    flicks.select_option("break_ex")
    expect(flicks).to_have_value("break_ex")
    page.locator("#close").tap()
    page.locator("#lines").tap()
    expect(page.locator("#mapped")).to_be_hidden()
    page.locator("#ring").tap()
    expect(page.locator("#mapped")).to_be_visible()
    page.locator("#display").tap()
    expect(drags).to_have_value("tap")
    scope.tap()
    expect(scope).to_have_text("Global")
    expect(drags).to_have_value("slide")
    expect(combo).to_have_text(str(before))
    page.locator("#close").tap()
    page.locator("#lines").tap()
    expect(page.locator("#mapped")).to_be_hidden()
    page.locator("#start").tap()
    expect(page.locator("#seek")).to_have_value(original)
    print("Verified preserved ring mapping choices, independent Drags, restored grouping and original layout.")


def links(page: Page, url: str):
    # Navigate within one document. The history entry must retain the sample link on reload/Back.
    expect(page).to_have_url(url + "#unary-adx")
    page.goto(url + "#unary-pez")
    expect(page.locator("#chart")).to_have_value("chart")
    preview(page, "lines")
    expect(page).to_have_url(url + "#unary-pez")
    falling_to_ring_choices(page)
    page.go_back()
    expect(page.locator("#chart")).to_have_value("remaster")
    preview(page, "ring")
    expect(page).to_have_url(url + "#unary-adx")
    # Preserve the last observable progress even if a browser process stops responding
    # during a cold reload. Only record UI flags and media state, never source URLs.
    progress = []
    page.expose_function("previewCheckpoint", lambda values: progress.append(values))
    page.add_init_script("""
        // The media element can refuse Ogg on this reload even when Web Audio
        // decodes it. Keep the original Blob for the independent range check.
        const create = URL.createObjectURL;
        URL.createObjectURL = function(blob) {
            if (blob.type === "audio/ogg") {
                window.sampleOgg = blob;
                URL.createObjectURL = create;
            }
            return create.call(URL, blob);
        };
        document.addEventListener("DOMContentLoaded", () => {
            const node = id => document.getElementById(id);
            const track = node("music");
            if (!track) return;
            const record = event => window.previewCheckpoint([
                event.type, node("loading").hidden, node("player").hidden, node("open").disabled,
                track.readyState, track.networkState, track.error?.code ?? 0, track.preload,
            ]);
            record({type: "document"});
            const observer = new MutationObserver(() => record({type: "ui"}));
            for (const id of ["open", "player", "loading"]) {
                observer.observe(node(id), { attributeFilter: ["hidden", "disabled"] });
            }
            for (const event of ["loadstart", "error", "loadedmetadata", "stalled"]) {
                track.addEventListener(event, record);
            }
        });
    """)
    try:
        response = page.reload()
        assert response and response.from_service_worker, "not an offline reload"
        assert response.ok, f"offline reload failed with status {response.status}"
        preview(page, "ring")
    except Exception:
        print(
            "Reload (event, loading hidden, player hidden, open disabled, ready, network, error, preload)",
            progress[-20:],
        )
        raise
    print("Verified both sample links, Back and reload within the offline app.")
    return progress


def seek_tail(page: Page):
    # A metadata-only Ogg load in WebKit can underestimate the length by almost a second.
    page.locator("#seek").evaluate("""node => {
        node.valueAsNumber = 163.1;
        node.dispatchEvent(new Event("input", { bubbles: true }));
    }""")
    page.wait_for_function("""() => {
        const music = document.getElementById("music");
        return !music.seeking && music.duration > 163.1 && Math.abs(music.currentTime - 163.1) < 0.01;
    }""")


def vorbis_loop(page: Page):
    # Check the active source first. After recovery the player must use the
    # existing PCM, so exercise the original separately with its real analysis.
    page.evaluate("""async () => {
        const { LoopAudio } = await import("./loop-audio.mjs");
        const { RATE } = await import("./pcm.mjs");
        const probe = window.vorbisLoop = { sizes: [] };
        const decode = OfflineAudioContext.prototype.decodeAudioData;
        OfflineAudioContext.prototype.decodeAudioData = function(buffer, ...args) {
            if (this.sampleRate === RATE) probe.sizes.push(buffer.byteLength);
            return decode.call(this, buffer, ...args);
        };
        const select = LoopAudio.prototype.select;
        LoopAudio.prototype.select = function(...args) {
            const clip = select.apply(this, args);
            if (clip) probe.clip = clip;
            return clip;
        };
        probe.restore = () => {
            OfflineAudioContext.prototype.decodeAudioData = decode;
            LoopAudio.prototype.select = select;
        };
        const slider = document.getElementById("seek");
        for (const at of [68.25, 69.75]) {
            slider.valueAsNumber = at;
            slider.dispatchEvent(new Event("input", { bubbles: true }));
            document.getElementById("loop").click();
        }
    }""")
    expect(page.locator("#notice")).to_have_text("Loop enabled")
    page.wait_for_function("() => window.vorbisLoop.clip?.pending === false")
    result = page.evaluate("""async () => {
        const { sizes, clip, restore } = window.vorbisLoop;
        const { raw } = clip;
        try {
            const active = raw.samples?.map(t => t.length) ??
                Array.from({ length: raw.buffer?.numberOfChannels }, () => raw.buffer.length);
            const recovered = !!raw.pcm;
            const count = sizes.length;
            let original = active;
            if (recovered) {
                const { loopSamples } = await import("./pcm.mjs");
                const tracks = await loopSamples(window.sampleOgg, raw.analysis, raw.range, () => true);
                original = tracks?.map(t => t.length);
            }
            return { active, original, recovered, count, sizes, type: raw.blob.type };
        } finally {
            restore();
            delete window.vorbisLoop;
            delete window.sampleOgg;
        }
    }""")
    assert result["active"] == result["original"] == [72000, 72000], result
    if result["recovered"]:
        assert result["type"] == "audio/wav" and result["count"] == 0, result
    else:
        assert result["type"] == "audio/ogg" and result["count"] == 1, result
    assert len(result["sizes"]) == 1 and 0 < result["sizes"][0] < 200000, result
    page.locator("#loop").click()
    expect(page.locator("#notice")).to_have_text("Loop cleared")
    print("Verified 1.5 seconds on", result["type"], "and one short decode of the original Vorbis music.")


def reopen(page: Page, local: Path):
    # Reopening the same named files must restore the user's difficulty from the
    # library, but attach the new worker's resources instead of reusing old URLs.
    page.locator("#chart").select_option(value="expert")
    preview(page, "ring")
    music = page.locator("#music")
    seek_tail(page)
    vorbis_loop(page)
    # Exercise both independent Web Audio recovery and the offline decoder when the browser has no Vorbis.
    for force_fallback in (False, True):
        original = music.get_attribute("src")
        page.evaluate("""forceFallback => {
            const create = URL.createObjectURL;
            const decode = OfflineAudioContext.prototype.decodeAudioData;
            window.vorbisRejected = false;
            URL.createObjectURL = (blob) => {
                if (blob.type !== "audio/ogg") return create.call(URL, blob);
                URL.createObjectURL = create;
                window.sampleOgg = blob;
                window.rejectedStream = create.call(URL, new Blob(["invalid"], { type: blob.type }));
                return window.rejectedStream;
            };
            if (forceFallback) OfflineAudioContext.prototype.decodeAudioData = function(buffer, ...args) {
                if (buffer.byteLength >= 4 && new DataView(buffer).getUint32(0) === 0x4f676753) {
                    OfflineAudioContext.prototype.decodeAudioData = decode;
                    window.vorbisRejected = true;
                    return Promise.reject(new DOMException("Unsupported codec", "EncodingError"));
                }
                return decode.call(this, buffer, ...args);
            };
        }""", force_fallback)
        page.locator("#files").set_input_files(local)
        page.wait_for_function("""old => {
            const track = document.getElementById("music");
            return track.hasAttribute("src") && track.src !== old && track.readyState >= 1;
        }""", arg=original)
        preview(page, "ring")
        expect(page.locator("#chart")).to_have_value("expert")
        assert page.evaluate("window.vorbisRejected") == force_fallback
        assert music.evaluate("""node => Boolean(window.rejectedStream) && node.src !== window.rejectedStream
            && node.preload === "metadata" && Math.abs(node.duration - 163.3674375) < 0.01""")
        seek_tail(page)
        if force_fallback:
            seek_music(page, 68.25)
            muted = music.evaluate("node => node.muted")
            music.evaluate("node => node.muted = true")
            page.locator("#play").tap()
            page.wait_for_function("""() => {
                const track = document.getElementById("music");
                return !track.paused && !track.seeking && track.currentTime > 68.35;
            }""")
            page.locator("#play").tap()
            expect(page.locator("#play")).to_have_attribute("data-icon", "play")
            music.evaluate("(node, value) => node.muted = value", muted)
        vorbis_loop(page)
    print("Verified restored difficulty, Web Audio and Wasm recovery, playback and seeking into the last second.")


def mark_during_steps(page: Page):
    # Send each burst in one task. A real worker cannot reply between these actions.
    seek = page.locator("#seek")
    notice = page.locator("#notice")
    unit = page.locator("#unit").input_value()
    page.locator("#unit").evaluate("node => node.value = 'seconds'")
    seek.evaluate("""node => {
        // The preceding reopen recovered this track as 48 kHz stereo PCM.
        // Only the one second selected by the two pending steps should be read.
        const slice = Blob.prototype.slice;
        node.ranges = [];
        node.restore = () => { Blob.prototype.slice = slice; };
        Blob.prototype.slice = function(...args) {
            if (this.type.startsWith("audio/")) node.ranges.push([this.type, ...args]);
            return slice.apply(this, args);
        };
        node.valueAsNumber = 68.25;
        node.dispatchEvent(new Event("input", { bubbles: true }));
        for (const id of ["next", "loop", "next", "loop"]) document.getElementById(id).click();
    }""")
    expect(notice).to_have_text("Loop enabled")
    expect(seek).to_have_value("69.25")
    page.wait_for_function("() => document.getElementById('seek').ranges.length > 0")
    ranges = seek.evaluate("node => { node.restore(); return node.ranges; }")
    bytes_per_second = 48000 * 2 * 2
    first = 44 + int(69.25 * bytes_per_second)
    assert ranges == [["audio/wav", first, first + bytes_per_second]], ranges
    page.locator("#loop").click()
    expect(notice).to_have_text("Loop cleared")
    for action, label, at in [
        ("seek", "saved", "15.25"), ("ArrowRight", "saved", "16.25"),
        ("ArrowLeft", "removed", "15.25"), ("ArrowRight", "removed", "16.25"),
    ]:
        seek.evaluate("""(node, action) => {
            const key = key => document.body.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
            if (action === "seek") {
                node.valueAsNumber = 15.25;
                node.dispatchEvent(new Event("input", { bubbles: true }));
            } else {
                key(action);
            }
            key("b");
        }""", action)
        expect(notice).to_have_text(f"Bookmark {label} 0:{at}")
        expect(seek).to_have_value(at)
    page.locator("#unit").evaluate("(node, unit) => node.value = unit", unit)
    print("Verified loop endpoints and bookmarks immediately after seeks and steps in both directions.")


def loop_without_frames(page: Page):
    # Keep the document visible and the main thread responsive. Only withhold the
    # page's animation callbacks, so a media element can still advance on its own.
    # Mark both endpoints before either seek has come back from the worker.
    page.locator("#seek").evaluate("""node => {
        for (const at of [68.25, 69.75]) {
            node.valueAsNumber = at;
            node.dispatchEvent(new Event("input", { bubbles: true }));
            document.getElementById("loop").click();
        }
    }""")
    expect(page.locator("#notice")).to_have_text("Loop enabled")
    expect(page.locator("#seek")).to_have_value("68.25")
    page.wait_for_function("""() => {
        const track = document.getElementById("music");
        return !track.seeking && Math.abs(track.currentTime - 68.25) < 0.01;
    }""")
    set_rate(page, "1.5")
    page.wait_for_function("() => document.getElementById('music').playbackRate === 1.5")
    page.locator("#play").focus()
    page.evaluate("""() => {
        const tick = window.requestAnimationFrame;
        const pending = [];
        window.requestAnimationFrame = callback => pending.push(callback);
        const track = document.getElementById("music");
        // Exercise the real media clock without requiring a physical sound card.
        // Firefox can fail after loading metadata when no system output exists.
        const muted = track.muted;
        track.muted = true;
        // WebKit can clear muted during play. Keep the decoded-loop path
        // unavailable for this native decoder and external pause check.
        const create = AudioContext.prototype.createBufferSource;
        AudioContext.prototype.createBufferSource = () => {
            throw new DOMException("No buffer sources", "NotSupportedError");
        };
        const probe = window.loopProbe = { previous: 68.25, wraps: 0, tones: [] };
        const start = OscillatorNode.prototype.start;
        OscillatorNode.prototype.start = function(when) {
            probe.tones.push([probe.wraps, this.context.state, this.context.currentTime]);
            return start.call(this, when);
        };
        const timer = setInterval(() => {
            if (track.paused || track.seeking) return;
            if (track.currentTime < probe.previous - 0.5) probe.wraps++;
            probe.previous = track.currentTime;
            if (probe.wraps >= 2 && track.currentTime > 68.4) {
                clearInterval(timer);
                track.pause();
            }
        }, 20);
        probe.restore = () => {
            clearInterval(timer);
            track.muted = muted;
            AudioContext.prototype.createBufferSource = create;
            OscillatorNode.prototype.start = start;
            window.requestAnimationFrame = tick;
            for (const callback of pending) requestAnimationFrame(callback);
        };
    }""")
    try:
        page.keyboard.press("Space")
        page.wait_for_function("""() => {
            const probe = window.loopProbe;
            return probe.previous > 72 || (probe.wraps >= 2 && document.getElementById("music").paused
                && document.getElementById("play").dataset.icon === "play");
        }""", polling=30)
        assert page.evaluate("() => loopProbe.wraps >= 2 && loopProbe.previous < 72")
        tones = page.evaluate("() => loopProbe.tones")
        assert {0, 1} <= {lap for lap, _, _ in tones}, f"missing scheduled hits during a full lap: {tones}"
        assert all(state == "running" for _, state, _ in tones), f"hits queued before audio started: {tones}"
        assert tones[-1][2] > tones[0][2], f"audio clock did not advance: {tones}"
    except Exception:
        print("Loop (wraps, last position, ready, paused, error)", page.evaluate("""() => {
            const music = document.getElementById("music");
            return [loopProbe.wraps, loopProbe.previous, music.readyState, music.paused, music.error?.code];
        }"""))
        raise
    finally:
        page.evaluate("() => loopProbe.restore()")
    expect(page.locator("#notice")).to_contain_text("Audio interrupted")
    page.locator("#loop").tap()
    set_rate(page, "1")
    assert page.locator("#music").evaluate("node => node.paused")
    print("Verified timed hits, two returns to A and an external pause without animation frames.")


def playback_notices(page: Page):
    size = page.viewport_size
    loop = page.locator("#loop")
    message = page.locator("#notice")
    page.set_viewport_size({"width": 320, "height": 280})
    loop.press("Enter")
    expect(loop).to_have_attribute("aria-pressed", "true")
    expect(message).to_be_visible()
    # Check the actual rectangles. A message with pointer-events: none still
    # passes an elementFromPoint check for the button underneath.
    for name in ["play", "lines", "loop"]:
        page.locator("#" + name).focus()
        assert message.evaluate("""async node => {
            await new Promise(requestAnimationFrame);
            const rect = node.getBoundingClientRect();
            const target = document.activeElement.getBoundingClientRect();
            return rect.width > 0 && rect.top >= 0 && rect.bottom <= innerHeight
                && rect.bottom <= document.getElementById("controls").getBoundingClientRect().top
                && (rect.right <= target.left || rect.left >= target.right
                    || rect.bottom <= target.top || rect.top >= target.bottom);
        }"""), name
    message.tap()
    expect(message).to_be_hidden()
    expect(loop).to_have_attribute("aria-pressed", "true")
    loop.press("Enter")
    expect(loop).to_have_attribute("aria-pressed", "false")
    message.click()
    expect(message).to_be_hidden()
    expect(loop).to_be_focused()
    page.set_viewport_size(size)
    print("Verified notices avoid playback controls and dismiss without activating them.")


def waveform_resolution(page: Page):
    # Build a four-minute stereo WAV in the tab to avoid serializing the silence over Playwright.
    track = BytesIO()
    with wave.open(track, "wb") as sound:
        sound.setparams((2, 2, 12000, 240 * 12000, "NONE", "not compressed"))
        sound.writeframesraw(b"")
        header = list(track.getvalue())
    result = page.evaluate("""async header => {
        const { waveform } = await import("./media.mjs");
        const { Timeline } = await import("./timeline.mjs");
        const bytes = new Uint8Array(header.length + 240 * 12000 * 4);
        bytes.set(header);
        const samples = new DataView(bytes.buffer, header.length);
        samples.setInt16(0, -8192, true);
        samples.setInt16((120 * 12000 + 60) * 4, -32768, true);
        samples.setInt16((120 * 12000 + 660) * 4 + 2, -8192, true);
        samples.setInt16(samples.byteLength - 2, -32768, true);
        const canvas = document.createElement("canvas");
        document.querySelector("#wave canvas").replaceWith(canvas);
        Object.defineProperties(canvas, { clientWidth: { value: 1800 }, clientHeight: { value: 40 } });
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        const view = new Timeline({ wave: true });
        view.set({ start: 0, end: 240, bars: [] });
        view.audio = await waveform(bytes);
        const read = (at, xs) => {
            view.render({ at, end: 240 });
            const s = canvas.width / 1800;
            const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
            const painted = (x, y) => {
                const pixel = Math.floor(y * s) * canvas.width + Math.floor((x + 0.8) * s);
                return data[pixel * 4 + 3] > 64;
            };
            return xs.map(x => painted(x, 8) ? 2 : painted(x, 14) ? 1 : 0);
        };
        const full = read(100, [0, 900, 1797]);
        view.zoom(120, 16);
        const pair = read(119, [900, 903, 906, 909]);
        const tail = read(238, [1791, 1794, 1797]);
        return { full, pair, tail };
    }""", header)
    assert result == {"full": [1, 2, 2], "pair": [2, 0, 1, 0], "tail": [0, 0, 2]}, result
    print("Verified stereo pulses 50 ms apart on the zoomed waveform and the last sample of a four-minute WAV.")


def timeline_markers(page: Page):
    # Parse the same two-meter chart as the native window test with the cached player worker.
    chart = SAMPLES / "majsimai" / "features" / "maidata.txt"
    result = page.evaluate("""async data => {
        const { Client } = await import("./client.mjs");
        const { Timeline } = await import("./timeline.mjs");
        const client = new Client();
        const files = [{ name: "maidata.txt", data: Uint8Array.from(data) }];
        const light = document.documentElement.classList.contains("light");
        try {
            const { info } = await client.call("open", { files });
            // Reuse the canvas dimensions from the waveform check.
            const canvas = document.querySelector("#wave canvas");
            const view = new Timeline({ wave: false, density: false });
            view.set(info);
            view.zoom(5.75, 2);
            const read = theme => {
                document.documentElement.classList.toggle("light", theme);
                view.render({ at: 4.5, end: info.end });
                const ctx = canvas.getContext("2d");
                const s = canvas.width / 1800;
                const pixel = (x, y) => ctx.getImageData(Math.floor(x * s), Math.floor(y * s), 1, 1).data;
                // A measure and a BPM change coincide at the center. The amber foot
                // and the thin measure line must both be visible on a silent chart.
                const [r, g, b, a] = pixel(902, 39);
                return pixel(900.5, 8)[3] > 16 && a > 128 && r > g && g > b;
            };
            const themes = { dark: read(false), light: read(true) };
            const duration = a => client.call("control", { command: "audio", now: 0, a, b: 0 });
            const longer = await duration(16);
            view.info = { ...info, ...longer.grid, end: longer.end };
            view.render({ at: 14, end: longer.end });
            // At 2x the viewport now ends at 16 seconds. Sample the last new measure.
            const range = document.getElementById("seek");
            const x = (15.35 - range.min) * 1800 / (range.max - range.min);
            const s = canvas.width / 1800;
            const pixel = canvas.getContext("2d").getImageData(Math.floor((x + 0.5) * s), Math.floor(8 * s), 1, 1);
            const shorter = await duration(4);
            return {
                ...themes, tempo: info.tempo, bars: info.bars, tail: pixel.data[3], end: +range.max,
                extra: longer.grid.bars.slice(-2), restored: shorter.grid.bars,
            };
        } finally {
            document.documentElement.classList.toggle("light", light);
            client.dispose();
        }
    }""", list(chart.read_bytes()))
    assert result["bars"] == [-0.25, 1.25, 2.75, 4.25, 5.75, 7.35, 8.95, 10.55, 12.15], result
    assert result["tempo"] == [[-0.25, 120], [5.75, 150]], result
    assert result["dark"] and result["light"], result
    assert result["extra"] == [13.75, 15.35] and result["end"] == 16 and result["tail"] > 16, result
    assert result["restored"] == result["bars"], result
    print("Verified BPM and measure marks in both themes and a late change of music duration.")


def scheduled_tone_levels(page: Page):
    # The tab has no song open. Keep the real Web Audio nodes and replace only their
    # clock and destination so all volume edits happen before sample zero.
    result = page.evaluate("""async () => {
        const { Mixer } = await import("./media.mjs");
        const Native = window.AudioContext;
        const state = { playing: true, auto: true, at: 0, visual: 0, position: 0, rate: 1, end: 1, laps: 0 };
        async function render(hits, guide, changes = {}, calibration = false, cues = [[0.04]]) {
            const ctx = new OfflineAudioContext(1, 7200, 48000);
            window.AudioContext = class {
                state = "running";
                currentTime = 0;
                destination = ctx.destination;
                createGain() { return ctx.createGain(); }
                createOscillator() { return ctx.createOscillator(); }
            };
            const prefs = { hits, guide, music: calibration ? 70 : 0, pitch: true };
            const mixer = new Mixer(prefs);
            const controller = new AbortController();
            try {
                mixer.unlock();
                if (calibration) {
                    await mixer.calibration([0.04], controller.signal);
                } else {
                    mixer.sync(state, true);
                    mixer.cues(state, cues);
                }
                Object.assign(prefs, changes);
                mixer.volume();
                return (await ctx.startRendering()).getChannelData(0);
            } finally {
                controller.abort();
                mixer.clear();
            }
        }
        const peak = samples => samples.reduce((max, sample) => Math.max(max, Math.abs(sample)), 0);
        function compare(actual, expected) {
            if (peak(expected) < 0.01) throw Error("Missing reference cue");
            return peak(actual.map((sample, i) => sample - expected[i]));
        }
        try {
            const chord = [[0.04, 0, 0, -1, 0], [0.04, 0, 0, -1, 5]];
            const levels = { "hitLevels.tap": 0, "hitLevels.break": 150 };
            return {
                hits: compare(await render(40, 80, { hits: 25, guide: 0 }), await render(25, 0)),
                chord: compare(await render(40, 80, levels, false, chord), await render(60, 80)),
                guide: compare(await render(50, 20, { hits: 0, guide: 60 }), await render(0, 60)),
                trial: compare(await render(30, 80, { guide: 0 }, true), await render(0, 0, {}, true)),
            };
        } finally {
            window.AudioContext = Native;
        }
    }""")
    assert max(result.values()) < 1e-5, result
    print("Verified scheduled Web Audio gains and independent calibration against isolated tones.", result)


def scheduled_hitsounds(page: Page):
    # A chart's own hit sound plays in place of the app's tone at the hit level, and one that can't be decoded
    # falls back to the note's own sound with a notice (D816). Flick and Drag have tones of their own.
    result = page.evaluate("""async () => {
        const { Mixer } = await import("./media.mjs");
        const Native = window.AudioContext;
        const state = { playing: true, auto: true, at: 0, visual: 0, position: 0, rate: 1, end: 1, laps: 0 };
        // A quarter second of a mono 16-bit recording at half scale.
        const frames = 12000;
        const wav = new DataView(new ArrayBuffer(44 + frames * 2));
        const text = (at, word) => [...word].forEach((c, i) => wav.setUint8(at + i, c.charCodeAt(0)));
        text(0, "RIFF"); wav.setUint32(4, 36 + frames * 2, true); text(8, "WAVEfmt ");
        wav.setUint32(16, 16, true); wav.setUint16(20, 1, true); wav.setUint16(22, 1, true);
        wav.setUint32(24, 48000, true); wav.setUint32(28, 96000, true); wav.setUint16(32, 2, true);
        wav.setUint16(34, 16, true); text(36, "data"); wav.setUint32(40, frames * 2, true);
        for (let i = 0; i < frames; i++) wav.setInt16(44 + i * 2, 16384, true);
        const bytes = new Uint8Array(wav.buffer);
        const { SkinAudio } = await import("./skin-audio.mjs");
        const pack = (priority, data = bytes.slice()) => new SkinAudio({
            sounds: [{ code: 0, bytes: data, gain: 0.5, id: "test" }],
            soundPriority: priority,
        });
        async function render(sounds, files, bank, levels = {}, auto = true, held, at = 0) {
            const ctx = new OfflineAudioContext(1, 24000, 48000);
            window.AudioContext = class {
                state = "running";
                currentTime = 0;
                destination = ctx.destination;
                createGain() { return ctx.createGain(); }
                createOscillator() { return ctx.createOscillator(); }
                createBuffer(...args) { return ctx.createBuffer(...args); }
                createBufferSource() { return ctx.createBufferSource(); }
            };
            const mixer = new Mixer({ hits: 50, guide: 0, music: 0, pitch: true, ...levels });
            try {
                mixer.unlock();
                await mixer.hitsounds(["a.wav"], files);
                if (bank) {
                    await bank.ready;
                    mixer.skinAudio = bank;
                }
                const now = { ...state, auto, position: at, at, visual: at, end: 4 };
                if (held) mixer.setTouchHolds(held);
                mixer.sync(now, true);
                mixer.cues(now, sounds);
                const status = mixer.mediaStatus;
                return { samples: (await ctx.startRendering()).getChannelData(0), status };
            } finally {
                mixer.clear();
            }
        }
        const peak = (samples, from = 0, to = samples.length) =>
            samples.slice(from, to).reduce((max, sample) => Math.max(max, Math.abs(sample)), 0);
        try {
            const own = await render([[0.04, 0, 0, 0]], [bytes]);
            const broken = await render([[0.04, 0, 0, 0]], [new Uint8Array([1, 2, 3])]);
            const tap = await render([[0.04, 0, 0, -1]], []);
            const drag = await render([[0.04, 0, 3, -1]], []);
            const flick = await render([[0.04, 0, 2, -1]], []);
            const custom = [[0.04, 0, 0, 0]];
            const chart = await render(custom, [bytes], pack("chart"));
            const user = await render(custom, [bytes], pack("player"));
            const layered = await render([[0.04, 0, 0, -1], ...custom], [bytes], pack("player"));
            const damaged = await render(custom, [bytes], pack("player", new Uint8Array([42])));
            const substitute = await render(custom, [new Uint8Array([42])], pack("chart"));
            const split = [[0.04, 0, 0, -1, 0], [0.04, 0, 0, 0, 2]];
            const levels = { "hitLevels.tap": 0, "hitLevels.flick": 150 };
            const chartGroup = await render(split, [bytes], pack("chart"), levels);
            const skinGroup = await render(split, [bytes], pack("player"), levels);
            const { Client } = await import("./client.mjs");
            const { playbackCues } = await import("./hit-levels.mjs");
            const worker = new Client();
            let info, held;
            try {
                const data = new TextEncoder().encode("&first=0.04\\n&inote_5=(120){4}Cf/B1f,1,,E\\n");
                info = (await worker.call("open", { files: [{ name: "maidata.txt", data }] })).info;
                const body = new TextEncoder().encode("&first=0.04\\n&inote_5=(120){4}Ch[1:1],B1h[1:1],,,,,2,E\\n");
                held = (await worker.call("open", { files: [{ name: "maidata.txt", data: body }] })).info;
                if (held.touchHolds.length !== 1) throw Error("Overlapping Touch Holds play more than one tone");
            } finally {
                worker.dispose();
            }
            const schedule = playbackCues(info);
            if (schedule.length !== info.sounds.length + 1) throw Error("Extra firework in a chord");
            const burst = schedule.filter(cue => cue[2] === info.firework);
            const sparks = await render(schedule, [bytes], pack("player"), { "hitLevels.touch": 0 });
            const quiet = await render(burst, [], null, { "hitLevels.firework": 0, guide: 100 });
            const manual = await render(burst, [], null, { guide: 100 }, false);
            const expected = peak(info.firework.pcm) * 0.45 * 0.5;
            const first = await render([], [], null, {}, true, held);
            const tail = await render([], [], null, {}, true, held, 2.48);
            const low = await render([], [], null, { "hitLevels.touch": 50 }, true, held);
            const paused = await render([], [], null, { guide: 100 }, false, held);
            return {
                sparks: peak(sparks.samples) / expected,
                silent: Math.max(peak(quiet.samples), peak(manual.samples)),
                body: peak(first.samples),
                half: peak(low.samples) / peak(first.samples),
                tail: peak(tail.samples, 0, 2000),
                gap: Math.max(peak(first.samples, 0, 1800), peak(tail.samples, 3500), peak(paused.samples)),
                skin: [chart, user, layered, damaged, substitute, chartGroup, skinGroup]
                    .map((item) => item.samples[0.2 * 48000]),
                level: own.samples[0.2 * 48000],
                after: peak(own.samples, 0.3 * 48000),
                quiet: own.status,
                fallback: peak(broken.samples) / peak(tap.samples),
                notice: broken.status,
                drag: peak(drag.samples) / peak(tap.samples),
                flick: peak(flick.samples),
            };
        } finally {
            window.AudioContext = Native;
        }
    }""")
    assert abs(result["level"] - 0.5 * 0.45 * 0.5) < 2e-3, result
    assert abs(result["sparks"] - 1) < 1e-3 and result["silent"] == 0, result
    assert 0.015 < result["body"] < 0.03 and 0.015 < result["tail"] < 0.03, result
    assert abs(result["half"] - 0.5) < 1e-3 and result["gap"] == 0, result
    for actual, gain in zip(result["skin"], [1, 0.5, 0.5, 1, 0.5, 1.5, 0.75], strict=True):
        assert abs(actual - result["level"] * gain) < 2e-3, result
    assert result["after"] < 1e-6 and result["quiet"] == "", result
    assert abs(result["fallback"] - 1) < 1e-3 and "hit sounds can't play" in result["notice"], result
    assert result["drag"] < 0.8 and result["flick"] > 0.01, result
    print("Verified a chart's own hit sounds, their fallback and the Flick and Drag tones.", result)


def compact_calibration(page: Page):
    # Watch is silent and uses the real timing pattern in the offline worker.
    panel = page.locator("#panelContent")
    launch = button(page, "Timing calibration")
    launch.press("Enter")
    watch = panel.get_by_role("button", name=re.compile("^Watch"))
    watch.press("Enter")
    pad = panel.locator(".trial-pad")
    expect(pad).to_be_focused()
    assert panel.evaluate("node => node.scrollHeight <= node.clientHeight + 1"), "Stop is below the trial pad"
    page.keyboard.press("Space")
    expect(pad).to_contain_text("Taps · 1")
    page.keyboard.press("Escape")
    expect(watch).to_be_focused()
    expect(panel.get_by_role("status")).to_contain_text("Trial cancelled")
    assert panel.evaluate("""node => {
        const bounds = node.getBoundingClientRect();
        return [document.activeElement, node.querySelector('[role=status]')].every(item => {
            const row = item.getBoundingClientRect();
            return row.top >= bounds.top - 1 && row.bottom <= bounds.bottom + 1;
        });
    }""")
    button(page, "Back to mixer").press("Enter")
    expect(launch).to_be_focused()
    launch.press("Enter")
    watch.press("Enter")
    expect(pad).to_be_focused()
    page.keyboard.down("Escape")
    page.keyboard.down("Escape")
    page.keyboard.up("Escape")
    expect(watch).to_be_focused()
    # Keep the real Web Audio clock and output. Only the optional, cumulative
    # statistics are simulated, so a running trial can fail deterministically.
    listen = panel.get_by_role("button", name=re.compile("^Listen"))
    page.evaluate("""() => {
        const prototype = AudioContext.prototype;
        const previous = Object.getOwnPropertyDescriptor(prototype, "playbackStats");
        const stats = { underrunEvents: 4, underrunDuration: 0.05 };
        Object.defineProperty(prototype, "playbackStats", { value: stats, configurable: true });
        window.trialStats = {
            drop() { ++stats.underrunEvents; },
            restore() {
                if (previous) Object.defineProperty(prototype, "playbackStats", previous);
                else delete prototype.playbackStats;
                delete window.trialStats;
            },
        };
    }""")
    try:
        listen.tap()
        expect(pad).to_contain_text("Tap or press Space")
        page.evaluate("trialStats.drop()")
        expect(panel.get_by_role("status")).to_contain_text("Audio underrun. Repeat Listen.")
        expect(listen).to_be_focused()
        listen.press("Enter")
        expect(pad).to_contain_text("Tap or press Space")
        page.keyboard.press("Escape")
        expect(listen).to_be_focused()
        print("Verified a new calibration underrun interrupts Listen and the next trial starts.")
    finally:
        page.evaluate("trialStats.restore()")
    button(page, "Back to mixer").press("Enter")
    expect(launch).to_be_focused()


def mixer_readings(page: Page):
    panel = page.locator("#panelContent")
    music = panel.get_by_role("slider", name="Music", exact=True)
    start = int(music.input_value())
    expect(music).to_have_attribute("aria-valuetext", f"{start}%")
    expect(music.locator("..").get_by_role("status")).to_have_count(0)
    music.press("ArrowLeft")
    expect(music).to_have_attribute("aria-valuetext", f"{start - 1}%")
    music.press("ArrowRight")
    expect(music).to_have_value(str(start))

    # Backups may contain fractional percentages. Opening a panel must leave the thumb,
    # readout and underlying setting in agreement until the first deliberate edit.
    panel.evaluate("""async node => {
        const { slider } = await import("./ui.mjs");
        const row = slider("Imported", 25.75, value => row.dataset.saved = value);
        node.append(row);
    }""")
    imported = panel.get_by_role("slider", name="Imported", exact=True)
    try:
        expect(imported).to_have_value("25.75")
        expect(imported).to_have_attribute("aria-valuetext", "25.75%")
        expect(imported.locator("..")).to_have_text("Imported25.75%")
        assert imported.locator("..").get_attribute("data-saved") is None
        imported.press("ArrowRight")
        expect(imported).to_have_value("27")
        expect(imported).to_have_attribute("aria-valuetext", "27%")
        expect(imported.locator("..")).to_have_attribute("data-saved", "27")
    finally:
        imported.evaluate("node => node.labels[0].remove()")

    # Desktop volume controls store f32 gains. Do not read out the conversion noise or
    # describe a very quiet nonzero value as muted.
    readings = page.evaluate("""async () => {
        const { slider } = await import("./ui.mjs");
        return [Math.fround(.28) * 100, 6.54823, .001, 0].map(value => {
            const row = slider("Volume", value, () => {});
            return [row.lastChild.textContent, row.control.getAttribute("aria-valuetext")];
        });
    }""")
    assert readings == [["28%", "28%"], ["6.55%", "6.55%"], ["<0.01%", "Less than 0.01%"], ["0%", "0%"]], readings


def chart_offset_edits(page: Page):
    # Use real IndexedDB transactions. Keep the first request pending long enough for all inputs
    # in a burst to reach the mixer, then fail just that write without touching the previous row.
    result = page.evaluate("""async () => {
        const db = await import("./database.mjs");
        const node = id => document.getElementById(id);
        const row = () => [...node("panelContent").querySelectorAll("label")]
            .find(label => label.firstChild.textContent === "This chart");
        const reopen = () => {
            node("close").click();
            node("audio").click();
        };
        const move = value => {
            const input = row().control;
            input.focus();
            input.value = value;
            input.dispatchEvent(new Event("input"));
            return input;
        };
        const submit = value => move(value).onchange();
        const reset = () => [...node("panelContent").querySelectorAll("button")]
            .find(button => button.textContent.includes("Reset chart offset")).onclick();
        const read = async () => {
            const { entries } = await db.snapshot();
            const entry = entries.find(e => e.card.format === "adx");
            const total = [...node("panelContent").querySelectorAll("p")].find(p => p.textContent.includes("Total "));
            const input = row().control;
            return [input.valueAsNumber, row().querySelector(".range-value").textContent,
                input.getAttribute("aria-valuetext"), total.textContent.split("Total ").at(-1),
                entry.visual_offsets_ms?.[entry.selected] ?? 0];
        };

        const put = IDBObjectStore.prototype.put;
        let untilFailure = 1;
        IDBObjectStore.prototype.put = function (...args) {
            if (this.name === "records" && --untilFailure === 0) {
                throw new DOMException("Synthetic full disk", "QuotaExceededError");
            }
            return put.apply(this, args);
        };
        try {
            const results = {};
            await Promise.all([submit(42), submit(18), submit(42)]);
            results.repeated = await read();
            await Promise.all([reset(), submit(63)]);
            results.reset = await read();
            results.focus = row().control === document.activeElement;
            const saving = submit(-1);
            reopen();
            await saving;
            results.reopened = await read();
            untilFailure = 2;
            const failure = Promise.all([submit(12), submit(28)]);
            reopen();
            await failure;
            results.rollback = await read();
            const notice = node("notice");
            results.warning = notice.textContent;
            const box = notice.getBoundingClientRect();
            results.visible = node("panel").contains(notice) &&
                document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === notice;
            untilFailure = 1;
            const pending = submit(27);
            const drag = move(-31);
            await pending;
            results.drag = await read();
            await drag.onchange();
            results.retry = await read();
            results.dismissed = notice.hidden;
            return results;
        } finally {
            IDBObjectStore.prototype.put = put;
            await reset();
        }
    }""")
    assert result["repeated"] == [42, "42 ms", "42 milliseconds", "+42 ms", 42], result
    assert result["reset"] == [63, "63 ms", "63 milliseconds", "+63 ms", 63] and result["focus"], result
    assert result["reopened"] == [-1, "-1 ms", "-1 millisecond", "-1 ms", -1], result
    assert result["rollback"] == [12, "12 ms", "12 milliseconds", "+12 ms", 12], result
    assert "Chart offset not saved" in result["warning"] and "Synthetic" not in result["warning"]
    assert result["visible"] and result["dismissed"], result
    assert result["drag"] == [-31, "-31 ms", "-31 milliseconds", "-31 ms", 12], result
    assert result["retry"] == [-31, "-31 ms", "-31 milliseconds", "-31 ms", -31], result
    chart = page.locator("#panelContent").get_by_role("slider", name="This chart", exact=True)
    expect(chart).to_have_attribute("aria-valuetext", "0 milliseconds")
    print("Verified chart offset edits, reset, retry, focus and reopening during a pending write.")


def compact_keyboard(page: Page):
    # Exercise the windowed fallback in engines with or without a fullscreen permission.
    size = page.viewport_size
    page.set_viewport_size({"width": 568, "height": 320})
    stage = page.locator("#stage")
    dialog = page.locator("#panel")
    page.evaluate("Object.defineProperty(document, 'fullscreenEnabled', { value: false, configurable: true })")
    try:
        stage.press("f")
        expect(page.locator("#player")).to_have_class("expanded")
        assert page.locator("#open").evaluate("node => { node.focus(); return node !== document.activeElement; }")
        page.keyboard.press("Escape")
        expect(page.locator("#player")).not_to_have_class("expanded")
        page.locator("#settings").press("Enter")
        dialog.get_by_role("button", name="Shortcuts", exact=True).press("Enter")
        expect(page.locator("#panelTitle")).to_have_text("Shortcuts")
        expect(page.locator("#close")).to_be_focused()
        assert dialog.evaluate("""node => {
            const row = node.querySelector(".row").getBoundingClientRect();
            return row.top >= node.querySelector("header").getBoundingClientRect().bottom - 1
                && row.bottom <= node.getBoundingClientRect().bottom + 1;
        }""")
        page.keyboard.press("Escape")
        expect(page.locator("#settings")).to_be_focused()
        page.locator("#audio").press("Enter")
        mixer_readings(page)
        chart_offset_edits(page)
        # Return from the last slider to the first. Neither the header nor
        # a following row can cover a focused control, even in a split pane.
        for width, height in [(568, 320), (320, 280)]:
            page.set_viewport_size({"width": width, "height": height})
            missed = dialog.evaluate("""async dialog => {
                const sliders = [...dialog.querySelectorAll("input[type=range]")];
                const missed = [];
                for (const node of sliders.reverse()) {
                    node.focus();
                    // After a resize WebKit can run the first callback before
                    // scrolling. Require focus throughout and hit-test after a paint.
                    await new Promise(requestAnimationFrame);
                    const focused = node === document.activeElement;
                    await new Promise(requestAnimationFrame);
                    const rect = node.getBoundingClientRect();
                    const at = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
                    if (!focused || node !== document.activeElement || at !== node) {
                        missed.push([node.labels[0].textContent, rect.y, at?.tagName]);
                    }
                }
                return missed;
            }""")
            assert not missed, (width, height, missed)
        compact_calibration(page)
        page.keyboard.press("Escape")
        expect(page.locator("#audio")).to_be_focused()
        page.set_viewport_size({"width": 568, "height": 320})
        stage.focus()
        page.keyboard.down("l")
        page.keyboard.down("l")
        page.keyboard.up("l")
        expect(page.locator("#loop")).to_have_attribute("aria-pressed", "true")
        page.keyboard.press("l")
        expect(page.locator("#loop")).to_have_attribute("aria-pressed", "false")
        seek = page.locator("#seek")
        before = seek.evaluate("node => [node.valueAsNumber, node.max - node.min]")
        expect(page.locator("#zoom")).to_be_hidden()
        page.keyboard.press("z")
        expect(page.locator("#zoom")).to_have_attribute("aria-pressed", "true")
        page.locator("#display").tap()
        zoom = dialog.get_by_role("combobox", name="Zoom timeline")
        expect(zoom).to_have_value("2")
        zoom.select_option("8")
        page.locator("#close").tap()
        page.wait_for_function("""([at, span]) => {
            const node = document.getElementById("seek");
            return Math.abs(node.valueAsNumber - at) < 0.01 && Math.abs((node.max - node.min) * 8 - span) < 0.01;
        }""", arg=before)
        stage.press("z")
        page.keyboard.press("z")
        expect(page.locator("#zoom")).to_have_attribute("aria-pressed", "false")
        stage.press("End")
        page.wait_for_function("""() => {
            const node = document.getElementById("seek");
            return Math.abs(node.valueAsNumber - node.max) < 0.01;
        }""")
        # The temporary WAV is shorter than the chart. Check the decoder as
        # well as the timeline: a silent replay would also move the slider.
        music = page.locator("#music")
        muted = music.evaluate("node => node.muted")
        try:
            music.evaluate("node => { node.muted = true; }")
            stage.press("Space")
            page.wait_for_function("""() => {
                const track = document.getElementById("music");
                return track.error || (!track.paused && !track.seeking &&
                    track.currentTime > 0 && track.currentTime < 5);
            }""", polling=30)
            assert music.evaluate("node => !node.error"), "recovered music failed at the end of the chart"
            stage.press("Space")
            expect(page.locator("#play")).to_have_attribute("data-icon", "play")
        finally:
            music.evaluate("(node, muted) => { node.muted = muted; }", muted)
    finally:
        page.evaluate("delete document.fullscreenEnabled")
        page.set_viewport_size(size)
    print("Verified fullscreen focus, compact dialogs, focus return, key repeat, timeline zoom and replay after End.")


def library_keyboard(page: Page):
    size = page.viewport_size
    page.set_viewport_size({"width": 320, "height": 280})
    tab = page.locator('nav a[href="#library"]')
    search = page.locator("#librarySearch")
    banner = page.locator("#library .song-banner").filter(has_text="ADX")
    adx = page.locator("#library .song-card").filter(has_text="ADX").first
    level = adx.locator(".row button").first
    tab.press("Enter")
    expect(search).to_be_visible()
    page.keyboard.press("Control+f")
    expect(search).to_be_focused()
    page.keyboard.type("ADX")
    # Step through the display filter, sort order and Clear recent.
    for _ in range(4):
        page.keyboard.press("Tab")
    expect(banner).to_be_focused()
    page.keyboard.press("Tab")
    expect(level).to_be_focused()
    page.keyboard.press("Enter")
    preview(page, "ring")
    expect(page.locator("#chart")).to_have_value("basic")
    expect(page.locator("#stage")).to_be_focused()
    page.keyboard.press("v")
    expect(page.locator("#lines")).to_have_attribute("aria-pressed", "true")
    page.keyboard.press("z")
    message = page.locator("#notice")
    expect(message).to_be_visible()
    page.go_back()
    expect(search).to_have_value("ADX")
    expect(level).to_be_focused()
    expect(level).to_have_accessible_name("Basic 3 · Unary · urntt · ADX")
    expect(level).to_have_attribute("aria-current", "true")
    expect(adx.locator('[aria-current="true"]')).to_have_count(1)
    expect(level).to_be_in_viewport(ratio=1)
    assert message.evaluate("""async node => {
        await new Promise(requestAnimationFrame);
        const rect = node.getBoundingClientRect();
        const focus = document.activeElement.getBoundingClientRect();
        return rect.width > 0 && (rect.bottom <= focus.top || rect.top >= focus.bottom);
    }""")
    message.click()
    expect(message).to_be_hidden()
    expect(level).to_be_focused()
    page.keyboard.press("Shift+Tab")
    expect(banner).to_be_focused()
    page.keyboard.press("Enter")
    preview(page, "ring")
    tab.press("Enter")
    expect(banner).to_be_focused()
    expect(banner).to_be_in_viewport(ratio=1)
    # Touch a keyboard selection, then use the keyboard just after a touch.
    # The most recent activation determines whether to restore focus.
    banner.tap()
    preview(page, "ring")
    page.go_back()
    expect(banner).to_be_visible()
    expect(banner).not_to_be_focused()
    search.tap()
    level.press("Enter")
    preview(page, "ring")
    page.go_back()
    expect(level).to_be_focused()
    expect(level).to_be_in_viewport(ratio=1)
    # Opening an older package moves it to the top. Follow its identity
    # without moving focus to the package now occupying the same row.
    search.fill("")
    banners = page.locator("#library .song-banner")
    older = banners.filter(has_text="PEZ")
    older.press("Enter")
    preview(page, "lines")
    page.go_back()
    expect(banners.first).to_contain_text("PEZ")
    expect(older).to_be_focused()
    expect(older).to_be_in_viewport(ratio=1)
    page.set_viewport_size(size)
    print("Verified keyboard search, difficulty and package focus after Back and Library navigation.")


def bookmark_panel(page: Page):
    # Finish actual storage and seek requests after closing or switching the native dialog.
    result = page.evaluate("""async () => {
        const $ = id => document.getElementById(id);
        const dialog = $("panel");
        const items = $("panelContent");
        const open = id => {
            if (dialog.open) $("close").click();
            $(id).click();
        };
        const snapshot = () => [dialog.open, $("panelTitle").textContent,
            items.querySelectorAll(".row button.square").length];
        const edit = () => items.querySelector("button").onclick();
        const remove = () => items.querySelector("button.square").onclick();
        const jump = () => items.querySelector(".row button").onclick();
        const results = {};
        open("marks");
        const add = edit();
        $("close").click();
        await add;
        results.closed = !dialog.open;
        open("marks");
        results.saved = snapshot();
        const seek = jump();
        open("audio");
        await seek;
        results.mixer = snapshot();
        open("marks");
        const pending = remove();
        open("audio");
        await pending;
        results.afterRemoval = snapshot();
        open("marks");
        results.removed = snapshot();
        const late = edit();
        open("marks");
        const current = items.querySelector("button");
        current.focus();
        await late;
        results.reopened = snapshot();
        results.focus = document.activeElement === current;
        await remove();
        const button = items.querySelector("button");
        button.focus();
        await Promise.all([edit(), edit(), edit()]);
        results.burst = snapshot();
        results.burstFocus = document.activeElement === button;
        const last = items.querySelector("button.square");
        last.focus();
        await remove();
        results.afterDelete = document.activeElement === button;
        results.finished = snapshot();
        $("close").click();
        return results;
    }""")
    assert result["closed"], result
    assert result["mixer"] == [True, "Mixer & sync", 0] == result["afterRemoval"], result
    assert result["saved"] == [True, "Bookmarks", 1] == result["reopened"] == result["burst"], result
    assert result["focus"] and result["burstFocus"] and result["afterDelete"], result
    assert result["removed"] == [True, "Bookmarks", 0] == result["finished"], result
    # A long label imported by another tab must leave both actions within the dialog.
    size = page.viewport_size
    page.set_viewport_size({"width": 320, "height": 280})
    try:
        page.evaluate("""async () => {
            const db = await import("./database.mjs");
            const entry = (await db.snapshot()).entries.find(e => e.card.format === "adx");
            await db.update(entry, row => {
                const marks = [{ position: 25, label: "Unary字".repeat(19) }, { position: 27, label: "Next" }];
                row.marks = { ...row.marks, [row.selected]: marks };
                return row;
            });
        }""")
        page.locator("#marks").press("Enter")
        add = page.locator("#panelContent button").first
        remove = page.locator("#panelContent [aria-label^='Remove bookmark']")
        add.press("Enter")
        expect(remove).to_have_count(3)
        expect(add).to_be_focused()
        assert page.locator("#panelContent").evaluate("node => node.scrollWidth <= node.clientWidth")
        following = remove.last.get_attribute("aria-label")
        remove.nth(1).press("Enter")
        expect(remove).to_have_count(2)
        expect(remove.last).to_be_focused()
        expect(remove.last).to_have_attribute("aria-label", following)
        expect(remove.last).to_be_in_viewport(ratio=0.95)
        for count in [1, 0]:
            page.keyboard.press("Enter")
            expect(remove).to_have_count(count)
            expect(remove.last if count else add).to_be_focused()
        page.keyboard.press("Escape")
        expect(page.locator("#marks")).to_be_focused()
    finally:
        page.set_viewport_size(size)
    print("Verified bookmark saves, jumps, removals and focus across closed and reopened dialogs.")


def reopen_dialogs(page: Page):
    dialog = page.locator("#panel")
    # Close in the same turn, before even a paused player can finish suspending.
    result = page.evaluate("""async () => {
        const $ = id => document.getElementById(id);
        $("settings").click();
        const pending = [...$("panelContent").querySelectorAll("button")]
            .find(button => button.textContent === "Offline backups").onclick();
        const title = $("panelTitle").textContent;
        $("close").click();
        $("audio").click();
        await pending;
        return [title, $("panelTitle").textContent, $("panel").open];
    }""")
    assert result == ["Offline backups", "Mixer & sync", True], result
    # Keep the failed change queued until storage works again. No extra slider input should be needed.
    result = page.evaluate("""async () => {
        const $ = id => document.getElementById(id);
        const { flushSettings } = await import("./settings.mjs");
        const put = IDBObjectStore.prototype.put;
        let attempts = 0;
        IDBObjectStore.prototype.put = function(value, key) {
            if (this.name === "meta" && key === "settings") {
                ++attempts;
                throw new DOMException("Test quota", "QuotaExceededError");
            }
            return put.apply(this, arguments);
        };
        try {
            const music = [...$("panelContent").querySelectorAll("label.row")]
                .find(label => label.firstElementChild.textContent === "Music").control;
            const before = music.valueAsNumber;
            music.valueAsNumber = before === 42 ? 43 : 42;
            music.oninput();
            const error = await flushSettings().catch(e => e.name);
            $("close").click();
            $("settings").click();
            await [...$("panelContent").querySelectorAll("button")]
                .find(button => button.textContent === "Offline backups").onclick();
            return [before, music.valueAsNumber, attempts, error];
        } finally {
            IDBObjectStore.prototype.put = put;
        }
    }""")
    before, value, attempts, error = result
    assert attempts == 2 and error == "QuotaExceededError", result
    expect(button(page, "Retry")).to_be_focused()
    page.keyboard.press("Enter")
    expect(dialog.locator("#backup-settings")).to_be_focused()
    expect(page.locator("#notice")).to_be_hidden()
    assert page.evaluate("""async () => {
        const db = await import("./database.mjs");
        return (await db.settings()).data.music;
    }""") == value
    page.keyboard.press("Escape")
    expect(dialog).to_be_hidden()
    page.locator("#audio").press("Enter")
    page.locator("#panelContent").get_by_role("slider", name="Music", exact=True).evaluate("""async (input, before) => {
        const { flushSettings } = await import("./settings.mjs");
        input.valueAsNumber = before;
        input.oninput();
        await flushSettings();
    }""", before)
    page.keyboard.press("Escape")
    expect(dialog).to_be_hidden()
    page.locator("#settings").press("Enter")
    # Close and navigate in the same turn so the old native close event has
    # not arrived yet. The next dialog must still finish reading its data.
    switch = """(dialog, label) => {
        const open = () => {
            dialog.close();
            document.getElementById("settings").click();
            const buttons = dialog.querySelectorAll("#panelContent button");
            [...buttons].find(button => button.textContent === label).click();
        };
        open();
        if (label === "Offline use") open();
    }"""
    for name in ["Logs & diagnostics", "Offline backups", "Logs & diagnostics", "Offline use"]:
        dialog.evaluate(switch, name)
        expect(page.locator("#panelTitle")).to_have_text(name)
        if name == "Offline use":
            expect(button(page, "Ready Full app")).to_be_disabled()
        elif name == "Offline backups":
            expect(dialog.locator("#backup-library")).to_be_visible()
            assert not dialog.evaluate("node => node.classList.contains('log-view')")
        else:
            expect(button(page, "Create report")).to_be_visible()
            assert dialog.evaluate("node => node.classList.contains('log-view')")
            size = page.viewport_size
            page.set_viewport_size({"width": 320, "height": 280})
            try:
                button(page, "Refresh logs").focus()
                log = dialog.get_by_role("textbox", name="Run log")
                log.focus()
                expect(log).to_be_in_viewport(ratio=0.95)
            finally:
                page.set_viewport_size(size)
    page.keyboard.press("Escape")
    expect(dialog).to_be_hidden()
    print("Verified immediate reopening of diagnostics, backup and offline dialogs before the old close event.")


def lane_width(page: Page):
    form = page.locator("#convert")
    details = form.get_by_text("Mapping details", exact=True)
    details.tap()
    field = form.get_by_label("Lane width", exact=True)
    field.press_sequentially("1e")
    # A redraw must not replace an incomplete number with the automatic setting.
    keep = form.get_by_role("switch", name="Keep original chart")
    keep.check()
    expect(field).to_have_value("1e")
    details.tap()
    expect(field).to_be_hidden()
    submit = button(page, "Convert and check")
    submit.press("Enter")
    alert = form.get_by_role("alert")
    expect(alert).to_have_text("Enter a positive lane width or leave it blank for Auto.")
    expect(field).to_be_focused()
    expect(field).to_have_attribute("aria-invalid", "true")
    expect(field).to_have_accessible_description(alert.inner_text())
    expect(page.locator("#converted")).to_have_count(0)
    field.fill("1e-4")
    expect(alert).to_have_count(0)
    field.fill("0")
    submit.tap()
    expect(field).to_be_focused()
    expect(alert).to_be_visible()
    field.fill("")
    expect(alert).to_have_count(0)
    expect(keep).to_be_checked()
    details.tap()
    print("Verified incomplete lane widths survive redraw, get focus on error and can be cleared for Auto.")


def strategy_defaults(page: Page):
    form = page.locator("#convert")
    details = form.get_by_text("Mapping details", exact=True)
    # Toggle events are queued. Changing an option before the event arrives must keep the panel open.
    details.evaluate("""summary => {
        summary.click();
        const select = summary.closest("details").querySelector("select");
        select.focus();
        select.value = "line";
        select.dispatchEvent(new Event("change", { bubbles: true }));
    }""")
    expect(form.get_by_role("combobox", name="Lane source", exact=True)).to_be_focused(timeout=3000)

    def field(label):
        return form.get_by_role("combobox", name=label, exact=True)

    output = field("Format")
    policy = field("Strategy")
    width = form.get_by_label("Lane width", exact=True)
    hint = "Changing the strategy resets all mapping details."
    width.fill("150")
    expect(policy).to_have_accessible_description(hint)
    field("Flick").select_option("tap")
    # The same strategy can have independent overrides for both playfields.
    output.select_option("pez")
    field("Inner format").select_option("pbc")
    field("Touch").select_option("line")
    output.select_option("adx")
    expect(width).to_have_value("150")
    expect(field("Flick")).to_have_value("tap")
    output.select_option("pez")
    expect(field("Touch")).to_have_value("line")
    policy.select_option("presentation")
    expect(field("Touch")).to_have_value("")
    expect(field("Inner format")).to_have_value("pbc")
    expect(form.get_by_text(hint)).to_be_hidden()
    expect(form.get_by_role("switch", name="Keep original chart")).to_be_checked()
    output.select_option("adx")
    expect(width).to_have_value("")
    expect(field("Flick")).to_have_value("")
    expect(policy).to_have_value("presentation")
    policy.select_option("best_effort")
    details.tap()
    print("Verified strategy defaults for both layouts and retained the package options.")


def convert(page: Page, local: Path):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    page.locator("#files").set_input_files(local)
    page.locator("#checked").wait_for()
    # Move focus before the inspection worker can answer the second request.
    expect(page.locator("#checked strong")).to_have_text("Unary")
    button(page, "Validate").evaluate("""node => {
        node.click();
        document.getElementById("settings").focus();
    }""")
    expect(page.locator("#checked")).to_contain_text("1 difficulty · 0 errors · 0 missing resources")
    expect(page.locator("#settings")).to_be_focused()
    lane_width(page)
    strategy_defaults(page)
    button(page, "Convert and check").tap()
    page.locator("#converted").wait_for()
    expect(page.locator("#converted h2")).to_contain_text("Unary.adx")
    with page.expect_download() as pending:
        button(page, "Save file").tap()
    with ZipFile(pending.value.path()) as archive:
        assert archive.testzip() is None
        names = archive.namelist()
        assert any(path.endswith("maidata.txt") for path in names), names
        assert any(path.endswith("urg-source.json") for path in names), names
        chart = next(path for path in names if path.endswith("maidata.txt"))
        expected = archive.read(chart)
    button(page, "Unpack output").tap()
    expect(page.locator("#extracted")).to_contain_text("maidata.txt")
    with page.expect_download() as saved:
        button(page, chart).press("Enter")
    assert saved.value.suggested_filename == "maidata.txt"
    assert saved.value.path().read_bytes() == expected
    expect(button(page, chart)).to_be_focused()
    button(page, "Unpack").tap()
    expect(page.locator("#extracted")).to_contain_text("info.yml")
    expect(button(page, chart)).to_have_count(0)
    preview_output = button(page, "Preview output")
    preview_output.press("Enter")
    preview(page, "ring")
    page.go_back()
    expect(preview_output).to_be_focused()
    expect(preview_output).to_be_in_viewport(ratio=1)
    page.keyboard.press("Tab")
    expect(button(page, "Save file")).to_be_focused()
    page.keyboard.press("Shift+Tab")
    expect(preview_output).to_be_focused()
    # A hidden canvas can belong to the first preview. Check the touch activation and
    # page transition separately so a missed tap is distinguishable from a rendering failure.
    preview_output.evaluate("""button => {
        window.previewActivated = false;
        button.addEventListener("click", () => { window.previewActivated = true; }, { once: true });
    }""")
    preview_output.tap()
    page.wait_for_function("() => window.previewActivated")
    page.evaluate("delete window.previewActivated")
    page.locator("#player").wait_for()
    preview(page, "ring")
    print("Verified local PEZ validation, conversion, ADX download, unpacking and preview.")

    # Re-open the ADX that is still playing. Changing the reader must drop
    # the opt-in even when auto-detection selects exactly the same format.
    page.locator('nav a[href="#convert"]').tap()
    expect(preview_output).not_to_be_focused()
    button(page, "Use current chart").tap()
    output = page.get_by_role("combobox", name="Format", exact=True)
    restore = page.get_by_role("switch", name="Restore embedded original")
    source = page.get_by_role("combobox", name="Source format")
    status = page.locator("#checked [role=status]")
    expect(output).to_have_value("pez")
    expect(restore).not_to_be_checked()
    restore.check()
    expect(output).to_have_value("adx")
    source.select_option("" if source.input_value() else "adx")
    expect(output).to_have_value("pez")
    expect(restore).not_to_be_checked()
    expect(status).to_have_count(0)
    restore.check()
    expect(status).to_have_text("Restored the embedded original.")
    button(page, "Validate").tap()
    expect(status).to_have_text("Restored the embedded original.")
    # Change only the expected CRC for the stored original in the downloaded ADX.
    data = bytearray(pending.value.path().read_bytes())
    header = data.rindex(b"PK\x01\x02", 0, data.rindex(b"urg-source.json"))
    data[header + 16] ^= 1
    page.locator("#files").set_input_files({
        "name": "damaged-source.adx", "mimeType": "application/zip", "buffer": bytes(data),
    })
    expect(output).to_have_value("pez")
    expect(status).to_have_count(0)
    restore.check()
    expect(status).to_have_text("Invalid embedded original. Using the exported chart.")
    expect(output).to_have_value("pez")
    expect(page.locator("#checked")).to_contain_text("0 errors · 0 missing resources")
    page.locator("#checked summary").filter(has_text="Reading and validation").tap()
    expect(page.locator("#checked")).to_contain_text("urc.source.invalid")
    expect(page.locator("#checked")).to_contain_text("urg-source.json")
    button(page, "Unpack").tap()
    expect(page.locator("#job-state")).to_contain_text("urg-source.json")
    expect(page.locator("#extracted")).to_have_count(0)
    print("Verified a damaged original keeps the written ADX chart and its resources.")
    page.locator('nav a[href="#player"]').tap()
    preview(page, "ring")
    print("Verified explicit restoration, revalidation, reader reset and independent playback.")


def damaged_adx_levels(page: Page):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    content = BytesIO()
    with ZipFile(content, "w") as package:
        package.writestr("maidata.txt", "not a chart")
        package.writestr("A/MAIDATA.TXT", "&title=First\n&inote_3=(120){4}1,E\n")
        package.writestr("A/track.ogg", b"first track")
        package.writestr("B/maidata.txt", "also not a chart")
        package.writestr("C/maidata.txt", "&title=Last\n&inote_5=(120){4}2,E\n")
        package.writestr("C/track.ogg", b"last track")
    page.locator("#files").set_input_files({
        "name": "collection.adx", "mimeType": "application/zip", "buffer": content.getvalue(),
    })
    folder = page.get_by_role("combobox", name="Level folder")
    failure = page.locator("#job-state[role=alert]")
    convert = page.get_by_role("button", name=re.compile("^(Convert|Pack) and check$"))
    expect(failure).to_be_visible()
    expect(folder).to_have_value("")
    expect(folder.locator("option")).to_have_text([".", "A/", "B/", "C/"])
    expect(convert).to_have_count(0)
    folder.select_option("A/")
    expect(page.locator("#checked strong")).to_have_text("First")
    expect(failure).to_have_count(0)
    page.get_by_role("combobox", name="Format", exact=True).select_option("urc-archive")
    convert.tap()
    with page.expect_download() as download:
        button(page, "Save file").tap()
    with ZipFile(download.value.path()) as result:
        tracks = [result.read(name) for name in result.namelist() if name.endswith(".ogg")]
        assert tracks == [b"first track"], tracks
    folder.select_option("B/")
    expect(failure).to_be_visible()
    expect(folder).to_have_value("B/")
    expect(convert).to_have_count(0)
    expect(page.locator("#converted")).to_have_count(0)
    button(page, "Unpack").tap()
    expect(page.locator("#extracted")).to_contain_text("C/track.ogg")
    folder.select_option("C/")
    expect(page.locator("#checked strong")).to_have_text("Last")
    expect(page.locator("#extracted")).to_have_count(0)
    folder.select_option("")
    expect(failure).to_be_visible()
    page.get_by_role("combobox", name="Source format").select_option("pez")
    expect(folder).to_have_count(0)
    button(page, "Remove").tap()
    page.locator('nav a[href="#player"]').tap()
    print("Verified ADX level recovery, output isolation and whole-archive extraction after a failed read.")


def archive_downloads(page: Page):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    content = BytesIO()
    chart = (SAMPLES / "rpe" / "features" / "chart.json").read_bytes()
    long_path = "notes/" + "谱" * 60 + ".rpe.json"
    extras = [("A/info.txt", b"first"), ("B/info.txt", b"second"), ("empty.txt", b""), (long_path, chart)]
    with ZipFile(content, "w") as package:
        package.writestr("Set/maidata.txt", "&title=Archive test\n&inote_5=(120){4}1,2,3,E\n")
        for i in range(39):
            package.writestr(f"extra/{i}.txt", str(i))
        for path, data in extras:
            package.writestr(path, data)
    page.locator("#files").set_input_files({
        "name": "extras.adx", "mimeType": "application/zip", "buffer": content.getvalue(),
    })
    expect(page.locator("#checked strong")).to_have_text("Archive test")
    button(page, "Unpack").tap()
    files = page.locator("#extracted")
    rows = files.locator("li")
    more = files.get_by_role("button", name="Show more")
    first_new = rows.nth(40)
    viewport = page.viewport_size
    page.set_viewport_size({"width": 320, "height": 280})
    try:
        expect(rows).to_have_count(40)
        more.tap()
        expect(rows).to_have_count(40 + len(extras))
        expect(first_new.locator("button")).to_be_in_viewport(ratio=0.95)
    finally:
        page.set_viewport_size(viewport)
    for path, data in extras:
        item = button(page, path)
        size = f"{len(data)} B" if len(data) < 1024 else f"{len(data) / 1024:.1f} KiB"
        expect(files.locator("li").filter(has=item)).to_contain_text(size)
        with page.expect_download() as saved:
            item.press("Enter")
        name = saved.value.suggested_filename
        if path == long_path:
            assert name.startswith("谱") and name.endswith(".rpe.json") and len(name.encode()) <= 170, name
            written = {"name": name, "mimeType": "application/json", "buffer": saved.value.path().read_bytes()}
        else:
            assert name == path.split("/")[-1], name
        assert saved.value.path().read_bytes() == data
        expect(item).to_be_focused()
    page.get_by_role("combobox", name="Format", exact=True).select_option("urc")
    expect(files).to_have_count(0)
    button(page, "Unpack").tap()
    expect(rows).to_have_count(40)
    rows.last.locator("button").press("Tab")
    expect(more).to_be_focused()
    page.keyboard.press("Enter")
    expect(rows).to_have_count(40 + len(extras))
    expect(first_new).to_be_focused()
    page.keyboard.press("Tab")
    expect(first_new.locator("button")).to_be_focused()
    expect(first_new.locator("button")).to_be_in_viewport(ratio=0.95)
    button(page, "Remove").tap()
    expect(files).to_have_count(0)
    page.locator("#files").set_input_files(written)
    expect(page.locator("#checked strong")).to_have_text("URG Sample Lines")
    button(page, "Remove").tap()
    page.locator('nav a[href="#player"]').tap()
    page.locator("#player").wait_for()
    print("Verified paged downloads, duplicate basenames, empty files, long chart names and readback.")


def unindexed_bookmarks(page: Page):
    # A colon can appear in a selected filename but is not a portable library path.
    page.locator("#files").set_input_files({
        "name": "test:preview.txt", "mimeType": "text/plain",
        "buffer": b"&title=Temporary marks\n&artist=Test\n&inote_5=(120){4}1,2,E\n",
    })
    expect(page.locator("#song")).to_have_text("Temporary marks")
    wait_for_player(page)
    notice = page.locator("#notice")
    for action in ("added", "removed"):
        page.locator("#stage").press("b")
        expect(notice).to_have_text(re.compile(rf"^Bookmark {action} .* \(this preview only\)$"))
    print("Verified both bookmark notices identify changes limited to the current preview.")


def missing_media(page: Page):
    page.locator("#files").set_input_files(SAMPLES / "simai" / "features" / "maidata.txt")
    expect(page.locator("#song")).to_have_text("URG Sample Features")
    wait_for_player(page)
    page.wait_for_function("""() => {
        const range = document.getElementById("seek");
        return range.max > 2 && range.max < 120;
    }""")
    assert page.locator("#music[src], #movie[src], #illustration[src]").count() == 0
    seek = page.locator("#seek")
    seek.tap()
    page.wait_for_function("""() => {
        const range = document.getElementById("seek");
        return Math.abs(range.valueAsNumber - (Number(range.min) + Number(range.max)) / 2) < 0.1;
    }""")
    at = float(seek.input_value())
    page.locator("#play").tap()
    page.wait_for_function("at => document.getElementById('seek').valueAsNumber > at + 0.1", arg=at)
    # On slow software renderers the control bar can auto-hide between taps.
    page.locator("#stage").press("Space")
    expect(page.locator("#play")).to_have_attribute("data-icon", "play")
    print("Verified seeking, silent playback and pause without the previous song's media.")


def line_labels(page: Page):
    chart = json.loads((SAMPLES / "rpe" / "features" / "chart.json").read_bytes())
    chart["META"]["name"] = "Line labels"
    chart["judgeLineList"][0]["extended"] = {"textEvents": [
        {"startTime": [beat, 0, 1], "endTime": [beat, 0, 1], "start": text, "end": text}
        for beat, text in [(0, "A < B"), (4, "<b>Beat four</b>"), (8, "")]
    ]}
    page.locator("#files").set_input_files({
        "name": "lines.json", "buffer": json.dumps(chart).encode(), "mimeType": "application/json",
    })
    expect(page.locator("#song")).to_have_text("Line labels")
    wait_for_player(page)
    labels = page.locator("#labels")

    def seek(at, value):
        page.locator("#seek").evaluate("""(range, at) => {
            range.value = at;
            range.dispatchEvent(new Event("input"));
        }""", at)
        expect(labels).to_have_text(value)

    seek(0.5, "A < B")
    first = labels.locator("span").element_handle()
    seek(2, "<b>Beat four</b>")
    assert first.evaluate("node => node.isConnected && !node.childElementCount")
    seek(3.5, "")
    expect(labels.locator("span")).to_have_count(0)
    seek(0.5, "A < B")
    print("Verified plain text line labels, removal and reverse seeking.")


def media_notice_layout(page: Page):
    previous = page.viewport_size
    notice = page.locator("#notice")
    # Use a longer deadline while rotating. Keep the actual message from the failed decoders.
    expect(notice.locator(".notice-label")).to_contain_text("No art/video")
    page.locator("#lines").focus()
    notice.evaluate("""async node => {
        const { notice } = await import("./ui.mjs");
        const detail = node.querySelector(".notice-detail").textContent;
        const label = node.querySelector(".notice-label").textContent;
        notice(detail, 60000, label);
    }""")
    for width, height in [(320, 280), (568, 320), (390, 740), (940, 500)]:
        page.set_viewport_size({"width": width, "height": height})
        result = notice.evaluate("""async node => {
            await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
            const card = node.getBoundingClientRect();
            const game = document.getElementById("graphics").getBoundingClientRect();
            const side = Math.min(game.width, game.height);
            const center = new DOMRect(game.x + (game.width - side) / 2, game.y + (game.height - side) / 2, side, side);
            const overlaps = r => r.width && r.height && card.left < r.right && card.right > r.left
                && card.top < r.bottom && card.bottom > r.top;
            const controls = [...document.querySelectorAll("#stage button, #stage select, #controls, #result")];
            const covered = controls.filter(el => overlaps(el.getBoundingClientRect())).map(el => el.id);
            return { covered, blocked: overlaps(center), fits: card.width > 0 && card.height > 0 && card.top >= 0
                && card.left >= 0 && card.bottom <= innerHeight && card.right <= innerWidth
                && node.scrollWidth <= node.clientWidth + 1 && node.scrollHeight <= node.clientHeight + 1 };
        }""")
        assert result == {"covered": [], "blocked": False, "fits": True}, (width, height, result)
    expect(notice).to_contain_text("Music unavailable")
    expect(notice.locator('[aria-hidden="true"]')).to_contain_text("Chart ready")
    lines = page.locator("#lines")
    lines.focus()
    track = page.locator("#stage .track")
    expect(track).to_have_css("opacity", "0")
    favorite = page.locator("#favorite")
    before = favorite.bounding_box()
    notice.click()
    expect(notice).to_be_hidden()
    expect(track).to_have_css("opacity", "1")
    assert favorite.bounding_box() == before
    expect(lines).to_be_focused()
    page.set_viewport_size(previous)
    print("Verified media warnings leave the center of the playfield and controls clear in four viewports.")


def grade_clearance(page: Page, beside: bool):
    wait_for_canvas(page)
    grade = page.locator("#grade")
    expect(grade).to_have_text("CRITICAL PERFECT")
    shown_on_disc(grade)
    # Protect both edges of the judgment ring: keep the whole label inside
    # or outside the band where notes arrive, including on a paused resize.
    gap = grade.evaluate("""grade => {
        const field = document.getElementById("graphics").getBoundingClientRect();
        const x = field.x + field.width / 2;
        const y = field.y + field.height / 2;
        const radius = Math.min(field.width, field.height) * 0.402;
        const r = grade.getBoundingClientRect();
        const near = Math.hypot(Math.max(0, r.left - x, x - r.right), Math.max(0, r.top - y, y - r.bottom));
        const far = Math.hypot(Math.max(Math.abs(r.left - x), Math.abs(r.right - x)),
            Math.max(Math.abs(r.top - y), Math.abs(r.bottom - y)));
        return { inside: 1 - far / radius, outside: near / radius - 1 };
    }""")
    assert gap["outside" if beside else "inside"] >= 0.12, gap


def shown_on_disc(locator):
    # The ring's combo, and the judgment under it, are drawn into the canvas over the disc, and the page keeps their
    # elements, unseen, for assistive technology (D809). A judgment beside the score stays on the page.
    expect(locator).not_to_have_attribute("hidden", "")
    locator.page.wait_for_function("""node => node.closest("#streak") ? node.classList.contains("in-canvas")
        : node.checkVisibility()""", arg=locator.element_handle())


def quiet_grade(page: Page):
    with pending_frame(page, "open"):
        page.locator("#files").set_input_files({
            "name": "maidata.txt", "mimeType": "text/plain",
            "buffer": b"&title=Quiet passage\n&inote_5=(120){4},,1,,,,,,,,2,E\n",
        })
        expect(page.locator("#song")).to_have_text("Quiet passage")
        wait_for_player(page)
    grade = page.locator("#grade")
    stage = page.locator("#stage")

    def seek(at):
        page.locator("#seek").evaluate("""(range, at) => {
            range.value = at;
            range.dispatchEvent(new Event("input"));
        }""", at)

    seek(1.1)
    labels = page.locator("#labels .impact-grade")
    expect(labels).to_have_text("PERFECT")
    expect(grade).to_be_hidden()
    page.locator("#display").tap()
    panel = page.locator("#panelContent")
    panel.get_by_role("combobox", name="Ring judgments", exact=True).select_option("combo")
    panel.get_by_role("combobox", name="Top ring grade", exact=True).select_option("critical")
    page.locator("#close").tap()
    expect(labels).to_have_count(0)
    shown_on_disc(grade)
    expect(page.locator("#combo")).to_have_text("1")
    expect(page.locator("#score")).to_have_text("50.0000%")
    paused_score(page, "Achievement")
    original = page.viewport_size
    for width, height in [(320, 280), (390, 390), (568, 320)]:
        page.set_viewport_size({"width": width, "height": height})
        grade_clearance(page, True)
    score = page.locator("#score")
    before = score.bounding_box()
    seek(2.5)
    expect(grade).to_be_hidden()
    assert score.bounding_box() == before
    paused_score(page, "Achievement")
    seek(0)
    expect(page.locator("#streak")).to_be_hidden()
    expect(stage).to_have_accessible_description("Achievement 0.0000 %")
    expect(grade).to_be_hidden()
    seek(1.1)
    shown_on_disc(grade)
    grade_clearance(page, True)
    page.set_viewport_size({"width": 1280, "height": 720})
    grade_clearance(page, False)
    page.locator("#display").tap()
    show_score = panel.get_by_role("switch", name="Show primary ring stat", exact=True)
    show_combo = panel.get_by_role("switch", name="Show center ring stat", exact=True)
    show_score.tap()
    expect(score).to_be_hidden()
    expect(stage).to_have_accessible_description("1 COMBO")
    maximum = panel.get_by_role("switch", name="Show secondary ring stat", exact=True)
    progress = page.locator("#scoreProgress")
    expect(maximum).not_to_be_checked()
    maximum.check()
    expect(progress).to_have_text("MAX 100.0000%")
    expect(score).to_be_hidden()
    expect(stage).to_have_accessible_description("Max achievement 100.0000% 1 COMBO")
    score_color = panel.get_by_role("switch", name="Ring score color", exact=True)
    expect(score_color).not_to_be_checked()
    score_color.check()
    expect(progress).to_have_css("color", "rgb(255, 221, 132)")
    primary = panel.get_by_role("combobox", name="Primary ring stat", exact=True)
    secondary = panel.get_by_role("combobox", name="Secondary ring stat", exact=True)
    center = panel.get_by_role("combobox", name="Center ring stat", exact=True)
    expect(primary).to_have_value("achievement")
    expect(secondary).to_have_value("maximum")
    expect(center).to_have_value("combo")
    primary.select_option("classic")
    show_score.tap()
    secondary.select_option("ss_border")
    center.select_option("dx_rank")
    expect(score).to_have_text("50.00%")
    expect(score).to_have_css("color", "rgb(226, 220, 255)")
    expect(progress).to_have_css("color", "rgb(255, 221, 132)")
    score_color.uncheck()
    expect(score).not_to_have_css("color", "rgb(226, 220, 255)")
    expect(progress).to_have_text("SS 1.0000%")
    expect(page.locator("#comboLabel")).to_have_text("DX 5 STARS")
    expect(page.locator("#combo")).to_have_text("0")
    seek(0)
    expect(score).to_have_text("0.00%")
    shown_on_disc(page.locator("#combo"))
    center.select_option("critical_combo")
    expect(page.locator("#streak")).to_be_hidden()
    seek(1.1)
    expect(stage).to_have_accessible_description("CLASSIC 50.00 % SS 1.0000% 1 CP COMBO")
    primary.select_option("achievement")
    secondary.select_option("maximum")
    center.select_option("combo")
    show_score.tap()
    maximum.uncheck()
    expect(progress).to_be_hidden()
    show_combo.tap()
    expect(page.locator("#combo")).to_have_attribute("hidden", "")
    expect(stage).to_have_accessible_description("")
    page.locator("#close").tap()
    grade_clearance(page, False)
    page.set_viewport_size({"width": 568, "height": 320})
    grade_clearance(page, True)
    page.locator("#display").tap()
    show_score.tap()
    expect(stage).to_have_accessible_description("Achievement 50.0000 %")
    maximum.check()
    expect(progress).to_be_visible()
    page.locator("#close").tap()
    grade_clearance(page, True)
    page.locator("#display").tap()
    maximum.uncheck()
    show_combo.tap()
    page.locator("#close").tap()
    paused_score(page, "Achievement")
    page.set_viewport_size(original)
    for lang, label in [("zh-CN", "达成率"), ("en", "Achievement")]:
        page.locator("#settings").press("Enter")
        page.locator("#panelContent select").first.select_option(lang)
        page.keyboard.press("Escape")
        expect(page.locator("#panel")).to_be_hidden()
        paused_score(page, label)
    page.locator("#display").tap()
    panel.get_by_role("combobox", name="Ring judgments", exact=True).select_option("hit")
    panel.get_by_role("combobox", name="Top ring grade", exact=True).select_option("perfect")
    page.locator("#close").tap()
    print("Verified judgment placement, fading, localized scores and the score before the first note.")


def damaged_media(page: Page):
    files = page.locator("#files")
    files.set_input_files(SAMPLES / "rpe" / "features" / "chart.json")
    expect(page.locator("#song")).to_have_text("URG Sample Lines")
    notice = page.locator("#notice")
    expect(notice).to_contain_text("Music unavailable")
    expect(notice).to_contain_text("Artwork unavailable")
    wait_for_player(page)
    chart = SAMPLES / "simai" / "features" / "maidata.txt"
    files.set_input_files([
        {"name": chart.name, "buffer": chart.read_bytes(), "mimeType": "text/plain"},
        {"name": "track.ogg", "buffer": b"broken", "mimeType": "audio/ogg"},
        {"name": "pv.mp4", "buffer": b"broken", "mimeType": "video/mp4"},
        {"name": "bg.png", "buffer": b"broken", "mimeType": "image/png"},
    ])
    expect(page.locator("#song")).to_have_text("URG Sample Features")
    expect(notice).to_contain_text("Video unavailable")
    expect(notice).to_contain_text("Artwork unavailable")
    expect(notice).to_contain_text("Music unavailable")
    expect(page.locator("#movie")).to_be_hidden()
    expect(page.locator("#illustration")).to_be_hidden()
    expect(page.locator("#cover")).to_have_attribute("src", "./icon.svg")
    wait_for_player(page)
    page.locator("#seek").tap()
    page.wait_for_function("() => document.getElementById('seek').valueAsNumber > 2")
    media_notice_layout(page)
    page.locator("#settings").press("Enter")
    button(page, "Logs & diagnostics").tap()
    panel = page.locator("#panelContent")
    expect(panel).to_contain_text("Current chart media")
    for message in ["Music unavailable", "Video unavailable", "Artwork unavailable"]:
        expect(panel).to_contain_text(message)
    expect(panel).not_to_contain_text("track.ogg")
    expect(panel).not_to_contain_text("bg.png")
    expect(panel).not_to_contain_text("pv.mp4")
    page.keyboard.press("Escape")
    expect(page.locator("#panel")).to_be_hidden()
    print("Verified simultaneous media failures remain readable in diagnostics after dismissal.")


def damaged_package(page: Page):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    # Damage a referenced entry without changing its directory record.
    content = BytesIO()
    original = b"packaged music bytes"
    with ZipFile(content, "w") as package:
        package.writestr("info.yml", "name: Broken entry\nchart: chart.json\nmusic: media/music.ogg\n"
                        "illustration: illustration.png\n")
        package.write(SAMPLES / "rpe" / "features" / "chart.json", "chart.json")
        package.writestr("media/music.ogg", original)
        package.writestr("illustration.png", b"intact artwork")
    data = bytearray(content.getvalue())
    data[data.index(original)] ^= 1
    broken = {"name": "broken.pez", "mimeType": "application/zip", "buffer": bytes(data)}
    files = page.locator("#files")
    files.set_input_files(broken)
    checked = page.locator("#checked")
    expect(checked).to_contain_text("1 error · 0 missing resources")
    checked.locator("summary").filter(has_text="Reading and validation").tap()
    expect(checked).to_contain_text("wasm.unreadable_resource")
    expect(checked).to_contain_text("media/music.ogg")
    button(page, "Convert and check").tap()
    expect(page.locator("#job-state")).to_contain_text("media/music.ogg")
    expect(page.locator("#job-state")).to_contain_text("replacement file")
    expect(page.locator("#converted")).to_have_count(0)

    # A plain chart contains references but never copies a damaged file.
    output = page.get_by_role("combobox", name="Format", exact=True)
    output.select_option("urc")
    button(page, "Convert and check").tap()
    with page.expect_download() as pending:
        button(page, "Save file").tap()
    paths = [resource["path"] for resource in json.loads(pending.value.path().read_bytes())["resources"]]
    assert "media/music.ogg" in paths
    output.select_option("pez")
    button(page, "Convert and check").tap()
    expect(page.locator("#job-state")).to_contain_text("media/music.ogg")
    expect(page.locator("#converted")).to_have_count(0)

    # A flat picker may supply a unique nested resource by basename.
    repair = {"name": "music.ogg", "mimeType": "audio/ogg", "buffer": b"replacement audio"}
    files.set_input_files([repair, broken])
    expect(checked).to_contain_text("0 errors · 0 missing resources")
    expect(checked.locator("summary").filter(has_text="Reading and validation")).to_have_count(0)
    output.select_option("urc-archive")
    button(page, "Pack and check").tap()
    with page.expect_download() as pending:
        button(page, "Save file").tap()
    with ZipFile(pending.value.path()) as archive:
        assert archive.testzip() is None
        assert archive.read("media/music.ogg") == repair["buffer"]
        assert archive.read("illustration.png") == b"intact artwork"
    page.locator('nav a[href="#player"]').tap()
    page.locator("#player").wait_for()
    print("Verified plain chart recovery and packaging after replacing damaged nested music.")


def missing_pez_media(page: Page):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    content = BytesIO()
    with ZipFile(content, "w") as package:
        package.writestr("Song/info.yml", "name: Missing files\nchart: chart.json\nmusic: audio/mix.ogg\n"
                        "illustration: art/cover.png\nunlockVideo: intro/opening.mp4\n")
        package.write(SAMPLES / "rpe" / "features" / "chart.json", "Song/chart.json")
    source = {"name": "missing.pez", "mimeType": "application/zip", "buffer": content.getvalue()}
    music = {"name": "mix.ogg", "mimeType": "audio/ogg", "buffer": b"added music"}
    art = {"name": "cover.png", "mimeType": "image/png", "buffer": b"added art"}
    video = {"name": "opening.mp4", "mimeType": "video/mp4", "buffer": b"added video"}
    files = page.locator("#files")
    checked = page.locator("#checked")
    collision = BytesIO()
    with ZipFile(collision, "w") as package:
        package.writestr("info.yml", "name: Ambiguous\nmusic: a/mix.ogg\nillustration: b/mix.ogg\n")
        package.write(SAMPLES / "rpe" / "features" / "chart.json", "chart.json")
        package.writestr("b/mix.ogg", b"existing file")
    files.set_input_files([{**source, "buffer": collision.getvalue()}, music])
    expect(page.locator("#job-state")).to_contain_text("mix.ogg")
    expect(page.locator("#job-state")).to_contain_text("more than one path")
    expect(page.locator("#converted")).to_have_count(0)
    files.set_input_files(source)
    expect(checked).to_contain_text("0 errors · 3 missing resources")
    expect(checked).to_contain_text("audio/mix.ogg")
    files.set_input_files([source, music])
    expect(checked).to_contain_text("0 errors · 2 missing resources")
    # The separate credits panel still lists the supplied music.
    expect(checked.get_by_text("art/cover.png, intro/opening.mp4", exact=True)).to_be_visible()
    files.set_input_files([music, art, source, video])
    expect(checked).to_contain_text("0 errors · 0 missing resources")
    expect(checked.locator("summary").filter(has_text="Reading and validation")).to_have_count(0)
    page.get_by_role("combobox", name="Format", exact=True).select_option("pez")
    button(page, "Convert and check").tap()
    with page.expect_download() as pending:
        button(page, "Save file").tap()
    with ZipFile(pending.value.path()) as archive:
        assert archive.testzip() is None
        assert archive.read("audio/mix.ogg") == music["buffer"]
        assert archive.read("art/cover.png") == art["buffer"]
        assert archive.read("intro/opening.mp4") == video["buffer"]
        assert b"intro/opening.mp4" in archive.read("info.yml")
    page.locator('nav a[href="#player"]').tap()
    page.locator("#player").wait_for()
    print("Verified recovery of missing PEZ music, artwork and unlock video.")


def pez_without_info(page: Page):
    content = BytesIO()
    with ZipFile(content, "w") as package:
        package.write(SAMPLES / "rpe" / "features" / "chart.json", "Song/chart.json")
    source = {"name": "song.PEZ", "mimeType": "application/zip", "buffer": content.getvalue()}
    files = page.locator("#files")
    files.set_input_files(source)
    expect(page.locator("#song")).to_have_text("URG Sample Lines")
    wait_for_player(page)
    expect(page.locator("#lines")).to_have_attribute("aria-pressed", "true")
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    files.set_input_files(source)
    expect(page.locator("#checked strong")).to_have_text("URG Sample Lines")
    reader = page.get_by_role("combobox", name="Source format")
    expect(reader).to_have_value("")
    reader.select_option("urc")
    expect(page.locator("#job-state")).to_contain_text("urc.json")
    reader.select_option("")
    expect(page.locator("#checked strong")).to_have_text("URG Sample Lines")
    expect(page.get_by_role("switch", name="Restore embedded original")).to_be_visible()
    page.get_by_role("combobox", name="Format", exact=True).select_option("urc-archive")
    button(page, "Pack and check").tap()
    with page.expect_download() as pending:
        button(page, "Save file").tap()
    with ZipFile(pending.value.path()) as archive:
        assert archive.testzip() is None
        assert b"URG Sample Lines" in archive.read("urc.json")
    page.locator('nav a[href="#player"]').tap()
    page.locator("#player").wait_for()
    print("Verified PEZ detection without metadata, manual override and URC download.")


def strict_export_diagnostics(page: Page):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    source = b"150\nbp 0 120\nbp 64 0.00012\nbp 64.000001 120\nn1 0 65 0 1 0\n"
    page.locator("#files").set_input_files({"name": "close.pec", "mimeType": "text/plain", "buffer": source})
    expect(page.locator("#checked")).to_contain_text("close.pec")
    page.get_by_role("combobox", name="Format", exact=True).select_option("pec")
    policy = page.get_by_role("combobox", name="Strategy", exact=True)
    policy.select_option("strict")
    button(page, "Convert and check").tap()
    alert = page.locator("#job-state[role=alert]")
    expect(alert).to_contain_text("pec.export.phira_beat_collision")
    expect(alert).to_contain_text("64 and 64.000001")
    expect(page.locator("#converted")).to_have_count(0)
    for language, code in [("Language", "zh-CN"), ("语言", "en")]:
        page.locator("#settings").tap()
        page.get_by_role("combobox", name=language, exact=True).select_option(code)
        page.locator("#close").tap()
        expect(alert).to_contain_text("64 and 64.000001")
        expect(alert).to_contain_text("pec.export.phira_beat_collision")
        if code == "zh-CN":
            expect(alert).to_contain_text("不同拍位")
        else:
            expect(alert).not_to_contain_text("不同拍位")
    policy.select_option("best_effort")
    expect(alert).to_have_count(0)
    button(page, "Convert and check").tap()
    expect(page.locator("#converted h2")).to_have_text(re.compile(r"^close\.pec · "))
    with page.expect_download() as pending:
        button(page, "Save file").tap()
    assert pending.value.suggested_filename == "close.pec"
    button(page, "Remove").tap()
    page.locator('nav a[href="#library"]').tap()
    page.locator("#library").wait_for()
    print("Verified both languages and a clean retry after a strict PEC export failure.")


def timing_links(page: Page):
    page.locator('nav a[href="#convert"]').tap()
    button(page, "Choose chart and media").wait_for()
    page.locator("#files").set_input_files(SAMPLES / "majsimai" / "features" / "maidata.txt")
    expect(page.locator("#checked strong")).to_have_text("URG Sample Paths")
    form = page.locator("#convert")
    form.get_by_role("combobox", name="Format", exact=True).select_option("urc-archive")
    form.get_by_role("combobox", name="Add playfield").select_option("lines")
    button(page, "Pack and check").tap()
    results = page.locator("#converted")
    expect(results.locator(".verification")).to_have_count(2)
    # Both layouts of this URC have an exact match at the first rank, before audio time zero.
    for field, layout, label in [("lines", "Falling", "Start"), ("ring", "Ring", "End")]:
        row = results.get_by_role("group", name=f"master · {layout}", exact=True)
        link = row.get_by_role("button", name=f"{label} 0 ms · #1", exact=True)
        link.tap()
        page.locator("#player").wait_for()
        expect(page.locator("#chart")).to_have_value("master")
        expect(page.locator("#" + field)).to_have_attribute("aria-pressed", "true")
        expect(page.locator("#mapped")).to_be_hidden()
        position = "() => Math.abs(document.getElementById('seek').valueAsNumber + 0.25) < 1e-6"
        page.wait_for_function(position)
        tab = page.locator('nav a[href="#convert"]')
        tab.tap()
        expect(link).to_be_visible()
        expect(link).not_to_be_focused()
        link.press("Enter")
        page.locator("#player").wait_for()
        expect(page.locator("#" + field)).to_have_attribute("aria-pressed", "true")
        page.wait_for_function(position)
        if field == "lines":
            page.go_back()
        else:
            tab.press("Enter")
        expect(link).to_be_focused()
        expect(link).to_be_in_viewport(ratio=1)
    print("Verified both native URC layouts, exact pre-roll and keyboard return to the matching timing row.")


def chart_selection(page: Page, url: str):
    """Unblock earlier reads only after another file or page has taken their place."""
    def chart(title):
        return {
            "name": title + ".txt", "mimeType": "text/plain",
            "buffer": f"&title={title}\n&inote_5=(120){{4}}1,2,3,E\n".encode(),
        }

    page.goto(url + "#convert")
    page.reload()
    files = page.locator("#files")
    convert = page.locator('nav a[href="#convert"]')
    player = page.locator('nav a[href="#player"]')
    checked = page.locator("#checked strong")
    with page.expect_file_chooser() as picker:
        button(page, "Choose chart and media").tap()
    picker.value.set_files(chart("Convert"))
    expect(checked).to_have_text("Convert")
    with page.expect_file_chooser() as picker:
        player.tap()
    with chart_startup(page, "Converter preview") as mark:
        picker.value.set_files(chart("Preview"))
        mark("files set")
        expect(page.locator("#player")).to_be_visible()
        expect(page.locator("#song")).to_have_text("Preview")
        mark("ready")
    # Dispatch the actual event. Assigning worker.onmessageerror can create an ordinary property
    # instead of subscribing to it, and calling that property in a test would miss the failure.
    page.evaluate("""() => {
        const post = Worker.prototype.postMessage;
        Worker.prototype.postMessage = function(data, ...args) {
            if (data.type !== "open") return post.call(this, data, ...args);
            Worker.prototype.postMessage = post;
            queueMicrotask(() => this.dispatchEvent(new MessageEvent("messageerror")));
        };
    }""")
    files.set_input_files(chart("Interrupted"))
    expect(page.locator("#notice")).to_contain_text("Reopen the chart")
    expect(page.locator("#open")).to_be_enabled()
    expect(page.locator("#song")).to_have_text("Preview")
    page.evaluate("""() => {
        const read = File.prototype.arrayBuffer;
        window.restoreRead = () => { File.prototype.arrayBuffer = read; };
        window.reads = [];
        File.prototype.arrayBuffer = async function() {
            window.reads.push(this.name);
            const bytes = await read.call(this);
            if (this.name === "First.txt") await new Promise(resolve => { window.releaseFile = resolve; });
            return bytes;
        };
    }""")

    def start():
        files.set_input_files(chart("First"))
        page.wait_for_function("() => !!window.releaseFile")

    def release():
        # Let all continuations of the pending File read run before checking the chosen chart.
        page.evaluate("""() => new Promise(resolve => {
            window.releaseFile();
            delete window.releaseFile;
            setTimeout(resolve, 0);
        })""")

    start()
    convert.tap()
    expect(checked).to_have_text("Convert")
    release()
    expect(checked).to_have_text("Convert")

    start()
    files.set_input_files(chart("Latest"))
    expect(checked).to_have_text("Latest")
    release()
    expect(checked).to_have_text("Latest")

    # Deliver another picker result while the previous validation is keeping the form inert.
    page.evaluate("""async () => {
        const { Client } = await import(new URL("./client.mjs", document.baseURI).href);
        const call = Client.prototype.call;
        Client.prototype.call = async function(type, ...args) {
            if (type === "inspect") {
                Client.prototype.call = call;
                await new Promise(resolve => { window.releaseCheck = resolve; });
            }
            return call.call(this, type, ...args);
        };
    }""")
    files.set_input_files(chart("Validating"))
    page.wait_for_function("() => !!window.releaseCheck")
    expect(page.locator("#job-state")).to_contain_text("Validating")
    files.set_input_files(chart("During validation"))
    page.evaluate("() => window.releaseCheck()")
    expect(checked).to_have_text("During validation")

    page.evaluate("""() => {
        const request = window.fetch;
        window.fetch = async (...args) => {
            if (String(args[0]).endsWith("/Unary.pez")) {
                window.fetch = request;
                window.sampleSignal = args[1]?.signal;
                await new Promise(resolve => { window.releaseSample = resolve; });
            }
            return request(...args);
        };
    }""")
    button(page, "Unary · PEZ").tap()
    page.wait_for_function("() => !!window.releaseSample")
    files.set_input_files(chart("Local"))
    expect(checked).to_have_text("Local")
    assert page.evaluate("() => { window.releaseSample(); return window.sampleSignal.aborted; }")
    player.tap()
    expect(page.locator("#player")).to_be_visible()
    start()
    files.set_input_files(chart("Second"))
    expect(page.locator("#song")).to_have_text("Second")
    wait_for_player(page)
    release()
    expect(page.locator("#loading")).to_be_hidden()
    expect(page.locator("#song")).to_have_text("Second")
    # Drop an unsorted loose selection. The drag store is no longer available after drop returns.
    source = chart("Dropped")
    attachments = [
        {"name": name, "mimeType": "application/octet-stream", "buffer": name.encode()}
        for name in ("track.ogg", "bg.png")
    ]
    page.evaluate("""files => {
        const data = new DataTransfer();
        for (const [name, content] of files) data.items.add(new File([content], name));
        const drop = new Event("drop", { bubbles: true, cancelable: true });
        Object.defineProperty(drop, "dataTransfer", { value: data });
        document.dispatchEvent(drop);
        data.items.clear();
    }""", [[file["name"], file["buffer"].decode()] for file in [attachments[0], source, attachments[1]]])
    expect(page.locator("#song")).to_have_text("Dropped")
    panel = page.locator("#panelContent")
    page.locator("#display").tap()
    button(page, "Play skins").tap()
    button(page, "Presets").tap()
    panel.get_by_role("combobox", name="Apply to", exact=True).select_option("chart")
    panel.get_by_placeholder("New preset name").fill("Sidecars")
    button(page, "Copy current preset and apply").tap()
    expect(panel.locator(".skin-heading")).to_contain_text("Sidecars")
    page.locator("#close").tap()
    library = page.locator('nav a[href="#library"]')
    library.tap()
    card = page.locator("#library .song-banner").filter(has_text="Dropped")
    expect(card).to_contain_text("Temporary")
    with page.expect_file_chooser() as picker:
        card.tap()
    convert.tap()
    expect(checked).to_have_text("Local")
    page.evaluate("window.reads.length = 0")
    picker.value.set_files([source, *attachments])
    assert page.evaluate("window.reads") == []
    expect(checked).to_have_text("Local")
    page.evaluate("window.restoreRead()")

    library.tap()
    with page.expect_file_chooser() as picker:
        card.tap()
    picker.value.set_files([source, attachments[0], {**attachments[1], "buffer": b"xx.png"}])
    expect(page.locator("#notice")).to_contain_text("matching original files")
    expect(card).to_be_visible()
    with page.expect_file_chooser() as picker:
        card.tap()
    picker.value.set_files([*reversed(attachments), source])
    expect(page.locator("#player")).to_be_visible()
    expect(page.locator("#song")).to_have_text("Dropped")
    page.locator("#display").tap()
    button(page, "Play skins").tap()
    expect(panel.locator(".skin-heading")).to_contain_text("Sidecars")
    page.locator("#close").tap()
    print("Verified preview, competing selections, drop and chart presets across reordered sidecars.")


def remove_samples(page: Page, url: str):
    page.locator("#settings").tap()
    button(page, "Offline use").tap()
    button(page, "Remove sample cache").tap()
    expect(button(page, "Download Both Unary samples")).to_be_enabled()
    expect(button(page, "Ready Full app")).to_be_disabled()
    page.locator("#close").tap()
    # Reopening the same hash does not dispatch hashchange. Force a fresh offline launch in that case.
    target = url + "#unary-pez"
    if page.url == target:
        page.reload()
    else:
        page.goto(target)
    page.locator("#library").wait_for()
    expect(page.locator("#notice")).to_contain_text("Settings → Offline use")
    print("Verified recovery guidance for a missing sample after removing just the sample cache.")


def missing_shell(page: Page):
    # This is the throwaway profile's last check. Evict one required module
    # and then the HTML while the server is down. Neither view can rely on JS.
    for name in ["app.mjs", "index.html"]:
        removed = page.evaluate("""async name => {
            const cache = await caches.open((await caches.keys())[0]);
            const key = (await cache.keys()).find(request => new URL(request.url).pathname.endsWith("/" + name));
            return cache.delete(key);
        }""", name)
        assert removed, name
        response = page.reload()
        assert response and response.from_service_worker
        if name == "app.mjs":
            assert response.ok
            expect(page.locator("#startup")).to_be_visible()
            expect(page.locator("#startup p[lang=en]")).to_be_visible()
            expect(page.locator("#startup")).to_contain_text("reload")
            expect(page.locator("#top")).to_be_hidden()
        else:
            assert response.status == 503 and response.headers["cache-control"] == "no-store"
            expect(page.locator("body")).to_contain_text("Offline use")
    print("Verified recovery instructions with a missing module and a missing start page.")


def storage(page: Page, url: str):
    page.goto(url + "/player/storage.html")
    page.locator("#run").click()
    result = page.locator("#result")
    expect(result).to_contain_text(re.compile(r"^(Failed:|All )"), timeout=120000)
    assert result.inner_text() == "All browser storage tests passed.", result.inner_text()
    print(f"Verified {page.locator('#results li').count()} browser storage checks including migration and restore.")


def video(page: Page, url: str):
    page.goto(url + "/player/video.html")
    button(page, "Test video").tap()
    page.wait_for_function("""() => {
        const status = document.getElementById("result").textContent;
        return status && !document.getElementById("run").disabled;
    }""")
    status = page.locator("#result").inner_text()
    assert status == "All browser video tests passed", status
    print(f"Verified {page.locator('#results li').count()} decoded video and synchronization checks.")


def watch_paused_seeks(page: Page):
    # Snapshot decoder flags and positions only. URLs, error text and file names stay local.
    page.evaluate("""() => {
        const tracks = ["music", "movie"].map(id => document.getElementById(id));
        const range = document.getElementById("seek");
        const recent = [];
        const controller = new AbortController();
        const state = node => [node.currentTime, node.duration, node.readyState, node.networkState,
            node.paused, node.seeking, node.error?.code ?? 0];
        const record = ({ target, type }) => {
            recent.push([target.id, type, range.valueAsNumber, range.disabled, ...tracks.map(state)]);
            if (recent.length > 16) recent.shift();
        };
        const options = { signal: controller.signal };
        range.addEventListener("input", record, options);
        for (const track of tracks) {
            for (const event of ["loadstart", "loadedmetadata", "durationchange", "loadeddata", "seeking",
                "seeked", "canplay", "error", "stalled", "emptied"]) {
                track.addEventListener(event, record, options);
            }
        }
        window.seekStatus = () => {
            record({target: range, type: "snapshot"});
            return recent;
        };
        window.stopSeekWatch = () => controller.abort();
    }""")


def wait_for_paused_seek(page: Page, seconds: float, music_only: bool = False):
    try:
        page.wait_for_function("""([at, audio]) => {
            const tracks = audio ? ["music"] : ["music", "movie"];
            return tracks.every(id => {
                const media = document.getElementById(id);
                return media.paused && !media.seeking && media.readyState >= 2 &&
                    Math.abs(media.currentTime - at) < 0.01;
            });
        }""", arg=[seconds, music_only])
    except Exception:
        if not page.is_closed():
            print(
                f"Seek to {seconds} (target, event, input, disabled, then music and video"
                " [position, duration, ready, network, paused, seeking, error])",
                page.evaluate("() => window.seekStatus()"),
            )
        raise


@contextmanager
def chart_startup(page: Page, source: str):
    # Keep the last completed step even when the page stops responding.
    # Only report fixed labels and elapsed time, never URLs or browser error messages.
    # Observe the promises without replacing them or queueing any extra worker operations.
    page.evaluate("""async () => {
        const restore = [];
        const report = label => console.debug("urg-start " + label);
        window.stopStartupTrace = () => {
            for (const clean of restore) clean();
            delete window.stopStartupTrace;
        };
        const patch = (target, key, observe) => {
            const original = target[key];
            target[key] = function(...args) {
                return observe.call(this, original, args);
            };
            restore.push(() => { target[key] = original; });
        };
        patch(Response.prototype, "blob", function(read, args) {
            const type = this.headers.get("Content-Type")?.split("/")[0];
            if (type !== "audio" && type !== "video") return read.apply(this, args);
            report(type + " start");
            const result = read.apply(this, args);
            result.then(() => report(type + " done"), () => report(type + " failed"));
            return result;
        });
        patch(Worker.prototype, "postMessage", function(post, args) {
            if (args[0]?.type === "open") {
                report("open sent");
                const serial = args[0].serial;
                const reply = ({ data }) => {
                    if (data.compiled) report("module");
                    if (data.serial === serial) report("open reply");
                };
                this.addEventListener("message", reply, true);
                restore.push(() => this.removeEventListener("message", reply, true));
            }
            return post.apply(this, args);
        });
        for (const [file, name, methods] of [
            ["player", "Player", ["open"]],
            ["library", "Library", ["preferred", "opened"]],
            ["skins", "LocalSkins", ["restore"]],
            ["media", "Mixer", ["load"]],
        ]) {
            const module = await import(new URL("./" + file + ".mjs", document.baseURI).href);
            for (const method of methods) {
                patch(module[name].prototype, method, function(original, args) {
                    report(method + " start");
                    const result = original.apply(this, args);
                    result.then(() => report(method + " done"), () => report(method + " failed"));
                    return result;
                });
            }
        }
    }""")
    start = time.monotonic()
    steps = []

    def mark(label):
        steps.append(f"{label} +{time.monotonic() - start:.3f}s")

    def trace(message):
        match = re.fullmatch(
            r"urg-start (open sent|module|open reply|(?:open|preferred|opened|restore|load|audio|video) "
            r"(?:start|done|failed))",
            message.text,
        )
        if match:
            mark(match[1])

    listeners = {
        "console": trace,
        "pageerror": lambda _: mark("page error"),
        "worker": lambda _: mark("worker"),
        "request": lambda request: mark("wasm requested") if request.url.endswith(".wasm") else None,
        "requestfinished": lambda request: mark("wasm downloaded") if request.url.endswith(".wasm") else None,
        "requestfailed": lambda request: mark("request failed (" + request.resource_type + ")"),
        "crash": lambda _: mark("page crashed"),
    }
    for event, callback in listeners.items():
        page.on(event, callback)
    try:
        yield mark
    finally:
        elapsed = time.monotonic() - start
        print(f"{source} startup from file selection ({elapsed:.3f}s):", ", ".join(steps), flush=True)
        for event, callback in listeners.items():
            page.remove_listener(event, callback)
    page.evaluate("() => window.stopStartupTrace()")


def open_video(page: Page, url: str, clip: Path, *, stalled=False):
    # Exercise the actual player and worker with the same numbered frames as the mixer test.
    track = BytesIO()
    with wave.open(track, "wb") as sound:
        sound.setparams((1, 2, 8000, 32000, "NONE", "not compressed"))
        sound.writeframes(bytes(64000))
    page.goto(url + "/player/")
    page.locator("#library").wait_for()
    watch_paused_seeks(page)
    chart = SAMPLES / "simai" / "features" / "maidata.txt"
    data = chart.read_bytes()
    if clip.suffix == ".mp4":
        # Give the second difficulty the same video and music.
        data += b"\n&lv_5=8\n&inote_5=(120){4}1,2,3,4,5,6,7,8,E\n"
    if stalled:
        page.evaluate("""() => {
            const original = Response.prototype.blob;
            window.stalled = [];
            Response.prototype.blob = function(...args) {
                const type = this.headers.get("Content-Type");
                if (!["audio/wav", "video/webm"].includes(type)) return original.apply(this, args);
                window.stalled.push(type);
                return new Promise(() => {});
            };
        }""")
    with chart_startup(page, "Stalled media" if stalled else "Video") as mark:
        page.locator("#files").set_input_files([
            {"name": chart.name, "buffer": data, "mimeType": "text/plain"},
            {"name": "track.wav", "buffer": track.getvalue(), "mimeType": "audio/wav"},
            {"name": "pv" + clip.suffix, "buffer": clip.read_bytes(), "mimeType": "video/" + clip.suffix[1:]},
        ])
        mark("files set")
        expect(page.locator("#song")).to_have_text("URG Sample Features")
        mark("title")
        wait_for_player(page)
        mark("ready")


def stalled_responses(page: Page, url: str, clip: Path):
    open_video(page, url, clip, stalled=True)
    assert sorted(page.evaluate("window.stalled")) == ["audio/wav", "video/webm"]
    page.locator("#seek").evaluate("""node => {
        node.valueAsNumber = 1.25;
        node.dispatchEvent(new Event("input", { bubbles: true }));
    }""")
    wait_for_paused_seek(page, 1.25)
    expect(page.locator("#movie")).to_be_visible()
    print("Verified paused music and video seeks when both local response bodies stall.")


def extra_video_controls(page: Page, url: str, clip: Path):
    # A PEZ video is placed on the stage, independently of the ordinary background movie.
    note = {"type": 1, "startTime": [8, 0, 1], "endTime": [8, 0, 1], "positionX": 0, "above": 1}
    chart = {
        "META": {"RPEVersion": 150, "offset": 0, "name": "Video overlays"},
        "BPMList": [{"bpm": 60, "startTime": [0, 0, 1]}],
        "judgeLineList": [{"notes": [note]}],
    }
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        archive.writestr("chart.json", json.dumps(chart))
        archive.writestr("info.yml", "name: Video overlays\nchart: chart.json\n")
        archive.writestr("extra.json", json.dumps({"bpm": 60, "videos": [{"time": [0, 0, 1], "path": "note.webm"}]}))
        archive.writestr("note.webm", clip.read_bytes())
    def open_chart():
        page.goto(url + "/player/")
        page.locator("#library").wait_for()
        # Observe even a short-lived attachment before the library visit finishes.
        page.evaluate("""() => {
            window.videoStarts = 0;
            const { set } = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "src");
            Object.defineProperty(HTMLMediaElement.prototype, "src", { set(value) {
                if (this instanceof HTMLVideoElement && value) window.videoStarts++;
                set.call(this, value);
            } });
        }""")
        page.locator("#files").set_input_files({
            "name": "layer.pez", "mimeType": "application/zip", "buffer": data.getvalue(),
        })
        expect(page.locator("#song")).to_have_text("Video overlays")
        wait_for_player(page)
        page.locator("#seek").evaluate("""node => {
            node.valueAsNumber = 1.5;
            node.dispatchEvent(new Event("input", { bubbles: true }));
        }""")

    open_chart()
    ready = """() => {
        const video = document.querySelector("#extras video");
        return video?.readyState >= 2 && !video.seeking && video.paused && !video.parentElement.hidden
            && Math.abs(video.currentTime - 1.5) < 0.03;
    }"""
    page.wait_for_function(ready)
    page.locator("#display").tap()
    toggle = page.get_by_role("switch", name="Background video", exact=True)
    toggle.uncheck()
    expect(page.locator("#extras video[src]")).to_have_count(0)
    toggle.check()
    page.wait_for_function(ready)
    brightness = page.get_by_role("slider", name="Background", exact=True)
    brightness.press("Home")
    expect(page.locator("#extras video[src]")).to_have_count(0)
    brightness.press("ArrowRight")
    page.wait_for_function(ready)
    skip = page.get_by_role("switch", name="Skip video for this chart", exact=True)
    scope = page.locator(".view-scope[data-key=brightness]")
    skip.check()
    expect(page.locator("#extras video[src]")).to_have_count(0)
    scope.tap()
    expect(scope).to_have_text("This chart")
    assert page.evaluate("window.videoStarts") >= 3
    open_chart()
    expect(page.locator("#extras video")).to_have_count(1)
    assert page.evaluate("window.videoStarts") == 0
    page.locator("#display").tap()
    expect(toggle).to_be_checked()
    expect(skip).to_be_checked()
    expect(scope).to_have_text("This chart")
    brightness.press("End")
    expect(page.locator("#backdrop")).to_have_css("--brightness", "1")
    toggle.uncheck()
    skip.uncheck()
    scope.tap()
    expect(scope).to_have_text("Global")
    expect(brightness).to_have_value("1")
    assert page.evaluate("window.videoStarts") == 0
    toggle.check()
    page.wait_for_function(ready)
    print("Verified PEZ video settings across chart visits, device preferences and paused seeks.")


def sparse_video_seeks(page: Page, url: str, clip: Path, *, delayed: bool = False):
    open_video(page, url, clip)
    mp4 = clip.suffix == ".mp4"
    page.evaluate("""async () => {
        const { frameNumber } = await import("./video-frames.mjs");
        const movie = document.getElementById("movie");
        const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
        window.sparsePicture = () => {
            const held = document.querySelector("#movie ~ canvas:not([hidden])");
            if (!held && (movie.hidden || movie.seeking || movie.readyState < 2)) return;
            return frameNumber(context, held ?? movie);
        };
    }""")
    # Three seconds of pictures with a four-second WAV and nine seconds of muted Opus or AAC.
    # Start in the tail so a decoder retaining the *previous* picture cannot pass.
    samples = [(3.6, 179), (1.3, 67), (0.75, 42), (2.966, 174), (2.997, 179), (1.5, 87)]
    if delayed:
        # Also approach frame 174 from its immediate predecessor. A delayed
        # callback for 161 must not satisfy the new seek after seeked.
        samples.extend([(2.695, 161), (2.966, 174)])
        # Check every picture, including samples wholly covered by another
        # sample's decode interval. A correct mediaTime alone is insufficient.
        samples.extend(((frame + 0.75) / 60, frame) for frame in SPARSE_FRAMES)
        samples = [(seconds + 0.25, frame) for seconds, frame in samples] + [(0.125, None), (0.28, 1)]
        original = page.locator("#movie").get_attribute("src")
        assert original
    elif mp4:
        # Without an empty edit FFmpeg can include decode lead-in in mdhd.
        # Seek backwards as well, including the first picture.
        samples = [(3.6, 179)] + [((frame + 0.75) / 60, frame) for frame in reversed(SPARSE_FRAMES)]
    for seconds, expected in samples:
        page.locator("#seek").evaluate("""(node, target) => {
            node.valueAsNumber = target;
            node.dispatchEvent(new Event("input", { bubbles: true }));
        }""", seconds)
        wait_for_paused_seek(page, seconds, music_only=True)
        if expected is None:
            expect(page.locator("#movie")).to_be_hidden()
            chart = page.locator("#chart")
            target = "master" if chart.input_value() == "expert" else "expert"
            chart.select_option(value=target)
            wait_for_player(page)
            expect(chart).to_have_value(target)
            assert page.locator("#movie").get_attribute("src") == original
            continue
        page.wait_for_function("""() => {
            const movie = document.getElementById("movie");
            return !movie.hidden && movie.readyState >= 2 && movie.paused && !movie.seeking;
        }""")
        pixel = page.evaluate("""async () => {
            await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            return sparsePicture();
        }""")
        assert pixel == expected, (seconds, expected, pixel)
    page.evaluate("() => window.stopSeekWatch()")
    kind = "MP4 with a leading wait" if delayed else "MP4" if mp4 else "WebM"
    print(f"Verified {len(samples)} paused seeks in variable-rate {kind}, including the embedded audio tail.")


def sparse_video_loop(page: Page, *, delayed: bool = False):
    # WebM stays on frame 67. The delayed MP4 crosses 67, 87 and 91, but
    # frame 115 starts beyond B and must never appear in the playing loop.
    set_rate(page, "1")
    page.evaluate("""async delayed => {
        const { Client } = await import("./client.mjs");
        const probe = window.stillLoop = { laps: 0, starts: 0, seeks: 0, pictures: [], cached: [] };
        const call = Client.prototype.call;
        Client.prototype.call = async function(type, data, transfer) {
            const value = await call.call(this, type, data, transfer);
            if (type === "control" && value.playing) probe.laps = value.laps;
            return value;
        };
        const slider = document.getElementById("seek");
        for (const at of delayed ? [1.41, 2.1] : [1.16, 1.41]) {
            slider.valueAsNumber = at;
            slider.dispatchEvent(new Event("input", { bubbles: true }));
            document.getElementById("loop").click();
        }
    }""", delayed)
    expect(page.locator("#notice")).to_have_text("Loop enabled")
    movie = page.locator("#movie")
    page.wait_for_function("() => sparsePicture() === 67")
    movie.evaluate("""node => {
        node.addEventListener("play", () => ++stillLoop.starts);
        node.addEventListener("seeking", () => ++stillLoop.seeks);
    }""")
    play = page.locator("#play")
    play.focus()
    page.keyboard.press("Space")
    page.wait_for_function("""delayed => {
        if (delayed) {
            const frame = sparsePicture();
            if (frame != null && frame !== stillLoop.pictures.at(-1)) stillLoop.pictures.push(frame);
            const visible = document.querySelectorAll("#movie ~ canvas:not([hidden])");
            if (visible.length) {
                const held = visible[0];
                if (visible.length !== 1 || !document.getElementById("movie").hidden ||
                    !document.getElementById("illustration").hidden || !held.getClientRects().length ||
                    getComputedStyle(held).objectFit !== "cover") throw new Error("Overlapping loop pictures");
                if (frame != null && !stillLoop.cached.includes(frame)) stillLoop.cached.push(frame);
            }
        }
        if (!delayed) return stillLoop.laps >= 2;
        return stillLoop.laps >= 5 || (stillLoop.laps >= 3 && stillLoop.cached.length === 3);
    }""", arg=delayed)
    result = page.evaluate("() => stillLoop")
    page.keyboard.press("Space")
    expect(play).to_have_attribute("data-icon", "play")
    expect(page.locator("#movie ~ canvas")).to_have_count(0)
    if delayed:
        assert 91 in result["pictures"] and set(result["pictures"]) <= {67, 87, 91}, result
        expect(movie).to_be_visible()
        print(f"Verified the delayed MP4 loop before frame 115. Reused pictures {sorted(result['cached'])}.")
    else:
        assert result["starts"] == 0 and result["seeks"] == 0, result
        expect(movie).to_be_visible()
        print("Verified two returns inside a single WebM picture without restarting or seeking the decoder.")


def video_seeks(page: Page, url: str, clip: Path):
    open_video(page, url, clip)
    seek = page.locator("#seek")
    seek.evaluate("""node => {
        node.valueAsNumber = 0.5;
        node.dispatchEvent(new Event("input", { bubbles: true }));
    }""")
    wait_for_paused_seek(page, 0.5)
    # Hold the movie's duration until a new position has reached the music.
    # Keep the real WebM decoder, timing updates and chart worker in the loop.
    movie = page.locator("#movie")
    movie.evaluate("""node => {
        Object.defineProperty(node, "duration", { configurable: true, value: Infinity });
        node.dispatchEvent(new Event("durationchange"));
    }""")
    seek.evaluate("""node => {
        node.valueAsNumber = 1.25;
        node.dispatchEvent(new Event("input", { bubbles: true }));
    }""")
    wait_for_paused_seek(page, 1.25, music_only=True)
    expect(movie).to_be_hidden()
    movie.evaluate("""node => {
        delete node.duration;
        node.dispatchEvent(new Event("durationchange"));
    }""")
    wait_for_paused_seek(page, 1.25)
    expect(movie).to_be_visible()
    print("Verified that a late video duration catches up to the paused soundtrack.")
    seek.evaluate("""node => {
        const { get, set } = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime");
        const targets = window.seekTargets = { music: [], movie: [] };
        for (const id of Object.keys(targets)) {
            Object.defineProperty(document.getElementById(id), "currentTime", {
                configurable: true, get, set(value) {
                    targets[id].push(value);
                    set.call(this, value);
                },
            });
        }
        // No reply can arrive until the last input has been dispatched.
        for (let i = 0; i < 32; ++i) {
            node.valueAsNumber = ((i * 11) % 32 + 1) / 10;
            node.dispatchEvent(new Event("input", { bubbles: true }));
        }
    }""")
    wait_for_paused_seek(page, 2.2)
    page.evaluate("() => window.stopSeekWatch()")
    targets = page.evaluate("() => window.seekTargets")
    for values in targets.values():
        assert values and all(abs(value - 2.2) < 0.01 for value in values), targets
    expect(seek).to_have_value("2.2")
    expect(page.locator("#movie")).to_be_visible()
    page.evaluate("""async () => {
        const { frameNumber } = await import("./video-frames.mjs");
        const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
        window.seekPicture = () => frameNumber(context, document.getElementById("movie"));
    }""")
    page.wait_for_function("() => seekPicture() === 52")
    print("Verified a burst of 32 seeks sends only the final target to music and video and shows frame 52.")


def original_wave_loop(page: Page):
    # Browser decoders do not all normalize positive 16-bit samples the same way.
    # Compare a cropped file with the original decoded in this same engine.
    for channels in (1, 2):
        track = BytesIO()
        with wave.open(track, "wb") as sound:
            sound.setparams((channels, 2, 48000, 257, "NONE", "not compressed"))
            values = [(i * 919) % 65536 - 32768 for i in range(257 * channels)]
            values[1] = 32767
            sound.writeframes(b"".join(value.to_bytes(2, "little", signed=True) for value in values))
        ranges = [[0, 1], [1, 2], [255, 257], [91, 94], [8, 12], [0, 5], [103, 257]]
        result = page.evaluate("""async ([input, channels, ranges]) => {
            const { waveform } = await import("./media.mjs");
            const { loopSamples, RATE } = await import("./pcm.mjs");
            const bytes = Uint8Array.from(input);
            const blob = new Blob([bytes], { type: "audio/wav" });
            const analysis = await waveform(bytes);
            const original = await new OfflineAudioContext(channels, 1, RATE).decodeAudioData(bytes.buffer);
            const reads = [];
            const slice = blob.slice;
            blob.slice = function(...args) {
                reads.push(args);
                return slice.apply(this, args);
            };
            for (const [a, b] of ranges) {
                const tracks = await loopSamples(blob, analysis, [a, b], () => true);
                if (tracks?.length !== channels) return false;
                for (const [channel, samples] of tracks.entries()) {
                    const source = original.getChannelData(channel);
                    if (samples.length !== b - a || !samples.every((v, i) => v === source[a + i])) return false;
                }
            }
            return reads;
        }""", [list(track.getvalue()), channels, ranges])
        expected = [[44 + a * channels * 2, 44 + b * channels * 2] for a, b in ranges]
        assert result == expected, (channels, result)
    print("Verified exact PCM and reads for 14 mono and stereo WAV regions down to a single sample.")


def video_loop(page: Page):
    # Continue with the same silent WAV, numbered frames and real chart worker.
    page.evaluate("""async () => {
        const { Client } = await import("./client.mjs");
        const { RATE } = await import("./pcm.mjs");
        const probe = window.loopAudio = { voices: [], laps: 0, native: 0, stopped: 0, frames: 0, decodes: 0 };
        let lastWorker;
        const terminate = Worker.prototype.terminate;
        Worker.prototype.terminate = function() {
            if (this === lastWorker) probe.retired = true;
            return terminate.call(this);
        };
        const send = Worker.prototype.postMessage;
        Worker.prototype.postMessage = function(message, ...args) {
            const sent = send.call(this, message, ...args);
            if (message.type === "stretchLoop") {
                probe.reused = lastWorker === this && !message.compiled;
                lastWorker = this;
            }
            return sent;
        };
        const decode = OfflineAudioContext.prototype.decodeAudioData;
        OfflineAudioContext.prototype.decodeAudioData = function(...args) {
            if (this.sampleRate === RATE) ++probe.decodes;
            return decode.apply(this, args);
        };
        document.getElementById("music").addEventListener("play", () => ++probe.native);
        const start = AudioBufferSourceNode.prototype.start;
        AudioBufferSourceNode.prototype.start = function(...args) {
            if (this.loop) {
                probe.voices.push([this.buffer.duration, this.buffer.length, this.playbackRate.value]);
            }
            return start.apply(this, args);
        };
        // WebKit may not emit ended after the stopped source is disconnected.
        const stop = AudioBufferSourceNode.prototype.stop;
        AudioBufferSourceNode.prototype.stop = function(...args) {
            if (this.loop) ++probe.stopped;
            return stop.apply(this, args);
        };
        const call = Client.prototype.call;
        Client.prototype.call = async function(type, data, transfer) {
            const value = await call.call(this, type, data, transfer);
            if (type === "stretchLoop") probe.frames = value.samples.length;
            if (type === "control" && value.playing) probe.laps = value.laps;
            return value;
        };
        const slider = document.getElementById("seek");
        for (const at of [0.5, 2]) {
            slider.valueAsNumber = at;
            slider.dispatchEvent(new Event("input", { bubbles: true }));
            document.getElementById("loop").click();
        }
    }""")
    expect(page.locator("#notice")).to_have_text("Loop enabled")
    set_rate(page, "1.5")
    page.wait_for_function("() => loopAudio.frames > 0")
    # A gesture unlocks the context. Keep the keyboard target visible between returns.
    play = page.locator("#play")
    play.focus()
    page.keyboard.press("Space")
    page.wait_for_function("() => loopAudio.laps >= 2")
    page.keyboard.press("Space")
    expect(play).to_have_attribute("data-icon", "play")
    result = page.evaluate("() => loopAudio")
    assert result["frames"] == 48000 and result["voices"] == [[1, 48000, 1]], result
    assert not result["native"] and result["stopped"] == 1, result
    page.wait_for_function("""() => {
        const at = document.getElementById("seek").valueAsNumber;
        return at >= 0.5 && at < 2 && ["music", "movie"].every(id => {
            const el = document.getElementById(id);
            return !el.seeking && el.paused && Math.abs(el.currentTime - at) < 0.01;
        });
    }""")
    set_rate(page, "0.75")
    page.wait_for_function("() => loopAudio.frames === 96000")
    set_rate(page, "2")
    page.wait_for_function("() => loopAudio.frames === 36000")
    result = page.evaluate("() => loopAudio")
    assert result["reused"], result
    assert result["decodes"] == 1 and len(result["voices"]) == 1 and not result["native"], result
    page.evaluate("() => dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }))")
    assert page.evaluate("() => loopAudio.retired"), "The idle pitch worker survived pagehide"
    page.evaluate("() => dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }))")
    set_rate(page, "1.5")
    page.wait_for_function("() => loopAudio.frames === 48000")
    result = page.evaluate("() => loopAudio")
    assert not result["reused"] and result["decodes"] == 1, result
    print("Verified two returns, pitch worker reuse, suspension and a single full-rate decode of the music.")


def offline_page(context, url: str, webkit: bool):
    # Playwright's WebKit offline switch also blocks service worker navigation.
    # The server is already stopped and no-store prevents ordinary HTTP cache hits.
    # Chromium may restore the previous tab. Force a new navigation rather than just a hash change.
    page = context.new_page()
    for other in context.pages:
        if other != page:
            other.close()
    response = page.goto(url, wait_until="commit")
    assert response and response.from_service_worker, "not an offline navigation"
    assert response.ok, f"offline navigation failed with status {response.status}"
    # The server is down throughout. Set the browser flag in the committed document, since
    # Chromium can replace the initial about:blank renderer and report it as online again.
    if not webkit:
        context.set_offline(True)
    page.wait_for_load_state()
    return page


def session_backup(page: Page, url: str, root: Path):
    # Block the local player database even after the first access. Do not
    # interfere with separate stores used by the app cache or diagnostics.
    page.add_init_script("""
        const openStore = IDBFactory.prototype.open;
        IDBFactory.prototype.open = function(name) {
            if (name === "urg-local-player") throw new DOMException("Test denied", "NotAllowedError");
            return openStore.apply(this, arguments);
        };
    """)
    page.goto(url + "#unary-adx")
    preview(page, "ring")
    expect(page.locator("#seek")).to_have_value("0")
    seek_music(page, 68.25)
    page.locator("#marks").press("Enter")
    button(page, "Bookmark this position").press("Enter")
    expect(page.locator("#panelContent [aria-label^='Remove bookmark']")).to_have_count(1)
    page.keyboard.press("Escape")
    page.locator("#audio").press("Enter")
    chart = page.locator("#panelContent").get_by_role("slider", name="This chart", exact=True)
    chart.press("ArrowRight")
    expect(chart).to_have_attribute("aria-valuetext", "1 millisecond")
    page.keyboard.press("Escape")
    page.locator("#settings").press("Enter")
    button(page, "Offline backups").press("Enter")
    session = button(page, "Export temporary library")
    expect(session).to_be_focused()
    expect(button(page, "Inspect backup")).to_have_count(0)
    expect(page.locator("#panelContent input")).to_have_count(0)
    expect(page.locator("#panelContent")).to_contain_text("Your saved library stays intact")
    page.keyboard.press("Enter")
    link = page.get_by_role("link", name="Download ZIP")
    expect(link).to_be_focused()
    with page.expect_download() as pending:
        link.tap()
    download = pending.value
    assert download.suggested_filename == "urg-session.zip"
    path = root / download.suggested_filename
    download.save_as(path)
    with ZipFile(path) as written:
        assert written.testzip() is None
        assert set(written.namelist()) == {"manifest.json", "library.json"}
        [entry] = json.loads(written.read("library.json"))
        assert entry["card"]["format"] == "adx" and not entry["managed"]
        level = entry["selected"]
        assert entry["visual_offsets_ms"] == {level: 1}
        [mark] = entry["marks"][level]
        assert abs(mark["position"] - 68.25) < 0.01, mark
    button(page, "Back").press("Enter")
    expect(session).to_be_focused()
    page.keyboard.press("Escape")
    page.locator('nav a[href="#library"]').tap()
    expect(page.locator("#library h1")).to_have_text("Temporary library")
    page.locator(".library-options select").first.select_option("recent")
    expect(page.locator("#library [role=status]")).to_have_text("1 package")
    print("Verified a standalone session ZIP with a bookmark and chart offset while storage was denied.")


def backup_check(launch, webkit: bool, root: Path, www: Path, native: Path):
    """Recover a native ZIP with no sample cache, then download and inspect a full and incremental backup."""
    with ZipFile(native) as archive:
        [source] = json.loads(archive.read("library.json"))
        prefs = json.loads(archive.read("settings.json"))
        name = "originals/" + source["package"]["files"][0]["hash"]
        original = archive.read(name)
    level = source["selected"]
    [first] = source["marks"][level]

    def inspect(page, files):
        with page.expect_file_chooser() as picker:
            button(page, "Inspect backup").press("Enter")
        picker.value.set_files(files)

    def backups(page, *, retry=False):
        page.locator("#settings").tap()
        button(page, "Offline backups").tap()
        expect(page.locator("#backup-library")).to_be_visible()
        if retry:
            state = backup_state(page)
            invalid = {"name": "damaged.zip", "mimeType": "application/zip", "buffer": b"not an archive"}
            inspect(page, invalid)
            expect(page.locator("#panelContent")).to_contain_text("Check the full backup and all increments.")
            assert backup_state(page) == state
            expect(page.locator('#panelContent input[type="file"]')).to_be_enabled()
        inspect(page, native)
        if retry:
            button(page, "Back to new backup").tap()
            expect(page.locator('#panelContent input[type="file"]')).to_be_enabled()
            assert backup_state(page) == state
            inspect(page, native)
            print("Verified fresh file choices after a damaged archive and after discarding a preview.")
        expect(button(page, "Restore")).to_be_enabled()
        expect(page.locator("#backup-originals")).to_be_checked()
        expect(page.locator("#backup-library")).to_be_checked()
        expect(page.locator("#backup-settings")).not_to_be_checked()
        for key in ("presets", "packs"):
            expect(page.locator("#backup-" + key)).to_be_disabled()
            expect(page.locator("#backup-" + key)).not_to_be_checked()

    def restore_skins(page):
        content = page.locator("#panelContent")
        for key, stale in (("presets", True), ("packs", False), ("presets", False)):
            page.locator("#settings").tap()
            button(page, "Offline backups").tap()
            for option in ("presets", "packs"):
                expect(page.locator("#backup-" + option)).not_to_be_checked()
            inspect(page, native.with_name("skin-native.zip"))
            expect(button(page, "Restore")).to_be_disabled()
            item = page.locator("#backup-" + key)
            item.press("Space")
            expect(button(page, "Restore")).to_be_enabled()
            button(page, "Restore").tap()
            if stale:
                page.evaluate("""async () => {
                    const db = await import("./database.mjs");
                    await db.saveSkins(0, { presets: { Local: {} } });
                }""")
            button(page, "Confirm restore").tap()
            expect(content).to_contain_text("Data changed" if stale else "Restore complete")
            page.locator("#close").tap()
            state = page.evaluate("async () => (await import('./database.mjs')).skinState()")
            assert len(state["ids"]) == (0 if stale else 1)
            assert list(state["book"]["presets"]) == (["Local"] if stale or key == "packs" else ["Ice"])
        page.locator("#display").tap()
        button(page, "Play skins").tap()
        expect(content).to_contain_text("Base · Ice")
        expect(content.get_by_role("slider", name="Note size")).to_have_value("115")
        expect(button(page, "Ice · 1")).to_be_visible()
        page.locator("#close").tap()
        page.locator("#settings").tap()
        button(page, "Offline backups").tap()
        for key in ("settings", "originals", "library", "presets", "packs"):
            page.locator("#backup-" + key).press("Space")
        button(page, "Save backup").tap()
        with page.expect_download() as download:
            page.get_by_role("link", name="Download ZIP").tap()
        exported = root / "play-skins.zip"
        download.value.save_as(exported)
        with ZipFile(exported) as archive, ZipFile(native.with_name("skin-native.zip")) as source_zip:
            assert sorted(archive.namelist()) == sorted(source_zip.namelist())
            for name in archive.namelist():
                if name != "manifest.json":
                    assert archive.read(name) == source_zip.read(name)
        page.locator("#close").tap()
        print("Verified stale skin previews, independent restores, the active preset and an offline skins-only ZIP.")

    def open_song(page, count):
        page.locator("#library .song-banner").filter(has_text="ADX").tap()
        preview(page, "ring")
        expect(page.locator("#chart")).to_have_value(level)
        page.locator("#marks").tap()
        expect(page.locator("#panelContent")).to_contain_text(first["label"])
        expect(page.locator("#panelContent [aria-label^='Remove bookmark']")).to_have_count(count)
        page.locator("#close").tap()

    def backup_state(page):
        return page.evaluate("""async () => {
            const db = await import("./database.mjs");
            const { revision, prefs } = await db.snapshot();
            return [revision, prefs.data];
        }""")

    def inspect_download(page, increment):
        link = page.get_by_role("link", name="Download ZIP")
        expect(link).to_be_focused()
        with page.expect_download() as pending:
            link.tap()
        download = pending.value
        filename = "urg-increment.zip" if increment else "urg-backup.zip"
        assert download.suggested_filename == filename
        path = root / filename
        download.save_as(path)
        with ZipFile(path) as written:
            assert written.testzip() is None
            [record] = json.loads(written.read("library.json"))
            assert record["package"] == source["package"]
            assert record["managed"] and record["card"]["favorite"]
            assert record["visual_offsets_ms"] == source["visual_offsets_ms"]
            assert record["marks"][level] == [first, {"position": second, "label": ""}]
            if increment:
                assert set(written.namelist()) == {"manifest.json", "library.json"}
            else:
                assert written.read(name) == original

    with loopback(www, NoStore) as origin, launch("backup") as context:
        url = origin + "/player/"
        page = context.pages[0]
        page.goto(url)
        page.locator("#library").wait_for()
        page.locator("#settings").tap()
        button(page, "Offline use").tap()
        button(page, "Download Full app").tap()
        expect(button(page, "Ready Full app")).to_be_disabled(timeout=60000)
        expect(button(page, "Download Both Unary samples")).to_be_enabled()
    with launch("backup") as context:
        page = offline_page(context, url, webkit)
        page.locator("#library").wait_for()
        size = page.viewport_size
        page.set_viewport_size({"width": 320, "height": 280})
        backups(page, retry=True)
        content = page.locator("#panelContent")
        expect(content).to_be_focused()
        assert content.evaluate("node => node.scrollTop") == 0

        def focused(target):
            expect(target).to_be_focused()
            assert target.evaluate("""async node => {
                await new Promise(requestAnimationFrame);
                const panel = node.closest("#panelContent").getBoundingClientRect();
                const box = node.getBoundingClientRect();
                return box.top >= panel.top - 1 && box.bottom <= panel.bottom + 1 &&
                    box.left >= panel.left - 1 && box.right <= panel.right + 1;
            }"""), target

        for key in ("library", "originals", "settings"):
            page.keyboard.press("Tab")
            checkbox = page.locator("#backup-" + key)
            focused(checkbox)
            if key == "library":
                for checked in (False, True):
                    page.keyboard.press("Space")
                    expect(checkbox).to_be_enabled()
                    expect(checkbox).to_be_checked(checked=checked)
                    focused(checkbox)
        page.keyboard.press("Tab")
        focused(button(page, "Increment"))
        page.keyboard.press("Tab")
        arm = button(page, "Restore")
        focused(arm)
        previous_settings = page.locator("#backup-settings").element_handle()
        withdrawn = []
        for cancel in ("Escape", "Enter"):
            page.keyboard.down("Enter")
            page.keyboard.down("Enter")
            page.keyboard.up("Enter")
            focused(button(page, "Cancel"))
            withdrawn.append(button(page, "Confirm restore").element_handle())
            page.keyboard.press(cancel)
            focused(arm)
        page.keyboard.press("Enter")
        focused(button(page, "Cancel"))
        unchanged = backup_state(page)
        for previous in withdrawn:
            # A late click from the former prompt must not act on a newer confirmation.
            previous.evaluate("node => node.onclick()")
            previous.dispose()
            assert backup_state(page) == unchanged, "Cancelled confirmation restored the backup"
            focused(button(page, "Cancel"))
        previous_settings.evaluate("node => { node.checked = true; return node.onchange(); }")
        previous_settings.dispose()
        expect(page.locator("#backup-settings")).not_to_be_checked()
        focused(button(page, "Cancel"))
        print("Verified cancelled restore buttons and withdrawn category edits cannot change the active preview.")
        page.keyboard.press("Shift+Tab")
        focused(button(page, "Confirm restore"))
        page.keyboard.press("Enter")
        expect(content).to_contain_text("Restore complete")
        page.set_viewport_size(size)
        page.locator("#close").tap()
        open_song(page, 1)
        # A restored bookmark is a destination, never the starting position of this difficulty.
        expect(page.locator("#seek")).to_have_value("0")
        page.keyboard.press("Shift+B")
        expect(page.locator("#seek")).to_have_value(str(first["position"]))
        page.locator("#next").tap()
        page.wait_for_function("t => document.getElementById('seek').valueAsNumber > t", arg=first["position"])
        second = float(page.locator("#seek").input_value())
        page.locator("#marks").tap()
        button(page, "Bookmark this position").tap()
        expect(page.locator("#panelContent [aria-label^='Remove bookmark']")).to_have_count(2)
        page.locator("#close").tap()
        page.locator('a[href="#library"]').tap()
        backups(page)
        button(page, "Restore").tap()
        expect(button(page, "Cancel")).to_be_focused()
        button(page, "Cancel").tap()
        expect(arm).to_be_focused()
        button(page, "Increment").tap()
        inspect_download(page, True)
        button(page, "Back").tap()
        button(page, "Save backup").tap()
        inspect_download(page, False)
    with launch("backup") as context:
        page = offline_page(context, url, webkit)
        open_song(page, 2)
        restore_skins(page)
        # Give this installation its own decoder choice and wired calibration before importing preferences.
        content = page.locator("#panelContent")
        page.locator("#display").tap()
        content.get_by_role("switch", name="Background video", exact=True).uncheck()
        page.locator("#close").tap()
        page.locator("#audio").tap()
        content.get_by_role("combobox", name="Calibration", exact=True).select_option("wired")
        content.get_by_role("slider", name="Visual offset", exact=True).press("ArrowRight")
        page.locator("#close").tap()
        backups(page)
        for key in ("library", "originals", "settings"):
            checkbox = page.locator("#backup-" + key)
            expect(checkbox).to_be_enabled()
            checkbox.press("Space")
            expect(checkbox).to_be_enabled()
            expect(checkbox).to_be_checked(checked=key == "settings")
            if key == "originals":
                expect(button(page, "Restore")).to_be_disabled()
        before, _ = backup_state(page)
        button(page, "Restore").tap()
        expect(button(page, "Cancel")).to_be_focused()
        button(page, "Confirm restore").tap()
        expect(content).to_contain_text("恢复完成")
        page.locator("#close").tap()

        def restored_preferences(page):
            expect(page.locator("html")).to_have_attribute("lang", prefs["lang"])
            expect(page.locator("html")).to_have_class(prefs["theme"])
            for key in ("rate", "unit"):
                expect(page.locator("#" + key)).to_have_value(str(prefs[key]))
            # The speed button sets the ring's tap speed on a ring preview and the multiplier otherwise (D813).
            ring = page.locator("#scroll").get_attribute("aria-label") in ("圆环流速", "Ring speed")
            speed = prefs["ringSpeed" if ring else "scroll"]
            expect(page.locator("#scroll")).to_have_value(f"{speed:.2f}")
            revision, settings = backup_state(page)
            assert revision == before, "Preferences should leave the library untouched"
            for key, value in prefs.items():
                if key != "vsync":
                    assert settings[key] == value, key
            assert "vsync" not in settings and settings["video"] is False
            assert settings["calibrationTarget"] == "wired" and settings["wiredOffset"] == 1

        restored_preferences(page)
        page.locator("#audio").tap()
        profile = content.get_by_role("slider", name="画面偏移", exact=True)
        expect(profile).to_have_attribute("aria-valuetext", "1 毫秒")
        offset = source["visual_offsets_ms"][level]
        chart = content.get_by_role("slider", name="本谱画面", exact=True)
        expect(chart).to_have_attribute("aria-valuetext", f"{offset} 毫秒")
        expect(content).to_contain_text(f"合计 {1 + offset} ms")
    with launch("backup") as context:
        page = offline_page(context, url, webkit)
        page.locator("#library").wait_for()
        restored_preferences(page)
    print("Verified offline restore, both downloads, bookmarks, local calibration and preferences after restart.")
    with loopback(www, NoStore) as origin, launch("session") as context:
        session_backup(context.pages[0], origin + "/player/", root)


@contextmanager
def virtual_output(root: Path, engine: str, *, required=False):
    # Linux Firefox may keep Web Audio suspended forever without an output.
    # Restrict the private server and its null sink to the current test profile.
    use_server = sys.platform == "linux" and (engine != "chromium" or required)
    server = shutil.which("pulseaudio") if use_server else None
    if not server:
        if required:
            raise RuntimeError("Checking digital output requires Linux and pulseaudio")
        yield None
        return
    runtime = root / "audio"
    runtime.mkdir(mode=0o700)
    env = dict(
        os.environ, PULSE_RUNTIME_PATH=str(runtime), PULSE_SERVER=f"unix:{runtime}/native",
        PULSE_STATE_PATH=str(runtime), PULSE_COOKIE=str(runtime / "pulse" / "cookie"),
    )
    with subprocess.Popen([
        server, "-n", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1",
        PRIVATE_SINK,
        "--load=module-native-protocol-unix",
    ], env=dict(env, HOME=str(runtime), XDG_CONFIG_HOME=str(runtime))) as child:
        try:
            deadline = time.monotonic() + 5
            while not (runtime / "native").is_socket():
                if child.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Private PulseAudio output did not start")
                time.sleep(0.02)
            yield env
        finally:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()


def check(site: Path, engine: str, executable: str | None, video_only: bool = False,
          backup_only: Path | None = None, playback_seconds: int | None = None, library_only: bool = False,
          check_output: bool = False, compare_cli: Path | None = None, compare_phira: Path | None = None):
    chromium = engine == "chromium"
    errors = []
    expect.set_options(timeout=30000)
    with TemporaryDirectory(prefix="urg-browser-") as scratch, sync_playwright() as driver:
        root = Path(scratch)
        www = root / "www"
        shutil.copytree(site, www / "player")

        def launch(profile="profile", env=None, output=None):
            # Use only this test's throwaway profile. No browser, site or account setup is shared.
            flags = ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
            context = getattr(driver, engine).launch_persistent_context(
                root / profile, executable_path=executable, headless=True, locale="en-US", has_touch=True,
                is_mobile=engine != "firefox", viewport={"width": 390, "height": 844}, device_scale_factor=2,
                args=flags if chromium else [], env=env,
                ignore_default_args=["--mute-audio"] if chromium and output else None,
            )
            context.set_default_timeout(45000)
            context.on("weberror", lambda event: errors.append(str(event.error)))
            return context

        if compare_cli:
            import conversion_case

            with loopback(www, NoStore) as origin, launch() as context:
                url = origin + "/player/"
                cache_player(context.pages[0], url)
            with virtual_output(root, engine) as env, launch(env=env) as context:
                page = offline_page(context, url + "#convert", engine == "webkit")
                conversion_case.run(page, site / "samples", compare_cli, root, preview, compare_phira)
            assert not errors, errors
            return
        if playback_seconds is not None:
            import playback_case

            webkit = engine == "webkit"
            with virtual_output(root, engine, required=check_output) as env:
                output = Output(root, env) if check_output else None
                with loopback(www, NoStore) as origin, launch(env=env) as context:
                    url = origin + "/player/"
                    playback_case.prepare(context.pages[0], url)
                with launch(env=env, output=output) as context:
                    page = offline_page(context, url + "#unary-adx", webkit)
                    preview(page, "ring")
                    seek_tail(page)
                    playback_case.run(page, playback_seconds, webkit, output)
            assert not errors, errors
            return
        if backup_only:
            backup_check(launch, engine == "webkit", root, www, backup_only)
            assert not errors, errors
            return
        if video_only:
            video_case(www / "player", sparse=True)
            with virtual_output(root, engine) as env, loopback(www, NoStore) as origin, launch(env=env) as context:
                video(context.pages[0], origin)
                video_seeks(context.pages[0], origin, www / "player" / "numbered.webm")
                original_wave_loop(context.pages[0])
                video_loop(context.pages[0])
                sparse_video_seeks(context.pages[0], origin, www / "player" / "sparse.webm")
                sparse_video_loop(context.pages[0])
                sparse_video_seeks(context.pages[0], origin, www / "player" / "immediate.mp4")
                sparse_video_seeks(context.pages[0], origin, www / "player" / "sparse.mp4", delayed=True)
                sparse_video_loop(context.pages[0], delayed=True)
                stalled_responses(context.pages[0], origin, www / "player" / "numbered.webm")
                extra_video_controls(context.pages[0], origin, www / "player" / "numbered.webm")
            assert not errors, errors
            return

        import diagnostics_case
        import library_case

        with loopback(www, NoStore) as origin, launch("large") as context:
            library_case.exercise(context.pages[0], origin + "/player/", library_only, chromium)
        if library_only:
            with loopback(www, NoStore) as origin, launch("mixed") as context:
                library_case.measure_mixed(context.pages[0], origin + "/player/")
            assert not errors, errors
            return

        # The legacy database and synthetic damaged files must never reach the offline restart profile.
        storage_case(www / "player")
        with loopback(www, NoStore) as origin, launch("storage") as context:
            storage(context.pages[0], origin)
        if engine == "webkit":
            # Ephemeral WebKit can expose IndexedDB without supporting Blob writes.
            with loopback(www, NoStore) as origin, driver.webkit.launch(executable_path=executable) as browser:
                page = browser.new_page(locale="en-US")
                page.on("pageerror", lambda error: errors.append(str(error)))
                storage(page, origin)
        with loopback(www, NoStore) as origin, launch() as context:
            url = origin + "/player/"
            download(context.pages[0], url, chromium)

        # End both the HTTP server and the browser before trying the cached shell and Wasm.
        with virtual_output(root, engine) as env, launch(env=env) as context:
            checks = offline_page(context, url + "#convert", engine == "webkit")
            # A service worker can finish navigation before the app has applied the profile language.
            # The mixer reads the document language when producing its fallback warning.
            expect(checks.locator("html")).to_have_attribute("lang", "en")
            scheduled_tone_levels(checks)
            scheduled_hitsounds(checks)
            waveform_resolution(checks)
            timeline_markers(checks)
            page = offline_page(context, url + "#unary-adx", engine == "webkit")
            print("Verified navigation from the service worker with the HTTP server shut down.")
            touch(page, chromium)
            difficulties(page)
            chart_cover_blur(page)
            chart_music_levels(page)
            chart_panels(page)
            rapid_difficulties(page)
            nightcore_speed(page)
            leave_preview(page)
            resume_preview(page)
            view_sections(page)
            chart_view_scopes(page)
            chart_override_rollback(page)
            slide_preview_modes(page)
            grade_modes(page)
            interface_feedback(page)
            input_markers(page)
            double_pause(page)
            frame_monitor(page)
            progress = links(page, url)
            try:
                reopen(page, site / "samples" / "Unary.adx")
                mark_during_steps(page)
                bookmark_panel(page)
                loop_without_frames(page)
                playback_notices(page)
                compact_keyboard(page)
                reopen_dialogs(page)
                diagnostics_case.run(page)
                library_keyboard(page)
            except Exception:
                print("Music playback (event, UI flags, ready, network, error, preload)", progress[-20:])
                raise
            convert(page, site / "samples" / "Unary.pez")
            damaged_adx_levels(page)
            archive_downloads(page)
            missing_media(page)
            unindexed_bookmarks(page)
            line_labels(page)
            quiet_grade(page)
            damaged_media(page)
            damaged_package(page)
            missing_pez_media(page)
            pez_without_info(page)
            strict_export_diagnostics(page)
            timing_links(page)
            chart_selection(page, url)
            check_skins(page, url, preview, seek_music)
            check_ring_skin(page, url, wait_for_player)
            check_line_sources(page, url, wait_for_player)
            remove_samples(page, url)
            missing_shell(page)
    assert not errors, errors


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path)
    parser.add_argument("--engine", choices=("chromium", "firefox", "webkit"), default="chromium")
    parser.add_argument("--browser", help="Override the executable for the selected engine")
    case = parser.add_mutually_exclusive_group()
    case.add_argument("--compare-cli", type=Path, help="Compare offline GUI downloads with the supplied urg binary")
    case.add_argument("--backup-only", type=Path, help="Check only the native ZIP from backup_cases")
    case.add_argument("--video-only", action="store_true", help="Check only the local FFmpeg video fixture")
    case.add_argument("--playback-seconds", type=int, help="Compare live and replayed offline frames for at least 15s")
    case.add_argument("--library-only", action="store_true", help="Profile a private library of 10,000 local entries")
    parser.add_argument("--compare-phira", type=Path, help="Also load PEZ downloads in a local inspect-pez probe")
    parser.add_argument("--check-output", action="store_true", help="Match loop music on a private Linux null sink")
    args = parser.parse_args()
    if args.compare_cli:
        args.compare_cli = args.compare_cli.resolve()
        if not args.compare_cli.is_file():
            parser.error("--compare-cli requires the path to the built urg executable")
    if args.compare_phira:
        if not args.compare_cli:
            parser.error("--compare-phira requires --compare-cli")
        args.compare_phira = args.compare_phira.resolve()
        if not args.compare_phira.is_file():
            parser.error("--compare-phira requires the path to a trusted inspect-pez executable")
    if args.check_output and args.playback_seconds is None:
        parser.error("--check-output requires --playback-seconds")
    if args.playback_seconds is not None and args.playback_seconds < 15:
        parser.error("Allow at least 15 seconds for looping and switching.")
    browser = args.browser
    if args.engine == "chromium" and not browser:
        browser = shutil.which("chromium") or shutil.which("google-chrome")
        if not browser:
            parser.error("Provide --browser or install Chromium or Google Chrome on PATH.")
    check(args.site.resolve(), args.engine, browser, args.video_only, args.backup_only, args.playback_seconds,
          args.library_only, args.check_output, args.compare_cli, args.compare_phira)
