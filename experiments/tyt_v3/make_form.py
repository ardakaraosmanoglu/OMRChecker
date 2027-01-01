"""Draws the experimental TYT sheet v3 and writes its template from the same measures.

    python experiments/tyt_v3/make_form.py     (needs opencv and rsvg-convert)

It is the second sheet with six more ArUco markers down its sides, and nothing else: every
bubble stays where it is. A fold across the paper then lies between two markers that are
50 to 60 mm apart instead of 125 to 145 mm.
"""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "arsiv/samples/edge_cases/tyt_v2"))
import make_form as v2  # noqa: E402

v2.MARKERS = v2.MARKERS + [(x, y) for y in (70.5, 181.5, 230) for x in (8, 192)]

if __name__ == "__main__":
    v2.check()
    svg, template = v2.build()
    old = json.loads((ROOT / "templates/tyt_v2.json").read_text())
    assert template["fieldBlocks"] == old["fieldBlocks"], "a bubble has moved"
    (ROOT / "templates/tyt_v3.json").write_text(json.dumps(template, indent=2) + "\n")
    subprocess.run(["rsvg-convert", "-f", "pdf", "-o", str(ROOT / "templates/tyt_v3.pdf")],
                   input=svg.encode(), check=True)
