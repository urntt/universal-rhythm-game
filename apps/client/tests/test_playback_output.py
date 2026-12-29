"""Check the optional digital loop-output comparison without launching a browser or audio server."""

from importlib.util import find_spec
import json
from pathlib import Path
import unittest
from unittest.mock import patch

import playback_output as output


class PrivateOutput(unittest.TestCase):
    def test_rejects_a_default_or_non_test_server_before_starting_the_monitor(self):
        with patch("playback_output.subprocess.check_output") as inspect:
            for env in (None, {}, {"PULSE_SERVER": "unix:/other/native"}):
                with self.assertRaisesRegex(RuntimeError, "private PulseAudio"):
                    output.Output(Path("/test"), env)
            inspect.assert_not_called()

    def test_only_the_named_null_sink_with_its_own_monitor_is_eligible(self):
        sink = {"driver": "module-null-sink.c", "name": output.SINK, "monitor_source": output.MONITOR}
        root = Path("test")
        env = {"PULSE_SERVER": "unix:" + str(root / "audio" / "native")}
        with patch("playback_output.shutil.which", return_value=1), patch("playback_output.find_spec", return_value=1):
            for entries in ([], [sink, sink], [dict(sink, driver="other")], [dict(sink, monitor_source="other")]):
                with patch("playback_output.subprocess.check_output", return_value=json.dumps(entries)):
                    with self.assertRaisesRegex(RuntimeError, "isolated null sink"):
                        output.Output(root, env)


@unittest.skipUnless(find_spec("numpy"), "NumPy is needed only for the PulseAudio output check")
class LoopOutput(unittest.TestCase):
    def setUp(self):
        import numpy as np
        self.np = np
        self.random = np.random.default_rng(646)
        self.ref = self.random.uniform(-0.6, 0.6, 128_000)

    def signal(self):
        # Begin near the end of the clip so the first comparison must wrap.
        return self.np.roll(self.ref, 913)[:output.WINDOW * output.WINDOWS].copy()

    def stereo(self, signal):
        return (self.np.repeat(signal, 2) * 32767).astype("<i2").tobytes()

    def test_mix_level_and_cues_do_not_hide_the_music_across_a_lap(self):
        actual = self.signal() * 0.4 + self.random.uniform(-0.02, 0.02, output.WINDOW * output.WINDOWS)
        result = output.compare(self.ref, self.stereo(actual))
        self.assertEqual(result["matches"], output.WINDOWS)
        self.assertEqual(result["forwardWindows"], output.WINDOWS)
        self.assertEqual(result["quietFrames"], 0)

    def test_a_quiet_interval_is_measured_separately_from_matching_the_music(self):
        actual = self.signal()
        actual[:500] = 0
        actual[output.WINDOW:2 * output.WINDOW] = 0
        actual[-500:] = 0
        actual[output.WINDOW - 1] = actual[2 * output.WINDOW] = 0.25
        result = output.compare(self.ref, self.stereo(actual))
        self.assertEqual(result["quietFrames"], output.WINDOW)
        self.assertEqual(result["quietRuns"], 1)
        self.assertLess(result["matches"], output.WINDOWS)
        self.assertGreater(result["matches"], 1)

    def test_a_running_clock_with_silence_or_another_track_is_not_a_match(self):
        actual = self.signal()
        actual.fill(0)
        other = self.random.uniform(-0.5, 0.5, len(actual))
        tail = self.signal()
        tail[2 * output.WINDOW:] = 0
        for signal in (actual, other, self.np.ones_like(actual) / 2, tail, self.signal() / 1000):
            with self.assertRaisesRegex(AssertionError, "loop music"):
                output.compare(self.ref, self.stereo(signal))

    def test_matching_music_must_also_advance_across_windows(self):
        rows = self.signal().reshape(output.WINDOWS, output.WINDOW)
        repeated = self.np.repeat(rows[4:5], output.WINDOWS - 4, axis=0)
        for kind, signal in (
            ("stuck", self.np.tile(rows[0], output.WINDOWS)),
            ("two blocks", self.np.tile(rows[:2].ravel(), output.WINDOWS // 2)),
            ("backwards", rows[::-1].ravel()),
            ("skips", rows[self.np.arange(output.WINDOWS) * 2 % output.WINDOWS].ravel()),
            ("old tail then stuck", self.np.concatenate((rows[:4], repeated)).ravel()),
        ):
            with self.subTest(kind=kind), self.assertRaisesRegex(AssertionError, "loop music"):
                output.compare(self.ref, self.stereo(signal))

    def test_missing_windows_still_count_towards_elapsed_time(self):
        rows = self.signal().reshape(output.WINDOWS, output.WINDOW)
        sparse = self.np.zeros_like(rows)
        sparse[1::3] = rows[1::3]
        result = output.compare(self.ref, self.stereo(sparse.ravel()))
        self.assertEqual(result["forwardWindows"], 3)
        sparse[1::3] = rows[:3]
        with self.assertRaisesRegex(AssertionError, "loop music"):
            output.compare(self.ref, self.stereo(sparse.ravel()))

    def test_a_brief_stall_can_delay_the_music_without_reversing_it(self):
        signal = self.signal()
        start = output.WINDOW * 5
        gap = output.RATE // 50
        signal[start + gap:] = signal[start:-gap].copy()
        signal[start:start + gap] = 0
        result = output.compare(self.ref, self.stereo(signal))
        self.assertEqual(result["quietRuns"], 1)
        self.assertGreaterEqual(result["forwardWindows"], output.WINDOWS - 1)

    def test_missing_samples_or_an_unusable_reference_cannot_pass(self):
        actual = self.stereo(self.signal())
        with self.assertRaises(ValueError):
            output.compare(self.ref, actual[:-4])
        for ref in ([], self.signal(), [0.0] * len(self.ref), [float("nan")] * len(self.ref)):
            with self.assertRaises(ValueError):
                output.compare(ref, actual)


if __name__ == "__main__":
    unittest.main()
