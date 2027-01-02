"""Exercise the complete player check kit with a local build of urg."""

from copy import deepcopy
from fractions import Fraction
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import patch
from xml.etree import ElementTree

import autoplay
import build
import burst
import grid
import motion
import pixels
import probe
import unary
from reference import CASES, SONG_SECONDS, TRACKS, at, markers
from verify import check_audio
from verify import check_judgments, check_media, check_readback, check_saved_package, check_timing, files_in


class AudioTests(unittest.TestCase):
    def test_truncated_or_nonfinite_pcm_cannot_pass_onset_checks(self):
        rate = 1000
        samples = [0.0] * (rate * SONG_SECONDS * 2)
        for channel, t, _ in markers("simai"):
            samples[round(t * rate) * 2 + channel] = 0.1
        self.assertEqual(check_audio("simai", samples, rate), [32, 31])
        with self.assertRaisesRegex(ValueError, "frame count"):
            check_audio("simai", samples[:-2], rate)
        for invalid in (float("nan"), float("inf"), -float("inf")):
            samples[5] = invalid
            with self.assertRaisesRegex(ValueError, "non-finite"):
                check_audio("simai", samples, rate)


class AutoplayTests(unittest.TestCase):
    def setUp(self):
        self.expected = {
            "offset": 0.25, "fake": 2,
            "hits": [[0, "tap", 0.25, 0.25], [0, "drag", 1, 1], [1, "hold", 0.625, 1]],
            "runs": [{"hz": 8, "scores": [[2, 1, 333333], [8, 3, 1000000]]}],
        }
        self.actual = {
            "offset": 0.25, "fake": 2, "hz": 8, "ticks": 12,
            "hits": [[0, "tap", 0, 0, 0, 0], [1, "hold", 0.375, 0.75, 5, 8], [0, "drag", 0.75, 0.75, 8, 8]],
            "scores": [[0, 1, 333333], [8, 3, 1000000]],
            "count": 3, "combo": 3, "score": 1000000, "accuracy": 1, "grades": [3, 0, 0, 0],
        }

    def compare(self):
        return autoplay.compare(self.expected, [self.actual], "pbc", (8,))["checks"][0]

    def test_a_zero_time_note_is_reported_separately_from_a_chord_split_by_rounding(self):
        result = self.compare()
        self.assertEqual((result["early_onsets"], result["adjacent"]), (1, 0))
        self.actual["hits"][2][2:] = [0.7500001, 0.7500001, 9, 9]
        self.actual["scores"][1:] = [[8, 2, 666667], [9, 3, 1000000]]
        self.assertEqual(self.compare()["adjacent"], 1)
        self.actual["hits"][2][2:4] = [0.751, 0.751]
        with self.assertRaisesRegex(ValueError, "time difference"):
            self.compare()

    def test_the_opening_note_keeps_its_original_song_time_and_waits_for_the_intro(self):
        result = {"checks": [self.compare()]}
        with self.assertRaisesRegex(ValueError, "during the song intro"):
            autoplay.check_opening(self.expected, result, 0.25)
        result["checks"][0]["early_onsets"] = 0
        autoplay.check_opening(self.expected, result, 0.25)
        with self.assertRaisesRegex(ValueError, "moved"):
            autoplay.check_opening(self.expected, result, 0.24)

    def test_a_perfect_final_score_cannot_hide_a_wrong_hold_head_tail_or_intermediate_combo(self):
        for index in [4, 5]:
            self.actual["hits"][1][index] -= 1
            with self.assertRaisesRegex(ValueError, "autoplay update"):
                self.compare()
            self.actual["hits"][1][index] += 1
        for scores in (self.expected["runs"][0]["scores"], self.actual["scores"]):
            scores[0][1] += 1
            with self.assertRaisesRegex(ValueError, "wrong score or combo"):
                self.compare()
            scores[0][1] -= 1

    def test_another_line_a_counted_fake_or_a_missing_update_rate_fails(self):
        for key, replacement in (("fake", 1), ("hz", 30), ("grades", [2, 1, 0, 0]), ("count", 2)):
            with self.subTest(key=key), self.assertRaises(ValueError):
                autoplay.compare(self.expected, [{**self.actual, key: replacement}], "pbc", (8,))
        self.actual["hits"][1][0] = 2
        with self.assertRaisesRegex(ValueError, "line or gesture"):
            self.compare()


