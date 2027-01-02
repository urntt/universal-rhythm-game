import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import options from "../web/options.mjs";
import { offsetKey, outputOffset } from "../web/offsets.mjs";
import { portablePreferences, preferences } from "../web/settings.mjs";

test("the old effect switch seeds both new controls without coupling subsequent edits", () => {
    for (const effects of [false, true]) {
        const saved = preferences({ effects });
        assert.equal(saved.effects, effects);
        assert.equal(saved.screenEffects, effects);
        saved.effects = !effects;
        const restored = preferences(portablePreferences(saved));
        assert.equal(restored.effects, !effects);
        assert.equal(restored.screenEffects, effects);
    }
});

test("hit group preferences survive a portable round trip without changing the master or guide", () => {
    const local = preferences({ hits: 40, guide: 20, "hitLevels.break": 0, "hitLevels.tap": 200,
        "hitLevels.drag": 201, "hitLevels.slide": 4.25 });
    const packed = portablePreferences(local);
    assert.deepEqual(packed.hitLevels, {
        tap: 200, slide: 100, drag: 100, flick: 100, ex: 100, break: 0, touch: 100, firework: 100,
    });
    assert.equal(Object.hasOwn(packed, "hitLevels.tap"), false);
    const restored = preferences(packed);
    assert.equal(restored["hitLevels.break"], 0);
    assert.equal(restored["hitLevels.tap"], 200);
    assert.equal(restored.hits, 40);
    assert.equal(restored.guide, 20);
});

test("feedback settings validate portable groups and preserve unrelated local values", () => {
    const values = preferences({
        ringFeedback: { grade_size: 125, hit_duration: 240, particles: false },
        "lineFeedback.hit_duration": 80,
        "lineFeedback.particles": 0,
    });
    assert.equal(values["ringFeedback.hit_duration"], 100);
    assert.equal(values["lineFeedback.hit_duration"], 80);
    assert.equal(values["lineFeedback.particles"], true);
    const packed = portablePreferences(values);
    assert.equal(packed.ringFeedback.particles, false);
    assert.equal(packed.ringFeedback.grade_size, 125);
    assert.equal(Object.hasOwn(packed, "ringFeedback.grade_size"), false);
    const restored = preferences({ ...values, ringFeedback: {} });
    assert.equal(restored["ringFeedback.grade_size"], 100);
    assert.equal(restored["lineFeedback.hit_duration"], 80);
});

function read(input) {
    globalThis.localStorage = { getItem: () => JSON.stringify(input) };
    return preferences();
}

test("older profiles and unknown mappings use the first preview choice without changing export settings", () => {
    const current = read({ ringLanes: "local", ringDrags: "touch", ringFlicks: false, strategy: "presentation" });
    assert.equal(current.ringLanes, "screen");
    assert.equal(current.ringDrags, "slide");
    assert.equal(current.ringFlicks, "break_ex");
    assert.equal(current.slideStyle, "track");
    assert.equal(current.pathFlick, "none");
    assert.equal(current.dragFlick, "none");
    assert.equal(current.strategy, "presentation");
    const saved = portablePreferences({ ringLanes: "line", ringDrags: "tap", ringFlicks: "ex" });
    assert.equal(saved.ringLanes, "line");
    assert.equal(saved.ringDrags, "tap");
    assert.equal(saved.ringFlicks, "ex");
});

test("an inactive flick option survives a settings backup without changing its counterpart", () => {
    const saved = portablePreferences(read({ slideStyle: "original", pathFlick: "start", dragFlick: "head" }));
    assert.equal(saved.slideStyle, "original");
    assert.equal(saved.pathFlick, "start");
    assert.equal(saved.dragFlick, "head");
    const invalid = read({ slideStyle: "fan", pathFlick: "head", dragFlick: "start" });
    assert.equal(invalid.slideStyle, "track");
    assert.equal(invalid.pathFlick, "none");
    assert.equal(invalid.dragFlick, "none");
});

test("values not offered by the controls cannot survive a reload", () => {
    const result = read({
        fps: -1, rate: 2.123, scroll: 0.633, ringSpeed: 10.25, touchSpeed: "7", offset: 501, music: 130,
        lang: "invalid",
    });
    assert.equal(result.fps, 0);
    assert.equal(result.rate, 1);
    assert.equal(result.scroll, 1);
    assert.equal(result.ringSpeed, options.ringSpeed.default);
    assert.equal(result.touchSpeed, options.ringSpeed.default);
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
    // A typed speed may be finer than a step, and each of the three is kept on its own (D813).
    assert.equal(read({ rate: 1.37 }).rate, 1.37);
    assert.equal(read({ rate: 4.5 }).rate, 1);
    const speeds = read({ scroll: 1.37, ringSpeed: 8.3, touchSpeed: 1 });
    assert.deepEqual([speeds.scroll, speeds.ringSpeed, speeds.touchSpeed], [1.37, 8.3, 1]);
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

test("output-specific corrections override the global value, including zero, but never travel in backups", () => {
    const prefs = read({ offset: 25 });
    assert.equal(prefs.calibrationTarget, "global");
    const limit = options.offsetLimitMs;
    const values = [0, 17, -limit, limit];
    for (const [index, group] of options.calibrationTargets.slice(1).entries()) {
        prefs.calibrationTarget = group.id;
        assert.equal(outputOffset(prefs), 25);
        const key = offsetKey(prefs);
        prefs[key] = values[index];
        assert.equal(outputOffset(read(prefs)), values[index]);
        assert.equal(outputOffset(read({ ...prefs, [key]: null })), 25);
        for (const invalid of [-limit - 1, limit + 1, 2.2, "3", false]) {
            assert.equal(outputOffset(read({ ...prefs, [key]: invalid })), 25);
        }
    }
    const portable = portablePreferences(prefs);
    assert.equal(portable.offset, 25);
    assert.equal("calibrationTarget" in portable, false);
    assert.deepEqual(Object.keys(portable).filter((key) => key.endsWith("Offset")), []);
    const local = read({ calibrationTarget: "speakers", speakersOffset: 0, ...portable });
    assert.equal(outputOffset(local), 0);
    assert.equal(outputOffset({ ...local, calibrationTarget: "wired" }), 25);
    for (const name of ["unknown", "constructor", "__proto__", null]) {
        assert.equal(read({ calibrationTarget: name }).calibrationTarget, "global");
    }
});

test("the shared sample survives a web backup except the desktop's vertical sync", () => {
    // The same sample goes through the desktop's export and import, so a setting either host leaves out fails.
    const sample = JSON.parse(readFileSync(new URL("./preferences-sample.json", import.meta.url))).preferences;
    const { vsync, ...expected } = sample;
    assert.equal(vsync, "fast");
    // A value equal to the starting one would pass even if the page dropped that preference. The default
    // language follows the browser's, so start from the language the sample does not use.
    const start = portablePreferences(read({ lang: "zh-CN" }));
    assert.deepEqual(Object.keys(start).filter((key) => !(key in sample)), [], "the sample covers every preference");
    for (const [key, value] of Object.entries(expected)) {
        assert.notDeepEqual(start[key], value, `${key} matches the web default`);
    }
    assert.deepEqual(portablePreferences(sample), expected);
});
