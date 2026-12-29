// Present a local summary without starting a trial, switching outputs or applying a correction.
import { audioDetails } from "./monitor.mjs";
import { $, button, download, el, panel, t } from "./ui.mjs";

const hint = (text) => el("p", text, "hint");
const signed = (value, digits = 1) => (value > 0 ? "+" : "") + value.toFixed(digits) + " ms";
const title = () => t("播放同步自检", "Playback sync");

function statistics(report, audio) {
    const list = el("dl", undefined, "sync-stats");
    const add = (label, text) => list.append(el("dt", label), el("dd", text));
    add(t("画面提前量中位数", "Median lead"), signed(report.medianLeadMs));
    add(t("每分钟变化", "Change per min"), report.driftMsPerMinute == null ? "—" : signed(report.driftMsPerMinute, 2));
    add(t("最小提前量", "Minimum lead"), signed(report.minLeadMs));
    add(t("最大提前量", "Maximum lead"), signed(report.maxLeadMs));
    add(t("标准差", "Std. deviation"), report.jitterMs.toFixed(1) + " ms");
    const precision = audio.spanSeconds === undefined ? 1 : 3;
    add(t("页面时长与样本数", "Page time / samples"), report.spanSeconds.toFixed(precision) + " s · " + report.count);
    add(t("倍速与画面偏移", "Speed / offset"), report.rate + "× · " + signed(report.offsetMs, 0));
    const details = audioDetails(audio);
    add(t("音乐时钟", "Music clock"), audio.loopAudio ? t("循环音乐", "Web Audio loop") : t("普通播放", "Media element"));
    if (audio.spanSeconds !== undefined) {
        const counts = audio.underruns;
        add(t("音频时长", "Audio elapsed"), audio.spanSeconds.toFixed(3) + " s");
        add(t("时长差（音频 - 页面）", "Audio minus page"), signed((audio.spanSeconds - report.spanSeconds) * 1000));
        add(t("浏览器报告的欠载", "Reported underruns"),
            counts ? counts.events + " · " + (counts.seconds * 1000).toFixed(1) + " ms" : "—");
    }
    add(t("音乐已缓冲", "Music buffered"), details.buffer);
    add(details.baseLabel, details.base);
    add(details.outputLabel, details.output);
    return list;
}

export async function playbackSync(player, client, set, minimum, active, back) {
    const exit = button(t("返回音画校准", "Back to calibration"), () => active() && back(), "back");
    const policy = hint(t("仅在本机暂存，重新定位后再次采样会重新统计。关闭监视器可清除。",
        "Kept in memory. Seeking starts a new segment. Turning off the monitor clears the readings."));
    const show = (...items) => {
        panel(title(), [...items, policy, exit]);
        $("panelContent").scrollTop = 0;
    };
    const empty = () => {
        const items = [
            hint(t("还没有同步数据。请开启性能监视器，播放有声谱面。",
                "No sync readings yet. Enable the monitor and play a chart with music.")),
            hint(t(`连续播放超过 ${minimum} s，暂停后回到这里查看变化。`,
                `Play for over ${minimum} s without seeking. Pause and return here to see the trend.`)),
        ];
        if (!player.prefs.monitor) {
            items.push(button(t("开启性能监视器", "Enable monitor"), () => {
                if (!active()) return;
                set("monitor", true);
                empty();
            }, "", "primary"));
        } else {
            items.push(button(t("关闭", "Close"), () => {
                if (active()) $("panel").close();
            }, "", "primary"));
        }
        show(...items);
    };
    const segment = player.syncReadings.snapshot();
    if (!segment) return empty();
    // The last audio reading stays in the UI. Only timing data goes to the statistics worker.
    const { audio, ...snapshot } = segment;
    show(hint(t("正在统计…", "Preparing…")));
    let report;
    try {
        report = await client.call("syncReport", snapshot, [snapshot.samples.buffer]);
    } catch {
        if (active()) show(hint(t("同步统计失败。请返回校准页重试。",
            "Cannot summarize playback. Return to calibration and try again.")));
        return;
    }
    if (!active()) return;
    let displayed = true;
    const visible = () => displayed && active();
    const text = JSON.stringify(report, null, 4);
    const preview = el("textarea", undefined, "log-output");
    preview.setAttribute("aria-label", title() + " JSON");
    preview.readOnly = preview.hidden = true;
    preview.value = text;
    const status = hint(t("仅导出统计摘要，不含曲名和设备名称。",
        "The summary omits track titles and device names."));
    status.setAttribute("role", "status");
    const copy = button(t("复制", "Copy"), async () => {
        if (!visible()) return;
        try {
            await navigator.clipboard.writeText(text);
            status.textContent = t("已复制", "Copied");
        } catch {
            if (!visible()) return;
            preview.hidden = false;
            preview.focus();
            preview.select();
            status.textContent = t("请手动复制所选内容。", "Copy the selected text manually.");
        }
    });
    const save = button(t("导出", "Export"), () => {
        if (visible()) download("urg-playback-sync.json", text, "application/json");
    }, "save", "primary");
    const clear = button(t("清除", "Clear"), () => {
        if (!visible()) return;
        displayed = false;
        player.syncReadings.clear();
        empty();
    });
    const actions = el("div", undefined, "log-actions");
    actions.append(clear, copy, save);
    const notes = [
        hint(t("软件估计值，正值表示画面提前。包含画面偏移。",
            "Software estimate including the offset. Positive means the picture leads.")),
        statistics(report, audio),
    ];
    if (audio.spanSeconds !== undefined) {
        notes.push(hint(t("时长差小于 0 表示同一段内音频时钟记录的时间比页面少。差值不含画面偏移。",
            "A negative difference means the audio clock advanced less than the page clock. It excludes the offset.")));
        notes.push(hint(audio.underruns
            ? t("浏览器可能延迟更新欠载次数和总时长。零次也不能排除短暂中断。",
                "The browser may update the count and duration late. A zero count cannot rule out gaps.")
            : t("这段时间没有连续的欠载读数。", "No continuous underrun readings for this interval.")));
    }
    notes.push(hint(t("缓冲与延迟来自最后一对有效样本。音频读数仅在本机显示。",
        "Buffer and latency use the last valid sample. Audio readings stay out of the export.")));
    if (report.driftMsPerMinute == null) {
        notes.push(hint(t(`计算变化至少需要 ${report.minimumDriftSeconds} s`,
            `Minimum span for a trend ${report.minimumDriftSeconds} s`)));
    }
    notes.push(hint(t("对照画面提交与音乐位置，实际显示和出声时间需另测。",
        "Compares frame submission with music position. Display and speaker delays need separate tests.")));
    show(...notes, actions, status, preview);
}