class BurstTests(unittest.TestCase):
    def test_firework_progress_is_continuous_across_the_tempo_change(self):
        self.assertEqual(burst.pose(1000), (0, 0))
        self.assertEqual(burst.pose(1062.5), (0, 128))
        self.assertAlmostEqual(burst.pose(1500)[0], 82.1253254828895)
        self.assertAlmostEqual(burst.pose(1500)[1], 34.34146341463415)
        self.assertEqual(burst.pose(1661), (90, 0))

    def test_dark_missing_and_truncated_firework_frames(self):
        empty = bytes(grid.WIDTH // burst.STRIDE * (grid.HEIGHT // burst.STRIDE) * 3)
        self.assertEqual(burst.check_frame(1700, empty), 0)
        with self.assertRaisesRegex(ValueError, "firework line 0"):
            burst.check_frame(1500, empty)
        with self.assertRaisesRegex(ValueError, "between rays"):
            burst.check_frame(950, b"\x01" * len(empty))
        with self.assertRaisesRegex(ValueError, "buffer size"):
            burst.check_frame(1500, empty[:-1])


class PixelTests(unittest.TestCase):
    def setUp(self):
        self.tap = {
            "kind": "tap", "x": 2.5, "y": 2.5, "width": 30, "height": 80, "rotation": 0,
            "mirrored": False, "hold": None, "opacity": 1,
        }
        self.center = pixels.COLUMNS * (pixels.ROWS // 2) + pixels.COLUMNS // 2

    def test_sampling_grid_covers_motion_and_the_end_of_the_chart(self):
        self.assertEqual(len(pixels.render_times("rpe")), 31)
        self.assertEqual(len(pixels.render_times("simai")), 61)
        for time in (450, 500, 550, 9500, 13320):
            self.assertIn(time, pixels.render_times("simai"))

    def test_unary_grid_includes_both_sides_of_the_last_hold_and_the_external_height_limit(self):
        self.assertEqual(list(unary.TIMES), sorted(set(unary.TIMES)))
        for anchor in (unary.FIRST, unary.LATE_ONSET, unary.ONSET, unary.ONSET + 1000,
                       unary.RELEASE, unary.RELEASE + 1000):
            self.assertIn(anchor - 1, unary.TIMES)
            self.assertIn(anchor, unary.TIMES)
        self.assertIn(unary.ONSET + 1, unary.TIMES)
        self.assertIn(unary.RELEASE + 1, unary.TIMES)
        unary.check_hold(unary.ONSET, {"hold": 1})
        unary.check_hold(unary.RELEASE, {"hold": 0})
        with self.assertRaisesRegex(ValueError, "missing final"):
            unary.check_hold(unary.RELEASE - 1, {"hold": 0})
        with self.assertRaisesRegex(ValueError, "unreleased"):
            unary.check_hold(unary.RELEASE, {"hold": 1})

    def test_opening_checks_the_original_touch_even_if_two_renderers_agree(self):
        self.assertTrue(set(unary.INTRO) <= set(unary.TIMES))
        self.assertIn(1555, unary.INTRO)
        self.assertIn(1563, unary.INTRO)

        def square(ms, radius, b7=None, *, plain=False):
            notes = []
            for cx, cy, r, onset in ((0, 37.5, radius, 2361), (337.5, -30, b7, 2655.118)):
                if r is None:
                    continue
                offsets = [(0, r)] if plain or ms >= onset else [(0, r), (0, -r), (-r, 0), (r, 0)]
                notes.extend({**self.tap, "kind": "drag", "x": cx + x, "y": cy + y} for x, y in offsets)
            return {"ms": ms, "notes": notes}

        for name in ("rpe.pez", "pbc.pez", "pec.pez"):
            unary.check_opening(name, {"ms": 1555, "notes": []})
            unary.check_opening(name, square(1563, 52.65))
            unary.check_opening(name, square(1961, 50.56, 52.61))
            unary.check_opening(name, square(2360, 36.51, 48.58))
            with self.assertRaisesRegex(ValueError, "too early"):
                unary.check_opening(name, square(1555, 52.65))
            doubled = square(1961, 50.56, 52.61)
            doubled["notes"] *= 2
            with self.assertRaisesRegex(ValueError, "extra"):
                unary.check_opening(name, doubled)
        for name in ("rpe.pez", "pec.pez", "pbc.pez", "pgr.pez", "via-pgr.pez"):
            with self.assertRaisesRegex(ValueError, "wrong C touch"):
                unary.check_opening(name, square(2360, 52.65))
        one = square(1961, 50.56, 52.61, plain=True)
        for name in ("pgr.pez", "via-pgr.pez"):
            unary.check_opening(name, one)
            with self.assertRaisesRegex(ValueError, "extra"):
                unary.check_opening(name, square(1961, 50.56, 52.61))
            away = {**one["notes"][0], "x": 250, "y": 420}
            with self.assertRaisesRegex(ValueError, "too early"):
                unary.check_opening(name, {"ms": 0, "notes": [away]})
            unary.check_opening(name, {"ms": 0, "notes": [{**away, "opacity": 0}]})
        with self.assertRaisesRegex(ValueError, "wrong C touch"):
            unary.check_opening("pec.pez", one)

        for name in ("rpe.pez", "pbc.pez", "pec.pez", "pgr.pez", "via-pgr.pez"):
            plain = "pgr" in name
            with self.subTest(name=name):
                for ms, c, b7 in ((1851, 51.88, None), (1859, 51.81, 52.65), (2362, 36.45, 48.53),
                                   (2654, None, 36.52), (2657, None, 36.45)):
                    self.assertIn(ms, unary.TIMES)
                    frame = square(ms, c, b7, plain=plain)
                    unary.check_opening(name, frame)
                    frame["notes"].append({**self.tap, "kind": "drag", "x": 255, "y": 350, "opacity": 0.1})
                    with self.assertRaisesRegex(ValueError, "extra"):
                        unary.check_opening(name, frame)
                with self.assertRaisesRegex(ValueError, "wrong B7 touch"):
                    unary.check_opening(name, square(1961, 50.56, 10, plain=plain))
                late = square(2362, 36.45, 48.53, plain=plain)
                late["notes"].append({**self.tap, "kind": "drag", "x": -36.45, "y": 37.5})
                with self.assertRaisesRegex(ValueError, "extra"):
                    unary.check_opening(name, late)

    def test_the_stored_pbc_onset_does_not_excuse_a_wrong_frame_on_either_side(self):
        previous = {"ms": unary.LATE_ONSET, "notes": [self.tap]}
        current = {"ms": unary.LATE_ONSET, "notes": []}
        empty = bytes(pixels.COLUMNS * pixels.ROWS * 3)
        exact = bytearray(empty)
        for i in range(self.center - 2, self.center + 3):
            exact[i * 3:i * 3 + 3] = bytes(pixels.COLORS["tap"])
        exact = bytes(exact)
        hits, differences = unary.compare_onset(previous, current, exact, empty, 1e-6)
        self.assertEqual(hits["empty"], pixels.COLUMNS * pixels.ROWS)
        self.assertEqual(differences, 5)
        for before, after in ((empty, empty), (exact, exact), (empty, exact), (exact, b"")):
            with self.subTest(missing=len(after) == 0), self.assertRaises(ValueError):
                unary.compare_onset(previous, current, before, after, 1e-6)
        previous["ms"] = current["ms"] = unary.ONSET
        self.assertEqual(unary.compare_onset(previous, current, empty, empty, -1e-6)[1], 0)
        for before, after in ((exact, empty), (empty, exact)):
            with self.assertRaises(ValueError):
                unary.compare_onset(previous, current, before, after, -1e-6)

    def test_a_wrong_gesture_or_timestamp_cannot_shift_the_reference_frame(self):
        for codec, ms, kind, time, sign in (
            ("pec", unary.FIRST, "drag", 2.3610000049366673, 1),
            ("pbc", unary.FIRST, "drag", 2.3610000610351562, 1),
            ("pbc", unary.LATE_ONSET, "hold", 152.94900512695312, 1),
            ("pbc", unary.ONSET, "hold", 160.00799560546875, -1),
        ):
            event = {"kind": kind, "time": time}
            self.assertGreater(sign * unary.onset_delta(codec, ms, event), 0)
            for change in ({"kind": "tap"}, {"time": ms / 1000}):
                with self.assertRaises(ValueError):
                    unary.onset_delta(codec, ms, {**event, **change})

    def test_rotation_and_hold_caps_follow_the_pose(self):
        vertical = dict(self.tap, rotation=90)
        standing = pixels.footprints([vertical])
        self.assertEqual(standing[self.center + 2 * pixels.COLUMNS], "tap")
        self.assertNotIn(self.center + 2, standing)
        hold = dict(self.tap, kind="hold", hold={"length": 100, "head": True})
        body = pixels.footprints([hold])
        self.assertEqual(body[self.center - pixels.COLUMNS], "hold")
        self.assertEqual(body[self.center + 21 * pixels.COLUMNS], "hold")
        hold["hold"]["head"] = False
        hold["mirrored"] = True
        mirrored = pixels.footprints([hold])
        self.assertNotIn(self.center + pixels.COLUMNS, mirrored)
        self.assertEqual(mirrored[self.center - 21 * pixels.COLUMNS], "hold")

    def test_border_overlaps_and_partial_opacity_are_excluded(self):
        self.assertIsNone(pixels.footprints([self.tap])[self.center + 3])
        self.assertIsNone(pixels.footprints([self.tap, self.tap])[self.center])
        self.assertIsNone(pixels.footprints([dict(self.tap, opacity=0.75)])[self.center])

    def test_missing_unexpected_and_recolored_sprites_cannot_pass(self):
        frame = {"ms": 120, "notes": [self.tap]}
        rgb = bytearray(pixels.COLUMNS * pixels.ROWS * 3)
        for i in range(self.center - 2, self.center + 3):
            rgb[i * 3:i * 3 + 3] = bytes(pixels.COLORS["tap"])
        self.assertEqual(pixels.compare_frame(frame, bytes(rgb))["tap"], 5)
        for i, color in ((self.center, bytes(3)), (self.center, pixels.COLORS["hold"]), (0, pixels.COLORS["tap"])):
            wrong = rgb.copy()
            wrong[i * 3:i * 3 + 3] = bytes(color)
            with self.assertRaisesRegex(ValueError, "120 ms"):
                pixels.compare_frame(frame, bytes(wrong))
        with self.assertRaisesRegex(ValueError, "wrong pixel buffer"):
            pixels.compare_frame(frame, b"")

    def test_renderer_uses_a_local_skin_and_null_audio(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            pixels.prepare_skin(root)
            self.assertIn("type null", (root / "alsa.conf").read_text())
            self.assertEqual((root / "respack/click.wav").read_bytes()[:4], b"RIFF")
            self.assertEqual((root / "respack/flick_mh.png").read_bytes()[:4], b"\x89PNG")
            self.assertEqual((root / "respack/drag.png").read_bytes(), (root / "respack/drag_mh.png").read_bytes())


class MotionTests(unittest.TestCase):
    def test_grid_ends_at_last_note_or_hold_release_in_chart_time(self):
        for name, end in (("rpe", 6500), ("simai", 13400)):
            self.assertEqual(motion.sample_times(name), list(range(0, end + 1, 25)))

    def test_each_offset_uses_its_parents_resolved_rotation_once(self):
        lines = [
            {"x": 1, "y": 0, "rotation": 90, "parent": None},
            {"x": 1, "y": 0, "rotation": 180, "parent": 0},
            {"x": 0, "y": 1, "rotation": 30, "parent": 1},
        ]
        self.assertAlmostEqual(motion.phira_center(lines, 2), complex(675, 225))
        for bad in (-1, 3, 0, 2, False):
            lines[0]["parent"] = bad
            with self.assertRaises(ValueError):
                motion.phira_center(lines, 2)

    def setUp(self):
        self.times = [0, 25]
        local = {"x": 0.5, "y": 1, "rotation": 30, "parent": None, "opacity": 0.75}
        line = {"x": 337.5, "y": 450, "rotation": 330, "opacity": 0.75}
        self.ref = [{"ms": t, "lines": [dict(local, height=1 + t / 25)]} for t in self.times]
        self.urg = [{"ms": t, "lines": [dict(line, distance=450 * t / 25)]} for t in self.times]

    def test_all_five_quantities_and_nonfinite_values_are_checked(self):
        result = motion.compare_motion(self.times, 1, self.urg, self.ref)
        self.assertEqual(result["line_samples"], 2)
        self.assertEqual(result["peak_errors"], dict.fromkeys(("x", "y", "rotation", "opacity", "distance"), 0))
        for key in result["peak_errors"]:
            changed = deepcopy(self.urg)
            for value in (changed[1]["lines"][0][key] - 0.1, float("nan")):
                changed[1]["lines"][0][key] = value
                with self.assertRaisesRegex(ValueError, f"line 0 at 25 ms: {key}"):
                    motion.compare_motion(self.times, 1, changed, self.ref)
        self.ref[1]["lines"][0]["opacity"] = float("nan")
        with self.assertRaisesRegex(ValueError, "invalid opacity"):
            motion.compare_motion(self.times, 1, self.urg, self.ref)

    def test_dropped_or_duplicated_frames_and_missing_lines_cannot_pass(self):
        for broken in (self.urg[:-1], self.urg[::-1], self.urg * 2, [self.urg[0]] * 2):
            with self.assertRaises(ValueError):
                motion.compare_motion(self.times, 1, broken, self.ref)
        self.ref[-1]["lines"].clear()
        with self.assertRaisesRegex(ValueError, "wrong line count"):
            motion.compare_motion(self.times, 1, self.urg, self.ref)


class ProbeTests(unittest.TestCase):
    def test_each_note_and_its_side_position_and_release_are_checked(self):
        key = (0, "hold", True, False)
        original = [(key, 1.0, 1.5, -100.0), (key, 1.0, 1.5, 100.0)]
        self.assertEqual(probe.compare_notes(original, original[::-1], 0.001)["events"], 2)
        for wrong in (
            [],
            [original[0]],
            [original[1], original[1]],
            [original[0], ((0, "hold", False, False), 1.0, 1.5, 100.0)],
            [original[0], (key, 1.0, 1.6, 100.0)],
            [original[0], (key, 1.0, 1.5, float("nan"))],
        ):
            with self.assertRaises(ValueError):
                probe.compare_notes(original, wrong, 0.001)

    def test_millisecond_chords_match_positions_after_rounding_and_keep_the_raw_peak(self):
        key = (0, "drag", True, False)
        # The later note moves to the left. Both start at 1.000 in PBC.
        a, b = Fraction("0.9996"), Fraction("1.0003")
        expected = [(key, a, a, 200.0), (key, b, b, -50.0)]
        actual = [(key, 1.0, 1.0, -50.0), (key, 1.0, 1.0, 200.0)]
        result = probe.compare_notes(expected, actual, 0.0005, pbc_offset=Fraction(0))
        self.assertAlmostEqual(result["peak_ms"], 0.4)
        for broken in (
            [actual[0], actual[0]],
            [actual[0], (key, 1.0, 1.0, 201.0)],
            [actual[0], (key, 1.00001, 1.00001, 200.0)],
            [actual[0], (key, 1.0, 1.0, float("nan"))],
        ):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                probe.compare_notes(expected, broken, 0.0005, pbc_offset=Fraction(0))

    def test_pbc_rounding_uses_local_milliseconds_but_a_hold_release_keeps_fractional_seconds(self):
        key = (0, "hold", True, False)
        # Exactly half a millisecond rounds up before Phira converts to single precision.
        offset = Fraction("2.361")
        original = [(key, Fraction("95.0485"), Fraction("95.07975"), 0.0)]
        start = 95.04900360107422
        end = 95.07975006103516
        actual = [(key, start, end, 0.0)]
        result = probe.compare_notes(original, actual, 0.00051, pbc_offset=offset)
        self.assertAlmostEqual(result["peak_ms"], 0.503601074)
        for onset, release in [(start - 0.001, end), (start, 95.08)]:
            with self.assertRaisesRegex(ValueError, "wrong PBC times"):
                probe.compare_notes(original, [(key, onset, release, 0.0)], 0.00051, pbc_offset=offset)
        with self.assertRaisesRegex(ValueError, "start moved"):
            probe.compare_notes(original, actual, 0.0005, pbc_offset=offset)

    def test_unary_keeps_line_indices_after_splitting_only_the_timed_helpers(self):
        a, b = {"id": 1}, {"id": 2}
        c, d = {"id": 3, "is_fake": True}, {"id": 4, "is_fake": True}
        lines = [
            {"name": "ring", "notes": [a, b, c, d]},
            {"name": "star spin 0", "notes": [a, b]},
            {"name": "touch 0 left", "notes": [c, d]},
            {"name": "touch 1 top", "notes": [a, b]},
            {"name": "firework 0"},
        ]

        def groups(codec):
            return list(probe.unary_groups(lines, codec))

        lane = [a, b, c, d]
        for codec in ("rpe", "pbc"):
            self.assertEqual(groups(codec), [lane, [a, b], [c, d], [a, b], []])
        self.assertEqual(groups("pec"), [lane, [a], [b], [c], [d], [a], [b], []])
        self.assertEqual(groups("pgr"), [lane, [a], [b], [c, d], [a], [b], []])

    def test_unary_verifies_the_difficulty_read_by_phira_before_comparing_notes(self):
        document = {
            "charts": [{"name": "Re:Master", "level": "14", "designer": "urntt"}],
            "metadata": {"title": "Unary", "artist": "urntt"},
        }
        observed = {
            "name": "Unary.pez", "title": "Unary", "charter": "urntt", "composer": "urntt",
            "level": "Re:Master Lv.14", "difficulty": 14.0,
        }
        files = {"chart.json": b"chart", "urg-source.json": b"original"}
        with patch("probe.files_in", return_value=files), patch("probe.run") as launch:
            for field, wrong in (("title", ""), ("level", "14 Lv.14"), ("difficulty", 13.0),
                                  ("charter", "unknown"), ("composer", "unknown")):
                launch.return_value = json.dumps({**observed, field: wrong})
                with self.subTest(field=field), self.assertRaisesRegex(ValueError, "wrong"):
                    probe.unary_result(document, "pgr", Path("Unary.pez"), Path("inspect-pez"))

    def test_following_a_tempo_change_differs_from_a_fixed_tempo(self):
        timing = {"offset": "1/2", "tempo": [{"beat": "0", "bpm": "120"}, {"beat": "2", "bpm": "60"}]}
        note = {"beat": "1", "duration": {"beats": "2"}}
        self.assertEqual(probe.hold_end(timing, note, 1), Fraction(5, 2))
        note["duration"] = {"fixed_tempo": {"beats": "2", "bpm": "120"}}
        self.assertEqual(probe.hold_end(timing, note, 1), 2)
        note["duration"] = {"seconds": "1/2"}
        self.assertEqual(probe.hold_end(timing, note, 1), Fraction(3, 2))

    def test_slide_starts_are_chart_times_and_stars_are_separate(self):
        path = {"wait": {"seconds": "1/2"}, "duration": {"total": {"seconds": "1/4"}}}
        star = {"type": "slide", "key": 2, "beat": "2", "head": {"kind": "star"}, "tracks": [path, path]}
        chart = {"timing": {"offset": "1/2", "tempo": [{"beat": "0", "bpm": "120"}]}, "ring": {"notes": [star]}}
        notes = list(probe.ring_notes(chart))
        self.assertEqual([n[0][0] for n in notes], ["tap", "slide", "slide"])
        self.assertEqual([n[1:3] for n in notes], [(1.5, 1.5), (2.0, 2.25), (2.0, 2.25)])

    def test_empty_or_disagreeing_parser_modes_are_failures(self):
        strict = {"strict": True, "charts": [], "offset": 0}
        loose = dict(strict, strict=False)
        for result in ([strict], [strict, loose], [strict, dict(loose, offset=1)]):
            with self.assertRaises(ValueError):
                probe.simai_result({}, "simai", result)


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

    def test_firework_sample_preserves_curve_ranges_on_both_sides_of_beat_three(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = burst.make_chart(Path(tmp), self.binary)
            chart = json.loads(files_in(path)["chart.json"])
            self.assertEqual(len(chart["judgeLineList"]), 11)
            for line in chart["judgeLineList"][-6:]:
                before, after = line["eventLayers"][0]["rotateEvents"][-2:]
                self.assertEqual(before["endTime"], [3, 0, 1])
                self.assertEqual(before["endTime"], after["startTime"])
                self.assertEqual(before["end"], after["start"])
                self.assertEqual(before["easingRight"], after["easingLeft"])
                self.assertTrue(0 < before["easingRight"] < 1)

    def test_grid_bytes_are_pinned_even_when_identical_pixels_have_a_different_encoding(self):
        from zlib import compress

        fixture = grid.grid_png()
        other = grid.png(compress(grid.pixels(), 0))
        self.assertNotEqual(fixture, other)
        with patch.object(grid.zlib, "compress", return_value=b"other compression"):
            self.assertEqual(grid.grid_png(), fixture)
        with patch.object(Path, "read_bytes", return_value=other):
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                grid.grid_png()
        with patch.object(grid, "pixels", return_value=b"changed"):
            with self.assertRaisesRegex(ValueError, "differs from the reference"):
                grid.grid_png()

    def test_probes_skip_changed_inputs_before_launching_any_program(self):
        case = dict(self.data["cases"][0], fingerprint="0" * 64)
        with patch("probe.run") as launch, self.assertRaisesRegex(ValueError, "differ"):
            probe.check_case(self.site, case, Path("unused"), None)
        launch.assert_not_called()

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
        names = [line.split("  ", 1)[1] for line in sums]
        self.assertEqual(names, sorted(names, key=lambda s: tuple(p.lower() for p in Path(s).parts)))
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

    def test_a_negative_beat_cannot_stand_in_for_the_first_onset(self):
        chart = self.parsed("out/simai-again")
        first = chart["ring"]["notes"][0]
        self.assertEqual(first["beat"], "0")
        first["beat"] = "-1"
        self.assertEqual(probe.seconds(chart["timing"], Fraction("-1/2")), Fraction("1/4"))
        with self.assertRaisesRegex(ValueError, "displaced note marker"):
            check_timing("simai", "simai", chart)

    def test_a_duplicate_manifest_key_cannot_hide_a_conflicting_media_name(self):
        folder = self.site / "out/rpe.pez"
        files = files_in(folder)
        for field in ("chart", "format", "music", "illustration"):
            damaged = {**files, "info.yml": files["info.yml"] + f"{field}: wrong\n".encode()}
            with self.subTest(field=field), patch("verify.files_in", return_value=damaged):
                with self.assertRaisesRegex(ValueError, f"incorrect {field}"):
                    check_media(folder, self.site / "work/rpe", "rpe")

    def test_every_export_has_a_replayable_timing_check_and_a_clean_player_copy(self):
        saved = 0
        for item in self.data["cases"]:
            evidence = item["readback"]
            self.assertTrue((self.site / evidence["baseline"]).is_file())
            self.assertEqual(evidence["command"][0:2], ["urg", "diff"])
            self.assertIn("--as-written", evidence["command"])
            actual = self.runner.run(*evidence["command"][1:])
            self.assertEqual(actual, evidence["comparison"])
            self.assertEqual(actual["after"]["judged"], item["timing"]["judged"])
            self.assertEqual(evidence["tested_embedded_copy"], item["format"] != "simai")
            saved += evidence["tested_embedded_copy"]
            files = files_in(self.site / item["path"])
            self.assertFalse(any(name.endswith("urg-source.json") for name in files))
        self.assertEqual(saved, 9)
        cases = {item["id"]: item for item in self.data["cases"]}
        simai = cases["simai-adx"]
        # Chords share a cue, and slide sections can produce several judgments.
        self.assertEqual((simai["timing"]["count"], simai["timing"]["judged"], len(simai["judgments"])), (31, 32, 38))
        pbc = cases["rpe-pbc-pez"]["readback"]["comparison"]
        self.assertAlmostEqual(pbc["starts"]["delta_seconds"], 0.0005)
        pgr = cases["rpe-pgr-pez"]["readback"]["comparison"]
        self.assertEqual((pgr["before"]["fake"], pgr["after"]["fake"]), (1, 0))

    def test_readback_rejects_restored_results_and_a_shift_on_a_generated_drag(self):
        case = next(c for c in self.data["cases"] if c["id"] == "simai-presentation-pez")
        good = case["readback"]["comparison"]
        self.assertEqual(good["after"]["judged"], 124)
        self.assertEqual(good["after"]["fake"], 13)
        for side in ("before", "after"):
            with self.assertRaisesRegex(ValueError, "restored"):
                check_readback({**good, side + "_restored": True}, "rpe", 124)
        for edge in ("starts", "ends"):
            changed = deepcopy(good)
            peak = changed[edge]
            peak.update(rank=68, before_seconds=7.9125, after_seconds=7.913, delta_seconds=7.913 - 7.9125)
            with self.assertRaisesRegex(ValueError, "moved"):
                check_readback(changed, "rpe", 124)

    def test_embedding_cannot_change_the_files_or_add_extra_assets(self):
        player = {"chart.pbc": b"chart", "track.ogg": b"song"}
        saved = {**player, "urg-source.json": b"original"}
        check_saved_package(player, saved, "chart.pbc")
        for bad in [player, {**saved, "chart.pbc": b"x"}, {**saved, "track.ogg": b"x"},
                    {**saved, "unrelated": b"x"}, {"urg-source.json": b"original"}]:
            with self.assertRaises(ValueError):
                check_saved_package(player, bad, "chart.pbc")

    def test_missing_chord_member_is_not_hidden_by_the_other_key(self):
        chart = self.parsed("out/simai-best.pez")
        notes = chart["lines"]["lines"][0]["notes"]
        self.assertEqual(Fraction(chart["timing"]["offset"]), 0)
        self.assertEqual(Fraction(notes[0]["beat"]), 1)
        chord = [n for n in notes if n["beat"] == "11" and n["kind"] == "tap"]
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

    def test_phira_requires_integer_json_tokens_even_for_whole_values(self):
        folder = self.site / "out/rpe.pez"
        files = files_in(folder)
        original = json.loads(files["chart.json"])
        for value in (255.0, True, -1, 65536):
            data = deepcopy(original)
            data["judgeLineList"][0]["notes"][0]["alpha"] = value
            files["chart.json"] = json.dumps(data).encode()
            with patch("verify.files_in", return_value=files), self.assertRaisesRegex(ValueError, "RPE alpha"):
                check_media(folder, self.site / "work/rpe", "rpe")
        for value in (120.0, False, -(2 ** 31) - 1, 2 ** 31):
            data = deepcopy(original)
            data["META"]["offset"] = value
            files["chart.json"] = json.dumps(data).encode()
            with patch("verify.files_in", return_value=files), self.assertRaisesRegex(ValueError, "RPE offset"):
                check_media(folder, self.site / "work/rpe", "rpe")

    def test_empty_animation_must_not_mask_a_later_layer_in_phira(self):
        folder = self.site / "out/rpe.pez"
        files = files_in(folder)
        data = json.loads(files["chart.json"])
        layers = data["judgeLineList"][0]["eventLayers"]
        layers.insert(0, {"alphaEvents": []})
        files["chart.json"] = json.dumps(data).encode()
        with patch("verify.files_in", return_value=files), self.assertRaisesRegex(ValueError, "alphaEvents"):
            check_media(folder, self.site / "work/rpe", "rpe")

    def test_each_pec_line_needs_four_initialized_tracks(self):
        folder = self.site / "out/rpe-pec.pez"
        files = files_in(folder)
        rows = files["chart.pec"].splitlines(keepends=True)
        for index in (0, 1):
            for key in ("cp", "cd", "ca", "cv"):
                prefix = f"{key} {index} ".encode()
                remaining = b"".join(row for row in rows if not row.startswith(prefix))
                values = b"0 0" if key == "cp" else b"0"
                partial = prefix + (b"0 1\n" if key == "cp" else b"0\n")
                for broken in (b"", prefix + b"1 " + values + b"\n", partial):
                    files["chart.pec"] = remaining + broken
                    with self.subTest(index=index, key=key, row=broken), patch("verify.files_in", return_value=files):
                        with self.assertRaisesRegex(ValueError, f"PEC {key}"):
                            check_media(folder, self.site / "work/rpe", "pec")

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
