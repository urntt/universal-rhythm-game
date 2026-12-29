import { Client } from "./client.mjs";
import { journal } from "./journal.mjs";
import {
    $, act, button as makeButton, choice, download, el, onPanelClose, panel, row, t, toggle as makeToggle,
} from "./ui.mjs";

const levelName = (value) => value ? value[0].toUpperCase() + value.slice(1) : t("关闭", "Off");
const hint = (message) => el("p", message, "hint");
const warning = (message) => el("p", message, "backup-warning");
const title = () => t("日志与诊断", "Logs & diagnostics");

function group(...controls) {
    const node = el("div", undefined, "log-actions");
    node.append(...controls);
    return node;
}

function textArea(label, value, editable = false) {
    const node = el("textarea", undefined, editable ? "log-note" : "log-output");
    node.setAttribute("aria-label", label);
    node.readOnly = !editable;
    node.value = value;
    node.spellcheck = false;
    node.autocomplete = "off";
    // Native focus can reveal just the caret at the end of a multi-line log,
    // leaving most of the selected field outside a short dialog.
    node.onfocus = () => node.scrollIntoView({ block: "nearest", inline: "nearest" });
    return node;
}

function timeInput(label, value, change) {
    const input = el("input");
    input.type = "datetime-local";
    input.value = value;
    input.oninput = () => change(input.value);
    return row(label, input);
}

