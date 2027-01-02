"""Check the optional digital loop-output comparison without launching a browser or audio server."""

import base64
from importlib.util import find_spec
from io import BytesIO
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

    def test_route_probe_requires_two_distinct_private_monitors(self):
        root = Path("/test")
        env = {
            "PULSE_SERVER": "unix:" + str(root / "native"),
            "PULSE_RUNTIME_PATH": str(root),
            "URG_PRIVATE_AUDIO_TEST": "1",
        }
        main = {"driver": "module-null-sink.c", "name": output.SINK, "monitor_source": output.MONITOR}
        other = dict(main, name=output.HEADPHONES, monitor_source=output.HEADPHONES + ".monitor")
        with patch("playback_output.shutil.which", return_value=1), patch("playback_output.find_spec", return_value=1):
            with patch("playback_output.subprocess.Popen") as capture:
                for entries in ([main], [main, main], [other, other], [main, other, main],
                                [main, dict(other, driver="other")],
                                [main, dict(other, monitor_source=output.MONITOR)]):
                    with patch("playback_output.subprocess.check_output", return_value=json.dumps(entries)):
                        with self.assertRaisesRegex(RuntimeError, "isolated null sink"):
                            output.routes(root, env, 0.6)
                with patch("playback_output.subprocess.check_output", return_value=json.dumps([other, main])):
                    with self.assertRaisesRegex(RuntimeError, "isolated null sink"):
                        output.Monitor(root, env)
                    pair = output.Monitor(root, env, paired=True)
                    with self.assertRaisesRegex(ValueError, "Unknown private"):
                        with pair.reader("default"):
                            self.fail("unexpected stream")
                capture.assert_not_called()

    def test_private_reads_are_bounded_and_keep_the_requested_channel_order(self):
        from tempfile import TemporaryFile

        with TemporaryFile() as first, TemporaryFile() as second:
            for stream, data in [(first, b"abcdefgh"), (second, b"12345678")]:
                stream.write(data)
                stream.seek(0)
            ready = [([second], [], []), ([first], [], [])]
            with patch("playback_output.select.select", side_effect=ready):
                self.assertEqual(output.read_frames([first, second], 1, timeout=1), (b"abcd", b"1234"))
            self.assertEqual(first.read(), b"efgh")
            self.assertEqual(second.read(), b"5678")
            with self.assertRaises(TimeoutError):
                output.read_frames([first], 1, timeout=0)
            with patch("playback_output.select.select", return_value=([second], [], [])):
                with self.assertRaisesRegex(RuntimeError, "stopped early"):
                    output.read_frames([second], 1, timeout=1)

    def test_browser_drains_the_same_private_monitor_during_the_seek(self):
        from contextlib import nullcontext
        from threading import Event, get_ident

        caller = get_ident()
        reading = Event()
        seeking = Event()
        sizes = []
        monitor = output.Output.__new__(output.Output)
        monitor.samples = []
        with self.assertRaisesRegex(ValueError, "startup"):
            monitor.sample_seek(lambda: self.fail("unexpected seek"))
        monitor.samples = [b"start"]
        reader = object()

        def capture(readers, frames, timeout):
            self.assertEqual(readers, [reader])
            self.assertEqual(timeout, 5)
            sizes.append(frames)
            if len(sizes) == 1:
                self.assertEqual(get_ident(), caller)
                return (b"before",)
            self.assertNotEqual(get_ident(), caller)
            reading.set()
            self.assertTrue(seeking.wait(3))
            return (b"after",)

        def seek():
            self.assertEqual(get_ident(), caller)
            self.assertTrue(reading.wait(3))
            seeking.set()

        with patch.object(monitor, "reader", return_value=nullcontext(reader)) as opened:
            with patch("playback_output.read_frames", side_effect=capture):
                monitor.sample_seek(seek)
            opened.assert_called_once_with(output.SINK)
        self.assertEqual(sizes, [output.WINDOW, output.WINDOWS * output.WINDOW])
        self.assertEqual(monitor.pre_seek, b"before")
        self.assertEqual(monitor.samples, [b"start", b"after"])

    def test_a_failed_monitor_read_never_publishes_a_partial_seek(self):
        from contextlib import nullcontext

        for reads in [[TimeoutError()], [(b"before",), TimeoutError()]]:
            monitor = output.Output.__new__(output.Output)
            monitor.samples = [b"start"]
            with patch.object(monitor, "reader", return_value=nullcontext(object())):
                with patch("playback_output.read_frames", side_effect=reads):
                    with self.assertRaises(TimeoutError):
                        monitor.sample_seek(lambda: None)
            self.assertIsNone(monitor.pre_seek)
            self.assertEqual(monitor.samples, [b"start"])

    def test_desktop_never_monitors_an_unrelated_runtime_or_a_default_server(self):
        runtime = Path("/test")
        env = {
            "URG_PRIVATE_AUDIO_TEST": "playback",
            "PULSE_RUNTIME_PATH": str(runtime),
            "PULSE_SERVER": "unix:" + str(runtime / "native"),
        }
        with patch("playback_output.subprocess.check_output") as inspect:
            for key in env:
                with self.subTest(key=key), self.assertRaisesRegex(RuntimeError, "private"):
                    output.desktop(runtime, dict(env, **{key: ""}), BytesIO(b"start\n"))
            with self.assertRaisesRegex(RuntimeError, "private"):
                output.desktop(Path("/other"), env, BytesIO(b"start\n"))
            inspect.assert_not_called()

    def test_desktop_requires_a_trigger_for_each_short_read(self):
        runtime = Path("/test")
        env = {"URG_PRIVATE_AUDIO_TEST": "playback", "PULSE_RUNTIME_PATH": str(runtime)}
        with patch("playback_output.Monitor") as monitor, patch("playback_output.time.sleep"):
            with self.assertRaisesRegex(ValueError, "start"):
                output.desktop(runtime, env, BytesIO(b"seek\n"))
            monitor.return_value.sample.assert_not_called()
            with self.assertRaisesRegex(ValueError, "seek"):
                output.desktop(runtime, env, BytesIO(b"start\n"))
            monitor.return_value.sample.assert_called_once_with()
            monitor.return_value.verify_samples.assert_not_called()


