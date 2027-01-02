"""Real offline skin selection and frame checks with tiny generated archives."""

import json
import re
import struct
import wave
import zlib
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from playwright.sync_api import Page, TimeoutError as PlaywrightTimeoutError, expect


def swatch(color, height=20):
    """A deliberately flat swatch distinguishes an actual sprite from every procedural note."""

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 56, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress((b"\x00" + bytes(color) * 56) * height)) + chunk(b"IEND", b"")
    return png


def sample(name, color):
    png = swatch(color)
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        info = f"name: {name}\nauthor: Lab\nhitFx: [1,1]\nholdAtlas: [2,2]\nholdAtlasMH: [2,2]\n"
        archive.writestr("info.yml", info)
        for note in ["flick", "click", "drag", "hold"]:
            for suffix in ["", "_mh"]:
                archive.writestr(note + suffix + ".png", png)
    return {"name": name + ".zip", "mimeType": "application/zip", "buffer": data.getvalue()}


def sounds():
    """One playable PCM recording, one broken recording and one missing role in a Phira pack."""
    clip = BytesIO()
    with wave.open(clip, "wb") as audio:
        audio.setparams((1, 2, 8000, 0, "NONE", ""))
        audio.writeframes(struct.pack("<hh", 2000, -2000) * 400)
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        archive.writestr("info.yml", "name: Kit\nauthor: Lab\nhitFx: [1,1]\nholdAtlas: [2,2]\nholdAtlasMH: [2,2]\n")
        archive.writestr("click.ogg", clip.getvalue())
        archive.writestr("drag.ogg", b"not a recording")
    return {"name": "Kit.zip", "mimeType": "application/zip", "buffer": data.getvalue()}


def choose_skin_folder(page: Page, folder: Path):
    """Exercise the real folder button, then deliver the same relative files to every importer."""
    with page.expect_file_chooser() as opened:
        page.get_by_role("button", name="Install from folder", exact=True).tap()
    chooser = opened.value
    assert chooser.element.evaluate("input => input.id === 'skinFolder' && input.webkitdirectory")
    if page.context.browser.browser_type.name != "webkit":
        chooser.set_files(folder)
        return
    # Playwright waits for an input event for directories. In WebKit this can time out
    # even on a blank page. Observe delivery independently before trying the native path.
    probe = chooser.element.evaluate_handle("""input => {
        const result = { input: false, change: false };
        for (const name of Object.keys(result)) {
            input.addEventListener(name, () => { result[name] = true; }, {capture: true, once: true});
        }
        return result;
    }""")
    try:
        chooser.set_files(folder, timeout=5000)
        return
    except PlaywrightTimeoutError:
        observed = probe.json_value()
        if observed["change"]:
            print("WebKit dispatched change before the directory driver timed out. Checking the import.")
            return
        if observed["input"] or not chooser.element.evaluate("i => i.isConnected && !i.files.length"):
            raise
    finally:
        probe.dispose()
    # Only an untouched chooser may receive this fallback. Keep the regular change handler,
    # worker, filtering, persistence, reload and uninstall assertions on both paths.
    files = [
        (path.relative_to(folder.parent).as_posix(), list(path.read_bytes()))
        for path in sorted(folder.rglob("*")) if path.is_file()
    ]
    chooser.element.evaluate("""(input, entries) => {
        const picked = new DataTransfer();
        for (const [path, bytes] of entries) {
            const file = new File([new Uint8Array(bytes)], path.split("/").pop());
            Object.defineProperty(file, "webkitRelativePath", { value: path });
            picked.items.add(file);
        }
        input.files = picked.files;
        const paths = Array.from(input.files, file => file.webkitRelativePath);
        if (paths.length !== entries.length || paths.some((path, i) => path !== entries[i][0])) {
            throw Error("The selected folder did not retain its relative paths");
        }
        input.dispatchEvent(new Event("input", { bubbles: true }));
        input.dispatchEvent(new Event("change", { bubbles: true }));
    }""", files)
    print("Verified the WebKit folder chooser with a supplied relative file list.")


