import assert from "node:assert/strict";
import test from "node:test";

import { resizeFence } from "../web/draw.mjs";

function device() {
    const gl = {
        canvas: { width: 300, height: 200 },
        SYNC_GPU_COMMANDS_COMPLETE: 1, TIMEOUT_EXPIRED: 2, CONDITION_SATISFIED: 3,
        ALREADY_SIGNALED: 4, WAIT_FAILED: 5,
        created: 0, deleted: 0, polls: 0, flushed: 0, lost: false,
        isContextLost() { return this.lost; },
        fenceSync(condition, flags) {
            assert.equal(condition, this.SYNC_GPU_COMMANDS_COMPLETE);
            assert.equal(flags, 0);
            assert.equal(this.created, this.deleted);
            return ++this.created;
        },
        flush() { this.flushed++; },
        clientWaitSync(handle, flags, timeout) {
            assert.equal(handle, this.created);
            assert.equal(flags, 0);
            assert.equal(timeout, 0);
            this.polls++;
            return this.status;
        },
        deleteSync(handle) {
            assert.equal(handle, this.created);
            this.deleted++;
        },
    };
    gl.status = gl.TIMEOUT_EXPIRED;
    return { gl, resize: resizeFence(gl) };
}

test("an initial render, a steady viewport and a paused resize need no fence", () => {
    const { gl, resize } = device();
    assert.equal(resize.ready(400, 250, 0), true);
    resize.submitted();
    assert.equal(resize.ready(300, 200, 16), true);
    resize.submitted();
    assert.equal(resize.ready(400, 250), true);
    assert.equal(gl.created, 0);
    assert.equal(gl.polls, 0);
});

test("a superseded request at the current size cannot retire the last submitted frame", () => {
    for (const resizing of [false, true]) {
        const { gl, resize } = device();
        resize.submitted();
        if (resizing) assert.equal(resize.ready(300, 350, 0), false);
        assert.equal(resize.ready(300, 200, 16), true);
        assert.equal(gl.deleted, gl.created);
        // A view change supersedes the Worker result before draw() can submit another frame.
        assert.equal(resize.ready(300, 450, 32), false);
        gl.status = gl.CONDITION_SATISFIED;
        assert.equal(resize.ready(300, 450, 48), true);
        assert.equal(gl.deleted, gl.created);
    }
});

test("all requested sizes share one nonblocking wait until the previous frame is ready", () => {
    for (const status of ["ALREADY_SIGNALED", "CONDITION_SATISFIED"]) {
        const { gl, resize } = device();
        resize.submitted();
        assert.equal(resize.ready(300, 360, 0), false);
        assert.equal(resize.ready(400, 240, 17), false);
        assert.equal(gl.created, 1);
        assert.equal(gl.flushed, 1);
        gl.status = gl[status];
        assert.equal(resize.ready(560, 240, 32), true);
        assert.equal(gl.polls, 3);
        assert.equal(gl.deleted, 1);
        // A superseded worker request submitted no new graphics commands.
        assert.equal(resize.ready(600, 240, 48), true);
        assert.equal(gl.created, 1);
    }
});

test("returning to the old size, pausing or leaving retires a pending fence", () => {
    const { gl, resize } = device();
    for (const cancel of [
        () => resize.ready(300, 200, 150),
        () => resize.ready(400, 200),
        () => resize.clear(),
    ]) {
        resize.submitted();
        assert.equal(resize.ready(400, 200, 100), false);
        assert.notEqual(cancel(), false);
        resize.clear();
        assert.equal(gl.deleted, gl.created);
    }
    assert.equal(gl.created, 3);
    assert.equal(gl.polls, 3);
});

test("a stalled or failed fence cannot suppress drawing indefinitely", () => {
    const { gl, resize } = device();
    resize.submitted();
    assert.equal(resize.ready(300, 201, 100), false);
    assert.equal(resize.ready(300, 202, 599), false);
    assert.equal(resize.ready(300, 203, 600), true);
    assert.equal(gl.deleted, 1);
    gl.status = gl.WAIT_FAILED;
    resize.submitted();
    assert.equal(resize.ready(300, 204, 620), true);
    assert.equal(gl.deleted, 2);
    gl.fenceSync = () => null;
    resize.submitted();
    assert.equal(resize.ready(300, 205, 640), true);
    assert.equal(gl.deleted, 2);
});

test("a lost context owns its orphaned fence", () => {
    const { gl, resize } = device();
    resize.submitted();
    assert.equal(resize.ready(300, 201, 50), false);
    gl.lost = true;
    assert.equal(resize.ready(300, 201, 66), true);
    resize.clear();
    assert.equal(gl.polls, 1);
    assert.equal(gl.deleted, 0);
});
