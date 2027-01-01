//! Decides which bubbles are marked.

use std::collections::HashSet;

use omr_imaging::{Point, Pyramid, percentile};
use serde::Serialize;

use crate::grid::GridFit;
use crate::template::Template;

/// What the brightness inside one printed bubble looks like (0 black, 255 blank paper)
#[derive(Clone, Copy, Debug, Default)]
pub struct Ink {
    /// Mean inside the outline
    pub fill: f32,
    /// Mean of the inner half
    pub core: f32,
    /// Mean of the darkest and of the brightest quarter
    pub dark: f32,
    pub light: f32,
    /// How differently the inside is patterned from empty bubbles of the same letter:
    /// high also for a shiny pencil mark that is no darker than paper
    pub unlike: f32,
    /// How well the printed letter can still be seen: 1 as in empty bubbles, 0 not at all
    pub letter: f32,
}

const FILL_RADIUS: f32 = 0.85;
/// Rings of blank paper between a bubble and its neighbours, in bubble radii
const PAPER_RINGS: [f32; 2] = [1.3, 1.45];
const PAPER_SPOTS: usize = 16;
/// Paper this much darker, or lighter on one side, than around most bubbles of the sheet is in
/// a sharp shadow: from the first value on the shadow is taken out, from the second on fully
const SHADOW: [f32; 2] = [0.04, 0.08];
const NO_SHADE: [f32; 3] = [1.0, 0.0, 0.0];

/// Brightness of the paper across one bubble, seen from just around it: creases and folds
/// throw shadows with edges far sharper than the page-wide estimate of the paper follows.
/// Returns the level in the middle and its slope to the right and down, per bubble radius.
fn paper_around(mut sample: impl FnMut(Point) -> f32) -> [f32; 3] {
    let mut plane = [0.0f32; 3];
    for k in 0..PAPER_SPOTS {
        let (sin, cos) = (k as f32 / PAPER_SPOTS as f32 * std::f32::consts::TAU).sin_cos();
        // the brighter one: the darker may lie on an outline, a ruled line or stray ink
        let v = PAPER_RINGS
            .iter()
            .map(|&r| sample(Point::new(cos, sin) * r))
            .fold(0.0, f32::max);
        plane[0] += v / PAPER_SPOTS as f32;
        plane[1] += v * cos * 2.0 / PAPER_SPOTS as f32 / PAPER_RINGS[1];
        plane[2] += v * sin * 2.0 / PAPER_SPOTS as f32 / PAPER_RINGS[1];
    }
    plane
}

/// Reads every strip of the sheet, those under sharp shadows with and without the shadow
pub fn read(
    photo: &Pyramid,
    template: &Template,
    fit: &GridFit,
) -> (Vec<Vec<Ink>>, Vec<StripReading>) {
    let shades = shades(photo, template, fit);
    let even = vec![NO_SHADE; shades.len()];
    let inks = measure(photo, template, fit, &even);
    let mut plain = classify(template, fit, &inks, &shades);
    if shades == even {
        doubt_wrong_starts(template, &mut plain);
        doubt_hollow(template, fit, &mut plain);
        return (inks, plain);
    }
    let lit_inks = measure(photo, template, fit, &shades);
    let lit = classify(template, fit, &lit_inks, &shades);
    let mut rest = shades.as_slice();
    let mut readings: Vec<StripReading> = plain
        .into_iter()
        .zip(lit)
        .zip(&lit_inks)
        .map(|((plain, lit), inks)| {
            let (own, after) = rest.split_at(inks.len());
            rest = after;
            if own.iter().all(|shade| *shade == NO_SHADE) {
                plain
            } else {
                without_shadow(plain, lit, inks)
            }
        })
        .collect();
    doubt_wrong_starts(template, &mut readings);
    doubt_hollow(template, fit, &mut readings);
    (inks, readings)
}

