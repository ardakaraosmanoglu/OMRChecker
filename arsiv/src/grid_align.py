"""
Registration of a sheet on the printed bubble grid itself.

A 4-corner perspective warp leaves the printed bubbles several pixels off the
template grid when the paper is curved or folded (phone photos), and it needs corner
markers that a printer may have cut off. This module works from what every sheet
has: rows of printed circles and the ruled box around them.

    ring_response   where printed circles (empty or filled) are centred
    align_template  per-strip (dx, dy) that puts the template grid on the circles
    fit_to_grid     re-warps a rough crop so the whole grid fits, and rates the fit
    fill_map        how dark the inside of a bubble centred at each pixel is
    sheet_threshold the fill level that separates marked from empty on one sheet
    faint_marks     marks too light for that level, judged against their own row
    table_polygons  corners of the large ruled boxes, for a marker-less crop

Run the self-check with: python3 -m src.grid_align
"""

import cv2
import numpy as np

from src.utils.image import ImageUtils

# A strip may move this fraction of the smallest grid pitch (at most SEARCH_MAX px).
# COARSE, on a rough crop: more than one pitch, since the crop can be a whole row or
# column off; the grid edges (see align_strips) tell the right one from its
# neighbours, but not always. FINE, once the crop was fitted to the grid: less than
# half a pitch, so a strip can never land on the neighbouring row.
COARSE_PITCH_FRACTION = 1.2
FINE_PITCH_FRACTION = 0.4
SEARCH_MAX = 40
# _unbend: rounds of fine alignment + smooth warp for a curved page
BEND_ROUNDS = 3
SEARCH_STEP = 2  # px; half the step is the worst-case position error
# Neighbouring strips move together: at most this many steps apart per strip.
MAX_STRIP_STEPS = 2
# Favour the template position when the evidence is flat (response units per px).
OFFSET_PENALTY = 0.0005

# table_polygons: darker-than-neighbourhood margins for ink (gray levels) and hull
# simplification tolerances (fraction of the perimeter), most reliable first
TABLE_INK_OFFSETS = (12, 6)
TABLE_CORNER_TOLERANCES = (0.012, 0.006)

# Reading a bubble (fill_map, sheet_threshold). ponytail: fixed on 53 labelled real
# phone photos (dev + calibration split of src/tests/benchmark/real_forms.py); the
# error count there moves by about 10% across MARK_FRACTION 0.3-0.4, MARK_PERCENTILE
# 1-3 and EMPTY_SPREADS 3-5. Re-check on a sheet with far fewer or far more marks.
FILL_RADIUS_FRACTION = 0.85
MARK_PERCENTILE = 2
MIN_MARK_DEPTH = 64  # gray levels (a quarter of the range)
MARK_FRACTION = 0.35
EMPTY_SPREADS = 4
# gray levels a bubble must be brighter than the sheet's empty level to count as
# glare. ponytail: on the 49 accepted dev+calibration sheets it flags 34 blank rows
# and catches 12 of 29 unflagged wrong reads; not checked on other lighting.
GLARE_MARGIN = 25
# faint_marks: gray levels darker than the same bubble should be when empty, and the
# same in multiples of the sheet's noise. shortcut: a light mark and a badly erased
# one look alike on real photos (both 25-40 levels), so every row found this way goes
# to manual review; fixed on the dev halves of the real and synthetic sets.
FAINT_DEPTH, FAINT_SPREADS = 13, 12  # read as a mark
DOUBT_DEPTH, DOUBT_SPREADS = 10, 8  # left blank, reviewed


def ring_kernel(radius):
    """Zero-sum kernel: paper just outside a circle minus the circle's outline.

    Positive for an empty printed bubble (dark outline) and for a filled one (dark
    disk), near zero on plain paper and on ruled lines."""
    half = int(radius + 7)
    y, x = np.mgrid[-half : half + 1, -half : half + 1]
    distance = np.hypot(x, y)
    outline = ((distance >= radius - 2.5) & (distance <= radius + 1.5)).astype(
        np.float32
    )
    outside = ((distance >= radius + 3) & (distance <= radius + 6)).astype(np.float32)
    return outside / outside.sum() - outline / outline.sum()


