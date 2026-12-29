"""Build the local chart converter as a single HTML document, without a package manager for the front end."""

import argparse
from base64 import b64encode
import gzip
from hashlib import sha256
import json
from pathlib import Path
import re
import sys

from samples import HERE, samples

ROOT = HERE.parents[3]
sys.path.insert(0, str(HERE.parents[1] / "release"))
import web_bindings

SCRIPTS = {"app", "client", "convert", "messages", "model", "player", "report", "worker"}
IMPORT = re.compile(r'^(import [^;\n]+ from ")\./([a-z_./]+)(";)$', re.MULTILINE)
WORKER_IMPORT = re.compile(r'^( +import\(")\./([a-z_./]+)("\),)$', re.MULTILINE)


def encoded(data):
    return b64encode(data).decode("ascii")


def replace_once(source, marker, value):
    if source.count(marker) != 1:
        raise ValueError(f"Expected exactly one {marker!r}")
    return source.replace(marker, value)


def inline_modules(entry, sources):
    """Resolve only this example's declared local imports. Unknown modules and import syntax stop the build."""
    built = {}

    def resolve(name, stack):
        if name not in sources or name in stack:
            raise ValueError(f"Unknown or cyclic module: {name}")
        if name not in built:
            def link(match):
                module = resolve(match[2], stack + [name])
                return match[1] + "data:text/javascript;base64," + encoded(module.encode()) + match[3]

            text = sources[name]
            # wasm-bindgen copies Rust documentation such as "batch import (D181)" into JSDoc.
            code = re.sub(r"^[ \t]*(?://|/\*|\*).*", "", text, flags=re.MULTILINE)
            count = len(re.findall(r"^\s*import\b", code, re.MULTILINE))
            source, resolved = IMPORT.subn(link, text)
            dynamic = 0
            if name == "worker.mjs":
                source, dynamic = WORKER_IMPORT.subn(link, source)
            if count != resolved + dynamic or len(re.findall(r"\bimport\s*\(", code)) != dynamic:
                raise ValueError(f"Unexpected import in {name}")
            built[name] = source
        return built[name]

    return resolve(entry, [])


def content_hash(text):
    return "'sha256-" + encoded(sha256(text.encode()).digest()) + "'"


def data_block(name, text):
    if "</script" in text.lower():
        raise ValueError(f"Unexpected HTML in {name}")
    return f'<script type="text/plain" id="{name}">{text}</script>'


def assemble(bindings, wasm, notices):
    if not wasm.startswith(b"\x00asm\x01\x00\x00\x00"):
        raise ValueError("Expected a WebAssembly module")
    sources = {f"{name}.mjs": (HERE / f"{name}.mjs").read_text(encoding="utf-8") for name in SCRIPTS}
    sources["pkg/urg_wasm.js"] = bindings
    sources["pkg/explanations.mjs"] = web_bindings.diagnostic_module()
    compressed = encoded(gzip.compress(wasm, compresslevel=9, mtime=0))
    sources["worker.mjs"] = replace_once(sources["worker.mjs"], 'const compressedWasm = "";',
                                         f'const compressedWasm = "{compressed}";')
    app = inline_modules("app.mjs", sources)
    worker = inline_modules("worker.mjs", sources)
    css = (HERE / "style.css").read_text(encoding="utf-8")
    if "</script" in app.lower() or "</style" in css.lower():
        raise ValueError("Unexpected HTML in script or style")
    policy = (
        "default-src 'none'; base-uri 'none'; form-action 'none'; connect-src 'none'; "
        f"script-src {content_hash(app)} 'wasm-unsafe-eval' data:; style-src {content_hash(css)}; "
        "worker-src blob:; img-src blob: data:; media-src blob:"
    )
    page = (HERE / "index.html").read_text(encoding="utf-8")
    rules = f'<meta http-equiv="Content-Security-Policy" content="{policy}">'
    page = replace_once(page, '<meta charset="utf-8">', '<meta charset="utf-8">\n    ' + rules)
    page = replace_once(page, '<link rel="stylesheet" href="./style.css">', f"<style>{css}</style>")
    parts = [
        data_block("workerSource", worker),
        data_block("sampleData", samples()),
        data_block("licenseText", json.dumps(notices, ensure_ascii=False).replace("<", "\\u003c")),
        f'<script type="module">{app}</script>',
    ]
    return replace_once(page, '<script type="module" src="./app.mjs"></script>', "\n    ".join(parts))


def licenses(third_party):
    sections = [
        "Universal Rhythm Game · offline converter\nhttps://github.com/urntt/universal-rhythm-game",
        "Code: MIT OR Apache-2.0 · Instructions: CC BY 4.0\n"
        "Samples and calibration media: CC0 1.0 · URG contributors\n"
        "Charts from tests/samples and audio and generated grid from tests/player-checks.\n"
        "The example supplies file names recognized by each chart format.",
    ]
    for name in ["MIT", "Apache-2.0", "CC0-1.0", "CC-BY-4.0"]:
        sections.append((ROOT / "LICENSES" / (name + ".txt")).read_text(encoding="utf-8"))
    sections.append(third_party)
    return "\n\n".join(section.strip() for section in sections) + "\n"


def build():
    output = web_bindings.build()
    files = output.files
    return assemble(files["urg_wasm.js"].decode(), files["urg_wasm_bg.wasm"], licenses(output.notices)).encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New .html file")
    destination = parser.parse_args().output
    if destination.suffix.lower() != ".html" or destination.exists():
        parser.error("Choose a new .html file")
    content = build()
    with destination.open("xb") as stream:
        stream.write(content)
    print(f"{sha256(content).hexdigest()}  {destination.name}")


if __name__ == "__main__":
    main()
