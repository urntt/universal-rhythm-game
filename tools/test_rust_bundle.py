"""Check the layout and isolation of distributable Rust source bundles."""

import io
from pathlib import Path
import tarfile
import tempfile
import unittest

from check_rust_packages import bundle, unpack


class RustBundle(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.archive = self.root / "urg-rust.tar.gz"

    def test_only_requested_files_are_copied_in_stable_order(self):
        source = self.root / "consumer" / "src" / "main.rs"
        source.parent.mkdir(parents=True)
        source.write_bytes(b"fn main() {}")
        manifest = self.root / "consumer" / "Cargo.toml"
        manifest.write_bytes(b"[package]")
        (self.root / "consumer" / "local.txt").write_bytes(b"do not distribute")
        bundle(self.archive, self.root, [source, manifest])
        other = self.root / "other.tar.gz"
        bundle(other, self.root, [manifest, source])
        self.assertEqual(self.archive.read_bytes(), other.read_bytes())
        output = self.root / "unpacked"
        extracted = unpack(self.archive, output, "urg-rust")
        self.assertEqual([item.relative_to(output).as_posix() for item in extracted],
                         ["urg-rust/consumer/Cargo.toml", "urg-rust/consumer/src/main.rs"])
        self.assertEqual([item.read_bytes() for item in extracted], [manifest.read_bytes(), source.read_bytes()])
        with self.assertRaises(FileExistsError):
            bundle(self.archive, self.root, [source])

    def test_unsafe_paths_links_and_duplicates_are_rejected(self):
        for index, name in enumerate(["bad/file", "pkg/../file", "pkg/a\\b", "pkg/C:/file", "pkg/link", "pkg/dup"]):
            with self.subTest(name=name):
                with tarfile.open(self.archive, "w:gz") as target:
                    entry = tarfile.TarInfo(name)
                    if name == "pkg/link":
                        entry.type = tarfile.SYMTYPE
                        entry.linkname = "../outside"
                    target.addfile(entry, io.BytesIO())
                    if name == "pkg/dup":
                        target.addfile(entry, io.BytesIO())
                with self.assertRaises((ValueError, FileExistsError)):
                    unpack(self.archive, self.root / str(index), "pkg")


if __name__ == "__main__":
    unittest.main()
