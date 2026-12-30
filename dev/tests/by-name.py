# Apps of the older kinds (Qt 5, Java) must work by name through to the result, without one picture. Usage: see dev/by-name.sh. Not part of the normal run.
exec(open("/src/dev/tests/apps.py").read().split("\nrestart(); time.sleep(1); shell")[0]); restart(); time.sleep(1)
def tool(t, **a): c = C(); c.s.settimeout(100); c.tx(op="do", tool=t, args=a); r = c.rx(); pics.append("image" in json.dumps(r)[:200] or "The screen now" in r.get("text", "")); return r
def num(text, label, role=""): m = re.search(r"\[(\d+)\] " + role + r"[^\n\"]*\"" + re.escape(label) + "\"", text); return int(m.group(1)) if m else 9999
def read(app="", find=""): return tool("app_read", app=app, find=find)["text"]
def go(label, app=""): return tool("app_press", number=num(read(app), label))
def field(text): m = re.search(r"\[(\d+)\] text", text); return int(m.group(1)) if m else 9999
def end(*n): [subprocess.run(["pkill", "-9", "-f", x]) for x in n]; time.sleep(1)
def until(f, s=25):
    for _ in range(s * 2):
        if f(): return True
        time.sleep(.5)
    return False
pics = []; one(op="mode", text="everything")

OUT = HOME / "name.scad"; r = tool("app_open", name="OpenSCAD"); time.sleep(3); r = go("New"); ok("OpenSCAD (Qt 5): a button opens the editor", "Untitled" in r["text"], r["text"][:200])
r = tool("app_type", number=field(read()), text="cube(7);"); ok("OpenSCAD: its editor takes text", "8 characters" in r["text"], r)
r = go("File > Save As..."); ok("OpenSCAD: a menu item that opens a dialog counts as pressed", r["event"] == "ok" and "Save File" in r["text"], r["text"][:200])
r = tool("app_type", number=num(r["text"], "File name:", "text"), text=str(OUT)); r = go("Save"); time.sleep(1); ok("OpenSCAD: the work really is saved", OUT.exists() and OUT.read_text().strip() == "cube(7);", r["text"][:200])
r = tool("screen_key", key="ctrl+a"); ok("keys answer with words", r["event"] == "ok" and "OpenSCAD" in r["text"].splitlines()[0] and "[" in r["text"], r["text"][:200]); end("openscad"); time.sleep(1.5)  # the owner's controls rest for a moment after the AI used the keyboard

r = tool("app_open", name="VLC media player"); ok("VLC opens", until(lambda: num(read("vlc"), "Continue") != 9999), (r["text"], read("vlc")[:200], subprocess.run("wlrctl toplevel list; pgrep -a vlc; pgrep -a Xwayland", shell=True, capture_output=True, text=True).stdout)); go("Continue"); t = read("vlc"); m = re.search(r"\[(\d+)\] slider without a name at 100", t); r = tool("app_type", number=int(m.group(1)) if m else 9999, text="40"); ok("VLC (Qt 5): the volume slider takes a number", "at 40" in r["text"], (r["text"][:200], t[:900]))
t = read("vlc", "seek"); t = read("vlc"); m = re.search(r"\[(\d+)\] slider[^\n]*unavailable", t); r = tool("app_type", number=int(m.group(1)) if m else 9999, text="5"); ok("VLC: what is greyed out cannot be moved", r["event"] == "error" and "unavailable" in r["text"], r)
t = read("vlc", "volume"); ok("find keeps only matching lines", "Increase Volume" in t and "Playlist" not in t, t[:300]); end("vlc")

r = tool("app_open", name="Arduino IDE"); ok("Arduino (Java): its first question is read", until(lambda: "Ignore" in read()), read()[:200]); go("Ignore")
ok("Arduino: its window comes up and is read", until(lambda: num(read("arduino"), "Sketch > Verify/Compile") != 9999), read()[:300]); t = read("arduino"); n = field(t)
r = tool("app_type", number=n, text="void setup() {}\nvoid loop() { delay(9); }"); t = read("arduino"); ok("Arduino: its editor takes text", "delay(9)" in t, (r["text"][:200], t[:300])); end("java")
ok("no picture was taken", len(pics) > 15 and not any(pics), pics); one(op="mode", text="auto")
