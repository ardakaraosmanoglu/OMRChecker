# Accuracy benchmark

## 0. Real user photos (grid alignment), newest result

Status: **on an independent test split, 96.9% of questions end to end and 99.9% on
the sheets the pipeline accepts.** The labels were written by visual agents and are
**not verified by a person**; a second model re-read 360 questions blind and
disagreed on none, which is not a human check. The 99% goal is met only for accepted
sheets; about one sheet in ten of the hard photos is still rejected.

Data: 3141 phone photos sent by real users (`optik-forms/`, git-ignored, personal
data). 100 were drawn at random and labelled blind (`outputs/realforms/`, git-ignored):
86 complete TYT sheets, 5 partly visible, 9 other forms or non-sheets. Split by a
hash of the file name: dev / calibration / test.

| | questions | original | now |
| --- | --- | --- | --- |
| dev + calibration (53 sheets, tuned on) | 8443 | 81.3% | 91.8% |
| **test (33 sheets, not tuned on)** | 5269 | 85.0% | **96.9%** |
| test, accepted sheets only (32) | 5110 | 95.7% | 99.90% (5 wrong) |
| test, wrong and not queued for review | | 182 | 3 |
| test, non-sheets rejected | | 4/5 | 5/5 |

- End to end counts a rejected sheet as 160 wrong answers. Rejected: 4 of 53
  (hand-held curved, crumpled, folded, small with cut-off markers) and 1 of 33 (dark).
- 95% interval of the test figure, resampled by sheet: about 91-100%. 33 sheets show a
  large gain; they do not pin down the rejection rate (1/33: 0.1-16%).
- The dev + calibration figure is in-sample: reading constants and the crop limits
  (`src/constants/image_processing.py`, `src/grid_align.py`) were set on those sheets.
- The test split was scored after the code was frozen, then five review fixes followed
  (opt-in per template, upside-down retry, review flags for slipped blocks and glare,
  two crash/leak fixes). None was tuned on test sheets and the answers on the test
  split did not change, but the split is no longer untouched.
- Phone, exam and institution numbers were not labelled: no figure for them.
- Measured with Python 3.12, numpy 2.5, OpenCV 5.1. **Python 3.14 with numpy 2.2.6
  miscomputes array expressions inside functions: do not run the pipeline on it.**

What changed (`src/grid_align.py`, on for templates whose `CropOnMarkers` has a
`tableFrame`):

- Crop candidates from the table frame, the markers and a whole-photo marker search,
  each fitted to the printed bubble grid; the best fit wins, a bad fit is rejected.
- The crop is re-warped through all bubbles (homography, then a smooth bend for curved
  paper), then every question row is placed on its printed circles.
- A bubble is read as the fill of the disk inside its outline with the lighting
  divided out, against one threshold per sheet.
- Blocks whose rows may have slipped and blank rows with glare go to manual review.

Reproduce (private data needed):

    python3 -m src.tests.benchmark.real_forms run --tag now --only-labelled
    python3 -m src.tests.benchmark.real_forms score --tag now --split test

Open: the rejected-but-readable sheets (curved and crumpled paper), glare that hides
a mark completely, human verification of the labels, other sheet designs (the crop
limits are fitted to this one).

The sections below describe the earlier 26-page benchmark and are kept for history.

Status: **98% target not met.** Best measured phone-photo accuracy is 86.3% of fields
(API defaults); document scans are at 100% on a 5-page set. Every number below was
computed against labels written by a visual agent and **not verified by a person**, so
none of them is a proven accuracy. The 98% goal is neither reached nor proven.

Measured at commit `e318c24` (merge of the five parallel work streams), opencv 4.14.0,
numpy 2.5.3, Python 3.14. "Labels unverified" applies to every row.

## 1. Summary

- Goal: 98%+ accuracy on scanned and phone-photographed sheets, doubtful bubbles
  routed to manual review.
- Scans: 100% of 49 fields, 5 pages. Too small to say anything about scan quality in
  general.
- Phone photos: 86.3% of 4238 fields on 26 pages (API defaults), 78.7% with the
  committed benchmark `config.json`. 4 of 26 pages are read completely right.
- Review queue: 7.7% of the fields are flagged; the fields outside the queue are 91.6%
  correct. 330 of the 581 errors are silent (not flagged), so the queue alone cannot
  close the gap.
