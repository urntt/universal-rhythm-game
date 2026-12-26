// Summaries by stable diagnostic code. Preserve the library's full message and object details alongside each hint.
const conversion = new Map(Object.entries({
    bpm_factor_ignored: "使用原始拍位，忽略判定线的 BPM 倍率。",
    break_lost: "目标玩法无法完整保留绝赞或 EX 属性。",
    break_to_flick: "绝赞音符映射为 Flick。",
    drag_covered: "相应按键已被按住，省略重复的 Drag。",
    drag_to_ex_tap: "Drag 映射为保护 Tap。",
    drags_to_hold: "同列的连续 Drag 合并为 Hold 或 Tap。",
    drags_to_slide: "按连续 Drag 的路径生成 Slide。",
    fake_dropped: "圆环式不保留假音符。",
    firework_lines: "用额外判定线模拟烟花。",
    firework_lost: "目标玩法未保留烟花演出。",
    flick_to_tap: "Flick 按当前映射设置转为 Tap。",
    key_taken: "原键位被占用，音符已移至最近的空闲键位。",
    line_animation_lost: "圆环式没有移动判定线，改用音符判定时的画面位置。",
    line_controls_lost: "圆环式无法还原判定线的控制曲线。",
    line_looks_lost: "判定线外观无法完整保留。",
    line_speed_mapped: "判定线速度已映射为圆环式的速度变化。",
    lines_merged: "多条判定线合并到一个圆环上。",
    mine_dropped: "目标玩法没有对应的地雷音符，已略过。",
    no_free_key: "八个键位均已占用，无法安排该音符。",
    note_looks_lost: "音符的外观或朝向无法完整保留。",
    note_speed_mapped: "音符变速已映射为判定线速度事件。",
    position_to_key: "按音符位置选取最近的圆环键位。",
    raw_dropped: "无法转换保留的原始文本。",
    slide_flick: "在 Slide 的指定位置加入 Flick。",
    slide_speed_lost: "目标玩法无法保留 Slide 变速。",
    slide_thinned: "Slide 采样点超过上限，已保留端点并加大 Drag 间距。",
    slide_to_drags: "以沿路径分布的 Drag 模拟 Slide。",
    star_spin: "用单独旋转的判定线模拟星星旋转。",
    star_tap: "星星头改为普通 Tap。",
    touch_converge: "用汇聚的假音符模拟 Touch 的收拢效果。",
    touch_to_line_note: "Touch 已映射为判定线式音符。",
}));

const exportsByCode = new Map(Object.entries({
    no_music: "未找到音乐，导出的谱面包可能无法在目标播放器中播放。",
    missing_music: "请添加音轨并重新转换，以便在播放器中试听。",
    missing_resource: "找不到引用的资源，写出时已略过该文件。",
    assigned_difficulty: "已为谱面分配 Simai 难度位置。",
    offset: "请核对目标格式中的起始偏移。",
    speed_changes: "目标格式无法完整保留变速。",
    line_looks: "目标格式无法完整还原判定线外观。",
    note_looks: "目标格式无法完整还原音符外观。",
    time_rounded: "目标格式的时间精度有限，已取整。",
    beat_rounded: "部分拍位无法精确表示，已取近似值。",
    fake_notes: "目标格式无法完整保留假音符。",
    line_length: "判定线长度可能与原谱不同。",
    speed_tween: "速度渐变已改为分段变化。",
    tempo: "变速谱按实际时间换算到目标格式的节拍。",
    easing: "缓动曲线已用线性分段近似。",
    parent: "目标格式无法直接保留父子判定线关系。",
}));

export function explanation(code) {
    const [area, family, detail] = code.split(".");
    if (area === "convert") return conversion.get(family);
    if (family === "export" || family === "pack") return exportsByCode.get(detail);
    if (code === "wasm.missing_resource") return "未读到引用的资源，可以补充同名媒体文件。";
    if (code === "pez.missing_resource") return "PEZ 中缺少声明的媒体文件。请核对包内相对路径或一并选择同名文件。";
    if (code === "wasm.unreadable_resource") return "包内资源读取或校验失败。请重新选择完整谱包，或一并选中同名替换文件。";
    if (code === "urc.source.restored") return "包内谱面未被修改，已恢复其中保存的原谱。";
    if (code === "urc.source.invalid") return "无法读取或校验包内原谱，已使用成品。需要原谱时，请重新选择完整的谱包。";
    if (code === "urc.source.outdated") return "包内原谱与所选谱面不符，已使用成品。";
    return undefined;
}

export function problem({ action, message }, t) {
    if (action === "drop") return t("一次请拖入一份谱面及其媒体文件。", "Drop one chart and its media at a time.");
    if (action === "cancel") return t("已取消，可以重新读取。", "Cancelled. Retry to reopen the file.");
    if (message === "lane_width") return t("键宽必须大于零。", "Lane width must be positive.");
    if (message === "samples") return t("缺少样谱，仍可选择自己的文件。", "Samples missing. Choose a file.");
    if (message.startsWith("Cannot read packaged resource:")) {
        return t(explanation("wasm.unreadable_resource"), "") + message;
    }
    if (message.includes("cannot decompress")) {
        return t("当前浏览器无法解压离线模块，请用更新的浏览器打开。", message);
    }
    if (message.includes("strict conversion stopped")) {
        const code = message.match(/\[(convert\.[a-z_]+)\]/)?.[1];
        const hint = code && explanation(code);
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
