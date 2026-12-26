import { $, button, el, panel, t } from "./ui.mjs";

let installing;
let pending;
const responseLimit = 90000;

export function storageIssue(code) {
    if (code === "QuotaExceededError") return t(
        "离线空间不足。请先移除不用的下载，再重试。",
        "Out of offline storage. Remove unused downloads and try again.",
    );
    if (["SecurityError", "NotAllowedError"].includes(code)) return t(
        "浏览器不允许使用本机存储。请检查站点权限后重试。",
        "Storage is blocked. Check the site's storage permissions and try again.",
    );
    if (code === "AbortError") return t(
        "下载已取消。需要时可重新下载。",
        "Download cancelled. You can download these files again.",
    );
    if (code === "NotReadableError") return t(
        "下载的文件无法读取。请检查存储空间并重新下载。",
        "Could not read the saved files. Check your storage and download again.",
    );
    return t(
        "请检查连接和存储空间，关闭本站其他页面后重试。",
        "Check your connection and storage, close other tabs of this site and try again.",
    );
}

class OfflineError extends Error {}

function timeoutError() {
    return new OfflineError(t("离线存储响应超时，请重试", "Storage timed out. Try again."));
}

function waitForInstall(worker, initial) {
    return new Promise((resolve, reject) => {
        const finish = (failure) => {
            clearTimeout(timer);
            worker.removeEventListener("statechange", inspect);
            if (failure) reject(failure);
            else resolve();
        };
        const inspect = () => {
            if (worker.state === "activated" || (!initial && worker.state === "installed")) finish();
            // Failed upgrades leave the active version available.
            if (worker.state === "redundant") finish(initial ? Error("Cache installation failed") : undefined);
        };
        const timer = setTimeout(() => finish(timeoutError()), responseLimit);
        worker.addEventListener("statechange", inspect);
        inspect();
    });
}

function register() {
    if (!window.isSecureContext || !navigator.serviceWorker || !window.caches) {
        throw new OfflineError(t("需要支持离线存储的浏览器和 HTTPS 或本机地址。",
            "Offline storage requires browser support and HTTPS or localhost."));
    }
    if (!installing) {
        installing = navigator.serviceWorker.register("./sw.js").then(async (registration) => {
            if (!registration.active) {
                const worker = registration.installing ?? registration.waiting;
                if (!worker) throw Error("Cache installation failed");
                await waitForInstall(worker, true);
            }
            return registration;
        }).catch((error) => {
            installing = undefined;
            throw error;
        });
    }
    return installing;
}

export async function start() {
    try {
        await register();
    } catch (error) {
        // Storage may be unavailable in a private window. Opening the panel retries with an actionable error.
        console.warn("Offline mode unavailable", error.name);
    }
}

function request(worker, action, group) {
    return new Promise((resolve, reject) => {
        const channel = new MessageChannel();
        const close = () => {
            clearTimeout(timeout);
            channel.port1.close();
        };
        const timeout = setTimeout(() => {
            close();
            reject(timeoutError());
        }, responseLimit);
        channel.port1.onmessage = ({ data }) => {
            close();
            // Older active workers append the exception message to its name.
            if (data.error) reject(new OfflineError(storageIssue(data.error.split(" ")[0])));
            else resolve(data.status);
        };
        try {
            worker.postMessage({ action, group }, [channel.port2]);
        } catch (error) {
            close();
            channel.port2.close();
            reject(error);
        }
    });
}

async function nextVersion(service) {
    if (service.installing) await waitForInstall(service.installing, false);
    return service.waiting ?? service.active;
}

export async function manageDownloads(service, action, group) {
    // Cancel active downloads immediately. Otherwise use the next revision because
    // the site may no longer serve the bytes expected by the old integrity checks.
    const target = action === "remove" ? service.active : await nextVersion(service);
    const result = await request(target, action, group);
    // Installation can start during a download or copy files before removal.
    // Apply the same choice to that revision before reporting its saved size.
    const next = await nextVersion(service);
    const status = next === target ? result : await request(next, action, group);
    return { status, updating: next !== service.active };
}

function size(bytes) {
    if (bytes < 1024) return bytes + " B";
    if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KiB";
    return (bytes / 1024 / 1024).toFixed(2) + " MiB";
}

function link(name, url) {
    const anchor = el("a", name);
    anchor.href = url;
    anchor.target = "_blank";
    anchor.rel = "noopener";
    return anchor;
}

async function downloads(action, group) {
    return manageDownloads(await register(), action, group);
}

export async function open(action = "status", group) {
    const title = t("离线使用", "Offline use");
    const loading = el("p", t("正在检查本机文件…", "Checking local files…"));
    loading.setAttribute("role", "status");
    panel(title, [loading]);
    // Closing the dialog leaves an explicit download running. A second opening
    // observes that same request without starting another transfer.
    const job = pending ??= { action, group, result: downloads(action, group) };
    try {
        const { status, updating } = await job.result;
        if (!$("panel").open || !loading.isConnected) return;
        const rows = [el("p", t(
            "下载后可在此浏览器断网使用。完整应用含播放器、转换器和许可文件，样例单独下载。",
            "Keep this app in this browser. The full app includes both tools and licenses. Samples are separate.",
        ), "hint")];
        if (updating) rows.unshift(el("p", t(
            "新版已就绪。下方显示新版的下载状态。关闭本站的所有标签页再打开即可更新。移除下载对两个版本都生效。",
            "Showing downloads for the next version. Close all tabs of this site and reopen it to update. " +
                "Removal affects both versions.",
        )));
        for (const [id, label] of [
            ["player", t("播放器", "Player")],
            ["converter", t("播放器与转换工具", "Player & converter")],
            ["complete", t("完整应用", "Full app")],
            ["samples", t("《Unary》两套谱包", "Both Unary samples")],
        ]) {
            const { saved, size: total } = status[id];
            const ready = saved === total;
            const line = el("div", undefined, "row");
            const info = el("div");
            const remaining = t("还需 ", "Remaining ") + size(total - saved);
            info.append(el("strong", label), el("p", ready ? size(total) : remaining, "hint"));
            const text = ready ? t("已就绪", "Ready") : t("下载", "Download");
            const save = button(text, () => open("prepare", id), ready ? "" : "save");
            save.setAttribute("aria-label", text + " " + label);
            save.disabled = ready;
            line.append(info, save);
            rows.push(line);
        }
        rows.push(el("p", t(
            "浏览器可能回收缓存。下面的操作保留收藏、最近记录和个人设置。",
            "The browser can evict cached files. Removing downloads keeps favorites, history and preferences.",
        ), "hint"));
        if (status.samples.saved) {
            rows.push(button(t("移除样例缓存", "Remove sample cache"), () => open("remove", "samples"), "trash"));
        }
        rows.push(button(t("移除可选模块缓存", "Remove optional modules"), () => open("remove", "optional"), "trash"));
        rows.push(link(t("第三方声明", "Third-party notices"), "./THIRD-PARTY-NOTICES.txt"),
            link("GPL-3.0-or-later", "./LICENSES/GPL-3.0-or-later.txt"),
            link(t("界面字体与授权", "Interface font license"), "./fonts/NOTICE.txt"));
        panel(title, rows);
    } catch (error) {
        if (!$("panel").open || !loading.isConnected) return;
        const message = error instanceof OfflineError ? error.message : storageIssue(error.name);
        panel(title, [el("p", t("未能准备离线文件。", "Offline preparation failed. ") + message),
            button(t("重试", "Retry"), () => open(job.action, job.group))]);
    } finally {
        if (pending === job) pending = undefined;
    }
}
