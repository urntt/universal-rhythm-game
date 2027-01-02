"""Static player distribution and cache inventory checks."""

import base64
import hashlib
import json
from pathlib import Path
import re
import sys
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import urljoin

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_web import HERE, ROOT, WASM, assemble, manifest, publish, web_bindings

sys.path.insert(0, str(ROOT / "tools"))
from player_font import FONTS, interface


def bindings():
    return web_bindings.Bindings({}, {name: name.encode() for name in WASM}, "Third-party notices")


class StaticDistribution(unittest.TestCase):
    def test_web_player_limits_extra_notices_to_shared_audio_decoders_and_keeps_the_sdk_unchanged(self):
        with TemporaryDirectory() as folder:
            config = web_bindings.license_config("urg-client", Path(folder)).read_text(encoding="utf-8")
            self.assertTrue(config.startswith((ROOT / "about.toml").read_text(encoding="utf-8").strip() + "\n"))
            self.assertIn('[symphonia-codec-vorbis]\naccepted = ["MPL-2.0"]', config)
            self.assertIn('[symphonia-format-ogg]\naccepted = ["MPL-2.0"]', config)
            for name in ("codec-aac", "codec-pcm", "bundle-mp3", "bundle-flac", "format-riff", "format-isomp4"):
                self.assertIn(f'[symphonia-{name}]\naccepted = ["MPL-2.0"]', config)
            for name in ("codec-adpcm", "codec-alac", "format-mkv", "format-caf"):
                self.assertNotIn(f"[symphonia-{name}]", config)
            self.assertNotIn("[option-ext]", config)
            self.assertEqual(web_bindings.license_config("urg-wasm", Path(folder)), ROOT / "about.toml")

    def test_all_modules_and_their_dependencies_are_in_the_right_download_group(self):
        files, assets = assemble(bindings())
        self.assertEqual(set(files), set(assets) | {"sw.js"})
        self.assertNotIn(b"__URG_ASSETS__", files["sw.js"])
        modules = {path.name for path in (HERE / "web").glob("*.mjs")}
        self.assertTrue(modules.issubset(files))
        for name, file in files.items():
            if name.endswith(".mjs"):
                allowed = {"shell", assets[name]["group"]}
                for dependency in re.findall(r'from "\./([^"]+)"', file.decode()):
                    self.assertIn(assets[dependency]["group"], allowed, (name, dependency))
                for lazy in re.findall(r'import\("\./([^"]+)"\)', file.decode()):
                    self.assertIn(lazy, assets)
        for name, asset in assets.items():
            self.assertEqual(len(files[name]), asset["size"])
            digest = base64.b64decode(asset["integrity"].removeprefix("sha256-"))
            self.assertEqual(digest, hashlib.sha256(files[name]).digest())
        app = json.loads(files["manifest.webmanifest"])
        self.assertEqual(app["display"], "standalone")
        self.assertEqual(app["start_url"], "./")
        for icon in app["icons"]:
            self.assertEqual(assets[icon["src"].removeprefix("./")]["group"], "shell")

    def test_home_screen_icons_ship_with_relative_addresses_and_the_declared_pixel_sizes(self):
        files, assets = assemble(bindings())
        icons = json.loads(files["manifest.webmanifest"])["icons"]
        rasters = {}
        for icon in icons:
            if icon["type"] != "image/png":
                continue
            self.assertTrue(icon["src"].startswith("./"))
            name = icon["src"][2:]
            self.assertEqual(assets[name]["group"], "shell")
            data = files[name]
            self.assertTrue(data.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"))
            width = int.from_bytes(data[16:20], "big")
            height = int.from_bytes(data[20:24], "big")
            self.assertEqual(icon["sizes"], f"{width}x{height}")
            self.assertEqual(width, height)
            rasters[icon.get("purpose", "any"), width] = icon["src"]
        self.assertEqual(set(rasters), {("any", 192), ("any", 512), ("maskable", 512)})
        apple = re.search(r'<link rel="apple-touch-icon" href="([^"]+)"', files["index.html"].decode())
        self.assertIsNotNone(apple)
        self.assertEqual(apple[1], rasters["maskable", 512])

    def test_installed_copies_have_distinct_ids_and_scopes_without_a_build_time_base_path(self):
        files, _ = assemble(bindings())
        app = json.loads(files["manifest.webmanifest"])
        origin = "https://example.invalid/"
        for path in ("", "player/", "another/preview/"):
            base = origin + path
            start = urljoin(base, app["start_url"])
            # Unlike start_url and scope, an explicit manifest id is relative to the origin.
            identifier = urljoin(origin, app["id"]) if "id" in app else start
            self.assertEqual(identifier, base)
            self.assertEqual(urljoin(base, app["scope"]), base)

    def test_desktop_and_web_share_the_same_conversion_explanations(self):
        files, assets = assemble(bindings())
        self.assertEqual(assets["messages.mjs"]["group"], "converter")
        messages = json.loads((ROOT / "assets" / "i18n" / "diagnostics.zh-CN.json").read_bytes())
        source = files["messages.mjs"].decode().removeprefix("export const explanations = ").removesuffix(";\n")
        self.assertEqual(json.loads(source), messages)
        converter = ROOT / "crates" / "converter" / "src"
        for direction in ("lines_to_ring", "ring_to_lines"):
            implementation = converter / f"{direction}.rs"
            codes = set(re.findall(r'"(convert\.[a-z_]+)"', implementation.read_text(encoding="utf-8")))
            self.assertTrue(codes)
            self.assertTrue(codes.issubset(messages), codes - messages.keys())
        strategy = (converter / "lib.rs").read_text(encoding="utf-8")
        check_export = strategy.split("pub fn check_export(", 1)[1].split("\n    }", 1)[0]
        codes = set(re.findall(r'"([a-z0-9_]+\.export\.[a-z0-9_]+)"', check_export))
        self.assertTrue(codes)
        self.assertTrue(codes.issubset(messages), codes - messages.keys())
        for code in codes:
            self.assertRegex(messages[code], r"[\u4e00-\u9fff]", code)

    def test_output_and_package_messages_include_non_strict_diagnostics(self):
        files, _ = assemble(bindings())
        source = files["messages.mjs"].decode().removeprefix("export const explanations = ").removesuffix(";\n")
        messages = json.loads(source)
        pattern = re.compile(r'"([a-z0-9_]+\.(?:export|pack)\.[a-z0-9_]+)"')
        # These shared helpers build their diagnostic names from the writer's prefix.
        loss = re.compile(r'(?:animation::([a-z_]+)_loss|meter::loss)\(\s*"([a-z0-9_]+)"')
        codes = set()
        for path in (ROOT / "crates").glob("**/src/**/*.rs"):
            implementation = path.read_text(encoding="utf-8")
            codes.update(pattern.findall(implementation))
            for kind, prefix in loss.findall(implementation):
                suffix = {"screen_offset": "offset_axes", "": "meters"}.get(kind, kind)
                codes.add(f"{prefix}.export.{suffix}")
        self.assertIn("rpe.export.expression", codes)
        self.assertIn("pbc.export.offset_axes", codes)
        self.assertIn("pgr.export.meters", codes)
        self.assertIn("urc.pack.missing_resource", codes)
        self.assertIn("pbc.export.speed_curve", codes)
        self.assertTrue(codes.issubset(messages), codes - messages.keys())
        for code in codes:
            self.assertRegex(messages[code], r"[\u4e00-\u9fff]", code)

    def test_static_build_embeds_shared_options_without_browser_json_imports(self):
        files, assets = assemble(bindings())
        self.assertEqual(assets["options.mjs"]["group"], "shell")
        data = files["options.mjs"].decode().removeprefix("export default ").removesuffix(";\n")
        self.assertEqual(json.loads(data), json.loads((HERE / "web/options.json").read_bytes()))

    def test_official_index_matches_both_offline_sample_packages(self):
        files, assets = assemble(bindings())
        self.assertEqual(assets["official.mjs"]["group"], "shell")
        source = files["official.mjs"].decode().removeprefix("export const official = ").removesuffix(";\n")
        entries = json.loads(source)
        self.assertEqual(entries, json.loads((HERE / "official.json").read_bytes()))
        self.assertEqual({entry["card"]["format"] for entry in entries}, {"adx", "pez"})
        for entry in entries:
            [original] = entry["package"]["files"]
            data = files["samples/" + original["name"]]
            self.assertEqual(len(data), original["bytes"])
            self.assertEqual(hashlib.sha256(data).hexdigest(), original["hash"])
            pairs = json.dumps([[original["name"], original["hash"]]], separators=(",", ":"))
            self.assertEqual(hashlib.sha256(pairs.encode()).hexdigest(), entry["card"]["id"])
            self.assertEqual(len(entry["card"]["levels"]), len(entry["ids"]))
            self.assertIn(entry["selected"], entry["ids"])

    def test_interface_fonts_cover_the_current_localized_strings_and_have_verified_bytes(self):
        manifest = json.loads((FONTS / "coverage.json").read_bytes())
        included = set("".join(manifest["interface"]))
        self.assertTrue(set("URG播放器转换") <= included)
        missing = interface() - included
        self.assertFalse(missing, "Update the URG interface subsets: " + "".join(sorted(missing)))
        self.assertEqual(set(manifest["sha256"]), {"urg-interface.woff2", "urg-interface.ttf"})
        for name, digest in manifest["sha256"].items():
            self.assertEqual(hashlib.sha256((FONTS / name).read_bytes()).hexdigest(), digest)

    def test_browser_keeps_only_the_small_subset_and_its_notice_in_the_offline_shell(self):
        files, assets = assemble(bindings())
        for name in ("fonts/NOTICE.txt", "fonts/urg-interface.woff2"):
            self.assertEqual(assets[name]["group"], "shell")
            self.assertEqual(files[name], (ROOT / "assets" / name).read_bytes())
        self.assertIn(b"SIL OPEN FONT LICENSE", files["fonts/NOTICE.txt"])
        self.assertIn(b"./fonts/urg-interface.woff2", files["style.css"])
        self.assertTrue(files["fonts/urg-interface.woff2"].startswith(b"wOF2"))
        self.assertFalse(any(name.endswith(".ttf") for name in files))

    def test_samples_and_license_notices_are_separate_from_application_code(self):
        files, assets = assemble(bindings())
        names = {name for name, item in assets.items() if item["group"] == "samples"}
        self.assertEqual(names, {"samples/Unary.adx", "samples/Unary.pez"})
        for name in names:
            self.assertEqual(files[name], (ROOT / "assets/songs/unary" / Path(name).name).read_bytes())
        self.assertIn(b"CC BY-SA 4.0", files["samples/README.md"])
        self.assertIn(b"CC0 1.0", files["samples/README.md"])
        self.assertEqual(files["THIRD-PARTY-NOTICES.txt"].decode(), bindings().notices)
        self.assertIn("LICENSES/GPL-3.0-or-later.txt", files)
        self.assertIn("LICENSES/CC-BY-4.0.txt", files)
        self.assertNotIn("pkg/urg_client.d.ts", files)

    def test_invalid_inventories_and_existing_output_are_rejected(self):
        with self.assertRaises(ValueError):
            manifest({"one": {"empty": b""}})
        with self.assertRaises(ValueError):
            manifest({"one": {"file": b"1"}, "two": {"file": b"2"}})
        with TemporaryDirectory() as folder:
            site = Path(folder) / "player"
            publish(site, {"index.html": b"old", "pkg/chart.js": b"module"})
            with self.assertRaises(FileExistsError):
                publish(site, {"index.html": b"new"})
            self.assertEqual((site / "index.html").read_bytes(), b"old")
            self.assertEqual((site / "pkg/chart.js").read_bytes(), b"module")

    def test_the_binding_check_rejects_mixed_sdk_and_client_files(self):
        expected = [name.replace("urg_wasm", "urg_client") for name in web_bindings.BINDINGS]
        with TemporaryDirectory() as folder:
            root = Path(folder)
            for name in expected:
                data = b"\0asm\x01\0\0\0" if name.endswith(".wasm") else name.encode()
                (root / name).write_bytes(data)
            self.assertEqual(set(web_bindings.read_bindings(root, expected)), set(expected))
            (root / "urg_wasm.js").write_bytes(b"another module")
            with self.assertRaises(ValueError):
                web_bindings.read_bindings(root, expected)


if __name__ == "__main__":
    unittest.main()
