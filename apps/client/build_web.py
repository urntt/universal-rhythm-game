"""Build the browser player into a new static directory. Does not run a server or publish a release."""

import argparse
import base64
import hashlib
import json
from pathlib import Path
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "crates" / "wasm" / "release"))
import web_bindings

SHELL = (
    "index.html", "manifest.webmanifest", "icon.svg", "style.css", "app.mjs", "ui.mjs",
    "library.mjs", "client.mjs", "settings.mjs", "player.mjs", "draw.mjs", "timeline.mjs",
    "media.mjs", "offline.mjs", "database.mjs", "originals.mjs", "catalog.mjs", "transfer.mjs", "backups.mjs",
    "calibration.mjs", "journal.mjs", "diagnostics.mjs", "faults.mjs",
)
CONVERTER = ("convert.mjs", "results.mjs")
WASM = ("urg_client_bg.wasm", "urg_client.js")
LICENSES = ("GPL-3.0-or-later", "MIT", "Apache-2.0", "CC-BY-SA-4.0", "CC0-1.0")


def read(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected a regular file for {path.name}")
    return path.read_bytes()


def manifest(groups):
    """The service worker only caches exact URLs with their per-file integrity metadata."""
    items = {}
    for group, files in groups.items():
        for name, data in sorted(files.items()):
            if name in items or not data:
                raise ValueError(f"Duplicate or empty asset: {name}")
            digest = base64.b64encode(hashlib.sha256(data).digest()).decode("ascii")
            items[name] = {"group": group, "size": len(data), "integrity": "sha256-" + digest}
    return items


def assemble(bindings):
    """Use a fixed inventory. Never pick up unrelated local test files or old generated code."""
    shell = {name: read(HERE / "web" / name) for name in SHELL}
    # Leave JSON imports out of the static distribution so older offline browsers can start.
    choices = json.loads(read(HERE / "web" / "options.json"))
    shell["options.mjs"] = f"export default {json.dumps(choices, indent=4)};\n".encode()
    official = json.loads(read(HERE / "official.json"))
    encoded = json.dumps(official, ensure_ascii=False, indent=4)
    shell["official.mjs"] = f"export const official = {encoded};\n".encode()
    converter = {name: read(HERE / "web" / name) for name in CONVERTER}
    messages = json.loads(read(HERE / "diagnostics.zh-CN.json"))
    encoded = json.dumps(messages, ensure_ascii=False, indent=4)
    converter["messages.mjs"] = f"export const explanations = {encoded};\n".encode()
    converter["model.mjs"] = read(ROOT / "crates" / "wasm" / "examples" / "worker" / "model.mjs")
    player = {"pkg/" + name: bindings.files[name] for name in WASM}
    for name in ("worker.mjs", "archives.mjs"):
        player[name] = read(HERE / "web" / name)
    notices = {"THIRD-PARTY-NOTICES.txt": bindings.notices.encode()}
    for license_id in LICENSES:
        name = f"LICENSES/{license_id}.txt"
        notices[name] = read(ROOT / name)
    samples = ROOT / "assets" / "songs" / "unary"
    for name in ("cover.png", "README.md"):
        shell["samples/" + name] = read(samples / name)
    songs = {"samples/" + name: read(samples / name) for name in ("Unary.adx", "Unary.pez")}
    groups = {"shell": shell, "player": player, "converter": converter, "notices": notices, "samples": songs}
    assets = manifest(groups)
    script = read(HERE / "service-worker.js").decode("utf-8")
    if script.count("__URG_ASSETS__") != 1:
        raise ValueError("Expected one service worker asset manifest")
    program = script.replace("__URG_ASSETS__", json.dumps(assets, sort_keys=True, indent=4))
    files = {name: data for group in groups.values() for name, data in group.items()}
    files["sw.js"] = program.encode()
    return files, assets


def publish(destination, files):
    """Finish staging first, and never merge into an existing directory."""
    if destination.exists() or destination.is_symlink():
        raise FileExistsError("Choose a new output directory with --output")
    destination.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as directory:
        stage = Path(directory) / "site"
        for name, data in files.items():
            path = stage / name
            path.parent.mkdir(exist_ok=True, parents=True)
            with path.open("xb") as output:
                output.write(data)
        if destination.exists() or destination.is_symlink():
            raise FileExistsError("Output directory created by another process")
        stage.rename(destination)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", default=ROOT / "dist" / "player", type=Path, help="new output directory")
    args = parser.parse_args()
    if args.output.exists() or args.output.is_symlink():
        parser.error("directory exists, choose a new location with --output")
    bindings = web_bindings.build("urg-client")
    files, assets = assemble(bindings)
    publish(args.output, files)
    print("URG browser player", bindings.package["version"])
    for group in sorted({item["group"] for item in assets.values()}):
        size = sum(item["size"] for item in assets.values() if item["group"] == group)
        print(f"{group}: {size:,} bytes")
    print(f"Built {len(files)} files in {args.output}")


if __name__ == "__main__":
    main()
