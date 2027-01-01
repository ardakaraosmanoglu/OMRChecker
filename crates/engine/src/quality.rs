//! How good a photo is to read from, to tell whoever took it to take another one.

use omr_imaging::{Homography, Point, Pyramid, percentile};
use serde::Serialize;

use crate::grid::GridFit;
use crate::template::Template;

/// What makes a photo hard to read
#[derive(Clone, Copy, Debug, Default)]
pub struct Quality {
    /// Width of the edges of the printed outlines, in bubble radii, in the most blurred direction
    pub blur: f32,
    /// How far the page is from lying flat, in bubble radii
    pub curl: f32,
    /// Share of the bubbles whose print is washed out by light
    pub glare: f32,
}

/// Something to put right before the sheet is photographed again
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Warning {
    Blur,
    Curl,
    Glare,
}

/// From these values on people see the fault too, and many more answers need a second look. Chosen
/// with 700 photos of students, of which 4%, 4% and 1% reach them.
const BLURRED: f32 = 0.33;
const CURLED: f32 = 1.2;
const GLARING: f32 = 0.01;

impl Quality {
    pub fn warnings(&self) -> Vec<Warning> {
        [
            (Warning::Blur, self.blur >= BLURRED),
            (Warning::Curl, self.curl >= CURLED),
            (Warning::Glare, self.glare >= GLARING),
        ]
        .into_iter()
        .filter_map(|(warning, due)| due.then_some(warning))
        .collect()
    }
}

const SPOKES: usize = 16;
const AXES: usize = SPOKES / 2;
/// Along a spoke, from inside the outline to outside, in bubble radii
const FROM: f32 = 0.6;
const STEP: f32 = 0.05;
const STEPS: usize = 17;
/// Of brightness of the paper: less contrast than this shows no outline to measure
const MIN_CONTRAST: f32 = 0.08;
/// Of the usual contrast of an outline: less is washed out
const WASHED: f32 = 0.5;
/// Glare is this much brighter than most of the paper, or as bright as a photo can show
const BRIGHT: f32 = 1.1;
const WHITE: f32 = 250.0;

pub fn quality(photo: &Pyramid, template: &Template, fit: &GridFit) -> Quality {
    let (mut printed, mut seen) = (Vec::new(), Vec::new());
    let mut widths: [Vec<f32>; AXES] = Default::default();
    let mut outlines = Vec::new();
    let level = photo.level(1.0);
    for ((block, strip), own) in template.strips().zip(&fit.strips) {
        let (rx, ry) = (block.bubble.0 / 2.0, block.bubble.1 / 2.0);
        for (k, &centre) in strip.centres.iter().enumerate() {
            let page = centre + own.at(k, strip.centres.len());
            let at = fit.placement.to_photo(page);
            let right = fit.placement.to_photo(page + Point::new(rx, 0.0)) - at;
            let down = fit.placement.to_photo(page + Point::new(0.0, ry)) - at;
            printed.push(centre);
            seen.push(at);
            let mut contrast = 0.0;
            let mut light = 0.0f32;
            for spoke in 0..SPOKES {
                let turn = spoke as f32 / SPOKES as f32 * std::f32::consts::TAU;
                let (sin, cos) = turn.sin_cos();
                let line: [f32; STEPS] = std::array::from_fn(|k| {
                    let r = FROM + k as f32 * STEP;
                    level.sample(at + right * (cos * r) + down * (sin * r))
                });
                let bright = line.iter().copied().fold(0.0, f32::max).max(1.0);
                let range = bright - line.iter().copied().fold(255.0, f32::min);
                contrast += range / bright / SPOKES as f32;
                light = light.max(bright);
                let steepest = line
                    .windows(2)
                    .map(|w| (w[1] - w[0]).abs())
                    .fold(1e-3, f32::max);
                if range > MIN_CONTRAST * bright {
                    widths[spoke % AXES].push(STEP * range / steepest);
                }
            }
            outlines.push((contrast, light));
        }
    }
    let share = |f: &dyn Fn(&(f32, f32)) -> bool| {
        outlines.iter().filter(|o| f(o)).count() as f32 / outlines.len().max(1) as f32
    };
    let contrasts: Vec<f32> = outlines.iter().map(|o| o.0).collect();
    let lights: Vec<f32> = outlines.iter().map(|o| o.1).collect();
    let (usual, light) = (percentile(&contrasts, 0.5), percentile(&lights, 0.5));
    Quality {
        blur: widths
            .iter()
            .map(|w| percentile(w, 0.5))
            .fold(0.0, f32::max),
        curl: curl(&printed, &seen).unwrap_or(0.0) / radius(template),
        glare: share(&|o| o.0 < WASHED * usual && o.1 > (BRIGHT * light).min(WHITE)),
    }
}

fn radius(template: &Template) -> f32 {
    let sizes: Vec<f32> = template.strips().map(|(b, _)| b.bubble.0 / 2.0).collect();
    percentile(&sizes, 0.5).max(1.0)
}

/// Distance of the bubbles from where they would be on a flat page, in page units: all but the
/// worst twentieth stay below it
fn curl(printed: &[Point], seen: &[Point]) -> Option<f32> {
    let back = Homography::fit(seen, printed)?;
    let off: Vec<f32> = printed
        .iter()
        .zip(seen)
        .map(|(p, &q)| back.apply(q).distance(*p))
        .collect();
    Some(percentile(&off, 0.95))
}