- Most errors are pipeline errors (wrong crop, thresholds), not label errors, but the
  labels themselves are still unchecked.

## 2. Dataset

| set | location | pages | labelled fields | in git |
| --- | --- | --- | --- | --- |
| scan | `samples/edge_cases/scan/` | 5 (`sample5` x2, `sample6` x3) | 49 | yes |
| tyt_mobile | `samples/edge_cases/tyt_mobile/private/` | 29 files: 26 sheets + 3 non-sheet pages | 4238 (26 pages x 163) | no (git-ignored) |

- The mobile pages are anonymised copies (`m001.jpg` ...), EXIF removed, from a pool
  of 3551 unlabelled phone photos of the TYT 2026 sheet. They contain handwritten
  names and phone numbers: they never go into the repo, an issue, or a report.
  Reports below hold page ids and counts only. Do not run `--adapter` on raw pool
  files named after their source: `review.pages` lists every page id.
- `ground_truth.json` has `labeled_by: visual-agent`, `verified: false` for every
  entry. 3 mobile pages are not sheets (`expected_error`); the pipeline should reject
  them.
- Template, config and marker for the mobile set: `samples/edge_cases/tyt_mobile/`.
- A device mix exists (6 named phone models, 20 pages without a device), but with 1
  page per model no per-device claim is possible.

## 3. Method

- **CLI path:** `src.entry.entry_point` -> Results CSV -> compare with
  `ground_truth.json`. Uses the config next to each template (`config.json`).
- **API path (`--adapter`):** every page goes through
  `src.api_adapter.process_omr_image`, the code the API and web UI run. Default: the
  API default config (`api/utils.py:get_default_config`: `MIN_JUMP` 8,
  `CONFIDENT_SURPLUS` 15). `--folder-config` additionally sends the template folder's
  `config.json` (for tyt_mobile that sets `MIN_JUMP` 10 on top of the API defaults;
  for the scans it overrides the API default's mobile processing dimensions with the
  scan ones).
- Only the API path yields `field_confidence` / `review_queue`, so the review numbers
  exist only for it.
- Tool: `src/tests/benchmark/measure_accuracy.py`. Gates: `--min-accuracy` (on
  human-verified labels only; skipped when there are none), `--require-verified`.
- Private data rule: when the dataset has a `private/` folder, `-o` must be a folder
  inside it (`private/out`); delete it after the run.

## 4. Metrics

- Field accuracy: exact match of one labelled field (a question, or an id field such
  as `PhoneNumber`). "Processed" counts pages the pipeline produced a row for,
  "end-to-end" counts unread pages as fully wrong (identical here: every sheet was
  read).
- Question accuracy: every `q<n>` label (`q1..q160` on the phone sheet, `q1..q10` on the scans); page exact: every field of the page right.
- `review_rate`: fields in the review queue / fields, counted per ground-truth label:
  a multi-strip field (`PhoneNumber`, 10 strips) counts once, with the status of its
  first flagged strip, so it is below the API's own `len(review_queue)`. `auto_accuracy`: accuracy of the
  fields **not** in the queue, i.e. what would be accepted automatically.
- Error capture rate: wrong fields that were queued / all wrong fields. A queued
  error is caught by manual review; a silent one is not.
- Error classes: `missed_mark` (marked, read blank), `false_mark` (blank, read one
  bubble), `false_multi` (blank, read several), `multi_incl_truth` (right answer plus
  extra bubbles), `multi_wrong`, `wrong_choice`, `id_field` (multi-strip fields).
- Confidence constants (`src/constants/common.py`): `CONFIDENCE_NORM` 40,
  `LOW_CONFIDENCE_THRESHOLD` 0.25, `AMBIGUOUS_MARGIN` 6. Not calibrated.

## 5. Results

Baseline before the five work streams (31 pages, CLI): processed 82.1%, end-to-end
54.0%, mobile 53.5%, scan 100%.

### Scan (5 pages, 49 fields, labels unverified)

| run | field accuracy | page exact | queued fields | auto accuracy |
| --- | --- | --- | --- | --- |
| CLI | 100% | 5/5 | n/a | n/a |
| API path + folder config | 100% | 5/5 | 2/49 (4.1%) | 100% of 47 |
| API path, API defaults only | 53.1% end-to-end (4 of 5 pages read; 100% on those) | - | - | - |

