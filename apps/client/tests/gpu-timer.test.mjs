import assert from "node:assert/strict";
import test from "node:test";
import { gpuTimer } from "../web/gpu-timer.mjs";

function renderer() {
    const ext = { TIME_ELAPSED_EXT: 1, QUERY_COUNTER_BITS_EXT: 2, GPU_DISJOINT_EXT: 3 };
    const gl = {
        QUERY_RESULT_AVAILABLE: 4,
        QUERY_RESULT: 5,
        created: 0, deleted: 0, finished: 0, available: false, disjoint: false,
        active: false, lost: false, reads: 0, elapsed: 1_500_000,
        isContextLost() { return this.lost; },
        getExtension(name) {
            assert.equal(name, "EXT_disjoint_timer_query_webgl2");
            return ext;
        },
        getQuery(target, key) {
            assert.equal(target, ext.TIME_ELAPSED_EXT);
            assert.equal(key, ext.QUERY_COUNTER_BITS_EXT);
            return 64;
        },
        getParameter(key) {
            assert.equal(key, ext.GPU_DISJOINT_EXT);
            return this.disjoint;
        },
        createQuery() {
            assert.equal(this.created, this.deleted);
            return { serial: ++this.created };
        },
        beginQuery(target, query) {
            assert.equal(target, ext.TIME_ELAPSED_EXT);
            assert.equal(query.serial, this.created);
            assert.equal(this.active, false);
            this.active = true;
        },
        endQuery(target) {
            assert.equal(target, ext.TIME_ELAPSED_EXT);
            assert.equal(this.active, true);
            this.active = false;
            this.finished++;
        },
        getQueryParameter(query, key) {
            assert.equal(this.active, false);
            assert.equal(query.serial, this.created);
            if (key === this.QUERY_RESULT_AVAILABLE) return this.available;
            assert.equal(key, this.QUERY_RESULT);
            assert.ok(this.available && !this.disjoint, "must not wait for or trust an invalid sample");
            this.reads++;
            return this.elapsed;
        },
        deleteQuery(query) {
            assert.equal(query.serial, ++this.deleted);
            assert.equal(this.active, false);
        },
    };
    return gl;
}

function frame(timer) {
    const previous = timer.begin();
    timer.end();
    return previous;
}

test("a sample never waits for an earlier one or creates a queue", () => {
    const gl = renderer();
    const timer = gpuTimer(gl);
    assert.equal(frame(timer), undefined);
    for (let i = 0; i < 50; ++i) assert.equal(frame(timer), undefined);
    assert.deepEqual([gl.created, gl.reads, gl.finished], [1, 0, 1]);
    gl.available = true;
    assert.equal(frame(timer), 1.5);
    assert.deepEqual([gl.created, gl.reads, gl.finished], [2, 1, 2]);
    timer.clear();
    timer.clear();
    assert.equal(gl.deleted, 2);
    assert.equal(frame(timer), undefined);
    assert.equal(gl.reads, 1);
});

test("timer resets discard pending and completed queries before reading a result", () => {
    for (const available of [true, false]) {
        const gl = renderer();
        const timer = gpuTimer(gl);
        frame(timer);
        gl.disjoint = true;
        gl.available = available;
        assert.equal(frame(timer), undefined);
        assert.deepEqual([gl.deleted, gl.created, gl.reads], [1, 1, 0]);
        gl.disjoint = false;
        assert.equal(frame(timer), undefined);
        gl.available = true;
        assert.equal(frame(timer), 1.5);
        for (gl.elapsed of [0, -1, NaN, Infinity, null]) assert.equal(frame(timer), undefined);
    }
});

test("missing extensions, zero counter bits, allocation failure or context loss leave no timing", () => {
    for (const methods of [{ getExtension: () => null }, { getQuery: () => 0 }, { createQuery: () => null }]) {
        const gl = Object.assign(renderer(), methods);
        const timer = gpuTimer(gl);
        assert.equal(frame(timer), undefined);
        assert.equal(gl.finished, 0);
        timer.clear();
        assert.equal(gl.deleted, 0);
    }
    const gl = renderer();
    const timer = gpuTimer(gl);
    frame(timer);
    gl.lost = gl.available = true;
    assert.equal(frame(timer), undefined);
    assert.equal(gl.reads, 0);
    assert.equal(gl.created, 1);
    timer.clear();
});
