"""
Review sheet for hand-made ground-truth labels.

For every labelled page it re-aligns the photo with the template's preprocessors,
draws the expected (labelled) bubbles in green and the places where the pipeline
read something different in red, and writes diff.json / diff.md next to the images.
A person can then check a page in about a minute instead of reading 160 answers,
correct ground_truth.json where the label is wrong and confirm the page.

    # 1. build the review images (pipeline is run unless --pipeline-output is given)
    python3 -m src.tests.benchmark.review_labels -i samples/edge_cases
    python3 -m src.tests.benchmark.review_labels -i samples/edge_cases \
        --pages m001,m002 --pipeline-output /tmp/bench_base

    # 2. ONLY after a person looked at the pages (agents must never run this):
    python3 -m src.tests.benchmark.review_labels -i samples/edge_cases \
        --mark-verified m003,m007 --by "<reviewer name>"

Legend: green box = labelled as marked; green box + outer red box = labelled but the
pipeline missed it; red box = pipeline marked it, label says blank; red text
"expected>read" next to a field whose value differs ("-" = blank).

Pages under a folder called "private" contain real student data: their images may
only be written below a "private" folder (git-ignored), never to a shared path.
"""

import argparse
import json
import os
import shutil
import sys
import tempfile
from collections import Counter
from contextlib import ExitStack
from datetime import date
from pathlib import Path
from unittest.mock import patch

from src.tests.benchmark.measure_accuracy import (
    DEFAULT_DATASET_DIR,
    GROUND_TRUTH_FILENAME,
    PRIVATE_DIR,
    is_private_root,
    is_verified,
    load_ground_truth,
    load_predictions,
    run_pipeline,
    single_private_dir,
    strictly_inside,
)

GREEN, RED = (0, 170, 0), (0, 0, 230)
IMAGE_SUFFIX = "_review.jpg"


# ---------------------------------------------------------------- diff
def diff_fields(labels, row):
    """[{field, expected, read}] for every labelled column the pipeline got wrong.
    row=None (page not read) makes every column a diff with read=None."""
    return [
        {"field": column, "expected": expected, "read": None if row is None else got}
        for column, expected in labels.items()
        for got in [None if row is None else row.get(column)]
        if got != expected
    ]


def label_values(template, column, value):
    """
    {template field label: value} for one output column. Custom columns (e.g.
    PhoneNumber = phone1..10) are concatenated by the pipeline, so they can only be
    split again when there is one character per label (or the value is empty).
    Returns None if the value cannot be aligned.
    """
    if value is None:
        return None
    parts = template.custom_labels.get(column)
    if parts is None:
        return {column: value}
    if len(value) == len(parts):
        return dict(zip(parts, value))
    return {part: "" for part in parts} if value == "" else None


def _per_label(template, columns):
    merged = {}
    for column, value in columns.items():
        merged.update(label_values(template, column, value) or {})
    return merged


def draw_overlay(image, template, labels, row):
    """Return a BGR copy of the aligned page with the review boxes drawn on it."""
    import cv2  # lazy: metric code must import without opencv

    page = cv2.resize(image, tuple(template.page_dimensions))
    if page.ndim == 2:
        page = cv2.cvtColor(page, cv2.COLOR_GRAY2BGR)
    expected = _per_label(template, labels)
    read = None if row is None else _per_label(template, row)

    for block in template.field_blocks:
        width, height = block.bubble_dimensions
        for bubbles in block.traverse_bubbles:
            label = bubbles[0].field_label
            exp = expected.get(label)
            got = None if read is None else read.get(label)
            for bubble in bubbles:
                # ponytail: substring match; fine for single-character bubble values
                is_exp = bool(exp) and bubble.field_value in exp
                is_got = bool(got) and bubble.field_value in got
                top_left = (bubble.x, bubble.y)
                bottom_right = (bubble.x + width, bubble.y + height)
                if is_exp:
                    cv2.rectangle(page, top_left, bottom_right, GREEN, 2)
                    if got is not None and not is_got:  # labelled, pipeline missed it
                        cv2.rectangle(
                            page,
                            (bubble.x - 4, bubble.y - 4),
                            (bubble.x + width + 4, bubble.y + height + 4),
                            RED,
                            1,
                        )
                elif is_got and exp is not None:  # pipeline mark, label says blank
                    cv2.rectangle(page, top_left, bottom_right, RED, 2)
            if exp is not None and got is not None and exp != got:
                last = bubbles[-1]
                cv2.putText(
                    page,
                    f"{exp or '-'}>{got or '-'}",
                    (last.x + width + 3, last.y + height - 3),
                    cv2.FONT_HERSHEY_SIMPLEX,
                    0.4,
                    RED,
                    1,
                    cv2.LINE_AA,
                )
    return page


