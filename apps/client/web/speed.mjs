// Note speeds (D813): the ring's tap and touch speeds and the falling view's multiplier, each set with a slider
// or a typed value and remembered on its own. The rules match `urg_client::choices::Stepper`.
import options from "./options.mjs";
import { el, t } from "./ui.mjs";

// The base is always a hundredth-step editor value. Nightcore can land halfway between two steps (D885).
export function playbackRate(prefs, base = prefs.rate) {
    if (!prefs.nightcore) return base;
    return Math.min(options.rate.max, Math.round(base * options.nightcoreFactor * 1000) / 1000);
}

export function keepPitch(prefs) {
    return prefs.pitch && !prefs.nightcore;
}

export const MOTION_KEYS = ["appearRate", "slideFadeMs"];
export const SPEED_KEYS = ["ringSpeed", "touchSpeed", "scroll", ...MOTION_KEYS];

// The longest typed value: four digits, a point and two decimals.
const MAX_CHARS = 7;
// Match Rust's round-to-nearest with halves away from zero for signed offsets.
function rounded(s, value) {
    const units = 10 ** (s.decimals ?? 2);
    const absolute = Math.round(Math.abs(value) * units);
    return (value < 0 && absolute ? -absolute : absolute) / units;
}

export function stepper(key) {
    return MOTION_KEYS.includes(key) || key === "scroll" ? options[key] : options.ringSpeed;
}

export function speedTitle(key) {
    if (key === "ringSpeed") return t("圆环流速", "Ring speed");
    if (key === "touchSpeed") return t("Touch 速度", "Touch speed");
    if (key === "appearRate") return t("圆环音符出现速度", "Ring note growth");
    if (key === "slideFadeMs") return t("Slide 淡入偏移", "Slide fade offset");
    return t("下落流速", "Falling speed");
}

// The ring's speeds read as numbers, the multiplier with a times sign.
export function speedLabel(key, value) {
    if (key === "slideFadeMs") return (value >= 0 ? "+" : "") + value + " ms";
    return (key === "scroll" ? "×" : "") + value.toFixed(stepper(key).decimals ?? 2);
}

// Whether a saved value can be set: within the limits and at this control's precision.
export function containsSpeed(s, value) {
    return typeof value === "number" && Number.isFinite(value) && value >= s.min && value <= s.max
        && Math.abs(value - rounded(s, value)) * 10 ** (s.decimals ?? 2) < 1e-6;
}

// The value within the limits and rounded to the editor's precision, or undefined when it is not a number.
export function clampSpeed(s, value) {
    if (!Number.isFinite(value)) return undefined;
    return Math.min(s.max, Math.max(s.min, rounded(s, Math.min(s.max, Math.max(s.min, value)))));
}

// The value `steps` steps away, on a step. A value between two steps moves to the next one that way first.
export function movedSpeed(s, value, steps) {
    const at = Number.isFinite(value) ? (value - s.min) / s.step : 0;
    const last = Math.round((s.max - s.min) / s.step);
    const near = Math.round(at);
    let start = near;
    if (Math.abs(at - near) >= 1e-6) start = steps > 0 ? Math.floor(at) : steps < 0 ? Math.ceil(at) : near;
    const index = Math.min(last, Math.max(0, start + steps));
    return rounded(s, s.min + index * s.step);
}

// The listed rate `steps` entries from `rate`. A rate between two listed ones moves to the next one that way first,
// so a typed 1.37 goes up to 1.5 and down to 1.25. With `wrap`, past either end goes round to the other, as R does.
// As `urg_client::choices::Choices::moved_rate` (D814).
export function movedRate(rate, steps, wrap = false) {
    const list = options.rates;
    const exact = list.findIndex((listed) => Math.abs(listed - rate) < 1e-9);
    let index;
    if (exact >= 0) index = exact + steps;
    else if (steps > 0) index = (list.findIndex((listed) => listed > rate) + 1 || list.length + 1) - 1 + steps - 1;
    else if (steps < 0) index = list.findLastIndex((listed) => listed < rate) + steps + 1;
    else return rate;
    if (wrap) return list[((index % list.length) + list.length) % list.length];
    return list[Math.min(list.length - 1, Math.max(0, index))];
}

