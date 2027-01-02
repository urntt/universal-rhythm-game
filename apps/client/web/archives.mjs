// Run in a separate worker. Never read an entire multi-volume chain into WebAssembly memory.
import {
    WebArchive, WebBackupFiles, WebBackupWriter, WebSkins, backupCompanions, mergeLibrary,
} from "./pkg/urg_client.js";
import options from "./options.mjs";

const pageSize = 1024 * 1024;

// Keep one verified ZIP in the converter worker. The UI holds paths and sizes only.
export class ArchiveDownloads {
    #current;

    open(archive, data) {
        this.close();
        const zip = new WebArchive(data);
        try {
            const entries = JSON.parse(zip.verify());
            const files = entries.map(([name, size]) => ({ name, size }));
            this.#current = { archive, zip, sizes: new Map(entries) };
            return { archive, files };
        } catch (error) {
            zip.free();
            throw error;
        }
    }

    file(archive, name) {
        const current = this.#current;
        if (!current || current.archive !== archive || !current.sizes.has(name)) throw Error("Stale archive");
        const parts = [];
        let size = 0;
        current.zip.copyTo(name, {
            writeAt(at, bytes) {
                if (at !== size) throw Error("Invalid file offset");
                // Copy the temporary Wasm view before returning. Release the view even for very large media.
                parts.push(new Blob([bytes]));
                size += bytes.length;
            },
        });
        const file = new Blob(parts, { type: "application/octet-stream" });
        if (file.size !== current.sizes.get(name)) throw Error("Incomplete file");
        return file;
    }

    close(archive = this.#current?.archive) {
        if (!this.#current || this.#current.archive !== archive) return;
        this.#current.zip.free();
        this.#current = undefined;
    }
}

class Pages {
    #blocks = [];
    #length = 0;

    // ZIP patches the CRC and sizes of earlier entries. Copy from the temporary Wasm view before returning.
    writeAt(at, bytes) {
        if (!Number.isSafeInteger(at) || at < 0 || at > this.#length) throw Error("Invalid ZIP offset");
        for (let offset = 0; offset < bytes.length;) {
            const index = Math.floor(at / pageSize);
            const start = at % pageSize;
            const length = Math.min(pageSize - start, bytes.length - offset);
            const page = this.#blocks[index] ??= new Uint8Array(pageSize);
            page.set(bytes.subarray(offset, offset + length), start);
            offset += length;
            at += length;
        }
        this.#length = Math.max(this.#length, at);
    }

    finish(size) {
        if (!size || size !== this.#length) throw Error("Truncated ZIP");
        if (size % pageSize) this.#blocks.push(this.#blocks.pop().subarray(0, size % pageSize));
        return new Blob(this.#blocks, { type: "application/zip" });
    }
}

async function read(files) {
    const reader = typeof FileReaderSync === "function" ? new FileReaderSync() : null;
    // Limit the fallback on hosts with asynchronous-only Blob access.
    if (!reader && files.reduce((total, f) => total + f.size, 0) > options.maxOpenMiB * 1024 * 1024) {
        throw Error("This browser cannot read a large backup");
    }
    const inputs = new WebBackupFiles();
    try {
        for (const file of files) {
            const buffer = reader ? null : new Uint8Array(await file.arrayBuffer());
            inputs.add({
                readAt(at, length) {
                    if (buffer) return buffer.subarray(at, at + length);
                    return new Uint8Array(reader.readAsArrayBuffer(file.slice(at, at + length)));
                },
            }, file.size);
        }
    } catch (error) {
        inputs.free();
        throw error;
    }
    // inspect consumes its receiver even on failure.
    return inputs.inspect();
}

function selectedFiles(entries) {
    const originals = new Map();
    for (const entry of entries ?? []) {
        if (entry.managed) {
            for (const { hash, bytes } of entry.package.files) originals.set(hash, { hash, bytes });
        }
    }
    return [...originals.values()];
}

function merge(snapshot, selected, local, retained, companions) {
    const incoming = selected.library ? snapshot.entries : [];
    const originals = selected.originals ? snapshot.originals : [];
    if (selected.library && !incoming || selected.settings && !snapshot.preferences) {
        throw Error("Missing backup data");
    }
    const request = {
        local, incoming, originals: selected.library ? originals.concat(retained) : originals,
        companions: selected.originals ? companions : [],
    };
    const { entries, ...summary } = JSON.parse(mergeLibrary(JSON.stringify(request)));
    summary.originals = originals.length;
    summary.bytes = originals.reduce((total, file) => total + file.bytes, 0);
    const presets = selected.presets ? snapshot.skins.presets : undefined;
    const packs = selected.packs ? snapshot.skins.packs : undefined;
    if (presets) summary.presets = Object.keys(presets.presets).length;
    if (packs) {
        summary.packs = packs.length;
        summary.packBytes = packs.reduce((total, file) => total + file.bytes, 0);
    }
    const preferences = selected.settings ? snapshot.preferences : null;
    return { entries, summary, originals, presets, packs, preferences };
}

export class Archives {
    #files;
    #review;
    #source;
    #skins;
    #writer;
    #pages;
    #local;
    #retained;
    #companions;

    async #open(files) {
        const chain = await read(files);
        try {
            const reviewed = JSON.parse(chain.describe());
            if (this.#review && JSON.stringify(this.#review.ids) !== JSON.stringify(reviewed.ids)) {
                throw Error("Backup changed since preview");
            }
            return { chain, ...reviewed };
        } catch (error) {
            chain.free();
            throw error;
        }
    }

    async #inspect(files, local = []) {
        this.#source?.free();
        this.#source = null;
        this.#skins?.free();
        this.#skins = null;
        this.#review = null;
        const { chain, ids, available, snapshot } = await this.#open(files);
        chain.free();
        this.#files = files;
        this.#review = { ids, available, snapshot };
        this.#local = local;
        this.#retained = [];
        this.#companions = [];
        const pending = local.filter(entry => !entry.managed && entry.package.files.length > 1);
        const companions = pending.length && snapshot.originals.length ?
            JSON.parse(backupCompanions(JSON.stringify(pending), JSON.stringify(snapshot.originals))) : [];
        return [{ depth: ids.length, available, candidates: selectedFiles(snapshot.entries), companions }];
    }

    #check(selected) {
        if (!this.#review || Object.entries(selected).some(([key, yes]) => yes && !this.#review.available[key])) {
            throw Error("Choose data included in this backup");
        }
    }

