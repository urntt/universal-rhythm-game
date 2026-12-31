// Where the parts of the player's HUD go when the user moves them, as the desktop's urg_client::hud does (D819).
// A placement is the point of the part named by its anchor, as a fraction of the stage, so it keeps its place when
// the window changes size. A part without one stays where the page's own layout puts it.

import { $, el, t } from "./ui.mjs";

/** How close, in pixels, an edge or middle of a dragged part has to come to another for the part to snap to it. */
export const SNAP_DISTANCE = 8;
/** How far from the stage's edges the page lays out the HUD; a part snaps to this margin as well. */
export const MARGIN = 24;
/** Every part, in the order the hosts list them. */
export const PARTS = ["title", "difficulty", "score", "combo", "status"];
/** The point of each part that a placement fixes, as a fraction of its width and height. */
export const ANCHORS = {
    title: [0, 0], difficulty: [0, 0], score: [1, 0], combo: [0.5, 0.5], status: [0, 1],
};
// Narrower or lower stages keep their own compact layout, as the desktop's do.
const COMPACT_WIDTH = 720;
const COMPACT_HEIGHT = 290;

const lines = (box, axis) => {
    const [start, size] = axis === 0 ? [box.x, box.w] : [box.y, box.h];
    return [start, start + size / 2, start + size];
};

/** `area` moved inside `panel`, or to its top left where it is larger. */
export function inside(area, panel) {
    const x = Math.max(panel.x, Math.min(area.x, panel.x + panel.w - area.w));
    const y = Math.max(panel.y, Math.min(area.y, panel.y + panel.h - area.h));
    return { ...area, x, y };
}

/**
 * Move `area` so that its left edge, middle or right edge, and its top, middle or bottom, lie on the nearest line
 * within SNAP_DISTANCE: the panel's edges, margin and middle, the canvas's edges and middle, and those of `others`.
 * Then keep it inside the panel. Returns the area and the lines it lies on, as ["vertical", x] or ["horizontal", y].
 */
export function snap(area, others, panel, canvas) {
    const moved = { ...area };
    const guides = [];
    for (const axis of [0, 1]) {
        const [first, middle, last] = lines(panel, axis);
        const targets = [first, first + MARGIN, middle, last - MARGIN, last, ...lines(canvas, axis)];
        for (const other of others) targets.push(...lines(other, axis));
        const edges = lines(area, axis);
        let best;
        for (const target of targets) {
            for (const edge of edges) {
                const gap = target - edge;
                const closer = !best || Math.abs(gap) < Math.abs(best[0]);
                if (Math.abs(gap) <= SNAP_DISTANCE && closer) best = [gap, target];
            }
        }
        if (!best) continue;
        if (axis === 0) moved.x += best[0];
        else moved.y += best[0];
        guides.push([axis === 0 ? "vertical" : "horizontal", best[1]]);
    }
    const placed = inside(moved, panel);
    // A part pushed back inside the panel no longer lies on the line it snapped to.
    const kept = guides.filter(([kind, at]) =>
        lines(placed, kind === "vertical" ? 0 : 1).some((edge) => Math.abs(edge - at) < 1e-9));
    return { area: placed, guides: kept };
}

/** The saved layout with only known parts placed on the stage, as a backup or older copy may hold others. */
export function checkedLayout(value) {
    const result = {};
    if (!value || typeof value !== "object" || Array.isArray(value)) return result;
    for (const part of PARTS) {
        const point = value[part];
        const valid = Array.isArray(point) && point.length === 2
            && point.every((n) => typeof n === "number" && n >= 0 && n <= 1);
        if (valid) result[part] = [point[0], point[1]];
    }
    return result;
}

/** Where `part`, `size` pixels wide and high, goes on `panel`, or null where it stays in the page's layout. */
export function place(layout, part, size, panel) {
    const point = layout[part];
    if (!point) return null;
    const [ax, ay] = ANCHORS[part];
    const area = {
        x: panel.x + point[0] * panel.w - ax * size[0],
        y: panel.y + point[1] * panel.h - ay * size[1],
        w: size[0],
        h: size[1],
    };
    return inside(area, panel);
}

