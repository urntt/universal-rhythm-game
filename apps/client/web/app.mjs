import { journal, logEvent } from "./journal.mjs";
import { backups } from "./backups.mjs";
import { cancelSelection, localChart, selectChart, trackPicker } from "./client.mjs";
import { installHints } from "./hints.mjs";
import { watchInstallation } from "./install.mjs";
import { example, Library } from "./library.mjs";
import * as offline from "./offline.mjs";
import { Player } from "./player.mjs";
import { appearance, loadPreferences, panels, playbackControls } from "./settings.mjs";
import { bindRingLayout } from "./ring-layout.mjs";
import { $, act, bindNotices, button, el, icon, notice, report, t, tip } from "./ui.mjs";

window.addEventListener("error", (event) => {
    if (event.target === window) journal.fault("script", event);
});
window.addEventListener("unhandledrejection", (event) => journal.fault("rejection", event));
journal.onNotice = () => notice(t(
    "上次会话有未处理的错误，可在设置 → 日志与诊断查看。",
    "A previous session had an uncaught error. See Settings → Logs & diagnostics.",
), 7200);
logEvent("started");
bindRingLayout($("stage"));
bindNotices();
watchInstallation();
const prefs = await loadPreferences();
for (const node of document.querySelectorAll("[data-icon]")) icon(node, node.dataset.icon);
appearance(prefs);
tip($("open"), t("打开文件", "Open file"));

const player = new Player(prefs);
installHints(player);
const library = new Library();
const pages = ["player", "library", "convert"];
let active;
let navigation = 0;
let converter;
let opening;
let picker;
let sampleEntry;

player.preferred = (record, source) => library.preferred(record, source);
player.resumePosition = () => library.resume(player);
player.oncheckpoint = (at) => library.checkpoint(player, at);
player.setOverride = (key, value, session) => library.setOverride(player, key, value, session);
player.onopen = async () => {
    try {
        await library.opened(player);
    } catch (error) {
        report(error);
    }
};

function open(input, id, at, { link, field, trigger } = {}) {
    const from = location.hash;
    return selectChart(input, async (source, signal) => {
        // Wait for an earlier preview to release its controls, including after a cancelled worker read.
        if (opening) await Promise.allSettled([opening]);
        if (signal.aborted || location.hash !== from) return;
        $("open").disabled = true;
        const loading = player.open(source, link ? source.id : id, at, field, signal);
        opening = loading;
        try {
            await loading;
            if (signal.aborted || location.hash !== from) return;
            if (active === "convert") converter?.rememberPreview(source, trigger);
            if (link) {
                // Only Back to this entry can reuse the still-loaded song. A fresh link starts at the chart start.
                const visit = performance.now();
                history.replaceState({ ...history.state, visit }, "", from);
                sampleEntry = { visit, hash: from, source };
            } else {
                sampleEntry = undefined;
            }
            // Preserve Back without a native hash jump blurring the library selection.
            if (!link && from !== "#player") history.pushState(null, "", "#player");
            await show("player", Boolean(link), trigger);
            if (!signal.aborted && active === "player") $("stage").focus({ preventScroll: true });
        } finally {
            if (opening === loading) {
                $("open").disabled = false;
                opening = undefined;
            }
        }
    });
}

async function show(page, keepLink = false, trigger) {
    const from = location.hash;
    if (!pages.includes(page)) page = "library";
    if (page === "player" && !player.info) page = "library";
    const request = ++navigation;
    const preview = $("player");
    // Pause silences the decoder immediately, but the worker may still be drawing.
    // Do not enqueue another Play from the departing view while waiting for its reply.
    preview.inert = page !== "player";
    if (page !== "player") {
        try {
            await player.suspend();
            if (request !== navigation || location.hash !== from) return;
            if (preview.classList.contains("expanded")) await fullscreen();
        } finally {
            if (request === navigation) preview.inert = false;
        }
    }
    if (request !== navigation || location.hash !== from) return;
    if (active === "library" && page !== "library") library.rememberPosition(trigger);
    active = page;
    for (const name of pages) {
        $(name).hidden = name !== page;
        const tab = document.querySelector(`nav a[href="#${name}"]`);
        if (name === page) tab.setAttribute("aria-current", "page");
        else tab.removeAttribute("aria-current");
    }
    if (page !== "player") {
        const name = page === "convert" ? t("谱面转换", "Convert") : t("曲库", "Library");
        document.title = name + " · URG";
    }
    // Restoring the old scroll offset after our card alignment can move a
    // reordered library by a whole row. Keep native restoration on the other pages.
    history.scrollRestoration = page === "library" ? "manual" : "auto";
    if (page === "library") library.render(open);
    if (page === "player") {
        player.details();
        player.controls();
    }
    if (page === "convert") {
        try {
            converter ??= await import("./convert.mjs");
        } catch {
            const note = el("p", t(
                "尚未载入转换模块。联网后在设置中下载播放器与转换工具，再刷新此页。",
                "Converter unavailable. Reconnect, download Player & converter in Settings, then reload this page.",
            ));
            note.setAttribute("role", "alert");
            $("convert").replaceChildren(el("h1", t("谱面转换", "Convert")), note,
                button(t("离线使用", "Offline use"), () => offline.open(), "save", "secondary"));
        }
        if (active !== page || location.hash !== from) return;
        converter?.render(player, open);
    }
    if (!keepLink && location.hash !== "#" + page) history.replaceState(null, "", "#" + page);
    tip($("open"), t("打开文件", "Open file"));
}