    #reviewSelection({ selected, local, retained, companions }) {
        this.#check(selected);
        if (local) this.#local = local;
        if (retained) this.#retained = retained;
        if (companions) this.#companions = companions;
        const result = merge(this.#review.snapshot, selected, this.#local, this.#retained, this.#companions);
        return [result.summary];
    }

    async #restore({ selected }) {
        this.#check(selected);
        if (!Object.values(selected).some(Boolean)) throw Error("Select at least one category");
        const { chain, snapshot } = await this.#open(this.#files);
        this.#source?.free();
        this.#source = selected.originals || selected.packs ? chain : null;
        this.#skins?.free();
        this.#skins = selected.packs ? new WebSkins() : null;
        if (!this.#source) chain.free();
        const result = merge(snapshot, selected, this.#local, this.#retained, this.#companions);
        return [{ ...result, entries: selected.library || selected.originals ? result.entries : null }];
    }

    async #save({ incremental, selected, preferences, entries, skins }) {
        const request = JSON.stringify({ now: Date.now(), selected, preferences, entries, skins });
        this.#writer?.free();
        this.#writer = null;
        this.#pages = new Pages();
        if (incremental) {
            this.#check(selected);
            const { chain } = await this.#open(this.#files);
            try {
                this.#writer = chain.increment(this.#pages, request);
            } finally {
                chain.free();
            }
        } else {
            this.#writer = new WebBackupWriter(this.#pages, request);
        }
        return this.#next();
    }

    #next() {
        const next = this.#writer.next_file();
        if (next) return [{ next: JSON.parse(next) }];
        const writer = this.#writer;
        this.#writer = null;
        const blob = this.#pages.finish(writer.finish());
        this.#pages = null;
        return [{ blob }];
    }

    async run(request) {
        switch (request.action) {
            case "inspect": return this.#inspect(request.files, request.local);
            case "preview": return this.#reviewSelection(request);
            case "restore": return this.#restore(request);
            case "original": {
                const data = this.#source.original(request.hash);
                return [data, [data.buffer]];
            }
            case "checkPack":
            case "pack": {
                const data = request.action === "pack" ? this.#source.pack(request.hash) : request.bytes;
                const installed = JSON.parse(this.#skins.install(data));
                if (installed.id !== request.hash) throw Error("Skin archive changed");
                return request.action === "pack" ? [data, [data.buffer]] : [true];
            }
            case "save": return this.#save(request);
            case "append":
                this.#writer.append(request.bytes);
                return this.#next();
            default: throw Error("Unknown backup operation");
        }
    }
}
