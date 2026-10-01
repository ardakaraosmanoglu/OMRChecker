"""
Utility functions for Flask API
"""

import base64
import json
import logging
import math
import os
import re
from io import BytesIO, StringIO

import cv2
import numpy as np
import pandas as pd
from flask import send_file
from werkzeug.utils import secure_filename

from src.constants.common import LOW_CONFIDENCE_THRESHOLD

LOGGER = logging.getLogger(__name__)
MAX_SCHEMA_ERRORS = 20
ALLOWED_IMAGE_EXTENSIONS = {"png", "jpg", "jpeg"}
ALLOWED_JSON_EXTENSIONS = {"json"}


def allowed_file(filename, extensions=None):
    """
    Check if file has allowed extension

    Args:
        filename: Name of the file
        extensions: Set of allowed extensions (default: ALLOWED_IMAGE_EXTENSIONS)

    Returns:
        Boolean indicating if file is allowed
    """
    if extensions is None:
        extensions = ALLOWED_IMAGE_EXTENSIONS

    return "." in filename and filename.rsplit(".", 1)[1].lower() in extensions


def _page_pixels(dimensions):
    """Width x height of a [w, h] pageDimensions, 0 when it is not two numbers"""
    if (
        isinstance(dimensions, list)
        and len(dimensions) == 2
        and all(
            isinstance(d, (int, float)) and not isinstance(d, bool) for d in dimensions
        )
    ):
        return max(dimensions[0], 0) * max(dimensions[1], 0)
    return 0


def _count_fields(field_labels, limit):
    """Number of labels in a fieldLabels list, counted without expanding ranges

    Returns limit + 1 as soon as the total passes limit, so a label like
    "q1..100000000" is never turned into a list.
    """
    from src.schemas.constants import FIELD_STRING_REGEX_GROUPS

    total = 0
    for label in field_labels if isinstance(field_labels, list) else []:
        if not isinstance(label, str):
            continue  # the schema reports it
        # fullmatch like the schema's ^...$: findall is unanchored and O(n^2) on
        # long labels containing a dot. The schema's "$" also accepts one trailing
        # newline, which fullmatch does not, so strip it or the limit is bypassed
        match = (
            re.fullmatch(FIELD_STRING_REGEX_GROUPS, label.removesuffix("\n"))
            if "." in label
            else None
        )
        if match:
            try:
                start, end = int(match.group(2)), int(match.group(3))
            except ValueError:  # digit string past Python's int limit
                return limit + 1
            total += max(end - start + 1, 0)
        else:
            total += 1
        if total > limit:
            return limit + 1
    return total


