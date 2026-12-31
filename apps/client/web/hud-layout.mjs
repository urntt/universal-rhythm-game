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
/** How far a docked part keeps from the stage's edge and from the chart. */
export const DOCK_GAP = 16;
/** How close to an edge the dragging pointer has to come for the part to dock to that side. */
export const DOCK_REACH = 12;
/** The largest share of the stage's width or height that the strips on one axis may take together. */
export const MAX_DOCK_SHARE = 0.4;
const SIDES = ["left", "top", "right", "bottom"];
const upright = (side) => side === "left" || side === "right";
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

/**
 * The side that a part dragged by a pointer at `pointer` docks to if let go: the edge the pointer is past or within
 * DOCK_REACH of, the one it is farthest past where it is near two. Null where it stays on the stage.
 */
export function dockSide([x, y], panel) {
    const inside = [
        ["left", x - panel.x], ["top", y - panel.y],
        ["right", panel.x + panel.w - x], ["bottom", panel.y + panel.h - y],
    ];
    let best = null;
    for (const [side, distance] of inside) {
        if (distance <= DOCK_REACH && (!best || distance < best[1])) best = [side, distance];
    }
    return best?.[0] ?? null;
}

// A part of `size` docked to `side` with its middle at fraction `at` along it, inside `panel`.
function docked(side, at, [w, h], panel) {
    const along = (start, length, size) => start + at * length - size / 2;
    const area = {
        left: { x: panel.x + DOCK_GAP, y: along(panel.y, panel.h, h) },
        right: { x: panel.x + panel.w - DOCK_GAP - w, y: along(panel.y, panel.h, h) },
        top: { x: along(panel.x, panel.w, w), y: panel.y + DOCK_GAP },
        bottom: { x: along(panel.x, panel.w, w), y: panel.y + panel.h - DOCK_GAP - h },
    }[side];
    return inside({ ...area, w, h }, panel);
}

const along = (side, area, panel) => upright(side)
    ? (area.y + area.h / 2 - panel.y) / panel.h
    : (area.x + area.w / 2 - panel.x) / panel.w;
const unit = (n) => Math.max(0, Math.min(1, Number.isFinite(n) ? n : 0.5));

/** Where a part dragged to `area` lands when let go on `side`, snapped along that side, with the line it met. */
export function dock(area, side, others, panel, canvas) {
    const snapped = snap(area, others, panel, canvas);
    const at = unit(along(side, { ...snapped.area, w: area.w, h: area.h }, panel));
    const guides = snapped.guides.filter(([kind]) => (kind === "horizontal") === upright(side));
    return { area: docked(side, at, [area.w, area.h], panel), guides };
}

/** The saved layout with only known parts placed on the stage, as a backup or older copy may hold others. */
export function checkedLayout(value) {
    const result = {};
    if (!value || typeof value !== "object" || Array.isArray(value)) return result;
    const fraction = (n) => typeof n === "number" && n >= 0 && n <= 1;
    for (const part of PARTS) {
        const point = value[part];
        if (Array.isArray(point) && point.length === 2 && point.every(fraction)) {
            result[part] = [point[0], point[1]];
        } else if (point && SIDES.includes(point.side) && fraction(point.at)) {
            result[part] = { side: point.side, at: point.at };
        }
    }
    return result;
}

/**
 * The strips the docked parts take from `panel`, each as thick as the thickest part docked there and a gap on either
 * side of it; `sizes` maps each shown part to its [width, height]. The strips on one axis take at most MAX_DOCK_SHARE.
 */
export function insets(layout, sizes, panel) {
    const thickness = { left: 0, top: 0, right: 0, bottom: 0 };
    for (const part of PARTS) {
        const placed = layout[part];
        const size = sizes[part];
        if (!placed?.side || !size) continue;
        const across = upright(placed.side) ? size[0] : size[1];
        thickness[placed.side] = Math.max(thickness[placed.side], across + 2 * DOCK_GAP);
    }
    const fit = (a, b, room) => {
        const limit = room * MAX_DOCK_SHARE;
        const scale = a + b > limit && a + b > 0 ? limit / (a + b) : 1;
        return [a * scale, b * scale];
    };
    const [left, right] = fit(thickness.left, thickness.right, panel.w);
    const [top, bottom] = fit(thickness.top, thickness.bottom, panel.h);
    return { left, top, right, bottom };
}

/** The layout with `part`, let go at `area`, docked to `side` of `panel`. */
export function docking(layout, part, side, area, panel) {
    return { ...layout, [part]: { side, at: unit(along(side, area, panel)) } };
}

