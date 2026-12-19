import { explanation } from "./messages.mjs";
import { issues, locationOf } from "./model.mjs";

const PAGE_SIZE = 12;
const categories = {
    all: ["全部", "All"],
    read: ["读取", "Read"],
    validation: ["校验", "Validation"],
    lost: ["损失", "Lost"],
    approximated: ["近似", "Approximate"],
    cosmetic: ["演出", "Cosmetic"],
    write: ["写出", "Write"],
};

function element(tag, value, style) {
    const node = document.createElement(tag);
    node.textContent = value;
    if (style) node.className = style;
    return node;
}

export function createReport($, t) {
    let selected = "all";
    let page = 0;
    let items = [];
    let loaded, result;

    function show() {
        const visible = selected === "all" ? items : items.filter((item) => item.kind === selected);
        const pages = Math.ceil(visible.length / PAGE_SIZE);
        $("page").textContent = (page + 1) + " / " + pages;
        $("pages").hidden = pages <= 1;
        $("prevPage").disabled = page === 0;
        $("nextPage").disabled = page === pages - 1;
        $("details").replaceChildren();
        for (const { kind, diagnostic } of visible.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE)) {
            const row = element("div", "", "row");
            const type = kind in categories ? kind : "all";
            const color = ["read", "validation", "write"].includes(kind) ? diagnostic.severity : type;
            const tag = element("span", t(...categories[type]), "kind " + color);
            tag.title = diagnostic.severity;
            row.append(tag, element("code", diagnostic.code), element("small", locationOf(diagnostic)));
            const issue = element("li", "");
            const note = t(explanation(diagnostic.code), undefined);
            issue.append(row, element("p", note || diagnostic.message));
            if (note) {
                const original = element("details", "");
                original.append(element("summary", "原始诊断"), element("p", diagnostic.message));
                issue.append(original);
            }
            $("details").append(issue);
        }
    }

    function refresh() {
        const summary = result?.report?.summary;
        const changed = Boolean(summary?.source_objects || summary?.target_objects);
        $("counts").hidden = !changed;
        if (changed) {
            for (const key of ["exact", "approximated", "lost", "cosmetic"]) $(key).textContent = summary[key];
            const counts = summary.source_objects + " → " + summary.target_objects;
            $("summary").textContent = t(
                "全谱转换对象 " + counts + "。准确转换按原对象计，其余按报告条目计。",
                counts + " objects. Exact counts source objects. Other totals count report entries.",
            );
        } else if (result) {
            $("summary").textContent = items.length
                ? t("未新增玩法。请核对以下诊断。", "No new playfield. Review the diagnostics below.")
                : t("未新增玩法，读写无诊断。", "No new playfield or diagnostics.");
        } else {
            $("summary").textContent = loaded
                ? t("转换后可查看差异。", "Convert to review changes.")
                : t("导入谱面后可查看诊断。", "Open a chart to view diagnostics.");
        }
        $("log").hidden = !items.length;
        $("filters").replaceChildren();
        for (const [key, label] of Object.entries(categories)) {
            const count = key === "all" ? items.length : items.filter((item) => item.kind === key).length;
            if (!count) continue;
            const button = element("button", t(...label) + " " + count);
            button.type = "button";
            button.setAttribute("aria-pressed", String(selected === key));
            button.onclick = () => {
                selected = key;
                page = 0;
                for (const sibling of $("filters").children) {
                    sibling.setAttribute("aria-pressed", String(sibling === button));
                }
                show();
            };
            $("filters").append(button);
        }
        show();
    }

    function set(opened, output) {
        loaded = opened;
        result = output;
        items = issues(opened, output);
        page = 0;
        selected = "all";
        refresh();
    }

    $("prevPage").onclick = () => { page--; show(); };
    $("nextPage").onclick = () => { page++; show(); };
    return { set, refresh };
}
