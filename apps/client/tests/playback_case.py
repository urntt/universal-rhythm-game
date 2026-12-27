"""Compare loop timing and direct draws in an offline browser, using the native test's chart and controls."""

import json
import time
from pathlib import Path

from playwright.sync_api import Page, expect

CASE = json.loads(Path(__file__).with_name("playback.json").read_text(encoding="utf-8"))
PROBE = Path(__file__).with_name("playback-probe.mjs")


def prepare(page: Page, url: str):
    page.goto(url)
    page.locator("#library").wait_for()
    page.locator("#settings").tap()

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    button("Offline use").tap()
    for name in ["Full app", "Both Unary samples"]:
        button("Download " + name).tap()
        expect(button("Ready " + name)).to_be_disabled(timeout=60000)
    page.evaluate("""async ({ controls, rate, offset_ms, fps }) => {
        const db = await import("./database.mjs");
        const { music, hits, guide, pitch } = controls;
        await db.saveSettings({}, {
            music: Math.round(music * 100), hits: Math.round(hits * 100), guide: Math.round(guide * 100),
            pitch: pitch.mode === "keep", fps, rate, offset: offset_ms, hide: false, monitor: true,
        });
    }""", CASE)


def run(page: Page, seconds: int, webkit: bool):
    expect(page.locator("#chart")).to_have_value(CASE["chart"])
    expect(page.locator("#rate")).to_have_value(str(CASE["rate"]))
    page.evaluate(PROBE.read_text(encoding="utf-8"), CASE)
    expect(page.locator("#notice")).to_have_text("Loop enabled")
    page.wait_for_function("() => playback.ready()")
    page.locator("#play").tap()
    page.wait_for_function("() => playback.read().frames >= 3")
    start = time.monotonic()
    interval = min(seconds / 4, CASE["switch_seconds"])
    switch = 1
    sought = False

    def report(finish=False):
        data = page.evaluate("() => playback.finish()" if finish else "() => playback.read()")
        data["wall"] = round(time.monotonic() - start, 3)
        print(json.dumps(data), flush=True)
        assert data["problem"] is None, data
        # In WebKit the closed server and service worker response prove offline loading.
        assert webkit or not data["online"], data
        return data

    previous = report()
    while True:
        deadline = min(seconds, switch * interval, seconds if sought else seconds / 2, previous["wall"] + 30)
        remaining = start + deadline - time.monotonic()
        if remaining > 0:
            page.wait_for_timeout(remaining * 1000)
        current = report()
        if current["wall"] - previous["wall"] > 2:
            assert current["clock"] > previous["clock"], current
        assert current["starts"] == current["stops"] + 1, current
        previous = current
        if not sought and deadline >= seconds / 2:
            page.evaluate("() => playback.seek()")
            page.wait_for_function("() => playback.read().starts >= 2")
            sought = True
        if deadline >= seconds:
            break
        if deadline >= switch * interval:
            field = "lines" if switch % 2 else "ring"
            page.locator("#" + field).click()
            expect(page.locator("#" + field)).to_have_attribute("aria-pressed", "true")
            page.wait_for_function("field => playback.read().view === field", arg=field)
            switch += 1
    page.locator("#play").tap()
    page.wait_for_function("() => playback.read().starts === playback.read().stops")
    final = report(True)
    assert sought and final["starts"] == 2, final
    assert final["laps"] > 0 and final["layouts"] == switch - 1, final
    assert final["ring"] and final["lines"], final
