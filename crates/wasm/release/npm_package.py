"""Build a local npm-compatible tarball of the WebAssembly library without publishing anything."""

import argparse
import gzip
from hashlib import sha256
import io
import json
from pathlib import Path
import tarfile

from web_bindings import BINDINGS, HERE, ROOT, build


def manifest(package):
    """Use the Rust package's version and identity. Keep the preview private and free of install scripts."""
    return {
        **{key: package[key] for key in ("name", "version", "description", "license", "repository")},
        "private": True,
        "type": "module",
        "main": "./urg_wasm.js",
        "types": "./urg_wasm.d.ts",
        "exports": {
            ".": {"types": "./urg_wasm.d.ts", "import": "./urg_wasm.js"},
            "./node": {"types": "./node.d.ts", "import": "./node.js"},
            "./urg_wasm_bg.wasm": "./urg_wasm_bg.wasm",
            "./package.json": "./package.json",
        },
    }


def files(output):
    package = json.dumps(manifest(output.package), ensure_ascii=False, indent=4) + "\n"
    contents = {
        "package.json": package.encode(),
        "THIRD-PARTY-NOTICES.txt": output.notices.encode(),
        **{name: output.files[name] for name in BINDINGS},
    }
    for name, source in {
        "README.md": HERE / "README.md",
        "node.js": HERE / "node.js",
        "node.d.ts": HERE / "node.d.ts",
        "LICENSE-MIT.txt": ROOT / "LICENSES" / "MIT.txt",
        "LICENSE-APACHE.txt": ROOT / "LICENSES" / "Apache-2.0.txt",
        "LICENSE-DOCS.txt": ROOT / "LICENSES" / "CC-BY-4.0.txt",
    }.items():
        if source.is_symlink() or not source.is_file():
            raise ValueError(f"Expected a regular file for {name}")
        contents[name] = source.read_bytes()
    if not all(contents.values()):
        raise ValueError("Empty file in the WebAssembly package")
    return contents


def verify(data, contents):
    """Check the npm layout, regular files and the exact bytes without extracting files to disk."""
    pending = {f"package/{name}": body for name, body in contents.items()}
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for entry in archive:
            expected = pending.pop(entry.name, None)
            if expected is None or not entry.isfile() or entry.mode != 0o644:
                raise ValueError(f"Unexpected npm entry, type or mode: {entry.name}")
            if entry.size != len(expected) or archive.extractfile(entry).read() != expected:
                raise ValueError(f"Changed npm entry: {entry.name}")
    if pending:
        raise ValueError(f"Missing npm entries: {', '.join(pending)}")


def pack(output):
    contents = files(output)
    stream = io.BytesIO()
    with gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            for name, body in sorted(contents.items()):
                entry = tarfile.TarInfo(f"package/{name}")
                entry.mode = 0o644
                entry.size = len(body)
                archive.addfile(entry, io.BytesIO(body))
    data = stream.getvalue()
    verify(data, contents)
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New .tgz file")
    destination = parser.parse_args().output
    if destination.suffix.lower() != ".tgz" or destination.exists() or destination.is_symlink():
        parser.error("Choose a new .tgz file")
    if not destination.parent.is_dir():
        parser.error("Choose an existing output directory")
    data = pack(build())
    with destination.open("xb") as stream:
        stream.write(data)
    print(f"{sha256(data).hexdigest()}  {destination.name}")


if __name__ == "__main__":
    main()
