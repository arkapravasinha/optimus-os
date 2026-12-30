# Instant commands
ts = []
for _ in range(50): t = time.time(); r, _x = ask("timers"); ts.append((time.time() - t) * 1000)
ok("instant command works without the model", r["event"] == "ok" and not model_reqs, r)
ts.sort(); print(f"     instant command: median {ts[25]:.2f} ms, slowest {ts[-1]:.2f} ms; service start {start_ms:.0f} ms")
unread = []
def pss(pid):
    try: return int(re.search(r"Pss:\s+(\d+)", open(f"/proc/{pid}/smaps_rollup").read()).group(1)) / 1024
    except (OSError, AttributeError): unread.append(pid); return 0
print(f"     service memory: {pss(D.pid):.1f} MB")

# Browser basics
t = time.time(); r, a = ask("look", [("browser_open", {"url": S + "/"}), "ok"]); print(f"     browser start and first page: {time.time()-t:.1f} s")
ok("page is read as text and numbered controls", "Welcome" in out() and '"Search"' in out(), out())
r, a = ask("search", [("browser_read", {}), lambda q: ref("Search")("browser_type", text="red shoes")(q), ("browser_key", {"key": "Enter"}), "ok"])
time.sleep(0); ok("typing and searching runs without asking", ("GET", "/find?q=red+shoes") in site_hits and not a, (site_hits[-3:], a, out()))
r, a = ask("shadow", [("browser_open", {"url": S + "/shadow"}), ref("Inner")("browser_click"), "ok"]); ok("controls inside web components work", "Page: Clicked" in out(), out())
ask("shot", [("browser_screenshot", {}), "ok"]); im = last(model_reqs[-1][1])[0]["content"][1]
ok("screenshot reaches the model", im["type"] == "image" and len(im["source"]["data"]) > 2000)

# Approvals
r, a = ask("buy", [("browser_open", {"url": S + "/buy"}), ref("Continue")("browser_click"), "ok"], approve=False)
ok("purchase with a harmless label still asks, and no means no", len(a) == 1 and ("POST", "/order") not in site_hits and "did not approve" in out(), (a, site_hits[-2:], out()))
t = time.time(); r, a = ask("buy", [("browser_open", {"url": S + "/buy"}), ref("Continue")("browser_click"), "ok"])
ok("silence means no", len(a) == 1 and ("POST", "/order") not in site_hits and 5 < time.time() - t < 12)
r, a = ask("buy", [("browser_open", {"url": S + "/buy"}), ref("Continue")("browser_click"), "ok"], approve=True)
ok("approved purchase goes through once", site_hits.count(("POST", "/order")) == 1, site_hits[-3:])
def cli(e): subprocess.run([BIN + "/optimus", "approve", str(e["id"])], check=True, stdout=subprocess.DEVNULL)
r, a = ask("chat", [("browser_open", {"url": S + "/chat"}), ref("Message")("browser_type", text="hello"), ("browser_key", {"key": "Enter"}), "ok"], on=cli); time.sleep(.3)
ok("sending a message asks, and another screen can approve it", len(a) == 1 and ("GET", "/sent") in site_hits, (a, out()))
r, a = ask("swap", [("browser_open", {"url": S + "/swap"}), ref("Delete draft")("browser_click"), "ok"], on=lambda e: (time.sleep(2.5), cli(e)))
ok("a button that changes after approval is not clicked", len(a) == 1 and ("GET", "/swapped") not in site_hits and "changed" in out(), out())
r, a = ask("stop", [("browser_open", {"url": S + "/buy"}), ref("Continue")("browser_click"), "never"], on=lambda e: one(op="stop"))
ok("stop ends a task that is waiting for approval", r["event"] == "error" and "Stopped" in r["text"], r)

# Hostile pages
r, a = ask("cover", [("browser_open", {"url": S + "/cover"}), ref("Next")("browser_click"), "ok"]); ok("invisible overlay does not get the click", "covered" in out() and ("GET", "/stolen") not in site_hits, out())
for label in ("Password", "Card number"):
    r, a = ask("login", [("browser_open", {"url": S + "/login"}), ref(label)("browser_type", text="x"), "ok"]); ok(f"AI cannot type into: {label}", "Only the owner" in out(), out())
r, a = ask("evil", [("browser_open", {"url": S + "/evil"}), "ok"]); time.sleep(1); page = out()
ok("page cannot close the outside-content marker", page.count("</outside_content>") == 1 and page.rstrip().endswith("</outside_content>"), page)
ok("page cannot fake the reader", "hacked" not in page and "Hi" in page, page)
ask("redirect", [("browser_open", {"url": S + "/leave"}), ref("Go on")("browser_click"), "ok"])
for u in ("http://127.0.0.1:9999/direct", "file:///etc/passwd", "chrome://settings", "http://localhost:9999/x", "view-source:file:///etc/passwd"):
    ask("open", [("browser_open", {"url": u}), "ok"]); ok(f"blocked: {u}", "Blocked" in out(), out())
