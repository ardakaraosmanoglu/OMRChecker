"""Draws the TYT sheet v2 (A4) and writes the template that reads it, from one set of
measures, so the print and the template cannot drift apart.

    python samples/edge_cases/tyt_v2/make_form.py     (needs opencv, rsvg-convert)

Phone 10 digits, name, kurum 6 digits, sinav 4 digits, four tests of 40 questions
A-E. All measures in mm.
"""

import base64
import json
import re
import subprocess
from pathlib import Path

import cv2

HERE = Path(__file__).parent
TEMPLATE = HERE.parents[2] / "api/defaults/template_v2.json"  # what the API reads with
PAGE_W, PAGE_H = 210, 297
PX = 1240 / PAGE_W  # template pixels per mm
BUBBLE = 4.0
MARKER = 10.0
# Outer edge 8 mm from the paper edge: printers leave 4-5 mm unprinted, and the print
# often sits a few mm off centre. Students fold the sheet in half both ways (x = 105,
# y = 148.5): no marker lies on a fold, and the cross fold runs between rows 15 and 16.
MARKERS = [  # ArUco DICT_4X4_50 id -> top left corner
    (8, 8), (192, 8), (8, 133), (192, 133), (8, 279), (192, 279),
    # inner pairs, mirrored: without them a fold or curl across x is not seen
    (93, 8), (107, 8), (66, 279), (134, 279),
]
TESTS = [  # name, left edge; 4 mm between the 2nd and 3rd: the sheet is folded there
    ("Türkçe Testi", 20), ("Sosyal Bilimler Testi", 61.5),
    ("Temel Matematik Testi", 107), ("Fen Bilimleri Testi", 148.5),
]
TEST_W, TEST_TOP, TEST_HEAD = 41.5, 65.5, 6
ROW, COLUMN, FIRST_COLUMN = 5.1, 7.1, 10.1  # bubble centres
# Digit columns: field, title, left edge, width, digits per group, column pitch, gap
CODES = [
    ("PhoneNumber", "TELEFON NO", 20, 62.5, (3, 3, 2, 2), 5.6, 1.5),
    ("KurumNo", "KURUM KODU", 127.5, 36.3, (6,), 5.75, 0),
    ("ExamNo", "SINAV NO", 165.3, 24.7, (4,), 5.75, 0),
]
CODE_LABELS = {"PhoneNumber": "phone", "KurumNo": "kurum", "ExamNo": "exam"}
CODE_TOP, CODE_HEAD, CODE_ROW, CODE_H = 6, 5, 4.5, 56.5
NAME = (84.5, 20.5, 41, 42)  # below the two top inner markers

# Black and white: solid black lines and bubbles (a printer turns grey ones into dots),
# grey only as a flat tint in headings and on every other row. Bubbles are filled white,
# so a mark is always seen against white.
TEXT, LINE, HEAD, BAND = "#000", "#000", "#dcdcdc", "#f3f3f3"
STRIP_Y, STRIP_H = 280, 8
BRAND = (82, 128)  # left and right end of logo, name and address: centred on the page


