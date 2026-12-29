import { $, button, el, formatSize, icon, onPanelClose, panel, t } from "./ui.mjs";
import { installOptions } from "./install.mjs";
import { siteStorage } from "./site-storage.mjs";

let installing;
let pending;
let stopWatching;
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

class OfflineError extends Error {
    constructor(message, code) {
        super(message);
        // A deployment may have replaced a file required by the old manifest.
        // Integrity failures surface as TypeError. Older workers reported HTTP failures as Error.
        this.checkUpdate = ["TypeError", "NetworkError", "Error"].includes(code);
    }
}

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

function request(worker, action, group, currentUrls) {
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
            if (data.error) {
                const code = data.error.split(" ")[0];
                reject(new OfflineError(storageIssue(code), code));
            } else resolve(data);
        };
        try {
            worker.postMessage({ action, group, currentUrls }, [channel.port2]);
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

async function checkUpdate(service) {
    if (service.installing || !service.update) return;
    let timer;
    try {
        const deadline = new Promise((_, reject) => {
            timer = setTimeout(() => reject(timeoutError()), responseLimit);
        });
        await Promise.race([service.update(), deadline]);
    } catch (error) {
        // The script and the requested module can fail independently. Try the
        // registered version with its original integrity checks in that case.
        console.warn("Could not check for a player update", error.name);
    } finally {
        clearTimeout(timer);
    }
}

// Keep the channel name understood by earlier tabs, including during an update.
const downloadKey = (service) => "urg:remove:" + service.scope;

function downloadChannel(service) {
    if (!service.scope || !globalThis.BroadcastChannel) return;
    try {
        return new BroadcastChannel(downloadKey(service));
    } catch (error) {
        console.warn("Download notifications unavailable", error.name);
    }
}

// One removal can span two workers. A later download in another window must not
// finish between those two messages and then lose its files to the older removal.
async function removalBarrier(service, kind, remove) {
    let entered = false;
    try {
        const locks = service.scope && globalThis.navigator?.locks;
        if (locks) {
            return await locks.request(downloadKey(service) + ":" + kind, () => {
                entered = true;
                return remove?.();
            });
        }
    } catch (error) {
        if (entered) throw error;
        console.warn("Download coordination unavailable", error.name);
    }
    return remove?.();
}

export async function manageDownloads(service, action, group, failure) {
    const channel = action === "status" ? undefined : downloadChannel(service);
    const kind = group === "samples" ? "samples" : "optional";
    let cancelled;
    try {
        // The worker aborts requests it has already received. A tab can still
        // be waiting for an update check or installation before contacting it.
        if (channel && action === "remove") channel.postMessage(group);
        if (channel && action === "prepare") {
            channel.onmessage = ({ data }) => {
                if (data === kind) cancelled = new OfflineError(storageIssue("AbortError"));
            };
        }
        const send = (target, currentUrls) => {
            if (cancelled) throw cancelled;
            return request(target, action, group, currentUrls);
        };
        const apply = () => applyDownload(service, action, failure, send);
        if (action === "remove") return await removalBarrier(service, kind, apply);
        // Do not hold the lock during a transfer. A newer removal must still be able to cancel it.
        if (action === "prepare") await removalBarrier(service, kind);
        if (cancelled) throw cancelled;
        const result = await apply();
        if (cancelled) throw cancelled;
        return result;
    } finally {
        channel?.close();
    }
}

async function applyDownload(service, action, failure, send) {
    // Check the deployment only on an explicit download retry. Opening the
    // panel, inspecting a cache and removing files must work offline.
    if (action === "prepare" && failure?.checkUpdate) await checkUpdate(service);
    // Cancel active downloads immediately. Otherwise use the next revision because
    // the site may no longer serve the bytes expected by the old integrity checks.
    const target = action === "remove" ? service.active : await nextVersion(service);
    const result = await send(target);
    // Installation can start during a download or copy files before removal.
    // Apply the same choice to that revision before reporting its saved size.
    const next = await nextVersion(service);
    // The waiting worker can remove abandoned versions of files in both inventories.
    const { status } = next === target ? result : await send(next, result.urls);
    return { status, updating: next !== service.active };
}

function storageButton(back) {
    return button(t("站点存储", "Site storage"), () => {
        stopWatching?.();
        siteStorage(back);
    }, "sliders");
}

function link(name, url) {
    const anchor = el("a", name);
    anchor.href = url;
    anchor.target = "_blank";
    anchor.rel = "noopener";
    return anchor;
}

async function downloads(job) {
    const service = job.service = await register();
    const channel = job.channel = downloadChannel(service);
    // Listen before the first read. Another window may finish while we are
    // still checking a large cached file. Never trust another tab's inventory.
    if (channel) channel.onmessage = ({ data }) => {
        if (data !== "changed") return;
        job.changed = true;
        job.refresh?.();
    };
    try {
        return await manageDownloads(service, job.action, job.group, job.failure);
    } finally {
        // Even a failed download can leave some usable files behind.
        if (job.action !== "status") channel?.postMessage("changed");
    }
}

function watchDownloads(job, anchor, update) {
    const controller = new AbortController();
    const { signal } = controller;
    const current = () => !signal.aborted && $("panel").open && anchor.isConnected;
    const stop = stopWatching = () => {
        if (stopWatching === stop) stopWatching = undefined;
        controller.abort();
        job.channel?.close();
    };
    onPanelClose(stop, signal);
    let reading = false;
    job.refresh = async () => {
        if (!current()) return stop();
        if (reading) return;
        reading = true;
        try {
            while (job.changed && current()) {
                job.changed = false;
                const result = await manageDownloads(job.service, "status");
                if (!job.changed && current()) update(result);
            }
        } catch (error) {
            // Re-enter the normal status and recovery flow without repeating a download.
            console.warn("Could not refresh offline files", error.name);
            if (current()) await open();
        } finally {
            reading = false;
        }
    };
    job.service.addEventListener("updatefound", () => {
        job.changed = true;
        job.refresh();
    }, { signal });
    if (job.changed) job.refresh();
}

export async function open(action = "status", group, failure) {
    stopWatching?.();
    const title = t("离线使用", "Offline use");
    const loading = el("p", t("正在检查本机文件…", "Checking local files…"));
    loading.setAttribute("role", "status");
    panel(title, [loading]);
    // Closing the dialog leaves an explicit download running. A second opening
    // observes that same request without starting another transfer.
    const job = pending ??= { action, group, failure };
    job.loading = loading;
    try {
        const result = await (job.result ??= downloads(job));
        if (!$("panel").open || !loading.isConnected) return;
        const version = el("p", t(
            "新版已就绪。下方显示新版的下载状态。关闭本站所有标签页和应用窗口后再打开即可更新。移除下载对两个版本都生效。",
            "Showing downloads for the next version. Close all tabs and app windows for this site, then reopen it. " +
                "Removal affects both versions.",
        ));
        const rows = [version, el("p", t(
            "下载后可在此浏览器断网使用。完整应用含播放器、转换器和许可文件，样例单独下载。",
            "Keep this app in this browser. The full app includes both tools and licenses. Samples are separate.",
        ), "hint")];
        const controls = [];
        for (const [id, label] of [
            ["player", t("播放器", "Player")],
            ["converter", t("播放器与转换工具", "Player & converter")],
            ["complete", t("完整应用", "Full app")],
            ["samples", t("《Unary》两套谱包", "Both Unary samples")],
        ]) {
            const line = el("div", undefined, "row");
            const info = el("div");
            const size = el("p", undefined, "hint");
            info.append(el("strong", label), size);
            const save = button("", () => open("prepare", id));
            controls.push({ id, label, size, save });
            line.append(info, save);
            rows.push(line);
        }
        rows.push(installOptions(), storageButton(() => open()), el("p", t(
            "浏览器可能回收缓存。下面的操作保留收藏、最近记录和个人设置。",
            "The browser can evict cached files. Removing downloads keeps favorites, history and preferences.",
        ), "hint"));
        const samples = button(t("移除样例缓存", "Remove sample cache"), () => open("remove", "samples"), "trash");
        rows.push(samples);
        rows.push(button(t("移除可选模块缓存", "Remove optional modules"), () => open("remove", "optional"), "trash"));
        rows.push(link(t("第三方声明", "Third-party notices"), "./THIRD-PARTY-NOTICES.txt"),
            link("GPL-3.0-or-later", "./LICENSES/GPL-3.0-or-later.txt"),
            link(t("界面字体与授权", "Interface font license"), "./fonts/NOTICE.txt"));
        const update = ({ status, updating }) => {
            version.hidden = !updating;
            for (const { id, label, size, save } of controls) {
                const { saved, size: total } = status[id];
                const ready = saved === total;
                size.textContent = ready ? formatSize(total) : t("还需 ", "Remaining ") + formatSize(total - saved);
                if (save.disabled === ready && save.hasAttribute("aria-label")) continue;
                const text = ready ? t("已就绪", "Ready") : t("下载", "Download");
                if (ready && document.activeElement === save) $("close").focus({ preventScroll: true });
                save.textContent = text;
                if (ready) delete save.dataset.icon;
                else icon(save, "save");
                save.setAttribute("aria-label", text + " " + label);
                save.disabled = ready;
            }
            if (!status.samples.saved && document.activeElement === samples) $("close").focus({ preventScroll: true });
            samples.hidden = !status.samples.saved;
        };
        update(result);
        panel(title, rows);
        watchDownloads(job, version, update);
    } catch (error) {
        if (!$("panel").open || !loading.isConnected) return;
        const check = job.action === "prepare" && error.checkUpdate;
        const message = check
            ? t("请确认已联网。站点文件可能已有更新。", "Check your connection. Files on the site may have changed.")
            : error instanceof OfflineError ? error.message : storageIssue(error.name);
        const rows = [el("p", t("未能准备离线文件。", "Offline preparation failed. ") + message)];
        if (check) rows.push(el("p", t(
            "重试下载时会先检查新版。当前窗口可以继续使用。",
            "Retry will check for an update first. You can keep using this window.",
        ), "hint"));
        const retry = button(t("重试", "Retry"), () => open(job.action, job.group, error));
        const showFailure = () => {
            // Installation is independent of the download. Recheck the offer
            // on return from storage in case the app has been installed.
            const controls = [retry];
            if (window.isSecureContext) controls.push(installOptions());
            panel(title, [...rows, ...controls, storageButton(showFailure)]);
        };
        showFailure();
    } finally {
        if (job.loading === loading) {
            pending = undefined;
            if (!job.refresh) job.channel?.close();
        }
    }
}