def flatten(image, radius):
    """Paper brightness divided out: 1.0 is blank paper, 0 is black, as float32"""
    return ImageUtils.illumination_normalize(image, 4 * int(radius) + 1).astype(
        np.float32
    ) / 255


def ring_response(flat, radius):
    return cv2.filter2D(
        flat, cv2.CV_32F, ring_kernel(radius), borderType=cv2.BORDER_REPLICATE
    )


def align_strips(response, centres, pitch_fraction=FINE_PITCH_FRACTION):
    """Best smooth sequence of offsets for consecutive strips of bubble centres.

    centres: array (strips, bubbles, 2) of template (x, y) centres.
    Returns (offsets (strips, 2) as dx, dy; score per strip).
    Viterbi over the strips: state = offset, neighbours at most one step apart.

    A grid shifted by one whole row or column still sits on printed circles, except
    at its edges: one row hangs off the block and one printed row is left over on the
    other side. So circles found one pitch beyond the block count against an offset."""
    height, width = response.shape
    strip_step = centres[1] - centres[0] if centres.shape[0] > 1 else None
    bubble_step = centres[0, 1] - centres[0, 0] if centres.shape[1] > 1 else None
    pitches = [np.linalg.norm(s) for s in (strip_step, bubble_step) if s is not None]
    reach = int(min(pitch_fraction * min(pitches), SEARCH_MAX)) if pitches else 0
    reach -= reach % SEARCH_STEP  # keeps offset 0 among the steps
    steps = np.arange(-reach, reach + 1, SEARCH_STEP)
    dy, dx = np.meshgrid(steps, steps, indexing="ij")
    prior = (OFFSET_PENALTY * np.hypot(dx, dy)).astype(np.float32)

    def mean_response(points):
        total = np.zeros(dx.shape, np.float32)
        for cx, cy in points:
            ys = np.clip(np.rint(cy + dy).astype(int), 0, height - 1)
            xs = np.clip(np.rint(cx + dx).astype(int), 0, width - 1)
            total += response[ys, xs]
        return total / len(points)

    def beyond(points):  # printed circles where the template has none
        return np.maximum(mean_response(points), 0)

    scores = [mean_response(strip) for strip in centres]
    costs = [score - prior for score in scores]
    if bubble_step is not None:
        for k, strip in enumerate(centres):
            ends = [strip[0] - bubble_step, strip[-1] + bubble_step]
            costs[k] = costs[k] - 2 * beyond(ends) / len(strip)
    if strip_step is not None:
        costs[0] = costs[0] - beyond(centres[0] - strip_step)
        costs[-1] = costs[-1] - beyond(centres[-1] + strip_step)

    span = 2 * MAX_STRIP_STEPS + 1
    neighbours = np.ones((span, span), np.uint8)
    best = [costs[0]]
    for cost in costs[1:]:
        best.append(cost + cv2.dilate(best[-1], neighbours))

    offsets = np.zeros((len(centres), 2), int)
    strip_scores = np.zeros(len(centres), np.float32)
    i, j = np.unravel_index(np.argmax(best[-1]), dx.shape)
    for k in range(len(centres) - 1, -1, -1):
        if k < len(centres) - 1:
            i0, j0 = max(0, i - MAX_STRIP_STEPS), max(0, j - MAX_STRIP_STEPS)
            window = best[k][i0 : i + MAX_STRIP_STEPS + 1, j0 : j + MAX_STRIP_STEPS + 1]
            a, b = np.unravel_index(np.argmax(window), window.shape)
            i, j = i0 + a, j0 + b
        offsets[k] = dx[i, j], dy[i, j]
        strip_scores[k] = scores[k][i, j]
    return offsets, strip_scores