def build():
    svg, blocks = [], {}

    def line(x1, y1, x2, y2, width=0.2, color=LINE):
        svg.append(f'<line x1="{x1:.3f}" y1="{y1:.3f}" x2="{x2:.3f}" y2="{y2:.3f}" '
                   f'stroke="{color}" stroke-width="{width}"/>')

    def box(x, y, w, h, width=0.4):
        svg.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="none" '
                   f'stroke="{LINE}" stroke-width="{width}"/>')

    def text(x, y, size, value, weight="bold", color=TEXT):
        svg.append(f'<text x="{x:.3f}" y="{y + size * 0.36:.3f}" font-size="{size}" '
                   f'font-weight="{weight}" text-anchor="middle" fill="{color}">{value}</text>')

    def bubble(x, y, value):
        svg.append(f'<circle cx="{x:.3f}" cy="{y:.3f}" r="{BUBBLE / 2 - 0.125}" '
                   f'fill="#fff" stroke="{LINE}" stroke-width="0.25"/>')
        text(x, y, 2.2, value, "normal", LINE)

    def block(name, x, y, **rest):
        """x, y: centre of the first bubble"""
        blocks[name] = {
            **rest,
            "origin": [round((x - BUBBLE / 2) * PX), round((y - BUBBLE / 2) * PX)],
        }

    dictionary = cv2.aruco.getPredefinedDictionary(cv2.aruco.DICT_4X4_50)
    for marker_id, (mx, my) in enumerate(MARKERS):
        bits = cv2.aruco.generateImageMarker(dictionary, marker_id, 6)
        cell = MARKER / 6
        svg.append(f'<rect x="{mx}" y="{my}" width="{MARKER}" height="{MARKER}"/>')
        for r, c in zip(*bits.nonzero()):
            svg.append(f'<rect x="{mx + c * cell:.4f}" y="{my + r * cell:.4f}" '
                       f'width="{cell:.4f}" height="{cell:.4f}" fill="#fff"/>')

    def fill(x, y, w, h, color):
        svg.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{color}"/>')

    def small(x, y, size, value, anchor="middle"):
        svg.append(f'<text x="{x:.2f}" y="{y + size * 0.36:.2f}" font-size="{size}" '
                   f'text-anchor="{anchor}" fill="{TEXT}">{value}</text>')

    logo = base64.b64encode((HERE / "logo.png").read_bytes()).decode()
    svg.append(f'<image x="{BRAND[0]}" y="{STRIP_Y}" width="10" height="{STRIP_H}" '
               f'href="data:image/png;base64,{logo}"/>'
               f'<text x="{BRAND[0] + 12}" y="{STRIP_Y + 4.1}" font-size="5.4" '
               f'font-weight="bold" fill="{TEXT}">BesyoGüncel</text>'
               f'<text x="{BRAND[0] + 12.2}" y="{STRIP_Y + 7.8}" font-size="3.25" '
               f'fill="{TEXT}">www.besyoguncel.com</text>')

    for name, title, x, w, groups, pitch, gap in CODES:
        y, prefix = CODE_TOP, CODE_LABELS[name]
        fill(x, y, w, CODE_HEAD, HEAD)
        box(x, y, w, CODE_H)
        line(x, y + CODE_HEAD, x + w, y + CODE_HEAD, 0.3)
        middle = x + w / 2
        if name == "PhoneNumber":  # shows the grouping, and that no 0 goes in front
            small(middle + 12, y + 2.6, 2.5, "(5XX XXX XX XX)")
            middle -= 10
        text(middle, y + 2.5, 3.1, title)
        left = x + (w - sum(groups) * pitch - (len(groups) - 1) * gap) / 2
        first_y, digit = y + 13.25, 1
        for g, size in enumerate(groups):
            box(round(left, 3), y + 5.7, round(size * pitch, 3), 4.6, 0.25)
            for c in range(size):
                if (digit + c) % 2:
                    fill(round(left + c * pitch, 3), y + 10.8, pitch, round(CODE_H - 11.1, 2), BAND)
                if c:
                    line(left + c * pitch, y + 5.7, left + c * pitch, y + 10.3)
                for value in range(10):
                    bubble(left + (c + 0.5) * pitch, first_y + value * CODE_ROW, value)
            block(name + (str(g + 1) if len(groups) > 1 else ""), left + pitch / 2,
                  first_y, fieldType="QTYPE_INT",
                  fieldLabels=[f"{prefix}{digit}..{digit + size - 1}"],
                  bubblesGap=round(CODE_ROW * PX, 2), labelsGap=round(pitch * PX, 2))
            left += size * pitch + gap
            digit += size

    x, y, w, h = NAME
    fill(x, y, w, CODE_HEAD, HEAD)
    box(x, y, w, h)
    line(x, y + CODE_HEAD, x + w, y + CODE_HEAD, 0.3)
    text(x + w / 2, y + 2.5, 3.1, "AD SOYAD")
    small(x + 2, y + 8, 2.6, "Ad", "start")
    small(x + 2, y + 26.5, 2.6, "Soyad", "start")
    line(x + 2, y + 23.5, x + w - 2, y + 23.5, 0.2, LINE)

    bottom = TEST_TOP + TEST_HEAD + 40 * ROW + 1
    for n, (name, left) in enumerate(TESTS):
        fill(left, TEST_TOP, TEST_W, TEST_HEAD, HEAD)
        for q in range(0, 40, 2):
            fill(left, round(TEST_TOP + TEST_HEAD + 0.5 + q * ROW, 3), TEST_W, ROW, BAND)
        box(left, TEST_TOP, TEST_W, bottom - TEST_TOP)
        text(left + TEST_W / 2, TEST_TOP + TEST_HEAD / 2, 3.3, name)
        line(left, TEST_TOP + TEST_HEAD, left + TEST_W, TEST_TOP + TEST_HEAD, 0.3)
        first_y = TEST_TOP + TEST_HEAD + 0.5 + ROW / 2
        for q in range(40):
            y = first_y + q * ROW
            text(left + 4, y, 3.0, q + 1)
            for k, letter in enumerate("ABCDE"):
                bubble(left + FIRST_COLUMN + k * COLUMN, y, letter)
            if q % 5 == 4 and q < 39:  # guides the eye, between two rows of bubbles
                line(left, y + ROW / 2, left + TEST_W, y + ROW / 2, 0.15)
        block(f"MCQBlock{n + 1}", left + FIRST_COLUMN, first_y, fieldType="QTYPE_MCQ5",
              fieldLabels=[f"q{n * 40 + 1}..{n * 40 + 40}"],
              bubblesGap=round(COLUMN * PX, 2), labelsGap=round(ROW * PX, 2))

    # one unbroken frame round all tests: the fallback when the markers are blurred
    right = TESTS[-1][1] + TEST_W
    box(TESTS[0][1], TEST_TOP, right - TESTS[0][1], bottom - TEST_TOP, 0.6)

    page = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{PAGE_W}mm" '
            f'height="{PAGE_H}mm" viewBox="0 0 {PAGE_W} {PAGE_H}" '
            f'font-family="Helvetica, Arial, sans-serif">'
            f'<rect width="100%" height="100%" fill="#fff"/>{"".join(svg)}</svg>')
    template = {
        "pageDimensions": [1240, 1754],
        "bubbleDimensions": [round(BUBBLE * PX)] * 2,
        "customLabels": {
            name: [f"{CODE_LABELS[name]}1..{sum(groups)}"]
            for name, _, _, _, groups, _, _ in CODES
        },
        "preProcessors": [{
            "name": "CropOnMarkers",
            "options": {
                "relativePath": "omr_marker.jpg",
                "sheetToMarkerWidthRatio": 17,
                "arucoMarkers": [
                    [round(v * PX, 2) for v in (x, y, MARKER, MARKER)] for x, y in MARKERS
                ],
                "tableFrame": [[round(x * PX), round(y * PX)] for x, y in (
                    (TESTS[0][1], TEST_TOP), (right, TEST_TOP),
                    (right, bottom), (TESTS[0][1], bottom))],
            },
        }],
        "fieldBlocks": blocks,
    }
    return page, template


