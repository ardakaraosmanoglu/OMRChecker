"""
API Routes for OMR Checker
Defines all REST API endpoints
"""

import json
import os
import time

from flask import Blueprint, jsonify, request

from api.review import annotate_review
from api.utils import (
    DEFAULT_MAX_IMAGES,
    ApiError,
    create_csv_response,
    env_int,
    load_json_bytes,
    parse_bool,
    read_image_upload,
    resolve_allowed_directory,
    unique_names,
    validate_config_json,
    validate_template_json,
)
from src.api_adapter import process_dir_for_api, process_omr_batch, process_omr_image

api_blueprint = Blueprint("api", __name__)

DEFAULTS_DIR = os.path.join(os.path.dirname(__file__), "defaults")


@api_blueprint.route("/omr/process", methods=["POST"])
def process_omr():
    """
    Process single or multiple OMR images

    Accepts:
        - File uploads (multipart/form-data):
            - image: OMR image file(s) (png/jpg, at most OMR_MAX_IMAGES)
            - template: template.json file or JSON in form field
            - config: config.json file or JSON in form field (optional)
            - marker: marker image file (optional)
        - Directory path (JSON, only when OMR_ALLOWED_DIR is set):
            - directory: path below OMR_ALLOWED_DIR

    Returns:
        - JSON response with detected answers and a ``review`` block
          (``review_count``/``review_queue`` for batches)
        - Optional: processed images as base64
        - Optional: CSV download
    """
    start_time = time.time()

    # Uploads are only held in memory, so there is no temp file to clean up
    if request.content_type and "multipart/form-data" in request.content_type:
        result = _process_file_upload()
    elif request.is_json:
        result = _process_directory_path()
    else:
        raise ApiError(
            400,
            "invalid_request_format",
            "Invalid request format. Use multipart/form-data for file uploads "
            "or JSON for directory path.",
        )

    result["processing_time"] = round(time.time() - start_time, 2)

    if request.args.get("format") == "csv" or request.form.get("format") == "csv":
        return create_csv_response(result)

    return jsonify(result), 200


def _read_json_part(files_key, form_key, default_name, what, required):
    """JSON object from an uploaded file, a form field or the api/defaults copy"""
    upload = request.files.get(files_key)
    if upload:
        return load_json_bytes(upload.read(), what)
    if form_key in request.form:
        return load_json_bytes(request.form[form_key].encode("utf-8"), what)

    default_path = os.path.join(DEFAULTS_DIR, default_name)
    if os.path.exists(default_path):
        with open(default_path, "rb") as f:
            return load_json_bytes(f.read(), what)
    if required:
        raise ApiError(
            400, "missing_template", f"No {what} provided and default not found"
        )
    return None


