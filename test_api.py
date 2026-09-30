#!/usr/bin/env python3
"""
Test script for OMR Checker API

Two kinds of tests live here:
  * offline tests (Flask test client, no server needed):
        python3 -m pytest test_api.py
  * live server tests (skipped by pytest when nothing listens on BASE_URL, or run
    directly with `python3 test_api.py`). Start the server first with:
        OMR_ALLOWED_DIR=$PWD python -m api.app
    Directory mode is disabled unless OMR_ALLOWED_DIR is set on the server.
"""

import io
import json
import os
import sys
from pathlib import Path

import cv2
import numpy as np
import pytest

try:  # only the live-server tests need it; it is not in requirements.txt
    import requests
except ImportError:
    requests = None

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

# API base URL
BASE_URL = "http://localhost:8080"


def _server_up():
    if requests is None:
        return False
    try:
        requests.get(f"{BASE_URL}/api/health", timeout=0.5)
        return True
    except requests.exceptions.RequestException:
        return False


live = pytest.mark.skipif(not _server_up(), reason=f"no API server at {BASE_URL}")


@live
def test_health_check():
    """Test health check endpoint"""
    print("\n=== Testing Health Check ===")
    response = requests.get(f"{BASE_URL}/api/health")
    print(f"Status Code: {response.status_code}")
    print(f"Response: {json.dumps(response.json(), indent=2)}")
    assert response.status_code == 200
    assert response.json()["status"] == "healthy"
    print("✓ Health check passed")


@live
def test_validate_template():
    """Test template validation endpoint"""
    print("\n=== Testing Template Validation ===")

    template_path = "api/defaults/template.json"

    if not os.path.exists(template_path):
        print(f"✗ Template file not found: {template_path}")
        return

    with open(template_path, "rb") as f:
        files = {"template": f}
        response = requests.post(f"{BASE_URL}/api/omr/validate-template", files=files)

    print(f"Status Code: {response.status_code}")
    print(f"Response: {json.dumps(response.json(), indent=2)}")
    assert response.status_code == 200
    print("✓ Template validation passed")


@live
def test_process_with_directory():
    """Test processing with directory path"""
    print("\n=== Testing Directory Path Processing ===")

    input_dir = "inputs"

    if not os.path.exists(input_dir):
        print(f"✗ Input directory not found: {input_dir}")
        return

    # Check if required files exist
    required_files = ["template.json", "config.json"]
    missing_files = [
        f for f in required_files if not os.path.exists(os.path.join(input_dir, f))
    ]

    if missing_files:
        print(f"✗ Missing required files in {input_dir}: {missing_files}")
        return

    # Get image files
    image_files = list(Path(input_dir).glob("*.jpg")) + list(
        Path(input_dir).glob("*.png")
    )
    image_files = [f for f in image_files if "marker" not in f.name.lower()]

    if not image_files:
        print(f"✗ No image files found in {input_dir}")
        return

    print(f"Found {len(image_files)} image(s) in {input_dir}")

    data = {
        "directory": os.path.abspath(input_dir),
        "include_image": False,
        "auto_align": False,
    }

    response = requests.post(
        f"{BASE_URL}/api/omr/process",
        json=data,
        headers={"Content-Type": "application/json"},
    )

    print(f"Status Code: {response.status_code}")

    if response.status_code == 200:
        result = response.json()
        print(f"Total Images: {result.get('total', 1)}")
        print(f"Successful: {result.get('successful', 1)}")
        print(f"Failed: {result.get('failed', 0)}")
        print(f"Processing Time: {result.get('processing_time')} seconds")

        # Show first result
        if "results" in result and result["results"]:
            first_result = result["results"][0]
            print(f"\nFirst Result:")
            print(f"  File: {first_result['file_name']}")
            print(f"  Status: {first_result['status']}")
            if first_result["status"] == "success":
                print(f"  Responses: {list(first_result['response'].items())[:5]}...")
        elif "response" in result:
            print(f"\nResult:")
            print(f"  File: {result['file_name']}")
            print(f"  Responses: {list(result['response'].items())[:5]}...")

        print("✓ Directory processing passed")
    else:
        print(f"✗ Request failed: {response.text}")