@unittest.skipUnless(find_spec("numpy"), "NumPy is needed only for the PulseAudio output check")
class OutputRouting(unittest.TestCase):
    def setUp(self):
        import numpy as np

        self.quiet = np.zeros((output.ROUTE_FRAMES, output.CHANNELS), dtype="<i2")
        self.clicks = self.quiet.copy()
        for seconds in (0.9, 1.5):
            first = round(output.RATE * seconds)
            self.clicks[first:first + output.QUIET_FRAMES * 2] = 1024

    def check(self, primary, selected, period=0.6):
        return output.check_routes(primary.tobytes(), selected.tobytes(), period)

    def test_detects_two_clicks_only_on_the_selected_output(self):
        report = self.check(self.quiet, self.clicks)
        self.assertEqual(report, {"defaultPeak": 0, "selectedClicks": 2, "separationMs": 600.0})
        # Signed 16-bit minima and opposite channels must not overflow or cancel out.
        self.quiet[0] = [-32768, 32767]
        with self.assertRaisesRegex(AssertionError, "default"):
            self.check(self.quiet, self.clicks)

    def test_each_centered_click_must_reach_both_channels_together(self):
        for issue in ("left", "right", "alternating", "inverted", "staggered"):
            selected = self.clicks.copy()
            if issue == "left":
                selected[:, 0] = 0
            elif issue == "right":
                selected[:, 1] = 0
            elif issue == "alternating":
                selected[:output.RATE, 0] = 0
                selected[output.RATE:, 1] = 0
            elif issue == "inverted":
                selected[output.RATE:, 0] *= -1
            else:
                selected[output.QUIET_FRAMES * 2:, 1] = self.clicks[:-output.QUIET_FRAMES * 2, 1]
            with self.subTest(issue=issue), self.assertRaisesRegex(AssertionError, "both channels"):
                self.check(self.quiet, selected)

        # One quantization step of independent dither does not move the two audible onsets.
        self.clicks[:, 0] += 1
        self.clicks[:, 1] -= 1
        self.assertEqual(self.check(self.quiet, self.clicks)["selectedClicks"], 2)

    def test_rejects_silence_swapped_or_mirrored_devices_and_unrelated_sounds(self):
        single = self.clicks.copy()
        single[output.RATE:] = 0
        noisy = self.clicks.copy()
        noisy[output.RATE:] = 2048
        extra = self.clicks.copy()
        extra[output.RATE * 2:output.RATE * 2 + output.QUIET_FRAMES] = 1024
        for primary, selected in [(self.quiet, self.quiet), (self.clicks, self.quiet), (self.clicks, self.clicks),
                                  (self.quiet, single), (self.quiet, noisy), (self.quiet, extra)]:
            with self.assertRaises(AssertionError):
                self.check(primary, selected)
        with self.assertRaisesRegex(AssertionError, "separation"):
            self.check(self.quiet, self.clicks, 0.35)
        with self.assertRaises(ValueError):
            self.check(self.quiet, self.clicks[:-1])


