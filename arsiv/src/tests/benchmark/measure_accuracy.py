"""
Accuracy benchmark for labelled OMR photo/scan sets.

Runs the regular pipeline (src/entry.py) on a dataset folder, reads the Results
CSVs it writes and compares them with a hand-made ground_truth.json.

ground_truth.json format (every ground_truth.json under the dataset dir is used,
keys are relative to the folder the file is in):
    {"<image path relative to dataset dir>": {
        "device": str,
        "input_type": "mobile" | "scan",
        "labels": {"<field label as in the Results CSV>": "<expected, '' = blank>"},
        "labeled_by": "visual-agent" | "human",
        "verified": bool,
        "verified_by": str, "verified_at": "YYYY-MM-DD",   (set by review_labels)
        "notes": str}}

A label counts as verified only when "verified" is true AND "labeled_by" is
"human"; the flags are written by review_labels.py --mark-verified after a person
checked the page. Everything else is provisional (visual-agent) labelling.

A page that is not a readable sheet (black frame, random photo) is written as
    {"expected_error": true, "labels": {}, ...}
It is left out of the field accuracy and counted as "correctly rejected" when the
pipeline puts it in ErrorFiles.csv (or produces no row), otherwise as "falsely
accepted".

Accuracy is reported twice: "processed" only looks at pages the pipeline produced a
row for, "end-to-end" also counts pages it failed to read as fully wrong. The
headline has two rows: "verified-only" (human-verified labels) and "all" (verified
plus unverified). --min-accuracy gates on verified-only; without verified labels
the gate is "n/a" and does not fail.

--adapter runs every page through src.api_adapter.process_omr_image (the API path,
API default config) instead of the CLI. Only that path produces the core's
field_confidence / review_queue, so it adds the review numbers: review_rate (share of
fields queued for manual review), auto_accuracy (accuracy of the fields NOT queued, i.e.
what is accepted automatically), the queue status mix and, per error class, how many
errors were queued and how many passed silently. The report only holds page ids and
counts, never field values.

Usage:
    python3 -m src.tests.benchmark.measure_accuracy \
        -i samples/edge_cases --min-accuracy 0.98 \
        -o samples/edge_cases/tyt_mobile/private/out
    python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases/tyt_mobile \
        --adapter -o samples/edge_cases/tyt_mobile/private/out [--folder-config]
    python3 -m src.tests.benchmark.measure_accuracy -i <dir> --skip-run \
        --outputDir <existing pipeline output dir>

Exit codes: 0 ok, 1 verified accuracy below --min-accuracy, 2 nothing evaluated,
3 --require-verified without a single human-verified label.
"""

import argparse
import copy
import csv
import json
import os
import re
import sys
import tempfile
from collections import defaultdict
from pathlib import Path
from unittest.mock import patch

GROUND_TRUTH_FILENAME = "ground_truth.json"
DEFAULT_DATASET_DIR = "samples/edge_cases"
# Score / bookkeeping columns written in front of the template's output columns
META_COLUMNS = ("file_id", "input_path", "output_path", "score")
CONFIDENCE_COLUMN_RE = re.compile("conf", re.IGNORECASE)
UNKNOWN = "unknown"
PRIVATE_DIR = "private"
NO_VERIFIED = "n/a – no human-verified labels"
TEMPLATE_FILENAME = "template.json"
QUESTION_RE = re.compile(r"q\d+")


def is_verified(entry):
    return entry.get("verified") is True and entry.get("labeled_by") == "human"


def is_private_root(root):
    """True when root is a 'private' folder, or a symlink to one (bare names only)."""
    root = Path(root)
    return PRIVATE_DIR in (root.name, Path(os.path.realpath(root)).name)


def private_dirs(dataset_dir):
    """Every 'private' folder inside the dataset (real student data, git-ignored)."""
    # abspath, not resolve()/absolute(): "." and "x/.." must still show their real
    # name, but symlinks stay as typed (/tmp is /private/tmp on macOS, pytest
    # tmp_path lives under /private/var). rglob never yields the root itself.
    root = Path(os.path.abspath(dataset_dir))
    if is_private_root(root) and root.is_dir():
        return [root]
    return sorted(d for d in root.rglob(PRIVATE_DIR) if d.is_dir())


def inside(path, folder):
    # resolve(): /tmp is /private/tmp on macOS, so never look for the word itself
    return Path(path).resolve().is_relative_to(Path(folder).resolve())


