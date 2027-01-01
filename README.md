# OMR Checker

Reads marked answer sheets from phone photos, scans and PDF files. A Rust library (`omr-engine`) and
an HTTP service around it (`omr-api`), with the API of the previous Python version.

- Two TYT/AYT sheets are built in; other forms are described by a [template](docs/TEMPLATES.md).
- Follows tilted, turned, folded and curled paper, uneven light, faint and shiny pencil marks.
- Blank, several marks and "cannot be told" are different results. Nothing is guessed: what is doubtful is
  reported, and the reading is refused when the sheet cannot be located reliably.
- No Python, no OpenCV; one program of a few megabytes.

## Start

```bash
docker compose up --build
curl -F image=@fixtures/images/v2_photo.jpg localhost:8080/api/omr/process
```

Without Docker, with a current stable Rust:

```bash
cargo run --release -p omr-api
```

As a library:

```rust
let template = Template::from_json(&serde_json::from_slice(&std::fs::read("templates/tyt_v2.json")?)?)?;
let photo = Photo::decode(&std::fs::read("sheet.jpg")?, 50_000_000)?;
let sheet = Engine::default().read(&photo, &template, None)?;
```

## Results

Final test split; same photos and same machine for both. No method or threshold was chosen with it, but it was run
eight times (the Rust column is the last run, 1 January 2027), and its failures were known after the first run. It
only shows that nothing got worse.

| | Python | Rust |
|---|---|---|
| Generated forms, normal | 99.337% of questions, 9/14 sheets exact | **100%**, 14/14 |
| Generated forms, hard | 94.101%, 1/62 | **99.942%**, 57/62 |
| 200 new generated forms, normal, first run | 98.384%, 73/240 | **99.914%**, 213/240 |
| The same, hard | 94.991%, 0/160 | **99.737%**, 112/160 |
| Real phone photos\* | 95.138%, 35/43 | **99.884%**, 37/43 (first run 96.593%) |
| Wrong answers that nobody was told about | 4 | **0** |
| 13 fresh real sheets, independent\* | 91.298%, 9/13 (one sheet refused, 10 silent errors) | **99.760%**, 11/13 (none refused, 0 silent) |
| Sheets per second, 8 clients | 2.4 | **22** |
| CPU time per sheet | 2.7 s | **0.35 s** |
| Peak memory, 8 clients | 2.5 to 3.0 GB | **0.6 GB** |

\* Labels not verified by a person. The goals of 99.99% of questions, 99% of normal and 95% of hard sheets exact are **not reached**.

Newest measurements, before and after, in Turkish: [doğruluk raporu](docs/DOGRULUK_RAPORU_2027-01.md).
How the older ones were made, and what they do not prove: [accuracy](docs/ACCURACY_REPORT.md),
[speed](docs/PERFORMANCE_REPORT.md), [limitations](docs/KNOWN_LIMITATIONS.md).

## Documentation

[API and settings](docs/API.md) · [Templates](docs/TEMPLATES.md) · [Architecture](docs/ARCHITECTURE.md) ·
[Migration from the Python service](docs/MIGRATION.md) · [Experiments](docs/EXPERIMENTS.md)

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo bench
```

`arsiv/` holds the Python version: service, engine, web pages, tests and documentation. It takes no part in builds, tests or
the Docker image.

Photos of real sheets are personal data. `datasets/`, `optik-forms/`, `outputs/` and `inputs/` are ignored by Git and by Docker;
keep it that way.

## Origin and licence

Based on [OMRChecker](https://github.com/Udayraj123/OMRChecker) by Udayraj Deshmukh and its
[contributors](Contributors.md). MIT, see [LICENSE](LICENSE).
