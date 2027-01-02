"""Desktop distribution tests use inert bytes, never installed or downloaded executables."""

import json
from pathlib import Path
import plistlib
import struct
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_desktop as desktop


WINDOWS = desktop.Layout("x86_64-pc-windows-msvc", "0.1.0-alpha.1")
MAC = desktop.Layout("aarch64-apple-darwin", WINDOWS.version)
LINUX = desktop.Layout("x86_64-unknown-linux-gnu", WINDOWS.version)


def sample_report(layout):
    packages = []
    for chart in json.loads(desktop.read(desktop.HERE / "official.json")):
        levels = []
        for level in chart["ids"]:
            views = [{"field": field, "combo": 2, "shapes": 3} for field in ("ring", "lines")]
            levels.append({"id": level, "views": views})
        source = chart["card"]["format"]
        target = "adx" if source == "pez" else "pez"
        packages.append({
            "format": source, "audio_seconds": 163.36, "levels": levels,
            "export": {"from": chart["selected"], "to": target, "judged": 1, "fake": 0},
        })
    return {"os": layout.os, "arch": layout.arch, "version": layout.version, "packages": packages}


class DesktopArchive(unittest.TestCase):
    def setUp(self):
        tree = TemporaryDirectory()
        self.addCleanup(tree.cleanup)
        self.root = Path(tree.name).resolve()
        self.output = self.root / "build"
        self.binary = self.root / "player"
        self.binary.write_bytes(b"inert bytes")
        self.files = {WINDOWS.binary: self.binary.read_bytes(), "README.txt": b"read me"}

    def test_target_path_and_version_cannot_add_archive_members(self):
        for target in ("x86_64-unknown-linux-musl", "../x86_64-pc-windows-msvc", "i686-apple-darwin"):
            with self.assertRaises(ValueError):
                desktop.Layout(target, WINDOWS.version)
        for version in ("", "1.2", "1.0.0/../", "1.2.3\n", "1.0.0-alpha:ads"):
            with self.assertRaises(ValueError):
                desktop.Layout(WINDOWS.target, version)

    def test_input_allowlist_includes_credits_and_licenses_without_loose_media_or_debug_files(self):
        (self.root / "player.pdb").write_bytes(b"private debug file")
        expected = {
            "SOURCES.txt", "Unary/CREDITS.md", "Unary/cover.png", "THIRD-PARTY-NOTICES.txt", "fonts/NOTICE.txt",
            "LICENSES/MIT.txt", "LICENSES/Apache-2.0.txt", "LICENSES/GPL-3.0-or-later.txt",
            "LICENSES/CC-BY-4.0.txt", "LICENSES/CC-BY-SA-4.0.txt", "LICENSES/CC0-1.0.txt",
        }
        for layout in (WINDOWS, LINUX, MAC):
            files = desktop.inputs(layout, self.binary, "notice", "sources")
            prefix = f"{desktop.APP}/Resources/" if layout == MAC else ""
            members = {prefix + member for member in expected} | {layout.binary, "README.txt"}
            if layout == MAC:
                plist = f"{desktop.APP}/Info.plist"
                members.add(plist)
                info = plistlib.loads(files[plist])
                self.assertEqual(layout.binary, f'{desktop.APP}/MacOS/{info["CFBundleExecutable"]}')
                self.assertEqual(info["CFBundleVersion"], "0.1.0")
                self.assertEqual(info["CFBundlePackageType"], "APPL")
            self.assertEqual(set(files), members)
            self.assertEqual(files[layout.binary], self.binary.read_bytes())
            credits = files[prefix + "Unary/CREDITS.md"].decode("utf-8")
            for part in ("urntt", "CC BY-SA 4.0", "CC0 1.0", "Holm", "Shinyguitar", "VSCO", "cover.png"):
                self.assertIn(part, credits)
            self.assertNotIn("../../../", credits)
            self.assertNotIn("Download the packages", credits)

    def test_macos_ad_hoc_signature_covers_the_full_reconstructed_bundle_on_a_private_copy(self):
        original = desktop.inputs(MAC, self.binary, "notice", "sources")
        signature = f"{desktop.APP}/_CodeSignature/CodeResources"

        def codesign(args, check):
            self.assertTrue(check)
            self.assertEqual(args[0], "/usr/bin/codesign")
            app = args[-1]
            program = app.parent / MAC.binary
            self.assertTrue((app / "Contents/Resources/Unary/CREDITS.md").is_file())
            self.assertTrue((app / "Contents/Info.plist").is_file())
            if "--sign" in args:
                self.assertEqual(args[1:-1], ["--force", "--sign", "-", "--timestamp=none"])
                self.assertEqual(program.read_bytes(), b"inert bytes")
                program.write_bytes(b"signed")
                (app.parent / signature).parent.mkdir()
                (app.parent / signature).write_bytes(b"resources")
            else:
                self.assertEqual(args[1:-1], ["--verify", "--strict"])
                self.assertEqual(program.read_bytes(), b"signed")
                self.assertEqual((app.parent / signature).read_bytes(), b"resources")

        with patch.object(desktop.subprocess, "run", side_effect=codesign) as tool:
            files = desktop.seal_app(MAC, original)
            binary = desktop.installed(MAC, files, self.root)
            self.assertEqual(tool.call_count, 2)
            self.assertEqual(binary.read_bytes(), b"signed")
        self.assertEqual(self.binary.read_bytes(), b"inert bytes")
        self.assertNotIn(signature, original)
        self.assertEqual(set(files), set(original) | {signature})

    def test_macos_signature_failure_prevents_execution(self):
        files = desktop.inputs(MAC, self.binary, "notice", "sources")
        with patch.object(desktop.subprocess, "run", side_effect=OSError("unsealed")):
            with patch.object(desktop, "capture") as run:
                with self.assertRaisesRegex(OSError, "unsealed"):
                    desktop.smoke(MAC, files, False)
                run.assert_not_called()

    def test_dependency_exceptions_are_scoped_to_the_correct_desktop_target(self):
        base = desktop.read(desktop.ROOT / "about.toml").decode("utf-8").strip()
        for layout in (WINDOWS, LINUX, MAC):
            config = desktop.license_config(layout)
            self.assertTrue(config.startswith(base + "\n"))
            self.assertIn('[symphonia-core]\naccepted = ["MPL-2.0"]', config)
            self.assertEqual("[clipboard-win]" in config, layout == WINDOWS)
            self.assertEqual("[arrayref]" in config, layout == LINUX)

    def test_source_note_distinguishes_clean_commit_from_unverified_build(self):
        package = {"repository": "https://example.com/urg", "license": "GPL-3.0-or-later", "version": "0.1.2"}
        (self.root / "Cargo.lock").write_bytes(b"lock")
        with patch.object(desktop, "ROOT", self.root), patch.object(desktop, "capture") as git:
            plain = desktop.sources(package, WINDOWS.target)
            git.assert_not_called()
            self.assertIn("No clean Git revision", plain)
            self.assertIn(desktop.digest(b"lock"), plain)
            (self.root / ".git").mkdir()
            git.return_value = " M privatefile"
            self.assertEqual(plain, desktop.sources(package, WINDOWS.target))
            git.side_effect = ["", "a" * 40]
            clean = desktop.sources(package, WINDOWS.target)
            self.assertIn(package["repository"] + "/tree/" + "a" * 40, clean)
            self.assertNotIn(str(self.root), clean)

    def test_smoke_gets_only_the_verified_unchanged_executable_and_checksum_covers_the_whole_archive(self):
        for layout in (WINDOWS, LINUX, MAC):
            files = {layout.binary: b"player", "README.txt": b"readme"}
            output = self.output / layout.name
            with patch.object(desktop, "smoke", return_value={"self-check.json": b"{}"}) as run:
                desktop.assemble(layout, output, [], files, False)
                run.assert_called_once_with(layout, files, False)
            archive = output / layout.archive
            expected = f"{desktop.digest(archive.read_bytes())}  {layout.archive}\n".encode()
            self.assertEqual((output / (layout.archive + ".sha256")).read_bytes(), expected)
            self.assertEqual({p.name for p in output.iterdir()}, {
                layout.archive, layout.archive + ".sha256", "self-check.json",
            })
            self.assertEqual(desktop.verify(archive, layout.name, files, layout.binary), b"player")

    def test_changed_program_is_never_run_or_delivered(self):
        original = desktop.write_archive

        def change(path, name, files, binary):
            original(path, name, {**files, binary: b"changed"}, binary)

        with patch.object(desktop, "write_archive", change), patch.object(desktop, "smoke") as run:
            with self.assertRaisesRegex(ValueError, "changed release"):
                desktop.assemble(WINDOWS, self.output, [], self.files, False)
            run.assert_not_called()
        self.assertEqual(list(self.root.iterdir()), [self.binary])

    def test_failed_smoke_and_private_paths_leave_no_partial_package(self):
        with patch.object(desktop, "smoke", side_effect=ValueError("failed")):
            with self.assertRaisesRegex(ValueError, "failed"):
                desktop.assemble(WINDOWS, self.output, [], self.files, True)
        paths = [(self.root, "/workspace")]
        for file in (WINDOWS.binary, "self-check.json"):
            files = self.files.copy()
            report = {"self-check.json": b"{}"}
            (files if file == WINDOWS.binary else report)[file] = str(self.root).encode("utf-16-le")
            with patch.object(desktop, "smoke", return_value=report):
                with self.assertRaisesRegex(ValueError, "Local path"):
                    desktop.assemble(WINDOWS, self.output, paths, files, False)
        self.assertEqual(list(self.root.iterdir()), [self.binary])

    def test_preexisting_or_concurrently_created_destination_is_never_merged(self):
        def other_writer(*args):
            self.output.mkdir()
            (self.output / "other").write_bytes(b"old")
            return {}

        with patch.object(desktop, "smoke", side_effect=other_writer) as run:
            for target in (self.binary, self.output, self.output):
                with self.assertRaises(FileExistsError):
                    desktop.assemble(WINDOWS, target, [], self.files, False)
            run.assert_called_once()
        self.assertEqual([p.name for p in self.output.iterdir()], ["other"])
        self.assertEqual((self.output / "other").read_bytes(), b"old")

    def test_linked_destination_or_program_is_rejected(self):
        link = self.root / "link"
        try:
            link.symlink_to(self.output, target_is_directory=True)
        except (OSError, NotImplementedError):
            self.skipTest("Symlinks unavailable")
        with self.assertRaises(FileExistsError):
            desktop.check_destination(link)
        self.output.mkdir()
        with self.assertRaises(ValueError):
            desktop.check_destination(link / "subdirectory")
        alias = self.root / "linked"
        alias.symlink_to(self.binary)
        with self.assertRaises(ValueError):
            desktop.inputs(LINUX, alias, "notice", "source")


