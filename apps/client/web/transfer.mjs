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
    #session;
    #candidates = [];
    #companions = [];
    #retained = new Set();
    #closed = false;
    #latest;

    close() {
        this.#closed = true;
        this.#client.dispose();
    }

    #run(action, params = {}, transfer = []) {
        if (this.#session && action !== "save") {
            throw Error(t("临时曲库只能导出", "Temporary libraries can only be exported."));
        }
        return this.#client.call("backup", { action, ...params }, transfer);
    }

    async load(library, player) {
        const { snapshot, failed } = await library.prepareBackup(player, flushSettings);
        this.#local = snapshot;
        this.#session = snapshot.temporary ? library : undefined;
        this.#latest = undefined;
        return { ...inventory(snapshot.entries), legacy: snapshot.legacy.length, failed, temporary: !!this.#session };
    }

    async inspect(files) {
        this.#latest = undefined;
        const { depth, available: categories, candidates, companions } =
            await this.#run("inspect", { files, local: this.#local.entries });
        let damaged = 0;
        const unique = new Map([...candidates, ...companions].map(file => [file.hash, file]));
        const copies = await available([...unique.values()], () => ++damaged);
        this.#retained = new Set(copies.map(file => file.hash));
        this.#candidates = candidates;
        this.#companions = companions;
        return { depth, categories, damaged };
    }

    async preview(selected) {
        const intact = file => this.#retained.has(file.hash);
        const params = this.#latest ? {} : {
            retained: this.#candidates.filter(intact), companions: this.#companions.filter(intact),
        };
        const summary = await this.#run("preview", { selected, ...params });
        this.#latest = { ...selected };
        return summary;
    }

    async save(selected, incremental, progress) {
        if (this.#session) {
            if (incremental || !selected.library || selected.settings || selected.originals) {
                throw Error(t("请单独导出临时曲库", "Export the temporary library on its own."));
            }
            if (this.#session.sessionRevision !== this.#local.revision) throw new db.Conflict();
        } else {
            await db.checkExport(this.#local, selected);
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
        if (selected.library || selected.originals) {
            // A repaired file can invalidate a missing-file preview just as a lost one can.
            const checks = new Map();
            if (selected.library) for (const file of this.#candidates) checks.set(file.hash, file);
            if (selected.originals) for (const file of this.#companions) checks.set(file.hash, file);
            const current = new Set((await available([...checks.values()])).map(file => file.hash));
            if ([...checks.keys()].some(hash => current.has(hash) !== this.#retained.has(hash))) {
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