def align_template(image, template, pitch_fraction=FINE_PITCH_FRACTION):
    """Offsets that put every strip of the template on its printed bubbles.

    image: grayscale sheet already at template.page_dimensions.
    Returns ({field_label: (dx, dy)}, score): score is the mean circle response of
    all strips, higher when the grid really sits on printed circles."""
    labels, _points, offsets, scores = _align(image, template, pitch_fraction)
    offsets = {label: (int(dx), int(dy)) for label, (dx, dy) in zip(labels, offsets)}
    return offsets, float(np.mean(scores)) if len(scores) else 0.0


def _align(image, template, pitch_fraction):
    """Per strip: field label, template bubble centres, offset and score"""
    labels, points, offsets, scores, responses = [], [], [], [], {}
    for field_block in template.field_blocks:
        radius = min(field_block.bubble_dimensions) / 2
        if radius not in responses:
            responses[radius] = ring_response(flatten(image, radius), radius)
        centres = strip_centres(field_block)
        block_offsets, block_scores = align_strips(
            responses[radius], centres, pitch_fraction
        )
        labels.extend(strip[0].field_label for strip in field_block.traverse_bubbles)
        points.extend(centres)
        offsets.extend(block_offsets)
        scores.extend(block_scores)
    return labels, points, np.array(offsets, float).reshape(-1, 2), np.array(scores)


def fill_map(image, radius):
    """Mean brightness (0..255, paper = 255) of the disk inside a bubble centred at
    every pixel, with the lighting divided out. The disk stays inside the printed
    outline, so an empty bubble reads as its letter on paper and a filled one as
    pencil, whatever the shadow across the page."""
    half = int(radius)
    y, x = np.mgrid[-half : half + 1, -half : half + 1]
    disk = (np.hypot(x, y) <= FILL_RADIUS_FRACTION * radius).astype(np.float32)
    return 255 * cv2.filter2D(
        flatten(image, radius), cv2.CV_32F, disk / disk.sum(), borderType=cv2.BORDER_REPLICATE
    )


def sheet_threshold(fills):
    """Fill level below which a bubble counts as marked, from all bubbles of a sheet.

    Most bubbles are empty, so their median is the sheet's empty level. The mark
    level is the darkest few percent, but at least MIN_MARK_DEPTH below empty (a
    sheet with hardly any marks has no dark few percent). The threshold sits nearer
    the empty side: light and glossy pencil marks are common, dark empty bubbles
    are not. It never comes within EMPTY_SPREADS of the empty bubbles' own spread."""
    fills = np.asarray(fills, dtype=float)
    empty = np.median(fills)
    mark = min(np.percentile(fills, MARK_PERCENTILE), empty - MIN_MARK_DEPTH)
    spread = 1.4826 * np.median(np.abs(fills[fills >= empty] - empty))
    return float(
        min(empty - MARK_FRACTION * (empty - mark), empty - EMPTY_SPREADS * spread)
    )


def slipped(template, offsets):
    """Names of the blocks whose strips moved apart by more than half a strip pitch.

    Rows of one block lie on one piece of paper and move together. Spread that far,
    some of them can sit on the neighbouring row: every answer there would be the
    next question's, and look perfectly clean."""
    names = set()
    for field_block in template.field_blocks:
        centres = strip_centres(field_block)
        if len(centres) < 2:
            continue
        moves = np.array(
            [offsets[strip[0].field_label] for strip in field_block.traverse_bubbles]
        )
        if np.ptp(moves, axis=0).max() > np.linalg.norm(centres[1, 0] - centres[0, 0]) / 2:
            names.add(field_block.name)
    return names


def strip_centres(field_block):
    """Template bubble centres of a block as an array (strips, bubbles, 2)"""
    box_w, box_h = field_block.bubble_dimensions
    return np.array(
        [
            [(b.x + box_w / 2, b.y + box_h / 2) for b in strip]
            for strip in field_block.traverse_bubbles
        ]
    )