def check_skins(page: Page, url: str, preview, seek_music):
    """The two notes at beat 45½ use separate lines. Editing a preset cannot change the combo."""
    rose = sample("Rose", [12, 241, 6, 255])
    blue = sample("Blue", [0, 72, 245, 255])
    content = page.locator("#panelContent")

    def press(name):
        content.get_by_role("button", name=name, exact=True).tap()

    def show():
        preview(page, "lines")
        seek_music(page, 26.66)
        expect(page.locator("#combo")).to_have_text("120")
        page.locator("#display").tap()
        press("Play skins")
        expect(page.locator("#skinScope")).to_be_visible()

    def scope(name):
        page.locator("#skinScope").select_option(label=name)

    def priority(component, value):
        selector = page.locator("#priority-" + component)
        old = selector.element_handle()
        selector.select_option(value)
        page.wait_for_function("previous => !previous.isConnected", arg=old)
        expect(selector).to_have_value(value)

    def install(archive, name):
        page.locator("#skinFile").set_input_files(archive)
        expect(content.get_by_role("button", name=name + " · 8", exact=True)).to_be_visible()

    def replace_flicks():
        scope("Part · Flick · 49")
        page.locator("#skinSource").select_option(label="Blue")
        page.locator("#applySkin").tap()
        expect(content).to_contain_text("1 custom choice affects 46 objects")
        expect(content.locator("li")).to_have_text("Flick · Multi")

    page.goto(url + "#unary-pez")
    show()
    install(rose, "Rose")
    scope("Flick · Multi · 46")
    page.locator("#applySkin").tap()
    expect(content).to_contain_text("Pinned · Rose")
    install(blue, "Blue")
    replace_flicks()
    press("Cancel")
    expect(content).to_contain_text("Inherited · Built in")
    replace_flicks()
    press("Keep individual choices")
    expect(content).to_contain_text("Pinned · Blue")
    page.locator("#close").tap()
    page.locator("#display").tap()
    highlight = content.get_by_role("switch", name="Line multi-note highlights", exact=True)
    override = content.locator('.view-scope[data-key="lineFeedback.multi_hint"]')
    expect(highlight).to_be_checked()
    override.tap()
    expect(override).to_have_text("This chart")
    highlight.tap()
    expect(highlight).not_to_be_checked()
    press("Play skins")
    scope("Flick · Normal · 49")
    expect(content).to_contain_text("Inherited · Blue")
    scope("Flick · Multi")
    expect(content).to_contain_text("Pinned · Rose")
    expect(page.locator("#combo")).to_have_text("120")
    page.locator("#close").tap()
    page.locator("#display").tap()
    override.tap()
    expect(highlight).to_be_checked()
    fade = content.get_by_role("combobox", name="Falling note fade", exact=True)
    fade_scope = content.locator('.view-scope[data-key="lineFade"]')
    expect(fade).to_have_value("off")
    fade_scope.tap()
    expect(fade_scope).to_have_text("This chart")
    fade.select_option("fade_out")
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(fade).to_have_value("fade_out")
    fade.select_option("fade_in")
    mirror = content.get_by_role("combobox", name="Falling mirror", exact=True)
    mirror_scope = content.locator('.view-scope[data-key="lineMirror"]')
    expect(mirror).to_have_value("off")
    mirror_scope.tap()
    mirror.select_option("horizontal")
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(mirror).to_have_value("horizontal")
    mirror.select_option("both")
    mirror_scope.tap()
    expect(mirror).to_have_value("off")
    expect(page.locator("#combo")).to_have_text("120")
    expect(page.locator("#seek")).to_have_value("26.66")
    fade_scope.tap()
    expect(fade).to_have_value("off")
    press("Play skins")
    scope("Flick · Multi · 46")
    expect(content).to_contain_text("Pinned · Rose")
    page.reload()
    show()
    scope("Flick · Multi · 46")
    expect(content).to_contain_text("Pinned · Rose")
    press("Rose · 8")
    press("Remove local copy")
    expect(content).to_contain_text("Fallback assets")
    install(rose, "Rose")
    scope("Flick · Multi · 46")
    expect(content).to_contain_text("Pinned · Rose")
    replace_flicks()
    press("Replace together")
    scope("Flick · Multi · 46")
    expect(content).to_contain_text("Inherited · Blue")
    press("Presets")
    content.get_by_role("combobox", name="Apply to", exact=True).select_option("chart")
    content.get_by_placeholder("New preset name").fill("Night")
    press("Copy current preset and apply")
    expect(content.locator(".skin-heading")).to_contain_text("This chart")
    expect(content.locator(".skin-heading")).to_contain_text("Night")
    scope("Part · Flick · 49")
    press("Follow parent")
    expect(content).to_contain_text("Inherited · Built in")
    press("Presets")
    expect(content.get_by_role("button", name="Night ✓", exact=True)).to_be_visible()
    for key in ("global", "playfield", "chart"):
        content.get_by_role("combobox", name="Apply to", exact=True).select_option(key)
        choice = {"global": "Initial preset ✓", "playfield": "Follow parent", "chart": "Night ✓"}[key]
        expect(content.get_by_role("button", name=choice, exact=True)).to_have_class(re.compile(r"\bprimary\b"))
    press("Follow parent")
    scope("Part · Flick · 49")
    expect(content).to_contain_text("Pinned · Blue")
    press("Follow parent")
    for name in ["Rose", "Blue"]:
        press(name + " · 8")
        press("Remove local copy")
        expect(content.get_by_role("button", name=name + " · 8", exact=True)).to_have_count(0)
    page.locator("#skinFile").set_input_files(sounds())
    expect(content.get_by_role("button", name="Kit · 2")).to_be_visible()
    page.locator("#skinScope").select_option(index=0)
    page.locator("#applySkin").tap()
    expect(content).to_contain_text("Base · Kit")
    press("Asset sources")
    expect(content).to_contain_text("Tap sound · Kit")
    expect(content).to_contain_text("Invalid")
    expect(content).to_contain_text("Missing")
    expect(content).to_contain_text(re.compile(r"Chart 0 · Player [1-9]\d* · Built in 0"))
    press("Listen to Tap sound")
    expect(page.locator("#priority-default")).to_have_value("chart")
    priority("default", "player")
    priority("hit_sounds", "chart")
    expect(page.locator("#combo")).to_have_text("120")
    page.reload()
    show()
    press("Asset sources")
    expect(page.locator("#priority-default")).to_have_value("player")
    expect(page.locator("#priority-hit_sounds")).to_have_value("chart")
    expect(content.get_by_role("button", name="Listen to Tap sound")).to_be_visible()
    priority("hit_sounds", "")
    priority("default", "chart")
    press("Back")
    press("Reset base skin")
    expect(content).to_contain_text("Base · Built in")
    press("Kit · 2")
    press("Remove local copy")
    expect(content.get_by_role("button", name="Kit · 2")).to_have_count(0)
    if page.locator("#skinFolder").count():
        with TemporaryDirectory() as path:
            folder = Path(path)
            with ZipFile(BytesIO(rose["buffer"])) as original:
                for name in ("info.yml", "flick_mh.png"):
                    (folder / name).write_bytes(original.read(name))
            (folder / "LICENSE").write_text("CC0", encoding="utf-8")
            (folder / "private.txt").write_text("ignored", encoding="utf-8")
            (folder / "other.png").write_bytes(swatch((10, 230, 20, 255)))
            choose_skin_folder(page, folder)
            expect(content.get_by_role("button", name="Rose · 1")).to_be_visible()
            copy = page.evaluate("""async () => {
                const db = await import("./database.mjs");
                const { ids } = await db.skinState();
                if (ids.length !== 1) throw Error("Expected one imported folder");
                return Array.from(new Uint8Array(await (await db.skinFile(ids[0])).arrayBuffer()));
            }""")
            with ZipFile(BytesIO(bytes(copy))) as archive:
                assert sorted(archive.namelist()) == ["LICENSE", "flick_mh.png", "info.yml"]
        scope("Flick · Multi · 46")
        press("Apply selection")
        expect(content).to_contain_text("Pinned · Rose")
        page.reload()
        show()
        scope("Flick · Multi · 46")
        expect(content).to_contain_text("Pinned · Rose")
        press("Follow parent")
        press("Rose · 1")
        press("Remove local copy")
        expect(content.get_by_role("button", name="Rose · 1")).to_have_count(0)
    glow = BytesIO()
    with ZipFile(glow, "w") as archive:
        archive.writestr("info.yml", "name: Glow\nauthor: Lab\nhitFx: [1,1]\nhitFxDuration: 0.3\n"
                                    "holdAtlas: [1, 2]\nholdAtlasMH: [1, 2]\n")
        archive.writestr("hit_fx.png", swatch((84, 240, 174, 255)))
    page.locator("#skinFile").set_input_files({
        "name": "glow.zip", "mimeType": "application/zip", "buffer": glow.getvalue(),
    })
    expect(content.get_by_role("button", name="Glow · 1")).to_be_visible()
    page.locator("#skinScope").select_option(index=0)
    page.locator("#applySkin").tap()
    expect(content).to_contain_text("Base · Glow")
    page.locator("#close").tap()
    page.locator("#display").tap()
    duration = content.get_by_role("slider", name="Line hit time", exact=True)
    expect(duration).to_have_attribute("aria-valuetext", "100% · 300 milliseconds")
    local = content.locator('.view-scope[data-key="lineFeedback.hit_duration"]')
    local.tap()
    expect(local).to_have_text("This chart")
    duration.evaluate("""control => {
        control.value = 80;
        control.dispatchEvent(new Event("input", {bubbles: true}));
    }""")
    expect(duration).to_have_attribute("aria-valuetext", "80% · 240 milliseconds")
    press("Play skins")
    press("Glow · 1")
    press("Remove local copy")
    expect(content).to_contain_text("Fallback assets")
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(duration).to_have_attribute("aria-valuetext", "80% · 400 milliseconds")
    local.tap()
    expect(duration).to_have_attribute("aria-valuetext", "100% · 500 milliseconds")
    press("Play skins")
    press("Reset base skin")
    expect(content).to_contain_text("Base · Built in")
    page.locator("#close").tap()
    expect(page.locator("#combo")).to_have_text("120")
    expect(page.locator("#seek")).to_have_value("26.66")
    print("Verified isolated play skin edits, conflict decisions, reinstall and chart inheritance offline.")

