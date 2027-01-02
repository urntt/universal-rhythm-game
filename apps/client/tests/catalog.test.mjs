import assert from "node:assert/strict";
import { test } from "node:test";
import {
    SongIndex, activeFeedback, bookmarks, changeMark, changeOffset, chartOffset, checkpoint, legacyIdentity, recordView,
    changeOverride, chartOverrides, resumePosition, visit,
} from "../web/catalog.mjs";
import { freshEntry, keepEntry } from "../web/database.mjs";
import options from "../web/options.mjs";
import { digest, verify } from "../web/originals.mjs";

test("feedback keeps per-field overrides isolated even at defaults and cleans up empty groups", () => {
    const entry = freshEntry(record());
    const size = "ringFeedback.grade_size", strength = "lineFeedback.hit_strength";
    const particles = "lineFeedback.particles";
    changeOverride(entry, "hard", size, 100);
    changeOverride(entry, "hard", strength, 0);
    changeOverride(entry, "hard", particles, false);
    assert.deepEqual(chartOverrides(entry, "hard"), { [size]: 100, [strength]: 0, [particles]: false });
    assert.deepEqual(entry.view_overrides.hard.ring_feedback, { grade_size: 100 });
    for (const [key, value] of [[size, 24], [size, 201], [size, 75.2], [strength, 101], [particles, 1]]) {
        assert.throws(() => changeOverride(entry, "hard", key, value));
    }
    changeOverride(entry, "hard", size, undefined);
    assert.equal(Object.hasOwn(entry.view_overrides.hard, "ring_feedback"), false);
    changeOverride(entry, "hard", strength, undefined);
    assert.deepEqual(chartOverrides(entry, "hard"), { [particles]: false });
    changeOverride(entry, "hard", particles, undefined);
    assert.equal(entry.view_overrides, undefined);
});

test("chart loudness stores explicit off and releases it separately from the offset", () => {
    const entry = freshEntry(record());
    changeOverride(entry, "hard", "musicOffset", 7);
    changeOverride(entry, "hard", "normalizeMusic", false);
    for (const bad of [1, "true", null]) {
        assert.throws(() => changeOverride(entry, "hard", "normalizeMusic", bad));
    }
    assert.deepEqual(chartOverrides(entry, "hard"), { musicOffset: 7, normalizeMusic: false });
    changeOverride(entry, "hard", "normalizeMusic", true);
    assert.equal(entry.view_overrides.hard.normalize_music, true);
    changeOverride(entry, "hard", "normalizeMusic", undefined);
    assert.deepEqual(chartOverrides(entry, "hard"), { musicOffset: 7 });
});

test("group levels keep mute and neutral independent and validate each chart edit", () => {
    const entry = freshEntry(record());
    const keys = options.hitGroups.map(({ id }) => "hitLevels." + id);
    const expected = {};
    for (const [index, key] of keys.entries()) {
        const value = expected[key] = (index % 3) * 100;
        changeOverride(entry, "hard", key, value);
        assert.deepEqual(chartOverrides(entry, "hard"), expected);
        for (const bad of [false, 0.25, -1, 201, Infinity, "100"]) {
            assert.throws(() => changeOverride(entry, "hard", key, bad));
        }
        assert.deepEqual(chartOverrides(entry, "hard"), expected);
    }
    assert.throws(() => changeOverride(entry, "hard", "hitLevels.unknown", 100));
    for (const key of keys) changeOverride(entry, "hard", key);
    assert.equal(entry.view_overrides, undefined);
});

test("music offsets are signed whole percentage points and clearing one preserves other chart settings", () => {
    const entry = freshEntry(record());
    changeOverride(entry, "hard", "brightness", 40);
    for (const n of [-100, -13, 0, 24, 100]) {
        changeOverride(entry, "hard", "musicOffset", n);
        assert.deepEqual(chartOverrides(entry, "hard"), { brightness: 40, musicOffset: n });
    }
    for (const n of [-101, 101, 0.5, "1", null, NaN]) {
        assert.throws(() => changeOverride(entry, "hard", "musicOffset", n));
    }
    changeOverride(entry, "hard", "musicOffset", undefined);
    assert.deepEqual(entry.view_overrides.hard, { brightness: 40 });
});

