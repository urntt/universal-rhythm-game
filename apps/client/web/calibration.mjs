import { logEvent } from "./journal.mjs";
import { Client } from "./client.mjs";
import { playbackSync } from "./sync-view.mjs";
import { calibrationTarget, offsetKey, outputOffset } from "./offsets.mjs";
import { $, button, clock, el, onPanelClose, panel, t, tip } from "./ui.mjs";

const ms = (value) => (value > 0 ? "+" : "") + value + " ms";
const title = () => t("音画校准", "Timing calibration");

function track(pattern) {
    const lane = el("span", undefined, "pulse-lane");
    lane.setAttribute("aria-hidden", "true");
    lane.append(el("span", undefined, "pulse-target"));
    const dots = pattern.beats.map(() => el("span", undefined, "pulse-dot"));
    lane.append(...dots);
    const draw = (elapsed) => {
        for (const [index, beat] of pattern.beats.entries()) {
            const delta = (beat - elapsed) / pattern.period;
            const dot = dots[index];
            dot.hidden = Math.abs(delta) > 1.7;
            if (!dot.hidden) dot.style.left = (50 + delta * 100 / 3) + "%";
        }
    };
    return { lane, draw };
}

// This dialog owns a short-lived worker. No song, device identifier, or individual tap is persisted.
export async function calibration(player, set, back) {
    const dialog = $("panel");
    const client = new Client();
    const session = new AbortController();
    const { signal } = session;
    const trials = {};
    const caption = (message) => el("p", message, "hint");
    let current;
    let source;
    let soundNotice;
    let review;
    let minimumDriftSeconds;
    let pattern;
    let result;
    const target = calibrationTarget(player.prefs);
    const key = offsetKey(player.prefs);

    const show = (...items) => {
        panel(title(), items);
        $("panelContent").scrollTop = 0;
    };
    const finish = () => {
        current?.abort();
        current = undefined;
    };
    const leave = () => {
        finish();
        session.abort();
        client.dispose();
    };
    const mixer = () => {
        leave();
        back();
    };
    const exit = () => button(t("返回音量和同步", "Back to mixer"), mixer, "back");
    const cancel = () => {
        if (!current) return;
        finish();
        home(soundNotice || t("本轮已取消，之前的结果保留。", "Trial cancelled. Previous results kept."));
    };
    const discardSound = (message) => {
        soundNotice = message;
        delete trials.sound;
        result = { sight: result.sight };
    };
    player.mixer.addEventListener("sinkchange", () => {
        if (!dialog.open || (!trials.sound && (!current || source === "sight"))) return;
        // Sound and its estimate belong to the previous output. Sight records
        // only frame and input times, so even an active silent trial can finish.
        discardSound(t("声音输出已更换，请重测声音。", "Output changed. Repeat the sound trial."));
        if (current && source === "sight") return;
        finish();
        source = "sound";
        home();
    }, { signal });
    window.addEventListener("hashchange", () => dialog.close(), { signal });
    window.addEventListener("pagehide", cancel, { signal });
    window.addEventListener("blur", cancel, { signal });
    document.addEventListener("visibilitychange", () => {
        if (document.hidden) cancel();
    }, { signal });
    const backOnePage = () => {
        if (review) home();
        else cancel();
    };
    // A native dialog's cancel event is not always cancelable after successive
    // Escape presses. Consume the key while a trial owns it, including repeats.
    dialog.addEventListener("keydown", (event) => {
        if (event.key !== "Escape" || event.isComposing || (!current && !review && !event.repeat)) return;
        event.preventDefault();
        if (!event.repeat) backOnePage();
    }, { signal });
    dialog.addEventListener("cancel", (event) => {
        if (current || review) {
            event.preventDefault();
            backOnePage();
        }
    }, { signal });

    function home(message) {
        if (!dialog.open || signal.aborted) return;
        review = undefined;
        message ||= soundNotice;
        const count = pattern.beats.length - pattern.warmup;
        const assessment = result;
        const available = () => dialog.open && !signal.aborted && !current && !review && assessment === result;
        let restore;
        const action = (kind, label, icon, offset) => {
            const run = () => available() && start(kind, offset);
            const node = button(label, run, icon, offset == null ? "trial" : "");
            if (kind === source) restore = node;
            return node;
        };
        const choice = (kind, label, icon) => {
            const stats = result[kind];
            const node = action(kind, label, icon);
            const score = stats ? ms(stats.medianMs) + " · MAD " + stats.spreadMs + " ms" :
                trials[kind] ? t("请重试", "Try again") : t("开始", "Start");
            node.append(el("span", (stats?.count ?? 0) + "/" + count + " · " + score, "trial-score"));
            if (stats?.count >= pattern.required) node.classList.add("matched");
            return node;
        };
        const items = [
            caption(t("校正方案 · ", "Calibration · ") + t(target.zh, target.en)),
            caption(t(`按同样的方式跟拍。每轮 ${pattern.beats.length} 拍，前 ${pattern.warmup} 拍热身，` +
                `之后至少跟上 ${pattern.required} 拍。正值表示偏晚，MAD 表示离散程度。`,
                `Tap the same way in both trials. Match at least ${pattern.required} of ${count} beats after ` +
                `${pattern.warmup} warmups. Positive means late. MAD measures scatter.`)),
            choice("sound", t("听节拍", "Listen"), "volume"),
            choice("sight", t("看过线", "Watch"), "pulse"),
        ];
        const estimate = assessment.suggestedMs;
        if (result.unsteady) items.push(caption(t("跟拍波动较大，建议重试。", "High scatter. Try again.")));
        const value = outputOffset(player.prefs);
        items.push(action("current", t("试听当前值", "Try current") + "  " + ms(value), "play", value));
        if (estimate != null) {
            items.push(action("estimate", t("试听建议值", "Try estimate") + "  " + ms(estimate), "play", estimate));
            items.push(caption(t("仅估算画面相对声音的校正量，不能测出硬件延迟。",
                "Estimates the visual offset relative to sound. Hardware latency is unknown.")));
            items.push(button(t("应用建议值 ", "Apply ") + ms(estimate), () => {
                if (!available()) return;
                set(key, estimate);
                logEvent("calibrated");
                mixer();
            }, "", "primary"));
        }
        const sync = button(t("同步自检", "Sync test"), () => {
            if (!available()) return;
            const page = review = {};
            source = "sync";
            const active = () => review === page && dialog.open && !signal.aborted;
            return playbackSync(player, client, set, minimumDriftSeconds, active, home);
        }, "pulse");
        items.push(sync);
        if (source === "sync") restore = sync;
        // Keep the explanation next to its action even in a short, scrolled dialog.
        // Current and estimated offsets may be identical, so use the action, not the label.
        let status;
        if (message) {
            status = el("p", message, "trial-status");
            status.id = "trial-status";
            status.setAttribute("role", "status");
            restore?.setAttribute("aria-describedby", status.id);
            items.splice(restore ? items.indexOf(restore) + 1 : 0, 0, status);
        }
        show(...items, exit());
        if (restore) {
            restore.focus({ preventScroll: true });
            status?.scrollIntoView({ block: "nearest" });
            restore.scrollIntoView({ block: "nearest" });
        }
    }

    async function start(kind, offset) {
        const run = current = new AbortController();
        source = kind;
        const preview = offset != null;
        const silent = kind === "sight";
        const visible = kind !== "sound";
        const trial = { frames: [], taps: [] };
        const stage = track(pattern);
        const pad = el(preview ? "div" : "button", undefined, "trial-pad");
        const ready = preview ? ms(offset) : t("轻触或按空格", "Tap or press Space");
        const starting = t("正在启动声音…", "Starting audio…");
        const counter = el("span", silent ? ready : starting);
        const instruction = preview ? t("比较节拍声与圆点过线的时机", "Compare the sound and the crossing") :
            silent ? t("圆点经过中线时跟拍", "Tap as each dot crosses the line") :
                t("听到节拍声时跟拍", "Tap along with the sound");
        stage.lane.hidden = preview;
        if (visible) pad.append(stage.lane);
        if (!preview) tip(pad, silent ? instruction : starting);
        pad.append(counter);
        const stop = button(t("停止", "Stop"), cancel);
        show(el("strong", instruction), pad, stop);
        (preview ? stop : pad).focus({ preventScroll: true });
        let scoring = false;
        const fail = (error) => {
            if (run.signal.aborted) return;
            finish();
            const message = t("校准中断。", "Trial interrupted. ") + error.message;
            if (!silent && !scoring) {
                discardSound(message);
                source = "sound";
            }
            home(message);
        };
        try {
            const origin = clock();
            const elapsed = silent ? () => clock() - origin :
                await player.mixer.calibration(pattern.beats, run.signal);
            if (run.signal.aborted) return;
            if (!silent) {
                counter.textContent = ready;
                if (!preview) tip(pad, instruction);
                stage.lane.hidden = false;
            }
            let frame;
            const listen = { signal: run.signal };
            run.signal.addEventListener("abort", () => cancelAnimationFrame(frame), { once: true });
            const tap = (event) => {
                try {
                    const now = elapsed();
                    // DOM timestamps use the performance time origin in modern browsers. Ignore
                    // incompatible wall-clock stamps instead of projecting them into another beat.
                    const lag = performance.now() - event.timeStamp;
                    const at = lag >= 0 && lag < 1000 ? now - lag / 1000 : now;
                    if (at < 0 || at >= pattern.duration || trial.taps.length >= pattern.maxTaps) return;
                    trial.taps.push(at);
                    counter.textContent = t("已按 ", "Taps · ") + trial.taps.length;
                } catch (error) {
                    fail(error);
                }
            };
            if (!preview) {
                pad.addEventListener("pointerdown", (event) => {
                    if (event.button !== 0 || !event.isPrimary) return;
                    event.preventDefault();
                    tap(event);
                }, listen);
                pad.addEventListener("keydown", (event) => {
                    if (event.key !== " " && event.key !== "Enter") return;
                    event.preventDefault();
                    if (!event.repeat) tap(event);
                }, listen);
                pad.addEventListener("click", (event) => {
                    if (event.detail === 0) tap(event);
                }, listen);
            }
            const update = async () => {
                try {
                    const at = elapsed();
                    if (at >= pattern.duration) {
                        if (!preview) {
                            scoring = true;
                            const next = { ...trials, [kind]: trial };
                            let reply = await client.call("calibrate", next);
                            if (run.signal.aborted) return;
                            // The worker may have combined the new sight taps with
                            // sound from a route that disappeared while scoring.
                            if (kind === "sight" && next.sound && !trials.sound) {
                                reply = await client.call("calibrate", { sight: trial });
                                if (run.signal.aborted) return;
                            }
                            trials[kind] = trial;
                            result = reply.result;
                            if (kind === "sound") soundNotice = undefined;
                        }
                        finish();
                        const short = !preview && (result[kind]?.count ?? 0) < pattern.required;
                        home(short ? t("有效节拍不足，请重试。", "Too few matched beats. Try again.") : "");
                        return;
                    }
                    if (visible) stage.draw(at + (offset ?? 0) / 1000);
                    if (silent && trial.frames.length < pattern.maxFrames && at > (trial.frames.at(-1) ?? -1)) {
                        trial.frames.push(at);
                    }
                    frame = requestAnimationFrame(update);
                } catch (error) {
                    fail(error);
                }
            };
            frame = requestAnimationFrame(update);
        } catch (error) {
            fail(error);
        }
    }

    show(caption(t("准备校准…", "Preparing…")), exit());
    onPanelClose(leave, signal);
    try {
        await player.suspend();
        if (signal.aborted) return;
        ({ pattern, result, minimumDriftSeconds } = await client.call("calibrate"));
        if (!signal.aborted && dialog.open) home();
    } catch (error) {
        if (!signal.aborted && dialog.open) show(caption(error.message), exit());
    }
}
