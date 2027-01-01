"""Check large libraries in a fresh profile, separate from the offline restart and migration tests."""

import json
import time

from playwright.sync_api import Page, expect

LARGE = 10_000


def viewport(page: Page, ratio=None):
    state = page.evaluate("""async ratio => {
        const root = document.documentElement;
        if (ratio !== null) scrollTo(0, ratio * (root.scrollHeight - innerHeight));
        // Allow the scroll handler, ResizeObserver and any resulting corrections to settle.
        for (let i = 0; i < 5; ++i) await new Promise(requestAnimationFrame);
        const cards = [...document.querySelectorAll(".song-card")];
        const visible = cards.filter(card => card.getBoundingClientRect().bottom > 0
            && card.getBoundingClientRect().top < innerHeight);
        return {
            width: root.scrollWidth, count: cards.length, remaining: root.scrollHeight - innerHeight - scrollY,
            visible: visible.map(card => Number(card.getAttribute("aria-posinset"))),
            top: visible[0]?.getBoundingClientRect().top, bottom: visible.at(-1)?.getBoundingClientRect().bottom,
        };
    }""", ratio)
    assert state["width"] <= page.viewport_size["width"], state
    assert 0 < state["count"] < 80, state
    if ratio == 1:
        assert abs(state["remaining"]) <= 1, state
    if ratio is not None and 0 < ratio < 1:
        assert state["visible"] and state["top"] <= 28 and state["bottom"] >= page.viewport_size["height"] - 28, state
    return state["visible"]


def measure(page: Page, packages: int, reload_ms: float, mixed: bool):
    # Time the event handlers and synchronous layout on the page, without Playwright round trips.
    timings = page.evaluate("""async ({ packages, mixed }) => {
        const count = document.querySelector('#library [role="status"]');
        const total = packages - 2;
        const input = document.getElementById("librarySearch");
        const [show, sort] = document.querySelectorAll(".library-options select");
        const root = document.documentElement;
        const frame = () => new Promise(requestAnimationFrame);
        const edit = (control, value, matches = packages) => {
            const start = performance.now();
            control.value = value;
            control.dispatchEvent(new Event(control === input ? "input" : "change", { bubbles: true }));
            void root.scrollHeight;
            const ms = Math.round((performance.now() - start) * 10) / 10;
            const expected = matches === 1 ? "1 package" : matches + " packages";
            if (count.textContent !== expected) throw Error(value + ": " + count.textContent + " vs " + expected);
            return ms;
        };
        const inputMs = {
            firstQuery: edit(input, "synthetic-00498", 1),
            broad: mixed ? edit(input, "がーど", total) : edit(input, "track", total - Math.ceil(total / 50)),
            repeat: edit(input, "synthetic-00498", 1),
            kana: edit(input, "ﾌﾞﾙｰ　a+1 は\u309aんだ", mixed ? total : 1),
            clear: edit(input, ""),
            favorites: edit(show, "favorite", Math.ceil(total / 41)),
            all: edit(show, "all"),
            title: edit(sort, "title"),
            recent: edit(sort, "recent"),
        };
        scrollTo(0, 0);
        for (let i = 0; i < 5; ++i) await frame();
        const gaps = [];
        let maxMounted = 0;
        let previous = await frame();
        // Use half a viewport per refresh. The regular interaction test also jumps to distant rows.
        for (let i = 0; i < 240; ++i) {
            scrollBy(0, innerHeight / 2);
            const current = await frame();
            gaps.push(current - previous);
            previous = current;
            maxMounted = Math.max(maxMounted, document.querySelectorAll(".song-card").length);
        }
        gaps.sort((a, b) => a - b);
        const ms = p => Math.round(gaps[Math.ceil(p * gaps.length) - 1] * 10) / 10;
        const frameMs = { p50: ms(.50), p95: ms(.95), p99: ms(.99), max: ms(1) };
        return { inputMs, frameMs, frames: gaps.length, maxMounted, scrollY };
    }""", {"packages": packages, "mixed": mixed})
    print(json.dumps({"packages": packages, "mixed": mixed, "reloadMs": round(reload_ms), **timings}), flush=True)
    assert timings["scrollY"] > 0 and 0 < timings["maxMounted"] < 80, timings
    assert viewport(page)
    viewport(page, 0)


