import { logEvent } from "./journal.mjs";

const icons = {
    disc: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0 M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M6 11a6 6 0 0 1 5-5",
    library: "M3 4v16 M7 4v16 M12 5v15 M16 4l5 15",
    convert: "M3 8h17l-4-4 M21 16H4l4 4",
    // A cog, as the desktop player draws it (D823).
    settings: "M19 12a7 7 0 1 1-14 0 7 7 0 1 1 14 0 M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M12 2v3 M12 19v3 M2 12h3 "
        + "M19 12h3 M4.9 4.9l2.1 2.1 M17 17l2.1 2.1 M4.9 19.1l2.1-2.1 M17 7l2.1-2.1",
    folder: "M3 18V6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v2 M3 19l2-8h17l-2 8z",
    heart: "M12 21l-8-8C-2 6 7 0 12 7c5-7 14-1 8 6z",
    fall: "M4 19h16 M5 4h5 M14 9h5 M7 12v3 M5 14l2 2 2-2 M16 3v2",
    pulse: "M1 12h5l3-8 3 16 4-13 2 5h5",
    expand: "M3 9V4h6 M15 4h6v5 M21 15v5h-6 M9 20H3v-5",
    reduce: "M9 3v6H3 M15 3v6h6 M21 15h-6v6 M3 15h6v6",
    speed: "M3 18a10 10 0 1 1 18 0H3z M12 14l4-5 M6 13h1 M12 7v1 M17 13h1",
    scroll: "M6 4l6 6 6-6 M6 12l6 6 6-6",
    loop: "M3 10V8a2 2 0 0 1 2-2h14l-3-3 M21 14v2a2 2 0 0 1-2 2H5l3 3 M19 6l-3 3 M5 18l3-3",
    mark: "M6 3h12v18l-6-4-6 4z",
    // To the start, and a step either way, as on the desktop player (D823).
    start: "M5 5v14 M18 5l-8 7 8 7",
    back: "M15 5l-7 7 7 7",
    reset: "M4 4v6h6 M4 10a8.5 8.5 0 1 1 1.1 7",
    next: "M9 5l7 7-7 7",
    play: "M7 4l13 8-13 8z",
    pause: "M6 5h4v14H6z M14 5h4v14h-4z",
    volume: "M3 9h4l5-5v16l-5-5H3z M16 9a4 4 0 0 1 0 6 M19 6a8 8 0 0 1 0 12",
    muted: "M3 9h4l5-5v16l-5-5H3z M16 9l6 6 M22 9l-6 6",
    sliders: "M5 3v9 M5 16v5 M3 12h4v4H3z M12 3v3 M12 10v11 M10 6h4v4h-4z M19 3v12 M19 19v2 M17 15h4v4h-4z",
    zoom: "M18 10a8 8 0 1 1-16 0 8 8 0 1 1 16 0 M16 16l6 6 M6 10h8 M10 6v8",
    keys: "M2 5h20v14H2z M6 9h.2 M10 9h.2 M14 9h.2 M18 9h.2 M6 12h.2 M10 12h.2 M14 12h.2 M18 12h.2 M8 15h8",
    close: "M5 5l14 14M5 19L19 5",
    plus: "M12 4v16 M4 12h16",
    trash: "M3 6h18 M9 6V3h6v3 M6 6l1 15h10l1-15 M10 10v7 M14 10v7",
    save: "M12 3v12 M7 10l5 5 5-5 M4 15v5h16v-5",
};

export const $ = (id) => document.getElementById(id);
// A tap can leave :focus-visible set, and a key press after a tap can leave it
// unset. Keyboard and assistive activations have no pointer click count.
export const keyboardTrigger = (event) => event.detail === 0 ? event.currentTarget : undefined;
export const clock = () => performance.now() / 1000;
// Longer waits wrap to a near-zero timeout. Callers recheck their monotonic deadline.
export const timerDelay = (seconds) => Math.min(0x7fffffff, Math.ceil(seconds * 1000));
export const t = (zh, en) => document.documentElement.lang === "en" ? en : zh;

