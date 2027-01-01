"""
One test set over every labelled form image, kept in the git-ignored ``datasets/``.

    python3 -m src.tests.benchmark.dataset build             # write manifest.json once
    python3 -m src.tests.benchmark.dataset check             # nothing missing or changed
    python3 -m src.tests.benchmark.dataset run [--set omr_50] [--split test]

``manifest.json`` holds one entry per image: path, sha256, set, variant, group, split
and the expected answers. ``run`` reads the images through the API and prints one line
per set and variant; details go to ``outputs/dataset/<tag>.json``.
"""

import argparse
import hashlib
import json
import logging
import os
import shutil
import sys
from collections import Counter, defaultdict
from multiprocessing import Pool
from pathlib import Path

from src.tests.benchmark.real_forms import LABELS, POOL_DIR, ROOT, split_of

DATA = ROOT / "datasets"
MANIFEST = DATA / "manifest.json"
OUT_DIR = ROOT / "outputs" / "dataset"
# folder of a synthetic set -> its image variants
SYNTHETIC = {"omr_50": ["JPG"], "omr_zor_02": ["Duz", "Kamera"]}
REAL = "gercek_100"
HEADER = {"phone": "PhoneNumber", "institution": "KurumNo", "exam_no": "ExamNo"}

_client = None


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def flat_answers(sections):
    """Four section lists ("A", "A+C", "-") as {"q1": "A", "q2": "AC", "q3": ""}"""
    return {
        f"q{40 * s + i + 1}": "".join(sorted(mark.replace("-", "").replace("+", "")))
        for s, section in enumerate(sections)
        for i, mark in enumerate(section)
    }


def synthetic_entries():
    for name, variants in SYNTHETIC.items():
        truth = json.loads((DATA / name / "Referans" / "beklenen.json").read_text())
        for variant in variants:
            images = sorted((DATA / name / variant).glob("*/*.jpg"))
            if {p.stem for p in images} != set(truth):
                raise SystemExit(f"{name}/{variant}: images and beklenen.json differ")
            for path in images:
                form = truth[path.stem]
                # by form, so the flat and camera image of one form stay together
                half = (int(path.stem[:3]) - 1) // 2 % 2
                yield path, {
                    "set": name,
                    "variant": variant,
                    "group": path.parent.name,
                    "form": path.stem,
                    "split": "test" if half else "dev",
                    "kind": "sheet",
                    "labels": "generated",
                    "answers": flat_answers(form["answers"]),
                    "header": {k: form[k] for k in HEADER},
                }


def real_entries():
    """Labelled real photos, copied under their id: file names stay out of the set"""
    for source, label in json.loads(LABELS.read_text()).items():
        path = DATA / REAL / "foto" / (label["id"] + Path(source).suffix)
        if not path.exists():
            shutil.copy2(POOL_DIR / source, path)
        if label["kind"] == "tyt_partial":
            kind = "partial"
        else:
            kind = "sheet" if label["sheet"] else "not_sheet"
        answers = {}
        if kind == "sheet":
            # a row without a label is blank; "?" (not decidable by eye) is not scored
            truth = {f"q{i}": label["answers"].get(f"q{i}", "") for i in range(1, 161)}
            answers = {q: "".join(sorted(a)) for q, a in truth.items() if a != "?"}
        yield path, {
            "set": REAL,
            "variant": "telefon",
            "group": kind,
            "form": label["id"],
            "split": "test" if split_of(source) == "test" else "dev",
            "kind": kind,
            "labels": "human" if label.get("verified") else "visual-agent, unverified",
            "answers": answers,
            "header": {},
        }


def build(_args):
    if MANIFEST.exists():
        raise SystemExit(f"{MANIFEST} exists: delete it first to accept new contents")
    entries = [
        {"path": path.relative_to(DATA).as_posix(), "sha256": sha256(path), **entry}
        for source in (synthetic_entries, real_entries)
        for path, entry in source()
    ]
    MANIFEST.write_text(json.dumps(entries, ensure_ascii=False, indent=1))
    print(Counter((e["set"], e["variant"], e["split"], e["kind"]) for e in entries))


def problems(entries):
    listed = {e["path"] for e in entries}
    bad = []
    for entry in entries:
        path = DATA / entry["path"]
        if not path.exists():
            bad.append(f"missing: {entry['path']}")
        elif sha256(path) != entry["sha256"]:
            bad.append(f"changed: {entry['path']}")
    on_disk = {
        p.relative_to(DATA).as_posix()
        for p in DATA.rglob("*")
        if p.suffix.lower() in (".jpg", ".jpeg", ".png")
    }
    return bad + [f"not in manifest: {p}" for p in sorted(on_disk - listed)]


