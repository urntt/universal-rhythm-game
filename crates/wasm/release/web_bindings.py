"""Generate the browser bindings and license inventory once for each WebAssembly distribution format."""

from html.parser import HTMLParser
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from typing import NamedTuple


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from release_paths import build_env, check_paths, release_paths


TARGET = "wasm32-unknown-unknown"
BINDINGS = ("urg_wasm.js", "urg_wasm.d.ts", "urg_wasm_bg.wasm", "urg_wasm_bg.wasm.d.ts")


class Bindings(NamedTuple):
    """Only carry public package metadata, generated files and the notices used for distribution."""

    package: dict
    files: dict
    notices: str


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


def third_party_notices(report, library):
    sections = []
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


def read_bindings(directory, expected=BINDINGS):
    """Reject incomplete output or new dependencies on modules that would be left out of the package."""
    if {path.name for path in directory.iterdir()} != set(expected):
        raise ValueError("Unexpected set of wasm-bindgen outputs")
    files = {}
    for name in expected:
        path = directory / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Expected a regular file for {name}")
        data = path.read_bytes()
        if name.endswith(".wasm"):
            if not data.startswith(b"\x00asm\x01\x00\x00\x00"):
                raise ValueError("Expected a WebAssembly module")
        elif not data.decode("utf-8").strip():
            raise ValueError(f"Empty bindings for {name}")
        files[name] = data
    return files


def build(package_name="urg-wasm"):
    """Build the public SDK or the player's smaller set of host bindings."""
    if package_name not in ("urg-wasm", "urg-client"):
        raise ValueError("Unknown WebAssembly distribution")
    stem = package_name.replace("-", "_")
    expected = tuple(name.replace("urg_wasm", stem) for name in BINDINGS)
    sysroot = Path(capture("rustc", "--print", "sysroot"))
    metadata = json.loads(capture("cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"))
    target = Path(metadata["target_directory"])
    crate = next(item for item in metadata["packages"] if item["name"] == package_name)
    manifest = Path(crate["manifest_path"]).relative_to(ROOT)
    package = {key: crate[key] for key in ("name", "version", "description", "license", "repository")}
    paths = release_paths(ROOT, sysroot, target)
    env = build_env(paths)
    module = target / TARGET / "wasm-release" / (stem + ".wasm")
    run("cargo", "build", "-p", package_name, "--locked", "--target", TARGET, "--profile", "wasm-release", env=env)
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        run("wasm-bindgen", "--target", "web", "--out-dir", folder, str(module))
        files = read_bindings(tmp, expected)
        inventory = tmp / "licenses.json"
        run("cargo", "about", "generate", "--config", "about.toml", "--manifest-path", str(manifest),
            "--target", TARGET, "--locked", "--offline", "--format", "json", "--output-file", str(inventory))
        report = json.loads(inventory.read_bytes())
        library = sysroot / "share" / "doc" / "rust" / "COPYRIGHT-library.html"
        notices = third_party_notices(report, library.read_text(encoding="utf-8"))
        check_paths(paths, *files.values(), notices.encode(), json.dumps(package).encode())
        return Bindings(package, files, notices)
