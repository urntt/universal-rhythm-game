"""Tests for the portable page builder. Running these does not require cargo or a browser."""

from base64 import b64decode
import gzip
from html.parser import HTMLParser
import json
import os
from pathlib import Path, PurePosixPath, PureWindowsPath
import re
import unittest
from unittest.mock import patch

import bundle
from bundle import web_bindings


class Page(HTMLParser):
    def __init__(self, text):
        super().__init__()
        self.bodies = {}
        self.active = None
        self.policy = None
        self.external = []
        self.feed(text)
        self.close()

    def handle_starttag(self, tag, attrs):
        attributes = dict(attrs)
        if tag == "meta" and attributes.get("http-equiv") == "Content-Security-Policy":
            self.policy = attributes["content"]
        for name in ("src", "href"):
            if name in attributes and not attributes[name].startswith(("#", "data:")):
                self.external.append(attributes[name])
        if tag in ("script", "style"):
            self.active = attributes.get("id", tag)
            self.bodies[self.active] = ""

    def handle_endtag(self, tag):
        if tag in ("script", "style"):
            self.active = None

    def handle_data(self, data):
        if self.active:
            self.bodies[self.active] += data


def inventory():
    crate = {"name": "example", "version": "0.1.0", "manifest_path": "/sensitive/manifest"}
    return {
        "crates": [{"package": crate}],
        "licenses": [{
            "id": "MIT",
            "used_by": [{"crate": crate, "path": "/sensitive/dependency"}],
            "text": "MIT License\nCopyright: example contributors",
            "source_path": "/sensitive/LICENSE",
        }],
    }


class BundleTests(unittest.TestCase):
    def test_modules_are_closed_over_local_imports(self):
        comment = "/**\n * A batch import (D181).\n */\nexport const value = 1;"
        self.assertEqual(bundle.inline_modules("main", {"main": comment}), comment)
        for code in ['import {} from "./missing.mjs";', 'import "./s.mjs";', 'import("other");']:
            with self.subTest(code=code), self.assertRaises(ValueError):
                bundle.inline_modules("main", {"main": code})
        with self.assertRaisesRegex(ValueError, "cyclic"):
            bundle.inline_modules("a.mjs", {"a.mjs": 'import {} from "./a.mjs";'})
        with self.assertRaises(ValueError):
            bundle.replace_once("a a", "a", "changed")
        with self.assertRaises(ValueError):
            bundle.assemble("", b"not a module", "")

    def test_notices_include_only_public_metadata_and_check_coverage(self):
        report = inventory()
        result = web_bindings.third_party_notices(report, '<p>Rust <a href="https://example.org">copyright</a></p>')
        self.assertNotIn("/sensitive", result)
        self.assertIn("example 0.1.0", result)
        self.assertIn("Copyright: example contributors", result)
        self.assertIn("Rust copyright (https://example.org)", result)
        report["crates"].append({"package": {"name": "another", "version": "1.0"}})
        with self.assertRaisesRegex(ValueError, "dependency list"):
            web_bindings.third_party_notices(report, "copyright")

    def test_paths_are_remapped_at_build_time_and_checked_before_inlining(self):
        path = Path.home() / "private folder" / "workspace"
        paths = [(path, "/workspace")]
        with patch.dict(os.environ, {"CARGO_ENCODED_RUSTFLAGS": "-D\x1fwarnings"}):
            env = web_bindings.build_env(paths)
        original = "-D\x1fwarnings\x1f"
        self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], original + f"--remap-path-prefix={path}=/workspace")
        for value in (str(path), path.as_posix(), str(path).replace("\\", "\\\\")):
            with self.assertRaisesRegex(ValueError, "Local path remains"):
                web_bindings.check_paths(paths, b"clean", value.encode())
        web_bindings.check_paths(paths, b"/workspace/src/main.rs")

    def test_shared_release_paths_keep_flags_and_handle_aliases_and_windows_spellings(self):
        root = Path.home() / "local build"
        with patch.dict(os.environ, {"CARGO_HOME": "cargo cache", "RUSTFLAGS": "-D warnings"}, clear=False):
            os.environ.pop("CARGO_ENCODED_RUSTFLAGS", None)
            paths = web_bindings.release_paths(root, root / "rust", root / "target")
            self.assertIn((root / "cargo cache", "/cargo"), paths)
            flags = web_bindings.build_env(paths)["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
            self.assertEqual(flags[:2], ["-D", "warnings"])
            self.assertLess(flags.index(f"--remap-path-prefix={root}=/workspace"),
                            flags.index(f"--remap-path-prefix={root / 'target'}=/target"))
            with self.assertRaises(ValueError):
                web_bindings.build_env([(root / "bad\x1fpath", "/workspace")])
        web_bindings.check_paths([(PurePosixPath("/cargo"), "/cargo")], b"/cargo/registry/src")
        path = PureWindowsPath("C:/Users/Builder Name")
        for value in ("c:/Users/Builder Name", r"C:\Users\Builder Name", r"c:\\Users\\Builder Name"):
            with self.subTest(value=value), self.assertRaises(ValueError) as error:
                web_bindings.check_paths([(path, "/home/builder")], value.encode("utf-16-le"))
            self.assertNotIn("Builder Name", str(error.exception))

    def test_page_needs_no_external_assets_and_protects_embedded_data(self):
        notices = 'An example </script><script>in a notice</script> with <unicode> 字符'
        wasm = b"\x00asm\x01\x00\x00\x00"
        bindings = "export default function init() {}"
        document = bundle.assemble(bindings, wasm, notices)
        self.assertEqual(document, bundle.assemble(bindings, wasm, notices))
        page = Page(document)
        self.assertEqual(page.external, [])
        self.assertEqual(set(page.bodies), {"script", "style", "sampleData", "workerSource", "licenseText"})
        self.assertIn("connect-src 'none'", page.policy)
        for node in ("script", "style"):
            self.assertIn(bundle.content_hash(page.bodies[node]), page.policy)
        self.assertEqual(json.loads(page.bodies["licenseText"]), notices)
        self.assertEqual(set(json.loads(page.bodies["sampleData"])), {"simai", "rpe"})
        worker = page.bodies["workerSource"]
        self.assertNotIn('from "./', worker)
        self.assertNotIn('import("./', worker)
        self.assertIn('import("data:text/javascript;base64,', worker)
        self.assertNotIn('from "./', page.bodies["script"])
        self.assertIn(bundle.encoded(web_bindings.diagnostic_module().encode()), page.bodies["script"])
        compressed = re.search(r'const compressedWasm = "([^"]+)"', worker)[1]
        self.assertEqual(gzip.decompress(b64decode(compressed)), wasm)


if __name__ == "__main__":
    unittest.main()
