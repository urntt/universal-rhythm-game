// Output profiles are local to this origin. Flat keys let IndexedDB merge independent slider writes from tabs.
import options from "./options.mjs";

const groups = options.calibrationTargets;
const global = groups.find((choice) => choice.id === "global");

export function calibrationTarget(prefs) {
    return groups.find(({ id }) => id === prefs?.calibrationTarget) ?? global;
}

export function offsetKey(prefs) {
    const target = calibrationTarget(prefs);
    return target === global ? "offset" : target.id + "Offset";
}

export function outputOffset(prefs) {
    return prefs[offsetKey(prefs)] ?? prefs.offset;
}

const fields = groups.filter((group) => group !== global).map(({ id }) => offsetKey({ calibrationTarget: id }));
const valid = (value) => Number.isInteger(value) && Math.abs(value) <= options.offsetLimitMs;

export function readOffsets(saved) {
    const prefs = {
        offset: valid(saved?.offset) ? saved.offset : 0,
        calibrationTarget: calibrationTarget(saved).id,
    };
    for (const key of fields) prefs[key] = valid(saved?.[key]) ? saved[key] : null;
    return prefs;
}

export function excludeOutputs(prefs) {
    delete prefs.calibrationTarget;
    for (const key of fields) delete prefs[key];
}