/// A block that does not begin as it always does may have been read a row or a column off: a person
/// is asked
fn doubt_wrong_starts(template: &Template, readings: &mut [StripReading]) {
    let mut rest = readings;
    for block in &template.blocks {
        let (own, after) = rest.split_at_mut(block.strips.len());
        rest = after;
        let Some(start) = &block.starts_with else {
            continue;
        };
        let is_marked = |strip: &StripReading| strip.bubbles.iter().any(|b| b.marked);
        let mut first = own[0].bubbles.iter().zip(&block.values);
        let is_other = first.any(|(bubble, value)| bubble.marked && value != start);
        if !is_other && (is_marked(&own[0]) || !own.iter().any(is_marked)) {
            continue;
        }
        own.iter_mut().for_each(ask);
    }
}

/// Lets a person look at a strip that seemed to be certain
fn ask(strip: &mut StripReading) {
    strip.confidence = strip.confidence.min(LOW_CONFIDENCE);
    if strip.status == Status::Ok {
        strip.status = match strip.bubbles.iter().any(|b| b.marked) {
            true => Status::LowConfidence,
            false => Status::BlankLowConf,
        };
    }
}

/// Where nothing is printed at the place of a bubble the strip lies beside its own print, unless a
/// mark covers it. The digits of a number are then in doubt together.
fn doubt_hollow(template: &Template, fit: &GridFit, readings: &mut [StripReading]) {
    let strips = readings.iter_mut().zip(&fit.hollow);
    let mut beside: HashSet<&str> = HashSet::new();
    for ((reading, hollow), (_, strip)) in strips.zip(template.strips()) {
        let mut places = reading.bubbles.iter().zip(hollow);
        let is_beside = if hollow.contains(&false) {
            places.any(|(bubble, hollow)| *hollow && !bubble.marked)
        } else {
            // hardly any circle: only a certain mark shows that the paper has a strip there
            reading.status != Status::Ok || !places.any(|(bubble, _)| bubble.marked)
        };
        if is_beside {
            beside.insert(&strip.label);
            ask(reading);
        }
    }
    let numbers = template.joined.iter().map(|(_, labels)| labels);
    let doubted: HashSet<&String> = numbers
        .filter(|labels| labels.iter().any(|l| beside.contains(l.as_str())))
        .flatten()
        .collect();
    for (reading, (_, strip)) in readings.iter_mut().zip(template.strips()) {
        if doubted.contains(&strip.label) {
            ask(reading);
        }
    }
}

/// Whether the edge of a sharp shadow runs over a bubble: its two sides are lit differently
fn on_edge([_, across, along]: [f32; 3]) -> bool {
    across.hypot(along) > SHADOW[0]
}

/// Combines the reading of a strip under a sharp shadow with the one after taking the shadow out.
/// A mark that goes with the shadow was one only if its letter can be seen: pencil over the
/// outline darkens the paper around a bubble like a shadow does.
/// No mark can appear by taking a shadow out; where one seems to, a person is asked.
fn without_shadow(plain: StripReading, mut lit: StripReading, inks: &[Ink]) -> StripReading {
    // undecided only without the shadow: what was seen with it stands, for a person to check
    let mut differ = lit.status == Status::Ambiguous && plain.status != Status::Ambiguous;
    if differ {
        lit = plain.clone();
    }
    for ((bubble, before), ink) in lit.bubbles.iter_mut().zip(&plain.bubbles).zip(inks) {
        differ |= bubble.marked != before.marked;
        bubble.marked = before.marked && (bubble.marked || ink.letter < CLEAR_LETTER);
    }
    let marked = lit.bubbles.iter().filter(|b| b.marked).count();
    if !differ && marked == 0 && lit.status == Status::Ok {
        return plain;
    }
    if differ && lit.status != Status::Ambiguous {
        lit.confidence = lit.confidence.min(LOW_CONFIDENCE);
        lit.status = match marked {
            0 => Status::BlankLowConf,
            1 => Status::LowConfidence,
            _ => Status::MultiMarked,
        };
    }
    lit
}

