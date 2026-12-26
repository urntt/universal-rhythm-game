import { journal, logEvent } from "./journal.mjs";
import { backups } from "./backups.mjs";
import { localFiles } from "./client.mjs";
import { watchInstallation } from "./install.mjs";
import { example, Library } from "./library.mjs";
import * as offline from "./offline.mjs";
import { Player } from "./player.mjs";
import { appearance, loadPreferences, panels, playbackControls } from "./settings.mjs";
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
bindNotices();
watchInstallation();
const prefs = await loadPreferences();
for (const node of document.querySelectorAll("[data-icon]")) icon(node, node.dataset.icon);
appearance(prefs);
tip($("open"), t("打开文件", "Open file"));

const player = new Player(prefs);
const library = new Library();
const pages = ["player", "library", "convert"];
let active;
let converter;
let opening;
let sampleRequest;

player.preferred = (record, source) => library.preferred(record, source);
player.onopen = async () => {
    try {
        await library.opened(player);
    } catch (error) {
        report(error);
    }
};

async function open(source, id, at, { link, field, trigger } = {}) {
    if (opening) return;
    if (!link) sampleRequest?.abort();
    const from = location.hash;
    $("open").disabled = true;
    try {
        opening = player.open(source, id, at, field);
        await opening;
        if (link?.aborted || location.hash !== from) return;
        if (active === "convert") converter?.rememberPreview(source, trigger);
        // A native hash jump blurs the library selection before show() can save
        // it and dispatches a second navigation. Keep Back without moving focus.
        if (!link && from !== "#player") history.pushState(null, "", "#player");
        await show("player", Boolean(link), trigger);
        $("stage").focus({ preventScroll: true });
    } finally {
        $("open").disabled = false;
        opening = undefined;
    }
}

async function show(page, keepLink = false, trigger) {
    const from = location.hash;
    if (!pages.includes(page)) page = "library";
    if (page === "player" && !player.info) page = "library";
    if (active === "library" && page !== "library") library.rememberPosition(trigger);
    if (page !== "player") await player.suspend();
    if (page !== "player" && $("player").classList.contains("expanded")) await fullscreen();
    if (location.hash !== from) return;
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

async function choose(files) {
    const selected = await localFiles(files);
    const source = { name: selected[0].name, files: selected };
    if (active === "convert") {
        if (!converter) throw Error(t("请先载入转换模块", "Load the converter first."));
        await converter.load(source);
    } else {
        const chart = selected[0].name;
        source.names = [chart, ...[...files].map((file) => file.name).filter((name) => name !== chart)];
        await open(source);
    }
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
$("open").onclick = () => $("files").click();
$("files").onchange = act(async () => {
    const files = [...$("files").files];
    $("files").value = "";
    if (files.length) await choose(files);
});
$("fullscreen").onclick = act(fullscreen);
document.onfullscreenchange = () => reflectFullscreen(Boolean(document.fullscreenElement));
document.addEventListener("keydown", (event) => {
    if ($("panel").open || event.defaultPrevented || event.isComposing || event.altKey) return;
    const modifier = event.ctrlKey || event.metaKey;
    const key = event.key.toLowerCase();
    if (modifier && key === "f" && active === "library") {
        event.preventDefault();
        $("librarySearch").select();
    } else if (modifier && key === "d" && active === "player") {
        event.preventDefault();
        if (!event.repeat) library.favorite(player).catch(report);
    } else if (modifier && key === "o") {
        event.preventDefault();
        if (!event.repeat) $("files").click();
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
        $("files").click();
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
    sampleRequest?.abort();
    const hash = location.hash;
    if (!["#unary-adx", "#unary-pez"].includes(hash)) return show(hash.slice(1));
    // A sample link must work on an already open page. Preserve the link for reload and
    // Back instead of pushing another #player entry each time the browser revisits it.
    const request = new AbortController();
    sampleRequest = request;
    const current = () => !request.signal.aborted && location.hash === hash;
    try {
        const source = await example(hash.slice(-3), request.signal);
        // The previous caller reports its own error. Wait for it to release the preview worker.
        if (opening) await Promise.allSettled([opening]);
        const at = source.format === "adx" ? 68.25 : undefined;
        if (current()) await open(source, source.id, at, { link: request.signal });
    } catch (error) {
        if (!current()) return;
        report(error);
        await show("library");
    } finally {
        if (sampleRequest === request) sampleRequest = undefined;
    }
}

void offline.start();
await library.load();
$("startup").remove();
$("top").hidden = false;
window.addEventListener("hashchange", act(navigate));
await navigate();