export function el(tag, text, className) {
    const node = document.createElement(tag);
    if (text !== undefined) node.textContent = text;
    if (className) node.className = className;
    return node;
}

// For plain text readouts only. Preserve the text node and leave unchanged live regions alone.
export function updateText(node, value) {
    const text = String(value);
    if (node.firstChild) {
        if (node.firstChild.data !== text) node.firstChild.data = text;
    } else if (text) {
        node.textContent = text;
    }
}

export function icon(node, name) {
    if (!icons[name]) throw Error("Unknown icon");
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    const path = document.createElementNS(ns, "path");
    path.setAttribute("d", icons[name]);
    svg.append(path);
    node.querySelector(":scope > svg")?.remove();
    node.prepend(svg);
    node.dataset.icon = name;
}

export function tip(node, text) {
    if (node.getAttribute("aria-label") !== text) node.setAttribute("aria-label", text);
}

export function translate(lang) {
    document.documentElement.lang = lang;
    for (const node of document.querySelectorAll("[data-en]")) {
        node.dataset.zh ??= node.textContent;
        node.textContent = t(node.dataset.zh, node.dataset.en);
    }
    for (const node of document.querySelectorAll("[data-tip]")) tip(node, t(...node.dataset.tip.split("|")));
}

export function formatSize(bytes) {
    if (bytes < 1024) return bytes + " B";
    if (bytes < 1024 ** 2) return (bytes / 1024).toFixed(1) + " KiB";
    if (bytes < 1024 ** 3) return (bytes / 1024 ** 2).toFixed(2) + " MiB";
    return (bytes / 1024 ** 3).toFixed(2) + " GiB";
}

export function format(seconds, fraction = false) {
    const ticks = Math.round(Math.abs(seconds) * 100);
    const min = Math.floor(ticks / 6000);
    const sec = String(Math.floor(ticks / 100) % 60).padStart(2, "0");
    const sub = fraction ? "." + String(ticks % 100).padStart(2, "0") : "";
    return (seconds < 0 ? "−" : "") + min + ":" + sec + sub;
}

// Leave both the transport and the controls inside the preview available
// while a message is visible, including during rotation and browser zoom.
function noticeArea(stage) {
    const rect = stage.getBoundingClientRect();
    if (!rect.height) {
        const focus = document.activeElement;
        if (!focus || focus === document.body) return new DOMRect(0, 0, innerWidth, innerHeight);
        const { top, bottom } = focus.getBoundingClientRect();
        return top > innerHeight - bottom
            ? new DOMRect(0, 0, innerWidth, Math.min(innerHeight, top))
            : new DOMRect(0, Math.max(0, bottom), innerWidth, innerHeight - Math.max(0, bottom));
    }
    let { top, bottom, left } = rect;
    const right = $("fullscreen").getBoundingClientRect().left;
    const middle = rect.top + rect.height / 2;
    for (const control of stage.querySelectorAll("button, select")) {
        const box = control.getBoundingClientRect();
        if (!box.width) continue;
        if (box.top < middle) top = Math.max(top, box.bottom);
        else bottom = Math.min(bottom, box.top);
        if (box.left < right) left = Math.max(left, box.right);
    }
    // Short screens move the difficulty and view buttons into a side rail.
    if (bottom - top < 96 && right - left >= 96) return new DOMRect(left, rect.top, right - left, rect.height);
    return new DOMRect(rect.left, top, rect.width, bottom - top);
}

