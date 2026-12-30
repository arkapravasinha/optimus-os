# Certificates: a real chain of three, and every way it can be wrong
import ssl
Z = pathlib.Path("/tmp/ca"); Z.mkdir(exist_ok=True)
def ossl(*a): r = subprocess.run(["openssl", *a], cwd=Z, capture_output=True, text=True); assert r.returncode == 0, r.stderr
def cert(name, by=None, ca=False, host="localhost", start="20250101000000Z", end="20350101000000Z"):
    ossl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", name + ".key", "-out", name + ".csr", "-subj", f"/CN={name}")
    (Z / "ext").write_text(("basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n" if ca else f"basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:{host}\n"))
    ossl("x509", "-req", "-in", name + ".csr", *(["-CA", by + ".pem", "-CAkey", by + ".key", "-CAcreateserial"] if by else ["-key", name + ".key"]), "-out", name + ".pem", "-extfile", "ext", "-not_before", start, "-not_after", end)
cert("root", ca=True); cert("mid", "root", ca=True); cert("strangeroot", ca=True); cert("good", "mid"); cert("old", "mid", start="20240101000000Z", end="20250101000000Z"); cert("early", "mid", start="20340101000000Z"); cert("other", "mid", host="bank.example"); cert("self"); cert("strange", "strangeroot"); cert("fakeca", "good")
got = {}
class Api(Quiet):
    def do_GET(self): got.setdefault(self.server.tag, []).append(dict(self.headers)); self.out('{"data":[{"id":"m1"}]}' if "models" in self.path else "<title>Safe page</title>Hello safe", content_type="application/json" if "models" in self.path else "text/html")
    def do_POST(self):
        r = json.loads(self.rfile.read(int(self.headers["content-length"]))); got.setdefault(self.server.tag, []).append(dict(self.headers))
        if "method" not in r: return self.out(json.dumps({"stop_reason": "end_turn", "content": [{"type": "text", "text": "safe answer"}]}), content_type="application/json")
        if "id" not in r: return self.out("", 202)
        self.out(json.dumps({"jsonrpc": "2.0", "id": r["id"], "result": {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "x", "version": "1"}} if r["method"] == "initialize" else {"tools": []}}), content_type="application/json")
CASES = {"good": (9401, ["good", "mid"], ""), "old": (9402, ["old", "mid"], "expired"), "early": (9403, ["early", "mid"], "not valid yet"), "other": (9404, ["other", "mid"], "another address"), "self": (9405, ["self"], "trusts"),
         "strange": (9406, ["strange", "strangeroot"], "trusts"), "missing": (9407, ["good"], "trusts"), "fakeca": (9408, ["fakeca", "good", "mid"], "stopped")}
class Tls(http.server.ThreadingHTTPServer):
    knocks = 0
    def handle_error(self, *a): pass
    def get_request(self): s, a = super().get_request(); self.knocks += 1; s.settimeout(5); return s, a
    def finish_request(self, s, a):
        with self.ctx.wrap_socket(s, server_side=True) as t: self.RequestHandlerClass(t, a, self)
srv = {}
for n, (port, chain, _) in CASES.items():
    (Z / f"{n}.chain").write_text("".join((Z / f"{c}.pem").read_text() for c in chain)); s = srv[n] = Tls(("0.0.0.0", port), Api); s.tag = n; s.ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); s.ctx.load_cert_chain(Z / f"{n}.chain", Z / f"{chain[0]}.key"); threading.Thread(target=s.serve_forever, daemon=True).start()