@live
def test_process_with_file_upload():
    """Test processing with file upload"""
    print("\n=== Testing File Upload Processing ===")

    # Find image file
    input_dir = "inputs"
    image_files = list(Path(input_dir).glob("*.jpg")) + list(
        Path(input_dir).glob("*.png")
    )
    image_files = [f for f in image_files if "marker" not in f.name.lower()]

    if not image_files:
        print(f"✗ No image files found in {input_dir}")
        return

    image_file = image_files[0]
    template_file = "api/defaults/template.json"
    config_file = "api/defaults/config.json"
    marker_file = os.path.join(input_dir, "omr_marker.jpg")

    print(f"Using image: {image_file}")

    files = {
        "image": open(image_file, "rb"),
        "template": open(template_file, "rb"),
        "config": open(config_file, "rb"),
    }

    # Add marker if exists
    if os.path.exists(marker_file):
        files["marker"] = open(marker_file, "rb")
        print(f"Using marker: {marker_file}")

    data = {"include_image": "false", "auto_align": "false"}

    response = requests.post(f"{BASE_URL}/api/omr/process", files=files, data=data)

    # Close files
    for f in files.values():
        f.close()

    print(f"Status Code: {response.status_code}")

    if response.status_code == 200:
        result = response.json()
        print(f"File: {result['file_name']}")
        print(f"Status: {result['status']}")
        print(f"Processing Time: {result.get('processing_time')} seconds")

        if result["status"] == "success":
            print(f"Multi-marked: {result['metadata']['multi_marked']}")
            print(f"Responses (first 10):")
            for i, (q, ans) in enumerate(list(result["response"].items())[:10]):
                print(f"  {q}: {ans}")
            print("✓ File upload processing passed")
        else:
            print(f"✗ Processing failed: {result.get('message')}")
    else:
        print(f"✗ Request failed: {response.text}")


# ---------------------------------------------------------------------------
# Offline tests: Flask test client, no running server required
# ---------------------------------------------------------------------------

SAMPLE_DIR = Path("samples/sample1")
OMR_ENV = (
    "OMR_CORS_ORIGINS",
    "OMR_ALLOWED_DIR",
    "OMR_MAX_IMAGES",
    "OMR_REVIEW_THRESHOLD",
)


@pytest.fixture
def make_client(monkeypatch):
    """Factory: app test client with a clean OMR_* environment"""
    from api.app import create_app

    for name in OMR_ENV:
        monkeypatch.delenv(name, raising=False)

    def factory(env=None, config=None):
        for name, value in (env or {}).items():
            monkeypatch.setenv(name, value)
        return create_app(config).test_client()

    return factory


@pytest.fixture
def client(make_client):
    return make_client()


def _png_bytes(size=40):
    ok, buf = cv2.imencode(".png", np.full((size, size), 255, np.uint8))
    assert ok
    return buf.tobytes()


def _image(data=None, name="sheet.png"):
    return (io.BytesIO(_png_bytes() if data is None else data), name)


def _post(client, fields, **kwargs):
    return client.post(
        "/api/omr/process",
        data=fields,
        content_type="multipart/form-data",
        **kwargs,
    )


def _assert_error(response, status, code):
    body = response.get_json()
    assert response.status_code == status, body
    assert body["status"] == "error"
    assert body["error_code"] == code
    assert isinstance(body["message"], str) and body["message"]
    return body


def test_unknown_route_is_json_404(client):
    _assert_error(client.get("/api/nope"), 404, "not_found")


def test_wrong_method_is_json_405(client):
    _assert_error(client.get("/api/omr/process"), 405, "method_not_allowed")


def test_unsupported_content_type_is_400(client):
    response = client.post("/api/omr/process", data="x", content_type="text/plain")
    _assert_error(response, 400, "invalid_request_format")


