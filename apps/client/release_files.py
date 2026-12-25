"""Fixed player distribution inputs shared by the desktop and browser builds."""

from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SAMPLES = ROOT / "assets" / "songs" / "unary"
FONTS = ROOT / "assets" / "fonts"
LICENSES = ("GPL-3.0-or-later", "MIT", "Apache-2.0", "CC-BY-4.0", "CC-BY-SA-4.0", "CC0-1.0")


def read(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected a regular file for {path.name}")
    data = path.read_bytes()
    if not data:
        raise ValueError(f"Empty input: {path.name}")
    return data


def font_notice():
    return {"fonts/NOTICE.txt": read(FONTS / "NOTICE.txt")}


def notices(third_party):
    files = {"THIRD-PARTY-NOTICES.txt": third_party.encode("utf-8")}
    for license_id in LICENSES:
        name = f"LICENSES/{license_id}.txt"
        files[name] = read(ROOT / name)
    return files