def validate_template_json(template_data, return_details=False):
    """
    Validate template JSON structure

    Args:
        template_data: Dictionary with template configuration
        return_details: If True, return detailed validation results

    Returns:
        Boolean (if return_details=False) or dict with validation results
    """
    from copy import deepcopy

    from src.defaults import TEMPLATE_DEFAULTS
    from src.schemas import SCHEMA_VALIDATORS
    from src.utils.parsing import OVERRIDE_MERGER

    errors = []
    warnings = []

    if not isinstance(template_data, dict):
        errors.append("Template must be a JSON object")
    else:
        # Same flow as the CLI: user template is merged over the defaults first
        merged = OVERRIDE_MERGER.merge(deepcopy(TEMPLATE_DEFAULTS), template_data)
        schema_errors = sorted(
            SCHEMA_VALIDATORS["template"].iter_errors(merged),
            key=lambda e: list(map(str, e.path)),
        )
        if schema_errors:
            # Same schema as the CLI, but as "path: message" instead of a console table
            errors.extend(
                f"{'.'.join(map(str, e.path)) or 'template'}: {e.message}"
                for e in schema_errors[:MAX_SCHEMA_ERRORS]
            )

            # Additional checks
            if "pageDimensions" not in template_data:
                errors.append("Missing 'pageDimensions'")

            if "bubbleDimensions" not in template_data:
                errors.append("Missing 'bubbleDimensions'")

            if not template_data.get("fieldBlocks"):
                errors.append("Missing or empty 'fieldBlocks'")

        field_blocks = template_data.get("fieldBlocks")
        if isinstance(field_blocks, dict):
            for block_name, block_config in field_blocks.items():
                if not isinstance(block_config, dict):
                    errors.append(f"Block '{block_name}' must be an object")
                    continue
                # Either fieldType OR (bubbleValues + direction) is required
                has_field_type = "fieldType" in block_config
                has_custom_values = (
                    "bubbleValues" in block_config and "direction" in block_config
                )
                if not has_field_type and not has_custom_values:
                    errors.append(
                        f"Block '{block_name}' missing 'fieldType' or 'bubbleValues'+'direction'"
                    )

                if "origin" not in block_config:
                    errors.append(f"Block '{block_name}' missing 'origin'")

                if "fieldLabels" not in block_config:
                    warnings.append(f"Block '{block_name}' missing 'fieldLabels'")

        # Per-block checks add entries too: cap the whole list, not just the schema part
        del errors[MAX_SCHEMA_ERRORS:], warnings[MAX_SCHEMA_ERRORS:]

        # The pipeline resizes the page to pageDimensions, so this sizes its buffers
        page_pixels = _page_pixels(template_data.get("pageDimensions"))
        limit = env_int("OMR_MAX_IMAGE_PIXELS", DEFAULT_MAX_IMAGE_PIXELS)
        if page_pixels > limit:
            errors.append(
                f"pageDimensions: {template_data['pageDimensions']} is too large; "
                f"maximum is {limit} pixels"
            )

    if isinstance(template_data, dict):
        field_blocks = template_data.get("fieldBlocks")
        max_fields = env_int("OMR_MAX_TEMPLATE_FIELDS", DEFAULT_MAX_TEMPLATE_FIELDS)
        total_fields = 0
        for block in field_blocks.values() if isinstance(field_blocks, dict) else []:
            if isinstance(block, dict):
                total_fields += _count_fields(block.get("fieldLabels"), max_fields)
        if total_fields > max_fields:
            errors.append(
                f"fieldBlocks: too many fields; maximum is {max_fields} in total"
            )
        for processor in template_data.get("preProcessors") or []:
            # Reads an image from a server path; an upload cannot supply one
            if isinstance(processor, dict) and processor.get("name") == (
                "FeatureBasedAlignment"
            ):
                errors.append("FeatureBasedAlignment is not supported over the API")

    if return_details:
        return {"valid": len(errors) == 0, "errors": errors, "warnings": warnings}

    return len(errors) == 0


def validate_config_json(config_data):
    """
    Validate config JSON structure

    Args:
        config_data: Dictionary with config parameters

    Returns:
        Boolean indicating if config is valid
    """
    try:
        # Basic validation - config is optional so just check structure
        if not isinstance(config_data, dict):
            return False

        return True

    except Exception:
        return False


def numpy_to_base64(image_array):
    """
    Convert numpy array image to base64 string

    Args:
        image_array: Numpy array representing image

    Returns:
        Base64 encoded string
    """
    # Encode image to PNG format
    _, buffer = cv2.imencode(".png", image_array)

    # Convert to base64
    base64_str = base64.b64encode(buffer).decode("utf-8")

    return base64_str


def base64_to_numpy(base64_str):
    """
    Convert base64 string to numpy array image

    Args:
        base64_str: Base64 encoded image string

    Returns:
        Numpy array representing image
    """
    # Decode base64
    image_bytes = base64.b64decode(base64_str)

    # Convert to numpy array
    nparr = np.frombuffer(image_bytes, np.uint8)

    # Decode image
    image = cv2.imdecode(nparr, cv2.IMREAD_COLOR)

    return image


def bytes_to_numpy(image_bytes):
    """
    Convert bytes to numpy array image

    Args:
        image_bytes: Image data as bytes

    Returns:
        Numpy array representing image (grayscale)
    """
    # Convert to numpy array
    nparr = np.frombuffer(image_bytes, np.uint8)

    # Decode image as GRAYSCALE to match original OMRChecker behavior
    image = cv2.imdecode(nparr, cv2.IMREAD_GRAYSCALE)

    return image


