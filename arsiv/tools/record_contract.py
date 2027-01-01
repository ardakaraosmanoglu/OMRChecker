"""Records what the Python API answered: fixtures/contract/cases.json.

Run once from the repository root of the last Python revision, with its
dependencies installed. The Rust contract test replays every case.
"""
import base64, copy, importlib.util, io, json, os, struct, subprocess, sys, tempfile, zlib
from pathlib import Path
import cv2, numpy as np
sys.path.insert(0, ".")
from api.app import create_app

OUT = Path("fixtures/contract"); FILES = OUT / "files"; IMG = Path("fixtures/images")
S1 = json.loads(Path("samples/sample1/template.json").read_text())
cases = []

def v2_photo():
    spec = importlib.util.spec_from_file_location("mf", "samples/edge_cases/tyt_v2/make_form.py")
    mf = importlib.util.module_from_spec(spec); spec.loader.exec_module(mf)
    svg, template = mf.build()
    png = subprocess.run(["rsvg-convert", "-w", "1240"], input=svg.encode(), capture_output=True, check=True).stdout
    sheet = cv2.imdecode(np.frombuffer(png, np.uint8), 0)
    cv2.imwrite(str(IMG / "v2_blank.png"), sheet)
    centres = mf.bubble_centres(template)
    codes = {"phone": "5001234567", "kurum": "000454", "exam": "0011"}
    marks = {f"{k}{i+1}": d for k, v in codes.items() for i, d in enumerate(v)}
    for q in range(160):
        marks[f"q{q+1}"] = ["A", "B", "C", "D", "E", ""][(q*3 + q//40) % 6]
    for l, v in marks.items():
        if v:
            x, y = centres[l][v]; cv2.circle(sheet, (round(x), round(y)), 11, 70, -1)
    m = cv2.getPerspectiveTransform(np.float32([[0,0],[1240,0],[1240,1754],[0,1754]]), np.float32([[130,330],[950,300],[990,1530],[90,1500]]))
    photo = cv2.GaussianBlur(cv2.warpPerspective(sheet, m, (1080, 1920), borderValue=90), (0, 0), .8)
    cv2.imwrite(str(IMG / "v2_photo.jpg"), photo, [cv2.IMWRITE_JPEG_QUALITY, 88])
    (IMG / "v2_photo.json").write_text(json.dumps(marks, indent=1))

def bomb(w, h):
    def chunk(k, d): return struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 0, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(b"\0"*(w+1)*4)) + chunk(b"IEND", b"")

def add(name, method="POST", path="/api/omr/process", parts=None, body=None, json_body=None, headers=None, env=None, compare="exact"):
    """parts: (field, filename or None, bytes or repo path or str)"""
    env = env or {}
    for k in [k for k in os.environ if k.startswith("OMR_")]: del os.environ[k]
    os.environ.update({k: v.replace("$ROOT", os.getcwd()) for k, v in env.items()})
    client = create_app().test_client()
    kw, rec = {"headers": headers or {}}, []
    if parts is not None:
        data = {}
        for field, fname, content in parts:
            if isinstance(content, Path):
                raw, src = content.read_bytes(), {"path": str(content)}
            elif isinstance(content, bytes):
                raw, src = content, {"base64": base64.b64encode(content).decode()}
            else:
                raw, src = content.encode(), {"text": content}
            rec.append({"field": field, "filename": fname, **src})
            data.setdefault(field, []).append((io.BytesIO(raw), fname) if fname is not None else raw.decode())
        kw.update(data=data, content_type="multipart/form-data")
    if json_body is not None: kw["json"] = json_body; body = json.dumps(json_body); headers = {**(headers or {}), "content-type": "application/json"}
    elif body is not None: kw["data"] = body
    r = client.open(path, method=method, **kw)
    exp = {"status": r.status_code, "content_type": r.content_type}
    for h in ("Access-Control-Allow-Origin", "Content-Disposition"):
        if h in r.headers: exp[h.lower()] = r.headers[h]
    exp["json" if r.is_json else "text"] = r.get_json() if r.is_json else r.get_data(as_text=True)
    cases.append({"name": name, "method": method, "path": path, "headers": headers or {}, "env": env, "parts": rec if parts is not None else None, "body": body, "compare": compare, "expect": exp})

ok, buf = cv2.imencode(".png", np.full((40, 40), 255, np.uint8)); PNG = buf.tobytes()
v2_photo()
img = lambda d=PNG, n="sheet.png": ("image", n, d)
def tpl(**c): t = copy.deepcopy(S1); t.update(c); return t
def block(**c):
    b = {"fieldType": "QTYPE_MCQ4", "origin": [10, 10], "fieldLabels": ["q1..4"], "bubblesGap": 10, "labelsGap": 10}; b.update(c)
    return tpl(fieldBlocks={"Big": {k: v for k, v in b.items() if v is not None}})
S = Path("samples")

add("health", "GET", "/api/health"); add("unknown_route", "GET", "/api/nope"); add("unknown_root_route", "GET", "/nope")
add("wrong_method", "GET"); add("wrong_method_health", "POST", "/api/health")
add("unsupported_content_type", body="x", headers={"content-type": "text/plain"}); add("no_content_type")
add("missing_image", parts=[("template", "t.json", json.dumps(S1))])
add("image_as_form_field", parts=[("image", None, "text")])
add("bad_extension", parts=[img(n="a.gif")]); add("no_extension", parts=[img(n="abc")]); add("null_byte_extension", parts=[img(n="a.jpg\x00.php")])
add("empty_image", parts=[img(b"")]); add("fake_image", parts=[img(b"not an image at all", "a.png")])
add("gif_content", parts=[img(b"GIF89a" + b"\0"*50, "x.png")]); add("corrupt_jpeg", parts=[img(b"\xff\xd8\xff" + b"garbage"*20, "x.jpg")])
add("corrupt_png", parts=[img(PNG[:30], "x.png")]); add("pixel_bomb", parts=[img(bomb(20000, 20000))]); add("pixel_limit_env", parts=[img()], env={"OMR_MAX_IMAGE_PIXELS": "1000"})
add("template_bad_json", parts=[img(), ("template", "t.json", "{bad")]); add("template_form_bad_json", parts=[img(), ("template", None, "{bad")])
add("template_empty", parts=[img(), ("template", "t.json", "")]); add("template_form_empty", parts=[img(), ("template", None, "")]); add("template_array", parts=[img(), ("template", "t.json", "[1]")])
add("template_invalid", parts=[img(), ("template", None, "{\"pageDimensions\": [1, 2]}")])
add("config_bad_json", parts=[img(), ("config", "c.json", "{bad")]); add("config_array", parts=[img(), ("config", None, "[]")]); add("template_bom_blank", parts=[img(), ("template", "t.json", b"\xef\xbb\xbf" + json.dumps(S1).encode()), ("marker", "m.jpg", S/"sample1/omr_marker.jpg")], compare="shape")
for o in ("include_image", "include_aligned", "auto_align"): add(f"bad_bool_{o}", parts=[img(), (o, None, "maybe")])
add("option_before_image_error", parts=[img(b""), ("include_image", None, "maybe")])
add("too_many_images", parts=[img(), img()], env={"OMR_MAX_IMAGES": "1"}); add("bad_max_images_env", parts=[img(b"")], env={"OMR_MAX_IMAGES": "abc"})
add("corrupt_marker", parts=[img(), ("marker", "m.jpg", b"\xff\xd8\xffxx")]); add("marker_bad_extension", parts=[img(), ("marker", "m.bmp", b"BM")])
add("feature_alignment", parts=[img(), ("template", None, json.dumps(tpl(preProcessors=[{"name": "FeatureBasedAlignment", "options": {"reference": "r.png"}}])))])
add("blank_sheet", parts=[img()]); add("blank_batch", parts=[img(n="a.png"), img(n="a.png"), img(n="../../ö b.png")])
add("blank_batch_csv", path="/api/omr/process?format=csv", parts=[img(n="a.png"), img(n="b.png")])
V = "/api/omr/validate-template"
def val(name, t, **k): add("validate_" + name, path=V, json_body=t, **k)
val("sample1", S1); val("empty_object", {}); val("page_huge", tpl(pageDimensions=[20000, 20000])); val("page_env", S1, env={"OMR_MAX_IMAGE_PIXELS": "1000"})
val("page_strings", tpl(pageDimensions=["a", 2])); val("page_negative", tpl(pageDimensions=[-1, 5])); val("page_three", tpl(pageDimensions=[1, 2, 3])); val("page_float", tpl(pageDimensions=[1.5, 3])); val("extra_key", tpl(foo=1)); val("two_extra_keys", tpl(foo=1, bar=2))
val("bubble_missing", {k: v for k, v in S1.items() if k != "bubbleDimensions"}); val("blocks_list", tpl(fieldBlocks=[1])); val("blocks_empty", tpl(fieldBlocks={})); val("block_not_object", tpl(fieldBlocks={"A": 5}))
val("no_type", block(fieldType=None)); val("bad_type", block(fieldType="NOPE")); val("both_types", block(bubbleValues=["A"], direction="vertical")); val("no_origin", block(origin=None)); val("no_labels", block(fieldLabels=None)); val("no_gaps", block(bubblesGap=None, labelsGap=None))
val("bad_label", block(fieldLabels=["a.b"])); val("label_number", block(fieldLabels=[5])); val("huge_range", block(fieldLabels=["q1..100000000"])); val("newline_range", block(fieldLabels=["q1..3000\n"])); val("fields_env", block(fieldLabels=["q1..81"]), env={"OMR_MAX_TEMPLATE_FIELDS": "80"}); val("gap_negative", block(bubblesGap=-1)); val("gap_string", block(bubblesGap="x")); val("bad_direction", block(fieldType=None, bubbleValues=["A"], direction="up"))
val("proc_unknown", tpl(preProcessors=[{"name": "X", "options": {}}])); val("proc_no_options", tpl(preProcessors=[{"name": "CropPage"}])); val("proc_no_path", tpl(preProcessors=[{"name": "CropOnMarkers", "options": {}}])); val("proc_extra", tpl(preProcessors=[{"name": "CropPage", "options": {"a": 1}}])); val("levels_range", tpl(preProcessors=[{"name": "Levels", "options": {"low": 2}}])); val("many_errors", tpl(fieldBlocks={f"b{i}": {"fieldType": 5} for i in range(60)})); val("custom_labels_bad", tpl(customLabels={"Roll": "x"})); val("empty_value_bad", tpl(emptyValue=5))
val("array_body", [1]); add("validate_bad_json", path=V, body="{bad", headers={"content-type": "application/json"}); add("validate_nothing", path=V); add("validate_file", path=V, parts=[("template", "t.json", json.dumps(S1))]); add("validate_file_bad", path=V, parts=[("template", "t.json", "{bad")]); add("validate_empty_multipart", path=V, parts=[("x", None, "1")])
for p in sorted(S.glob("**/template*.json")):
    add(f"validate_{p}", path=V, parts=[("template", "t.json", p)])
D = "/api/omr/process"; E = {"OMR_ALLOWED_DIR": "$ROOT/samples"}
add("dir_disabled", json_body={"directory": "x"}); add("dir_missing_key", json_body={}, env=E); add("dir_array", json_body=[1], env=E); add("dir_bad_json", body="{bad", headers={"content-type": "application/json"}, env=E)
for n, d in (("traversal", "../"), ("absolute", "/etc"), ("not_found", "nope"), ("null", "a\0b"), ("number", 5), ("empty", ""), ("no_template", "sample6/doc-scans")): add("dir_" + n, json_body={"directory": d}, env=E)
add("dir_no_images", json_body={"directory": "sample2"}, env=E); add("dir_bad_bool", json_body={"directory": "community/Shamanth", "include_image": "maybe"}, env=E)
add("dir_shamanth", json_body={"directory": "community/Shamanth"}, env=E, compare="shape")
for o, e in (("http://a.com", "http://a.com"), ("http://b.com", "http://a.com"), ("http://a.com", "*"), ("http://[::1]:3000", "http://[0:0:0:0:0:0:0:1]:3000/"), ("http://x.a.com", "http://*.a.com"), ("http://a.com", "")):
    add(f"cors_get {o} allowed {e}", "GET", "/api/health", headers={"Origin": o}, env={"OMR_CORS_ORIGINS": e})
def sample(name, image, template, marker=None, **k):
    add(name, parts=[("image", Path(image).name, Path(image)), ("template", "template.json", Path(template))] + ([("marker", "omr_marker.jpg", Path(marker))] if marker else []) + k.pop("extra", []), compare="shape", **k)
sample("sample1", S/"sample1/MobileCamera/sheet1.jpg", S/"sample1/template.json", S/"sample1/omr_marker.jpg", extra=[("config", "c.json", S/"sample1/config.json")])
sample("sample2_image", S/"sample2/AdrianSample/adrian_omr.png", S/"sample2/template.json", extra=[("include_image", None, "true"), ("include_aligned", None, "1")])
sample("sample2_csv", S/"sample2/AdrianSample/adrian_omr.png", S/"sample2/template.json", path="/api/omr/process?format=csv")
add("v2_default_template", parts=[("image", "a.jpg", IMG/"v2_photo.jpg")], compare="shape")
add("v2_batch", path="/api/omr/batch", parts=[("image", "a.jpg", IMG/"v2_photo.jpg"), ("image", "a.jpg", IMG/"v2_photo.jpg"), img()], compare="shape")
add("v2_csv", parts=[("image", "a.jpg", IMG/"v2_photo.jpg"), ("format", None, "csv")], compare="shape")
for c in cases:  # images in answers are only checked for being images
    def cut(o):
        if isinstance(o, dict): return {k: ("<png>" if k in ("processed_image", "aligned_image") else cut(v)) for k, v in o.items()}
        return [cut(v) for v in o] if isinstance(o, list) else o
    if "json" in c["expect"]: c["expect"]["json"] = cut(c["expect"]["json"])
(OUT / "cases.json").write_text(json.dumps(cases, ensure_ascii=False, indent=1))
print(len(cases))
for c in cases: print(c["name"], c["expect"]["status"], json.dumps(c["expect"].get("json", c["expect"].get("text")), ensure_ascii=False)[:230])
