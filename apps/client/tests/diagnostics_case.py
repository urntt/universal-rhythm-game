"""Check local log and report previews on the offline test origin, without using the OS clipboard."""

from playwright.sync_api import Page, expect


def check_crash(page: Page, button, export, timestamp: int, expected_times: list[int]):
    dialog = page.locator("#panel")
    saved = button(page.evaluate("value => new Date(value).toISOString()", timestamp))
    saved.tap()
    expect(dialog.get_by_text("Local only · Not uploaded", exact=True)).to_be_visible()
    full = export("Crash report", "urg-crash.txt")
    assert "Uncaught error in a player script." in full
    assert "platform: web" in full and "[stack]" in full
    assert "player.mjs:80:12" in full and "client.mjs:14:3" in full and "private" not in full
    dialog.get_by_label("Stack", exact=True).uncheck()
    expect(dialog.get_by_label("Stack", exact=True)).not_to_be_checked()
    dialog.get_by_label("Runtime environment").uncheck()
    reduced = export("Crash report", "urg-crash.txt")
    assert "[stack]" not in reduced and "[environment]" not in reduced and "player.mjs" not in reduced
    assert "Uncaught error in a player script." in reduced

    button("Create report").tap()
    expect(dialog.get_by_label("Stack", exact=True)).not_to_be_checked()
    expect(dialog.get_by_label("Runtime environment")).not_to_be_checked()
    attach = dialog.get_by_label("Latest matching events")
    expect(attach).not_to_be_checked()
    dialog.get_by_role("textbox", name="Problem description").fill("Offline check test@example.com")
    attach.check()
    button("Preview report").tap()
    annotated = export("Diagnostic report", "urg-diagnostic.txt")
    assert "Uncaught error in a player script." in annotated
    assert "Offline check" in annotated and "example.com" not in annotated
    assert "[stack]" not in annotated and "[environment]" not in annotated and "private" not in annotated
    # Other offline checks can have recorded the same event before the crash. Compare actual times.
    attached = annotated.split("\n[log]\n", 1)[1].splitlines()
    assert [int(line.split()[0]) for line in attached] == expected_times
    assert "Audio output unavailable." in annotated and "Backup operation failed." in annotated
    button("Back to logs").tap()
    button("Crash history · 1").tap()
    saved.tap()
    expect(dialog.get_by_role("textbox", name="Crash report", exact=True)).to_have_value(full)
    button("Crash history").tap()
    print("Verified original and reduced crash downloads, redaction and the cutoff for attached events.")


