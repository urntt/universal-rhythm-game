// Original bytes live under random, internal OPFS names. Only the hash -> verified object mapping is
// published to IndexedDB. A partially written file can never become the active copy of an existing song.
import * as db from "./database.mjs";
import options from "./options.mjs";
import { t } from "./ui.mjs";

const hex = (bytes) => Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");

export async function digest(bytes) {
    const hash = await crypto.subtle.digest("SHA-256", bytes);
    return hex(new Uint8Array(hash));
}

function damaged() {
    return Error(t("原件缺失或损坏，请重新选择源文件", "Original missing or damaged. Reselect the original files."));
}

function checkFile(file) {
    if (!/^[a-f0-9]{64}$/.test(file.hash) || !Number.isSafeInteger(file.bytes) ||
        file.bytes < 0 || file.bytes > options.maxOpenMiB * 1024 * 1024) throw damaged();
}

export async function verify(file, bytes) {
    checkFile(file);
    if (file.bytes !== bytes.byteLength || file.hash !== await digest(bytes)) throw damaged();
    return bytes;
}

async function folder(create) {
    const root = await navigator.storage.getDirectory();
    const home = await root.getDirectoryHandle("urg-player", { create });
    return home.getDirectoryHandle("originals", { create });
}

async function load(file, entry) {
    let source;
    if (entry.blob instanceof Blob) {
        source = entry.blob;
    } else {
        if (!/^[a-f0-9]{32}$/.test(entry.name)) throw damaged();
        const directory = await folder(false);
        const handle = await directory.getFileHandle(entry.name);
        source = await handle.getFile();
    }
    if (source.size !== file.bytes) throw damaged();
    return verify(file, new Uint8Array(await source.arrayBuffer()));
}

export async function original(file) {
    checkFile(file);
    const entry = await db.object(file.hash);
    if (!entry) throw damaged();
    return load(file, entry);
}

export async function available(candidates) {
    const retained = [];
    for (const file of candidates) {
        checkFile(file);
        const entry = await db.object(file.hash);
        if (entry) {
            await load(file, entry);
            retained.push(file);
        }
    }
    return retained;
}

async function persist(file, data) {
    if (!navigator.storage?.getDirectory || !globalThis.FileSystemFileHandle?.prototype.createWritable) {
        // Browsers without OPFS can still retain explicit favorites as IndexedDB Blobs.
        const blob = new Blob([data]);
        return db.publish(file.hash, { blob });
    }
    const directory = await folder(true);
    const name = hex(crypto.getRandomValues(new Uint8Array(16)));
    const handle = await directory.getFileHandle(name, { create: true });
    let published = false;
    try {
        const sink = await handle.createWritable();
        try {
            await sink.write(data);
        } catch (error) {
            await sink.abort();
            throw error;
        }
        await sink.close();
        await load(file, { name });
        published = await db.publish(file.hash, { name });
        return published;
    } finally {
        // Only the writer's own unreferenced stage may be discarded after a concurrent publish.
        if (!published) await directory.removeEntry(name);
    }
}

export async function retain(file, data) {
    await verify(file, data);
    if (await db.object(file.hash) || !await persist(file, data)) await original(file);
}

export async function retainFiles(entry, files) {
    const byName = new Map(files.map(({ name, data }) => [name, data]));
    if (byName.size !== files.length || files.length !== entry.package.files.length) throw damaged();
    for (const file of entry.package.files) {
        const bytes = byName.get(file.name);
        if (!bytes) throw damaged();
        await retain(file, bytes);
    }
}

export async function reopen(entry) {
    let total = 0;
    const files = [];
    for (const file of entry.package.files) {
        checkFile(file);
        total += file.bytes;
        if (total > options.maxOpenMiB * 1024 * 1024) throw damaged();
        files.push({ name: file.name, data: await original(file) });
    }
    return files;
}