class InstalledPlayer(unittest.TestCase):
    def test_report_requires_both_packages_complete_views_audio_and_opposite_exports(self):
        desktop.check_report(MAC, sample_report(MAC))
        for path, value in (
            (("version",), "9.9.9"),
            (("arch",), "x86_64"),
            (("os",), "linux"),
            (("packages",), []),
            (("packages", 0, "format"), "pez"),
            (("packages", 0, "levels"), []),
            (("packages", 1, "audio_seconds"), 2),
            (("packages", 1, "levels", 0, "views", 0, "field"), "lines"),
            (("packages", 0, "levels", 0, "views", 1, "shapes"), 0),
            (("packages", 0, "levels", 0, "views", 1, "combo"), True),
            (("packages", 0, "export", "from"), "basic"),
            (("packages", 1, "export", "to"), "pez"),
            (("packages", 1, "export", "judged"), 0),
        ):
            with self.subTest(path=path):
                report = sample_report(MAC)
                target = report
                for key in path[:-1]:
                    target = target[key]
                target[path[-1]] = value
                with self.assertRaises(ValueError):
                    desktop.check_report(MAC, report)

    def test_default_check_has_no_gpu_requirement_and_does_not_allow_profile_writes(self):
        def run(binary, flag, cwd):
            self.assertEqual(binary.read_bytes(), b"inert")
            self.assertEqual(binary.parent, cwd.parent)
            self.assertEqual(list(cwd.iterdir()), [])
            if flag == "--version":
                return f"urg-player {LINUX.version}"
            self.assertEqual(flag, "--self-check")
            if profile:
                (cwd / "data").mkdir()
            return json.dumps(sample_report(LINUX))

        with patch.object(desktop, "capture", run):
            profile = False
            result = desktop.smoke(LINUX, {LINUX.binary: b"inert"}, False)
            self.assertEqual(list(result), ["self-check.json"])
            self.assertEqual(json.loads(result["self-check.json"]), sample_report(LINUX))
            profile = True
            with self.assertRaisesRegex(ValueError, "unexpected local files"):
                desktop.smoke(LINUX, {LINUX.binary: b"inert"}, False)

    def test_optional_snapshot_failure_prevents_delivery(self):
        def chunk(kind, data):
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

        header = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1280, 800, 8, 6, 0, 0, 0))
        pixel = b"\x10\x20\x30\xff"
        raw = (b"\0" + pixel * 1280) * 800
        stream = zlib.compress(raw)
        end = chunk(b"IEND", b"")
        valid = header + chunk(b"IDAT", stream[:10]) + chunk(b"IDAT", stream[10:]) + end

        def run(binary, *args, cwd):
            if args == ("--version",):
                return f"urg-player {WINDOWS.version}"
            if args == ("--self-check",):
                return json.dumps(sample_report(WINDOWS))
            self.assertEqual(args[-2], "--snapshot")
            (cwd / args[-1]).write_bytes(snapshot if args[-1] == "ring.png" else valid)

        with patch.object(desktop, "capture", run):
            files = {WINDOWS.binary: b"inert"}
            for index, snapshot in enumerate([
                b"not an image", header[:24], header + end, valid[:-1], valid + b"extra",
                valid[:-1] + bytes([valid[-1] ^ 1]),
                header + chunk(b"IDAT", stream[:-1]) + end,
                header + chunk(b"IDAT", zlib.compress(raw[:-1])) + end,
                header + chunk(b"IDAT", zlib.compress(raw + b"x")) + end,
                header + chunk(b"IDAT", zlib.compress(b"\x05" + raw[1:])) + end,
            ]):
                with self.subTest(case=index), self.assertRaisesRegex(ValueError, "PNG"):
                    desktop.smoke(WINDOWS, files, True)
            snapshot = header + chunk(b"IDAT", zlib.compress(b"\0\xff" + raw[2:])) + end
            result = desktop.smoke(WINDOWS, files, True)
            self.assertEqual(result["ring.png"], snapshot)
            self.assertEqual(result["convert.png"], valid)


if __name__ == "__main__":
    unittest.main()