def delay_skin_completion(page: Page, method: str):
    """Finish the real operation, but let the user leave before its caller resumes."""
    page.evaluate("""async method => {
        const { LocalSkins } = await import("./skins.mjs");
        const original = LocalSkins.prototype[method];
        LocalSkins.prototype[method] = async function(...args) {
            LocalSkins.prototype[method] = original;
            const value = await original.apply(this, args);
            return new Promise(resolve => {
                window.finishSkin = () => {
                    delete window.finishSkin;
                    resolve(value);
                };
            });
        };
    }""", method)


def leave_pending_skin_page(page: Page, back=False):
    page.wait_for_function("() => Boolean(window.finishSkin)")
    panel = page.locator("#panelContent")
    if back:
        panel.get_by_role("button", name="Back", exact=True).tap()
    else:
        page.locator("#close").tap()
        page.locator("#display").tap()
    auto = panel.get_by_role("switch", name="Auto play", exact=True)
    expect(auto).to_be_visible()
    same_view = auto.evaluate("""async control => {
        window.finishSkin();
        await new Promise(requestAnimationFrame);
        return control.isConnected;
    }""")
    assert same_view, "A completed skin request replaced the new view options"


def check_ring_skin(page: Page, url: str, wait_for_player):
    """Use a partial and a complete set of states on the same EX Hold."""
    page.goto(url + "#convert")
    page.reload()
    with page.expect_file_chooser() as picker:
        page.locator('nav a[href="#player"]').tap()
    picker.value.set_files({
        "name": "maidata.txt", "mimeType": "text/plain",
        "buffer": (b"&title=Skin layers\n&inote_5=(120){4}1b,,1xh[4:3],,,,1-5[4:1]*-3[4:1],,,,"
                   b"Ch[4:1],,Ch[4:1]/2,,1w5[4:1],,,,{16}C,C,Cb,,,,E\n"),
    })
    expect(page.locator("#song")).to_have_text("Skin layers")
    wait_for_player(page)
    content = page.locator("#panelContent")

    def press(name):
        content.get_by_role("button", name=name, exact=True).tap()

    def install(name, states):
        data = BytesIO()
        with ZipFile(data, "w") as archive:
            for index, state in enumerate(states):
                archive.writestr(f"{name}/HoldSkins/hold{state}.png", swatch([255, index, 55, 255], height=140))
        page.locator("#skinFile").set_input_files({
            "name": name + ".zip", "mimeType": "application/zip", "buffer": data.getvalue(),
        })
        # EX and Break EX share the same source file, with independent choices.
        expect(content.get_by_role("button", name=f"{name} · {len(states) + 1}", exact=True)).to_be_visible()

    def select(label, name):
        page.locator("#skinScope").select_option(label=label + " · 1")
        page.locator("#skinSource").select_option(label=name)
        page.locator("#applySkin").tap()

    page.locator("#display").tap()
    delay_skin_completion(page, "open")
    press("Play skins")
    leave_pending_skin_page(page)
    press("Play skins")
    install("Dawn", ["", "_ex"])
    select("Part · Hold", "Dawn")
    expect(content).to_contain_text("Pinned · Dawn")
    detail = content.locator("details.skin-details")
    expect(detail).to_contain_text("Hold · Held × 1")
    expect(detail).to_contain_text("→ Hold · Normal")
    expect(page.locator("#skinScope")).to_contain_text("Star · Double star · 1")
    for variant in ["Normal", "EX"]:
        select("Hold · " + variant, "Dawn")
        expect(content).to_contain_text("Pinned · Dawn")
    install("Dusk", ["", "_ex", "_on"])
    delay_skin_completion(page, "edit")
    select("Part · Hold", "Dusk")
    leave_pending_skin_page(page)
    press("Play skins")
    select("Part · Hold", "Dusk")
    expect(content).to_contain_text("2 custom choices affect 1 object")
    press("Replace together")
    expect(content).to_contain_text("Pinned · Dusk")
    expect(detail).to_have_count(0)
    press("Follow parent")
    expect(content).to_contain_text("Inherited · Built in")
    for name in ["Dawn · 3", "Dusk · 4"]:
        press(name)
        press("Remove local copy")
        expect(page.locator("#skinScope")).to_be_visible()
        expect(content.get_by_role("button", name=name, exact=True)).to_have_count(0)
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        for index, path in enumerate([
            "TouchSkins/touch", "TouchSkins/touch_each", "TouchHoldSkins/touchhold_0",
            "WifiSkins/wifi_0", "SlideSkins/slide",
        ]):
            archive.writestr("Bands/" + path + ".png", swatch([10, index, 155, 255]))
    delay_skin_completion(page, "install")
    page.locator("#skinFile").set_input_files({
        "name": "Bands.zip", "mimeType": "application/zip", "buffer": data.getvalue(),
    })
    leave_pending_skin_page(page, back=True)
    press("Play skins")
    expect(content.get_by_role("button", name="Bands · 5", exact=True)).to_be_visible()
    page.locator("#skinScope").select_option(index=0)
    page.locator("#skinSource").select_option(label="Bands")
    page.locator("#applySkin").tap()
    right = detail.locator("p").filter(has_text="Touch Hold right · Normal × 1")
    expect(right).to_have_count(2)
    expect(right.filter(has_text="→ Touch · Normal")).to_have_count(1)
    expect(right.filter(has_text="→ Touch · Multi")).to_have_count(1)
    last = detail.locator("p").filter(has_text="Fan 11 · Normal × 1")
    expect(last).to_contain_text("→ Slide arrows · Normal")
    for enabled in [False, True]:
        page.locator("#close").tap()
        page.locator("#display").tap()
        content.get_by_role("switch", name="Ring Slide guide", exact=True).set_checked(enabled)
        content.get_by_role("switch", name="Ring Slide path", exact=True).set_checked(enabled)
        press("Play skins")
        expect(page.locator("#skinScope")).to_contain_text("Star · Double star · 1")
        expect(right).to_have_count(2)
        expect(last).to_have_count(1 if enabled else 0)
    page.locator("#close").tap()
    page.locator("#display").tap()
    for name in ["Tap", "Hold", "Touch", "Slide arrow"]:
        size = content.get_by_role("slider", name=f"Ring {name} size", exact=True)
        expect(size).to_have_attribute("aria-valuetext", "100%")
    sensors = content.get_by_role("switch", name="Ring touch areas", exact=True)
    sensor_scope = content.locator(".view-scope[data-key='ringFeedback.sensor_map']")
    expect(sensors).not_to_be_checked()
    sensor_scope.tap()
    expect(sensor_scope).to_have_text("This chart")
    sensors.check()
    sensor_style = content.get_by_role("combobox", name="Ring touch area style", exact=True)
    style_scope = content.locator(".view-scope[data-key='sensorStyle']")
    expect(sensor_style).to_have_value("outline")
    style_scope.tap()
    sensor_style.select_option("brightness")
    expect(sensor_style).to_have_value("brightness")
    sensor_style.select_option("classic")
    opacity = content.get_by_role("slider", name="Ring touch area opacity", exact=True)
    expect(opacity).to_have_attribute("aria-valuetext", "20%")
    opacity_scope = content.locator(".view-scope[data-key='ringFeedback.sensor_opacity']")
    radius = content.get_by_role("combobox", name="Ring contact radius", exact=True)
    radius_scope = content.locator(".view-scope[data-key='touchRadius']")
    expect(radius).to_have_value("off")
    radius_scope.tap()
    radius.select_option("base")
    expect(radius).to_have_value("base")
    radius.select_option("all")
    base_radius = content.get_by_role("slider", name="Ring base radius", exact=True)
    expect(base_radius).to_have_attribute("aria-valuetext", "5%")
    for group in "ABCDE":
        extra = content.get_by_role("slider", name=f"Group {group} extra radius", exact=True)
        expect(extra).to_have_attribute("aria-valuetext", "0%")
    radius_c = content.get_by_role("slider", name="Group C extra radius", exact=True)
    radius_c_scope = content.locator(".view-scope[data-key='ringFeedback.extra_c']")
    radius_c_scope.tap()
    radius_c.press("End")
    expect(radius_c).to_have_attribute("aria-valuetext", "20%")
    radius_c.press("ArrowLeft")
    expect(radius_c).to_have_attribute("aria-valuetext", "19.9%")
    feedback = content.get_by_role("combobox", name="Ring touch feedback", exact=True)
    feedback_scope = content.locator(".view-scope[data-key='areaFeedback']")
    expect(feedback).to_have_value("outer")
    feedback_scope.tap()
    for mode in ["inner", "off", "all"]:
        feedback.select_option(mode)
        expect(feedback).to_have_value(mode)
    opacity_scope.tap()
    opacity.press("Home")
    expect(opacity).to_have_attribute("aria-valuetext", "10%")
    opacity.press("End")
    expect(opacity).to_have_attribute("aria-valuetext", "90%")
    spin = content.get_by_role("switch", name="Ring star rotation", exact=True)
    spin_scope = content.locator(".view-scope[data-key='ringFeedback.star_rotation']")
    expect(spin).to_be_checked()
    spin_scope.tap()
    expect(spin_scope).to_have_text("This chart")
    spin.uncheck()
    expect(spin).not_to_be_checked()
    size_scope = content.locator(".view-scope[data-key='ringFeedback.slide_size']")
    size_scope.tap()
    expect(size_scope).to_have_text("This chart")
    size.press("ArrowLeft")
    expect(size).to_have_attribute("aria-valuetext", "99%")
    size.press("Home")
    expect(size).to_have_attribute("aria-valuetext", "0%")
    press("Play skins")
    expect(last).to_have_count(0)
    expect(right).to_have_count(2)
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(sensors).to_be_checked()
    expect(feedback).to_have_value("all")
    feedback_scope.tap()
    expect(feedback).to_have_value("outer")
    expect(radius_c).to_have_attribute("aria-valuetext", "19.9%")
    radius_c_scope.tap()
    expect(radius_c).to_have_attribute("aria-valuetext", "0%")
    expect(radius).to_have_value("all")
    radius_scope.tap()
    expect(radius).to_have_value("off")
    expect(sensor_style).to_have_value("classic")
    style_scope.tap()
    expect(sensor_style).to_have_value("outline")
    expect(opacity).to_have_attribute("aria-valuetext", "90%")
    opacity_scope.tap()
    expect(opacity).to_have_attribute("aria-valuetext", "20%")
    sensor_scope.tap()
    expect(sensors).not_to_be_checked()
    expect(spin).not_to_be_checked()
    spin_scope.tap()
    expect(spin).to_be_checked()
    expect(size).to_have_attribute("aria-valuetext", "0%")
    size.press("End")
    expect(size).to_have_attribute("aria-valuetext", "200%")
    size_scope.tap()
    expect(size).to_have_attribute("aria-valuetext", "100%")
    press("Play skins")
    expect(last).to_have_count(1)
    press("Reset base skin")
    expect(detail).to_have_count(0)
    press("Bands · 5")
    delay_skin_completion(page, "remove")
    press("Remove local copy")
    leave_pending_skin_page(page)
    page.locator("#close").tap()
    for enabled in (False, True):
        page.locator("#display").tap()
        content.get_by_role("switch", name="Auto play", exact=True).set_checked(enabled)
        press("Play skins")
        scopes = page.locator("#skinScope")
        expect(scopes).to_contain_text("Touch layer 3 · Break · 1")
        if enabled:
            expect(scopes).not_to_contain_text("Touch arrival")
        else:
            expect(scopes).to_contain_text("Part · Touch arrival · 3")
        page.locator("#close").tap()
    page.locator("#seek").evaluate("""range => {
        range.value = 0.04;
        range.dispatchEvent(new Event("input"));
    }""")
    page.locator("#display").tap()
    position = content.get_by_role("combobox", name="Ring judgments", exact=True)
    position.select_option("combo")
    grade = page.locator("#grade")
    expect(grade).to_have_text("2600")
    press("Play skins")
    scopes = page.locator("#skinScope")
    expect(scopes).to_contain_text("Part · Break 2600 · 2")
    expect(scopes).to_contain_text("Break 2600 · Shine · 2")
    expect(scopes).to_contain_text("Group · Judgment text · 13")
    expect(scopes).to_contain_text("Part · Hit animation · 13")
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        stem = "Award/JudgeTextSkins/judge_text_break_2600"
        archive.writestr(stem + ".png", swatch([255, 0, 0, 255]))
        archive.writestr(stem + "_shine.png", swatch([0, 0, 255, 255]))
    page.locator("#skinFile").set_input_files({
        "name": "Award.zip", "mimeType": "application/zip", "buffer": data.getvalue(),
    })
    expect(content.get_by_role("button", name="Award · 2", exact=True)).to_be_visible()
    page.locator("#skinScope").select_option(index=0)
    page.locator("#skinSource").select_option(label="Award")
    page.locator("#applySkin").tap()
    image = grade.locator("canvas")
    expect(image).to_have_attribute("aria-label", "2600")
    pixel = image.evaluate("""node => Array.from(node.getContext("2d")
        .getImageData(node.width / 2, node.height / 2, 1, 1).data)""")
    assert pixel[0] > 0 and pixel[1] == 0 and pixel[2] > 0 and pixel[3] == 255, pixel
    press("Reset base skin")
    expect(image).to_have_count(0)
    expect(grade).to_have_text("2600")
    press("Award · 2")
    press("Remove local copy")
    expect(page.locator("#skinScope")).to_be_visible()
    page.locator("#close").tap()
    page.locator("#display").tap()
    position.select_option("hidden")
    press("Play skins")
    expect(scopes).not_to_contain_text("Group · Judgment text")
    expect(scopes).to_contain_text("Part · Hit animation · 13")
    page.locator("#close").tap()
    page.locator("#display").tap()
    position.select_option("hit")
    page.locator("#close").tap()
    print("Verified EX layers, Touch borders, judgment highlights, per-note conflicts and actual fallbacks.")


