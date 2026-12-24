"""Serve the built player and a browser integration test on a fresh loopback origin."""

import argparse
import shutil
import tempfile
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread


class Handler(SimpleHTTPRequestHandler):
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map, ".mjs": "text/javascript", ".wasm": "application/wasm"}

    def log_message(self, *args):
        pass


def serve(site: Path) -> None:
    if not (site / "index.html").is_file() or not (site / "pkg/urg_client.js").is_file():
        raise ValueError("Build the static player before running this check.")
    with tempfile.TemporaryDirectory(prefix="urg-player-storage-") as directory:
        output = Path(directory) / "player"
        shutil.copytree(site, output)
        for name in ("storage.html", "storage.mjs"):
            shutil.copyfile(Path(__file__).with_name(name), output / name)
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=output)) as server:
            worker = Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                print(f"http://127.0.0.1:{server.server_port}/storage.html", flush=True)
                input("Press Enter to stop the server. ")
            finally:
                server.shutdown()
                worker.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path)
    serve(parser.parse_args().site)