def composition(page: Page, chromium: bool):
    search = page.locator("#librarySearch")
    first = page.locator(".song-card").first
    original = first.element_handle()
    if chromium:
        # Exercise Chromium's actual editing path, including cancellation and a
        # final input event which still has isComposing set before compositionend.
        session = page.context.new_cdp_session(page)
        try:
            for text in ("xing", "星光", "", "xingguang", "星光"):
                session.send("Input.imeSetComposition", {
                    "text": text, "selectionStart": len(text), "selectionEnd": len(text),
                })
                expect(search).to_have_value(text)
                assert original.evaluate("card => card.isConnected"), text
            session.send("Input.insertText", {"text": "星光"})
        finally:
            session.detach()
    else:
        # Replay event sequences on engines without the Chromium input API.
        search.evaluate("""input => {
            const compose = (type, data) => input.dispatchEvent(new CompositionEvent(type, { data }));
            const edit = (value, isComposing) => {
                input.value = value;
                input.dispatchEvent(new InputEvent("input", { data: value, isComposing }));
            };
            compose("compositionstart", "");
            edit("xing", true);
            edit("", true);
            compose("compositionend", "");
            compose("compositionstart", "");
            edit("xingguang", true);
            edit("星光", false);
        }""")
        assert original.evaluate("card => card.isConnected")
        search.evaluate("""input => input.dispatchEvent(new CompositionEvent("compositionend", { data: "星光" }))""")
    expect(search).to_be_focused()
    expect(page.locator("#library").get_by_role("status")).to_have_text("1 package")
    expect(first).to_contain_text("synthetic-00498")
    # Some keyboards send another input for the same committed value.
    selected = first.element_handle()
    search.dispatch_event("input")
    assert selected.evaluate("card => card.isConnected")
    search.fill("")
    print("Verified composition, cancellation and a single refresh after committing search text.", flush=True)


def ready_to_scroll(page: Page, packages: int):
    expect(page.locator("#library").get_by_role("status")).to_have_text(f"{packages} packages")
    # Firefox can scroll a just-edited caret into view even after keyup. Start
    # the next gesture on a new frame without blurring or retrying the scroll.
    page.evaluate("() => new Promise(requestAnimationFrame)")
    expect(page.locator("#librarySearch")).to_be_focused()


def cover_space(page: Page):
    # During Back, alignment can run before the icon has an intrinsic size. Reproduce both
    # layouts in the same task, without relying on a slow network or a cold browser cache.
    card = page.locator('.song-card[data-key="synthetic-00000"]')
    decoded, pending = card.evaluate("""async node => {
        const image = node.querySelector(".song-banner img");
        await image.decode();
        const measure = img => [img.getBoundingClientRect().width, node.getBoundingClientRect().height];
        const before = measure(image);
        const placeholder = document.createElement("img");
        placeholder.alt = "";
        image.replaceWith(placeholder);
        try {
            return [before, measure(placeholder)];
        } finally {
            placeholder.replaceWith(image);
        }
    }""")
    assert decoded == pending, (decoded, pending)


def touch_return(page: Page):
    # The third package moves to the top on opening. Preserve its partially visible
    # neighbor at the top of the viewport, even though it now occupies a different row.
    anchor = page.locator('.song-card[data-key="synthetic-00001"]')
    anchor.evaluate("node => scrollBy(0, node.getBoundingClientRect().top + 40)")
    viewport(page)
    before = anchor.bounding_box()["y"]
    assert abs(before + 40) < 2, before
    sample = page.locator(".song-banner").filter(has_text="Unary").filter(has_text="ADX")
    expect(sample).to_be_in_viewport(ratio=1)
    # Local cards share the raster fallback. Built-in songs keep their own artwork.
    expect(anchor.locator(".song-banner img")).to_have_attribute("src", "./icon-512.png")
    expect(sample.locator("img")).to_have_attribute("src", "./samples/cover.png")
    # Firefox can apply history's old scroll position after the grid has aligned the new row.
    assert page.evaluate("history.scrollRestoration") == "manual"
    sample.tap()
    page.locator("#graphics canvas").wait_for()
    page.locator("#loading").wait_for(state="hidden")
    expect(page.locator("#player")).to_be_visible()
    assert page.evaluate("history.scrollRestoration") == "auto"
    page.go_back()
    page.locator("#librarySearch").wait_for()
    viewport(page)
    expect(page.locator(".song-card").first).to_contain_text("Unary")
    expect(sample).not_to_be_focused()
    after = anchor.bounding_box()["y"]
    assert abs(after - before) < 2, (before, after)
    print("Verified touch return to the same visible song after recent visits changed order.", flush=True)