/// Measures every bubble in the original photo, strip by strip
fn measure(
    photo: &Pyramid,
    template: &Template,
    fit: &GridFit,
    shades: &[[f32; 3]],
) -> Vec<Vec<Ink>> {
    let mut spots: Vec<Point> = Vec::new();
    const N: i32 = 9;
    for y in -N..=N {
        for x in -N..=N {
            let p = Point::new(x as f32, y as f32) * (1.0 / N as f32);
            if p.x.hypot(p.y) <= 1.0 {
                spots.push(p * FILL_RADIUS);
            }
        }
    }
    let mut values = vec![0.0f32; spots.len()];
    let mut patches: Vec<Vec<f32>> = Vec::new();
    let mut all = Vec::new();
    let mut shades = shades.iter().copied();
    for ((block, strip), own) in template.strips().zip(&fit.strips) {
        let (rx, ry) = (block.bubble.0 / 2.0, block.bubble.1 / 2.0);
        let inks = strip
            .centres
            .iter()
            .enumerate()
            .map(|(k, &centre)| {
                let page = centre + own.at(k, strip.centres.len());
                let at = fit.placement.to_photo(page);
                let right = (fit.placement.to_photo(page + Point::new(rx, 0.0)) - at) * 1.0;
                let down = fit.placement.to_photo(page + Point::new(0.0, ry)) - at;
                let level = photo.level(right.x.hypot(right.y) / N as f32);
                let small = |v: f32| (v + 0.5) * fit.flat.scale - 0.5;
                let paper = fit.flat.paper.sample(small(page.x), small(page.y)).max(1.0);
                let [middle, across, along] = shades.next().unwrap_or(NO_SHADE);
                let (mut sum, mut core, mut inner) = (0.0, 0.0, 0);
                for (value, spot) in values.iter_mut().zip(&spots) {
                    let shade = (middle + across * spot.x + along * spot.y).clamp(0.5, 1.1);
                    let v =
                        level.sample(at + right * spot.x + down * spot.y) / (paper * shade) * 255.0;
                    *value = v.min(270.0);
                    sum += *value;
                    if spot.x.hypot(spot.y) <= 0.5 * FILL_RADIUS {
                        core += *value;
                        inner += 1;
                    }
                }
                patches.push(values.clone());
                let n = values.len();
                let quarter = n / 4;
                values.select_nth_unstable_by(quarter, f32::total_cmp);
                let dark = values[..quarter].iter().sum::<f32>() / quarter as f32;
                values.select_nth_unstable_by(n - quarter, f32::total_cmp);
                let light = values[n - quarter..].iter().sum::<f32>() / quarter as f32;
                Ink {
                    fill: sum / n as f32,
                    core: core / inner as f32,
                    dark,
                    light,
                    unlike: 0.0,
                    letter: 1.0,
                }
            })
            .collect();
        all.push(inks);
    }
    compare_patterns(template, &patches, &mut all);
    all
}

/// Sharp shadows over every bubble: a plane to divide its brightness by, 1 where there is none
fn shades(photo: &Pyramid, template: &Template, fit: &GridFit) -> Vec<[f32; 3]> {
    let mut all: Vec<[f32; 3]> = Vec::new();
    for ((block, strip), own) in template.strips().zip(&fit.strips) {
        let (rx, ry) = (block.bubble.0 / 2.0, block.bubble.1 / 2.0);
        for (k, &centre) in strip.centres.iter().enumerate() {
            let page = centre + own.at(k, strip.centres.len());
            let at = fit.placement.to_photo(page);
            let right = fit.placement.to_photo(page + Point::new(rx, 0.0)) - at;
            let down = fit.placement.to_photo(page + Point::new(0.0, ry)) - at;
            let level = photo.level(right.x.hypot(right.y) / 9.0);
            let small = |v: f32| (v + 0.5) * fit.flat.scale - 0.5;
            let paper = fit.flat.paper.sample(small(page.x), small(page.y)).max(1.0);
            all.push(paper_around(|spot| {
                level.sample(at + right * spot.x + down * spot.y) / paper
            }));
        }
    }
    let middles: Vec<f32> = all.iter().map(|plane| plane[0]).collect();
    let usual = percentile(&middles, 0.5);
    for plane in &mut all {
        let off = (usual - plane[0]).max(plane[1].hypot(plane[2]));
        let share = ((off - SHADOW[0]) / (SHADOW[1] - SHADOW[0])).clamp(0.0, 1.0);
        *plane = if share > 0.0 {
            let [middle, across, along] = *plane;
            [
                1.0 + share * (middle - usual),
                share * across,
                share * along,
            ]
        } else {
            NO_SHADE
        };
    }
    all
}

