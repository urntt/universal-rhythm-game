// Keep whole rows together in both the one- and two-column library layouts.
const GROUP = 4;
// Small results can use the native grid without observers.
const WINDOW_FROM = GROUP * 8;

function align(card, fraction) {
    const bounds = card.getBoundingClientRect();
    window.scrollBy(0, bounds.top - fraction * bounds.height);
}

export class SongGrid {
    #grid;
    #entries;
    #card;
    #live = new Map();
    #heights;
    #starts;
    #width;
    #position;
    #observer;
    #request;

    constructor(grid, entries, card) {
        this.#grid = grid;
        this.#entries = entries;
        this.#card = card;
        grid.replaceChildren();
        grid.setAttribute("role", "list");
        if (entries.length < WINDOW_FROM) {
            for (let i = 0; i < entries.length; ++i) grid.append(this.#item(i));
            return;
        }
        const count = Math.ceil(entries.length / GROUP);
        this.#heights = new Float64Array(count);
        this.#starts = new Float64Array(count + 1);
        this.#observer = new ResizeObserver(this.#schedule);
        this.#observer.observe(grid);
        this.#insert(0, null);
        this.#layout();
        window.addEventListener("scroll", this.#schedule, { passive: true });
        window.addEventListener("resize", this.#schedule);
        grid.addEventListener("focusin", this.#layout);
    }

    close() {
        if (!this.#observer) return;
        this.#observer.disconnect();
        this.#observer = undefined;
        window.removeEventListener("scroll", this.#schedule);
        window.removeEventListener("resize", this.#schedule);
        this.#grid.removeEventListener("focusin", this.#layout);
        cancelAnimationFrame(this.#request);
    }

    #item(i) {
        const box = this.#card(this.#entries[i]);
        box.setAttribute("role", "listitem");
        box.setAttribute("aria-setsize", this.#entries.length);
        box.setAttribute("aria-posinset", i + 1);
        return box;
    }

    #insert(index, before) {
        const group = document.createElement("div");
        group.className = "song-group";
        group.setAttribute("role", "presentation");
        const start = index * GROUP;
        for (let i = start; i < Math.min(this.#entries.length, start + GROUP); ++i) group.append(this.#item(i));
        this.#grid.insertBefore(group, before);
        this.#live.set(index, group);
        this.#observer.observe(group);
        return group;
    }

    #schedule = () => {
        if (!this.#observer) return;
        this.#request ??= requestAnimationFrame(() => {
            this.#request = undefined;
            this.#layout();
        });
    };

    #at(y) {
        let low = 0;
        let high = this.#heights.length;
        while (high - low > 1) {
            const mid = Math.floor((high + low) / 2);
            if (this.#starts[mid] <= y) low = mid;
            else high = mid;
        }
        return low;
    }

    #layout = () => this.#update();

    #update(extra = -1) {
        const rect = this.#grid.getBoundingClientRect();
        if (!rect.width) return;
        const gap = parseFloat(getComputedStyle(this.#grid).rowGap);
        const y = window.scrollY;
        const root = document.documentElement;
        const atBottom = y > 0 && y + window.innerHeight >= root.scrollHeight - 1;
        const top = -rect.top;
        const anchor = this.#width ? this.#at(top) : 0;
        const previous = this.#starts[anchor];
        // Use the first group as the initial estimate. Relearn the heights after
        // a width change and as long titles, difficulty rows and fonts settle.
        let changed = this.#width !== rect.width;
        const restore = changed && this.#position;
        if (changed) {
            this.#width = rect.width;
            this.#heights.fill(this.#live.get(0).getBoundingClientRect().height + gap);
        }
        const last = this.#heights.length - 1;
        const groups = new Set([0, last]);
        for (const [i, node] of this.#live) {
            const height = node.getBoundingClientRect().height + gap;
            if (height !== this.#heights[i]) {
                this.#heights[i] = height;
                changed = true;
            }
            // Keep the focused node and both Tab destinations, even when the
            // pointer has scrolled to a different part of the library.
            if (node.contains(document.activeElement)) {
                for (let j = Math.max(i - 1, 0); j <= Math.min(i + 1, last); ++j) groups.add(j);
            }
        }
        if (changed) {
            for (let i = 0; i <= last; ++i) this.#starts[i + 1] = this.#starts[i] + this.#heights[i];
        }
        const adjustment = this.#starts[anchor] - previous;
        const first = this.#at(top + adjustment - window.innerHeight);
        const end = this.#at(top + adjustment + 2 * window.innerHeight);
        for (let i = first; i <= end; ++i) groups.add(i);
        if (restore) groups.add(Math.floor(restore.index / GROUP));
        if (extra >= 0 && extra <= last) groups.add(extra);
        for (const [i, node] of this.#live) {
            if (groups.has(i)) continue;
            this.#observer.unobserve(node);
            this.#live.delete(i);
            node.remove();
        }
        // Leave existing nodes attached so their focus and pointer targets survive.
        let before = null;
        let next;
        for (const i of [...groups].sort((a, b) => b - a)) {
            if (before) {
                const margin = (this.#starts[next] - this.#starts[i + 1]) + "px";
                if (before.style.marginBlockStart !== margin) before.style.marginBlockStart = margin;
            }
            before = this.#live.get(i) ?? this.#insert(i, before);
            next = i;
        }
        // A shorter measured group can already have clamped the document scroll
        // position. Applying the difference again would move the last card away.
        if (restore) {
            const group = this.#live.get(Math.floor(restore.index / GROUP));
            align(group.children[restore.index % GROUP], restore.fraction);
        } else if (atBottom) window.scrollTo(0, root.scrollHeight);
        else if (adjustment) window.scrollTo(0, y + adjustment);
        this.#position = this.position();
    }

    // Remember a card, not its absolute document offset. Reflow can move every
    // preceding row, especially when switching between one and two columns.
    position() {
        if (!this.#entries.length || this.#grid.getBoundingClientRect().top >= 0) return;
        const groups = this.#observer ? this.#grid.children : [this.#grid];
        for (const group of groups) {
            if (group.getBoundingClientRect().bottom <= 0) continue;
            for (const card of group.children) {
                const bounds = card.getBoundingClientRect();
                if (bounds.top >= window.innerHeight) return;
                if (bounds.bottom > 0) {
                    const index = Number(card.getAttribute("aria-posinset")) - 1;
                    return { index, key: this.#entries[index].key, fraction: bounds.top / bounds.height };
                }
            }
        }
    }

    restore(position, y) {
        // A visit can change the recent order. The old index is only valid during reflow.
        const card = position && this.find(position.key);
        if (card) align(card, position.fraction);
        else window.scrollTo(0, y);
        if (this.#observer) this.#update();
    }

    find(key) {
        const i = this.#entries.findIndex(entry => entry.key === key);
        if (i < 0) return;
        if (!this.#observer) return this.#grid.children[i];
        const batch = Math.floor(i / GROUP);
        this.#update(batch);
        return this.#live.get(batch)?.children[i % GROUP];
    }
}
