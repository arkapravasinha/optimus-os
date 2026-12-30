# Voice: a pretend microphone and speaker, and a pretend speech service
import math, struct, wave, io
exec(open("/src/dev/fake-sound.py").read())
def tone(ms, v=6000): return b"".join(struct.pack("<h", int(v * math.sin(i / 5))) for i in range(16 * ms))
quiet = lambda ms: b"\0\0" * 16 * ms
heard, spoken, say_what = [], [], {"text": "open the calculator please"}
class Speech(Quiet):
    def do_POST(self):
        b = self.rfile.read(int(self.headers["content-length"]))
        if self.headers.get("authorization") != "Bearer voice-SECRET": return self.out("{}", 401)
        if self.path.endswith("/transcriptions"): heard.append(b); return self.out(json.dumps({"text": say_what["text"]}), content_type="application/json")
        r = json.loads(b); spoken.append(r); w = io.BytesIO(); f = wave.open(w, "wb"); f.setnchannels(1); f.setsampwidth(2); f.setframerate(24000); f.writeframes(b"\1\0" * 2400); f.close(); v = w.getvalue()
        self.send_response(200); self.send_header("content-length", str(len(v))); self.end_headers(); self.wfile.write(v)
threading.Thread(target=http.server.ThreadingHTTPServer(("0.0.0.0", 7200), Speech).serve_forever, daemon=True).start()
def listen(chat=1, steps=(), approve=None, during=None):
    script[:] = list(steps); c = C(); c.tx(op="watch"); c.rx(); c.tx(op="listen", chat=chat); seen = []
    while True:
        e = c.rx(); seen.append(e)
        if during: during(e)
        if e["event"] in ("ok", "error") and e.get("op") == "listen":
            c.s.settimeout(.3)  # Events travel beside the reply and may land just after it.
            try:
                while True: seen.append(c.rx())
            except (TimeoutError, OSError, ValueError): return e, seen
LEVEL.write_text("Volume: 0.50"); MIC.write_bytes(quiet(500) + tone(900) + quiet(3000)); restart()
r = one(op="voice_set", part="hear", service="openai", model="", voice=""); ok("a speech service needs a key first", r["event"] == "error", r)
r = one(op="voice_set", part="hear", service="custom", model="m", voice="", key="voice-SECRET"); ok("a key is not kept for a service without an address", r["event"] == "error", r)
r = one(op="model_set", service="custom", base_url="http://127.0.0.1:7200/v1", model="x", effort="low", key="voice-SECRET"); one(op="model_set", service="anthropic", base_url="http://127.0.0.1:7000", model="claude-opus-5-6", effort="low", key="")
r = [one(op="voice_set", part=p, service="custom", model="m1", voice="v1") for p in ("hear", "say")]; ok("a speech service can be chosen", all(x["event"] == "ok" for x in r), r)
ok("the key never comes back out", "SECRET" not in json.dumps(one(op="voice")))
r, seen = listen(steps=["It is open now. Anything else you need today?"]); st = [e["state"] for e in seen if e["event"] == "voice_state"]
ok("a spoken request becomes a message and an answer", r["text"].startswith("It is open now") and model_reqs[-1][1]["messages"][-1]["content"] == "open the calculator please", (r, st))
ok("the screen follows listening and understanding", "listening" in st and "hearing" in st and any(e["event"] == "level" and e["value"] > .3 for e in seen), st)
body = heard[-1]; w = wave.open(io.BytesIO(body[body.index(b"RIFF"):])); n = w.getnframes(); ok("only the spoken part is sent, as 16 kHz sound", w.getframerate() == 16000 and 1.2 < n / 16000 < 2.6 and b'name="model"' in body and b"m1" in body, n)
time.sleep(1); ok("the answer is read out sentence by sentence", [s["input"].strip() for s in spoken] == ["It is open now.", "Anything else you need today?"] and spoken[0]["voice"] == "v1" and HEARD.stat().st_size == 9600, spoken)
spoken.clear(); ask("typed", ["A typed question stays silent."]); time.sleep(.4); ok("typed questions are answered in silence", not spoken, spoken)
say_what["text"] = "yes"; (HOME / "v.txt").write_text("x"); hold = []
def during(e):
    if e["event"] == "approval" and not hold: hold.append(e); hold.append(one(op="listen", chat=1))