// The notice stays in the original live region. Keep the detailed message for screen readers
// and use only the existing title and cover space for the visual summary.
function trackNotice(node, stage, summary) {
    if (!summary) return false;
    const area = stage.getBoundingClientRect();
    if (!area.height) return false;
    const now = stage.querySelector(".now").getBoundingClientRect();
    const favorite = $("favorite").getBoundingClientRect();
    // Hiding the HUD also hides the title. Its space above the difficulty is still free.
    const left = now.width ? now.left : $("chart").getBoundingClientRect().left;
    const top = now.height ? now.top : area.top + 3;
    const height = now.height || 36;
    const game = $("graphics").getBoundingClientRect();
    const side = Math.min(game.width, game.height);
    const inset = game.left + (game.width - side) / 2 - left - 4;
    const available = now.width ? favorite.left - left - 3 : 136;
    const above = top + height <= game.top + (game.height - side) / 2;
    // Long titles can reach the playfield. Leave just enough room in the corner of a square stage.
    const width = Math.min(available, above ? 200 : Math.max(66, inset));
    if (width < 62 || height < 36 || top + height > area.bottom) return false;
    if (!node.firstElementChild) {
        const detail = el("span", node.textContent, "notice-detail");
        const label = el("span", summary, "notice-label");
        label.setAttribute("aria-hidden", "true");
        node.replaceChildren(detail, label);
    }
    const rows = summary.split("\n").length;
    const font = Math.min(14, (width - 3) / 6.25, (height - 4) / (rows * 1.14));
    node.classList.add("track-notice");
    Object.assign(node.style, {
        left: left + "px", top: top + "px", width: width + "px", height: height + "px",
        fontSize: font + "px", maxWidth: "none", maxHeight: "none",
    });
    // Font metrics vary across platforms. Fit the widest localized line without wrapping a fourth row.
    if (node.scrollWidth > node.clientWidth) node.style.fontSize = font * (width - 2) / node.scrollWidth + "px";
    return true;
}

export function bindNotices() {
    const node = $("notice");
    const stage = $("stage");
    const dialog = $("panel");
    const place = () => {
        if (node.hidden || node.parentElement === dialog) return;
        if (trackNotice(node, stage, currentNotice?.summary)) return;
        if (node.classList.contains("track-notice")) {
            node.classList.remove("track-notice");
            node.removeAttribute("style");
        }
        const box = noticeArea(stage);
        node.style.left = box.left + box.width / 2 + "px";
        node.style.top = box.bottom - 8 + "px";
        node.style.maxWidth = Math.min(innerWidth * 0.9, box.width - 16) + "px";
        node.style.maxHeight = Math.max(36, Math.min(innerHeight / 2, box.height) - 16) + "px";
    };
    // Observe only the inputs of the layout. Watching the message resize in
    // response to its own width limit would cause a ResizeObserver loop.
    const observer = new ResizeObserver(place);
    observer.observe(stage);
    observer.observe(stage.querySelector(".now"));
    observer.observe($("graphics"));
    for (const control of stage.querySelectorAll("button, select")) observer.observe(control);
    const restore = () => {
        if (node.parentElement === dialog) dialog.after(node);
        place();
    };
    const show = () => {
        if (node.hidden) return;
        if (!dialog.open) return restore();
        // showModal makes the rest of the document inert, including live regions. Give the
        // message its own row inside the dialog and return it to the player on close.
        if (node.parentElement !== dialog) {
            node.classList.remove("track-notice");
            node.removeAttribute("style");
            dialog.append(node);
            onPanelClose(restore);
        }
        const active = document.activeElement;
        if ($("panelContent").contains(active)) active.scrollIntoView({ block: "nearest" });
    };
    new MutationObserver(show).observe(node, { childList: true, attributeFilter: ["hidden"] });
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place);
    document.addEventListener("focusin", place);
    node.onmousedown = (event) => event.preventDefault();
}

let currentNotice;
export function notice(text, duration = 4200, summary) {
    clearTimeout(currentNotice?.timer);
    const node = $("notice");
    node.textContent = text;
    node.hidden = false;
    // A superseded operation may retire its own message without hiding a newer one.
    const dismiss = () => {
        if (currentNotice !== token) return;
        clearTimeout(token.timer);
        node.hidden = true;
        currentNotice = undefined;
    };
    // A retry can resolve one part of a warning. Keep the deadline and never replace a newer message.
    dismiss.update = (text, summary) => {
        if (currentNotice !== token) return;
        token.summary = summary;
        if (text) node.textContent = text;
        else dismiss();
    };
    const token = { summary, timer: setTimeout(dismiss, duration) };
    currentNotice = token;
    node.onclick = dismiss;
    return dismiss;
}

