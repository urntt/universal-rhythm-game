// Local backup and restore. A new worker is created for each dialog and released with the dialog.
import { logEvent } from "./journal.mjs";
import { Transfer } from "./transfer.mjs";
import { Conflict } from "./database.mjs";
import { applySettings } from "./settings.mjs";
import { $, button as makeButton, el, formatSize, onPanelClose, panel, t, toggle } from "./ui.mjs";

const defaults = { settings: true, library: true, originals: true, presets: false, packs: false };
const libraryOnly = { ...defaults, settings: false, originals: false };

function stats(pairs) {
    const list = el("dl", undefined, "backup-stats");
    for (const [label, value] of pairs) {
        const item = el("div");
        item.append(el("dt", label), el("dd", value));
        list.append(item);
    }
    return list;
}

function actions(...controls) {
    const row = el("div", undefined, "backup-actions");
    row.append(...controls);
    return row;
}

function text(message, warning = false) {
    return el("p", message, warning ? "backup-warning" : "hint");
}

export async function backups(player, library, refresh) {
    const dialog = $("panel");
    const content = $("panelContent");
    const flow = new Transfer();
    const session = new AbortController();
    const status = el("p", "", "hint");
    status.setAttribute("role", "status");
    status.setAttribute("aria-live", "polite");
    const title = () => t("离线备份", "Offline backups");
    const selected = { ...defaults };
    let info;
    let chain;
    let summary;
    let busy = false;
    let confirming = false;
    let downloadUrl;
    let success = "";

    const closed = () => session.signal.aborted || !dialog.open;
    // Re-arming Restore creates a different confirmation. A delayed event must belong to this exact form.
    const current = (node) => !busy && !closed() && !node.disabled && content.contains(node);
    const button = (label, action, icon, style) => {
        const node = makeButton(label, (...args) => {
            if (current(node)) return action(...args);
        }, icon, style);
        return node;
    };
    const release = () => {
        if (downloadUrl) URL.revokeObjectURL(downloadUrl);
        downloadUrl = undefined;
    };
    const cancel = () => {
        confirming = false;
        render();
        $("backup-restore").focus({ preventScroll: true });
    };
    // Replacing the actions during a held key must not activate the next control.
    dialog.addEventListener("keydown", (event) => {
        if (event.repeat && ["Enter", " ", "Escape"].includes(event.key)) event.preventDefault();
    }, { signal: session.signal });
    content.addEventListener("focusin", ({ target }) => {
        // Native focus scrolling may leave a wrapped button partially clipped.
        if (target !== content) target.scrollIntoView({ block: "nearest", inline: "nearest" });
    }, { signal: session.signal });
    dialog.addEventListener("cancel", (event) => {
        if (confirming) {
            event.preventDefault();
            if (!busy) cancel();
        }
    }, { signal: session.signal });
    dialog.addEventListener("click", (event) => {
        if (confirming && busy) event.stopImmediatePropagation();
    }, { capture: true, signal: session.signal });
    window.addEventListener("blur", () => {
        if (confirming && !busy && !closed()) cancel();
    }, { signal: session.signal });

    const progress = (n, total) => {
        status.textContent = t("正在校验文件 ", "Verifying files ") + n + (total ? " / " + total : "");
    };

    async function run(label, work, failure, refocus) {
        if (busy || closed()) return;
        busy = true;
        status.className = "hint";
        status.textContent = label;
        for (const input of content.querySelectorAll("input, button")) input.disabled = true;
        try {
            await work();
            if (closed()) return;
            status.textContent = success;
            success = "";
        } catch (error) {
            if (closed()) return;
            confirming = false;
            status.className = "backup-warning";
            logEvent("backupFailed");
            const reason = error.name === "QuotaExceededError" ?
                t("存储空间不足，请检查站点额度", "Storage full. Check site storage.") : failure;
            status.textContent = error instanceof Conflict ? error.message : reason ?? error.message;
        } finally {
            busy = false;
            if (!closed()) {
                render();
                if (refocus) $(refocus)?.focus({ preventScroll: true });
                else if (status.textContent && !downloadUrl) status.scrollIntoView({ block: "nearest" });
            }
        }
    }

    const preview = async () => {
        summary = undefined;
        summary = await flow.preview(selected);
    };

    function choose(key, yes) {
        if (busy) return;
        release();
        selected[key] = yes;
        confirming = false;
        if (chain) return run(t("正在计算合并结果…", "Checking changes…"), preview,
            t("无法合并这份曲库，请检查备份", "Cannot merge this library. Check the backup."), "backup-" + key);
        status.textContent = "";
        render();
        $("backup-" + key).focus({ preventScroll: true });
    }

    function categories() {
        const labels = [
            ["library", t("曲库、收藏、进度、书签和单谱设置", "Library, favorites, progress, bookmarks and chart settings")],
            ["originals", t("谱包原件和配套文件", "Original charts and media")],
            ["settings", t("偏好设置", "Preferences")],
            ["presets", t("皮肤预设和使用范围", "Skin presets and assignments")],
            ["packs", t("已安装的皮肤包", "Installed skin packs")],
        ];
        return labels.map(([key, label]) => {
            const enabled = !chain || chain.categories[key];
            const row = toggle(label, selected[key], (yes) => {
                if (current(input)) return choose(key, yes);
            });
            const input = row.querySelector("input");
            input.id = "backup-" + key;
            if (!enabled) {
                input.disabled = true;
                row.classList.add("absent");
                row.querySelector("span").append(t("（未包含）", " (not included)"));
            }
            return row;
        });
    }

    function details() {
        if (!chain) {
            const parts = [stats([
                [t("曲库", "Packages"), info.packages],
                [t("原件", "Files"), info.files],
                [t("原件大小", "Originals"), formatSize(info.bytes)],
                [t("皮肤预设", "Skin presets"), info.presets],
                [t("皮肤包", "Skin packs"), info.packs],
            ])];
            if (info.legacy) {
                const pending = info.legacy - info.failed;
                if (pending) parts.push(text(t(
                    `有 ${pending} 条旧预览缺少文件信息，不会导出。请按原顺序重选文件。`,
                    `Older previews omitted (${pending}). Reselect their original files in the previous order.`,
                ), true));
                if (info.failed) parts.push(text(t(
                    `${info.failed} 条旧记录迁移失败，仍保留在此设备上。请检查原件和存储空间。`,
                    `${info.failed} old records could not migrate and remain here. Check originals and storage.`,
                ), true));
            }
            return parts;
        }
        const rows = [text(t(
            `已读取 ${chain.depth} 份 ZIP。选择要恢复或继续备份的类别。`,
            `Loaded ZIPs (${chain.depth}). Choose data to restore or back up.`,
        ))];
        if (chain.damaged) rows.push(text(t(
            `检测到 ${chain.damaged} 份本地原件缺失或损坏。可从含原件的备份中恢复。`,
            `Missing or damaged local files (${chain.damaged}). Restore from a backup with originals.`,
        ), true));
        if (!summary) return rows;
        if (selected.library) {
            rows.push(stats([
                [t("新增谱包", "New"), summary.added],
                [t("已有谱包", "Matches"), summary.matched],
                [t("新增书签", "New marks"), summary.bookmarks],
            ]));
            if (summary.offsets) rows.push(text(t("新增本谱校正 ", "New chart offsets ") + summary.offsets));
            if (summary.matched) rows.push(text(t(
                "合并收藏和书签，补齐标签、单谱设置和校正。保留已有值、难度和访问记录。",
                "Merge favorites and marks. Fill gaps in labels, chart settings and offsets. Keep levels and visits.",
            )));
            if (summary.missing) rows.push(text(t(
                `还需为 ${summary.missing} 份谱包补齐原件。`,
                `Packages still missing originals (${summary.missing}).`,
            ), true));
        }
        if (selected.originals) rows.push(text(
            t("可恢复的原件 ", "Files to restore ") + summary.originals + " · " + formatSize(summary.bytes)));
        if (selected.settings) rows.push(text(t(
            "恢复时将替换本机偏好设置。", "Restoring replaces local preferences.",
        ), true));
        if (selected.presets) rows.push(text(t(
            `将替换本机皮肤预设和使用范围（备份中有 ${summary.presets} 项预设）。`,
            `Replace local skin presets and assignments with this backup (${summary.presets} presets).`,
        ), true));
        if (selected.packs) rows.push(text(t(
            `合并 ${summary.packs} 个皮肤包，保留其他已安装的包。 `,
            `Merge ${summary.packs} skin packs and keep other installations. `,
        ) + formatSize(summary.packBytes)));
        return rows;
    }

    function save() {
        return run(t("正在生成备份…", "Building backup…"), async () => {
            const blob = await flow.save(info.temporary ? libraryOnly : selected, Boolean(chain), progress);
            if (closed()) return;
            release();
            downloadUrl = URL.createObjectURL(blob);
            logEvent("backupReady");
            success = t("备份已生成，请下载并妥善保存。", "Backup ready. Download and keep it safe.") +
                " " + formatSize(blob.size);
        }, info.temporary ? t("请检查空间和播放器模块，关闭本页前重试。",
            "Check storage and the player module. Retry before closing this tab.") :
            t("未生成备份。请检查空间和原件，重新打开备份页。", "Check space and originals, then reopen Backups."));
    }

    function restore() {
        if (!confirming) return;
        return run(t("正在校验并恢复…", "Checking and restoring…"), async () => {
            const restored = await flow.restore(selected, progress);
            logEvent("restored");
            confirming = false;
            chain = null;
            summary = undefined;
            Object.assign(selected, defaults);
            try {
                const before = player.mappingSettings();
                info = await flow.load(library, player);
                if (restored.skins) await player.skins?.reload();
                if (restored.prefs) await applySettings(player, restored.prefs);
                else if (player.info) {
                    await player.control("scroll", player.viewValue("scroll"));
                    await player.control("ringSpeeds", player.viewValue("ringSpeed"), player.viewValue("touchSpeed"));
                    player.onspeeds?.();
                }
                const after = player.mappingSettings();
                const ringChanged = player.info?.field === "ring" &&
                    (JSON.stringify(before.ring) !== JSON.stringify(after.ring) ||
                        JSON.stringify(before.mods) !== JSON.stringify(after.mods));
                if (ringChanged || (player.info?.mapping && JSON.stringify(before) !== JSON.stringify(after))) {
                    await player.layout(player.info.field);
                }
                await refresh();
                success = restored.missing ? t(
                    `恢复完成，${restored.missing} 份谱包仍需原件。`,
                    `Restored. Packages still missing originals (${restored.missing}).`,
                ) : t("恢复完成", "Restore complete");
            } catch {
                success = t("数据已恢复，请刷新页面载入", "Data restored. Reload to apply changes.");
            }
        }, t("恢复未完成。请检查曲库和文件，重新读取备份。", "Check files and library, then inspect again."));
    }

    function reset() {
        release();
        chain = null;
        summary = undefined;
        confirming = false;
        Object.assign(selected, defaults);
        status.textContent = "";
        render();
    }

    function render() {
        if (!info) {
            const retry = button(t("重试", "Retry"), () => read("backup-settings"), "", "primary");
            panel(title(), [status, retry]);
            retry.focus();
            return;
        }
        const rows = info.temporary ? [
            stats([[t("临时谱包", "Temporary packages"), info.packages]]),
            text(t("关闭本页会丢失临时记录。请先下载备份。原有曲库不会改动。",
                "Download before closing this tab or edits will be lost. Your saved library stays intact."), true),
            text(t("未加密的 ZIP 只含本页曲库、进度、书签和单谱设置。请保留原件，存储恢复后另开页面读取备份。",
                "The unencrypted ZIP includes only this tab's library, progress, bookmarks and chart settings. " +
                "Keep your files. When storage works again, open another tab to restore the backup.")),
        ] : [...details(), ...categories()];
        if (!Object.values(selected).some(Boolean)) {
            rows.push(text(t("请选择至少一类内容。", "Choose at least one category."), true));
        }
        const enabled = Object.values(selected).some(Boolean) && (!chain || summary);
        if (confirming || downloadUrl) {
            for (const row of rows) row.querySelectorAll("input").forEach((input) => { input.disabled = true; });
        }
        if (confirming) {
            const yes = button(t("确认恢复", "Confirm restore"), restore, "", "primary");
            const no = button(t("取消", "Cancel"), cancel);
            rows.push(text(t("合并所选内容？按 Esc 取消。", "Merge selected data? Press Esc to cancel."), true));
            rows.push(actions(yes, no));
            panel(title(), [...rows, status]);
            no.focus({ preventScroll: true });
            return;
        }
        if (downloadUrl) {
            const link = el("a", t("下载 ZIP", "Download ZIP"), "button primary");
            link.download = info.temporary ? "urg-session.zip" : chain ? "urg-increment.zip" : "urg-backup.zip";
            link.href = downloadUrl;
            rows.push(status, link, button(t("返回", "Back"), reset));
            panel(title(), rows);
            link.focus({ preventScroll: true });
            return;
        }
        if (info.temporary) {
            const exportSession = button(t("导出临时曲库", "Export temporary library"), save, "", "primary");
            panel(title(), [...rows, exportSession, status]);
            exportSession.focus();
            return;
        }
        if (!chain) {
            // Each inspection disables the current form. A retry needs a fresh, enabled file input.
            const select = el("input");
            select.type = "file";
            select.multiple = true;
            select.accept = ".zip,application/zip";
            select.hidden = true;
            select.onchange = () => inspectFiles(select);
            const inspect = button(t("读取备份", "Inspect backup"), () => select.click());
            const full = button(t("新建备份", "Save backup"), save, "", "primary");
            full.disabled = !enabled;
            rows.push(text(t(
                "备份未加密。读取时请一次选中完整备份及后续增量。",
                "Keep unencrypted backups safe. Select the full archive and its increments together.",
            )), select, actions(inspect, full));
        } else {
            const increment = button(t("保存增量", "Increment"), save);
            const arm = button(t("恢复", "Restore"), () => { confirming = true; render(); }, "", "primary");
            arm.id = "backup-restore";
            increment.disabled = arm.disabled = !enabled;
            rows.push(actions(increment, arm), button(t("返回新建备份", "Back to new backup"), reset));
        }
        rows.push(status);
        panel(title(), rows);
    }

    async function inspectFiles(select) {
        if (!current(select)) return;
        const files = [...select.files];
        select.value = "";
        if (!files.length) return;
        await run(t("正在检查备份链…", "Inspecting backup chain…"), async () => {
            chain = await flow.inspect(files);
            logEvent("inspected");
            Object.assign(selected, chain.categories, { settings: false, presets: false, packs: false });
            await preview();
        }, t("无法读取。请选择同一份完整备份和全部后续增量。", "Check the full backup and all increments."));
        if (summary && !closed()) {
            content.scrollTop = 0;
            content.focus({ preventScroll: true });
        }
    }

    panel(title(), [status]);
    onPanelClose(() => {
        session.abort();
        flow.close();
        release();
    });
    content.scrollTop = 0;
    $("close").focus();
    await read();

    function read(refocus) {
        const failure = t("无法读取本机数据，请检查站点权限", "Cannot read local data. Check site permissions.");
        return run(t("正在读取本机曲库…", "Reading local library…"), async () => {
            // The dialog already owns this request. Closing it during pause must not reopen it.
            await player.suspend();
            if (!closed()) info = await flow.load(library);
        }, failure, refocus);
    }
}
