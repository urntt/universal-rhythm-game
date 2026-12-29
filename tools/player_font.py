"""Regenerate the bundled URG Interface fonts from a pinned local source, without network access."""

import argparse
import hashlib
from io import BytesIO
import json
from pathlib import Path
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CLIENT = ROOT / "apps" / "client"
FONTS = ROOT / "assets" / "fonts"
SOURCE_SHA256 = "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da"
FAMILY = "URG Interface"


def interface():
    # Include strings from both hosts and shared diagnostics. User-authored titles are open-ended.
    files = set(CLIENT.glob("*.json"))
    files.add(ROOT / "assets" / "i18n" / "diagnostics.zh-CN.json")
    for folder in (CLIENT / "src", CLIENT / "web", ROOT / "crates/ui/src", ROOT / "crates/wasm/src"):
        for file in folder.rglob("*"):
            if file.name == "tests.rs" or "tests" in file.relative_to(folder).parts:
                continue
            if file.suffix in (".mjs", ".rs", ".html", ".css", ".json"):
                files.add(file)
    chars = {chr(value) for value in range(32, 127)}
    for file in files:
        chars.update(c for c in file.read_text(encoding="utf-8") if c.isprintable())
    return chars


def common():
    # GB 2312 rows 16–55 give a bounded set of common ideographs for names on minimal installations.
    chars = set()
    for high in range(0xB0, 0xD8):
        for low in range(0xA1, 0xFA if high == 0xD7 else 0xFF):
            chars.add(bytes((high, low)).decode("gb2312"))
    for start, end in ((0xA1, 0xFF), (0x3041, 0x3096), (0x30A1, 0x30FE), (0xFF01, 0xFF5E)):
        chars.update(chr(n) for n in range(start, end + 1))
    chars.update("、。〈〉《》「」『』【】〔〕〜…—℃♪★☆✓←↑→↓")
    return chars


def generate(data, required, web):
    # Only regeneration requires fontTools. The ordinary player build uses checked-in binaries.
    from fontTools import subset
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont

    source = TTFont(BytesIO(data), recalcTimestamp=False)
    supported = set(map(chr, source.getBestCmap()))
    missing = required - supported
    if missing:
        raise ValueError("Unsupported interface characters: " + "".join(sorted(missing)))
    coverage = required if web else required | (common() & supported)
    options = subset.Options()
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14]
    options.layout_features = ["ccmp", "kern", "mark", "mkmk"]
    selection = subset.Subsetter(options)
    selection.populate(text="".join(sorted(coverage)))
    selection.subset(source)
    font = instantiateVariableFont(source, {"wght": 400}, inplace=True)
    for key in ("STAT", "DSIG"):
        if key in font:
            del font[key]
    names = font["name"]
    replacements = {1: FAMILY, 2: "Regular", 3: "2.004;URG;URGInterface-Regular", 4: FAMILY, 6: "URGInterface-Regular"}
    for key, value in replacements.items():
        names.removeNames(nameID=key)
        names.setName(value, key, 3, 1, 0x409)
    if web:
        font.flavor = "woff2"
    stream = BytesIO()
    font.save(stream)
    rebuilt = TTFont(BytesIO(stream.getvalue()))
    if "fvar" in rebuilt or not set(map(ord, coverage)).issubset(rebuilt.getBestCmap()):
        raise ValueError("Subset failed to round-trip the requested characters")
    if rebuilt["name"].getDebugName(1) != FAMILY or rebuilt["OS/2"].usWeightClass != 400:
        raise ValueError("Unexpected interface font family or weight")
    return stream.getvalue()


def build(data):
    if hashlib.sha256(data).hexdigest() != SOURCE_SHA256:
        raise ValueError("Source font differs from the pinned Noto Sans SC release")
    required = interface()
    resources = {
        "urg-interface.ttf": generate(data, required, False),
        "urg-interface.woff2": generate(data, required, True),
    }
    text = "".join(sorted(required))
    manifest = {
        "interface": [text[i:i + 80] for i in range(0, len(text), 80)],
        "sha256": {name: hashlib.sha256(value).hexdigest() for name, value in resources.items()},
    }
    resources["coverage.json"] = (json.dumps(manifest, indent=4, ensure_ascii=False) + "\n").encode("utf-8")
    return resources


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="local NotoSansSC[wght].ttf at the pinned revision")
    parser.add_argument("--output", type=Path, help="new directory for generated fonts, otherwise compare only")
    args = parser.parse_args()
    output = args.output
    if output and (output.exists() or output.is_symlink()):
        parser.error("choose a new output directory")
    resources = build(args.source.read_bytes())
    if output:
        output.parent.mkdir(exist_ok=True, parents=True)
        with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
            stage = Path(tmp) / "subset"
            stage.mkdir()
            for name, data in resources.items():
                (stage / name).write_bytes(data)
            if output.exists() or output.is_symlink():
                raise FileExistsError("Output path created during font generation")
            stage.rename(output)
    for name, data in resources.items():
        if ((output or FONTS) / name).read_bytes() != data:
            raise ValueError(f"Font data differs: {name}")
        print(f"{name}: {len(data):,} bytes")


if __name__ == "__main__":
    main()
