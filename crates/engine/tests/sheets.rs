//! Drawn sheets with known answers, photographed in every way that has gone wrong before.
//! The numbers measured on real photos are in `docs/ACCURACY_REPORT.md`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use omr_engine::imaging::{Gray, GrayF, Homography, Point, decode, gaussian};
use omr_engine::{Engine, Field, Photo, ReadError, Sheet, Status, Template, Warning};
use proptest::prelude::*;

static BLANK: LazyLock<Gray> = LazyLock::new(|| {
    let file = include_bytes!("../../../fixtures/images/v2_blank.png");
    decode(file, &Default::default()).unwrap().0
});
static TEMPLATES: LazyLock<[Template; 2]> = LazyLock::new(|| {
    [
        include_str!("../../../templates/tyt_v1.json"),
        include_str!("../../../templates/tyt_v2.json"),
    ]
    .map(|text| Template::from_json(&serde_json::from_str(text).unwrap()).unwrap())
});

type Answers = BTreeMap<String, String>;

/// A mark of the given darkness (0 none, 1 black) on a bubble
#[derive(Clone, Copy)]
struct Dot {
    radius: f32,
    strength: f32,
    shift: (f32, f32),
}

const PENCIL: Dot = Dot {
    radius: 10.0,
    strength: 0.7,
    shift: (0.0, 0.0),
};

fn draw(page: &mut Gray, centre: Point, dot: Dot) {
    let c = centre + Point::new(dot.shift.0, dot.shift.1);
    let r = dot.radius.ceil() as i32 + 1;
    for y in c.y as i32 - r..=c.y as i32 + r {
        for x in c.x as i32 - r..=c.x as i32 + r {
            let edge = dot.radius - Point::new(x as f32, y as f32).distance(c);
            let ink = dot.strength * edge.clamp(0.0, 1.0);
            let pixel = &mut page.data[y as usize * page.width + x as usize];
            *pixel = (*pixel as f32 * (1.0 - ink)) as u8;
        }
    }
}

/// Marks one bubble per strip, or none, by turns
fn filled(seed: usize, dot: Dot) -> (Gray, Answers) {
    let mut page = BLANK.clone();
    let mut answers = Answers::new();
    for (k, (block, strip)) in TEMPLATES[1].strips().enumerate() {
        // digits are never left blank and often zero
        let options = block.values.len() + usize::from(block.values.len() == 5);
        let pick = (k * 7 + k / 5 + seed) % options;
        if pick < block.values.len() {
            draw(&mut page, strip.centres[pick], dot);
        }
        let value = block.values.get(pick).cloned().unwrap_or_default();
        answers.insert(strip.label.clone(), value);
    }
    (page, answers)
}

/// Makes one strip blank again and puts these marks on it
fn mark_anew(page: &mut Gray, label: &str, marks: &[(&str, Dot)]) {
    let mut strips = TEMPLATES[1].strips();
    let (block, strip) = strips.find(|(_, s)| s.label == label).unwrap();
    for c in &strip.centres {
        let (x, y) = (c.x as usize, c.y as usize);
        for row in y - 12..y + 13 {
            let part = row * page.width + x - 12..row * page.width + x + 13;
            page.data[part.clone()].copy_from_slice(&BLANK.data[part]);
        }
    }
    for (value, dot) in marks {
        let k = block.values.iter().position(|v| v == value).unwrap();
        draw(page, strip.centres[k], *dot);
    }
}

const SIZE: (usize, usize) = (1200, 1680);
const TILTED: [(f32, f32); 4] = [
    (110.0, 170.0),
    (1090.0, 130.0),
    (1130.0, 1540.0),
    (70.0, 1500.0),
];

