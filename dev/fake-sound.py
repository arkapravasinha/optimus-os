# A pretend microphone and speaker, for machines without sound
import pathlib, os
BINS = pathlib.Path("/tmp/fakebin"); BINS.mkdir(exist_ok=True); MIC = pathlib.Path("/tmp/mic.raw"); HEARD = pathlib.Path("/tmp/speaker.raw"); LEVEL = pathlib.Path("/tmp/level")
def tool(n, t): p = BINS / n; p.write_text("#!/usr/bin/env python3\n" + t); p.chmod(0o755)
tool("wpctl", f"import sys\nif 'get-volume' in sys.argv: print(open('{LEVEL}').read())")
tool("pw-record", f"""import sys, time
d = open('{MIC}', 'rb').read(); t = time.time(); i = 0
while True:
    b = d[i:i+640].ljust(640, b'\\0'); i += 640; sys.stdout.buffer.write(b); sys.stdout.buffer.flush(); time.sleep(max(0, t + i / 640 * .004 - time.time()))""")
tool("pw-play", f"""import sys
f = open('{HEARD}', 'ab')
while True:
    b = sys.stdin.buffer.read1(4096)
    if not b: break
    f.write(b); f.flush()""")
os.environ["PATH"] = f"{BINS}:{os.environ['PATH']}"
