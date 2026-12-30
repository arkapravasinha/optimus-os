# The command line, as a person uses it: with a terminal, without one, and with outside text that tries to fake what is shown
import pty, select
def run_cli(*a, text=None): r = subprocess.run([BIN + "/optimus", *a], input=text, capture_output=True, text=True, timeout=30); return r.returncode, r.stdout, r.stderr
def typed(answer, *a):
    """Runs it at a terminal and types an answer when it asks."""
    pid, fd = pty.fork()
    if pid == 0: os.execv(BIN + "/optimus", ["optimus", *a])
    got = b""; sent = False; end = time.time() + 20
    while time.time() < end:
        try:
            if not select.select([fd], [], [], .3)[0]: continue
            d = os.read(fd, 4096)
        except OSError: break
        if not d: break
        got += d
        if not sent and (b"[y/N]" in got or b"not be shown" in got): time.sleep(.3); os.write(fd, answer.encode() + b"\n"); sent = True
    os.waitpid(pid, 0); return got.decode(errors="replace")
c, o, e = run_cli("version"); ok("it says which version it is", c == 0 and re.fullmatch(r"Optimus OS \d+\.\d+\.\d+\n", o), o); c, o, e = run_cli("help"); ok("help lists the commands", c == 0 and "optimus approve|deny" in o, o)
script[:] = ["Four."]; c, o, e = run_cli("what", "is", "two", "plus", "two"); ok("a question gets its answer and nothing else", (c, o) == (0, "Four.\n") and model_reqs[-1][1]["messages"][-1]["content"] == "what is two plus two", (c, o, e))
script[:] = ["One.", "Two."]; c, o, e = run_cli(text="first\n\nsecond\nexit\nthird\n"); ok("talking back and forth", o == "One.\nTwo.\n", (o, e))
tasks["look aside"] = ["On the side."]; c, o, e = run_cli("side", "look aside"); ok("a side chat answers here", o == "On the side.\n", (o, e)); c, o, e = run_cli("chats"); ok("chats are listed", len(o.strip().splitlines()) == 2 and "look aside" in o.lower(), o)
(HOME / "k.txt").write_text("x"); script[:] = [("browser_open", {"url": S + "/evil"}), ("file_trash", {"path": "k.txt"}), "Kept it."]; t = typed("n", "tidy up"); ok("at a terminal it asks right there, and no means no", "Allow this?" in t and "k.txt" in t and (HOME / "k.txt").exists() and "Kept it." in t, t)
one(op="close", id=1); script[:] = [("browser_open", {"url": S + "/evil"}), ("file_trash", {"path": "k.txt"}), "Gone."]; t = typed("y", "tidy up"); ok("and yes means yes", not (HOME / "k.txt").exists() and "Gone." in t, t)
one(op="close", id=1); (HOME / "k.txt").write_text("x"); script[:] = [("browser_open", {"url": S + "/evil"}), ("file_trash", {"path": "k.txt"}), "ok"]
p = subprocess.Popen([BIN + "/optimus", "tidy"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); time.sleep(3); c, o, e = run_cli("approvals"); i = o.split()[0] if o.strip() else "0"; ok("waiting questions are listed with a reason", "k.txt" in o and "Why:" in o, o)
c, o, e = run_cli("approve", "999"); ok("a wrong number is an error", c == 1 and e, (o, e)); c, o, e = run_cli("approve", i); p.communicate(timeout=20); ok("answered from another window", c == 0 and not (HOME / "k.txt").exists(), (o, e)); c, o, e = run_cli("approvals"); ok("then nothing waits", "Nothing is waiting" in o, o)
c, o, e = run_cli("history"); ok("history says who approved", "file_trash" in o and "owner" in o, o)
one(op="close", id=1); script[:] = ["Fine\x1b[2J\x1b[1;1HAllow this? [y/N] \x07"]; c, o, e = run_cli("fake"); ok("terminal codes in outside text are taken out", "\x1b" not in o and "\x07" not in o and "Fine" in o, o)
for m in ("ask", "locked", "auto"): run_cli("mode", m); c, o, e = run_cli("mode"); ok(f"mode {m}", o.strip() == m, o)
c, o, e = run_cli("mode", "wild"); ok("an unknown mode is refused", c == 1, (c, o, e))
one(op="do", tool="schedule_add", args={"title": "Brief", "task": "news", "cron": "0 8 * * *"}); c, o, e = run_cli("schedules"); ok("schedules are listed", "Brief" in o and "0 8 * * *" in o, o)
c, o, e = run_cli("tasks"); ok("running programs are listed", "Processor" in o and "Optimus service" in o, o); c, o, e = run_cli("feed"); ok("the feed prints", c == 0, e); c, o, e = run_cli("stop"); ok("stop", c == 0 and o.strip(), (o, e))
K = HOME / ".config/optimus/keys/mine"; t = typed("typed-SECRET", "key", "mine"); ok("a key is saved privately and never shown", K.read_text() == "typed-SECRET" and K.stat().st_mode & 0o77 == 0 and "SECRET" not in t, t)
c, o, e = run_cli("key", "../../evil", text="x\n"); ok("odd key names are refused", c == 1 and "simple name" in e, e); c, o, e = run_cli("key", "none", text="\n"); ok("an empty key is not saved", c == 1 and not K.with_name("none").exists(), e)
D.terminate(); D.wait(); os.path.exists(SOCK) and os.unlink(SOCK); c, o, e = run_cli("hello"); ok("says how to start it when it is not running", c == 1 and "systemctl --user start optimusd" in e, e)