def test_missing_image_is_400(client):
    _assert_error(_post(client, {"auto_align": "false"}), 400, "missing_image")


def test_bad_extension_is_400(client):
    response = _post(client, {"image": _image(name="sheet.gif")})
    _assert_error(response, 400, "invalid_file_type")


def test_empty_file_is_400(client):
    response = _post(client, {"image": _image(b"")})
    _assert_error(response, 400, "empty_file")


def test_fake_image_content_is_400(client):
    response = _post(client, {"image": _image(b"<?php echo 1; ?>", "x.jpg")})
    _assert_error(response, 400, "invalid_image")


def test_corrupt_image_with_valid_signature_is_400(client):
    data = _png_bytes()[:20] + b"\x00" * 50
    _assert_error(_post(client, {"image": _image(data)}), 400, "invalid_image")


def test_malformed_template_json_is_400(client):
    response = _post(client, {"image": _image(), "template": "{not json"})
    _assert_error(response, 400, "invalid_json")


def test_empty_template_file_is_400(client):
    response = _post(
        client, {"image": _image(), "template": (io.BytesIO(b""), "t.json")}
    )
    _assert_error(response, 400, "empty_file")


def test_template_must_be_object_is_400(client):
    response = _post(client, {"image": _image(), "template": "[1, 2]"})
    _assert_error(response, 400, "invalid_json")


def test_invalid_template_structure_is_400(client):
    response = _post(client, {"image": _image(), "template": '{"pageDimensions": 1}'})
    body = _assert_error(response, 400, "invalid_template")
    assert body["details"]


def test_malformed_config_json_is_400(client):
    response = _post(client, {"image": _image(), "config": "{oops"})
    _assert_error(response, 400, "invalid_json")


def test_bad_boolean_option_is_400(client):
    response = _post(client, {"image": _image(), "include_image": "maybe"})
    _assert_error(response, 400, "invalid_parameter")


def test_too_many_images_is_413(make_client):
    client = make_client({"OMR_MAX_IMAGES": "1"})
    response = _post(client, {"image": [_image(), _image(name="b.png")]})
    _assert_error(response, 413, "too_many_images")


def test_oversized_body_is_413(make_client):
    client = make_client(config={"MAX_CONTENT_LENGTH": 200})
    response = _post(client, {"image": _image(_png_bytes(200))})
    _assert_error(response, 413, "payload_too_large")


def test_validate_template_default_is_valid(client):
    with open("api/defaults/template.json", "rb") as f:
        response = client.post(
            "/api/omr/validate-template", data={"template": (f, "template.json")}
        )
    assert response.status_code == 200
    assert response.get_json()["valid"] is True


def test_validate_template_bad_json_is_400(client):
    response = client.post(
        "/api/omr/validate-template", data="{bad", content_type="application/json"
    )
    _assert_error(response, 400, "invalid_json")


def test_unexpected_error_is_generic_500(client, monkeypatch):
    def boom(**kwargs):
        raise RuntimeError("secret /srv/internal/path")

    monkeypatch.setattr("api.routes.process_omr_image", boom)
    response = _post(client, {"image": _image()})
    body = _assert_error(response, 500, "internal_error")
    assert "secret" not in json.dumps(body)


# --- directory mode --------------------------------------------------------


def _dir_post(client, directory):
    return client.post("/api/omr/process", json={"directory": directory})


def test_directory_mode_disabled_by_default(client, tmp_path):
    _assert_error(_dir_post(client, str(tmp_path)), 403, "directory_mode_disabled")


def test_directory_traversal_is_rejected(make_client, tmp_path):
    root = tmp_path / "root"
    (root / "ok").mkdir(parents=True)
    outside = tmp_path / "outside"
    outside.mkdir()
    (root / "link").symlink_to(outside)
    client = make_client({"OMR_ALLOWED_DIR": str(root)})

    for bad in ("../outside", str(outside), "/etc", "ok/../../outside", "link"):
        _assert_error(_dir_post(client, bad), 403, "directory_not_allowed")


