import * as db from "./database.mjs";
import options from "./options.mjs";
import { SkinAudio } from "./skin-audio.mjs";
import { $, act, button, choice, el, onPanelClose, panel, panelVisit, row, slider, t, tip } from "./ui.mjs";

function issue(error) {
    const messages = {
        "skin-invalid": ["无法读取，请选一份有效的皮肤包", "Select one valid play-skin archive."],
        "skin-folder": ["请选择一个完整的皮肤文件夹", "Choose one complete skin folder."],
        "skin-empty": ["没有可用的游玩素材", "No usable play assets."],
        "skin-size": ["资源过大，请减少图片尺寸或移除不用的包", "Use smaller images or remove unused packs."],
        "skin-name": ["请使用不重复的名称，最多 48 个字符", "Choose a unique name up to 48 characters."],
        "skin-settings": ["皮肤设置无效，请检查后重试", "Check the skin settings and try again."],
    };
    return Object.hasOwn(messages, error.message) ? Error(t(...messages[error.message])) : error;
}

// One worker owns the atomic composition for the visible preview. Changes are serialized so an old
// completion can never replace a newer selection. A failed write restores the previous composition.
export class LocalSkins {
    #client;
    #revision = 0;
    #busy = false;
    #change;
    #grades;
    status;
    sheet;
    audio = new SkinAudio();
    missing = [];

    constructor(client, change, grades) {
        this.#grades = grades;
        this.#client = client;
        this.#change = change;
    }

    accept(state) {
        if (state.changed) this.sheet = state.sheet;
        delete state.sheet;
        this.status = state;
        this.audio = new SkinAudio(state, this.audio);
        return this.audio.ready;
    }

    async #install(file) {
        const bytes = new Uint8Array(await file.arrayBuffer());
        return this.#client.call("skinInstall", { bytes }, [bytes.buffer]);
    }

    async restore(signal, reload = false) {
        let saved;
        try {
            saved = await db.skinState();
        } catch (error) {
            if (reload) throw error;
            // Reading the chart must still work with site storage disabled.
            return;
        }
        if (!saved) return;
        // Until the saved book has been applied, do not let an edit replace unreadable preferences.
        this.#revision = null;
        this.missing = [];
        if (reload) {
            for (const { id } of this.status?.packs ?? []) await this.#client.call("skinRemove", { id });
        }
        for (const id of saved.ids) {
            signal?.throwIfAborted();
            try {
                const file = await db.skinFile(id);
                const installed = await this.#install(file);
                if (installed.id !== id) {
                    if (!saved.ids.includes(installed.id)) await this.#client.call("skinRemove", { id: installed.id });
                    this.missing.push(id);
                }
            } catch {
                this.missing.push(id);
            }
        }
        signal?.throwIfAborted();
        await this.accept(await this.#client.call("skin", { book: saved.book }));
        this.#revision = saved.revision;
    }

    async reload() {
        return this.#run(async () => {
            await this.restore(undefined, true);
            this.#change(this);
        });
    }

    async #apply(params) {
        const result = await this.#client.call("skin", { ...params, grades: this.#grades?.() });
        if (result.conflict) return result.conflict;
        const ready = this.accept(result);
        this.#change(this);
        await ready;
    }

    async #run(task) {
        if (this.#busy) throw Error(t("请等待当前皮肤操作完成", "Wait for the current skin change."));
        this.#busy = true;
        try {
            return await task();
        } catch (error) {
            throw issue(error);
        } finally {
            this.#busy = false;
        }
    }

    async open() {
        // Speed and auto-play changes can change which overlapping Touch borders are used.
        // The worker reuses the composed atlas and sounds when the current mix is unchanged.
        await this.#run(() => this.#apply({}));
        await this.audio.ready;
    }

    async edit(edit) {
        return this.#run(async () => {
            const book = this.status.book;
            const conflict = await this.#apply({ edit });
            if (conflict) return conflict;
            try {
                this.#revision = await db.saveSkins(this.#revision, this.status.book);
            } catch (error) {
                await this.#apply({ book });
                throw error;
            }
        });
    }

    async install(source) {
        return this.#run(async () => {
            let file = source;
            let installed;
            if (Array.isArray(source)) {
                const entries = source.map(item => [item.webkitRelativePath, item]);
                const result = await this.#client.call("skinFolder", { entries });
                file = new Blob([result.bytes], { type: "application/zip" });
                installed = result.installed;
            } else {
                if (file.size > 128 * 1024 * 1024) throw Error("skin-size");
                installed = await this.#install(file);
            }
            if (this.status.packs.some((pack) => pack.id === installed.id)) return installed;
            try {
                await this.#apply({});
                const add = { id: installed.id, file: file.slice() };
                this.#revision = await db.saveSkins(this.#revision, this.status.book, add);
                this.missing = this.missing.filter((id) => id !== installed.id);
                return installed;
            } catch (error) {
                await this.#client.call("skinRemove", { id: installed.id });
                await this.#apply({});
                throw error;
            }
        });
    }

    async remove(id) {
        return this.#run(async () => {
            this.#revision = await db.saveSkins(this.#revision, this.status.book, null, id);
            this.missing = this.missing.filter((key) => key !== id);
            await this.#client.call("skinRemove", { id });
            await this.#apply({});
        });
    }
}


