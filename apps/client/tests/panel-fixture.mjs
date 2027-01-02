// A minimal modal tree for testing keyboard focus and navigation without a browser.
class Element extends EventTarget {
    children = [];
    dataset = {};
    classList = { add() {}, remove() {}, toggle() {} };
    constructor(tag) { super(); this.tagName = tag.toUpperCase(); }
    append(...items) { this.children.push(...items); }
    add(item) { this.append(item); }
    prepend(...items) { this.children.unshift(...items); }
    replaceChildren(...items) { this.children = items; }
    querySelector() { return null; }
    contains(item) { return this === item || this.children.some((child) => child.contains(item)); }
    getAttribute(key) { return this[key] ?? null; }
    setAttribute(key, value) { this[key] = value; }
    focus() { document.activeElement = this; }
    select() { this.selected = this.value; }
    scrollIntoView() { this.revealed = true; }
    showModal() { this.open = true; }
    close() {
        this.open = false;
        this.dispatchEvent(new Event("close"));
    }
}

export const dialog = new Element("dialog");
export const content = new Element("div");
export const nodes = {
    panel: dialog, panelContent: content, panelTitle: new Element("h2"), panelSections: new Element("select"),
    close: new Element("button"),
};
dialog.append(content, nodes.close);
globalThis.Option = class extends Element {
    constructor(text, value) { super("option"); this.textContent = text; this.value = value; }
};
globalThis.window = new EventTarget();
globalThis.document = Object.assign(new EventTarget(), {
    documentElement: { lang: "en" },
    createElement: (tag) => new Element(tag),
    createElementNS: (_, tag) => new Element(tag),
    getElementById: (id) => nodes[id],
});
