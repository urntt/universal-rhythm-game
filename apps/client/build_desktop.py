"""Build and check one offline desktop archive for the native Rust host. Never publishes a release."""

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import plistlib
import re
import struct
import subprocess
import sys
import tempfile
import zlib

from release_files import HERE, ROOT, SAMPLES, font_notice, notices, read

sys.path.insert(0, str(ROOT / "tools"))
from release_archive import digest, verify, write_archive
from release_notices import player_license_config, player_notices
from release_paths import build_env, check_paths, release_paths


HOSTS = {"pc-windows-msvc": "windows", "apple-darwin": "macos", "unknown-linux-gnu": "linux"}
APP = "Universal Rhythm Game.app/Contents"
# In addition to the common Vorbis libraries, allow only the named desktop dependencies.
EXTRA = {
    "CC0-1.0": ("hexf-parse",),
    "MPL-2.0": (
        "option-ext", "symphonia-bundle-flac", "symphonia-bundle-mp3", "symphonia-codec-aac",
        "symphonia-codec-adpcm", "symphonia-codec-alac", "symphonia-codec-pcm",
        "symphonia-format-caf", "symphonia-format-isomp4", "symphonia-format-mkv",
        "symphonia-format-riff",
    ),
}
PLATFORM = {
    "windows": {"BSL-1.0": ("clipboard-win", "error-code")},
    "linux": {"BSD-2-Clause": ("arrayref",)},
}


@dataclass(frozen=True)
class Layout:
    target: str
    version: str

    def __post_init__(self):
        if self.arch not in ("x86_64", "aarch64") or self.target.partition("-")[2] not in HOSTS:
            raise ValueError("Unrecognized desktop host")
        if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?", self.version):
            raise ValueError("Unexpected player version")

    @property
    def arch(self):
        return self.target.partition("-")[0]

    @property
    def os(self):
        return HOSTS[self.target.partition("-")[2]]

    @property
    def name(self):
        return f"urg-player-{self.version}-{self.target}"

    @property
    def archive(self):
        return self.name + (".zip" if self.os == "windows" else ".tar.gz")

    @property
    def program(self):
        return "urg-player.exe" if self.os == "windows" else "urg-player"

    @property
    def binary(self):
        return f"{APP}/MacOS/{self.program}" if self.os == "macos" else self.program

    def info_plist(self):
        version = self.version.partition("-")[0]
        info = plistlib.loads(read(ROOT / "platforms/macos/Info.plist"))
        info.update(CFBundleExecutable=self.program, CFBundleShortVersionString=version, CFBundleVersion=version)
        return plistlib.dumps(info)


def license_config(layout):
    base = read(ROOT / "about.toml").decode("utf-8")
    return player_license_config(base, EXTRA, PLATFORM.get(layout.os, {}))


def inventory(layout, sysroot, folder):
    config = folder / "desktop.toml"
    config.write_bytes(license_config(layout).encode("utf-8"))
    output = folder / "licenses.json"
    subprocess.run([
        "cargo", "about", "generate", "--manifest-path", "apps/client/Cargo.toml",
        "--config", config, "--features", "desktop", "--target", layout.target, "--locked", "--offline",
        "--format", "json", "--output-file", output,
    ], check=True, cwd=ROOT)
    report = json.loads(read(output))
    library = read(sysroot / "share/doc/rust/COPYRIGHT-library.html").decode("utf-8")
    packages = report["crates"]
    names = {row["package"]["name"] for row in packages}
    if not {"wgpu", "winit", "cpal", "symphonia", "libsqlite3-sys"} <= names:
        raise ValueError("Desktop dependency inventory is incomplete")
    return player_notices(report, library)


def credits():
    source = read(SAMPLES / "README.md").decode("utf-8")
    parts = ["# Unary"]
    for heading in ("### 署名与授权", "### Credits and licensing"):
        if source.count(heading) != 1:
            raise ValueError("Missing or ambiguous Unary credits")
        parts.extend((heading, source.split(heading, 1)[1].split("\n## ", 1)[0].strip()))
    return ("\n\n".join(parts) + "\n").encode("utf-8")


def inputs(layout, program, third_party, sources):
    files = {
        layout.binary: read(program),
        "README.txt": read(HERE / "release/README.txt"),
    }
    resources = notices(third_party)
    resources.update(font_notice())
    resources["SOURCES.txt"] = sources.encode("utf-8")
    resources["Unary/CREDITS.md"] = credits()
    resources["Unary/cover.png"] = read(SAMPLES / "cover.png")
    prefix = ""
    if layout.os == "macos":
        files[f"{APP}/Info.plist"] = layout.info_plist()
        prefix = f"{APP}/Resources/"
    files.update({prefix + name: data for name, data in resources.items()})
    if not all(files.values()):
        raise ValueError("Empty distribution input")
    return files



