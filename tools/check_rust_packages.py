"""Build the independent Rust libraries from local .crate files, without contacting a registry."""

import argparse
import gzip
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def unpack(archive, root, prefix=None):
    """Copy only regular files from the expected package directory into an empty consumer project."""
    prefix = prefix or archive.stem
    files = []
    with tarfile.open(archive, "r:gz") as source:
        for item in source:
            parts = item.name.split("/")
            if (not item.isfile() or parts[0] != prefix or len(parts) < 2
                    or any(part in ("", ".", "..") or "\\" in part or ":" in part for part in parts)):
                raise ValueError(f"Unexpected Rust package entry: {item.name}")
            target = root.joinpath(*parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as output:
                shutil.copyfileobj(source.extractfile(item), output)
            files.append(target)
    return files


def bundle(archive, root, files):
    """Only include named sources. Never walk a consumer's target directory or the Cargo cache."""
    with archive.open("xb") as out, gzip.GzipFile(filename="", fileobj=out, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as target:
            for path in sorted(files, key=lambda file: file.relative_to(root).as_posix()):
                if path.is_symlink() or not path.is_file():
                    raise ValueError(f"Expected a regular file: {path.name}")
                entry = tarfile.TarInfo("urg-rust/" + path.relative_to(root).as_posix())
                entry.mode = 0o644
                entry.size = path.stat().st_size
                with path.open("rb") as source:
                    target.addfile(entry, source)


def check(output=None):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--offline", "--locked", "--format-version", "1", "--no-deps",
    ], cwd=ROOT))
    libraries = {
        item["name"]: item["version"] for item in metadata["packages"]
        if Path(item["manifest_path"]).is_relative_to(ROOT / "crates")
    }
    if not libraries:
        raise ValueError("No Rust libraries found")
    with tempfile.TemporaryDirectory(prefix="urg-rust-consumer-") as folder:
        tmp = Path(folder)
        # Cargo cannot generate individual registry lockfiles before sibling packages are published.
        # Resolve the normalized manifests together below, with every URG dependency supplied locally.
        subprocess.run([
            "cargo", "package", "--workspace", "--exclude", "urg-tests", "--exclude", "urg-cli",
            "--no-verify", "--exclude-lockfile", "--offline", "--locked", "--target-dir", str(tmp / "build"),
        ], cwd=ROOT, check=True)
        consumer = tmp / "consumer"
        consumer.mkdir()
        manifest = ['[package]', 'name = "check-urg"', 'version = "0.0.0"', 'edition = "2024"', 'publish = false']
        manifest.append("[dependencies]")
        patches = ["[patch.crates-io]"]
        files = []
        for name, version in sorted(libraries.items()):
            package = f"{name}-{version}"
            files.extend(unpack(tmp / "build" / "package" / f"{package}.crate", tmp / "packages"))
            manifest.append(f'{name} = "={version}"')
            patches.append(f'{name} = {{ path = "../packages/{package}" }}')
        (consumer / "Cargo.toml").write_bytes(("\n".join(manifest + patches) + "\n").encode())
        shutil.copyfile(ROOT / "Cargo.lock", consumer / "Cargo.lock")
        (consumer / "src").mkdir()
        shutil.copyfile(ROOT / "tools" / "rust_consumer.rs", consumer / "src" / "main.rs")
        # Resolve the smaller consumer lockfile before distributing it. Test exactly what a reader extracts.
        subprocess.run(["cargo", "metadata", "--offline", "--format-version", "1"], cwd=consumer,
                       check=True, stdout=subprocess.DEVNULL)
        files.extend([consumer / "Cargo.toml", consumer / "Cargo.lock", consumer / "src" / "main.rs"])
        for license_name in ("MIT", "Apache-2.0", "CC-BY-4.0", "CC0-1.0"):
            files.append(shutil.copyfile(ROOT / "LICENSES" / f"{license_name}.txt", tmp / f"{license_name}.txt"))
        files.append(shutil.copyfile(ROOT / "tools" / "rust_bundle.md", tmp / "README.md"))
        archive = tmp / "urg-rust.tar.gz"
        bundle(archive, tmp, files)
        unpack(archive, tmp / "check", "urg-rust")
        subprocess.run(["cargo", "run", "--locked", "--offline", "--quiet"],
                       cwd=tmp / "check" / "urg-rust" / "consumer", check=True)
        if output is not None:
            with archive.open("rb") as source, output.open("xb") as destination:
                shutil.copyfileobj(source, destination)
        print(f"Checked {len(libraries)} packaged Rust libraries in an offline consumer")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, help="Save the checked .tar.gz to a new file")
    check(parser.parse_args().bundle)
