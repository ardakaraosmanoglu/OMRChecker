# API

The full description is served at `/api/openapi.json`. Errors always look like
`{"status": "error", "error_code": "...", "message": "...", "details": [...]}`; `details` only when
there are any.

| Route | Purpose |
|---|---|
| `POST /api/omr/process` | read one or several sheets |
| `POST /api/omr/batch` | the same |
| `POST /api/omr/validate-template` | check a template |
| `GET /api/health` | the process is alive |
| `GET /api/ready` | 200 when new work is accepted, 503 when full or shutting down |
| `GET /api/openapi.json` | OpenAPI 3.1 |
| `GET /tara` | page to photograph a sheet with a phone and see the reading (Turkish) |

To use the page, open `http://<address of the computer>:8080/tara` on a phone in the same network. The service has no login:
keep it inside a network you trust.

## Reading

```bash
curl -F image=@sheet.jpg localhost:8080/api/omr/process
curl -F image=@1.jpg -F image=@2.png -F image=@scan.pdf localhost:8080/api/omr/process
curl -F image=@sheet.jpg -F template=@form.json -F marker=@marker.jpg localhost:8080/api/omr/process
curl -F image=@sheet.jpg "localhost:8080/api/omr/process?format=csv" -o results.csv
```

| Part | |
|---|---|
| `image` | PNG, JPEG or PDF; repeat it for several. The name must end in one of these; whether a picture is PNG or JPEG is told by its content |
| `template` | a file or text, see [TEMPLATES.md](TEMPLATES.md). Without it both TYT sheets are recognised |
| `marker` | the picture at the corners, for templates that need one of their own |
| `include_image` | `true` adds `processed_image`: the page with a box around every bubble (base64 PNG) |
| `include_aligned` | `true` adds `aligned_image` and `field_blocks`, for a single sheet |
| `format` | `csv` for a table instead of JSON |

One sheet gives one result, several give `{status, total, successful, failed, review_count,
review_queue, results}`. Pages of a PDF are named `scan_page1.pdf`, `scan_page2.pdf` and so on.

```json
{
  "status": "success",
  "file_name": "sheet.jpg",
  "response": { "PhoneNumber": "5001234567", "KurumNo": "000454", "q1": "A", "q2": "", "q3": "BD" },
  "raw_response": { "kurum1": "0", "q1": "A" },
  "field_confidence": { "q1": { "status": "ok", "confidence": 1.0, "bubbles": [] } },
  "review_queue": ["q3"],
  "photo_warnings": [],
  "retake": { "recommended": false, "reasons": [] },
  "review": { "needs_review": true, "reasons": ["multi_marked"], "threshold": 0.25,
              "confidence": null, "fields": {
                "KurumNo": { "value": "000454", "digits": ["0", "0", "0", "4", "5", "4"],
                             "usable": true, "status": "ok", "flag": "ok", "flags": [],
                             "confidence": 1.0 } } },
  "metadata": { "template": "tyt_v2", "image_dimensions": [1920, 1080], "multi_marked": true,
                "multi_marked_count": 1, "multi_roll": false },
  "processing_time": 0.16
}
```

**Use the status, not only the value.** An empty value is a blank answer when the status is `ok`, but an answer that
could not be told when it is `ambiguous`. All statuses are in [ARCHITECTURE.md](ARCHITECTURE.md).
`confidence` orders fields by doubt; it is not a probability.

**Match a student, a school or an exam only by a number whose `review.fields.<name>.usable` is
`true`.** `value` strings the digits together, so a missing digit moves the ones after it, and a missing
one next to a double one gives a number of the right length that is wrong. `digits` has one entry for every
printed place, `null` where nothing could be read. A number that is not usable always has a `flag`
other than `ok`, one of the reasons `incomplete_field`, `multi_marked` or `low_confidence`, and its doubtful
digits in `review_queue`. Its `status` is `ok` only when the one reason is a confidence below `OMR_REVIEW_THRESHOLD`. When one digit is
`ambiguous` the `value` still holds the others.

`review_queue` lists every label a person has to look at, and `review.needs_review` is `true`
exactly when it is not empty. The reasons are in `field_confidence.<label>.status`; a label whose status is
`ok` is there because it is a blank digit of a number or because its confidence is below
`OMR_REVIEW_THRESHOLD`. Several marks for one question are reported too: only the school can say
how they count.

`metadata.template` says which sheet was recognised: `tyt_v1`, `tyt_v2`, or `custom` for a template
that came with the request. Whether it is a TYT or an AYT is not printed in a readable way and is not guessed.

`photo_warnings` names faults of the photo: `blur`, `curl` (the paper does not lie flat) and `glare`
(light washes the print out). The answers are given all the same. Ask for a new photo while the sheet is still at hand:
far fewer answers will need a check. `retake.recommended` puts it into one flag: it is `true` for these
faults, when more than 15 % of the fields are in doubt (`many_uncertain`), and when no sheet was found.

In the CSV of one sheet the columns `needs_review`, `review_reasons`, `review_fields` and `retake_reasons`
come last; lists in them are separated by semicolons. A cell with an answer looks the same whether it is certain or not: do not use a row without them.
`outputColumns` of a template has no effect on the table.

A photo without a sheet is answered with 200, `"status": "error"` and `marker_not_found`, so that
one bad photo does not spoil a batch. A file that is no picture at all makes the whole request
fail with 400.

## Reading a folder on the server

Off unless `OMR_ALLOWED_DIR` is set. The folder needs a `template.json`; PNG and JPEG files in it are read.

```bash
curl -H 'Content-Type: application/json' -d '{"directory": "class-a"}' localhost:8080/api/omr/process
```

## Error codes

| Status | Codes |
|---|---|
| 400 | `bad_request` `empty_file` `invalid_directory` `invalid_file_type` `invalid_image` `invalid_json` `invalid_parameter` `invalid_request_format` `invalid_template` `missing_directory` `missing_image` `missing_template` |
| 403 | `directory_mode_disabled` `directory_not_allowed` |
| 404, 405 | `not_found` `directory_not_found`, `method_not_allowed` |
| 413 | `payload_too_large` `too_many_images` |
| 503 | `overloaded`; wait as long as `Retry-After` says |
| 504 | `timeout` |
| 500 | `internal_error` |
| 200, in a result | `marker_not_found` `invalid_image` `processing_failed` |

## Settings

| Variable | Default | |
|---|---|---|
| `OMR_PORT` | 8080 | |
| `OMR_WORKERS` | number of cores | sheets read at the same time |
| `OMR_MAX_REQUESTS` | 64 | requests held at the same time |
| `OMR_TIMEOUT_SECONDS` | 300 | for a whole request, its upload included |
| `OMR_MAX_BODY_MB` | 50 | size of a request |
| `OMR_MAX_IMAGES` | 100 | images and PDF pages in one request |
| `OMR_MAX_IMAGE_PIXELS` | 50000000 | width times height of an image or a template's page |
| `OMR_MAX_TEMPLATE_FIELDS` | 2000 | |
| `OMR_REVIEW_THRESHOLD` | 0.25 | fields with a lower confidence are reviewed too, whatever their status. It can only add to the queue: what the reader itself doubts is always in it |
| `OMR_CORS_ORIGINS` | none | origins separated by commas, or `*` |
| `OMR_ALLOWED_DIR` | none | root of folder mode |
| `RUST_LOG` | `info` | |

The service has no login and speaks plain HTTP: put it behind a proxy that offers both. In the
worst case it holds `OMR_MAX_REQUESTS` x `OMR_MAX_BODY_MB` of uploads; lower one of them
where memory is short.