def test_directory_inside_root_is_resolved(make_client, tmp_path):
    (tmp_path / "exam").mkdir()
    client = make_client({"OMR_ALLOWED_DIR": str(tmp_path)})

    # allowed but has no template.json / images
    _assert_error(_dir_post(client, "exam"), 400, "invalid_directory")
    _assert_error(_dir_post(client, "missing"), 404, "directory_not_found")
    _assert_error(_dir_post(client, 5), 400, "invalid_parameter")


# --- CORS ------------------------------------------------------------------


def test_cors_same_origin_by_default(client):
    response = client.get("/api/health", headers={"Origin": "https://evil.example"})
    assert "Access-Control-Allow-Origin" not in response.headers


def test_cors_only_configured_origins(make_client):
    client = make_client({"OMR_CORS_ORIGINS": "https://omr.example, https://b.example"})
    ok = client.get("/api/health", headers={"Origin": "https://omr.example"})
    assert ok.headers["Access-Control-Allow-Origin"] == "https://omr.example"
    bad = client.get("/api/health", headers={"Origin": "https://evil.example"})
    assert "Access-Control-Allow-Origin" not in bad.headers


def test_ui_served_from_api_origin(client):
    response = client.get("/ui")
    assert response.status_code == 200
    assert b"<html" in response.data.lower()


# --- review flags ----------------------------------------------------------


def _success(response, raw=None, **extra):
    return {
        "status": "success",
        "file_name": "a.jpg",
        "response": response,
        "raw_response": raw if raw is not None else dict(response),
        "metadata": {"multi_marked": False},
        **extra,
    }


def test_review_clean_sheet_needs_no_review():
    from api.review import build_review

    review = build_review(_success({"q1": "A", "q2": "B"}))
    assert review["needs_review"] is False
    assert review["fields"]["q1"] == {
        "value": "A",
        "flag": "ok",
        "flags": [],
        "confidence": None,
    }


def test_review_multi_marked_and_empty():
    from api.review import build_review

    review = build_review(_success({"q1": "AB", "q2": ""}))
    assert review["needs_review"] is True
    assert review["reasons"] == ["multi_marked"]
    assert review["fields"]["q1"]["flag"] == "multi_marked"
    # a blank plain answer is flagged but not a reason to review the sheet
    assert review["fields"]["q2"]["flag"] == "empty"


def test_review_grouped_field_uses_raw_columns():
    from api.review import annotate_review

    template = {"customLabels": {"Phone": ["p1..3"]}}
    result = _success({"Phone": "12"}, raw={"p1": "1", "p2": "", "p3": "2"})
    annotate_review(result, template)
    assert result["review"]["fields"]["Phone"]["flag"] == "empty"
    assert result["review"]["reasons"] == ["incomplete_field"]

    result = _success({"Phone": "123"}, raw={"p1": "1", "p2": "2", "p3": "3"})
    annotate_review(result, template)
    assert result["review"]["needs_review"] is False


def test_review_low_confidence_only_when_provided():
    from api.review import build_review

    plain = build_review(_success({"q1": "A"}), threshold=0.9)
    assert "low_confidence" not in plain["reasons"]

    low = build_review(
        _success({"q1": "A", "q2": "B"}, field_confidence={"q1": 0.3, "q2": 0.95}),
        threshold=0.5,
    )
    assert low["reasons"] == ["low_confidence"]
    assert low["fields"]["q1"]["flag"] == "low_confidence"
    assert low["fields"]["q1"]["confidence"] == 0.3
    assert low["fields"]["q2"]["flag"] == "ok"

    sheet = build_review(_success({"q1": "A"}, confidence=0.2), threshold=0.5)
    assert sheet["reasons"] == ["low_confidence"]