def strictly_inside(path, folder):
    """Below the folder, not the folder itself (output would sit next to photos)."""
    return inside(path, folder) and Path(path).resolve() != Path(folder).resolve()


def single_private_dir(dataset_dir):
    """
    The one private folder a whole-dataset pipeline run may write into, None when the
    dataset has none. The run processes every page, so with two private folders any
    output folder would mix one set's phone numbers into the other's folder.
    """
    private = private_dirs(dataset_dir)
    if len(private) > 1:
        raise SystemExit(
            f"{dataset_dir} holds {len(private)} '{PRIVATE_DIR}' folders "
            f"({', '.join(str(p) for p in private)}): run one dataset folder at a "
            "time, the pipeline output of one must not land in the other."
        )
    return private[0] if private else None


# ---------------------------------------------------------------- loading
def _read_ground_truth(path):
    if not os.path.isfile(path):
        raise SystemExit(f"Ground truth file not found: {path}")
    with open(path, encoding="utf-8") as f:
        ground_truth = json.load(f)
    for image, entry in ground_truth.items():
        if not isinstance(entry.get("labels"), dict):
            raise ValueError(f"ground truth entry '{image}' has no 'labels' object")
        if not entry["labels"] and not entry.get("expected_error"):
            raise ValueError(f"ground truth entry '{image}' has no labels")
    return ground_truth


def load_ground_truth(dataset_dir, path=None):
    """
    Explicit path: one file whose keys are relative to dataset_dir.
    Otherwise every ground_truth.json below dataset_dir is merged; the keys of each
    file are relative to the folder that file lives in. This lets the public scan
    labels be committed while labels with real phone numbers stay in a git-ignored
    folder.
    """
    if path:
        merged = _read_ground_truth(path)
    else:
        files = sorted(Path(dataset_dir).rglob(GROUND_TRUTH_FILENAME))
        if not files:
            raise SystemExit(f"No {GROUND_TRUTH_FILENAME} found under {dataset_dir}")
        merged = {}
        for file in files:
            prefix = file.parent.relative_to(dataset_dir)
            for image, entry in _read_ground_truth(file).items():
                merged[(prefix / image).as_posix()] = entry
    for key in merged:  # keys are paths: never let one point outside the dataset
        if not inside(Path(dataset_dir) / key, dataset_dir):
            raise ValueError(f"ground truth key '{key}' is outside {dataset_dir}")
    return merged


def _image_key(input_path, file_id, dataset_dir, known_keys):
    """Map a Results row back to its ground-truth key (path relative to dataset)."""
    if input_path:
        try:
            relative = os.path.relpath(
                os.path.abspath(input_path), os.path.abspath(dataset_dir)
            )
            return Path(relative).as_posix()
        except ValueError:  # different drives on Windows
            pass
    matches = [key for key in known_keys if Path(key).name == file_id]
    return matches[0] if len(matches) == 1 else file_id


def load_predictions(output_dir, dataset_dir, known_keys=()):
    """
    Collect predictions from every Results/*.csv and Manual/MultiMarkedFiles.csv
    under output_dir. Returns (predictions, multi_marked_pages, error_pages).
    predictions: {image_key: {column: value}} (str values, '' = blank)
    """
    predictions, multi_marked_pages, error_pages = {}, set(), set()
    for csv_path in sorted(Path(output_dir).rglob("*.csv")):
        parent, name = csv_path.parent.name, csv_path.name
        if parent == "Results":
            kind = "results"
        elif name == "MultiMarkedFiles.csv":
            kind = "multi"
        elif name == "ErrorFiles.csv":
            kind = "error"
        else:
            continue
        with open(csv_path, newline="", encoding="utf-8") as f:
            for row in csv.DictReader(f):
                key = _image_key(
                    row.get("input_path"), row.get("file_id"), dataset_dir, known_keys
                )
                if kind == "error":
                    error_pages.add(key)
                    continue
                if kind == "multi":
                    multi_marked_pages.add(key)
                predictions[key] = {
                    k: v for k, v in row.items() if k not in META_COLUMNS
                }
    return predictions, multi_marked_pages, error_pages


# ---------------------------------------------------------------- metrics
def _safe_div(numerator, denominator):
    return round(numerator / denominator, 4) if denominator else None


