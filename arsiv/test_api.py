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

import importlib.util
import io
import json
import logging
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

import cv2
import numpy as np
import pytest

try:  # only the live-server tests need it; it is not in requirements.txt
    import requests
except ImportError:
    requests = None

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from src.constants.common import LOW_CONFIDENCE_THRESHOLD  # noqa: E402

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


def _sample_files():
    sample = Path("samples/sample1")
    image = next((sample / "MobileCamera").glob("*.jpg"), None)
    if image is None:
        pytest.skip("samples/sample1 missing")
    return sample, image


@live
def test_process_with_directory():
    """Directory mode on a live server (needs OMR_ALLOWED_DIR to contain the cwd)"""
    sample, image = _sample_files()
    work = Path(tempfile.mkdtemp(dir=os.getcwd(), prefix="qa_dir_"))
    try:
        for name in ("template.json", "config.json", "omr_marker.jpg"):
            shutil.copy(sample / name, work / name)
        shutil.copy(image, work / image.name)

        response = requests.post(
            f"{BASE_URL}/api/omr/process", json={"directory": work.name}
        )
        if response.json().get("error_code") == "directory_mode_disabled":
            pytest.skip("server runs without OMR_ALLOWED_DIR")
        assert response.status_code == 200, response.text
        result = response.json()
        items = result.get("results") or [result]
        assert items and all("review" in item for item in items)
        assert "review_queue" in result or "review" in result
    finally:
        shutil.rmtree(work, ignore_errors=True)


@live
def test_process_with_file_upload():
    """File upload on a live server: 200 + review block, sanitized name echoed"""
    sample, image = _sample_files()
    with open(image, "rb") as img, open(sample / "template.json", "rb") as tpl, open(
        sample / "omr_marker.jpg", "rb"
    ) as marker:
        response = requests.post(
            f"{BASE_URL}/api/omr/process",
            files={"image": img, "template": tpl, "marker": marker},
            data={"include_image": "false", "auto_align": "false"},
        )
    assert response.status_code == 200, response.text
    result = response.json()
    assert result["file_name"] == image.name
    assert "review" in result
    assert result["status"] == "success" or result["error_code"] == "processing_failed"


@live
def test_live_error_shape_and_cors():
    """Errors are uniform JSON and foreign origins get no CORS header"""
    response = requests.post(
        f"{BASE_URL}/api/omr/process",
        files={"image": ("x.jpg", b"not an image")},
        headers={"Origin": "https://evil.example"},
    )
    assert response.status_code == 400
    assert response.json()["error_code"] == "invalid_image"
    if "Access-Control-Allow-Origin" in response.headers:
        pytest.skip("server configured with OMR_CORS_ORIGINS")


# ---------------------------------------------------------------------------
# Offline tests: Flask test client, no running server required
# ---------------------------------------------------------------------------