function label(key) {
    const labels = {
        whole: ["整套", "Whole skin"], notes: ["音符", "Notes"], tracks: ["轨迹", "Tracks"],
        special_notes: ["特殊音符", "Special notes"], judgement_areas: ["判定区", "Judgment areas"],
        judgement_text: ["判定文字", "Judgment text"], effects: ["打击特效", "Hit effects"],
        hit_sounds: ["打击音", "Hit sounds"],
        global: ["全局", "Global"], playfield: ["当前玩法", "This playfield"], chart: ["当前难度", "This chart"],
    };
    if (Object.hasOwn(options.skinParts, key)) return t(...options.skinParts[key]);
    return Object.hasOwn(labels, key) ? t(...labels[key]) : key[0].toUpperCase() + key.slice(1);
}

function scopeLabel(scope) {
    if (scope === "whole") return label("whole");
    if (scope.component) return t("分组", "Group") + " · " + label(scope.component);
    if (scope.part) return t("部件", "Part") + " · " + label(scope.part);
    const { part, variant } = scope.variant;
    const words = options.skinVariants[variant];
    return label(part) + " · " + (words ? t(...words) : label(variant));
}

const hint = (text) => el("p", text, "hint");
const presetName = (name) => name || t("初始预设", "Initial preset");
const packName = (pack) => pack.metadata.name || pack.metadata.format + " · " + pack.id.slice(0, 6);
const title = () => t("游玩皮肤", "Play skins");

function promptConflict(conflict, retry, cancel) {
    const count = conflict.settings.length;
    const items = count === 1 ? "1 custom choice affects" : count + " custom choices affect";
    const objects = conflict.affected === 1 ? "1 object" : conflict.affected + " objects";
    const text = t(`有 ${count} 项单独设置，涉及当前谱面的 ${conflict.affected} 个对象。`,
        `${items} ${objects} in this chart.`);
    const list = el("ul", undefined, "skin-conflicts");
    for (const scope of conflict.settings) list.append(el("li", scopeLabel(scope)));
    panel(t("保留单独设置？", "Keep individual choices?"), [
        el("p", text), list,
        button(t("保留单独设置", "Keep individual choices"), () => retry("keep"), "", "primary"),
        button(t("一并替换", "Replace together"), () => retry("replace")),
        button(t("取消", "Cancel"), cancel),
    ], true);
}

function assignPanel(local, refresh, target) {
    const { status } = local;
    const { presets } = status.book;
    const names = ["", ...Object.keys(presets).filter(Boolean)];
    const name = el("input");
    name.type = "text";
    name.maxLength = 48;
    name.placeholder = t("新预设名称", "New preset name");
    tip(name, name.placeholder);
    const allowed = ["global", "playfield", ...(status.canAssignChart ? ["chart"] : [])];
    const save = async (action, value) => {
        const current = panelVisit();
        await local.edit({ action, name: value, target });
        if (current()) refresh();
    };
    const use = value => save("use", value);
    const assigned = status.assigned[target];
    panel(t("管理预设", "Manage presets"), [
        hint(t("单谱优先，其次是玩法和全局。编辑预设会影响使用它的所有谱面。",
            "Chart overrides playfield, then global. Edits apply everywhere this preset is used.")),
        choice(t("应用范围", "Apply to"), allowed.map((key) => [key, label(key)]), target,
            (value) => assignPanel(local, refresh, value)),
        ...names.map((key) => button(presetName(key) + (key === assigned ? " ✓" : ""), () => use(key),
            "", key === assigned ? "primary" : "")),
        ...(target === "global" ? [] : [button(t("恢复继承", "Follow parent"), () => use(null),
            "", assigned === null ? "primary" : "")]),
        row(t("独立副本", "Separate copy"), name),
        button(t("复制当前预设并应用", "Copy current preset and apply"), () => save("copy", name.value)),
        button(t("返回", "Back"), refresh),
    ], true);
}

