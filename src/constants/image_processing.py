"""
Constants for image processing operations across OMRChecker.
"""

# General Image Processing
DEFAULT_WHITE_COLOR = 255
DEFAULT_BLACK_COLOR = 0
DEFAULT_NORMALIZE_PARAMS = {"alpha": 0, "beta": 255}
DEFAULT_LINE_WIDTH = 2
DEFAULT_MARKER_LINE_WIDTH = 4
DEFAULT_CONTOUR_COLOR = (0, 255, 0)
DEFAULT_CONTOUR_LINE_WIDTH = 2
DEFAULT_CONTOUR_FILL_COLOR = (255, 255, 255)
DEFAULT_CONTOUR_FILL_WIDTH = 10
DEFAULT_BORDER_REMOVE = 5

DEFAULT_GAUSSIAN_BLUR_PARAMS_MARKER = {"kernel_size": (5, 5), "sigma_x": 0}

# CropPage constants
MIN_PAGE_AREA_THRESHOLD = 80000
MAX_COSINE_THRESHOLD = 0.35
DEFAULT_GAUSSIAN_BLUR_KERNEL = (3, 3)
PAGE_THRESHOLD_PARAMS = {"threshold_value": 200, "max_pixel_value": 255}
CANNY_PARAMS = {
    # lower_threshold: lower bound for Canny edge detection
    # upper_threshold: upper bound for Canny edge detection
    "lower_threshold": 185,
    "upper_threshold": 55,
}
APPROX_POLY_EPSILON_FACTOR = 0.025
# Fallback page search (used when the regular one finds no page or a clearly worse one)
PAGE_FALLBACK_MIN_AREA_RATIO = 0.15
PAGE_FALLBACK_MAX_AREA_RATIO = 0.95
PAGE_FALLBACK_EPSILON_FACTORS = (0.02, 0.03, 0.05)
PAGE_FALLBACK_MAX_COSINE = 0.5
PAGE_FALLBACK_SIDE_RATIO = (0.25, 4.0)
# a minAreaRect stands in for the page if it is filled at least this much
PAGE_FALLBACK_MIN_RECT_FILL = 0.85
# mean gray level the page must exceed its surroundings by
PAGE_FALLBACK_MIN_CONTRAST = 15
# the regular page is replaced if the fallback page scores this many times higher
PAGE_FALLBACK_OVERRIDE_SCORE_FACTOR = 1.3

# CropOnMarkers constants
QUADRANT_DIVISION = {"height_factor": 3, "width_factor": 2}
MARKER_RECTANGLE_COLOR = (150, 150, 150)
ERODE_RECT_COLOR = (50, 50, 50)
NORMAL_RECT_COLOR = (155, 155, 155)
EROSION_PARAMS = {"kernel_size": (5, 5), "iterations": 5}
# Fallback marker search (used only when the regular search fails): wider scale
# range, several candidates per quadrant, the best geometrically consistent 4 win.
MARKER_FALLBACK_SCALE_RANGE = (0.25, 1.25)
MARKER_FALLBACK_SCALE_STEP = 0.05
MARKER_FALLBACK_PEAKS_PER_SCALE = 2
MARKER_FALLBACK_CANDIDATES_PER_QUAD = 6
# the 4 markers must score at least this on average (per-marker: min_matching_threshold)
MARKER_FALLBACK_MEAN_SCORE = 0.45
# phone tilt: markers may differ in size by this factor along an edge, and
# (near marker size / far marker size) must follow the side-length ratio within it
MARKER_FALLBACK_SIZE_TOLERANCE = 1.35
MARKER_FALLBACK_MAX_COSINE = 0.5
# once the regular search found markers on some sheets, marker width / page side
# of a fallback result must stay within this factor of their median
MARKER_FALLBACK_RATIO_TOLERANCE = 1.3
# search radius for an estimated 4th marker, relative to the quad diagonal
MARKER_FALLBACK_MAX_DEFECT = 0.1
MARKER_FALLBACK_MIN_AREA_RATIO = 0.1

# FeatureBasedAlignment constants
DEFAULT_MAX_FEATURES = 500
DEFAULT_GOOD_MATCH_PERCENT = 0.15
# below this many RANSAC inliers a homography/affine is not trusted
ALIGNMENT_MIN_INLIERS = 12
ALIGNMENT_RANSAC_REPROJ_THRESHOLD = 3.0
ALIGNMENT_RATIO_TEST = 0.75
# the warped image corners may span this range of the reference area (and stay convex)
ALIGNMENT_AREA_RATIO_RANGE = (0.25, 4.0)

# Builtin processor constants
DEFAULT_MEDIAN_BLUR_KERNEL_SIZE = 5
DEFAULT_GAUSSIAN_BLUR_PARAMS = {"kernel_size": (3, 3), "sigma_x": 0}
