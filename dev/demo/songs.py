"""Three soft, made-up songs with covers, so the music page has something to play."""
import math, pathlib, struct, subprocess, wave, zlib
M = pathlib.Path.home() / "Music"
def png(a, b):
    c = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d)); n = 300
    px = lambda x, y: bytes(max(0, min(255, int(a[i] + (b[i] - a[i]) * (y / n * .8 + .2 * math.sin(x / 40))))) for i in range(3))
    return b"\x89PNG\r\n\x1a\n" + c(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 2, 0, 0, 0)) + c(b"IDAT", zlib.compress(b"".join(b"\0" + b"".join(px(x, y) for x in range(n)) for y in range(n)))) + c(b"IEND", b"")
for album, artist, a, b, songs in [("Night Boats", "The Harbour Trio", (240, 150, 80), (90, 30, 90), [("Low Tide", 180), ("Lanterns", 150)]), ("Glass Garden", "Mira Sol", (60, 190, 180), (20, 60, 110), [("Morning Window", 200)])]:
    d = M / album; d.mkdir(parents=True, exist_ok=True); (d / "cover.png").write_bytes(png(a, b))
    for t, s in songs: subprocess.run(["mpv", "--no-config", "--no-terminal", f"--length={s}", "av://lavfi:sine=frequency=220", f"--o={d}/{t}.flac", "--oac=flac", f"--oset-metadata=title=[{t}],artist=[{artist}],album=[{album}]"])
