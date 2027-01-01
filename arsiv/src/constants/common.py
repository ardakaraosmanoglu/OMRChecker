"""

 OMRChecker

 Author: Udayraj Deshmukh
 Github: https://github.com/Udayraj123

"""
from dotmap import DotMap

# Filenames
TEMPLATE_FILENAME = "template.json"
EVALUATION_FILENAME = "evaluation.json"
CONFIG_FILENAME = "config.json"

FIELD_LABEL_NUMBER_REGEX = r"([^\d]+)(\d*)"
#
ERROR_CODES = DotMap(
    {
        "MULTI_BUBBLE_WARN": 1,
        "NO_MARKER_ERR": 2,
    },
    _dynamic=False,
)

FIELD_TYPES = {
    "QTYPE_INT": {
        "bubbleValues": ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
        "direction": "vertical",
    },
    "QTYPE_INT_FROM_1": {
        "bubbleValues": ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
        "direction": "vertical",
    },
    "QTYPE_MCQ4": {"bubbleValues": ["A", "B", "C", "D"], "direction": "horizontal"},
    "QTYPE_MCQ5": {
        "bubbleValues": ["A", "B", "C", "D", "E"],
        "direction": "horizontal",
    },
    #
    # You can create and append custom field types here-
    #
}

# TODO: move to interaction.py
TEXT_SIZE = 0.95
CLR_BLACK = (50, 150, 150)
CLR_WHITE = (250, 250, 250)
CLR_GRAY = (130, 130, 130)
CLR_DARK_GRAY = (100, 100, 100)

# TODO: move to config.json
GLOBAL_PAGE_THRESHOLD_WHITE = 200
GLOBAL_PAGE_THRESHOLD_BLACK = 100

# Bubble confidence = clip(|threshold - mean intensity| / CONFIDENCE_NORM, 0, 1)
# ponytail: linear in raw gray-level distance, not a calibrated probability, and it
# ignores per-sheet contrast. Upgrade path: scale by the sheet's marked/blank gap.
CONFIDENCE_NORM = 40
# Field confidence below this (or a strip that fell back to the global threshold)
# goes to manual review. ponytail: hand-picked, tune on the labelled benchmark.
LOW_CONFIDENCE_THRESHOLD = 0.25
# A bubble within this many gray levels of its threshold can flip on a tiny shift.
# ponytail: fixed gray-level margin; keep it <= LOW_CONFIDENCE_THRESHOLD * CONFIDENCE_NORM.
AMBIGUOUS_MARGIN = 6

# Field review statuses (manual review is flagged, answers are never auto-corrected)
FIELD_STATUS_OK = "ok"
FIELD_STATUS_MULTI_MARKED = "multi_marked"
FIELD_STATUS_AMBIGUOUS = "ambiguous"
FIELD_STATUS_BLANK_LOW_CONF = "blank_low_conf"
FIELD_STATUS_LOW_CONFIDENCE = "low_confidence"
