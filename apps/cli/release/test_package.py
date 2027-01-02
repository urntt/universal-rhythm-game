"""Exercise both release formats with inert input bytes. No built program is executed."""

import io
import json
import stat
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import warnings
import zipfile

import package
import smoke


class ReleasePackage(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.name = "urg-0.1.0-alpha.1-test"
        self.files = {"urg": b"program", "README.txt": b"documentation"}
        self.tar = self.root / (self.name + ".tar.gz")
        self.zip = self.root / (self.name + ".zip")

    def test_clean_package_replaces_the_archive_and_leaves_stale_files_alone(self):
        old = self.root / self.name / "leftover.txt"
        old.parent.mkdir()
        old.write_bytes(b"stale")
        with zipfile.ZipFile(self.zip, "w") as archive:
            archive.writestr("leftover.txt", old.read_bytes())
        for path in [self.tar, self.zip]:
            with self.subTest(path=path):
                package.publish(path, self.name, self.files, "urg")
                package.verify(path, self.name, self.files, "urg")
                self.assertEqual(old.read_bytes(), b"stale")
                original = path.read_bytes()
                package.publish(path, self.name, self.files, "urg")
                self.assertEqual(original, path.read_bytes())
                checksum = path.with_name(path.name + ".sha256").read_bytes()
                self.assertEqual(checksum, f"{package.digest(b'program')}  {self.name}/urg\n".encode())

    def test_smoke_check_rejects_a_checksum_for_a_different_program_or_path(self):
        for path, binary in [(self.zip, "urg.exe"), (self.tar, "urg")]:
            with self.subTest(path=path):
                package.publish(path, self.name, {binary: b"program"}, binary)
                self.assertEqual(smoke.read_program(path), b"program")
                sidecar = path.with_name(path.name + ".sha256")
                for content, name in [(b"other", self.name), (b"program", "another-build")]:
                    sidecar.write_bytes(f"{package.digest(content)}  {name}/{binary}\n".encode())
                    with self.assertRaisesRegex(ValueError, "checksum"):
                        smoke.read_program(path)

    def test_smoke_check_requires_one_regular_executable_even_when_the_last_entry_matches(self):
        # Both archive readers otherwise return the last member with that name.
        for path, binary in [(self.zip, "urg.exe"), (self.tar, "urg")]:
            member = f"{self.name}/{binary}"
            sidecar = path.with_name(path.name + ".sha256")
            for issue in ("duplicate", "linked", "permissions", "empty", "missing"):
                with self.subTest(path=path, issue=issue), warnings.catch_warnings():
                    warnings.filterwarnings("ignore", message="Duplicate name:")
                    body = b"" if issue == "empty" else b"program"
                    sidecar.write_bytes(f"{package.digest(body)}  {member}\n".encode())
                    entries = [b"other", body] if issue == "duplicate" else [] if issue == "missing" else [body]
                    mode = 0o644 if issue == "permissions" else 0o755
                    if path == self.zip:
                        with zipfile.ZipFile(path, "w") as archive:
                            for data in entries:
                                entry = zipfile.ZipInfo(member)
                                entry.create_system = 3
                                kind = stat.S_IFLNK if issue == "linked" else stat.S_IFREG
                                entry.external_attr = (kind | mode) << 16
                                archive.writestr(entry, data)
                    else:
                        with tarfile.open(path, "w:gz") as archive:
                            for data in entries:
                                entry = tarfile.TarInfo(member)
                                entry.type = tarfile.SYMTYPE if issue == "linked" else tarfile.REGTYPE
                                entry.mode, entry.size = mode, len(data)
                                archive.addfile(entry, io.BytesIO(data))
                    with self.assertRaises(ValueError):
                        smoke.read_program(path)

    def test_release_uses_only_the_cli_and_the_four_documentation_files(self):
        for target, binary in [("x86_64-pc-windows-msvc", "urg.exe"), ("aarch64-apple-darwin", "urg")]:
            with self.subTest(target=target):
                release = self.root / target / "release"
                release.mkdir(parents=True)
                (release / binary).write_bytes(b"test program")
                (release / "unexpected").write_bytes(b"unrelated")
                license_file = self.root / "licenses.html"
                license_file.write_bytes(b"test license")
                files = package.inputs(self.root, target, binary, license_file)
                self.assertEqual(set(files), {
                    binary, "LICENSE-MIT.txt", "LICENSE-APACHE.txt", "README.txt", "THIRD-PARTY-LICENSES.html",
                })
                self.assertEqual(files[binary], b"test program")
                license_file.write_bytes(b"")
                with self.assertRaises(ValueError):
                    package.inputs(self.root, target, binary, license_file)

    def test_duplicate_unexpected_missing_and_modified_zip_entries_are_rejected(self):
        entries = list(self.files.items())
        for bad in [entries + entries[:1], entries + [("extra", b"")], entries[:1], [("urg", b"new")] + entries[1:]]:
            with self.subTest(entries=bad), warnings.catch_warnings():
                warnings.filterwarnings("ignore", message="Duplicate name:")
                with zipfile.ZipFile(self.zip, "w") as archive:
                    for name, data in bad:
                        entry = zipfile.ZipInfo(f"{self.name}/{name}")
                        entry.create_system = 3
                        mode = 0o755 if name == "urg" else 0o644
                        entry.external_attr = (stat.S_IFREG | mode) << 16
                        archive.writestr(entry, data)
                with self.assertRaises(ValueError):
                    package.verify(self.zip, self.name, self.files, "urg")

    def test_zip_symbolic_links_are_rejected_even_if_the_content_matches(self):
        entry = zipfile.ZipInfo(f"{self.name}/urg.exe")
        entry.create_system = 3
        entry.external_attr = (stat.S_IFLNK | 0o777) << 16
        with zipfile.ZipFile(self.zip, "w") as archive:
            archive.writestr(entry, b"program")
        with self.assertRaisesRegex(ValueError, "regular file"):
            package.verify(self.zip, self.name, {"urg.exe": b"program"}, "urg.exe")

    def test_zip_permissions_must_match_the_release_even_when_bytes_match(self):
        for name, mode in [("urg.exe", 0o644), ("README.txt", 0o755)]:
            with self.subTest(name=name):
                with zipfile.ZipFile(self.zip, "w") as archive:
                    entry = zipfile.ZipInfo(f"{self.name}/{name}")
                    entry.create_system = 3
                    entry.external_attr = (stat.S_IFREG | mode) << 16
                    archive.writestr(entry, b"same")
                with self.assertRaisesRegex(ValueError, "permissions"):
                    package.verify(self.zip, self.name, {name: b"same"}, "urg.exe")

    def test_locked_outputs_do_not_mix_an_old_archive_and_a_new_checksum(self):
        replace = Path.replace
        for existing in [False, True]:
            for locked in ["archive", "checksum"]:
                with self.subTest(existing=existing, locked=locked), tempfile.TemporaryDirectory() as folder:
                    archive = Path(folder) / self.tar.name
                    checksum = archive.with_name(archive.name + ".sha256")
                    blocked = archive if locked == "archive" else checksum
                    if existing:
                        archive.write_bytes(b"old archive")
                        checksum.write_bytes(b"old checksum")

                    def guarded(source, target):
                        if target == blocked:
                            raise PermissionError("locked")
                        return replace(source, target)

                    with patch.object(Path, "replace", guarded), self.assertRaisesRegex(PermissionError, "locked"):
                        package.publish(archive, self.name, self.files, "urg")
                    if existing:
                        self.assertEqual(archive.read_bytes(), b"old archive")
                        self.assertEqual(checksum.read_bytes(), b"old checksum")
                        self.assertEqual(set(archive.parent.iterdir()), {archive, checksum})
                    else:
                        self.assertEqual(list(archive.parent.iterdir()), [])

    def test_a_second_failure_during_rollback_reports_that_the_checksum_needs_rebuilding(self):
        self.tar.write_bytes(b"old archive")
        checksum = self.tar.with_name(self.tar.name + ".sha256")
        checksum.write_bytes(b"old checksum")
        replace = Path.replace

        def locked(source, target):
            if target == self.tar or source.name == "previous.sha256":
                raise PermissionError("locked")
            return replace(source, target)

        with patch.object(Path, "replace", locked), self.assertRaisesRegex(RuntimeError, "checksum rollback failed"):
            package.publish(self.tar, self.name, self.files, "urg")
        self.assertEqual(self.tar.read_bytes(), b"old archive")

    def test_an_unusable_checksum_path_does_not_replace_the_previous_archive(self):
        self.tar.write_bytes(b"previous archive")
        self.tar.with_name(self.tar.name + ".sha256").mkdir()
        with self.assertRaises(ValueError):
            package.publish(self.tar, self.name, self.files, "urg")
        self.assertEqual(self.tar.read_bytes(), b"previous archive")

    def test_tar_links_wrong_modes_and_wrong_bytes_are_rejected(self):
        for kind, mode, body in [
            (tarfile.SYMTYPE, 0o755, b""), (tarfile.REGTYPE, 0o644, b"program"), (tarfile.REGTYPE, 0o755, b"changed"),
        ]:
            with self.subTest(kind=kind, mode=mode, body=body):
                with tarfile.open(self.tar, "w:gz") as archive:
                    entry = tarfile.TarInfo(f"{self.name}/urg")
                    entry.type, entry.mode, entry.size = kind, mode, len(body)
                    archive.addfile(entry, io.BytesIO(body))
                with self.assertRaises(ValueError):
                    package.verify(self.tar, self.name, {"urg": b"program"}, "urg")

    def test_validation_failure_preserves_both_previous_outputs(self):
        self.tar.write_bytes(b"previous archive")
        checksum = self.tar.with_name(self.tar.name + ".sha256")
        checksum.write_bytes(b"previous checksum")
        with patch.object(package, "verify", side_effect=ValueError("invalid content")):
            with self.assertRaisesRegex(ValueError, "invalid content"):
                package.publish(self.tar, self.name, self.files, "urg")
        self.assertEqual(self.tar.read_bytes(), b"previous archive")
        self.assertEqual(checksum.read_bytes(), b"previous checksum")
        self.assertEqual(set(self.root.iterdir()), {self.tar, checksum})

    def test_build_remaps_paths_and_checks_the_inputs_before_replacing_previous_outputs(self):
        target = "aarch64-apple-darwin"
        dist = self.root / "dist"
        dist.mkdir()
        output = dist / f"urg-0.1.0-{target}.tar.gz"
        output.write_bytes(b"old archive")
        metadata = {
            "packages": [{"name": "urg-cli", "version": "0.1.0"}],
            "target_directory": str(self.root / "target"),
        }
        commands = []

        def capture(command, **kwargs):
            if command[0] == "rustc":
                return str(self.root / "rustc").encode()
            return json.dumps(metadata).encode()

        def run(command, **kwargs):
            commands.append((command, kwargs.get("env", {})))

        files = dict(self.files)
        with patch.object(package, "ROOT", self.root), patch.object(package, "inputs", return_value=files), \
                patch("subprocess.check_output", side_effect=capture), patch("subprocess.run", side_effect=run):
            for name, codec in [("urg", "utf-8"), ("urg", "utf-16-le"), ("README.txt", "utf-8")]:
                with self.subTest(name=name, codec=codec):
                    files[name] = str(self.root / "source.rs").encode(codec)
                    with self.assertRaisesRegex(ValueError, "Local path remains") as caught:
                        package.build(target)
                    self.assertNotIn(str(self.root), str(caught.exception))
                    if name == "urg":
                        self.assertIn("llvm-tools-preview", str(caught.exception))
                        self.assertIn("rust-objcopy", str(caught.exception))
                    else:
                        self.assertNotIn("rust-objcopy", str(caught.exception))
                    self.assertEqual(output.read_bytes(), b"old archive")
                    self.assertEqual(list(dist.iterdir()), [output])
                    files[name] = self.files[name]
            result = package.build(target)
        self.assertEqual(result, f"dist/{output.name}")
        package.verify(output, output.name[:-7], files, "urg")
        build, about = commands[-2:]
        self.assertEqual(build[0], ["cargo", "build", "--release", "--locked", "-p", "urg-cli", "--target", target])
        flags = build[1]["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
        self.assertIn(f"--remap-path-prefix={self.root}=/workspace", flags)
        self.assertIn(f"--remap-path-prefix={self.root / 'target'}=/target", flags)
        self.assertEqual(about[0][:3], ["cargo", "about", "generate"])
        self.assertIn("--locked", about[0])

    def test_command_rejects_directory_names_before_invoking_build_tools(self):
        for target in ["../../other", "x86_64-pc-windows-msvc\nextra", "", "--help", "x86_64/pc-windows-msvc"]:
            with self.subTest(target=target), patch("subprocess.run") as run:
                with self.assertRaises(ValueError):
                    package.build(target)
                run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