def run(page: Page):
    dialog = page.locator("#panel")
    content = page.locator("#panelContent")

    def button(name):
        return dialog.get_by_role("button", name=name, exact=True)

    def open_logs():
        page.locator("#settings").press("Enter")
        button("Logs & diagnostics").tap()
        expect(button("Create report")).to_be_visible()

    def export(label: str, filename: str):
        preview = content.get_by_role("textbox", name=label, exact=True)
        expect(preview).to_be_visible()
        assert preview.evaluate("node => node.readOnly")
        text = preview.input_value()
        assert text
        with page.expect_download() as pending:
            button("Download text").tap()
        download = pending.value
        assert download.suggested_filename == filename
        assert download.path().read_bytes() == text.encode("utf-8"), filename
        return text

    def confirm(label: str, *, cancel: bool):
        trigger = button(label)
        trigger.scroll_into_view_if_needed()
        before = trigger.bounding_box()
        trigger.tap()
        dismiss, remove = button("Cancel"), button("Confirm clear")
        expect(dismiss).to_be_focused()
        after = remove.bounding_box()
        assert before["x"] + before["width"] < after["x"], (label, before, after)
        assert content.evaluate("node => node.scrollWidth <= node.clientWidth")
        if not cancel:
            page.keyboard.press("Tab")
            expect(remove).to_be_focused()
        page.keyboard.press("Enter")
        expect(remove).to_have_count(0)

    def records():
        return page.evaluate("""async () => {
            const { journal } = await import("./journal.mjs");
            const state = await journal.read();
            return [state.crashCount, state.records.some(row => row.event === "outputLost"), state.policy.crashDays];
        }""")

    size = page.viewport_size
    page.set_viewport_size({"width": 320, "height": 568})
    # Always intercept writes, including on browsers where the test origin has clipboard access.
    page.evaluate("""async () => {
        const { journal } = await import("./journal.mjs");
        journal.record("actionFailed");
        journal.record("outputLost");
        await journal.read();
        const saved = Object.getOwnPropertyDescriptor(navigator, "clipboard");
        const writes = [];
        const clipboard = {
            writes, denied: false,
            async writeText(text) {
                if (this.denied) throw Error("denied by test");
                writes.push(text);
            },
            restore() {
                if (saved) Object.defineProperty(navigator, "clipboard", saved);
                else delete navigator.clipboard;
            },
        };
        Object.defineProperty(navigator, "clipboard", { configurable: true, value: clipboard });
    }""")
    try:
        open_logs()
        dialog.get_by_role("searchbox").fill("audio output unavailable")
        expect(button("Create report")).to_be_disabled()
        expect(button("Export matches")).to_be_disabled()
        button("Filter").tap()
        expect(button("Export matches")).to_be_enabled()
        button("Export matches").tap()
        events = export("Export matches", "urg-filtered.txt")
        assert "Audio output unavailable." in events and "Action failed." not in events
        button("Copy").tap()
        expect(content.get_by_role("status")).to_have_text("Copied")
        assert page.evaluate("navigator.clipboard.writes") == [events]
        button("Back to logs").tap()
        button("Export all").tap()
        all_events = export("Export all", "urg-log.txt")
        assert "Action failed." in all_events and "Audio output unavailable." in all_events
        button("Back to logs").tap()

        button("Create report").tap()
        description = dialog.get_by_role("textbox", name="Problem description")
        description.fill("试听后暂停 test@example.com")
        dialog.get_by_role("textbox", name="Steps to reproduce").fill("Open preview\ntoken='demo value'")
        dialog.get_by_label("Runtime environment").uncheck()
        button("Preview report").tap()
        text = export("Diagnostic report", "urg-diagnostic.txt")
        assert "试听后暂停" in text and "Open preview" in text and "[environment]" not in text
        assert "example.com" not in text and "demo value" not in text
        assert "Audio output unavailable." in text and "Action failed." not in text
        page.evaluate("navigator.clipboard.denied = true")
        button("Copy").tap()
        expect(content.get_by_role("status")).to_have_text("Copy the selected text manually.")
        selected = dialog.get_by_role("textbox", name="Diagnostic report")
        expect(selected).to_be_focused()
        assert selected.evaluate("node => node.value.slice(node.selectionStart, node.selectionEnd)") == text
        button("Edit report").tap()
        expect(description).to_have_value("试听后暂停 test@example.com")
        dialog.get_by_label("Latest matching events").uncheck()
        button("Preview report").tap()
        revised = export("Diagnostic report", "urg-diagnostic.txt")
        assert "[log]" not in revised and "Audio output unavailable." not in revised
        assert "试听后暂停" in revised and "example.com" not in revised and "demo value" not in revised
        button("Back to logs").tap()
        button("Environment").tap()
        environment = export("Environment", "urg-environment.txt")
        assert "platform: web" in environment and "试听后暂停" not in environment
        assert page.evaluate("navigator.clipboard.writes") == [events]
        page.keyboard.press("Escape")
        expect(dialog).to_be_hidden()
        expect(content).to_be_empty()

        open_logs()
        button("Create report").tap()
        expect(description).to_have_value("")
        page.keyboard.press("Escape")
        expect(dialog).to_be_hidden()

        # Use only this offline profile. Clearing either table must leave the other one intact.
        page.set_viewport_size({"width": 540, "height": 350})
        timestamp, expected_times = page.evaluate("""async () => {
            const { journal } = await import("./journal.mjs");
            const filename = new URL("./player.mjs?sample=private-url", location).href;
            const next = new URL("./client.mjs", location).href;
            const error = {
                message: "private-message",
                stack: "private-stack\\n    at private-name (" + next + ":14:3)\\n    at file:///private.js:2:3",
            };
            journal.record("backupFailed");
            journal.fault("script", { filename, lineno: 80, colno: 12, error });
            const { crashes } = await journal.history();
            if (crashes.length !== 1 || crashes[0].text.includes("private")) throw Error("Unexpected crash record");
            const { records } = await journal.read();
            const events = records.filter(row => row.at <= crashes[0].at).slice(-journal.options.maxAttached);
            return [crashes[0].at, events.map(row => row.at)];
        }""")
        page.wait_for_function("timestamp => Date.now() > timestamp", arg=timestamp)
        page.evaluate("""async timestamp => {
            const { journal } = await import("./journal.mjs");
            journal.record("backupFailed");
            const { records } = await journal.read();
            if (!records.some(row => row.event === "backupFailed" && row.at > timestamp)) {
                throw Error("Missing later event");
            }
        }""", timestamp)
        assert records() == [1, True, 90]
        open_logs()
        button("Log settings").tap()
        retention = dialog.get_by_label("Keep crash reports for")
        retention.select_option("14")
        confirm("Clear run log", cancel=True)
        expect(retention).to_have_value("14")
        assert records() == [1, True, 90]
        button("Back to logs").tap()
        button("Crash history · 1").tap()
        check_crash(page, button, export, timestamp, expected_times)
        confirm("Clear crash history", cancel=True)
        expect(button("Clear crash history")).to_be_visible()
        assert records() == [1, True, 90]

        button("Back to logs").tap()
        button("Log settings").tap()
        expect(retention).to_have_value("90")
        confirm("Clear run log", cancel=False)
        expect(button("Crash history · 1")).to_be_visible()
        assert records() == [1, False, 90]
        page.evaluate("""async () => {
            const { journal } = await import("./journal.mjs");
            journal.record("outputLost");
            await journal.read();
        }""")
        button("Crash history · 1").tap()
        confirm("Clear crash history", cancel=False)
        expect(button("Crash history · 0")).to_be_visible()
        assert records() == [0, True, 90]
        page.keyboard.press("Escape")
        expect(dialog).to_be_hidden()
        print("Verified separate log and crash confirmations, Cancel focus, pending settings and retained records.")
    finally:
        page.evaluate("navigator.clipboard.restore()")
        page.set_viewport_size(size)
    print("Verified five offline diagnostic downloads, redaction, new drafts and simulated clipboard access.")
