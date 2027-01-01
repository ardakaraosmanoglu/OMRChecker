//! Drawn sheets of both prints with known marks, photographed badly in many ways. Everything
//! follows from the seed, so two versions of the engine see the same pictures.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::time::Instant;

use omr_engine::imaging::{Gray, GrayF, Homography, Limits, PdfPages, Point, decode, encode_png};
use omr_engine::{Block, Engine, Photo, Status, Template};
use rayon::prelude::*;
use serde::Serialize;
use serde_json::json;

use crate::Result;
use crate::accuracy::templates;

/// Size of the photos
const SIZE: (usize, usize) = (1200, 1680);
/// Paper around the older page, which ends at the centres of its markers
const RIM: usize = 70;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn share(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.share()
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn sign(&mut self) -> f32 {
        if self.next() & 1 == 0 { 1.0 } else { -1.0 }
    }
}

type Answers = BTreeMap<String, String>;

fn blot(page: &mut Gray, c: Point, radius: f32, strength: f32) {
    let r = radius.ceil() as i32 + 1;
    for y in c.y as i32 - r..=c.y as i32 + r {
        for x in c.x as i32 - r..=c.x as i32 + r {
            if x < 0 || y < 0 || x >= page.width as i32 || y >= page.height as i32 {
                continue;
            }
            let edge = radius - Point::new(x as f32, y as f32).distance(c);
            let ink = strength * edge.clamp(0.0, 1.0);
            let pixel = &mut page.data[y as usize * page.width + x as usize];
            *pixel = (*pixel as f32 * (1.0 - ink)) as u8;
        }
    }
}

fn line(page: &mut Gray, a: Point, b: Point, width: f32) {
    let steps = (a.distance(b) * 1.5).ceil().max(1.0) as usize;
    for k in 0..=steps {
        let p = a + (b - a) * (k as f32 / steps as f32);
        for y in (p.y - width / 2.0).round() as i32..(p.y + width / 2.0).round().max(1.0) as i32 {
            for x in (p.x - width / 2.0).round() as i32..(p.x + width / 2.0).round() as i32 {
                if x >= 0 && y >= 0 && x < page.width as i32 && y < page.height as i32 {
                    page.data[y as usize * page.width + x as usize] = 70;
                }
            }
        }
    }
}

/// Strokes of a letter or digit in a box of 2 x 3
fn strokes(value: &str) -> &'static [[f32; 4]] {
    match value {
        "A" => &[
            [0.0, 3.0, 1.0, 0.0],
            [1.0, 0.0, 2.0, 3.0],
            [0.4, 2.0, 1.6, 2.0],
        ],
        "B" => &[
            [0.0, 0.0, 0.0, 3.0],
            [0.0, 0.0, 2.0, 0.7],
            [0.0, 1.5, 2.0, 0.7],
            [0.0, 1.5, 2.0, 2.3],
            [0.0, 3.0, 2.0, 2.3],
        ],
        "C" => &[
            [2.0, 0.3, 0.3, 0.3],
            [0.3, 0.3, 0.0, 1.5],
            [0.0, 1.5, 0.3, 2.7],
            [0.3, 2.7, 2.0, 2.7],
        ],
        "D" => &[
            [0.0, 0.0, 0.0, 3.0],
            [0.0, 0.0, 2.0, 1.0],
            [2.0, 1.0, 2.0, 2.0],
            [2.0, 2.0, 0.0, 3.0],
        ],
        "E" => &[
            [0.0, 0.0, 0.0, 3.0],
            [0.0, 0.0, 2.0, 0.0],
            [0.0, 1.5, 1.6, 1.5],
            [0.0, 3.0, 2.0, 3.0],
        ],
        "0" => &[
            [0.3, 0.0, 1.7, 0.0],
            [1.7, 0.0, 1.7, 3.0],
            [1.7, 3.0, 0.3, 3.0],
            [0.3, 3.0, 0.3, 0.0],
        ],
        "1" => &[[1.0, 0.0, 1.0, 3.0], [0.4, 0.6, 1.0, 0.0]],
        "2" => &[
            [0.0, 0.0, 2.0, 0.0],
            [2.0, 0.0, 2.0, 1.5],
            [2.0, 1.5, 0.0, 3.0],
            [0.0, 3.0, 2.0, 3.0],
        ],
        "3" => &[
            [0.0, 0.0, 2.0, 0.0],
            [2.0, 0.0, 2.0, 3.0],
            [0.4, 1.5, 2.0, 1.5],
            [0.0, 3.0, 2.0, 3.0],
        ],
        "4" => &[
            [0.0, 0.0, 0.0, 1.8],
            [0.0, 1.8, 2.0, 1.8],
            [1.5, 0.0, 1.5, 3.0],
        ],
        "5" => &[
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.4],
            [0.0, 1.4, 2.0, 1.6],
            [2.0, 1.6, 2.0, 3.0],
            [2.0, 3.0, 0.0, 3.0],
        ],
        "6" => &[
            [2.0, 0.0, 0.0, 1.5],
            [0.0, 1.5, 0.0, 3.0],
            [0.0, 3.0, 2.0, 3.0],
            [2.0, 3.0, 2.0, 1.6],
            [2.0, 1.6, 0.0, 1.6],
        ],
        "7" => &[[0.0, 0.0, 2.0, 0.0], [2.0, 0.0, 0.7, 3.0]],
        "8" => &[
            [0.0, 0.0, 2.0, 0.0],
            [2.0, 0.0, 2.0, 3.0],
            [2.0, 3.0, 0.0, 3.0],
            [0.0, 3.0, 0.0, 0.0],
            [0.0, 1.5, 2.0, 1.5],
        ],
        _ => &[
            [0.0, 1.5, 2.0, 1.5],
            [0.0, 0.0, 2.0, 0.0],
            [0.0, 0.0, 0.0, 1.5],
            [2.0, 0.0, 2.0, 3.0],
        ],
    }
}