export function report(error) {
    logEvent("actionFailed");
    return notice(t("操作未完成。", "Could not complete this action. ") + error.message, 7200);
}

export const act = (task) => async (...args) => {
    try {
        return await task(...args);
    } catch (error) {
        report(error);
    }
};

// The same native dialog hosts several pages. close() removes the open state
// synchronously, but its event can arrive after a different dialog has opened.
let panelSession;
let panelPage;

// Closing and reopening the dialog, or navigating within it, retires the previous page.
// Capture a visit before awaiting work. Its completion may update data but must not steal focus.
export function panelVisit() {
    const page = panelPage;
    return () => page === panelPage && $("panel").open;
}

function finishPanel() {
    const session = panelSession;
    panelSession = undefined;
    session?.abort();
}

export function onPanelClose(cleanup, signal) {
    if (!panelSession) {
        const dialog = $("panel");
        panelSession = new AbortController();
        dialog.addEventListener("close", () => {
            if (!dialog.open) finishPanel();
        }, { signal: panelSession.signal });
    }
    panelSession.signal.addEventListener("abort", cleanup, { once: true, signal });
}

// The narrowest chart worth drawing beside a panel on the right (D829).
const MIN_BESIDE_PANEL = 220;
const PANEL_GAP = 12;

// While a panel is open on the right, the chart moves left of it, smaller if it has to, and the HUD stays (D829).
function besidePanel() {
    const dialog = $("panel");
    const stage = $("stage");
    if (!stage?.style || !dialog?.getBoundingClientRect) return;
    const open = dialog.open && dialog.classList.contains("side");
    const below = globalThis.matchMedia?.("(max-width: 600px), (orientation: portrait)").matches;
    const box = stage.getBoundingClientRect();
    const panel = dialog.getBoundingClientRect();
    const bottom = open && below ? box.bottom - panel.top + PANEL_GAP : 0;
    if (bottom > 0) stage.style.setProperty("--panel-bottom", `${Math.ceil(bottom)}px`);
    else stage.style.removeProperty("--panel-bottom");
    const room = open && !below ? box.right - panel.left + PANEL_GAP : 0;
    const keep = stage.clientWidth - room >= MIN_BESIDE_PANEL;
    if (room > 0 && keep) stage.style.setProperty("--panel", `${Math.round(room)}px`);
    else stage.style.removeProperty("--panel");
}
let watchingPanel = false;

// `side` opens it on the right, where the player's own panels go so the chart stays in view (D829).
// The jump list lives outside the scrolling region. Move keyboard focus with the viewport so the next Tab
// reaches the chosen section, even if the last section is too short to align with the top of the panel.
function sectionMenu(content, sections) {
    const menu = $("panelSections");
    menu.hidden = !sections.length;
    menu.onchange = null;
    menu.replaceChildren();
    if (menu.hidden) return;
    tip(menu, t("跳到分组", "Jump to section"));
    const prompt = new Option(t("跳到", "Jump to"), "");
    prompt.disabled = true;
    menu.add(prompt);
    for (const { id, heading } of sections) menu.add(new Option(heading.textContent, id));
    menu.selectedIndex = 0;
    menu.onchange = () => {
        const target = sections.find(({ id }) => id === menu.value)?.heading;
        menu.selectedIndex = 0;
        if (!target) return;
        target.focus({ preventScroll: true });
        const top = target.getBoundingClientRect().top - content.getBoundingClientRect().top;
        const reduced = document.documentElement.classList.contains("reduce-motion") ||
            matchMedia("(prefers-reduced-motion: reduce)").matches;
        content.scrollBy({ top: top - 10, behavior: reduced ? "instant" : "smooth" });
    };
}

