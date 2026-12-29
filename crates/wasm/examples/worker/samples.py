"""Prepare the shared diagnostic catalog and the same CC0 inputs as the offline player checks."""

import base64
from hashlib import sha256
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
TESTS = HERE.parents[3] / "tests"
CHECKS = TESTS / "player-checks"
sys.path.insert(0, str(CHECKS))
from grid import grid_png


def samples():
    def file(name, data):
        return [name, base64.b64encode(data).decode("ascii")]

    checksums = {}
    for line in (CHECKS / "audio" / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        digest, name = line.split()
        checksums[name] = digest
    grid = grid_png()
    result = {}
    for kind, chart, audio, cover in (
        ("simai", "maidata.txt", "track.ogg", "bg.png"),
        ("rpe", "chart.json", "music.ogg", "illustration.png"),
    ):
        notes = (TESTS / "samples" / kind / "features" / chart).read_bytes()
        track = (CHECKS / "audio" / (kind + ".ogg")).read_bytes()
        if sha256(track).hexdigest() != checksums[kind + ".ogg"]:
            raise ValueError(f"{kind} audio checksum mismatch")
        result[kind] = [file(chart, notes), file(audio, track), file(cover, grid)]
    return json.dumps(result, separators=(",", ":"))


if __name__ == "__main__":
    sys.path.insert(0, str(HERE.parents[1] / "release"))
    import web_bindings

    directory = HERE / "pkg"
    directory.mkdir(exist_ok=True)
    (directory / "explanations.mjs").write_bytes(web_bindings.diagnostic_module().encode())
    (directory / "samples.json").write_bytes(samples().encode("ascii"))
