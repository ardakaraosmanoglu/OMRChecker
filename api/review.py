"""
Manual-review flags for OMR results.

Post-processing done purely on the adapter output. Low-confidence flags are only
produced when the result carries ``confidence`` (sheet level, 0..1, higher is
better) and/or ``field_confidence`` (field level). A field entry is either what the
core emits, ``{confidence, status, bubbles}``, or a bare number. The core's
``status`` decides the flag (ambiguous / low_confidence / blank_low_conf ->
low_confidence, multi_marked -> multi_marked); a bare number is compared with the
review threshold (default: the core's LOW_CONFIDENCE_THRESHOLD).

Added to every result:
    review: {
        needs_review: bool,
        reasons: [str],              # multi_marked | incomplete_field
                                     # | low_confidence | processing_error
                                     # (+ marker_not_found | invalid_image)
        threshold: float,
        confidence: float | None,    # sheet level, when available
        fields: {field: {value, flag, flags, confidence, status}},
    }
Batch results additionally get ``review_count`` and ``review_queue``.
"""

import logging

from api.utils import DEFAULT_REVIEW_THRESHOLD, env_float
from src.constants.common import FIELD_STATUS_MULTI_MARKED, FIELD_STATUS_OK
from src.utils.parsing import parse_fields

LOGGER = logging.getLogger(__name__)

FLAG_OK = "ok"
FLAG_MULTI = "multi_marked"
FLAG_EMPTY = "empty"
FLAG_LOW = "low_confidence"

# The adapter only reports failures as fixed English text; map the known ones to a
# code + safe message. Everything else stays generic so exception text (which can
# carry file paths) never reaches the client.
# ponytail: prefix matching on adapter text; lasting fix is the adapter returning
# ``error_code`` itself (wave 2).
_ADAPTER_ERRORS = (
    ("Preprocessing failed", "marker_not_found", "Corner markers not found in image"),
    ("Failed to decode image", "invalid_image", "Image could not be decoded"),
)
_KNOWN_CODES = {code for _, code, _ in _ADAPTER_ERRORS}

# Most severe first; decides the single ``flag`` reported per field
_FLAG_PRIORITY = (FLAG_MULTI, FLAG_LOW, FLAG_EMPTY)


def _is_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _field_conf_entry(entry):
    """core entry or bare number -> (confidence | None, status | None)"""
    if isinstance(entry, dict):
        conf = entry.get("confidence")
        status = entry.get("status")
        return (
            conf if _is_number(conf) else None,
            status if isinstance(status, str) else None,
        )
    return (entry if _is_number(entry) else None), None


def _label_groups(template_data):
    """customLabels of the template -> {concatenated field: [raw columns]}"""
    groups = {}
    custom_labels = (template_data or {}).get("customLabels")
    if not isinstance(custom_labels, dict):
        return groups
    for name, labels in custom_labels.items():
        try:
            groups[name] = parse_fields(name, labels)
        except Exception:  # template already validated; never fail the request
            continue
    return groups


def _field_review(field, value, raw, columns, field_conf, threshold):
    """Flags/confidence of one (possibly concatenated) field"""
    flags = []
    col_values = [raw.get(col, value) for col in columns] if raw else [value]

    # ponytail: a column with >1 character means several bubbles were read as
    # marked; breaks for templates with multi-character bubbleValues.
    if any(isinstance(v, str) and len(v) > 1 for v in col_values):
        flags.append(FLAG_MULTI)
    if any(not str(v).strip() for v in col_values):
        flags.append(FLAG_EMPTY)

    entries = [
        _field_conf_entry(field_conf.get(c)) for c in dict.fromkeys([field, *columns])
    ]
    confs = [conf for conf, _ in entries if conf is not None]
    confidence = min(confs) if confs else None
    statuses = [status for _, status in entries if status]
    if statuses:
        # The core classified the strip(s): its status wins over our threshold
        bad = [st for st in statuses if st != FIELD_STATUS_OK]
        if FIELD_STATUS_MULTI_MARKED in bad and FLAG_MULTI not in flags:
            flags.append(FLAG_MULTI)
        if any(st != FIELD_STATUS_MULTI_MARKED for st in bad):
            flags.append(FLAG_LOW)
        status = bad[0] if bad else FIELD_STATUS_OK
    else:
        status = None
        if confidence is not None and confidence < threshold:
            flags.append(FLAG_LOW)

    primary = next((f for f in _FLAG_PRIORITY if f in flags), FLAG_OK)
    entry = {
        "value": value,
        "flag": primary,
        "flags": flags,
        "confidence": confidence,
    }
    if status:
        entry["status"] = status  # core classification, absent for bare numbers
    return entry


