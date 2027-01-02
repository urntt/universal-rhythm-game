// Observe raw screen contacts separately from the chart's simulated fingers and the layout editor.
import { $ } from "./ui.mjs";

export function bindInputMarkers() {
    const stage = $("stage");
    const layer = $("inputMarkers");
    const marks = new Map();
    const enabled = () => stage.classList.contains("mark-input") && !stage.classList.contains("editing-layout") &&
        !$("player").hidden && !$("player").inert && !$("panel").open && $("loading").hidden;
    const clear = () => {
        if (!marks.size) return;
        layer.replaceChildren();
        marks.clear();
    };
    const release = event => {
        marks.get(event.pointerId)?.remove();
        marks.delete(event.pointerId);
    };
    const update = (event, start) => {
        const id = event.pointerId;
        if (!start && !marks.has(id)) return;
        if (!enabled()) return clear();
        const { clientX: x, clientY: y } = event;
        const area = layer.getBoundingClientRect();
        const inside = x >= area.left && x < area.right && y >= area.top && y < area.bottom;
        if (start) {
            release(event);
            if (!inside || event.button !== 0 || event.target.closest("button, input, select, a, label")) return;
            const mark = document.createElement("span");
            marks.set(id, mark);
            layer.append(mark);
        }
        const mark = marks.get(id);
        mark.hidden = !inside;
        if (inside) {
            mark.style.left = (x - area.left) + "px";
            mark.style.top = (y - area.top) + "px";
        }
    };
    stage.addEventListener("pointerdown", event => update(event, true));
    window.addEventListener("pointermove", event => {
        if (event.pointerType === "mouse" && !(event.buttons & 1)) release(event);
        else update(event, false);
    });
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
        window.addEventListener(type, release, true);
    }
    window.addEventListener("pointerout", event => {
        if (!event.relatedTarget) release(event);
    });
    for (const type of ["blur", "resize", "hashchange"]) window.addEventListener(type, clear);
    document.addEventListener("visibilitychange", clear);
    const observer = new MutationObserver(() => { if (marks.size && !enabled()) clear(); });
    for (const [node, keys] of [[stage, ["class"]], [$("player"), ["hidden", "inert"]],
        [$("panel"), ["open"]], [$("loading"), ["hidden"]]]) {
        observer.observe(node, { attributes: true, attributeFilter: keys });
    }
}