/// Fills in `unlike`: the variation left after taking away the usual pattern of an empty
/// bubble with the same letter
fn compare_patterns(template: &Template, patches: &[Vec<f32>], inks: &mut [Vec<Ink>]) {
    let depths = depths(template, inks);
    let depth: Vec<f32> = depths.into_iter().flatten().collect();
    for places in same_letters(template) {
        for (k, &at) in places.iter().enumerate() {
            let mut usual = vec![0.0f32; patches[at].len()];
            let mut count = 0.0;
            for &other in nearby(&places, k) {
                if other != at && depth[other].abs() < 8.0 {
                    usual
                        .iter_mut()
                        .zip(&patches[other])
                        .for_each(|(u, v)| *u += v);
                    count += 1.0;
                }
            }
            if count < 4.0 {
                continue;
            }
            let n = usual.len() as f32;
            let differences = usual.iter().zip(&patches[at]).map(|(u, v)| v - u / count);
            let mean = differences.clone().sum::<f32>() / n;
            let variance = differences.map(|d| (d - mean) * (d - mean)).sum::<f32>() / n;
            let letter = best_match(&usual, &patches[at]);
            if let Some(ink) = inks.iter_mut().flatten().nth(at) {
                ink.unlike = variance.sqrt();
                ink.letter = letter;
            }
        }
    }
}

/// Correlation of the inner part of two patches, the best over small shifts
fn best_match(usual: &[f32], patch: &[f32]) -> f32 {
    const N: i32 = 9;
    const W: usize = 19;
    let mut grid = [[f32::NAN; W]; W];
    let mut inner: Vec<(usize, usize, f32)> = Vec::new();
    let mut k = 0;
    for y in -N..=N {
        for x in -N..=N {
            if (x as f32).hypot(y as f32) / N as f32 <= 1.0 {
                let (i, j) = ((x + N) as usize, (y + N) as usize);
                grid[j][i] = patch[k];
                if (x as f32).hypot(y as f32) <= 6.0 {
                    inner.push((i, j, usual[k]));
                }
                k += 1;
            }
        }
    }
    let n = inner.len() as f32;
    let mean = inner.iter().map(|p| p.2).sum::<f32>() / n;
    let energy: f32 = inner.iter().map(|p| (p.2 - mean).powi(2)).sum();
    let mut best = 0.0f32;
    for dy in 0..=4 {
        for dx in 0..=4 {
            let value = |p: &(usize, usize, f32)| grid[p.1 + dy - 2][p.0 + dx - 2];
            let own = inner.iter().map(value).sum::<f32>() / n;
            let (mut cross, mut square) = (0.0, 0.0);
            for p in &inner {
                let v = value(p) - own;
                cross += v * (p.2 - mean);
                square += v * v;
            }
            best = best.max(cross / (square * energy).sqrt().max(1e-3));
        }
    }
    best
}

/// How much `unlike` stands out, for the bubble of each strip that is patterned most
/// differently: against the same letter around it and against its own strip
fn oddities(template: &Template, inks: &[Vec<Ink>]) -> Vec<(usize, f32)> {
    let mut start = 0;
    let mut result = Vec::with_capacity(inks.len());
    for block in &template.blocks {
        let strips = &inks[start..start + block.strips.len()];
        start += block.strips.len();
        for (row, strip) in strips.iter().enumerate() {
            let most = (0..strip.len())
                .max_by(|&a, &b| strip[a].unlike.total_cmp(&strip[b].unlike))
                .unwrap_or(0);
            let others = |values: &mut dyn Iterator<Item = f32>, share: f32| {
                let values: Vec<f32> = values.collect();
                percentile(&values, share).max(1.0)
            };
            let from = row
                .saturating_sub(ODD_STRIPS / 2)
                .min(strips.len().saturating_sub(ODD_STRIPS));
            let around = &strips[from..(from + ODD_STRIPS).min(strips.len())];
            let same = others(&mut around.iter().map(|s| s[most].unlike), 0.4);
            let own = others(
                &mut (0..strip.len())
                    .filter(|&k| k != most)
                    .map(|k| strip[k].unlike),
                0.5,
            );
            result.push((most, strip[most].unlike / same.max(own)));
        }
    }
    result
}

