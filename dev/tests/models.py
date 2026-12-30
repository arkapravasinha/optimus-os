# Streaming, model services and the task manager
import stat
plan, seen_keys = {"mode": ""}, []
def words(n=1): return [f"w{i} " for i in range(n)]
class Stream(Quiet):
    protocol_version = "HTTP/1.0"
    def do_GET(self):
        seen_keys.append((self.path, self.headers.get("authorization"), self.headers.get("x-api-key")))
        if "Bearer good-KEY" != self.headers.get("authorization"): return self.out("", 401)
        self.out(json.dumps({"data": [{"id": "models/zeta"}, {"id": "alpha"}]}), content_type="application/json")
    def do_POST(self):
        r = json.loads(self.rfile.read(int(self.headers["content-length"]))); model_reqs.append((dict(self.headers), r)); seen_keys.append((self.path, self.headers.get("authorization"), self.headers.get("x-api-key"))); m = plan["mode"]; plan["calls"] = plan.get("calls", 0) + 1
        self.send_response(200); self.send_header("content-type", "text/event-stream; charset=utf-8"); self.end_headers()
        def ev(v): self.wfile.write(f"event: {v.get('type', 'x')}\ndata: {json.dumps(v)}\n\n".encode()); self.wfile.flush()
        if self.path.endswith("/chat/completions"):
            if r["messages"][-1]["role"] == "tool": ev({"choices": [{"delta": {"content": "file " + r["messages"][-1]["content"]}, "finish_reason": None}]}); ev({"choices": [{"delta": {}, "finish_reason": "stop"}]})
            else:
                for d in ({"content": "Let me see. "}, {"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "clock", "arguments": ""}}]}, {"tool_calls": [{"index": 0, "function": {"arguments": "{}"}}]}): ev({"choices": [{"delta": d}]})
                ev({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]})
            return self.wfile.write(b"data: [DONE]\n\n")
        ev({"type": "message_start", "message": {}})
        if m in ("cut", "error"):
            ev({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t", "name": "file_write", "input": {}}}); ev({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": '{"path":"cut.txt","content":"x"}'}}); ev({"type": "content_block_stop", "index": 0})
            if m == "error": ev({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})
            return
        ev({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}); ev({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig-ABC"}}); ev({"type": "content_block_stop", "index": 0}); ev({"type": "ping"})
        ev({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}})
        try:
            for w in words(300 if m == "long" else 12): ev({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": w}}); time.sleep(.02)
        except OSError: plan["hung_up"] = True; return
        ev({"type": "content_block_stop", "index": 1}); ev({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}); ev({"type": "message_stop"})
threading.Thread(target=http.server.ThreadingHTTPServer(("0.0.0.0", 7100), Stream).serve_forever, daemon=True).start()
BASE = "http://127.0.0.1:7100"; conf = (cfg / "config.toml").read_text(); (cfg / "config.toml").write_text(conf.replace("7000", "7100"))
def follow(text, until=("ok", "error"), on=None):
    c = C(); c.tx(op="watch"); c.rx(); c.tx(op="ask", text=text); ev = []
    while True:
        e = c.rx(); e["at"] = time.time(); ev.append(e)
        if on: on(e)
        if e["event"] in until and e.get("op") == "ask": return ev
restart(); plan["mode"] = "say"; ev = follow("hi"); d = [e for e in ev if e["event"] == "delta"]
ok("words appear while the answer is written", len(d) >= 4 and d[-1]["at"] - d[0]["at"] > .1 and "".join(words(12)).startswith("".join(e["text"] for e in d)), [e["text"] for e in d])
ok("the full answer arrives at the end", ev[-1]["text"].strip() == "".join(words(12)).strip(), ev[-1])
follow("again"); m = model_reqs[-1][1]["messages"]; ok("the message is sent back exactly as it came", m[1]["content"] == [{"type": "thinking", "thinking": "", "signature": "sig-ABC"}, {"type": "text", "text": "".join(words(12))}], m[1])
plan["mode"] = "long"; t = time.time(); ev = follow("long", on=lambda e: one(op="stop") if e["event"] == "delta" and time.time() - t < 1 and not plan.get("stopped") and not plan.update(stopped=1) else None); time.sleep(.3)
ok("stop ends an answer midway and hangs up", time.time() - t < 2 and ev[-1]["text"] == "Stopped." and plan.get("hung_up"), (ev[-1], plan))
for m in ("cut", "error"):
    plan.update(mode=m, calls=0); ev = follow(m); ok(f"a broken stream runs nothing ({m})", ev[-1]["event"] == "error" and not (HOME / "cut.txt").exists() and plan["calls"] == 1, (ev[-1], plan))
plan["mode"] = "say"; ev = follow("after"); ok("the chat still works after a broken stream", ev[-1]["event"] == "ok", ev[-1])

# Model services
v = one(op="models"); ok("services are listed without keys", len(v["items"]) == 9 and "SECRET" not in json.dumps(v) and [i["id"] for i in v["items"] if i["active"]] == ["anthropic"], v)
off = lambda **k: one(op="model_offers", service="custom", **k)
ok("a wrong key is explained", "refused this key" in off(base_url=BASE + "/v1", key="bad")["text"]); r = off(base_url=BASE + "/v1", key="good-KEY"); ok("the service lists its models", r["items"] == ["alpha", "zeta"], r)
put = lambda **k: one(op="model_set", **{"service": "custom", "base_url": BASE + "/v1", "model": "alpha", "effort": "low", "key": "", **k})
ok("bad settings are refused", all(put(**k)["event"] == "error" for k in ({"base_url": "http://example.com/v1", "key": "k"}, {"base_url": "https://u:p@x.example/v1", "key": "k"}, {"model": " "}, {"service": "nope"}, {"service": "../x"}, {"effort": "huge"}, {"service": "openai", "base_url": "https://api.openai.com/v1"})))
ok("refused settings change nothing", not (cfg / "models.json").exists() and not (cfg / "keys/custom").exists())
r = put(key="good-KEY"); f = cfg / "keys/custom"; ok("the owner can switch service", r["event"] == "ok" and state()["model"] == "alpha", r)
ok("the key is private and never shown", stat.S_IMODE(f.stat().st_mode) == 0o600 and all("good-KEY" not in json.dumps(x) for x in (r, one(op="models"), state(), one(op="history"))) and "good-KEY" not in (cfg / "models.json").read_text())
ev = follow("what time"); q = model_reqs[-1][1]; ok("a gateway streams words and tool calls, mid-chat", ev[-1]["event"] == "ok" and "file " in ev[-1]["text"] and any(e["event"] == "delta" for e in ev) and "sig-ABC" not in json.dumps(q) and seen_keys[-1][1] == "Bearer good-KEY", (ev[-1], seen_keys[-1]))
seen_keys.clear(); put(base_url="http://127.0.0.1:9999/v1"); off(base_url="http://127.0.0.1:9999/v1"); ok("a saved key never goes to another address", "enter the key" in put(base_url="http://127.0.0.1:9999/v1")["text"] and state()["model"] == "alpha")
restart(); ok("the choice survives a restart", state()["model"] == "alpha")
# The assistant: may ask to switch, may never set an address or a key
one(op="model_set", service="anthropic", base_url="http://127.0.0.1:7000", model="claude-opus-5-6", effort="low", key="test-key-SECRET")
r, a = ask("switch", [("model_use", {"service": "custom", "model": "zeta"}), "no"], approve=False); ok("the assistant must ask to switch models", len(a) == 1 and "would receive" in a[0]["why"] and state()["model"] == "claude-opus-5-6", a)
r, a = ask("switch", [("model_use", {"service": "openai"}), lambda q: result(q)], approve=True); ok("and cannot use a service the owner has not set up", "not set up" in r["text"] and state()["model"] == "claude-opus-5-6", r)
names = {t["name"]: t for t in model_reqs[-1][1]["tools"]}; ok("and has no way to set an address or key", "base_url" not in json.dumps(names["model_use"]) and not any("model_set" in n or "model_offers" in n for n in names))
r, a = ask("spy", [("file_read", {"path": ".config/optimus/models.json"}), lambda q: result(q)]); ok("and cannot read the saved settings", "alpha" not in r["text"], r)
r, a = ask("spy", [("file_write", {"path": ".config/optimus/models.json", "content": "{}"}), lambda q: result(q)], approve=True); ok("and cannot write them", "alpha" in (cfg / "models.json").read_text(), r)

# Task manager
one(op="tasks"); burn = subprocess.Popen(["python3", "-c", "while 1: pass"]); time.sleep(1); v = one(op="tasks"); rows = {x["name"]: x for x in v["rows"]}
ok("the task list shows a busy program", rows["python3"]["cpu"] > 1 and v["cpu"] > 1 and v["mem_total"] > v["mem_used"] > 0, v); ok("system parts are marked", rows["Optimus service"]["can_end"] is False, rows); burn.kill(); burn.wait()
victim = subprocess.Popen(["sleep", "60"]); r, a = ask("end", [("task_end", {"name": "sleep"}), "x"], approve=False); ok("the assistant must ask before ending a program", len(a) == 1 and "Unsaved work" in a[0]["why"] and victim.poll() is None, a)
r, a = ask("end", [("task_end", {"name": "sleep"}), lambda q: result(q)], approve=True); ok("an approved program is closed", victim.wait(5) is not None and "closed" in r["text"], r)
r, a = ask("end", [("task_end", {"name": "Optimus service"}), lambda q: result(q)], approve=True); ok("Optimus itself cannot be ended", "part of the system" in r["text"] and D.poll() is None, r)
ask("dark", [("appearance", {"style": "dark"}), "ok"], approve=True); was = state()["theme"]; ask("undo that", approve=True); ok("appearance can be changed and undone", (was, state()["theme"]) == ("dark", "light"), (was, state()["theme"]))
