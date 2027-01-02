// The catalog is embedded in a standalone page or prepared alongside the local browser bindings.
export function createMessages(catalog) {
    const explanation = (code) => Object.hasOwn(catalog, code) ? catalog[code] : undefined;
    return { explanation, problem: (issue, t) => describeProblem(issue, t, explanation) };
}

function describeProblem({ action, message, strictCode }, t, explanation) {
    if (action === "drop") return t(
        "一次请拖入一份谱面及其媒体文件。本次拖入未生效。",
        "Drop one chart and its media at a time. No files were replaced.",
    );
    if (action === "cancel") return t("已取消，可以重新读取。", "Cancelled. Retry to reopen the file.");
    if (message === "lane_width") return t("键宽必须大于零。", "Lane width must be positive.");
    if (message === "samples") return t("缺少样谱，仍可选择自己的文件。", "Samples missing. Choose a file.");
    if (message === "Worker stopped") {
        return t("转换模块已停止。点重试可重新读取原文件。", "Worker stopped. Retry to reopen the original file.");
    }
    if (message.startsWith("Cannot read packaged resource:")) {
        return t(explanation("wasm.unreadable_resource"), "") + message;
    }
    if (message === "This browser cannot decompress the offline module") {
        return t("当前浏览器无法解压离线模块，请用更新的浏览器打开。", message);
    }
    if (strictCode) {
        const hint = explanation(strictCode);
        const reason = t(
            "严格转换已停止。" + (hint ?? "") + "如接受这些差异，可改用其他策略。",
            "Strict mode stopped. Choose another strategy to allow changes.",
        );
        return reason + " " + message;
    }
    if (message.includes("cannot tell")) {
        return t("无法识别谱面，请手动选择读取格式。", "Select the input format manually. ") + message;
    }
    if (/^(Ambiguous|Duplicate) resource/.test(message)) {
        return t("同名资源无法区分。请移除附加文件并检查资源路径。", "Check duplicate file names. ") + message;
    }
    if (action === "preview") return t("预览失败。", "Preview unavailable. ") + message;
    return (action === "read" ? t("读取失败。", "Could not open chart. ") : t("转换失败。", "Conversion failed. "))
        + message;
}