/// The bubble of each strip whose letter alone is hidden, by a mark that shines like paper.
/// Where the same column of the strips around it is hard to read too, the grid is a little off
/// there or the photo is blurred, and it means nothing.
fn hidden(template: &Template, inks: &[Vec<Ink>]) -> Vec<Option<usize>> {
    let mut start = 0;
    let mut result = Vec::with_capacity(inks.len());
    for block in &template.blocks {
        let strips = &inks[start..start + block.strips.len()];
        start += block.strips.len();
        for (row, strip) in strips.iter().enumerate() {
            let least = (0..strip.len())
                .min_by(|&a, &b| strip[a].letter.total_cmp(&strip[b].letter))
                .unwrap_or(0);
            let others = || (0..strip.len()).filter(|&k| k != least);
            let usual: Vec<f32> = others().map(|k| strip[k].unlike).collect();
            let around: Vec<f32> = (row.saturating_sub(HIDDEN_NEAR)
                ..(row + HIDDEN_NEAR + 1).min(strips.len()))
                .filter(|&r| r != row)
                .map(|r| strips[r][least].letter)
                .collect();
            let is_hidden = usual.len() > 1
                && !around.is_empty()
                && strip[least].letter < HIDDEN_LETTER
                && others().all(|k| strip[k].letter >= VISIBLE_LETTER)
                && strip[least].unlike >= HIDDEN_ODD * percentile(&usual, 0.67)
                && percentile(&around, 0.5) >= CLEAR_LETTER;
            result.push(is_hidden.then_some(least));
        }
    }
    result
}

/// Bubbles with the same letter, as positions in the list of all bubbles
fn same_letters(template: &Template) -> Vec<Vec<usize>> {
    let mut groups: Vec<((usize, &str), Vec<usize>)> = Vec::new();
    let mut at = 0;
    for (block, _) in template.strips() {
        for value in &block.values {
            let key = (block.values.len(), value.as_str());
            match groups.iter_mut().find(|(known, _)| *known == key) {
                Some((_, places)) => places.push(at),
                None => groups.push((key, vec![at])),
            }
            at += 1;
        }
    }
    groups.into_iter().map(|(_, places)| places).collect()
}

/// The entries around the `k`-th one that show what is usual there
fn nearby<T>(all: &[T], k: usize) -> &[T] {
    let last = all.len().saturating_sub(NEARBY_STRIPS);
    let from = k.saturating_sub(NEARBY_STRIPS / 2).min(last);
    &all[from..(from + NEARBY_STRIPS).min(all.len())]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    MultiMarked,
    Ambiguous,
    LowConfidence,
    BlankLowConf,
}

#[derive(Clone, Debug)]
pub struct BubbleReading {
    pub intensity: f32,
    pub marked: bool,
    pub confidence: f32,
}

#[derive(Clone, Debug)]
pub struct StripReading {
    pub bubbles: Vec<BubbleReading>,
    pub confidence: f32,
    pub status: Status,
}

