// The renderer scales the ring to 40.2% of the short side. The outer rim
// reaches 1.095 radii. Allow an extra CSS pixel for strokes and rounding.
const RIM = 0.402 * 1.095;
const MIN_SIDE = 100;

// Keep the horizontal center fixed. At each size the controls above and
// below the midpoint constrain the range of possible vertical centers.
export function ringInsets(view, controls) {
    const { top, left, width, height } = view;
    const x = left + width / 2;
    const y = top + height / 2;
    const full = Math.min(width, height);
    if (full < MIN_SIDE) return [0, 0];
    const center = (side) => {
        let low = top + side / 2;
        let high = top + height - side / 2;
        const radius = RIM * side + 1;
        for (const box of controls) {
            if (!box.width || !box.height) continue;
            const dx = Math.max(0, box.left - x, x - box.right);
            if (dx >= radius) continue;
            const dy = Math.sqrt(radius * radius - dx * dx);
            if (box.top + box.bottom < 2 * y) low = Math.max(low, box.bottom + dy);
            else high = Math.min(high, box.top - dy);
        }
        return low > high ? null : Math.max(low, Math.min(y, high));
    };

    let side = full;
    let at = center(side);
    if (at === y) return [0, 0];
    if (at === null) {
        // A smaller disc relaxes every constraint. Stop within one CSS pixel.
        side = MIN_SIDE;
        at = center(side);
        if (at === null) return [0, 0];
        let limit = full;
        while (limit - side > 1) {
            const test = (side + limit) / 2;
            const available = center(test);
            if (available === null) limit = test;
            else {
                side = test;
                at = available;
            }
        }
    }
    const inset = (height - side) / 2;
    return [inset + at - y, inset + y - at];
}

export function bindRingLayout(stage) {
    // Measure the unadjusted area, never the canvas resized by this observer.
    const view = stage.querySelector("#playfield");
    const controls = [...stage.querySelectorAll(".now, .difficulty, .fields, #fullscreen, #performance, #frameAudio")];
    const fit = () => {
        const boxes = controls.filter((node) => getComputedStyle(node).visibility === "visible")
            .map((node) => node.getBoundingClientRect());
        const [top, bottom] = ringInsets(view.getBoundingClientRect(), boxes);
        stage.style.setProperty("--ring-top", top + "px");
        stage.style.setProperty("--ring-bottom", bottom + "px");
    };
    const observer = new ResizeObserver((entries) => {
        // ResizeObserver can deliver a second round only to deeper nodes.
        // The footer readout and fullscreen button are as deep as #graphics.
        if (entries.some(({ target }) => target.parentElement === stage)) fit();
        else requestAnimationFrame(fit);
    });
    observer.observe(view);
    for (const node of controls) observer.observe(node);
}