test("background choices stay on the selected chart and never turn the host video switch on", () => {
    const entry = freshEntry(record());
    changeOverride(entry, "hard", "brightness", 0);
    changeOverride(entry, "hard", "skipVideo", false);
    for (const value of [-1, 100.01, "80", null, NaN, Infinity]) {
        assert.throws(() => changeOverride(entry, "hard", "brightness", value));
    }
    for (const value of [0, 1, "true", null]) {
        assert.throws(() => changeOverride(entry, "hard", "skipVideo", value));
    }
    assert.throws(() => changeOverride(entry, "hard", "video", true));
    assert.deepEqual(chartOverrides(entry, "hard"), { brightness: 0, skipVideo: false });
    changeOverride(entry, "hard", "brightness", 31.5);
    changeOverride(entry, "hard", "skipVideo", true);
    assert.deepEqual(entry.view_overrides.hard, { brightness: 31.5, skip_video: true });
    assert.deepEqual(chartOverrides(entry, "other"), {});
});

test("ring distances keep explicit zero and reject invalid percentages", () => {
    const entry = freshEntry(record());
    changeOverride(entry, "hard", "outerDistance", 0);
    changeOverride(entry, "hard", "innerDistance", 100);
    for (const value of [-1, 101, 3.5, "80", null, NaN]) {
        assert.throws(() => changeOverride(entry, "hard", "outerDistance", value));
    }
    assert.deepEqual(chartOverrides(entry, "hard"), { outerDistance: 0, innerDistance: 100 });
});

test("grade filters restrict each family to the bands of its playfield", () => {
    const entry = freshEntry(record());
    const keys = ["noteFilter", "touchFilter", "slideFilter", "breakFilter", "fastLate", "breakFastLate"];
    for (const key of keys) {
        assert.throws(() => changeOverride(entry, "hard", key, "below_good"));
        for (const { id } of options.ringFilter) changeOverride(entry, "hard", key, id);
    }
    assert.throws(() => changeOverride(entry, "hard", "lineFilter", "below_cp"));
    changeOverride(entry, "hard", "lineFilter", "below_good");
    assert.throws(() => changeOverride(entry, "hard", "lineFade", "both"));
    assert.throws(() => changeOverride(entry, "hard", "areaFeedback", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "touchRadius", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "sensorStyle", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "ringPrimary", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "ringSecondary", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "ringCenter", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "slideSpacing", "bogus"));
    assert.throws(() => changeOverride(entry, "hard", "lineIndicator", "bogus"));
    changeOverride(entry, "hard", "lineFade", "fade_out");
    changeOverride(entry, "hard", "areaFeedback", "all");
    changeOverride(entry, "hard", "touchRadius", "all");
    changeOverride(entry, "hard", "sensorStyle", "brightness");
    changeOverride(entry, "hard", "ringPrimary", "from_base");
    changeOverride(entry, "hard", "ringSecondary", "sss_border");
    changeOverride(entry, "hard", "ringCenter", "dx_loss");
    changeOverride(entry, "hard", "slideSpacing", "continuous");
    changeOverride(entry, "hard", "lineIndicator", "judgment");
    assert.throws(() => changeOverride(entry, "hard", "lineMirror", "flip"));
    changeOverride(entry, "hard", "lineMirror", "vertical");
    assert.throws(() => changeOverride(entry, "hard", "lineAspect", "1:0"));
    changeOverride(entry, "hard", "lineAspect", "9:16");
    assert.throws(() => changeOverride(entry, "hard", "coverBlur", 12));
    changeOverride(entry, "hard", "coverBlur", "off");
    for (const invalid of [8, -8, 1.5, "3", null]) {
        assert.throws(() => changeOverride(entry, "hard", "ringRotation", invalid));
    }
    changeOverride(entry, "hard", "ringMirror", "horizontal");
    changeOverride(entry, "hard", "ringRotation", -7);
    for (const invalid of [159, 241, 200.5, true, "201"]) {
        assert.throws(() => changeOverride(entry, "hard", "lineFeedback.line_size", invalid));
    }
    assert.throws(() => changeOverride(entry, "hard", "ringFeedback.line_size", 201));
    assert.throws(() => changeOverride(entry, "hard", "ringFeedback.line_numbers", true));
    assert.throws(() => changeOverride(entry, "hard", "lineFeedback.line_numbers", 1));
    changeOverride(entry, "hard", "lineFeedback.line_numbers", false);
    for (const id of ["tap_size", "hold_size", "touch_size", "slide_size"]) {
        const key = "ringFeedback." + id;
        for (const value of [0, 101, 200]) {
            changeOverride(entry, "hard", key, value);
            assert.equal(chartOverrides(entry, "hard")[key], value);
        }
        for (const invalid of [-1, 201, 99.5, true, "101"]) {
            assert.throws(() => changeOverride(entry, "hard", key, invalid));
        }
        assert.throws(() => changeOverride(entry, "hard", "lineFeedback." + id, 101));
    }
    changeOverride(entry, "hard", "lineFeedback.line_size", 201);
    const saved = chartOverrides(entry, "hard");
    assert.equal(saved["lineFeedback.line_size"], 201);
    assert.equal(saved["lineFeedback.line_numbers"], false);
    assert.equal(saved.lineFilter, "below_good");
    assert.equal(saved.lineFade, "fade_out");
    assert.equal(saved.areaFeedback, "all");
    assert.equal(saved.touchRadius, "all");
    assert.equal(saved.sensorStyle, "brightness");
    assert.equal(saved.ringPrimary, "from_base");
    assert.equal(saved.ringSecondary, "sss_border");
    assert.equal(saved.ringCenter, "dx_loss");
    assert.equal(saved.slideSpacing, "continuous");
    assert.equal(saved.lineIndicator, "judgment");
    assert.equal(saved.lineMirror, "vertical");
    assert.equal(saved.lineAspect, "9:16");
    assert.equal(saved.coverBlur, "off");
    assert.equal(saved.ringMirror, "horizontal");
    assert.equal(saved.ringRotation, -7);
    for (const key of keys) assert.equal(saved[key], "off");
    assert.deepEqual(chartOverrides(entry, "easy"), {});
});

