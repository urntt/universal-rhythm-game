// One query per sampled stage, consumed by a later sample on the same context.
// Availability is deliberately checked before asking for the result: a pending
// query must never make the browser wait for rendering to finish.
export function gpuTimer(gl) {
    const ext = gl.getExtension("EXT_disjoint_timer_query_webgl2");
    const supported = ext && gl.getQuery(ext.TIME_ELAPSED_EXT, ext.QUERY_COUNTER_BITS_EXT) > 0;
    let pending;
    let active = false;

    function clear() {
        if (pending && !gl.isContextLost()) gl.deleteQuery(pending);
        pending = undefined;
    }

    return {
        begin() {
            if (!supported || gl.isContextLost()) return;
            const ready = pending && gl.getQueryParameter(pending, gl.QUERY_RESULT_AVAILABLE);
            // The flag is reset by reading it. Any intervening clock change
            // invalidates the entire sample, even if its result is now ready.
            if (gl.getParameter(ext.GPU_DISJOINT_EXT)) {
                clear();
                return;
            }
            if (pending && !ready) return;

            const ns = pending && gl.getQueryParameter(pending, gl.QUERY_RESULT);
            clear();
            pending = gl.createQuery();
            if (pending) {
                gl.beginQuery(ext.TIME_ELAPSED_EXT, pending);
                active = true;
            }
            if (Number.isFinite(ns) && ns > 0) return ns / 1_000_000;
        },

        end() {
            if (active) gl.endQuery(ext.TIME_ELAPSED_EXT);
            active = false;
        },

        clear,
    };
}
