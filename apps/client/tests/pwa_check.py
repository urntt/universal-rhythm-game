"""Test installed Chromium apps under two subpaths of one offline Linux origin."""

import argparse
import os
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory

from playwright.sync_api import expect, sync_playwright

from browser_check import NoStore, button, preview
from storage_server import loopback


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
                for name in ["Full app", "Both Unary samples"]:
                    button(page, "Download " + name).click()
                    expect(button(page, "Ready " + name)).to_be_disabled(timeout=60000)
                page.locator("#close").click()
                browser.send("PWA.install", {"manifestId": url, "installUrlOrBundleUrl": url})
                # The DevTools installer may default to a tab even for a standalone manifest.
                browser.send("PWA.changeAppUserSettings", {"manifestId": url, "displayMode": "standalone"})
                page.close()

        # No server, HTTP cache, existing tab or active browser process can serve the app here.
        with launch() as context:
            browser = context.browser.new_browser_cdp_session()
            context.set_offline(True)
            for url in addresses:
                with context.expect_page() as pending:
                    browser.send("PWA.launch", {"manifestId": url})
                page = pending.value
                page.locator("#library").wait_for()
                assert page.url == url + "#library", page.url
                assert page.evaluate("matchMedia('(display-mode: standalone)').matches")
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