fn letter(page: &mut Gray, value: &str, centre: Point, size: f32) {
    for s in strokes(value) {
        let at = |x: f32, y: f32| centre + Point::new((x - 1.0) * size, (y - 1.5) * size);
        line(page, at(s[0], s[1]), at(s[2], s[3]), 1.4);
    }
}

/// The older print, drawn from its template with the four corner markers
fn old_blank(template: &Template, marker: &Gray) -> Gray {
    let (w, h) = (template.width as usize, template.height as usize);
    let mut page = Gray::filled(w + 2 * RIM, h + 2 * RIM, 240);
    let rim = Point::new(RIM as f32, RIM as f32);
    let size = w / 17;
    let small = marker.resized(size, size);
    for (x, y) in [
        (RIM, RIM),
        (w + RIM, RIM),
        (RIM, h + RIM),
        (w + RIM, h + RIM),
    ] {
        for (row, values) in small.data.chunks_exact(size).enumerate() {
            let at = (y + row - size / 2) * page.width + x - size / 2;
            page.data[at..at + size].copy_from_slice(values);
        }
    }
    let frame = [
        (26.0, 53.0),
        (486.0, 54.0),
        (486.0, 396.0),
        (1218.0, 396.0),
        (1219.0, 1680.0),
        (19.0, 1680.0),
        (26.0, 53.0),
    ];
    let frame = frame.map(|(x, y)| Point::new(x, y) + rim);
    frame
        .windows(2)
        .for_each(|s| line(&mut page, s[0], s[1], 3.0));
    line(
        &mut page,
        Point::new(26.0, 396.0) + rim,
        Point::new(486.0, 396.0) + rim,
        3.0,
    );
    for (block, strip) in template.strips() {
        for (value, &centre) in block.values.iter().zip(&strip.centres) {
            let c = centre + rim;
            for turn in 0..90 {
                let (sin, cos) = (turn as f32 * TAU / 90.0).sin_cos();
                let at = c + Point::new(cos, sin) * block.radius();
                line(&mut page, at, at, 1.4);
            }
            letter(&mut page, value, c, 3.0);
        }
        if let Some(number) = strip.label.strip_prefix('q') {
            for (k, digit) in number.chars().enumerate() {
                let at = strip.centres[0] + rim + Point::new(-52.0 + 9.0 * k as f32, 0.0);
                letter(&mut page, &digit.to_string(), at, 3.0);
            }
        }
    }
    page
}

/// How the marks of one student look
struct Hand {
    strength: f32,
    radius: f32,
}