SAMPLE_DIR = Path("samples/sample1")
OMR_ENV = (
    "OMR_CORS_ORIGINS",
    "OMR_ALLOWED_DIR",
    "OMR_MAX_IMAGES",
    "OMR_MAX_IMAGE_PIXELS",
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
    from api.utils import DEFAULT_REVIEW_THRESHOLD

    assert DEFAULT_REVIEW_THRESHOLD == LOW_CONFIDENCE_THRESHOLD
    assert build_review(result)["threshold"] == LOW_CONFIDENCE_THRESHOLD


def test_review_uses_core_field_status():
    """Core emits {confidence, status, bubbles}; its status wins over the threshold"""
    from api.review import annotate_review

    def entry(confidence, status):
        return {"confidence": confidence, "status": status, "bubbles": []}

    result = _success(
        {"q1": "A", "q2": "B", "q3": "", "q4": "CD", "Phone": "12"},
        raw={"q1": "A", "q2": "B", "q3": "", "q4": "CD", "p1": "1", "p2": "2"},
        field_confidence={
            "q1": entry(0.9, "ok"),
            "q2": entry(0.1, "ambiguous"),  # below any threshold, status decides
            "q3": entry(0.2, "blank_low_conf"),
            "q4": entry(0.8, "multi_marked"),
            "p1": entry(0.9, "ok"),
            "p2": entry(0.2, "low_confidence"),
        },
    )
    annotate_review(result, {"customLabels": {"Phone": ["p1..2"]}}, threshold=0.99)
    fields = result["review"]["fields"]
    assert fields["q1"]["flag"] == "ok" and fields["q1"]["status"] == "ok"
    assert fields["q2"]["flag"] == "low_confidence"
    assert fields["q2"]["status"] == "ambiguous" and fields["q2"]["confidence"] == 0.1
    assert "low_confidence" in fields["q3"]["flags"]
    assert fields["q4"]["flags"] == ["multi_marked"]
    assert fields["Phone"]["flag"] == "low_confidence"
    assert fields["Phone"]["confidence"] == 0.2
    assert result["review"]["reasons"] == ["low_confidence", "multi_marked"]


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
        assert body["review"]["reasons"][0] == "processing_error"


# --- QA security pass: upload ----------------------------------------------


@pytest.fixture
def echo_names(monkeypatch):
    """Replace the OMR pipeline; records the file names the routes pass on"""
    seen = []

    def single(**kwargs):
        seen.append(kwargs["file_name"])
        return _success({"q1": "A"}) | {"file_name": kwargs["file_name"]}

    def batch(**kwargs):
        seen.extend(kwargs["file_names"])
        return {
            "status": "success",
            "results": [
                _success({"q1": "A"}) | {"file_name": n} for n in kwargs["file_names"]
            ],
        }

    monkeypatch.setattr("api.routes.process_omr_image", single)
    monkeypatch.setattr("api.routes.process_omr_batch", batch)
    return seen


def _png_header_only(width, height):
    """Tiny PNG whose header claims a huge canvas (decompression bomb)"""

    def chunk(kind, data):
        crc = zlib.crc32(kind + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    idat = zlib.compress(b"\0" * (width + 1) * 4)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", idat)
        + chunk(b"IEND", b"")
    )


@pytest.mark.parametrize(
    "name, expected",
    [
        ("../../x.jpg", "x.jpg"),
        ("/etc/passwd.png", "etc_passwd.png"),
        ("a\x00b.jpg", "ab.jpg"),
        ("..\\..\\win.png", "win.png"),
        ("CON.png", "CON.png"),
    ],
)
def test_upload_name_never_keeps_path_parts(client, echo_names, name, expected):
    response = _post(client, {"image": _image(name=name)})
    assert response.status_code == 200, response.get_json()
    assert echo_names == [expected]


@pytest.mark.parametrize("name", ["öğrenci ışık.png", "日本語.png", "..png", ".jpg"])
def test_upload_unicode_or_degenerate_name_gets_safe_ascii_name(
    client, echo_names, name
):
    response = _post(client, {"image": _image(name=name)})
    assert response.status_code == 200
    (safe,) = echo_names
    assert (
        safe.isascii() and "/" not in safe and safe.rsplit(".", 1)[1] in ("png", "jpg")
    )


def test_upload_null_byte_in_extension_is_rejected(client):
    response = _post(client, {"image": _image(name="a.jpg\x00.php")})
    _assert_error(response, 400, "invalid_file_type")


def test_upload_duplicate_names_are_suffixed(client, echo_names):
    images = [_image(name="a.png") for _ in range(3)]
    body = _post(client, {"image": images}).get_json()
    assert echo_names == ["a.png", "a_1.png", "a_2.png"]
    assert [r["file_name"] for r in body["results"]] == echo_names


@pytest.mark.parametrize(
    "data, name",
    [
        (b"GIF89a" + b"\0" * 50, "x.png"),
        (b"<html><script>alert(1)</script></html>", "x.jpg"),
        (b"\xff\xd8\xff" + b"garbage" * 20, "x.jpg"),
        (b"PK\x03\x04" + b"\0" * 50, "x.jpeg"),
    ],
)
def test_upload_content_must_be_a_decodable_png_or_jpeg(client, data, name):
    _assert_error(_post(client, {"image": _image(data, name)}), 400, "invalid_image")


def test_upload_png_with_jpg_extension_is_accepted_by_content(client, echo_names):
    # the extension is only an allow-list gate; the real check is signature + decode
    assert _post(client, {"image": _image(name="x.jpg")}).status_code == 200


def test_upload_corrupt_marker_is_400(client):
    response = _post(client, {"image": _image(), "marker": _image(b"", "m.jpg")})
    _assert_error(response, 400, "empty_file")


def test_upload_exactly_max_images_is_accepted(make_client, echo_names):
    client = make_client({"OMR_MAX_IMAGES": "3"})
    ok = [_image(name=f"{i}.png") for i in range(3)]
    assert _post(client, {"image": ok}).status_code == 200
    too_many = [_image(name=f"{i}.png") for i in range(4)]
    _assert_error(_post(client, {"image": too_many}), 413, "too_many_images")


def test_max_images_env_falls_back_to_100_on_garbage(monkeypatch):
    from api.utils import env_int

    for bad in ("garbage", "0", "-5", ""):
        monkeypatch.setenv("OMR_MAX_IMAGES", bad)
        assert env_int("OMR_MAX_IMAGES", 100) == 100


def test_oversized_body_is_413_for_validate_template_too(make_client):
    client = make_client(config={"MAX_CONTENT_LENGTH": 100})
    response = client.post(
        "/api/omr/validate-template",
        data={"template": (io.BytesIO(b"{" + b" " * 500 + b"}"), "t.json")},
    )
    _assert_error(response, 413, "payload_too_large")


def test_default_body_limit_is_50mb(client):
    from api.app import create_app

    assert create_app().config["MAX_CONTENT_LENGTH"] == 50 * 1024 * 1024


def test_missing_template_without_default_is_400(client, monkeypatch, tmp_path):
    monkeypatch.setattr("api.routes.DEFAULTS_DIR", str(tmp_path))
    response = _post(client, {"image": _image()})
    _assert_error(response, 400, "missing_template")


def test_uploads_leave_nothing_on_disk(client, echo_names):
    """Uploads stay in memory; no file may appear anywhere below api/"""

    def tree():
        return sorted(
            str(p) for p in Path("api").rglob("*") if "__pycache__" not in p.parts
        )

    before = tree()
    _post(client, {"image": _image()})  # success
    _post(client, {"image": _image(b"junk", "x.jpg")})  # 400
    _post(client, {"image": _image(), "template": "{bad"})  # 400
    assert tree() == before


def test_pixel_bomb_is_400_not_500(client):
    response = _post(client, {"image": _image(_png_header_only(60000, 60000))})
    _assert_error(response, 400, "invalid_image")


def test_large_canvas_png_is_rejected(client, echo_names):
    ok, buf = cv2.imencode(".png", np.zeros((12000, 12000), np.uint8))  # 144MP
    assert ok and len(buf) < 1024 * 1024
    response = _post(client, {"image": _image(buf.tobytes())})
    _assert_error(response, 400, "invalid_image")


def test_pixel_limit_is_configurable(make_client, echo_names):
    client = make_client({"OMR_MAX_IMAGE_PIXELS": "100"})
    _assert_error(_post(client, {"image": _image()}), 400, "invalid_image")
    assert echo_names == []


def _template_with(processor):
    return json.dumps(
        {
            "pageDimensions": [100, 100],
            "bubbleDimensions": [10, 10],
            "preProcessors": [processor],
            "fieldBlocks": {
                "b": {
                    "fieldType": "QTYPE_MCQ4",
                    "origin": [1, 1],
                    "fieldLabels": ["q1"],
                    "bubblesGap": 20,
                    "labelsGap": 20,
                }
            },
        }
    )


def test_feature_alignment_reference_is_rejected(client, echo_names):
    template = _template_with(
        {"name": "FeatureBasedAlignment", "options": {"reference": "/etc/hosts"}}
    )
    response = _post(client, {"image": _image(), "template": template})
    body = _assert_error(response, 400, "invalid_template")
    assert "FeatureBasedAlignment" in json.dumps(body["details"])
    assert echo_names == []


def test_client_marker_path_is_dropped(client, monkeypatch):
    seen = {}

    def single(**kwargs):
        seen.update(kwargs)
        return _success({"q1": "A"}) | {"file_name": kwargs["file_name"]}

    monkeypatch.setattr("api.routes.process_omr_image", single)
    template = _template_with(
        {
            "name": "CropOnMarkers",
            "options": {"relativePath": "/etc/hosts", "sheetToMarkerWidthRatio": 17},
        }
    )
    response = _post(client, {"image": _image(), "template": template})
    assert response.status_code == 200, response.get_json()
    options = seen["template_data"]["preProcessors"][0]["options"]
    assert "relativePath" not in options


# --- QA security pass: directory mode --------------------------------------


def test_directory_empty_and_nonstring_values(make_client, tmp_path):
    client = make_client({"OMR_ALLOWED_DIR": str(tmp_path)})
    for bad in ("", "   ", None, 5, ["a"], {"a": 1}):
        _assert_error(_dir_post(client, bad), 400, "invalid_parameter")


def test_directory_missing_key_is_400(make_client, tmp_path):
    client = make_client({"OMR_ALLOWED_DIR": str(tmp_path)})
    response = client.post("/api/omr/process", json={"folder": "x"})
    _assert_error(response, 400, "missing_directory")
    _assert_error(client.post("/api/omr/process", json=["x"]), 400, "invalid_json")


def test_directory_prefix_sibling_is_not_inside_root(make_client, tmp_path):
    (tmp_path / "allowed").mkdir()
    (tmp_path / "allowed2").mkdir()
    client = make_client({"OMR_ALLOWED_DIR": str(tmp_path / "allowed")})
    for bad in ("../allowed2", str(tmp_path / "allowed2")):
        _assert_error(_dir_post(client, bad), 403, "directory_not_allowed")


def test_directory_root_itself_and_inner_symlink(make_client, tmp_path):
    root = tmp_path / "root"
    (root / "real").mkdir(parents=True)
    (root / "alias").symlink_to(root / "real")  # stays inside: allowed
    client = make_client({"OMR_ALLOWED_DIR": str(root)})
    for ok in (".", "alias", "real/../real"):
        # resolved fine: fails later only because there is no template/images
        _assert_error(_dir_post(client, ok), 400, "invalid_directory")


def test_directory_dotdot_with_null_byte_is_not_a_500(make_client, tmp_path):
    client = make_client({"OMR_ALLOWED_DIR": str(tmp_path)})
    response = _dir_post(client, "a\x00b")
    assert response.status_code in (400, 403, 404)
    assert response.get_json()["status"] == "error"


def test_directory_error_does_not_leak_absolute_paths(make_client, tmp_path):
    client = make_client({"OMR_ALLOWED_DIR": str(tmp_path)})
    for bad in ("../x", "missing", str(tmp_path / ".." / "etc")):
        assert str(tmp_path) not in json.dumps(_dir_post(client, bad).get_json())


def test_directory_relative_root_env_is_resolved(make_client, tmp_path, monkeypatch):
    (tmp_path / "root" / "in").mkdir(parents=True)
    monkeypatch.chdir(tmp_path)
    client = make_client({"OMR_ALLOWED_DIR": "root"})
    _assert_error(_dir_post(client, "in"), 400, "invalid_directory")
    _assert_error(_dir_post(client, "../root2"), 403, "directory_not_allowed")


# --- QA security pass: CORS -------------------------------------------------


def test_cors_no_env_blocks_preflight_and_credentials(client):
    response = client.options(
        "/api/omr/process",
        headers={
            "Origin": "https://evil.example",
            "Access-Control-Request-Method": "POST",
        },
    )
    assert "Access-Control-Allow-Origin" not in response.headers
    assert "Access-Control-Allow-Credentials" not in response.headers


def test_cors_listed_origin_preflight_ok_and_unlisted_rejected(make_client):
    client = make_client({"OMR_CORS_ORIGINS": "https://omr.example"})
    headers = {"Access-Control-Request-Method": "POST"}
    ok = client.options(
        "/api/omr/process", headers={**headers, "Origin": "https://omr.example"}
    )
    assert ok.headers["Access-Control-Allow-Origin"] == "https://omr.example"
    bad = client.options(
        "/api/omr/process", headers={**headers, "Origin": "https://omr.example.evil"}
    )
    assert "Access-Control-Allow-Origin" not in bad.headers


def test_cors_null_origin_needs_explicit_opt_in(make_client):
    # file:// pages send "Origin: null"; it must never be implied
    client = make_client({"OMR_CORS_ORIGINS": "https://omr.example"})
    response = client.get("/api/health", headers={"Origin": "null"})
    assert "Access-Control-Allow-Origin" not in response.headers
    client = make_client({"OMR_CORS_ORIGINS": "null"})
    response = client.get("/api/health", headers={"Origin": "null"})
    assert response.headers["Access-Control-Allow-Origin"] == "null"


def test_cors_wildcard_is_honoured_only_when_configured(make_client):
    client = make_client({"OMR_CORS_ORIGINS": "*"})
    response = client.get("/api/health", headers={"Origin": "https://any.example"})
    assert response.headers["Access-Control-Allow-Origin"] in (
        "*",
        "https://any.example",
    )
    assert "Access-Control-Allow-Credentials" not in response.headers


def test_cors_headers_do_not_cover_non_api_routes(make_client):
    client = make_client({"OMR_CORS_ORIGINS": "https://omr.example"})
    response = client.get("/ui", headers={"Origin": "https://omr.example"})
    assert "Access-Control-Allow-Origin" not in response.headers


# --- QA security pass: error bodies ----------------------------------------


def test_every_error_status_has_uniform_body(make_client):
    client = make_client(config={"MAX_CONTENT_LENGTH": 100})
    cases = [
        (client.post("/api/omr/process", data="x", content_type="text/plain"), 400),
        (client.get("/nope"), 404),
        (client.get("/api/omr/process"), 405),
        (
            client.post(
                "/api/omr/validate-template",
                data={"template": (io.BytesIO(b" " * 500), "t.json")},
            ),
            413,
        ),
    ]
    for response, status in cases:
        assert response.status_code == status
        assert response.mimetype == "application/json"
        body = response.get_json()
        assert set(body) >= {"status", "error_code", "message"}
        assert body["status"] == "error"


def test_decode_error_from_pipeline_is_generic_400(client, monkeypatch):
    def boom(**kwargs):
        raise json.JSONDecodeError("internal detail /srv/secret", "x", 0)

    monkeypatch.setattr("api.routes.process_omr_image", boom)
    body = _assert_error(_post(client, {"image": _image()}), 400, "invalid_request")
    assert "secret" not in json.dumps(body)


def test_plain_value_error_is_a_500_and_logged(client, monkeypatch, caplog):
    def boom(**kwargs):
        raise ValueError("internal detail /srv/secret")

    monkeypatch.setattr("api.routes.process_omr_image", boom)
    with caplog.at_level(logging.ERROR):
        response = _post(client, {"image": _image()})
    body = _assert_error(response, 500, "internal_error")
    assert "secret" not in json.dumps(body)
    assert any(r.exc_info for r in caplog.records)


def test_unexpected_error_leaks_nothing_but_is_logged(client, monkeypatch, caplog):
    def boom(**kwargs):
        raise RuntimeError("secret /srv/internal/path")

    monkeypatch.setattr("api.routes.process_omr_image", boom)
    with caplog.at_level(logging.ERROR):
        response = _post(client, {"image": _image()})
    text = response.get_data(as_text=True)
    for leak in ("secret", "/srv", "Traceback", "RuntimeError", 'File "'):
        assert leak not in text
    assert any("secret" in r.getMessage() for r in caplog.records)


def test_unexpected_error_in_validate_template_is_generic_500(client, monkeypatch):
    def boom(*args, **kwargs):
        raise RuntimeError("secret /srv/internal/path")

    monkeypatch.setattr("api.routes.validate_template_json", boom)
    response = client.post("/api/omr/validate-template", json={"a": 1})
    body = _assert_error(response, 500, "internal_error")
    assert "secret" not in json.dumps(body)


def test_debugger_is_off_by_default(client):
    assert client.application.debug is False
    source = Path("api/app.py").read_text()
    assert 'debug=os.environ.get("OMR_DEBUG") == "1"' in source
    assert "debug=True" not in source


def test_processing_failure_message_does_not_expose_internals(client, monkeypatch):
    def fail(**kwargs):
        return {
            "status": "error",
            "file_name": "a.png",
            "message": "OpenCV(4.12.0) /Users/ci/opencv/loadsave.cpp:79: error",
        }

    monkeypatch.setattr("api.routes.process_omr_image", fail)
    body = _post(client, {"image": _image()}).get_json()
    assert "/Users/" not in json.dumps(body)


# --- QA regression pass for the phase 4 review fixes -------------------------


def test_unique_names_handles_adversarial_inputs():
    from api.utils import unique_names

    for names in (
        ["a.png", "a_1.png", "a.png", "a.png", "a_1.png"],
        ["a", "a", "a_1", "a"],
        [".png", ".png", "a.b.png", "a.b.png"],
    ):
        result = unique_names(names)
        assert len(result) == len(names) and len(set(result)) == len(result)
    assert unique_names(["x.png"]) == ["x.png"]  # untouched when already unique


@pytest.mark.parametrize(
    "value, expected",
    [
        ("0", 0.0),
        ("1", 1.0),
        (" 0.3 ", 0.3),
        ("", LOW_CONFIDENCE_THRESHOLD),
        ("abc", LOW_CONFIDENCE_THRESHOLD),
        ("-inf", LOW_CONFIDENCE_THRESHOLD),
    ],
)
def test_review_threshold_edges(monkeypatch, value, expected):
    from api.review import build_review

    monkeypatch.setenv("OMR_REVIEW_THRESHOLD", value)
    assert build_review(_success({"q1": "A"}))["threshold"] == expected


def test_cors_trailing_slash_in_env_still_matches_browser_origin(make_client):
    client = make_client({"OMR_CORS_ORIGINS": "https://omr.example/"})
    headers = {"Access-Control-Request-Method": "POST"}
    ok = client.options(
        "/api/omr/process", headers={**headers, "Origin": "https://omr.example"}
    )
    assert ok.headers["Access-Control-Allow-Origin"] == "https://omr.example"


@pytest.mark.parametrize("body", [b"{bad", b"\xff\xfe", b"", b"[]", b"null"])
def test_bad_json_bodies_are_400_on_both_json_routes(client, body):
    for route in ("/api/omr/process", "/api/omr/validate-template"):
        response = client.post(route, data=body, content_type="application/json")
        _assert_error(response, 400, "invalid_json")


@pytest.mark.parametrize("part", ["template", "config"])
def test_non_utf8_json_parts_are_400(client, part):
    fields = {"image": _image(), part: (io.BytesIO(b"\xff\xfe{"), f"{part}.json")}
    _assert_error(_post(client, fields), 400, "invalid_json")


def test_blank_sheet_reports_marker_not_found_from_the_real_pipeline(client):
    blank = cv2.imencode(".png", np.full((900, 600), 255, np.uint8))[1].tobytes()
    body = _post(client, {"image": _image(blank, "blank.png")}).get_json()
    assert body["error_code"] == "marker_not_found"
    assert body["review"]["reasons"] == ["processing_error", "marker_not_found"]
    assert "Preprocessing" not in body["message"]


def test_invalid_template_details_do_not_bypass_error_cap(client):
    blocks = {f"b{i}": {"fieldType": 5} for i in range(60)}
    response = client.post("/api/omr/validate-template", json={"fieldBlocks": blocks})
    assert len(response.get_json()["errors"]) <= 30


def test_huge_page_dimensions_are_rejected(client):
    template = json.loads(Path("samples/sample1/template.json").read_text())
    template["pageDimensions"] = [20000, 20000]
    response = client.post("/api/omr/validate-template", json=template)
    assert response.get_json()["valid"] is False


def test_cors_ipv6_literal_origin_is_kept():
    from api.app import _cors_origins

    os.environ["OMR_CORS_ORIGINS"] = "http://[::1]:3000"
    try:
        assert _cors_origins() == [re.escape("http://[::1]:3000") + "$"]
    finally:
        del os.environ["OMR_CORS_ORIGINS"]


def test_cors_ipv6_origin_preflight_matches_exactly(make_client):
    client = make_client({"OMR_CORS_ORIGINS": "http://[::1]:3000"})

    def allowed(origin):
        response = client.options(
            "/api/health",
            headers={"Origin": origin, "Access-Control-Request-Method": "POST"},
        )
        return response.headers.get("Access-Control-Allow-Origin")

    assert allowed("http://[::1]:3000") == "http://[::1]:3000"
    assert allowed("http://1:3000") is None
    assert allowed("http://[::1]:30001") is None
    assert allowed("http://[::1]:3000.evil.com") is None


def _preflight_allow_origin(client, origin):
    response = client.options(
        "/api/health",
        headers={"Origin": origin, "Access-Control-Request-Method": "POST"},
    )
    return response.headers.get("Access-Control-Allow-Origin")


@pytest.mark.parametrize(
    "configured, origin, allowed",
    [
        ("https://[2001:db8::1]:8443", "https://[2001:db8::1]:8443", True),
        ("http://[::1]", "http://[::1]", True),
        ("http://[::1]:3000", "https://[::1]:3000", False),
        ("http://[::1]:3000", "http://[::2]:3000", False),
        ("https://ok.com,http://[::1]:3000", "https://ok.com", True),
        ("https://ok.com,http://[::1]:3000", "http://[::1]:3000", True),
        ("https://ok.com,http://[::1]:3000", "http://1:3000", False),
        ("https://ok.com,http://[::1]:3000", "https://evil.com", False),
        ("http://[::1]:3000/", "http://[::1]:3000", True),
    ],
)
def test_cors_ipv6_preflight_matrix(make_client, configured, origin, allowed):
    client = make_client({"OMR_CORS_ORIGINS": configured})
    assert _preflight_allow_origin(client, origin) == (origin if allowed else None)


@pytest.mark.parametrize("entry", ["http://[*]:3000", "http://[::1]:*", "[::1]"])
def test_cors_bracket_wildcard_entry_is_dropped_with_warning(
    make_client, caplog, entry
):
    with caplog.at_level("WARNING"):
        client = make_client({"OMR_CORS_ORIGINS": entry})
    assert "Ignoring OMR_CORS_ORIGINS entry" in caplog.text
    assert _preflight_allow_origin(client, entry) is None
    assert _preflight_allow_origin(client, "http://[::1]:3000") is None


def test_cors_ipv6_wildcard_in_brackets_is_dropped():
    from api.app import _cors_origins

    os.environ["OMR_CORS_ORIGINS"] = "http://[*]:3000,http://[::1]:*,[::1]"
    try:
        assert _cors_origins() == []
    finally:
        del os.environ["OMR_CORS_ORIGINS"]


def test_page_dimensions_limit_follows_pixel_env(client, monkeypatch):
    template = json.loads(Path("samples/sample1/template.json").read_text())
    assert client.post("/api/omr/validate-template", json=template).get_json()["valid"]
    monkeypatch.setenv("OMR_MAX_IMAGE_PIXELS", "1000")
    body = client.post("/api/omr/validate-template", json=template).get_json()
    assert body["valid"] is False
    assert any(e.startswith("pageDimensions: ") for e in body["errors"])


def test_huge_page_dimensions_are_400_on_process(client):
    template = json.loads(Path("samples/sample1/template.json").read_text())
    template["pageDimensions"] = [20000, 20000]
    response = _post(client, {"image": _image(), "template": json.dumps(template)})
    _assert_error(response, 400, "invalid_template")


def _sample_template():
    return json.loads(Path("samples/sample1/template.json").read_text())


def _with_labels(labels):
    template = _sample_template()
    template["fieldBlocks"] = {
        "Big": {
            "fieldType": "QTYPE_MCQ4",
            "origin": [10, 10],
            "fieldLabels": labels,
            "bubblesGap": 10,
            "labelsGap": 10,
        }
    }
    return template


@pytest.mark.parametrize("what", ["template", "config"])
def test_int_over_digit_limit_in_uploaded_json_is_400(client, caplog, what):
    raw = ('{"pageDimensions": [' + "9" * 5000 + ", 1]}").encode()
    with caplog.at_level("ERROR"):
        response = client.post(
            "/api/omr/validate-template" if what == "template" else "/api/omr/process",
            data=(
                {"template": (io.BytesIO(raw), "t.json")}
                if what == "template"
                else {"image": _image(), "config": (io.BytesIO(raw), "c.json")}
            ),
            content_type="multipart/form-data",
        )
    _assert_error(response, 400, "invalid_json")
    assert "Traceback" not in caplog.text and not caplog.records


def test_huge_field_label_range_is_rejected_fast(client):
    import time

    template = _with_labels(["q1..100000000"])
    started = time.monotonic()
    body = client.post("/api/omr/validate-template", json=template).get_json()
    response = _post(client, {"image": _image(), "template": json.dumps(template)})
    assert time.monotonic() - started < 2
    assert body["valid"] is False
    assert any(e.startswith("fieldBlocks: too many fields") for e in body["errors"])
    _assert_error(response, 400, "invalid_template")


def test_long_dotted_field_label_is_not_quadratic(client):
    import time

    template = _with_labels(["a" * 200000 + "."])
    started = time.monotonic()
    body = client.post("/api/omr/validate-template", json=template).get_json()
    assert time.monotonic() - started < 1
    assert body["valid"] is False  # the schema rejects the label


@pytest.mark.parametrize("label", ["q1..3000\n", "q1..100000000\n"])
def test_trailing_newline_does_not_bypass_field_limit(client, label):
    import time

    template = _with_labels([label])
    started = time.monotonic()
    body = client.post("/api/omr/validate-template", json=template).get_json()
    response = _post(client, {"image": _image(), "template": json.dumps(template)})
    assert time.monotonic() - started < 2
    assert body["valid"] is False
    assert any(e.startswith("fieldBlocks: too many fields") for e in body["errors"])
    _assert_error(response, 400, "invalid_template")


def test_field_label_range_with_huge_digits_is_rejected(client):
    template = _with_labels(["q1.." + "9" * 5000])
    body = client.post("/api/omr/validate-template", json=template).get_json()
    assert body["valid"] is False
    assert any(e.startswith("fieldBlocks: too many fields") for e in body["errors"])


def test_field_total_counts_all_blocks_and_follows_env(client, monkeypatch):
    template = _with_labels(["q1..40", "r5"])
    template["fieldBlocks"]["Second"] = dict(
        template["fieldBlocks"]["Big"], fieldLabels=["s1..40"]
    )

    def errors():
        body = client.post("/api/omr/validate-template", json=template).get_json()
        return [e for e in body["errors"] if e.startswith("fieldBlocks: too many")]

    assert errors() == []  # 81 fields, default limit 2000
    monkeypatch.setenv("OMR_MAX_TEMPLATE_FIELDS", "80")
    assert errors() != []
    monkeypatch.setenv("OMR_MAX_TEMPLATE_FIELDS", "81")
    assert errors() == []


def test_all_sample_templates_stay_within_field_limit(client):
    paths = sorted(Path("samples").glob("**/template*.json"))
    assert paths
    for path in paths:
        try:
            template = json.loads(path.read_text())
        except ValueError:
            continue
        if not isinstance(template.get("fieldBlocks"), dict):
            continue
        body = client.post("/api/omr/validate-template", json=template).get_json()
        assert not [e for e in body["errors"] if "too many fields" in e], path


@pytest.mark.parametrize("entry", ["https://a.com\\.evil", "https://a.com)", "x]y"])
def test_cors_entry_with_backslash_or_closing_bracket_is_dropped(caplog, entry):
    from api.app import _cors_origins

    os.environ["OMR_CORS_ORIGINS"] = entry
    try:
        with caplog.at_level("WARNING"):
            assert _cors_origins() == []
    finally:
        del os.environ["OMR_CORS_ORIGINS"]
    assert "Ignoring OMR_CORS_ORIGINS entry" in caplog.text


def test_cors_ipv6_origin_is_canonicalised(make_client):
    from api.app import _cors_origins

    client = make_client({"OMR_CORS_ORIGINS": "http://[0:0:0:0:0:0:0:1]:3000"})
    assert _cors_origins() == [re.escape("http://[::1]:3000") + "$"]
    assert _preflight_allow_origin(client, "http://[::1]:3000") == "http://[::1]:3000"
    assert _preflight_allow_origin(client, "http://1:3000") is None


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


# --- Faz 4 review fixes ------------------------------------------------------


def test_unique_names_never_collide():
    from api.utils import unique_names

    names = unique_names(["a.png", "a.png", "a_1.png", "a.png", "noext", "noext"])
    assert len(set(names)) == len(names)
    assert names[:2] == ["a.png", "a_1.png"]


@pytest.mark.parametrize("value", ["nan", "inf", "-0.1", "1.5"])
def test_review_threshold_out_of_range_falls_back(monkeypatch, value):
    from api.review import build_review

    monkeypatch.setenv("OMR_REVIEW_THRESHOLD", value)
    assert build_review(_success({"q1": "A"}))["threshold"] == LOW_CONFIDENCE_THRESHOLD


@pytest.mark.parametrize(
    "message, code",
    [
        ("Preprocessing failed - markers not found in image", "marker_not_found"),
        ("Failed to decode image", "invalid_image"),
        ("cv2.error: /opt/build/secret/path.cpp", "processing_failed"),
    ],
)
def test_adapter_failures_get_safe_error_codes(message, code):
    from api.review import annotate_review

    result = annotate_review({"status": "error", "message": message})
    assert result["error_code"] == code
    assert (
        "secret" not in result["message"] and "Preprocessing" not in result["message"]
    )
    assert result["review"]["reasons"][0] == "processing_error"
    assert result["review"]["reasons"][1:] == (
        [] if code == "processing_failed" else [code]
    )


def test_cors_origins_are_normalised_and_regex_entries_dropped(monkeypatch):
    from api.app import _cors_origins

    monkeypatch.setenv(
        "OMR_CORS_ORIGINS",
        " https://a.example/ ,, https://*.b.example, https://c.example$ ,*",
    )
    assert _cors_origins() == ["https://a.example", "*"]


def test_invalid_template_reports_schema_paths(client, capsys):
    response = _post(client, {"image": _image(), "template": '{"pageDimensions": 1}'})
    body = _assert_error(response, 400, "invalid_template")
    assert any(d.startswith("pageDimensions: ") for d in body["details"])
    assert "api_template_validation" not in json.dumps(body)


def test_web_ui_keeps_review_queue_out_of_local_storage():
    html = Path("web/index.html").read_text(encoding="utf-8")
    # student ids: must not outlive the tab; localStorage only to purge the old copy
    assert html.count("localStorage") == 1
    assert "localStorage.removeItem(STORAGE_KEY)" in html
    assert "text.length > 1 &&" in html


# --- adapter: core confidence reaches the result ------------------------------

ADRIAN_DIR = Path("samples/sample2")


def _adrian():
    template = json.loads((ADRIAN_DIR / "template.json").read_text(encoding="utf-8"))
    images = [
        (ADRIAN_DIR / "AdrianSample" / name).read_bytes()
        for name in ("adrian_omr.png", "adrian_omr_2.png")
    ]
    return template, images


def test_adapter_single_exposes_field_confidence_and_flags_low_confidence(monkeypatch):
    from api.review import annotate_review
    from src.api_adapter import process_omr_image

    template, (image, _) = _adrian()
    result = process_omr_image(image, template, file_name="a.png")
    assert result["status"] == "success"
    assert result["field_confidence"]
    assert isinstance(result["review_queue"], list)
    json.dumps(result["field_confidence"])  # plain python types only

    # force the core verdict: every field low confidence
    monkeypatch.setattr(
        "src.core.classify_field", lambda *a, **k: (0.1, "low_confidence")
    )
    forced = process_omr_image(image, template, file_name="a.png")
    review = annotate_review(forced, template)["review"]
    assert "low_confidence" in review["reasons"]
    assert any("low_confidence" in f["flags"] for f in review["fields"].values())


def test_adapter_batch_results_carry_own_field_confidence():
    from src.api_adapter import process_omr_batch

    template, images = _adrian()
    out = process_omr_batch(images, ["a.png", "b.png"], template)
    assert out["successful"] == 2
    first, second = out["results"]
    assert first["field_confidence"] and second["field_confidence"]
    # each sheet gets its own dict, not one shared object
    assert first["field_confidence"] is not second["field_confidence"]
    json.dumps(out["results"])


def test_core_resets_confidence_when_read_fails(monkeypatch):
    """A shared instance (batch) must not leak the previous sheet's confidence"""
    from src.api_adapter import _create_template_from_dict, _prepare_config
    from src.core import ImageInstanceOps
    from src.utils.image import ImageUtils

    template_data, (image, _) = _adrian()
    config = _prepare_config(None, False, disable_display=True)
    template = _create_template_from_dict(template_data, config)
    ops = ImageInstanceOps(config)
    gray = cv2.imdecode(np.frombuffer(image, np.uint8), cv2.IMREAD_GRAYSCALE)
    processed = ops.apply_preprocessors(Path("a.png"), gray, template)
    ops.read_omr_response(template, processed, "a.png")
    assert ops.last_field_confidence

    def boom(*args, **kwargs):
        raise RuntimeError("boom")

    monkeypatch.setattr(ImageUtils, "resize_util", boom)
    with pytest.raises(RuntimeError):
        ops.read_omr_response(template, processed, "b.png")
    assert ops.last_field_confidence == {} and ops.last_review_queue == []


def test_request_config_does_not_leak_into_defaults():
    from src.api_adapter import _prepare_config
    from src.defaults import CONFIG_DEFAULTS

    before = CONFIG_DEFAULTS.threshold_params.GAMMA_LOW
    _prepare_config({"threshold_params": {"GAMMA_LOW": 0.1}}, False)
    assert CONFIG_DEFAULTS.threshold_params.GAMMA_LOW == before
    assert _prepare_config(None, False).threshold_params.GAMMA_LOW == before


# The second printed sheet (ArUco markers), read without naming a template
@pytest.fixture(scope="module")
def v2_sheet():
    if not shutil.which("rsvg-convert"):
        pytest.skip("rsvg-convert missing")
    path = Path("samples/edge_cases/tyt_v2/make_form.py")
    spec = importlib.util.spec_from_file_location("make_form", path)
    make_form = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(make_form)
    make_form.check()
    svg, template = make_form.build()
    with open("api/defaults/template_v2.json", "rb") as f:
        assert json.load(f) == template, "run make_form.py: print and template differ"
    png = subprocess.run(
        ["rsvg-convert", "-w", "1240"], input=svg.encode(), capture_output=True, check=True
    ).stdout
    sheet = cv2.imdecode(np.frombuffer(png, np.uint8), cv2.IMREAD_GRAYSCALE)
    return sheet, template, make_form.bubble_centres(template)


@pytest.mark.parametrize("hidden", [0, 5])
def test_v2_sheet_is_recognised_and_read(client, v2_sheet, hidden):
    sheet, template, centres = v2_sheet
    sheet, blocks = sheet.copy(), template["fieldBlocks"]
    codes = {"phone": "5301234567", "kurum": "000454", "exam": "0011"}
    marks = {f"{k}{i + 1}": d for k, v in codes.items() for i, d in enumerate(v)}
    for q in range(160):
        marks[f"q{q + 1}"] = ["A", "B", "C", "D", "E", ""][(q * 3 + q // 40) % 6]
    for label, value in marks.items():
        if value:
            x, y = centres[label][value]
            cv2.circle(sheet, (round(x), round(y)), 11, 70, -1)
    expected = {k: v for k, v in marks.items() if k[0] == "q"} | {
        "PhoneNumber": codes["phone"],
        "KurumNo": codes["kurum"],
        "ExamNo": codes["exam"],
    }
    markers = template["preProcessors"][0]["options"]["arucoMarkers"]
    for x, y, w, h in markers[:hidden]:  # a finger or a clipped print
        cv2.rectangle(sheet, (int(x), int(y)), (int(x + w), int(y + h)), 255, -1)

    matrix = cv2.getPerspectiveTransform(
        np.float32([[0, 0], [1240, 0], [1240, 1754], [0, 1754]]),
        np.float32([[130, 330], [950, 300], [990, 1530], [90, 1500]]),
    )
    photo = cv2.warpPerspective(sheet, matrix, (1080, 1920), borderValue=90)
    photo = cv2.GaussianBlur(photo, (0, 0), 0.8)
    data = cv2.imencode(".png", photo)[1].tobytes()
    body = _post(client, {"image": _image(data), "include_aligned": "true"}).get_json()
    assert body["status"] == "success", body
    assert body["field_blocks"] == blocks
    assert body["response"] == expected
