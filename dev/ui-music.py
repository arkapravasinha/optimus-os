# A third tour: the music player
def op(**m):
    s = socket.socket(socket.AF_UNIX); s.settimeout(90); s.connect(RUN + "/optimus.sock"); s.sendall((json.dumps(m) + "\n").encode()); return json.loads(s.makefile().readline())
now = lambda: op(op="music"); shot("m0-home"); click(NAV["Apps"], 677); shot("m1-apps"); click(883, 150); time.sleep(1); shot("m2-songs")
click(700, 160); time.sleep(1.5); ok("a song plays with a click", now()["playing"], now()); time.sleep(2); shot("m3-playing")
click(909, 594) ; time.sleep(.5); ok("pause with a click", now()["playing"] is False, now()); click(909, 594); click(1000, 546); time.sleep(.5); ok("the bar jumps to a place", now()["at"] > 60, now())
click(1000, 56); sh("wtype", "-s", "120", "-d", "15", "harbour"); sh("wtype", "-s", "120", "-k", "Return"); time.sleep(.8); shot("m4-search"); click(NAV["Home"], 677); time.sleep(2.2); shot("m5-home-playing"); click(NAV["Apps"], 677); click(883, 150); click(596, 56); time.sleep(.6); shot("m6-connect")
script[:] = []; click(700, 369); sh("wtype", "-s", "120", "-d", "5", "0123456789abcdef0123456789abcdef"); shot("m7-client-id"); sh("wtype", "-s", "120", "-k", "Return")
for _ in range(80):
    if sp.get("ask"): break
    time.sleep(.1)
time.sleep(2.5); shot("m8-sign-in"); r = op(op="do", tool="browser_read", args={}); n = re.search(r"\[(\d+)\][^\n]*Yes", r["text"]); op(op="do", tool="browser_click", args={"ref": int(n.group(1))} if n else print("PAGE", r)); time.sleep(1); ok("signed in by hand", now()["spotify"]["connected"], now())
click(NAV["Apps"], 677); click(883, 150); time.sleep(1); shot("m9-playlists"); click(700, 110); time.sleep(3); shot("m10-spotify-playing"); click(1190, 610); time.sleep(.8); shot("m11-speakers"); op(op="do", tool="appearance", args={"style": "dark"}); time.sleep(.5); shot("m12-dark")
print("memory MB: service %.1f, screen %.1f" % (pss(D.pid), pss(S.pid)))
for p in (V, S, D, lab): p.terminate()
