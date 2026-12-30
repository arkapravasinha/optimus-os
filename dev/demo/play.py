"""Uses the real desktop with a real model while it is recorded. Usage: play.py <output folder>. ONLY=<scene names> plays some.
The cafe, the shop and the team notes are small made-up sites that run inside the container. Everything Optimus says and does is its own."""
import http.server, json, os, pathlib, re, subprocess, sys, threading, time, socket
OUT = pathlib.Path(sys.argv[1]); HOME = pathlib.Path.home(); RUN = "/tmp/run"; env = {**os.environ, "XDG_RUNTIME_DIR": RUN}
env["WAYLAND_DISPLAY"] = next(f for f in os.listdir(RUN) if re.fullmatch(r"wayland-\d+", f))
CSS = "<style>body{font:18px/1.5 Manrope,sans-serif;margin:0;background:#fbf6ee;color:#2b2320}header{background:#7a2e1f;color:#fff;padding:34px 48px}h1{margin:0;font-size:38px}main{padding:26px 48px;max-width:760px}.d{display:flex;justify-content:space-between;border-bottom:1px solid #e5d8c5;padding:11px 0}small{color:#7d6b60;display:block}button{font:700 18px Manrope;background:#7a2e1f;color:#fff;border:0;border-radius:99px;padding:13px 28px;margin-top:18px}</style>"
dish = lambda n, p, t: f"<div class=d><div><b>{n}</b><small>{t}</small></div><b>{p}</b></div>"
PAGES = {"/": f"<title>Cafe Luz</title>{CSS}<header><h1>Cafe Luz</h1>Lunch every day from 12 to 15</header><main>" + dish("Beet and walnut salad", "9 euro", "Goat cheese, walnuts, honey") + dish("Pasta with pesto", "12 euro", "Basil, pine nuts, cashews, parmesan") + dish("Grilled sea bass", "16 euro", "Lemon potatoes, fennel. Free of nuts") + dish("Almond tart", "6 euro", "Almonds, orange") + "<form action=/booked><button>Book a table for two, tomorrow 13:00</button></form></main>",
         "/booked": f"<title>Cafe Luz</title>{CSS}<header><h1>Cafe Luz</h1></header><main><h2>Your table is booked</h2><p>Two people, tomorrow at 13:00. See you then.</p></main>",
         "/nano": f"<title>Nano microphone</title>{CSS}<header><h1>Nano</h1>Desk microphone</header><main><p>95 euro. 24-bit sound, a mute button and a stand. Weighs 430 g. Two-year guarantee.</p></main>",
         "/clip": f"<title>Clip microphone</title>{CSS}<header><h1>Clip</h1>Travel microphone</header><main><p>45 euro. 16-bit sound, clips to a laptop. No mute button. Weighs 90 g. One-year guarantee.</p></main>"}
