import { explanation } from "./messages.mjs";
import { cue, issues, locationOf, shiftText } from "./model.mjs";

const PAGE_SIZE = 12;
const categories = {
    all: ["全部", "All"],
    read: ["读取", "Read"],
    validation: ["校验", "Validation"],
    lost: ["损失", "Lost"],
    approximated: ["近似", "Approximate"],
    cosmetic: ["演出", "Cosmetic"],
    write: ["写出", "Write"],
    readback: ["成品", "Export check"],
};

function element(tag, value, style) {
    const node = document.createElement(tag);
    node.textContent = value;
    if (style) node.className = style;
    return node;
}

export function showCheck($, t, result, jump) {
    $("check").hidden = !result;
    if (!result) return;
    $("measures").hidden = $("checkInfo").hidden = !result.ok;
    $("checkError").hidden = result.ok;
    if (!result.ok) {
        const reason = result.error === "The selected difficulty was not exported"
            ? t("所选难度未写入此文件。", "The selected difficulty is missing from this file.") : result.error;
        $("checkError").textContent = t(
            "文件仍可下载，但未能核对成品。", "Download available. The export could not be checked. ",
        ) + reason;
        return;
    }

    const { before, after, starts, ends } = result.timing;
    const counts = (key) => before[key] + " → " + after[key];
    $("judged").textContent = counts("judged");
    for (const [id, shift] of Object.entries({ starts, ends })) {
        const value = $(id);
        value.textContent = shift ? shiftText(shift.delta_seconds) : "—";
        const at = cue(shift);
        if (at === undefined) continue;
        const button = element("button", value.textContent);
        button.type = "button";
        button.title = t("在写出前与成品画面中定位", "Seek in the before-encoding and export views");
        button.append(element("small", "#" + shift.rank));
        button.onclick = () => jump(at);
        value.replaceChildren(button);
    }
    const notes = [];
    if (before.judged !== after.judged) {
        notes.push(t("判定音符数不同，无法按顺序核对时间。", "Counts differ, so timing ranks cannot be compared."));
    } else if (!before.judged) {
        notes.push(t("没有可核对的判定音符。", "No judged notes to compare."));
    } else {
        notes.push(t(
            "起点、终点分别按时间排序后比较，正值表示成品较晚。",
            "Starts and ends are ranked separately by time. Positive shifts mean a later time in the export.",
        ));
    }
    if (before.fake || after.fake) notes.push(t("假音符 ", "Fake notes ") + counts("fake") + t("。", "."));
    if (before.raw || after.raw) notes.push(t("未解析 ", "Unparsed ") + counts("raw") + t("。", "."));
    notes.push(t("请在目标播放器中复核。", "Verify in the target player."));
    $("checkInfo").textContent = notes.join("  ");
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
            const color = ["read", "validation", "write", "readback"].includes(kind) ? diagnostic.severity : type;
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
