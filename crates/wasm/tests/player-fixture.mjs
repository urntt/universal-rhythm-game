import assert from "node:assert/strict";

import { createPlayer } from "../examples/worker/player.mjs";

// Drive the same playback callbacks that the page wires up. Advance the media clock independently of the UI.
export function setup(music = async () => ({ bytes: new Uint8Array([1]) })) {
    const nodes = new Map();
    const events = {};
    const $ = (name) => {
        if (!nodes.has(name)) {
            const element = {
                attributes: {},
                value: name === "speed" ? "1" : "",
                style: { setProperty() {} },
                setAttribute(key, value) { this.attributes[key] = value; },
                querySelector: () => element,
            };
            nodes.set(name, element);
        }
        return nodes.get(name);
    };
    const tracks = [];
    const frames = new Map();
    let next = 0;
    let now = 0;
    class Audio {
        duration = NaN;
        paused = true;
        ended = false;
        readyState = 0;
        constructor() { tracks.push(this); }
        play() {
            this.paused = false;
            this.ended = false;
            return Promise.resolve();
        }
        pause() { this.paused = true; }
        load() { this.disposed = true; }
        removeAttribute(name) { delete this[name]; }
        metadata(seconds) {
            this.duration = seconds;
            this.readyState = 1;
            this.onloadedmetadata?.();
        }
        finish() {
            this.currentTime = this.duration;
            this.paused = this.ended = true;
        }
    }
    const env = {
        Audio,
        performance: { now: () => now },
        document: { hidden: false, addEventListener: (name, fn) => { events[name] = fn; } },
        requestAnimationFrame: (fn) => { frames.set(++next, fn); return next; },
        cancelAnimationFrame: (id) => frames.delete(id),
    };
    const rendered = [];
    const player = createPlayer({ $, t: (_, en) => en, render: (at) => rendered.push(at), music, env });
    const stats = (duration = 12) => ({ duration, density: [1, 0, 2] });
    player.load(stats(), 1, true);
    function step(seconds) {
        now += seconds * 1000;
        assert.equal(frames.size, 1);
        const current = [...frames.values()];
        frames.clear();
        current[0]();
        return player.position();
    }
    return { $, player, env, stats, events, frames, tracks, step, rendered };
}

export function mark({ $, player }, a, b) {
    player.seek(a);
    $("markA").onclick();
    player.seek(b);
    $("markB").onclick();
}
