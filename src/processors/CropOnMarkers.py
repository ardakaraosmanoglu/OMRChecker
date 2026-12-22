import itertools
import os

import cv2
import numpy as np

from src.constants.image_processing import (
    ARUCO_MAX_GRID_MOVE,
    ARUCO_MIN_FOR_BEND,
    ARUCO_MIN_GRID_SCORE,
    ARUCO_MIN_TO_TRUST,
    ARUCO_RANSAC_ERROR,
    ARUCO_SHARPEN_SIGMAS,
    DEFAULT_BLACK_COLOR,
    DEFAULT_BORDER_REMOVE,
    DEFAULT_GAUSSIAN_BLUR_PARAMS_MARKER,
    DEFAULT_LINE_WIDTH,
    DEFAULT_NORMALIZE_PARAMS,
    DEFAULT_WHITE_COLOR,
    ERODE_RECT_COLOR,
    EROSION_PARAMS,
    MARKER_FALLBACK_CANDIDATES_PER_QUAD,
    MARKER_FALLBACK_MAX_COSINE,
    MARKER_FALLBACK_MAX_DEFECT,
    MARKER_FALLBACK_MEAN_SCORE,
    MARKER_FALLBACK_MIN_AREA_RATIO,
    MARKER_FALLBACK_PEAKS_PER_SCALE,
    MARKER_FALLBACK_RATIO_TOLERANCE,
    MARKER_FALLBACK_SCALE_RANGE,
    MARKER_FALLBACK_SCALE_STEP,
    MARKER_FALLBACK_SIZE_TOLERANCE,
    MARKER_GLOBAL_CANDIDATES,
    MARKER_GLOBAL_MEAN_SCORE,
    MARKER_GLOBAL_PEAKS_PER_SCALE,
    MARKER_GLOBAL_SIZE_TOLERANCE,
    GOOD_GRID_SCORE,
    GRID_OFFSET_COST,
    MAX_GRID_MOVE,
    MIN_GRID_EDGE,
    MIN_GRID_SCORE,
    MARKER_RECTANGLE_COLOR,
    NORMAL_RECT_COLOR,
    QUADRANT_DIVISION,
)
from src.grid_align import table_polygons
from src.logger import logger
from src.processors.interfaces.ImagePreprocessor import ImagePreprocessor
from src.utils.image import ImageUtils
from src.utils.interaction import InteractionUtils


def find_aruco(image, count):
    """ArUco markers (DICT_4X4_50) with an id below count: {id: 4 corners}.

    Enlarged, then sharpened in steps: at phone resolution a marker cell is a few
    pixels, and a slightly blurred photo loses most markers without it."""
    detector = cv2.aruco.ArucoDetector(
        cv2.aruco.getPredefinedDictionary(cv2.aruco.DICT_4X4_50)
    )
    large = cv2.resize(image, None, fx=2, fy=2, interpolation=cv2.INTER_CUBIC)
    found = {}
    for sigma in ARUCO_SHARPEN_SIGMAS:
        view = large
        if sigma:
            blurred = cv2.GaussianBlur(large, (0, 0), sigma)
            view = cv2.addWeighted(large, 4, blurred, -3, 0)
        corners, ids, _ = detector.detectMarkers(view)
        for quad, marker_id in zip(corners, [] if ids is None else ids.ravel()):
            if marker_id < count:
                found.setdefault(int(marker_id), quad[0] / 2)
        if len(found) == count:
            break
    return found


