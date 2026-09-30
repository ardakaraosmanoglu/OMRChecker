import json
from datetime import date
from pathlib import Path

import pytest

from src.tests.benchmark.review_labels import (
    _check_out_is_private,
    _default_out,
    _overlay_names,
    _private_dir_of,
    diff_fields,
    draw_overlay,
    mark_verified,
    render_diff_markdown,
)


def test_diff_fields_finds_only_wrong_columns():
    labels = {"q1": "A", "q2": "", "q3": "BD", "q4": "C"}
    row = {"q1": "A", "q2": "E", "q3": "B", "q4": "C"}
    assert diff_fields(labels, row) == [
        {"field": "q2", "expected": "", "read": "E"},
        {"field": "q3", "expected": "BD", "read": "B"},
    ]
    # page the pipeline could not read: every labelled column is reported
    assert [d["read"] for d in diff_fields(labels, None)] == [None] * 4


def test_draw_overlay_colours():
    np = pytest.importorskip("numpy")
    pytest.importorskip("dotmap")
    from src.defaults import CONFIG_DEFAULTS
    from src.template import Template

    template = Template.from_dict(
        {
            "pageDimensions": [200, 100],
            "bubbleDimensions": [20, 20],
            "fieldBlocks": {
                "B": {
                    "fieldType": "QTYPE_MCQ4",
                    "origin": [10, 10],
                    "fieldLabels": ["q1..2"],
                    "bubblesGap": 30,
                    "labelsGap": 30,
                }
            },
        },
        CONFIG_DEFAULTS,
    )
    page = np.full((100, 200), 128, dtype=np.uint8)
    # q1: labelled A, pipeline read B (missed A, false B); q2: labelled blank, read C
    overlay = draw_overlay(
        page, template, {"q1": "A", "q2": ""}, {"q1": "B", "q2": "C"}
    )

    green, red, grey = (0, 170, 0), (0, 0, 230), (128, 128, 128)
    assert colour_of(overlay, 10, 10) == green  # labelled A (q1)
    assert colour_of(overlay, 6, 6) == red  # outer box: labelled but missed
    assert colour_of(overlay, 40, 10) == red  # B (q1) read, not labelled
    assert colour_of(overlay, 70, 40) == red  # C (q2) read, label says blank
    assert colour_of(overlay, 100, 10) == grey  # untouched bubble D (q1)
    # without a pipeline row only the labelled bubbles are drawn
    only_labels = draw_overlay(page, template, {"q1": "A", "q2": ""}, None)
    assert colour_of(only_labels, 10, 10) == green
    assert colour_of(only_labels, 6, 6) == grey


def colour_of(image, x, y):
    return tuple(int(c) for c in image[y, x])


def test_mark_verified(tmp_path):
    scan_file = tmp_path / "scan" / "ground_truth.json"
    private_file = tmp_path / "phone" / "private" / "ground_truth.json"
    for file in (scan_file, private_file):
        file.parent.mkdir(parents=True)
    entry = {"labeled_by": "visual-agent", "verified": False, "labels": {"q1": "A"}}
    scan_file.write_text(json.dumps({"a/s1.jpg": dict(entry)}, indent=2) + "\n")
    private_file.write_text(
        json.dumps({"m003.jpg": dict(entry), "m007.jpg": dict(entry)}, indent=1)
    )
    before = private_file.read_text()

    # unknown id -> nothing is written, not even for the ids that do exist
    with pytest.raises(SystemExit):
        mark_verified(tmp_path, ["m003", "m999"], "Ada")
    with pytest.raises(SystemExit):  # reviewer name is mandatory
        mark_verified(tmp_path, ["m003"], " ")
    assert private_file.read_text() == before

    marked = mark_verified(tmp_path, ["m003", "s1"], "Ada", today=date(2026, 5, 24))
    assert marked == ["m003.jpg", "a/s1.jpg"]
    verified = json.loads(private_file.read_text())
    assert verified["m003.jpg"] == {
        "labeled_by": "human",
        "verified": True,
        "verified_by": "Ada",
        "verified_at": "2026-05-24",
        "labels": {"q1": "A"},
    }
    assert verified["m007.jpg"]["verified"] is False  # untouched
    assert json.loads(scan_file.read_text())["a/s1.jpg"]["verified_by"] == "Ada"
    # file layout is preserved (indent / trailing newline)
    assert scan_file.read_text().startswith('{\n  "a/s1.jpg"')
    assert not private_file.read_text().endswith("\n")

    # the id printed by diff.md (path relative to the dataset) works too
    assert mark_verified(tmp_path, ["phone/private/m007.jpg"], "Ada") == ["m007.jpg"]
    assert json.loads(private_file.read_text())["m007.jpg"]["verified"] is True