/// Photographs the page: `corners` are where its corners appear, `bend` how far it bulges
fn shoot(page: &Gray, corners: [(f32, f32); 4], bend: f32) -> Gray {
    let (w, h) = (page.width as f32, page.height as f32);
    let from = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
    let to = corners.map(|(x, y)| Point::new(x, y));
    let back = Homography::fit(&to, &from).unwrap();
    let picture = GrayF::from_fn(SIZE.0, SIZE.1, |x, y| {
        let p = back.apply(Point::new(x as f32, y as f32));
        let p = Point::new(
            p.x + bend * (p.y / h * 4.0).cos(),
            p.y + bend * (p.x / w * 5.0).sin(),
        );
        let on_page = p.x >= 0.0 && p.y >= 0.0 && p.x < w && p.y < h;
        // the light falls off towards one side
        let light = 0.75 + 0.25 * x as f32 / SIZE.0 as f32;
        if on_page {
            page.sample(p.x, p.y) * light
        } else {
            85.0
        }
    });
    Gray {
        width: SIZE.0,
        height: SIZE.1,
        data: gaussian(&picture, 0.8)
            .data
            .iter()
            .map(|v| *v as u8)
            .collect(),
    }
}

fn read(photo: Gray) -> Result<Sheet, ReadError> {
    let templates: Vec<&Template> = TEMPLATES.iter().collect();
    let read = Engine::default().read_any(&Photo::from_gray(photo), &templates, None);
    read.map(|(which, sheet)| {
        assert_eq!(which, 1, "taken for the other sheet");
        sheet
    })
}

/// Wrong fields that nobody was told about, and the ones that were reported
fn mistakes(sheet: &Sheet, answers: &Answers) -> (Vec<String>, Vec<String>) {
    let wrong = sheet
        .fields
        .iter()
        .filter(|f| answers.get(&f.label).is_some_and(|want| *want != f.value));
    let (silent, told): (Vec<&Field>, Vec<&Field>) = wrong.partition(|f| f.status == Status::Ok);
    let labels = |list: Vec<&Field>| list.iter().map(|f| f.label.clone()).collect();
    (labels(silent), labels(told))
}

const NONE: (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());

#[test]
fn reads_a_photo_held_in_any_direction() {
    let (page, answers) = filled(0, PENCIL);
    let upright = shoot(&page, TILTED, 0.0);
    let quarter = upright.transposed().mirrored();
    for (name, photo) in [
        ("half turn", upright.clone().turned()),
        ("left", quarter.clone()),
        ("right", quarter.turned()),
        ("upright", upright),
    ] {
        let sheet = read(photo).unwrap();
        assert_eq!(sheet.fields.len(), answers.len());
        assert_eq!(mistakes(&sheet, &answers), NONE, "{name}");
    }
}

/// Neighbouring rows are 25 to 30 units apart: when the paper is not followed, answers slip
/// to the next question and look perfectly clean
#[test]
fn reads_a_bulging_sheet() {
    for bend in [-14.0, 9.0, 14.0] {
        let (page, answers) = filled(3, PENCIL);
        let sheet = read(shoot(&page, TILTED, bend)).unwrap();
        assert_eq!(mistakes(&sheet, &answers), NONE, "{bend}");
    }
}

/// A page curled so far that the rows at both ends move by about a whole one, in opposite
/// directions. Blocks or parts of them used to end up on the neighbouring row or column.
#[test]
fn reads_a_curled_sheet() {
    for (depth, turns) in [(22.0, 1.3), (-22.0, 1.3), (26.0, 0.9), (-18.0, 1.6)] {
        let (page, answers) = filled(4, PENCIL);
        let (w, h) = (page.width as f32, page.height as f32);
        let curled = GrayF::from_fn(page.width, page.height, |x, y| {
            let (x, y) = (x as f32, y as f32);
            let turn = std::f32::consts::TAU * (turns * y / h + 0.4 * x / w);
            page.sample(x, y + depth * turn.sin())
        });
        let curled = Gray {
            data: curled.data.iter().map(|v| *v as u8).collect(),
            ..page
        };
        let sheet = read(shoot(&curled, TILTED, 0.0)).unwrap();
        let (silent, told) = mistakes(&sheet, &answers);
        assert!(silent.is_empty(), "{depth} {turns}: {silent:?}");
        assert!(told.len() <= 1, "{depth} {turns}: {told:?}");
    }
}

