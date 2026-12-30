"""Fails when a tool or service command is not used by any test. Usage: dev/uses.py <log folder>"""
import json, pathlib, re, sys
root = pathlib.Path(__file__).parent.parent; src = (root / "core/src/tools.rs").read_text().split("#[cfg(test)]")[0]; svc = (root / "core/src/bin/optimusd.rs").read_text()
tools = set(re.findall(r'\b(?:read|change|web)\("([a-z_]+)"', src))
ops = {x for l in svc.splitlines() if re.match(r'^\s{8,12}"[a-z_]+"( \| "[a-z_]+")* =>', l) for x in re.findall(r'"([a-z_]+)"', l.split("=>")[0])}
seen = {"tools": set(), "ops": set()}
for f in pathlib.Path(sys.argv[1]).glob("e2e-*.log"):
    for l in f.read_text(errors="replace").splitlines():
        if l.startswith("USED "): [seen[k].update(v) for k, v in json.loads(l[5:]).items()]
bad = 0
for k, all_ in (("tools", tools), ("ops", ops)):
    miss = sorted(all_ - seen[k]); bad += len(miss); print(f"{k}: {len(all_) - len(miss)} of {len(all_)} used by tests" + (f"; NOT USED: {', '.join(miss)}" if miss else ""))
sys.exit(bad > 0)