The last row is a config effect, not an accuracy loss: `sample5/ScanBatch1/camscanner-1.jpg`
is rejected under the API default's mobile processing dimensions; the template
folder's config overrides them with the scan values. Both queued scan fields
were read correctly.

### Phone photos (26 pages, 4238 fields, labels unverified)

| run | field acc. | question acc. | page exact | pages >= 98% |
| --- | --- | --- | --- | --- |
| CLI, `config.json` (`MIN_JUMP` 10, surplus default) | 78.69% | not measured | 4/26 | 8/26 (ad-hoc) |
| API path, API defaults (`MIN_JUMP` 8, surplus 15) | 86.29% | 86.68% | 4/26 | 10/26 |
| API path + folder config (`MIN_JUMP` 10, surplus 15) | 82.92% | 83.25% | 4/26 | 8/26 |

The `pages >= 98%` counts of the two API-path rows are reproducible: they are the
number of entries with `accuracy >= 0.98` in `review.pages` of the `--adapter` JSON
report (per-page `fields`, `accuracy`, `queued`, keyed by page id). The CLI row
(8/26) comes from an ad-hoc script: the CLI report has no per-page accuracy, so it is
not reproducible with the committed tool.

The API defaults were tuned on this same set (phase 5), so 86.3% is an in-sample
number. Phase 5 reported 86.15% and QA measured 86.10% with ad-hoc scripts; the
committed tool gives 86.29%. The question-level numbers match QA's to the digit; the
0.1-0.2 point field-level difference comes from QA's own aggregation, which was not
committed.

`config.json` of tyt_mobile is still untuned; aligning it with the API defaults would
move the CLI number from about 78.7% to about 86%.

### Review queue (API path, phone photos)

| | API defaults | + folder config |
| --- | --- | --- |
| queued fields | 324 (7.65%), on 25 of 26 pages | 533 (12.58%) |
| accuracy of queued fields | 22.5% | 27.6% |
| auto accuracy (outside queue), all fields | 91.57% of 3914 | 90.88% of 3705 |
| auto accuracy, questions only | 91.74% | 91.07% |
| errors / queued / silent | 581 / 251 / 330 | 724 / 386 / 338 |
| error capture rate | 43.2% | 53.3% |

Queue statuses (API defaults): `multi_marked` 222, `low_confidence` 58, `ambiguous`
41, `blank_low_conf` 3.

Other QA figures (ad-hoc script, not reproducible with the committed tool): outside
the queue and without the two badly cropped pages (m020, m024) 95.1% of questions;
also without m001, m002, m027, 95.9%.

## 6. Error taxonomy (phone photos, API defaults, 581 errors)

| class | total | queued | silent |
| --- | --- | --- | --- |
| `missed_mark` | 278 | 1 | 277 |
| `false_multi` | 128 | 128 | 0 |
| `multi_incl_truth` | 55 | 55 | 0 |
| `false_mark` | 52 | 23 | 29 |
| `wrong_choice` | 39 | 16 | 23 |
| `multi_wrong` | 16 | 16 | 0 |
| `id_field` | 13 | 12 | 1 |

Cause, from QA's visual inspection of the worst pages:

- **Silent alignment/crop failure, 213 errors (37%):** m020 (raw EXIF photo) and m024
  (blurred, skewed). The crop is wrong, the grid does not sit on the bubbles, and no
  error is raised, so the page is read anyway.
- **Threshold errors, 224 errors (39%):** m001 and m002 (dark), m027 (blurred), m004
  (low contrast, crop fine but dark marks not read).
- **Remaining 144 errors on 18 pages:** mostly silent `missed_mark` (e.g. m021 q29-q40
  are visibly filled but read blank: pipeline error). Some `false_multi` on clean
  pages may be a labelling-policy question (faint or erased marks counted as blank).
- **Label doubt:** weak evidence. 30 fields are described in the label notes as
  half-dark/uncertain, 21 of them are in the error list. The pages inspected by eye
  (m004, m020, m021, m024) were pipeline errors, not label errors. Only a human check
  can settle it.
- The non-sheet page m007 is accepted and read (2 of 3 non-sheet pages are rejected).

The queue is almost purely a net for multi-mark errors; blank reads that should be
marked (277 of 330 silent errors) pass unflagged.

## 7. Known limits

- Labels are unverified; there is no human-verified subset, so the `--min-accuracy`
  gate cannot fail.