/// A sheet held in one hand bends to an S: rows in the middle move by more than two rows
#[test]
fn reads_a_sheet_held_in_one_hand() {
    let (page, answers) = filled(4, PENCIL);
    let (w, h) = (page.width as f32, page.height as f32);
    for push in [-80.0f32, -65.0, 65.0, 80.0] {
        let bent = GrayF::from_fn(page.width, page.height, |x, y| {
            let (x, y) = (x as f32, y as f32);
            let wave = (std::f32::consts::TAU * y / h).sin() * (1.0 - 0.4 * x / w);
            page.sample(x, y + push * wave)
        });
        let bent = Gray {
            width: page.width,
            height: page.height,
            data: bent.data.iter().map(|v| *v as u8).collect(),
        };
        let sheet = read(shoot(&bent, TILTED, 0.0)).unwrap();
        let (silent, reported) = mistakes(&sheet, &answers);
        assert!(silent.is_empty(), "{push}: silent {silent:?}");
        // bent the other way the markers do not show it, and rows stay off: that must be said
        if push < 0.0 {
            assert!(reported.is_empty(), "{push}: reported {reported:?}");
        }
    }
}

/// A wave that is highest at one edge pushes the rows there together and pulls them apart again:
/// the grid may skip a row and double another, though every strip sits on printed circles.
#[test]
fn rows_are_counted_over_a_wave_at_the_edge() {
    let (page, answers) = filled(3, PENCIL);
    let waved = GrayF::from_fn(page.width, page.height, |x, y| {
        let t = (y as f32 - 1200.0) / 180.0;
        let high = 40.0 * (1.0 - x as f32 / page.width as f32);
        let y = y as f32 + high * (-t * t).exp();
        page.sample(x as f32, y.min(page.height as f32 - 1.0))
    });
    let waved = Gray {
        width: page.width,
        height: page.height,
        data: waved.data.iter().map(|v| *v as u8).collect(),
    };
    let sheet = read(shoot(&waved, TILTED, 0.0)).unwrap();
    assert_eq!(mistakes(&sheet, &answers), NONE);
    let review = sheet.fields.iter().filter(|f| f.status != Status::Ok);
    assert!(review.count() <= 3, "a whole block is reported");
}

#[test]
fn reads_a_crumpled_sheet() {
    let mut all_reported = Vec::new();
    for seed in 0..8u32 {
        let (mut page, answers) = filled(seed as usize, PENCIL);
        let (w, h) = (page.width as f32, page.height as f32);
        let mut state = seed + 1;
        let mut random = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as f32 / 65536.0
        };
        // creases: dark right behind the edge, fading away from it
        let creases: Vec<(Point, Point, f32, f32)> = (0..12)
            .map(|_| {
                let (sin, cos) = (random() * std::f32::consts::TAU).sin_cos();
                let through = Point::new(random() * w, random() * h);
                let (depth, width) = (0.2 + 0.25 * random(), 15.0 + 45.0 * random());
                (through, Point::new(cos, sin), depth, width)
            })
            .collect();
        for (k, pixel) in page.data.iter_mut().enumerate() {
            let p = Point::new((k % page.width) as f32, (k / page.width) as f32);
            let mut light = 1.0f32;
            for &(through, across, depth, width) in &creases {
                let behind = (p - through).x * across.x + (p - through).y * across.y;
                if behind > 0.0 {
                    light *= 1.0 - depth * (-behind / width).exp();
                }
            }
            *pixel = (*pixel as f32 * light.max(0.45)) as u8;
        }
        let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
        let (silent, reported) = mistakes(&sheet, &answers);
        assert!(silent.is_empty(), "seed {seed}: silent {silent:?}");
        all_reported.extend(reported);
    }
    // deep creases do hide some; before shadows were taken out these were 94 of 1,440
    assert!(all_reported.len() <= 30, "{all_reported:?}");
}

/// The only mark of the strip shines like paper: nothing shows but that the letter is gone
fn shine(page: &mut Gray, label: &str, value: &str) {
    mark_anew(page, label, &[]);
    let mut strips = TEMPLATES[1].strips();
    let (block, strip) = strips.find(|(_, s)| s.label == label).unwrap();
    let c = strip.centres[block.values.iter().position(|v| v == value).unwrap()];
    for y in c.y as usize - 9..=c.y as usize + 9 {
        for x in c.x as usize - 9..=c.x as usize + 9 {
            if Point::new(x as f32, y as f32).distance(c) <= 9.0 {
                page.data[y * page.width + x] = 250;
            }
        }
    }
}

