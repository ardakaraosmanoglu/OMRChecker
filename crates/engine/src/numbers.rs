//! Checks the rows of a block by the question numbers printed beside them. Nothing is read: the
//! numbers of two questions ten rows apart end in the same digit, so their pictures look alike,
//! and those of neighbours do not. Circles cannot tell this, every row has the same ones.

use std::ops::Range;

use omr_imaging::{Point, Pyramid, percentile};

use crate::grid::{Placement, StripFit};
use crate::template::Block;

/// Where the numbers are, left of the first bubble, in steps from one bubble to the next
const LEFT: f32 = 1.42;
const RIGHT: f32 = 0.42;
/// Height of a picture in row pitches
const HEIGHT: f32 = 0.72;
const WIDE: usize = 24;
const HIGH: usize = 14;
/// Pictures are moved this many pixels against each other
const PLAY: usize = 2;
/// Rows after which the last digit comes again
const PERIOD: i32 = 10;
/// Likeness of the letters compared with the numbers, and of either on its own
const MORE_ALIKE: f32 = 0.06;
const LESS_ALIKE: f32 = 0.02;
const NO_NUMBERS: f32 = 0.3;
const LETTERS: f32 = 0.6;
/// Variance of a picture with a number on it; sensor noise alone has less
const LEAST_CONTRAST: f64 = 16.0;
/// Blocks this long have enough numbers to compare; the work grows with the fourth power
const ROWS: Range<usize> = 20..101;
/// Fewer pairs of rows than this prove nothing
const LEAST_PAIRS: i32 = 6;

pub type Alike = Vec<Vec<f32>>;

/// How alike the numbers of every two rows of a block look, 1 for the same picture; or what is
/// printed `columns` bubbles further to the right
pub fn alike(
    photo: &Pyramid,
    placement: &Placement,
    block: &Block,
    fits: &[StripFit],
    columns: f32,
) -> Option<Alike> {
    let strips = &block.strips;
    let count = block.values.len();
    if !ROWS.contains(&strips.len()) || count < 3 {
        return None;
    }
    let along = strips[0].centres[1] - strips[0].centres[0];
    let down = strips[1].centres[0] - strips[0].centres[0];
    if along.x <= along.y.abs() {
        return None;
    }
    let first = strips[0].centres[0];
    let step = placement
        .to_photo(first)
        .distance(placement.to_photo(first + along * ((LEFT - RIGHT) / WIDE as f32)));
    let level = photo.level(step);
    let pictures: Vec<Vec<f32>> = strips
        .iter()
        .zip(fits)
        .map(|(strip, fit)| {
            let origin = strip.centres[0] + fit.at(0, count) + along * columns;
            let mut picture = Vec::with_capacity(WIDE * HIGH);
            for y in 0..HIGH {
                for x in 0..WIDE {
                    let u = -LEFT + (LEFT - RIGHT) * (x as f32 + 0.5) / WIDE as f32;
                    let v = HEIGHT * ((y as f32 + 0.5) / HIGH as f32 - 0.5);
                    let p = origin + Point::new(along.x * u, along.y * u) + down * v;
                    picture.push(level.sample(placement.to_photo(p)));
                }
            }
            picture
        })
        .collect();
    let n = pictures.len();
    let mut all = vec![vec![1.0; n]; n];
    for a in 0..n {
        for b in 0..a {
            let value = best_match(&pictures[a], &pictures[b]);
            (all[a][b], all[b][a]) = (value, value);
        }
    }
    Some(all)
}