export function panel(title, children, side = false, sections = []) {
    const dialog = $("panel");
    if (!dialog.open) finishPanel();
    panelPage = Symbol();
    dialog.classList.toggle("side", side);
    if (!watchingPanel && dialog.addEventListener) {
        watchingPanel = true;
        dialog.addEventListener("close", besidePanel);
        globalThis.addEventListener?.("resize", besidePanel);
        if (globalThis.ResizeObserver) {
            const size = new ResizeObserver(besidePanel);
            size.observe(dialog);
            size.observe($("stage"));
        }
    }
    const content = $("panelContent");
    const entering = !dialog.open || $("panelTitle").textContent !== title;
    $("panelTitle").textContent = title;
    sectionMenu(content, sections);
    content.replaceChildren(...children);
    dialog.setAttribute("aria-labelledby", "panelTitle");
    if (!dialog.open) dialog.showModal();
    else if (!dialog.contains(document.activeElement)) $("close").focus({ preventScroll: true });
    besidePanel();
    if (entering) content.scrollTop = 0;
}

export function row(title, control) {
    const label = el("label", undefined, "row");
    label.append(el("span", title), control);
    return label;
}

export function button(text, task, name = "", style = "") {
    const node = el("button", text, style);
    if (name) icon(node, name);
    node.onclick = act(task);
    return node;
}

// An on/off setting shows as a switch, as on the desktop (D803). It stays a checkbox for forms and screen readers.
export function toggle(title, checked, change, help) {
    const input = el("input");
    input.type = "checkbox";
    input.className = "switch";
    input.setAttribute("role", "switch");
    input.checked = checked;
    input.onchange = act(() => change(input.checked));
    const line = row(title, input);
    if (help) line.dataset.help = help;
    return line;
}

function sliderReading(value, unit) {
    if (typeof unit === "function") return unit(value);
    if (unit === " ms") {
        const name = t("毫秒", Math.abs(value) === 1 ? "millisecond" : "milliseconds");
        return [value + unit, value + " " + name];
    }
    // Desktop backups store percentages converted from single-precision gains.
    const percent = Number(value.toFixed(2));
    if (value > 0 && percent === 0) return ["<0.01%", t("低于 0.01%", "Less than 0.01%")];
    return [percent + unit];
}

export function slider(title, value, change, min = 0, max = 100, unit = "%") {
    return sliderEditor(title, value, change, min, max, unit).root;
}

// A scope change refreshes both the thumb and its readout without writing another change.
export function sliderEditor(title, value, change, min = 0, max = 100, unit = "%") {
    const input = el("input");
    input.type = "range";
    input.min = min;
    input.max = max;
    // A restored percentage can be fractional. Keep it intact until the user moves the slider.
    if (!Number.isInteger(value)) input.step = "any";
    input.value = value;
    const out = el("span", undefined, "range-value");
    out.setAttribute("aria-hidden", "true");
    const label = row(title, input);
    label.append(out);
    const show = () => {
        const [text, reading = text] = sliderReading(input.valueAsNumber, unit);
        input.setAttribute("aria-valuetext", reading);
        updateText(out, text);
    };
    show();
    input.oninput = () => {
        if (input.step === "any") {
            const next = Math.round(input.valueAsNumber);
            input.step = "1";
            input.valueAsNumber = next;
        }
        show();
        change(input.valueAsNumber);
    };
    return {
        root: label,
        update(next) {
            input.step = Number.isInteger(next) ? "1" : "any";
            input.valueAsNumber = next;
            show();
        },
    };
}

export function choice(title, choices, value, change) {
    const select = el("select");
    for (const [key, text] of choices) select.add(new Option(text, key));
    select.value = value;
    select.onchange = act(() => change(select.value));
    return row(title, select);
}

export function download(name, bytes, type = "application/octet-stream") {
    const file = bytes instanceof Blob && bytes.type === type ? bytes : new Blob([bytes], { type });
    const url = URL.createObjectURL(file);
    const link = el("a");
    link.href = url;
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 30000);
}
