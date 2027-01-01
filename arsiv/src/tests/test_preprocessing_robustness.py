"""Tests for the robustness fallbacks of CropPage, CropOnMarkers and
FeatureBasedAlignment, and the image helpers they rely on."""

from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace

import cv2
import numpy as np
import pytest

from src.defaults import CONFIG_DEFAULTS
from src.processors.manager import PROCESSOR_MANAGER
from src.template import Template
from src.utils.image import ImageUtils

CropPage = PROCESSOR_MANAGER.processors["CropPage"]
CropOnMarkers = PROCESSOR_MANAGER.processors["CropOnMarkers"]
FeatureBasedAlignment = PROCESSOR_MANAGER.processors["FeatureBasedAlignment"]

SAMPLE1 = Path("samples/sample1")
SHEET_W, SHEET_H = 666, 820  # sample1 processing dimensions


@pytest.fixture
def config():
    config = deepcopy(CONFIG_DEFAULTS)
    config.dimensions.processing_width = SHEET_W
    config.dimensions.processing_height = SHEET_H
    config.outputs.show_image_level = 0
    return config


def make_processor(cls, config, options, relative_dir):
    ops = SimpleNamespace(
        tuning_config=config,
        append_save_img=lambda *_: None,
        fit_to_grid=lambda *_: None,  # grid alignment off
        template=None,
    )
    return cls(options=options, relative_dir=relative_dir, image_instance_ops=ops)


# --------------------------------------------------------------------------
# utils/image.py helpers
# --------------------------------------------------------------------------
RECT = np.float32([[10, 10], [110, 10], [110, 60], [10, 60]])  # tl, tr, br, bl


@pytest.mark.parametrize("seed", range(5))
def test_order_points_any_input_order(seed):
    shuffled = RECT[np.random.default_rng(seed).permutation(4)]
    assert np.array_equal(ImageUtils.order_points(shuffled), RECT)


def test_order_points_diamond_gives_four_distinct_points():
    # rotated 45deg: sum/diff ordering picks the same point twice
    diamond = np.float32([[50, 0], [100, 50], [50, 100], [0, 50]])
    ordered = ImageUtils.order_points(diamond)
    assert len({tuple(p) for p in ordered}) == 4
    assert {tuple(p) for p in ordered} == {tuple(p) for p in diamond}


def test_order_points_by_angle_is_clockwise_from_top_left():
    shuffled = RECT[[2, 0, 3, 1]]
    assert np.array_equal(ImageUtils.order_points_by_angle(shuffled), RECT)


def test_is_valid_quad():
    assert ImageUtils.is_valid_quad(RECT)
    # keystone (perspective) still valid
    assert ImageUtils.is_valid_quad([[20, 0], [80, 0], [100, 50], [0, 50]], 0.6)
    # point order does not matter: the points are ordered before checking
    assert ImageUtils.is_valid_quad(RECT[[0, 2, 1, 3]])
    # concave: one point inside the triangle of the other three
    assert not ImageUtils.is_valid_quad([[0, 0], [100, 0], [100, 100], [80, 20]])
    # degenerate: two coincident points
    assert not ImageUtils.is_valid_quad([[0, 0], [0, 0], [50, 50], [0, 50]])
    # one side far longer than its opposite
    assert not ImageUtils.is_valid_quad([[0, 0], [100, 0], [100, 50], [90, 50]])
    # far from rectangular
    assert not ImageUtils.is_valid_quad([[0, 0], [100, 0], [150, 50], [50, 50]])


def test_is_sane_transform():
    shape = (100, 200)
    identity = np.eye(3)
    assert ImageUtils.is_sane_transform(identity, shape)
    assert ImageUtils.is_sane_transform(identity[:2], shape)  # 2x3 affine
    assert not ImageUtils.is_sane_transform(None, shape)
    bad = identity.copy()
    bad[0, 2] = np.nan
    assert not ImageUtils.is_sane_transform(bad, shape)
    # shrinks the image to 1% of its area / blows it up 100x
    assert not ImageUtils.is_sane_transform(np.diag([0.1, 0.1, 1.0]), shape)
    assert not ImageUtils.is_sane_transform(np.diag([10.0, 10.0, 1.0]), shape)
    # folded perspective: corners end up non-convex
    fold = identity.copy()
    fold[2, 0], fold[2, 1] = -0.01, 0.02
    assert not ImageUtils.is_sane_transform(fold, shape)