class CropOnMarkers(ImagePreprocessor):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        config = self.tuning_config
        marker_ops = self.options
        self.threshold_circles = []
        # marker width / page side length seen by the regular search, per image
        self.marker_size_ratios = []
        # img_utils = ImageUtils()

        # options with defaults
        self.marker_path = os.path.join(
            self.relative_dir, marker_ops.get("relativePath", "omr_marker.jpg")
        )
        self.min_matching_threshold = marker_ops.get("min_matching_threshold", 0.3)
        self.max_matching_variation = marker_ops.get("max_matching_variation", 0.41)
        self.marker_rescale_range = tuple(
            int(r) for r in marker_ops.get("marker_rescale_range", (35, 100))
        )
        self.marker_rescale_steps = int(marker_ops.get("marker_rescale_steps", 10))
        self.apply_erode_subtract = marker_ops.get("apply_erode_subtract", True)
        self.marker = self.load_marker(marker_ops, config)

    def __str__(self):
        return self.marker_path

    def exclude_files(self):
        return [self.marker_path]

    def apply_filter(self, image, file_path):
        # the regular search draws on the image, keep a clean copy for the others
        clean_image = image.copy()
        if not self.tuning_config.alignment_params.grid_align:
            # no grid to check a crop against: the first one found stands
            warped = self.apply_regular_filter(image, file_path)
            if warped is not None:
                return warped
            logger.warning(
                f"Markers not found in the regular search, trying robust fallback: {file_path}"
            )
            return self.apply_fallback_filter(clean_image, file_path)

        # cheapest and most often right first; every crop is fitted to the grid
        def crops(photo):
            if self.options.get("arucoMarkers"):  # such a sheet has no ring markers
                yield from self.aruco_crops(photo)
                self.trusted_crop = False
                yield from self.frame_crops(photo)
                return
            yield from self.frame_crops(photo)
            yield self.apply_regular_filter(photo.copy(), file_path)
            yield self.apply_global_filter(photo)

        # upright first; a sheet photographed upside down fits no crop that way
        for photo in (clean_image, cv2.rotate(clean_image, cv2.ROTATE_180)):
            best, best_fit = None, -1
            self.trusted_crop = False
            for crop in crops(photo):
                if crop is None:
                    continue
                fitted, score, moved, edge = self.image_instance_ops.fit_to_grid(crop)
                if (
                    self.trusted_crop
                    and score >= ARUCO_MIN_GRID_SCORE
                    and moved <= ARUCO_MAX_GRID_MOVE
                ):
                    return fitted
                if (
                    score < MIN_GRID_SCORE
                    or moved > MAX_GRID_MOVE
                    or edge < MIN_GRID_EDGE
                ):
                    continue
                fit = score - GRID_OFFSET_COST * moved
                if fit >= GOOD_GRID_SCORE:
                    return fitted
                if fit > best_fit:
                    best, best_fit = fitted, fit
            if best is not None:
                return best
        logger.error(f"Error: no crop fits the template grid for: {file_path}")
        return None

    def apply_global_filter(self, image):
        """Markers searched over the whole photo, wherever the sheet lies in it"""
        centres = self.find_markers_global(image)
        if centres is None:
            return None
        return ImageUtils.four_point_transform(image, centres)

    def find_markers_global(self, image):
        """Best 4 marker matches anywhere that make a page seen in perspective.
        Returns 4 centres (tl, tr, bl, br) or None."""
        h, w = image.shape[:2]
        marker = self.marker_plain
        flat = ImageUtils.illumination_normalize(image, max(marker.shape) + 2)
        lo, hi = MARKER_FALLBACK_SCALE_RANGE
        scales = np.arange(
            lo, hi + MARKER_FALLBACK_SCALE_STEP / 2, MARKER_FALLBACK_SCALE_STEP
        )
        candidates = self.marker_candidates(
            flat,
            [(0, 0, w, h)],
            scales,
            MARKER_GLOBAL_PEAKS_PER_SCALE,
            MARKER_GLOBAL_CANDIDATES,
        )[0]
        best, best_score = None, MARKER_GLOBAL_MEAN_SCORE
        for combo in itertools.combinations(candidates, 4):
            points = np.array([c[1] for c in combo], dtype="float32")
            sums, diffs = points.sum(axis=1), points[:, 1] - points[:, 0]
            order = [sums.argmin(), diffs.argmin(), diffs.argmax(), sums.argmax()]
            if len(set(order)) < 4:
                continue
            combo = [combo[k] for k in order]  # tl, tr, bl, br
            score = np.mean([c[0] for c in combo])
            if score > best_score and self.is_perspective_page(combo, w):
                best, best_score = combo, score
        if best is None:
            return None
        return np.array([c[1] for c in best], dtype="float32")

    def is_perspective_page(self, combo, image_width):
        """4 candidates (tl, tr, bl, br) as a page photographed at an angle: the far
        edge is shorter and its markers smaller, so each marker is only compared
        with the edge it sits on."""
        points = np.array([c[1] for c in combo], dtype="float32")
        if not ImageUtils.is_valid_quad(
            points, max_cosine=MARKER_FALLBACK_MAX_COSINE, side_ratio=(0.4, 2.5)
        ):
            return False
        top = np.linalg.norm(points[0] - points[1])
        bottom = np.linalg.norm(points[2] - points[3])
        if min(top, bottom) < 0.15 * image_width:
            return False
        ratio = self.options.get("sheetToMarkerWidthRatio")
        if ratio:
            for candidate, edge in zip(combo, (top, top, bottom, bottom)):
                size = candidate[2] * self.marker_plain.shape[1] * float(ratio) / edge
                if not (
                    1 / MARKER_GLOBAL_SIZE_TOLERANCE
                    < size
                    < MARKER_GLOBAL_SIZE_TOLERANCE
                ):
                    return False
        return True

    def frame_crops(self, image):
        """Crops from the ruled table frame instead of the markers (tableFrame
        option: its corners in page coordinates). For sheets whose markers were cut
        off by the printer or are hidden."""
        frame = self.options.get("tableFrame")
        if not frame:
            return
        size = tuple(self.image_instance_ops.template.page_dimensions)
        for polygon in table_polygons(image, vertices=len(frame)):
            matrix, _ = cv2.findHomography(polygon, np.float32(frame))
            if matrix is not None:
                yield cv2.warpPerspective(image, matrix, size)

    def aruco_crops(self, image):
        """Crops from ArUco markers (arucoMarkers option: x, y, width, height of
        marker 0, 1, ... in page coordinates). Any two will do, more are better: with
        nearly all of them the bend of a curled or folded page is taken out too."""
        boxes = self.options["arucoMarkers"]
        found = find_aruco(image, len(boxes))
        if len(found) < 2:
            return
        self.trusted_crop = len(found) >= ARUCO_MIN_TO_TRUST
        seen = np.concatenate([found[k] for k in found])
        page = np.float32(
            [
                corner
                for x, y, w, h in (boxes[k] for k in found)
                for corner in ((x, y), (x + w, y), (x + w, y + h), (x, y + h))
            ]
        )
        matrix, _ = cv2.findHomography(seen, page, cv2.RANSAC, ARUCO_RANSAC_ERROR)
        if matrix is None:
            return
        width, height = self.image_instance_ops.template.page_dimensions
        flat = cv2.warpPerspective(image, matrix, (width, height))
        if len(found) >= ARUCO_MIN_FOR_BEND:

            def terms(x, y):
                x, y = x / width, y / height
                return np.stack([np.ones_like(x), x, y, x * y, x * x, y * y], -1)

            error = cv2.perspectiveTransform(seen[None], matrix)[0] - page
            fit = np.linalg.lstsq(terms(page[:, 0], page[:, 1]), error, rcond=None)[0]
            y, x = np.mgrid[0:height, 0:width].astype(np.float32)
            bend = (terms(x, y) @ fit).astype(np.float32)
            yield cv2.remap(
                flat,
                x + bend[..., 0],
                y + bend[..., 1],
                cv2.INTER_LINEAR,
                borderMode=cv2.BORDER_REPLICATE,
            )
        yield flat

    def apply_regular_filter(self, image, file_path):
        config = self.tuning_config
        image_instance_ops = self.image_instance_ops
        image_eroded_sub = ImageUtils.normalize_util(
            image
            if self.apply_erode_subtract
            else (
                image
                - cv2.erode(
                    image,
                    kernel=np.ones(EROSION_PARAMS["kernel_size"]),
                    iterations=EROSION_PARAMS["iterations"],
                )
            )
        )
        # Quads on warped image
        quads = {}
        h1, w1 = image_eroded_sub.shape[:2]
        midh, midw = (
            h1 // QUADRANT_DIVISION["height_factor"],
            w1 // QUADRANT_DIVISION["width_factor"],
        )
        origins = [[0, 0], [midw, 0], [0, midh], [midw, midh]]
        quads[0] = image_eroded_sub[0:midh, 0:midw]
        quads[1] = image_eroded_sub[0:midh, midw:w1]
        quads[2] = image_eroded_sub[midh:h1, 0:midw]
        quads[3] = image_eroded_sub[midh:h1, midw:w1]

        # Draw Quadlines
        image_eroded_sub[:, midw : midw + 2] = DEFAULT_WHITE_COLOR
        image_eroded_sub[midh : midh + 2, :] = DEFAULT_WHITE_COLOR

        best_scale, all_max_t = self.getBestMatch(image_eroded_sub)
        if best_scale is None:
            if config.outputs.show_image_level >= 1:
                InteractionUtils.show("Quads", image_eroded_sub, config=config)
            return None

        optimal_marker = ImageUtils.resize_util_h(
            self.marker, u_height=int(self.marker.shape[0] * best_scale)
        )
        _h, w = optimal_marker.shape[:2]
        centres = []
        sum_t, max_t = 0, 0
        quarter_match_log = "Matching Marker:  "
        for k in range(0, 4):
            res = cv2.matchTemplate(quads[k], optimal_marker, cv2.TM_CCOEFF_NORMED)
            max_t = res.max()
            quarter_match_log += f"Quarter{str(k + 1)}: {str(round(max_t, 3))}\t"
            if (
                max_t < self.min_matching_threshold
                or abs(all_max_t - max_t) >= self.max_matching_variation
            ):
                logger.error(
                    file_path,
                    "\nError: No circle found in Quad",
                    k + 1,
                    "\n\t min_matching_threshold",
                    self.min_matching_threshold,
                    "\t max_matching_variation",
                    self.max_matching_variation,
                    "\t max_t",
                    max_t,
                    "\t all_max_t",
                    all_max_t,
                )
                if config.outputs.show_image_level >= 1:
                    InteractionUtils.show(
                        f"No markers: {file_path}",
                        image_eroded_sub,
                        0,
                        config=config,
                    )
                    InteractionUtils.show(
                        f"res_Q{str(k + 1)} ({str(max_t)})",
                        res,
                        1,
                        config=config,
                    )
                return None

            pt = np.argwhere(res == max_t)[0]
            pt = [pt[1], pt[0]]
            pt[0] += origins[k][0]
            pt[1] += origins[k][1]
            # print(">>",pt)
            image = cv2.rectangle(
                image,
                tuple(pt),
                (pt[0] + w, pt[1] + _h),
                MARKER_RECTANGLE_COLOR,
                DEFAULT_LINE_WIDTH,
            )
            # display:
            image_eroded_sub = cv2.rectangle(
                image_eroded_sub,
                tuple(pt),
                (pt[0] + w, pt[1] + _h),
                ERODE_RECT_COLOR if self.apply_erode_subtract else NORMAL_RECT_COLOR,
                4,
            )
            centres.append([pt[0] + w / 2, pt[1] + _h / 2])
            sum_t += max_t

        logger.info(quarter_match_log)
        logger.info(f"Optimal Scale: {best_scale}")
        # analysis data
        self.threshold_circles.append(sum_t / 4)
        self.marker_size_ratios.append(
            self.marker_size_ratio(w, np.array(centres, dtype="float32"))
        )

        image = ImageUtils.four_point_transform(image, np.array(centres))
        # appendSaveImg(1,image_eroded_sub)
        # appendSaveImg(1,image_norm)

        image_instance_ops.append_save_img(2, image_eroded_sub)
        # Debugging image -
        # res = cv2.matchTemplate(image_eroded_sub,optimal_marker,cv2.TM_CCOEFF_NORMED)
        # res[ : , midw:midw+2] = 255
        # res[ midh:midh+2, : ] = 255
        # show("Markers Matching",res)
        if config.outputs.show_image_level >= 2 and config.outputs.show_image_level < 4:
            image_eroded_sub = ImageUtils.resize_util_h(
                image_eroded_sub, image.shape[0]
            )
            image_eroded_sub[:, -DEFAULT_BORDER_REMOVE:] = DEFAULT_BLACK_COLOR
            h_stack = np.hstack((image_eroded_sub, image))
            InteractionUtils.show(
                f"Warped: {file_path}",
                ImageUtils.resize_util(
                    h_stack, int(config.dimensions.display_width * 1.6)
                ),
                0,
                0,
                [0, 0],
                config=config,
            )
        # iterations : Tuned to 2.
        # image_eroded_sub = image_norm - cv2.erode(image_norm, kernel=np.ones((5,5)),iterations=2)
        return image

    def load_marker(self, marker_ops, config):
        if not os.path.exists(self.marker_path):
            logger.error(
                "Marker not found at path provided in template:",
                self.marker_path,
            )
            exit(31)

        marker = cv2.imread(self.marker_path, cv2.IMREAD_GRAYSCALE)

        if "sheetToMarkerWidthRatio" in marker_ops:
            marker = ImageUtils.resize_util(
                marker,
                config.dimensions.processing_width
                / int(marker_ops["sheetToMarkerWidthRatio"]),
            )
        marker = cv2.GaussianBlur(
            marker,
            DEFAULT_GAUSSIAN_BLUR_PARAMS_MARKER["kernel_size"],
            DEFAULT_GAUSSIAN_BLUR_PARAMS_MARKER["sigma_x"],
        )
        marker = cv2.normalize(
            marker,
            None,
            alpha=DEFAULT_NORMALIZE_PARAMS["alpha"],
            beta=DEFAULT_NORMALIZE_PARAMS["beta"],
            norm_type=cv2.NORM_MINMAX,
        )

        # plain (not erode-subtracted) marker, used by the fallback search
        self.marker_plain = marker.copy()

        if self.apply_erode_subtract:
            marker -= cv2.erode(
                marker,
                kernel=np.ones(EROSION_PARAMS["kernel_size"]),
                iterations=EROSION_PARAMS["iterations"],
            )

        return marker

    # Resizing the marker within scaleRange at rate of descent_per_step to
    # find the best match.
    def getBestMatch(self, image_eroded_sub):
        config = self.tuning_config
        descent_per_step = (
            self.marker_rescale_range[1] - self.marker_rescale_range[0]
        ) // self.marker_rescale_steps
        _h, _w = self.marker.shape[:2]
        res, best_scale = None, None
        all_max_t = 0

        for r0 in np.arange(
            self.marker_rescale_range[1],
            self.marker_rescale_range[0],
            -1 * descent_per_step,
        ):  # reverse order
            s = float(r0 * 1 / 100)
            if s == 0.0:
                continue
            rescaled_marker = ImageUtils.resize_util_h(
                self.marker, u_height=int(_h * s)
            )
            # res is the black image with white dots
            res = cv2.matchTemplate(
                image_eroded_sub, rescaled_marker, cv2.TM_CCOEFF_NORMED
            )

            max_t = res.max()
            if all_max_t < max_t:
                # print('Scale: '+str(s)+', Circle Match: '+str(round(max_t*100,2))+'%')
                best_scale, all_max_t = s, max_t

        if all_max_t < self.min_matching_threshold:
            logger.warning(
                "\tTemplate matching too low! Consider rechecking preProcessors applied before this."
            )
            if config.outputs.show_image_level >= 1:
                InteractionUtils.show("res", res, 1, 0, config=config)

        if best_scale is None:
            logger.warning(
                "No matchings for given scaleRange:", self.marker_rescale_range
            )
        return best_scale, all_max_t

    def apply_fallback_filter(self, image, file_path):
        """Finds the 4 markers again with a search tolerant to small/tilted sheets
        and uneven lighting. Returns the warped image or None."""
        centres = self.find_markers_fallback(image)
        if centres is None:
            logger.error(f"Error: Fallback marker search failed for: {file_path}")
            return None
        if self.tuning_config.outputs.show_image_level >= 2:
            debug = (
                cv2.cvtColor(image, cv2.COLOR_GRAY2BGR) if image.ndim == 2 else image
            )
            for cx, cy in centres:
                cv2.circle(
                    debug, (int(cx), int(cy)), 12, (0, 255, 0), DEFAULT_LINE_WIDTH
                )
            self.image_instance_ops.append_save_img(2, debug)
        return ImageUtils.four_point_transform(image, np.array(centres))

    def find_markers_fallback(self, image):
        """Multi-scale template matching on an illumination normalized image.
        Every quadrant yields a few candidates (any scale); the best geometrically
        consistent combination of 4 wins. Returns 4 centres (tl, tr, bl, br) or None."""
        h, w = image.shape[:2]
        midh, midw = h // 2, w // 2
        quads = [
            (0, 0, midw, midh),
            (midw, 0, w, midh),
            (0, midh, midw, h),
            (midw, midh, w, h),
        ]
        marker = self.marker_plain
        flat = ImageUtils.illumination_normalize(image, max(marker.shape) + 2)
        lo, hi = MARKER_FALLBACK_SCALE_RANGE
        scales = np.arange(
            lo, hi + MARKER_FALLBACK_SCALE_STEP / 2, MARKER_FALLBACK_SCALE_STEP
        )
        candidates = self.marker_candidates(flat, quads, scales)
        logger.info(
            "Fallback marker candidates per quadrant: "
            f"{[len(c) for c in candidates]}, best: "
            f"{[round(float(c[0][0]), 3) if c else None for c in candidates]}"
        )

        best, best_score = None, 0
        for combo in itertools.product(*[c or [None] for c in candidates]):
            present = [c for c in combo if c is not None]
            if len(present) < 4:
                continue
            score = np.mean([c[0] for c in present])
            if score > best_score and self.is_plausible_combo(combo, h * w):
                best, best_score = combo, score
        if best is None:
            best = self.estimate_missing_marker(flat, scales, candidates, h * w)
            if best is None:
                logger.warning("Fallback: no consistent set of 4 markers")
                return None
            best_score = np.mean([c[0] for c in best])

        if best_score < MARKER_FALLBACK_MEAN_SCORE:
            logger.warning("Fallback: marker match confidence too low")
            return None
        logger.info(
            f"Fallback marker scores: {[round(float(c[0]), 3) for c in best]}, "
            f"scales: {[round(float(c[2]), 2) for c in best]}"
        )
        return np.array([c[1] for c in best], dtype="float32")

    def marker_candidates(
        self,
        flat,
        quads,
        scales,
        peaks_per_scale=MARKER_FALLBACK_PEAKS_PER_SCALE,
        keep=MARKER_FALLBACK_CANDIDATES_PER_QUAD,
    ):
        """Per quadrant, the best (score, centre, scale) peaks over all scales,
        at least one marker apart from each other."""
        marker = self.marker_plain
        candidates = [[] for _ in quads]
        for scale in scales:
            template = ImageUtils.resize_util_h(
                marker, max(5, int(marker.shape[0] * scale))
            )
            th, tw = template.shape[:2]
            for k, (x0, y0, x1, y1) in enumerate(quads):
                if y1 - y0 < th or x1 - x0 < tw:
                    continue
                res = cv2.matchTemplate(
                    flat[y0:y1, x0:x1], template, cv2.TM_CCOEFF_NORMED
                )
                for _ in range(peaks_per_scale):
                    _min, score, _min_loc, (px, py) = cv2.minMaxLoc(res)
                    if score < self.min_matching_threshold:
                        break
                    candidates[k].append(
                        (
                            float(score),
                            (x0 + px + tw / 2, y0 + py + th / 2),
                            float(scale),
                        )
                    )
                    res[
                        max(0, py - th // 2) : py + th // 2 + 1,
                        max(0, px - tw // 2) : px + tw // 2 + 1,
                    ] = -1
        kept = []
        for found in candidates:
            found.sort(key=lambda c: c[0], reverse=True)
            unique = []
            for c in found:
                radius = 0.5 * marker.shape[1] * c[2]
                if all(
                    np.hypot(c[1][0] - u[1][0], c[1][1] - u[1][1]) > radius
                    for u in unique
                ):
                    unique.append(c)
            kept.append(unique[:keep])
        return kept

    def marker_size_ratio(self, marker_width, points):
        """Marker width relative to the mean side of the quad (tl, tr, bl, br) they
        make. Constant for a given sheet, whatever the zoom or tilt."""
        sides = [(0, 1), (2, 3), (0, 2), (1, 3)]
        mean_side = np.mean([np.linalg.norm(points[a] - points[b]) for a, b in sides])
        return float(marker_width / mean_side)

    def is_plausible_combo(self, combo, image_area):
        """Checks 4 candidates (tl, tr, bl, br) form a page seen in perspective:
        a valid quad whose marker sizes follow the side lengths."""
        points = np.array([c[1] for c in combo], dtype="float32")
        sizes = [c[2] for c in combo]
        if not ImageUtils.is_valid_quad(
            points, max_cosine=MARKER_FALLBACK_MAX_COSINE, side_ratio=(0.5, 2.0)
        ):
            return False
        if cv2.contourArea(ImageUtils.order_points(points)) < (
            MARKER_FALLBACK_MIN_AREA_RATIO * image_area
        ):
            return False
        # markers on the same edge are equally large; markers on the closer edge are
        # larger, following the ratio of the edge lengths
        for a, b, c, d in ((0, 1, 2, 3), (0, 2, 1, 3)):
            pair_a, pair_b = (sizes[a], sizes[b]), (sizes[c], sizes[d])
            edge_ratio = np.linalg.norm(points[a] - points[b]) / np.linalg.norm(
                points[c] - points[d]
            )
            size_ratio = np.mean(pair_a) / np.mean(pair_b)
            tolerance = MARKER_FALLBACK_SIZE_TOLERANCE
            if (
                max(pair_a) / min(pair_a) > tolerance
                or max(pair_b) / min(pair_b) > tolerance
                or not 1 / tolerance <= size_ratio / edge_ratio <= tolerance
            ):
                return False
        if self.marker_size_ratios:
            # sheets seen so far tell how big the markers are compared to the page
            expected = float(np.median(self.marker_size_ratios))
            width = self.marker_plain.shape[1] * float(np.mean(sizes))
            if (
                not 1 / MARKER_FALLBACK_RATIO_TOLERANCE
                <= self.marker_size_ratio(width, points) / expected
                <= MARKER_FALLBACK_RATIO_TOLERANCE
            ):
                return False
        return True

    def estimate_missing_marker(self, flat, scales, candidates, image_area):
        """3 consistent markers + a geometric estimate of the 4th, confirmed by a
        local search. Returns 4 candidates or None."""
        best, best_score = None, 0
        for missing in range(4):
            others = [k for k in range(4) if k != missing]
            opposite = 3 - missing
            adjacent = [k for k in others if k != opposite]
            for trio in itertools.product(*[candidates[k] or [None] for k in others]):
                if None in trio:
                    continue
                found = dict(zip(others, trio))
                # the marker diagonal to the missing one closes the parallelogram
                predicted = (
                    np.array(found[adjacent[0]][1])
                    + np.array(found[adjacent[1]][1])
                    - np.array(found[opposite][1])
                )
                diagonal = np.linalg.norm(np.array(found[opposite][1]) - predicted)
                # expected size: geometric mean of the two adjacent markers
                size = np.sqrt(found[adjacent[0]][2] * found[adjacent[1]][2])
                local = self.find_marker_near(
                    flat,
                    predicted,
                    int(MARKER_FALLBACK_MAX_DEFECT * diagonal),
                    scales[np.abs(scales - size) <= 2 * MARKER_FALLBACK_SCALE_STEP],
                )
                if local is None or local[0] < self.min_matching_threshold:
                    continue
                found[missing] = local
                combo = [found[k] for k in range(4)]
                score = np.mean([c[0] for c in combo])
                if score > best_score and self.is_plausible_combo(combo, image_area):
                    best, best_score = combo, score
                    logger.warning(
                        f"Fallback: marker {missing + 1} is a geometric estimate "
                        f"(score {round(local[0], 3)})"
                    )
        return best

    def find_marker_near(self, flat, centre, radius, scales):
        """Best (score, centre, scale) of the marker within radius of centre"""
        window = (
            int(centre[0] - radius),
            int(centre[1] - radius),
            int(centre[0] + radius),
            int(centre[1] + radius),
        )
        found = []
        for scale in scales:
            template = ImageUtils.resize_util_h(
                self.marker_plain, max(5, int(self.marker_plain.shape[0] * scale))
            )
            score, match_centre = self.match_in_window(flat, template, window)
            if match_centre is not None:
                found.append((float(score), match_centre, float(scale)))
        return max(found, key=lambda c: c[0], default=None)

    @staticmethod
    def match_in_window(image, template, window):
        """Best TM_CCOEFF_NORMED match of template inside window=(x0, y0, x1, y1).
        Returns (score, centre) with centre in full image coordinates."""
        h, w = image.shape[:2]
        x0, y0 = max(0, window[0]), max(0, window[1])
        x1, y1 = min(w, window[2]), min(h, window[3])
        th, tw = template.shape[:2]
        if y1 - y0 < th or x1 - x0 < tw:
            return -1.0, None
        res = cv2.matchTemplate(image[y0:y1, x0:x1], template, cv2.TM_CCOEFF_NORMED)
        _min, score, _min_loc, (px, py) = cv2.minMaxLoc(res)
        return float(score), (x0 + px + tw / 2, y0 + py + th / 2)