def check_line_sources(page: Page, url: str, wait_for_player):
    """One real texture, one plain line and one broken reference in the same RPE preview."""
    page.goto(url + "#convert")
    page.reload()
    content = page.locator("#panelContent")

    def press(name):
        content.get_by_role("button", name=name, exact=True).tap()

    def package(name, files):
        data = BytesIO()
        with ZipFile(data, "w") as archive:
            for path, body in files.items():
                archive.writestr(path, body)
        return {"name": name, "mimeType": "application/zip", "buffer": data.getvalue()}

    layers = [{"alphaEvents": [{"startTime": [0, 0, 1], "endTime": [8, 0, 1], "start": 255, "end": 255}]}]
    lines = [{"Texture": path, "eventLayers": layers, "notes": []} for path in ["red.png", "line.png", "bad.png"]]
    lines[0]["notes"].append({"type": 1, "startTime": [8, 0, 1], "endTime": [8, 0, 1], "positionX": 0, "above": 1})
    chart = {"META": {"RPEVersion": 150, "offset": 0, "name": "Mixed lines"},
             "BPMList": [{"bpm": 60, "startTime": [0, 0, 1]}], "judgeLineList": lines}
    music = package("mixed.pez", {
        "chart.json": json.dumps(chart), "info.yml": "name: Mixed lines\nchart: chart.json\n",
        "red.png": swatch([220, 34, 48, 255]), "bad.png": b"damaged",
    })
    green = package("lines.urs", {
        "pack.json": json.dumps({"id": "green", "name": "Mint", "parts": {"judgement_line": {"image": "line.png"}}}),
        "line.png": swatch([30, 208, 80, 255]),
    })
    with page.expect_file_chooser() as picker:
        page.locator('nav a[href="#player"]').tap()
    picker.value.set_files(music)
    expect(page.locator("#song")).to_have_text("Mixed lines")
    wait_for_player(page)
    page.locator("#display").tap()
    for name in [
        "Eight-lane dividers", "Lane highlights", "Use ring stats", "Falling Slide guide", "Falling Slide path",
    ]:
        expect(content.get_by_role("switch", name=name, exact=True)).to_have_count(0)
    expect(content.get_by_role("heading", name="Ring contacts")).to_have_count(0)
    expect(content.get_by_role("switch", name="Ring touch areas")).to_have_count(0)
    numbers = content.get_by_role("switch", name="Line numbers", exact=True)
    numbers_scope = content.locator(".view-scope[data-key='lineFeedback.line_numbers']")
    expect(numbers).not_to_be_checked()
    numbers_scope.tap()
    expect(numbers_scope).to_have_text("This chart")
    numbers.check()
    size = content.get_by_role("slider", name="Falling note size", exact=True)
    size_scope = content.locator(".view-scope[data-key='lineFeedback.line_size']")
    expect(size).to_have_attribute("aria-valuetext", "100%")
    size_scope.tap()
    expect(size_scope).to_have_text("This chart")
    size.press("ArrowRight")
    expect(size).to_have_attribute("aria-valuetext", "100.5%")
    page.locator("#close").tap()
    page.locator("#display").tap()
    expect(numbers).to_be_checked()
    numbers_scope.tap()
    expect(numbers).not_to_be_checked()
    expect(size).to_have_attribute("aria-valuetext", "100.5%")
    size.press("End")
    expect(size).to_have_attribute("aria-valuetext", "120%")
    size.press("Home")
    expect(size).to_have_attribute("aria-valuetext", "80%")
    size_scope.tap()
    expect(size).to_have_attribute("aria-valuetext", "100%")
    accuracy = content.get_by_role("switch", name="Live accuracy", exact=True)
    local = content.locator(".view-scope[data-key='lineFeedback.show_progress']")
    expect(accuracy).not_to_be_checked()
    local.tap()
    expect(local).to_have_text("This chart")
    accuracy.check()
    expect(page.locator("#scoreProgress")).to_have_text("ACC 100.00%")
    expect(page.locator("#score")).to_have_text("0000000")
    colors = content.get_by_role("switch", name="Falling score color", exact=True)
    expect(colors).not_to_be_checked()
    colors.check()
    expect(page.locator("#score")).to_have_css("color", "rgb(226, 220, 255)")
    expect(page.locator("#scoreProgress")).to_have_css("color", "rgb(255, 221, 132)")
    colors.uncheck()
    expect(page.locator("#score")).not_to_have_css("color", "rgb(226, 220, 255)")
    expect(page.locator("#stage")).to_have_accessible_description("Score 0000000 Live accuracy 100.00%")
    local.tap()
    expect(page.locator("#scoreProgress")).to_be_hidden()
    aspect = content.get_by_role("combobox", name="Falling aspect ratio", exact=True)
    aspect_scope = content.locator(".view-scope[data-key=lineAspect]")
    expect(aspect).to_have_value("chart")
    aspect_scope.tap()
    expect(aspect_scope).to_have_text("This chart")
    for key in ("original", "screen", "16:9", "16:10", "4:3", "1:1", "9:16"):
        aspect.select_option(key)
        expect(aspect).to_have_value(key)
        if ":" in key:
            w, h = map(int, key.split(":"))
            page.wait_for_function(r"""ratio => {
                const field = document.getElementById("playfield");
                const {width, height} = field.getBoundingClientRect();
                const clip = getComputedStyle(field).clipPath;
                const [dy, dx] = clip === "none" ? [0, 0] : clip.slice(6, -1).split(/\s+/).map(parseFloat);
                const w = width * (1 - dx / 50), h = height * (1 - dy / 50);
                return h > 0 && Math.abs(w - ratio * h) < 4;
            }""", arg=w / h)
        else:
            expect(page.locator("#playfield")).to_have_css("clip-path", "none")
    aspect_scope.tap()
    expect(aspect).to_have_value("chart")
    indicator = content.get_by_role("combobox", name="Line color", exact=True)
    scope = content.locator(".view-scope[data-key=lineIndicator]")
    expect(indicator).to_have_value("ap_fc")
    scope.tap()
    expect(scope).to_have_text("This chart")
    for key in ("white", "achievement", "judgment"):
        indicator.select_option(key)
        expect(indicator).to_have_value(key)
    scope.tap()
    expect(indicator).to_have_value("ap_fc")
    press("Play skins")
    press("Asset sources")
    expect(content).to_contain_text("Chart 1 · Player 0 · Built in 2")
    details = page.locator("#lineSources")
    details.locator("summary").tap()
    expect(details).to_contain_text("Line 0 · Chart")
    expect(details).to_contain_text("Line 2 · Built in · Chart Invalid")
    press("Back")
    page.locator("#skinFile").set_input_files(green)
    expect(content.get_by_role("button", name="Mint · 1")).to_be_visible()
    page.locator("#skinScope").select_option(label="Part · Judgment line · 3")
    page.locator("#applySkin").tap()
    expect(content).to_contain_text("Pinned · Mint")
    press("Asset sources")
    expect(content).to_contain_text("Chart 1 · Player 2 · Built in 0")
    page.locator("#priority-default").select_option("player")
    expect(content).to_contain_text("Chart 0 · Player 3 · Built in 0")
    page.locator("#priority-judgement_areas").select_option("chart")
    expect(content).to_contain_text("Chart 1 · Player 2 · Built in 0")
    press("Back")
    press("Mint · 1")
    press("Remove local copy")
    expect(content.get_by_role("button", name="Mint · 1")).to_have_count(0)
    press("Asset sources")
    expect(content).to_contain_text("Chart 1 · Player 0 · Built in 2")
    page.locator("#close").tap()
    palette = package("tints.zip", {
        "info.yml": "name: Tints\nauthor: Lab\nhitFx: [1,1]\nholdAtlas: [1,1]\nholdAtlasMH: [1,1]\n"
                    "colorPerfect: '#c480c8ff'\ncolorGood: '#f032abc4'\n",
        "click.png": swatch([200, 209, 240, 255]),
    })
    page.locator("#display").tap()
    press("Play skins")
    page.locator("#skinFile").set_input_files(palette)
    expect(content.get_by_role("button", name="Tints · 3")).to_be_visible()
    scopes = page.locator("#skinScope")
    # The broken reference falls back to the plain line. The chart's own red image keeps its colors.
    scopes.select_option(label="Line color · Perfect · 2")
    page.locator("#applySkin").tap()
    expect(content).to_contain_text("Pinned · Tints")
    expect(scopes.locator("option", has_text="Line color · Good")).to_have_count(1)
    expect(scopes.locator("option", has_text="Part · Line color · 2")).to_have_count(1)
    press("Tints · 3")
    press("Remove local copy")
    page.locator("#close").tap()
    print("Verified line indicators, per-line chart textures, independently mixed colors and fallback after uninstall.")