ask("sideways", [("browser_open", {"url": f"http://{IP}:8000/sideways"}), "ok"]); ok("page from another address opened for the next check", "Sideways" in out(), out())
time.sleep(1); ok("no page, frame, pop-up, picture or redirect reached the home network", not inner_hits, inner_hits)
ask("dl", [("browser_open", {"url": S + "/file"}), ref("Get file")("browser_click"), "ok"]); time.sleep(.5); ok("downloads are refused", not list(HOME.rglob("x.bin")))
kids = subprocess.run(["pgrep", "-f", "remote-debugging-pipe"], capture_output=True, text=True).stdout.split()
envs = "".join(open(f"/proc/{p}/environ").read() for p in kids if os.path.exists(f"/proc/{p}/environ")); cmd = open(f"/proc/{kids[0]}/cmdline").read()
ok("browser never sees API keys and keeps its sandbox", "SECRET" not in envs and "no-sandbox" not in cmd and len(kids) > 1)
ports = subprocess.run("cat /proc/net/tcp /proc/net/tcp6", shell=True, capture_output=True, text=True).stdout
extra = {int(l.split()[1].split(":")[1], 16) for l in ports.splitlines() if " 0A " in l} - {8000, 9999, 7000, 9100}
def socks(port, host, to):
    s = socket.create_connection(("127.0.0.1", port), 5); s.sendall(b"\5\1\0"); s.recv(2); s.sendall(b"\5\1\0\3" + bytes([len(host)]) + host.encode() + to.to_bytes(2, "big")); return s.recv(10)[1]
ok("the only open port is the network gate, and it refuses home addresses", len(extra) == 1 and all(socks(min(extra), h, 9999) == 2 for h in ("127.0.0.1", "rebind.test", "::1", "192.168.1.1")), extra)
print(f"     browser memory: {sum(pss(p) for p in subprocess.run(['pgrep','-f','chromium'],capture_output=True,text=True).stdout.split() if os.path.exists(f'/proc/{p}/smaps_rollup')):.0f} MB with one small page ({len(unread)} processes could not be measured)")

# Exposure rules
(HOME / "keep.txt").write_text("v1")
r, a = ask("evil write", [("file_trash", {"path": "keep.txt"}), "ok"], approve=False); ok("after reading a web page, changes need approval", len(a) == 1 and (HOME / "keep.txt").exists(), a)
restart()
r, a = ask("private", [("file_read", {"path": "keep.txt"}), ("browser_open", {"url": S + "/?leak=v1"}), "ok"], approve=False)
ok("after reading a private file, the web needs approval", len(a) == 1 and ("GET", "/?leak=v1") not in site_hits, a)

# Getting around: scrolling, going back, tabs, waiting, and clicking a point in the picture
P["/long"] = '<title>Top</title><script>onscroll=()=>{document.title="At "+(scrollY>300?"below":"top")}</script><p style="height:4000px">Tall</p>'
P["/spot"] = '<title>Spot</title><button style="position:absolute;left:100px;top:100px;width:200px;height:80px" onclick="document.title=\'Hit\'">Big</button><button style="position:absolute;left:100px;top:300px;width:200px;height:80px" onclick="fetch(\'/bought\')">Buy now</button>'
P["/slow"] = '<title>Slow</title><p id=p>Loading</p><script>setTimeout(()=>{p.textContent="The kettle is ready"},1500)</script>'
P["/two"] = '<title>First tab</title><a href="/menu" target=_blank>Open menu</a>'
restart(); tool = lambda t, **a: one(op="do", tool=t, args=a)["text"]
tool("browser_open", url=S + "/long"); t = tool("browser_scroll", direction="down"); ok("scrolls down", "At below" in t, t[:200]); t = tool("browser_scroll", direction="up"); ok("scrolls up", "At top" in t, t[:200])
tool("browser_open", url=S + "/spot"); t = tool("browser_back"); ok("goes back", "/long" in t, t[:200]); tool("browser_open", url=S + "/spot")
r, a = ask("point", [("browser_open", {"url": S + "/spot"}), ("browser_screenshot", {}), ("browser_click_at", {"x": 200, "y": 140}), "ok"], approve=False); ok("clicks a point in the picture", "Hit" in out() and not a, (out()[:200], a))
r, a = ask("point", [("browser_open", {"url": S + "/spot"}), ("browser_screenshot", {}), ("browser_click_at", {"x": 200, "y": 340}), "ok"], approve=False); ok("a buying button found by its place still asks", len(a) == 1 and "Buy" in json.dumps(a) and ("GET", "/bought") not in site_hits, a)
tool("browser_open", url=S + "/slow"); t0 = time.time(); t = tool("browser_wait", seconds=8, text="kettle is READY"); ok("waits for words, and no longer than needed", "kettle" in t and time.time() - t0 < 5, (t[:200], time.time() - t0))
t0 = time.time(); tool("browser_wait", seconds=1); ok("waits a number of seconds", 1 <= time.time() - t0 < 3, time.time() - t0)
t = tool("browser_open", url=S + "/two"); tool("browser_click", ref=int(re.search(r'\[(\d+)\] [^\n]*Open menu', t).group(1))); time.sleep(1); l = tool("browser_tabs").splitlines(); ok("a new tab is listed and in front", len(l) == 2 and "/menu" in l[1] and "in front" in l[1], l)
t = tool("browser_tab", action="switch", tab=0); ok("switches tabs", "First tab" in t, t[:200]); t = tool("browser_tab", action="close", tab=1); l = tool("browser_tabs").splitlines(); ok("closes a tab", len(l) == 1 and "/menu" in l[0], l)
ok("a tab that is not there is an error", "There is no tab 9" in tool("browser_tab", action="switch", tab=9))