@unittest.skipUnless(find_spec("numpy"), "NumPy is needed only for the PulseAudio output check")
class OutputLevels(unittest.TestCase):
    def setUp(self):
        import numpy as np

        # Use a different spacing and pure tones to exercise the detector without the mixer.
        self.pcm = np.zeros((output.LEVEL_FRAMES, 2), dtype="<i2")
        self.start = output.RATE // 10
        self.span = output.RATE * 3 // 5
        t = np.arange(self.span) / output.RATE
        self.music = (8192 * np.sin(2 * np.pi * 1000 * t)).round()
        self.hit = (2250 * np.sin(2 * np.pi * 500 * t)).round()
        self.guide = (2250 * np.sin(2 * np.pi * 1600 * t)).round()
        self.stage(0, 1, self.hit)
        self.stage(1, 0.25, self.guide)
        self.stage(2, 0.5, 0)
        self.stage(4, 0.75, self.hit)

    def stage(self, index, gain, signal):
        start = self.start + self.span * index
        self.pcm[start:start + self.span, 0] = self.music * gain + signal
        self.pcm[start:start + self.span, 1] = -self.music * gain + signal

    def test_changed_volume_muting_and_return_are_in_order(self):
        stages = output.check_levels(self.pcm.tobytes())
        self.assertEqual([stage["startMs"] for stage in stages], [100, 700, 1300, 1900, 2500])
        self.assertEqual([stage["cue"] for stage in stages], ["hit", "guide", None, None, "hit"])
        self.assertEqual([stage["gapFrames"] for stage in stages], [0] * 5)

    def test_a_gap_in_the_middle_of_a_level_is_counted_separately(self):
        start = self.start + 2 * self.span + output.RATE // 4
        self.pcm[start:start + output.RATE // 20] = 0
        stages = output.check_levels(self.pcm.tobytes())
        self.assertEqual([stage["gapMs"] for stage in stages], [0, 0, 50, 0, 0])
        # A different nonzero volume within the same stage cannot pass as an underrun.
        self.pcm[start:start + output.RATE // 20] = [8192, -8192]
        with self.assertRaisesRegex(AssertionError, "music level"):
            output.check_levels(self.pcm.tobytes())

    def test_short_gaps_can_straddle_volume_windows_without_losing_the_stage(self):
        # A 512-frame callback can cut two 480-frame windows without leaving either silent.
        start = self.start + 2 * self.span
        for ms in (215, 345):
            at = start + output.RATE * ms // 1000 + 7
            self.pcm[at:at + 512] = 0
        stages = output.check_levels(self.pcm.tobytes())
        self.assertEqual(stages[2]["startMs"], 1300)
        self.assertEqual(stages[2]["gapFrames"], 1024)
        self.assertAlmostEqual(stages[2]["gapMs"], 21.3)
        self.assertEqual(stages[3]["gapFrames"], 0, "intentional mute")

    def test_one_short_gap_is_measured_in_samples_at_different_window_offsets(self):
        start = self.start + 2 * self.span + output.RATE // 4
        for offset in (1, 7, 127, 238, 319, 447, 479):
            with self.subTest(offset=offset):
                self.stage(2, 0.5, 0)
                self.pcm[start + offset:start + offset + 511] = 0
                stages = output.check_levels(self.pcm.tobytes())
                # A run can include a zero crossing immediately next to the cut.
                self.assertIn(stages[2]["gapFrames"], (511, 512, 513))
                self.assertAlmostEqual(stages[2]["gapMs"], 10.7, delta=0.1)

    def test_short_music_gaps_use_the_monitor_quiet_threshold(self):
        at = self.start + 2 * self.span + output.RATE // 4 + 7
        for cut in (output.QUIET_FRAMES - 1, output.QUIET_FRAMES):
            with self.subTest(cut=cut):
                self.stage(2, 0.5, 0)
                self.pcm[at:at + cut] = 0
                stages = output.check_levels(self.pcm.tobytes())
                self.assertEqual(stages[2]["gapFrames"], cut if cut >= output.QUIET_FRAMES else 0)

    def test_multiple_cuts_cannot_hide_a_wrong_gain_on_their_edges(self):
        start = self.start + 2 * self.span
        for ms in (210, 270, 330):
            at = start + output.RATE * ms // 1000
            self.pcm[at:at + 960] //= 2
            self.pcm[at + 224:at + 736] = 0
        with self.assertRaisesRegex(AssertionError, "music level"):
            output.check_levels(self.pcm.tobytes())

    def test_quarter_duty_full_volume_is_not_sustained_half_volume(self):
        # Each 10 ms window has the requested RMS, but 7.5 ms are silent.
        self.stage(2, 1, 0)
        start = self.start + 2 * self.span
        windows = self.pcm[start:start + self.span].reshape(-1, output.RATE // 100, 2)
        windows[:, output.RATE // 400:] = 0
        with self.assertRaisesRegex(AssertionError, "music level"):
            output.check_levels(self.pcm.tobytes())

    def test_real_gaps_cannot_replace_the_required_matching_windows(self):
        start = self.start + 2 * self.span + output.RATE // 5
        self.pcm[start:start + output.RATE // 5] = 0
        with self.assertRaisesRegex(AssertionError, "music level"):
            output.check_levels(self.pcm.tobytes())

    def test_rejects_replaced_leaking_or_missing_cues_and_stale_music(self):
        for signal in [self.hit, 0, self.guide * 0.25, self.guide * 0.75 + self.hit * 0.45]:
            self.stage(1, 0.25, signal)
            with self.assertRaisesRegex(AssertionError, "guide"):
                output.check_levels(self.pcm.tobytes())
        self.stage(1, 0.25, self.guide)
        self.stage(2, 0.5, self.hit)
        with self.assertRaisesRegex(AssertionError, "Unexpected cue"):
            output.check_levels(self.pcm.tobytes())
        self.stage(2, 0.25, 0)
        with self.assertRaisesRegex(AssertionError, "music level"):
            output.check_levels(self.pcm.tobytes())
        with self.assertRaises(ValueError):
            output.check_levels(self.pcm[:-1].tobytes())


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

    def test_desktop_keeps_the_loop_period_when_the_monitor_and_device_rates_differ(self):
        # The live ALSA output is 44.1 kHz. Its PulseAudio sink runs at 48 kHz.
        runtime = Path("/test")
        env = {"URG_PRIVATE_AUDIO_TEST": "playback", "PULSE_RUNTIME_PATH": str(runtime)}
        reference = {"rate": 44_100, "start": [1.0, 0.0, -1.0, 0.0] * 29_400}
        reference["seek"] = [0.25] * len(reference["start"])
        stream = BytesIO(b"start\nseek\n" + json.dumps(reference).encode())
        with patch("playback_output.Monitor") as monitor, patch("playback_output.time.sleep"):
            output.desktop(runtime, env, stream)
            self.assertEqual(monitor.return_value.sample.call_count, 2)
            verify = monitor.return_value.verify_samples
            verify.assert_called_once()
            clip, seek = verify.call_args.args
            self.assertEqual(len(seek), 128_000)
            self.assertTrue(self.np.all(seek == 0.25))
            self.assertEqual(len(clip), 128_000)
            self.assertEqual(clip[0], 1.0)
            self.assertAlmostEqual(clip[160], 0.0)
            self.assertAlmostEqual(clip[-1], 1.0 - 44_100 / 48_000)
            # An audio restart within the first lap changes the grains at the seam.
            reference["wrap_start"] = False
            stream = BytesIO(b"start\nseek\n" + json.dumps(reference).encode())
            output.desktop(runtime, env, stream)
            resumed, _ = verify.call_args.args
            self.assertEqual(resumed[-1], reference["start"][-1])
            self.assertIs(verify.call_args.kwargs["wrap_start"], False)

    def test_distinct_seek_grains_match_only_the_post_seek_sample(self):
        # Seeking into stretched music starts a new overlap. The waveform before the first wrap can change.
        start = self.signal()
        seek = self.random.uniform(-0.5, 0.5, len(self.ref))
        after = seek[output.RATE:output.RATE + len(start)]
        runtime = Path("/test")
        env = {"URG_PRIVATE_AUDIO_TEST": "playback", "PULSE_RUNTIME_PATH": str(runtime)}
        reference = {"rate": output.RATE, "start": self.ref.tolist(), "seek": seek.tolist()}
        message = b"start\nseek\n" + json.dumps(reference).encode()
        samples = [self.stereo(start), self.stereo(after)]

        class Replay(output.Monitor):
            def __init__(self, runtime, env):
                self.samples = []

            def sample(self):
                self.samples.append(samples[len(self.samples)])

        wait = patch("playback_output.time.sleep")
        with patch.object(output, "Monitor", Replay), wait, patch("builtins.print") as report:
            output.desktop(runtime, env, BytesIO(message))
            rows = [json.loads(call.args[0]) for call in report.call_args_list]
            self.assertEqual([r["phase"] for r in rows], ["start", "seek"])
            self.assertEqual([r["matches"] for r in rows], [output.WINDOWS] * 2)
            samples[1] = samples[0]
            with self.assertRaisesRegex(AssertionError, "identify loop music"):
                output.desktop(runtime, env, BytesIO(message))

    def test_the_seek_reference_does_not_loop_back_to_the_seek_point(self):
        # Only two correct windows on either side of the artificial end-to-start splice.
        signal = self.np.zeros((output.WINDOWS, output.WINDOW))
        for index in range(3, 7):
            phase = (index - 5) * output.WINDOW % len(self.ref)
            signal[index] = self.ref[phase:phase + output.WINDOW]
        actual = self.stereo(signal.ravel())
        self.assertEqual(output.compare(self.ref, actual)["forwardWindows"], 4)
        with self.assertRaisesRegex(AssertionError, "identify loop music"):
            output.compare(self.ref, actual, circular=False)
        # The same end-to-start shortcut is invalid after a buffer recovery.
        monitor = output.Monitor.__new__(output.Monitor)
        monitor.samples = [actual, actual]
        with patch("builtins.print") as report, self.assertRaisesRegex(AssertionError, "identify loop music"):
            monitor.verify_samples(self.ref, self.ref, wrap_start=False)
        report.assert_not_called()

    def test_a_seek_can_cross_the_opening_window_even_if_the_whole_window_matches(self):
        for cut, unmatched in [(output.FLANK + 80, []), (output.WINDOW // 2, [0])]:
            with self.subTest(cut=cut):
                signal = self.ref[48_000:48_000 + output.WINDOW * output.WINDOWS].copy()
                signal[:cut] = self.ref[90_000:90_000 + cut]
                result = output.compare(self.ref, self.stereo(signal))
                self.assertEqual(result["unmatchedWindows"], unmatched)
                self.assertEqual(result["quietIntervals"], [])
                self.assertEqual(result["openingPhases"], [90_000, 48_000 + output.WINDOW - output.FLANK])
                self.assertEqual(result["openingShiftFrames"], -42_000)

    def test_opening_positions_wrap_only_for_a_circular_reference(self):
        result = output.compare(self.ref, self.stereo(self.signal()))
        self.assertEqual(result["openingPhases"], [len(self.ref) - 913, output.WINDOW - output.FLANK - 913])
        self.assertEqual(result["openingShiftFrames"], 0)
        signal = self.ref[:output.WINDOW * output.WINDOWS].copy()
        signal[:output.FLANK] = self.ref[80_000:80_000 + output.FLANK]
        self.assertEqual(output.compare(self.ref, self.stereo(signal))["openingShiftFrames"], 48_000)
        linear = output.compare(self.ref, self.stereo(signal), circular=False)
        self.assertEqual(linear["openingShiftFrames"], -80_000)

    def test_a_quiet_repeated_or_half_lap_opening_has_no_unique_shift(self):
        signal = self.ref[:output.WINDOW * output.WINDOWS].copy()
        for start in (None, 90_000, len(self.ref) // 2):
            with self.subTest(start=start):
                ref = self.ref.copy()
                if start is None:
                    signal[:output.FLANK] = ref[:output.FLANK] * 0.001
                else:
                    signal[:output.FLANK] = ref[start:start + output.FLANK]
                    if start == 90_000:
                        ref[:output.FLANK] = signal[:output.FLANK]
                result = output.compare(ref, self.stereo(signal))
                first = start if start == len(ref) // 2 else None
                self.assertEqual(result["openingPhases"], [first, output.WINDOW - output.FLANK])
                self.assertIsNone(result["openingShiftFrames"])

    def web_seek(self, tail, jump, prior=None):
        monitor = output.Output.__new__(output.Output)
        monitor.samples = [self.stereo(self.signal()), self.stereo(tail)]
        monitor.pre_seek = self.stereo(self.ref[-output.WINDOW:] if prior is None else prior)
        encoded = base64.b64encode(self.ref.astype(self.np.float32).tobytes()).decode()
        with patch("builtins.print") as report:
            monitor.verify({"rate": output.RATE, "mono": encoded, "seekDeltaFrames": jump})
        start, seek = [json.loads(call.args[0]) for call in report.call_args_list]
        self.assertNotIn("seekWindowShifts", start)
        return seek

    def test_an_unbroken_old_loop_cannot_confirm_a_distinct_scheduled_seek(self):
        tail = self.ref[:output.WINDOW * output.WINDOWS]
        with self.assertRaisesRegex(AssertionError, "old loop"):
            self.web_seek(tail, 48_000)

    def test_the_seek_can_land_before_during_or_after_the_first_window(self):
        for remaining in (0, output.WINDOW // 2, output.WINDOW * 2):
            with self.subTest(remaining=remaining):
                tail = self.ref[48_000:48_000 + output.WINDOW * output.WINDOWS].copy()
                tail[:remaining] = self.ref[:remaining]
                row = self.web_seek(tail, 48_000)
                shifts = [48_000] * output.WINDOWS
                if remaining == output.WINDOW // 2:
                    shifts[0] = None
                elif remaining:
                    shifts[:2] = [0, 0]
                self.assertEqual(row["seekWindowShifts"], shifts)
                self.assertEqual(row["scheduledShiftFrames"], 48_000)

    def test_a_natural_wrap_or_ambiguous_seek_does_not_imply_a_stale_source(self):
        tail = self.ref[:output.WINDOW * output.WINDOWS]
        for jump in [0, None, len(self.ref) // 2]:
            with self.subTest(jump=jump):
                row = self.web_seek(tail, jump)
                self.assertEqual(row["preSeekPhase"], len(self.ref) - output.WINDOW)
                self.assertEqual(row["seekWindowShifts"], [0] * output.WINDOWS)
        # A continuous, unchanged loop is inconclusive without a unique prefix.
        row = self.web_seek(tail, -40_000, self.np.zeros(output.WINDOW))
        self.assertIsNone(row["preSeekPhase"])
        self.assertEqual(row["seekWindowShifts"], [None] * output.WINDOWS)
        with self.assertRaisesRegex(ValueError, "pre-seek window"):
            self.web_seek(tail, -40_000, self.np.zeros(output.WINDOW - 1))

    def test_a_repeated_pre_seek_passage_is_not_a_unique_anchor(self):
        self.ref[-output.WINDOW:] = self.ref[output.WINDOW:2 * output.WINDOW]
        tail = self.ref[:output.WINDOW * output.WINDOWS]
        row = self.web_seek(tail, 48_000)
        self.assertIsNone(row["preSeekPhase"])
        self.assertEqual(row["seekWindowShifts"], [None] * output.WINDOWS)

    def test_shifts_use_the_pre_seek_position_even_after_a_wrap_or_a_quiet_window(self):
        jump = -36_000
        tail = self.np.roll(self.ref, -jump)[:output.WINDOW * output.WINDOWS]
        tail[output.WINDOW:output.WINDOW * 2] = 0
        row = self.web_seek(tail, jump)
        self.assertEqual(row["seekWindowShifts"], [jump, None] + [jump] * (output.WINDOWS - 2))

    def test_web_output_reports_the_scheduled_jump_separately_from_the_music(self):
        monitor = output.Output.__new__(output.Output)
        monitor.samples = [self.stereo(self.signal())] * 2
        with self.assertRaisesRegex(ValueError, "Missing pre-seek window"):
            monitor.verify({})
        monitor.pre_seek = self.stereo(self.np.zeros(output.WINDOW))
        encoded = base64.b64encode(self.ref.astype(self.np.float32).tobytes()).decode()
        for jump, expected in [(-295_000.4, -39_000), (64_000, None), (None, None)]:
            with self.subTest(jump=jump), patch("builtins.print") as report:
                monitor.verify({"rate": output.RATE, "mono": encoded, "seekDeltaFrames": jump})
                start, seek = [json.loads(call.args[0]) for call in report.call_args_list]
                self.assertNotIn("scheduledShiftFrames", start)
                self.assertEqual(seek["scheduledShiftFrames"], expected)
                self.assertEqual(seek["openingShiftFrames"], 0)

    def test_mix_level_and_cues_do_not_hide_the_music_across_a_lap(self):
        actual = self.signal() * 0.4 + self.random.uniform(-0.02, 0.02, output.WINDOW * output.WINDOWS)
        result = output.compare(self.ref, self.stereo(actual))
        self.assertEqual(result["matches"], output.WINDOWS)
        self.assertEqual(result["forwardWindows"], output.WINDOWS)
        self.assertEqual(result["quietFrames"], 0)
        self.assertEqual(result["quietIntervals"], [])
        self.assertEqual(result["quietShiftFrames"], [])
        self.assertEqual(result["unmatchedWindows"], [])

    def test_a_quiet_interval_is_measured_separately_from_matching_the_music(self):
        actual = self.signal()
        actual[:500] = 0
        actual[output.WINDOW:2 * output.WINDOW] = 0
        actual[-500:] = 0
        actual[output.WINDOW - 1] = actual[2 * output.WINDOW] = 0.25
        result = output.compare(self.ref, self.stereo(actual))
        self.assertEqual(result["quietFrames"], output.WINDOW)
        self.assertEqual(result["quietRuns"], 1)
        self.assertEqual(result["quietIntervals"], [[output.WINDOW, 2 * output.WINDOW]])
        self.assertEqual(result["unmatchedWindows"], [1])
        self.assertEqual(result["matches"], output.WINDOWS - 1)

    def test_quiet_intervals_can_cross_a_window_or_leave_only_one_active_channel(self):
        signal = self.signal()
        exact = output.QUIET_FRAMES
        a, b = output.WINDOW - 12, 5 * output.WINDOW + 19
        signal[:2 * exact] = 0
        signal[-exact:] = 0
        for start, size in [(a, exact), (b, exact + 1), (b + 3 * exact, exact - 1), (b + 6 * exact, exact)]:
            signal[start:start + size] = 0
            signal[start - 1] = signal[start + size] = 0.25
        stereo = bytearray(self.stereo(signal))
        for frame in range(b + 6 * exact, b + 7 * exact):
            stereo[frame * 4:frame * 4 + 2] = b"\x00\x20"
        result = output.compare(self.ref, stereo)
        self.assertEqual(result["quietIntervals"], [[a, a + exact], [b, b + exact + 1]])
        self.assertEqual(result["quietRuns"], 2)
        self.assertEqual(result["quietFrames"], 2 * exact + 1)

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

    def test_the_same_quiet_interval_can_mute_delay_or_skip_music(self):
        # Both sides of this 11.6 ms gap still belong to the first 128 ms window.
        # The left comparison crosses the circular reference seam.
        a, b = 1124, 1681
        for shift in [0, a - b, 480]:
            with self.subTest(shift=shift):
                signal = self.signal()
                signal[b:] = self.np.roll(self.ref, 913 - shift)[b:len(signal)]
                signal[a:b] = 0
                signal[a - 1] = signal[b] = 0.25
                result = output.compare(self.ref, self.stereo(signal))
                self.assertEqual(result["quietIntervals"], [[a, b]])
                self.assertEqual(result["quietShiftFrames"], [shift])

    def test_the_seek_reference_does_not_wrap_a_large_advance(self):
        signal = self.ref[:output.WINDOWS * output.WINDOW].copy()
        a, b = output.WINDOW * 6, output.WINDOW * 6 + 480
        signal[a:b] = 0
        signal[b:] = self.ref[b + 65_000:len(signal) + 65_000]
        signal[a - 1] = signal[b] = 0.25
        result = output.compare(self.ref, self.stereo(signal), circular=False)
        self.assertEqual(result["quietShiftFrames"], [65_000])

    def test_multiple_intervals_keep_their_order_even_when_neighbors_are_too_short(self):
        signal = self.signal()
        for start in [200, 4000, 8500, 9000, len(signal) - 600]:
            signal[start:start + 300] = 0
            signal[start - 1] = signal[start + 300] = 0.25
        result = output.compare(self.ref, self.stereo(signal))
        self.assertEqual(result["quietShiftFrames"], [None, 0, None, None, None])

    def test_a_repeated_or_unrelated_flank_cannot_locate_the_gap(self):
        a, b = 12_000, 12_800
        for repeated in [False, True]:
            with self.subTest(repeated=repeated):
                signal = self.signal()
                ref = self.ref.copy()
                if repeated:
                    ref[90_000:92_000] = signal[b:b + 2000]
                else:
                    signal[b:b + 2000] = self.random.uniform(-0.5, 0.5, 2000)
                signal[a:b] = 0
                signal[a - 1] = signal[b] = 0.25
                result = output.compare(ref, self.stereo(signal))
                self.assertEqual(result["quietShiftFrames"], [None])

    def test_a_distinct_peak_wins_against_a_similar_passage(self):
        a, b = 12_000, 12_800
        signal = self.signal()
        signal[a:b] = 0
        signal[a - 1] = signal[b] = 0.25
        other = self.random.uniform(-0.6, 0.6, output.FLANK)
        for level, expected in [(0.1, None), (0.5, 0)]:
            with self.subTest(level=level):
                # Both copies match above 0.75. Only one is close enough to be ambiguous.
                ref = self.ref.copy()
                ref[90_000:90_000 + output.FLANK] = signal[b:b + output.FLANK] + level * other
                result = output.compare(ref, self.stereo(signal))
                self.assertEqual(result["quietShiftFrames"], [expected])

    def test_a_half_lap_difference_has_no_unique_sign(self):
        a, b = 12_000, 12_800
        signal = self.signal()
        signal[a:b] = 0
        signal[b:] = self.np.roll(self.ref, 913 + len(self.ref) // 2)[b:len(signal)]
        signal[a - 1] = signal[b] = 0.25
        result = output.compare(self.ref, self.stereo(signal))
        self.assertEqual(result["quietShiftFrames"], [None])

    def test_missing_samples_or_an_unusable_reference_cannot_pass(self):
        actual = self.stereo(self.signal())
        with self.assertRaises(ValueError):
            output.compare(self.ref, actual[:-4])
        for ref in ([], self.signal(), [0.0] * len(self.ref), [float("nan")] * len(self.ref)):
            with self.assertRaises(ValueError):
                output.compare(ref, actual)


if __name__ == "__main__":
    unittest.main()