/// Grainy paper: patterns differ a little everywhere, only the letter tells
fn grain(page: &mut Gray) {
    let mut state = 1u32;
    for pixel in &mut page.data {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = 100.0 * ((state >> 16) as f32 / 32768.0 - 1.0);
        *pixel = (*pixel as f32 + noise) as u8;
    }
}

/// Soft pencil can shine as brightly as paper: only the printed letter is missing then.
/// Such a mark is read, and shown to a person.
#[test]
fn a_mark_that_shines_like_paper_is_seen() {
    let (mut page, mut answers) = filled(1, PENCIL);
    for (label, value) in [("q12", "B"), ("q58", "D"), ("q77", "A")] {
        shine(&mut page, label, value);
        answers.insert(label.into(), value.into());
    }
    grain(&mut page);
    let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
    assert_eq!(mistakes(&sheet, &answers), NONE);
    for label in ["q12", "q58", "q77"] {
        let field = sheet.fields.iter().find(|f| f.label == label).unwrap();
        assert_eq!(field.status, Status::LowConfidence, "{label}");
    }
}

/// Several of them below each other cannot be told from a place where the grid is off or the
/// photo is blurred: they are not read, but never called empty without a word either.
#[test]
fn shining_marks_below_each_other_are_reported() {
    let (mut page, mut answers) = filled(1, PENCIL);
    for label in ["q11", "q12", "q13", "q14", "q15"] {
        shine(&mut page, label, "D");
        answers.insert(label.into(), "D".into());
    }
    grain(&mut page);
    let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
    assert_eq!(mistakes(&sheet, &answers).0, Vec::<String>::new());
}

