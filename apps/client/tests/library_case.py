"""Check large libraries in a fresh profile, separate from the offline restart and migration tests."""

from playwright.sync_api import Page, expect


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


def exercise(page: Page, url: str):
    page.goto(url)
    search = page.locator("#librarySearch")
    search.wait_for()
    page.evaluate("""async total => {
        const db = await import("./database.mjs");
        const { official } = await import("./official.mjs");
        const fixture = official.find(e => e.card.format === "adx");
        const entries = Array.from({ length: total }, (_, i) => {
            const id = "synthetic-" + String(i).padStart(5, "0");
            const title = i % 50 ? "Library track " + id : ("多言語曲名 " + "Tiny melody ".repeat(5) + id);
            const card = { ...fixture.card, id, title, source: "local", favorite: i % 41 === 0 };
            if (i % 97 === 0) card.levels = fixture.card.levels.map((level, j) =>
                j ? level : { ...level, name: "ExtraLongDifficulty".repeat(4) });
            return { ...fixture, card, last_opened: total - i, managed: false, selected: "master" };
        });
        const prior = await db.snapshot();
        await db.restore(prior, entries);
    }""", 512)
    page.reload()
    count = page.locator("#library").get_by_role("status")
    expect(count).to_have_text("514 packages")
    cards = page.locator(".song-card")
    expect(cards.first).to_have_attribute("aria-setsize", "514")
    page.evaluate("document.fonts.ready.then(() => true)")
    anchor = None
    for width, height in [(320, 420), (1200, 720), (390, 844)]:
        page.set_viewport_size({"width": width, "height": height})
        current = viewport(page)
        if anchor:
            assert anchor in current, (anchor, current)
        assert 514 in viewport(page, 1)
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
    search.fill("synthetic-00498")
    expect(count).to_have_text("1 package")
    expect(cards).to_have_count(1)
    expect(cards).to_contain_text("synthetic-00498")
    search.fill("nonsense no matches")
    expect(count).to_have_text("0 packages")
    expect(page.get_by_text("No matching charts.")).to_be_visible()
    search.fill("")
    assert 514 in viewport(page, 1)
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
    expect(count).to_have_text("13 packages")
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
    expect(count).to_have_text("14 packages")
    expect(sample).to_have_count(1)
    show.select_option("recent")
    expect(count).to_have_text("513 packages")
    page.once("dialog", lambda dialog: dialog.accept())
    page.get_by_role("button", name="Clear recent").click()
    expect(count).to_have_text("0 packages")
    show.select_option("all")
    expect(count).to_have_text("15 packages")
    search.fill("synthetic-00498")
    expect(count).to_have_text("0 packages")
    search.fill("synthetic-00492")
    expect(count).to_have_text("1 package")
    print("Verified library index updates after a favorite and a history clear.", flush=True)
