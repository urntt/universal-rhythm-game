"""Test installed Chromium apps under two subpaths of one offline Linux origin."""

import argparse
import json
import os
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory

from playwright.sync_api import expect, sync_playwright

from browser_check import NoStore, button, preview
from storage_server import loopback

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_web import HERE, manifest


def revise(folder: Path, changes: dict[str, bytes]):
    """Keep the shipped worker logic but change the test copy's inventory."""
    script = folder / "sw.js"
    start, end = (HERE / "service-worker.js").read_text(encoding="utf-8").split("__URG_ASSETS__")
    program = script.read_text(encoding="utf-8")
    assert program.startswith(start) and program.endswith(end)
    assets = json.loads(program[len(start):-len(end)])
    for name, body in changes.items():
        assets.update(manifest({assets[name]["group"]: {name: body}}))
    script.write_bytes((start + json.dumps(assets, sort_keys=True, indent=4) + end).encode())


def previous_version(folder: Path):
    changes = {}
    for name in ["index.html", "worker.mjs", "convert.mjs"]:
        file = folder / name
        body = file.read_bytes()
        if name == "index.html":
            body = body.replace(b"<html ", b"<html data-previous ", 1)
        else:
            body += b"\n// Previous version.\n"
        file.write_bytes(body)
        changes[name] = body
    revise(folder, changes)


def standalone(context, browser, url):
    with context.expect_page() as pending:
        browser.send("PWA.launch", {"manifestId": url})
    page = pending.value
    page.locator("#library").wait_for()
    assert page.url == url + "#library", page.url
    assert page.evaluate("matchMedia('(display-mode: standalone)').matches")
    return page


def installed_icons(page):
    # Decode the actual links after shutting down the server, including the
    # opaque icon used on a home screen that applies its own corner mask.
    icons = page.evaluate("""async () => {
        const url = document.querySelector('link[rel="manifest"]').href;
        const apple = document.querySelector('link[rel="apple-touch-icon"]').href;
        const result = [];
        for (const item of (await (await fetch(url)).json()).icons) {
            if (item.type !== "image/png") continue;
            const icon = new Image();
            icon.src = new URL(item.src, url).href;
            await icon.decode();
            const canvas = document.createElement("canvas");
            const n = canvas.width = icon.naturalWidth;
            canvas.height = icon.naturalHeight;
            const brush = canvas.getContext("2d");
            brush.drawImage(icon, 0, 0);
            const pixels = brush.getImageData(0, 0, n, n).data;
            const maskable = item.purpose === "maskable";
            let ink = 0;
            for (let i = 0; i < n * n; ++i) {
                const alpha = pixels[i * 4 + 3];
                if (maskable && alpha !== 255) throw Error("Transparent masked icon");
                if (!alpha || pixels[i * 4] >= 100) continue;
                ++ink;
                const x = i % n + 0.5, y = Math.floor(i / n) + 0.5;
                if (maskable && Math.hypot(x - n / 2, y - n / 2) > n * 0.4) throw Error("Clipped pulse");
            }
            if (ink < n * n / 20) throw Error("Missing pulse");
            result.push([n, canvas.height, maskable, icon.src === apple]);
        }
        return result;
    }""")
    assert sorted(icons) == [[192, 192, False, False], [512, 512, False, False], [512, 512, True, True]]


def prepare(page, groups):
    for name in groups:
        button(page, "Download " + name).click()
        expect(button(page, "Ready " + name)).to_be_disabled(timeout=60000)


def partial_update(app, folder: Path):
    """Interrupt an update after caching the first changed player module."""
    script = folder / "sw.js"
    previous = script.read_bytes()
    module = folder / "archives.mjs"
    original = module.read_bytes()
    module.write_bytes(original + b"\n// Staged update.\n")
    # The last file of the player group has not reached this server yet.
    revise(folder, {"archives.mjs": module.read_bytes(), "worker.mjs": b"// Unavailable revision.\n"})
    try:
        state = app.evaluate("""async () => {
            const service = await navigator.serviceWorker.ready;
            await service.update();
            const worker = service.installing;
            if (worker?.state === "installing") {
                await new Promise(resolve => worker.addEventListener("statechange", resolve, { once: true }));
            }
            return worker?.state;
        }""")
        assert state in (None, "redundant"), state
    finally:
        module.write_bytes(original)
        script.write_bytes(previous)
    count = """async () => {
        const { scope } = await navigator.serviceWorker.ready;
        const cache = await caches.open("urg-browser-player:" + scope);
        return (await cache.keys()).filter(key => new URL(key.url).pathname.endsWith("/archives.mjs")).length;
    }"""
    assert app.evaluate(count) == 2
    button(app, "Remove optional modules").click()
    expect(button(app, "Download Player")).to_be_visible()
    expect(button(app, "Ready Both Unary samples")).to_be_disabled()
    assert app.evaluate(count) == 0
    prepare(app, ["Player"])
    print("Verified removal after a partial update without losing offline samples.")


