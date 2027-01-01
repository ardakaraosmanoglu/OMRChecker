"""
Run the API pipeline over a pool of real phone photos and score it against labels.

The photos and every output hold personal data (names, phone numbers): they stay in
git-ignored folders (``optik-forms/``, ``outputs/``) and are never committed.

    python3 -m src.tests.benchmark.real_forms run --tag base
    python3 -m src.tests.benchmark.real_forms score --tag base --split dev

``run`` writes ``outputs/realforms/run_<tag>.jsonl`` (one line per photo).
``score`` compares a run with ``outputs/realforms/labels.json``.
"""

import argparse
import hashlib
import json
import logging
import os
import sys
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
POOL_DIR = ROOT / "optik-forms"
OUT_DIR = ROOT / "outputs" / "realforms"
DEFAULTS = ROOT / "api" / "defaults"
LABELS = OUT_DIR / "labels.json"
QUESTIONS = [f"q{i}" for i in range(1, 161)]

_state = {}


def split_of(name):
    """Stable dev/calib/test split from the file name (60/20/20), so a photo never
    changes group when the pool grows."""
    bucket = int(hashlib.sha1(name.encode()).hexdigest(), 16) % 10
    return "dev" if bucket < 6 else "calib" if bucket < 8 else "test"


def _init(config_json):
    logging.disable(logging.CRITICAL)
    sys.stdout = open(os.devnull, "w")
    _state["template"] = json.loads((DEFAULTS / "template.json").read_text())
    _state["marker"] = (DEFAULTS / "omr_marker.jpg").read_bytes()
    _state["config"] = json.loads(config_json) if config_json else None


def _run_one(name):
    import cv2
    import numpy as np

    from src.api_adapter import process_omr_image

    data = (POOL_DIR / name).read_bytes()
    record = {"file": name, "split": split_of(name)}
    image = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_GRAYSCALE)
    if image is not None:
        record["shape"] = list(image.shape[:2])
        record["sharpness"] = round(float(cv2.Laplacian(image, cv2.CV_64F).var()), 1)
        record["brightness"] = round(float(image.mean()), 1)
        record["contrast"] = round(float(image.std()), 1)
    result = process_omr_image(
        image_data=data,
        # the adapter writes the marker path into the template it is given
        template_data=json.loads(json.dumps(_state["template"])),
        config_data=json.loads(json.dumps(_state["config"])),
        marker_data=_state["marker"],
        file_name=name,
    )
    record["status"] = result["status"]
    if result["status"] != "success":
        record["message"] = result.get("message", "")[:200]
        return record
    record["response"] = result["response"]
    record["review_queue"] = result["review_queue"]
    record["fields"] = {
        label: [
            entry["confidence"],
            entry["status"],
            [round(b["intensity"]) for b in entry["bubbles"]],
        ]
        for label, entry in result["field_confidence"].items()
    }
    return record


def run(args):
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    names = sorted(
        f for f in os.listdir(POOL_DIR) if f.lower().endswith((".jpg", ".jpeg", ".png"))
    )
    if args.only_labelled:
        labelled = set(json.loads(LABELS.read_text()))
        names = [n for n in names if n in labelled]
    if args.split:
        names = [n for n in names if split_of(n) in args.split.split(",")]
    config = Path(args.config).read_text() if args.config else None
    out_path = OUT_DIR / f"run_{args.tag}.jsonl"
    with Pool(args.jobs, _init, (config,)) as pool, open(out_path, "w") as out:
        for i, record in enumerate(pool.imap_unordered(_run_one, names, 8)):
            out.write(json.dumps(record, ensure_ascii=False) + "\n")
            if i % 200 == 0:
                print(f"{i}/{len(names)}", file=sys.stderr, flush=True)
    print(out_path)


def load_run(tag):
    with open(OUT_DIR / f"run_{tag}.jsonl") as f:
        return {r["file"]: r for r in map(json.loads, f)}


def error_class(truth, read):
    if truth and not read:
        return "missed_mark"
    if not truth:
        return "false_mark" if len(read) == 1 else "false_multi"
    if len(read) > 1:
        return "multi_incl_truth" if truth in read else "multi_wrong"
    return "wrong_choice"


