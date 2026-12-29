"""Exercise the real single-file converter directly from disk with no HTTP server."""

import argparse
from pathlib import Path
import re

from playwright.sync_api import expect, sync_playwright


def reject_ambiguous_drop(page, download):
    # A refused drop never replaced the sample. Recovery must not run another conversion on it.
    previous = download.get_attribute("href")
    page.locator("#drop").evaluate("""target => {
        const dataTransfer = new DataTransfer();
        for (const name of ["one.pec", "two.pec"]) dataTransfer.items.add(new File(["150"], name));
        target.dispatchEvent(new DragEvent("drop", { dataTransfer, bubbles: true, cancelable: true }));
    }""")
    recovery = page.locator("#retry")
    expect(page.locator("#status")).to_contain_text("一次请拖入一份谱面")
    expect(recovery).to_have_text("重新选择谱面")
    page.locator("#language").click()
    expect(recovery).to_have_text("Choose a chart")
    with page.expect_file_chooser() as picker:
        recovery.click()
    picker.value.set_files([])
    expect(download).to_have_attribute("href", previous)
    page.locator("#language").click()
    with page.expect_file_chooser() as picker:
        recovery.click()
    return picker.value


def retry_inspection(page, download):
    # Simulate one failed message after the Worker has already opened a valid file.
    def fail_next_inspect():
        page.evaluate("""() => {
            const send = Worker.prototype.postMessage;
            Worker.prototype.postMessage = function(data, ...args) {
                if (data.op !== "inspect") return send.call(this, data, ...args);
                Worker.prototype.postMessage = send;
                throw new Error("Temporary inspection failure");
            };
        }""")

    def retry(notes):
        expect(page.locator("#status")).to_contain_text("Temporary inspection failure")
        page.locator("#retry").click()
        expect(page.locator("#message")).to_be_hidden()
        expect(page.locator("#meta")).to_contain_text(f"{notes} notes")
        expect(download).to_be_hidden()

    source = b"&title=Retry\n&inote_2=(120){4}1,2,E\n&inote_3=(120){4}1,2,3,E\n"
    fail_next_inspect()
    page.locator("#chart").set_input_files({"name": "maidata.txt", "mimeType": "text/plain", "buffer": source})
    retry(2)
    fail_next_inspect()
    page.locator("#difficulty").select_option(index=1)
    retry(3)


def check(browser, document, engine):
    errors = []
    requests = []
    context = browser.new_context(locale="zh-CN", accept_downloads=True)
    context.on("weberror", lambda event: errors.append(str(event.error)[:240]))

    def block(route):
        requests.append(route.request.resource_type)
        route.abort()

    # WebKit's network emulation can reject even the initial file: navigation.
    context.route(re.compile(r"^https?:"), block)
    if engine != "webkit":
        context.set_offline(True)
    page = context.new_page()
    page.goto(document.as_uri())
    download = page.locator("#download")
    status = page.locator("#status")
    page.locator("#message.error, #download:not([hidden])").first.wait_for()
    assert download.is_visible(), status.inner_text()
    expect(download).to_have_attribute("download", "URG Sample Features.pez")

    # Failure must clear the demo result. Retrying must use the user's file and the same worker.
    source = b"150\nbp 0 120\nbp 64 0.00012\nbp 64.000001 120\nn1 0 65 0 1 0\n"
    picker = reject_ambiguous_drop(page, download)
    picker.set_files({"name": "close.pec", "mimeType": "text/plain", "buffer": source})
    expect(page.locator("#filename")).to_contain_text("close.pec")
    convert = page.locator("#convert")
    expect(convert).to_be_enabled()
    page.locator("#to").select_option("pec")
    strategy = page.locator("select[name=strategy]")
    strategy.select_option("strict")
    convert.click()
    expect(status).to_contain_text("pec.export.phira_beat_collision")
    expect(status).to_contain_text("不同拍位")
    expect(page.locator("#retry")).to_have_text("重试")
    expect(download).to_be_hidden()
    page.locator("#language").click()
    expect(status).to_contain_text("64 and 64.000001")
    expect(status).not_to_contain_text("不同拍位")
    strategy.select_option("best_effort")
    convert.click()
    expect(download).to_have_attribute("download", "close.pec")
    with page.expect_download() as pending:
        download.click()
    assert pending.value.suggested_filename == "close.pec"
    assert b"64.000001" in pending.value.path().read_bytes()
    retry_inspection(page, download)
    context.close()
    assert not requests, requests
    assert not errors, errors
    print(f"{engine} {browser.version}: startup, retries, strict mode and offline download passed.", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("document", type=Path)
    parser.add_argument("--browser", help="use this Chromium or Chrome executable")
    args = parser.parse_args()
    expect.set_options(timeout=15000)
    with sync_playwright() as playwright:
        for engine in ("chromium", "firefox", "webkit"):
            executable = args.browser if engine == "chromium" else None
            browser = getattr(playwright, engine).launch(executable_path=executable)
            try:
                check(browser, args.document.resolve(strict=True), engine)
            finally:
                browser.close()
