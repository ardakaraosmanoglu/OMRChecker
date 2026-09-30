import csv
import json
import os
from pathlib import Path

import pytest

from src.tests.benchmark.measure_accuracy import (
    DEFAULT_DATASET_DIR,
    GROUND_TRUTH_FILENAME,
    compute_metrics,
    load_predictions,
    main,
    measure,
    render_markdown,
)

GROUND_TRUTH = {
    "phone_a/1.jpg": {
        "device": "phone_a",
        "input_type": "mobile",
        "verified": True,
        "labeled_by": "human",
        "labels": {"q1": "A", "q2": "", "q3": "C", "q4": "D"},
    },
    "phone_b/2.jpg": {
        "device": "phone_b",
        "input_type": "mobile",
        "verified": False,
        "labels": {"q1": "B", "q2": "E", "q3": "", "q4": "A"},
    },
    "scan/3.jpg": {
        "device": "scanner",
        "input_type": "scan",
        "verified": False,
        "labels": {"q1": "A", "q2": "B", "q3": "C", "q4": "D"},
    },
}

PREDICTIONS = {
    # perfect page
    "phone_a/1.jpg": {"q1": "A", "q2": "", "q3": "C", "q4": "D"},
    # q1 right, q2 missed, q3 false mark, q4 multi-marked
    "phone_b/2.jpg": {"q1": "B", "q2": "", "q3": "A", "q4": "AB"},
    # "scan/3.jpg" missing -> unread, every field counted wrong
}


def test_compute_metrics_synthetic():
    metrics = compute_metrics(GROUND_TRUTH, PREDICTIONS, {"phone_b/2.jpg"}, set())

    overall = metrics["overall"]
    assert overall["fields"] == 12
    assert overall["correct"] == 5  # 4 from page 1, q1 from page 2
    assert overall["accuracy"] == pytest.approx(5 / 12, abs=1e-4)
    assert overall["pages"] == 3
    assert overall["exact_match_pages"] == 1
    assert overall["overmarked_fields"] == 1  # "AB" for expected "A"

    # marked: expected non-blank = 10 cells, tp = 3 (p1) + q1 (p2) = 4
    assert overall["marked"]["tp"] == 4
    assert overall["marked"]["fn"] == 6
    # predicted non-blank: p1 3, p2 q1/q3/q4 = 3 -> 6 predictions, 4 correct
    assert overall["marked"]["fp"] == 2
    assert overall["marked"]["precision"] == pytest.approx(4 / 6, abs=1e-4)
    assert overall["marked"]["recall"] == pytest.approx(4 / 10, abs=1e-4)
    # blanks: expected blank p1.q2, p2.q3 -> only p1.q2 right
    assert overall["blank"]["tp"] == 1
    assert overall["blank"]["fn"] == 1

    assert metrics["unread_images"] == ["scan/3.jpg"]
    assert metrics["multi_marked_pages"] == ["phone_b/2.jpg"]
    assert metrics["by_device"]["phone_a"]["accuracy"] == 1.0
    assert metrics["by_device"]["scanner"]["accuracy"] == 0.0
    assert metrics["by_input_type"]["mobile"]["fields"] == 8
    assert metrics["by_verified"]["verified"]["accuracy"] == 1.0
    assert metrics["by_verified"]["unverified"]["pages"] == 2
    assert metrics["by_label"]["q1"]["accuracy"] == pytest.approx(2 / 3, abs=1e-4)
    # no confidence column -> skipped, not an error
    assert metrics["low_confidence"] is None
    assert "n/a" in render_markdown(metrics)

    # processed accuracy ignores the unread scan page (4 fields), end-to-end keeps it
    assert overall["processed_pages"] == 2
    assert overall["processed_fields"] == 8
    assert overall["processed_accuracy"] == pytest.approx(5 / 8, abs=1e-4)
    assert metrics["rejection"]["expected_error_pages"] == 0

    # headline: verified-only next to all
    assert metrics["verified_only"]["pages"] == 1
    assert metrics["verified_only"]["accuracy"] == 1.0
    markdown = render_markdown(metrics)
    assert "| verified-only | 1 |" in markdown
    assert "| all (incl. unverified) | 3 |" in markdown


def test_expected_error_pages():
    ground_truth = {
        "black.jpg": {"expected_error": True, "labels": {}, "input_type": "mobile"},
        "photo.jpg": {"expected_error": True, "labels": {}, "input_type": "mobile"},
        "sheet.jpg": {"labels": {"q1": "A"}, "input_type": "mobile"},
    }
    predictions = {"photo.jpg": {"q1": "B"}, "sheet.jpg": {"q1": "A"}}
    metrics = compute_metrics(ground_truth, predictions, error_pages={"black.jpg"})

    assert metrics["overall"]["pages"] == 1  # only the real sheet is scored
    assert metrics["overall"]["accuracy"] == 1.0
    assert metrics["rejection"] == {
        "expected_error_pages": 2,
        "correctly_rejected": 1,
        "falsely_accepted": ["photo.jpg"],
    }
    assert "correctly rejected: 1/2" in render_markdown(metrics)


