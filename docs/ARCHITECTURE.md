# Architecture

```
crates/imaging   decode JPEG/PNG/PDF, filters, geometry, connected regions
crates/engine    finds a sheet in a photo and reads its marks; knows nothing about HTTP
crates/api       axum service around the engine
crates/eval      command line tool that measures accuracy and speed
templates/       the two built-in sheets, the corner marker, the printable form
fixtures/        recorded API answers, public samples, a synthetic photo
arsiv/           the previous Python service, not part of any build
```

Dependencies point one way: `api` and `eval` use `engine`, which uses `imaging`. No crate
contains `unsafe` code or starts another process.

## Reading a sheet

1. **Decode** (`imaging::decode`). Only brightness is kept. A JPEG whose long side stays above
   2000 pixels is decoded at a half or a quarter of its size, which saves time
   for photos of modern phones. EXIF orientation is applied. A JPEG without its end marker is refused:
   the missing part would look like unanswered questions.
2. **Propose positions** (`engine::locate`). In turn: numbered (ArUco) markers, the ruled
   table frame, the picture at the four corners, the paper itself, the whole image. Every
   proposal is a perspective map from page to photo. When none of them fits, the table is
   looked for once more as one solid area, which creases, handwriting and pale lines do not
   break up. These positions are guesses: only a grid that comes to rest with every block in
   its place is accepted from them.
3. **Align** (`engine::grid`). The template's bubbles are laid over the photo and a filter that
   answers to printed circles tells how each strip has to move. A robust fit of the
   perspective comes first, then six rounds of a smooth bend (a 6 x 12 grid of control points),
   each allowed to be less stiff than the one before. This follows folded and curled paper.
4. **Doubt the position.** Three checks look for a grid that fits well in the wrong place: rows
   (circles left over beyond a block's end), columns (the median picture beyond one side looks more like a
   bubble than the one under the other side), and how far the strips still move. A
   grid a column off is shifted and aligned again. Blocks, or parts of them, that seem to sit on the neighbouring row or
   column are moved back, one by one and together, when that puts more strips on circles. A block that still seems to sit off gets
   the status `ambiguous`; when too much of the sheet does, the photo is refused. Circles cannot tell when a fold hides a whole row or column: all
   others then lie on their neighbours' circles in perfect order. Two further checks do. The printed question numbers ten rows apart
   end in the same digit and must look alike (`engine::numbers`), and every place of a bubble must have a
   printed circle or a mark. Where the numbers and an empty end of a block agree, the rows behind the fold are
   counted anew and those next to it are left to a person; otherwise the block is doubted.
5. **Measure** (`engine::read`). Mean brightness and pattern of every bubble, in the original
   photo, not in a straightened copy.
6. **Classify.** A bubble is compared with the same letter in the nearest 40 strips, so uneven
   light and print do not matter. Dark marks, faint marks, erased marks and marks that shine
   (as bright as paper, but the printed letter is hidden) have rules of their own.

| Status | Value | Meaning |
|---|---|---|
| `ok` | answer or empty | decided; empty means the question was left blank |
| `multi_marked` | all marked options | more than one mark |
| `ambiguous` | empty | cannot be told; no guess is made |
| `low_confidence` | answer | decided, but a person should look |
| `blank_low_conf` | empty | looks blank, but a person should look |

The engine holds no state between photos, so one value serves all threads.

## The service

- Sheets are read on blocking threads, never on the threads that serve connections.
  `OMR_WORKERS` sheets are read at a time, over all requests. The slot belongs to the work,
  not to the request: after a timeout it is free only when the work has really ended.
- One request puts at most `OMR_WORKERS` sheets into the queue at once, so a request with 100
  photos does not make a request with one photo wait for all of them.
- `OMR_MAX_REQUESTS` limits the requests held in memory. Further ones get 503 with
  `Retry-After` before their body is read.
- A panic while reading costs that one sheet (`processing_failed`), not the service.
- Uploads stay in memory; nothing is written to disk. The log has method, path, status and time,
  no file names and no answers.

## Choices

| Considered | Decision |
|---|---|
| axum, tokio | used; the service needs multipart, limits and graceful shutdown |
| rayon | only in `eval`. In the service one sheet per core is already the best use of the cores |
| OpenCV binding | not used: it needs C++ libraries in the image, and the few filters needed are small |
| hayro (PDF) | used; pure Rust, so a broken PDF cannot corrupt memory |
| Hand-written SIMD | not used: loops are written so that the compiler vectorises them |
| Neural network | not used: there are not enough labels checked by people to train and verify one |
