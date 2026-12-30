#!/usr/bin/env python3
"""Turns a recording from record.sh into the demo video: captions, title cards, and shorter waits. Needs ffmpeg and Docker.
Usage: dev/demo/edit.py <folder with raw.mkv and marks.json> <video.mp4>"""
import html, json, pathlib, subprocess, sys
D = pathlib.Path(sys.argv[1]).resolve(); VIDEO = sys.argv[2]; W = D / "work"; W.mkdir(exist_ok=True); W.chmod(0o777)
CSS = """<meta charset=utf-8><style>*{margin:0;box-sizing:border-box}body{width:1920px;height:1080px;overflow:hidden;font-family:Manrope;color:#eaf1f3}
.hole{position:absolute;left:176px;top:32px;width:1568px;height:882px;border-radius:20px;box-shadow:0 0 0 2000px #0b1d26}.edge{position:absolute;left:176px;top:32px;width:1568px;height:882px;border-radius:20px;border:2px solid #2d4a57}
.cap{position:absolute;left:176px;top:940px;right:176px}.cap b{display:block;font-size:44px;font-weight:800;letter-spacing:-.8px;line-height:1.15}.cap p{font-size:27px;font-weight:500;color:#a9c0c9;margin-top:6px}
.fast{position:absolute;right:176px;top:950px;font-size:21px;font-weight:700;color:#8fd0e0;background:#163340;border-radius:99px;padding:9px 20px}
.card{background:radial-gradient(1300px 900px at 72% 20%,#1b4a5a,#0b1d26 70%);width:1920px;height:1080px;padding:0 190px;display:flex;flex-direction:column;justify-content:center}
.ring{width:104px;height:104px;border-radius:50%;background:#8fd0e0;display:grid;place-items:center;margin-bottom:44px}.ring i{width:46px;height:46px;border-radius:50%;border:12px solid #0b1d26}
h1{font-size:128px;font-weight:800;letter-spacing:-4px;line-height:1}h2{font-size:48px;font-weight:500;color:#c5d7dd;margin-top:26px}.small{font-size:24px;color:#8ca6b0;margin-top:60px;line-height:1.6}
.nums{display:flex;gap:90px;margin-top:20px}.nums b{display:block;font-size:92px;font-weight:800;letter-spacing:-3px}.nums span{font-size:27px;color:#a9c0c9}code{font:600 30px 'DejaVu Sans Mono';background:#163340;border-radius:14px;padding:16px 26px;display:inline-block;margin-top:56px;align-self:flex-start}</style>"""
def frame(c, fast): return f"{CSS}<div class=hole></div><div class=edge></div><div class=cap><b>{html.escape(c['title'])}</b><p>{html.escape(c['text'])}</p></div>" + ("<div class=fast>Wait shortened</div>" if fast else "")
INTRO = f"{CSS}<div class=card><div class=ring><i></i></div><h1>Optimus OS</h1><h2>An operating system you run by asking.</h2></div>"
OUTRO = f"""{CSS}<div class=card><h2 style="margin:0 0 34px">On a Raspberry Pi 4</h2><div class=nums><div><b>9.5 s</b><span>to start up</span></div><div><b>189 MB</b><span>memory in use at rest</span></div><div><b>Any model</b><span>cloud, gateway or your own</span></div></div>
<code>docker compose up --build</code><p class=small>Try it without a Pi, in your web browser.<br>Recorded in that version, with a model running on a laptop. The answers are real; long waits are shortened, and the 8:00 schedule was started by hand. The cafe, shop and team notes are made up.</p></div>"""
marks = json.loads((D / "marks.json").read_text())
# The recorder starts a moment before the first mark and stops at the last one.
early = float(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(D / "raw.mkv")], capture_output=True, text=True, check=True).stdout) - marks[-1]["t"]
print(f"recording starts {early:.2f} s before the marks")
for m in marks: m["t"] += max(0, early)
cap, fast, parts, pages = None, False, [], {}
for a, b in zip(marks, marks[1:]):
    if "title" in a: cap, fast = a, False
    if "fast" in a: fast = a["fast"]
    d = b["t"] - a["t"]
    if cap and d > .05:
        long = fast and d > 5; name = f"f{len(pages)}" if (key := (cap["title"], long)) not in pages else pages[key]
        pages[key] = name; (W / f"{name}.html").write_text(frame(cap, long)); parts.append((a["t"], d, max(1, d / min(7, 3.2 + d * .06)) if long else 1, name))
(W / "intro.html").write_text(INTRO); (W / "outro.html").write_text(OUTRO)
subprocess.run(["docker", "run", "--rm", "--security-opt", "seccomp=unconfined", "--tmpfs", "/etc/chromium/policies", "-v", f"{W}:/w", "--entrypoint", "sh", "optimus-demo", "-c",
    "cd /w; for f in *.html; do chromium --headless --no-sandbox --disable-gpu --hide-scrollbars --force-device-scale-factor=1 --default-background-color=00000000 --window-size=1920,1080 --screenshot=/w/${f%.html}.png file:///w/$f >/dev/null 2>&1; done"], check=True)
enc = ["-r", "30", "-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-pix_fmt", "yuv420p"]; ff = ["ffmpeg", "-v", "error", "-y"]; run = lambda i, *a: ([*ff, *a, *enc, str(W / f"{i:03}.mp4")])
jobs = [run(0, "-loop", "1", "-t", "3.2", "-i", str(W / "intro.png"), "-vf", "fade=in:0:15,fade=out:81:15")]
for i, (t, d, k, n) in enumerate(parts, 1):
    jobs.append(run(i, "-ss", f"{t:.3f}", "-t", f"{d:.3f}", "-i", str(D / "raw.mkv"), "-i", str(W / f"{n}.png"), "-filter_complex",
        f"[0:v]setpts=(PTS-STARTPTS)/{k:.4f},fps=30,scale=1568:882:flags=lanczos,pad=1920:1080:176:32[v];[v][1:v]overlay=0:0,format=yuv420p", "-t", f"{d / k:.3f}"))
jobs.append(run(len(parts) + 1, "-loop", "1", "-t", "6.5", "-i", str(W / "outro.png"), "-vf", "fade=in:0:15,fade=out:180:15"))
for i in range(0, len(jobs), 6): [p.wait() == 0 or sys.exit("ffmpeg failed") for p in [subprocess.Popen(j) for j in jobs[i:i + 6]]]
(W / "list.txt").write_text("".join(f"file '{W / f'{i:03}.mp4'}'\n" for i in range(len(jobs))))
subprocess.run([*ff, "-f", "concat", "-safe", "0", "-i", str(W / "list.txt"), "-c:v", "libx264", "-preset", "slow", "-crf", "20", "-pix_fmt", "yuv420p", "-movflags", "+faststart", VIDEO], check=True)
print(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration,size", "-of", "csv=p=0", VIDEO], capture_output=True, text=True).stdout.strip())