/** The layout with `part` kept at `area` on `panel`. */
export function placed(layout, part, area, panel) {
    const [ax, ay] = ANCHORS[part];
    const fraction = (offset, size) => size > 0 ? Math.max(0, Math.min(1, offset / size)) : 0;
    const x = fraction(area.x + ax * area.w - panel.x, panel.w);
    const y = fraction(area.y + ay * area.h - panel.y, panel.h);
    return { ...layout, [part]: [x, y] };
}

const NAMES = {
    title: ["曲名", "Title"], difficulty: ["难度", "Difficulty"], score: ["分数", "Score"],
    combo: ["连击", "Combo"], status: ["状态", "Status"],
};

/**
 * Move the stage's HUD parts to where `prefs.hudLayout` puts them, and let the user drag them in an editor opened
 * from the Layout button. `save` keeps the preferences.
 */
export function bindHudLayout(prefs, save) {
    const stage = $("stage");
    const parts = {
        title: [stage.querySelector(".now")],
        // The difficulty moves with the view switch under it, as one part.
        difficulty: [stage.querySelector(".difficulty"), stage.querySelector(".fields")],
        score: [$("result")],
        combo: [$("streak")],
        status: [stage.querySelector(".stats")],
    };
    prefs.hudLayout = checkedLayout(prefs.hudLayout);
    const editor = el("div");
    editor.id = "hudEditor";
    editor.hidden = true;
    const outlines = {};
    for (const part of PARTS) {
        const outline = el("div", undefined, "hud-outline");
        outline.dataset.part = part;
        outline.append(el("span", t(...NAMES[part]), "hud-tag"));
        outlines[part] = outline;
        editor.append(outline);
    }
    const guides = el("div", undefined, "hud-guides");
    const tools = el("div", undefined, "hud-tools");
    const reset = el("button", t("恢复默认", "Reset"));
    const done = el("button", t("完成", "Done"));
    reset.id = "hudReset";
    done.id = "hudDone";
    for (const node of [reset, done]) node.type = "button";
    tools.append(reset, done);
    editor.append(guides, tools);
    stage.append(editor);
    const toggle = $("layoutEdit");

    let boxes = {};
    let drag = null;
    let frame = 0;
    const stageBox = () => {
        const { width, height } = stage.getBoundingClientRect();
        return { x: 0, y: 0, w: width, h: height };
    };
    const canvasBox = (panel) => {
        const origin = stage.getBoundingClientRect();
        const area = $("graphics").getBoundingClientRect();
        const box = { x: area.left - origin.left, y: area.top - origin.top, w: area.width, h: area.height };
        if (stage.classList.contains("falling")) return box;
        const side = Math.min(box.w, box.h);
        return side > 0 ? { x: box.x + (box.w - side) / 2, y: box.y + (box.h - side) / 2, w: side, h: side } : panel;
    };
    // The union of a part's shown elements, where the page lays them out.
    const measure = (part, origin) => {
        let union = null;
        for (const node of parts[part]) {
            const area = node?.getBoundingClientRect();
            if (!area || area.width === 0 || area.height === 0) continue;
            const box = { x: area.left - origin.left, y: area.top - origin.top, right: area.right - origin.left,
                bottom: area.bottom - origin.top };
            union = union ? {
                x: Math.min(union.x, box.x), y: Math.min(union.y, box.y),
                right: Math.max(union.right, box.right), bottom: Math.max(union.bottom, box.bottom),
            } : box;
        }
        return union && { x: union.x, y: union.y, w: union.right - union.x, h: union.bottom - union.y };
    };

    function apply() {
        frame = 0;
        const panel = stageBox();
        const compact = panel.w < COMPACT_WIDTH || panel.h < COMPACT_HEIGHT;
        for (const nodes of Object.values(parts)) for (const node of nodes) if (node) node.style.translate = "";
        if (compact) {
            if (!editor.hidden) finish();
            toggle.hidden = true;
            boxes = {};
            return;
        }
        toggle.hidden = false;
        const origin = stage.getBoundingClientRect();
        const defaults = Object.fromEntries(PARTS.map((part) => [part, measure(part, origin)]));
        const canvas = canvasBox(panel);
        let shown = [];
        boxes = {};
        // The other parts first, so a dragged part snaps to where they are drawn.
        for (const part of PARTS) {
            const start = defaults[part];
            if (!start || drag?.part === part) continue;
            boxes[part] = place(prefs.hudLayout, part, [start.w, start.h], panel) ?? start;
        }
        const held = drag && defaults[drag.part];
        if (held) {
            const [x, y] = [drag.pointer[0] - drag.grab[0], drag.pointer[1] - drag.grab[1]];
            const moving = { x, y, w: held.w, h: held.h };
            const others = PARTS.filter((other) => other !== drag.part && boxes[other]).map((other) => boxes[other]);
            const snapped = snap(moving, others, panel, canvas);
            boxes[drag.part] = snapped.area;
            drag.placed = { area: snapped.area, panel };
            shown = snapped.guides;
        }
        for (const part of PARTS) {
            const [start, area] = [defaults[part], boxes[part]];
            if (!area) continue;
            const [dx, dy] = [area.x - start.x, area.y - start.y];
            if (dx || dy) for (const node of parts[part]) if (node) node.style.translate = `${dx}px ${dy}px`;
        }
        if (editor.hidden) return;
        for (const part of PARTS) {
            const outline = outlines[part];
            const area = boxes[part];
            outline.hidden = !area;
            if (!area) continue;
            Object.assign(outline.style, {
                left: `${area.x - 4}px`, top: `${area.y - 4}px`, width: `${area.w + 8}px`, height: `${area.h + 8}px`,
            });
            outline.classList.toggle("held", drag?.part === part);
        }
        guides.replaceChildren(...shown.map(([kind, at]) => {
            const line = el("div", undefined, `hud-guide ${kind}`);
            line.style[kind === "vertical" ? "left" : "top"] = `${at}px`;
            return line;
        }));
    }
    const schedule = () => { frame ||= requestAnimationFrame(apply); };

    function open() {
        editor.hidden = false;
        toggle.setAttribute("aria-pressed", "true");
        stage.classList.add("editing-layout");
        apply();
    }
    function finish() {
        drag = null;
        editor.hidden = true;
        toggle.setAttribute("aria-pressed", "false");
        stage.classList.remove("editing-layout");
        guides.replaceChildren();
        schedule();
    }
    toggle.onclick = () => (editor.hidden ? open() : finish());
    done.onclick = finish;
    reset.onclick = () => {
        prefs.hudLayout = {};
        save(prefs);
        apply();
    };
    // A held part follows the mouse or finger until it is let go, and stays where it is let go.
    editor.addEventListener("pointerdown", (event) => {
        const outline = event.target.closest(".hud-outline");
        if (!outline || drag || !event.isPrimary) return;
        event.preventDefault();
        event.stopPropagation();
        const part = outline.dataset.part;
        const origin = stage.getBoundingClientRect();
        const area = boxes[part];
        const pointer = [event.clientX - origin.left, event.clientY - origin.top];
        drag = { part, id: event.pointerId, grab: [pointer[0] - area.x, pointer[1] - area.y], pointer, placed: null };
        outline.setPointerCapture?.(event.pointerId);
        apply();
    });
    editor.addEventListener("pointermove", (event) => {
        if (drag?.id !== event.pointerId) return;
        const origin = stage.getBoundingClientRect();
        drag.pointer = [event.clientX - origin.left, event.clientY - origin.top];
        apply();
    });
    const release = (keep) => (event) => {
        if (drag?.id !== event.pointerId) return;
        if (keep && drag.placed) {
            prefs.hudLayout = placed(prefs.hudLayout, drag.part, drag.placed.area, drag.placed.panel);
            save(prefs);
        }
        drag = null;
        apply();
    };
    editor.addEventListener("pointerup", release(true));
    editor.addEventListener("pointercancel", release(false));
    // A press in the editor never reaches the stage, which would play or reveal the controls.
    editor.addEventListener("click", (event) => event.stopPropagation());
    document.addEventListener("keydown", (event) => {
        if (event.key !== "Escape" || editor.hidden) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        finish();
    }, true);
    const resized = new ResizeObserver(schedule);
    resized.observe(stage);
    for (const nodes of Object.values(parts)) for (const node of nodes) if (node) resized.observe(node);
    new MutationObserver(schedule).observe(stage, { attributes: true, attributeFilter: ["class"] });
    schedule();
    return { apply, open, finish, get editing() { return !editor.hidden; }, boxes: () => ({ ...boxes }) };
}
