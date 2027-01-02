import { logEvent } from "./journal.mjs";
import {
    $, act, button, choice, el, format, icon, notice, onPanelClose, panel, report, row, slider, sliderEditor, t, toggle,
    tip, translate,
} from "./ui.mjs";
import options from "./options.mjs";
import {
    feedbackFields, followsRing, gradeDistances, mappingSwitches, ringMeters, scopedFields, statSwitches,
    validFeedback, viewChoices,
} from "./catalog.mjs";
import * as db from "./database.mjs";
import { calibration } from "./calibration.mjs";
import { excludeOutputs, offsetKey, outputOffset, readOffsets } from "./offsets.mjs";
import { diagnostics } from "./diagnostics.mjs";
import { ZOOM_LEVELS } from "./timeline.mjs";
import { hitKeys } from "./hit-levels.mjs";
import {
    SPEED_KEYS, clampSpeed, containsSpeed, movedRate, movedSpeed, readSpeed, speedEditor, speedLabel, speedTitle,
    MOTION_KEYS, playbackRate, stepper,
} from "./speed.mjs";
import { bindHudLayout, checkedLayout } from "./hud-layout.mjs";
import { bindInputMarkers } from "./input-markers.mjs";
import { skinPanel } from "./skins.mjs";

const KEY = "urg.preferences.1";
const defaults = {
    lang: navigator.language.startsWith("zh") ? "zh-CN" : "en",
    theme: "dark", strategy: "best_effort", rate: 1, unit: "seconds",
    ringSpeed: options.ringSpeed.default, touchSpeed: options.ringSpeed.default, scroll: options.scroll.default,
    appearRate: options.appearRate.default, slideFadeMs: options.slideFadeMs.default,
    music: 75, normalizeMusic: false, hits: 28, guide: 0, pitch: true, nightcore: false, ...readOffsets(),
    brightness: options.backgroundPercent,
    coverBlur: options.coverBlur[0].id,
    auto: true, effects: true, screenEffects: true, contacts: true, hud: true, wave: true, density: true,
    fps: 0, monitor: false, compatibility: false, hide: false, doublePause: false, reduceMotion: false,
    video: true, touchLine: false, inputMarkers: false, hudLayout: {},
    breakFlick: false,
    allBreak: false,
    allEx: false,
    allTouch: false,
    ringFlicks: options.ringFlicks[0].id,
    ringDrags: options.ringDrags[0].id,
    ringLanes: options.ringLanes[0].id,
    ringRotation: options.ringRotation[0].id,
    ringMirror: options.mirror[0].id,
    slideStyle: options.slideStyle[0].id,
    pathFlick: options.pathFlick[0].id,
    dragFlick: options.dragFlick[0].id,
    ringGrade: options.ringGrade[0].id,
    lineGrade: options.lineGrade[0].id,
    perfectLabel: options.perfectLabel[0].id,
    breakLabel: options.breakLabel[0].id,
    holdLabel: options.holdLabel[0].id,
    noteFilter: options.ringFilter[0].id,
    touchFilter: options.ringFilter[0].id,
    slideFilter: options.ringFilter[0].id,
    breakFilter: options.ringFilter[0].id,
    fastLate: options.timingDefault,
    breakFastLate: options.timingDefault,
    lineFilter: options.lineFilter[0].id,
    lineFade: options.lineFade[0].id,
    areaFeedback: options.areaFeedback[0].id,
    touchRadius: options.touchRadius[0].id,
    sensorStyle: options.sensorStyle[0].id,
    ringPrimary: options.ringMeters[0].id,
    ringSecondary: options.ringMeters[1].id,
    ringCenter: options.ringMeters[2].id,
    slideSpacing: options.slideSpacing[0].id,
    lineIndicator: options.lineIndicator[0].id,
    lineMirror: options.mirror[0].id,
    lineAspect: options.lineAspect[0].id,
    outerDistance: options.gradeDistance,
    innerDistance: options.gradeDistance,
    ...Object.fromEntries(Object.entries(scopedFields).map(([key, option]) => [key, option.initial])),
};

export function preferences(saved) {
    const result = { ...defaults };
    try {
        if (saved === undefined) saved = JSON.parse(localStorage.getItem(KEY) || "{}");
        saved = db.splitEffects(saved);
        for (const [key, value] of Object.entries(defaults)) {
            if (typeof saved[key] === typeof value) result[key] = saved[key];
        }
        for (const key of ["music", "hits", "guide", "brightness"]) {
            result[key] = Math.max(0, Math.min(100, result[key]));
        }
        if (!["dark", "light"].includes(result.theme)) result.theme = defaults.theme;
        if (!["zh-CN", "en"].includes(result.lang)) result.lang = defaults.lang;
        if (!["best_effort", "gameplay", "presentation"].includes(result.strategy)) result.strategy = defaults.strategy;
        for (const key of gradeDistances) {
            if (!Number.isInteger(result[key]) || result[key] < 0 || result[key] > 100) result[key] = defaults[key];
        }
        for (const [key, option] of Object.entries(scopedFields)) {
            const value = Object.hasOwn(saved, option.portable) ? saved[option.portable]?.[option.id] : result[key];
            result[key] = validFeedback(option, value) ? value : option.initial;
        }
        for (const key of Object.keys(previewChoices)) {
            if (!viewChoices(key).some(item => item.id === result[key])) result[key] = defaults[key];
        }
        // A typed rate can fall between the listed ones (D814).
        if (!containsSpeed(options.rate, result.rate)) result.rate = defaults.rate;
        for (const key of SPEED_KEYS) {
            if (!containsSpeed(stepper(key), result[key])) result[key] = defaults[key];
        }
        if (!options.fps.includes(result.fps)) result.fps = defaults.fps;
        result.hudLayout = checkedLayout(result.hudLayout);
        Object.assign(result, readOffsets(saved));
        if (!["measures", "frames", "beats", "seconds"].includes(result.unit)) result.unit = "seconds";
    } catch {
        notice(t("本次使用默认设置", "Using default settings for this session."));
    }
    return result;
}

// The decoder and output-specific calibrations belong to this device. The general offset remains portable.
export function portablePreferences(saved) {
    const result = preferences(saved);
    for (const [key, { portable, id }] of Object.entries(scopedFields)) {
        (result[portable] ??= {})[id] = result[key];
        delete result[key];
    }
    delete result.video;
    excludeOutputs(result);
    return result;
}

let baseline;
let writes = Promise.resolve();
let writing = false;
let pending = {};
let dismissFailure;

// Read the v1 profile only if this origin has no IndexedDB settings. A racing tab may migrate first.
export async function loadPreferences() {
    try {
        const stored = await db.settings() ?? await db.saveSettings(preferences(), {});
        baseline = preferences(stored.data);
    } catch {
        baseline = preferences();
        logEvent("settingsUnavailable");
        notice(t("本次设置仅在当前页面有效", "Settings are temporary for this session."));
    }
    return { ...baseline };
}

export function save(prefs) {
    const changed = Object.fromEntries(Object.entries(prefs).filter(([k, v]) => baseline?.[k] !== v));
    baseline = { ...prefs };
    Object.assign(pending, changed);
    writePending();
}

function writePending() {
    if (writing || !Object.keys(pending).length) return;
    writing = true;
    // Coalesce slider movement while the previous transaction commits. On failure keep the unsaved
    // keys for the next attempt. Do not reapply untouched settings that another tab may have edited.
    writes = Promise.resolve().then(async () => {
        try {
            while (Object.keys(pending).length) {
                const delta = pending;
                pending = {};
                try {
                    await db.saveSettings(defaults, delta);
                } catch (error) {
                    pending = { ...delta, ...pending };
                    throw error;
                }
            }
            dismissFailure?.();
            dismissFailure = undefined;
        } finally {
            writing = false;
        }
    });
    writes.catch(() => {
        logEvent("settingsFailed");
        dismissFailure = notice(t("无法保存设置，请检查存储空间和权限", "Cannot save settings. Check browser storage."));
    });
}

export function flushSettings() {
    // A new backup attempt can retry a failed write even when no slider has moved since.
    writePending();
    return writes;
}