def materialize_app(layout, files, root):
    """Write our fixed application inventory. No archive member names are used as paths."""
    app = root / Path(APP).parent
    for name, data in files.items():
        if name.startswith(f"{APP}/"):
            path = root / name
            path.parent.mkdir(exist_ok=True, parents=True)
            with path.open("xb") as handle:
                handle.write(data)
            path.chmod(0o755 if name == layout.binary else 0o644)
    return app


def seal_app(layout, files):
    # The linker's ad hoc signature covers only the binary. Bind the bundle metadata and resources too,
    # on an isolated copy, without requesting an identity or modifying Cargo's outputs.
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        app = materialize_app(layout, files, root)
        subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", app], check=True)
        signature = f"{APP}/_CodeSignature/CodeResources"
        return {**files, layout.binary: read(root / layout.binary), signature: read(root / signature)}


def installed(layout, files, root):
    binary = root / layout.binary
    if layout.os == "macos":
        app = materialize_app(layout, files, root)
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", app], check=True)
    else:
        binary.write_bytes(files[layout.binary])
        binary.chmod(0o755)
    return binary


def capture(*command, cwd=ROOT, timeout=120):
    return subprocess.check_output(command, cwd=cwd, timeout=timeout).decode("utf-8").strip()


def sources(package, target):
    location = package["repository"]
    if not location.startswith("https://") or package["license"] != "GPL-3.0-or-later":
        raise ValueError("Check the player source URL and license")
    revision = "Local source tree. No clean Git revision verified."
    if (ROOT / ".git").exists() and not capture("git", "status", "--porcelain", "--untracked-files=normal"):
        commit = capture("git", "rev-parse", "HEAD")
        if not re.fullmatch("[0-9a-f]{40,64}", commit):
            raise ValueError("Invalid Git revision")
        revision = f"Source revision: {location}/tree/{commit}"
    return (
        f'Universal Rhythm Game {package["version"]} ({target})\n'
        f'Client: {package["license"]}. Shared URG libraries: MIT OR Apache-2.0.\n'
        f"Project: {location}\n{revision}\n"
        f'Cargo.lock SHA-256: {digest(read(ROOT / "Cargo.lock"))}\n'
        "Build: apps/client/build_desktop.py (release profile, desktop feature)\n"
        "For third-party sources and licenses see THIRD-PARTY-NOTICES.txt.\n"
        "Local verification build. Provide matching source and review distribution terms before sharing.\n"
    )


def check_report(layout, report):
    def positive(value):
        return type(value) is int and value > 0

    if (report["version"], report["os"], report["arch"]) != (layout.version, layout.os, layout.arch):
        raise ValueError("Unexpected desktop executable")
    official = json.loads(read(HERE / "official.json"))
    packages = report["packages"]
    if [item["format"] for item in packages] != [item["card"]["format"] for item in official]:
        raise ValueError("Unexpected official package list")
    for entry, package in zip(official, packages):
        levels = package["levels"]
        if [item["id"] for item in levels] != entry["ids"]:
            raise ValueError("Unexpected difficulty list")
        if not 163 < package["audio_seconds"] < 164:
            raise ValueError("Unexpected Unary audio duration")
        for level in levels:
            views = level["views"]
            if sorted(view["field"] for view in views) != ["lines", "ring"]:
                raise ValueError("Incomplete playfield list")
            if not all(positive(view["combo"]) and positive(view["shapes"]) for view in views):
                raise ValueError("Empty chart preview")
        result = package["export"]
        to = {"adx": "pez", "pez": "adx"}[package["format"]]
        if result["from"] != entry["selected"] or result["to"] != to or not positive(result["judged"]):
            raise ValueError("Unexpected chart export")


def check_snapshot(png):
    """Validate the player's non-interlaced RGBA8 output, including every scanline."""
    width, height = 1280, 800
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    if not png.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError("Missing PNG signature")
    offset = 8
    compressed = bytearray()
    while offset + 12 <= len(png):
        length, kind = struct.unpack_from(">I4s", png, offset)
        end = offset + 8 + length
        if end + 4 > len(png) or zlib.crc32(png[offset + 4:end]) != struct.unpack_from(">I", png, end)[0]:
            raise ValueError("Incomplete PNG chunk or incorrect CRC")
        data = png[offset + 8:end]
        if offset == 8:
            if kind != b"IHDR" or data != header:
                raise ValueError("Expected a 1280 by 800 RGBA PNG")
        elif kind == b"IDAT":
            compressed.extend(data)
        elif kind == b"IEND":
            if length or end + 4 != len(png):
                raise ValueError("Unexpected PNG trailer")
            break
        elif not kind[:1].islower():
            raise ValueError("Unexpected critical PNG chunk")
        offset = end + 4
    else:
        raise ValueError("Missing PNG trailer")

    # Cap decompression at one byte beyond the declared image to detect extra rows.
    stride = 1 + 4 * width
    decoder = zlib.decompressobj()
    try:
        rows = decoder.decompress(compressed, stride * height + 1)
    except zlib.error as error:
        raise ValueError("Invalid PNG compression") from error
    if not decoder.eof or decoder.unused_data or len(rows) != stride * height or max(rows[::stride]) > 4:
        raise ValueError("Invalid PNG scanlines")