const MARK_PERCENTILE: f32 = 0.02;
const MIN_MARK_DEPTH: f32 = 64.0;
const MARK_FRACTION: f32 = 0.35;
const EMPTY_SPREADS: f32 = 4.0;
const GLARE_MARGIN: f32 = 25.0;
/// Strips whose same letters say what an empty one looks like
const NEARBY_STRIPS: usize = 40;
/// Depth of a faint mark, at least and in units of the usual variation of empty bubbles;
/// next to a dark mark it is more likely an erased one or a shadow of the hand
const FAINT_DEPTH: f32 = 17.0;
const FAINT_SPREADS: f32 = 14.0;
/// The same in units of how dark the darker empty bubbles look
const FAINT_TAILS: f32 = 4.0;
/// A bubble this deep whose letter is less visible than the others of its strip by so much holds a
/// trace of pencil: found in 1 of 1,250 strips that were read right
const HINT_DEPTH: f32 = 10.0;
const HINT_LETTER: f32 = 0.05;
/// Strips with as many bubbles belong to a number
const DIGITS: usize = 10;
/// The same for a bubble that is only compared with its own strip
const ALONE_DEPTH: f32 = 25.0;
const ALONE_ODD: f32 = 1.4;
/// Marks under a sharp shadow count as certain from this confidence on
const SHADED_MARK: f32 = 0.6;
const SECOND_DEPTH: f32 = 22.0;
const SECOND_SPREADS: f32 = 20.0;
/// Strips around one that say how patterned empty bubbles are there
const ODD_STRIPS: usize = 12;
/// A shiny pencil mark can be as bright as paper but hides the letter: this many times the
/// usual difference in pattern is a mark, less of it with some darkness is one too
const ODD_MARK: f32 = 2.9;
const ODD_DOUBT: f32 = 2.0;
const ODD_AND_FAINT: f32 = 1.5;
/// Visibility of a letter under a mark, of the others in the strip, and usually of the same one
/// in so many strips to either side; the pattern must differ this much from the others' too
const HIDDEN_LETTER: f32 = 0.6;
const VISIBLE_LETTER: f32 = 0.85;
const CLEAR_LETTER: f32 = 0.9;
const HIDDEN_NEAR: usize = 3;
const HIDDEN_ODD: f32 = 1.3;
/// A dark bubble with less than this share of the depth of the darkest was erased
const ERASED_SHARE: f32 = 0.4;
/// The same where all are faint: an erased mark is closer to a faint one than to a dark one
const FAINT_SHARE: f32 = 0.7;
pub const LOW_CONFIDENCE: f32 = 0.25;
const CONFIDENCE_NORM: f32 = 40.0;
/// Closer than this to the limit the darkest bubble is as likely marked as not: no answer is
/// given. A lighter one that close is taken for a trace, and a person is asked
const AMBIGUOUS_MARGIN: f32 = 0.75;

fn deviation(values: &[f32], centre: f32) -> f32 {
    let distances: Vec<f32> = values.iter().map(|v| (v - centre).abs()).collect();
    1.4826 * percentile(&distances, 0.5)
}

/// Depth of the darker empty bubbles: the second deepest of a strip is seldom a mark
fn second_tail(depths: &[Vec<f32>]) -> f32 {
    let second = |strip: &Vec<f32>| {
        let mut strip = strip.clone();
        strip.sort_by(|a, b| b.total_cmp(a));
        strip.get(1).copied()
    };
    percentile(&depths.iter().filter_map(second).collect::<Vec<_>>(), 0.9)
}

fn sheet_threshold(fills: &[f32]) -> f32 {
    let empty = percentile(fills, 0.5);
    let mark = percentile(fills, MARK_PERCENTILE).min(empty - MIN_MARK_DEPTH);
    let brighter: Vec<f32> = fills.iter().copied().filter(|v| *v >= empty).collect();
    let spread = deviation(&brighter, empty);
    (empty - MARK_FRACTION * (empty - mark)).min(empty - EMPTY_SPREADS * spread)
}

/// How much darker each bubble is than it would be when empty: compared with the same
/// letter in the strips around it, since print, light and sharpness vary over the page,
/// then with its own strip.
fn depths(template: &Template, inks: &[Vec<Ink>]) -> Vec<Vec<f32>> {
    let fills: Vec<f32> = inks.iter().flatten().map(|i| i.fill).collect();
    let mut raw = vec![0.0f32; fills.len()];
    for places in same_letters(template) {
        let same: Vec<f32> = places.iter().map(|&at| fills[at]).collect();
        for (k, &at) in places.iter().enumerate() {
            // marks are the dark side: the brighter three quarters are the empty bubbles
            raw[at] = percentile(nearby(&same, k), 0.625) - fills[at];
        }
    }
    let mut rest = raw.as_slice();
    inks.iter()
        .map(|strip| {
            let (own, after) = rest.split_at(strip.len());
            rest = after;
            let middle = percentile(own, 0.5);
            own.iter().map(|d| d - middle).collect()
        })
        .collect()
}

