"""Build the independent Rust libraries from local .crate files, without contacting a registry."""

import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def unpack(archive, root):
    """Copy only regular files from the expected package directory into an empty consumer project."""
    with tarfile.open(archive, "r:gz") as source:
        for item in source:
            parts = item.name.split("/")
            if (not item.isfile() or parts[0] != archive.stem or len(parts) < 2
                    or any(part in ("", ".", "..") or "\\" in part or ":" in part for part in parts)):
                raise ValueError(f"Unexpected Rust package entry: {item.name}")
            target = root.joinpath(*parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as output:
                shutil.copyfileobj(source.extractfile(item), output)


def check():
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
        for name, version in sorted(libraries.items()):
            package = f"{name}-{version}"
            unpack(tmp / "build" / "package" / f"{package}.crate", tmp / "packages")
            manifest.append(f'{name} = "={version}"')
            patches.append(f'{name} = {{ path = "../packages/{package}" }}')
        (consumer / "Cargo.toml").write_text("\n".join(manifest + patches) + "\n", encoding="utf-8")
        shutil.copyfile(ROOT / "Cargo.lock", consumer / "Cargo.lock")
        (consumer / "src").mkdir()
        shutil.copyfile(ROOT / "tools" / "rust_consumer.rs", consumer / "src" / "main.rs")
        subprocess.run(["cargo", "run", "--offline", "--quiet"], cwd=consumer, check=True)
        print(f"Checked {len(libraries)} packaged Rust libraries in an offline consumer")


if __name__ == "__main__":
    check()
