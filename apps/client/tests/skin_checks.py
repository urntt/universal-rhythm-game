"""Real offline skin selection and frame checks with tiny generated archives."""

import re
import struct
import zlib
from io import BytesIO
from zipfile import ZipFile

from playwright.sync_api import Page, expect


def sample(name, color):
    """A deliberately flat swatch distinguishes an actual sprite from every procedural note."""

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 56, 20, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress((b"\x00" + bytes(color) * 56) * 20)) + chunk(b"IEND", b"")
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        info = f"name: {name}\nauthor: Lab\nhitFx: [1,1]\nholdAtlas: [2,2]\nholdAtlasMH: [2,2]\n"
        archive.writestr("info.yml", info)
        for note in ["flick", "click", "drag", "hold"]:
            for suffix in ["", "_mh"]:
                archive.writestr(note + suffix + ".png", png)
    return {"name": name + ".zip", "mimeType": "application/zip", "buffer": data.getvalue()}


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
    page.reload()
    show()
    scope("Flick · Multi · 46")
    expect(content).to_contain_text("Pinned · Rose")
    press("Rose · 8")
    press("Remove local copy")
    expect(content).to_contain_text("Using built-in assets")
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
    page.locator("#close").tap()
    expect(page.locator("#combo")).to_have_text("120")
    expect(page.locator("#seek")).to_have_value("26.66")
    print("Verified isolated play skin edits, conflict decisions, reinstall and chart inheritance offline.")