def fit_to_grid(image, template):
    """A rough crop re-warped so that the template grid fits it as a whole.

    The corners of a crop (markers, a table frame) are a few points and often a
    little off; the printed bubbles are hundreds.
      1. The strips are aligned coarsely and the crop is warped by the homography
         through where most of them landed. "Most": strips that locked onto a
         neighbouring row or column do not agree with the rest and are left out.
      2. A curved or creased page is straightened (_unbend).
    Then the strips are aligned finely, within less than half a row, so that what
    they find is their own bubbles and not the neighbours'.
    Returns (image, score, moved, edge):
      score  mean circle response under the grid;
      moved  mean distance (|dx| + |dy|, px) the strips still move;
      edge   weakest first or last strip of any block, as a share of that block's
             median strip score.
    A sheet that fits scores high and barely moves. A wrong crop or a crumpled page
    does neither, or it fits everywhere but a row off: then the grid hangs over the
    end of a block, and the strip there has no circles under it (edge near 0)."""
    _labels, points, offsets, _scores = _align(image, template, COARSE_PITCH_FRACTION)
    template_points = np.float32(np.concatenate(points))
    found_points = np.float32(
        np.concatenate([strip + offset for strip, offset in zip(points, offsets)])
    )
    matrix = None
    if len(template_points) >= 4:  # fewer cannot define a homography
        matrix, _ = cv2.findHomography(template_points, found_points, cv2.RANSAC, 4.0)
    if matrix is not None:
        image = cv2.warpPerspective(
            image,
            matrix,
            (image.shape[1], image.shape[0]),
            flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP,
            borderMode=cv2.BORDER_REPLICATE,
        )
    image = _unbend(image, template)
    _labels, _points, offsets, scores = _align(image, template, FINE_PITCH_FRACTION)
    edge, start = 1.0, 0
    for field_block in template.field_blocks:
        block = scores[start : start + len(field_block.traverse_bubbles)]
        start += len(block)
        if len(block) > 1 and np.median(block) > 0:
            edge = min(edge, block[0] / np.median(block), block[-1] / np.median(block))
    return image, float(scores.mean()), float(np.abs(offsets).mean(axis=0).sum()), edge


def _unbend(image, template):
    """Straightens a curved page: warps it so the strips need not move any more.

    Each round aligns the strips finely (never onto a neighbouring row), fits a
    cubic polynomial of the position through their offsets and warps the image by
    it. Strips out of reach in one round are pulled in by their neighbours through
    the smooth fit, and lock in the next. Strips that found no circles (score under
    half the median) have no say."""
    height, width = image.shape[:2]

    def terms(x, y):
        x, y = x / width, y / height
        return np.stack([x**i * y**j for i in range(4) for j in range(4 - i)], axis=-1)

    y, x = np.mgrid[0:height, 0:width].astype(np.float32)
    for _ in range(BEND_ROUNDS):
        _labels, points, offsets, scores = _align(image, template, FINE_PITCH_FRACTION)
        keep = np.nonzero(scores >= 0.5 * np.median(scores))[0]
        if len(keep) < 40 or np.abs(offsets[keep]).max() < 2:
            break  # too little to fit, or nothing left to straighten
        # every bubble of a strip carries the strip's offset: strip centres alone
        # sit on a few lines only and leave a cubic free to swing in between
        centres = np.concatenate([points[k] for k in keep])
        shifts = np.concatenate([[offsets[k]] * len(points[k]) for k in keep])
        coefficients = np.linalg.lstsq(
            terms(centres[:, 0], centres[:, 1]), shifts, rcond=None
        )[0]
        bend = (terms(x, y) @ coefficients).astype(np.float32)
        image = cv2.remap(
            image,
            x + bend[..., 0],
            y + bend[..., 1],
            cv2.INTER_LINEAR,
            borderMode=cv2.BORDER_REPLICATE,
        )
    return image


