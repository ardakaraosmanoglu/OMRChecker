"""
https://www.pyimagesearch.com/2015/04/06/zero-parameter-automatic-canny-edge-detection-with-python-and-opencv/
"""

import cv2
import numpy as np

from src.constants.image_processing import (
    APPROX_POLY_EPSILON_FACTOR,
    CANNY_PARAMS,
    DEFAULT_CONTOUR_COLOR,
    DEFAULT_CONTOUR_FILL_COLOR,
    DEFAULT_CONTOUR_FILL_WIDTH,
    DEFAULT_CONTOUR_LINE_WIDTH,
    DEFAULT_GAUSSIAN_BLUR_KERNEL,
    MAX_COSINE_THRESHOLD,
    MIN_PAGE_AREA_THRESHOLD,
    PAGE_FALLBACK_EPSILON_FACTORS,
    PAGE_FALLBACK_MAX_AREA_RATIO,
    PAGE_FALLBACK_MAX_COSINE,
    PAGE_FALLBACK_MIN_AREA_RATIO,
    PAGE_FALLBACK_MIN_CONTRAST,
    PAGE_FALLBACK_MIN_RECT_FILL,
    PAGE_FALLBACK_OVERRIDE_SCORE_FACTOR,
    PAGE_FALLBACK_SIDE_RATIO,
    PAGE_THRESHOLD_PARAMS,
)
from src.logger import logger
from src.processors.interfaces.ImagePreprocessor import ImagePreprocessor
from src.utils.image import CLAHE_HELPER, ImageUtils
from src.utils.interaction import InteractionUtils


def normalize(image):
    return cv2.normalize(image, 0, 255, norm_type=cv2.NORM_MINMAX)


def check_max_cosine(approx):
    # assumes 4 pts present
    max_cosine = 0
    min_cosine = 1.5
    for i in range(2, 5):
        cosine = abs(angle(approx[i % 4], approx[i - 2], approx[i - 1]))
        max_cosine = max(cosine, max_cosine)
        min_cosine = min(cosine, min_cosine)

    if max_cosine >= MAX_COSINE_THRESHOLD:
        logger.warning("Quadrilateral is not a rectangle.")
        return False
    return True


def validate_rect(approx):
    return len(approx) == 4 and check_max_cosine(approx.reshape(4, 2))


def angle(p_1, p_2, p_0):
    dx1 = float(p_1[0] - p_0[0])
    dy1 = float(p_1[1] - p_0[1])
    dx2 = float(p_2[0] - p_0[0])
    dy2 = float(p_2[1] - p_0[1])
    return (dx1 * dx2 + dy1 * dy2) / np.sqrt(
        (dx1 * dx1 + dy1 * dy1) * (dx2 * dx2 + dy2 * dy2) + 1e-10
    )


