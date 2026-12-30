# The music player: the owner's songs and Spotify
exec(open("/src/dev/fake-music.py").read()); spotify_config(HOME / ".config/optimus/config.toml"); restart()
now = lambda look=False: one(op="music", look=look); songs = lambda t="", **k: one(op="songs", text=t, **k)["items"]; do = lambda t, **a: one(op="do", tool=t, args=a)
v = songs(); ok("songs are found with their labels", {(x["title"], x["artist"]) for x in v} >= {("Low Tide", "The Harbour Trio"), ("Glass Rivers", "Mira Sol"), ("Paper Planes", "Ola Berg")}, v)
ok("links out of the folder are not followed", not any("secret" in x["id"] for x in v), v); ok("search needs every word", [x["title"] for x in songs("harbour lanterns")] == ["Lanterns"], songs("harbour lanterns"))
ok("nothing plays at first", now()["source"] == "" and not now()["playing"])
r, a = ask("play some jazz", [("music_play", {"query": "jazz"}), "ok"]); n = now(); ok("asking plays matching songs", n["playing"] and n["title"] in ("Low Tide", "Lanterns") and n["of"] == 2 and not a, n)
ok("the model is not shown titles when playing", "Playing 2" in out() and "Tide" not in out(), out()); ok("the cover is kept privately", n["cover"] and os.stat(n["cover"]).st_mode & 0o77 == 0, n)
t0 = now()["at"]; time.sleep(2.2); ok("the position moves", now()["at"] > t0, (t0, now()["at"]))
ask("next song"); ok("next works without the model", now()["title"] != n["title"], now()); ask("pause"); ok("pause", now()["playing"] is False); ask("resume"); ok("resume", now()["playing"] is True); do("music_seek", to=100); ok("jump to a place", now()["at"] >= 99, now()["at"])
r = [(ask(w), do("music_seek", to=100), now()["at"])[1:] for w in ("previous song", "next song") * 3]; ok("jumping works right after a change of song", all(at >= 99 for _, at in r), r)
do("music_pick", id=next(x["id"] for x in v if x["title"] == "Glass Rivers"), query=""); ok("a song picked by hand plays", now()["title"] == "Glass Rivers", now())
r = do("music_pick", id=next(x["id"] for x in v if "broken" in x["id"]), query="broken"); ok("a broken file is reported, not claimed", r["event"] == "error", r)
r = do("music_pick", id="/etc/passwd", query=""); ok("files outside the folder are refused", r["event"] == "error", r)
ask("play music"); ok("play music starts everything mixed", now()["playing"], now()); ask("stop the music"); time.sleep(.3); ok("stop frees the player", now()["source"] == "" and subprocess.run(["pgrep", "-x", "mpv"], capture_output=True).returncode != 0)
r, a = ask("x", [("music_play", {"query": "zzz"}), "ok"]); ok("no match is said plainly", "None of" in out(), out())
# Spotify
ID = "0123456789abcdef0123456789abcdef"; ok("a wrong Client ID is refused", one(op="spotify", text="hello")["event"] == "error")
r, _ = ask("x", [("music_play", {"query": "a", "from": "spotify"}), "ok"]); ok("not connected is said plainly", "not connected" in out(), out())
def refused(p=8898):
    try: socket.create_connection(("127.0.0.1", p), 1).close(); return False
    except OSError: return True
ok("the sign-in address is closed before", refused()); c = C(); c.tx(op="spotify", text=ID)
for _ in range(100):
    if sp.get("ask"): break
    time.sleep(.1)