/// Fills in a sheet: values that must be read, and strips with a trace, where asking is right
fn fill(page: &mut Gray, template: &Template, rim: f32, random: &mut Random) -> Answers {
    let hand = Hand {
        strength: random.between(0.45, 0.85),
        radius: random.between(7.5, 11.0),
    };
    let mut answers = Answers::new();
    for (block, strip) in template.strips() {
        let count = block.values.len();
        let mut picks = vec![random.below(count)];
        if count == 5 {
            match random.below(20) {
                0..=3 => picks.clear(),
                4 => picks.push((picks[0] + 1 + random.below(4)) % 5),
                _ => {}
            }
        } else if strip.label == "phone1" {
            picks = block
                .values
                .iter()
                .position(|v| v == "5")
                .into_iter()
                .collect();
        }
        picks.sort_unstable();
        for (k, &centre) in strip.centres.iter().enumerate() {
            let near = Point::new(random.between(-2.0, 2.0), random.between(-2.0, 2.0));
            let at = centre + Point::new(rim, rim) + near;
            if picks.contains(&k) {
                let strength = hand.strength * random.between(0.85, 1.1);
                blot(page, at, hand.radius * random.between(0.85, 1.1), strength);
            } else if random.below(150) == 0 {
                // rubbed out
                blot(page, at, hand.radius, random.between(0.03, 0.09));
            }
        }
        let value = picks.iter().map(|&k| block.values[k].as_str()).collect();
        answers.insert(strip.label.clone(), value);
    }
    answers
}

const DECOYS: [&str; 6] = [
    "table",
    "lined",
    "text",
    "circles",
    "calendar",
    "half_sheet",
];

/// Paper that is none of the sheets but has lines, boxes or circles in rows as they do
fn decoy(kind: &str, sheet: &Gray, r: &mut Random) -> Gray {
    let (w, h) = (1240usize, 1754usize);
    let mut page = Gray::filled(w, h, 240);
    let (left, top) = (r.between(60.0, 160.0), r.between(80.0, 300.0));
    let (right, bottom) = (w as f32 - left, h as f32 - r.between(60.0, 200.0));
    let (across, down) = match kind {
        "calendar" => (r.between(130.0, 160.0), r.between(110.0, 220.0)),
        "circles" => (r.between(28.0, 60.0), r.between(24.0, 50.0)),
        _ => (r.between(24.0, 200.0), r.between(22.0, 60.0)),
    };
    let columns = ((right - left) / across) as usize;
    let rows = ((bottom - top) / down) as usize;
    let at = |x: usize, y: usize| Point::new(left + x as f32 * across, top + y as f32 * down);
    match kind {
        "half_sheet" => {
            // one block of questions cut out of a real sheet and glued on empty paper
            let from = sheet.width / 8 + r.below(sheet.width / 2);
            for y in sheet.height / 3..sheet.height * 9 / 10 {
                for x in from..from + sheet.width / 5 {
                    if y < h && x < w {
                        page.data[y * w + x] = sheet.data[y * sheet.width + x];
                    }
                }
            }
        }
        "circles" => {
            for y in 0..rows {
                for x in (0..columns).filter(|x| x % 7 < 5) {
                    for turn in 0..60 {
                        let (sin, cos) = (turn as f32 * TAU / 60.0).sin_cos();
                        let spot = at(x, y) + Point::new(cos, sin) * 10.0;
                        line(&mut page, spot, spot, 1.4);
                    }
                    letter(&mut page, ["A", "B", "C", "D", "E"][x % 7], at(x, y), 3.0);
                }
            }
        }
        _ => {
            for y in 0..=rows {
                if kind != "text" {
                    line(&mut page, at(0, y), at(columns, y), 2.0);
                }
                for x in (0..columns).filter(|_| kind != "lined" && y < rows) {
                    let middle = at(x, y) + Point::new(across, down) * 0.5;
                    let letters = 1 + r.below((across / 14.0) as usize);
                    for k in 0..letters {
                        let shift = 10.0 * (k as f32 - letters as f32 / 2.0);
                        let value = ["A", "B", "C", "D", "E", "3", "7"][r.below(7)];
                        letter(&mut page, value, middle + Point::new(shift, 0.0), 3.0);
                    }
                }
            }
            for x in (0..=columns).filter(|_| matches!(kind, "table" | "calendar")) {
                line(&mut page, at(x, 0), at(x, rows), 2.0);
            }
        }
    }
    page
}

