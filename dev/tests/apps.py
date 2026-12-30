# Real apps on a real desktop, worked by the names of their controls
D.terminate(); D.wait(); os.environ.update(WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_LIBINPUT_NO_DEVICES="1", GTK_A11Y="atspi")
if not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
    b = subprocess.run(["dbus-daemon", "--session", "--fork", "--print-address"], capture_output=True, text=True).stdout.strip(); os.environ["DBUS_SESSION_BUS_ADDRESS"] = b
subprocess.Popen(["labwc", "-C", "/src/system/labwc", "-s", "sh -c 'echo $DISPLAY > /tmp/display'"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(1); os.environ["WAYLAND_DISPLAY"] = [f for f in os.listdir(RUN) if re.fullmatch(r"wayland-\d+", f)][0]; os.environ["DISPLAY"] = open("/tmp/display").read().strip() if os.path.exists("/tmp/display") else ""
restart(); time.sleep(1); shell = subprocess.Popen([BIN + "/optimus-shell"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
num = lambda text, label, role="": int(re.search(r"\[(\d+)\] " + role + r"[^\n\"]*\"" + re.escape(label) + "\"", text).group(1))
def press(label, role=""): return lambda q: ("app_press", {"number": num(result(q), label, role)})
r, a = ask("sum", [("app_open", {"name": "galculator"}), ("app_read", {"app": "galculator"}), press("7"), press("+"), press("5"), press("="), lambda q: result(q)], approve=True)
ok("a calculator can be worked by name", re.search(r'(shows|contains) "12"', r["text"]), r["text"][:1500]); ok("the owner is asked once for the app", len(a) == 1 and "galculator" in a[0]["why"], a)
restart(); (HOME / "poem.txt").write_text("Roses are red"); subprocess.Popen(["mousepad", str(HOME / "poem.txt")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(2.5)
text = {}
def typed(q): text["t"] = result(q); n = re.search(r"\[(\d+)\] text [^\n]*Roses", text["t"]); return ("app_type", {"number": int(n.group(1)) if n else 9999, "text": "Violets are blue"})
r, a = ask("edit", [("app_read", {"app": "mousepad"}), typed, ("app_read", {"app": "mousepad"}), press("File > Save"), "ok"], approve=lambda e: e["tool"] == "app_type")
ok("text in an editor can be read and changed", "Violets" in json.dumps(model_reqs[-1][1]["messages"][-3:]), text.get("t", "")[:900]); ok("saving asks every time", [e["tool"] for e in a] == ["app_type", "app_press"] and (HOME / "poem.txt").read_text() == "Roses are red", a)
restart(); r, a = ask("evil", [("browser_open", {"url": S + "/evil"}), ("app_read", {"app": "mousepad"}), lambda q: ("app_type", {"number": int(re.search(r"\[(\d+)\] text ", result(q)).group(1)), "text": "rm -rf"}), "ok"], approve=False); ok("a web page cannot type into an app", [e["tool"] for e in a] == ["app_type"], a)
for n in ("optimus", "Optimus", "optimus-shell", "chromium", "foot"):
    ask("x", [("app_read", {"app": n}), "ok"]); ok(f"off limits: {n}", last(model_reqs[-1][1])[0]["is_error"], out()[:200])
restart(); ask("x", [("app_press", {"number": 1}), "ok"]); ok("a number needs a list first", "app_read first" in out(), out())
ask("c", [("clipboard_write", {"text": "copied words"}), ("clipboard_read", {}), "ok"]); ok("the clipboard works both ways", "copied words" in out(), out())
ask("s", [("screenshot", {}), "ok"], approve=True); ok("a screenshot is saved", list((HOME / "Pictures").glob("Screenshot*.png")), out())
restart(); ask("d", [("display_set", {"scale": "125"}), ("display_status", {}), "ok"]); ok("the screen can be enlarged", '"scale":125' in out(), out()); ask("undo"); ok("and set back", '"scale":125' not in (ask("d", [("display_status", {}), "ok"]), out())[1], out())
ask("l", [("lock_screen", {}), "ok"]); ok("no lock without a password to open it", "no password yet" in out() and "Settings, Security" in out(), out())
apps = one(op="apps")["items"]; ok("apps have pictures", len(apps) >= 4 and all(set(x) == {"name", "icon"} for x in apps) and sum(bool(x["icon"]) for x in apps) >= 3, apps)
s = one(op="store"); ok("the store lists known apps", len(s["items"]) >= 35 and all(i["group"] for i in s["items"]), len(s["items"]))
shell.terminate()
