"""Regenerate the two original calibration tracks. Only this optional tool needs SoundFile."""

import argparse
from array import array
from hashlib import sha256
import math
from pathlib import Path
import os
import tempfile

import soundfile

from reference import SONG_SECONDS, TRACKS, markers


RATE = 48000
BLOCK = 4096


def synthesize(track):
    samples = array("f", [0]) * (RATE * SONG_SECONDS * 2)
    for channel, seconds, kind in markers(track):
        start = seconds * RATE
        if start.denominator != 1:
            raise ValueError(f"onset at {seconds} does not land on a sample")
        frequency = {"tempo": 1840, "beat": 920, "note": 554}[kind]
        length = {"tempo": 0.070, "beat": 0.040, "note": 0.078}[kind]
        for n in range(round(RATE * length)):
            t = n / RATE
            phase = math.tau * frequency * t
            envelope = min(1, 900 * t) * math.exp(-6 * t / length)
            sound = (math.sin(phase) + 0.25 * math.sin(2 * phase)) * envelope
            samples[(int(start) + n) * 2 + channel] += 0.19 * sound
    return samples


def verify(track, path):
    """Decode the actual Vorbis stream and check both signal presence and silence between markers."""
    with soundfile.SoundFile(path) as audio:
        if (audio.format, audio.subtype, audio.channels, audio.samplerate, len(audio)) != (
            "OGG", "VORBIS", 2, RATE, RATE * SONG_SECONDS,
        ):
            raise ValueError(f"wrong audio format or duration for {track}")
        samples = array("f")
        while chunk := audio.buffer_read(BLOCK, dtype="float32"):
            samples.frombytes(chunk)
    # The first 10 ms of every marker must be audible. Reject missing, extra and displaced onsets.
    window = RATE // 100
    for channel in range(2):
        expected = [round(seconds * RATE) for side, seconds, _ in markers(track) if side == channel]
        signal = samples[channel::2]
        if max(map(abs, signal)) > 0.35:
            raise ValueError(f"{track} exceeds the reference peak level")
        active = [index for index, value in enumerate(signal) if abs(value) >= 0.06]
        beginnings = [index for i, index in enumerate(active) if i == 0 or index - active[i - 1] > window]
        if len(beginnings) != len(expected) or any(abs(a - b) > RATE // 500 for a, b in zip(beginnings, expected)):
            raise ValueError(f"{track} channel {channel} has unexpected onset times")
        print(f"{track}, channel {channel + 1}: {len(expected)} markers within 2 ms")


def generate(output):
    if os.path.lexists(output):
        raise FileExistsError(f"choose a new audio folder, {output} already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        folder = Path(temp) / "audio"
        folder.mkdir()
        for track in TRACKS:
            pending = folder / f"{track}.ogg"
            with soundfile.SoundFile(pending, "w", RATE, 2, format="OGG", subtype="VORBIS") as audio:
                samples = synthesize(track)
                # Limit the native codec's scratch space even on small Windows thread stacks.
                for index in range(0, len(samples), BLOCK * 2):
                    audio.buffer_write(samples[index:index + BLOCK * 2], dtype="float32")
            verify(track, pending)
        files = sorted(folder / f"{track}.ogg" for track in TRACKS)
        sums = "".join(f"{sha256(path.read_bytes()).hexdigest()}  {path.name}\n" for path in files)
        (folder / "SHA256SUMS").write_bytes(sums.encode("ascii"))
        if os.path.lexists(output):
            raise FileExistsError(f"{output} appeared during the build")
        folder.rename(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    operation = parser.add_mutually_exclusive_group(required=True)
    operation.add_argument("--check", action="store_true", help="check the committed reference files")
    operation.add_argument("-o", "--output", type=Path, help="write regenerated tracks to a new directory")
    args = parser.parse_args()
    try:
        if args.check:
            for track in TRACKS:
                verify(track, Path(__file__).parent / "audio" / f"{track}.ogg")
        else:
            generate(args.output.absolute())
    except (OSError, ValueError, soundfile.SoundFileError) as error:
        parser.exit(1, f"calibration tracks: {error}\n")


if __name__ == "__main__":
    main()
