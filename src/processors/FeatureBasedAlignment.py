"""
Image based feature alignment
Credits: https://www.learnopencv.com/image-alignment-feature-based-using-opencv-c-python/
"""

import cv2
import numpy as np

from src.constants.image_processing import (
    ALIGNMENT_AREA_RATIO_RANGE,
    ALIGNMENT_MIN_INLIERS,
    ALIGNMENT_RANSAC_REPROJ_THRESHOLD,
    ALIGNMENT_RATIO_TEST,
    DEFAULT_GOOD_MATCH_PERCENT,
    DEFAULT_MAX_FEATURES,
)
from src.logger import logger
from src.processors.interfaces.ImagePreprocessor import ImagePreprocessor
from src.utils.image import ImageUtils
from src.utils.interaction import InteractionUtils


class FeatureBasedAlignment(ImagePreprocessor):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        options = self.options
        config = self.tuning_config

        # process reference image
        self.ref_path = self.relative_dir.joinpath(options["reference"])
        ref_img = cv2.imread(str(self.ref_path), cv2.IMREAD_GRAYSCALE)
        self.ref_img = ImageUtils.resize_util(
            ref_img,
            config.dimensions.processing_width,
            config.dimensions.processing_height,
        )
        # get options with defaults
        self.max_features = int(options.get("maxFeatures", DEFAULT_MAX_FEATURES))
        self.good_match_percent = options.get(
            "goodMatchPercent", DEFAULT_GOOD_MATCH_PERCENT
        )
        self.transform_2_d = options.get("2d", False)
        # Extract keypoints and description of source image
        self.orb = cv2.ORB_create(self.max_features)
        self.to_keypoints, self.to_descriptors = self.orb.detectAndCompute(
            self.ref_img, None
        )
        # AKAZE reference features are computed on first use (fallback only)
        self.akaze, self.akaze_reference = None, None

    def __str__(self):
        return self.ref_path.name

    def exclude_files(self):
        return [self.ref_path]

    def apply_filter(self, image, _file_path):
        config = self.tuning_config
        # Convert images to grayscale
        # im1Gray = cv2.cvtColor(im1, cv2.COLOR_BGR2GRAY)
        # im2Gray = cv2.cvtColor(im2, cv2.COLOR_BGR2GRAY)

        image = cv2.normalize(image, 0, 255, norm_type=cv2.NORM_MINMAX)

        # Detect ORB features and compute descriptors.
        from_keypoints, from_descriptors = self.orb.detectAndCompute(image, None)

        # Match features.
        matcher = cv2.DescriptorMatcher_create(
            cv2.DESCRIPTOR_MATCHER_BRUTEFORCE_HAMMING
        )

        # create BFMatcher object (alternate matcher)
        # matcher = cv2.BFMatcher(cv2.NORM_HAMMING, crossCheck=True)

        matches = (
            []
            if from_descriptors is None or self.to_descriptors is None
            else np.array(matcher.match(from_descriptors, self.to_descriptors, None))
        )

        # Sort matches by score
        matches = sorted(matches, key=lambda x: x.distance, reverse=False)

        # Remove not so good matches
        num_good_matches = int(len(matches) * self.good_match_percent)
        matches = matches[:num_good_matches]

        # Draw top matches
        if config.outputs.show_image_level > 2:
            im_matches = cv2.drawMatches(
                image, from_keypoints, self.ref_img, self.to_keypoints, matches, None
            )
            InteractionUtils.show("Aligning", im_matches, resize=True, config=config)

        # Extract location of good matches
        points1 = np.zeros((len(matches), 2), dtype=np.float32)
        points2 = np.zeros((len(matches), 2), dtype=np.float32)

        for i, match in enumerate(matches):
            points1[i, :] = from_keypoints[match.queryIdx].pt
            points2[i, :] = self.to_keypoints[match.trainIdx].pt

        # Find homography
        height, width = self.ref_img.shape
        matrix, inliers = self.estimate_transform(points1, points2)
        if not self.is_trusted(matrix, inliers, image):
            logger.warning(
                f"ORB alignment not reliable ({inliers} inliers), trying AKAZE: {_file_path}"
            )
            matrix, inliers = self.estimate_transform_akaze(image)
            if not self.is_trusted(matrix, inliers, image):
                logger.warning(
                    f"Alignment skipped, no reliable match with the reference "
                    f"({inliers} inliers): {_file_path}"
                )
                return image
        if self.transform_2_d:
            return cv2.warpAffine(image, matrix, (width, height))
        return cv2.warpPerspective(image, matrix, (width, height))

    def estimate_transform(self, points1, points2, reproj_threshold=None):
        """RANSAC estimate of the transform mapping points1 onto points2.
        Returns (matrix or None, inlier count)."""
        if len(points1) < 4:
            return None, 0
        if self.transform_2_d:
            matrix, mask = cv2.estimateAffine2D(points1, points2)
        elif reproj_threshold is None:
            matrix, mask = cv2.findHomography(points1, points2, cv2.RANSAC)
        else:
            matrix, mask = cv2.findHomography(
                points1, points2, cv2.RANSAC, reproj_threshold
            )
        return matrix, 0 if mask is None else int(mask.sum())

    def is_trusted(self, matrix, inliers, image):
        return (
            matrix is not None
            and inliers >= ALIGNMENT_MIN_INLIERS
            and ImageUtils.is_sane_transform(
                matrix, image.shape, ALIGNMENT_AREA_RATIO_RANGE
            )
        )

    def estimate_transform_akaze(self, image):
        """Fallback: AKAZE features, Lowe's ratio test, RANSAC with a tight threshold"""
        if self.akaze_reference is None:
            self.akaze = cv2.AKAZE_create()
            self.akaze_reference = self.akaze.detectAndCompute(self.ref_img, None)
        to_keypoints, to_descriptors = self.akaze_reference
        from_keypoints, from_descriptors = self.akaze.detectAndCompute(image, None)
        if (
            from_descriptors is None
            or to_descriptors is None
            or len(from_keypoints) < 2
            or len(to_keypoints) < 2
        ):
            return None, 0
        pairs = cv2.BFMatcher(cv2.NORM_HAMMING).knnMatch(
            from_descriptors, to_descriptors, k=2
        )
        good = [
            pair[0]
            for pair in pairs
            if len(pair) == 2
            and pair[0].distance < ALIGNMENT_RATIO_TEST * pair[1].distance
        ]
        points1 = np.float32([from_keypoints[m.queryIdx].pt for m in good])
        points2 = np.float32([to_keypoints[m.trainIdx].pt for m in good])
        return self.estimate_transform(
            points1, points2, ALIGNMENT_RANSAC_REPROJ_THRESHOLD
        )