r, a = ask("w", [("browser_open", {"url": S + "/evil"}), ("file_trash", {"path": "v.txt"}), "ok"], on=during and (lambda e: hold or (hold.append(e), hold.append(one(op="listen", chat=1))))); ok("saying yes does not approve anything", (HOME / "v.txt").exists() and "busy" in hold[1]["text"], hold[1:])
restart(); say_what["text"] = ""; r, _ = listen(); ok("nothing understood means nothing done", r["event"] == "error" and "catch" in r["text"], r)
n = len(heard); MIC.write_bytes(quiet(9000)); r, _ = listen(); ok("silence is not sent anywhere", r["text"] == "Nothing was heard." and len(heard) == n, r)
MIC.write_bytes(quiet(200) + tone(60000)); r, _ = listen(during=lambda e: one(op="hush") if e["event"] == "level" else None); ok("listening can be cancelled", len(heard) == n and r["text"] == "Nothing was heard.", r)
LEVEL.write_text("Volume: 0.50 [MUTED]"); r, _ = listen(); ok("a muted microphone stays closed", r["event"] == "error" and "muted" in r["text"] and len(heard) == n, r); LEVEL.write_text("Volume: 0.50")
r, a = ask("w", [("voice_set", {"wake": True}), "ok"], approve=False); ok("the AI cannot start listening all the time by itself", len(a) == 1 and one(op="voice")["wake"] is False, a)
ask("w", [("voice_set", {"aloud": "never"}), "ok"]); MIC.write_bytes(quiet(500) + tone(900) + quiet(3000)); say_what["text"] = "hello"; spoken.clear(); listen(steps=["Hello to you too, my friend."]); time.sleep(.5); ok("reading out can be turned off", not spoken, spoken)
ok("the wrong key is explained", (one(op="model_set", service="custom", base_url="http://127.0.0.1:7200/v1", model="x", effort="low", key="bad"), one(op="model_set", service="anthropic", base_url="http://127.0.0.1:7000", model="claude-opus-5-6", effort="low", key=""), listen()[0])[2]["text"] == "The speech service refused the key.")
spoken.clear(); one(op="model_set", service="custom", base_url="http://127.0.0.1:7200/v1", model="x", effort="low", key="voice-SECRET"); one(op="model_set", service="anthropic", base_url="http://127.0.0.1:7000", model="claude-opus-5-6", effort="low", key=""); r, a = ask("remind", [("say", {"text": "Tea is ready."}), "ok"]); time.sleep(1); ok("it can say something when asked", [s["input"].strip() for s in spoken] == ["Tea is ready."] and not a, (spoken, a))
# On the device, with real recognition. Recordings are made by dev/e2e.sh on a Mac, and skipped elsewhere.
R = pathlib.Path("/say"); one(op="voice_set", part="hear", service="device", model="", voice=""); one(op="voice_set", part="say", service="device", model="", voice=""); one(op="do", tool="voice_set", args={"aloud": "voice"})
if (R / "time.wav").exists():
    raw = lambda f: wave.open(str(R / f)).readframes(10**9)
    n = len(model_reqs); size = HEARD.stat().st_size; MIC.write_bytes(quiet(500) + raw("time.wav") + quiet(3000)); r, _ = listen(); ok("a simple command works with no service at all", re.search(r"\d\d?:\d\d", r["text"]) and len(model_reqs) == n, r)
    time.sleep(2); ok("the device can speak by itself", HEARD.stat().st_size > size + 20000, HEARD.stat().st_size - size)
    MIC.write_bytes(quiet(500) + raw("weather.wav") + quiet(3000)); r, seen = listen(); ok("a request the device may have misheard waits for the owner", len(model_reqs) == n and any(e["event"] == "heard" for e in seen), r)
    for f, want in (("weather.wav", False), ("wake.wav", True)):
        MIC.write_bytes(quiet(600) + raw(f) + quiet(60000)); c = C(); c.tx(op="watch"); c.rx(); c.s.settimeout(6); one(op="wake", on=True); got = []
        try:
            while not any(e["event"] in ("voice_state", "heard") for e in got): got.append(c.rx())
        except (TimeoutError, OSError, ValueError): pass
        one(op="wake", on=False); time.sleep(1.2); one(op="hush"); ok(f"the wake phrase is told apart ({f})", any(e["event"] in ("voice_state", "heard") for e in got) == want, got[-4:])
else: print("skipped: on-device recognition (no recordings)")
