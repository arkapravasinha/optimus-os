(() => {
  // Runs in an isolated world: the page cannot see or change any of this.
  const O = (globalThis.__optimus = globalThis.__optimus || {});
  const clean = (s) => (s || "").replace(/\s+/g, " ").trim();
  const roots = function* (r) {
    yield r;
    for (const e of r.querySelectorAll("*")) if (e.shadowRoot) yield* roots(e.shadowRoot);
  };
  const visible = (e) => {
    const b = e.getBoundingClientRect();
    if (b.width < 2 || b.height < 2) return false;
    return e.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  };
  O.label = (e) => {
    const by = (e.getAttribute("aria-labelledby") || "").split(/\s+/).filter(Boolean).map((i) => e.getRootNode().getElementById?.(i)?.innerText).join(" ");
    const input = /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName);
    const button = e.tagName === "INPUT" && /^(submit|button|reset|image)$/.test(e.type);
    return clean(e.getAttribute("aria-label") || by || (button ? e.value || e.alt : "") || (input ? [...(e.labels || [])].map((l) => l.innerText).join(" ") : e.innerText) ||
      e.getAttribute("placeholder") || e.title || e.querySelector?.("img[alt]")?.alt || e.name || "").slice(0, 120);
  };
  O.secret = (e) => e.type === "password" || /password|one-time-code|cc-/.test(e.autocomplete || "") ||
    /passw|passcode|\bpin\b|\botp\b|cvv|cvc|card.?num|security.?code/i.test([e.name, e.id, O.label(e)].join(" "));
  O.info = (e) => {
    const f = e.form || e.closest?.("form");
    const c = e.closest?.("a,button,input,select,textarea,[role],[onclick],label") || e;
    return {
      label: O.label(c), tag: c.tagName.toLowerCase(), type: c.type || "", role: c.getAttribute("role") || "",
      // Real wording and code-level hints are both checked, so a misleading label is not enough to hide a purchase.
      hints: clean([c.id, c.name, c.value && c.type !== "password" && /^(submit|button)$/.test(c.type) ? c.value : "", c.title, c.getAttribute("data-testid"), c.innerText].join(" ")).slice(0, 300),
      form: f ? { method: (f.method || "get").toLowerCase(), action: String(f.getAttribute("action") || "").slice(0, 200) } : null,
      submits: !!f && ((c.tagName === "BUTTON" && c.type === "submit") || (c.tagName === "INPUT" && /^(submit|image)$/.test(c.type))),
      href: c.tagName === "A" ? c.href : "", secret: O.secret(c), site: location.host,
      editable: c.isContentEditable || c.tagName === "TEXTAREA",
      search: c.type === "search" || c.getAttribute("role") === "searchbox" || /search|^q$/i.test([c.name, c.id, c.placeholder, O.label(c)].join(" ")),
    };
  };
  O.snap = (max, base, chars) => {
    const sel = "a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],[role=menuitem],[role=option],[role=switch],[role=combobox],[contenteditable=''],[contenteditable=true],[onclick]";
    O.els = [];
    const lines = [];
    let more = 0;
    for (const r of roots(document))
      for (const e of r.querySelectorAll(sel)) {
        if (!visible(e)) continue;
        if (O.els.length >= max) { more++; continue; }
        const i = O.info(e), n = O.els.push(e) - 1;
        const kind = i.role || (i.tag === "a" ? "link" : i.tag === "input" ? i.type || "text" : i.tag);
        let s = `[${n + base}] ${kind} "${O.label(e)}"`;
        if (/^(INPUT|TEXTAREA)$/.test(e.tagName) && !/^(submit|button|checkbox|radio)$/.test(e.type)) s += i.secret ? " (private field: only the owner can fill this)" : e.value ? ` value="${clean(e.value).slice(0, 80)}"` : "";
        if (e.tagName === "SELECT") s += ` value="${clean(e.selectedOptions[0]?.text)}" options=${[...e.options].slice(0, 25).map((o) => clean(o.text)).join("|")}`;
        if (/^(checkbox|radio)$/.test(e.type) || e.getAttribute("aria-checked")) s += e.checked || e.getAttribute("aria-checked") === "true" ? " (on)" : " (off)";
        if (e.disabled) s += " (disabled)";
        lines.push(s);
      }
    const main = document.querySelector("main,[role=main],article");
    let text = (main && main.innerText.length > 400 ? main : document.body)?.innerText || "";
    text = text.replace(/[ \t]+/g, " ").replace(/\n\s*\n+/g, "\n");
    return { url: location.href, title: document.title.slice(0, 200), els: lines, more, text: text.slice(0, chars), cut: text.length > chars, inner: [], site: location.host,
      scroll: [Math.round(scrollY), Math.max(0, Math.round(document.documentElement.scrollHeight - innerHeight))], };
  };
  O.get = (n) => { const e = O.els?.[n]; return e && e.isConnected ? e : null; };
  O.describe = (n) => { const e = O.get(n); return e ? O.info(e) : null; };
  O.at = (x, y) => { let e = document.elementFromPoint(x, y); while (e?.shadowRoot) { const i = e.shadowRoot.elementFromPoint(x, y); if (!i || i === e) break; e = i; } return e; };
  O.describeAt = (x, y) => { const e = O.at(x, y); return e ? { ...O.info(e), frame: e.tagName === "IFRAME" } : null; };
  O.describeFocus = () => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; return e && e !== document.body ? { ...O.info(e), frame: e.tagName === "IFRAME" } : null; };
  O.point = (n) => {
    const e = O.get(n);
    if (!e) return { error: "gone" };
    e.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const b = [...e.getClientRects()].find((r) => r.width > 1 && r.height > 1) || e.getBoundingClientRect();
    const x = b.x + b.width / 2, y = b.y + b.height / 2, top = O.at(x, y);
    // Something invisible on top of the button would receive the click instead.
    let p = top; while (p && p !== e) p = p.parentNode || p.host;
    if (!p && !(top && e.contains(top)) && !(e.labels && [...e.labels].some((l) => l.contains(top)))) return { error: "covered", by: top ? O.label(top) || top.tagName.toLowerCase() : "nothing" };
    return { x, y };
  };
  O.find = (q) => {
    const all = document.body?.innerText || "", low = all.toLowerCase(), w = q.toLowerCase(), out = [];
    for (let i = low.indexOf(w); w && i >= 0 && out.length < 10; i = low.indexOf(w, i + w.length)) out.push(all.slice(Math.max(0, i - 120), i + w.length + 160).trim());
    if (out.length) {
      const it = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      while (it.nextNode()) if (it.currentNode.data.toLowerCase().includes(w)) { it.currentNode.parentElement?.scrollIntoView({ block: "center", behavior: "instant" }); break; }
    }
    return out;
  };
  O.focus = (n) => {
    const e = O.get(n);
    if (!e) return "gone";
    if (O.secret(e)) return "secret";
    if (e.disabled || e.readOnly) return "disabled";
    e.scrollIntoView({ block: "center", behavior: "instant" });
    e.focus();
    if (e.select) e.select(); else if (e.isContentEditable) getSelection().selectAllChildren(e); else return "not a text field";
    return "ok";
  };
  O.choose = (n, want) => {
    const e = O.get(n);
    if (!e || e.tagName !== "SELECT") return false;
    const o = [...e.options].find((o) => clean(o.text).toLowerCase() === want.toLowerCase() || o.value === want);
    if (!o) return false;
    e.value = o.value;
    e.dispatchEvent(new Event("input", { bubbles: true }));
    e.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  };
  return true;
})()
