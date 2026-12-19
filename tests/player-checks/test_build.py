"""Exercise the complete player check kit with a local build of urg."""

from copy import deepcopy
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import patch
from xml.etree import ElementTree

import build
from reference import CASES, TRACKS, at
from verify import check_judgments, check_media, check_timing, files_in


class KitTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        exe = "urg.exe" if os.name == "nt" else "urg"
        binary = Path(os.getenv("CARGO_TARGET_DIR", build.ROOT / "target")) / "debug" / exe
        work = tempfile.TemporaryDirectory()
        cls.addClassCleanup(work.cleanup)
        cls.site = Path(work.name) / "kit with spaces"
        cls.binary = Path(os.getenv("URG_BIN", binary)).resolve()
        build.build(cls.binary, cls.site)
        cls.data = json.loads((cls.site / "checks.json").read_text(encoding="utf-8"))
        cls.runner = build.Runner(cls.binary, cls.site)

    def parsed(self, name):
        return json.loads(self.runner.call("import", name, "-o", "-"))["charts"][0]

    def test_existing_output_and_failed_build_keep_previous_files(self):
        old = (self.site / "checks.json").read_bytes()
        with self.assertRaisesRegex(ValueError, "already exists"):
            build.build(self.binary, self.site)
        missing = self.site.parent / "not-published"
        with patch.object(build, "digest", return_value="damaged"):
            with self.assertRaisesRegex(ValueError, "changed audio fixture"):
                build.build(self.binary, missing)
        self.assertFalse(missing.exists())
        self.assertEqual([self.site], list(self.site.parent.iterdir()))
        self.assertEqual(old, (self.site / "checks.json").read_bytes())

    def test_viewer_lists_local_cases_and_embeds_the_same_data(self):
        html = (self.site / "index.html").read_text(encoding="utf-8")
        encoded = html.split('id="results">', 1)[1].split("</script>", 1)[0]
        self.assertNotIn("<", encoded)
        self.assertEqual(json.loads(encoded), self.data)
        self.assertIn("default-src 'none'", html)
        for asset in re.findall(r'(?:src|href)="([^"#]+)"', html):
            self.assertTrue((self.site / asset).is_file(), asset)
        self.assertEqual([c[1] for c in CASES], [c["name"] for c in self.data["cases"]])
        self.assertEqual(set(TRACKS), set(self.data["sources"]))
        self.assertEqual(11, len(self.data["cases"]))
        for item in self.data["cases"]:
            self.assertTrue((self.site / item["report"]).is_file())
            self.assertTrue((self.site / item["file"]).is_file())
            self.assertNotIn("--keep-source", item["command"])
            self.assertRegex(item["fingerprint"], "^[0-9a-f]{64}$")
            self.assertEqual(len(self.data["sources"][item["source"]]["onsets"]), item["timing"]["count"])
        self.assertNotIn(str(self.site).replace("\\", "/"), html.replace("\\\\", "/"))
        self.assertNotIn(str(build.ROOT).replace("\\", "/"), html.replace("\\\\", "/"))

    def test_all_comparison_frames_are_standalone_images(self):
        paths = set()
        for item in [*self.data["sources"].values(), *self.data["cases"]]:
            self.assertEqual(len(item["frames"]), 8)
            for name in item["frames"]:
                paths.add(name)
                root = ElementTree.parse(self.site / name).getroot()
                self.assertEqual(root.tag, "{http://www.w3.org/2000/svg}svg")
                for node in root.iter():
                    self.assertNotIn(node.tag.split("}")[-1], {"script", "foreignObject", "image"})
                    for attr in node.attrib:
                        self.assertFalse(attr.lower().startswith("on") or attr.endswith("href"))
        self.assertEqual(104, len(paths))

    def test_manifest_contains_every_asset_and_no_local_paths(self):
        sums = (self.site / "SHA256SUMS").read_text(encoding="ascii").splitlines()
        paths = {path.relative_to(self.site).as_posix(): path for path in self.site.rglob("*") if path.is_file()}
        del paths["SHA256SUMS"]
        self.assertEqual(len(sums), len(paths))
        for line in sums:
            checksum, name = line.split("  ", 1)
            self.assertEqual(checksum, sha256(paths.pop(name).read_bytes()).hexdigest())
        self.assertFalse(paths)

    def test_timing_is_measured_against_the_authored_chart(self):
        self.assertEqual(float(at("rpe", 5)), 1.995)
        self.assertEqual(float(at("simai", 24)), 11.9)
        cases = {entry["id"]: entry for entry in self.data["cases"]}
        self.assertEqual(cases["rpe-pbc-pez"]["timing"]["max_ms"], 0.5)
        self.assertEqual(cases["rpe-pez"]["timing"]["max_ms"], 0)
        self.assertEqual(cases["simai-adx"]["timing"]["count"], 31)
        self.assertEqual(cases["rpe-ring"]["timing"]["count"], 7)

    def test_missing_chord_member_is_not_hidden_by_the_other_key(self):
        chart = self.parsed("out/simai-best.pez")
        notes = chart["lines"]["lines"][0]["notes"]
        chord = [n for n in notes if n["beat"] == "10" and n["kind"] == "tap"]
        self.assertEqual(2, len(chord))
        chord[0]["position_x"] = chord[1]["position_x"]
        with self.assertRaisesRegex(ValueError, "chord"):
            check_timing("simai", "rpe", chart)

    def test_wrong_hold_end_is_detected_in_both_gameplay_modes(self):
        for path in ("out/rpe-ring", "out/simai-again", "out/simai-presentation.pez", "out/rpe-pbc.pez"):
            with self.subTest(path=path):
                chart = self.parsed(path)
                track = "simai" if "simai" in path else "rpe"
                if "ring" in chart:
                    hold = next(n for n in chart["ring"]["notes"] if n["type"] == "hold")
                    hold["duration"] = {"seconds": "1/1000"}
                else:
                    notes = [n for line in chart["lines"]["lines"] for n in line["notes"]]
                    hold = next(n for n in notes if n["kind"] == "hold")
                    hold["end_beat"] = hold["beat"]
                with self.assertRaisesRegex(ValueError, "hold"):
                    check_timing(track, "pbc" if "pbc" in path else track, chart)

    def test_wrong_side_and_unexpected_fake_note_fail(self):
        chart = self.parsed("out/rpe.pez")
        notes = chart["lines"]["lines"][0]["notes"]
        below = next(n for n in notes if n["side"] == "below")
        below["side"] = "above"
        with self.assertRaisesRegex(ValueError, "side"):
            check_timing("rpe", "rpe", chart)
        below["side"] = "below"
        with self.assertRaisesRegex(ValueError, "fake"):
            check_timing("rpe", "pgr", chart)

    def test_changed_media_is_not_accepted_even_if_the_name_is_right(self):
        folder = self.site / "out/simai-again"
        files = files_in(folder)
        files["track.ogg"] = b"distorted"
        with patch("verify.files_in", return_value=files):
            with self.assertRaisesRegex(ValueError, "changed media"):
                check_media(folder, self.site / "work/simai", "simai")

    def test_overlapping_hold_must_stay_identifiable(self):
        source = deepcopy(self.data["sources"]["simai"])
        great = next(j for j in source["judgments"] if j["grade"] == "great_2")
        great["id"] += 1
        with self.assertRaisesRegex(ValueError, "overlapping hold"):
            check_judgments("simai", source["chart"], source)


if __name__ == "__main__":
    unittest.main()
