"use strict";

// A plain script also works under file:// where module imports may require an HTTP origin.
const reviewApi = (() => {
    const scope = "urg.player-review/1";
    const answers = new Map([["pending", "未测"], ["same", "一致"], ["acceptable", "可接受"], ["issue", "有问题"]]);
    const groups = [
        ["Simai → 判定线", "lines", [
            ["simai-presentation-pez", "表现优先"],
            ["simai-gameplay-pez", "玩法优先"],
            ["simai-best-pez", "尽可能还原"],
        ]],
        ["RPE → 圆环", "ring", [["rpe-ring-adx", "AstroDX"], ["rpe-ring", "Simai 文件夹"]]],
        ["判定线 · 原玩法", "lines", [
            ["rpe-pez", "RPE 编码"], ["rpe-pec-pez", "PEC 编码"],
            ["rpe-pgr-pez", "PGR 编码"], ["rpe-pbc-pez", "PBC 编码"],
        ]],
        ["圆环 · 原玩法", "ring", [["simai-adx", "AstroDX"], ["simai-again", "Simai 文件夹"]]],
    ];
    const order = groups.flatMap(([, , items]) => items.map(([id]) => id));
    const topics = ["time", "notes", "motion", "media"];
    const limits = { player: 80, version: 80, device: 150, memo: 3000 };
    const maxBytes = 512 * 1024;

    function reviewKey(item) {
        return [scope, item.id, item.fingerprint].join("/");
    }

    function cleanReview(item, input) {
        if (!input || input.id !== item.id || item.fingerprint !== input.fingerprint) {
            throw new Error("记录与当前谱面文件不匹配");
        }
        const record = { id: item.id, fingerprint: item.fingerprint, answers: {} };
        for (const [key, limit] of Object.entries(limits)) {
            if (typeof input[key] !== "string" || input[key].length > limit) {
                throw new Error("记录字段无效或过长");
            }
            record[key] = input[key];
        }
        for (const key of topics) {
            const answer = input.answers?.[key];
            if (!answers.has(answer)) throw new Error("记录中有无法识别的核对结果");
            record.answers[key] = answer;
        }
        return record;
    }

    function status(record) {
        if (!record) return { text: "待实测", className: "", done: false };
        const done = Boolean(record.player.trim() && record.version.trim() &&
            topics.every(key => record.answers[key] !== "pending"));
        const issue = topics.some(key => record.answers[key] === "issue");
        if (!done && issue) return { text: "记录中 · 有问题", className: "issue", done };
        if (!done) return { text: "记录中", className: "partial", done };
        if (issue) return { text: "已实测 · 有问题", className: "issue", done };
        return { text: "已实测", className: "done", done };
    }

    function decode(input, cases) {
        if (input?.schema !== scope || !Array.isArray(input.records) || input.records.length > cases.length) {
            throw new Error("请选择本页导出的 JSON 记录");
        }
        const pending = new Map();
        for (const raw of input.records) {
            const item = cases.find(item => item.id === raw?.id);
            if (!item || pending.has(item)) throw new Error("记录中有未知或重复的谱面");
            pending.set(item, cleanReview(item, raw));
        }
        return pending;
    }

    function encode(version, records) {
        const output = { schema: scope, version, records: Array.from(records.values()) };
        return JSON.stringify(output, null, 2) + "\n";
    }

    function merge(input, cases, records, save) {
        // Validate the entire file before changing storage. Never replace a local observation, even a draft.
        const pending = decode(input, cases);
        let added = 0;
        for (const [item, review] of pending) {
            if (records.has(item.id)) continue;
            save(item, review);
            added++;
        }
        return { added, kept: pending.size - added };
    }

    return { answers, groups, limits, maxBytes, order, topics, reviewKey, cleanReview, status, encode, merge };
})();

if (typeof module !== "undefined" && module.exports) module.exports = reviewApi;
