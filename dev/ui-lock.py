# A tour of the first password and the lock, with the real helper, the real account and the real lock screen.
# Every password here belongs to a throwaway container.
def one(**m):
    s = socket.socket(socket.AF_UNIX); s.settimeout(30); s.connect(RUN + "/optimus.sock"); s.sendall((json.dumps(m) + "\n").encode()); f = s.makefile()
    while True:
        r = json.loads(f.readline())
        if m["op"] == "state" or r.get("event") in ("ok", "error"): return r
def until(f, s=8):
    end = time.time() + s
    while time.time() < end and not f(): time.sleep(.1)
    return bool(f())
def keys(*a): sh("wtype", "-s", "200", "-d", "15", *a); time.sleep(.3)
MARK = pathlib.Path(RUN) / "optimus-locked"; lockers = lambda: sh("pgrep", "-r", "R,S,D", "-x", "swaylock").stdout.split(); account = lambda: sh("passwd", "-S").stdout.split()[1]
def pixels():
    """The colours at a few points, to tell whether the desktop shows."""
    raw = subprocess.run(["grim", "-t", "ppm", "-g", "20,20 340x600", "-"], env=env, capture_output=True).stdout; return raw[-340 * 600 * 3:]
ok("the account starts without a password", account() in ("L", "NP") and not st()["lock"]["secured"], account())
shot("l1-first-start"); home = pixels()
keys("Blue kettle 7"); sh("wtype", "-k", "Return"); time.sleep(.2); keys("Blue kettle 8"); sh("wtype", "-k", "Return"); time.sleep(.5); shot("l2-no-match"); ok("two different passwords are not saved", account() != "P", account()); ok("typing at the first start does not go to the chat", not said(), said())
keys("Blue kettle 7"); sh("wtype", "-k", "Return"); ok("the first password is saved from the screen", until(lambda: account() == "P" and st()["lock"]["secured"]), account()); time.sleep(.5); shot("l3-saved")
click(NAV["Settings"], 677); click(480, 326); time.sleep(.4); shot("l4-security")
click(700, 119); keys("not that one"); click(700, 171); keys("Red kettle 99"); click(1080, 171); keys("Red kettle 99"); sh("wtype", "-k", "Return"); time.sleep(3.5); shot("l5-wrong-present")
r = one(op="password", old="Blue kettle 7", new="Red kettle 99"); ok("a wrong current password changed nothing, the right one does", r["event"] == "ok", r)
r = one(op="lock"); ok("the screen locks", r["event"] == "ok" and bool(lockers()), r); shot("l6-locked"); ok("nothing of the desktop shows", pixels() != home)
keys("Blue kettle 7"); sh("wtype", "-k", "Return"); time.sleep(4); shot("l7-wrong"); ok("an old password does not open it", lockers() and MARK.exists())
sh("pkill", "-KILL", "-x", "swaylock"); time.sleep(.15); a = pixels(); ok("killing the lock screen does not show the desktop", a != home); ok("and a new one comes", until(lambda: bool(lockers()))); time.sleep(.8); shot("l8-after-kill")
D.kill(); D.wait(); sh("pkill", "-KILL", "-x", "swaylock"); time.sleep(.3); ok("without Optimus the screen stays closed", pixels() != home)
D = subprocess.Popen([BIN + "/optimusd"], env=env, stdout=log, stderr=log); ok("Optimus locks again when it is back", until(lambda: bool(lockers()) and MARK.read_text() == "locked")); time.sleep(1.2)
p = ask("type", [("screen_type", {"text": "Red kettle 99"}), lambda t: "result: " + t[:200]]); o = p.communicate(timeout=30)[0]; ok("the AI cannot type at the lock screen", "is locked" in o and lockers(), o)
keys("Red kettle 99"); sh("wtype", "-k", "Return"); ok("the right password opens it", until(lambda: not lockers() and not MARK.exists())); time.sleep(1.5); click(NAV["Home"], 677); shot("l9-open")
D.terminate(); D.wait(); MARK.write_text("start\n"); D = subprocess.Popen([BIN + "/optimusd"], env=env, stdout=log, stderr=log); ok("it locks when the desktop starts", until(lambda: bool(lockers()))); time.sleep(.8)
keys("Red kettle 99"); sh("wtype", "-k", "Return"); ok("and opens", until(lambda: not lockers())); time.sleep(.5)
f = HOME / ".local/share/optimus/display.json"; d = json.loads(f.read_text()) if f.exists() else {}
r = one(op="lock_set", start=True, after=1); t0 = time.time(); ok("it locks by itself after a minute's break", until(lambda: lockers(), 75), r); print("     after %.0f seconds" % (time.time() - t0))
ok("no password in the logs", "kettle" not in open("/tmp/ui.log").read()); ok("no password in Optimus's files", not [p for q in (".local/share/optimus", ".config/optimus") for p in (HOME / q).rglob("*") if p.is_file() and b"kettle" in p.read_bytes()])
for p in (V, S, D, lab): p.terminate()