function packDetails(local, pack, refresh) {
    const { metadata, invalid, slots, skipped, id } = pack;
    const credit = [metadata.author, metadata.license, metadata.format.toUpperCase()].filter(Boolean).join(" · ");
    const show = (slot) => scopeLabel({ variant: slot });
    panel(packName(pack), [
        hint(credit),
        el("strong", t("识别的素材", "Recognized assets") + " · " + slots.length),
        hint(slots.map(show).join(" / ")),
        ...(invalid.length ? [hint(t("无法使用 ", "Unavailable ") + invalid.map(show).join(" / "))] : []),
        ...(skipped ? [hint(t(`跳过 ${skipped} 个不安全路径或链接`, `Skipped ${skipped} unsafe paths or links.`))] : []),
        hint(t("只移除本地副本。重新安装相同文件会恢复预设中的选择。",
            "Only the local copy is removed. Reinstall the same file to restore your choices.")),
        button(t("移除本地副本", "Remove local copy"), async () => {
            const current = panelVisit();
            await local.remove(id);
            if (current()) refresh();
        }),
        button(t("返回", "Back"), refresh),
    ], true);
}


const sourceTitle = () => t("素材来源", "Asset sources");
const problemLabel = (problem) => ({
    missing: t("缺件", "Missing"), invalid: t("无效", "Invalid"),
    incompatible: t("不兼容", "Incompatible"), uninstalled: t("未安装", "Not installed"),
})[problem];

function sourcesPanel(player, showPack, back, active) {
    const { skins: local, mixer } = player;
    let trial;
    function display(focus) {
        if (!active()) return;
        const { profile, sounds } = local.status;
        const choices = [["chart", t("谱面优先", "Chart first")], ["player", t("玩家优先", "Player first")]];
        const control = (component, name) => {
            const options = component ? [["", t("跟随默认", "Follow default")], ...choices] : choices;
            const { priority } = profile;
            const value = component ? priority.components[component] ?? "" : priority.prefer;
            const id = component || "default";
            const option = choice(name, options, value, async (next) => {
                try {
                    await local.edit({ action: "priority", component, prefer: next || null });
                } finally {
                    if (option.isConnected) display(id);
                }
            });
            option.querySelector("select").id = "priority-" + id;
            return option;
        };
        const rows = [
            control(null, t("默认顺序", "Default order")),
            control("hit_sounds", label("hit_sounds")),
            hint(t("每个音符单独选择。首选缺失时用另一方，两者都缺时用内置音。",
                "Each note uses the preferred recording, then the other source, then a built-in tone.")),
        ];
        const report = mixer.skinSoundReport(player.info.sounds);
        for (const sound of sounds) {
            const role = label(sound.slot.part);
            const count = report.find((x) => x.code === sound.code);
            const name = sound.id ? showPack(sound.id) : t("内置", "Built in");
            rows.push(el("strong", role + " · " + name));
            if (sound.problem) rows.push(hint(problemLabel(sound.problem)));
            if (count) {
                const { chart, player, builtin, damaged } = count;
                rows.push(hint(t(`谱面 ${chart} · 玩家 ${player} · 内置 ${builtin}`,
                    `Chart ${chart} · Player ${player} · Built in ${builtin}`)));
                if (damaged) rows.push(hint(t(`其中 ${damaged} 声谱面音无法播放`,
                    `Unavailable chart recordings on ${damaged} cues`)));
            } else rows.push(hint(t("当前谱面未使用", "Unused in this chart")));
            if (sound.buffer) {
                rows.push(button(t("试听 ", "Listen to ") + role, () => {
                    trial?.abort();
                    const current = trial = new AbortController();
                    onPanelClose(() => current.abort(), current.signal);
                    return mixer.previewSkinSound(sound, current.signal);
                }));
            }
        }
        const lines = local.status.lines;
        if (lines.details.length) {
            rows.push(control("judgement_areas", label("judgement_areas")));
            const selected = local.status.counts.find(({ slot }) => slot.part === "judgement_line");
            if (selected?.id) {
                const detail = selected.problem ? " · " + problemLabel(selected.problem) : "";
                rows.push(hint(label("judgement_line") + " · " + showPack(selected.id) + detail));
            }
            const { chart, player, builtin, damaged, details } = lines;
            rows.push(hint(t(`谱面 ${chart} · 玩家 ${player} · 内置 ${builtin}`,
                `Chart ${chart} · Player ${player} · Built in ${builtin}`)));
            if (damaged) rows.push(hint(t(`谱面贴图不可用 · ${damaged}`, `Unavailable chart images · ${damaged}`)));
            const source = { chart: t("谱面", "Chart"), player: t("玩家", "Player"), default: t("内置", "Built in") };
            const group = el("details", undefined, "skin-details");
            group.id = "lineSources";
            group.append(el("summary", t("判定线明细", "Line details")));
            for (const entry of details) {
                const name = t("判定线 ", "Line ") + entry.line + " · " + source[entry.source];
                const reason = entry.problem ? t(" · 谱面 ", " · Chart ") + problemLabel(entry.problem) : "";
                group.append(hint(name + reason));
            }
            if (details.length < chart + player + builtin) {
                group.append(hint(t("仅列出部分判定线", "Showing a subset of lines")));
            }
            rows.push(group);
        }
        rows.push(button(t("返回", "Back"), () => { trial?.abort(); back(); }));
        panel(sourceTitle(), rows, true);
        if (focus) $("priority-" + focus)?.focus({ preventScroll: true });
    }
    display();
}

