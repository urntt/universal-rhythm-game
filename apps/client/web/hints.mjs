// The same explanations work with or without a pointing device. Hints never consume a tap.
import { $, t } from "./ui.mjs";

const MOUSE_DELAY = 420;
const KEY_DELAY = 320;
const GAP = 8;

function describe(control, player) {
    const label = control.getAttribute("aria-label");
    if (control.dataset.help) return control.dataset.help;
    switch (control.id) {
        case "play":
            if (control.dataset.confirm) return "";
            if (player.state?.playing && player.prefs.doublePause) {
                return t("双击暂停 · 空格", "Double-tap to pause · Space");
            }
            return player.state?.playing ? t("暂停 · 空格", "Pause · Space") : t("播放 · 空格", "Play · Space");
        case "settings":
            return !$("player").hidden ? t("设置 · 进入后暂停", "Settings · Pauses playback") : label;
        case "audio": return t("音量和同步 · M", "Mixer & sync · M");
        case "chart": return t("选择难度 · D", "Difficulty · D");
        case "close": return t("关闭 · Esc", "Close · Esc");
        case "unit": return t("步进单位 · U", "Step size · U");
        case "ring":
        case "lines": return label + t(" · V 切换，保留进度", " · V to switch at this position");
        case "mapped": return t("查看近似和丢失的内容，原谱不变", "Review approximations and losses. The original is unchanged.");
        case "loop": return t("依次设置 A、B 和关闭循环 · L", "Set A, set B, clear loop · L");
        case "marks": return t("切换书签 · B，下一书签 · Shift+B", "Toggle bookmark · B. Next · Shift+B");
        case "speedChip": {
            const key = player.info?.field === "ring" ? "ringSpeed" : "scroll";
            const scope = Object.hasOwn(player.viewOverrides ?? {}, key)
                ? $("chart").selectedOptions[0]?.textContent ?? t("仅此谱面", "This chart")
                : t("跟随全局", "Global");
            return t("音符流速 · S", "Note speed · S") + " · " + scope + "  " +
                t("不改变音乐倍速", "Music speed stays the same.");
        }
        default: return label;
    }
}

export function installHints(player) {
    const hint = document.createElement("div");
    hint.id = "controlHint";
    hint.setAttribute("role", "tooltip");
    let timer;
    let target;
    let anchor;
    let keyboard = false;
    const hide = () => {
        clearTimeout(timer);
        if (anchor && hint.isConnected) {
            const old = anchor.getAttribute("aria-describedby")?.split(/\s+/).filter(id => id !== hint.id);
            if (old?.length) anchor.setAttribute("aria-describedby", old.join(" "));
            else anchor.removeAttribute("aria-describedby");
        }
        hint.remove();
        target = anchor = undefined;
    };
    const show = () => {
        if (!target?.isConnected || !target.getClientRects().length) return hide();
        const text = describe(target, player);
        if (!text) return hide();
        hint.textContent = text;
        (target.closest("dialog") ?? document.fullscreenElement ?? document.body).append(hint);
        // A scope button lives immediately below its setting name. Keep both in view.
        const box = (target.closest(".scope-label") ?? target).getBoundingClientRect();
        const w = hint.offsetWidth;
        const h = hint.offsetHeight;
        const left = Math.min(innerWidth - w - GAP, Math.max(GAP, box.left + (box.width - w) / 2));
        const top = box.top >= h + 2 * GAP ? box.top - h - GAP : box.bottom + GAP;
        if (top + h + GAP > innerHeight || left < GAP) return hide();
        hint.style.left = left + "px";
        hint.style.top = top + "px";
        const ids = [...new Set([...(anchor.getAttribute("aria-describedby") ?? "").split(/\s+/), hint.id])];
        anchor.setAttribute("aria-describedby", ids.filter(Boolean).join(" "));
    };
    const enter = (event, keys) => {
        const node = event.target.closest?.("[data-help], [data-tip]:not(section), #open, .trial-pad");
        if (node === target && keyboard === keys) return;
        hide();
        if (!node || node.closest("[hidden]")) return;
        target = node;
        anchor = keys ? event.target : node;
        keyboard = keys;
        timer = setTimeout(show, keys ? KEY_DELAY : MOUSE_DELAY);
    };
    let usingKeys = false;
    document.addEventListener("pointerover", event => {
        if (event.pointerType === "mouse" && !event.buttons) enter(event, false);
    });
    document.addEventListener("pointerout", event => {
        if (!keyboard && target && !target.contains(event.relatedTarget)) hide();
    });
    document.addEventListener("pointerdown", () => {
        usingKeys = false;
        hide();
    }, true);
    document.addEventListener("keydown", () => {
        usingKeys = true;
        hide();
    }, true);
    document.addEventListener("focusin", event => {
        if (usingKeys) enter(event, true);
    });
    document.addEventListener("focusout", () => { if (keyboard) hide(); });
    document.addEventListener("scroll", () => {
        // Tab may scroll its new target into view just after focusin.
        if (!keyboard || hint.isConnected) hide();
    }, true);
    for (const name of ["close", "fullscreenchange"]) document.addEventListener(name, hide, true);
    for (const name of ["resize", "blur", "hashchange"]) window.addEventListener(name, hide);
    new MutationObserver(() => {
        if (target?.closest("#player.quiet, [hidden]")) hide();
    }).observe($("player"), { attributes: true, attributeFilter: ["class", "hidden"] });
    // In particular, a song can finish while the pointer stays over Pause.
    new MutationObserver(() => {
        if (target?.id === "play" && hint.isConnected && hint.textContent !== describe(target, player)) show();
    }).observe($("play"), { attributes: true, attributeFilter: ["aria-label"] });
}
