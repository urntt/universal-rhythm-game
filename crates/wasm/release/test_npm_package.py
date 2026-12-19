"""Validate the npm tarball contract with inert data, without a compiler or registry."""

import io
import json
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import npm_package
import web_bindings


def sample():
    metadata = {
        "name": "urg-wasm",
        "version": "1.2.3-alpha.4",
        "description": "preview",
        "repository": "https://example.org/",
        "license": "MIT OR Apache-2.0",
        "manifest_path": "/local/manifest",
        "scripts": {"install": "unexpected"},
    }
    generated = {name: name.encode() for name in web_bindings.BINDINGS}
    generated["urg_wasm_bg.wasm"] = b"\x00asm\x01\x00\x00\x00"
    return web_bindings.Bindings(metadata, generated, "third-party notices")


class NpmPackageTests(unittest.TestCase):
    def test_only_the_expected_generated_files_are_accepted(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with self.assertRaisesRegex(ValueError, "Unexpected set"):
                web_bindings.read_bindings(root)
            for name, data in sample().files.items():
                (root / name).write_bytes(data)
            self.assertEqual(web_bindings.read_bindings(root), sample().files)
            for name, data in [("urg_wasm.js", b" "), ("urg_wasm_bg.wasm", b"invalid")]:
                with self.subTest(name=name):
                    (root / name).write_bytes(data)
                    with self.assertRaises(ValueError):
                        web_bindings.read_bindings(root)
                    (root / name).write_bytes(sample().files[name])
            (root / "extra").mkdir()
            with self.assertRaisesRegex(ValueError, "Unexpected set"):
                web_bindings.read_bindings(root)

    def test_manifest_uses_public_metadata_and_includes_every_export(self):
        output = sample()
        output.files["unused"] = b"not bundled"
        items = npm_package.files(output)
        self.assertEqual(len(items), 12)
        self.assertNotIn("unused", items)
        manifest = json.loads(items["package.json"])
        for key in ("name", "version", "description", "license", "repository"):
            self.assertEqual(manifest[key], output.package[key])
        self.assertTrue(manifest["private"])
        self.assertEqual(manifest["type"], "module")
        self.assertFalse({"scripts", "manifest_path", "dependencies"} & manifest.keys())
        self.assertEqual(manifest["types"], manifest["exports"]["."]["types"])
        for exported in manifest["exports"].values():
            for path in [exported] if isinstance(exported, str) else exported.values():
                self.assertIn(path.removeprefix("./"), items)
        self.assertEqual(items["THIRD-PARTY-NOTICES.txt"], output.notices.encode())
        self.assertIn(b"Apache License", items["LICENSE-APACHE.txt"])
        self.assertIn(b"Permission is hereby granted", items["LICENSE-MIT.txt"])
        with self.assertRaisesRegex(ValueError, "Empty"):
            npm_package.files(output._replace(notices=""))

    def test_package_repeats_without_paths_timestamps_or_owners(self):
        files = npm_package.files(sample())
        data = npm_package.pack(sample())
        self.assertEqual(data, npm_package.pack(sample()))
        with tarfile.open(fileobj=io.BytesIO(data)) as archive:
            self.assertEqual(archive.getnames(), ["package/" + key for key in sorted(files)])
            for entry in archive:
                self.assertEqual((entry.uid, entry.gid, entry.mtime), (0, 0, 0))
                self.assertEqual((entry.uname, entry.gname), ("", ""))
                self.assertEqual(entry.mode, 0o644)
                self.assertTrue(entry.isfile())
                self.assertEqual(archive.extractfile(entry).read(), files[entry.name.removeprefix("package/")])
        for wrong in [{}, {**files, "missing": b""}, {**files, "node.js": b"changed"}]:
            with self.assertRaises(ValueError):
                npm_package.verify(data, wrong)

    def test_links_and_duplicate_files_are_refused(self):
        for kinds in [[tarfile.SYMTYPE], [tarfile.REGTYPE, tarfile.REGTYPE]]:
            with self.subTest(kinds=kinds):
                data = io.BytesIO()
                with tarfile.open(fileobj=data, mode="w:gz") as archive:
                    for kind in kinds:
                        entry = tarfile.TarInfo("package/item")
                        entry.type = kind
                        archive.addfile(entry)
                with self.assertRaisesRegex(ValueError, "Unexpected"):
                    npm_package.verify(data.getvalue(), {"item": b""})

    def test_existing_output_is_not_overwritten(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "old.tgz"
            path.write_bytes(b"old")
            with patch("sys.argv", ["npm_package.py", str(path)]), patch.object(npm_package, "build") as build, \
                    patch("sys.stderr", io.StringIO()), self.assertRaises(SystemExit):
                npm_package.main()
            build.assert_not_called()
            self.assertEqual(path.read_bytes(), b"old")


if __name__ == "__main__":
    unittest.main()
