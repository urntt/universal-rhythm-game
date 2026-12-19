// Type checking only. The two entry points share the same classes and concrete initialization result.
import init, { Chart, type InitOutput, type Notes, version } from "urg-wasm";
import initNode, { Chart as NodeChart } from "urg-wasm/node";

export async function preview(input: Uint8Array, wasm: URL): Promise<[string, Uint8Array]> {
    const browser: InitOutput = await init({ module_or_path: wasm });
    const node: InitOutput = await initNode();
    const memory: WebAssembly.Memory = node.memory;
    if (memory !== browser.memory) throw new Error("Separate modules");
    const chart: Chart = NodeChart.readAsWritten(input, "urc", undefined, false);
    try {
        const notes: Notes = chart.notes(undefined, "ring");
        try {
            const density: Uint32Array = notes.density(1);
            if (!density.length) throw new Error("Missing notes");
        } finally {
            notes.free();
        }
        const output = chart.export("simai");
        try {
            return [version(), output.takeBytes()];
        } finally {
            output.free();
        }
    } finally {
        chart.free();
    }
}

// A missing declaration must fail this test even if the surrounding project were to accept implicit any.
// @ts-expect-error Chart.read expects bytes.
Chart.read("not bytes");