export async function applySettings(player, next) {
    const previous = { ...player.prefs };
    baseline = preferences(next);
    Object.assign(player.prefs, baseline);
    appearance(player.prefs);
    player.onlanguage?.();
    player.onrate?.();
    if (previous.compatibility !== baseline.compatibility) player.createPainter();
    for (const key of ["rate", "scroll", "auto", "effects", "screenEffects", "contacts"]) {
        await player.control(key, Number(player.viewValue(key)));
    }
    await player.control("ringSpeeds", player.viewValue("ringSpeed"), player.viewValue("touchSpeed"));
    player.onspeeds?.();
    player.appearance();
    player.details();
}

export function appearance(prefs) {
    document.documentElement.classList.toggle("light", prefs.theme === "light");
    document.documentElement.classList.toggle("reduce-motion", prefs.reduceMotion);
    translate(prefs.lang);
    $("unit").value = prefs.unit;
}

function musicLevels(player, set) {
    const { chartSession, prefs } = player;
    let refresh;
    const music = slider(t("音乐", "Music"), prefs.music, value => {
        set("music", value);
        refresh?.();
    });
    if (!player.viewOverrides) return { rows: [music] };
    const saved = () => player.viewOverrides?.musicOffset ?? 0;
    const readout = offset => {
        const total = Number(player.mixer.musicPercent(offset).toFixed(2));
        const delta = (offset > 0 ? "+" : "") + offset + "%";
        return [delta + "\n" + t("合计 ", "Total ") + total + "%", delta + t("，合计 ", ", total ") + total + "%"];
    };
    let revision = 0;
    const editor = sliderEditor(t("本谱音乐", "Chart music"), saved(), () => ++revision, -100, 100, readout);
    const input = editor.root.control;
    refresh = () => editor.update(input.valueAsNumber);
    // Commit on release. A slow transaction cannot replace the preview of a subsequent drag.
    const submit = async value => {
        if (chartSession !== player.chartSession || player.openingChart) return;
        const current = ++revision;
        try {
            await player.setOverride("musicOffset", value || undefined, chartSession);
        } finally {
            if (chartSession === player.chartSession && current === revision) editor.update(saved());
        }
    };
    input.onchange = act(() => submit(input.valueAsNumber));
    editor.root.classList.add("timed-adjustment");
    editor.root.dataset.help = t("在音乐音量上加减，静音时保持静音。松开后应用",
        "Add to Music for this difficulty. Muting Music takes priority. Release to apply.");
    const reset = button("", () => {
        editor.update(0);
        return submit(0);
    }, "reset", "square");
    tip(reset, t("重置本谱音乐", "Reset chart music"));
    const group = el("div", undefined, "scope-toggle");
    group.append(editor.root, reset);
    return { rows: [music, group], refresh };
}

// Each difficulty can still be saving while the mixer is closed or another one opens.
// Share only the latest submitted value across openings. A drag stays local until release.
function chartOffsets(player, library) {
    const pending = new WeakMap();
    const warnings = new WeakMap();
    return {
        current(session) {
            return pending.get(session)?.value ?? player.chartOffsetMs;
        },
        controls(session, initial, preview) {
            const limit = options.offsetLimitMs;
            const chart = slider(t("本谱画面", "This chart"), initial, (n) => {
                // A pending write must never move the thumb underneath a new drag.
                const previous = pending.get(session);
                if (previous) previous.restore = undefined;
                preview(n);
            }, -limit, limit, " ms");
            const input = chart.control;
            const show = (n) => {
                if (!input.isConnected) return;
                input.value = n;
                input.oninput();
            };
            const previous = pending.get(session);
            if (previous) previous.restore = show;

            const submit = async (value) => {
                const request = { value, restore: show };
                pending.set(session, request);
                try {
                    await library.setChartOffset(player, value, session);
                    warnings.get(session)?.();
                    warnings.delete(session);
                } catch (cause) {
                    // The library logs failed transactions. A newer edit already supersedes this one.
                    if (pending.get(session) !== request) return;
                    if (session === player.chartSession) request.restore?.(player.chartOffsetMs);
                    const error = Error(t(
                        "本谱画面偏移未保存，请检查浏览器存储空间和权限后重试。",
                        "Chart offset not saved. Check site storage and permissions, then try again.",
                    ), { cause });
                    warnings.set(session, report(error));
                } finally {
                    if (pending.get(session) === request) pending.delete(session);
                }
            };
            input.onchange = act(() => submit(input.valueAsNumber));
            const reset = button(t("重置本谱校正", "Reset chart offset"), () => {
                show(0);
                return submit(0);
            }, "close");
            return { chart, reset };
        },
    };
}

// A file picker may finish after the dialog opens. Cover both that case and
// opening the dialog while a selection is still reading its library record.
function chartPanel(player, title, show, side = false) {
    let first;
    const render = () => {
        let focus;
        if (player.openingChart) {
            const status = el("p", $("loading").textContent, "hint");
            status.setAttribute("role", "status");
            panel(title, [status], side);
            focus = $("close");
        } else {
            focus = show(title);
        }
        first = $("panelContent").firstElementChild;
        return focus;
    };
    const focus = render();
    const refresh = act(() => {
        if ($("panel").open && first.isConnected) render();
    });
    player.onchartchange = refresh;
    onPanelClose(() => {
        if (player.onchartchange === refresh) player.onchartchange = undefined;
    });
    return focus;
}

