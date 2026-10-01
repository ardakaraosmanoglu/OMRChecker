import csv
import json
import os
import shutil
import subprocess
from pathlib import Path

import pytest

from src.tests.benchmark.measure_accuracy import (
    DEFAULT_DATASET_DIR,
    GROUND_TRUTH_FILENAME,
    classify_error,
    compute_metrics,
    compute_review_stats,
    load_ground_truth,
    load_predictions,
    main,
    measure,
    private_dirs,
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


def test_require_verified_and_key_guard(tmp_path, capsys):
    """--require-verified turns the silent green of --min-accuracy into exit 3."""
    dataset_dir = tmp_path / "dataset"
    dataset_dir.mkdir()
    entry = {"input_type": "mobile", "labels": {"q1": "A"}, "verified": False}
    path = dataset_dir / GROUND_TRUTH_FILENAME
    path.write_text(json.dumps({"dev/1.jpg": entry}))
    output_dir = tmp_path / "out"
    _write_outputs(output_dir, dataset_dir, {"dev/1.jpg": ("A", "A")})

    base = ["-i", str(dataset_dir), "-o", str(output_dir), "--skip-run"]
    assert main(base + ["--min-accuracy", "0.98", "--require-verified"]) == 3
    assert "--require-verified" in capsys.readouterr().err

    # a ground-truth key must not leave the dataset folder
    path.write_text(json.dumps({"../../etc/passwd": entry}))
    with pytest.raises(ValueError, match="outside"):
        load_ground_truth(dataset_dir)


def test_private_dataset_needs_private_output(tmp_path):
    """The pipeline output of a dataset with 'private' pages must stay in there."""
    private = tmp_path / "dataset" / "tyt" / "private"
    private.mkdir(parents=True)
    (tmp_path / "dataset" / GROUND_TRUTH_FILENAME).write_text("{}")
    for output in (None, tmp_path / "shared"):
        with pytest.raises(SystemExit, match="private"):
            measure(tmp_path / "dataset", output)


def test_dataset_run(tmp_path):
    """Runs the real pipeline on the labelled set; opt in with OMR_BENCH_RUN=1."""
    if not os.environ.get("OMR_BENCH_RUN"):
        pytest.skip("set OMR_BENCH_RUN=1 to run the labelled benchmark")
    if not any(Path(DEFAULT_DATASET_DIR).rglob(GROUND_TRUTH_FILENAME)):
        pytest.skip(f"{DEFAULT_DATASET_DIR} has no {GROUND_TRUTH_FILENAME} yet")
    pytest.importorskip("dotmap")
    # Raise OMR_BENCH_MIN_ACCURACY (e.g. 0.98) to make this a hard gate
    min_accuracy = float(os.environ.get("OMR_BENCH_MIN_ACCURACY", "0"))
    # a dataset with private pages needs an output folder inside its private folder
    private = private_dirs(DEFAULT_DATASET_DIR)
    output_dir = tmp_path / "out" if not private else private[0] / "pytest_out"
    try:
        metrics = measure(DEFAULT_DATASET_DIR, output_dir)
    finally:  # the pipeline would read leftover images as sheets on the next run
        if private:
            shutil.rmtree(output_dir, ignore_errors=True)
    assert metrics["overall"]["fields"] > 0
    if min_accuracy:  # same definition as the CLI gate: human-verified labels only
        assert metrics["verified_only"] is not None, "no human-verified labels"
        assert metrics["verified_only"]["accuracy"] >= min_accuracy


def test_require_verified_passes_with_human_label(tmp_path, capsys):
    """exit 3 only when nothing is human-verified; also without --min-accuracy."""
    dataset_dir = tmp_path / "dataset"
    dataset_dir.mkdir()
    entry = {"input_type": "mobile", "labels": {"q1": "A"}, "verified": False}
    path = dataset_dir / GROUND_TRUTH_FILENAME
    path.write_text(json.dumps({"dev/1.jpg": entry}))
    output_dir = tmp_path / "out"
    _write_outputs(output_dir, dataset_dir, {"dev/1.jpg": ("A", "A")})

    base = ["-i", str(dataset_dir), "-o", str(output_dir), "--skip-run"]
    assert main(base + ["--require-verified"]) == 3
    assert main(base + ["--min-accuracy", "0.5"]) == 0  # flag is opt-in

    entry.update(labeled_by="human", verified=True)
    path.write_text(json.dumps({"dev/1.jpg": entry}))
    assert main(base + ["--require-verified", "--min-accuracy", "0.98"]) == 0
    capsys.readouterr()


def test_private_output_rules(tmp_path, monkeypatch):
    """Output inside private/ is accepted, --skip-run and public sets are free."""
    from src.tests.benchmark import measure_accuracy as module

    calls = []
    monkeypatch.setattr(module, "run_pipeline", lambda d, o: calls.append(o))
    dataset_dir = tmp_path / "dataset"
    private = dataset_dir / "tyt" / "private"
    private.mkdir(parents=True)
    (dataset_dir / GROUND_TRUTH_FILENAME).write_text(
        json.dumps({"a.jpg": {"input_type": "scan", "labels": {"q1": "A"}}})
    )

    with pytest.raises(SystemExit, match="private"):  # sibling dir named like it
        measure(dataset_dir, tmp_path / "private")
    with pytest.raises(SystemExit, match="private"):  # prefix trick, not a child
        measure(dataset_dir, private.parent / "private_out")
    with pytest.raises(SystemExit, match="private"):  # .. escape
        measure(dataset_dir, private / ".." / "out")
    assert calls == []

    out = private / "out"
    measure(dataset_dir, out)
    assert calls == [out]
    measure(dataset_dir, tmp_path / "shared", skip_run=True)  # reads only

    # no private pages: any output folder, including the default temp one
    public = tmp_path / "public"
    public.mkdir()
    (public / GROUND_TRUTH_FILENAME).write_text(
        json.dumps({"a.jpg": {"input_type": "scan", "labels": {"q1": "A"}}})
    )
    measure(public, tmp_path / "anywhere")
    assert len(calls) == 2


def test_private_root_and_second_private_folder_are_refused(tmp_path, monkeypatch):
    from src.tests.benchmark import measure_accuracy as module

    calls = []
    monkeypatch.setattr(module, "run_pipeline", lambda d, o: calls.append(o))
    dataset_dir = tmp_path / "dataset"
    private = dataset_dir / "tyt" / "private"
    private.mkdir(parents=True)
    (dataset_dir / GROUND_TRUTH_FILENAME).write_text(
        json.dumps({"a.jpg": {"input_type": "scan", "labels": {"q1": "A"}}})
    )

    with pytest.raises(SystemExit, match="below"):  # the folder itself
        measure(dataset_dir, private)
    assert calls == []

    (dataset_dir / "ayt" / "private").mkdir(parents=True)
    with pytest.raises(SystemExit, match="2 'private' folders"):
        measure(dataset_dir, private / "out")
    measure(dataset_dir, tmp_path / "shared", skip_run=True)  # reads only
    assert calls == []


def test_private_dirs_sees_the_root_when_input_is_the_private_folder(tmp_path):
    """-i <dataset>/private: rglob skips the root, so the guards used to go silent."""
    from src.tests.benchmark.measure_accuracy import single_private_dir

    private = tmp_path / "tyt" / "private"
    (private / "out").mkdir(parents=True)
    assert private_dirs(private) == [private]
    assert single_private_dir(private) == private
    assert private_dirs(tmp_path) == [private]  # dataset above: unchanged
    assert private_dirs(tmp_path / "tyt") == [private]
    (tmp_path / "scan").mkdir()
    assert private_dirs(tmp_path / "scan") == []  # only the bare name counts


def test_dot_input_from_inside_private_is_still_private(tmp_path, monkeypatch):
    """cd private && -i . has no usable name: the guards must not go silent."""
    from src.tests.benchmark import measure_accuracy as module

    calls = []
    monkeypatch.setattr(module, "run_pipeline", lambda d, o: calls.append(o))
    private = tmp_path / "tyt" / "private"
    private.mkdir(parents=True)
    (private / GROUND_TRUTH_FILENAME).write_text(
        json.dumps({"m001.jpg": {"input_type": "mobile", "labels": {"q1": "A"}}})
    )
    monkeypatch.chdir(private)

    for spelling in (".", "", "../private", "out/.."):
        assert module.single_private_dir(spelling) == private
    leak = tmp_path / "leak"
    with pytest.raises(SystemExit, match="private"):
        measure(".", leak)
    with pytest.raises(SystemExit, match="private"):
        measure(".")  # no -o: used to fall back to a world-readable mkdtemp
    assert calls == [] and not leak.exists()
    measure(".", private / "out")
    assert calls == [private / "out"]


def test_symlink_to_private_folder_is_still_private(tmp_path):
    from src.tests.benchmark import measure_accuracy as module

    private = tmp_path / "tyt" / "private"
    private.mkdir(parents=True)
    link = tmp_path / "innocent"
    link.symlink_to(private, target_is_directory=True)
    assert module.private_dirs(link) == [link]
    assert module.single_private_dir(link) == link


def test_every_private_folder_is_git_ignored():
    root = Path(__file__).resolve().parents[2]
    probe = "samples/edge_cases/not_yet_created/private/out/Results/x.csv"
    try:
        result = subprocess.run(
            ["git", "check-ignore", "-q", probe], cwd=root, capture_output=True
        )
    except FileNotFoundError:
        pytest.skip("git not installed")
    if result.returncode == 128:
        pytest.skip("not a git checkout")
    assert result.returncode == 0, "samples/edge_cases/.gitignore must ignore private/"


def test_review_stats_split_queue_and_silent_errors():
    ground_truth = {
        "p1.jpg": {
            "labels": {"q1": "A", "q2": "B", "q3": "", "q4": "C", "Phone": "12"}
        },
        "gone.jpg": {"labels": {"q1": "A"}},  # unread: not counted
    }
    predictions = {
        "p1.jpg": {"q1": "A", "q2": "", "q3": "AB", "q4": "D", "Phone": "13"}
    }
    queue = {"p1.jpg": {"q3": "multi_marked", "q4": "ambiguous"}}

    review = compute_review_stats(
        ground_truth, predictions, queue, {"p1.jpg": {"Phone"}}
    )

    assert (review["fields"], review["queued_fields"]) == (5, 2)
    assert review["review_rate"] == 0.4
    # outside the queue: q1 ok, q2 missed (silent), Phone wrong -> 1 of 3
    assert review["auto"] == {"fields": 3, "correct": 1, "accuracy": 0.3333}
    assert (review["errors_queued"], review["errors_silent"]) == (2, 2)
    assert review["error_classes"]["missed_mark"] == {
        "total": 1,
        "queued": 0,
        "silent": 1,
    }
    assert review["error_classes"]["false_multi"]["queued"] == 1
    assert review["error_classes"]["id_field"]["silent"] == 1
    assert review["queue_statuses"] == {"ambiguous": 1, "multi_marked": 1}
    assert review["questions"]["fields"] == 4
    assert list(review["pages"]) == ["p1.jpg"]


def test_classify_error():
    assert classify_error("A", "") == "missed_mark"
    assert classify_error("", "A") == "false_mark"
    assert classify_error("A", "AB") == "multi_incl_truth"
    assert classify_error("A", "BC") == "multi_wrong"
    assert classify_error("A", "B") == "wrong_choice"


def test_review_stats_concatenated_labels_are_per_page():
    # same label q6: two strips on the scan template, one strip on the mobile one
    ground_truth = {
        "scan/a.jpg": {"labels": {"q6": "12"}},
        "mobile/b.jpg": {"labels": {"q6": "A"}},
    }
    predictions = {"scan/a.jpg": {"q6": "13"}, "mobile/b.jpg": {"q6": "B"}}

    review = compute_review_stats(
        ground_truth, predictions, {}, {"scan/a.jpg": {"q6"}, "mobile/b.jpg": set()}
    )

    assert review["error_classes"]["id_field"]["total"] == 1
    assert review["error_classes"]["wrong_choice"]["total"] == 1


def test_adapter_mode_report_and_guards(tmp_path, monkeypatch, capsys):
    dataset = tmp_path / "set"
    dataset.mkdir()
    (dataset / "a.jpg").write_bytes(b"x")
    (dataset / GROUND_TRUTH_FILENAME).write_text(
        json.dumps({"a.jpg": {"labels": {"q1": "A", "q2": "B"}}})
    )
    monkeypatch.setattr(
        "src.tests.benchmark.measure_accuracy.run_adapter",
        lambda *_: (
            {"a.jpg": {"q1": "A", "q2": "C"}},
            set(),
            set(),
            {"a.jpg": {"q2": "ambiguous"}},
            {},
        ),
    )
    out = tmp_path / "out"
    assert main(["-i", str(dataset), "--adapter", "-o", str(out)]) == 0
    report = json.loads((out / "accuracy.json").read_text())
    assert report["review"]["auto"]["accuracy"] == 1.0
    assert report["review"]["errors_queued"] == 1
    assert "Review queue" in capsys.readouterr().out

    with pytest.raises(SystemExit):
        measure(dataset, tmp_path / "o2", skip_run=True, adapter=True)