def load_library(page: Page, url: str, total: int, mixed: bool):
    packages = total + 2
    page.goto(url)
    page.locator("#librarySearch").wait_for()
    page.evaluate("""async ({ total, mixed }) => {
        const db = await import("./database.mjs");
        const { official } = await import("./official.mjs");
        const fixture = official.find(e => e.card.format === "adx");
        const entries = Array.from({ length: total }, (_, i) => {
            const id = "synthetic-" + String(i).padStart(5, "0");
            const title = i % 50 ? "Library track " + id : ("多言語曲名 " + "Tiny melody ".repeat(5) + id);
            const card = { ...fixture.card, id, title, source: "local", favorite: i % 41 === 0 };
            if (mixed || i === 498) {
                card.artist = "ブルー Ａ＋１";
                card.tags = ["ﾊﾟﾝﾀﾞ", "星光"];
            }
            if (mixed) {
                card.title = "夜空 ｶﾞｰﾄﾞ " + id;
                card.levels = fixture.card.levels.map((level, j) =>
                    j === 1 ? { ...level, designer: "星の光 (MIX)" } : level);
            }
            if (i % 97 === 0) {
                card.levels = card.levels.map((level, j) =>
                    j ? level : { ...level, name: "ExtraLongDifficulty".repeat(4) });
            }
            return { ...fixture, card, last_opened: total - i, managed: false, selected: "master" };
        });
        // In the default fixture the built-in Unary sorts after track 00001 on a tie.
        entries.push({ ...fixture, last_opened: total - 1 });
        const prior = await db.snapshot();
        await db.restore(prior, entries);
    }""", {"total": total, "mixed": mixed})
    started = time.perf_counter()
    page.reload()
    count = page.locator("#library").get_by_role("status")
    expect(count).to_have_text(f"{packages} packages")
    cards = page.locator(".song-card")
    expect(cards.first).to_have_attribute("aria-setsize", str(packages))
    page.evaluate("document.fonts.ready.then(() => true)")
    return (time.perf_counter() - started) * 1000


def measure_mixed(page: Page, url: str):
    reload_ms = load_library(page, url, LARGE, mixed=True)
    measure(page, LARGE + 2, reload_ms, mixed=True)


