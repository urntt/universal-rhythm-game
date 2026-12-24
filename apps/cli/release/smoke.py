"""Run the packaged CLI on its native runner, using only artifacts built by this workflow."""

import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import zipfile

from package import ROOT, digest


def read_program(archive):
    """Verify the sidecar against the archived bytes. Do not extract any archive paths."""
    if archive.suffix == ".zip":
        name = archive.stem
        member = f"{name}/urg.exe"
        with zipfile.ZipFile(archive) as source:
            data = source.read(member)
    else:
        name = archive.name.removesuffix(".tar.gz")
        member = f"{name}/urg"
        with tarfile.open(archive, "r:gz") as source:
            entry = source.getmember(member)
            if not entry.isfile():
                raise ValueError("Expected a regular executable")
            data = source.extractfile(entry).read()
    checksum = archive.with_name(archive.name + ".sha256")
    if checksum.read_bytes() != f"{digest(data)}  {member}\n".encode():
        raise ValueError("Packaged program does not match its checksum")
    return data


def smoke(dist):
    archive, = [*dist.glob("urg-*.zip"), *dist.glob("urg-*.tar.gz")]
    with tempfile.TemporaryDirectory() as folder:
        program = Path(folder) / ("urg.exe" if os.name == "nt" else "urg")
        program.write_bytes(read_program(archive))
        program.chmod(0o755)
        version = subprocess.check_output([program, "--version"]).decode().strip()
        if not version.startswith("urg ") or not archive.name.startswith(f"urg-{version[4:]}-"):
            raise ValueError(f"Unexpected version {version} in {archive.name}")
        for extension, count in (("adx", 5), ("pez", 1)):
            chart = ROOT / "assets" / "songs" / "unary" / f"Unary.{extension}"
            args = [chart, "--as-written", "--json"]
            info = json.loads(subprocess.check_output([program, "info", *args]))
            report = json.loads(subprocess.check_output([program, "validate", *args]))
            if info["title"] != "Unary" or len(info["charts"]) != count or report["diagnostics"] != []:
                raise ValueError(f"Unexpected chart metadata or diagnostics for {chart.name}")
            print(f"{archive.name}: validated {count} chart(s) in {chart.name}")


if __name__ == "__main__":
    smoke(ROOT / "dist")
