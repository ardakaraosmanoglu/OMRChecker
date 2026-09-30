# TYT mobile benchmark

Template, config and marker for the 160-question TYT sheet photographed with a phone.

The labelled photos themselves live in `private/` and are **not committed**: they are
real student sheets with handwritten names and phone numbers. `private/.gitignore`
ignores everything in that folder except itself.

What is in `private/` (local only):

- `m001.jpg` ... - anonymised copies of the benchmark photos (EXIF removed).
- `ground_truth.json` - hand-made labels (`labeled_by: visual-agent`,
  `verified: false`) for `PhoneNumber`, `KurumNo`, `ExamNo` and `q1..q160`. A blank
  answer is `""`, a multi-mark is stored joined (`"BD"`). Pages that are not a sheet
  have `"expected_error": true`.
- `source_map.json` - anonymous name to original path. Never commit or share it.

Run the benchmark (this folder plus `../scan`):

    python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases

Without `private/` the run only covers the public scans in `../scan`.
