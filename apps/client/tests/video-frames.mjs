// Read the center of each stripe in storage_server.py's 64 × 36 counter. Do not confuse
// an unpainted surface or a frame in mid-transition with a valid zero in the counter.
export function frameNumber(context, picture) {
    context.clearRect(0, 0, 64, 36);
    context.drawImage(picture, 0, 0);
    const row = context.getImageData(0, 18, 64, 1).data;
    let number = 0;
    for (let bit = 0; bit < 8; ++bit) {
        const offset = 4 * (bit * 8 + 4);
        const value = row[offset];
        if (row[offset + 3] !== 255 || (value > 40 && value < 215)) return;
        if (value >= 215) number |= 1 << bit;
    }
    return number;
}
