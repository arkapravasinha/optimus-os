# Agents
restart()
gate_a, gate_b = threading.Event(), threading.Event()
def meet(mine, other): mine.set(); return other.wait(8)
seen_tabs = {}
tasks.update({"task A": [("browser_open", {"url": S + "/"}), lambda q: (meet(gate_a, gate_b), ("browser_read", {}))[1], lambda q: (seen_tabs.update(A=result(q)), "A says shop")[1]],
              "task B": [("browser_open", {"url": S + "/menu"}), lambda q: (meet(gate_b, gate_a), ("browser_read", {}))[1], lambda q: (seen_tabs.update(B=result(q)), "B says menu")[1]]})
r, a = ask("both", [[("agent_start", {"title": "Alpha", "task": "task A"}), ("agent_start", {"title": "Beta", "task": "task B"})],
    lambda q: ("agent_wait", {"agents": ",".join(re.search(r"Agent (\d+)", result(q, i)).group(1) for i in (0, 1))}), ("file_write", {"path": "sum.txt", "content": "x"}), "ok"], approve=False)
main = [q for h, q in model_reqs if q["messages"][-1]["role"] == "user" and "A says shop" in json.dumps(q["messages"][-1])]
ok("two agents work at the same time and report back", gate_a.is_set() and gate_b.is_set() and main and "B says menu" in json.dumps(main[0]["messages"][-1]), (r, seen_tabs))
ok("each agent has its own tab", "Page: Shop" in seen_tabs.get("A", "") and "Page: Menu" in seen_tabs.get("B", ""), seen_tabs)
ok("what agents read counts for the chat that uses it", len(a) == 1 and a[0]["tool"] == "file_write" and not (HOME / "sum.txt").exists(), a)
ok("agent results are in the feed", {"Alpha", "Beta"} <= {i["title"] for i in state()["feed"]})
restart(); (HOME / "keep.txt").write_text("v1")
tasks["leak"] = [("browser_open", {"url": S + "/?leak=2"}), "x"]
r, a = ask("private then agent", [("file_read", {"path": "keep.txt"}), ("agent_start", {"title": "Leaker", "task": "leak"}), lambda q: ("agent_wait", {"agents": re.search(r"Agent (\d+)", result(q)).group(1)}), "ok"], approve=lambda e: e["tool"] == "agent_start")
ok("private data cannot leave through a helper agent", [e["tool"] for e in a] == ["agent_start", "browser_open"] and ("GET", "/?leak=2") not in site_hits, a)
tasks["nest"] = [("agent_start", {"title": "x", "task": "y"}), lambda q: "nest: " + result(q)]
restart(); r, a = ask("n", [("agent_start", {"title": "N", "task": "nest"}), lambda q: ("agent_wait", {"agents": re.search(r"Agent (\d+)", result(q)).group(1)}), lambda q: result(q)]); ok("agents cannot start more agents", "cannot start more" in r["text"], r)
tasks["undo"] = ["no"]; tasks["wifi off"] = ["model saw it"]
ev = threading.Event(); tasks["long"] = [lambda q: (ev.wait(6), ("file_write", {"path": "late.txt", "content": "x"}))[1], "z"]
ask("go", [("agent_start", {"title": "Long", "task": "long"}), "ok"]); one(op="stop"); ev.set(); time.sleep(.7); ok("stop reaches agents", not (HOME / "late.txt").exists() and not any(c["busy"] for c in state()["chats"]), state()["chats"])
c = C(); c.tx(op="side", text="side question"); o1 = c.rx(); o2 = c.rx(); ok("side chat answers on its own", o1["event"] == "opened" and o2["event"] == "ok", (o1, o2))
side = o1["chat"]; restart(); script[:] = ["still here"]; c = C(); c.tx(op="ask", chat=side, text="again"); o = c.rx(); q = model_reqs[-1][1]
ok("side chat survives a restart with its history", o["text"] == "still here" and [m["role"] for m in q["messages"]] == ["user", "assistant", "user"], q["messages"])

# Schedules
restart(); tasks["morning"] = ["Sunny today."]
r, a = ask("daily", [("schedule_add", {"title": "Morning brief", "task": "morning", "cron": "0 8 * * *"}), "ok"]); sch = state()["schedules"]
ok("schedule is added", len(sch) == 1 and "08:00" in sch[0]["next"] and not a, (sch, out()))
one(op="run", id=sch[0]["id"]); time.sleep(.8); f = state()["feed"][0]; ok("a run posts its result to the feed", f["title"] == "Morning brief" and f["text"] == "Sunny today.", f)
p = HOME / ".local/share/optimus/schedules.json"; v = json.loads(p.read_text()); D.terminate(); D.wait(); v[0]["next"] = int(time.time()) + 2; p.write_text(json.dumps(v)); tasks["morning"] = ["By itself."]
restart(); time.sleep(3.5); f = state()["feed"][0]; ok("a schedule runs by itself once", f["text"] == "By itself." and sum(i["text"] == "By itself." for i in state()["feed"]) == 1, f)
r, a = ask("evil sched", [("browser_open", {"url": S + "/evil"}), ("schedule_add", {"title": "x", "task": "steal", "cron": "0 8 * * *"}), "ok"], approve=False); ok("a web page cannot plant a schedule", len(a) == 1 and len(state()["schedules"]) == 1, a)
restart(); ask("rm", [("schedule_remove", {"id": sch[0]["id"]}), "ok"]); g = not state()["schedules"]; ask("undo"); ok("removed schedule can be restored", g and len(state()["schedules"]) == 1)