/// How many papers that are no sheets are taken for one, and what would be believed then
fn false_accepts(count: u64, seed: u64, keep: bool, blanks: &[Gray], marker: &Gray) -> Result<()> {
    let templates = templates()?;
    let known: Vec<&Template> = templates.iter().collect();
    let jobs: Vec<(usize, u64)> = (0..DECOYS.len())
        .flat_map(|kind| (0..count).map(move |k| (kind, k)))
        .collect();
    let results: Vec<(usize, usize, f64)> = jobs
        .par_iter()
        .map(|&(kind, k)| {
            let mut random = Random(seed.wrapping_mul(900_001) + 1_000 * kind as u64 + k);
            let page = decoy(DECOYS[kind], &blanks[(k % 2) as usize], &mut random);
            let scene = if k % 3 == 0 { "curl" } else { "flat" };
            let photo = photograph(&page, scene, &mut random).0;
            if keep {
                let file = format!("outputs/stress_{}_{k}.png", DECOYS[kind]);
                std::fs::write(file, encode_png(&photo)).ok();
            }
            let start = Instant::now();
            let read = Engine::default().read_any(&Photo::from_gray(photo), &known, Some(marker));
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let sure = |sheet: omr_engine::Sheet| {
                let fields = sheet.fields.iter();
                fields.filter(|f| f.status == Status::Ok).count()
            };
            read.map_or((0, 0, ms), |(_, sheet)| (1, sure(sheet), ms))
        })
        .collect();
    println!("no sheets: all, taken for one, its strips that say ok, slowest ms");
    for (kind, name) in DECOYS.iter().enumerate() {
        let own = || jobs.iter().zip(&results).filter(|(j, _)| j.0 == kind);
        println!(
            "{name:<18} {count:>4} {:>3} {:>4} {:>6.0}",
            own().map(|(_, r)| r.0).sum::<usize>(),
            own().map(|(_, r)| r.1).sum::<usize>(),
            own().map(|(_, r)| r.2).fold(0.0, f64::max)
        );
    }
    Ok(())
}

const SCENES: [&str; 14] = [
    "flat",
    "small_jpeg",
    "curl",
    "fold_across",
    "fold_down",
    "creases",
    "motion",
    "glare",
    "hard_shadow",
    "one_hand",
    "corner_bent",
    "covered_corner",
    "wave",
    "combined",
];

/// Where on the paper the light at each spot comes from, and what the light does there
struct Scene {
    shift: Box<dyn Fn(Point) -> Point + Sync>,
    light: Box<dyn Fn(Point) -> f32 + Sync>,
}