cf = HOME / ".config/optimus/config.toml"; base = cf.read_text(); hosts = ", ".join(f'"localhost:{p}"' for p, _, _ in CASES.values())
def setup(url="http://127.0.0.1:7000", extra=""): cf.write_text(base.replace("http://127.0.0.1:7000", url).replace("allow_private = [", f"allow_private = [{hosts}, ") + extra); restart()
def add(name, url): ask("x", [("connector_add", {"name": name, "url": url}), "ok"], approve=True); return {"text": out()}
# A root the device does not know yet
setup(); os.environ.pop("SSL_CERT_FILE", None); r = add("n0", "https://localhost:9401/"); ok("an unknown authority is refused, however tidy its chain", "trusts" in r["text"] and "good" not in got, r)
# The owner's system trusts it now
bundle = Z / "trusted.pem"; bundle.write_text(pathlib.Path("/etc/ssl/certs/ca-certificates.crt").read_text() + (Z / "root.pem").read_text()); os.environ["SSL_CERT_FILE"] = str(bundle); setup()
for n, (port, _, want) in CASES.items():
    (HOME / f".config/optimus/keys/connector-{n}").write_text("conn-KEY"); r = add(n, f"https://localhost:{port}/")
    if not want: ok("a full chain up to a trusted root connects", "is connected" in r["text"] and got["good"][0].get("authorization") == "Bearer conn-KEY", (r, got.get("good")))
    else: ok(f"connector refused: {n}", want in r["text"] and n not in got, (r["text"], got.get(n)))
ok("a wrong date also points at the clock", "clock" in add("again", "https://localhost:9402/")["text"])
setup("https://localhost:9401"); r, _ = ask("hello there"); ok("the model answers over a trusted chain", r["text"] == "safe answer", r)
for n in ("old", "other", "strange", "missing"):
    k = srv[n].knocks; setup(f"https://localhost:{CASES[n][0]}"); r, _ = ask("hello there"); ok(f"the model's key and your words stay here: {n}", CASES[n][2] in r["text"] and n not in got and srv[n].knocks - k == 1, (r, got.get(n), srv[n].knocks - k))
r = one(op="music", look=False); (HOME / ".config/optimus/keys/spotify").write_text('{"client":"x","refresh":"r-SECRET"}'); setup(extra='\n[music]\nspotify_api = "https://localhost:9404"\nspotify_accounts = "https://localhost:9404"\n'); r = one(op="songs", text="x", **{"from": "spotify"}); ok("Spotify: a certificate of someone else is refused", "another address" in json.dumps(r) and "other" not in got, r)
# An outdated way of securing connections
old = Tls(("0.0.0.0", 9409), Api); old.tag = "tls11"; old.ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); old.ctx.set_ciphers("ALL:@SECLEVEL=0"); old.ctx.minimum_version = ssl.TLSVersion.TLSv1; old.ctx.maximum_version = ssl.TLSVersion.TLSv1_1; old.ctx.load_cert_chain(Z / "good.chain", Z / "good.key"); threading.Thread(target=old.serve_forever, daemon=True).start()
setup(); r = add("tls", "https://localhost:9409/"); ok("outdated encryption is refused", "is connected" not in r["text"] and "tls11" not in got and old.knocks, (r, old.knocks))
# The browser keeps its own list, to which the owner can add
db = HOME / ".pki/nssdb"; db.mkdir(parents=True, exist_ok=True); nss = lambda *a: subprocess.run(["certutil", "-d", f"sql:{db}", *a], capture_output=True, text=True); nss("-N", "--empty-password"); nss("-A", "-t", "C,,", "-n", "test", "-i", str(Z / "root.pem"))
got.clear(); opened = lambda p: one(op="do", tool="browser_open", args={"url": f"https://localhost:{p}/"}); r = opened(9401); ok("browser: a full chain opens", "Hello safe" in r["text"], r["text"][:300])
for n, (port, _, want) in CASES.items():
    if not want: continue
    r = opened(port); ok(f"browser refused: {n}", r["event"] == "error" and ("certificate" in r["text"] or "faulty" in r["text"]) and n not in got, (r["text"][:300], got.get(n)))
    page = one(op="do", tool="browser_read", args={})["text"]; m = re.search(r"\[(\d+)\][^\n]*(Advanced|details)", page, re.I)
    if n == "strange":
        if m: one(op="do", tool="browser_click", args={"ref": int(m.group(1))}); page = one(op="do", tool="browser_read", args={})["text"]
        go = re.search(r"\[(\d+)\][^\n]*(Proceed|unsafe)", page, re.I); go and one(op="do", tool="browser_click", args={"ref": int(go.group(1))}); time.sleep(1); ok("browser: nobody can click past the warning", not go and n not in got, page[:900])
ok("browser: still opens good pages after that", "Hello safe" in opened(9401)["text"])
