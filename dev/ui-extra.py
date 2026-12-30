# A second tour: talking, quick settings, permissions, long chats, memory and the store
import math, struct
MIC.write_bytes(b"".join(struct.pack("<h", int(9000 * math.sin(i / 5) * (.15 + .85 * abs(math.sin(i / 2300))))) for i in range(16 * 9000)) + bytes(32 * 4000)); time.sleep(.5)
def key_enter(s):
    """Shift and Enter through the remote screen, as from a real keyboard."""
    import struct
    for k, d in ((0xffe1, 1), (0xff0d, 1), (0xff0d, 0), (0xffe1, 0)): s.sendall(struct.pack(">BBHI", 4, d, 0, k)); time.sleep(.05)
    time.sleep(.3)
def one(**m):
    s = socket.socket(socket.AF_UNIX); s.settimeout(60); s.connect(RUN + "/optimus.sock"); s.sendall((json.dumps(m) + "\n").encode()); return json.loads(s.makefile().readline())
shot("x1-with-mic"); click(306, 664); time.sleep(1.6); shot("x2-listening"); click(47, 664); time.sleep(1.5); shot("x3-cancelled")
ok("a microphone button appears with a microphone", one(op="voice")["event"] == "voice")
click(200, 664); sh("wtype", "-s", "200", "-d", "10", "Please plan a small dinner for six people on Friday"); mac_login(pw, key_enter); sh("wtype", "-d", "10", "Two of them do not eat meat, and one is allergic to nuts"); shot("x4-long-text")
script[:] = [("note_none", {}), ("system_status", {}), ("file_read", {"path": "missing.txt"}), "**Friday dinner**\n\n- Tomato soup\n- Mushroom risotto, no nuts\n- Lemon tart\n\nShall I add the shopping list to your files?"]
sh("wtype", "-k", "Return"); time.sleep(1.6); shot("x5-steps"); said_ = json.loads(chat())["log"]; ok("two lines go out as one message", any(e["kind"] == "you" and "Friday\nTwo" in e["text"] for e in said_), said_)
click(297, 44); shot("x6-permission"); click(297, 44); click(1200, 677); time.sleep(.6); shot("x7-quick"); click(115, 224); time.sleep(.6); ok("quick settings switch the style", st()["theme"] == "dark", st()["theme"]); shot("x8-quick-dark"); click(115, 224); click(1200, 677)
one(op="do", tool="memory_save", args={"text": "Is allergic to nuts"}); one(op="do", tool="memory_save", args={"text": "Works from home on Fridays"}); click(NAV["Settings"], 677); click(480, 142); shot("x9-memory")
click(1200, 251); time.sleep(.5); ok("a memory can be forgotten by hand", len(one(op="memory")["items"]) == 1, one(op="memory"))
click(480, 96); time.sleep(.3); click(760, 247); shot("x10-voice"); click(NAV["Apps"], 677); click(596, 56); time.sleep(1.5); shot("x11-store"); click(1050, 56); sh("wtype", "-s", "200", "-d", "15", "music"); sh("wtype", "-k", "Return"); time.sleep(1.5); shot("x12-store-search")
click(360, 44); time.sleep(.4); shot("x13-new-talk"); ok("a new conversation starts empty", json.loads(chat())["log"] == [], chat()[:300])
print("memory MB: service %.1f, screen %.1f" % (pss(D.pid), pss(S.pid)))
for p in (V, S, D, lab): p.terminate()
