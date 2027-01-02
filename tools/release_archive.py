"""Write and verify fixed-inventory native archives for both the CLI and the player."""

import gzip
import hashlib
import io
import stat
import tarfile
import zipfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def write_archive(path, name, files, binary):
    # Fixed metadata keeps local paths, timestamps, owners and the runner's umask out of the archive.
    if path.suffix == ".zip":
        with zipfile.ZipFile(path, "w") as archive:
            for member, data in files.items():
                entry = zipfile.ZipInfo(f"{name}/{member}")
                entry.create_system = 3
                entry.external_attr = (stat.S_IFREG | (0o755 if member == binary else 0o644)) << 16
                archive.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)
    else:
        with path.open("wb") as file, gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w") as archive:
                for member, data in files.items():
                    entry = tarfile.TarInfo(f"{name}/{member}")
                    entry.size = len(data)
                    entry.mode = 0o755 if member == binary else 0o644
                    archive.addfile(entry, io.BytesIO(data))


def _scan(path, name, binary, remaining):
    """Read the executable, matching all bytes when the build runner supplies its inventory."""
    seen = set()
    program = None
    executable = f"{name}/{binary}"

    def check(member, mode, size, read):
        nonlocal program
        if member in seen:
            raise ValueError(f"duplicate release entry: {member}")
        seen.add(member)
        if mode != (0o755 if member == executable else 0o644):
            raise ValueError(f"incorrect permissions: {member}")
        if remaining is not None:
            expected = remaining.pop(member, None)
            if expected is None or size != len(expected) or (data := read()) != expected:
                raise ValueError(f"unexpected or changed release entry: {member}")
        elif member == executable:
            data = read()
            if len(data) != size:
                raise ValueError("Incomplete executable")
        else:
            return
        if member == executable:
            program = data

    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            for entry in archive.infolist():
                if entry.is_dir() or not stat.S_ISREG(entry.external_attr >> 16):
                    raise ValueError(f"not a regular file: {entry.filename}")
                if entry.create_system != 3:
                    raise ValueError(f"incorrect permissions: {entry.filename}")
                mode = stat.S_IMODE(entry.external_attr >> 16)
                check(entry.filename, mode, entry.file_size, lambda: archive.read(entry))
    else:
        with tarfile.open(path, "r:gz") as archive:
            for entry in archive:
                if not entry.isfile():
                    raise ValueError(f"not a regular file: {entry.name}")
                check(entry.name, entry.mode, entry.size, lambda: archive.extractfile(entry).read())
    if remaining:
        raise ValueError(f"missing release files: {', '.join(remaining)}")
    if not program:
        raise ValueError("Missing or empty executable")
    return program


def read_executable(path, name, binary):
    """Read the unique executable on a native smoke runner without loading license documents."""
    return _scan(path, name, binary, None)


def verify(path, name, files, binary):
    """Check every member without extracting it. Return only the verified executable bytes."""
    remaining = {f"{name}/{member}": data for member, data in files.items()}
    return _scan(path, name, binary, remaining)