def test_private_pages_only_go_to_private_folders(tmp_path):
    keys = ["tyt/private/m001.jpg", "scan/s.jpg"]
    _check_out_is_private(tmp_path / "tyt" / "private" / "review", tmp_path, keys)
    with pytest.raises(SystemExit):
        _check_out_is_private(tmp_path / "shared", tmp_path, keys)
    # public pages may go anywhere
    _check_out_is_private(tmp_path / "shared", tmp_path, ["scan/s.jpg"])
    # a page's images must land in ITS private folder, not in any private folder
    with pytest.raises(SystemExit):
        _check_out_is_private(
            tmp_path / "other" / "private", tmp_path, ["tyt/private/m001.jpg"]
        )


def test_overlay_names_do_not_collide():
    names = _overlay_names(["a/private/m1.jpg", "b/m2.jpg", "c/m2.jpg"])
    assert names["a/private/m1.jpg"] == "m1_review.jpg"
    assert names["b/m2.jpg"] == "b__m2_review.jpg"
    assert names["c/m2.jpg"] == "c__m2_review.jpg"


def test_diff_markdown():
    report = {
        "m001.jpg": {
            "status": "diff",
            "verified": False,
            "fields": 2,
            "image": "m001_review.jpg",
            "diff": [{"field": "q1", "expected": "", "read": "A"}],
        },
        "m002.jpg": {
            "status": "unread",
            "verified": False,
            "fields": 2,
            "image": None,
            "diff": [],
        },
    }
    markdown = render_diff_markdown(report)
    assert "| m001.jpg | diff | no | 1/2 | m001_review.jpg |" in markdown
    assert "| m002.jpg | unread | no | - | - |" in markdown
    assert "| q1 | - | A |" in markdown


def _private_dataset(tmp_path):
    private = tmp_path / "tyt" / "private"
    private.mkdir(parents=True)
    entry = {"expected_error": True, "labels": {"q1": ""}, "verified": False}
    (private / "ground_truth.json").write_text(json.dumps({"m001.jpg": entry}))
    return private


def test_mark_verified_takes_every_id_diff_md_prints(tmp_path):
    from src.tests.benchmark.measure_accuracy import load_ground_truth

    private = _private_dataset(tmp_path)
    scan = tmp_path / "scan"
    scan.mkdir()
    (scan / "ground_truth.json").write_text(
        json.dumps({"m001.jpg": {"labels": {"q1": "A"}}})  # same raw key, other folder
    )
    printed = set(load_ground_truth(tmp_path))
    assert printed == {"tyt/private/m001.jpg", "scan/m001.jpg"}
    # the raw key / name / stem are now ambiguous, the printed id is not
    with pytest.raises(SystemExit, match="matches 2"):
        mark_verified(tmp_path, ["m001.jpg"], "Ada")
    assert mark_verified(tmp_path, ["tyt/private/m001.jpg"], "Ada") == ["m001.jpg"]
    data = json.loads((private / "ground_truth.json").read_text())
    assert data["m001.jpg"]["verified_by"] == "Ada"
    assert (
        "verified"
        not in json.loads((scan / "ground_truth.json").read_text())["m001.jpg"]
    )