# ---------------------------------------------------------------- template lookup
def _resolve_template(dataset_dir, image_path):
    """Nearest template.json / config.json the same way src/entry.py inherits them."""
    from src.constants.common import CONFIG_FILENAME, TEMPLATE_FILENAME
    from src.defaults import CONFIG_DEFAULTS
    from src.template import Template
    from src.utils.parsing import open_config_with_defaults

    dataset_dir = Path(dataset_dir)
    relative = image_path.parent.relative_to(dataset_dir)
    config, template = CONFIG_DEFAULTS, None
    current = dataset_dir
    for part in (None, *relative.parts):
        current = current if part is None else current / part
        if (current / CONFIG_FILENAME).exists():
            config = open_config_with_defaults(current / CONFIG_FILENAME)
        if (current / TEMPLATE_FILENAME).exists():
            template = Template(current / TEMPLATE_FILENAME, config)
    if template is None:
        raise SystemExit(f"No {TEMPLATE_FILENAME} found for {image_path}")
    return template


def _align(template, image_path):
    import cv2

    gray = cv2.imread(str(image_path), cv2.IMREAD_GRAYSCALE)
    if gray is None:
        return None
    with ExitStack() as stack:  # some configs open GUI windows; never block on them
        for target in (
            "src.utils.interaction.InteractionUtils.show",
            "matplotlib.pyplot.show",
            "cv2.destroyAllWindows",
        ):
            stack.enter_context(patch(target))
        stack.enter_context(patch("cv2.waitKey", return_value=ord("q")))
        return template.image_instance_ops.apply_preprocessors(
            image_path, gray, template
        )


# ---------------------------------------------------------------- review run
def _private_dir_of(dataset_dir, key):
    """The 'private' folder that holds this page, None for a public page."""
    # abspath so "-i ." from inside private/ still has its name; never resolve()
    root = Path(os.path.abspath(dataset_dir))
    if is_private_root(root):  # -i <private> (or a symlink to it): the folder itself
        return root
    parts = Path(key).parent.parts
    for depth in range(1, len(parts) + 1):  # outermost first; aliases count too
        folder = Path(dataset_dir, *parts[:depth])
        if is_private_root(folder):
            return folder
    return None


def _default_out(dataset_dir, keys):
    folders = {_private_dir_of(dataset_dir, key) for key in keys} - {None}
    if len(folders) > 1:
        raise SystemExit(
            f"--pages span {len(folders)} '{PRIVATE_DIR}' folders: review one "
            "folder's pages per run, or pass --out for a single one."
        )
    if folders:
        return folders.pop() / "review"
    return Path(tempfile.mkdtemp("_review"))


def _check_out_is_private(out, dataset_dir, keys):
    """Every private page's image must land inside its own private folder."""
    for key in keys:
        folder = _private_dir_of(dataset_dir, key)
        if folder and not strictly_inside(out, folder):
            raise SystemExit(
                f"Refusing to write review images of '{key}' to {out}: "
                f"the output folder must be below {folder}."
            )


def _overlay_names(keys):
    """<stem>_review.jpg; the whole path is used when two pages share a stem."""
    stems = Counter(Path(key).stem for key in keys)
    return {
        key: (
            Path(key).stem
            if stems[Path(key).stem] == 1
            else Path(key).with_suffix("").as_posix().replace("/", "__")
        )
        + IMAGE_SUFFIX
        for key in keys
    }


def select_pages(ground_truth, pages):
    if not pages:
        return sorted(ground_truth)
    selected = []
    for wanted in pages:
        hits = [k for k in ground_truth if wanted in (k, Path(k).name, Path(k).stem)]
        if len(hits) != 1:
            raise SystemExit(f"--pages '{wanted}' matches {len(hits)} labelled pages")
        selected.append(hits[0])
    return sorted(selected)


def _page_status(entry, row, key, error_pages):
    if entry.get("expected_error"):
        return "rejected" if row is None or key in error_pages else "falsely_accepted"
    if row is None:
        return "unread"
    return "ok"