- Scan set: 5 pages. Mobile set: 26 pages, 1 per device for named devices.
- The mobile tuning (`MIN_JUMP` 8, `CONFIDENT_SURPLUS` 15) is in-sample.
- A wrong crop is not detected: `CropOnMarkers` fallback (flat-field normalisation,
  multi-scale matching, geometric-consistency check) rescued 38 more crops on the
  phone pool with no regression, but one confirmed wrong crop exists
  in the source pool. A crop aspect check against `pageDimensions` was deferred.
- Otsu fallback can produce a spurious threshold on a soft-gradient blank page (QA
  finding of phase 1, `src/core.py`).
- Confidence is not calibrated (`src/constants/common.py`).
- opencv 4.12: 3 alignment tests fail (`test_preprocessing_robustness.py`); 4.14: all
  pass. QA's run of the phone set under 4.12 gave 78.72%. `requirements.txt` sets
  `opencv-python>=4.8.0` only.
- Snapshot tests need `TZ=Asia/Kolkata` (set by `src/tests/conftest.py`).

## 8. The gap to 98% and remaining work

Reaching 98% of 4238 fields means at most 84 wrong fields; the API path has 581, and
330 of them are not even flagged.

1. **Human verification (blocker for any claim).** A person checks the pages with
   `review_labels --mark-verified <ids> --by "<name>"` (agents must not run it), then
   re-measure with `--require-verified --min-accuracy 0.98`.
2. **Silent crop failure (213 errors):** check the cropped page's aspect/geometry
   against `pageDimensions` and return a marker error or queue the page.
3. **Silent `missed_mark` (277):** thresholds on dark/blurred/low-contrast pages, plus
   queue protection for blank reads that sit near the threshold.
4. **Align `samples/edge_cases/tyt_mobile/config.json`** with the API defaults
   (78.7% -> about 86%), and fix the stale comment in `api/utils.py` (says
   `MIN_JUMP` 10 / `CONFIDENT_SURPLUS` 5, code uses 8 / 15).
5. **Re-tune out of sample:** the parameters were fitted on the 26 pages being
   measured; use a held-out part once verified labels exist.
6. **`requirements.txt` opencv bound:** decide on a minimum (4.14 passes everything,
   4.12 fails three alignment tests).
7. **More data:** many more scan pages; the 3551-photo pool still has no labels.

Documentation follow-ups outside this phase's write scope (not changed):

- `API_README.md`: `OMR_REVIEW_THRESHOLD` default is 0.25 (`LOW_CONFIDENCE_THRESHOLD`),
  not 0.5; the threshold only applies to bare numeric confidences, a core `status`
  decides otherwise; the `review` block (`needs_review`, `reasons`, batch
  `review_count`) is documented in one sentence only.
- `API_USAGE.md`: example has no `review` block; `marker=@inputs/omr_marker.jpg` but
  the marker is `api/defaults/omr_marker.jpg`.
- `web/README.md`: does not mention the review panel (filter, search, CSV/JSON export,
  `omrReviewQueue.v1` in localStorage); points to `inputs/` instead of
  `api/defaults/`; says to open the page via `file://` or `:3000` and "CORS already
  enabled", but CORS is opt-in (`OMR_CORS_ORIGINS`), the right URL is
  `http://127.0.0.1:8080/`; contains a hard-coded user path.
- `src/api_adapter.py` writes the marker to the fixed path `/tmp/omr_marker_temp.jpg`
  (shared between concurrent requests, never removed).

## 9. Reproduce

```bash
# opencv 4.14 recommended; snapshot tests need no TZ (conftest sets it)
python3 -m pytest src/tests

# CLI path, scan + phone photos (copy the private set into
# samples/edge_cases/tyt_mobile/private/ first)
python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases \
    -o samples/edge_cases/tyt_mobile/private/out

# API path, one dataset folder at a time
python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases/tyt_mobile \
    --adapter -o samples/edge_cases/tyt_mobile/private/out              # API defaults
python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases/tyt_mobile \
    --adapter --folder-config -o samples/edge_cases/tyt_mobile/private/out
python3 -m src.tests.benchmark.measure_accuracy -i samples/edge_cases/scan \
    --adapter --folder-config -o /tmp/omr_scan_out

# afterwards, always
rm -rf samples/edge_cases/tyt_mobile/private/out
```

`private/out` must be deleted after each run: the pipeline would read its images as
sheets on the next run. Delete the copied mobile images too once you are done.
