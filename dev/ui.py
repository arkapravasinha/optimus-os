"""Runs the real desktop without a monitor and takes pictures of the main states. Usage: ui.py <output folder>"""
import http.server, json, os, pathlib, re, subprocess, sys, threading, time, socket
OUT = pathlib.Path(sys.argv[1]); HOME = pathlib.Path(os.environ["HOME"]); RUN = "/tmp/run"; os.makedirs(RUN, mode=0o700, exist_ok=True)
BIN = os.environ.get("BIN", "/target/release"); script = []; seen = []; tasks = {"a": "Small, 24-bit and good for desks. Costs about 90 euro.", "b": "Tiny and clips to a screen. Costs about 45 euro."}
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def out(s, b, t="text/html"): s.send_response(200); s.send_header("content-type", t); s.end_headers(); s.wfile.write(b.encode())
    def do_GET(s): s.out(json.dumps({"data": [{"id": "small-model"}, {"id": "large-model"}]}), "application/json") if "models" in s.path else s.out("<title>Shoes</title><body style='font:20px sans-serif;padding:60px'><h1>Red running shoes</h1><p>Size 42, delivered Friday.</p><form method=post action=/order><button style='font-size:20px;padding:14px 28px'>Place order</button></form>")
    def do_POST(s):
        r = json.loads(s.rfile.read(int(s.headers["content-length"]))); said = [m["content"] for m in r["messages"] if isinstance(m["content"], str) and m["role"] == "user"][-1]; step = tasks.get(said) or (script.pop(0) if script else "Done.")
        if callable(step): seen.append(r["messages"][-1]["content"][0]["content"][0]["text"]); step = step(seen[-1])
        c = [{"type": "text", "text": step}] if isinstance(step, str) else [{"type": "tool_use", "id": f"t{time.time()}", "name": step[0], "input": step[1]}]
        if r.get("stream"):  # Answers arrive word by word, like the real service.
            s.send_response(200); s.send_header("content-type", "text/event-stream"); s.end_headers(); b = c[0]; text = b["type"] == "text"
            def ev(v): s.wfile.write(f"event: {v['type']}\ndata: {json.dumps(v)}\n\n".encode()); s.wfile.flush()
            ev({"type": "message_start", "message": {}}); ev({"type": "content_block_start", "index": 0, "content_block": {**b, **({"text": ""} if text else {"input": {}})}})
            for w in re.findall(r"\S+\s*", b["text"]) if text else [json.dumps(b["input"])]: ev({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": w} if text else {"type": "input_json_delta", "partial_json": w}}); time.sleep(.05 if text else 0)
            ev({"type": "content_block_stop", "index": 0}); ev({"type": "message_delta", "delta": {"stop_reason": "end_turn" if text else "tool_use"}}); return ev({"type": "message_stop"})
        s.out(json.dumps({"stop_reason": "end_turn" if isinstance(step, str) else "tool_use", "content": c}), "application/json")
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", 7000), H).serve_forever, daemon=True).start()
cfg = HOME / ".config/optimus"; (cfg / "keys").mkdir(parents=True, exist_ok=True); os.environ.get("NOKEY") or (cfg / "keys/anthropic").write_text("x")
(cfg / "config.toml").write_text('approval_timeout_s = 20\n[model]\n' + ('' if os.environ.get("NOKEY") else 'base_url = "http://127.0.0.1:7000"\n') + '[browser]\nallow_private = ["127.0.0.1:7000"]\n')
env = {**os.environ, "XDG_RUNTIME_DIR": RUN, "WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman", "WLR_LIBINPUT_NO_DEVICES": "1"}
if os.environ.get("EXTRA") == "music": exec(open("/src/dev/fake-music.py").read()); spotify_config(cfg / "config.toml"); env["PATH"] = os.environ["PATH"]
elif os.environ.get("EXTRA") not in (None, "", "lock"): exec(open("/src/dev/fake-sound.py").read()); LEVEL.write_text("Volume: 0.50"); env["PATH"] = os.environ["PATH"]
# Only the tour of the lock wants to meet it.
if os.environ.get("EXTRA") != "lock": (HOME / ".local/share/optimus").mkdir(parents=True, exist_ok=True); (HOME / ".local/share/optimus/display.json").write_text('{"lock_start": false}')
log = open("/tmp/ui.log", "w")
import atexit; atexit.register(lambda: print(open("/tmp/ui.log").read()[-1500:]))
lab = subprocess.Popen(["labwc", "-C", "/src/system/labwc"], env=env, stdout=log, stderr=log)
for _ in range(100):
    w = [f for f in os.listdir(RUN) if re.fullmatch(r"wayland-\d+", f)]
    if w: break
    time.sleep(.05)
env["WAYLAND_DISPLAY"] = w[0]
D = subprocess.Popen([BIN + "/optimusd"], env=env, stdout=log, stderr=log); time.sleep(.2)
S = subprocess.Popen([BIN + "/optimus-shell"], env=env, stdout=log, stderr=log)
V = subprocess.Popen(["sh", "/src/system/optimus-vnc"], env=dict(env, PATH=os.environ.get("BIN", "/target/release") + ":" + env.get("PATH", os.environ["PATH"])), stdout=log, stderr=log)
def sh(*a): return subprocess.run(a, env=env, capture_output=True, text=True, timeout=30)
def shot(n): time.sleep(.4); print(n, sh("grim", str(OUT / f"{n}.png")).stderr.strip())
def click(x, y): sh("wlrctl", "pointer", "move", "-9999", "-9999"); sh("wlrctl", "pointer", "move", str(x), str(y)); sh("wlrctl", "pointer", "click", "left"); time.sleep(.35)
def ok(n, c, i=""): print(("PASS " if c else "FAIL ") + n + ("" if c else f"   {i}"))
def ask(t, steps=()): script[:] = steps; p = subprocess.Popen([BIN + "/optimus", t], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True); return p
def state():
    s = socket.socket(socket.AF_UNIX); s.connect(RUN + "/optimus.sock"); s.sendall(b'{"op":"state"}\n'); return s.makefile().readline()
pss = lambda p: int(re.search(r"Pss:\s+(\d+)", open(f"/proc/{p}/smaps_rollup").read()).group(1)) / 1024
NAV = dict(zip(["Home", "Chats", "Apps", "Activity", "Settings"], json.loads(os.environ.get("NAVX", "[443,513,583,653,723]"))))
def st(): return json.loads(state())
def waiting():
    for _ in range(80):
        w = st()["waiting"]
        if w: return w
        time.sleep(.1)
    return []
time.sleep(1.5)
if os.environ.get("QUICK"): print("alive before typing", S.poll() is None)
shot("1-home")
if os.environ.get("NOKEY"): click(500, 260); shot("0-first-start"); sys.exit()
def mac_login(password, use=None):
    """Signs in as Screen Sharing on macOS 27 does, seen on the wire: it answers with version 3.3 and the old password method."""
    s = socket.socket(socket.AF_UNIX); s.settimeout(5); s.connect(RUN + "/optimus-vnc.sock")
    def rd(n):
        b = b""
        while len(b) < n:
            c = s.recv(n - len(b))
            if not c: raise EOFError
            b += c
        return b
    rd(12); s.sendall(b"RFB 003.003\n"); assert rd(4) == b"\0\0\0\2"; key = bytes(int(f"{c:08b}"[::-1], 2) for c in password.encode()[:8].ljust(8, b"\0")).hex()
    s.sendall(subprocess.run(["openssl", "enc", "-des-ede3", "-nopad", "-K", key * 3], input=rd(16), capture_output=True, check=True).stdout)
    if int.from_bytes(rd(4), "big"): return False
    s.sendall(b"\1")
    if use: rd(20); rd(int.from_bytes(rd(4), "big")); return use(s)
    return int.from_bytes(rd(2), "big"), int.from_bytes(rd(2), "big")
def said(): return [e["text"] for e in json.loads(chat())["log"] if e["kind"] == "you"]
def chat():
    s = socket.socket(socket.AF_UNIX); s.connect(RUN + "/optimus.sock"); s.sendall(b'{"op":"chat","id":1}\n'); return s.makefile().readline()
conf = HOME / ".config/optimus/vnc"; pw = re.search("password=(.+)", conf.read_text()).group(1)
def card_y(chat=False):
    """Finds the Deny and Allow row in the yellow block. chat: the card also offers the whole chat, in one more row and a note."""
    raw = subprocess.run(["grim", "-t", "ppm", "-g", "60,44 1x600", "-"], env=env, capture_output=True).stdout; px = raw.split(b"255\n", 1)[1]
    ys = [y for y in range(600) if px[y*3] > 243 and abs(px[y*3+1]-0xc7) < 12 and px[y*3+2] < 12]; return 44 + ys[-1] - (128 if chat else 38)
if os.environ.get("EXTRA"): exec(open({"music": "/src/dev/ui-music.py", "calendar": "/src/dev/ui-calendar.py", "lock": "/src/dev/ui-lock.py"}.get(os.environ["EXTRA"], "/src/dev/ui-extra.py")).read()); sys.exit()
ok("a Mac can sign in to the remote screen", mac_login(pw) == (1280, 720)); ok("a wrong password is refused", mac_login("wrong") is False); ok("the sign-in is private to the owner", conf.stat().st_mode & 0o77 == 0)
print("memory MB: service %.1f, screen %.1f, desktop %.1f, vnc %.1f" % (*(pss(p.pid) for p in (D, S, lab)), sum(pss(int(p)) for p in subprocess.run(["pgrep", "-P", str(V.pid), "-f", "wayvnc|screen-relay"], capture_output=True, text=True).stdout.split())))
def remote(s):
    """Clicks into the text box and types, as someone sitting at the Mac would."""
    import struct
    for b in (0, 1, 0): s.sendall(struct.pack(">BBHH", 5, b, 160, 666)); time.sleep(.1)
    for c in [ord(x) for x in "what time is it"] + [0xff0d]:
        for down in (1, 0): s.sendall(struct.pack(">BBHI", 4, down, 0, c)); time.sleep(.015)
    time.sleep(.6)
script[:] = ["ok", "ok"]; mac_login(pw, remote)
for _ in range(30):
    if said(): break
    time.sleep(.1)
ok("mouse and keyboard work over the remote screen", said() == ["what time is it"], said())
if os.environ.get("QUICK"): shot("q"); sys.exit()
if os.environ.get("QUICK"): print("alive after typing", S.poll(), state()[:200]); shot("typed"); sys.exit()
sh("wtype", "second"); sh("wtype", "-k", "Return"); time.sleep(.5); print("     test keyboard typed:", said()[-1]); script[:] = []
ask("set a timer for 10 minutes").wait()
ask("every morning at 8 give me a brief", [("schedule_add", {"title": "Morning brief", "task": "brief", "cron": "0 8 * * *"}), "Done. You will get a brief here every morning at 8."]).wait()
ask("compare two microphones", [("agent_start", {"title": "Look at the Yeti Nano", "task": "a"}), ("agent_start", {"title": "Look at the Samson Go Mic", "task": "b"}), "Two agents are on it. Their results will appear in your feed."] ).wait(); time.sleep(1)
shot("2-feed")
click(NAV["Chats"], 677); click(980, 592); sh("wtype", "-s", "200", "-d", "15", "what is a good name for a cat?"); script[:] = ["Miso. Short, easy to call, and hard to confuse with other words."]; sh("wtype", "-k", "Return"); time.sleep(1); shot("3-side-chat")
ok("side chat works by hand", any(c["kind"] == "side" and "Miso" in c["last"] for c in st()["chats"]), st()["chats"])
click(NAV["Apps"], 677); shot("4-apps"); click(NAV["Activity"], 677); time.sleep(6); shot("5-activity"); click(NAV["Settings"], 677)
for i, n in enumerate(["models", "voice", "memory", "network", "sound", "display", "security", "schedules", "connectors", "system"]): click(480, 50 + 46 * i); shot(f"6{'abcdefghij'[i]}-{n}")
long = "The Yeti Nano is the better pick for a desk. It costs twice as much, but it has a mute button and a proper stand, and it records at 24 bits. " * 2
p = ask("which one should I get?", [long]); time.sleep(1.1); shot("7-live-answer"); before = st(); o = p.communicate(timeout=30)[0]; ok("the full answer is kept", long.strip() in o, o)
p = ask("tell me a long story", ["word " * 400]); time.sleep(.8); t0 = time.time(); sh(BIN + "/optimus", "stop"); o = p.communicate(timeout=30)[0]; ok("stop ends an answer midway", time.time() - t0 < 1.5 and "word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word word" not in o, o[:300])
buy = [("browser_open", {"url": "http://127.0.0.1:7000/"}), lambda t: ("browser_click", {"ref": int(re.search(r"\[(\d+)\]", t).group(1))}), "You turned that down, so nothing was ordered."]
p = ask("order the red shoes", list(buy)); w = waiting(); shot("8-approval")
click(105, card_y()); time.sleep(.6); ok("Deny works with the mouse", not st()["waiting"] and "nothing was ordered" in p.communicate(timeout=30)[0])
p = ask("order the red shoes", list(buy)); asked = waiting(); time.sleep(.4); click(295, card_y()); time.sleep(.6); left = st()["waiting"]; p.communicate(timeout=30); ok("Allow works with the mouse", asked and not left, (asked, left))
def try_click(x, y, want, n):
    p = ask("click", [("screen_click", {"x": x, "y": y}), lambda t: "result: " + t[:300]]); time.sleep(.6); w = st()["waiting"]
    if w: sh(BIN + "/optimus", "approve", str(w[0]["id"]))
    o = p.communicate(timeout=30)[0]; ok(n, want in o, o)
try_click(600, 300, "The browser is showing", "AI screen click cannot reach the browser")
click(NAV["Home"], 677); shot("9-back-home"); ok("a page puts apps out of the way", "minimized" in sh("sh", "-c", "wlrctl toplevel find app_id:chromium-browser state:minimized && echo minimized").stdout)
try_click(600, 300, "No app is in front", "AI screen click cannot reach the home screen"); try_click(60, 300, "belong to the owner", "AI screen click cannot reach the control plane"); try_click(790, 680, "belong to the owner", "AI screen click cannot reach the dock")
subprocess.Popen(["foot", "-e", "sleep", "60"], env=env, stdout=log, stderr=log); time.sleep(1)
sh(BIN + "/optimus", "mode", "ask"); p = ask("click", [("screen_click", {"x": 600, "y": 300}), "ok"]); w = waiting(); shot("10-app"); sh(BIN + "/optimus", "approve", str(w[0]["id"])); time.sleep(.25); r = sh(BIN + "/optimus", "mode", "auto"); ok("controls ignore input while the AI uses the screen", "using the screen" in r.stderr and st()["mode"] == "ask", r); p.wait(); time.sleep(1.8); sh(BIN + "/optimus", "mode", "auto"); ok("and work again right after", st()["mode"] == "auto")
click(NAV["Settings"], 677); click(480, 280); click(1170, 66); time.sleep(.5); ok("dark mode works by hand", st()["theme"] == "dark", st()["theme"])
for i, n in enumerate(["Home", "Chats", "Apps", "Activity", "Settings"]): click(NAV[n], 677); (click(480, 50) if n == "Settings" else None); shot(f"d{i}-{n.lower()}")
p = ask("order the red shoes", [buy[0], "You turned that down, so nothing was ordered."]); w = waiting(); shot("d5-approval"); click(105, card_y(chat=True)); p.communicate(timeout=30); ok("the question shows in the dark style too", w and "private data" in w[0]["why"], w)
def field(y, s): click(1050, y); sh("wtype", "-s", "200", "-d", "15", s); time.sleep(.3)
sleeper = subprocess.Popen(["sleep", "90"]); click(NAV["Activity"], 677); time.sleep(2.5)
click(700, 460); shot("8-task-picked")
raw = [r for r in sorted(json.loads(sh("sh", "-c", f"echo '{{\"op\":\"tasks\"}}' | python3 -c \"import socket,sys;s=socket.socket(1);s.connect('{RUN}/optimus.sock');s.sendall(sys.stdin.read().encode());print(s.makefile().readline())\"").stdout)["rows"], key=lambda r: -r["mem"])]; print("     programs:", [r["name"] for r in raw])
click(NAV["Settings"], 677); click(480, 50); click(640, 461); shot("8a-other-service"); field(125, "http://127.0.0.1:7000/v1"); field(207, "kk"); click(1204, 289); time.sleep(.8); shot("8b-find"); click(1000, 330); time.sleep(.4); shot("8c-picked"); click(880, 353); time.sleep(.8); shot("8d-saved"); ok("a model service can be set up by hand", st()["model"] == "large-model", st()["model"])
if os.environ.get("HOLD"): time.sleep(int(os.environ["HOLD"]))
for p in (V, S, D, lab): p.terminate()
