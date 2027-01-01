# Templates

A template is a JSON file that says where every bubble is printed. The format is the one of the
previous version; all its templates work, except those that use `FeatureBasedAlignment`, which
the API refuses as before.

A new form that is built like the existing ones needs a new template, no new code.

```json
{
  "pageDimensions": [1240, 1754],
  "bubbleDimensions": [24, 24],
  "customLabels": { "ExamNo": ["exam1..4"] },
  "preProcessors": [
    { "name": "CropOnMarkers", "options": {
        "relativePath": "omr_marker.jpg",
        "sheetToMarkerWidthRatio": 17,
        "tableFrame": [[118, 387], [1122, 387], [1122, 1633], [118, 1633]] } }
  ],
  "fieldBlocks": {
    "ExamNo": { "fieldType": "QTYPE_INT", "fieldLabels": ["exam1..4"],
                "origin": [900, 102], "bubblesGap": 26.5, "labelsGap": 33 },
    "Turkish": { "fieldType": "QTYPE_MCQ5", "fieldLabels": ["q1..40"],
                 "origin": [150, 420], "bubblesGap": 33, "labelsGap": 29.5 }
  }
}
```

| Key | Meaning |
|---|---|
| `pageDimensions` | width and height of the page; every other number uses the same unit |
| `bubbleDimensions` | width and height of a bubble; a block can have its own |
| `fieldBlocks` | groups of evenly spaced questions or digits. `origin` is the upper left corner of the first bubble, `bubblesGap` the distance between options, `labelsGap` between questions |
| `fieldType` | `QTYPE_MCQ4`, `QTYPE_MCQ5`, `QTYPE_INT` (0-9), `QTYPE_INT_FROM_1` (1-9, 0); or `bubbleValues` with `direction`. At least two options are needed: a mark is told by comparing it with the others |
| `fieldLabels` | names; `q1..40` stands for forty of them |
| `startsWith` | what the first field of a block always says, such as `"5"` for mobile phone numbers. A block that begins otherwise is reported as a whole: it may have been read a row off |
| `customLabels` | fields joined from several strips, such as a phone number. Values are text, leading zeros stay. The name must not be that of another field, and the list must not be empty |
| `emptyValue` | what a blank field gets, by default an empty text |

## How the sheet is found

With `CropOnMarkers`, page coordinates start at the centre of the upper left marker and end at
the centre of the lower right one. Any of these is enough, more of them help:

- `arucoMarkers`: `[x, y, width, height]` of ArUco markers (4x4) number 0, 1, 2 and so on. The most reliable
  choice for a new form; six or more, so that a covered corner does no harm.
- `tableFrame`: the corners of the largest ruled box, clockwise from the upper left.
- the marker picture, printed at all four corners, sent as `marker` or taken from the built-in one.

`CropPage` looks for the paper instead. Without any of them the image must be a scan of the page.

## Adding a form

1. Measure the printed form, not the drawing it came from, and write the template.
2. `curl -F template=@new.json localhost:8080/api/omr/validate-template`
3. Send a photo of a blank form with `include_image=true` and look at `processed_image`: every box
   must lie on its bubble.
4. Fill in a form with a known answer for every option of every block, photograph it a few times
   and compare. Add the photo of a form without personal data to `fixtures/samples/expected.json`.
5. For use without sending the template, put it into `templates/` and into `DEFAULT_TEMPLATES` in
   `crates/api/src/lib.rs`, with the name that clients will see in `metadata.template`.

Templates are versioned with the code. A changed print is a new file (`tyt_v3.json`); forms of
the old print stay in circulation.

`omr-eval print FORM.pdf TEMPLATE.json` renders a form at four sizes and lists how far its circles and markers are from where the
template has them. For `tyt_v2` that is less than one unit (0.17 mm), at every size.

## The experimental third sheet

`templates/tyt_v3.pdf` and `tyt_v3.json` are the second sheet with six more markers down its sides; every bubble is where it was.
`experiments/tyt_v3/make_form.py` draws both from one set of measures. So far it has only been tested on drawn photos, see
[the report](DOGRULUK_RAPORU_2027-01.md). The API does not use its template; a printed third sheet is read as `tyt_v2`.
Do not hand it out before printed copies have been photographed.
