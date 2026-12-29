"""Compare URG's seekable demo with Phira autoplay on the generated short and full-length test charts."""

import argparse
from collections import Counter
from contextlib import redirect_stdout
import json
from pathlib import Path
import subprocess
import sys
import tempfile

import build
from pixels import STRIDE, capture
from probe import run
from reference import TRACKS, at
from unary import FIRST, exports
from verify import require


RATES = (30, 60, 120)


def scheduled(local, hz, offset=0.0):
    """First tick reaching a timestamp, with the clock held at zero before the chart starts."""
    if local <= 0:
        return 0
    tick = max(0, int((local + offset) * hz))
    return tick + int(tick / hz - offset < local)


def check_scores(ticks, scores, source):
    """Verify every change, combining chords only within the same update."""
    combo = 0
    expected = []
    for tick, size in sorted(Counter(ticks).items()):
        combo += size
        # All grades are Perfect. Use integers, rounding halves up.
        points = (2_000_000 * combo + len(ticks)) // (2 * len(ticks))
        expected.append([tick, combo, points])
    require(scores == expected, f"{source}: wrong score or combo progression")


def compare_rate(expected, actual, hz, limit):
    hits = sorted(expected["hits"])
    notes = sorted(actual["hits"])
    count = len(hits)
    require(count and count == len(notes) == actual["count"], "wrong judgment count")
    require(expected["fake"] == actual["fake"], "wrong fake note count")
    require(actual["grades"] == [count, 0, 0, 0], "expected a perfect judgment on each note")
    require(actual["combo"] == count and actual["score"] == 1_000_000 and actual["accuracy"] == 1, "wrong result")
    offset = actual["offset"]
    require(abs(expected["offset"] - offset) <= limit, "wrong chart offset")
    peak = early = adjacent = adjacent_holds = 0
    settled = []
    for hit, note in zip(hits, notes, strict=True):
        line, kind, start, end = hit
        other, gesture, local, release, first, tick = note
        require((line, kind) == (other, gesture), "different line or gesture")
        require(0 <= first <= tick <= actual["ticks"], "judgment outside the song")
        require(release >= local and end >= start, "negative judgment duration")
        onset = scheduled(local, hz, offset)
        # The independent judge starts a Hold and settles it on distinct updates.
        due = max(onset + 1, scheduled(release, hz, offset)) if kind == "hold" else onset
        require(first == onset and tick == due, "unexpected autoplay update")
        if kind != "hold":
            require(local == release and start == end, "non-Hold has a release")
        for position, raw, observed in [(start, local, first), (end, release, tick)]:
            delta = abs(position - (offset + raw))
            require(delta <= limit, f"{kind} on line {line}: {delta * 1000:.9f} ms time difference")
            peak = max(peak, delta)
            difference = abs(scheduled(position, hz) - observed)
            if raw != 0 or offset <= 0:
                require(difference <= 1, "judgment differs by more than one tick")
        if local == 0 and offset > 0 and scheduled(start, hz) != first:
            early += 1
        elif kind == "hold" and scheduled(start, hz) != first:
            adjacent_holds += 1
        if release != 0 and scheduled(end, hz) != tick:
            adjacent += 1
        settled.append(tick)
    check_scores(settled, actual["scores"], "Phira")
    return {
        "hz": hz, "changes": len(actual["scores"]), "peak_us": round(peak * 1_000_000, 4),
        "adjacent": adjacent, "adjacent_hold_heads": adjacent_holds, "early_onsets": early,
    }


def compare(expected, records, codec, rates=RATES):
    # Compare the written chart in both readers. PBC Hold releases may
    # use fractional milliseconds, PEC beats are stored at single precision.
    limit = {"pbc": 0.00005, "pec": 0.000012}.get(codec, 0.000001)
    runs = expected["runs"]
    require([item["hz"] for item in records] == list(rates), "wrong Phira rates")
    require([item["hz"] for item in runs] == list(rates), "wrong URG rates")
    checks = []
    for rate, sample, observed in zip(rates, runs, records, strict=True):
        checks.append(compare_rate(expected, observed, rate, limit))
        check_scores([scheduled(hit[3], rate) for hit in expected["hits"]], sample["scores"], "URG")
    return {"hits": Counter(h[1] for h in expected["hits"]), "fake": expected["fake"], "checks": checks}


def check_opening(expected, result, first):
    # Both readers could agree on a bad export. Anchor the first hit to the
    # original song as well as checking autoplay against the written chart.
    earliest = min(hit[2] for hit in expected["hits"])
    require(abs(earliest - first) < 0.000001, "opening note moved in the song")
    require(not any(item["early_onsets"] for item in result["checks"]), "judgment during the song intro")


def check(path, codec, long_song, first, line_samples, renderer, font):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        expected = json.loads(run(line_samples, work, "--autoplay", path, *map(str, RATES)))
        options = ("--unary", "--autoplay") if long_song else ("--autoplay",)
        capture(path, work, renderer, font, STRIDE, RATES, options=options)
        records = json.loads((work / "autoplay.json").read_bytes())
        result = compare(expected, records, codec)
        check_opening(expected, result, first)
        if long_song:
            require(result["hits"] == Counter(tap=924, drag=802, hold=44), "wrong Re:Master notes")
            has_fakes = codec != "pgr" and path.name != "via-pgr.pez"
            require(result["fake"] == (234 if has_fakes else 0), "wrong Re:Master fake notes")
        return result


def packages(work, urg):
    # Generate all inputs ourselves. The external probe trusts both the
    # container and its resources and must not receive arbitrary user files.
    kit = work / "kit"
    with redirect_stdout(sys.stderr):
        build.build(urg, kit)
    for case in json.loads((kit / "checks.json").read_bytes())["cases"]:
        if case["name"].endswith(".pez"):
            track = case["source"]
            first = float(at(track, min(TRACKS[track][-1])))
            yield kit / "out" / case["name"], case["codec"], False, first
    for codec, path in exports(work, urg):
        yield path, codec, True, FIRST / 1000


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("urg", "line-samples", "render-pez", "font"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    name = "autoplay"
    try:
        probes = [p.resolve(strict=True) for p in (args.line_samples, args.render_pez, args.font)]
        seen = set()
        with tempfile.TemporaryDirectory() as tmp:
            for path, codec, long_song, first in packages(Path(tmp), args.urg.resolve(strict=True)):
                name = ("unary/" if long_song else "kit/") + path.name
                require(name not in seen, "duplicate case")
                seen.add(name)
                result = check(path, codec, long_song, first, *probes)
                print(json.dumps({"name": name, **result}, sort_keys=True), flush=True)
            require(len(seen) == 12, "incomplete autoplay cases")
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"{name}: {error}\n")


if __name__ == "__main__":
    main()