test("judgment placement and ring details can inherit independently on each difficulty", () => {
    const entry = freshEntry(record());
    const custom = {
        ringGrade: "hidden", lineGrade: "hit", perfectLabel: "critical", holdLabel: "both", breakLabel: "grade",
    };
    for (const [key, value] of Object.entries(custom)) {
        changeOverride(entry, "hard", key, value);
        assert.throws(() => changeOverride(entry, "hard", key, "unsupported"));
    }
    assert.deepEqual(chartOverrides(entry, "hard"), custom);
    assert.deepEqual(chartOverrides(entry, "easy"), {});
    changeOverride(entry, "hard", "lineGrade", undefined);
    delete custom.lineGrade;
    assert.deepEqual(chartOverrides(entry, "hard"), custom);
});

test("view scopes preserve explicit false, equal speeds and other levels across individual resets", () => {
    const entry = freshEntry(record());
    assert.deepEqual(chartOverrides(entry, "hard"), {});
    changeOverride(entry, "hard", "scroll", 1);
    changeOverride(entry, "hard", "touchLine", false);
    changeOverride(entry, "__proto__", "ringSpeed", 7.5);
    assert.deepEqual(chartOverrides(entry, "hard"), { scroll: 1, touchLine: false });
    assert.deepEqual(chartOverrides(entry, "__proto__"), { ringSpeed: 7.5 });
    assert.equal(entry.view_overrides.__proto__.ring_speed, 7.5);
    assert.throws(() => changeOverride(entry, "hard", "scroll", 0));
    assert.throws(() => changeOverride(entry, "hard", "touchLine", 0));
    assert.throws(() => changeOverride(entry, "other", "touchSpeed", 5));
    assert.throws(() => changeOverride(entry, "hard", "__proto__", true));
    changeOverride(entry, "hard", "scroll", undefined);
    assert.deepEqual(chartOverrides(entry, "hard"), { touchLine: false });
    changeOverride(entry, "__proto__", "ringSpeed", undefined);
    assert.ok(keepEntry(entry));
    changeOverride(entry, "hard", "touchLine", undefined);
    assert.ok(!keepEntry(entry));
    assert.ok(!Object.hasOwn(entry, "view_overrides"));
});

