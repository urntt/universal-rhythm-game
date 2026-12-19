"""Build the portable player check kit from CC0 fixtures and a locally built urg binary."""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from xml.etree import ElementTree

from grid import grid_png
from reference import CASES, SONG_SECONDS, TRACKS, cues, markers
from verify import (
    check_judgments, check_media, check_readback, check_saved_package, check_timing, files_in, require, timing_limit,
)


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SAMPLES = HERE.parent / "samples"
LEAD_SECONDS = 0.08
SCHEMA = "urg.player-checks/1"
LOSSLESS = {"rpe.pez", "simai.adx", "simai-again"}
NAMES = {
    "rpe": ("chart.json", "music.ogg", "illustration.png"),
    "simai": ("maidata.txt", "track.ogg", "bg.png"),
}


def encode(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2) + "\n"


def write_text(path, text):
    path.write_bytes(text.encode("utf-8"))


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def prepare_sources(folder):
    grid = grid_png()
    rows = (HERE / "audio/SHA256SUMS").read_text(encoding="ascii").splitlines()
    known = {row.split()[1]: row.split()[0] for row in rows}
    require(len(rows) == len(NAMES) and set(known) == {f"{t}.ogg" for t in NAMES}, "invalid audio manifest")
    for track, (chart, music, cover) in NAMES.items():
        source = folder / "work" / track
        source.mkdir(parents=True)
        audio = HERE / "audio" / f"{track}.ogg"
        require(digest(audio) == known[audio.name], f"changed audio fixture {audio.name}")
        shutil.copyfile(SAMPLES / track / "features" / chart, source / chart)
        shutil.copyfile(audio, source / music)
        (source / cover).write_bytes(grid)


class Runner:
    """Run the CLI from the kit root. Only relative fixture paths go into the evidence files."""

    def __init__(self, binary, folder):
        self.binary = binary
        self.folder = folder
        self.env = dict(os.environ)
        self.env.pop("URG_CONFIG", None)

    def call(self, *args):
        result = subprocess.run(
            [self.binary, *args], cwd=self.folder, env=self.env, check=False, capture_output=True, timeout=60,
        )
        if result.returncode:
            details = (result.stderr or result.stdout).decode("utf-8", errors="replace")
            raise ValueError(f"urg {' '.join(args)} failed ({result.returncode})\n{details[:2048]}")
        return result.stdout.decode("utf-8")

    def run(self, *args):
        return json.loads(self.call("--json", *args))

    def inspect(self, track, path, codec):
        result = self.run("validate", path)
        require(result["ok"] and not result["diagnostics"], f"{path}: {result}")
        info = self.run("info", path)
        require(len(info["charts"]) == 1, f"{path}: expected one difficulty")
        chart = info["charts"][0]
        # Import without embedded URC data to check the actual bytes that a player receives.
        parsed = json.loads(self.call("import", path, "-o", "-"))["charts"][0]
        timing = check_timing(track, codec, parsed)
        judged = self.run("judge", path)
        grades = check_judgments(track, chart, judged)
        return {
            "path": path,
            "codec": codec,
            "format": info["source_format"],
            "title": info["title"],
            "chart": chart,
            "timing": timing,
            "grades": grades,
            "score": judged["score"],
            "judgments": judged["judgments"],
        }

    def render(self, track, path, slug):
        base = Path("frames", slug)
        (self.folder / base).mkdir()
        frames = []
        for index, cue in enumerate(cues(track)):
            at = cue["at"] - LEAD_SECONDS
            name = (base / f"{index + 1:02}.svg").as_posix()
            result = self.run("frame", path, "--at", f"{at:.7f}", "-o", name)
            require(result["ok"], f"{name}: {result}")
            image = ElementTree.parse(self.folder / name).getroot()
            require(image.tag == "{http://www.w3.org/2000/svg}svg" and len(image) > 1, f"{name}: empty SVG")
            frames.append(name)
        return frames

    def original(self, track):
        path = f"work/{track}"
        chart, music, cover = NAMES[track]
        data = self.inspect(track, path, track)
        data.update({
            "file": f"{path}/{chart}",
            "music": f"{path}/{music}",
            "cover": f"{path}/{cover}",
            "cues": cues(track),
            "beats": [float(t) for side, t, _ in markers(track) if side == 0],
            "onsets": [float(t) for side, t, _ in markers(track) if side == 1],
            "frames": self.render(track, path, f"source-{track}"),
        })
        return data

    def readback(self, source, data, options):
        path, slug, inner, codec = (data[key] for key in ("path", "id", "inner", "codec"))
        field = "ring" if codec == "simai" else "lines"
        baseline = f"before/{slug}.json"
        # Apply the identical mapping, excluding only the package-specific encoding option.
        rules = list(options)
        if "--pez-format" in rules:
            index = rules.index("--pez-format")
            del rules[index:index + 2]
        prepare = ["convert", source["path"], "--to", "urc", "--playfield", field, *rules, "-o", baseline]
        self.run(*prepare)
        limit = str(float(timing_limit(codec) * 1000))
        compare = ["diff", baseline, path, "--as-written", "--timing", field, "--tolerance-ms", limit]
        result = self.run(*compare)
        check_readback(result, codec, data["timing"]["judged"])
        package = Path(path).suffix in (".pez", ".adx")
        if package:
            # Never publish this second copy. Player observations are tied to packages without a private source.
            with tempfile.TemporaryDirectory(dir=self.folder) as scratch:
                kept = (Path(scratch) / Path(path).name).relative_to(self.folder).as_posix()
                self.run("convert", source["path"], "--to", data["format"], *options, "--keep-source", "-o", kept)
                check_saved_package(files_in(self.folder / path), files_in(self.folder / kept), inner)
                codes = [item["code"] for item in self.run("validate", kept)["diagnostics"]]
                require(codes == ["urc.source.restored"], f"{path}: original was not restored")
                original = self.run("info", kept)["charts"]
                expected_hash = source["chart"]["content_hash"]
                require([c["content_hash"] for c in original] == [expected_hash], f"{path}: restored wrong chart")
                reread = self.run("diff", baseline, kept, *compare[3:])
                require(reread == result, f"{path}: the embedded source changed the comparison")
        return {
            "baseline": baseline,
            "prepare": ["urg", *prepare],
            "command": ["urg", *compare],
            "comparison": result,
            "tested_embedded_copy": package,
        }

    def convert(self, source, track, name, fmt, options):
        slug = name.replace(".", "-")
        path = f"out/{name}"
        codec = options[1] if "--pez-format" in options else ("rpe" if fmt == "pez" else "simai")
        report = f"reports/{slug}.html"
        args = ["convert", source["path"], "--to", fmt, *options, "-o", path, "--report", report]
        converted = self.run(*args)
        require(converted["ok"], f"{name}: conversion failed")
        inner, fingerprint = check_media(self.folder / path, self.folder / source["path"], codec)
        page = (self.folder / report).read_text(encoding="utf-8")
        require("<html" in page and "<script" not in page, f"{report}: expected a static report")
        for diagnostic in converted["diagnostics"]:
            require(diagnostic["code"] in page, f"{report}: missing diagnostic {diagnostic['code']}")
        data = self.inspect(track, path, codec)
        require(data["format"] == fmt, f"{name}: imported as {data['format']}")
        if name in LOSSLESS:
            require(data["chart"]["content_hash"] == source["chart"]["content_hash"], f"{name}: hash mismatch")
        data.update({
            "id": slug,
            "source": track,
            "name": name,
            "inner": inner,
            "fingerprint": fingerprint,
            "file": path if fmt != "simai" else f"{path}/{inner}",
            "player": {"pez": "Phira", "simai": "MajdataPlay", "adx": "AstroDX"}[fmt],
            "report": report,
            "summary": converted["report"]["summary"],
            "diagnostics": converted["diagnostics"],
            "command": ["urg", *args],
            "frames": self.render(track, path, slug),
        })
        data["readback"] = self.readback(source, data, options)
        return data