def exercise(page: Page, url: str, large: bool = False, chromium: bool = False):
    total = LARGE if large else 512
    packages = total + 2
    favorites = (total - 1) // 41 + 1
    reload_ms = load_library(page, url, total, mixed=False)
    if large:
        measure(page, packages, reload_ms, mixed=False)
    search = page.locator("#librarySearch")
    count = page.locator("#library").get_by_role("status")
    cards = page.locator(".song-card")
    anchor = None
    for width, height in [(320, 420), (1200, 720), (390, 844)]:
        page.set_viewport_size({"width": width, "height": height})
        current = viewport(page)
        if anchor:
            assert anchor in current, (anchor, current)
        assert packages in viewport(page, 1)
        for ratio in (0.15, 0.8, 0.32):
            anchor = viewport(page, ratio)[0]

    # Clicking through the DOM leaves the document at the current scroll position.
    page.locator('nav a[href="#convert"]').evaluate("node => node.click()")
    page.locator("#convert").wait_for()
    page.go_back()
    search.wait_for()
    assert anchor in viewport(page)

    # Focus the last difficulty of a group, then scroll it away without changing focus.
    position = (anchor + 3) // 4 * 4
    last = page.locator(f'.song-card[aria-posinset="{position}"] .row button').last
    following = page.locator(f'.song-card[aria-posinset="{position + 1}"] .song-banner')
    last.focus()
    viewport(page, 0)
    page.keyboard.press("Tab")
    expect(following).to_be_focused()
    expect(following).to_be_in_viewport(ratio=1)
    page.keyboard.press("Shift+Tab")
    expect(last).to_be_focused()
    expect(last).to_be_in_viewport(ratio=1)

    page.keyboard.press("Control+f")
    expect(search).to_be_focused()
    expect(search).to_be_in_viewport(ratio=1)
    # Simulate a reduced layout viewport and a manual scroll while the field keeps focus.
    page.set_viewport_size({"width": 390, "height": 360})
    expect(search).to_be_in_viewport(ratio=1)
    page.keyboard.type("synthetic")
    expect(search).to_have_value("synthetic")
    ready_to_scroll(page, total)
    assert total in viewport(page, 1)
    expect(search).to_be_focused()
    page.keyboard.press("Control+f")
    expect(search).to_be_in_viewport(ratio=1)
    assert search.evaluate("input => input.selectionStart === 0 && input.selectionEnd === input.value.length")
    page.keyboard.press("Backspace")
    expect(search).to_have_value("")
    page.set_viewport_size({"width": 390, "height": 844})
    composition(page, chromium)
    search.fill("synthetic-00498")
    expect(count).to_have_text("1 package")
    expect(cards).to_have_count(1)
    expect(cards).to_contain_text("synthetic-00498")
    search.fill("ﾌﾞﾙｰ　a+1 は\u309aんだ")
    expect(count).to_have_text("1 package")
    expect(cards).to_contain_text("synthetic-00498")
    expect(cards).to_contain_text("ブルー Ａ＋１")
    # The button name must stand on its own in a screen reader's list of controls.
    current = cards.locator('button[data-level="master"]')
    expect(current).to_have_accessible_name("Master 13 · Library track synthetic-00498 · ブルー Ａ＋１ · ADX")
    group = cards.get_by_role("group", name="Difficulty")
    expect(group.locator('[aria-current="true"]')).to_have_count(1)
    expect(current).to_have_attribute("aria-current", "true")
    expect(group.locator('[data-level="basic"]')).to_have_text("Basic 3")
    search.fill("nonsense no matches")
    expect(count).to_have_text("0 packages")
    expect(page.get_by_text("No matching charts.")).to_be_visible()
    search.fill("")
    ready_to_scroll(page, packages)
    cover_space(page)
    touch_return(page)
    assert packages in viewport(page, 1)
    sample = page.locator(".song-banner").filter(has_text="PEZ")
    sample.press("Enter")
    page.locator("#graphics canvas").wait_for()
    page.locator("#loading").wait_for(state="hidden")
    expect(page.locator("#lines")).to_have_attribute("aria-pressed", "true")
    page.go_back()
    # Opening a chart changes its position in the default sort order.
    expect(sample).to_be_focused()
    expect(sample).to_be_in_viewport(ratio=1)
    assert 1 in viewport(page)
    print("Verified windowed library scrolling, resizing, filtering and keyboard return.", flush=True)

    # Reuse the index after every edit, then rebuild it after a bulk clear.
    show = page.get_by_role("combobox", name="Show")
    show.select_option("favorite")
    expect(count).to_have_text(f"{favorites} packages")
    expect(sample).to_have_count(0)
    show.select_option("sample")
    expect(count).to_have_text("2 packages")
    sample.press("Enter")
    favorite = page.locator("#favorite")
    expect(favorite).to_have_attribute("aria-pressed", "false")
    favorite.click()
    expect(favorite).to_have_attribute("aria-pressed", "true")
    page.go_back()
    expect(sample).to_be_focused()
    show.select_option("favorite")
    expect(count).to_have_text(f"{favorites + 1} packages")
    expect(sample).to_have_count(1)
    show.select_option("recent")
    expect(count).to_have_text(f"{packages} packages")
    page.once("dialog", lambda dialog: dialog.accept())
    page.get_by_role("button", name="Clear recent").click()
    expect(count).to_have_text("0 packages")
    show.select_option("all")
    expect(count).to_have_text(f"{favorites + 2} packages")
    search.fill("synthetic-00498")
    expect(count).to_have_text("0 packages")
    search.fill("synthetic-00492")
    expect(count).to_have_text("1 package")
    print("Verified library index updates after a favorite and a history clear.", flush=True)