test("switching slide styles keeps separate Flick preferences and rejects inapplicable values", () => {
    const entry = record();
    changeOverride(entry, "hard", "slideStyle", "floating");
    changeOverride(entry, "hard", "pathFlick", "start");
    changeOverride(entry, "hard", "dragFlick", "head");
    changeOverride(entry, "hard", "slideStyle", "original");
    for (const [key, value] of [["slideStyle", "head"], ["pathFlick", "head"], ["dragFlick", "start"]]) {
        assert.throws(() => changeOverride(entry, "hard", key, value));
    }
    assert.deepEqual(chartOverrides(JSON.parse(JSON.stringify(entry)), "hard"), {
        slideStyle: "original", pathFlick: "start", dragFlick: "head",
    });
    changeOverride(entry, "hard", "pathFlick", undefined);
    assert.deepEqual(chartOverrides(entry, "hard"), { slideStyle: "original", dragFlick: "head" });
});

test("ring fallback choices are independent, survive JSON and reject unknown values", () => {
    const entry = record();
    changeOverride(entry, "hard", "ringLanes", "line");
    changeOverride(entry, "hard", "ringFlicks", "break_ex");
    changeOverride(entry, "hard", "ringDrags", "tap");
    assert.deepEqual(chartOverrides(JSON.parse(JSON.stringify(entry)), "hard"), {
        ringLanes: "line", ringFlicks: "break_ex", ringDrags: "tap",
    });
    for (const [key, value] of [["ringLanes", "world"], ["ringFlicks", 0], ["ringDrags", "break_ex"]]) {
        assert.throws(() => changeOverride(entry, "hard", key, value));
    }
    changeOverride(entry, "hard", "ringFlicks", undefined);
    assert.deepEqual(chartOverrides(entry, "hard"), { ringLanes: "line", ringDrags: "tap" });
});

function record() {
    return {
        card: { id: "key", favorite: false, levels: [{ name: "Hard" }, { level: "9" }] },
        ids: ["hard", "__proto__"], selected: "hard", last_opened: 250, managed: false,
        package: { files: [{ name: "chart", hash: "a" }, { name: "b", hash: "b" }, { name: "c", hash: "c" }] },
        marks: { hard: [{ position: 1, label: "Verse" }, { position: 20, label: "Last" }] },
    };
}

test("only a current visit saves progress and never transfers it between difficulties", () => {
    const row = record();
    assert.equal(resumePosition(row, "hard", 0, 50), undefined);
    checkpoint(row, "hard", 250, 42);
    checkpoint(row, "__proto__", 250, -1);
    assert.equal(resumePosition(row, "hard", 0, 50), 42);
    assert.equal(resumePosition(row, "hard", 42, 50), undefined);
    assert.equal(resumePosition(row, "hard", 0, 42), undefined);
    assert.equal(resumePosition(row, "__proto__", -2, 50), -1);
    assert.equal(checkpoint(row, "missing", 250, 30), undefined);
    assert.equal(checkpoint(row, "hard", 100, 30), undefined);
    assert.equal(resumePosition(row, "hard", 0, 50), 42);
    const cleared = freshEntry(row);
    assert.equal(checkpoint(cleared, "hard", 250, 42), undefined);
    assert.equal(cleared.resume_seconds, undefined);
    checkpoint(row, "hard", 250, undefined);
    assert.equal(resumePosition(row, "hard", 0, 50), undefined);
    checkpoint(row, "__proto__", 250, undefined);
    assert.equal(row.resume_seconds, undefined);
});

test("legacy bookmarks merge in position order without erasing labels or fabricating a visit", () => {
    const row = record();
    const old = {
        id: "__proto__", last: 350, favorite: true,
        marks: { hard: [10, 1.0001, 5, 19.9999, 5, -3, 0.9999, 10.0001] },
    };
    visit(row, record(), old, 0.001, false);
    assert.deepEqual(bookmarks(row, "hard").map((m) => [m.position, m.label]), [
        [-3, ""], [1, "Verse"], [5, ""], [10, ""], [20, "Last"],
    ]);
    assert.equal(row.card.favorite, true);
    assert.equal(row.selected, "__proto__");
    assert.equal(row.last_opened, 350);
    assert.equal(recordView(row, false).levels[1][0], "__proto__");
    visit(row, { ...record(), last_opened: 600 }, null, 0.001);
    assert.equal(row.selected, "hard");
    assert.equal(row.last_opened, 600);
});