def check(_args):
    entries = json.loads(MANIFEST.read_text())
    bad = problems(entries)
    print("\n".join(bad) or f"dataset ok: {len(entries)} images")
    if bad:
        sys.exit(1)


def _init():
    global _client
    import cv2

    from api.app import create_app

    cv2.setNumThreads(1)
    logging.disable(logging.CRITICAL)
    sys.stdout = open(os.devnull, "w")
    _client = create_app().test_client()


def _read(entry):
    with open(DATA / entry["path"], "rb") as image:
        return _client.post("/api/omr/process", data={"image": image}).get_json()


def score(entry, result):
    """Counts for one image. A rejected sheet has every answer wrong, none silent."""
    count = Counter(images=1)
    if entry["kind"] != "sheet":
        count["not_sheet"] = 1
        count["not_sheet_rejected"] = result["status"] != "success"
        return count, []
    count["questions"] = len(entry["answers"])
    count["header"] = len(entry["header"])
    if result["status"] != "success":
        count.update(rejected=1, wrong=len(entry["answers"]))
        return count, []
    read, queue, errors = result["response"], set(result["review_queue"]), []
    for q, expected in entry["answers"].items():
        got = "".join(sorted(read[q]))
        count["queued"] += q in queue
        if got != expected:
            count["wrong"] += 1
            count["silent"] += q not in queue
            errors.append([q, expected, got, q in queue])
    count["header_ok"] = sum(read[HEADER[k]] == v for k, v in entry["header"].items())
    return count, errors


def run(args):
    entries = json.loads(MANIFEST.read_text())
    bad = problems(entries)
    if bad:
        raise SystemExit("\n".join(bad))
    entries = [
        e
        for e in entries
        if e["kind"] != "partial"
        and args.set in (None, e["set"])
        and args.split in (None, e["split"])
    ]
    with Pool(args.jobs, _init) as pool:
        results = pool.map(_read, entries, chunksize=1)
    totals, details = defaultdict(Counter), {}
    for entry, result in zip(entries, results):
        count, errors = score(entry, result)
        totals[entry["set"], entry["variant"], entry["split"]] += count
        details[entry["path"]] = {**count, "errors": errors}
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    (OUT_DIR / f"{args.tag}.json").write_text(json.dumps(details, indent=1))
    for key, c in sorted(totals.items()):
        accuracy = 100 * (1 - c["wrong"] / max(c["questions"], 1))
        print(
            f"{'/'.join(key):28} {accuracy:6.2f}%  wrong {c['wrong']}/{c['questions']}"
            f"  silent {c['silent']}  review {c['queued']}  rejected {c['rejected']}"
            f"/{c['images'] - c['not_sheet']}  header {c['header_ok']}/{c['header']}"
            f"  non-sheets rejected {c['not_sheet_rejected']}/{c['not_sheet']}"
        )


def self_check(_args):
    assert flat_answers([["A"], ["-", "C+A"]]) == {"q1": "A", "q41": "", "q42": "AC"}
    entry = {"kind": "sheet", "answers": {"q1": "A", "q2": "", "q3": "AC"}, "header": {}}
    read = {"q1": "A", "q2": "B", "q3": "C"}
    result = {"status": "success", "response": read, "review_queue": ["q3"]}
    count, errors = score(entry, result)
    assert (count["wrong"], count["silent"], len(errors)) == (2, 1, 2), count
    count, _ = score(entry, {"status": "error"})
    assert count["wrong"] == 3 and count["silent"] == 0 and count["rejected"] == 1
    count, _ = score({"kind": "not_sheet"}, {"status": "error"})
    assert count["not_sheet_rejected"] == 1
    print("dataset self-check ok")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.strip().splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    for name, command in (("build", build), ("check", check), ("self-check", self_check)):
        sub.add_parser(name).set_defaults(func=command)
    p = sub.add_parser("run")
    p.add_argument("--set", choices=[*SYNTHETIC, REAL])
    p.add_argument("--split", choices=["dev", "test"])
    p.add_argument("--tag", default="son")
    p.add_argument("--jobs", type=int, default=8)
    p.set_defaults(func=run)
    args = parser.parse_args()
    args.func(args)
