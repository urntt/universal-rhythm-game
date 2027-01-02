"""Generate the browser bindings and license inventory once for each WebAssembly distribution format."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
from typing import NamedTuple


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from release_notices import player_license_config, player_notices, third_party_notices
from release_paths import build_env, check_paths, release_paths


TARGET = "wasm32-unknown-unknown"
BINDINGS = ("urg_wasm.js", "urg_wasm.d.ts", "urg_wasm_bg.wasm", "urg_wasm_bg.wasm.d.ts")


class Bindings(NamedTuple):
    """Only carry public package metadata, generated files and the notices used for distribution."""

    package: dict
    files: dict
    notices: str


def diagnostic_module():
    """Share the desktop catalog with both browser distributions without fetching JSON at runtime."""
    messages = json.loads((ROOT / "assets" / "i18n" / "diagnostics.zh-CN.json").read_bytes())
    encoded = json.dumps(messages, ensure_ascii=False, indent=4)
    return f"export const explanations = {encoded};\n"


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


def license_config(package_name, folder):
    base = ROOT / "about.toml"
    if package_name != "urg-client":
        return base
    path = folder / "web-player.toml"
    path.write_bytes(player_license_config(base.read_text(encoding="utf-8")).encode("utf-8"))
    return path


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
        config = license_config(package_name, tmp)
        run("cargo", "about", "generate", "--config", str(config), "--manifest-path", str(manifest),
            "--target", TARGET, "--locked", "--offline", "--format", "json", "--output-file", str(inventory))
        report = json.loads(inventory.read_bytes())
        library = sysroot / "share" / "doc" / "rust" / "COPYRIGHT-library.html"
        render = player_notices if package_name == "urg-client" else third_party_notices
        notices = render(report, library.read_text(encoding="utf-8"))
        check_paths(paths, *files.values(), notices.encode(), json.dumps(package).encode())
        return Bindings(package, files, notices)