def test_illumination_normalize_evens_out_gradient():
    rng = np.random.default_rng(0)
    page = np.full((300, 400), 220, np.uint8)
    cv2.circle(page, (200, 150), 12, 40, -1)  # a dark "marker"
    shaded = (page * np.linspace(0.3, 1.0, 400)[None, :]).astype(np.uint8)
    shaded = np.clip(shaded + rng.integers(0, 3, shaded.shape), 0, 255).astype(np.uint8)

    flat = ImageUtils.illumination_normalize(shaded, ksize=51)

    assert flat.shape == shaded.shape and flat.dtype == np.uint8
    left, right = shaded[:, 10:60].mean(), shaded[:, -60:-10].mean()
    flat_left, flat_right = flat[:, 10:60].mean(), flat[:, -60:-10].mean()
    assert abs(flat_left - flat_right) < 0.2 * abs(left - right)
    assert flat[150, 200] < 0.5 * flat_right  # marker survives


# --------------------------------------------------------------------------
# CropPage fallback
# --------------------------------------------------------------------------
def page_photo(shaded=True):
    """Bright page on a dark desk, seen in perspective, with a lighting gradient"""
    page = np.full((820, 666), 215, np.uint8)
    for y in range(60, 760, 40):
        cv2.putText(page, "OMR " * 6, (40, y), cv2.FONT_HERSHEY_SIMPLEX, 1, 30, 2)
    canvas = np.full((900, 800), 60, np.uint8)
    src = np.float32([[0, 0], [666, 0], [666, 820], [0, 820]])
    corners = np.float32([[90, 50], [730, 90], [700, 850], [60, 800]])
    matrix = cv2.getPerspectiveTransform(src, corners)
    photo = cv2.warpPerspective(
        page, matrix, (800, 900), dst=canvas, borderMode=cv2.BORDER_TRANSPARENT
    )
    if shaded:
        photo = (photo * np.linspace(0.45, 1.0, 800)[None, :]).astype(np.uint8)
    return photo, corners


@pytest.fixture
def crop_page(config):
    return make_processor(CropPage, config, {}, Path("."))


def max_corner_error(quad, corners):
    quad = ImageUtils.order_points(np.asarray(quad, np.float32).reshape(4, 2))
    return float(np.abs(quad - ImageUtils.order_points(corners)).max())


def test_find_page_fallback_locates_shaded_page(crop_page):
    photo, corners = page_photo()
    quad = crop_page.find_page_fallback(photo)
    assert len(quad) == 4
    assert max_corner_error(quad, corners) < 25


@pytest.mark.parametrize(
    "image",
    [np.full((400, 300), 128, np.uint8), np.zeros((400, 300), np.uint8)],
    ids=["flat-gray", "black"],
)
def test_find_page_fallback_empty_when_no_page(crop_page, image):
    assert len(crop_page.find_page_fallback(image)) == 0


def test_contour_to_quad_accepts_rectangle_rejects_triangle():
    rect = np.int32([[10, 10], [200, 10], [200, 120], [10, 120]]).reshape(-1, 1, 2)
    triangle = np.int32([[10, 10], [200, 10], [105, 200]]).reshape(-1, 1, 2)
    assert CropPage.contour_to_quad(rect).shape == (4, 2)
    assert CropPage.contour_to_quad(triangle) is None


def test_page_contrast_and_score():
    image = np.full((100, 100), 50, np.uint8)
    image[20:80, 20:80] = 200
    inside = np.float32([[20, 20], [80, 20], [80, 80], [20, 80]])
    assert CropPage.page_contrast(image, inside) > 100
    assert CropPage.page_score(image, inside) > 0
    # darker than the surroundings: not page-like
    assert CropPage.page_score(255 - image, inside) == 0
    # quad covering the whole image has no surroundings
    everything = np.float32([[0, 0], [99, 0], [99, 99], [0, 99]])
    assert CropPage.page_contrast(np.full((100, 100), 7, np.uint8), everything) < 0


def test_check_with_fallback_decisions(crop_page):
    photo, _ = page_photo()
    fallback = crop_page.find_page_fallback(photo)
    assert len(fallback) == 4
    # regular search found nothing: the fallback page is used
    assert np.array_equal(crop_page.check_with_fallback(photo, []), fallback)
    # regular page as good as the fallback one: regular stands (same object)
    regular = fallback.copy()
    assert crop_page.check_with_fallback(photo, regular) is regular
    # regular page is a small partial page: replaced
    partial = np.int32([[100, 60], [300, 60], [300, 200], [100, 200]])
    assert np.array_equal(crop_page.check_with_fallback(photo, partial), fallback)