def test_review_threshold_from_env(monkeypatch):
    from api.review import build_review

    result = _success({"q1": "A"}, field_confidence={"q1": 0.7})
    monkeypatch.setenv("OMR_REVIEW_THRESHOLD", "0.9")
    assert build_review(result)["needs_review"] is True
    monkeypatch.setenv("OMR_REVIEW_THRESHOLD", "0.5")
    assert build_review(result)["needs_review"] is False
    monkeypatch.setenv("OMR_REVIEW_THRESHOLD", "not-a-number")
    assert build_review(result)["threshold"] == 0.5


def test_batch_route_builds_review_queue(client, monkeypatch):
    def fake_batch(**kwargs):
        names = kwargs["file_names"]
        results = [
            _success({"q1": "A"}) | {"file_name": names[0]},
            _success({"q1": "AB"}) | {"file_name": names[1]},
            {"status": "error", "file_name": names[2], "message": "bad"},
        ]
        return {
            "status": "success",
            "total": 3,
            "successful": 2,
            "failed": 1,
            "results": results,
        }

    monkeypatch.setattr("api.routes.process_omr_batch", fake_batch)
    response = _post(
        client,
        {"image": [_image(name="a.png"), _image(name="b.png"), _image(name="b.png")]},
    )
    body = response.get_json()
    assert response.status_code == 200, body
    assert body["review_count"] == 2
    assert body["review_queue"] == [
        {"file_name": "b.png", "reasons": ["multi_marked"]},
        {"file_name": "b_1.png", "reasons": ["processing_error"]},
    ]
    assert body["results"][2]["error_code"] == "processing_failed"
    assert body["results"][0]["review"]["needs_review"] is False


def test_upload_sanitizes_file_name(client, monkeypatch):
    seen = {}

    def fake_single(**kwargs):
        seen["name"] = kwargs["file_name"]
        return _success({"q1": "A"}) | {"file_name": kwargs["file_name"]}

    monkeypatch.setattr("api.routes.process_omr_image", fake_single)
    response = _post(client, {"image": _image(name="../../etc/pass wd.png")})
    assert response.status_code == 200
    assert seen["name"] == "etc_pass_wd.png"
    assert response.get_json()["review"]["needs_review"] is False


@pytest.mark.skipif(not SAMPLE_DIR.exists(), reason="samples/sample1 missing")
def test_real_sample_end_to_end_has_review(client):
    image = next((SAMPLE_DIR / "MobileCamera").glob("*.jpg"))
    fields = {
        "image": (io.BytesIO(image.read_bytes()), image.name),
        "template": (io.BytesIO((SAMPLE_DIR / "template.json").read_bytes()), "t.json"),
        "marker": (io.BytesIO((SAMPLE_DIR / "omr_marker.jpg").read_bytes()), "m.jpg"),
    }
    response = _post(client, fields)
    body = response.get_json()
    assert response.status_code == 200, body
    if body["status"] == "success":
        assert set(body["review"]) >= {"needs_review", "reasons", "fields"}
        assert set(body["review"]["fields"]) == set(body["response"])
    else:  # pipeline-level failure still gets the uniform error shape
        assert body["review"]["reasons"] == ["processing_error"]


def main():
    """Run all tests"""
    print("=" * 60)
    print("OMR Checker API Test Suite")
    print("=" * 60)
    print("\nMake sure the API server is running:")
    print("  python -m api.app")
    print("")

    try:
        # Test 1: Health check
        test_health_check()

        # Test 2: Validate template
        test_validate_template()

        # Test 3: Process with directory path
        test_process_with_directory()

        # Test 4: Process with file upload
        test_process_with_file_upload()

        print("\n" + "=" * 60)
        print("All tests completed!")
        print("=" * 60)

    except requests.exceptions.ConnectionError:
        print("\n✗ Error: Could not connect to API server")
        print("Make sure the server is running: python -m api.app")
    except Exception as e:
        print(f"\n✗ Error: {e}")
        import traceback

        traceback.print_exc()


if __name__ == "__main__":
    main()