class Web(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def out(s, b, t="text/html; charset=utf-8", c=200): s.send_response(c); s.send_header("content-type", t); s.send_header("content-length", str(len(b.encode()))); s.end_headers(); s.wfile.write(b.encode())
    def do_GET(s): p = s.path.split("?")[0]; s.out(PAGES.get(p, "Not found"), c=200 if p in PAGES else 404)
class Notes(Web):
    def do_POST(s):
        r = json.loads(s.rfile.read(int(s.headers["content-length"]))); m = r["method"]
        if m.startswith("notifications/"): return s.out("", c=202)
        v = {"initialize": {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "Team notes", "version": "1"}},
             "tools/list": {"tools": [{"name": "find_notes", "description": "Finds team notes by words", "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}, "annotations": {"readOnlyHint": True}}]},
             "tools/call": {"content": [{"type": "text", "text": "Launch plan. The launch is on Friday 15 January 2027 at 10:00, in the big room. Tom brings the slides."}]}}[m]
        s.out(json.dumps({"jsonrpc": "2.0", "id": r["id"], "result": v}), "application/json")
for port, h in ((8000, Web), (9100, Notes)): threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", port), h).serve_forever, daemon=True).start()

def op(**m):
    s = socket.socket(socket.AF_UNIX); s.settimeout(60); s.connect(RUN + "/optimus.sock"); s.sendall((json.dumps(m) + "\n").encode()); return json.loads(s.makefile().readline())
st = lambda: op(op="state")
def sh(*a): return subprocess.run(a, env=env, capture_output=True, text=True, timeout=60)
at = [640, 400]
def move(x, y):
    """The pointer glides, quick in the middle and slow at the ends."""
    n = max(8, int(((x - at[0]) ** 2 + (y - at[1]) ** 2) ** .5 / 28)); a = list(at)
    for i in range(1, n + 1):
        k = i / n; k = k * k * (3 - 2 * k); p = [round(a[0] + (x - a[0]) * k), round(a[1] + (y - a[1]) * k)]
        sh("wlrctl", "pointer", "move", str(p[0] - at[0]), str(p[1] - at[1])); at[:] = p; time.sleep(.006)
def click(x, y, after=.8): move(x, y); time.sleep(.12); sh("wlrctl", "pointer", "click", "left"); time.sleep(after)
NAV = {n: 443 + 70 * i for i, n in enumerate(["Home", "Chats", "Apps", "Activity", "Settings"])}
def go(n, after=1.2): click(NAV[n], 677, after)
def section(i, after=1.6): click(480, 50 + 46 * i, after)
marks = []; T0 = [0]
def mark(**m): marks.append({"t": time.time() - T0[0], **m}); print(f"{marks[-1]['t']:6.1f}", m, flush=True)
busy = lambda: any(c["busy"] for c in st()["chats"])
def ask(text, allow=None, wait=True):
    """Types a request like a person and waits for the real answer. allow: 'once' or 'chat' when a question comes up."""
    click(180, 665, .2); sh("wtype", "-s", "80", "-d", "24", text); time.sleep(.35); sh("wtype", "-k", "Return"); time.sleep(.9); mark(fast=True); t = time.time(); asked = []
    while wait and time.time() - t < 200:
        s = st(); w = s["waiting"]
        if w:
            asked.append(w[0]["what"].splitlines()[0]); mark(fast=False); time.sleep(2.2); y = card_y(w[0]["offer"])
            click(200, y + 50) if allow == "chat" and w[0]["offer"] else click(263 if w[0]["offer"] else 263, y); mark(fast=True)
        elif not any(c["busy"] for c in s["chats"]): break
        time.sleep(.25)
    mark(fast=False); print("       asked:", asked, "| said:", (op(op="chat", id=1)["log"] or [{}])[-1].get("text", "")[:200].replace("\n", " "), flush=True); time.sleep(.5)
def card_y(chat):
    raw = subprocess.run(["grim", "-s", "1", "-t", "ppm", "-g", "60,44 1x600", "-"], env=env, capture_output=True).stdout; px = raw.split(b"255\n", 1)[1]
    ys = [y for y in range(600) if px[y*3] > 235 and abs(px[y*3+1]-0xc7) < 20 and px[y*3+2] < 40]; return 44 + ys[-1] - (128 if chat else 38)
def new_chat(): click(360, 44, .8)

def native():
    mark(title="One request, several settings", text="No menus. Optimus changes the system itself.")
    ask("Dark style please, sound at 30 percent, and a timer for my tea, 10 minutes."); time.sleep(1.6)
def calendar():
    mark(title="Your calendar, by asking", text="It works out the date, sets the reminder and adds the place.")
    ask("Lunch with Maya tomorrow at 1 pm at Cafe Luz. Remind me an hour before."); go("Home", 1.2); click(1120, 252, 2.4)
def memory():
    mark(title="It remembers", text="Tell it once. You can see and delete every memory.")
    ask("Remember that I am allergic to nuts."); go("Settings", .6); section(2, 2.4); new_chat(); time.sleep(.6)
def together():
    mark(title="Browser, memory and calendar together", text="A new conversation. It knows about the nuts and finds the right dish.")
    ask("Look at the menu on http://cafe-luz.test:8000, choose a main dish I can eat, and put it in the notes of my lunch with Maya.", allow="chat"); go("Home", .8); click(1120, 252, 2.6)
def approve():
    mark(title="Yellow means it needs your OK", text="Before it buys, books, sends or deletes, it stops and asks.")
    click(790, 677, 1.0); ask("Good. Book the table on that page.", allow="once"); time.sleep(2.2)
def connect():
    new_chat(); mark(title="Your other tools join in", text="Team notes are connected. One request goes from there to the calendar.")
    go("Settings", .6); section(8, 1.8); ask("When is the launch? Check the team notes and put it in my calendar.", allow="chat"); go("Apps", .7); click(748, 150, 1.2); click(914, 53, 1.0); click(752, 320, 2.6)
def schedule():
    new_chat(); mark(title="It works while you do not", text="Schedules run by themselves. Results wait on Home.")
    ask("Every weekday at 8, tell me what is in my calendar today and tomorrow."); go("Settings", .6); section(7, 2.0); s = st()["schedules"]
    if s:
        op(op="run", id=s[-1]["id"]); go("Home", .6); mark(fast=True); time.sleep(1.5); t = time.time()
        while not any(f["title"] == s[-1]["title"] for f in st()["feed"]) and time.time() - t < 90: time.sleep(.3)
        mark(fast=False); time.sleep(3)
def agents():
    new_chat(); mark(title="Helpers work side by side", text="Each agent has its own chat and its own browser tab.")
    ask("Compare the microphones on http://shop.test:8000/nano and http://shop.test:8000/clip. Use one agent for each, then tell me which is better for a desk."); time.sleep(3.2)
def system():
    mark(title="A whole system", text="Task manager, apps, music and settings. All of it can be asked for.")
    go("Activity", 3.2); go("Apps", 1.6); click(883, 150, 1.4); click(700, 160, 2.2); click(1230, 677, 2.2); click(1230, 677, .5); go("Home", 1.5)
SCENES = [native, calendar, memory, together, approve, connect, schedule, agents, system]

for _ in range(100):
    try: op(op="state"); break
    except OSError: time.sleep(.1)
r = op(op="model_set", service="local", base_url="http://127.0.0.1:11434/v1", model=os.environ.get("MODEL", "muse-glimmer-1.5:latest"), effort="low", key=""); print(r)
print(sh("optimus", "connect", "team-notes", "http://127.0.0.1:9100/mcp").stdout.strip())
subprocess.run(["optimus", "key", "connector-team-notes"], env=env, input="demo\n", text=True, capture_output=True); sh("wlrctl", "pointer", "move", "-9999", "-9999"); sh("wlrctl", "pointer", "move", "640", "400"); time.sleep(1.5)
print([(c["name"], c["state"]) for c in st()["connectors"]])
f = OUT / "raw.mkv"; f.unlink(missing_ok=True); R = subprocess.Popen(["wf-recorder", "-D", "-r", "30", "-c", "libx264", "-x", "yuv420p", "-p", "preset=ultrafast", "-p", "crf=14", "-f", str(f)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
while not f.exists() or f.stat().st_size == 0: time.sleep(.02)
T0[0] = time.time(); time.sleep(.6); only = os.environ.get("ONLY", "").split()
for s in SCENES:
    if not only or s.__name__ in only: s()
mark(end=True); R.send_signal(2); R.wait(20); (OUT / "marks.json").write_text(json.dumps(marks, indent=1))
