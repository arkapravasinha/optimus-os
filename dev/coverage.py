"""Adds up what every program and every test ran. A line counts when any of them ran it. Usage: dev/coverage.py <folder with .lcov files>"""
import collections, pathlib, sys
root = pathlib.Path(__file__).parent.parent; ran = collections.defaultdict(dict); d = pathlib.Path(sys.argv[1])
for f in d.glob("*.lcov"):
    for l in f.read_text().splitlines():
        if l.startswith("SF:"): cur = ran[l[3:].removeprefix("/src/")]
        elif l.startswith("DA:"): n, c = map(int, l[3:].split(",")[:2]); cur[n] = max(cur.get(n, 0), c)
total = [0, 0]; gaps = []
for f in sorted(ran):
    src = (root / f).read_text().splitlines(); test = next((i for i, l in enumerate(src, 1) if l.startswith("#[cfg(test)]")), len(src) + 1)
    v = {n: c for n, c in ran[f].items() if n < test}; hit = sum(c > 0 for c in v.values()); total[0] += hit; total[1] += len(v)
    print(f"{f:30} {hit:5} of {len(v):5} lines  {100 * hit / max(1, len(v)):5.1f}%")
    gap = []
    for n in sorted(v):
        if v[n] == 0: gap = gap + [n] if gap and n <= gap[-1] + 2 else (gaps.append((f, gap)), [n])[1]
        elif gap: gaps.append((f, gap)); gap = []
    gaps.append((f, gap))
print(f"{'TOTAL':30} {total[0]:5} of {total[1]:5} lines  {100 * total[0] / total[1]:5.1f}%")
(d / "gaps.txt").write_text("".join(f"{f}:{g[0]}-{g[-1]} ({len(g)})  {(root / f).read_text().splitlines()[g[0] - 1].strip()[:110]}\n" for f, g in sorted((x for x in gaps if x[1]), key=lambda x: -len(x[1]))))