export function panels(player, library, refresh, offline, backups) {
    const offsets = chartOffsets(player, library);
    const prefs = player.prefs;
    const set = (key, value) => {
        prefs[key] = value;
        save(prefs);
        player.appearance();
    };
    const check = (name, key, help) => toggle(name, prefs[key], async (yes) => {
        if (["auto", "effects", "screenEffects", "contacts"].includes(key)) await player.control(key, Number(yes));
        set(key, yes);
    }, help);
    const range = (name, key) => slider(name, prefs[key], (value) => set(key, value));
    const skipVideo = () => {
        if (!player.viewOverrides) return [];
        const session = player.chartSession;
        const row = toggle(t("仅此谱面关闭视频", "Skip video for this chart"),
            Boolean(player.viewOverrides.skipVideo), async yes => {
                if (session !== player.chartSession || player.openingChart) return;
                try {
                    await player.setOverride("skipVideo", yes, session);
                } finally {
                    if (session === player.chartSession) {
                        row.querySelector("input").checked = Boolean(player.viewOverrides?.skipVideo);
                    }
                }
            }, t("只影响当前难度。取消后由本机视频开关控制。",
                "Only affects this difficulty. The device video switch still applies."));
        return [row];
    };
    // The same slider and typed value as the player's speed button (D813).
    const speed = (key) => {
        const session = player.chartSession;
        const editor = speedEditor(key, player.viewValue(key), (value) => {
            if (session !== player.chartSession) return;
            setSpeed(player, key, value).catch(error => {
                editor.update(player.viewValue(key));
                report(error);
            });
        });
        if (MOTION_KEYS.includes(key)) {
            const help = key === "appearRate" ? t(
                "调小会更早出现。Tap、Hold 和星星头的落点时间不变",
                "Lower values show Taps, Holds and star heads earlier. Hit times stay fixed.",
            ) : t(
                "按毫秒调整圆环箭头，负值提前，正值延后。引导星不变",
                "Move ring arrows earlier (negative ms) or later (positive ms). Guides keep their timing.",
            );
            for (const control of [editor.range, editor.input]) {
                control.dataset.help = help;
                control.setAttribute("aria-description", help);
            }
        }
        const line = el("div", undefined, "row speed-row");
        const title = speedTitle(key) + (key === "slideFadeMs" ? " (ms)" : "");
        const label = el("span", title, "scope-label");
        label.append(scopeButton(player, key, () => editor.update(player.viewValue(key))));
        line.append(label, editor.root);
        return line;
    };
    const adjustment = (key, afterSync) => {
        const session = player.chartSession;
        let revision = 0;
        const sync = () => {
            editor.update(player.viewValue(key));
            afterSync?.();
        };
        const update = async value => {
            if (session !== player.chartSession || player.openingChart) return;
            const current = ++revision;
            try {
                if (isLocal(player, key)) await commitView(player, key, value, session);
                else {
                    set(key, value);
                    player.invalidate();
                }
            } finally {
                if (revision === current && session === player.chartSession) sync();
            }
        };
        const group = el("div", undefined, "scope-toggle");
        const option = scopedFields[key];
        if (option?.group === "hit_levels") group.classList.add("hit-level");
        const title = option ? t(...option.names) : percentageTitle(key);
        const editor = adjustmentEditor(player, option, title, player.viewValue(key), update);
        group.append(editor.root, scopeButton(player, key, sync));
        return group;
    };
    const mapping = (key, afterSync) => {
        const session = player.chartSession;
        const update = async (value) => {
            if (session !== player.chartSession || player.openingChart) return;
            try {
                if (isLocal(player, key)) await commitView(player, key, value, session);
                else {
                    set(key, value);
                    await refreshMapping(player, key);
                }
            } finally {
                sync();
            }
        };
        const binary = Object.hasOwn(switchNames, key);
        const line = binary ? toggle(t(...switchNames[key]), player.viewValue(key), update,
            switchHelp[key] && t(...switchHelp[key]))
            : choice(t(...previewChoices[key]), viewChoices(key).map(item => [item.id, t(item.zh, item.en)]),
                player.viewValue(key), value => update(key === "ringRotation" ? Number(value) : value));
        if (key === "coverBlur") line.dataset.help = t(
            "只模糊播放背景的曲绘，封面和视频保持清晰",
            "Soften the background artwork. Keep the cover and video sharp.",
        );
        if (key === "lineAspect") line.dataset.help = t(
            "只调整原生下落谱。跟随谱面会读取谱包比例，原始画布则保留谱面格式的坐标",
            "Native Falling only. Follow chart uses package settings. Original canvas keeps source coordinates.",
        );
        if (key === "lineMirror") line.dataset.help = t(
            "只翻转谱面和落点，背景、计分和控件保持原样",
            "Mirror the chart and hit positions. Keep the background, score and controls in place.",
        );
        if (key === "ringMirror") line.dataset.help = t(
            "先翻转圆环键位、Touch 和 Slide，再按键位旋转",
            "Reflect keys, Touches and Slides before rotating the ring.",
        );
        if (key === "ringRotation") line.dataset.help = t(
            "每键 45°，正数顺时针，负数逆时针",
            "Each key is 45°. Positive steps turn clockwise and negative steps turn counterclockwise.",
        );
        if (key === "lineIndicator") line.dataset.help = t(
            "谱面指定颜色优先。自动演示按全 Perfect 着色，关闭演示后为白色",
            "Chart colors win. Auto uses all Perfect. With Auto off, plain lines are white.",
        );
        if (key === "slideSpacing") line.dataset.help = t(
            "改变圆环连锁轨迹接点的箭头排列，引导星和判定时刻不变",
            "Space arrows across ring Slide joints. Guide motion and timing stay unchanged.",
        );
        const explainStat = () => {
            if (!ringMeters.includes(key)) return;
            const item = viewChoices(key).find(item => item.id === player.viewValue(key));
            if (item?.help) line.dataset.help = t(...item.help);
        };
        explainStat();
        if (key === "sensorStyle") line.dataset.help = t(
            "选择红绿轮廓、黑色明暗或经典蓝红填色。需打开圆环触区图。",
            "Choose outlines, light and dark shading or classic blue and red. Enable Ring touch areas to see them.",
        );
        if (key === "touchRadius") line.dataset.help = t(
            "显示演示触点的范围。绿色采样点与中心同区，黄色表示跨区。",
            "Green samples share the center area. Amber samples touch another area.",
        );
        if (key === "areaFeedback") line.dataset.help = t(
            "触点进入时短暂点亮。外圈为 A，内圈为 B、C、E。需打开打击特效。",
            "Pulse on entry. Outer covers A, inner covers B, C and E. Requires hit effects.",
        );
        if (key === "lineFade") line.dataset.help = t(
            "命中前 440 到 220 毫秒渐变，长按按起点计算",
            "Fade 440 to 220 ms before each note starts, including Holds.",
        );
        const sync = () => {
            if (binary) line.querySelector("input").checked = player.viewValue(key);
            else line.querySelector("select").value = player.viewValue(key);
            explainStat();
            afterSync?.();
        };
        const group = el("div", undefined, "scope-toggle");
        group.append(line, scopeButton(player, key, sync));
        return group;
    };
    const slideOptions = () => {
        // Only replace the dependent row. Keep focus, panel scroll and playback on the original control.
        const detail = el("div");
        const update = () => {
            const style = player.viewValue("slideStyle");
            detail.hidden = style === "original";
            detail.replaceChildren();
            if (!detail.hidden) detail.append(mapping(style === "independent" ? "dragFlick" : "pathFlick"));
        };
        update();
        return [mapping("slideStyle", update), detail];
    };
    const audio = () => chartPanel(player, t("音量和同步", "Mixer & sync"), showAudio, true);
    const showAudio = (title) => {
        const { info, chartSession } = player;
        const limit = options.offsetLimitMs;
        const total = el("p", undefined, "hint");
        let chartMs = offsets.current(chartSession);
        const sum = () => {
            const ms = outputOffset(prefs) + chartMs;
            const level = $("chart").selectedOptions[0]?.textContent ?? info.id;
            total.textContent = level + t(" · 合计 ", " · Total ") + (ms > 0 ? "+" : "") + ms + " ms";
        };
        const output = el("div", undefined, "output-offset");
        const updateOutput = () => {
            const key = offsetKey(prefs);
            const inherit = button(t("沿用全局", "Use global") + " (" + prefs.offset + " ms)", () => {
                set(key, null);
                updateOutput();
                output.querySelector("input").focus();
            }, "back");
            inherit.disabled = prefs[key] == null;
            output.replaceChildren(slider(t("画面偏移", "Visual offset"), outputOffset(prefs), (n) => {
                set(key, n);
                inherit.disabled = false;
                if (Number.isInteger(chartMs)) sum();
            }, -limit, limit, " ms"));
            if (key !== "offset") output.append(inherit);
            if (Number.isInteger(chartMs)) sum();
        };
        updateOutput();
        const pitchName = () => prefs.nightcore
            ? t("常规保调", "Keep pitch (normal)") : t("保持音高", "Keep pitch");
        const pitch = check(pitchName(), "pitch", t(
            "关闭 Nightcore 后，变速时保持原音高",
            "Keep the original pitch at different speeds when Nightcore is off.",
        ));
        const nightcore = toggle("Nightcore", prefs.nightcore, async enabled => {
            prefs.nightcore = enabled;
            pitch.firstElementChild.textContent = pitchName();
            player.onrate?.();
            try {
                await player.control("rate", playbackRate(prefs));
            } catch (error) {
                if (prefs.nightcore === enabled) {
                    prefs.nightcore = !enabled;
                    nightcore.querySelector("input").checked = prefs.nightcore;
                    pitch.firstElementChild.textContent = pitchName();
                    player.onrate?.();
                    player.appearance();
                }
                throw error;
            }
            if (prefs.nightcore === enabled) set("nightcore", enabled);
        }, t(
            "基础倍速乘以 1.5，最高 4×，音高随速度变化",
            "Multiply the base speed by 1.5, up to 4×. Pitch follows speed.",
        ));
        const targets = options.calibrationTargets.map(({ id, zh, en }) => [id, t(zh, en)]);
        const music = musicLevels(player, set);
        const status = el("p", undefined, "hint music-level");
        status.setAttribute("role", "status");
        const readLevel = () => {
            if (!status.isConnected || chartSession !== player.chartSession) return;
            music.refresh?.();
            const { state, lufs, db } = player.mixer.musicLevel;
            status.hidden = state === "off";
            const text = state === "off" ? "" : state === "ready" ?
                lufs.toFixed(1) + " LUFS · " + (db > 0 ? "+" : "") + db.toFixed(1) + " dB" :
                state === "measuring" ? t("正在测量响度…", "Measuring loudness…") :
                state === "onPause" ? t("暂停后应用", "Applies on pause") :
                    t("无法测量，沿用原音量", "No measurement. Keeping the original level.");
            if (status.textContent !== text) status.textContent = text;
        };
        const controls = [
            ...music.rows,
            mapping("normalizeMusic"), status,
            range(t("打击音", "Hit sounds"), "hits"),
            range(t("正解音", "Timing guide"), "guide"),
            nightcore, pitch,
            choice(t("校正方案", "Calibration"), targets, prefs.calibrationTarget, (id) => {
                set("calibrationTarget", id);
                updateOutput();
            }),
            output,
        ];
        if (Number.isInteger(chartMs)) {
            const { chart, reset } = offsets.controls(chartSession, chartMs, (n) => {
                chartMs = n;
                sum();
            });
            controls.push(chart, total, reset);
            if (library.temporary) {
                controls.push(el("p", t("曲库不可用，本谱校正仅本次有效。",
                    "Library unavailable. Chart offset lasts for this session."), "hint"));
            }
        }
        const returnToButton = () => audio().focus();
        const launch = button(t("音画校准", "Timing calibration"),
            () => calibration(player, set, returnToButton), "pulse");
        controls.push(
            el("p", t("画面偏晚时调大偏移。切换方案不更改声音输出。",
                "Increase the offset if notes appear late. Profiles leave audio routing unchanged."), "hint"),
            launch,
            el("h3", t("打击音分组", "Hit groups")),
            el("p", t("相对于打击音音量。100% 保持原样。", "Relative to Hit sounds. 100% keeps the original level."),
                "hint"),
            ...hitKeys.map(key => adjustment(key)),
        );
        panel(title, controls, true);
        readLevel();
        player.mixer.addEventListener("musiclevel", readLevel);
        onPanelClose(() => player.mixer.removeEventListener("musiclevel", readLevel));
        return launch;
    };
    const zoom = () => choice(t("缩放时间轴", "Zoom timeline"),
        ZOOM_LEVELS.map((level) => [level, level + "×"]), player.timeline.scale, (value) => {
            player.timeline.zoom(player.state.at, Number(value));
            player.invalidate();
        });
    const display = () => chartPanel(player, t("预览选项", "View options"), showDisplay, true);
    const showDisplay = (title, all = false) => {
        const field = player.info?.field === "ring" ? "ring" : "line";
        // Only swap the stat editors. The selector that triggered the change keeps focus and scope.
        const stats = el("div", undefined, "stat-controls");
        const syncStats = () => {
            const selected = followsRing(player) ? "ring" : field;
            const keys = Object.keys(feedbackFields).filter(key => {
                const { field, id } = feedbackFields[key];
                return statSwitches.includes(id) && (all || field === selected);
            });
            stats.replaceChildren(
                ...(all || selected === "ring" ? ringMeters.map(key => mapping(key)) : []),
                ...keys.map(key => adjustment(key)),
            );
        };
        syncStats();
        const adjustments = section => Object.keys(feedbackFields).filter(key => {
            const item = feedbackFields[key];
            const applicable = item.field === field && (!item.mappedLinesOnly || player.info?.mapping);
            return !statSwitches.includes(item.id) && item.section === section && (all || applicable);
        }).flatMap(key => {
            const row = adjustment(key, key === "lineFeedback.follow_ring" ? syncStats : undefined);
            if (key === "ringFeedback.sensor_opacity") return [row, mapping("touchRadius"), mapping("areaFeedback")];
            return key === "ringFeedback.sensor_map" ? [row, mapping("sensorStyle")] : [row];
        });
        const groups = {
            playback: [
                ...(player.info && !$("player").hidden ? [zoom()] : []),
                ...(player.skins && !$("player").hidden ? [button(t("游玩皮肤", "Play skins"),
                    () => skinPanel(player, display))] : []),
                check(t("自动演示", "Auto play"), "auto"),
                ...SPEED_KEYS.map(speed),
            ],
            display: [
                check(t("判定和分数", "Judgment and score"), "hud"),
                check(t("触摸轨迹", "Touch trails"), "contacts"),
                check(t("打击特效", "Hit effects"), "effects",
                    t("命中闪光、长按反馈和烟花", "Bursts, hold feedback and fireworks")),
                check(t("屏幕特效", "Screen effects"), "screenEffects",
                    t("谱面编排的屏幕着色器", "Screen shaders authored in the chart")),
                ...(player.backend === "Canvas 2D" ? [el("p", t(
                    "兼容绘制保留打击特效，暂时不显示全屏着色器。",
                    "Canvas 2D keeps hit effects but skips full-screen shaders.",
                ), "hint")] : []),
                check(t("背景视频", "Background video"), "video"),
                ...skipVideo(),
                adjustment("brightness"),
                mapping("coverBlur"),
                check(t("音乐波形", "Waveform"), "wave"),
                check(t("音符密度", "Note density"), "density"),
                check(t("播放时隐藏控件", "Hide controls during playback"), "hide",
                    t("播放中空闲 3 秒后隐藏，移动指针恢复", "Hide after 3 s idle. Move to reveal.")),
                check(t("双击暂停", "Double-tap to pause"), "doublePause",
                    t("连续点两次暂停键，空格键仍可直接暂停。", "Press Pause twice. Space still pauses immediately.")),
                check(t("实际触点", "Input markers"), "inputMarkers",
                    t("标出手指或鼠标按下的位置，不会触发判定。", "Mark current touch and mouse positions. This does not judge notes.")),
                ...adjustments("display"),
            ],
            contacts: adjustments("contacts"),
            ring: [
                ...["ringFlicks", "ringDrags", "ringLanes", "ringMirror", "ringRotation", "slideSpacing"]
                    .map(key => mapping(key)),
            ],
            mods: [
                ...mappingSwitches.filter(key => key.startsWith("all")).map(key => mapping(key)),
            ],
            grades: [
                ...gradeKeys.map(key => mapping(key)),
                ...gradeDistances.map(key => adjustment(key)),
            ],
            feedback: [
                stats,
                ...adjustments("feedback"),
                el("p", t("贴图内的粒子无法单独关闭。", "Particles painted into an image stay visible."), "hint"),
            ],
            falling: [
                ...lineVisuals.map(key => mapping(key)),
                ...mappingSwitches.filter(key => !key.startsWith("all")).map(key => mapping(key)),
                ...slideOptions(),
                choice(t("近似映射策略", "Mapping"), [
                    ["best_effort", t("尽力转换", "Best effort")],
                    ["presentation", t("演出优先", "Presentation")],
                    ["gameplay", t("玩法优先", "Gameplay")],
                ], prefs.strategy, async (strategy) => {
                    if (player.info?.mapping) await player.layout(player.info.field, strategy);
                    set("strategy", strategy);
                }),
                button(t("快捷键", "Shortcuts"), shortcuts, "keys"),
            ],
        };
        const sections = options.viewSections.filter(({ id }) => groups[id].length).map(({ id, zh, en }) => {
            const heading = el("h3", t(zh, en), "view-section");
            heading.tabIndex = -1;
            return { id, heading, rows: groups[id] };
        });
        panel(title, sections.flatMap(({ heading, rows }) => [heading, ...rows]), true, sections);
    };
    const shortcuts = () => panel(t("快捷键", "Shortcuts"), [
        [t("播放或暂停", "Play or pause"), "Space"],
        [t("回到开头", "Start"), "Home"],
        [t("跳到结尾", "Go to end"), "End"],
        [t("按所选单位步进", "Selected step size"), "← →"],
        [t("按帧步进", "Step frames"), ", ."],
        [t("缩放时间轴", "Zoom timeline"), "Z"],
        [t("切换视图", "Switch layout"), "V"],
        [t("设置或清除循环", "Loop A / B / Off"), "L"],
        [t("切换书签", "Toggle bookmark"), "B"],
        [t("跳到下一个书签", "Next bookmark"), "Shift + B"],
        [t("下一档播放倍速", "Next playback speed"), "R"],
        [t("调快当前视图的流速", "Faster notes in this view"), "S"],
        [t("下一个难度", "Next difficulty"), "D"],
        [t("下一个步进单位", "Next step size"), "U"],
        [t("按住 Shift 反向", "Hold Shift to go back"), "Shift"],
        [t("全屏", "Fullscreen"), "F"],
        [t("音量和同步", "Mixer & sync"), "M"],
        [t("打开文件", "Open file"), "Ctrl + O"],
        [t("收藏", "Favorite"), "Ctrl + D"],
    ].map(([label, key]) => row(label, el("kbd", key))));
    const settings = () => panel(t("设置", "Settings"), [
        choice(t("语言", "Language"), [["zh-CN", "简体中文"], ["en", "English"]], prefs.lang, (value) => {
            set("lang", value);
            appearance(prefs);
            player.onlanguage?.();
            refresh();
            settings();
        }),
        choice(t("主题", "Theme"), [["dark", t("深色", "Dark")], ["light", t("浅色", "Light")]], prefs.theme, (v) => {
            set("theme", v);
            appearance(prefs);
            player.details();
        }),
        choice(t("帧率上限", "Frame limit"), [
            ...options.fps.map((fps) => [fps, fps ? String(fps) : t("跟随显示器", "Display refresh")]),
        ], prefs.fps, (n) => set("fps", Number(n))),
        check(t("性能监视器", "Performance monitor"), "monitor"),
        toggle(t("减少界面动效", "Reduce interface motion"), prefs.reduceMotion, (yes) => {
            set("reduceMotion", yes);
            appearance(prefs);
        }, t("界面直接切换，谱面特效保持原设置", "Skip interface transitions. Chart effects stay unchanged.")),
        toggle(t("兼容模式", "Compatibility mode"), prefs.compatibility, (yes) => {
            set("compatibility", yes);
            player.createPainter();
            settings();
        }),
        el("p", t("绘制后端 ", "Renderer ") + player.backend, "hint"),
        ...(player.skins && !$("player").hidden ? [button(t("游玩皮肤", "Play skins"),
            () => skinPanel(player, settings))] : []),
        button(t("预览选项", "View options"), () => chartPanel(player, t("预览选项", "View options"),
            title => showDisplay(title, true), true), "sliders"),
        button(t("音量和同步", "Mixer & sync"), audio, "volume"),
        button(t("快捷键", "Shortcuts"), shortcuts, "keys"),
        button(t("日志与诊断", "Logs & diagnostics"), () => diagnostics(player), "pulse"),
        button(t("离线备份", "Offline backups"), backups, "save"),
        button(t("离线使用", "Offline use"), offline, "save"),
    ]);
    $("settings").onclick = () => {
        // Full settings leave the preview. Quick overlays keep the current transport intent.
        player.suspend().catch(report);
        settings();
    };
    $("display").onclick = display;
    $("audio").onclick = audio;
    $("shortcuts").onclick = shortcuts;
    $("close").onclick = () => $("panel").close();
    $("panel").onclose = () => {
        if (!$("panel").open) player.reveal();
    };
    $("panel").onclick = (event) => {
        if (event.target !== $("panel")) return;
        const r = $("panel").getBoundingClientRect();
        if (event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom) {
            $("panel").close();
        }
    };
    $("mapped").onclick = () => {
        const report = player.info.mapping;
        panel(t("近似映射", "Approximate mapping"), [
            el("p", t("当前视图从原谱转换而来，切回原视图可查看原始演出。",
                "This layout was converted. Switch back to see the original presentation."), "hint"),
            ...[
                [t("源对象", "Source objects"), report.source_objects],
                [t("目标对象", "Output objects"), report.target_objects],
                [t("近似", "Approximated"), report.approximated],
                [t("丢失", "Lost"), report.lost],
                [t("外观差异", "Cosmetic"), report.cosmetic],
            ].map(([label, count]) => row(label, el("strong", String(count)))),
        ]);
    };
}