/** Where `part`, `size` pixels wide and high, goes on `panel`, or null where it stays in the page's layout. */
export function place(layout, part, size, panel) {
    const point = layout[part];
    if (!point) return null;
    if (point.side) return docked(point.side, point.at, size, panel);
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
 * from the Layout button. `save` keeps the preferences, and `canvas` gives the shown falling chart's canvas size.
 */
export function bindHudLayout(prefs, save, canvas = () => null) {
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
    // The chart's own area, which a part docked to a side stays out of.
    const frameOutline = el("div", undefined, "hud-canvas");
    const tools = el("div", undefined, "hud-tools");
    const reset = el("button", t("恢复默认", "Reset"));
    const done = el("button", t("完成", "Done"));
    reset.id = "hudReset";
    done.id = "hudDone";
    for (const node of [reset, done]) node.type = "button";
    tools.append(reset, done);
    editor.prepend(frameOutline);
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
    // The chart's own drawing area: the ring's square, or a falling chart's canvas fitted into the stage, as the
    // desktop finds it.
    const canvasBox = (panel) => {
        const origin = stage.getBoundingClientRect();
        const area = $("graphics").getBoundingClientRect();
        const box = { x: area.left - origin.left, y: area.top - origin.top, w: area.width, h: area.height };
        const [width, height] = stage.classList.contains("falling") ? canvas() ?? [box.w, box.h] : [1, 1];
        const scale = Math.min(box.w / width, box.h / height);
        if (!(scale > 0)) return panel;
        const [w, h] = [width * scale, height * scale];
        return { x: box.x + (box.w - w) / 2, y: box.y + (box.h - h) / 2, w, h };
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
        const dockTo = (strips) => {
            for (const side of SIDES) stage.style.setProperty(`--dock-${side}`, `${strips[side]}px`);
        };
        if (compact) {
            if (!editor.hidden) finish();
            toggle.hidden = true;
            dockTo({ left: 0, top: 0, right: 0, bottom: 0 });
            boxes = {};
            return;
        }
        toggle.hidden = false;
        const origin = stage.getBoundingClientRect();
        const measured = () => Object.fromEntries(PARTS.map((part) => [part, measure(part, origin)]));
        // Parts docked to a side take a strip of the stage, and the chart is drawn in what is left (D819). The
        // combo, laid out on the chart, moves with it, so the parts are measured again once the strips are set.
        let tentative = prefs.hudLayout;
        if (drag?.placed) {
            const { area, side } = drag.placed;
            tentative = side
                ? docking(tentative, drag.part, side, area, panel)
                : placed(tentative, drag.part, area, panel);
        }
        const sizes = Object.fromEntries(Object.entries(measured()).filter(([, box]) => box)
            .map(([part, box]) => [part, [box.w, box.h]]));
        dockTo(insets(tentative, sizes, panel));
        const defaults = measured();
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
            // A part pulled to an edge of the stage docks to that side, and the chart moves out of its way.
            const side = dockSide(drag.pointer, panel);
            const snapped = side ? dock(moving, side, others, panel, canvas) : snap(moving, others, panel, canvas);
            boxes[drag.part] = snapped.area;
            drag.placed = { area: snapped.area, panel, side };
            shown = snapped.guides;
        }
        for (const part of PARTS) {
            const [start, area] = [defaults[part], boxes[part]];
            if (!area) continue;
            const [dx, dy] = [area.x - start.x, area.y - start.y];
            if (dx || dy) for (const node of parts[part]) if (node) node.style.translate = `${dx}px ${dy}px`;
        }
        if (editor.hidden) return;
        Object.assign(frameOutline.style, {
            left: `${canvas.x}px`, top: `${canvas.y}px`, width: `${canvas.w}px`, height: `${canvas.h}px`,
        });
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
            const { area, panel, side } = drag.placed;
            prefs.hudLayout = side
                ? docking(prefs.hudLayout, drag.part, side, area, panel)
                : placed(prefs.hudLayout, drag.part, area, panel);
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
    // Only the stage's own size is observed. The player resizes the score and combo while it handles a resize of
    // the chart, which is deeper in the page, and observing them too would make the browser report a resize loop.
    // A part that is shown, hidden or given other content is laid out again on the next frame instead. The score's
    // and combo's own numbers change every frame and are not watched.
    new ResizeObserver(schedule).observe(stage);
    new MutationObserver(schedule).observe(stage, { attributes: true, attributeFilter: ["class"] });
    // The player sets `hidden` on every frame, so only a real change counts. The style this editor writes is not
    // watched, or each layout would ask for another.
    const changed = new MutationObserver((records) => {
        const real = (record) => record.attributeName !== "hidden"
            || (record.oldValue !== null) !== record.target.hidden;
        if (records.some(real)) schedule();
    });
    const shown = { attributes: true, attributeFilter: ["hidden", "class"], attributeOldValue: true };
    // The status line's bar and beat change several times a second, so only its shown parts are watched.
    for (const node of [...parts.title, ...parts.difficulty]) {
        if (node) changed.observe(node, { ...shown, childList: true, characterData: true, subtree: true });
    }
    for (const node of parts.status) if (node) changed.observe(node, { ...shown, childList: true, subtree: true });
    for (const node of [...parts.score, ...parts.combo]) if (node) changed.observe(node, { ...shown, childList: true });
    schedule();
    return { apply, open, finish, get editing() { return !editor.hidden; }, boxes: () => ({ ...boxes }) };
}