function sizeEditor(local, component, value, name, refresh) {
    const control = slider(name, value, () => {}, 25, 200);
    const input = control.querySelector("input");
    input.onchange = act(async () => {
        try {
            await local.edit({ action: "scale", component, percent: input.valueAsNumber });
        } catch (error) {
            if (input.isConnected) refresh();
            throw error;
        }
    });
    return control;
}

// The player remains visible in the quick overlay. No command here controls chart transport.
export async function skinPanel(player, back) {
    const local = player.skins;
    const session = player.chartSession;
    const active = () => local === player.skins && session === player.chartSession && $("panel").open;
    const origin = panelVisit();
    await local.open();
    if (!active() || !origin()) return;
    let selected = 0;
    let packId;
    let installedName;
    const change = async (action) => {
        installedName = undefined;
        const current = panelVisit();
        const conflict = await local.edit(action);
        if (!active() || !current()) return;
        if (conflict) {
            promptConflict(conflict, (decision) => change({ ...action, decision }), display);
        } else display();
    };
    function display() {
        if (!active()) return;
        const { name, target, selections, packs, profile, counts } = local.status;
        const byId = new Map(packs.map((pack) => [pack.id, pack]));
        const missing = (id) => t("未安装", "Not installed") + " · " + id.slice(0, 6);
        const showPack = (id) => byId.has(id) ? packName(byId.get(id)) : missing(id);
        const scope = selections[selected] ?? selections[0];
        const available = scope.available.filter((id) => byId.has(id));
        if (!available.includes(packId)) {
            packId = available.includes(scope.selected) ? scope.selected : available[0];
        }
        const picker = el("input");
        picker.type = "file";
        picker.id = "skinFile";
        picker.hidden = true;
        picker.accept = ".urs,.zip,.adx,.prpr";
        const folder = el("input");
        folder.type = "file";
        folder.id = "skinFolder";
        folder.hidden = true;
        const fromFolder = "webkitdirectory" in folder;
        if (fromFolder) folder.webkitdirectory = true;
        picker.onchange = folder.onchange = act(async (event) => {
            const input = event.currentTarget;
            if (!input.files.length) return;
            const file = input === folder ? [...input.files] : input.files[0];
            input.value = "";
            const installed = await local.install(file);
            if (!active() || !input.isConnected) return;
            packId = installed.id;
            installedName = packName(installed);
            selected = 0;
            display();
        });
        const heading = el("div", undefined, "skin-heading");
        const preset = el("div");
        preset.append(el("small", label(target)), el("strong", presetName(name)));
        heading.append(preset, button(t("管理预设", "Presets"),
            () => assignPanel(local, () => { selected = 0; display(); }, target)));
        const source = scope.selected ? showPack(scope.selected) : t("内置", "Built in");
        const mode = scope.explicit ? t("单独指定", "Pinned") : t("跟随上级", "Inherited");
        const description = [scope.scope === "whole" ? t("基础皮肤", "Base") : mode, source];
        const caption = t("替换范围", "Replace");
        const scopes = choice(caption, selections.map(({ scope, count }, index) =>
            [index, scopeLabel(scope) + (count ? " · " + count : "")]), selected, (key) => {
            selected = Number(key);
            display();
            $("skinScope")?.focus({ preventScroll: true });
        });
        scopes.querySelector("select").id = "skinScope";
        const pick = button(t("应用所选素材", "Apply selection"), () => change({
            action: "pick", scope: scope.scope, id: packId, decision: "ask",
        }), "", "primary");
        pick.id = "applySkin";
        const choices = choice(t("资源包", "Pack"), available.map((id) => [id, showPack(id)]), packId,
            (id) => { packId = id; });
        choices.querySelector("select").id = "skinSource";
        const missingAssets = counts.filter(({ id, problem, count }) => count && id && problem);
        const fallback = missingAssets.map(({ slot, count, problem, replacement }) => {
            const cause = problemLabel(problem);
            const used = replacement ? scopeLabel({ variant: replacement }) : t("内置", "Built-in");
            return scopeLabel({ variant: slot }) + " × " + count + " · " + cause + " → " + used;
        });
        const details = el("details", undefined, "skin-details");
        details.append(el("summary", t("替代素材", "Fallback assets") + " · " + fallback.length));
        for (const line of fallback) details.append(hint(line));
        const rows = [
            heading,
            picker,
            button(t("安装本地皮肤包", "Install local skin"), () => picker.click(), "folder"),
            ...(fromFolder ? [
                folder,
                button(t("从文件夹安装", "Install from folder"), () => folder.click(), "folder"),
            ] : []),
            ...(installedName ? [hint(t(`已安装「${installedName}」，选择替换范围后应用`,
                `Installed “${installedName}”. Choose a scope and apply.`))] : []),
            ...(!packs.length ? [hint(t("选择 .urs、Phira ZIP、MajdataPlay 皮肤 ZIP 或 AstroDX 皮肤 .adx。只保存在这台设备。",
                "Choose a .urs, Phira ZIP, MajdataPlay skin ZIP or AstroDX skin .adx. Stored on this device."))] : []),
            ...(local.missing.length ? [hint(t("部分安装文件无法读取，请重新安装原包。",
                "Some local copies could not be read. Reinstall the original archives."))] : []),
            scopes,
            hint(description.join(" · ")),
            ...(available.length ? [choices, pick] : packs.length ? [
                hint(t("已安装的包不含这一项", "No installed pack contains this asset.")),
            ] : []),
            ...(scope.explicit ? [button(scope.scope === "whole" ? t("恢复内置基础皮肤", "Reset base skin")
                : t("恢复跟随上级", "Follow parent"), () => change({ action: "inherit", scope: scope.scope }))] : []),
            ...(fallback.length ? [details] : []),
            button(sourceTitle(), () => sourcesPanel(player, showPack, display, active)),
            sizeEditor(local, "notes", profile.note_size, t("音符尺寸", "Note size"), display),
            sizeEditor(local, "effects", profile.effect_size, t("特效尺寸", "Effect size"), display),
            ...(packs.length ? [el("strong", t("本地资源包", "Local packs")),
                ...packs.map((pack) => button(packName(pack) + " · " + pack.slots.length,
                    () => packDetails(local, pack, () => { selected = 0; display(); }), "", "skin-pack"))] : []),
            button(t("返回", "Back"), back),
        ];
        panel(title(), rows, true);
    }
    display();
}
