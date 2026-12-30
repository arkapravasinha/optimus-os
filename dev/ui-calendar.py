# A fourth tour: the calendar by hand, and both ways to allow more
import datetime
def op(**m):
    s = socket.socket(socket.AF_UNIX); s.settimeout(30); s.connect(RUN + "/optimus.sock"); s.sendall((json.dumps(m) + "\n").encode()); return json.loads(s.makefile().readline())
today = datetime.date.today(); day = lambda n: (today + datetime.timedelta(n)).isoformat(); add = lambda **a: op(op="do", tool="calendar_add", args=a)
for a in [dict(title="Team breakfast", start=day(0) + " 23:30", end="23:50", place="Kitchen"), dict(title="Lunch with Maya", start=day(1) + " 13:00", end="14:30", place="Cafe Luz", notes="Bring the book"), dict(title="Dentist", start=day(1) + " 16:00"), dict(title="Call home", start=day(1) + " 19:00"), dict(title="Lisbon", start=day(4), end=day(7)), dict(title="Gym", start=day(-20) + " 07:00", end="08:00", repeat="weekly")]: r = add(**a); r["event"] == "ok" or print(r)
time.sleep(.5); shot("c0-home"); click(NAV["Apps"], 677); shot("c1-apps"); click(NAV["Home"], 677); click(1100, 250); time.sleep(.6); shot("c2-from-home")
sh("wlrctl", "pointer", "move", "-60", "300"); shot("c3-day"); click(1224, 53); shot("c4-form"); sh("wtype", "-s", "200", "-d", "15", "Book club"); shot("c5-named")
def fill(x, y, s): click(x, y); sh("wtype", "-k", "End", *["-k", "BackSpace"] * 14); sh("wtype", "-s", "120", "-d", "15", s); time.sleep(.2)
names = lambda d: [i["title"] for x in op(op="calendar", text=d[:7])["days"] if x["date"] == d for i in x["items"]]
fill(1198, 272, "25:00"); click(1100, 554); time.sleep(.4); shot("c6-wrong-time"); ok("a wrong time is explained and nothing is added", "Book club" not in names(day(0)))
fill(1198, 272, "18:00"); fill(1198, 350, "19:30"); click(1096, 426); sh("wlrctl", "pointer", "move", "0", "150"); shot("c7-ready"); click(1100, 580); time.sleep(.6)
ok("an event is added by hand", "Book club" in names(day(0)), names(day(0))); shot("c8-added"); ok("it repeats each week as chosen", "Book club" in names(day(7)), names(day(7)))
click(1100, 126); shot("c9-change"); fill(1100, 102, "Reading group"); click(1000, 554); time.sleep(.6); shot("c10-changed"); ok("an event is changed by hand", "Reading group" in names(day(0)) and "Book club" not in names(day(0)), names(day(0)))
click(1100, 126); click(1020, 606); time.sleep(.6); shot("c11-one-day"); ok("one day of a repeating event is removed by hand", "Reading group" not in names(day(0)) and "Reading group" in names(day(7)), (names(day(0)), names(day(7))))
click(914, 53); time.sleep(.5); shot("c12-next-month"); click(815, 53); time.sleep(.5)
script[:] = [("calendar_add", {"title": "Piano lesson", "start": day(0) + " 17:00"}), "Your piano lesson is in the calendar, today at 17:00."]; click(180, 665); sh("wtype", "-s", "200", "-d", "15", "piano lesson today at 5"); sh("wtype", "-k", "Return"); time.sleep(1.2); shot("c13-asked"); ok("an event asked for in the chat appears on the page", "Piano lesson" in names(day(0)))
# Approvals
w = lambda n: ("file_write", {"path": n, "content": "x"}); steps = [("browser_open", {"url": "http://127.0.0.1:7000/"}), w("t1.txt"), w("t2.txt"), "Both notes are saved."]
p = ask("save two notes about this page", steps); a = waiting(); click(NAV["Home"], 677); shot("a1-chat-offer"); ok("the card offers this chat", a and a[0]["offer"], a)
click(200, card_y(chat=True) + 50); o = p.communicate(timeout=30)[0]; ok("Allow for this chat works with the mouse", "Both notes" in o and not st()["waiting"], (o, st()["waiting"]))
click(297, 44); shot("a2-modes")
click(200, 240); time.sleep(.4); shot("a3-sure"); ok("one click on Everything only asks", st()["mode"] == "auto", st()["mode"])
click(200, 240); time.sleep(.3); ok("a second click in the same place cancels", st()["mode"] == "auto", st()["mode"])
click(297, 44); click(200, 260); shot("a4-stacked"); click(200, card_y()); time.sleep(.4); s = st(); shot("a5-everything"); ok("Allow everything switches it on until a set time", s["mode"] == "everything" and s["ends"], (s["mode"], s["ends"]))
p = ask("delete the first note", [("file_trash", {"path": "t1.txt"}), "It is in the trash."]); o = p.communicate(timeout=30)[0]; ok("then nothing asks", not st()["waiting"] and not (HOME / "t1.txt").exists(), o)
click(297, 44); click(200, 105); time.sleep(.4); ok("Auto takes it back", st()["mode"] == "auto", st()["mode"]); sh("wlrctl", "pointer", "move", "300", "300")
op(op="do", tool="appearance", args={"style": "dark"}); click(NAV["Apps"], 677); sh(BIN + "/optimus", "approve", "0"); click(748, 150); time.sleep(.6); shot("c14-dark"); print("memory MB: service %.1f, screen %.1f" % (pss(D.pid), pss(S.pid)))
for p in (V, S, D, lab): p.terminate()
