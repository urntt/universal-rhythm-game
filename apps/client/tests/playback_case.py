"""Compare loop timing and direct draws in an offline browser, using the native test's chart and controls."""

import json
import statistics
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


def run(page: Page, seconds: int, webkit: bool, output=None):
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
        # Each completed draw used an earlier read of the same AudioContext.
        assert 0 <= data["clock"] <= data["audioSeconds"] + 1e-6, data
        # In WebKit the closed server and service worker response prove offline loading.
        assert webkit or not data["online"], data
        return data

    def seek():
        page.evaluate("() => playback.seek()")
        page.wait_for_function("() => playback.read().starts >= 2")

    previous = report()
    if output:
        output.sample()
    while True:
        deadline = min(seconds, switch * interval, seconds if sought else seconds / 2, previous["wall"] + 30)
        remaining = start + deadline - time.monotonic()
        if remaining > 0:
            page.wait_for_timeout(remaining * 1000)
        current = report()
        if current["wall"] - previous["wall"] > 2:
            for key in ("clock", "audioSeconds", "activeSeconds"):
                assert current[key] > previous[key], current
        assert current["starts"] == current["stops"] + 1, current
        previous = current
        if not sought and deadline >= seconds / 2:
            if output:
                output.sample_seek(seek)
            else:
                seek()
            sought = True
        if deadline >= seconds:
            break
        if deadline >= switch * interval:
            field = "lines" if switch % 2 else "ring"
            page.locator("#" + field).click()
            expect(page.locator("#" + field)).to_have_attribute("aria-pressed", "true")
            page.wait_for_function("field => playback.read().view === field", arg=field)
            switch += 1
    expect(page.locator("#frameBaseLabel")).to_have_text("Loop processing")
    expect(page.locator("#frameOutputLabel")).to_have_text("Loop output")
    page.locator("#play").tap()
    page.wait_for_function("() => playback.read().starts === playback.read().stops")
    final = report(True)
    assert sought and final["starts"] == 2, final
    assert final["laps"] > 0 and final["layouts"] == switch - 1, final
    assert final["ring"] and final["lines"], final
    if output:
        output.verify(page.evaluate("() => playback.reference()"))
    sync_review(page)
    music_review(page)


def sync_review(page: Page):
    panel = page.locator("#panelContent")

    def button(name):
        return panel.get_by_role("button", name=name, exact=True)

    measured = page.evaluate("() => playback.sync()")
    samples = measured["leads"]
    assert len(samples) > 1, "need two submission and music pairs after seek"
    page.locator("#audio").tap()
    button("Timing calibration").tap()
    button("Sync test").press("Enter")
    stats = panel.locator(".sync-stats")
    for text in ["Median lead", "Minimum lead", "Maximum lead", "Web Audio loop", "4.0 s",
                 "Loop processing", "Loop output"]:
        expect(stats).to_contain_text(text)
    assert panel.evaluate("node => node.scrollWidth <= node.clientWidth + 1")
    with page.expect_download() as saved:
        button("Export").tap()
    assert saved.value.suggested_filename == "urg-playback-sync.json"
    report = json.loads(saved.value.path().read_text(encoding="utf-8"))
    print(json.dumps(report), flush=True)
    assert report["format"] == "urg-playback-sync-1" and report["estimated"] is True
    assert len(report) == 15 and report["count"] == len(samples) <= report["sampleLimit"]
    assert report["offsetMs"] == CASE["offset_ms"] and report["rate"] == CASE["rate"]
    assert abs(statistics.median(samples) - report["medianLeadMs"]) < 1e-6
    assert abs(statistics.pstdev(samples) - report["jitterMs"]) < 1e-6
    assert abs(min(samples) - report["minLeadMs"]) < 1e-6
    assert abs(max(samples) - report["maxLeadMs"]) < 1e-6
    assert report["maxLeadMs"] <= CASE["offset_ms"] + 0.1
    rows = stats.locator("dt, dd").all_text_contents()
    values = dict(zip(rows[::2], rows[1::2]))
    span = measured["span"]
    difference = (span - report["spanSeconds"]) * 1000
    assert abs(float(values["Audio elapsed"].removesuffix(" s")) - span) <= 0.000501
    assert abs(float(values["Audio minus page"].removesuffix(" ms")) - difference) <= 0.0501
    print(f"Paired loop time {span:.3f} s, audio minus page {difference:+.1f} ms.", flush=True)
    counters = measured["counters"]
    reported = values["Reported underruns"]
    if all(pair and None not in pair for pair in counters) and all(
        e0 <= e1 and s0 <= s1 for (e0, s0), (e1, s1) in zip(counters, counters[1:])
    ):
        events, duration = reported.removesuffix(" ms").split(" · ")
        assert int(events) == counters[-1][0] - counters[0][0]
        assert abs(float(duration) - (counters[-1][1] - counters[0][1]) * 1000) <= 0.0501
    else:
        assert reported == "—", reported
    print(f"Reported underruns for the retained pairs: {reported}", flush=True)
    short = report["spanSeconds"] < report["minimumDriftSeconds"]
    assert (report["driftMsPerMinute"] is None) == short
    assert (report["residualMs"] is None) == short
    button("Clear").tap()
    expect(panel).to_contain_text("No sync readings")
    expect(button("Export")).to_have_count(0)
    page.keyboard.press("Escape")
    expect(button("Sync test")).to_be_focused()
    button("Sync test").press("Enter")
    expect(panel).to_contain_text("No sync readings")
    button("Back to calibration").tap()
    expect(button("Sync test")).to_be_focused()


def music_review(page: Page):
    # Use ordinary media playback with the loop stopped, then retire the segment via Settings.
    panel = page.locator("#panelContent")

    def button(name):
        return panel.get_by_role("button", name=name, exact=True)

    def review():
        page.locator("#audio").tap()
        button("Timing calibration").tap()
        button("Sync test").tap()

    page.locator("#close").tap()
    loop = page.locator("#loop")
    loop.tap()
    expect(loop).to_have_attribute("aria-pressed", "false")
    # The music speed takes a typed rate beside its list (D814).
    page.locator("#rate").click()
    page.locator("#rate").fill("1")
    page.locator("#rate").press("Enter")
    page.locator("#play").tap()
    page.wait_for_function("""() => !document.getElementById("music").paused &&
        !document.getElementById("frameAudio").hidden &&
        document.getElementById("frameLead").textContent.endsWith(" ms")""")
    expect(page.locator("#frameBaseLabel")).to_have_text("Cue processing")
    expect(page.locator("#frameOutputLabel")).to_have_text("Cue output")
    page.locator("#play").tap()
    review()
    stats = panel.locator(".sync-stats")
    for text in ["1×", "Media element", "Cue processing", "Cue output"]:
        expect(stats).to_contain_text(text)
    expect(stats).not_to_contain_text("Web Audio loop")
    expect(stats).not_to_contain_text("Audio elapsed")
    expect(stats).not_to_contain_text("Audio minus page")
    expect(stats).not_to_contain_text("Reported underruns")
    expect(button("Export")).to_be_enabled()
    page.locator("#close").tap()
    page.locator("#settings").tap()
    panel.get_by_role("switch", name="Performance monitor").uncheck()
    page.locator("#close").tap()
    review()
    expect(panel).to_contain_text("No sync readings")
    expect(button("Export")).to_have_count(0)
    button("Enable monitor").tap()
    expect(button("Enable monitor")).to_have_count(0)
    page.locator("#close").tap()
    expect(page.locator("#frameRate")).to_have_text("Paused")
    print("Verified sync review on the media clock and cleared it by disabling the monitor.")