def check_texture_pixels(page: Page, chromium: bool):
    """The chart atlas and the play-skin atlas can have identical coordinates but different pixels."""
    page.evaluate("""async chromium => {
        const { createPainter } = await import("./draw.mjs");
        const sheet = (r, g) => ({ width: 1, height: 1, pixels: new Uint8Array([r, g, 0, 255]) });
        const green = sheet(0, 250), red = sheet(250, 0);
        for (const fallback of chromium ? [true, false] : [true]) {
            const box = document.createElement("div");
            const painter = createPainter(box, fallback, () => { throw Error("Lost graphics context"); });
            try {
                const ctx = box.firstChild.getContext(fallback ? "2d" : "webgl2");
                const data = new Float32Array([
                    8, 8, 1, 0, 5, 5, -4, 0, 1, 1, 1, 1,
                    24, 8, 1, 0, 5, 5, -4, 0, 1, 1, 1, -0.5,
                ]);
                for (const [skin, chart] of [[red, green], [green, red], [green, green]]) {
                    painter.skin(skin, chart);
                    painter.draw(data, 32, 16);
                    for (const [x, src, opacity] of [[8, skin, 1], [24, chart, 0.5]]) {
                        let pixel;
                        if (fallback) pixel = ctx.getImageData(x, 8, 1, 1).data;
                        else {
                            pixel = new Uint8Array(4);
                            ctx.readPixels(x, 8, 1, 1, ctx.RGBA, ctx.UNSIGNED_BYTE, pixel);
                        }
                        const scale = fallback ? 1 : opacity;
                        if (Math.abs(pixel[3] - opacity * 255) > 2 ||
                            [0, 1].some(i => Math.abs(pixel[i] - src.pixels[i] * scale) > 2)) {
                            throw Error(painter.name + " wrong texture at " + x + ": " + pixel);
                        }
                    }
                }
            } finally {
                painter.dispose();
            }
        }
    }""", chromium)