def table_polygons(image, vertices=4, width=1000):
    """Corners of the large ruled boxes in a photo, clockwise from the top-left one.

    A box is a big connected group of dark lines (a table frame with what touches
    it). Its convex hull is reduced to corners; hulls with another corner count are
    skipped. Faint lines break up at one ink threshold and a crumpled edge rounds a
    corner away at one tolerance, so a few of each are tried: the same box may come
    back slightly different, and the paper edge against a dark table is a box too.
    The caller has to check which polygon is the table."""
    scale = width / image.shape[1]
    small = cv2.resize(image, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
    height = small.shape[0]
    blurred = cv2.GaussianBlur(small, (3, 3), 0)
    seen = []
    for ink_offset in TABLE_INK_OFFSETS:
        ink = cv2.adaptiveThreshold(
            blurred,
            255,
            cv2.ADAPTIVE_THRESH_MEAN_C,
            cv2.THRESH_BINARY_INV,
            25,
            ink_offset,
        )
        # boxes printed a hair apart are one box at some distances, two at others
        ink = cv2.morphologyEx(ink, cv2.MORPH_CLOSE, np.ones((5, 5), np.uint8))
        _count, labels, stats, _centres = cv2.connectedComponentsWithStats(ink)
        for label in np.argsort(-(stats[1:, 2] * stats[1:, 3]))[:4] + 1:
            x, y, w, h, area = stats[label]
            if w * h < 0.08 * width * height or w > 0.98 * width or h > 0.98 * height:
                continue
            if area > 0.5 * w * h:  # a solid dark blob, not ruled lines
                continue
            points = cv2.findNonZero(
                (labels[y : y + h, x : x + w] == label).astype("u1")
            )
            hull = cv2.convexHull(points + (x, y))
            for tolerance in TABLE_CORNER_TOLERANCES:
                polygon = cv2.approxPolyDP(
                    hull, tolerance * cv2.arcLength(hull, True), True
                )
                polygon = polygon.reshape(-1, 2).astype(np.float32)
                if len(polygon) != vertices:
                    continue
                # contour order is not fixed across OpenCV versions
                if cv2.contourArea(polygon, oriented=True) < 0:
                    polygon = polygon[::-1]
                polygon = np.roll(polygon, -int(np.argmin(polygon.sum(axis=1))), axis=0)
                if any(np.abs(polygon - other).max() < 6 for other in seen):
                    continue
                seen.append(polygon)
                yield polygon / scale


def faint_marks(strips, values, threshold):
    """Marks lighter than the sheet threshold, for strips of fills and bubble values.

    Printed letters differ in ink and light differs from row to row, so a bubble is
    compared with the same letter on the whole sheet and then with its own row.
    Returns (indices of faint marks per strip, needs-review flag per strip). Beside a
    dark mark a faint one is only flagged: it is usually an erased answer."""
    same = {}
    for fills, names in zip(strips, values):
        for fill, name in zip(fills, names):
            same.setdefault((len(names), name), []).append(fill)
    # marks are the dark side: the brighter three quarters are the empty bubbles
    empty = {k: np.median(np.sort(v)[len(v) // 4 :]) for k, v in same.items()}
    depths = []
    for fills, names in zip(strips, values):
        depth = np.array([empty[len(names), n] for n in names]) - fills
        depths.append(depth - np.median(depth))
    pooled = np.concatenate(depths)
    spread = 1.4826 * np.median(np.abs(pooled - np.median(pooled)))
    faint_level = max(FAINT_DEPTH, FAINT_SPREADS * spread)
    doubt_level = max(DOUBT_DEPTH, DOUBT_SPREADS * spread)
    marks, review = [], []
    for fills, depth in zip(strips, depths):
        light = np.asarray(fills) >= threshold
        faint = light & (depth >= faint_level)
        marks.append(np.flatnonzero(faint) if light.all() else np.array([], int))
        review.append(bool((light & (depth >= doubt_level)).any()))
    return marks, review


def _self_check():
    radius, pitch = 11, 31
    page = np.full((500, 400), 255, np.uint8)
    true_centres = np.array(
        [[(60 + 49 * c, 60 + pitch * r) for c in range(5)] for r in range(12)], float
    )
    # a curved page: rows drift down and right, up to 12 px over the block
    drift = np.array([[0.6 * r, 1.1 * r] for r in range(12)])
    for row, shift in zip(true_centres, drift):
        for cx, cy in row + shift:
            cv2.circle(page, (int(round(cx)), int(round(cy))), radius, 60, 2)
    cv2.circle(page, tuple(np.rint(true_centres[3, 2] + drift[3]).astype(int)), 11, 0, -1)
    response = ring_response(flatten(page, radius), radius)
    offsets, scores = align_strips(response, true_centres, COARSE_PITCH_FRACTION)
    assert np.abs(offsets - drift).max() <= 2, offsets - drift
    assert scores.min() > 0.2, scores
    # a crop most of a row off: the neighbouring row is nearer but loses at the edges
    offsets, _ = align_strips(response, true_centres - (0, 20), COARSE_PITCH_FRACTION)
    assert np.abs(offsets - drift - (0, 20)).max() <= 2, offsets - drift
    # the same page as a one-block template: bent rows are straightened out
    from types import SimpleNamespace

    def bubble(k, cx, cy):
        return SimpleNamespace(x=int(cx) - radius, y=int(cy) - radius, field_label=f"q{k}")

    block = SimpleNamespace(
        bubble_dimensions=(2 * radius, 2 * radius),
        traverse_bubbles=[
            [bubble(k, cx, cy) for cx, cy in row] for k, row in enumerate(true_centres)
        ],
    )
    stub = SimpleNamespace(field_blocks=[block])
    _fitted, fit_score, moved, edge = fit_to_grid(page, stub)
    assert fit_score > 0.2 and moved <= 3 and edge > 0.5, (fit_score, moved, edge)

    block.name = "rows"
    level = {f"q{k}": (0, 0) for k in range(12)}
    assert not slipped(stub, level)
    assert slipped(stub, {**level, "q0": (0, pitch // 2 + 2)}) == {"rows"}

    # blank paper: nothing to align to, the grid stays where the template puts it
    blank = np.full((500, 400), 255, np.uint8)
    offsets, scores = align_strips(
        ring_response(flatten(blank, radius), radius), true_centres
    )
    assert not offsets.any() and abs(scores).max() < 0.01

    photo = np.full((800, 600), 200, np.uint8)
    cv2.rectangle(photo, (100, 300), (500, 700), 30, 3)  # table
    cv2.rectangle(photo, (100, 150), (250, 300), 30, 3)  # box on its top-left
    for gx in range(140, 500, 40):
        cv2.line(photo, (gx, 300), (gx, 700), 30, 1)
    # empty bubbles ~205, marks ~90 and a few glossy ones ~140: all marks are found
    fills = [205, 203, 207, 204, 206] * 180 + [90] * 40 + [140] * 5
    assert 140 < sheet_threshold(fills) < 200
    # no marks at all: the threshold stays clear of the empty bubbles
    assert sheet_threshold([205, 203, 207, 204, 206, 196] * 150) < 190
    # a letter printed darker (B) is no mark; a light mark is, unless a dark one is there
    rows = [[205 + k % 3, 190 + k % 3, 204, 206, 205] for k in range(40)]
    rows[3][2], rows[4][1], rows[5][0], rows[5][3] = 180, 165, 90, 180
    marks, review = faint_marks(rows, ["ABCDE"] * 40, 160)
    assert [k for k in range(40) if len(marks[k])] == [3, 4], marks
    assert list(marks[3]) == [2] and list(marks[4]) == [1], marks
    assert [k for k in range(40) if review[k]] == [3, 4, 5], review
    marked = fill_map(page, radius)[tuple(np.rint(true_centres[3, 2] + drift[3]).astype(int)[::-1])]
    unmarked = fill_map(page, radius)[tuple(np.rint(true_centres[5, 2] + drift[5]).astype(int)[::-1])]
    assert marked < 40 and unmarked > 215, (marked, unmarked)

    polygons = list(table_polygons(photo, vertices=5))
    expected = np.float32([[100, 150], [250, 150], [500, 300], [500, 700], [100, 700]])
    assert len(polygons) == 1 and np.abs(polygons[0] - expected).max() < 6, polygons
    assert not list(table_polygons(photo, vertices=4))
    print("grid_align self-check ok")


if __name__ == "__main__":
    _self_check()