def score_run(records, labels, splits=None):
    """Question accuracy of a run against labels.

    A label value of "?" (not decidable by eye) is skipped. A sheet the pipeline
    rejected counts every question as wrong (end to end). Labels with
    ``"sheet": false`` are non-sheets: right when rejected. Partly visible sheets
    (``"kind": "tyt_partial"``) are left out.
    """
    total = wrong = queued = wrong_queued = 0
    classes, pages, rejects, non_sheets = Counter(), {}, [], Counter()
    for name, label in labels.items():
        if splits and split_of(name) not in splits:
            continue
        record = records.get(name)
        if record is None:
            continue
        if label.get("kind") == "tyt_partial":
            continue  # questions outside the photo: neither readable nor a non-sheet
        if not label.get("sheet", True):
            pages[name] = 1.0 if record["status"] != "success" else 0.0
            non_sheets[record["status"] != "success"] += 1
            continue
        answers = label["answers"]
        ok = record["status"] == "success"
        if not ok:
            rejects.append(name)
        page_total = page_wrong = 0
        for q in QUESTIONS:
            truth = answers.get(q, "")
            if truth == "?":
                continue
            read = record["response"].get(q, "") if ok else None
            in_queue = ok and q in record["review_queue"]
            page_total += 1
            queued += in_queue
            if read != truth:
                page_wrong += 1
                wrong_queued += in_queue
                classes["rejected" if not ok else error_class(truth, read)] += 1
        total += page_total
        wrong += page_wrong
        pages[name] = 1 - page_wrong / max(page_total, 1)
    # a rejected sheet is neither queued nor silent: the user is told to retake it
    rejected_questions = classes["rejected"]
    auto_total = total - queued - rejected_questions
    auto_wrong = wrong - wrong_queued - rejected_questions
    return {
        "sheets": len(pages) - sum(non_sheets.values()),
        "non_sheets_rejected": f"{non_sheets[True]}/{sum(non_sheets.values())}",
        "questions": total,
        "accuracy": round(1 - wrong / max(total, 1), 4),
        "wrong": wrong,
        "rejected_pages": len(rejects),
        "queued": queued,
        "auto_accuracy": round(1 - auto_wrong / max(auto_total, 1), 4),
        "silent_wrong": auto_wrong,
        "classes": dict(classes.most_common()),
        "page_accuracy": pages,
    }


def score(args):
    labels = json.loads(LABELS.read_text())
    splits = args.split.split(",") if args.split else None
    report = score_run(load_run(args.tag), labels, splits)
    pages = report.pop("page_accuracy")
    print(json.dumps(report, indent=1))
    for name, acc in sorted(pages.items(), key=lambda kv: kv[1])[: args.worst]:
        print(f"{acc:.3f}  {name}")


def _self_check():
    assert {split_of(f"f{i}") for i in range(200)} == {"dev", "calib", "test"}
    assert error_class("A", "") == "missed_mark"
    assert error_class("", "AB") == "false_multi"
    assert error_class("A", "AB") == "multi_incl_truth"
    assert error_class("A", "B") == "wrong_choice"
    labels = {
        "a": {"answers": {"q1": "A", "q2": "", "q3": "?"}},
        "b": {"answers": {"q1": "B"}},
        "c": {"sheet": False},
    }
    blank = {q: "" for q in QUESTIONS}
    records = {
        "a": {
            "status": "success",
            "response": {**blank, "q1": "A", "q2": "C", "q3": "D"},
            "review_queue": ["q2"],
        },
        "b": {"status": "error"},
        "c": {"status": "error"},
    }
    report = score_run(records, labels)
    assert report["questions"] == 159 + 160 and report["wrong"] == 1 + 160
    assert report["rejected_pages"] == 1 and report["silent_wrong"] == 0
    assert report["page_accuracy"]["c"] == 1.0
    print("real_forms self-check ok")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.strip().splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("run")
    p.add_argument("--tag", required=True)
    p.add_argument("--split", help="comma separated: dev,calib,test")
    p.add_argument("--only-labelled", action="store_true")
    p.add_argument("--config", help="config.json merged over the API defaults")
    p.add_argument("--jobs", type=int, default=os.cpu_count())
    p.set_defaults(func=run)
    p = sub.add_parser("score")
    p.add_argument("--tag", required=True)
    p.add_argument("--split")
    p.add_argument("--worst", type=int, default=15)
    p.set_defaults(func=score)
    sub.add_parser("check").set_defaults(func=lambda _: _self_check())
    args = parser.parse_args()
    args.func(args)
