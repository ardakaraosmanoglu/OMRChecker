"""Adds a generated set (Duz, Kamera, Referans) to datasets/manifest.json as one split.

usage: python arsiv/tools/add_set.py omr_101_300 fresh
Levels 1-3 are normal and 4-5 hard, as in omr_50. Rows outside the exam are left out."""
import csv, hashlib, json, sys
from collections import defaultdict
from pathlib import Path

D = Path("datasets")


def rows(name):
    return csv.DictReader((D / name / "Referans/answers.csv").open(encoding="utf-8-sig"))


def answers(name):
    out = defaultdict(dict)
    for r in rows(name):
        if r["status"] != "outside":
            n = (int(r["section"]) - 1) * 40 + int(r["question"])
            out[r["id"]][f"q{n}"] = r["expected"].replace("+", "").replace("-", "")
    return out


if __name__ == "__main__":
    name, split = sys.argv[1:]
    old = json.loads((D / "manifest.json").read_text())
    # the numbering must be the one the older entries were made with
    known = answers("omr_zor_02")
    assert all(e["answers"] == known[e["form"]] for e in old if e["set"] == "omr_zor_02")
    assert not any(e["set"] == name for e in old), "already added"
    want, new = answers(name), []
    header = json.loads((D / name / "Referans/beklenen.json").read_text())
    for f in csv.DictReader((D / name / "Referans/forms.csv").open(encoding="utf-8-sig")):
        for variant, column in (("Duz", "jpg"), ("Kamera", "camera")):
            path = f"{name}/{f[column]}"
            new.append({"path": path, "sha256": hashlib.sha256((D / path).read_bytes()).hexdigest(),
                "set": name, "variant": variant, "group": f"{name}/{f['id']}", "form": f["id"], "split": split,
                "kind": "sheet", "difficulty": "hard" if int(f["level"]) > 3 else "normal",
                "label_source": "generated", "human_verified": False, "answers": want[f["id"]],
                "header": {k: header[f["id"]][k] for k in ("phone", "institution", "exam_no")}})
    (D / "manifest.json").write_text(json.dumps(old + new, ensure_ascii=False, indent=1))
    print(len(new), "images,", sum(len(e["answers"]) for e in new), "questions")