const gradeKeys = [
    "ringGrade", "lineGrade", "perfectLabel", "breakLabel", "holdLabel",
    "noteFilter", "touchFilter", "slideFilter", "breakFilter", "fastLate", "breakFastLate", "lineFilter",
];
const lineVisuals = ["lineFade", "lineIndicator", "lineMirror", "lineAspect"];
const previewChoices = {
    ringFlicks: ["Flick → 圆环", "Flick → Ring"],
    ringDrags: ["Drag → 圆环", "Drag → Ring"],
    ringLanes: ["圆环落点", "Ring keys"],
    ringRotation: ["圆环旋转", "Ring rotation"],
    ringMirror: ["圆环镜像", "Ring mirror"],
    slideStyle: ["Slide → 下落", "Slide → Falling"],
    pathFlick: ["整条转 Flick", "Replace path"],
    dragFlick: ["局部转 Flick", "Replace part"],
    ringGrade: ["圆环判定", "Ring judgments"],
    lineGrade: ["下落判定", "Falling judgments"],
    perfectLabel: ["最高判定", "Top ring grade"],
    breakLabel: ["Break 判定", "Break judgment"],
    holdLabel: ["圆环长按判定", "Ring hold labels"],
    noteFilter: ["普通筛选", "Key grades"],
    touchFilter: ["Touch 筛选", "Touch grades"],
    slideFilter: ["Slide 筛选", "Slide grades"],
    breakFilter: ["Break 筛选", "Break grades"],
    fastLate: ["普通快慢", "Fast / Late"],
    breakFastLate: ["Break 快慢", "Break Fast / Late"],
    lineFilter: ["下落筛选", "Falling grades"],
    lineFade: ["下落音符淡化", "Falling note fade"],
    areaFeedback: ["圆环触区反馈", "Ring touch feedback"],
    touchRadius: ["圆环触点半径", "Ring contact radius"],
    sensorStyle: ["圆环触区样式", "Ring touch area style"],
    ringPrimary: ["圆环主项", "Primary ring stat"],
    ringSecondary: ["圆环副项", "Secondary ring stat"],
    ringCenter: ["圆环中央", "Center ring stat"],
    slideSpacing: ["连锁 Slide 箭头", "Chained Slide arrows"],
    lineIndicator: ["判定线颜色", "Line color"],
    lineMirror: ["下落镜像", "Falling mirror"],
    lineAspect: ["下落画布比例", "Falling aspect ratio"],
    coverBlur: ["曲绘模糊", "Artwork blur"],
};

