"""Exercise a freshly built local WebAssembly package in a disposable, offline npm project."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent


def check(archive, compiler):
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    if not npm:
        raise RuntimeError("Install npm to test the local package")
    with tempfile.TemporaryDirectory(prefix="urg-consumer-") as tmp:
        root = Path(tmp)
        project = root / "consumer project"
        project.mkdir()
        (project / "package.json").write_text('{"private": true, "type": "module"}\n', encoding="utf-8")
        shutil.copyfile(archive, project / "urg-wasm.tgz")
        for name in ("test_consumer.mjs", "test_types.ts"):
            shutil.copyfile(HERE / name, project / name)
        env = os.environ.copy()
        env["npm_config_cache"] = str(root / "cache")
        env["npm_config_update_notifier"] = "false"
        subprocess.run([
            npm, "install", "--offline", "--ignore-scripts", "--no-audit", "--no-fund", "./urg-wasm.tgz",
        ], cwd=project, env=env, check=True)
        for entry in ("node", "web"):
            subprocess.run(["node", "test_consumer.mjs", entry], cwd=project, env=env, check=True)
        if compiler:
            for surface in ("DOM", "WebWorker"):
                subprocess.run([
                    "node", str(compiler.resolve()), "--noEmit", "--strict", "--module", "NodeNext",
                    "--target", "ES2022", "--lib", f"ES2022,ESNext.Disposable,{surface}", "test_types.ts",
                ], cwd=project, env=env, check=True)
                print(f"Checked TypeScript with {surface}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="Local .tgz produced by npm_package.py")
    parser.add_argument("--tsc", type=Path, help="Path to TypeScript's bin/tsc script")
    args = parser.parse_args()
    check(args.archive, args.tsc)


if __name__ == "__main__":
    main()
