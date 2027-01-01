# Performance report

> The version of 1 January 2027 takes about a sixth longer for an ordinary photo and a quarter of the time for the slowest picture without a
> sheet, see [DOGRULUK_RAPORU_2027-01.md](DOGRULUK_RAPORU_2027-01.md#hız). The numbers below were not measured again.

Measured on 24 December 2026 on an Apple M1 Max (10 cores, 32 GB), macOS, release build. Both services ran
natively on the same machine and got the same photos through the same client (`omr-eval load`): 50 photos in
equal parts from all sets, none of the final split. The runs alternated: Rust, Python, Rust, Python.

Other programs used little of the machine during these runs (load average 3 to 5 before the first one), and the two runs of each
service agree within 4% in sheets per second.

**One photo per request, one after the other (50)**

| | Python, run 1 / 2 | Rust, run 1 / 2 |
|---|---|---|
| Sheets per second | 1.20 / 1.20 | 3.16 / 3.13 |
| Latency p50, ms | 723 / 721 | 170 / 173 |
| Latency p95, ms | 1,316 / 1,347 | 980 / 991 |
| Latency p99, ms | 4,104 / 4,218 | 1,379 / 1,397 |
| CPU seconds per sheet | 2.31 / 2.32 | 0.31 / 0.32 |
| Cores in use | 2.8 / 2.8 | 1.0 / 1.0 |
| Peak memory, MB | 847 / 835 | 261 / 262 |

**One photo per request, 8 clients (150)**

| | Python, run 1 / 2 | Rust, run 1 / 2 |
|---|---|---|
| Sheets per second | 2.42 / 2.40 | 21.91 / 22.70 |
| Latency p50, ms | 2,760 / 2,743 | 199 / 189 |
| Latency p95, ms | 5,204 / 5,299 | 1,168 / 1,075 |
| Latency p99, ms | 14,078 / 14,625 | 1,541 / 1,509 |
| CPU seconds per sheet | 2.68 / 2.70 | 0.35 / 0.34 |
| Cores in use | 6.5 / 6.5 | 7.6 / 7.8 |
| Peak memory, MB | 2,973 / 2,529 | 557 / 574 |

**20 photos per request (3 requests)**

| | Python, run 1 / 2 | Rust, run 1 / 2 |
|---|---|---|
| Sheets per second | 0.99 / 0.99 | 11.25 / 11.20 |
| Latency p50, ms | 20,156 / 20,228 | 1,761 / 1,779 |
| Latency, slowest, ms | 20,229 / 20,319 | 1,803 / 1,794 |
| CPU seconds per sheet | 2.75 / 2.76 | 0.44 / 0.45 |
| Cores in use | 2.7 / 2.7 | 5.0 / 5.0 |
| Peak memory, MB | 1,086 / 1,384 | 626 / 635 |

With 20 photos per request the latency is that of the whole request.

With 8 clients Rust read 9 times as many sheets per second as Python, with an eighth of the CPU time per sheet and about a fifth of
the memory; for bulk requests 11 times as many. Python already used several cores for one sheet (OpenCV); Rust uses one core
per sheet and reads several sheets at once.

| | Python | Rust |
|---|---|---|
| Start until the first answer | 1.29 s | 0.01 s |
| Docker image | not built | 105 MB, of it 9 MB program |

## Where the time goes

`cargo bench`, a synthetic phone photo of 1080 x 1920 with the second TYT sheet:

| Step | Time |
|---|---|
| Decode the photo | 3.3 ms |
| Find and read the sheet, template known | 108 ms |
| Find and read it, two templates possible | 104 ms |
| Draw `processed_image` and compress it | 19 ms |

Real photos of the first sheet take 150 to 500 ms: its corner markers have to be searched. Photos that show no sheet are the slowest,
because every proposal is tried before the photo is refused: 65 of them took 1.6 s through the service at the median and 12.8 s at most, one
at a time. The last search for the table as a solid area doubled this time (mean 1.4 s to 2.9 s with six at once); it lets
5 of 600 random photos be read that were refused before. Sheets that are found are not affected.

What made it faster: refining only promising positions, searching markers at half size, measuring bubbles in the original
photo instead of building a straightened one, and decoding very large JPEG files at a reduced size. After each step the counts on
the development split were the same or better.

## Slow inside Docker Desktop on this Mac

The same photo takes about 300 ms in the container and about 100 ms natively. The machine code is not the reason: a loop of
SIMD additions that reads its numbers from memory runs 12 times slower in Docker Desktop's virtual machine than outside, while the same
additions on registers, and integer arithmetic, run equally fast. The filters consist of such loops. Keeping their sums in
registers made them 3 times faster in the container and a tenth faster outside, with the same results.

There was no Linux server to measure on. **Run `omr-eval load` on the target machine before planning its size.**

## Overload

250 clients sent 1500 photos as fast as they could, with the default settings: the service answered 92 with 200 and
1408 with 503 at once. Answered requests took 0.53 s (p50) and 0.81 s at most, `/api/health` never more than 14 ms, and memory
ended at 503 MB. The next request was answered in 0.08 s.

## Not measured

- Load over a real network, and other processors.
- A Linux server, see above.
- Hours of continuous load.

## Repeating it

```bash
OMR_PORT=8099 ./target/release/omr-api &
cargo run --release -p omr-eval -- load --url http://127.0.0.1:8099 --pid $! --out rust.json
(cd arsiv && python -m api.app) &
cargo run --release -p omr-eval -- load --url http://127.0.0.1:8080 --pid <pid> --out python.json
cargo bench
```

The container was checked with one synthetic photo (all 180 fields right), a request with 20 real development and validation photos (20 read,
3183 of 3187 questions right, 41 s on the busy machine), a broken file (400), a PDF as CSV, its health check, and a clean stop.