// A typed value: digits and one point, a comma read as a point. Anything else is not a number.
export function readSpeed(text, signed = false) {
    const value = text.trim().replace(",", ".");
    if (!signed && value.startsWith("-")) return undefined;
    return /^-?(\d+\.?\d*|\.\d+)$/.test(value) ? Number(value) : undefined;
}

// Keep only what a speed can hold, so letters and spaces typed into it never reach the value.
function filterTyped(text, signed) {
    const disallowed = signed ? /[^\d.-]/g : /[^\d.]/g;
    return text.replace(/,/g, ".").replace(disallowed, "").slice(0, MAX_CHARS);
}

// A slider and a typed value for one speed. Dragging sets the value at once. Typing moves the slider, and Enter,
// leaving the field or the arrow keys set it. Esc goes back to the value the edit began with, and a value that is
// not a number restores it. The arrow keys move one step.
export function speedEditor(key, value, change) {
    const s = stepper(key);
    const root = el("div", undefined, "speed-editor");
    const range = el("input");
    range.type = "range";
    range.min = s.min;
    range.max = s.max;
    // A typed value may sit between steps. Snap only what the slider itself sets.
    range.step = MOTION_KEYS.includes(key) ? s.step : "any";
    range.setAttribute("aria-label", speedTitle(key));
    const field = el("span", undefined, "speed-field");
    if (key === "scroll") field.append(el("span", "×", "speed-prefix"));
    const input = el("input");
    input.type = "text";
    const signed = s.min < 0;
    // Some mobile decimal keyboards provide no minus key.
    input.inputMode = signed ? "text" : "decimal";
    const read = () => readSpeed(input.value, signed);
    input.enterKeyHint = "done";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.maxLength = MAX_CHARS;
    input.setAttribute("aria-label", speedTitle(key));
    field.append(input);
    root.append(range, field);
    let current = value;
    let original = value;
    let typing = false;
    const show = (next, typed = false) => {
        typing = typed;
        range.value = next;
        range.setAttribute("aria-valuetext", speedLabel(key, next));
        if (!typed) input.value = next.toFixed(s.decimals ?? 2);
    };
    const set = (next) => {
        if (next === undefined) return;
        current = next;
        show(next);
        change(next);
    };
    show(value);
    range.oninput = () => set(movedSpeed(s, range.valueAsNumber, 0));
    range.onfocus = () => { original = current; };
    input.onfocus = () => {
        original = current;
        input.select();
    };
    input.oninput = () => {
        const filtered = filterTyped(input.value, signed);
        if (filtered !== input.value) input.value = filtered;
        typing = true;
        const typed = clampSpeed(s, read());
        if (typed !== undefined) show(typed, true);
    };
    const commit = () => {
        const typed = clampSpeed(s, read());
        if (typed === undefined) show(current);
        else if (typed !== current) set(typed);
        else show(current);
    };
    input.onchange = commit;
    input.onblur = commit;
    const keys = (event) => {
        if (event.isComposing) return;
        if (event.key === "Escape") {
            // Keep the dialog and the popover open on the first Esc, which only takes the edit back.
            event.preventDefault();
            event.stopPropagation();
            if (original !== current) set(original);
            else show(current);
            event.target.dispatchEvent(new CustomEvent("speedcancel", { bubbles: true }));
        } else if (event.key === "Enter" && event.target === input) {
            event.preventDefault();
            commit();
            input.select();
            event.target.dispatchEvent(new CustomEvent("speeddone", { bubbles: true }));
        } else if ((event.key === "ArrowUp" || event.key === "ArrowDown") && event.target === input) {
            event.preventDefault();
            const from = read() ?? current;
            set(movedSpeed(s, from, event.key === "ArrowUp" ? 1 : -1));
            input.select();
        }
    };
    range.addEventListener("keydown", keys);
    input.addEventListener("keydown", keys);
    return {
        root, range, input,
        get value() { return current; },
        // Show a value set elsewhere, unless it is being typed.
        update(next) {
            current = next;
            if (!typing || document.activeElement !== input) show(next);
        },
    };
}