async function refreshMapping(player, key) {
    // Resolved by appearance() on both global and local changes.
    if (key === "coverBlur" || key === "normalizeMusic") return;
    if (gradeKeys.includes(key) || lineVisuals.includes(key) || ringMeters.includes(key)
        || key === "slideSpacing" || key === "touchRadius" || key === "sensorStyle"
        || key === "areaFeedback") {
        player.invalidate();
        return;
    }
    if (key.startsWith("all")) {
        await player.refreshNoteMods();
        return;
    }
    const target = key.startsWith("ring") ? "ring" : "lines";
    await player.refreshMapping(target, key === "ringMirror" || key === "ringRotation");
}

function percentageTitle(key) {
    if (key === "brightness") return t("背景亮度", "Background");
    return key === "outerDistance" ? t("外圈距离", "Key distance") : t("内圈距离", "Touch distance");
}

function adjustmentEditor(player, option, title, value, update) {
    if (typeof option?.initial === "boolean") {
        const help = option.id === "particles" ? t(
            "只影响程序绘制的附加粒子，贴图中的粒子会保留",
            "Affects extra particles only. Particles in the image stay visible.",
        ) : option.id === "lane_dividers" ? t(
            "仅在圆环转下落的八轨布局中显示边界。关闭后也会隐藏按列高亮",
            "Show boundaries in the eight-lane preview of a ring chart. Hiding them also hides lane highlights.",
        ) : option.id === "follow_ring" ? t(
            "同时沿用圆环的读数内容和开关。达成率与连击按原谱计算",
            "Use ring stats and visibility. Achievement and combo follow the original ring chart.",
        ) : option.id === "difficulty_color" ? t(
            "优先用谱面指定颜色，再按难度名称或排列顺序选色",
            "Use the chart color, then its difficulty name or position in the song.",
        ) : option.id === "score_color" ? t(
            "分数按达成率或满分占比着色，副项单独计算",
            "Color the two stats separately by achievement or share of the maximum score.",
        ) : option.id === "star_rotation" ? t(
            "星星头向外圈移动时自转。沿路径移动的引导星不受影响。",
            "Spin star heads on approach. Moving guides keep following their paths.",
        ) : option.id === "sensor_map" ? t(
            "查看 33 个触区。亮起的区域来自自动演示。",
            "Show 33 touch areas. Highlights follow the simulated fingers.",
        ) : option.id === "line_numbers" ? t(
            "按谱面顺序从 0 开始，透明线也显示。重合的线共用一组编号。",
            "Show zero-based chart indices, including hidden lines. Coincident lines share a label.",
        ) : option.id === "lane_highlight" ? t(
            "开启分道线后，自动演示按下的列会亮起。松开后用 100 毫秒淡出",
            "With dividers on, light up columns as auto play presses them. Fade out in 100 ms.",
        ) : option.id === "slide_guide" ? t(
            "只控制沿轨迹移动的星星，起点和判定不变",
            "Show the moving star. The tap head and judgments stay unchanged.",
        ) : option.id === "slide_track" ? t(
            "控制轨迹和扇形箭头，不影响独立 Drag、Flick 或触摸轨迹",
            "Show paths and fan arrows. Independent Drags, Flicks and touch trails stay unchanged.",
        ) : option.id === "show_progress" ? (option.field === "ring"
            ? t("可隐藏主项，只保留副项", "You can hide the primary stat and keep only the secondary one.")
            : t("只计算已经结算的音符。尚未结算时为 100%", "Accuracy counts settled notes only and starts at 100%.")
        ) : option.id === "rainbow" ? t(
            "按谱面时间每两秒循环变色。兼容绘制近似显示。",
            "Cycle colors every two chart seconds. Canvas 2D approximates the colors.",
        ) : option.id === "multi_hint" ? t(
            "关闭后多押使用单押外观，保留单独指定的皮肤",
            "Use single-note art when off. Keeps your multi-note skin choices.",
        ) : t("隐藏数值不影响判定与计分", "Hiding the value keeps judgments and scoring unchanged.");
        const root = toggle(title, value, update, help);
        return { root, update: yes => { root.querySelector("input").checked = yes; } };
    }
    const [min, max] = option?.range ?? [0, 100];
    const current = player.info?.field === "ring" ? "ring" : "line";
    const impact = player.skins?.status?.impactMs ?? player.info?.impactMs;
    const ms = option?.id === "grade_duration" ? player.info?.gradeMs :
        option?.id === "hit_duration" && option.field === current ? impact : null;
    const reading = ms ? percent => {
        const duration = Math.round(ms * percent / 100);
        return [percent + "%\n" + duration + " ms", percent + "% · " + duration + t(" 毫秒", " milliseconds")];
    } : option?.units > 1 ? n => [n / option.units + "%", n / option.units + "%"] : "%";
    const editor = sliderEditor(title, value, n => update(n).catch(report), min, max, reading);
    if (option?.group === "hit_levels") editor.root.dataset.help = t(
        "按当前演示动作调整。0% 静音，100% 保持原样，最高 200%",
        "Adjust this action. 0% mutes it, 100% leaves it unchanged. Maximum 200%.",
    );
    if (option?.id === "finger_radius") editor.root.dataset.help = t(
        "按圆环半径计算。设为 0% 时只取中心，再加各区的附加范围。",
        "Relative to the ring. At 0% only the center and group extensions count.",
    );
    if (option?.id.startsWith("extra_")) editor.root.dataset.help = t(
        "只扩大本组的触达范围。开启全部采样点后，蓝点标出附加采样。",
        "Extend only this group. All samples marks the extra contacts in blue.",
    );
    if (option?.id === "sensor_opacity") editor.root.dataset.help = t(
        "调整圆环触区的不透明度，接触时高亮。默认 20%。",
        "Set the base opacity of the touch map. Contacts add emphasis. Default 20%.",
    );
    if (option?.id === "line_size") editor.root.dataset.help = t(
        "按半个百分点调整下落音符和打击效果，保留长按的起止位置",
        "Scale falling notes and impacts in 0.5% steps. Hold endpoints stay fixed.",
    );
    if (option?.id === "tap_size") editor.root.dataset.help = t(
        "按键音符和星形起点。调到 0% 可隐藏图像，保留音效与判定",
        "Key notes and star heads. At 0% the art hides, but sounds and judgments continue.",
    );
    if (option?.id === "hold_size") editor.root.dataset.help = t(
        "调整长按宽度和两端大小，保留起止位置。0% 隐藏图像",
        "Resize the body and caps without moving either endpoint. 0% hides the art.",
    );
    if (option?.id === "touch_size") editor.root.dataset.help = t(
        "同时调整 Touch、Touch Hold 和边框。0% 隐藏图像，仍会燃放烟花",
        "Resize Touch, Touch Hold and their borders. 0% hides the art and keeps fireworks.",
    );
    if (option?.id === "slide_size") editor.root.dataset.help = t(
        "调整轨迹箭头与扇形条带，0% 隐藏。星形起点和引导星不变",
        "Resize path arrows and fan bands. 0% hides them. Star heads and guides stay unchanged.",
    );
    if (ms) editor.root.classList.add("timed-adjustment");
    return editor;
}

