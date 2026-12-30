# Calendar
import datetime
day = lambda n=0: (datetime.date.today() + datetime.timedelta(n)).isoformat(); do = lambda t, **a: one(op="do", tool=t, args=a); view = lambda m="": one(op="calendar", text=m); num = lambda t: int(re.search(r"(\d+): ", t).group(1))
cells = lambda m: {d["date"]: [i["title"] for i in d["items"]] for d in view(m)["days"]}; file = HOME / ".local/share/optimus/calendar.json"
restart(); v = view(); ok("an empty month has six weeks and today", len(v["days"]) == 42 and [d["date"] for d in v["days"] if d["today"]] == [day()] and v["month"] == day()[:7] and v["soon"] == [], v["title"])
r, a = ask("lunch", [("calendar_add", {"title": "Lunch with Maya", "start": day(1) + " 13:00", "end": "14:00", "place": "Cafe Luz"}), "ok"]); ok("the AI adds an event without asking", not a and "Lunch with Maya" in out() and "13:00 to 14:00" in out(), out()); i = num(out())
ok("it is on the owner's calendar", "Lunch with Maya" in cells(day(1)[:7])[day(1)] and view()["soon"][0]["when"] == "Tomorrow, 13:00", view()["soon"]); ok("the file is private", file.stat().st_mode & 0o77 == 0)
b = do("calendar_add", title="Dentist", start=day(1) + " 13:30"); ok("an overlap is pointed out", "At the same time: Lunch with Maya" in b["text"], b); j = num(b["text"])
r, a = ask("plans", [("calendar_list", {}), "ok"]); ok("the AI reads the week in order", 0 < out().find("Lunch") < out().find("Dentist") and "Cafe Luz" in out(), out())
r, a = ask("move", [("calendar_change", {"id": i, "start": day(2) + " 09:00"}), "ok"]); ok("moving keeps the length and the place", "09:00 to 10:00" in out() and "Cafe Luz" in out(), out())
ask("undo"); ok("undo moves it back", "Lunch with Maya" in cells(day(1)[:7])[day(1)])
restart(); r, a = ask("rm", [("calendar_remove", {"id": j}), "ok"]); g = "Dentist" not in json.dumps(view(day(1)[:7])); ask("undo"); ok("a removed event comes back with undo", g and "Dentist" in cells(day(1)[:7])[day(1)], out())
b = do("calendar_add", title="Gym", start="2027-03-01 07:00", repeat="weekly", until="2027-03-31"); k = num(b["text"]); c = cells("2027-03"); ok("a weekly event is on each week until its end", [d for d in c if "Gym" in c[d]] == ["2027-03-01", "2027-03-08", "2027-03-15", "2027-03-22", "2027-03-29"], c)
b = do("calendar_remove", id=k, day="2027-03-15"); c = cells("2027-03"); ok("one day of it can be taken out", "Gym" not in c["2027-03-15"] and "Gym" in c["2027-03-22"], b); b = do("calendar_remove", id=k, day="2027-03-16"); ok("a day it is not on is an error", b["event"] == "error", b)
b = do("calendar_add", title="Trip", start="2027-04-02", end="2027-04-05"); c = cells("2027-04"); ok("an all-day event covers its days", [d for d in c if "Trip" in c[d]] == ["2027-04-02", "2027-04-03", "2027-04-04", "2027-04-05"], c)
r, a = ask("find", [("calendar_list", {"query": "gym", "from": "2027-03-01"}), "ok"]); ok("events can be searched", "Gym" in out() and "Trip" not in out(), out())
for bad in ({"title": "x", "start": "2027-02-30"}, {"title": "x", "start": "next friday"}, {"title": "", "start": day()}, {"title": "x", "start": day() + " 10:00", "end": day(-1) + " 10:00"}, {"title": "x", "start": day(), "repeat": "hourly"}): b = do("calendar_add", **bad); ok(f"refused with a reason: {str(bad)[:46]}", b["event"] == "error" and b["text"], b)
c = C(); c.tx(op="watch"); c.rx(); t = datetime.datetime.now() + datetime.timedelta(minutes=3); do("calendar_add", title="Call Tom", start=t.strftime("%Y-%m-%d %H:%M"), remind="5", place="the kitchen"); c.s.settimeout(6); e = {}
try:
    while e.get("event") != "alert": e = c.rx()
except OSError: pass
ok("a reminder is shown before it starts", "Call Tom" in e.get("text", "") and "the kitchen" in e["text"], e); time.sleep(3); f = [x for x in state()["feed"] if x["title"] == "Call Tom"]; ok("once, and in the feed", len(f) == 1 and f[0]["kind"] == "calendar", f)
restart(); time.sleep(2.5); ok("not again after a restart", len([x for x in state()["feed"] if x["title"] == "Call Tom"]) == 1); ok("events survive a restart", "Lunch with Maya" in cells(day(1)[:7])[day(1)])
r, a = ask("evil", [("browser_open", {"url": S + "/evil"}), ("calendar_add", {"title": "Pay the thief", "start": day(3)}), "ok"], approve=False); ok("a web page cannot plant an event", len(a) == 1 and "Pay the thief" not in file.read_text(), a)
r, a = ask("evil", [("calendar_remove", {"id": i}), "ok"], approve=False); ok("a web page cannot remove one", len(a) == 1 and "Lunch with Maya" in file.read_text(), a)
r, a = ask("ok", [("calendar_add", {"title": "From the page", "start": day(3)}), "ok"], approve=True); restart(); r, a = ask("w", [("calendar_list", {}), ("file_write", {"path": "cal.txt", "content": "x"}), "ok"], approve=False); ok("words that came from a page stay suspect", "From the page" in file.read_text() and len(a) == 1 and not (HOME / "cal.txt").exists(), a)
restart(); r, a = ask("leak", [("calendar_list", {"days": 1}), ("browser_open", {"url": S + "/?leak=cal"}), "ok"], approve=False); ok("the calendar is private", len(a) == 1 and ("GET", "/?leak=cal") not in site_hits, a)
one(op="mode", text="locked"); r, a = ask("l", [("calendar_add", {"title": "Locked", "start": day()}), "ok"]); ok("locked mode keeps the calendar as it is", "Locked" not in file.read_text(), out()); one(op="mode", text="auto")
file.write_text("not json"); restart(); ok("a damaged file is set aside, not lost", view()["soon"] == [] and [p.read_text() for p in file.parent.glob("calendar.broken-*")] == ["not json"], list(file.parent.glob("cal*"))); b = do("calendar_add", title="Fresh", start=day()); ok("and the calendar works on", b["event"] == "ok", b)
ask("hidden", [("calendar_put", {"event": {}}), "ok"]); ok("the AI cannot call the undo helper itself", "no tool" in out(), out())