def upgrade(context, browser, url, tab, folder, site):
    app = standalone(context, browser, url)
    app.locator("#settings").click()
    button(app, "Offline use").click()
    expect(app.locator("#installOptions")).to_contain_text("You are in an app window")
    expect(button(app, "Install app")).to_have_count(0)
    prepare(app, ["Player", "Both Unary samples"])
    partial_update(app, folder)
    # Change the uncached file first. The running app cannot download this
    # revision against the old integrity metadata, even with the server online.
    shutil.copyfile(site / "convert.mjs", folder / "convert.mjs")
    button(app, "Download Full app").click()
    expect(button(app, "Retry")).to_be_visible()
    expect(app.locator("#panel")).to_contain_text("Retry will check for an update")
    button(app, "Site storage").click()
    button(app, "Back to downloads").click()
    expect(app.locator("#installOptions")).to_contain_text("You are in an app window")
    expect(app.locator("#panel")).to_contain_text("Retry will check for an update")
    for name in ["index.html", "worker.mjs", "sw.js"]:
        shutil.copyfile(site / name, folder / name)
    button(app, "Retry").click()
    expect(button(app, "Ready Full app")).to_be_disabled(timeout=60000)
    expect(button(app, "Ready Both Unary samples")).to_be_disabled()
    expect(app.locator("#panel")).to_contain_text("Close all tabs and app windows")
    tab.close()
    assert app.evaluate("document.documentElement.hasAttribute('data-previous')")
    assert app.evaluate("async () => (await navigator.serviceWorker.ready).waiting?.state === 'installed'")
    app.locator("#close").click()
    app.evaluate("location.hash = 'unary-adx'")
    preview(app, "ring")
    app.close()
    print("Verified installed download retry, waiting update and playback in the previous window.")


def isolated_environment(root: Path) -> dict[str, str]:
    # A temporary browser profile alone does not isolate desktop launchers,
    # icon registrations or the default applications list on Linux.
    env = {key: os.environ[key] for key in ["PATH", "LANG", "LD_LIBRARY_PATH"] if key in os.environ}
    for key in [
        "HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR", "TMPDIR",
    ]:
        directory = root / key
        directory.mkdir(mode=0o700)
        env[key] = str(directory)
    (root / "HOME" / "Desktop").mkdir()
    return env


def check(site: Path, executable: str):
    expect.set_options(timeout=30000)
    with TemporaryDirectory(prefix="urg-pwa-") as scratch, sync_playwright() as driver:
        root = Path(scratch)
        env = isolated_environment(root)
        paths = ["player/", "another/preview/"]
        for path in paths:
            shutil.copytree(site, root / "www" / path)
        first = root / "www" / paths[0]
        previous_version(first)
        errors = []

        def launch():
            context = driver.chromium.launch_persistent_context(
                root / "profile", executable_path=executable, env=env, headless=True, no_viewport=True,
                has_touch=True, locale="en-US", args=[
                    "--disable-background-networking", "--disable-component-update",
                    "--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
                ],
            )
            context.on("weberror", lambda event: errors.append(str(event.error)))
            context.set_default_timeout(45000)
            return context

        with loopback(root / "www", NoStore) as origin, launch() as context:
            addresses = [origin + "/" + path for path in paths]
            browser = context.browser.new_browser_cdp_session()
            for url in addresses:
                page = context.new_page()
                page.goto(url)
                page.locator("#library").wait_for()
                session = context.new_cdp_session(page)
                app = session.send("Page.getAppManifest")["manifest"]
                assert app["id"] == app["scope"] == app["startUrl"] == url, app
                page.locator("#settings").click()
                button(page, "Offline use").click()
                if url == addresses[0]:
                    expect(button(page, "Download Player")).to_be_visible()
                else:
                    prepare(page, ["Full app", "Both Unary samples"])
                page.locator("#close").click()
                browser.send("PWA.install", {"manifestId": url, "installUrlOrBundleUrl": url})
                # The DevTools installer may default to a tab even for a standalone manifest.
                browser.send("PWA.changeAppUserSettings", {"manifestId": url, "displayMode": "standalone"})
                if url == addresses[0]:
                    upgrade(context, browser, url, page, first, site)
                else:
                    page.close()

        # No server, HTTP cache, existing tab or active browser process can serve the app here.
        with launch() as context:
            browser = context.browser.new_browser_cdp_session()
            context.set_offline(True)
            for url in addresses:
                page = standalone(context, browser, url)
                installed_icons(page)
                assert not page.evaluate("document.documentElement.hasAttribute('data-previous')")
                page.locator("#settings").click()
                button(page, "Offline use").click()
                expect(button(page, "Ready Full app")).to_be_disabled()
                expect(page.locator("#installOptions")).to_contain_text("You are in an app window")
                expect(button(page, "Ready Both Unary samples")).to_be_disabled()
                page.locator("#close").click()
                page.evaluate("location.hash = 'unary-adx'")
                preview(page, "ring")
                expect(page.locator("#chart")).to_have_value("remaster")
                page.locator('nav a[href="#convert"]').click()
                expect(button(page, "Choose chart and media")).to_be_visible()
                page.close()
                # Removing one installation must not invalidate the other one's identifier.
                browser.send("PWA.uninstall", {"manifestId": url})
        assert not errors, errors
        print("Verified two independent installations, offline standalone launches, samples and conversion pages.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path)
    parser.add_argument("--browser", help="Chromium or Google Chrome executable")
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("This test isolates Linux desktop integration with temporary HOME and XDG directories.")
    browser = args.browser or shutil.which("chromium") or shutil.which("google-chrome")
    if not browser:
        parser.error("Provide --browser or install Chromium or Google Chrome on PATH.")
    check(args.site.resolve(), browser)