test("a single mark edit preserves concurrent changes and accepts IDs shadowing object properties", () => {
    const row = record();
    assert.deepEqual(bookmarks(row, "__proto__"), []);
    changeMark(row, "__proto__", 0, true, 0.001);
    changeMark(row, "__proto__", 0.001, true, 0.001);
    changeMark(row, "hard", 10, true, 0.001);
    changeMark(row, "hard", 20, false, 0.001);
    assert.deepEqual(bookmarks(row, "hard"), [{ position: 1, label: "Verse" }, { position: 10, label: "" }]);
    assert.deepEqual(bookmarks(row, "__proto__"), [{ position: 0, label: "" }]);
    assert.equal(Object.getPrototypeOf(row.marks), Object.prototype);
    changeMark(row, "__proto__", 0, false, 0.001);
    assert.equal(Object.hasOwn(row.marks, "__proto__"), false);
    assert.throws(() => changeMark(row, "no", 1, true, 0.001));
    assert.throws(() => changeMark(row, "hard", NaN, true, 0.001));
    assert.throws(() => visit(row, record(), { marks: { no: [3] } }, 0.001));
    assert.throws(() => visit(row, record(), { marks: { hard: ["bad"] } }, 0.001));
});

test("v1 file order is recoverable only when the same primary and set of names are available", async () => {
    const row = record();
    const pairs = [["chart", "a"], ["c", "c"], ["b", "b"]];
    const expected = await digest(new TextEncoder().encode(JSON.stringify(pairs)));
    assert.equal(await legacyIdentity(row, ["chart", "c", "b"]), expected);
    assert.notEqual(await legacyIdentity(row, ["chart", "b", "c"]), expected);
    await assert.rejects(legacyIdentity(row, ["b", "chart", "c"]));
    await assert.rejects(legacyIdentity(row, ["chart", "c", "c"]));
    await assert.rejects(legacyIdentity(row, ["chart", "unknown", "b"]));
});

test("published bytes require both their declared size and digest", async () => {
    const data = new Uint8Array([1, 2, 3, 4]);
    const file = { bytes: 4, hash: await digest(data) };
    assert.equal(await verify(file, data), data);
    await assert.rejects(verify({ ...file, hash: "../bad" }, data));
    await assert.rejects(verify({ ...file, bytes: 5 }, data));
    await assert.rejects(verify(file, data.reverse()));
});

test("visual offsets preserve unrelated difficulties and keep only nonzero corrections after clearing history", () => {
    const entry = record();
    entry.marks = {};
    assert.equal(keepEntry(entry), false);
    assert.equal(chartOffset(entry, "__proto__"), 0);
    const limit = options.offsetLimitMs;
    changeOffset(entry, "__proto__", limit);
    changeOffset(entry, "hard", -limit);
    assert.equal(chartOffset(entry, "__proto__"), limit);
    assert.equal(chartOffset(entry, "hard"), -limit);
    assert.equal(Object.getPrototypeOf(entry.visual_offsets_ms), Object.prototype);
    assert.equal(entry.selected, "hard");
    changeOffset(entry, "hard", 0);
    assert.equal(chartOffset(entry, "hard"), 0);
    assert.equal(keepEntry(entry), true);
    changeOffset(entry, "__proto__", 0);
    assert.equal(Object.hasOwn(entry, "visual_offsets_ms"), false);
    assert.equal(keepEntry(entry), false);
    assert.throws(() => changeOffset(entry, "constructor", 1));
    for (const ms of [limit + 1, -limit - 1, 1.5, Infinity, NaN, "1", null]) {
        assert.throws(() => changeOffset(entry, "hard", ms));
        assert.throws(() => chartOffset({ ...entry, visual_offsets_ms: { hard: ms } }, "hard"));
    }
    assert.throws(() => chartOffset({ ...entry, visual_offsets_ms: { hard: 0 } }, "hard"));
});

