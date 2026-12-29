import assert from "node:assert/strict";
import test from "node:test";

import { content, dialog, nodes } from "./panel-fixture.mjs";
import { Client } from "../web/client.mjs";
import { diagnostics } from "../web/diagnostics.mjs";
import { journal } from "../web/journal.mjs";

function find(label, node = content) {
    if (node.tagName === "BUTTON" && node.textContent === label) return node;
    for (const child of node.children) {
        const found = find(label, child);
        if (found) return found;
    }
}

// Only the UI owns the lifetime of these controls. Storage and redaction are tested with real data separately.
async function open(t, mixer = { mediaStatus: "" }) {
    const policy = { level: "info", days: 14, capacity: 100, crashDays: 90 };
    const state = { policy, records: [], crashCount: 0 };
    const options = {
        levels: ["info"], modules: [], days: [1, 14, 90], capacities: [100], page: 10, maxText: 2000, maxAttached: 15,
    };
    t.mock.getter(journal, "options", () => options);
    t.mock.method(journal, "read", async () => state);
    const clear = t.mock.method(journal, "clear", async () => state);
    t.mock.method(Client.prototype, "call", async (type) => {
        if (type === "logStart") return;
        if (type === "logSearch") return { count: 1, total: 1, offset: 0, text: "event" };
        if (type === "logText") return "selected events";
        assert.fail(type);
    });
    dialog.open = true;
    t.after(() => dialog.close());
    await diagnostics({ backend: "Canvas 2D", mixer });
    return clear;
}

test("current media issues refresh separately from the events returned for export", async (t) => {
    const mixer = { mediaStatus: "Artwork unavailable." };
    await open(t, mixer);
    const rows = () => content.children.map((node) => node.textContent);
    assert.ok(rows().includes("Current chart media"));
    assert.ok(rows().includes(mixer.mediaStatus));
    await find("Export matches").onclick();
    const output = content.children.find((node) => node.tagName === "TEXTAREA");
    assert.equal(output.value, "selected events");
    mixer.mediaStatus = "";
    await find("Back to logs").onclick();
    assert.ok(!rows().includes("Current chart media"));
    assert.ok(!rows().includes("Artwork unavailable."));
});

test("a cancelled clear cannot be confirmed later by its old button", async (t) => {
    const clear = await open(t);
    await find("Log settings").onclick();
    await find("Clear run log").onclick();
    const stale = find("Confirm clear");
    await find("Cancel").onclick();
    await stale.onclick();
    assert.equal(clear.mock.callCount(), 0);
    assert.equal(nodes.panelTitle.textContent, "Log settings");
    await find("Clear run log").onclick();
    await find("Confirm clear").onclick();
    assert.equal(clear.mock.callCount(), 1);
});

test("closing the dialog retires exports immediately, before the close event", async (t) => {
    await open(t);
    const sent = [];
    Object.defineProperty(navigator, "clipboard", {
        configurable: true, value: { writeText: async (value) => sent.push(value) },
    });
    t.after(() => delete navigator.clipboard);
    await find("Export matches").onclick();
    const copy = find("Copy");
    await copy.onclick();
    assert.deepEqual(sent, ["selected events"]);
    dialog.open = false;
    await copy.onclick();
    assert.deepEqual(sent, ["selected events"]);
});

test("a retired draft cannot restore attachments or overwrite the user's new text", async (t) => {
    await open(t);
    const field = () => content.children.find((node) => node.tagName === "TEXTAREA");
    const attachment = () => content.children.find((node) => node.tagName === "LABEL").children.at(-1);
    await find("Create report").onclick();
    const stale = field(), oldCheck = attachment();
    await find("Back to logs").onclick();
    await find("Create report").onclick();
    field().value = "current";
    field().oninput();
    attachment().checked = false;
    await attachment().onchange();
    stale.value = "withdrawn";
    stale.oninput();
    oldCheck.checked = true;
    await oldCheck.onchange();
    await find("Back to logs").onclick();
    await find("Create report").onclick();
    assert.deepEqual([field().value, attachment().checked], ["current", false]);
});

test("changes from an old search field cannot alter the applied filter", async (t) => {
    await open(t);
    const form = () => content.children.find((node) => node.tagName === "FORM");
    const input = form().children[0];
    input.value = "output";
    input.oninput();
    await form().onsubmit({ preventDefault() {} });
    input.value = "different";
    input.oninput();
    await find("Log settings").onclick();
    await find("Back to logs").onclick();
    assert.equal(form().children[0].value, "output");
});

test("a late clipboard refusal cannot take focus away from the next page", async (t) => {
    await open(t);
    let reject;
    Object.defineProperty(navigator, "clipboard", {
        configurable: true, value: { writeText: () => new Promise((_, fail) => { reject = fail; }) },
    });
    t.after(() => delete navigator.clipboard);
    await find("Export matches").onclick();
    const preview = content.children.find((node) => node.tagName === "TEXTAREA");
    const pending = find("Copy").onclick();
    await find("Back to logs").onclick();
    find("Log settings").focus();
    reject(Error("clipboard denied"));
    await pending;
    assert.equal(document.activeElement, find("Log settings"));
    assert.equal(preview.selected, undefined);
});

test("clear confirmation focuses Cancel and can be dismissed without applying or losing edits", async (t) => {
    const clear = await open(t);
    const save = t.mock.method(journal, "save", async (policy) => ({ policy, records: [], crashCount: 0 }));
    await find("Log settings").onclick();
    const days = () => content.children.filter((node) => node.tagName === "LABEL")[1].children[1];
    days().value = "1";
    await days().onchange();
    const previous = days();
    await find("Clear run log").onclick();
    assert.equal(document.activeElement, find("Cancel"));
    previous.value = "14";
    await previous.onchange();
    await find("Cancel").onclick();
    assert.equal(Number(days().value), 1);
    assert.equal(clear.mock.callCount(), 0);
    assert.equal(save.mock.callCount(), 0);
    await find("Apply settings").onclick();
    const [next, initial] = save.mock.calls[0].arguments;
    assert.equal(next.days, 1);
    assert.equal(initial.days, 14);
});

test("cancel keeps pending log settings but leaving the settings page drops them", async (t) => {
    await open(t);
    const limit = () => content.children.filter((node) => node.tagName === "LABEL").at(-1).children[1];
    await find("Log settings").onclick();
    limit().value = "14";
    await limit().onchange();
    await find("Clear run log").onclick();
    await find("Cancel").onclick();
    assert.equal(Number(limit().value), 14);
    await find("Back to logs").onclick();
    await find("Log settings").onclick();
    assert.equal(Number(limit().value), 90);
});
