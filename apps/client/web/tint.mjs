// Colors that a judgment line gives the parts of the stage it carries (D808, D810).

// When each filter was last asked for, so the one left out when the list is full is the one unused the longest.
let tick = 0;
const used = new Map();

// An SVG filter that multiplies every color by `rgb`, as a line's color tints the HUD part it carries (D808).
export function tintFilter(rgb) {
    const id = "tint-" + rgb.join("-");
    used.set(id, ++tick);
    if (document.getElementById(id)) return id;
    let defs = document.getElementById("tints");
    if (!defs) {
        const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.setAttribute("aria-hidden", "true");
        svg.style.position = "absolute";
        svg.style.width = svg.style.height = "0";
        defs = document.createElementNS(svg.namespaceURI, "defs");
        defs.id = "tints";
        svg.append(defs);
        document.body.append(svg);
    }
    // Keep a few filters: lines that change color would otherwise add one each frame. Leave out the one unused the
    // longest, so a part whose color stays the same keeps its filter while another's changes every frame.
    while (defs.childElementCount >= 16) {
        let oldest = defs.firstElementChild;
        for (const child of defs.children) {
            if ((used.get(child.id) ?? 0) < (used.get(oldest.id) ?? 0)) oldest = child;
        }
        used.delete(oldest.id);
        oldest.remove();
    }
    const filter = document.createElementNS(defs.namespaceURI, "filter");
    filter.id = id;
    filter.setAttribute("color-interpolation-filters", "sRGB");
    const matrix = document.createElementNS(defs.namespaceURI, "feColorMatrix");
    const [r, g, b] = rgb.map((channel) => channel / 255);
    matrix.setAttribute("values", `${r} 0 0 0 0  0 ${g} 0 0 0  0 0 ${b} 0 0  0 0 0 1 0`);
    filter.append(matrix);
    defs.append(filter);
    return id;
}
