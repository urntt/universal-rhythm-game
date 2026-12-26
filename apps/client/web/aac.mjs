// A local AAC-LC test signal, never connected to an audio output. Nine 44.1 kHz
// mono packets with one normal-speed edit skipping the first packet. Packet
// four (zero based) uses the synthetic noise band from the desktop seek test.
function testSignal() {
    const word = (value) => [value >>> 24, value >>> 16 & 255, value >>> 8 & 255, value & 255];
    const code = (name) => [...name].map((c) => c.charCodeAt(0));
    const zeros = (n) => Array(n).fill(0);
    const box = (name, ...parts) => {
        const data = parts.flat();
        return [...word(data.length + 8), ...code(name), ...data];
    };
    const full = (name, ...parts) => box(name, word(0), ...parts);
    const one = word(1), unit = word(65536), rate = word(44100);
    const matrix = [...unit, ...zeros(12), ...unit, ...zeros(12), ...word(0x40000000)];
    // AAC-LC single channel, zero bands followed by ID_END.
    const silence = [1, 24, 32, 7];
    const packets = Array(9).fill(silence);
    packets[4] = [1, 88, 0, 180, 48, 1, 192];
    const duration = word(8192);
    const type = box("ftyp", code("M4A "), word(0), code("isommp42"));
    const movie = full("mvhd", zeros(8), rate, duration, unit, 1, zeros(11), matrix, zeros(24), word(2));
    const track = box("tkhd", word(3), zeros(8), one, word(0), duration, zeros(12), 1, zeros(3), matrix, zeros(8));
    const edit = box("edts", full("elst", one, duration, word(1024), unit));
    const media = full("mdhd", zeros(8), rate, word(9216), word(0x55c40000));
    const handler = full("hdlr", word(0), code("soun"), zeros(13));
    const data = box("dinf", full("dref", one, box("url ", one)));
    const description = full("esds", 3, 25, 0, 1, 0, 4, 17, 64, 21, zeros(11), 5, 2, 18, 8, 6, 1, 2);
    const sound = box("mp4a", zeros(7), 1, zeros(8), 0, 1, 0, 16, zeros(4), word(44100 * 65536), description);
    const samples = box("stbl", full("stsd", one, sound), full("stts", one, word(9), word(1024)),
        full("stsc", one, one, word(9), one), full("stsz", word(0), word(9), packets.flatMap((p) => word(p.length))),
        full("stco", one, word(type.length + 8)));
    const info = box("minf", full("smhd", word(0)), data, samples);
    const audio = box("trak", track, edit, box("mdia", media, handler, info));
    return new Uint8Array([...type, ...box("mdat", ...packets), ...box("moov", movie, audio)]);
}

// Some decoders remove one priming packet *and* honor an edit which already
// skips it. Check both the packet count and the marker location. Rounding at
// the end, missing samples there, or a different channel layout alone are
// insufficient evidence. Never wait for a stalled optional decoder to open.
const PROBE_TIMEOUT_MS = 500;
const PACKET = 1024;

export async function skipsAacPacket() {
    let timer;
    try {
        const context = new OfflineAudioContext(1, 1, 44100);
        const timeout = new Promise((resolve) => {
            timer = setTimeout(() => resolve(null), PROBE_TIMEOUT_MS);
        });
        const decoded = await Promise.race([context.decodeAudioData(testSignal().buffer), timeout]);
        if (decoded?.sampleRate !== 44100 || Math.abs(decoded.length - 7 * PACKET) > 1) return false;
        const samples = decoded.getChannelData(0);
        // After the intended edit, packets 3 and 4 contain the noise band.
        // A second skip shifts it to 2 and 3, with only rounding noise in 4.
        const active = (n) => samples.subarray(n * PACKET, (n + 1) * PACKET).some((s) => Math.abs(s) > 0.001);
        return !active(1) && active(2) && active(3) && !active(4);
    } catch {
        // Web Audio and the native decoder can support different codecs.
        // An unavailable probe must leave normal native playback intact.
        return false;
    } finally {
        clearTimeout(timer);
    }
}
