import { fileSize, locationOf, shiftText } from "./model.mjs";
import { button, download, el, keyboardTrigger, t } from "./ui.mjs";
import { explanations } from "./messages.mjs";

// Build only the first few rows until the user asks for more, even for a dense converted chart.
function disclosure(title, items, render) {
    const details = el("details");
    const list = el("ol");
    let index = 0;
    const more = button(t("显示更多", "Show more"), () => {
        const first = index;
        append();
        const row = list.children[first];
        if (!row) return;
        // Focus the row so a held Enter cannot trigger its download before the user tabs into it.
        row.tabIndex = -1;
        row.focus({ preventScroll: true });
        row.scrollIntoView({ block: "start" });
    });
    function append() {
        const end = Math.min(index + 40, items.length);
        for (; index < end; index++) list.append(render(items[index]));
        more.hidden = index === items.length;
    }
    details.append(el("summary", title + " · " + items.length), list, more);
    details.ontoggle = () => { if (details.open && !index) append(); };
    return details;
}

export function diagnostics(title, items) {
    return disclosure(title, items, (item) => {
        const diagnostic = item.diagnostic ?? item;
        const line = el("li");
        const scope = [item.kind ?? diagnostic.severity, diagnostic.code, locationOf(diagnostic)];
        line.append(el("strong", scope.filter(Boolean).join(" · ")));
        const translated = Object.hasOwn(explanations, diagnostic.code) && t(explanations[diagnostic.code], "");
        if (translated) {
            const original = el("details");
            original.append(el("summary", "原始诊断"), el("p", diagnostic.message));
            line.append(el("p", translated), original);
        } else {
            line.append(el("p", diagnostic.message));
        }
        return line;
    });
}

function shifts(comparison, play, index) {
    const { chart, written, field, timing } = comparison;
    const { before, after, starts, ends } = timing;
    const row = el("div", undefined, "verification");
    const layout = field === "lines" ? t("下落", "Falling") : t("圆环", "Ring");
    const label = (chart === written ? chart : chart + " → " + written) + " · " + layout;
    row.setAttribute("role", "group");
    row.setAttribute("aria-label", label);
    row.append(el("strong", label));
    row.append(el("span", t("计分音符", "Scoring notes") + " " + before.judged + " → " + after.judged),
        el("span", t("假音符", "Fake") + " " + before.fake + " → " + after.fake));
    if (!starts || !ends) {
        row.append(el("span", t("数量不同或为空，无法按顺序比对", "Empty or unequal counts, timing not compared")));
    } else {
        for (const [key, shift] of [["start", starts], ["end", ends]]) {
            // This is the exported chart itself, so seek to its exact time, including pre-roll.
            const label = key === "start" ? t("起点", "Start") : t("终点", "End");
            const text = label + " " + shiftText(shift.delta_seconds) + " · #" + shift.rank;
            const jump = button(text, (event) => play(event, written, shift.after_seconds, field), "play");
            jump.id = `preview-${index}-${key}`;
            row.append(jump);
        }
    }
    return row;
}

export function outcome(output, open, unpack) {
    const { file, report, html, check } = output;
    const { name, files } = file;
    const play = (event, id, at, field) => open(file, id, at, { field, trigger: keyboardTrigger(event) });
    const box = el("section", undefined, "surface job outcome");
    box.id = "converted";
    box.setAttribute("aria-live", "polite");
    box.append(el("h2", name + " · " + fileSize(files[0].data.length)));
    const commands = el("div", undefined, "row");
    const preview = button(t("打开成品", "Preview output"), play, "play", "primary");
    preview.id = "previewOutput";
    commands.append(preview, button(t("保存文件", "Save file"), () => download(name, files[0].data), "save", "secondary"));
    if (/\.(?:pez|adx|urc)$/i.test(name)) {
        commands.append(button(t("解包成品", "Unpack output"), () => unpack(file), "folder", "secondary"));
    }
    const saveReport = () => download(name + ".report.json", JSON.stringify(report, null, 4), "application/json");
    commands.append(button(t("报告 JSON", "JSON report"), saveReport, "save"));
    if (html) {
        commands.append(button(t("报告 HTML", "HTML report"),
            () => download(name + ".report.html", html, "text/html"), "save"));
    }
    box.append(commands);
    if (check.error) {
        box.append(el("p", t("回读失败。", "Readback failed. ") + check.error, "job-state"));
    } else {
        box.append(el("p", t(
            "实际成品与编码前的时间对照。起点和终点分别排序，显示最大偏移，可点击定位。",
            "File vs. pre-encoding timing. Starts and ends are sorted separately. Select a shift to preview it.",
        )));
        for (const [index, comparison] of check.charts.entries()) box.append(shifts(comparison, play, index));
        if (check.diagnostics.length) {
            box.append(diagnostics(t("回读校验", "Readback diagnostics"), check.diagnostics));
        }
    }
    const { exact, approximated, lost, cosmetic, source_objects, target_objects } = report.summary;
    if (source_objects || target_objects || report.entries.length) {
        const headline = t(
            `原样 ${exact} · 近似 ${approximated} · 丢失 ${lost} · 外观变化 ${cosmetic}`,
            `${exact} exact · ${approximated} approximated · ${lost} lost · ${cosmetic} cosmetic`,
        );
        box.append(el("strong", source_objects + " → " + target_objects + "  /  " + headline));
        if (report.entries.length) box.append(diagnostics(t("转换明细", "Changes"), report.entries));
    }
    if (report.diagnostics.length) {
        box.append(diagnostics(t("读写诊断", "Reader and writer diagnostics"), report.diagnostics));
    }
    return box;
}

export function unpacked(extraction, saveEntry) {
    const { name, files } = extraction;
    const box = el("section", undefined, "surface job outcome");
    box.id = "extracted";
    const list = disclosure(t("包内文件", "Archive contents"), files, (file) => {
        const item = el("li");
        const save = () => saveEntry(extraction, file.name);
        item.append(button(file.name, save, "save"), el("small", fileSize(file.size)));
        return item;
    });
    list.open = true;
    box.append(el("h2", t("已解包", "Unpacked") + " · " + name), el("p", t(
        "已校验全部文件。选择文件后从包中读取原内容，下载时使用最后一级文件名。",
        "All files verified. Select a file to read it from the archive and save it under its last path component.",
    )), list);
    return box;
}
