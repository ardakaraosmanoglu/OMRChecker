"""One-off: datasets/manifest.json with development / validation / final splits.

A group is one physical (or generated) form; all its images share a split.
Real forms whose labelled answers agree on >90% of the marked rows are one form
photographed twice."""
import hashlib, itertools, json
from pathlib import Path
D = Path("datasets"); old = json.loads((D / "manifest.json").read_text())
h = lambda s: int(hashlib.sha1(s.encode()).hexdigest(), 16) % 10
names = {v["id"]: k for k, v in json.loads(Path("outputs/realforms/labels.json").read_text()).items()}
out = []
for e in old:
    e = dict(e)
    if e["set"].startswith("omr"):
        n = int(e["form"][:3])
        e["split"] = "final" if e["split"] in ("test", "final") else ("validation" if (n - 1) % 12 >= 8 else "development")
        e["difficulty"] = "hard" if e["set"] == "omr_zor_02" or n > 30 else "normal"
    elif e["set"] == "gercek_100":
        b = h(names[e["form"]]); e["split"] = "development" if b < 6 else "validation" if b < 8 else "final"; e["difficulty"] = "real"
    else: continue
    e["group"] = f"{e['set']}/{e['form']}"; e.pop("labels", None)
    e["label_source"] = "generated" if e["set"].startswith("omr") else "visual-agent"; e["human_verified"] = False
    out.append(e)
for name, g in json.loads((D / "gercek_29/etiketler.json").read_text()).items():
    p = f"gercek_29/foto/{name}"; f = name[:-4]; b = h("m-set" + f)
    lab = g.get("labels") or {}
    out.append({"path": p, "sha256": hashlib.sha256((D / p).read_bytes()).hexdigest(), "set": "gercek_29", "variant": "telefon", "group": f"gercek_29/{f}", "form": f,
        "split": "development" if b < 4 else "validation" if b < 6 else "final", "kind": "not_sheet" if g.get("expected_error") else "sheet", "difficulty": "real",
        "label_source": "visual-agent", "human_verified": False, "answers": {f"q{i}": lab[f"q{i}"] for i in range(1, 161) if f"q{i}" in lab and lab[f"q{i}"] != "?"} if lab else {},
        "header": {k: lab[l] for k, l in (("phone", "PhoneNumber"), ("institution", "KurumNo"), ("exam_no", "ExamNo")) if lab.get(l) is not None}})
real = [e for e in out if e["difficulty"] == "real" and e["kind"] == "sheet"]; order = ["development", "validation", "final"]
for a, b in itertools.combinations(real, 2):
    q = [k for k in a["answers"] if k in b["answers"] and (a["answers"][k] or b["answers"][k])]
    if q and sum(a["answers"][k] == b["answers"][k] for k in q) > .9 * len(q):
        s = min(a["split"], b["split"], key=order.index); print("same form", a["form"], b["form"], a["split"], b["split"], "->", s)
        b["group"] = a["group"]; a["split"] = b["split"] = s
(D / "manifest.json").write_text(json.dumps(out, ensure_ascii=False, indent=1))
import collections
for k, v in sorted(collections.Counter((e["split"], e["set"], e["variant"], e["kind"]) for e in out).items()): print(k, v)