fn classify(
    template: &Template,
    fit: &GridFit,
    inks: &[Vec<Ink>],
    shades: &[[f32; 3]],
) -> Vec<StripReading> {
    let fills: Vec<f32> = inks.iter().flatten().map(|i| i.fill).collect();
    let threshold = sheet_threshold(&fills);
    let empty = percentile(&fills, 0.5);
    let depths = depths(template, inks);
    let pooled: Vec<f32> = depths.iter().flatten().copied().collect();
    let spread = deviation(&pooled, percentile(&pooled, 0.5));
    // Where empty bubbles vary much but none is dark, marks count from a lower level on. Those that
    // would not have been certain without that are reported.
    let firm_level = FAINT_DEPTH.max(FAINT_SPREADS * spread);
    let certain = firm_level * (1.0 + LOW_CONFIDENCE * CONFIDENCE_NORM / FAINT_DEPTH);
    let faint_level = firm_level.min(FAINT_DEPTH.max(FAINT_TAILS * second_tail(&depths)));
    let second_level = SECOND_DEPTH.max(SECOND_SPREADS * spread);
    // where empty bubbles vary more, the same distance from the limit says less
    let norm = CONFIDENCE_NORM * (faint_level / FAINT_DEPTH);
    let weak = fit.is_weak();
    let slipped = slipped(template, fit);
    let oddities = oddities(template, inks);
    let hidden = hidden(template, inks);
    let blocks = template
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(k, b)| (0..b.strips.len()).map(move |strip| (k, strip)));
    let mut shades = shades;
    inks.iter()
        .zip(&depths)
        .zip(blocks)
        .zip(oddities)
        .zip(hidden)
        .map(
            |((((inks, depths), (block, strip)), (odd, oddity)), hidden)| {
                let (shades_here, after) = shades.split_at(inks.len());
                shades = after;
                let any_dark = inks.iter().any(|i| i.fill < threshold);
                let deepest = depths.iter().copied().fold(0.0, f32::max);
                let mut doubt = weak || slipped[block] || fit.is_loose(block);
                let shiny = deepest < faint_level
                    && (oddity >= ODD_MARK
                        || oddity / ODD_MARK + depths[odd] / faint_level >= ODD_AND_FAINT);
                let hidden = hidden.filter(|_| deepest < faint_level);
                let odd = hidden.unwrap_or(odd);
                let shiny = shiny || hidden.is_some();
                doubt |= !any_dark
                    && faint_level < firm_level
                    && (faint_level..certain).contains(&deepest);
                doubt |= shiny || (!any_dark && oddity >= ODD_DOUBT);
                let bubbles: Vec<BubbleReading> = inks
                    .iter()
                    .zip(depths)
                    .enumerate()
                    .map(|(k, (ink, &depth))| {
                        // depth from which on this bubble counts as marked
                        let limit = if any_dark {
                            (depth + ink.fill - threshold)
                                .max(ERASED_SHARE * deepest)
                                .min(second_level)
                        } else if depth < deepest {
                            faint_level.max(FAINT_SHARE * deepest)
                        } else {
                            faint_level
                        };
                        BubbleReading {
                            intensity: ink.fill,
                            // the edge of a shadow changes the pattern as well
                            marked: depth >= limit
                                || (shiny && k == odd && !on_edge(shades_here[k])),
                            confidence: ((depth - limit).abs()
                                / if any_dark { CONFIDENCE_NORM } else { norm })
                            .min(1.0),
                        }
                    })
                    .collect();
                doubt |= !any_dark && inks.iter().any(|i| i.fill > empty + GLARE_MARGIN);
                let marked = bubbles.iter().filter(|b| b.marked).count();
                // a trace as dark as a faint mark was passed over: somebody should look
                doubt |= depths
                    .iter()
                    .zip(&bubbles)
                    .any(|(&depth, bubble)| depth >= FAINT_DEPTH && !bubble.marked);
                doubt |= inks.len() < DIGITS && is_hinted(inks, depths, shades_here, &bubbles);
                // a strip is surely empty only if all its letters can be seen: a mark that shines
                // or light on the paper may hide one
                doubt |= marked == 0 && inks.iter().any(|i| i.letter < HIDDEN_LETTER);
                let mut confidence = bubbles.iter().map(|b| b.confidence).fold(1.0, f32::min);
                if doubt {
                    confidence = confidence.min(LOW_CONFIDENCE);
                }
                let near_limit = depths.iter().zip(&bubbles).any(|(&depth, bubble)| {
                    depth == deepest && bubble.confidence <= AMBIGUOUS_MARGIN / CONFIDENCE_NORM
                });
                let undecided = fit.is_off(block)
                    || fit.is_misruled(block, strip)
                    || !any_dark && oddity < ODD_DOUBT && near_limit;
                let status = if undecided {
                    Status::Ambiguous
                } else if marked > 1 {
                    Status::MultiMarked
                } else if doubt || confidence < LOW_CONFIDENCE {
                    if marked == 0 {
                        Status::BlankLowConf
                    } else {
                        Status::LowConfidence
                    }
                } else {
                    Status::Ok
                };
                StripReading {
                    bubbles,
                    confidence,
                    status,
                }
            },
        )
        .collect()
}

