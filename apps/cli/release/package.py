"""Build and verify a CLI release archive without traversing the build or staging directories."""

import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile


RELEASE_DIR = Path(__file__).resolve().parent
ROOT = RELEASE_DIR.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from release_paths import build_env, check_paths, release_paths


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inputs(target_dir, target, binary, licenses):
    paths = {
        binary: target_dir / target / "release" / binary,
        "LICENSE-MIT.txt": ROOT / "LICENSES" / "MIT.txt",
        "LICENSE-APACHE.txt": ROOT / "LICENSES" / "Apache-2.0.txt",
        "README.txt": RELEASE_DIR / "README.txt",
        "THIRD-PARTY-LICENSES.html": licenses,
    }
    files = {}
    for name, path in paths.items():
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"expected a regular file for {name}")
        files[name] = path.read_bytes()
        if not files[name]:
            raise ValueError(f"empty release input: {name}")
    return files


def write_archive(path, name, files, binary):
    # Fixed metadata keeps local paths, timestamps, owners and the runner's umask out of the archive.
    if path.suffix == ".zip":
        with zipfile.ZipFile(path, "w") as archive:
            for member, data in files.items():
                entry = zipfile.ZipInfo(f"{name}/{member}")
                entry.create_system = 3
                entry.external_attr = (stat.S_IFREG | (0o755 if member == binary else 0o644)) << 16
                archive.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)
    else:
        with path.open("wb") as file, gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w") as archive:
                for member, data in files.items():
                    entry = tarfile.TarInfo(f"{name}/{member}")
                    entry.size = len(data)
                    entry.mode = 0o755 if member == binary else 0o644
                    archive.addfile(entry, io.BytesIO(data))


def verify(path, name, files, binary):
    """Require each original file to occur exactly once, with its original bytes, without extracting it."""
    remaining = {f"{name}/{member}": data for member, data in files.items()}

    def permissions(member):
        return 0o755 if member == f"{name}/{binary}" else 0o644

    def check(member, size, read):
        expected = remaining.pop(member, None)
        if expected is None or size != len(expected) or read() != expected:
            raise ValueError(f"unexpected, duplicate or changed release entry: {member}")

    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            for entry in archive.infolist():
                if entry.is_dir() or not stat.S_ISREG(entry.external_attr >> 16):
                    raise ValueError(f"not a regular file: {entry.filename}")
                if entry.create_system != 3 or stat.S_IMODE(entry.external_attr >> 16) != permissions(entry.filename):
                    raise ValueError(f"incorrect permissions: {entry.filename}")
                check(entry.filename, entry.file_size, lambda: archive.read(entry))
    else:
        with tarfile.open(path, "r:gz") as archive:
            for entry in archive:
                if not entry.isfile() or entry.mode != permissions(entry.name):
                    raise ValueError(f"incorrect file type or permissions: {entry.name}")
                check(entry.name, entry.size, lambda: archive.extractfile(entry).read())
    if remaining:
        raise ValueError(f"missing release files: {', '.join(remaining)}")


def publish(path, name, files, binary):
    """Verify both outputs before publishing, and roll back the sidecar on an archive replacement error."""
    for output in (path, path.with_name(path.name + ".sha256")):
        if output.is_symlink() or (output.exists() and not output.is_file()):
            raise ValueError(f"expected a regular output file: {output.name}")
    with tempfile.TemporaryDirectory(dir=path.parent) as folder:
        archive = Path(folder) / path.name
        write_archive(archive, name, files, binary)
        verify(archive, name, files, binary)
        checksum = archive.with_name(archive.name + ".sha256")
        checksum.write_bytes(f"{digest(files[binary])}  {name}/{binary}\n".encode())
        # Replacing two paths cannot be atomic. Stage the smaller checksum first so a locked sidecar leaves
        # the archive untouched and only the checksum needs a backup when replacing the archive fails.
        sidecar = path.parent / checksum.name
        previous = Path(folder) / "previous.sha256"
        if sidecar.exists():
            shutil.copy2(sidecar, previous)
        checksum.replace(sidecar)
        try:
            archive.replace(path)
        except OSError:
            try:
                if previous.exists():
                    previous.replace(sidecar)
                else:
                    sidecar.unlink()
            except OSError as error:
                raise RuntimeError("archive unchanged, checksum rollback failed; rebuild both files") from error
            raise


def build(target):
    if not re.fullmatch(r"[a-z0-9_]+(?:-[a-z0-9_]+){2,}", target):
        raise ValueError("invalid Rust target")
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"], cwd=ROOT,
    ))
    version = next(pkg["version"] for pkg in metadata["packages"] if pkg["name"] == "urg-cli")
    name = f"urg-{version}-{target}"
    binary, suffix = ("urg.exe", ".zip") if "-windows-" in target else ("urg", ".tar.gz")
    dist = ROOT / "dist"
    if dist.is_symlink():
        raise ValueError("dist must be a local directory")
    target_dir = Path(metadata["target_directory"])
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], cwd=ROOT).decode("utf-8").strip())
    paths = release_paths(ROOT, sysroot, target_dir)
    subprocess.run([
        "cargo", "build", "--release", "--locked", "-p", "urg-cli", "--target", target,
    ], cwd=ROOT, check=True, env=build_env(paths))
    dist.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist) as folder:
        licenses = Path(folder) / "THIRD-PARTY-LICENSES.html"
        subprocess.run([
            "cargo", "about", "generate", "--config", "about.toml", "--manifest-path", "apps/cli/Cargo.toml",
            "--target", target, "--locked", "--output-file", str(licenses), "apps/cli/release/about.hbs",
        ], cwd=ROOT, check=True)
        files = inputs(target_dir, target, binary, licenses)
        # A failed Mach-O strip can leave object paths even after rustc remapped every Rust source.
        # Only give this hint for the binary. A path in a notice needs a different fix.
        try:
            check_paths(paths, files[binary])
        except ValueError as error:
            if target.endswith("-apple-darwin"):
                raise ValueError(
                    f"{error} Check for rust-objcopy warnings. If libLLVM is missing, install "
                    "llvm-tools-preview for the build toolchain and rebuild in a fresh target directory."
                ) from error
            raise
        check_paths(paths, *(data for name, data in files.items() if name != binary))
    path = dist / (name + suffix)
    publish(path, name, files, binary)
    return path.relative_to(ROOT).as_posix()


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: package.py <target>")
    output = build(sys.argv[1])
    print(f"Verified {output}")
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
            print(f"archive={output}", file=stream)