test("an edit to a deleted preview starts from the inventory alone and leaves the old view untouched", () => {
    const previous = record();
    previous.card.added_at = 101;
    previous.card.favorite = previous.managed = true;
    changeOffset(previous, "__proto__", 12);
    const seed = freshEntry(previous);
    assert.deepEqual(seed.card, { ...previous.card, favorite: false, added_at: 0 });
    assert.equal(seed.last_opened, null);
    assert.equal(keepEntry(seed), false);
    assert.equal(chartOffset(seed, "__proto__"), 0);
    changeMark(seed, "hard", 1.5, true, 0.001);
    assert.equal(seed.marks.hard.length, 1);
    assert.equal(previous.marks.hard.length, 2);
    assert.equal(previous.last_opened, 250);
    assert.equal(previous.card.favorite, true);
    assert.equal(chartOffset(previous, "__proto__"), 12);
    seed.card.levels[0].name = "Other";
    seed.ids[0] = "other";
    assert.deepEqual(previous.ids, ["hard", "__proto__"]);
    assert.equal(previous.card.levels[0].name, "Hard");
});

test("a toggle between two bookmarks removes the nearer one, preferring the earlier one on ties", () => {
    const tolerance = 0.001;
    const step = 1 / 2048;
    const row = record();
    changeMark(row, "hard", 1 + 3 * step, true, tolerance);
    changeMark(row, "hard", 1 + 2 * step, false, tolerance);
    assert.deepEqual(bookmarks(row, "hard"), record().marks.hard);
    changeMark(row, "hard", 1 + 4 * step, true, tolerance);
    changeMark(row, "hard", 1 + 2 * step, false, tolerance);
    assert.equal(bookmarks(row, "hard")[0].position, 1 + 4 * step);
});

test("the library combines words across fields and filters before searching each package", () => {
    const row = record();
    row.card = { ...row.card, title: "Orbit ++", artist: "Mika", format: "adx" };
    row.card.levels[0].designer = "Zed";
    const sample = recordView(row, true);
    const old = {
        key: "__proto__", title: "Local tune", artist: "Mika", favorite: true, last: 0, levels: [["k", "Easy"]],
        source: "local", format: "pez",
    };
    const index = new SongIndex(new Map([[sample.key, sample], [old.key, old]]));
    const find = (query, filter = "all") => index.select(query, filter, "recent").map(item => item.key);
    assert.deepEqual(find("  \t "), ["key", "__proto__"]);
    assert.deepEqual(find(" ORBIT   ++　MIka oFFicial  zed ADx  9 HARD __proto__ "), ["key"]);
    assert.deepEqual(find("orbit k LOCAL"), []);
    assert.deepEqual(find("EASY  pEz", "favorite"), ["__proto__"]);
    assert.deepEqual(find("mika", "recent"), ["key"]);
    assert.deepEqual(find("mika", "sample"), ["key"]);
    assert.deepEqual(find("official", "favorite"), []);
    assert.deepEqual(find("Zed", "sample"), ["key"]);
    assert.deepEqual(find("Local tune"), ["__proto__"]);
});

test("switching sorts keeps input order on ties and visits replace stale fields", () => {
    const a = { key: "a", title: "West", artist: "North", last: 4, levels: [] };
    const b = { key: "b", title: "East", artist: "North", last: 4, levels: [] };
    const c = { key: "c", title: "East", artist: "South", last: 6, levels: [] };
    const index = new SongIndex(new Map([a, b, c].map(item => [item.key, item])));
    const keys = order => index.select("", "all", order).map(item => item.key);
    assert.deepEqual(keys("title"), ["b", "c", "a"]);
    assert.deepEqual(keys("artist"), ["b", "a", "c"]);
    assert.deepEqual(keys("recent"), ["c", "b", "a"]);
    assert.deepEqual(keys("title"), ["b", "c", "a"]);
    assert.deepEqual(index.select("west", "all", "recent"), [a]);
    const next = { ...a, last: 10, title: "South", favorite: true };
    index.put(next);
    assert.deepEqual(index.select("west", "all", "recent"), []);
    assert.deepEqual(index.select("south", "favorite", "recent"), [next]);
    assert.deepEqual(keys("recent"), ["a", "c", "b"]);
    index.put({ ...a, key: "d" });
    assert.deepEqual(keys("recent"), ["a", "c", "b", "d"]);
});

