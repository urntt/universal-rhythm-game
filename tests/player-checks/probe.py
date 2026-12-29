"""Compare the public kit's exports with independent, explicitly supplied player libraries."""

import argparse
from fractions import Fraction
import json
from pathlib import Path
import struct
import subprocess
import tempfile

from motion import compare_motion, sample_times
from pixels import check_pixels
from reference import CASES, PEZ_ORIGIN, TRACKS, at
from verify import files_in, fingerprint, fixed_seconds, hold_end, require, seconds, timing_limit


def single(value):
    """Round once to an IEEE 754 binary32 value."""
    return struct.unpack("<f", struct.pack("<f", float(value)))[0]


def pbc_note(note, offset):
    """Project a fixture note through PBC's millisecond clock and Phira's single-precision reader."""
    key, start, end, x = note
    local = start - offset
    require(0 <= local <= Fraction(2 ** 32 - 1, 1000), "unrepresentable PBC start")
    millis = int(local * 1000 + Fraction(1, 2))
    onset = single(single(millis) / 1000)
    # A Hold release is a separate float in seconds. Only the onset uses millisecond deltas.
    release = single(end - offset) if key[1] == "hold" else onset
    return key, single(offset) + onset, single(offset) + release, x


def compare_notes(expected, actual, limit, *, pbc_offset=None):
    """Match like notes first. A chord must have the right multiplicity, lanes, sides and times."""
    require(expected and len(expected) == len(actual), f"expected {len(expected)} notes, found {len(actual)}")
    peak = 0.0
    # Distinct starts may become a chord. Compare X within the resulting chord,
    # but always measure the reported drift against the original rational times.
    ordered = [(pbc_note(n, pbc_offset) if pbc_offset is not None else n, n) for n in expected]
    for (encoded, wanted), got in zip(sorted(ordered), sorted(actual)):
        key, start, end, x = wanted
        require(key == got[0], f"wrong note at {start} s: expected {key}, found {got[0]}")
        if pbc_offset is not None:
            require(encoded[1:3] == got[1:3], f"wrong PBC times at {start} s: {encoded[1:3]} vs {got[1:3]}")
        for label, a, b in (("start", start, got[1]), ("end", end, got[2])):
            delta = abs(a - b)
            require(delta <= limit, f"{key} {label} moved from {a} s to {b} s")
            peak = max(peak, delta)
        # Phira stores local X as a float relative to the half-width of the chart.
        require(abs(x - got[3]) <= 0.0001, f"{key} at {start} s moved from X={x} to X={got[3]}")
    return {"events": len(expected), "peak_ms": round(1000 * peak, 9)}


def unary_groups(lines, codec):
    """Expected note groups by output index, predicted solely from the Unary presentation source."""
    for line in lines:
        notes = line.get("notes", [])
        helper = line.get("name", "").startswith(("star spin ", "touch "))
        # Every such group in this fixture has disjoint approaches. Official
        # JSON leaves each all-fake line empty, so it still occupies one index.
        all_real = not any(note.get("is_fake", False) for note in notes)
        if helper and notes and (codec == "pec" or codec == "pgr" and all_real):
            yield from ([note] for note in notes)
        else:
            yield notes


def phira_result(chart, codec, files, inner, observed, *, origin, note_limit=None, groups=None):
    """Use GameScene's parser result directly, before any PBC re-encoding."""
    if groups is None:
        groups = [line.get("notes", []) for line in chart["lines"]["lines"]]
    require(observed["format"].lower() == codec, "unexpected format")
    require(observed["chart"] == inner and observed["bytes"] == len(files[inner]), "wrong chart")
    for field, ext in (("music", ".ogg"), ("cover", ".png")):
        name = observed[field]
        require(name.endswith(ext) and len(files[name]) == observed[field + "Bytes"] > 0, f"wrong {field}")
    require(observed["lines"] == len(groups), f"wrong line count: expected {len(groups)}, found {observed['lines']}")
    offset = observed["offset"]
    limit = float(timing_limit(codec))
    require(abs(offset - float(origin)) <= limit, "wrong PEZ offset")
    expected = []
    for index, notes in enumerate(groups):
        for note in notes:
            fake = note.get("is_fake", False)
            if codec == "pgr" and fake:
                continue
            key = (index, note["kind"], note["side"] == "above", fake)
            start = seconds(chart["timing"], Fraction(note["beat"]))
            end = hold_end(chart["timing"], note, start) if note["kind"] == "hold" else start
            expected.append((key, start, end, note["position_x"]))
    actual = []
    for note in observed["notes"]:
        key = (note["line"], note["kind"], note["above"], note["fake"])
        actual.append((key, offset + note["start"], offset + note["end"], 675 * note["x"]))
    # The source URC stays on its own beat grid. Only the written package's
    # origin is used for projecting local PBC timestamps.
    result = compare_notes(expected, actual, limit if note_limit is None else note_limit,
                           pbc_offset=origin if codec == "pbc" else None)
    result["fake"] = sum(n["fake"] for n in observed["notes"])
    return result