def test_low_confidence_rate():
    predictions = {
        "phone_a/1.jpg": {"q1": "A", "q1_confidence": "0.9"},
        "phone_b/2.jpg": {"q1": "B", "q1_confidence": "0.2"},
    }
    metrics = compute_metrics(GROUND_TRUTH, predictions)
    assert metrics["low_confidence"]["cells"] == 2
    assert metrics["low_confidence"]["rate"] == 0.5


def _write_outputs(output_dir, dataset_dir, rows, name="Results_05AM.csv"):
    results_dir = Path(output_dir, "Results")
    results_dir.mkdir(parents=True)
    with open(results_dir / name, "w", newline="") as f:
        writer = csv.writer(f, quoting=csv.QUOTE_NONNUMERIC)
        writer.writerow(["file_id", "input_path", "output_path", "score", "q1", "q2"])
        for image, (q1, q2) in rows.items():
            writer.writerow(
                [Path(image).name, str(dataset_dir / image), "x", "0", q1, q2]
            )


def test_load_predictions_and_cli_gate(tmp_path, capsys):
    dataset_dir = tmp_path / "dataset"
    ground_truth = {
        "dev/1.jpg": {
            "device": "dev",
            "input_type": "mobile",
            "verified": True,
            "labeled_by": "human",
            "labels": {"q1": "A", "q2": ""},
        }
    }
    dataset_dir.mkdir()
    (dataset_dir / GROUND_TRUTH_FILENAME).write_text(json.dumps(ground_truth))
    output_dir = tmp_path / "out"
    _write_outputs(output_dir, dataset_dir, {"dev/1.jpg": ("A", "B")})

    predictions, _, _ = load_predictions(output_dir, dataset_dir)
    assert predictions == {"dev/1.jpg": {"q1": "A", "q2": "B"}}

    metrics = measure(dataset_dir, output_dir, skip_run=True)
    assert metrics["overall"]["accuracy"] == 0.5

    base = ["-i", str(dataset_dir), "-o", str(output_dir), "--skip-run"]
    assert main(base) == 0
    assert main(base + ["--min-accuracy", "0.98"]) == 1
    assert main(base + ["--min-accuracy", "0.5"]) == 0
    assert (output_dir / "accuracy.json").exists()
    assert "OMR accuracy benchmark" in capsys.readouterr().out


def test_verified_gate(tmp_path, capsys):
    """--min-accuracy only looks at human-verified labels; none -> n/a, exit 0."""
    dataset_dir = tmp_path / "dataset"
    dataset_dir.mkdir()
    entry = {"input_type": "mobile", "labels": {"q1": "A", "q2": ""}}
    ground_truth = {
        "dev/1.jpg": {**entry, "labeled_by": "visual-agent", "verified": False},
        # a flag without a human behind it does not count
        "dev/2.jpg": {**entry, "labeled_by": "visual-agent", "verified": True},
    }
    path = dataset_dir / GROUND_TRUTH_FILENAME
    path.write_text(json.dumps(ground_truth))
    output_dir = tmp_path / "out"
    _write_outputs(output_dir, dataset_dir, {"dev/1.jpg": ("B", "B")})

    base = ["-i", str(dataset_dir), "-o", str(output_dir), "--skip-run"]
    assert main(base + ["--min-accuracy", "0.98"]) == 0  # all wrong, but unverified
    captured = capsys.readouterr()
    assert "no human-verified labels" in captured.out
    assert "gate skipped" in captured.err

    ground_truth["dev/1.jpg"].update(labeled_by="human", verified=True)
    path.write_text(json.dumps(ground_truth))
    assert main(base + ["--min-accuracy", "0.98"]) == 1
    assert "verified accuracy" in capsys.readouterr().err


def test_dataset_run():
    """Runs the real pipeline on the labelled set; opt in with OMR_BENCH_RUN=1."""
    if not os.environ.get("OMR_BENCH_RUN"):
        pytest.skip("set OMR_BENCH_RUN=1 to run the labelled benchmark")
    if not any(Path(DEFAULT_DATASET_DIR).rglob(GROUND_TRUTH_FILENAME)):
        pytest.skip(f"{DEFAULT_DATASET_DIR} has no {GROUND_TRUTH_FILENAME} yet")
    pytest.importorskip("dotmap")
    # Raise OMR_BENCH_MIN_ACCURACY (e.g. 0.98) to make this a hard gate
    min_accuracy = float(os.environ.get("OMR_BENCH_MIN_ACCURACY", "0"))
    metrics = measure(DEFAULT_DATASET_DIR)
    assert metrics["overall"]["fields"] > 0
    assert metrics["overall"]["accuracy"] >= min_accuracy