test("search shares the desktop width, voicing and kana rules across fields, including tags", () => {
    const row = record();
    row.card = {
        ...row.card, title: "Ａ＋１ ブルーアーカイヴ", artist: "は\u309aんだ", tags: ["つづき", "ＭＩＸ"],
        levels: [{ name: "ｶﾞｰﾄﾞ", designer: "ピアノ" }, { name: "②" }], source: "Festival",
    };
    const item = recordView(row, false);
    const index = new SongIndex(new Map([[item.key, item]]));
    const has = text => index.select(text, "all", "title").length === 1;
    for (const word of ["a+1", "ぶるー", "ﾌﾞﾙｰ", "ｶｲｳﾞ", "パンダ", "ﾊﾟﾝﾀﾞ", "ﾂﾂﾞｷ", "がーど", "ぴあの",
        "ﾋﾟｱﾉ　Ｍix ｳﾞ", "Festival", "local", "②"]) {
        assert.ok(has(word), word);
    }
    for (const word of ["はんだ", "ｯﾂﾞ", "ｶｰﾄﾞ", "2", "ぶるー missing"]) assert.ok(!has(word), word);
    assert.equal(item.title, row.card.title);
});

test("title and artist ordering fold width and kana, break ties by title and keep empty fields last", () => {
    const data = [
        { title: "Ｂ", artist: "ガ" }, { title: "A", artist: "ｶﾞ" }, { title: "　", artist: "" },
        { title: " あ ", artist: " か\u3099 " }, { title: "ア", artist: "が" }, { title: "C", artist: "  " },
    ];
    const index = new SongIndex(new Map(data.map((item, key) => [key, { ...item, key, last: 1 }])));
    const order = name => index.select("", "all", name).map(item => item.key);
    assert.deepEqual(order("title"), [1, 0, 5, 3, 4, 2]);
    assert.deepEqual(order("artist"), [1, 0, 3, 4, 5, 2]);
    assert.deepEqual(order("recent"), [1, 0, 5, 3, 4, 2]);
});

test("the index retains source order on full ties and compares supplementary characters as scalar values", () => {
    const entries = [
        { key: "astral", title: "𠀀", artist: "B", last: 2 },
        { key: "bmp", title: "鮮", artist: "C", last: 1 },
        { key: "first", title: "ΣΟΣ Ⅱ", artist: "Z", last: 3 },
        { key: "second", title: "σοσ Ⅱ", artist: "A", last: 3 },
        { key: "wide", title: "Ａ", artist: "D", last: 2 },
        { key: "high", title: "\uE000", artist: "A", last: 1 },
    ];
    const index = new SongIndex(new Map(entries.map(item => [item.key, { ...item, levels: [] }])));
    const keys = (name, query = "") => index.select(query, "all", name).map(item => item.key);
    assert.deepEqual(keys("artist", "σοσ"), ["second", "first"]);
    assert.deepEqual(keys("title"), ["wide", "first", "second", "bmp", "high", "astral"]);
    assert.deepEqual(keys("recent", "ΣΟΣ"), ["first", "second"]);
    assert.deepEqual(keys("title", "ii"), []);
});

test("name sorting trims the same Unicode whitespace as library search", () => {
    const titles = ["\u0085Z\u0085", "A", "\uFEFFA", "\u0085"];
    const index = new SongIndex(new Map(titles.map((title, key) => [key, { key, title, levels: [] }])));
    assert.deepEqual(index.select("", "all", "title").map(item => item.key), [1, 0, 2, 3]);
    assert.deepEqual(index.select("\uFEFFA", "all", "title").map(item => item.key), [2]);
});

test("level labels keep the source order and use the ID only when both display fields are empty", () => {
    const row = record();
    row.ids = ["one", "two", "__proto__", "last"];
    row.card.levels = [
        { name: "Master", level: "13+", designer: "Akira" },
        { name: "Extra", level: "", designer: "Akira" },
        { name: "", level: "", designer: "" },
        { name: "", level: "0", designer: "星" },
    ];
    const snapshot = recordView(row, false);
    row.card.levels[0].level = "14";
    assert.deepEqual(snapshot.levels, [
        ["one", "Master 13+"], ["two", "Extra"], ["__proto__", "__proto__"], ["last", "0"],
    ]);
    assert.deepEqual(snapshot.designers, ["Akira", "星"]);
});