def bubble_centres(template):
    """{label: {value: (x, y)}} in page pixels, for filling in test sheets"""
    centres, radius = {}, template["bubbleDimensions"][0] / 2
    for block in template["fieldBlocks"].values():
        prefix, first, last = re.fullmatch(
            r"([a-z]+)(\d+)\.\.(\d+)", block["fieldLabels"][0]).groups()
        x, y = (v + radius for v in block["origin"])
        digits = block["fieldType"] == "QTYPE_INT"
        for i, n in enumerate(range(int(first), int(last) + 1)):
            along = i * block["labelsGap"]
            centres[f"{prefix}{n}"] = {
                value: (x + along, y + k * block["bubblesGap"]) if digits
                else (x + k * block["bubblesGap"], y + along)
                for k, value in enumerate("0123456789" if digits else "ABCDE")
            }
    return centres


def check():
    """Markers mirrored left to right, none on a fold, inside the print margin, or closer than one cell to ink"""
    bottom = TEST_TOP + TEST_HEAD + 40 * ROW + 1
    boxes = [
        NAME, *((x, CODE_TOP, w, CODE_H) for _, _, x, w, _, _, _ in CODES),
        (TESTS[0][1], TEST_TOP, TESTS[-1][1] + TEST_W - TESTS[0][1], bottom - TEST_TOP),
    ]
    quiet = MARKER / 6
    assert {(PAGE_W - x - MARKER, y) for x, y in MARKERS} == set(MARKERS)
    for x, y in MARKERS:
        assert min(x, y, PAGE_W - x - MARKER, PAGE_H - y - MARKER) >= 8
        assert not x - quiet < PAGE_W / 2 < x + MARKER + quiet
        assert not y - quiet < PAGE_H / 2 < y + MARKER + quiet
        for bx, by, bw, bh in boxes:
            gap = max(bx - x - MARKER, x - bx - bw, by - y - MARKER, y - by - bh)
            assert gap - 0.3 >= quiet, (x, y, gap)  # 0.3: half the thickest line
    assert sum(BRAND) == PAGE_W
    for x, y in MARKERS:
        if y > bottom:
            assert x + MARKER + 3 <= BRAND[0] or BRAND[1] + 3 <= x, (x, BRAND)
    first_y = TEST_TOP + TEST_HEAD + 0.5 + ROW / 2
    assert abs(first_y + 14.5 * ROW - PAGE_H / 2) < 0.1


if __name__ == "__main__":
    check()
    svg, template = build()
    TEMPLATE.write_text(json.dumps(template, indent=2) + "\n")
    subprocess.run(["rsvg-convert", "-f", "pdf", "-o", str(HERE / "tyt_v2.pdf")],
                   input=svg.encode(), check=True)