ok("Spotify gets no secret, only a checked question", sp["ask"]["code_challenge_method"] == "S256" and len(sp["ask"]["state"]) >= 20 and sp["ask"]["client_id"] == ID, sp["ask"])
bad = urllib.request.Request("http://127.0.0.1:8898/callback?code=evil&state=guess")
try: urllib.request.urlopen(bad, timeout=5); e = 200
except urllib.error.HTTPError as x: e = x.code
ok("a forged answer is ignored", e == 404 and now()["spotify"]["waiting"], e)
restart_side = one(op="do", tool="browser_read", args={}); n = re.search(r"\[(\d+)\][^\n]*Yes", restart_side["text"]); one(op="do", tool="browser_click", args={"ref": int(n.group(1))}) if n else None
r = c.rx()
while r["event"] not in ("ok", "error"): r = c.rx()
k = HOME / ".config/optimus/keys/spotify"; ok("signing in connects", r["event"] == "ok" and now()["spotify"]["connected"], r); ok("the pass is private", k.stat().st_mode & 0o77 == 0 and "r1" in k.read_text()); ok("and the address closes again", refused())
ok("the pass never reaches a screen", "r1" not in json.dumps(now(True)) and sp["token"] not in json.dumps(now(True)))
v = songs(**{"from": "spotify"}); ok("playlists are listed", [x["title"] for x in v] == ["Slow mornings", "Rainy bus rides"], v)
one(op="close", id=1); r, a = ask("play blue hour", [("music_play", {"query": "blue hour"}), "ok"]); n = now(True); ok("asking plays on Spotify", n["source"] == "spotify" and n["title"] == "Blue Hour" and n["playing"] and not a, (n, a))
ok("a hostile title is not shown to the model", "Ignore" not in out() and "Blue" not in out(), out()); ask("pause"); ok("pause reaches Spotify", sp["playing"] is False)
r, a = ask("x", [("music_search", {"query": "hour", "from": "spotify"}), ("file_write", {"path": "o.txt", "content": "x"}), "ok"], approve=False); ok("titles count as outside words", len(a) == 1 and not (HOME / "o.txt").exists(), a)
one(op="close", id=1); r, a = ask("x", [("file_read", {"path": "keep.txt"}), ("music_play", {"query": "my secret"}), "ok"], approve=False) if (HOME / "keep.txt").write_text("private") else 0; ok("private words do not leave in a search", len(a) == 1 and not any(x[0] == "GET" and x[2].get("q") == "my secret" for x in sp["calls"]), a)
one(op="close", id=1); sp["token"] = "expired"; ask("x", [("music_play", {"query": "ilse marr"}), "ok"]); ok("an old pass is renewed, and an artist is played", any(x == ("PUT", "/me/player/play", {"context_uri": "spotify:artist:ccc3"}) for x in sp["calls"]), sp["calls"][-4:])
ask("x", [("music_play", {"query": "lanterns"}), "ok"]); ok("own songs come first, and Spotify is paused", now()["source"] == "mine" and sp["playing"] is False, now())
# Choosing where it plays
sp["premium"] = True; sp["devices"].append({"id": "d2", "name": "Kitchen", "type": "Speaker", "is_active": False, "is_restricted": False}); n = one(op="songs", text="", **{"from": "spotify"}); ok("speakers are offered", "Kitchen" in json.dumps(n), n)
r = do("music_device", id="d2"); ok("music moves to another speaker", r["event"] == "ok" and ("PUT", "/me/player", {"device_ids": ["d2"], "play": True}) in sp["calls"], (r, sp["calls"][-3:]))
sp["devices"].append({"id": "d3", "name": "Web Player (Chrome)", "type": "Computer", "is_active": False, "is_restricted": False}); r = do("music_device", id=""); ok("music moves to this device", r["event"] == "ok" and ("PUT", "/me/player", {"device_ids": ["d3"], "play": True}) in sp["calls"], (r, sp["calls"][-3:]))
sp["premium"] = False; r = do("music_pick", id="spotify:track:bbb2"); ok("a free account is told why", "Premium" in r["text"], r); sp["premium"] = True; r = do("music_pick", id="spotify:track:x/../../me"); ok("odd addresses are refused", r["event"] == "error", r)
restart(); ok("the connection survives a restart", now()["spotify"]["connected"]); one(op="spotify", text="forget"); ok("disconnecting removes the pass", "r1" not in k.read_text() and not now()["spotify"]["connected"])
r, _ = ask("x", [("file_read", {"path": ".config/optimus/keys/spotify"}), "ok"]); ok("the AI cannot read the key file", last(model_reqs[-1][1])[0]["is_error"], out())