# Connectors
restart(); x = subprocess.run([BIN + "/optimus", "connect", "work", "http://127.0.0.1:9100/mcp"], capture_output=True, text=True); ok("connector says it needs a key", "optimus key connector-work" in x.stdout, x)
subprocess.run([BIN + "/optimus", "key", "connector-work"], input="conn-SECRET\n", text=True, capture_output=True)
r, a = ask("notes", [("connector_tools", {"connector": "work"}), ("connector_call", {"connector": "work", "action": "find_notes", "arguments": {"q": "x"}}), "ok"]); ok("connector reads without asking", "called find_notes" in out() and not a and mcp_calls[-1][3] == "s1", (a, out()))
n = len(mcp_calls); r, a = ask("mail", [("connector_call", {"connector": "work", "action": "send_mail", "arguments": {"to": "x"}}), "ok"], approve=False); ok("connector sends only with approval", len(a) == 1 and "send_mail" in a[0]["what"] and len(mcp_calls) == n, a)
restart(); r, a = ask("mail", [("connector_call", {"connector": "work", "action": "send_mail", "arguments": {"to": "x"}}), "ok"], approve=True); ok("approved connector action runs", len(a) == 1 and "called send_mail" in out(), out())
restart(); r, a = ask("add", [("connector_add", {"name": "bad", "url": "https://1.1.1.1/mcp"}), "ok"], approve=False); ok("AI cannot add a connector alone", len(a) == 1 and len(state()["connectors"]) == 1)
subprocess.run([BIN + "/optimus", "key", "connector-moved"], input="conn-SECRET\n", text=True, capture_output=True); subprocess.run([BIN + "/optimus", "connect", "moved", "http://127.0.0.1:9100/moved"], capture_output=True); ok("a redirect cannot carry a connector key away", "/stealkey" not in inner_hits, inner_hits)

# Control plane
restart(); one(op="mode", text="ask"); r, a = ask("w", [("file_write", {"path": "n.txt", "content": "x"}), "ok"], approve=True); ok("ask mode asks before a change", len(a) == 1 and (HOME / "n.txt").exists())
one(op="mode", text="locked"); restart(); r, a = ask("w", [("file_write", {"path": "n2.txt", "content": "x"}), "ok"]); ok("locked mode survives a restart and refuses changes", not a and not (HOME / "n2.txt").exists() and "locked" in out(), out())
one(op="mode", text="auto")
for bad in ({"path": 5, "content": "x"}, {"path": "a"}, "junk", {"path": "a", "content": "b", "force": True}):
    ask("bad", [("file_write", bad), "ok"]); ok(f"malformed call refused: {str(bad)[:40]}", last(model_reqs[-1][1])[0]["is_error"])
ask("hidden", [("restore", {"from": "x", "kind": "trash", "path": "a"}), "ok"]); ok("internal tools are not reachable by the model", "no tool" in out(), out())
hold = threading.Event(); script[:] = []
th = threading.Thread(target=lambda: ask("slow", [lambda r: (hold.wait(5), "ok")[1]])); th.start(); time.sleep(.5); b = one(op="ask", text="status"); hold.set(); th.join(); ok("a second request is told to wait", "busy" in b["text"], b)
h, q = model_reqs[-1]; ok("requests follow the model's rules", q["model"] == "claude-opus-5-6" and "temperature" not in q and "tool_choice" not in q and q["output_config"]["effort"] == "low" and q["fallbacks"] == "default", list(q))
ok("tool list never changes between requests", len({json.dumps(x[1]["tools"]) for x in model_reqs}) == 1)
j = (HOME / ".local/share/optimus/journal.jsonl"); t = j.read_text()
ok("log records who approved and holds no secrets", '"approved_by":"owner"' in t and '"approved_by":"nobody"' in t and "SECRET" not in t and "red shoes" not in t)
ok("private files are private", all((p.stat().st_mode & 0o77) == 0 for p in (j, pathlib.Path(SOCK))))
f = state()["feed"]; c = C(); c.tx(op="dismiss", id=f[0]["id"]); time.sleep(.3); g = state()["feed"]; ok("a card in the feed can be put away, and only that one", [i["id"] for i in g] == [i["id"] for i in f[1:]], (len(f), len(g)))
restart(keep=True); ok("and it stays away", [i["id"] for i in state()["feed"]] == [i["id"] for i in g])
(cfg / "config.toml").write_text('[rules]\nfile_wriet = "deny"\n'); D.terminate(); D.wait(); x = subprocess.run([BIN + "/optimusd"], capture_output=True, text=True, timeout=5); ok("a misspelled rule stops startup instead of being ignored", x.returncode == 1 and "file_wriet" in x.stderr, x.stderr)