export async function diagnostics(player) {
    const worker = new Client();
    const dialog = $("panel");
    let busy = false;
    let closed = false;
    let options;
    let snapshot;
    let page;
    let message = "";
    let filter = {};
    const ordinary = { description: "", steps: "", environment: true, log: true };
    const historyTitle = () => t("崩溃历史", "Crash history");
    const environmentTitle = () => t("当前运行环境", "Environment");
    const finish = () => {
        closed = true;
        worker.dispose();
        dialog.classList.remove("log-view");
        // Release free text and potentially large exports when the dialog is dismissed.
        if (!dialog.open) $("panelContent").replaceChildren();
    };
    onPanelClose(finish);

    // The dialog is reused. A queued action must still belong to the visible preview or confirmation.
    const current = (node) => !closed && dialog.open && dialog.contains(node);
    const button = (label, action, icon, style) => {
        const node = makeButton(label, (...args) => {
            if (current(node) && !node.disabled) return action(...args);
        }, icon, style);
        return node;
    };
    const toggle = (label, checked, change) => {
        const node = makeToggle(label, checked, (value) => {
            if (current(node)) return change(value);
        });
        return node;
    };
    const show = (heading, ...rows) => {
        if (closed || !dialog.open) return;
        panel(heading, rows);
        $("panelContent").scrollTop = 0;
    };
    const back = () => button(t("返回日志", "Back to logs"), home, "back");
    const storage = () => journal.temporary ? [
        warning(t("无法访问本地日志。当前仅临时使用，之前的记录可能仍在存储中。",
            "Local history unavailable. Changes are temporary. Previous records may remain on disk.")),
    ] : [];
    const run = async (action) => {
        if (busy || closed) return;
        busy = true;
        show(title(), hint(t("正在读取…", "Working…")));
        try {
            await action();
        } catch {
            show(title(), warning(t("操作未完成。请检查本地存储和播放器离线模块，再重新读取。",
                "Check local storage and the offline player module, then retry.")),
            button(t("重新读取", "Reload"), () => refresh()));
        } finally {
            busy = false;
        }
    };
    const refresh = (load = () => journal.read()) => run(async () => {
        if (!journal.options) journal.configure(await worker.call("logOptions"));
        options = journal.options;
        const state = await load();
        if (closed) return;
        if (state.conflict) message = t("设置已在其他标签页修改，未覆盖。", "Settings changed elsewhere. Reloaded.");
        if (state.skipped) message = t(`已跳过 ${state.skipped} 条损坏记录。`, `Skipped ${state.skipped} invalid rows.`);
        await worker.call("logStart");
        for (let i = 0; i < state.records.length; i += options.chunk) {
            await worker.call("logBatch", { records: state.records.slice(i, i + options.chunk) });
        }
        snapshot = { policy: state.policy, crashCount: state.crashCount };
        await search();
    });

    async function search() {
        const from = filter.from ? new Date(filter.from).getTime() : null;
        const to = filter.to ? new Date(filter.to).getTime() : null;
        page = await worker.call("logSearch", {
            filter: {
                level: filter.level || null, modules: filter.module ? [filter.module] : [],
                text: filter.text || null, from, to,
            },
        });
        home();
    }

    function view(label, text, file, again, before = []) {
        const preview = textArea(label, text);
        const status = hint(t("仅保存在本地。分享前请检查内容。", "Local only. Review the text before sharing."));
        status.setAttribute("role", "status");
        const copy = button(t("复制", "Copy"), async () => {
            try {
                await navigator.clipboard.writeText(text);
                if (current(preview)) status.textContent = t("已复制", "Copied");
            } catch {
                if (!current(preview)) return;
                preview.focus();
                preview.select();
                status.textContent = t("请手动复制所选内容。", "Copy the selected text manually.");
            }
        });
        const save = button(t("下载文本", "Download text"),
            () => download(file, text, "text/plain;charset=utf-8"), "save", "primary");
        show(label, ...before, status, preview, group(copy, save), ...again, back());
    }

    const stackToggle = (checked, change) => toggle(t("堆栈", "Stack"), checked, change);

    function compose(source, draft = ordinary) {
        const description = t("问题描述", "Problem description");
        const steps = t("复现步骤", "Steps to reproduce");
        const field = (name, key) => {
            const node = textArea(name, draft[key], true);
            node.maxLength = options.maxText;
            node.placeholder = name;
            node.oninput = () => {
                if (current(node)) draft[key] = node.value;
            };
            return node;
        };
        const count = source?.count ?? Math.min(options.maxAttached, page.count);
        const preview = button(t("生成预览", "Preview report"), () => run(async () => {
            const now = Date.now();
            const text = source
                ? await worker.call("crashReport", { ...source.row, now, draft, stack: source.stack })
                : await worker.call("logReport", { now, renderer: player.backend, draft });
            view(t("诊断报告", "Diagnostic report"), text, "urg-diagnostic.txt",
                [button(t("修改内容", "Edit report"), () => compose(source, draft))]);
        }), "", "primary");
        const context = [];
        if (source) {
            context.push(el("strong", source.timestamp),
                hint(t("仅附故障时或之前的匹配事件，可能来自其他标签页。",
                    "Matches up to the crash time may include other tabs.")));
            if (source.hasStack) context.push(stackToggle(source.stack, (value) => { source.stack = value; }));
        }
        show(t("生成诊断报告", "Create diagnostic report"),
            hint(t("可省略任何一项。请勿填写密码、账号或其他隐私信息。预览会遮盖识别出的敏感内容。",
                "All fields are optional. Omit personal information. The preview masks recognized sensitive text.")),
            ...context, field(description, "description"), field(steps, "steps"),
            toggle(t("运行环境", "Runtime environment"), draft.environment, (v) => { draft.environment = v; }),
            toggle(t(`筛选结果中最近 ${count} 条`, `Latest matching events (${count})`),
                draft.log, (v) => { draft.log = v; }),
            preview, ...(source ? [button(historyTitle(), () => history(source.offset))] : []), back());
    }

    const environment = () => run(async () => {
        const text = await worker.call("logEnvironment", { renderer: player.backend });
        view(environmentTitle(), text, "urg-environment.txt", []);
    });

    // Use the same first column for Clear and Cancel, including after the dialog recenters.
    function clearRow(...actions) {
        const row = group(...actions);
        row.classList.add("log-clear");
        return row;
    }

    function confirmClear(heading, message, cancel, erase) {
        const dismiss = button(t("取消", "Cancel"), cancel, "", "primary");
        const confirm = button(t("确认清除", "Confirm clear"), () => refresh(erase), "trash");
        show(heading, ...storage(), warning(message), clearRow(dismiss, confirm));
        dismiss.focus();
    }

    function history(offset = 0) {
        return run(async () => {
            const page = await journal.history(offset);
            const count = page.crashCount;
            snapshot.crashCount = count;
            const start = page.offset;
            const end = Math.min(start + options.crashPage, count);
            const rows = [...storage()];
            if (!count) {
                show(historyTitle(), ...rows, hint(t("暂无崩溃报告。", "No crash reports.")), back());
                return;
            }
            const seen = t("未上传", "Not uploaded");
            rows.push(el("strong", seen + " · " + (start + 1) + "–" + end + " / " + count));
            if (count > options.crashPage) {
                const newer = button(t("较新", "Newer"), () => history(start - options.crashPage));
                const older = button(t("较早", "Older"), () => history(end));
                newer.disabled = start === 0;
                older.disabled = end === count;
                rows.push(group(newer, older));
            }
            const valid = await Promise.all(page.crashes.map(async (row) => {
                try {
                    const info = await worker.call("crashPreview", { ...row, environment: true, stack: true });
                    return button(info.timestamp, () => inspect(row, start));
                } catch {
                    return null;
                }
            }));
            const skipped = page.skipped + valid.filter((entry) => !entry).length;
            if (skipped) rows.push(warning(t(
                "无法读取 " + skipped + " 条报告。", "Could not read " + skipped + " reports.",
            )));
            const erase = () => confirmClear(t("清除崩溃历史？", "Clear crash history?"),
                t("清除本站点的全部崩溃报告，保留运行日志和已导出的文件。",
                    "Clear all crash reports for this site. Run logs and exported files are kept."),
                () => history(start), () => journal.clearCrashes());
            show(historyTitle(), ...rows, ...valid.filter(Boolean),
                clearRow(button(t("清除崩溃历史", "Clear crash history"), erase, "trash")), back());
        });
    }

    function inspect(row, offset, environment = true, stack = true) {
        return run(async () => {
            const info = await worker.call("crashPreview", { ...row, environment, stack });
            const { timestamp, count, hasStack } = info;
            const source = { row, stack, offset, timestamp, count, hasStack };
            const create = () => compose(source, { description: "", steps: "", log: false, environment });
            const before = [
                el("strong", t("仅本地 · 未上传", "Local only · Not uploaded")),
                toggle(t("运行环境", "Runtime environment"), environment, (value) => inspect(row, offset, value, stack)),
            ];
            if (info.hasStack) before.push(stackToggle(stack, (value) => inspect(row, offset, environment, value)));
            view(t("崩溃报告", "Crash report"), info.text, "urg-crash.txt", [
                button(t("生成诊断报告", "Create report"), create, "pulse"),
                button(historyTitle(), () => history(offset)),
            ], before);
        });
    }

    function settings(prefs = { ...snapshot.policy }) {
        const original = snapshot.policy;
        const levels = options.levels.map((value) => [value ?? "", levelName(value)]);
        const durations = options.days.map((value) => [value, t(value + " 天", value + " d")]);
        const capacity = options.capacities.map((value) => [value, value + " MB"]);
        const save = button(t("应用设置", "Apply settings"), () => refresh(() => journal.save(prefs, original)),
            "", "primary");
        const erase = () => {
            // Keep unsaved choices on Cancel without accepting changes from the retired form.
            const pending = { ...prefs };
            confirmClear(t("清除运行日志？", "Clear the run log?"),
                t("将移除本站点的全部运行日志。已导出的文件、曲库和设置保留。",
                    "Removes all run logs for this site. Exported files, library and settings are kept."),
                () => settings(pending), () => journal.clear());
        };
        show(t("日志设置", "Log settings"), ...storage(),
            choice(t("记录级别", "Log level"), levels, prefs.level ?? "", (v) => { prefs.level = v || null; }),
            choice(t("保留时间", "Keep logs for"), durations, prefs.days, (v) => { prefs.days = Number(v); }),
            choice(t("日志上限", "Log limit"), capacity, prefs.capacity, (v) => { prefs.capacity = Number(v); }),
            choice(t("崩溃报告保留", "Keep crash reports for"), durations,
                prefs.crashDays, (v) => { prefs.crashDays = Number(v); }),
            hint(t("降低上限会清理旧记录。关闭日志保留已有内容，崩溃报告单独保存。",
                "Lower limits prune older records. Off keeps existing logs. Crash reports are separate.")),
            save, clearRow(button(t("清除运行日志", "Clear run log"), erase, "trash")), back());
    }

    function home() {
        if (closed || !dialog.open) return;
        const levels = options.levels.filter(Boolean).map((value) => [value, levelName(value)]);
        const modules = options.modules.map((value) => [value, value]);
        const controls = el("form", undefined, "log-controls");
        const pending = { ...filter };
        const searchBox = el("input");
        searchBox.type = "search";
        searchBox.maxLength = 256;
        searchBox.placeholder = t("搜索模块或消息", "Find module or message");
        searchBox.setAttribute("aria-label", searchBox.placeholder);
        searchBox.value = filter.text || "";
        searchBox.oninput = () => { pending.text = searchBox.value; };
        const apply = el("button", t("筛选", "Filter"));
        const reset = button(t("重置", "Reset"), () => {
            filter = {};
            return run(search);
        });
        reset.type = "button";
        controls.append(searchBox, group(
            choice(t("级别", "Severity"), [["", t("所有级别", "All levels")], ...levels],
                filter.level ?? "", (v) => { pending.level = v; }),
            choice(t("模块", "Module"), [["", t("全部模块", "All modules")], ...modules],
                filter.module ?? "", (v) => { pending.module = v; }),
        ), group(
            timeInput(t("起始", "From"), filter.from ?? "", (v) => { pending.from = v; }),
            timeInput(t("截止", "Until"), filter.to ?? "", (v) => { pending.to = v; }),
        ), group(apply, reset));
        controls.onsubmit = act((event) => {
            event.preventDefault();
            if (!current(controls)) return;
            if (pending.from && pending.to && new Date(pending.from) >= new Date(pending.to)) {
                lock();
                changed.textContent = t("结束时间必须晚于开始时间。", "End must be later than start.");
                return;
            }
            filter = { ...pending };
            return run(search);
        });
        const go = (offset) => run(async () => {
            page = await worker.call("logPage", { offset });
            home();
        });
        const newer = button(t("较新", "Newer"), () => go(page.offset - options.page));
        const older = button(t("较早", "Older"), () => go(page.offset + options.page));
        newer.disabled = page.offset === 0;
        older.disabled = page.offset + options.page >= page.count;
        const exporter = (all, label) => {
            const node = button(label, () => run(async () => {
                const text = await worker.call("logText", { all });
                view(label, text, all ? "urg-log.txt" : "urg-filtered.txt", []);
            }));
            node.disabled = !(all ? page.total : page.count);
            return node;
        };
        const count = t(`匹配 ${page.count} / ${page.total} 条`, `${page.count} of ${page.total} events`);
        const status = el("strong", count + " · " + levelName(snapshot.policy.level));
        status.setAttribute("role", "status");
        const create = button(t("生成诊断报告", "Create report"), () => compose(), "pulse", "primary");
        const crashes = button(historyTitle() + " · " + snapshot.crashCount, () => history());
        const matches = exporter(false, t("导出筛选结果", "Export matches"));
        const changed = warning(t("请先应用或重置筛选条件。", "Apply or reset the changed filters first."));
        const lock = () => {
            changed.hidden = false;
            for (const node of [matches, create, crashes, newer, older]) node.disabled = true;
        };
        changed.hidden = true;
        controls.oninput = controls.onchange = lock;
        // Read directly from the current chart, independently of filters and exported log records.
        const media = player.mixer.mediaStatus;
        const rows = [
            ...storage(), ...(message ? [warning(message)] : []),
            ...(media ? [el("strong", t("当前谱面媒体", "Current chart media")), hint(media)] : []),
            group(create, button(t("日志设置", "Log settings"), () => settings(), "sliders")),
            group(crashes, button(environmentTitle(), environment)),
            controls, changed,
            hint(t("包括更严重的事件。按本地时间筛选，不含截止时间。按 UTC 显示，最新在前。",
                "Includes more severe events. Filter in local time, end excluded. Newest first in UTC.")),
            status,
        ];
        message = "";
        if (page.count) rows.push(textArea(t("运行日志", "Run log"), page.text));
        if (page.count > options.page) rows.push(group(newer, older));
        rows.push(group(matches, exporter(true, t("导出全部", "Export all"))),
            button(t("刷新日志", "Refresh logs"), () => refresh()));
        show(title(), ...rows);
    }

    dialog.classList.add("log-view");
    await refresh();
}