function pick(target = active) {
    picker = { target, current: trackPicker() };
    $("files").click();
}

function choose(files, target = active) {
    const read = () => localChart(files);
    if (target !== "convert") return open(read);
    if (!converter) throw Error(t("请先载入转换模块", "Load the converter first."));
    return converter.load(read);
}

function reflectFullscreen(yes) {
    const focusPreview = yes && $("top").contains(document.activeElement);
    // Both fullscreen modes cover the header without removing it from the DOM.
    $("top").inert = yes;
    $("player").classList.toggle("expanded", yes);
    if (focusPreview) $("stage").focus({ preventScroll: true });
    icon($("fullscreen"), yes ? "reduce" : "expand");
    tip($("fullscreen"), yes ? t("退出全屏", "Exit fullscreen") : t("全屏 F", "Fullscreen F"));
    player.invalidate();
}

async function fullscreen() {
    if (document.fullscreenElement) return document.exitFullscreen();
    if ($("player").classList.contains("expanded")) return reflectFullscreen(false);
    reflectFullscreen(true);
    if (document.fullscreenEnabled) {
        try {
            await document.documentElement.requestFullscreen();
        } catch {
            notice(t("使用窗口内全屏，按 Esc 退出", "Using windowed fullscreen. Press Esc to exit."));
        }
    }
}

const refresh = () => show(active);
panels(player, library, () => refresh().catch(report), () => offline.open(), () => backups(player, library, refresh));
playbackControls(player, library);
$("open").onclick = () => pick();
$("files").oncancel = () => { picker = undefined; };
$("files").onchange = act(async () => {
    const files = [...$("files").files];
    $("files").value = "";
    const destination = picker;
    picker = undefined;
    if (destination && !destination.current()) return;
    if (files.length) await choose(files, destination?.target);
});
$("fullscreen").onclick = act(fullscreen);
document.onfullscreenchange = () => reflectFullscreen(Boolean(document.fullscreenElement));
document.addEventListener("keydown", (event) => {
    if ($("panel").open || event.defaultPrevented || event.isComposing || event.altKey) return;
    const modifier = event.ctrlKey || event.metaKey;
    const key = event.key.toLowerCase();
    if (modifier && key === "f" && active === "library") {
        event.preventDefault();
        const search = $("librarySearch");
        search.select();
        // Selecting text may leave the input offscreen. Leave room for the header
        // to change height when the keyboard reduces the viewport.
        const box = search.getBoundingClientRect();
        if (box.top < 0 || box.bottom > innerHeight) search.scrollIntoView({ block: "center" });
    } else if (modifier && key === "d" && active === "player") {
        event.preventDefault();
        if (!event.repeat) library.favorite(player).catch(report);
    } else if (modifier && key === "o") {
        event.preventDefault();
        if (!event.repeat) pick();
    } else if (event.key === "Escape" && !document.fullscreenElement) {
        reflectFullscreen(false);
    }
});
document.addEventListener("visibilitychange", () => {
    if (document.hidden) player.suspend().catch(report);
    if (!document.hidden) player.invalidate();
});
window.addEventListener("pagehide", () => player.suspend().catch(report));
document.querySelector('a[href="#player"][data-icon]').addEventListener("click", (event) => {
    if (!player.info) {
        event.preventDefault();
        pick("player");
    }
});
document.ondragover = (event) => {
    event.preventDefault();
    if (!$("panel").open && event.dataTransfer.types.includes("Files")) $("drop").hidden = false;
};
document.ondragleave = (event) => {
    if (!event.relatedTarget) $("drop").hidden = true;
};
document.ondrop = act(async (event) => {
    event.preventDefault();
    $("drop").hidden = true;
    if (!$("panel").open && event.dataTransfer.files.length) await choose(event.dataTransfer.files);
});

async function navigate() {
    cancelSelection();
    const hash = location.hash;
    if (!["#unary-adx", "#unary-pez"].includes(hash)) return show(hash.slice(1));
    if (sampleEntry?.hash === hash && sampleEntry.visit === history.state?.visit
        && sampleEntry.source === player.source) {
        return show("player", true);
    }
    // Keep the sample link for reload and Back, including on an already open page.
    const format = hash.slice(-3);
    try {
        await open((signal) => example(format, signal), undefined, undefined, { link: true });
    } catch (error) {
        if (location.hash !== hash) return;
        report(error);
        await show("library");
    }
}

void offline.start();
await library.load();
$("startup").remove();
$("top").hidden = false;
window.addEventListener("hashchange", act(navigate));
await navigate();