def create_csv_response(result_data):
    """
    Create CSV file response from result data

    Args:
        result_data: Dictionary with processing results

    Returns:
        Flask send_file response with CSV
    """
    # Convert results to DataFrame
    if "results" in result_data:
        # Batch results
        df = pd.DataFrame(result_data["results"])
    else:
        # Single result
        df = pd.DataFrame(
            [
                {
                    "file_name": result_data.get("file_name", "unknown"),
                    "status": result_data.get("status", "success"),
                    **result_data.get("response", {}),
                }
            ]
        )

    # Create CSV in memory
    output = StringIO()
    df.to_csv(output, index=False)
    output.seek(0)

    # Convert to bytes
    csv_bytes = BytesIO(output.getvalue().encode("utf-8"))

    return send_file(
        csv_bytes,
        mimetype="text/csv",
        as_attachment=True,
        download_name="omr_results.csv",
    )


def get_default_config():
    """
    Get default configuration

    Returns:
        Dictionary with default config values
    """
    return {
        "dimensions": {
            "display_width": 1240,
            "display_height": 1754,
            "processing_height": 1754,
            "processing_width": 1240,
        },
        # Phone photos: tuned on samples/edge_cases (mobile accuracy 78.7% -> 86.2%)
        # with MIN_JUMP 10 / CONFIDENT_SURPLUS 5. ponytail: 26 pages with provisional
        # labels, re-tune once human-verified labels exist.
        "threshold_params": {"MIN_JUMP": 8, "CONFIDENT_SURPLUS": 15},
        "outputs": {
            "filter_out_multimarked_files": False,
            "show_image_level": 0,  # Disable image display for API
        },
    }


def get_default_template():
    """
    Get default template structure (for reference)

    Returns:
        Dictionary with minimal template structure
    """
    return {
        "pageDimensions": [1240, 1754],
        "bubbleDimensions": [18, 18],
        "preProcessors": [],
        "fieldBlocks": {},
    }


# ---------------------------------------------------------------------------
# Error model, env settings and upload/input validation
# ---------------------------------------------------------------------------

DEFAULT_MAX_IMAGES = 100
DEFAULT_MAX_TEMPLATE_FIELDS = 2000  # ~10x the largest sample template (207)
DEFAULT_MAX_IMAGE_PIXELS = 50_000_000  # 50 MP; a 20000x20000 PNG is ~425 KB
# Only used for bare numeric confidences (sheet level); core field entries carry
# their own status, classified against this same constant
DEFAULT_REVIEW_THRESHOLD = LOW_CONFIDENCE_THRESHOLD

# Leading bytes of the only formats we accept (extension alone is never trusted)
IMAGE_SIGNATURES = (b"\xff\xd8\xff", b"\x89PNG\r\n\x1a\n")

_TRUE_VALUES = {"true", "1", "yes", "on"}
_FALSE_VALUES = {"false", "0", "no", "off", ""}


class ApiError(Exception):
    """Client-facing error rendered as {status, error_code, message}"""

    def __init__(self, status_code, error_code, message, details=None):
        super().__init__(message)
        self.status_code = status_code
        self.error_code = error_code
        self.message = message
        self.details = details


def error_body(error_code, message, details=None):
    """Uniform JSON error body"""
    body = {"status": "error", "error_code": error_code, "message": message}
    if details:
        body["details"] = details
    return body


def env_int(name, default):
    """Read a positive int from the environment, falling back on bad values"""
    try:
        value = int(os.environ.get(name, default))
    except (TypeError, ValueError):
        return default
    return value if value > 0 else default


def env_float(name, default, low=None, high=None):
    """Read a finite float (optionally within low..high) from the environment"""
    try:
        value = float(os.environ.get(name, default))
    except (TypeError, ValueError):
        return default
    in_range = (low is None or value >= low) and (high is None or value <= high)
    if not math.isfinite(value) or not in_range:
        LOGGER.warning("Ignoring %s=%r: out of range, using %s", name, value, default)
        return default
    return value


def parse_bool(value, name, default=False):
    """Strictly parse a boolean option; anything unknown is a 400"""
    if value is None:
        return default
    if isinstance(value, bool):
        return value
    text = str(value).strip().lower()
    if text in _TRUE_VALUES:
        return True
    if text in _FALSE_VALUES:
        return False
    raise ApiError(400, "invalid_parameter", f"'{name}' must be a boolean (true/false)")