def test_check_with_fallback_keeps_regular_when_no_fallback(crop_page):
    flat = np.full((400, 300), 128, np.uint8)
    regular = np.int32([[10, 10], [290, 10], [290, 390], [10, 390]])
    assert crop_page.check_with_fallback(flat, regular) is regular
    assert len(crop_page.check_with_fallback(flat, [])) == 0


def test_crop_page_apply_filter_photo_and_blank(crop_page):
    photo, _ = page_photo()
    warped = crop_page.apply_filter(photo, "photo")
    assert warped is not None
    h, w = warped.shape[:2]
    assert 0.7 < (w / h) / (666 / 820) < 1.3
    assert crop_page.apply_filter(np.full((400, 300), 128, np.uint8), "blank") is None


def test_sample1_mobile_photo_is_now_preprocessed(config):
    """HEAD lost this sheet (CropPage kept a partial page, markers not found)."""
    config = deepcopy(open_sample_config())
    template = Template(SAMPLE1 / "template.json", config)
    image = cv2.imread(
        str(SAMPLE1 / "MobileCamera" / "sheet1.jpg"), cv2.IMREAD_GRAYSCALE
    )
    image = ImageUtils.resize_util(
        image, config.dimensions.processing_width, config.dimensions.processing_height
    )
    for processor in template.pre_processors:
        image = processor.apply_filter(image, "sheet1.jpg")
        assert image is not None, type(processor).__name__
    assert image.ndim == 2 and min(image.shape) > 100


def open_sample_config():
    from src.utils.parsing import open_config_with_defaults

    config = open_config_with_defaults(SAMPLE1 / "config.json")
    config.outputs.show_image_level = 0
    return config


# --------------------------------------------------------------------------
# CropOnMarkers fallback
# --------------------------------------------------------------------------
MARKER = cv2.imread(str(SAMPLE1 / "omr_marker.jpg"), cv2.IMREAD_GRAYSCALE)
MARKER_OPTIONS = {"relativePath": "omr_marker.jpg", "sheetToMarkerWidthRatio": 17}


@pytest.fixture
def crop_on_markers(config):
    return make_processor(CropOnMarkers, config, MARKER_OPTIONS, SAMPLE1)


def marker_sheet(skip=None):
    """White sheet, one 39px marker near each corner. Returns image + centres
    in the (tl, tr, bl, br) order the processor uses."""
    sheet = np.full((SHEET_H, SHEET_W), 235, np.uint8)
    marker = cv2.resize(MARKER, (39, 39))
    origins = [
        (40, 40),
        (SHEET_W - 80, 40),
        (40, SHEET_H - 80),
        (SHEET_W - 80, SHEET_H - 80),
    ]
    for k, (x, y) in enumerate(origins):
        if k != skip:
            sheet[y : y + 39, x : x + 39] = marker
    return sheet, np.float32([(x + 19.5, y + 19.5) for x, y in origins])


def transform(image, centres, scale=1.0, rotation=0.0, shading=False):
    matrix = cv2.getRotationMatrix2D((SHEET_W / 2, SHEET_H / 2), rotation, scale)
    out = cv2.warpAffine(image, matrix, (SHEET_W, SHEET_H), borderValue=90)
    if shading:
        out = (out * np.linspace(0.5, 1, SHEET_W)[None, :]).astype(np.uint8)
    moved = cv2.transform(centres.reshape(-1, 1, 2), matrix).reshape(-1, 2)
    return out, moved


def test_fallback_finds_markers_under_shading_and_rotation(crop_on_markers):
    # scale < 1 keeps the corner markers inside the image after rotating
    sheet, centres = transform(*marker_sheet(), scale=0.85, rotation=8, shading=True)
    found = crop_on_markers.find_markers_fallback(sheet)
    assert found is not None
    assert np.abs(found - centres).max() < 3


def test_fallback_finds_markers_below_regular_scale_range(crop_on_markers):
    # page at 40% zoom: markers too small for the regular search (scale >= 0.41)
    sheet, centres = transform(*marker_sheet(), scale=0.4, rotation=15)
    assert crop_on_markers.apply_regular_filter(sheet.copy(), "x") is None
    found = crop_on_markers.find_markers_fallback(sheet)
    assert found is not None
    assert np.abs(found - centres).max() < 3