def review(dataset_dir, out_dir=None, pages=None, pipeline_output=None):
    import cv2

    dataset_dir = Path(dataset_dir)
    ground_truth = load_ground_truth(dataset_dir)
    keys = select_pages(ground_truth, pages)
    out = Path(out_dir) if out_dir else _default_out(dataset_dir, keys)
    _check_out_is_private(out, dataset_dir, keys)

    # The pipeline processes the whole dataset whatever --pages says, and writes
    # CheckedOMRs/ + Results/*.csv (phone numbers): keep that inside a private
    # folder and delete it right after reading the predictions.
    # single_private_dir may refuse, so it runs before out.mkdir (no empty folder)
    private = single_private_dir(dataset_dir) if pipeline_output is None else None
    out.mkdir(parents=True, exist_ok=True)
    temp_output = None
    if pipeline_output is None:
        temp_output = tempfile.mkdtemp(prefix="omr_review_pipeline_", dir=private)
        pipeline_output = temp_output
    try:
        if temp_output:
            run_pipeline(dataset_dir, temp_output)
        predictions, _, error_pages = load_predictions(
            pipeline_output, dataset_dir, ground_truth.keys()
        )
    finally:
        if temp_output:
            shutil.rmtree(temp_output, ignore_errors=True)

    names = _overlay_names(keys)
    report = {}
    for key in keys:
        entry, row = ground_truth[key], predictions.get(key)
        status = _page_status(entry, row, key, error_pages)
        record = {
            "status": status,
            "verified": is_verified(entry),
            "device": entry.get("device"),
            "fields": len(entry["labels"]),
            "diff": [],
            "image": None,
        }
        if status == "ok":
            record["diff"] = diff_fields(entry["labels"], row)
            if record["diff"]:
                record["status"] = "diff"
        if not entry.get("expected_error"):
            image_path = dataset_dir / key
            template = _resolve_template(dataset_dir, image_path)
            aligned = _align(template, image_path)
            if aligned is None:
                if record["status"] in ("ok", "diff"):
                    record["status"] = "unaligned"
            else:
                name = names[key]
                overlay = draw_overlay(aligned, template, entry["labels"], row)
                cv2.imwrite(str(out / name), overlay, [cv2.IMWRITE_JPEG_QUALITY, 85])
                record["image"] = name
        report[key] = record

    (out / "diff.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    )
    (out / "diff.md").write_text(render_diff_markdown(report))
    return report, out


def render_diff_markdown(report):
    lines = ["# Label review", ""]
    lines += [
        "| page | status | verified | wrong fields | image |",
        "|---|---|---|---|---|",
    ]
    for key, rec in report.items():
        scored = rec["status"] in ("ok", "diff")
        wrong = f"{len(rec['diff'])}/{rec['fields']}" if scored else "-"
        lines.append(
            f"| {key} | {rec['status']} | {'yes' if rec['verified'] else 'no'} "
            f"| {wrong} | {rec['image'] or '-'} |"
        )
    for key, rec in report.items():
        if not rec["diff"]:
            continue
        lines += ["", f"## {key}", "", "| field | expected | read |", "|---|---|---|"]
        lines += [
            f"| {d['field']} | {d['expected'] or '-'} | "
            f"{'(not read)' if d['read'] is None else d['read'] or '-'} |"
            for d in rec["diff"]
        ]
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- verification
def mark_verified(dataset_dir, ids, by, today=None):
    """
    Confirm pages after a human checked them: labeled_by=human, verified=true,
    verified_by, verified_at. Every id must match exactly one labelled page
    (image path, path relative to the dataset as printed in diff.md, file name or
    stem); nothing is written otherwise.
    """
    by = (by or "").strip()
    if not by:
        raise SystemExit("--mark-verified needs --by <reviewer name>")
    dataset_dir = Path(dataset_dir)
    files = {
        file: json.loads(file.read_text(encoding="utf-8"))
        for file in sorted(dataset_dir.rglob(GROUND_TRUTH_FILENAME))
    }
    targets = []
    for wanted in ids:
        hits = [
            (file, key)
            for file, content in files.items()
            for key in content
            if wanted
            in (
                key,
                (file.parent.relative_to(dataset_dir) / key).as_posix(),  # diff.md id
                Path(key).name,
                Path(key).stem,
            )
        ]
        if len(hits) != 1:
            raise SystemExit(f"--mark-verified '{wanted}' matches {len(hits)} pages")
        targets.append(hits[0])

    stamp = (today or date.today()).isoformat()
    for file, key in targets:
        files[file][key].update(
            labeled_by="human", verified=True, verified_by=by, verified_at=stamp
        )
    for file in {file for file, _ in targets}:
        text = file.read_text(encoding="utf-8")
        indent = 2 if text.startswith('{\n  "') else 1
        file.write_text(
            json.dumps(files[file], indent=indent, ensure_ascii=False)
            + ("\n" if text.endswith("\n") else ""),
            encoding="utf-8",
        )
    return [key for _, key in targets]


# ---------------------------------------------------------------- cli
def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "-i", "--inputDir", dest="dataset_dir", default=DEFAULT_DATASET_DIR
    )
    parser.add_argument("--pages", help="comma separated ids (m001) or image paths")
    parser.add_argument(
        "--pipeline-output",
        help="existing pipeline output dir (e.g. from measure_accuracy); "
        "default: run the pipeline",
    )
    parser.add_argument(
        "--out",
        help="review output dir; default: <private folder>/review for private pages, "
        "a temp dir otherwise",
    )
    parser.add_argument(
        "--mark-verified",
        help="comma separated page ids a PERSON has checked; needs --by. "
        "Agents must not use this flag.",
    )
    parser.add_argument("--by", help="name of the human reviewer")
    return parser.parse_args(argv)


def _split(value):
    return [item.strip() for item in (value or "").split(",") if item.strip()]


def main(argv=None):
    args = parse_args(argv)
    if args.mark_verified:
        marked = mark_verified(args.dataset_dir, _split(args.mark_verified), args.by)
        print(f"Marked verified by {args.by}: {', '.join(marked)}")
        return 0
    report, out = review(
        args.dataset_dir, args.out, _split(args.pages), args.pipeline_output
    )
    wrong = [k for k, rec in report.items() if rec["status"] not in ("ok", "rejected")]
    print(f"{len(report)} pages reviewed, {len(wrong)} need a look. Output: {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