def smoke(layout, files, render):
    """Run only the executable read back from the archive we just built and verified."""
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        binary = installed(layout, files, root)
        work = root / "empty"
        work.mkdir()
        if capture(binary, "--version", cwd=work) != f"urg-player {layout.version}":
            raise ValueError("Unexpected desktop player version")
        report = json.loads(capture(binary, "--self-check", cwd=work))
        check_report(layout, report)
        results = {"self-check.json": (json.dumps(report, indent=4, allow_nan=False) + "\n").encode("utf-8")}
        if render:
            for name, args in (
                ("ring.png", ["--demo", "adx", "--view", "ring", "--at", "68.25", "--language", "en"]),
                ("convert.png", ["--demo", "pez", "--convert", "--language", "zh-CN"]),
            ):
                capture(binary, *args, "--snapshot", name, cwd=work)
                png = read(work / name)
                check_snapshot(png)
                results[name] = png
        expected = results.keys() - {"self-check.json"}
        if {path.name for path in work.iterdir()} != expected:
            raise ValueError("Player created unexpected local files")
        return results


def check_destination(output):
    if output.exists() or output.is_symlink():
        raise FileExistsError("Choose a new directory with --output")
    for path in output.parents:
        if path.is_symlink() or getattr(path, "is_junction", lambda: False)():
            raise ValueError("Choose an output directory under a regular directory")


def assemble(layout, output, paths, files, render):
    check_destination(output)
    check_paths(paths, *files.values())
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp) / "package"
        stage.mkdir()
        archive = stage / layout.archive
        write_archive(archive, layout.name, files, layout.binary)
        program = verify(archive, layout.name, files, layout.binary)
        checksum = (digest(read(archive)) + "  " + archive.name + "\n").encode("ascii")
        results = smoke(layout, {**files, layout.binary: program}, render)
        check_paths(paths, *results.values())
        results[archive.name + ".sha256"] = checksum
        for name, data in results.items():
            with (stage / name).open("xb") as handle:
                handle.write(data)
            if read(stage / name) != data:
                raise ValueError(f"Cannot verify {name}")
        check_destination(output)
        stage.rename(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, help="new output directory (default: dist/desktop)")
    parser.add_argument("--render", action="store_true", help="also verify offscreen player and converter snapshots")
    parser.add_argument("--check-licenses", action="store_true", help="only check all six desktop dependency lists")
    args = parser.parse_args()
    if args.check_licenses and (args.output or args.render):
        parser.error("--check-licenses cannot be combined with --render or --output")

    metadata = json.loads(capture("cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"))
    package = next(item for item in metadata["packages"] if item["name"] == "urg-client")
    sysroot = Path(capture("rustc", "--print", "sysroot"))
    target_dir = Path(metadata["target_directory"])
    paths = release_paths(ROOT, sysroot, target_dir)
    if args.check_licenses:
        for suffix in HOSTS:
            for arch in ("x86_64", "aarch64"):
                layout = Layout(f"{arch}-{suffix}", package["version"])
                with tempfile.TemporaryDirectory() as tmp:
                    text = inventory(layout, sysroot, Path(tmp)).encode("utf-8")
                    check_paths(paths, text)
                    print(f"{layout.target}: {len(text):,} bytes of third-party notices")
        return

    target = next(line[6:] for line in capture("rustc", "-vV").splitlines() if line.startswith("host: "))
    layout = Layout(target, package["version"])
    output = (args.output or ROOT / "dist/desktop").absolute()
    check_destination(output)
    with tempfile.TemporaryDirectory() as tmp:
        third_party = inventory(layout, sysroot, Path(tmp))
    source = sources(package, target)
    subprocess.run([
        "cargo", "build", "--release", "--locked", "--offline", "-p", "urg-client",
        "--features", "desktop", "--bin", "urg-player", "--target", target,
    ], check=True, cwd=ROOT, env=build_env(paths))
    program = target_dir / target / "release" / layout.program
    if sources(package, target) != source:
        raise ValueError("Source revision changed during the build")
    files = inputs(layout, program, third_party, source)
    if layout.os == "macos":
        files = seal_app(layout, files)
    assemble(layout, output, paths, files, args.render)
    print(f"Verified {output / layout.archive}")


if __name__ == "__main__":
    main()