def test_apply_filter_uses_fallback_when_regular_search_fails(crop_on_markers):
    sheet, _ = transform(*marker_sheet(), scale=0.4, rotation=15)
    warped = crop_on_markers.apply_filter(sheet, "small.jpg")
    assert warped is not None
    # warped page is the quad spanned by the markers: about 0.4 * (586 x 740)
    assert 180 < warped.shape[1] < 300 and 240 < warped.shape[0] < 350


def test_apply_filter_regular_path_unchanged(crop_on_markers, mocker):
    sheet, _ = marker_sheet()
    fallback = mocker.spy(crop_on_markers, "apply_fallback_filter")
    assert crop_on_markers.apply_filter(sheet, "ok.jpg") is not None
    fallback.assert_not_called()


def test_apply_filter_returns_none_without_markers(crop_on_markers):
    assert (
        crop_on_markers.apply_filter(np.full((SHEET_H, SHEET_W), 200, np.uint8), "x")
        is None
    )


def test_fallback_rejects_three_markers_without_evidence_for_the_fourth(
    crop_on_markers,
):
    sheet, _ = marker_sheet(skip=3)
    assert crop_on_markers.find_markers_fallback(sheet) is None


def test_estimate_missing_marker_from_three_corners(crop_on_markers):
    sheet, centres = transform(*marker_sheet(), rotation=5)
    flat = ImageUtils.illumination_normalize(
        sheet, max(crop_on_markers.marker_plain.shape) + 2
    )
    scales = np.arange(0.25, 1.26, 0.05)
    quads = [
        (0, 0, 333, 410),
        (333, 0, 666, 410),
        (0, 410, 333, 820),
        (333, 410, 666, 820),
    ]
    candidates = crop_on_markers.marker_candidates(flat, quads, scales)
    assert all(candidates)
    candidates[3] = []  # 4th marker not detected globally (e.g. glare, finger)

    combo = crop_on_markers.estimate_missing_marker(
        flat, scales, candidates, SHEET_H * SHEET_W
    )

    assert combo is not None
    assert np.abs(np.array([c[1] for c in combo]) - centres).max() < 3


def test_estimate_missing_marker_none_when_fourth_absent(crop_on_markers):
    sheet, _ = marker_sheet(skip=3)
    flat = ImageUtils.illumination_normalize(
        sheet, max(crop_on_markers.marker_plain.shape) + 2
    )
    scales = np.arange(0.25, 1.26, 0.05)
    quads = [
        (0, 0, 333, 410),
        (333, 0, 666, 410),
        (0, 410, 333, 820),
        (333, 410, 666, 820),
    ]
    candidates = crop_on_markers.marker_candidates(flat, quads, scales)
    candidates[3] = []
    assert (
        crop_on_markers.estimate_missing_marker(
            flat, scales, candidates, SHEET_H * SHEET_W
        )
        is None
    )


def test_match_in_window_bounds():
    image = np.zeros((50, 50), np.uint8)
    template = np.full((10, 10), 255, np.uint8)
    assert CropOnMarkers.match_in_window(image, template, (0, 0, 8, 8)) == (-1.0, None)
    image[20:30, 30:40] = 255
    image[24, 34] = 0  # TM_CCOEFF_NORMED needs texture
    template = image[20:30, 30:40].copy()
    score, centre = CropOnMarkers.match_in_window(image, template, (-10, -10, 100, 100))
    assert score > 0.99 and centre == (35.0, 25.0)


def test_marker_size_ratio_is_zoom_invariant(crop_on_markers):
    points = np.float32([[0, 0], [100, 0], [0, 200], [100, 200]])
    base = crop_on_markers.marker_size_ratio(10, points)
    assert crop_on_markers.marker_size_ratio(20, points * 2) == pytest.approx(base)


def test_marker_size_ratio_history_rejects_implausible_marker_size(crop_on_markers):
    sheet, centres = marker_sheet()
    crop_on_markers.apply_regular_filter(sheet.copy(), "x")
    assert len(crop_on_markers.marker_size_ratios) == 1
    # a fallback candidate set with markers 3x too big for the page is implausible
    plain_w = crop_on_markers.marker_plain.shape[1]
    scale = 39 / plain_w
    good = [(0.9, tuple(c), scale) for c in centres]
    huge = [(0.9, tuple(c), scale * 3) for c in centres]
    assert crop_on_markers.is_plausible_combo(good, SHEET_H * SHEET_W)
    assert not crop_on_markers.is_plausible_combo(huge, SHEET_H * SHEET_W)


# --------------------------------------------------------------------------
# FeatureBasedAlignment fallback
# --------------------------------------------------------------------------
REFERENCE = "samples/sample2/AdrianSample/adrian_omr.png"