def unary_result(document, codec, package, binary):
    """Check the full-length presentation export independently of the bundled source sidecar."""
    files = files_in(package)
    inner = "chart." + {"rpe": "json", "pec": "pec", "pbc": "pbc", "pgr": "json"}[codec]
    require(inner in files and "urg-source.json" in files, "missing Unary chart or saved source")
    with tempfile.TemporaryDirectory() as tmp:
        observed = json.loads(run(binary, Path(tmp), package.resolve()))
    require(observed["name"] == package.name, "wrong input file")
    chart, = document["charts"]
    require(observed.get("title") == document["metadata"]["title"], "wrong song or outdated inspect-pez probe")
    require(observed["composer"] == document["metadata"]["artist"], "wrong composer")
    require(observed["charter"] == chart["designer"], "wrong charter")
    label = f"{chart['name']} Lv.{chart['level']}"
    require(observed["level"] == label and observed["difficulty"] == float(chart["level"]), "wrong level")
    # Fixture-specific bounds in seconds. At the end of this song, single-precision
    # PEC beats and PBC seconds contribute up to about 10 microseconds. PBC also
    # has to reproduce every projected timestamp exactly, including Hold releases.
    limit = {"pec": 0.00001, "pbc": 0.00051}.get(codec)
    groups = list(unary_groups(chart["lines"]["lines"], codec))
    require(len(groups) == {"pec": 323, "pgr": 179}.get(codec, 45), "unexpected Unary helper groups")
    result = phira_result(chart, codec, files, inner, observed, origin=Fraction(0), note_limit=limit, groups=groups)
    require(result["events"] - result["fake"] == 1770, "wrong Re:Master judgments")
    require(result["fake"] == (0 if codec == "pgr" else 234), "wrong Re:Master presentation notes")
    return result


def ring_notes(chart):
    """MajSimai counts a star head and each of its branches as separate events."""
    for note in chart["ring"]["notes"]:
        start = seconds(chart["timing"], Fraction(note["beat"]))
        kind = note["type"]
        key = str(note["key"]) if "key" in note else note["area"]
        flags = note.get("modifiers", {})
        style = (key, flags.get("is_break", False), flags.get("is_ex", False))
        if kind == "slide":
            require(note["head"]["kind"] == "star", "unsupported head in reference fixture")
            yield (("tap", *style), float(start), float(start), 0)
            for path in note["tracks"]:
                move = start + fixed_seconds(path["wait"])
                end = move + fixed_seconds(path["duration"]["total"])
                yield (("slide", *style), float(move), float(end), 0)
        else:
            end = hold_end(chart["timing"], note, start) if "duration" in note else start
            yield ((kind.replace("_", ""), *style), float(start), float(end), 0)


def simai_result(chart, track, observed):
    """Check both modes. Lenient parsing may return an empty chart without a process error."""
    require([run["strict"] for run in observed] == [True, False], "expected strict and lenient parses")
    strict, loose = observed
    require(strict["charts"] == loose["charts"] and strict["offset"] == loose["offset"], "parser modes disagree")
    require(len(strict["charts"]) == 1, "expected one nonempty difficulty")
    difficulty = strict["charts"][0]
    index = 4 if track == "simai" else 1
    require(difficulty["index"] == index and difficulty["level"] == chart["level"], "wrong difficulty")
    first, initial, change, second, _, beats = TRACKS[track]
    limit = float(timing_limit("simai"))
    offset = strict["offset"]
    require(abs(offset - float(first)) <= limit, "wrong &first")
    require(len(difficulty["points"]) == len(beats), "wrong timing point count")
    actual = []
    for beat, point in zip(beats, difficulty["points"]):
        time = offset + point["time"]
        require(abs(time - float(at(track, beat))) <= limit, f"timing point moved at beat {beat}")
        require(point["bpm"] == (initial if beat < change else second), f"wrong BPM at beat {beat}")
        require(point["speed"] == (2 if track == "simai" and beat >= 20 else 1), f"wrong speed at beat {beat}")
        for note in point["notes"]:
            area = note["area"].strip()
            key = "C" if area == "C" else area + str(note["key"])
            kind = note["kind"].lower()
            identity = (kind, key, note["isBreak"], note["isEx"])
            # SlideStartTime is absolute in chart time, not a delay from the head.
            if kind == "slide":
                start = offset + note["slideStart"]
                end = start + note["slideDuration"]
            else:
                start, end = time, time + note["hold"]
            actual.append((identity, start, end, 0))
    return compare_notes(list(ring_notes(chart)), actual, limit)


