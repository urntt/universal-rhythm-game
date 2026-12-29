"""Hand-checked beat positions for the CC0 feature charts, independent of the URG parser."""

from fractions import Fraction as F


SONG_SECONDS = 16


# beat zero (seconds), first tempo, beat of the change, second tempo, last click, note onsets.
# One tone per distinct start time, including Slide heads and Hold starts. The fake RPE Tap at beat 7 is silent.
TRACKS = {
    "simai": (F(1, 2), 120, 18, 150, 31, (*range(22), *(F(n, 4) for n in range(88, 97)))),
    "rpe": (F(3, 25), 160, 16, 200, 27, (1, 2, 3, F(11, 2), 6, 9, F(53, 3))),
}


# Song time of the exported PEZ origin. Phira holds the clock at zero through the
# offset. The Simai fixture has a real note on its first beat and needs a lead-in.
PEZ_ORIGIN = {"simai": F(0), "rpe": TRACKS["rpe"][0]}


# Start beat and release time in seconds. Touch Hold at E1 is part of the Simai sample.
HOLDS = {
    "simai": ((8, F(5)), (9, F(6)), (16, F(9)), (24, F(67, 5))),
    "rpe": ((3, F(399, 200)),),
}

# Playable RPE notes sorted by audio time. The final three columns are side, X, and converted ring key.
RPE_NOTES = (
    ("tap", "above", -375, 2),
    ("tap", "above", 375, 7),
    ("hold", "above", -75, 4),
    ("drag", "above", 75, 5),
    ("flick", "above", 225, 6),
    ("tap", "above", 0, 4),
    ("tap", "below", -225, 2),
)


def at(track, beat):
    """Convert a hand-checked beat to an exact position in the audio."""
    first, initial, change, second, _, _ = TRACKS[track]
    return first + min(beat, change) * F(60, initial) + max(0, beat - change) * F(60, second)


def markers(track):
    """Yield the left-channel beats and right-channel notes in audio time."""
    _, _, change, _, end, notes = TRACKS[track]
    for beat in range(end + 1):
        yield 0, at(track, beat), "tempo" if beat == change else "beat"
    for beat in notes:
        yield 1, at(track, beat), "note"


# Input, output path, adapter and conversion options. The output suffix distinguishes folders from packages.
CASES = (
    ("rpe", "rpe.pez", "pez", ()),
    ("rpe", "rpe-pec.pez", "pez", ("--pez-format", "pec")),
    ("rpe", "rpe-pgr.pez", "pez", ("--pez-format", "pgr")),
    ("rpe", "rpe-pbc.pez", "pez", ("--pez-format", "pbc")),
    ("simai", "simai.adx", "adx", ()),
    ("simai", "simai-again", "simai", ()),
    ("simai", "simai-best.pez", "pez", ()),
    ("simai", "simai-gameplay.pez", "pez", ("--strategy", "gameplay")),
    ("simai", "simai-presentation.pez", "pez", ("--strategy", "presentation")),
    ("rpe", "rpe-ring.adx", "adx", ()),
    ("rpe", "rpe-ring", "simai", ()),
)


# The cue is in song time. A still is sampled 80 ms early, while the approaching note can still be seen.
CHECKPOINTS = {
    "rpe": (
        (1, "首个 Tap", "从左侧首个 Tap 检查 120 毫秒的谱面偏移。"),
        (3, "长按起点", "Hold 在第 3 拍开始，第 5 拍结束。右声道只标记起点。"),
        (F(11, 2), "Drag", "此处的起点为 2.1825 秒。PBC 取整到 2.183 秒。"),
        (6, "Flick", "检查右侧 Flick 的位置，以及转为圆环后对应的绝赞保护 Tap。"),
        (7, "假音符", "中心的 Tap 不参与判定，右声道应无提示。PGR 导出会移除这个音符。"),
        (9, "父子线", "子线的 Tap 会随父线移动。对照报告检查失去父子关系后的差异。"),
        (16, "变速", "左声道的高音标记从 160 到 200 BPM 的切换。检查旋转和下一拍间距。"),
        (F(53, 3), "下侧音符", "最后一个 Tap 从判定线下方靠近，在 6.620 秒到达。"),
    ),
    "simai": (
        (0, "第一拍", "从 1 号键开始，第一拍在 0.500 秒。"),
        (4, "绝赞与保护", "5 号键为绝赞，随后 6 号键有保护。核对转换报告中的替代方式。"),
        (10, "同键重叠", "5 号键长按尚未结束，又出现 1 和 5 同押。检查按住与重新按下的处理。"),
        (12, "分支滑动", "第 11 拍的星星在此出发，滑向 5 和 7 号键。此时还有一颗新星星。检查连续 Drag。"),
        (15, "中心触摸", "B1 后出现中心 Touch，下一拍是 E1 的 Touch Hold。比较三种转换布局。"),
        (18, "变速", "节拍从 120 变为 150 BPM，滑动经过 3 号键到达 5 号键。"),
        (20, "倍速", "检查 HS 变速之后 1 和 8 号键以及紧接的十六分音符。"),
        (24, "定长 Hold", "最后一个 Hold 持续 1.5 秒，11.900 秒开始，13.400 秒结束。"),
    ),
}


def cues(track):
    return [
        {"beat": str(beat), "label": label, "hint": hint, "at": float(at(track, beat))}
        for beat, label, hint in CHECKPOINTS[track]
    ]
