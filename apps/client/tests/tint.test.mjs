import assert from "node:assert/strict";
import test from "node:test";

// Just enough of a page for the filters: elements found by ID, children kept in order.
function page() {
    const byId = new Map();
    const element = () => {
        const node = {
            style: {}, children: [], attributes: {}, parent: undefined, _id: "",
            get id() { return this._id; },
            set id(value) { this._id = value; byId.set(value, this); },
            get childElementCount() { return this.children.length; },
            get firstElementChild() { return this.children[0]; },
            append(...nodes) {
                for (const child of nodes) {
                    child.parent = this;
                    this.children.push(child);
                }
            },
            remove() {
                this.parent.children.splice(this.parent.children.indexOf(this), 1);
                byId.delete(this._id);
            },
            setAttribute(key, value) { this.attributes[key] = value; },
        };
        return node;
    };
    globalThis.document = {
        createElementNS: () => element(),
        getElementById: (id) => byId.get(id) ?? null,
        body: element(),
    };
}

page();
const { tintFilter } = await import("../web/tint.mjs");

test("a tint in use keeps its filter while another color changes every frame", () => {
    const steady = [128, 64, 255];
    for (let frame = 0; frame < 40; frame++) {
        const id = tintFilter(steady);
        // A line fading through colors asks for a new one each frame, after the steady part.
        tintFilter([frame, 0, 0]);
        assert.ok(document.getElementById(id), `frame ${frame}: the steady tint lost its filter`);
    }
    assert.equal(document.getElementById("tints").childElementCount, 16);
});
