"""Serve the built player and a browser integration test on a fresh loopback origin."""

import argparse
import os
import shutil
import subprocess
import tempfile
import wave
from contextlib import contextmanager
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread


SPARSE_FRAMES = (0, 1, 4, 5, 14, 29, 42, 59, 61, 65, 66, 67, 87, 91, 115, 118, 121, 142, 143, 147, 161, 174, 179)


class Handler(SimpleHTTPRequestHandler):
    extensions_map = {
        **SimpleHTTPRequestHandler.extensions_map,
        ".mjs": "text/javascript", ".wasm": "application/wasm", ".woff2": "font/woff2",
    }

    def log_message(self, *args):
        pass


@contextmanager
def loopback(directory: Path, handler=Handler):
    """Use a fresh origin and keep the server lifetime separate from the browser profile."""
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(handler, directory=directory)) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            worker.join()


def storage_case(output: Path) -> None:
    """Mount the storage tests in a temporary copy, outside the published build."""
    for name in ("storage.html", "storage.mjs"):
        shutil.copyfile(Path(__file__).with_name(name), output / name)


def video_case(output: Path, *, sparse: bool = False) -> None:
    """Encode a local test stream with the same numbered frames as the native seek test."""
    program = Path(os.environ.get("URG_FFMPEG") or shutil.which("ffmpeg") or "")
    if not program.is_absolute() or not program.is_file() or (os.name == "nt" and program.suffix.lower() != ".exe"):
        raise ValueError("Provide an absolute URG_FFMPEG path for the video test.")

    def encode(filename, rate, frames, *options):
        if filename.endswith(".mp4"):
            # Read a binary counter rather than depend on the decoder's YUV matrix.
            data = b"".join(
                bytes(255 if frame & (1 << bit) else 0 for bit in range(8) for _ in range(8 * 3)) * 36
                for frame in range(frames)
            )
            codec = ["-c:v", "libx264", "-crf", "8", "-bf", "2", "-x264-params", "b-adapt=0", "-pix_fmt", "yuv420p"]
        else:
            # Separate adjacent frames by more than the YUV rounding tolerance in the browser.
            data = b"".join(bytes((frame, 250 - frame, 65 + 16 * (frame % 4))) * 64 * 36 for frame in range(frames))
            codec = ["-c:v", "libvpx-vp9", "-lossless", "1", "-pix_fmt", "gbrp"]
        subprocess.run(
            [
                str(program), "-v", "error", "-f", "rawvideo", "-s", "64x36", "-r", str(rate), "-pix_fmt", "rgb24",
                "-i", "pipe:0", *options, "-threads", "1", "-g", "30", *codec, str(output / filename),
            ],
            input=data, check=True, timeout=30,
            env={key: value for key, value in os.environ.items() if key != "FFREPORT"},
            creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        )

    # An audio-only source can reach HAVE_ENOUGH_DATA on a video element.
    with wave.open(str(output / "audio-only.wav"), "wb") as sound:
        sound.setparams((1, 2, 8000, 8000, "NONE", "not compressed"))
        sound.writeframes(bytes(16000))
    encode("numbered.webm", 24, 90, "-an")
    if sparse:
        # Use the irregular source frames from desktop/movie/tests.rs with an audio-only tail.
        select = "+".join(f"eq(n,{frame})" for frame in SPARSE_FRAMES)
        for name, audio, delay in (
            ("sparse.webm", "libopus", 0),
            ("immediate.mp4", "aac", 0),
            ("sparse.mp4", "aac", 15),  # Start the picture track at 250 ms.
        ):
            select_frames = f"select='{select}'" + (f",setpts=PTS+{delay}" if delay else "")
            encode(
                name, 60, 180, "-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono:d=9", "-c:a", audio,
                "-vf", select_frames, "-fps_mode", "passthrough",
            )
    for name in ("video.html", "video.mjs"):
        shutil.copyfile(Path(__file__).with_name(name), output / name)


def serve(site: Path, video: bool) -> None:
    if not (site / "index.html").is_file() or not (site / "pkg/urg_client.js").is_file():
        raise ValueError("Build the static player before running this check.")
    with tempfile.TemporaryDirectory(prefix="urg-player-storage-") as directory:
        output = Path(directory) / "player"
        shutil.copytree(site, output)
        storage_case(output)
        for name in ("layout.html", "layout.mjs"):
            shutil.copyfile(Path(__file__).with_name(name), output / name)
        if video:
            video_case(output)
        with loopback(output) as root:
            print(f"{root}/storage.html", flush=True)
            print(f"{root}/layout.html", flush=True)
            if video:
                print(f"{root}/video.html", flush=True)
            input("Press Enter to stop the server. ")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path)
    parser.add_argument("--video", action="store_true", help="Also test video using a synthetic FFmpeg clip.")
    args = parser.parse_args()
    serve(args.site, args.video)