const switchNames = {
    normalizeMusic: ["响度归一化", "Normalize music"],
    breakFlick: ["下落 Break 转 Flick", "Falling Break to Flick"],
    touchLine: ["Touch 落到判定线", "Touches on the line"],
    allBreak: ["全 Break", "All Break"],
    allEx: ["全 EX", "All EX"],
    allTouch: ["全 Touch", "All Touch"],
};
const switchHelp = {
    normalizeMusic: ["按整曲响度和峰值调整音乐。播放中测完会在暂停后应用",
        "Match music loudness within peak limits. A scan that finishes during playback applies on pause."],
    breakFlick: ["适用于落到判定线的 Break 单击和 Slide 起点，长按不变",
        "Turn Break taps and Slide heads on the line into Flicks. Keep Holds."],
    touchLine: ["将 Touch 和 Touch Hold 落到判定线。同拍同列优先保留按键，烟花照常绽放",
        "Map Touch and Touch Hold to the line. Simultaneous keys take priority. Keep all fireworks."],
    allBreak: ["圆环音符和 Slide 路径都转为 Break", "Turn ring notes and Slide paths into Breaks."],
    allEx: ["圆环音符和 Slide 起点都加上 EX", "Apply EX to ring notes and Slide heads."],
    allTouch: ["将按键和长按移到 A 区，Slide 保留路径", "Move presses and Holds to the A sensors. Keep Slide paths."],
};
const isLocal = (player, key) => Object.hasOwn(player.viewOverrides ?? {}, key);

function scopeButton(player, key, sync) {
    const session = player.chartSession;
    const label = scopedFields[key] ? t(...scopedFields[key].names) :
        Object.hasOwn(switchNames, key) ? t(...switchNames[key]) :
        gradeDistances.includes(key) || key === "brightness" ? percentageTitle(key) :
        previewChoices[key] ? t(...previewChoices[key]) : speedTitle(key);
    const update = () => {
        const local = isLocal(player, key);
        control.hidden = !player.viewOverrides;
        control.textContent = local ? t("仅此谱面", "This chart") : t("跟随全局", "Global");
        control.setAttribute("aria-pressed", String(local));
        control.setAttribute("aria-label", label + " · " + control.textContent);
        control.dataset.help = local ? t("恢复跟随全局", "Use global setting") :
            t("只为当前难度保存", "Save separately for this difficulty");
    };
    const control = button("", async () => {
        if (session !== player.chartSession || player.openingChart || !control.isConnected) return;
        const before = player.viewValue(key);
        control.disabled = true;
        try {
            await commitView(player, key, isLocal(player, key) ? undefined : before, session);
            if (session === player.chartSession && control.isConnected) sync();
        } finally {
            // A second input can already have targeted this scope while the first write was in flight.
            if (session === player.chartSession && control.isConnected) update();
            control.disabled = false;
        }
    }, "", "view-scope");
    control.dataset.key = key;
    control.addEventListener("viewrestore", () => {
        if (session !== player.chartSession) return;
        update();
        sync();
    });
    update();
    return control;
}

// A completed edit can already see the next pending value, including a change to a different
// field of the same layout. Reconcile the live worker on rollback as well as on success.
async function commitView(player, key, value, session) {
    const pin = value !== undefined && value === player.viewValue(key);
    let saved = false;
    try {
        await player.setOverride(key, value, session);
        saved = true;
    } catch (cause) {
        throw Error(t(
            "本谱设置未保存，请检查浏览器存储空间和权限后重试。",
            "Chart setting not saved. Check site storage and permissions, then try again.",
        ), { cause });
    } finally {
        if (session === player.chartSession && !player.openingChart) {
            if (!saved) {
                // The dialog may have been closed and reopened while the transaction was pending.
                for (const control of document.querySelectorAll(".view-scope")) {
                    if (control.dataset.key === key) control.dispatchEvent(new Event("viewrestore"));
                }
            }
            if (SPEED_KEYS.includes(key)) await applySpeed(player, key);
            else if (gradeDistances.includes(key) || key === "brightness" || scopedFields[key]) player.invalidate();
            else if (!saved || !pin || value !== player.viewValue(key)) await refreshMapping(player, key);
        }
    }
}

async function applySpeed(player, key) {
    if (MOTION_KEYS.includes(key)) {
        player.invalidate();
        return;
    }
    if (key === "scroll") await player.control("scroll", player.viewValue("scroll"));
    else await player.control("ringSpeeds", player.viewValue("ringSpeed"), player.viewValue("touchSpeed"));
    player.onspeeds?.();
}