class Counter:
    """Field-level confusion counts; 'marked' = non-blank expected/predicted."""

    def __init__(self):
        self.total = self.correct = 0
        self.marked_tp = self.marked_fp = self.marked_fn = 0
        self.blank_tp = self.blank_fp = self.blank_fn = 0
        self.overmarked = 0

    def add(self, expected, predicted):
        self.total += 1
        ok = predicted == expected
        self.correct += ok
        if predicted is not None and len(predicted) > max(1, len(expected)):
            self.overmarked += 1
        # strict: a wrong value counts as both a false positive and a miss
        if expected != "":
            self.marked_tp += ok
            self.marked_fn += not ok
        else:
            self.blank_tp += ok
            self.blank_fn += not ok
        if predicted:
            self.marked_fp += not ok
        elif predicted == "":
            self.blank_fp += not ok

    def summary(self):
        return {
            "fields": self.total,
            "correct": self.correct,
            "accuracy": _safe_div(self.correct, self.total),
            "marked": {
                "precision": _safe_div(self.marked_tp, self.marked_tp + self.marked_fp),
                "recall": _safe_div(self.marked_tp, self.marked_tp + self.marked_fn),
                "tp": self.marked_tp,
                "fp": self.marked_fp,
                "fn": self.marked_fn,
            },
            "blank": {
                "precision": _safe_div(self.blank_tp, self.blank_tp + self.blank_fp),
                "recall": _safe_div(self.blank_tp, self.blank_tp + self.blank_fn),
                "tp": self.blank_tp,
                "fp": self.blank_fp,
                "fn": self.blank_fn,
            },
            "overmarked_fields": self.overmarked,
        }


class Group:
    """Counter plus page-level exact match for one slice of the dataset."""

    def __init__(self):
        self.fields = Counter()  # end-to-end: unread pages count as fully wrong
        self.processed = Counter()  # only pages the pipeline produced a row for
        self.pages = self.processed_pages = self.exact_pages = 0

    def add_page(self, expected_labels, predicted_row):
        self.pages += 1
        self.processed_pages += predicted_row is not None
        page_ok = True
        for label, expected in expected_labels.items():
            predicted = None if predicted_row is None else predicted_row.get(label)
            self.fields.add(expected, predicted)
            if predicted_row is not None:
                self.processed.add(expected, predicted)
            page_ok = page_ok and predicted == expected
        self.exact_pages += page_ok

    def summary(self):
        result = self.fields.summary()
        result.update(
            pages=self.pages,
            processed_pages=self.processed_pages,
            processed_fields=self.processed.total,
            processed_accuracy=self.processed.summary()["accuracy"],
            exact_match_pages=self.exact_pages,
            page_exact_match=_safe_div(self.exact_pages, self.pages),
        )
        return result


def _low_confidence(rows, threshold):
    """Share of numeric confidence cells below threshold; None if no such column."""
    cells = [
        float(value)
        for row in rows
        for column, value in row.items()
        if CONFIDENCE_COLUMN_RE.search(column) and _is_number(value)
    ]
    if not cells:
        return None
    low = sum(c < threshold for c in cells)
    return {
        "threshold": threshold,
        "cells": len(cells),
        "low": low,
        "rate": _safe_div(low, len(cells)),
    }


def _is_number(value):
    try:
        float(value)
        return True
    except (TypeError, ValueError):
        return False


def compute_metrics(
    ground_truth,
    predictions,
    multi_marked_pages=(),
    error_pages=(),
    low_confidence_threshold=0.5,
):
    """
    Pure function: compare predictions with ground truth.
    Images missing from predictions count as fully wrong (and as unread).
    """
    overall = Group()
    by_device, by_input_type = defaultdict(Group), defaultdict(Group)
    by_verified = {"verified": Group(), "unverified": Group()}
    by_label = defaultdict(Counter)
    unread, matched_rows = [], []
    expected_errors, falsely_accepted = [], []

    for image, entry in sorted(ground_truth.items()):
        labels = entry["labels"]
        row = predictions.get(image)
        if entry.get("expected_error"):
            expected_errors.append(image)
            if row is not None and image not in error_pages:
                falsely_accepted.append(image)
            continue
        if row is None:
            unread.append(image)
        else:
            matched_rows.append(row)
        slices = (
            overall,
            by_device[entry.get("device") or UNKNOWN],
            by_input_type[entry.get("input_type") or UNKNOWN],
            by_verified["verified" if is_verified(entry) else "unverified"],
        )
        for group in slices:
            group.add_page(labels, row)
        for label, expected in labels.items():
            by_label[label].add(expected, None if row is None else row.get(label))

    evaluated = {k for k in ground_truth if k not in expected_errors}
    return {
        "images": len(ground_truth),
        "unread_images": sorted(unread),
        "rejection": {
            "expected_error_pages": len(expected_errors),
            "correctly_rejected": len(expected_errors) - len(falsely_accepted),
            "falsely_accepted": falsely_accepted,
        },
        "error_pages": sorted(set(error_pages) & evaluated),
        "multi_marked_pages": sorted(set(multi_marked_pages) & evaluated),
        "overall": overall.summary(),
        "verified_only": (
            by_verified["verified"].summary() if by_verified["verified"].pages else None
        ),
        "by_device": {k: v.summary() for k, v in sorted(by_device.items())},
        "by_input_type": {k: v.summary() for k, v in sorted(by_input_type.items())},
        "by_verified": {k: v.summary() for k, v in by_verified.items() if v.pages},
        "by_label": {k: v.summary() for k, v in sorted(by_label.items())},
        "low_confidence": _low_confidence(matched_rows, low_confidence_threshold),
    }


