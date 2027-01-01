# TYT mobile benchmark

Template, config and marker for the 160-question TYT sheet photographed with a phone.

The labelled photos themselves live in `private/` and are **not committed**: they are
real student sheets with handwritten names and phone numbers.
`samples/edge_cases/.gitignore` ignores every `private/` folder of the benchmark, and
`private/.gitignore` ignores everything in this one except itself.

What is in `private/` (local only):

- `m001.jpg` ... - anonymised copies of the benchmark photos (EXIF removed).
- `ground_truth.json` - hand-made labels (`labeled_by: visual-agent`,
  `verified: false`) for `PhoneNumber`, `KurumNo`, `ExamNo` and `q1..q160`. A blank
  answer is `""`, a multi-mark is stored joined (`"BD"`). Pages that are not a sheet
  have `"expected_error": true`.
- `source_map.json` - anonymous name to original path. Never commit or share it.

Run the benchmark (this folder plus `../scan`). The pipeline writes `CheckedOMRs/` and
`Results/*.csv` (with phone numbers) for every page, so when `private/` exists the
output folder must be strictly below it (`private/out`, not `private` itself); the
tool refuses any other `-o`. With two `private/` folders in the dataset, run one
dataset folder at a time. The pipeline also scans the output folder and
`private/review/` as sheets, even on a clean run: metrics are not affected, the run
only takes longer, so delete `private/out` after the run (a permanent fix needs
the pipeline to skip the output folder).

    python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases \
        -o samples/edge_cases/tyt_mobile/private/out

Use `--require-verified` (exit 3 when no label is human-verified) next to
`--min-accuracy` in CI, otherwise the gate is skipped and exits 0 while nothing is
verified.

Label review images go to `private/review/` (`review_labels.py`; its temporary
pipeline output is created in `private/` and deleted again). Confirm pages with
`--mark-verified <id from diff.md> --by "<name>"` only after a person checked them.

Without `private/` the run only covers the public scans in `../scan`.