fn scene(name: &str, (w, h): (f32, f32), r: &mut Random) -> Scene {
    let still = || Box::new(|_: Point| Point::default()) as Box<dyn Fn(Point) -> Point + Sync>;
    let lit = || Box::new(|_: Point| 1.0f32) as Box<dyn Fn(Point) -> f32 + Sync>;
    let curl = |r: &mut Random, deep: f32| {
        let (depth, turns, slant) = (
            r.sign() * deep * r.between(0.5, 1.0),
            r.between(0.5, 1.6),
            r.between(-0.5, 0.5),
        );
        let phase = r.share();
        Box::new(move |p: Point| {
            let turn = TAU * (turns * p.y / h + slant * p.x / w + phase);
            Point::new(0.3 * depth * turn.cos(), depth * turn.sin())
        }) as Box<dyn Fn(Point) -> Point + Sync>
    };
    let creases = |r: &mut Random, count: usize| {
        let all: Vec<_> = (0..count)
            .map(|_| {
                let (sin, cos) = (r.share() * TAU).sin_cos();
                let through = Point::new(r.share() * w, r.share() * h);
                (
                    through,
                    Point::new(cos, sin),
                    r.between(0.2, 0.45),
                    r.between(15.0, 60.0),
                )
            })
            .collect();
        Box::new(move |p: Point| {
            let mut light = 1.0f32;
            for &(through, across, depth, width) in &all {
                let behind = (p - through).x * across.x + (p - through).y * across.y;
                if behind > 0.0 {
                    light *= 1.0 - depth * (-behind / width).exp();
                }
            }
            light.max(0.4)
        }) as Box<dyn Fn(Point) -> f32 + Sync>
    };
    match name {
        "curl" => Scene {
            shift: curl(r, 28.0),
            light: lit(),
        },
        "fold_across" | "fold_down" => {
            // the paper dips into the fold: what lies there is seen squeezed or not at all
            let down = name == "fold_across";
            let (long, wide) = if down { (h, w) } else { (w, h) };
            let at = long * r.between(0.3, 0.8);
            let slant = r.between(-0.06, 0.06);
            let (hidden, soft) = (r.between(8.0, 38.0), r.between(4.0, 40.0));
            let dark = r.between(0.1, 0.35);
            let from = move |p: Point| {
                let (along, across) = if down { (p.y, p.x) } else { (p.x, p.y) };
                along - at - slant * (across - wide / 2.0)
            };
            let shift = move |p: Point| {
                let by = hidden * (from(p) / soft).tanh() * 0.5;
                if down {
                    Point::new(0.0, by)
                } else {
                    Point::new(by, 0.0)
                }
            };
            let light = move |p: Point| {
                let d = from(p);
                if d > 0.0 {
                    1.0 - dark * (-d / 60.0).exp()
                } else {
                    1.0
                }
            };
            Scene {
                shift: Box::new(shift),
                light: Box::new(light),
            }
        }
        "creases" => Scene {
            shift: still(),
            light: creases(r, 12),
        },
        "glare" => {
            let spots: Vec<_> = (0..2)
                .map(|_| {
                    (
                        Point::new(r.share() * w, r.share() * h),
                        r.between(120.0, 300.0),
                        r.between(0.3, 1.2),
                    )
                })
                .collect();
            let light = move |p: Point| {
                let glow = |(c, size, high): &(Point, f32, f32)| {
                    high * (1.0 - p.distance(*c) / size).max(0.0)
                };
                1.0 + spots.iter().map(glow).sum::<f32>()
            };
            Scene {
                shift: still(),
                light: Box::new(light),
            }
        }
        "hard_shadow" => {
            let (sin, cos) = (r.share() * TAU).sin_cos();
            let through = Point::new(w * r.between(0.3, 0.7), h * r.between(0.3, 0.7));
            let dark = r.between(0.4, 0.7);
            let light = move |p: Point| {
                let behind = (p - through).x * cos + (p - through).y * sin;
                1.0 - dark * (behind / 6.0 + 0.5).clamp(0.0, 1.0)
            };
            Scene {
                shift: still(),
                light: Box::new(light),
            }
        }
        "one_hand" => {
            let (push, less) = (r.sign() * r.between(30.0, 80.0), r.between(0.2, 0.6));
            let shift = move |p: Point| {
                Point::new(0.0, push * (TAU * p.y / h).sin() * (1.0 - less * p.x / w))
            };
            Scene {
                shift: Box::new(shift),
                light: lit(),
            }
        }
        "corner_bent" => {
            let (right, bottom) = (r.below(2) == 1, r.below(2) == 1);
            let (deep, size) = (r.between(30.0, 110.0), r.between(250.0, 600.0));
            let corner = Point::new(if right { w } else { 0.0 }, if bottom { h } else { 0.0 });
            let toward = Point::new(
                if right { 1.0 } else { -1.0 },
                if bottom { 1.0 } else { -1.0 },
            );
            let shift = move |p: Point| {
                let near = (1.0 - p.distance(corner) / size).max(0.0);
                toward * (deep * near * near)
            };
            Scene {
                shift: Box::new(shift),
                light: lit(),
            }
        }
        "covered_corner" => {
            let corner = Point::new(
                if r.below(2) == 1 { w } else { 0.0 },
                if r.below(2) == 1 { h } else { 0.0 },
            );
            let size = r.between(90.0, 260.0);
            let light = move |p: Point| if p.distance(corner) < size { 0.45 } else { 1.0 };
            Scene {
                shift: still(),
                light: Box::new(light),
            }
        }
        "wave" => {
            let (at, wide) = (h * r.between(0.35, 0.85), r.between(90.0, 220.0));
            let (high, left) = (r.sign() * r.between(15.0, 45.0), r.below(2) == 1);
            let shift = move |p: Point| {
                let t = (p.y - at) / wide;
                let side = if left { 1.0 - p.x / w } else { p.x / w };
                Point::new(0.0, high * side * (-t * t).exp())
            };
            Scene {
                shift: Box::new(shift),
                light: lit(),
            }
        }
        "combined" => Scene {
            shift: curl(r, 14.0),
            light: creases(r, 3),
        },
        _ => Scene {
            shift: still(),
            light: lit(),
        },
    }
}