#[test]
fn blank_multiple_and_unusual_marks_are_told_apart() {
    let (mut page, mut answers) = filled(1, PENCIL);
    let dot = |radius, strength| Dot {
        radius,
        strength,
        ..PENCIL
    };
    let aside = Dot {
        shift: (4.0, -3.0),
        ..PENCIL
    };
    // what is wanted, and the status when only one is right
    type Marks<'a> = &'a [(&'a str, Dot)];
    let cases: [(&str, Marks, &str, Option<Status>); 6] = [
        ("q5", &[], "", Some(Status::Ok)),
        (
            "q9",
            &[("B", PENCIL), ("D", PENCIL)],
            "BD",
            Some(Status::MultiMarked),
        ),
        ("q14", &[("C", dot(10.0, 0.22))], "C", None),
        ("q27", &[("D", dot(6.5, 0.8))], "D", None),
        ("q33", &[("B", dot(15.0, 0.8))], "B", None),
        ("q41", &[("C", aside)], "C", None),
    ];
    for (label, marks, value, _) in cases {
        mark_anew(&mut page, label, marks);
        answers.insert(label.into(), value.into());
    }
    let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
    assert_eq!(mistakes(&sheet, &answers), NONE);
    for (label, _, _, status) in cases {
        let field = sheet.fields.iter().find(|f| f.label == label).unwrap();
        assert!(status.is_none_or(|s| s == field.status), "{label}");
    }
}

/// A trace of an erased mark that can still be seen may count as a second mark, but then
/// a person is asked; the new mark is never lost
#[test]
fn an_erased_mark_is_ignored_or_reported() {
    for trace in [0.04, 0.08, 0.12, 0.2] {
        let (mut page, _) = filled(1, PENCIL);
        let erased = Dot {
            strength: trace,
            ..PENCIL
        };
        mark_anew(&mut page, "q20", &[("A", erased), ("E", PENCIL)]);
        let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
        let field = sheet.fields.iter().find(|f| f.label == "q20").unwrap();
        assert!(field.value == "E" || field.status == Status::MultiMarked);
        assert!(field.value.ends_with('E'), "{trace}: {:?}", field.value);
    }
}

/// What a good rubber leaves is about as dark as the faintest marks: beside a mark it is no answer,
/// but a person is asked
#[test]
fn a_light_trace_beside_a_mark_is_no_second_mark() {
    let (mut page, _) = filled(3, PENCIL);
    let trace = |strength| Dot { strength, ..PENCIL };
    mark_anew(&mut page, "q20", &[("A", PENCIL), ("D", trace(0.11))]);
    mark_anew(&mut page, "q60", &[("B", trace(0.17)), ("E", trace(0.1))]);
    mark_anew(&mut page, "q90", &[("C", PENCIL), ("E", trace(0.3))]);
    let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
    let field = |label: &str| sheet.fields.iter().find(|f| f.label == label).unwrap();
    for (label, value) in [("q20", "A"), ("q60", "B")] {
        assert_eq!(field(label).value, value);
        assert_eq!(field(label).status, Status::LowConfidence, "{label}");
    }
    assert_eq!(field("q90").value, "CE");
}

/// Smooth pencil that covers the letter without being dark is no print and no shadow: whether it
/// is an answer beside the dark one is for a person to say
#[test]
fn a_faint_mark_that_dims_its_letter_is_reported() {
    let (mut page, _) = filled(3, PENCIL);
    mark_anew(&mut page, "q20", &[("A", PENCIL)]);
    let mut strips = TEMPLATES[1].strips();
    let c = strips.find(|(_, s)| s.label == "q20").unwrap().1.centres[3];
    for y in c.y as usize - 9..=c.y as usize + 9 {
        for x in c.x as usize - 9..=c.x as usize + 9 {
            let pixel = &mut page.data[y * page.width + x];
            *pixel = (*pixel).clamp(135, 217);
        }
    }
    let sheet = read(shoot(&page, TILTED, 0.0)).unwrap();
    let field = sheet.fields.iter().find(|f| f.label == "q20").unwrap();
    assert_eq!((&*field.value, field.status), ("A", Status::LowConfidence));
}

#[test]
fn a_covered_part_is_never_read_as_clean_answers() {
    let (page, answers) = filled(2, PENCIL);
    let photo = shoot(&page, TILTED, 0.0);
    for (from, to) in [((0, 1100), SIZE), ((0, 0), (420, SIZE.1))] {
        let mut covered = photo.clone();
        for y in from.1..to.1 {
            let row = y * covered.width;
            covered.data[row + from.0..row + to.0].fill(120);
        }
        // refusing the photo misleads nobody either
        if let Ok(sheet) = read(covered) {
            assert_eq!(mistakes(&sheet, &answers).0, Vec::<String>::new());
        }
    }
}

fn line(page: &mut Gray, a: (f32, f32), b: (f32, f32), width: f32) {
    let steps = (a.0 - b.0).abs().max((a.1 - b.1).abs()) as usize;
    for k in 0..=steps {
        let t = k as f32 / steps as f32;
        let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        for row in (y - width / 2.0) as usize..=(y + width / 2.0) as usize {
            for column in (x - width / 2.0) as usize..=(x + width / 2.0) as usize {
                page.data[row * page.width + column] = 60;
            }
        }
    }
}

/// Paper beyond the corners of the template's page
const RIM: usize = 70;

/// The older sheet, drawn from its template, without its corner markers
fn old_sheet() -> (Gray, Answers) {
    let template = &TEMPLATES[0];
    let (w, h) = (template.width as usize, template.height as usize);
    let mut page = Gray::filled(w, h, 235);
    let frame = [
        (26.0, 53.0),
        (486.0, 54.0),
        (486.0, 396.0),
        (1218.0, 396.0),
        (1219.0, 1680.0),
        (19.0, 1680.0),
        (26.0, 53.0),
    ];
    for side in frame.windows(2) {
        line(&mut page, side[0], side[1], 3.0);
    }
    line(&mut page, (26.0, 396.0), (486.0, 396.0), 3.0);
    // headings
    for k in 0..80 {
        let x = 30.0 + 15.0 * k as f32;
        line(&mut page, (x, 412.0), (x + 7.0, 426.0), 3.0);
        if k < 30 {
            line(&mut page, (x, 70.0), (x + 7.0, 84.0), 3.0);
            line(&mut page, (x, 104.0), (x + 7.0, 118.0), 3.0);
        }
    }
    let mut answers = Answers::new();
    for (k, (block, strip)) in template.strips().enumerate() {
        for &centre in &strip.centres {
            // ruled between the bubbles
            let (x, y) = (centre.x, centre.y);
            if block.values.len() == 5 {
                line(&mut page, (x - 24.0, y - 15.0), (x - 24.0, y + 15.0), 1.0);
                line(&mut page, (x + 24.0, y - 15.0), (x + 24.0, y + 15.0), 1.0);
                line(&mut page, (x - 64.0, y + 15.0), (x + 32.0, y + 15.0), 1.0);
            }
            for turn in 0..90 {
                let turn = turn as f32 * std::f32::consts::TAU / 90.0;
                let at = centre + Point::new(turn.cos(), turn.sin()) * block.radius();
                let (x, y) = (at.x.round(), at.y.round());
                line(&mut page, (x, y), (x + 1.0, y), 1.0);
            }
            line(
                &mut page,
                (centre.x - 2.0, centre.y),
                (centre.x + 2.0, centre.y),
                3.0,
            );
        }
        if block.values.len() == 5 {
            // the question's number: a stroke for the tens and one for the ones
            let (x, y) = (strip.centres[0].x - 50.0, strip.centres[0].y);
            let number: usize = strip.label[1..].parse().unwrap();
            for (at, digit) in [(-6.0, number / 10 % 10), (6.0, number % 10)] {
                let lean = digit as f32 - 3.0;
                let (top, foot) = ((x + at + lean, y - 7.0), (x + at - lean, y + 7.0));
                line(&mut page, top, foot, 2.0);
            }
        }
        let pick = (k * 7 + k / 5) % block.values.len();
        draw(&mut page, strip.centres[pick], PENCIL);
        answers.insert(strip.label.clone(), block.values[pick].clone());
    }
    let paper = Gray::from_fn(w + 2 * RIM, h + 2 * RIM, |x, y| {
        let on_page = (RIM..w + RIM).contains(&x) && (RIM..h + RIM).contains(&y);
        if on_page {
            page.data[(y - RIM) * w + x - RIM]
        } else {
            235
        }
    });
    (paper, answers)
}

/// Every bubble has to be where it was drawn
fn assert_in_place(sheet: &Sheet, paper: &Gray, corners: [(f32, f32); 4]) {
    let (w, h) = (paper.width as f32, paper.height as f32);
    let from = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
    let to = corners.map(|(x, y)| Point::new(x, y));
    let camera = Homography::fit(&from, &to).unwrap();
    let rim = Point::new(RIM as f32, RIM as f32);
    for (field, (_, strip)) in sheet.fields.iter().zip(TEMPLATES[0].strips()) {
        for (bubble, &printed) in field.bubbles.iter().zip(&strip.centres) {
            let at = camera.apply(printed + rim);
            let off = sheet.placement.to_photo(bubble.centre).distance(at);
            assert!(off < 4.0, "{} is {off} pixels off", field.label);
        }
    }
}

const ON_A_DESK: [(f32, f32); 4] = [
    (210.0, 330.0),
    (980.0, 300.0),
    (1010.0, 1400.0),
    (180.0, 1380.0),
];

/// The paper dips into a fold at `at` of its height, or width, and hides as much of itself
fn folded(page: &Gray, at: f32, hidden: f32, across: bool) -> Gray {
    let (w, h) = (page.width as f32, page.height as f32);
    let picture = GrayF::from_fn(page.width, page.height, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let by = |along: f32, long: f32| along + hidden * ((along - at * long) / 8.0).tanh() / 2.0;
        let (x, y) = if across { (x, by(y, h)) } else { (by(x, w), y) };
        page.sample(x.clamp(0.0, w - 1.0), y.clamp(0.0, h - 1.0))
    });
    Gray {
        width: page.width,
        height: page.height,
        data: picture.data.iter().map(|v| *v as u8).collect(),
    }
}

/// Where a fold hides a whole row the rows behind it lie on their neighbours' circles in perfect
/// order: only the printed numbers and the empty end of the block tell
#[test]
fn a_fold_that_hides_a_row_never_shifts_the_answers() {
    let (paper, answers) = old_sheet();
    let read = |paper: &Gray| {
        let photo = Photo::from_gray(shoot(paper, ON_A_DESK, 0.0));
        Engine::default().read(&photo, &TEMPLATES[0], None)
    };
    for (at, hidden) in [
        (0.4, 26.0),
        (0.5, 30.0),
        (0.6, 30.0),
        (0.7, 34.0),
        // the numbers point to a row five further down
        (0.764, 28.0),
    ] {
        let sheet = read(&folded(&paper, at, hidden, true)).unwrap();
        let silent = mistakes(&sheet, &answers).0;
        assert_eq!(silent, Vec::<String>::new(), "{at} {hidden}");
    }
}

/// The same for a fold down the page, which puts answers on the next letters and digits
#[test]
fn a_fold_that_hides_a_column_never_shifts_the_answers() {
    let (page, answers) = filled(4, PENCIL);
    for at in [0.2, 0.3, 0.45, 0.6, 0.7, 0.8] {
        for hidden in [16.0, 24.0, 32.0] {
            let photo = shoot(&folded(&page, at, hidden, false), TILTED, 0.0);
            let Ok(sheet) = read(photo) else { continue };
            let mut silent = mistakes(&sheet, &answers).0;
            // a mark inside the fold cannot be seen at all: its question looks empty
            silent.retain(|label| {
                !sheet
                    .fields
                    .iter()
                    .any(|f| f.label == *label && f.value.is_empty())
            });
            assert_eq!(silent, Vec::<String>::new(), "{at} {hidden}");
        }
    }
}

/// Without corner markers only its table and the paper show where the sheet is
#[test]
fn a_table_that_pen_strokes_cross_is_found() {
    let (mut paper, answers) = old_sheet();
    // strokes from the table to the edge of the paper
    line(&mut paper, (40.0, 5.0), (200.0, 200.0), 9.0);
    line(&mut paper, (1260.0, 1720.0), (1370.0, 1885.0), 9.0);
    line(&mut paper, (8.0, 1885.0), (110.0, 1720.0), 9.0);
    let templates: Vec<&Template> = TEMPLATES.iter().collect();
    let photo = Photo::from_gray(shoot(&paper, ON_A_DESK, 0.0));
    let read = Engine::default().read_any(&photo, &templates, None);
    let (which, sheet) = read.expect("not found");
    assert_eq!(which, 0);
    assert_eq!(mistakes(&sheet, &answers).0, Vec::<String>::new());
    assert_in_place(&sheet, &paper, ON_A_DESK);
}

/// One side of the sheet is folded under askew: two of its markers are gone, and what is left of
/// the table has other corners than the printed one
#[test]
fn a_phone_number_that_starts_oddly_is_reported() {
    let (paper, answers) = old_sheet();
    let photo = || Photo::from_gray(shoot(&paper, TILTED, 0.0));
    let certain = |start: &str| {
        let mut template = TEMPLATES[0].clone();
        let mut blocks = template.blocks.iter_mut();
        let phone = blocks.find(|b| b.name == "PhoneNumber").unwrap();
        phone.starts_with = Some(start.to_owned());
        let sheet = Engine::default().read(&photo(), &template, None).unwrap();
        let phone = sheet.fields.iter().filter(|f| f.label.starts_with("phone"));
        phone.filter(|f| f.status == Status::Ok).count()
    };
    assert_ne!(answers["phone1"], "5");
    assert_eq!(certain(&answers["phone1"]), 10);
    assert_eq!(certain("5"), 0);
}

#[test]
fn a_sheet_that_shows_only_two_markers_is_found() {
    let file = include_bytes!("../../../templates/omr_marker.jpg");
    let marker = decode(file, &Default::default()).unwrap().0;
    let templates: Vec<&Template> = TEMPLATES.iter().collect();
    let (blank, answers) = old_sheet();
    let (w, h) = (blank.width, blank.height);
    let size = w / 17;
    let small = marker.resized(size, size);
    for slant in [160, 200] {
        let mut paper = blank.clone();
        for (x, y) in [(RIM, RIM), (RIM, h - RIM)] {
            for (row, values) in small.data.chunks_exact(size).enumerate() {
                let at = (y + row - size / 2) * w + x - size / 2;
                paper.data[at..at + size].copy_from_slice(values);
            }
        }
        for (y, row) in paper.data.chunks_exact_mut(w).enumerate() {
            row[w - RIM - slant * y / h..].fill(100);
        }
        let photo = Photo::from_gray(shoot(&paper, ON_A_DESK, 0.0));
        let read = Engine::default().read_any(&photo, &templates, Some(&marker));
        let (which, sheet) = read.unwrap_or_else(|_| panic!("{slant}: not found"));
        assert_eq!(which, 0);
        assert_eq!(mistakes(&sheet, &answers).0, Vec::<String>::new());
        assert_in_place(&sheet, &paper, ON_A_DESK);
    }
}

#[test]
fn faults_of_a_photo_are_named() {
    let (page, _) = filled(0, PENCIL);
    let good = shoot(&page, TILTED, 0.0);
    let values = GrayF {
        width: good.width,
        height: good.height,
        data: good.data.iter().map(|&v| v as f32).collect(),
    };
    let blurred = Gray {
        data: gaussian(&values, 3.0)
            .data
            .iter()
            .map(|&v| v as u8)
            .collect(),
        ..good.clone()
    };
    // a lamp mirrored in the paper
    let lamp = Gray::from_fn(good.width, good.height, |x, y| {
        let off = Point::new(x as f32, y as f32).distance(Point::new(800.0, 1000.0));
        let light = 260.0 * (1.0 - off / 260.0).max(0.0);
        (good.get(x, y) as f32 + light).min(255.0) as u8
    });
    for (photo, expected) in [
        (good, vec![]),
        (blurred, vec![Warning::Blur]),
        (lamp, vec![Warning::Glare]),
        (shoot(&page, TILTED, 30.0), vec![Warning::Curl]),
    ] {
        let quality = read(photo).unwrap().quality;
        assert_eq!(quality.warnings(), expected, "{quality:?}");
    }
}

#[test]
fn other_pictures_are_refused() {
    let mut seed = 1u32;
    let noise = Gray::from_fn(900, 1200, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    });
    let table = Gray::from_fn(
        900,
        1200,
        |x, y| {
            if x % 60 < 3 || y % 45 < 3 { 40 } else { 230 }
        },
    );
    let blank = Gray::filled(900, 1200, 255);
    // a printed page of something else
    let list = Gray::from_fn(900, 1200, |x, y| {
        let row = y / 18;
        let word = (x * (7 + row % 5) / 40 + row * 13) % 7;
        let in_line = (6..14).contains(&(y % 18)) && (60..840).contains(&x) && word > 1;
        if in_line && (x * 5 + y * 3) % 7 < 4 {
            50
        } else {
            225
        }
    });
    for (k, photo) in [blank, Gray::filled(1, 1, 0), noise, table, list]
        .into_iter()
        .enumerate()
    {
        assert!(read(photo).is_err(), "{k}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24, failure_persistence: None, ..Default::default()
    })]

    /// Whatever the photo looks like, a wrong answer never passes for a sure one
    #[test]
    fn no_silent_mistakes(
        seed in 0usize..1000,
        corners in prop::array::uniform4((-70f32..70.0, -70f32..70.0)),
        bend in -8f32..8.0,
        strength in 0.3f32..0.95,
        radius in 7f32..12.0,
    ) {
        let (page, answers) = filled(seed, Dot { radius, strength, ..PENCIL });
        let mut place = TILTED;
        for (corner, by) in place.iter_mut().zip(corners) {
            *corner = (corner.0 + by.0, corner.1 + by.1);
        }
        let sheet = read(shoot(&page, place, bend));
        prop_assert!(sheet.is_ok(), "not found");
        let (silent, told) = mistakes(&sheet.unwrap(), &answers);
        prop_assert!(silent.is_empty(), "{:?}", silent);
        prop_assert!(told.len() <= 2, "{:?}", told);
    }
}