def classify_error(expected, predicted, concatenated=False):
    """Error class of one wrong field (concatenated id fields are not split up)."""
    if concatenated:
        return "id_field"
    if not predicted:
        return "missed_mark"
    multi = len(predicted) > 1
    if not expected:
        return "false_multi" if multi else "false_mark"
    if multi:
        return "multi_incl_truth" if set(expected) <= set(predicted) else "multi_wrong"
    return "wrong_choice"


def _accuracy_block(fields, correct):
    return {
        "fields": fields,
        "correct": correct,
        "accuracy": _safe_div(correct, fields),
    }


def compute_review_stats(ground_truth, predictions, queue_status, concatenated=None):
    """
    Pure function: what the manual-review queue does to the accuracy.
    queue_status: {image: {label: core status}} for the non-"ok" fields of a page.
    concatenated: {image: labels built from several bubble strips (phone number ...)};
    per page because templates differ between datasets.
    Only pages the pipeline produced a row for are counted. Pages and error classes are
    reported by id/count only.
    """
    fields = queued = correct = queued_correct = 0
    questions = [0, 0]  # fields, correct
    auto_questions = [0, 0]
    statuses = defaultdict(int)
    errors = defaultdict(lambda: {"total": 0, "queued": 0, "silent": 0})
    pages = {}
    for image, entry in sorted(ground_truth.items()):
        row = predictions.get(image)
        if row is None or entry.get("expected_error"):
            continue
        page_queue = queue_status.get(image, {})
        page_concat = (concatenated or {}).get(image, ())
        page_fields = page_correct = page_queued = 0
        for label, expected in entry["labels"].items():
            predicted = row.get(label)
            ok = predicted == expected
            in_queue = label in page_queue
            page_fields += 1
            page_correct += ok
            page_queued += in_queue
            if in_queue:
                statuses[page_queue[label]] += 1
            if QUESTION_RE.fullmatch(label):
                questions[0] += 1
                questions[1] += ok
                if not in_queue:
                    auto_questions[0] += 1
                    auto_questions[1] += ok
            if not ok:
                kind = classify_error(expected, predicted, label in page_concat)
                errors[kind]["total"] += 1
                errors[kind]["queued" if in_queue else "silent"] += 1
            queued_correct += ok and in_queue
        fields += page_fields
        correct += page_correct
        queued += page_queued
        pages[image] = {
            "fields": page_fields,
            "accuracy": _safe_div(page_correct, page_fields),
            "queued": page_queued,
        }
    wrong = fields - correct
    caught = wrong - sum(e["silent"] for e in errors.values())
    return {
        "fields": fields,
        "queued_fields": queued,
        "review_rate": _safe_div(queued, fields),
        "auto": _accuracy_block(fields - queued, correct - queued_correct),
        "queued": _accuracy_block(queued, queued_correct),
        "errors_total": wrong,
        "errors_queued": caught,
        "errors_silent": wrong - caught,
        "error_capture_rate": _safe_div(caught, wrong),
        "questions": _accuracy_block(*questions),
        "auto_questions": _accuracy_block(*auto_questions),
        "queue_statuses": dict(sorted(statuses.items())),
        "error_classes": dict(sorted(errors.items())),
        "pages_with_queue": sum(p["queued"] > 0 for p in pages.values()),
        "pages": pages,
    }