/// Whether something beside the marks of a question may be one as well, or a mark none. Numbers have
/// ten letters, so that one of them often looks odd, and a second mark in them was never missed.
fn is_hinted(inks: &[Ink], depths: &[f32], shades: &[[f32; 3]], bubbles: &[BubbleReading]) -> bool {
    (0..inks.len()).any(|k| {
        let (ink, bubble) = (&inks[k], &bubbles[k]);
        // where a crease runs over the strip its shadow can look like a pale mark and a pale mark
        // like its shadow, but only a mark hides the letter
        let is_shaded = shades[k] != NO_SHADE;
        if bubble.marked {
            return is_shaded && bubble.confidence < SHADED_MARK;
        }
        let others = |pick: fn(&Ink) -> f32| {
            let rest = (0..inks.len()).filter(|&o| o != k && !bubbles[o].marked);
            let values: Vec<f32> = rest.map(|o| pick(&inks[o])).collect();
            // nothing is odd without others, and no comparison with NaN is true
            if values.is_empty() {
                f32::NAN
            } else {
                percentile(&values, 0.5)
            }
        };
        // a trace that dims its letter: print and light alone do not do that
        let is_trace = depths[k] >= HINT_DEPTH && ink.letter < others(|i| i.letter) - HINT_LETTER;
        // darker than its own strip and patterned differently, though the same letter is dark
        // around it as well: light washes out one side of the strips there
        let is_alone = others(|i| i.fill) - ink.fill >= ALONE_DEPTH
            && ink.unlike >= ALONE_ODD * others(|i| i.unlike);
        is_trace || is_alone || is_shaded && ink.letter < HIDDEN_LETTER
    })
}

/// Blocks whose strips moved apart by more than half a strip pitch: some may sit on the
/// neighbouring row, where every answer is the next question's and looks perfectly clean
fn slipped(template: &Template, fit: &GridFit) -> Vec<bool> {
    let mut start = 0;
    template
        .blocks
        .iter()
        .map(|block| {
            let moves = &fit.strips[start..start + block.strips.len()];
            start += block.strips.len();
            if block.strips.len() < 2 {
                return false;
            }
            let pitch = block.strips[1].centres[0].distance(block.strips[0].centres[0]);
            let range = |pick: fn(&Point) -> f32| {
                let values = moves.iter().map(|m| pick(&m.offset));
                values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
            };
            range(|p| p.x).max(range(|p| p.y)) > pitch / 2.0
        })
        .collect()
}
