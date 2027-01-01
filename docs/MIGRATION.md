# From the Python service to version 2

Requests of old clients work unchanged. `fixtures/contract/cases.json` holds 130 requests with
the answers the Python service gave; `cargo test -p omr-api --test contract` sends them all
to the new one. For 125 the answer is the same: byte for byte the same values for errors and
validations, the same keys, types and answers for sheets that are read.

## Answers that differ

| Request | Before | Now |
|---|---|---|
| Picture with more pixels than Pillow opens (about 179 million) | 400 `invalid_image`, "corrupt" | 400 `invalid_image`, "too large" |
| File name with a NUL byte | 400 `invalid_file_type` | 400 `bad_request` |
| CSV of several sheets | keys inside the cells in the order Python made them | keys in alphabetical order |
| Second TYT sheet (with ArUco markers), no template sent | `KurumNo` and similar fields got the flag `multi_marked` because the first sheet's template was used for the review | reviewed with the right template; these fields now also have `status` |
| Template with an empty `fieldBlocks` | `"valid": true` | `"valid": false` with the reason: no sheet can be read with it |

Also different, but not covered by a recorded request:

- **`ambiguous` fields have an empty value.** The old service gave its best guess. The guess
  is still visible in `field_confidence.<label>.bubbles[].marked`.
- A JPEG that was cut off is refused with 400 `invalid_image`. Before, the missing part was
  read as unanswered questions.
- `config` is checked to be a JSON object and has no other effect: its thresholds belonged to
  the old method. `auto_align` is accepted and has no effect either, alignment is always on.
- The CSV of one sheet has its columns in a fixed order (joined and single fields sorted, q2
  before q10); the order was random before.
- A result with `processing_failed` can have `details` with the reason, when the template
  describes an impossible sheet.
- A joined number with a missing digit has the status `blank_low_conf` instead of `ok`, and the missing digits are in
  `review_queue`. Before, only the flag `empty` told about it.
- A template whose joined field has no parts, or the name of another field, is refused: one of the two values
  would be lost.
- `intensity` and `confidence` are measured differently. Do not compare them with stored values.

## New

Answers have more keys. Clients that refuse unknown keys have to allow them:

| Key | |
|---|---|
| `photo_warnings` | faults of the photo, an empty list for a good one |
| `retake` | `recommended` and `reasons`: whether a new photo helps; also for sheets that were not found |
| `metadata.template` | `tyt_v1`, `tyt_v2` or `custom` |
| `review.fields.<name>.digits`, `.usable` | for joined numbers only: every printed place, and whether the number may be used for matching |

The CSV of one sheet has four more columns at its end: `needs_review`, `review_reasons`, `review_fields`,
`retake_reasons`. The table of several sheets has `photo_warnings` and `retake`.

PDF files as `image` (every page is one sheet), `/api/ready`, `/api/openapi.json`, the
errors `overloaded` (503) and `timeout` (504), and the settings `OMR_WORKERS`, `OMR_MAX_REQUESTS`,
`OMR_TIMEOUT_SECONDS`, `OMR_MAX_BODY_MB` and `OMR_PORT`.

## Gone

- The web pages `/ui`, `/test` and `/bulk`. They only used the API; the files are in `arsiv/web/`.
- The command line program and the scoring with answer keys (`evaluation.json`). The API never offered
  scoring. The program still runs from `arsiv/`.
- `OMR_DEBUG`.

## Switching

1. Run both services side by side; send copies of real requests to the new one and compare
   `response`. Fields with a status other than `ok` belong in a review queue.
2. Point clients to the new service. No client change is needed.
3. To go back, start the old one: `cd arsiv && pip install -r requirements.txt && python -m api.app`.
