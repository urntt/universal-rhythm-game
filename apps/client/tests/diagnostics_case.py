"""Check local log and report previews on the offline test origin, without using the OS clipboard."""

from playwright.sync_api import Page, expect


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
    finally:
        page.evaluate("navigator.clipboard.restore()")
        page.set_viewport_size(size)
    print("Verified five offline diagnostic downloads, redaction, new drafts and simulated clipboard access.")