def _process_file_upload():
    """Handle file upload processing"""
    image_files = request.files.getlist("image")
    if not image_files:
        raise ApiError(400, "missing_image", "No image file provided")

    max_images = env_int("OMR_MAX_IMAGES", DEFAULT_MAX_IMAGES)
    if len(image_files) > max_images:
        raise ApiError(
            413,
            "too_many_images",
            f"Too many images. Maximum per request is {max_images}.",
        )

    # Options first: cheap to reject before any decoding work
    include_image = parse_bool(request.form.get("include_image"), "include_image")
    include_aligned = parse_bool(request.form.get("include_aligned"), "include_aligned")
    auto_align = parse_bool(request.form.get("auto_align"), "auto_align")

    images_data, file_names = [], []
    for img in image_files:
        data, name = read_image_upload(img)
        images_data.append(data)
        file_names.append(name)
    file_names = unique_names(file_names)

    template_data = _read_json_part(
        "template", "template", "template.json", "template", True
    )
    # Without a template of its own a request may hold either printed sheet: photos
    # that show the ArUco markers of the second one are read with its template
    aruco_template_data = None
    if "template" not in request.files and "template" not in request.form:
        aruco_template_path = os.path.join(DEFAULTS_DIR, "template_v2.json")
        if os.path.exists(aruco_template_path):
            with open(aruco_template_path, "rb") as f:
                aruco_template_data = load_json_bytes(f.read(), "template")
    template_check = validate_template_json(template_data, return_details=True)
    if not template_check["valid"]:
        raise ApiError(
            400,
            "invalid_template",
            "Template is invalid",
            details=template_check["errors"],
        )

    config_data = _read_json_part("config", "config", "config.json", "config", False)
    if config_data is not None and not validate_config_json(config_data):
        raise ApiError(400, "invalid_config", "Config is invalid")

    # Never let a client pick the marker path; the adapter gets marker bytes only
    for processor in template_data.get("preProcessors") or []:
        if isinstance(processor, dict) and isinstance(processor.get("options"), dict):
            processor["options"].pop("relativePath", None)

    marker_data = None
    marker_file = request.files.get("marker")
    if marker_file:
        marker_data, _ = read_image_upload(marker_file, "marker")
    elif any(
        isinstance(p, dict) and p.get("name") == "CropOnMarkers"
        for p in template_data.get("preProcessors") or []
    ):
        default_marker_path = os.path.join(DEFAULTS_DIR, "omr_marker.jpg")
        if os.path.exists(default_marker_path):
            with open(default_marker_path, "rb") as f:
                marker_data = f.read()

    if len(images_data) == 1:
        result = process_omr_image(
            image_data=images_data[0],
            template_data=template_data,
            config_data=config_data,
            marker_data=marker_data,
            file_name=file_names[0],
            include_image=include_image,
            include_aligned=include_aligned,
            auto_align=auto_align,
            aruco_template_data=aruco_template_data,
        )
    else:
        result = process_omr_batch(
            images_data=images_data,
            file_names=file_names,
            template_data=template_data,
            config_data=config_data,
            marker_data=marker_data,
            include_images=include_image,
            auto_align=auto_align,
            aruco_template_data=aruco_template_data,
        )

    return annotate_review(result, template_data)


def _process_directory_path():
    """Handle directory path processing (opt-in via OMR_ALLOWED_DIR)"""
    data = request.get_json(silent=True)
    if not isinstance(data, dict):
        raise ApiError(400, "invalid_json", "Request body must be a JSON object")
    if "directory" not in data:
        raise ApiError(400, "missing_directory", "No directory path provided")

    directory = resolve_allowed_directory(data["directory"])
    include_image = parse_bool(data.get("include_image"), "include_image")
    auto_align = parse_bool(data.get("auto_align"), "auto_align")

    result = process_dir_for_api(
        input_dir=directory, include_images=include_image, auto_align=auto_align
    )
    if result.get("status") == "error" and "results" not in result:
        raise ApiError(
            400,
            "invalid_directory",
            result.get("message", "Directory cannot be processed"),
        )

    template_data = None
    try:
        with open(os.path.join(directory, "template.json"), "rb") as f:
            template_data = json.loads(f.read())
    except (OSError, ValueError):
        pass  # only used to group identity fields for review flags
    return annotate_review(result, template_data)


@api_blueprint.route("/omr/batch", methods=["POST"])
def batch_process():
    """
    Batch process multiple OMR images with aggregated results

    Similar to /omr/process but optimized for batch operations
    Returns aggregated CSV by default
    """
    # For now, redirect to process endpoint
    # Can be optimized later for true batch processing
    return process_omr()


@api_blueprint.route("/omr/validate-template", methods=["POST"])
def validate_template():
    """
    Validate template.json structure

    Accepts:
        - JSON body with template structure
        - File upload with template.json

    Returns:
        - Validation result with errors/warnings
    """
    if request.is_json:
        template_data = request.get_json(silent=True)
        if not isinstance(template_data, dict):
            raise ApiError(400, "invalid_json", "Request body must be a JSON object")
    elif "template" in request.files:
        template_data = load_json_bytes(request.files["template"].read(), "template")
    else:
        raise ApiError(400, "missing_template", "No template provided")

    validation_result = validate_template_json(template_data, return_details=True)

    return (
        jsonify(
            {
                "status": "success",
                "valid": validation_result["valid"],
                "errors": validation_result.get("errors", []),
                "warnings": validation_result.get("warnings", []),
            }
        ),
        200,
    )