# ---------------------------------------------------------------- adapter run
def _template_dir(image, dataset_dir):
    """Nearest folder from the image up to dataset_dir that holds a template.json."""
    folder = (Path(dataset_dir) / image).parent
    root = Path(dataset_dir)
    while True:
        if (folder / TEMPLATE_FILENAME).is_file():
            return folder
        if folder == root or folder == folder.parent:
            raise SystemExit(f"No {TEMPLATE_FILENAME} found for {image}")
        folder = folder.parent


def _load_template(folder):
    """(template dict, marker bytes | None, {label: [raw bubble labels]}, config)"""
    from src.utils.parsing import parse_fields

    with open(folder / TEMPLATE_FILENAME, encoding="utf-8") as f:
        template = json.load(f)
    marker = None
    for processor in template.get("preProcessors", []):
        relative = processor.get("options", {}).get("relativePath")
        if processor.get("name") == "CropOnMarkers" and relative:
            marker = (folder / relative).read_bytes()
    groups = {
        label: parse_fields(label, keys)
        for label, keys in template.get("customLabels", {}).items()
    }
    config_path = folder / "config.json"
    config = json.loads(config_path.read_text()) if config_path.is_file() else None
    return template, marker, groups, config


def run_adapter(dataset_dir, ground_truth, folder_config=False):
    """
    Process every ground-truth page with the API adapter. Default: the API's own
    default config; folder_config merges the config.json next to each template on top
    (what a client sending that config would get).
    Returns (predictions, multi_marked_pages, error_pages, queue_status,
    {image: concatenated labels}).
    """
    # Imported lazily like run_pipeline: the metric code needs no pipeline libraries
    from src.api_adapter import process_omr_image

    templates, predictions, queue_status = {}, {}, {}
    multi_pages, error_pages = set(), set()
    concatenated = {}
    for image in sorted(ground_truth):
        folder = _template_dir(image, dataset_dir)
        if folder not in templates:
            templates[folder] = _load_template(folder)
        template, marker, groups, config = templates[folder]
        concatenated[image] = {label for label, keys in groups.items() if len(keys) > 1}
        result = process_omr_image(
            (Path(dataset_dir) / image).read_bytes(),
            copy.deepcopy(template),
            config_data=copy.deepcopy(config) if folder_config else None,
            marker_data=marker,
            file_name=Path(image).name,
        )
        if result["status"] != "success":
            error_pages.add(image)
            continue
        predictions[image] = {k: str(v) for k, v in result["response"].items()}
        if result["metadata"]["multi_marked"]:
            multi_pages.add(image)
        confidence = result["field_confidence"]
        queue = set(result["review_queue"])
        queue_status[image] = {}
        for label in ground_truth[image]["labels"]:
            raw = groups.get(label, [label])
            flagged = [r for r in raw if r in queue]
            if flagged:
                queue_status[image][label] = confidence[flagged[0]]["status"]
    return predictions, multi_pages, error_pages, queue_status, concatenated


# ---------------------------------------------------------------- reporting
def _pct(value):
    return "n/a" if value is None else f"{value * 100:.2f}%"


def _summary_row(name, s):
    return (
        f"| {name} | {s['pages']} | {s['processed_pages']} | {s['fields']} "
        f"| {_pct(s['processed_accuracy'])} | {_pct(s['accuracy'])} "
        f"| {_pct(s['page_exact_match'])} | {_pct(s['marked']['precision'])} "
        f"| {_pct(s['marked']['recall'])} | {_pct(s['blank']['precision'])} "
        f"| {_pct(s['blank']['recall'])} | {s['overmarked_fields']} |"
    )


def _table(title, groups):
    lines = [
        f"### {title}",
        "",
        "| group | pages | processed | fields | accuracy (processed) "
        "| accuracy (end-to-end) | page exact | marked P | marked R "
        "| blank P | blank R | multi-mark |",
        "|---|---|---|---|---|---|---|---|---|---|---|---|",
    ]
    for name, summary in groups.items():
        if summary is None:
            lines.append(f"| {name} | {NO_VERIFIED} |" + " |" * 10)
        else:
            lines.append(_summary_row(name, summary))
    return lines + [""]


