import assert from "node:assert/strict";
import { test } from "node:test";
import options from "../web/options.mjs";
import { portablePreferences, preferences } from "../web/settings.mjs";

function read(input) {
    globalThis.localStorage = { getItem: () => JSON.stringify(input) };
    return preferences();
}

test("values not offered by the controls cannot survive a reload", () => {
    const result = read({ fps: -1, rate: 2.123, scroll: 0.63, offset: 501, music: 130, lang: "invalid" });
    assert.equal(result.fps, 0);
    assert.equal(result.rate, 1);
    assert.equal(result.scroll, 1);
    assert.equal(result.offset, 0);
    assert.equal(result.music, 100);
    assert.ok(["en", "zh-CN"].includes(result.lang));
});

test("all shared frame limits, speed choices and calibration endpoints can be restored", () => {
    for (const fps of options.fps) assert.equal(read({ fps }).fps, fps);
    for (const rate of options.rates) {
        const prefs = read({ rate, scroll: rate });
        assert.equal(prefs.rate, rate);
        assert.equal(prefs.scroll, rate);
    }
    for (const offset of [options.offsetLimitMs, -options.offsetLimitMs]) {
        assert.equal(read({ offset }).offset, offset);
    }
});

test("desktop and web share the default brightness but keep decoder preferences local", () => {
    const old = read({});
    assert.equal(old.brightness, options.backgroundPercent);
    assert.equal(old.video, true);
    const local = read({ video: false, brightness: 25.75 });
    const portable = portablePreferences(local);
    assert.equal(portable.brightness, local.brightness);
    assert.equal(local.video, false);
    assert.ok(!("video" in portable));
    assert.equal(preferences({ ...local, ...portablePreferences(old) }).video, false);
    assert.equal(read({ video: 0, brightness: -0.1 }).brightness, 0);
    assert.equal(read({ video: 0 }).video, true);
});