def build_review(result, groups=None, threshold=None):
    """Build the ``review`` block for one result dict"""
    threshold = (
        env_float("OMR_REVIEW_THRESHOLD", DEFAULT_REVIEW_THRESHOLD, 0, 1)
        if threshold is None
        else threshold
    )
    review = {
        "needs_review": False,
        "reasons": [],
        "threshold": threshold,
        "confidence": None,
        "fields": {},
    }

    if result.get("status") != "success":
        review["needs_review"] = True
        review["reasons"] = ["processing_error"]
        code = result.get("error_code")
        if code in _KNOWN_CODES:
            review["reasons"].append(code)
        return review

    groups = groups or {}
    response = result.get("response") or {}
    raw = result.get("raw_response") or {}
    field_conf = result.get("field_confidence")
    field_conf = field_conf if isinstance(field_conf, dict) else {}
    sheet_conf = result.get("confidence")
    if _is_number(sheet_conf):
        review["confidence"] = sheet_conf

    reasons = set()
    for field, value in response.items():
        columns = groups.get(field, [field])
        entry = _field_review(field, value, raw, columns, field_conf, threshold)
        review["fields"][field] = entry
        if FLAG_MULTI in entry["flags"]:
            reasons.add(FLAG_MULTI)
        if FLAG_LOW in entry["flags"]:
            reasons.add(FLAG_LOW)
        # Blank answers are normal; a blank column in a multi-column field
        # (phone number, roll...) is most likely a failed read.
        if FLAG_EMPTY in entry["flags"] and field in groups:
            reasons.add("incomplete_field")

    if (result.get("metadata") or {}).get("multi_marked"):
        reasons.add(FLAG_MULTI)
    if review["confidence"] is not None and review["confidence"] < threshold:
        reasons.add(FLAG_LOW)

    review["reasons"] = sorted(reasons)
    review["needs_review"] = bool(reasons)
    return review


def annotate_review(result, template_data=None, threshold=None):
    """Add ``review`` (and batch ``review_queue``) to a single/batch result"""
    groups = _label_groups(template_data)

    if isinstance(result.get("results"), list):
        queue = []
        for item in result["results"]:
            _annotate_one(item, groups, threshold)
            if item["review"]["needs_review"]:
                queue.append(
                    {
                        "file_name": item.get("file_name"),
                        "reasons": item["review"]["reasons"],
                    }
                )
        result["review_count"] = len(queue)
        result["review_queue"] = queue
    else:
        _annotate_one(result, groups, threshold)
    return result


def _annotate_one(item, groups, threshold):
    if item.get("status") == "error":
        raw_message = str(item.get("message") or "")
        code, message = "processing_failed", "Image could not be processed"
        for prefix, known_code, known_message in _ADAPTER_ERRORS:
            if raw_message.startswith(prefix):
                code, message = known_code, known_message
                break
        item.setdefault("error_code", code)
        # Adapter messages can carry OpenCV build paths; log them, don't echo them
        LOGGER.warning(
            "Processing failed for %s: %s", item.get("file_name"), raw_message
        )
        item["message"] = message
    item["review"] = build_review(item, groups, threshold)
