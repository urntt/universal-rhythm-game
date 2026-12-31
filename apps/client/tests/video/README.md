# 测试视频

`bars.mp4`（H.264 Main，4:2:0）和 `bars.webm`（VP9）由本项目用 FFmpeg 从合成画面生成，供不装 FFmpeg 时核对系统视频解码器（[D833](../../../../docs/decisions/801-900.md#d833)）。每段 60 帧，每秒 24 帧，128 × 72，第 n 帧在横坐标 2n 处有一条两像素宽的白条，其余为黑色。不含第三方素材，按 CC0 1.0 提供。

```sh
python3 - <<'PY'
frames = bytearray()
for i in range(60):
    for y in range(72):
        for x in range(128):
            v = 235 if x // 2 == i else 16
            frames += bytes([v, v, v])
open("bars.rgb", "wb").write(frames)
PY
ffmpeg -f rawvideo -s 128x72 -r 24 -pix_fmt rgb24 -i bars.rgb -an -c:v libx264 -profile:v main \
    -pix_fmt yuv420p -crf 12 -g 24 -bf 2 -movflags +faststart bars.mp4
ffmpeg -f rawvideo -s 128x72 -r 24 -pix_fmt rgb24 -i bars.rgb -an -c:v libvpx-vp9 -crf 20 -b:v 0 \
    -g 24 -row-mt 0 bars.webm
```