// Resolve the destination before awaiting storage. A later selection owns different controls.
async function setSpeed(player, key, value) {
    if (player.openingChart) return;
    const session = player.chartSession;
    if (isLocal(player, key)) return commitView(player, key, value, session);
    player.prefs[key] = value;
    save(player.prefs);
    await applySpeed(player, key);
}

// The speed that the player's button sets: the ring's tap speed on the ring, the multiplier otherwise.
const viewSpeed = (player) => player.info?.field === "ring" ? "ringSpeed" : "scroll";

// Keep a popover above its button, or below it where it does not fit, and inside the visible part of the window,
// which a phone's keyboard can shrink.
function placePopover(button, pop, wanted) {
    if (pop.hidden) return;
    const view = window.visualViewport;
    const width = view?.width ?? innerWidth;
    const height = view?.height ?? innerHeight;
    const left = view?.offsetLeft ?? 0;
    const top = view?.offsetTop ?? 0;
    const anchor = button.getBoundingClientRect();
    const size = Math.min(wanted, width - 16);
    pop.style.width = size + "px";
    pop.style.maxHeight = Math.max(120, height - 16) + "px";
    const x = Math.min(Math.max(anchor.left, left + 8), left + width - size - 8);
    let y = anchor.top - pop.offsetHeight - 8;
    if (y < top + 8) y = Math.min(anchor.bottom + 8, top + height - pop.offsetHeight - 8);
    pop.style.left = x + "px";
    pop.style.top = Math.max(top + 8, y) + "px";
}

// The music speed keeps its list of rates and also takes a typed one, between them too (D814). Pressing the button
// opens the list and makes its value a typed field: Enter or leaving it sets a typed rate, Esc takes it back, and
// the arrow keys move to the listed rates next to it. A rate between the listed ones marks none of them.
function rateButton(player) {
    const chip = $("rateChip");
    const pop = $("ratePop");
    const input = $("rate");
    const limits = options.rate;
    let original;
    const choices = options.rates.map((rate) => {
        const item = el("button", rate + "×", "rate-option");
        item.type = "button";
        item.tabIndex = -1;
        item.setAttribute("role", "option");
        item.dataset.rate = rate;
        // Keep the typed field focused, so a pick does not first set what was typed.
        item.onpointerdown = (event) => event.preventDefault();
        item.onclick = act(async () => {
            await apply(rate);
            done();
        });
        return item;
    });
    pop.replaceChildren(...choices);
    const show = (rate, typed = false) => {
        const nightcore = player.prefs.nightcore;
        const label = !nightcore ? "音乐倍速|Playback rate" : pop.hidden
            ? "Nightcore 实际倍速，点按编辑基础倍速|Nightcore speed. Click to edit the base speed"
            : "Nightcore 基础倍速|Nightcore base speed";
        if (input.dataset.tip !== label) {
            input.dataset.tip = chip.dataset.tip = label;
            tip(input, t(...label.split("|")));
            tip(chip, t(...label.split("|")));
        }
        chip.classList.toggle("nightcore", Boolean(nightcore));
        if (!typed) input.value = String(pop.hidden ? playbackRate(player.prefs, rate) : rate);
        for (const item of choices) item.setAttribute("aria-selected", String(Number(item.dataset.rate) === rate));
    };
    const apply = async (rate) => {
        if (rate === undefined) return;
        if (rate !== player.prefs.rate) {
            const previous = player.prefs.rate;
            player.prefs.rate = rate;
            try {
                await player.control("rate", playbackRate(player.prefs));
            } catch (error) {
                if (player.prefs.rate === rate) {
                    player.prefs.rate = previous;
                    show(previous);
                }
                throw error;
            }
            if (player.prefs.rate !== rate) return;
            save(player.prefs);
        }
        show(rate);
        if (document.activeElement === input) input.select();
    };
    const open = () => {
        if (!pop.hidden) return;
        pop.hidden = false;
        chip.classList.add("editing");
        input.setAttribute("aria-expanded", "true");
        placePopover(chip, pop, 120);
        pop.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" });
    };
    const close = () => {
        pop.hidden = true;
        chip.classList.remove("editing");
        input.setAttribute("aria-expanded", "false");
    };
    const done = () => {
        close();
        input.blur();
        show(player.prefs.rate);
    };
    const commit = () => {
        const typed = clampSpeed(limits, readSpeed(input.value));
        if (typed === undefined) show(player.prefs.rate);
        return apply(typed ?? player.prefs.rate);
    };
    input.onfocus = () => {
        original = player.prefs.rate;
        open();
        show(original);
        input.select();
    };
    input.oninput = () => {
        const filtered = input.value.replace(/,/g, ".").replace(/[^\d.]/g, "").slice(0, 7);
        if (filtered !== input.value) input.value = filtered;
        show(clampSpeed(limits, readSpeed(input.value)), true);
    };
    input.onkeydown = act(async (event) => {
        if (event.isComposing) return;
        if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            await apply(original);
            done();
        } else if (event.key === "Enter") {
            event.preventDefault();
            await commit();
            done();
        } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            const from = readSpeed(input.value) ?? player.prefs.rate;
            await apply(movedRate(from, event.key === "ArrowUp" ? 1 : -1));
        }
    });
    chip.onclick = (event) => {
        if (event.target !== input && !input.disabled) input.focus();
    };
    input.addEventListener("focusout", (event) => {
        if (pop.hidden || pop.contains(event.relatedTarget)) return;
        close();
        commit().catch(report);
    });
    window.addEventListener("resize", () => placePopover(chip, pop, 120));
    window.visualViewport?.addEventListener("resize", () => placePopover(chip, pop, 120));
    player.onrate = () => {
        if (document.activeElement !== input) show(player.prefs.rate);
    };
    show(player.prefs.rate);
    // R moves to the next listed rate and past the last back to the first, as on the desktop (D814, D817).
    return (steps) => apply(movedRate(player.prefs.rate, steps, true));
}

// The player's speed button shows the value and becomes a typed field when pressed, with the slider above it.
// Enter or leaving it sets the value, and Esc takes it back. The slider stays inside the window.
function noteSpeedButton(player) {
    const chip = $("speedChip");
    const pop = $("speedPop");
    let key;
    let editor;
    const place = () => placePopover(chip, pop, 260);
    const open = () => {
        if (!pop.hidden) return;
        pop.querySelector(".view-scope")?.remove();
        pop.append(scopeButton(player, key, () => editor.update(player.viewValue(key))));
        pop.hidden = false;
        chip.classList.add("editing");
        place();
    };
    const close = () => {
        pop.hidden = true;
        chip.classList.remove("editing");
    };
    const build = () => {
        key = viewSpeed(player);
        const value = player.viewValue(key);
        editor = speedEditor(key, value, (next) => setSpeed(player, key, next).catch(report));
        editor.input.id = "scroll";
        editor.input.disabled = Boolean(player.openingChart);
        const field = editor.root.querySelector(".speed-field");
        chip.replaceChildren(field);
        icon(chip, key === "scroll" ? "fall" : "disc");
        pop.querySelector(".speed-track").replaceChildren(editor.range);
        $("speedTitle").textContent = speedTitle(key);
        $("speedNow").textContent = speedLabel(key, value);
        $("speedMin").textContent = speedLabel(key, stepper(key).min);
        $("speedMax").textContent = speedLabel(key, stepper(key).max);
        editor.input.addEventListener("focus", open);
        editor.range.addEventListener("input", () => { $("speedNow").textContent = speedLabel(key, editor.value); });
        editor.input.addEventListener("input", () => {
            $("speedNow").textContent = speedLabel(key, editor.range.valueAsNumber);
        });
    };
    chip.onclick = (event) => {
        if (event.target !== editor.input && !editor.input.disabled) editor.input.focus();
    };
    // Close once the focus leaves both the button and the slider, which commits a typed value first.
    const leave = (event) => {
        if (chip.contains(event.relatedTarget) || pop.contains(event.relatedTarget)) return;
        close();
    };
    chip.addEventListener("focusout", leave);
    pop.addEventListener("focusout", leave);
    for (const name of ["speedcancel", "speeddone"]) {
        const done = () => {
            close();
            editor.input.blur();
        };
        chip.addEventListener(name, done);
        pop.addEventListener(name, done);
    }
    pop.addEventListener("keydown", (event) => {
        if (event.key === "Escape" && event.target === pop) {
            event.preventDefault();
            close();
        }
    });
    window.addEventListener("resize", place);
    window.visualViewport?.addEventListener("resize", place);
    window.visualViewport?.addEventListener("scroll", place);
    player.onspeeds = () => {
        if (viewSpeed(player) !== key) {
            close();
            build();
        } else {
            editor.update(player.viewValue(key));
            $("speedNow").textContent = speedLabel(key, editor.range.valueAsNumber);
        }
    };
    player.onlanguage = build;
    build();
}