def _review_lines(review):
    lines = [
        "",
        "### Review queue (API adapter path)",
        "",
        f"- fields queued for manual review: {review['queued_fields']}/"
        f"{review['fields']} ({_pct(review['review_rate'])}), on "
        f"{review['pages_with_queue']} pages",
        f"- auto accuracy (fields outside the queue): "
        f"{_pct(review['auto']['accuracy'])} of {review['auto']['fields']}",
        f"- question accuracy: {_pct(review['questions']['accuracy'])} overall, "
        f"{_pct(review['auto_questions']['accuracy'])} outside the queue",
        f"- errors: {review['errors_total']}, queued {review['errors_queued']}, "
        f"silent {review['errors_silent']} "
        f"(capture rate {_pct(review['error_capture_rate'])})",
        f"- queue statuses: {review['queue_statuses']}",
        "",
        "| error class | total | queued | silent |",
        "|---|---|---|---|",
    ]
    for name, e in review["error_classes"].items():
        lines.append(f"| {name} | {e['total']} | {e['queued']} | {e['silent']} |")
    return lines


def render_markdown(metrics, worst_labels=10):
    lines = ["# OMR accuracy benchmark", ""]
    verified = metrics.get("verified_only")
    lines += _table(
        "Overall",
        {
            "verified-only": verified,
            "all (incl. unverified)": metrics["overall"],
        },
    )
    lines += _table("By device", metrics["by_device"])
    lines += _table("By input type", metrics["by_input_type"])
    lines += _table("By label verification", metrics["by_verified"])
    if "unverified" in metrics["by_verified"]:
        lines += [
            "> `unverified` labels were written by a visual agent and not yet "
            "confirmed by a human; treat them as provisional.",
            "",
        ]
    worst = sorted(
        (
            (name, s)
            for name, s in metrics["by_label"].items()
            if s["accuracy"] is not None
        ),
        key=lambda item: item[1]["accuracy"],
    )[:worst_labels]
    lines += ["### Lowest-accuracy labels", ""]
    lines += ["| label | fields | accuracy |", "|---|---|---|"]
    lines += [f"| {n} | {s['fields']} | {_pct(s['accuracy'])} |" for n, s in worst]
    lines.append("")
    lines += [
        f"- multi-marked pages (flagged by pipeline): "
        f"{len(metrics['multi_marked_pages'])}",
        f"- error pages (no marker / unreadable): {len(metrics['error_pages'])}",
        f"- images without any prediction: {len(metrics['unread_images'])}",
    ]
    rejection = metrics["rejection"]
    if rejection["expected_error_pages"]:
        lines.append(
            f"- non-sheet pages correctly rejected: "
            f"{rejection['correctly_rejected']}/{rejection['expected_error_pages']}"
        )
    confidence = metrics["low_confidence"]
    if metrics.get("review"):
        lines += _review_lines(metrics["review"])
    elif confidence:
        lines.append(
            f"- low-confidence cells (< {confidence['threshold']}): "
            f"{confidence['low']}/{confidence['cells']} ({_pct(confidence['rate'])})"
        )
    else:
        lines.append(
            "- low-confidence rate: n/a (no confidence column in output; "
            "use --adapter)"
        )
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- pipeline
def run_pipeline(dataset_dir, output_dir):
    # Imported lazily so the metric code works without the pipeline's dependencies
    from src.entry import entry_point

    args = {
        "autoAlign": False,
        "debug": False,
        "input_paths": [str(dataset_dir)],
        "output_dir": str(output_dir),
        "setLayout": False,
        "silent": True,
    }
    # Some configs set show_image_level > 0; never block on a GUI window
    with patch("src.utils.interaction.InteractionUtils.show"), patch(
        "matplotlib.pyplot.show"
    ), patch("cv2.waitKey", return_value=ord("q")), patch("cv2.destroyAllWindows"):
        entry_point(Path(dataset_dir), args)


