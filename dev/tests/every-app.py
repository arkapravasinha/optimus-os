# Opens every installed app and reports how the AI can work it. Usage: see dev/every-app.sh. Not part of the normal run.
exec(open("/src/dev/tests/apps.py").read().split("\nrestart(); time.sleep(1); shell")[0]); restart(); time.sleep(1)
shell = subprocess.Popen([BIN + "/optimus-shell"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(1)
want = os.environ.get("ONLY", "").split(","); names = [x["name"] for x in one(op="apps")["items"] if not want[0] or any(w.lower() in x["name"].lower() for w in want)]
def wins(): return subprocess.run(["wlrctl", "toplevel", "list"], capture_output=True, text=True).stdout.splitlines()
def tool(t, **a): c = C(); c.s.settimeout(100); c.tx(op="do", tool=t, args=a); r = c.rx(); return r
for n in names:
    base = set(wins()); t = time.time(); r = tool("app_open", name=n); time.sleep(3)
    for i in range(int(os.environ.get("TRIES", "8"))):  # big apps show a picture first and need a while
        new = [w for w in wins() if w not in base and "optimus" not in w]
        if "[" in tool("app_read", app="")["text"][:4000]: break
        time.sleep(2)
    app = new[0].split(": ")[0] if new else ""; x = tool("app_read", app=""); tx = x["text"]; ctl = re.findall(r"^\[\d+\] ([^\"]+?) (\"(?:[^\"\\]|\\.)*\")", tx, re.M); named = [c for c in ctl if c[1] != '""']
    head = tx.splitlines()[1][:50] if x["event"] == "ok" and len(tx.splitlines()) > 1 else tx[:110]
    way = "BY NAME" if len(named) >= 1 else "PICTURE" if new else "NO WINDOW"
    print(f"{way:9} {n[:26]:26} window={app[:30]:30} controls={len(ctl):3} named={len(named):3} open+read={time.time() - t - 3:4.1f}s | {head if way != 'BY NAME' else ', '.join(c[1] for c in named[:5])[:110]}" + (f" | {r['text'][:90]}" if r["event"] == "error" else ""), flush=True)
    if os.environ.get("SHOW"): print(tx[:6000])
    if os.environ.get("SHOTS"): subprocess.run(["grim", "-s", "0.5", f"/shots/{re.sub('[^A-Za-z0-9]', '', n)}.png"])
    for w in wins():
        if "optimus" not in w: subprocess.run(["wlrctl", "toplevel", "close", "app_id:" + w.split(": ")[0]], capture_output=True)
    time.sleep(.5); keep = {"optimusd", "optimus-shell", "labwc", "python3", "dbus-daemon", "su", "sh", "at-spi-bus-laun", "at-spi2-registr", "ps", "mpv"}
    for l in subprocess.run(["ps", "-u", "optimus", "-o", "pid=,comm="], capture_output=True, text=True).stdout.splitlines():
        p, c = l.split(None, 1)
        if c.strip() not in keep: subprocess.run(["kill", "-9", p], capture_output=True)
