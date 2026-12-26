// Coordinate one offline backup dialog. The worker owns the ZIP chain and its preview. The page owns
// the current IndexedDB revision and only commits metadata after the selected files have been verified.
import { Client } from "./client.mjs";
import { available, original, retain } from "./originals.mjs";
import * as db from "./database.mjs";
import { flushSettings, portablePreferences, preferences } from "./settings.mjs";
import { t } from "./ui.mjs";

function inventory(entries) {
    const files = new Map();
    for (const entry of entries) {
        if (entry.managed) for (const file of entry.package.files) files.set(file.hash, file.bytes);
    }
    return {
        packages: entries.length,
        files: files.size,
        bytes: [...files.values()].reduce((a, b) => a + b, 0),
    };
}

export class Transfer {
    #client = new Client();
    #local;
    #candidates = [];
    #retained = [];
    #closed = false;
    #latest;

    close() {
        this.#closed = true;
        this.#client.dispose();
    }

    #run(action, params = {}, transfer = []) {
        return this.#client.call("backup", { action, ...params }, transfer);
    }

    async load(library) {
        const failed = await library.prepareBackup();
        await flushSettings();
        this.#local = await db.snapshot();
        this.#latest = undefined;
        return { ...inventory(this.#local.entries), legacy: this.#local.legacy.length, failed };
    }

    async inspect(files) {
        this.#latest = undefined;
        const { depth, available: categories, candidates } = await this.#run("inspect", { files });
        let damaged = 0;
        this.#retained = await available(candidates, () => ++damaged);
        this.#candidates = candidates;
        return { depth, categories, damaged };
    }

    async preview(selected) {
        const params = this.#latest ? {} : { local: this.#local.entries, retained: this.#retained };
        const summary = await this.#run("preview", { selected, ...params });
        this.#latest = { ...selected };
        return summary;
    }

    async save(selected, incremental, progress) {
        const current = await db.snapshot();
        if ((selected.library || selected.originals) && current.revision !== this.#local.revision ||
            selected.settings && current.prefs?.revision !== this.#local.prefs?.revision) {
            throw new db.Conflict();
        }
        const input = {
            selected, incremental, entries: selected.library || selected.originals ? this.#local.entries : [],
            preferences: selected.settings ? portablePreferences(this.#local.prefs?.data ?? {}) : null,
        };
        let result = await this.#run("save", input);
        let completed = 0;
        while (result.next) {
            const bytes = await original(result.next);
            result = await this.#run("append", { bytes }, [bytes.buffer]);
            progress(++completed);
        }
        return result.blob;
    }

    async restore(selected, progress) {
        if (!this.#latest || Object.keys(this.#latest).some((key) => this.#latest[key] !== selected[key])) {
            throw Error(t("请选择要恢复的内容并重新预览", "Select data and preview again."));
        }
        const data = await this.#run("restore", { selected });
        if (selected.library) {
            // A repaired file can invalidate a missing-file preview just as a lost one can.
            const current = await available(this.#candidates);
            if (current.length !== this.#retained.length ||
                current.some((file, i) => file.hash !== this.#retained[i].hash)) {
                throw Error(t("原件已变动，请重新读取备份", "Originals changed. Inspect the backup again."));
            }
        }
        let completed = 0;
        for (const file of data.originals) {
            const bytes = await this.#run("original", { hash: file.hash });
            await retain(file, bytes);
            progress(++completed, data.originals.length);
        }
        const prefs = data.preferences && preferences({ ...this.#local.prefs?.data, ...data.preferences });
        if (this.#closed) throw Error("Closed");
        await db.restore(this.#local, data.entries, prefs);
        return { prefs, missing: data.summary.missing };
    }
}