/// Correlation of the inner part of `a` with `b`, the best over small shifts; NaN where one of them
/// shows nothing but paper
fn best_match(a: &[f32], b: &[f32]) -> f32 {
    let mut best = f32::NAN;
    let count = ((WIDE - 2 * PLAY) * (HIGH - 2 * PLAY)) as f64;
    for dy in 0..=2 * PLAY {
        for dx in 0..=2 * PLAY {
            let (mut sa, mut sb, mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for y in 0..HIGH - 2 * PLAY {
                let from = (y + PLAY) * WIDE + PLAY;
                let other = (y + dy) * WIDE + dx;
                let row = &a[from..from + WIDE - 2 * PLAY];
                for (p, q) in row.iter().zip(&b[other..other + WIDE - 2 * PLAY]) {
                    let (p, q) = (f64::from(*p), f64::from(*q));
                    sa += p;
                    sb += q;
                    aa += p * p;
                    bb += q * q;
                    ab += p * q;
                }
            }
            let (va, vb) = (
                aa / count - (sa / count).powi(2),
                bb / count - (sb / count).powi(2),
            );
            if va.min(vb) >= LEAST_CONTRAST {
                let match_here = (ab / count - sa * sb / count / count) / (va * vb).sqrt();
                // also replaces the NaN
                best = best.max(match_here as f32);
            }
        }
    }
    best
}

/// How alike the pictures of rows with different numbers are, the given share of all pairs being
/// less alike
fn likeness(alike: &Alike, share: f32) -> f32 {
    let pairs = (0..alike.len()).flat_map(|a| (0..a).map(move |b| (a, b)));
    let others = pairs.filter(|(a, b)| !(a - b).is_multiple_of(PERIOD as usize));
    let values = others.map(|(a, b)| alike[a][b]).filter(|v| !v.is_nan());
    let values: Vec<f32> = values.collect();
    if values.is_empty() {
        return 0.0;
    }
    percentile(&values, share)
}

/// Whether a block lies a letter off: its first letters are then not more alike than what is where
/// the numbers should be, or there is nothing. A marked letter is like no other, so only the best
/// tenth of the letters counts. None of 1,276 blocks of labelled sheets looks like that.
pub fn is_beside(numbers: &Alike, letters: &Alike) -> bool {
    let [middle, best] = [0.5, 0.9].map(|share| likeness(numbers, share));
    let letters = likeness(letters, 0.9);
    letters - middle < MORE_ALIKE
        || best - letters > LESS_ALIKE
        || best < NO_NUMBERS && letters > LETTERS
}

/// How much better the numbers fit when the rows in `part` really are `by` rows further on than
/// they seem to be: positive when they are, negative when they are in place. None when there are
/// too few rows to tell. More pairs of rows count for more.
pub fn gain(alike: &Alike, part: Range<usize>, by: i32) -> Option<f32> {
    let (mut moved, mut still) = ((0.0, 0), (0.0, 0));
    for k in part.clone() {
        for (other, value) in alike[k].iter().enumerate() {
            if part.contains(&other) || value.is_nan() {
                continue;
            }
            let apart = other as i32 - k as i32;
            let sum = match (apart.rem_euclid(PERIOD), (apart - by).rem_euclid(PERIOD)) {
                (0, _) => &mut still,
                (_, 0) if apart != by => &mut moved,
                _ => continue,
            };
            *sum = (sum.0 + value, sum.1 + 1);
        }
    }
    let least = moved.1.min(still.1);
    let mean = |(sum, count): (f32, i32)| sum / count as f32;
    (least >= LEAST_PAIRS).then(|| (mean(moved) - mean(still)) * (least as f32).sqrt())
}

/// The largest gain of any run of rows, those in `without` left out
pub fn slip(alike: &Alike, without: &Range<usize>) -> f32 {
    let kept: Vec<usize> = (0..alike.len()).filter(|k| !without.contains(k)).collect();
    // rows left out still count for how far the others are apart
    let mut seen = alike.clone();
    for (k, row) in seen.iter_mut().enumerate() {
        for (other, value) in row.iter_mut().enumerate() {
            if without.contains(&k) || without.contains(&other) {
                *value = f32::NAN;
            }
        }
    }
    let runs = (0..kept.len()).flat_map(|a| (a + 1..kept.len()).map(move |b| (a, b)));
    let gains = runs.flat_map(|(a, b)| {
        let part = kept[a]..kept[b] + 1;
        [-1, 1].map(|by| gain(&seen, part.clone(), by))
    });
    gains.flatten().fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_paper_is_like_nothing() {
        let paper = |level: f32| vec![level; WIDE * HIGH];
        assert!(best_match(&paper(235.0), &paper(234.9)).is_nan());
        let mut number = paper(235.0);
        (0..HIGH).for_each(|y| number[y * WIDE + 9] = 60.0);
        assert!(best_match(&number, &paper(235.0)).is_nan());
        assert!((best_match(&number, &number) - 1.0).abs() < 1e-3);
    }
}
