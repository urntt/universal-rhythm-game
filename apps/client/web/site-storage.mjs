import { button, el, formatSize, panel, t } from "./ui.mjs";

let pending;

async function read(manager, method) {
    try {
        return await manager?.[method]?.();
    } catch (error) {
        // A blocked permission or private session should not disable the other controls.
        console.warn("Site storage query failed", method, error?.name);
    }
}

export async function estimate(manager) {
    const result = await read(manager, "estimate");
    const bytes = (value) => Number.isSafeInteger(value) && value >= 0 ? value : undefined;
    return { usage: bytes(result?.usage), quota: bytes(result?.quota) };
}

// Call persist synchronously in the user gesture. Another opening of this panel
// can observe that decision without prompting again or displaying a stale status.
export async function persistence(manager, request = false) {
    if (request) pending ??= read(manager, "persist").finally(() => { pending = undefined; });
    const result = await (pending ?? read(manager, "persisted"));
    if (typeof result === "boolean") return result;
}

async function usageReport(manager, text, meter, hint) {
    const { usage, quota } = await estimate(manager);
    if (usage === undefined) {
        text.textContent = t("无法估计用量", "Estimate unavailable");
        if (quota !== undefined) text.textContent += t("，额度 ", ". Quota ") + formatSize(quota);
        hint.textContent = t("请在浏览器设置中查看本站数据。", "Check site data in your browser settings.");
        return;
    }
    text.textContent = t("估计已用 ", "Estimated use ") + formatSize(usage);
    if (quota !== undefined) text.textContent += t("，额度 ", " of ") + formatSize(quota);
    if (quota > 0) {
        meter.setAttribute("aria-valuetext", text.textContent);
        meter.max = quota;
        meter.value = Math.min(usage, quota);
        meter.hidden = false;
    }
}

export function siteStorage(back) {
    let manager;
    try {
        manager = navigator.storage;
    } catch (error) {
        console.warn("Site storage unavailable", error?.name);
    }
    const title = t("站点存储", "Site storage");
    const waiting = t("正在检查…", "Checking…");
    const usage = el("div", undefined, "site-usage");
    const text = el("strong", waiting);
    const meter = el("meter");
    meter.setAttribute("aria-label", t("站点额度使用情况", "Site quota usage"));
    meter.hidden = true;
    usage.append(text, meter);
    usage.setAttribute("role", "status");
    const hint = el("p", t(
        "用量与额度由浏览器估计，包含本站其他目录的数据，可能与设备剩余空间不同。",
        "Browser estimates include other apps on this site. Your device may have less space available.",
    ), "hint");
    const status = el("p", waiting);
    status.setAttribute("role", "status");
    status.tabIndex = -1;
    const ask = button(t("申请持久存储", "Request persistent storage"), () => update(true), "", "site-request");
    ask.hidden = true;

    async function update(request) {
        const deciding = request || Boolean(pending);
        if (request && document.activeElement === ask) status.focus({ preventScroll: true });
        ask.disabled = deciding;
        if (deciding) status.textContent = t("正在等待浏览器确认…", "Waiting for the browser…");
        const granted = await persistence(manager, request);
        if (granted === true) {
            status.textContent = t("已启用持久存储。", "Persistent storage is on.");
        } else if (granted === false && deciding) {
            status.textContent = t("浏览器未批准申请，仍可下载。",
                "The browser did not grant persistence. You can still download files.");
        } else if (granted === false) {
            status.textContent = t("存储空间紧张时，浏览器可能清理本站数据。",
                "The browser may remove site data when space runs low.");
        } else {
            status.textContent = t("无法检查持久存储状态。", "Persistence status unavailable.");
        }
        ask.hidden = deciding || granted !== false || typeof manager?.persist !== "function";
    }

    const actions = el("div", undefined, "site-actions");
    actions.append(button(t("返回下载", "Back to downloads"), back),
        button(t("刷新", "Refresh"), () => siteStorage(back)));
    panel(title, [
        usage, hint, status,
        el("p", t(
            "持久存储可减少浏览器自动清理本站数据的情况。手动清除站点数据仍会删除文件，请另存备份。",
            "Persistence helps protect this site from automatic cleanup. Clearing site data still removes files. " +
                "Keep a separate backup.",
        ), "hint"),
        ask, actions,
    ]);
    // Keep both readings independent. Neither may block navigation or the other result.
    void usageReport(manager, text, meter, hint);
    void update(false);
}