function bookmarkControls(player, library) {
    const dialog = $("panel");
    let refresh;
    const change = async (session, at) => {
        if (session !== player.chartSession || player.openingChart) return;
        const remove = at != null;
        at ??= await player.bookmarkPosition();
        if (at == null || session !== player.chartSession) return;
        const added = await library.mark(player, at, { remove });
        if (session !== player.chartSession) return;
        player.invalidate();
        // A save belongs to the chart. Only refresh the list visible when it finishes.
        if (dialog.open && !refresh?.()) return;
        const preview = !player.source?.record;
        const label = added ? t("已添加书签 ", preview ? "Bookmark added " : "Bookmark saved ") :
            t("已删除书签 ", "Bookmark removed ");
        const temporary = preview ? t("（仅本次预览）", " (this preview only)") :
            library.temporary ? t("（仅此标签页）", " (this tab only)") : "";
        notice(label + format(at, true) + temporary);
    };

    $("marks").onclick = () => chartPanel(player, t("书签", "Bookmarks"), showMarks);
    const showMarks = (title) => {
        const session = player.chartSession;
        const add = button(t("标记当前位置", "Bookmark this position"), () => change(session), "plus", "primary");
        panel(title, [add]);
        const entries = new Map();
        const create = (at) => {
            const item = el("div", undefined, "row bookmark");
            const go = button("", async () => {
                if (session !== player.chartSession || player.openingChart) return;
                await player.control("seek", at);
                // A different panel, even another opening of Bookmarks, owns its own close action.
                if (dialog.open && add.isConnected) dialog.close();
            });
            const remove = button("", () => change(session, at), "trash", "square");
            remove.setAttribute("aria-label", t("移除书签 ", "Remove bookmark ") + format(at, true));
            item.append(go, remove);
            entries.set(at, item);
            return item;
        };
        refresh = () => {
            if (!add.isConnected) return false;
            // The timeline stays sorted. Preserve unchanged controls and their keyboard focus.
            const times = new Set(player.timeline.marks);
            let lost;
            for (const [at, item] of entries) {
                if (times.has(at)) continue;
                if (item.contains(document.activeElement)) lost = at;
                item.remove();
                entries.delete(at);
            }
            let previous = add;
            for (const at of times) {
                const item = entries.get(at) ?? create(at);
                const label = library.label(player.info.id, at);
                item.firstChild.textContent = [format(at, true), label].filter(Boolean).join(" · ");
                if (item !== previous.nextElementSibling) previous.after(item);
                previous = item;
            }
            if (lost != null) {
                const marks = player.timeline.marks;
                const next = marks.find(at => at > lost) ?? marks.at(-1);
                (entries.get(next)?.lastChild ?? add).focus();
            }
            return true;
        };
        onPanelClose(() => { refresh = undefined; });
        refresh();
    };
    return () => change(player.chartSession);
}

export function playbackControls(player, library) {
    const prefs = player.prefs;
    const timeline = player.timeline;
    const unit = $("unit");
    const nextRate = rateButton(player);
    noteSpeedButton(player);
    bindHudLayout(prefs, save, () => player.state?.canvas ?? player.info?.canvas);
    bindInputMarkers();
    // One step of the current view's own speed, as the desktop's S does (D813, D817).
    const nextSpeed = (steps) => {
        const key = viewSpeed(player);
        return setSpeed(player, key, movedSpeed(stepper(key), player.viewValue(key), steps));
    };
    // The next difficulty or step size in their lists, wrapping round, as the desktop's D and U do (D817).
    const cycle = (select, steps) => {
        const count = select.options.length;
        if (count < 2 || select.disabled) return;
        select.selectedIndex = (select.selectedIndex + steps + count) % count;
        select.dispatchEvent(new Event("change"));
    };
    // The first bookmark after the current position, or the first one, as the desktop's Shift+B does (D817).
    const nextMark = () => {
        const marks = timeline.marks;
        if (!marks.length) return notice(t("按 B 添加书签", "Press B to set a bookmark."));
        return player.control("seek", marks.find((at) => at > player.state.at + 1e-6) ?? marks[0]);
    };
    unit.onchange = () => { prefs.unit = unit.value; save(prefs); };
    const step = (direction, which = unit.value) => player.control(which, direction, 60);
    const fromStart = () => player.control("seek", player.info.start);
    const loop = () => player.toggleLoop();
    const bookmark = bookmarkControls(player, library);
    player.onloading = (loading) => {
        timeline.setSeekEnabled(!loading);
        for (const id of ["start", "back", "play", "next", "loop", "zoom", "rate", "scroll", "favorite"]) {
            if ($(id)) $(id).disabled = loading;
        }
    };
    const play = $("play");
    // Keyboard and accessibility activations have zero detail. They must remain single-step.
    play.onclick = act(event => player.toggle(event.detail > 0));
    const cancelPause = () => player.cancelPauseRequest();
    document.addEventListener("pointerdown", event => {
        if (!play.contains(event.target)) cancelPause();
    }, true);
    for (const name of ["keydown", "pointercancel", "visibilitychange"]) {
        document.addEventListener(name, cancelPause, true);
    }
    for (const name of ["resize", "blur", "hashchange"]) window.addEventListener(name, cancelPause);
    $("start").onclick = act(fromStart);
    $("back").onclick = act(() => step(-1));
    $("next").onclick = act(() => step(1));
    $("loop").onclick = act(loop);
    $("zoom").onclick = () => {
        notice(t("时间轴 ", "Timeline ") + timeline.zoom(player.state.at) + "×");
        player.invalidate();
    };
    for (const field of ["ring", "lines"]) $(field).onclick = act(() => player.layout(field));
    $("chart").onchange = act(() => player.select($("chart").value));
    $("favorite").onclick = act(() => library.favorite(player));
    timeline.bindSeek(act((at) => player.control("seek", at)), () => {
        player.controls();
        player.invalidate();
    });
    $("stage").onclick = (e) => {
        if (!e.target.closest("button, input, select, label")) player.reveal();
    };
    for (const event of ["pointermove", "pointerdown", "focusin"]) {
        $("player").addEventListener(event, () => player.reveal());
    }
    document.addEventListener("keydown", act(async (event) => {
        if (event.defaultPrevented || event.isComposing) return;
        if ($("panel").open || $("player").hidden || $("player").inert || !player.info) return;
        player.reveal();
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        // Clicking the waveform focuses its native range. Keep the range's own
        // navigation keys, but allow immediate playback and marking after a seek.
        if (event.target === $("seek")) {
            if (timeline.dragging || ["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
        } else if (event.target.closest("input, select, textarea, [contenteditable]")) {
            return;
        }
        // Shift goes the other way through a list.
        const back = event.shiftKey ? -1 : 1;
        const actions = {
            ArrowLeft: () => step(-1), ArrowRight: () => step(1), Home: fromStart,
            End: () => player.control("seek", player.state.end),
            ",": () => step(-1, "frames"), ".": () => step(1, "frames"),
            z: () => $("zoom").click(),
            v: () => player.layout(player.info.field === "ring" ? "lines" : "ring"),
            b: () => bookmark(), l: loop, f: () => $("fullscreen").click(), m: () => $("audio").click(),
            r: () => nextRate(back), s: () => nextSpeed(back), d: () => cycle($("chart"), back),
            u: () => cycle(unit, back), B: nextMark,
        };
        // Chromium can drop the focused button's synthetic click right after a touch.
        // Use the same keydown as the waveform, retaining native activation on every other control.
        if (event.target === play || !event.target.closest("button, a")) actions[" "] = () => player.toggle();
        // With Shift, B goes to the next bookmark. Caps Lock alone changes nothing.
        const name = event.key.length === 1 ? event.key.toLowerCase() : event.key;
        const action = actions[event.shiftKey && name === "b" ? "B" : name];
        if (action) {
            event.preventDefault();
            if (event.repeat && !["ArrowLeft", "ArrowRight", ",", "."].includes(event.key)) return;
            await action();
        }
    }));
}