def load_reference():
    image = cv2.imread(REFERENCE, cv2.IMREAD_GRAYSCALE)
    return ImageUtils.resize_util(image, SHEET_W, SHEET_H)


def zncc(a, b):
    a = cv2.GaussianBlur(a.astype(np.float32), (0, 0), 3)
    b = cv2.GaussianBlur(b.astype(np.float32), (0, 0), 3)
    a, b = a - a.mean(), b - b.mean()
    return float((a * b).sum() / (np.linalg.norm(a) * np.linalg.norm(b) + 1e-9))


@pytest.fixture
def reference(tmp_path):
    image = load_reference()
    cv2.imwrite(str(tmp_path / "ref.png"), image)
    return image


def make_aligner(config, tmp_path, **options):
    return make_processor(
        FeatureBasedAlignment, config, {"reference": "ref.png", **options}, tmp_path
    )


def tilted(image, degrees=8, scale=0.9):
    matrix = cv2.getRotationMatrix2D((SHEET_W / 2, SHEET_H / 2), degrees, scale)
    return cv2.warpAffine(image, matrix, (SHEET_W, SHEET_H), borderValue=40)


@pytest.mark.parametrize("transform_2_d", [False, True], ids=["homography", "affine"])
def test_alignment_recovers_tilted_copy(config, tmp_path, reference, transform_2_d):
    aligner = make_aligner(config, tmp_path, **{"2d": transform_2_d})
    moved = tilted(reference, 25, 0.8)
    assert zncc(moved, reference) < 0.75
    assert zncc(aligner.apply_filter(moved, "tilted"), reference) > 0.95


def test_alignment_skipped_for_unrelated_image(config, tmp_path, reference):
    aligner = make_aligner(config, tmp_path)
    rng = np.random.default_rng(1)
    other = cv2.GaussianBlur(
        rng.integers(0, 255, reference.shape).astype(np.uint8), (0, 0), 3
    )
    out = aligner.apply_filter(other.copy(), "noise")
    assert np.array_equal(out, cv2.normalize(other, 0, 255, norm_type=cv2.NORM_MINMAX))


def test_alignment_survives_blank_image(config, tmp_path, reference):
    aligner = make_aligner(config, tmp_path)
    blank = np.full(reference.shape, 255, np.uint8)
    assert aligner.apply_filter(blank, "blank").shape == blank.shape


def test_alignment_falls_back_to_akaze(config, tmp_path, reference, mocker):
    aligner = make_aligner(config, tmp_path)
    orig = aligner.estimate_transform
    calls = []

    def orb_fails_once(*args, **kwargs):
        calls.append(1)
        return (None, 0) if len(calls) == 1 else orig(*args, **kwargs)

    mocker.patch.object(aligner, "estimate_transform", side_effect=orb_fails_once)
    spy = mocker.spy(aligner, "estimate_transform_akaze")
    aligned = aligner.apply_filter(tilted(reference, 25, 0.8), "akaze")
    spy.assert_called_once()
    assert zncc(aligned, reference) > 0.95


def test_alignment_skipped_when_both_estimators_fail(
    config, tmp_path, reference, mocker
):
    aligner = make_aligner(config, tmp_path)
    mocker.patch.object(aligner, "estimate_transform", return_value=(None, 0))
    moved = tilted(reference, 25, 0.8)
    out = aligner.apply_filter(moved, "hopeless")
    assert np.array_equal(out, cv2.normalize(moved, 0, 255, norm_type=cv2.NORM_MINMAX))


def test_akaze_estimate_finds_reliable_transform(config, tmp_path, reference):
    aligner = make_aligner(config, tmp_path)
    matrix, inliers = aligner.estimate_transform_akaze(tilted(reference, 25, 0.8))
    assert inliers >= 12
    assert aligner.is_trusted(matrix, inliers, reference)


def test_estimate_transform_needs_four_points(config, tmp_path, reference):
    aligner = make_aligner(config, tmp_path)
    points = np.float32([[0, 0], [1, 0], [0, 1]])
    assert aligner.estimate_transform(points, points) == (None, 0)


def test_is_trusted_thresholds(config, tmp_path, reference):
    aligner = make_aligner(config, tmp_path)
    eye = np.eye(3)
    assert aligner.is_trusted(eye, 12, reference)
    assert not aligner.is_trusted(eye, 11, reference)
    assert not aligner.is_trusted(None, 100, reference)
    assert not aligner.is_trusted(np.diag([0.1, 0.1, 1.0]), 100, reference)
