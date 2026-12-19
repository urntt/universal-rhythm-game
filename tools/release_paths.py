"""Path mappings and checks shared by the native and WebAssembly release builders."""

import os
from pathlib import Path


def release_paths(root, sysroot, target):
    home = Path.home()
    cargo_home = Path(os.environ.get("CARGO_HOME") or home / ".cargo")
    mappings = {}
    for path, alias in [
        (home, "/home/builder"), (root, "/workspace"), (cargo_home, "/cargo"), (sysroot, "/rust"), (target, "/target"),
    ]:
        # Cargo is run from the workspace. A tool may also canonicalize a symlink in a configured path.
        absolute = root / path
        for version in (absolute, absolute.resolve()):
            if version.parent != version:
                mappings[version] = alias
    # rustc tries the last matching rule first. Map nested caches before their common home prefix.
    return sorted(mappings.items(), key=lambda entry: len(entry[0].parts))


def build_env(paths):
    env = os.environ.copy()
    encoded_flags = env.get("CARGO_ENCODED_RUSTFLAGS")
    flags = encoded_flags.split("\x1f") if encoded_flags is not None else env.get("RUSTFLAGS", "").split()
    for path, alias in paths:
        if "\x1f" in str(path):
            raise ValueError("Build path contains the Cargo flag separator")
        flags.append(f"--remap-path-prefix={path}={alias}")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return env


def check_paths(paths, *assets):
    """Check uncompressed bytes. Leave generated programs intact and keep private paths out of diagnostics."""
    for path, alias in paths:
        if path.as_posix() == alias:
            continue
        spellings = {str(path), path.as_posix(), str(path).replace("\\", "\\\\")}
        if len(path.drive) == 2 and path.drive.endswith(":"):
            spellings.update(text[:1].swapcase() + text[1:] for text in tuple(spellings))
        for spelling in spellings:
            for codec in ("utf-8", "utf-16-le"):
                prefix = spelling.encode(codec)
                if any(prefix in asset for asset in assets):
                    raise ValueError(f"Local path remains in the build ({alias}). Check Rust's path mappings.")