test("only a valid adjacent kana and voicing mark combine, even after an earlier search", () => {
    const data = ["ウﾞ", "はﾟ", "ワﾞ", "ﾜ\u3099", "ｶﾞﾞ", "ﾞ", "Ｂﾟ", "は\u309a", "ΣＯΣ", "①"];
    const rows = data.map((title, key) => [key, { key, title, levels: [], last: data.length - key }]);
    const index = new SongIndex(new Map(rows));
    const find = query => index.select(query, "all", "recent").map(item => item.key);
    for (let pass = 0; pass < 2; ++pass) {
        assert.deepEqual(find("ゔ"), [0]);
        assert.deepEqual(find("パ"), [1, 7]);
        assert.deepEqual(find("わ゛"), [2]);
        assert.deepEqual(find("わ\u3099"), [3]);
        assert.deepEqual(find("が゛"), [4]);
        assert.deepEqual(find("ﾞ"), [2, 4, 5]);
        assert.deepEqual(find("b゜"), [6]);
        assert.deepEqual(find("σoσ"), [8]); // The full-width Latin O stays distinct from Greek omicron.
        assert.deepEqual(find("σοσ"), []);
        assert.deepEqual(find("1"), []);
    }
});


test("only original Slides borrow ring-only motion and sizes over generated lanes", () => {
    const entry = freshEntry(record());
    const spin = "ringFeedback.star_rotation";
    for (const invalid of [1, 0, "true", null]) {
        assert.throws(() => changeOverride(entry, "hard", spin, invalid));
    }
    assert.throws(() => changeOverride(entry, "hard", "lineFeedback.star_rotation", false));
    assert.throws(() => changeOverride(entry, "hard", "lineFeedback.sensor_map", true));
    changeOverride(entry, "hard", "ringFeedback.sensor_map", true);
    const opacity = "ringFeedback.sensor_opacity";
    for (const invalid of [true, 9, 91, "20", 10.1]) {
        assert.throws(() => changeOverride(entry, "hard", opacity, invalid));
    }
    changeOverride(entry, "hard", opacity, 10);
    assert.equal(chartOverrides(entry, "hard")[opacity], 10);
    for (const [key, value] of [[spin, false], ["ringFeedback.tap_size", 70], ["ringFeedback.slide_size", 80]]) {
        changeOverride(entry, "hard", key, value);
    }
    const prefs = chartOverrides(entry, "hard");
    const info = { field: "lines", mapping: {} };
    const player = { info, viewValue: key => prefs[key] };
    assert.equal(activeFeedback(player).star_rotation, undefined);
    prefs.slideStyle = "original";
    const original = activeFeedback(player);
    assert.equal(original.star_rotation, false);
    assert.equal(original.sensor_map, undefined);
    assert.equal(original.tap_size, 70);
    assert.equal(original.slide_size, 80);
    info.mapping = null;
    assert.equal(activeFeedback(player).star_rotation, undefined);
    changeOverride(entry, "hard", spin, undefined);
    assert.equal(Object.hasOwn(chartOverrides(entry, "hard"), spin), false);
});


test("ring motion rejects excess precision and keeps zero distinct from inheritance", () => {
    const entry = freshEntry(record());
    for (const [key, values] of [
        ["appearRate", [0, -1, 0.4001, 1.001, false, "0.5"]],
        ["slideFadeMs", [-5001, 5001, -0.01, true, "-1"]],
    ]) {
        for (const value of values) assert.throws(() => changeOverride(entry, "hard", key, value));
    }
    changeOverride(entry, "hard", "appearRate", 0.001);
    changeOverride(entry, "hard", "slideFadeMs", 0);
    assert.deepEqual(chartOverrides(entry, "hard"), { appearRate: 0.001, slideFadeMs: 0 });
    changeOverride(entry, "hard", "slideFadeMs", undefined);
    assert.deepEqual(chartOverrides(entry, "hard"), { appearRate: 0.001 });
    assert.deepEqual(chartOverrides(entry, "easy"), {});
});