def write_viewer(folder, data):
    # Loading JSON via fetch does not work reliably from file://. Keep only data in the HTML, never inline code.
    payload = encode(data)
    write_text(folder / "checks.json", payload)
    template = (HERE / "viewer/index.html").read_text(encoding="utf-8")
    require(template.count("{{CHECK_DATA}}") == 1, "viewer data placeholder is missing or duplicated")
    embedded = payload.replace("<", "\\u003c")
    write_text(folder / "index.html", template.replace("{{CHECK_DATA}}", embedded))
    for name in ("reviews.js", "app.js", "style.css"):
        shutil.copyfile(HERE / "viewer" / name, folder / name)
    shutil.copyfile(HERE / "NOTICE.txt", folder / "NOTICE.txt")
    (folder / "LICENSES").mkdir()
    for license_id in ("Apache-2.0", "MIT", "CC0-1.0", "CC-BY-4.0"):
        name = f"{license_id}.txt"
        shutil.copyfile(ROOT / "LICENSES" / name, folder / "LICENSES" / name)
    # Preserve the original Windows kit order on every host. Native Path objects use host-specific ordering.
    files = [path.relative_to(folder).as_posix() for path in folder.rglob("*") if path.is_file()]
    files.sort(key=lambda name: (name.lower().split("/"), name))
    write_text(folder / "SHA256SUMS", "".join(f"{digest(folder / name)}  {name}\n" for name in files))


def build(binary, output):
    require(not os.path.lexists(output), f"choose a new output folder, {output} already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        folder = Path(temp) / "kit"
        for path in ("out", "reports", "frames", "before"):
            (folder / path).mkdir(parents=True)
        prepare_sources(folder)
        runner = Runner(binary, folder)
        version = runner.call("--version").strip()
        require(version.startswith("urg "), "expected an urg binary")
        sources = {track: runner.original(track) for track in TRACKS}
        results = []
        for track, name, fmt, options in CASES:
            data = runner.convert(sources[track], track, name, fmt, options)
            results.append(data)
            print(f"{name:24} {data['timing']['count']:2} markers  max delta {data['timing']['max_ms']:.7f} ms")
        require(len({item["id"] for item in results}) == len(results), "duplicate case name")
        write_viewer(folder, {
            "schema": SCHEMA,
            "version": version,
            "lead": LEAD_SECONDS,
            "seconds": SONG_SECONDS,
            "sources": sources,
            "cases": results,
        })
        require(not os.path.lexists(output), f"{output} appeared during the build")
        folder.rename(output)
    print(f"{len(results)} exports checked by URG. Open {output / 'index.html'} for real-player checks.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--urg", default="urg", help="path to the urg executable")
    parser.add_argument("-o", "--output", required=True, type=Path, help="new output folder")
    args = parser.parse_args()
    binary = shutil.which(args.urg)
    if not binary:
        parser.error("cannot find urg, specify the binary with --urg")
    try:
        build(Path(binary).resolve(), args.output.absolute())
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"player checks: {error}\n")


if __name__ == "__main__":
    main()