@pytest.mark.parametrize("fail", [False, True])
def test_review_keeps_pipeline_output_private_and_cleans_up(
    tmp_path, monkeypatch, fail
):
    pytest.importorskip("cv2")
    from src.tests.benchmark import review_labels as module

    private = _private_dataset(tmp_path)
    seen = []

    def fake_pipeline(dataset_dir, output_dir):
        output_dir = Path(output_dir)
        seen.append(output_dir)
        assert output_dir.parent == private
        (output_dir / "Results").mkdir()
        (output_dir / "Results" / "r.csv").write_text("phone\n0555\n")
        if fail:
            raise RuntimeError("boom")

    monkeypatch.setattr(module, "run_pipeline", fake_pipeline)
    monkeypatch.setattr(
        module, "load_predictions", lambda *a, **k: ({}, None, {"tyt/private/m001.jpg"})
    )
    if fail:
        with pytest.raises(RuntimeError):
            module.review(tmp_path, pages=["m001"])
    else:
        report, out = module.review(tmp_path, pages=["m001"])
        assert out == private / "review"
        assert report["tyt/private/m001.jpg"]["status"] == "rejected"
    assert len(seen) == 1
    assert [p.name for p in private.iterdir() if "omr_review_pipeline_" in p.name] == []


def test_two_private_folders_refuse_without_leaving_an_empty_out(tmp_path):
    from src.tests.benchmark import review_labels as module

    private = _private_dataset(tmp_path)
    (tmp_path / "ayt" / "private").mkdir(parents=True)
    out = private / "review"
    with pytest.raises(SystemExit, match="2 'private' folders"):
        module.review(tmp_path, out_dir=out, pages=["m001"])
    assert not out.exists()


def test_private_root_is_not_a_valid_output_and_two_folders_need_separate_runs(
    tmp_path,
):
    private = tmp_path / "tyt" / "private"
    with pytest.raises(SystemExit, match="below"):  # next to the photos
        _check_out_is_private(private, tmp_path, ["tyt/private/m001.jpg"])
    _check_out_is_private(private / "review", tmp_path, ["tyt/private/m001.jpg"])

    assert _default_out(tmp_path, ["tyt/private/a.jpg"]) == private / "review"
    with pytest.raises(SystemExit, match="2 'private' folders"):
        _default_out(tmp_path, ["tyt/private/a.jpg", "ayt/private/b.jpg"])


def test_private_input_root_keeps_review_output_inside_it(tmp_path):
    private = tmp_path / "x" / "private"
    keys = ["m001.jpg"]  # keys carry no 'private' part when -i is the folder itself

    assert _default_out(private, keys) == private / "review"
    leak = tmp_path / "leak"
    with pytest.raises(SystemExit, match="below"):
        _check_out_is_private(leak, private, keys)
    assert not leak.exists()
    _check_out_is_private(private / "review", private, keys)


def test_dot_input_from_inside_private_keeps_review_output_inside_it(
    tmp_path, monkeypatch
):
    private = tmp_path / "x" / "private"
    private.mkdir(parents=True)
    monkeypatch.chdir(private)
    for spelling in (".", "", "../private"):
        assert _default_out(spelling, ["m001.jpg"]) == private / "review"
    leak = tmp_path / "leak"
    with pytest.raises(SystemExit, match="below"):
        _check_out_is_private(leak, ".", ["m001.jpg"])
    assert not leak.exists()


def test_symlink_to_private_folder_keeps_review_output_inside_it(tmp_path):
    private = tmp_path / "x" / "private"
    private.mkdir(parents=True)
    link = tmp_path / "innocent"
    link.symlink_to(private, target_is_directory=True)
    assert _default_out(link, ["m001.jpg"]) == link / "review"
    with pytest.raises(SystemExit, match="below"):
        _check_out_is_private(tmp_path / "leak", link, ["m001.jpg"])
    assert not (tmp_path / "leak").exists()


def test_symlink_alias_inside_dataset_is_still_private(tmp_path):
    ds = tmp_path / "ds"
    private = ds / "tyt" / "private"
    private.mkdir(parents=True)
    (ds / "innocent").symlink_to(private, target_is_directory=True)
    key = "innocent/m001.jpg"
    assert _private_dir_of(ds, key) == ds / "innocent"
    assert _private_dir_of(ds, "tyt/private/sub/m.jpg") == private
    assert _private_dir_of(ds, "tyt/public/m.jpg") is None
    assert _default_out(ds, [key]) == ds / "innocent" / "review"
    with pytest.raises(SystemExit, match="below"):
        _check_out_is_private(tmp_path / "leak", ds, [key])
    assert not (tmp_path / "leak").exists()