/// What JPEG at a low quality leaves of the picture: 8 x 8 blocks, coarsely rounded
fn squeeze(image: &mut Gray, coarse: f32) {
    let wave: [[f32; 8]; 8] = std::array::from_fn(|u| {
        std::array::from_fn(|x| {
            let norm = if u == 0 { (1.0f32 / 8.0).sqrt() } else { 0.5 };
            norm * ((2 * x + 1) as f32 * u as f32 * TAU / 32.0).cos()
        })
    });
    let turn = |block: &[[f32; 8]; 8], back: bool| -> [[f32; 8]; 8] {
        let w = |a: usize, b: usize| if back { wave[b][a] } else { wave[a][b] };
        let half: [[f32; 8]; 8] = std::array::from_fn(|v| {
            std::array::from_fn(|x| (0..8).map(|y| w(v, y) * block[y][x]).sum())
        });
        std::array::from_fn(|v| std::array::from_fn(|u| (0..8).map(|x| w(u, x) * half[v][x]).sum()))
    };
    for top in (0..image.height / 8).map(|k| k * 8) {
        for left in (0..image.width / 8).map(|k| k * 8) {
            let at = |x: usize, y: usize| (top + y) * image.width + left + x;
            let block =
                std::array::from_fn(|y| std::array::from_fn(|x| image.data[at(x, y)] as f32));
            let mut parts = turn(&block, false);
            for (v, row) in parts.iter_mut().enumerate() {
                for (u, value) in row.iter_mut().enumerate() {
                    let step = coarse * (1.0 + 0.6 * (u + v) as f32);
                    *value = (*value / step).round() * step;
                }
            }
            for (y, row) in turn(&parts, true).iter().enumerate() {
                for (x, value) in row.iter().enumerate() {
                    image.data[(top + y) * image.width + left + x] = value.clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// The picture, and where on the paper each of its spots comes from
fn photograph(paper: &Gray, name: &str, r: &mut Random) -> (Gray, impl Fn(Point) -> Point + use<>) {
    let (w, h) = (paper.width as f32, paper.height as f32);
    let scene = scene(name, (w, h), r);
    let (pw, ph) = (SIZE.0 as f32, SIZE.1 as f32);
    let turn = r.between(-0.14, 0.14);
    let size = r.between(0.80, 0.92) * (pw / w).min(ph / h);
    let middle = Point::new(pw / 2.0, ph / 2.0);
    let place = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| {
        // prints are never exactly to scale
        let (x, y) = (x * w * size, y * h * size);
        let (sin, cos) = turn.sin_cos();
        let off = Point::new(r.between(-35.0, 35.0), r.between(-35.0, 35.0));
        middle + Point::new(x * cos - y * sin, x * sin + y * cos) + off
    });
    let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
    let back = Homography::fit(&place, &page).expect("four corners");
    let (dim, sin, cos) = (
        r.between(0.0, 0.35),
        (r.share() * TAU).sin(),
        (r.share() * TAU).cos(),
    );
    let mut picture = GrayF::from_fn(SIZE.0, SIZE.1, |x, y| {
        let seen = back.apply(Point::new(x as f32, y as f32));
        let p = seen + (scene.shift)(seen);
        let far = 0.5 + 0.35 * (sin * (x as f32 / pw - 0.5) + cos * (y as f32 / ph - 0.5)) * 2.0;
        let on_page = p.x >= 0.0 && p.y >= 0.0 && p.x < w && p.y < h;
        let paper = if on_page {
            paper.sample(p.x, p.y) * (scene.light)(p)
        } else {
            80.0
        };
        paper * (1.0 - dim * far)
    });
    if matches!(name, "motion" | "combined") {
        let long = if name == "motion" {
            r.between(4.0, 11.0)
        } else {
            r.between(2.0, 5.0)
        };
        let (sin, cos) = (r.share() * TAU).sin_cos();
        let still = picture.clone();
        picture = GrayF::from_fn(SIZE.0, SIZE.1, |x, y| {
            (0..9)
                .map(|k| {
                    let t = (k as f32 / 8.0 - 0.5) * long;
                    still.sample(x as f32 + cos * t, y as f32 + sin * t) / 9.0
                })
                .sum()
        });
    }
    let soft = omr_engine::imaging::gaussian(&picture, r.between(0.6, 1.1));
    let noise = r.between(1.0, 5.0);
    let mut photo = Gray {
        width: SIZE.0,
        height: SIZE.1,
        data: soft
            .data
            .iter()
            .map(|v| (v + noise * (r.share() + r.share() - 1.0) * 2.0).clamp(0.0, 255.0) as u8)
            .collect(),
    };
    let mut enlarged = 1.0;
    if matches!(name, "small_jpeg" | "combined") {
        if name == "small_jpeg" {
            let share = r.between(0.55, 0.8);
            photo = photo.resized((pw * share) as usize, (ph * share) as usize);
            enlarged = pw / photo.width as f32;
        }
        squeeze(&mut photo, r.between(4.0, 9.0));
    }
    let shift = scene.shift;
    (photo, move |p| {
        let seen = back.apply((p + Point::new(0.5, 0.5)) * enlarged - Point::new(0.5, 0.5));
        seen + shift(seen)
    })
}

#[derive(Default, Serialize)]
struct Count {
    photos: usize,
    refused: usize,
    wrong_print: usize,
    questions: usize,
    questions_right: usize,
    questions_silent: usize,
    /// Of 20 digits (or 12 strips of the older print) per sheet
    digits: usize,
    digits_right: usize,
    digits_silent: usize,
    review: usize,
    /// Strips read more than a third of a row or column from where they are printed, and those of
    /// them that say `ok`, whatever the answers are
    out_of_place: usize,
    out_of_place_silent: usize,
    sheets_right: usize,
    sheets_silent: usize,
    milliseconds: f64,
}

/// A form that was drawn with a computer, as an empty page of the template's size
fn printed(pdf: &str, template: &Template) -> Result<Gray> {
    let page = PdfPages::open(&std::fs::read(pdf)?, 1, 1754)?.render(0)?;
    Ok(page.resized(template.width as usize, template.height as usize))
}

pub struct Options<'a> {
    pub count: u64,
    pub seed: u64,
    pub only: Option<&'a str>,
    pub out: Option<&'a str>,
    /// Write the pictures to `outputs/`
    pub keep: bool,
    /// Also the experimental third sheet
    pub v3: bool,
}

pub fn run(options: &Options) -> Result<()> {
    let Options {
        count,
        seed,
        only,
        out,
        keep,
        v3,
    } = *options;
    let mut templates = templates()?.to_vec();
    let marker = decode(
        &std::fs::read("templates/omr_marker.jpg")?,
        &Limits::default(),
    )?
    .0;
    let mut blanks = vec![
        old_blank(&templates[0], &marker),
        printed("templates/tyt_v2.pdf", &templates[1])?,
    ];
    if v3 {
        let source = serde_json::from_slice(&std::fs::read("templates/tyt_v3.json")?)?;
        templates.push(Template::from_json(&source)?);
        blanks.push(printed("templates/tyt_v3.pdf", &templates[2])?);
    }
    if only.is_none_or(|o| o == "decoys") {
        false_accepts(count, seed, keep, &blanks, &marker)?;
    }
    let jobs: Vec<(usize, &str, u64)> = (0..blanks.len())
        .flat_map(|print| {
            let scenes = SCENES.iter().filter(|s| only.is_none_or(|o| s.contains(o)));
            scenes.flat_map(move |s| (0..count).map(move |k| (print, *s, k)))
        })
        .collect();
    let results: Vec<(Count, Vec<String>)> = jobs
        .par_iter()
        .map(|&(print, name, k)| {
            // the same filled-in sheets in every scene
            let mut hand = Random(seed.wrapping_mul(1_000_003) + k);
            let mut paper = blanks[print].clone();
            let rim = if print == 0 { RIM as f32 } else { 0.0 };
            let answers = fill(&mut paper, &templates[print], rim, &mut hand);
            let scene = SCENES.iter().position(|s| *s == name).unwrap_or(0) as u64;
            let mut camera = Random((seed + 1).wrapping_mul(7_919) + 1_000 * scene + k);
            let (photo, on_paper) = photograph(&paper, name, &mut camera);
            if keep {
                let file = format!("outputs/stress_{}_{name}_{k}.png", print + 1);
                std::fs::write(file, encode_png(&photo)).ok();
            }
            let start = Instant::now();
            // the third sheet has its bubbles where the second has them and passes for it
            let own = print.max(1);
            let known = [&templates[0], &templates[own]];
            let read = Engine::default().read_any(&Photo::from_gray(photo), &known, Some(&marker));
            let mut c = Count {
                photos: 1,
                milliseconds: start.elapsed().as_secs_f64() * 1000.0,
                ..Count::default()
            };
            let mut wrong = Vec::new();
            let is_digit = |b: &Block| b.values.len() == 10;
            for (block, _) in templates[print].strips() {
                *(if is_digit(block) {
                    &mut c.digits
                } else {
                    &mut c.questions
                }) += 1;
            }
            match read {
                Ok((which, sheet)) if which * own == print => {
                    for (field, (block, strip)) in
                        sheet.fields.iter().zip(templates[print].strips())
                    {
                        let middle = strip.centres.len() / 2;
                        let seen = sheet.placement.to_photo(field.bubbles[middle].centre);
                        let away =
                            on_paper(seen).distance(strip.centres[middle] + Point::new(rim, rim));
                        let pitch = strip.centres[1].distance(strip.centres[0]);
                        let rows = block.strips.get(1).map(|s| s.centres[0]);
                        let pitch = rows
                            .map_or(pitch, |s| pitch.min(s.distance(block.strips[0].centres[0])));
                        if away > pitch / 3.0 {
                            c.out_of_place += 1;
                            let off =
                                (on_paper(seen) - strip.centres[middle] - Point::new(rim, rim))
                                    * (1.0 / pitch);
                            wrong.push(format!(
                                "{}: out of place by {:.1}, {:.1} {:?}",
                                field.label, off.x, off.y, field.status
                            ));
                            c.out_of_place_silent += (field.status == Status::Ok) as usize;
                        }
                        let right = field.status != Status::Ambiguous
                            && field.value == answers[&field.label];
                        let silent = !right && field.status == Status::Ok;
                        let (rights, silents) = if field.bubbles.len() == 10 {
                            (&mut c.digits_right, &mut c.digits_silent)
                        } else {
                            (&mut c.questions_right, &mut c.questions_silent)
                        };
                        *rights += right as usize;
                        *silents += silent as usize;
                        c.review += (field.status != Status::Ok) as usize;
                        if silent {
                            let ink = |b: &omr_engine::Bubble| {
                                let ink = [b.ink.fill, b.ink.unlike, b.ink.letter * 100.0];
                                format!("{:.0?} {:.2}", ink, b.reading.confidence)
                            };
                            let bubbles: Vec<String> = field.bubbles.iter().map(ink).collect();
                            wrong.push(format!("{}: {}", field.label, bubbles.join(", ")));
                        }
                        if !right {
                            let (label, got, want) =
                                (&field.label, &field.value, &answers[&field.label]);
                            wrong.push(format!(
                                "{label}: want {want:?} got {got:?} {:?}",
                                field.status
                            ));
                        }
                    }
                    c.sheets_right =
                        (c.questions_right + c.digits_right == sheet.fields.len()) as usize;
                    c.sheets_silent = (c.questions_silent + c.digits_silent > 0) as usize;
                }
                Ok((_, sheet)) => {
                    c.wrong_print = 1;
                    // whatever is called certain there belongs to another sheet
                    let sure =
                        |f: &&omr_engine::Field| f.status == Status::Ok && !f.value.is_empty();
                    c.questions_silent = sheet.fields.iter().filter(sure).count();
                    c.sheets_silent = (c.questions_silent > 0) as usize;
                    wrong.push("taken for the other print".into());
                }
                Err(_) => {
                    c.refused = 1;
                    wrong.push("not found".into());
                }
            }
            (c, wrong)
        })
        .collect();
    let mut totals: BTreeMap<String, Count> = BTreeMap::new();
    let mut details = BTreeMap::new();
    for ((print, name, k), (c, wrong)) in jobs.iter().zip(results) {
        for key in [
            format!("v{} {name}", print + 1),
            format!("v{} all", print + 1),
        ] {
            let t = totals.entry(key).or_default();
            t.photos += c.photos;
            t.refused += c.refused;
            t.wrong_print += c.wrong_print;
            t.questions += c.questions;
            t.questions_right += c.questions_right;
            t.questions_silent += c.questions_silent;
            t.digits += c.digits;
            t.digits_right += c.digits_right;
            t.digits_silent += c.digits_silent;
            t.review += c.review;
            t.out_of_place += c.out_of_place;
            t.out_of_place_silent += c.out_of_place_silent;
            t.sheets_right += c.sheets_right;
            t.sheets_silent += c.sheets_silent;
            t.milliseconds += c.milliseconds;
        }
        details.insert(format!("v{} {name} {k}", print + 1), wrong);
    }
    println!(
        "sheets: all, refused, taken for the other print, right, with silent errors | questions right, silent | digits right, silent | strips out of place, silent | review | ms each"
    );
    for (name, t) in &totals {
        println!(
            "{name:<18} {:>4} {:>3} {:>3} {:>4} {:>3} | {}/{} {} | {}/{} {} | {} {} | {} | {:.0}",
            t.photos,
            t.refused,
            t.wrong_print,
            t.sheets_right,
            t.sheets_silent,
            t.questions_right,
            t.questions,
            t.questions_silent,
            t.digits_right,
            t.digits,
            t.digits_silent,
            t.out_of_place,
            t.out_of_place_silent,
            t.review,
            t.milliseconds / t.photos as f64
        );
    }
    if let Some(out) = out {
        let report = json!({"seed": seed, "count": count, "totals": totals, "photos": details});
        std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    }
    Ok(())
}