def measure(
    dataset_dir,
    output_dir=None,
    ground_truth_path=None,
    skip_run=False,
    verified_only=False,
    low_confidence_threshold=0.5,
    adapter=False,
    folder_config=False,
):
    dataset_dir = Path(dataset_dir)
    ground_truth = load_ground_truth(dataset_dir, ground_truth_path)
    if verified_only:
        ground_truth = {k: v for k, v in ground_truth.items() if is_verified(v)}

    if adapter and skip_run:
        raise SystemExit("--adapter runs the pages itself, it cannot use --skip-run")
    private = single_private_dir(dataset_dir) if not skip_run else None
    if private and not (output_dir and strictly_inside(output_dir, private)):
        # the pipeline writes CheckedOMRs/ and Results/*.csv (phone numbers) for
        # every page of the dataset, so that output is as private as the photos
        raise SystemExit(
            f"{dataset_dir} holds '{PRIVATE_DIR}' pages: pass --outputDir below "
            f"{private} (git-ignored), e.g. {private / 'out'}. Delete it "
            "before the next run, the pipeline would read its images as sheets."
        )
    if output_dir is None:
        output_dir = tempfile.mkdtemp(prefix="omr_benchmark_")
    elif not skip_run and Path(output_dir).exists() and any(Path(output_dir).iterdir()):
        # the pipeline appends to existing CSVs, which would mix old rows in
        raise SystemExit(f"Output directory is not empty: {output_dir}")
    review = None
    if adapter:
        Path(output_dir).mkdir(parents=True, exist_ok=True)
        predictions, multi_pages, error_pages, queue_status, concatenated = run_adapter(
            dataset_dir, ground_truth, folder_config
        )
        review = compute_review_stats(
            ground_truth, predictions, queue_status, concatenated
        )
    else:
        if not skip_run:
            run_pipeline(dataset_dir, output_dir)
        predictions, multi_pages, error_pages = load_predictions(
            output_dir, dataset_dir, ground_truth.keys()
        )
    metrics = compute_metrics(
        ground_truth,
        predictions,
        multi_pages,
        error_pages,
        low_confidence_threshold,
    )
    if review:
        metrics["review"] = review
    metrics["output_dir"] = str(output_dir)
    return metrics


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "-i", "--inputDir", dest="dataset_dir", default=DEFAULT_DATASET_DIR
    )
    parser.add_argument("--ground-truth", dest="ground_truth_path")
    parser.add_argument("-o", "--outputDir", dest="output_dir")
    parser.add_argument(
        "--skip-run",
        action="store_true",
        help="do not run the pipeline, read existing CSVs from --outputDir",
    )
    parser.add_argument(
        "--verified-only", action="store_true", help="drop unverified labels entirely"
    )
    parser.add_argument(
        "--min-accuracy",
        type=float,
        default=None,
        help="gate on the verified-only accuracy (skipped if nothing is verified)",
    )
    parser.add_argument(
        "--require-verified",
        action="store_true",
        help="exit 3 when no label is human-verified (use with --min-accuracy in CI)",
    )
    parser.add_argument(
        "--adapter",
        action="store_true",
        help="process pages with src.api_adapter (API path) and report review-queue "
        "numbers; the report holds no field values",
    )
    parser.add_argument(
        "--folder-config",
        action="store_true",
        help="with --adapter: also send each template folder's config.json "
        "(default: the API default config only)",
    )
    parser.add_argument("--low-confidence-threshold", type=float, default=0.5)
    parser.add_argument("--report-json", help="default: <outputDir>/accuracy.json")
    parser.add_argument("--report-md", help="default: <outputDir>/accuracy.md")
    args = parser.parse_args(argv)
    if args.skip_run and not args.output_dir:
        parser.error("--skip-run needs --outputDir")
    return args


def main(argv=None):
    args = parse_args(argv)
    metrics = measure(
        args.dataset_dir,
        args.output_dir,
        args.ground_truth_path,
        args.skip_run,
        args.verified_only,
        args.low_confidence_threshold,
        args.adapter,
        args.folder_config,
    )
    markdown = render_markdown(metrics)
    out = Path(metrics["output_dir"])
    json_path = Path(args.report_json or out / "accuracy.json")
    md_path = Path(args.report_md or out / "accuracy.md")
    json_path.write_text(json.dumps(metrics, indent=2, ensure_ascii=False))
    md_path.write_text(markdown)
    print(markdown)
    print(f"Reports: {json_path}, {md_path}")

    if metrics["overall"]["accuracy"] is None:
        print("Nothing to evaluate: no labelled fields.", file=sys.stderr)
        return 2
    verified = metrics["verified_only"]
    if args.require_verified and verified is None:
        print(f"--require-verified: {NO_VERIFIED}", file=sys.stderr)
        return 3
    if args.min_accuracy is None:
        return 0
    if verified is None:
        print(f"--min-accuracy gate skipped: {NO_VERIFIED}", file=sys.stderr)
        return 0
    accuracy = verified["accuracy"]
    if accuracy < args.min_accuracy:
        print(
            f"FAIL: verified accuracy {accuracy:.4f} < required "
            f"{args.min_accuracy:.4f}",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