def run(binary, work, *arguments):
    args = [binary, *arguments]
    if binary.suffix.lower() == ".dll":
        args.insert(0, "dotnet")
    result = subprocess.run(args, cwd=work, check=False, capture_output=True, timeout=30)
    if result.returncode:
        detail = result.stderr[:1024].decode("utf-8", errors="replace")
        raise ValueError(f"{binary.name} exited with {result.returncode}: {detail}")
    return result.stdout


def check_case(kit, case, binary, pbc, line_samples=None, renderer=None, font=None):
    name = case["name"]
    path = kit / "out" / name
    files = files_in(path)
    require(fingerprint(files) == case["fingerprint"], "file contents differ from checks.json")
    baseline = kit / "before" / (name.replace(".", "-") + ".json")
    chart = json.loads(baseline.read_bytes())["charts"][0]
    inner = case["inner"]
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        if path.suffix == ".pez":
            times = sample_times(case["source"]) if line_samples else []
            arguments = [path, *map(str, times)]
            observed = json.loads(run(binary, work, *arguments))
            require(observed["name"] == name, "wrong input file")
            result = phira_result(chart, case["codec"], files, inner, observed, origin=PEZ_ORIGIN[case["source"]])
            if line_samples:
                scene = json.loads(run(line_samples, work, *arguments))
                result.update(compare_motion(times, observed["lines"], scene, observed["motion"]))
            if renderer:
                result.update(check_pixels(case["source"], path, work, line_samples, renderer, font))
            if pbc:
                source = work / ("source" + Path(inner).suffix)
                source.write_bytes(files[inner])
                for output in ("first.pbc", "second.pbc"):
                    target = work / output
                    run(pbc, work, source, target)
                    require(target.is_file() and target.stat().st_size, f"missing {output}")
                    source = target
                result["pbc_readback"] = True
            return result
        # For ADX this tests the same chart text inside the ZIP, not the AstroDX package loader.
        source = work / "maidata.txt"
        source.write_bytes(files[inner])
        return simai_result(chart, case["source"], json.loads(run(binary, work, source)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kit", type=Path, help="a trusted local directory generated by build.py")
    parser.add_argument("--phira", type=Path, help="inspect-pez executable")
    parser.add_argument("--line-samples", type=Path, help="also compare animation with URG's line_samples example")
    parser.add_argument("--render-pez", type=Path, help="check the synthetic skin with Phira on Xvfb (Linux)")
    parser.add_argument("--font", type=Path, help="local TrueType font for the renderer")
    parser.add_argument("--prpr-pbc", type=Path, help="also re-encode inner charts twice with Phira's CLI")
    parser.add_argument("--majsimai", type=Path, help="InspectSimai executable or .NET DLL")
    args = parser.parse_args()
    if not (args.phira or args.majsimai):
        parser.error("supply --phira or --majsimai")
    if (args.prpr_pbc or args.line_samples) and not args.phira:
        parser.error("--prpr-pbc and --line-samples require --phira")
    if bool(args.render_pez) != bool(args.font) or (args.render_pez and not args.line_samples):
        parser.error("use --render-pez and --font together with --line-samples")
    renderer = args.render_pez.resolve(strict=True) if args.render_pez else None
    font = args.font.resolve(strict=True) if args.font else None
    kit = args.kit.resolve(strict=True)
    cases = json.loads((kit / "checks.json").read_bytes())["cases"]
    require([case["name"] for case in cases] == [c[1] for c in CASES], "unexpected fixture names or order")
    pbc = args.prpr_pbc.resolve(strict=True) if args.prpr_pbc else None
    line_samples = args.line_samples.resolve(strict=True) if args.line_samples else None
    for case in cases:
        binary = args.phira if case["name"].endswith(".pez") else args.majsimai
        if binary:
            try:
                summary = check_case(kit, case, binary.resolve(strict=True), pbc, line_samples, renderer, font)
            except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.SubprocessError) as error:
                parser.exit(1, f"{case['name']}: {error}\n")
            print(json.dumps({"name": case["name"], **summary}, sort_keys=True))


if __name__ == "__main__":
    main()