class CropPage(ImagePreprocessor):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        cropping_ops = self.options
        self.morph_kernel = tuple(
            int(x) for x in cropping_ops.get("morphKernel", [10, 10])
        )

    def apply_filter(self, image, file_path):
        image = normalize(cv2.GaussianBlur(image, DEFAULT_GAUSSIAN_BLUR_KERNEL, 0))

        # Resize should be done with another preprocessor is needed
        sheet = self.find_page(image, file_path)
        sheet = self.check_with_fallback(image, sheet)
        if len(sheet) == 0:
            logger.error(
                f"\tError: Paper boundary not found for: '{file_path}'\nHave you accidentally included CropPage preprocessor?"
            )
            return None

        logger.info(f"Found page corners: \t {sheet.tolist()}")

        # Warp layer 1
        image = ImageUtils.four_point_transform(image, sheet)

        # Return preprocessed image
        return image

    def find_page(self, image, file_path):
        config = self.tuning_config

        image = normalize(image)

        _ret, image = cv2.threshold(
            image,
            PAGE_THRESHOLD_PARAMS["threshold_value"],
            PAGE_THRESHOLD_PARAMS["max_pixel_value"],
            cv2.THRESH_TRUNC,
        )
        image = normalize(image)

        kernel = cv2.getStructuringElement(cv2.MORPH_RECT, self.morph_kernel)

        # Close the small holes, i.e. Complete the edges on canny image
        closed = cv2.morphologyEx(image, cv2.MORPH_CLOSE, kernel)

        edge = cv2.Canny(
            closed, CANNY_PARAMS["lower_threshold"], CANNY_PARAMS["upper_threshold"]
        )

        if config.outputs.show_image_level >= 5:
            InteractionUtils.show("edge", edge, config=config)

        # findContours returns outer boundaries in CW and inner ones, ACW.
        cnts = ImageUtils.grab_contours(
            cv2.findContours(edge, cv2.RETR_LIST, cv2.CHAIN_APPROX_SIMPLE)
        )
        # convexHull to resolve disordered curves due to noise
        cnts = [cv2.convexHull(c) for c in cnts]
        cnts = sorted(cnts, key=cv2.contourArea, reverse=True)[:5]
        sheet = []
        for c in cnts:
            if cv2.contourArea(c) < MIN_PAGE_AREA_THRESHOLD:
                continue
            peri = cv2.arcLength(c, True)
            approx = cv2.approxPolyDP(
                c, epsilon=APPROX_POLY_EPSILON_FACTOR * peri, closed=True
            )
            if validate_rect(approx):
                sheet = np.reshape(approx, (4, -1))
                cv2.drawContours(
                    image,
                    [approx],
                    -1,
                    DEFAULT_CONTOUR_COLOR,
                    DEFAULT_CONTOUR_LINE_WIDTH,
                )
                cv2.drawContours(
                    edge,
                    [approx],
                    -1,
                    DEFAULT_CONTOUR_FILL_COLOR,
                    DEFAULT_CONTOUR_FILL_WIDTH,
                )
                break

        return sheet

    def check_with_fallback(self, image, sheet):
        """The regular result stands unless it is missing, or the robust search finds
        a page that stands out from its surroundings far more clearly."""
        fallback = self.find_page_fallback(image)
        if len(fallback) == 0:
            return sheet
        if len(sheet) == 0:
            logger.warning("Page found by the robust fallback search.")
            return fallback
        blurred = cv2.GaussianBlur(image, (5, 5), 0)
        if self.page_score(blurred, fallback) > (
            PAGE_FALLBACK_OVERRIDE_SCORE_FACTOR * self.page_score(blurred, sheet)
        ):
            logger.warning("Page replaced by the robust fallback search.")
            return fallback
        return sheet

    @staticmethod
    def page_score(blurred, quad):
        """Size times brightness contrast to the surroundings; 0 if not page-like"""
        quad = np.asarray(quad).reshape(4, 2)
        contrast = CropPage.page_contrast(blurred, quad)
        if contrast < PAGE_FALLBACK_MIN_CONTRAST:
            return 0.0
        return contrast * cv2.contourArea(quad.reshape(-1, 1, 2).astype(np.float32))

    def find_page_fallback(self, image):
        """Finds the page as the best 4-corner blob in a few differently
        illuminated/thresholded views of the image. Returns 4 points or []."""
        h, w = image.shape[:2]
        blurred = cv2.GaussianBlur(image, (5, 5), 0)
        block = (min(h, w) // 3) | 1
        masks = [
            cv2.threshold(blurred, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)[1],
            cv2.threshold(
                CLAHE_HELPER.apply(blurred), 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU
            )[1],
            cv2.adaptiveThreshold(
                blurred,
                255,
                cv2.ADAPTIVE_THRESH_GAUSSIAN_C,
                cv2.THRESH_BINARY,
                block,
                0,
            ),
        ]
        kernel = cv2.getStructuringElement(cv2.MORPH_RECT, self.morph_kernel)
        best, best_score = [], 0
        for mask in masks:
            # printed text/bubbles punch holes in the page: close them, drop specks
            mask = cv2.morphologyEx(mask, cv2.MORPH_CLOSE, kernel, iterations=2)
            mask = cv2.morphologyEx(mask, cv2.MORPH_OPEN, kernel)
            cnts = ImageUtils.grab_contours(
                cv2.findContours(mask, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
            )
            for c in sorted(cnts, key=cv2.contourArea, reverse=True)[:3]:
                area = cv2.contourArea(c)
                if not (
                    PAGE_FALLBACK_MIN_AREA_RATIO * h * w
                    <= area
                    <= PAGE_FALLBACK_MAX_AREA_RATIO * h * w
                ):
                    continue
                quad = self.contour_to_quad(c)
                if quad is None:
                    continue
                # the page is big and stands out from its surroundings
                score = self.page_score(blurred, quad)
                if score > best_score:
                    best, best_score = quad, score
        return best

    @staticmethod
    def page_contrast(image, quad):
        """Mean brightness inside the quad minus outside: a page is brighter than
        what surrounds it. -255 if there is no surrounding."""
        inside = np.zeros(image.shape[:2], dtype=np.uint8)
        cv2.fillConvexPoly(inside, quad.astype(np.int32), 255)
        if inside.all() or not inside.any():
            return -255.0
        return float(
            cv2.mean(image, mask=inside)[0] - cv2.mean(image, mask=255 - inside)[0]
        )

    @staticmethod
    def contour_to_quad(contour):
        hull = cv2.convexHull(contour)
        peri = cv2.arcLength(hull, True)
        candidates = []
        for factor in PAGE_FALLBACK_EPSILON_FACTORS:
            approx = cv2.approxPolyDP(hull, epsilon=factor * peri, closed=True)
            if len(approx) == 4:
                candidates.append(approx.reshape(4, 2))
                break
        box = cv2.boxPoints(cv2.minAreaRect(hull))
        if cv2.contourArea(hull) >= PAGE_FALLBACK_MIN_RECT_FILL * cv2.contourArea(box):
            candidates.append(box)
        for quad in candidates:
            if ImageUtils.is_valid_quad(
                quad,
                max_cosine=PAGE_FALLBACK_MAX_COSINE,
                side_ratio=PAGE_FALLBACK_SIDE_RATIO,
            ):
                return np.round(quad).astype(np.int32)
        return None
