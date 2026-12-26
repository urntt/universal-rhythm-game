import assert from "node:assert/strict";
import test from "node:test";
import { Installation } from "../web/install.mjs";

function host(standalone = false) {
    const mode = Object.assign(new EventTarget(), { matches: standalone });
    const browser = Object.assign(new EventTarget(), {
        navigator: {},
        matchMedia: (query) => {
            assert.equal(query, "(display-mode: standalone)");
            return mode;
        },
    });
    const changes = [];
    const install = new Installation(browser, () => changes.push(install.state));
    const offer = (prompt, userChoice) => {
        const event = new Event("beforeinstallprompt", { cancelable: true });
        browser.dispatchEvent(Object.assign(event, { prompt, userChoice }));
        return event;
    };
    return { install, changes, offer, mode, browser };
}

test("a manual route remains when the browser provides no usable offer", async () => {
    const { install, changes, offer } = host();
    assert.equal(install.state, "menu");
    assert.equal(offer().defaultPrevented, false);
    await install.request();
    assert.deepEqual(changes, []);
});

test("a prompt belongs to one gesture and may report userChoice separately", async () => {
    const { install, changes, offer } = host();
    const choice = Promise.withResolvers();
    let calls = 0;
    const event = offer(function() {
        assert.equal(this, event);
        ++calls;
    }, choice.promise);
    assert.equal(event.defaultPrevented, true);
    assert.equal(install.state, "ready");
    assert.equal(calls, 0);
    const first = install.request();
    assert.equal(calls, 1);
    await install.request();
    assert.equal(install.state, "waiting");
    choice.resolve({ outcome: "dismissed" });
    await first;
    await install.request();
    assert.equal(calls, 1);
    assert.deepEqual(changes, ["ready", "waiting", "dismissed"]);
    offer(async () => ({ outcome: "accepted" }));
    await install.request();
    assert.equal(install.state, "accepted");
});

test("confirmed installation wins over a delayed prompt outcome and retires any second offer", async () => {
    const { install, browser, offer } = host();
    const choice = Promise.withResolvers();
    const request = () => choice.promise;
    offer(request);
    const first = install.request();
    offer(() => assert.fail("The browser already installed this copy"));
    assert.equal(install.state, "waiting");
    browser.dispatchEvent(new Event("appinstalled"));
    choice.resolve({ outcome: "dismissed" });
    await first;
    await install.request();
    assert.equal(install.state, "installed");
});

test("prompt errors return to browser guidance and do not discard a newer offer", async () => {
    const { install, offer } = host();
    for (const prompt of [
        () => { throw Error("private"); },
        async () => { throw Error("private"); },
        async () => undefined,
    ]) {
        offer(prompt);
        await install.request();
        assert.equal(install.state, "failed");
    }
    const choice = Promise.withResolvers();
    offer(() => choice.promise);
    const previous = install.request();
    offer(async () => ({ outcome: "accepted" }));
    choice.reject(Error("obsolete"));
    await previous;
    assert.equal(install.state, "ready");
    await install.request();
    assert.equal(install.state, "accepted");
});

test("an app window checks downloads locally even when an install offer is sent", async () => {
    for (const legacy of [false, true]) {
        const { install, browser, mode, offer } = host(!legacy);
        browser.navigator.standalone = legacy;
        assert.equal(install.state, "standalone");
        assert.equal(offer(assert.fail).defaultPrevented, false);
        await install.request();
        browser.navigator.standalone = false;
        mode.matches = false;
        mode.dispatchEvent(new Event("change"));
        assert.equal(install.state, "menu");
        offer(assert.fail);
        mode.matches = true;
        mode.dispatchEvent(new Event("change"));
        await install.request();
        assert.equal(install.state, "standalone");
    }
});