def load_json_bytes(raw, what):
    """Decode uploaded/posted bytes into a JSON object"""
    if not raw or not raw.strip():
        raise ApiError(400, "empty_file", f"{what} is empty")
    try:
        data = json.loads(raw.decode("utf-8-sig"))
    except ValueError:  # bad UTF-8, bad JSON, or an int over the 4300 digit limit
        raise ApiError(400, "invalid_json", f"{what} is not valid JSON") from None
    if not isinstance(data, dict):
        raise ApiError(400, "invalid_json", f"{what} must be a JSON object")
    return data


def _check_pixel_limit(data, what):
    """Reject decompression bombs from the header, before any pixel is decoded"""
    from PIL import Image  # matplotlib dependency; open() only parses the header

    try:
        with Image.open(BytesIO(data)) as img:
            width, height = img.size
    except Exception:
        raise ApiError(
            400, "invalid_image", f"Uploaded {what} is corrupt and cannot be decoded"
        )
    limit = env_int("OMR_MAX_IMAGE_PIXELS", DEFAULT_MAX_IMAGE_PIXELS)
    if width * height > limit:
        raise ApiError(
            400,
            "invalid_image",
            f"Uploaded {what} is too large ({width}x{height}); "
            f"maximum is {limit} pixels",
        )


def read_image_upload(file_storage, what="image"):
    """
    Read and verify an uploaded image: extension allow-list, non-empty,
    JPEG/PNG signature and a real cv2 decode.

    Returns:
        Tuple (bytes, sanitized file name)
    """
    filename = file_storage.filename or ""
    if not filename:
        raise ApiError(400, "invalid_image", f"Uploaded {what} has no file name")
    if not allowed_file(filename):
        raise ApiError(
            400,
            "invalid_file_type",
            f"Invalid {what} file type. Allowed: png, jpg, jpeg",
        )

    data = file_storage.read()
    if not data:
        raise ApiError(400, "empty_file", f"Uploaded {what} is empty")
    if not data.startswith(IMAGE_SIGNATURES):
        raise ApiError(
            400, "invalid_image", f"Uploaded {what} is not a valid PNG/JPEG image"
        )
    _check_pixel_limit(data, what)
    try:
        decoded = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_GRAYSCALE)
    except cv2.error:
        decoded = None
    if decoded is None:
        raise ApiError(
            400, "invalid_image", f"Uploaded {what} is corrupt and cannot be decoded"
        )

    # Only the sanitized name is ever echoed back or passed to the pipeline
    ext = filename.rsplit(".", 1)[1].lower()
    safe_name = secure_filename(filename)
    if not safe_name or "." not in safe_name:
        safe_name = f"image.{ext}"
    return data, safe_name


def unique_names(names):
    """Make file names unique so review queue entries stay unambiguous"""
    used = set()
    result = []
    for name in names:
        candidate, count = name, 0
        while candidate in used:  # also avoids clashing with an earlier "a_1.png"
            count += 1
            stem, dot, ext = name.rpartition(".")
            candidate = f"{stem}_{count}.{ext}" if dot else f"{name}_{count}"
        used.add(candidate)
        result.append(candidate)
    return result


def resolve_allowed_directory(directory):
    """
    Resolve a client-supplied directory against OMR_ALLOWED_DIR.

    Directory mode is disabled unless OMR_ALLOWED_DIR is set. The resolved
    real path (symlinks followed) must stay inside that root.
    """
    root = os.environ.get("OMR_ALLOWED_DIR", "").strip()
    if not root:
        raise ApiError(
            403,
            "directory_mode_disabled",
            "Directory mode is disabled. Upload files as multipart/form-data.",
        )
    if not isinstance(directory, str) or not directory.strip():
        raise ApiError(400, "invalid_parameter", "'directory' must be a string")

    try:
        root = os.path.realpath(root)
        # An absolute client path replaces root in join(); containment is checked below
        resolved = os.path.realpath(os.path.join(root, directory))
        inside = os.path.commonpath([root, resolved]) == root
    except ValueError:
        raise ApiError(400, "invalid_parameter", "Invalid directory path") from None

    if not inside:
        raise ApiError(
            403, "directory_not_allowed", "Directory is outside the allowed root"
        )
    if not os.path.isdir(resolved):
        raise ApiError(404, "directory_not_found", "Directory not found")
    return resolved
