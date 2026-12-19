"""Build the local chart converter as a single HTML document, without a package manager for the front end."""

import argparse
from base64 import b64encode
import gzip
from hashlib import sha256
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from samples import HERE, samples

ROOT = HERE.parents[3]
TARGET = "wasm32-unknown-unknown"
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


class LicenseText(HTMLParser):
    """Retain the Rust standard library's notices as plain text, including link destinations."""

    def __init__(self):
        super().__init__()
        self.parts = []
        self.link = None

    def handle_starttag(self, tag, attrs):
        if tag == "a":
            self.link = dict(attrs).get("href", "")

    def handle_endtag(self, tag):
        if tag == "a" and self.link and not self.link.startswith("#"):
            self.parts.append(f" ({self.link})")
            self.link = None
        elif tag in ("br", "li", "p", "h1", "h2", "h3", "div", "tr", "pre"):
            self.parts.append("\n")

    def handle_data(self, data):
        self.parts.append(data)


def licenses(report, library):
    sections = [
        "Universal Rhythm Game · offline converter\nhttps://github.com/urntt/universal-rhythm-game",
        "Code: MIT OR Apache-2.0 · Instructions: CC BY 4.0\n"
        "Samples and calibration media: CC0 1.0 · URG contributors\n"
        "Charts from tests/samples and audio and generated grid from tests/player-checks.\n"
        "The example supplies file names recognized by each chart format.",
    ]
    for name in ["MIT", "Apache-2.0", "CC0-1.0", "CC-BY-4.0"]:
        sections.append((ROOT / "LICENSES" / (name + ".txt")).read_text(encoding="utf-8"))
    plain = LicenseText()
    plain.feed(library)
    plain.close()
    if not "".join(plain.parts).strip():
        raise ValueError("Missing Rust library notices")
    sections.append("".join(plain.parts))
    sections.append("Third-party Rust dependencies")

    def package(item):
        return item["name"] + " " + item["version"]

    expected = {package(item["package"]) for item in report["crates"]}
    covered = set()
    blocks = []
    for license_info in report["licenses"]:
        names = sorted({package(item["crate"]) for item in license_info["used_by"]})
        license_text = license_info["text"].strip()
        if not names or not license_text:
            raise ValueError("Incomplete third-party license entry")
        covered.update(names)
        blocks.append(license_info["id"] + "\n" + ", ".join(names) + "\n\n" + license_text)
    if not covered or covered != expected:
        raise ValueError("Third-party license list does not match the dependency list")
    sections.extend(sorted(blocks))
    return "\n\n".join(section.strip() for section in sections) + "\n"


def capture(*command):
    return subprocess.check_output(command, cwd=ROOT).decode("utf-8").strip()


def run(*command, env=None):
    subprocess.run(command, cwd=ROOT, env=env, check=True)


def build_env(paths):
    env = os.environ.copy()
    encoded_flags = env.get("CARGO_ENCODED_RUSTFLAGS")
    flags = encoded_flags.split("\x1f") if encoded_flags else env.get("RUSTFLAGS", "").split()
    for path, alias in paths:
        if path.parent != path:
            flags.append(f"--remap-path-prefix={path}={alias}")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return env


def check_paths(paths, *assets):
    # Inspect before compression and base64 encoding. Never patch the generated program.
    for path, alias in paths:
        if path.parent == path:
            continue
        for spelling in (str(path), path.as_posix(), str(path).replace("\\", "\\\\")):
            if any(spelling.encode() in asset for asset in assets):
                raise ValueError(f"Local path remains in the build ({alias}). Check Rust's path mappings.")


def build():
    home = Path.home()
    cargo_home = Path(os.environ.get("CARGO_HOME", home / ".cargo")).resolve()
    sysroot = Path(capture("rustc", "--print", "sysroot"))
    paths = [(home, "/home/builder"), (ROOT, "/workspace"), (cargo_home, "/cargo"), (sysroot, "/rust")]
    env = build_env(paths)
    metadata = json.loads(capture("cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"))
    module = Path(metadata["target_directory"]) / TARGET / "wasm-release" / "urg_wasm.wasm"
    run("cargo", "build", "-p", "urg-wasm", "--locked", "--target", TARGET, "--profile", "wasm-release", env=env)
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        run("wasm-bindgen", "--target", "web", "--out-dir", folder, str(module))
        binding = (tmp / "urg_wasm.js").read_text(encoding="utf-8")
        wasm = (tmp / "urg_wasm_bg.wasm").read_bytes()
        inventory = tmp / "licenses.json"
        run("cargo", "about", "generate", "--config", "about.toml", "--manifest-path", "crates/wasm/Cargo.toml",
            "--target", TARGET, "--locked", "--offline", "--format", "json", "--output-file", str(inventory))
        report = json.loads(inventory.read_bytes())
        library = sysroot / "share" / "doc" / "rust" / "COPYRIGHT-library.html"
        notices = licenses(report, library.read_text(encoding="utf-8"))
        check_paths(paths, wasm, binding.encode(), notices.encode())
        return assemble(binding, wasm, notices).encode()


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
