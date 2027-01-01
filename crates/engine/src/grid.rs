//! Puts the template grid on the printed bubbles.
//!
//! Markers and frames are a few points and often slightly off; the printed bubbles are
//! hundreds. A rough position is refined in three steps: a homography through where most
//! strips are found, a smooth bend for curved paper, and a small own shift per strip.

use omr_imaging::{
    Gray, GrayF, Homography, Point, Pyramid, box_mean, closing, convolve, fit_linear,
    homography_ransac, solve,
};

use crate::numbers;
use crate::template::{Block, Strip, Template};

/// Bubble radius, in pixels, at which strips are aligned
const WORK_RADIUS: f32 = 5.5;
/// Reach of the first search in units of the strip pitch: more than one, since a rough
/// position can be a whole row off. Later searches stay below half a pitch, so a strip
/// can never land on its neighbour.
const COARSE_REACH: f32 = 1.2;
const FINE_REACH: f32 = 0.4;
/// Reach and least mean score when circles are only a help
const NEAR_REACH: f32 = 0.5;
const NEAR_SCORE: f32 = 0.02;
const MAX_REACH: i32 = 20;
/// Neighbouring strips move together: at most this many pixels apart per strip (a sharp
/// fold), and every such step costs, so that a strip does not wander off to its neighbour
const STRIP_STEP: i32 = 2;
const FOLD_REACH: i32 = 7;
const STEP_COST: f32 = 0.004;
/// Fewer circles than this under the grid after the first step: not a sheet's position
const HOPELESS_SCORE: f32 = 0.015;
/// A fit whose strips lie this still and whose block ends match needs no second try
const CALM_MOVE: f32 = 1.0;
const CALM_EDGE: f32 = 0.4;
/// Turns of a strip that are tried, as movement of its ends in pixels: next to a fold the
/// rows are not parallel to the rest of the page
const TILTS: [f32; 7] = [0.0, -2.5, 2.5, -5.0, 5.0, -8.0, 8.0];
const TILT_COST: f32 = 0.005;
/// Preference for the expected position when the evidence is flat
const OFFSET_COST: f32 = 0.001;
/// Stiffness of the bend per round: first the page as a whole, then single folds
/// and the reach of the search before it
const BEND_ROUNDS: [(f64, f32); 6] = [
    (30.0, 0.7),
    (10.0, 0.55),
    (3.0, 0.4),
    (1.0, 0.4),
    (0.1, 0.4),
    (0.03, 0.4),
];
/// Say of a marker's corner, compared with a bubble; stiffness of the bend through the markers
/// alone, and the round to go on with from there
const ANCHOR_WEIGHT: f64 = 30.0;
const ANCHOR_STIFFNESS: f64 = 3e-4;
const ANCHOR_ROUND: usize = 3;
/// Further rounds for a grid that still moves, as long as each finds more circles
const MORE_ROUNDS: usize = 4;
/// Steps from a position that is right in part, and the share of the strips they rely on
const GROW_STEPS: usize = 5;
const GROW_SHARE: f32 = 0.4;
/// Wrong positions never find as many circles
const GROWN: f32 = 0.06;
/// Cells of the bend's control grid across and down the page
const BEND_CELLS: (usize, usize) = (6, 12);
const BEND_ACROSS: usize = BEND_CELLS.0 + 3;
const BEND_POINTS: usize = BEND_ACROSS * (BEND_CELLS.1 + 3);

/// Where the page lies in the photo: a plane seen in perspective, plus a smooth bend
/// (a cubic B-spline surface for each direction)
#[derive(Clone, Debug)]
pub struct Placement {
    pub plane: Homography,
    bend: Option<Box<[Point; BEND_POINTS]>>,
    size: (f32, f32),
    /// Whether the bend has to go through the markers: not where a corner is folded over
    anchored: bool,
}

/// The control points that shape the bend at a position, with their weights
fn bend_weights(p: Point, size: (f32, f32)) -> [(usize, f32); 16] {
    let split = |v: f32, cells: usize| {
        let v = v.clamp(0.0, 0.9999) * cells as f32;
        let t = v.fract();
        let (t2, t3) = (t * t, t * t * t);
        let weights = [
            (1.0 - 3.0 * t + 3.0 * t2 - t3) / 6.0,
            (4.0 - 6.0 * t2 + 3.0 * t3) / 6.0,
            (1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3) / 6.0,
            t3 / 6.0,
        ];
        (v as usize, weights)
    };
    let (column, wx) = split(p.x / size.0, BEND_CELLS.0);
    let (row, wy) = split(p.y / size.1, BEND_CELLS.1);
    std::array::from_fn(|k| {
        let (i, j) = (k % 4, k / 4);
        ((row + j) * BEND_ACROSS + column + i, wx[i] * wy[j])
    })
}

impl Placement {
    pub fn new(plane: Homography, size: (f32, f32)) -> Self {
        Self {
            plane,
            bend: None,
            size,
            anchored: false,
        }
    }

    fn unbent(&self) -> Self {
        Self {
            bend: None,
            ..self.clone()
        }
    }

    fn bend_at(&self, p: Point) -> Point {
        let Some(bend) = &self.bend else {
            return Point::default();
        };
        bend_weights(p, self.size)
            .iter()
            .fold(Point::default(), |sum, &(k, w)| sum + bend[k] * w)
    }

    /// Photo position of a page position
    pub fn to_photo(&self, p: Point) -> Point {
        self.plane.apply(p + self.bend_at(p))
    }

    /// The page straightened out, at `scale` pixels per page unit
    pub fn straighten(&self, photo: &Pyramid, scale: f32) -> Gray {
        let (w, h) = (
            (self.size.0 * scale).round().max(1.0) as usize,
            (self.size.1 * scale).round().max(1.0) as usize,
        );
        let centre = Point::new(self.size.0 / 2.0, self.size.1 / 2.0);
        let step = self
            .to_photo(centre)
            .distance(self.to_photo(centre + Point::new(1.0 / scale, 0.0)));
        let level = photo.level(step);
        // The map is smooth: exact on every 8th column, straight lines in between.
        const STRIDE: usize = 8;
        let mut out = Gray::filled(w, h, 0);
        for (y, row) in out.data.chunks_exact_mut(w).enumerate() {
            let at = |x: usize| {
                self.to_photo(Point::new(
                    (x as f32 + 0.5) / scale - 0.5,
                    (y as f32 + 0.5) / scale - 0.5,
                ))
            };
            let mut left = at(0);
            for (k, part) in row.chunks_mut(STRIDE).enumerate() {
                let right = at((k + 1) * STRIDE);
                let delta = (right - left) * (1.0 / STRIDE as f32);
                let mut p = left;
                for value in part {
                    *value = level.sample(p) as u8;
                    p = p + delta;
                }
                left = right;
            }
        }
        out
    }
}

/// A straightened page with the light divided out
pub struct Flat {
    pub scale: f32,
    /// Brightness of blank paper everywhere on the page
    pub paper: GrayF,
    /// Image divided by paper: 1 is blank, 0 is black
    pub values: GrayF,
}

pub fn flatten(page: &Gray, radius: f32, scale: f32) -> Flat {
    let r = (2.0 * radius).round() as usize;
    let closed = closing(page, r);
    let paper = box_mean(
        &GrayF {
            width: page.width,
            height: page.height,
            data: closed.data.iter().map(|&v| v as f32).collect(),
        },
        r / 2,
    );
    let values = GrayF {
        width: page.width,
        height: page.height,
        data: page
            .data
            .iter()
            .zip(&paper.data)
            .map(|(&v, p)| (v as f32 / p.max(1.0)).min(1.2))
            .collect(),
    };
    Flat {
        scale,
        paper,
        values,
    }
}

/// Paper just outside a circle minus the circle's outline: high for an empty bubble and
/// for a filled one, near zero on plain paper and on ruled lines
fn ring_kernel(radius: f32, unit: f32) -> GrayF {
    let half = (radius + 3.5 * unit * 2.0).ceil() as usize;
    let size = 2 * half + 1;
    let soft = |d: f32, from: f32, to: f32| {
        ((d - from + 0.5).clamp(0.0, 1.0)) * ((to - d + 0.5).clamp(0.0, 1.0))
    };
    let distance = |x: usize, y: usize| (x as f32 - half as f32).hypot(y as f32 - half as f32);
    let outline = GrayF::from_fn(size, size, |x, y| {
        soft(distance(x, y), radius - 2.5 * unit, radius + 1.5 * unit)
    });
    let outside = GrayF::from_fn(size, size, |x, y| {
        soft(distance(x, y), radius + 3.0 * unit, radius + 6.0 * unit)
    });
    let (a, b): (f32, f32) = (outside.data.iter().sum(), outline.data.iter().sum());
    GrayF {
        width: size,
        height: size,
        data: outside
            .data
            .iter()
            .zip(&outline.data)
            .map(|(p, q)| p / a - q / b)
            .collect(),
    }
}

/// How much every spot looks like the middle of a printed circle, for each size of bubble
#[derive(Default)]
struct Responses(Vec<(f32, GrayF)>);

impl Responses {
    fn of(&mut self, flat: &Flat, block: &Block) -> &GrayF {
        let radius = block.radius();
        let known = self.0.iter().position(|(r, _)| *r == radius);
        let at = known.unwrap_or_else(|| {
            let kernel = ring_kernel(radius * flat.scale, flat.scale);
            self.0.push((radius, convolve(&flat.values, &kernel)));
            self.0.len() - 1
        });
        &self.0[at].1
    }
}

/// How far each strip is from where the template puts it
#[derive(Clone, Debug)]
pub struct StripFit {
    /// Movement of the middle
    pub offset: Point,
    /// Further movement of the last bubble; the first one moves the other way
    pub tilt: Point,
    pub score: f32,
}

impl StripFit {
    /// Movement of bubble `k` of `count`
    pub fn at(&self, k: usize, count: usize) -> Point {
        self.offset + self.tilt * lever(k, count)
    }
}

/// Place of bubble `k` along its strip: -1 for the first, 1 for the last
fn lever(k: usize, count: usize) -> f32 {
    if count < 2 {
        0.0
    } else {
        2.0 * k as f32 / (count - 1) as f32 - 1.0
    }
}

/// The template grid laid over a photo
pub struct GridFit {
    pub placement: Placement,
    /// One entry per strip, blocks in template order
    pub strips: Vec<StripFit>,
    /// Mean circle response under the grid
    pub score: f32,
    /// Mean distance the strips still move, in page units
    pub moved: f32,
    /// Circles under the first or last strip of a block less those left out beyond the other
    /// end, relative to the block: negative when the grid sits one row off
    pub edge: f32,
    /// Set when the grid sits a column off: 0 when it is too far on, 1 when not far enough
    column_off: Option<usize>,
    /// The same evidence for every block, from -1 to 1
    columns: Vec<[f32; 2]>,
    /// The same for every block
    pub ends: Vec<f32>,
    /// Strips of every block that sit a row off, seen from the lines ruled between the strips,
    /// with the rows they are too far on
    misruled: Vec<Vec<(std::ops::Range<usize>, i32)>>,
    /// Blocks whose rows, followed one by one, lead away from the strips
    astray: Vec<bool>,
    /// Strips with a place for a bubble where none is printed, here and in the strips around
    pub hollow: Vec<Vec<bool>>,
    /// Strips of every block
    sizes: Vec<usize>,
    pub flat: Flat,
}

/// Strips between the two sides of a slip, its least size in rows, the round from which the
/// bend is fitted again, and what it must gain, in strips that sit on circles
const SLIP_SPAN: usize = 4;
const SLIP_JUMP: f32 = 0.25;
const SLIP_ENDS: f32 = 0.3;
const SLIP_ROUND: usize = 2;
const SLIP_GAIN: f32 = 1.0;
const SLIP_END: f32 = 10.0;
const MAX_SLIPS: usize = 6;
const MOVE_COST: f32 = 0.004;
/// Share of the circles of the best block of the same kind; 0.4% of the real ones have fewer
const FAINT_BLOCK: f32 = 0.45;
/// A block moves a whole row back when that gains this share of a usual strip's circles
const OFF_MARGIN: f32 = 0.4;
/// A sheet is a column off when the pictures beyond one side of the columns look this much more
/// like a bubble than those under the other side do
const COLUMN_MARGIN: f32 = 0.2;
const COLUMN_ROWS: usize = 2;
/// Strips between two places from which the rows of a block are followed one by one, how far the
/// next row may be from where the last two let expect it, along and across the block, in row
/// pitches, and how much of the last change of the pitch goes on
const TRACE_SEEDS: usize = 4;
/// Fewer rows say too little
const TRACE_LEAST: usize = 10;
const TRACE_REACH: (f32, f32) = (0.4, 0.25);
const TRACE_KEEP: f32 = 0.5;
/// The bend must follow what they show closely from the first round on
const TRACE_ROUND: usize = 4;
/// A strip with less than this share of the circles of the others hangs over the end of its block:
/// of 1,268 blocks of labelled sheets the weakest end has 0.33, one beyond the last row about 0.2
const HANGING: f32 = 0.3;
/// Printed numbers that say that rows are not where they seem to be: at most 0.21 in drawn and
/// 0.31 in photographed sheets that were read right, 0.3 to 0.75 behind a fold that hides a row
const NUMBERS_DIFFER: f32 = 0.33;
/// The same for all blocks together: below -0.02 in 320 photos that were read right, above 0.1
/// with a hidden row
const FOLDED: f32 = 0.05;
/// Strips to either side of such a fold that are withheld: the numbers do not show its row exactly
const FOLD_DOUBT: usize = 3;
/// The fold lies where the numbers fit at least this share as well as at the best row
const FOLD_LIKELY: f32 = 0.85;
/// Rows by which a fold may lie higher in one block than in another
const FOLD_SLANT: usize = 2;
/// Strips to either side that show whether a bubble is hidden there or only badly printed
const HOLLOW_NEAR: usize = 6;
/// How far from its place, in radii, a circle may be printed
const HOLLOW_PLAY: f32 = 0.5;
/// Less than these shares of the usual circle mean that none is there. Found in fewer than 1 of 1,000
/// strips of labelled sheets that were read right, and in nearly all that a drawn fold down the page
/// put on the next letters or digits
const HOLLOW_LETTER: f32 = 0.5;
const HOLLOW_DIGIT: f32 = 0.4;
/// The same for a whole strip of digits: at least 0.51 in all of these
const HOLLOW_STRIP: f32 = 0.5;
/// Pixels of such a picture and its extent in bubbles
const PATCH: usize = 13;
const PATCH_REACH: f32 = 1.3;
/// Most strips between two ruled lines, places between two strips where a line is looked for, and
/// how much darker than plain paper it is
const MAX_RULE_PERIOD: usize = 10;
const RULE_STEPS: usize = 12;
const RULE_CONTRAST: f32 = 0.05;
/// Fewer lines than this in a block say nothing
const MIN_RULES: usize = 4;
/// Share of the gaps between lines that must be as long as usual, give or take a strip
const REGULAR_RULES: f32 = 0.75;
/// Least edge per page unit of movement: strips that lie still need little more proof
const EDGE_PER_MOVE: f32 = 0.15;
const MIN_RANK: f32 = 0.025;
const FAINT_RANK: f32 = 0.015;
const FAINT_MOVE: f32 = 2.0;
/// So many circles that only a grid a whole row off is still a worry
const CLEAR_RANK: f32 = 0.08;
const WEAK_RANK: f32 = 0.045;
/// The grid comes to rest on a flat sheet. On a crumpled one it may not, but then it finds
/// many circles all the same, which ruled paper does not have.
const MAX_MOVE: f32 = 3.0;
const MIN_RANK_PER_MOVE: f32 = 0.02;
/// Moving slipped parts back never doubles the circles found
const RESTLESS: f32 = 0.5;
/// and only where the strips move further than on any sheet that was found that way
const RESTLESS_MOVE: f32 = 4.0;
/// With less than this every answer needs a second look
const WEAK_RANK_PER_MOVE: f32 = 0.045;
/// Share of the strips that may lie in blocks that do not fit, such as one of four columns
/// of questions: their answers are withheld, the others are good
const SPARE_SHARE: f32 = 0.25;

impl GridFit {
    /// Enough circles for the grid to be near the printed one
    pub fn is_near(&self) -> bool {
        self.rank() >= MIN_RANK
    }

    /// Whether the printed grid was found, and not a row off
    pub fn is_sure(&self) -> bool {
        let proof = if self.rank() >= CLEAR_RANK {
            0.0
        } else {
            EDGE_PER_MOVE * self.moved
        };
        let at_rest = self.moved <= MAX_MOVE || self.rank() >= MIN_RANK_PER_MOVE * self.moved;
        self.is_near() && at_rest && self.edge >= proof
    }

    /// Whether the strips move so much for the circles they find that moving some of them back
    /// cannot make the fit a sure one: pictures without a sheet, which would take minutes
    fn is_restless(&self) -> bool {
        self.moved > RESTLESS_MOVE && self.rank() < RESTLESS * MIN_RANK_PER_MOVE * self.moved
    }

    /// Few circles, but in their places: enough when the sheet was located by other means
    pub fn fits_faintly(&self) -> bool {
        self.rank() >= FAINT_RANK
            && self.moved <= FAINT_MOVE
            && self.edge >= EDGE_PER_MOVE * self.moved
    }

    /// Whether the ruled lines say that a strip of a block sits a row off
    pub fn is_misruled(&self, block: usize, strip: usize) -> bool {
        self.misruled[block]
            .iter()
            .any(|(part, _)| part.contains(&strip))
    }

    /// How many strips do
    fn misruled_strips(&self) -> usize {
        self.misruled.iter().flatten().map(|(p, _)| p.len()).sum()
    }

    /// Whether a block seems to sit a row off
    pub fn is_off(&self, block: usize) -> bool {
        self.ends[block] < 0.0 || self.columns[block].iter().any(|c| *c > COLUMN_MARGIN)
    }

    /// Whether no block does
    pub fn is_whole(&self) -> bool {
        (0..self.ends.len()).all(|block| !self.is_off(block))
    }

    /// Share of the strips that seem to sit on other rows or columns
    fn lost(&self) -> f32 {
        let lost = (0..self.sizes.len()).map(|k| {
            if self.is_off(k) || self.astray[k] {
                self.sizes[k]
            } else {
                self.misruled[k].iter().map(|(part, _)| part.len()).sum()
            }
        });
        lost.sum::<usize>() as f32 / self.strips.len() as f32
    }

    /// Whether no more than one of the large blocks does
    pub fn is_mostly_whole(&self) -> bool {
        self.lost() <= SPARE_SHARE
    }

    /// More circles count for more, those of strips that seem to sit elsewhere for nothing
    pub fn beats(&self, other: &Self) -> bool {
        let worth = |fit: &Self| fit.rank().max(0.0) * (1.0 - fit.lost());
        worth(self) > worth(other)
    }

    /// Places of a block's strips in the photo; `side` bubble radii to the right of the middle
    fn spots(&self, block: &Block, own: &[StripFit], side: f32) -> Vec<Point> {
        let strips = block.strips.iter().zip(own);
        let spot = |(strip, own): (&Strip, &StripFit)| {
            let middle = (strip.centres[0] + strip.centres[strip.centres.len() - 1]) * 0.5;
            let aside = Point::new(side * block.radius(), 0.0);
            self.placement.to_photo(middle + own.offset + aside)
        };
        strips.map(spot).collect()
    }

    /// What it says about the blocks that nothing speaks against
    pub fn stand(&self, template: &Template) -> Stand {
        let mut rest = &self.strips[..];
        let blocks = template.blocks.iter().enumerate().map(|(k, block)| {
            let own = rest.split_off(..block.strips.len()).unwrap_or_default();
            (!self.is_off(k) && !self.is_loose(k))
                .then(|| (mean_score(own), self.spots(block, own, 0.0)))
        });
        Stand(blocks.collect())
    }

    /// Doubts the blocks for which another fit found about as many circles elsewhere, unless
    /// there are so many that this fit is clear
    pub fn compare(&mut self, others: &[Stand], template: &Template) {
        if self.rank() >= CLEAR_RANK {
            return;
        }
        let mut from = 0;
        for (k, block) in template.blocks.iter().enumerate() {
            let own = &self.strips[from..from + block.strips.len()];
            from += own.len();
            let (here, side) = (self.spots(block, own, 0.0), self.spots(block, own, 1.0));
            let is_rival = |(score, there): &(f32, Vec<Point>)| {
                let places = here.iter().zip(&side).zip(there);
                let apart = places.filter(|((a, side), b)| a.distance(**b) > a.distance(**side));
                *score >= RIVAL_SHARE * mean_score(own)
                    && apart.count() as f32 > SPARE_SHARE * own.len() as f32
            };
            self.astray[k] |= others.iter().any(|o| o.0[k].as_ref().is_some_and(is_rival));
        }
    }

    /// Whether that is not quite ruled out
    pub fn is_loose(&self, block: usize) -> bool {
        self.astray[block] || self.ends[block] < EDGE_PER_MOVE * self.moved
    }

    /// So few circles that every answer needs a second look
    pub fn is_weak(&self) -> bool {
        self.score > 0.0 && self.rank() < WEAK_RANK.max(WEAK_RANK_PER_MOVE * self.moved)
    }

    /// For comparing fits: circles found, less what the grid still had to give
    pub fn rank(&self) -> f32 {
        self.score - MOVE_COST * self.moved
    }
}

/// For every block the circles found and the places of its strips in the photo, unless it seems
/// to sit elsewhere
pub struct Stand(Vec<Option<(f32, Vec<Point>)>>);

/// Share of a block's circles that make another place for it a rival
const RIVAL_SHARE: f32 = 0.8;

/// A position after its first refinement
pub struct Start {
    rough: Homography,
    pub placement: Placement,
    strips: Vec<StripFit>,
    /// Mean circle response under the grid
    pub found: f32,
}

/// The score that the better strips have at least
fn best_part(strips: &[StripFit]) -> f32 {
    let scores: Vec<f32> = strips.iter().map(|s| s.score).collect();
    omr_imaging::percentile(&scores, 1.0 - GROW_SHARE)
}

impl Start {
    /// Circles under the better strips: tells a position that is right in part from a wrong one
    pub fn found_in_part(&self) -> f32 {
        best_part(&self.strips)
    }

    /// Whether two starts put the page in the same place, so that refining both is a waste
    pub fn is_like(&self, other: &Placement) -> bool {
        let (w, h) = self.placement.size;
        let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
        let page = |p: &Placement| corners.map(|c| p.plane.apply(c));
        let (a, b) = (page(&self.placement), page(other));
        let near = SAME_PLACE * a[0].distance(a[2]);
        a.iter().zip(&b).all(|(a, b)| a.distance(*b) < near)
    }
}

/// How far each strip of a block is along it from where the plane puts it, in rows
fn along(block: &Block, own: &[StripFit], placement: &Placement) -> Vec<f32> {
    let step = block.strips[1].centres[0] - block.strips[0].centres[0];
    let strips = block.strips.iter().zip(own);
    let moved = strips.map(|(strip, own)| {
        let c = strip.centres[strip.centres.len() / 2] + own.offset;
        let by = own.offset + placement.bend_at(c);
        (by.x * step.x + by.y * step.y) / (step.x * step.x + step.y * step.y)
    });
    moved.collect()
}

/// Whether a printed row was skipped, as where a fold hides it: from one strip to the next the
/// rows are pulled apart, which paper cannot be, and the strip at one end is on no circles
fn skips_a_row(along: &[f32], own: &[StripFit]) -> bool {
    let scores: Vec<f32> = own.iter().map(|s| s.score).collect();
    let ends = scores[0].min(scores[scores.len() - 1]);
    let pulled_apart = |w: &[f32]| w[2].min(w[3]) - w[0].max(w[1]) >= SLIP_JUMP;
    ends < 0.5 * omr_imaging::percentile(&scores, 0.5) && along.windows(4).any(pulled_apart)
}

/// Whether the first and the last strip of a block are on no circles
fn hanging(own: &[StripFit]) -> [bool; 2] {
    let scores: Vec<f32> = own.iter().map(|s| s.score).collect();
    let least = HANGING * omr_imaging::percentile(&scores, 0.5);
    [scores[0] < least, scores[scores.len() - 1] < least]
}

/// The strips from `at` on (or before it) each put where the one before (after) it is
fn beside(block: &Block, own: &[StripFit], at: usize, behind: bool) -> Vec<StripFit> {
    let mut moved = own.to_vec();
    let last = own.len() - 1;
    let range = if behind { at..=last } else { 0..=at - 1 };
    for k in range {
        let next = if behind {
            k.max(1) - 1
        } else {
            (k + 1).min(last)
        };
        let step = block.strips[next].centres[0] - block.strips[k].centres[0];
        moved[k] = StripFit {
            offset: own[next].offset + step,
            ..own[next].clone()
        };
    }
    moved
}

/// Largest distance between the corners of equal positions, in page diagonals
const SAME_PLACE: f32 = 0.004;

/// The affine map most pairs agree on: from pairs in one part of the page it goes on straight,
/// where a homography would swing. Deterministic.
fn affine_ransac(
    from: &[Point],
    to: &[Point],
    tolerance: f32,
    rounds: usize,
) -> Option<Homography> {
    let fit = |pick: &[usize]| {
        let row = |k: usize| [from[k].x as f64, from[k].y as f64, 1.0];
        let x = fit_linear::<3>(pick.iter().map(|&k| (row(k), to[k].x as f64)), 1e-6)?;
        let y = fit_linear::<3>(pick.iter().map(|&k| (row(k), to[k].y as f64)), 1e-6)?;
        Some(Homography([
            x[0], x[1], x[2], y[0], y[1], y[2], 0.0, 0.0, 1.0,
        ]))
    };
    let agree = |map: &Homography| -> Vec<usize> {
        let near = |k: &usize| map.apply(from[*k]).distance(to[*k]) < tolerance;
        (0..from.len()).filter(near).collect()
    };
    let mut seed = 1u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % from.len()
    };
    let mut best: Vec<usize> = Vec::new();
    for _ in 0..rounds {
        let three = [next(), next(), next()];
        let sides = [
            from[three[1]] - from[three[0]],
            from[three[2]] - from[three[0]],
        ];
        if (sides[0].x * sides[1].y - sides[0].y * sides[1].x).abs() < MIN_TRIANGLE {
            continue;
        }
        let found = fit(&three).map(|map| agree(&map)).unwrap_or_default();
        if found.len() > best.len() {
            best = found;
        }
    }
    if best.len() < 6 { None } else { fit(&best) }
}

/// Twice the area, in square page units, below which three points say little about a map
const MIN_TRIANGLE: f32 = 20_000.0;

fn mean_score(strips: &[StripFit]) -> f32 {
    strips.iter().map(|s| s.score).sum::<f32>() / strips.len().max(1) as f32
}

/// Search positions and scores of one template on straightened pages
pub struct Aligner<'t> {
    template: &'t Template,
    scale: f32,
    /// Per block: whether nothing is printed one step before and after its strips, and one
    /// step before and after the bubbles of a strip
    open: Vec<Open>,
    /// Page and photo positions of numbered markers: they show the bend of the paper before
    /// any bubble is found
    anchors: Vec<(Point, Point)>,
}

#[derive(Clone, Copy)]
struct Open {
    before: bool,
    after: bool,
    first: bool,
    last: bool,
}

/// Which sides of the blocks are free of other blocks' bubbles
fn open_sides(template: &Template) -> Vec<Open> {
    template
        .blocks
        .iter()
        .enumerate()
        .map(|(own, block)| {
            let strips = &block.strips;
            let count = strips.len();
            let free = |points: Vec<Point>| {
                let mut others = template
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != own)
                    .flat_map(|(_, b)| b.strips.iter().flat_map(|s| &s.centres));
                let close = block.bubble.0.max(block.bubble.1);
                !others.any(|c| points.iter().any(|p| p.distance(*c) < close))
            };
            let (top, bottom) = (&strips[0].centres, &strips[count - 1].centres);
            let across = if count > 1 {
                strips[1].centres[0] - top[0]
            } else {
                Point::default()
            };
            let end = top.len() - 1;
            let along = if end > 0 {
                top[1] - top[0]
            } else {
                Point::default()
            };
            let ends = |k: usize, by: Point| strips.iter().map(|s| s.centres[k] + by).collect();
            Open {
                before: free(top.iter().map(|&p| p - across).collect()),
                after: free(bottom.iter().map(|&p| p + across).collect()),
                first: free(ends(0, along * -1.0)),
                last: free(ends(end, along)),
            }
        })
        .collect()
}

/// For every block that seems astray the rows found when they are followed one by one, where the
/// page is seen as a plane and where it is bent back, with all strips as they lie there
struct Traces {
    views: [(Placement, Vec<StripFit>); 2],
    rows: Vec<Option<[Vec<StripFit>; 2]>>,
}

impl Traces {
    fn astray(&self) -> usize {
        self.rows.iter().flatten().count()
    }
}

impl<'t> Aligner<'t> {
    pub fn new(template: &'t Template) -> Self {
        let smallest = template
            .blocks
            .iter()
            .map(|b| b.radius())
            .fold(f32::INFINITY, f32::min);
        let longest = template.width.max(template.height);
        let scale = (WORK_RADIUS / smallest).min(1.0).min(2000.0 / longest);
        Self {
            template,
            scale: if scale.is_finite() { scale } else { 1.0 },
            open: open_sides(template),
            anchors: Vec::new(),
        }
    }

    pub fn anchor(&mut self, anchors: Vec<(Point, Point)>) {
        self.anchors = anchors;
    }

    /// The fit that starts from the bend the markers show
    fn fit_anchored(&self, photo: &Pyramid, plane: Homography) -> Option<GridFit> {
        let mut placement = Placement::new(plane, (self.template.width, self.template.height));
        placement.anchored = true;
        placement.bend = Some(self.solve_bend(&placement, &[], &[], ANCHOR_STIFFNESS)?);
        let view = self.view(photo, &placement);
        let strips = self.align(&view, FINE_REACH, true).0;
        let mut fit = self.settle(photo, placement, strips, ANCHOR_ROUND, true)?;
        for _ in 0..MORE_ROUNDS {
            if fit.moved < CALM_MOVE {
                break;
            }
            let (placement, strips) = (fit.placement.clone(), fit.strips.clone());
            match self.settle(photo, placement, strips, ANCHOR_ROUND, true) {
                Some(again) if again.beats(&fit) => fit = again,
                _ => break,
            }
        }
        Some(fit)
    }

    fn radius(&self) -> f32 {
        let widest = self.template.blocks.iter().map(|b| b.radius());
        widest.fold(1.0, f32::max) * self.scale
    }

    fn view(&self, photo: &Pyramid, placement: &Placement) -> Flat {
        flatten(
            &placement.straighten(photo, self.scale),
            self.radius(),
            self.scale,
        )
    }

    fn align(&self, flat: &Flat, reach: f32, turning: bool) -> (Vec<StripFit>, Vec<f32>) {
        let mut responses = Responses::default();
        let (mut strips, mut edges) = (Vec::new(), Vec::new());
        for (block, &open) in self.template.blocks.iter().zip(&self.open) {
            let response = responses.of(flat, block);
            let centres: Vec<Vec<Point>> = block
                .strips
                .iter()
                .map(|s| {
                    s.centres
                        .iter()
                        .map(|c| {
                            Point::new(
                                (c.x + 0.5) * self.scale - 0.5,
                                (c.y + 0.5) * self.scale - 0.5,
                            )
                        })
                        .collect()
                })
                .collect();
            let (own, edge) = align_strips(response, &centres, reach, turning, open);
            strips.extend(own);
            edges.push(edge);
        }
        for strip in &mut strips {
            strip.offset = strip.offset * (1.0 / self.scale);
            strip.tilt = strip.tilt * (1.0 / self.scale);
        }
        (strips, edges)
    }

    /// First step from a rough position: a better plane, and how many circles it finds
    pub fn start(&self, photo: &Pyramid, rough: Homography) -> Start {
        self.start_with(photo, rough, false)
    }

    fn start_with(&self, photo: &Pyramid, rough: Homography, turning: bool) -> Start {
        let mut placement = Placement::new(rough, (self.template.width, self.template.height));
        let strips = self
            .align(&self.view(photo, &placement), COARSE_REACH, turning)
            .0;
        let (mut from, mut to) = (Vec::new(), Vec::new());
        for ((_, strip), fit) in self.template.strips().zip(&strips) {
            for (k, &c) in strip.centres.iter().enumerate() {
                from.push(c);
                to.push(c + fit.at(k, strip.centres.len()));
            }
        }
        if let Some((step, _)) = homography_ransac(&from, &to, 4.0, 300) {
            placement.plane = placement.plane.after(&step);
        }
        let view = self.view(photo, &placement);
        let strips = self.align(&view, BEND_ROUNDS[0].1, turning).0;
        Start {
            rough,
            found: mean_score(&strips),
            placement,
            strips,
        }
    }

    /// Moves a start of which only a part lies right: the strips that find most say how the page
    /// goes on, and with each step more of them do
    pub fn grow(&self, photo: &Pyramid, start: Start) -> Start {
        let size = (self.template.width, self.template.height);
        let mut plane = start.placement.plane;
        let mut best = start;
        for _ in 0..GROW_STEPS {
            let view = self.view(photo, &Placement::new(plane, size));
            let strips = self.align(&view, COARSE_REACH, false).0;
            let least = best_part(&strips);
            let (mut from, mut to) = (Vec::new(), Vec::new());
            for ((_, strip), fit) in self.template.strips().zip(&strips) {
                if fit.score >= least {
                    let c = strip.centres[strip.centres.len() / 2];
                    from.push(c);
                    to.push(c + fit.offset);
                }
            }
            let Some(step) = affine_ransac(&from, &to, 4.0, 200) else {
                break;
            };
            plane = plane.after(&step);
            let next = self.start(photo, plane);
            if next.found > best.found {
                best = next;
            }
            if best.found >= GROWN {
                break;
            }
        }
        best
    }

    /// Refines a start. Strips may turn on their own only where they do not fit otherwise:
    /// with that freedom blurred ones drift. Below the rank `least` slips are not looked for: it
    /// takes long, and `beats` would not choose the fit in any case.
    pub fn fit(&self, photo: &Pyramid, start: Start, least: f32) -> Option<GridFit> {
        let rough = start.rough;
        let plain = self.fit_whole(photo, start);
        let anchored = (!self.anchors.is_empty())
            .then(|| self.fit_anchored(photo, rough))
            .flatten();
        let mut fit = match (plain, anchored) {
            (Some(plain), Some(anchored)) if anchored.beats(&plain) => anchored,
            (plain, anchored) => plain.or(anchored)?,
        };
        if !fit.is_near() || fit.rank() < least || fit.is_restless() {
            return Some(fit);
        }
        let mut traces = self.traces(photo, &fit.placement, &fit.flat, &fit.strips);
        for _ in 0..MAX_SLIPS {
            if let Some(better) = self.retraced(photo, &fit, &traces) {
                (fit, traces) = better;
            } else if let Some(better) = self.without_slip(photo, &fit) {
                fit = better;
                traces = self.traces(photo, &fit.placement, &fit.flat, &fit.strips);
            } else {
                break;
            }
        }
        let faint = self.faint_blocks(&fit.strips);
        for ((astray, rows), faint) in fit.astray.iter_mut().zip(&traces.rows).zip(faint) {
            *astray |= rows.is_some() || faint;
        }
        let mut from = 0;
        for (astray, block) in fit.astray.iter_mut().zip(&self.template.blocks) {
            let own = &fit.strips[from..from + block.strips.len()];
            from += own.len();
            *astray |=
                own.len() >= 3 * SLIP_SPAN && skips_a_row(&along(block, own, &fit.placement), own);
        }
        self.count_rows(photo, &mut fit);
        fit.hollow = self.hollow(&fit);
        Some(fit)
    }

    /// A fold down the page hides a column of bubbles, or puts every strip of a block on the next
    /// letters: then nothing is printed where a bubble of all these strips should be. Digits
    /// that are off by one place leave a whole strip without circles.
    fn hollow(&self, fit: &GridFit) -> Vec<Vec<bool>> {
        let mut responses = Responses::default();
        let place = |v: f32| (v + 0.5) * fit.flat.scale - 0.5;
        let mut rest = &fit.strips[..];
        let mut all: Vec<Vec<bool>> = Vec::with_capacity(fit.strips.len());
        for block in &self.template.blocks {
            let own = rest.split_off(..block.strips.len()).unwrap_or_default();
            let response = responses.of(&fit.flat, block);
            let count = block.values.len();
            // the best circle close to each place: templates are not exact
            let circle = |centre: Point| {
                let near = (0..25).map(|i| {
                    let by = Point::new((i % 5) as f32 - 2.0, (i / 5) as f32 - 2.0);
                    let p = centre + by * (HOLLOW_PLAY / 2.0 * block.radius());
                    response.sample(place(p.x), place(p.y))
                });
                near.fold(f32::NEG_INFINITY, f32::max)
            };
            let circles: Vec<Vec<f32>> = (block.strips.iter().zip(own))
                .map(|(strip, own)| {
                    let centres = strip.centres.iter().enumerate();
                    centres
                        .map(|(k, &c)| circle(c + own.at(k, count)))
                        .collect()
                })
                .collect();
            let usual = omr_imaging::percentile(&circles.concat(), 0.5).max(1e-3);
            let digits = count >= TRACE_LEAST;
            let share = if digits { HOLLOW_DIGIT } else { HOLLOW_LETTER };
            let scores: Vec<f32> = own.iter().map(|s| s.score).collect();
            let least = HOLLOW_STRIP * omr_imaging::percentile(&scores, 0.5);
            let first = all.len();
            for (strip, score) in scores.iter().enumerate() {
                let near =
                    strip.saturating_sub(HOLLOW_NEAR)..(strip + HOLLOW_NEAR + 1).min(own.len());
                let is_hollow = |k: usize| {
                    let values: Vec<f32> = circles[near.clone()].iter().map(|c| c[k]).collect();
                    omr_imaging::percentile(&values, 0.5) < share * usual
                };
                let bare = digits && *score < least;
                all.push((0..count).map(|k| bare || is_hollow(k)).collect());
            }
            // a block that lies on the next letters does so from its first strip to its last
            let own = &mut all[first..];
            for k in 0..count {
                if 2 * own.iter().filter(|strip| strip[k]).count() > own.len() {
                    own.iter_mut().for_each(|strip| strip[k] = true);
                }
            }
        }
        all
    }

    /// Where a fold hides a printed row, the strips behind it sit on their neighbours' circles in
    /// perfect order. Two things give it away: at one end of the block a strip hangs over the last
    /// printed row, and the printed numbers of the questions do not follow each other. Where both
    /// agree the strips behind the fold are moved back. The block is doubted in any case.
    fn count_rows(&self, photo: &Pyramid, fit: &mut GridFit) {
        struct Rows {
            block: usize,
            own: std::ops::Range<usize>,
            hanging: [bool; 2],
            alike: numbers::Alike,
            beside: bool,
        }
        let mut from = 0;
        let mut all: Vec<Rows> = Vec::new();
        for (k, block) in self.template.blocks.iter().enumerate() {
            let own = from..from + block.strips.len();
            from = own.end;
            let strips = &fit.strips[own.clone()];
            let alike = |columns| numbers::alike(photo, &fit.placement, block, strips, columns);
            if let (Some(alike), Some(letters)) = (alike(0.0), alike(1.0)) {
                all.push(Rows {
                    beside: numbers::is_beside(&alike, &letters),
                    block: k,
                    own,
                    hanging: hanging(strips),
                    alike,
                });
            }
        }
        let rows = all.iter().map(|b| b.alike.len()).min().unwrap_or(0);
        // how much better the numbers of a block fit when the strips from row `at` on (or before
        // it) are one row too far; the fold may lie a little higher or lower there
        let near = |alike: &numbers::Alike, at: usize, behind: bool| {
            let last = (at + FOLD_SLANT).min(alike.len() - 1);
            let gains = (at.saturating_sub(FOLD_SLANT).max(1)..=last).filter_map(|at| {
                let (part, by) = if behind {
                    (at..alike.len(), 1)
                } else {
                    (0..at, -1)
                };
                Some((numbers::gain(alike, part, by)?, at))
            });
            gains.max_by(|a, b| a.0.total_cmp(&b.0))
        };
        // a fold runs across all blocks: together they say more than each on its own
        let together = |blocks: &[&Rows], at: usize, behind: bool| {
            let gains = blocks.iter().filter_map(|b| near(&b.alike, at, behind));
            gains.map(|(gain, _)| gain).sum::<f32>() / (blocks.len() as f32).sqrt()
        };
        let every: Vec<&Rows> = all.iter().collect();
        let ends = [0, 1].map(|end| all.iter().filter(|b| b.hanging[end]).count());
        let is_folded =
            ends.iter().any(|n| *n > 1) || (1..rows).any(|at| together(&every, at, true) >= FOLDED);
        for behind in [true, false] {
            let same: Vec<&Rows> = (all.iter())
                .filter(|b| b.hanging == [!behind, behind])
                .collect();
            let together = |at: usize| together(&same, at, behind);
            let Some(fold) = (1..rows).max_by(|&a, &b| together(a).total_cmp(&together(b))) else {
                continue;
            };
            if same.is_empty() || together(fold) < NUMBERS_DIFFER {
                continue;
            }
            // it may lie wherever the numbers fit nearly as well
            let mut likely = (1..rows).filter(|&at| together(at) > FOLD_LIKELY * together(fold));
            let low = likely.next().unwrap_or(fold);
            let high = likely.next_back().unwrap_or(low);
            for b in same {
                // each block needs a reason of its own to be moved
                let own = near(&b.alike, fold, behind).filter(|(gain, _)| *gain >= FOLDED);
                let Some((_, at)) = own else {
                    continue;
                };
                let block = &self.template.blocks[b.block];
                let moved = beside(block, &fit.strips[b.own.clone()], at, behind);
                let hidden = low.saturating_sub(FOLD_DOUBT)..(high + FOLD_DOUBT).min(b.own.len());
                let again = numbers::alike(photo, &fit.placement, block, &moved, 0.0);
                if again.is_some_and(|again| numbers::slip(&again, &hidden) < NUMBERS_DIFFER)
                    && hanging(&moved) == [false; 2]
                {
                    fit.strips[b.own.clone()].clone_from_slice(&moved);
                    fit.misruled[b.block].push((hidden, 0));
                }
            }
        }
        for b in &all {
            let doubted = is_folded
                || b.hanging != [false; 2]
                || numbers::slip(&b.alike, &(0..0)) >= NUMBERS_DIFFER;
            // also when they were moved: nothing proves that the fold lies exactly there
            fit.astray[b.block] |= doubted;
        }
        // other forms may have no numbers, or the same beside every row: then all their blocks look as
        // if they were a letter off
        if all.iter().any(|b| !b.beside) {
            for b in &all {
                fit.astray[b.block] |= b.beside;
            }
        }
    }

    /// Blocks that find far fewer circles than another one of their kind: they may lie between them
    fn faint_blocks(&self, strips: &[StripFit]) -> Vec<bool> {
        let mut from = 0;
        let blocks: Vec<([usize; 2], f32)> = (self.template.blocks.iter())
            .map(|block| {
                let own = from..from + block.strips.len();
                from = own.end;
                ([own.len(), block.values.len()], mean_score(&strips[own]))
            })
            .collect();
        let best = |kind| {
            let same = blocks.iter().filter(|(other, _)| *other == kind);
            same.map(|(_, score)| *score).fold(0.0, f32::max)
        };
        (blocks
            .iter()
            .map(|(kind, score)| *score < FAINT_BLOCK * best(*kind)))
        .collect()
    }

    /// Where paper bends, blocks or parts of them can sit on the neighbouring row or column.
    /// Moves what looks like it back and keeps that when it puts more strips on circles.
    fn without_slip(&self, photo: &Pyramid, fit: &GridFit) -> Option<GridFit> {
        type Moves = Vec<(std::ops::Range<usize>, Point)>;
        let mut tries: Vec<(usize, Moves)> = Vec::new();
        // the same move in every block where it is due
        let mut together: [Moves; 9] = Default::default();
        let mut from = 0;
        for (k, block) in self.template.blocks.iter().enumerate() {
            let own = from..from + block.strips.len();
            from = own.end;
            let strips = &block.strips;
            let step = column_step(block);
            let kind = if step.x.abs() > step.y.abs() { 0 } else { 7 };
            let mut add = |kind: usize, part: std::ops::Range<usize>, by: Point| {
                let first = if kind == 6 { ANCHOR_ROUND } else { SLIP_ROUND };
                tries.push((first, vec![(part.clone(), by)]));
                together[kind].push((part, by));
            };
            for (side, sign) in [(0, -1.0), (1, 1.0)] {
                if fit.columns[k][side] > COLUMN_MARGIN {
                    add(kind + side, own.clone(), step * sign);
                }
            }
            if own.len() < 3 * SLIP_SPAN {
                continue;
            }
            let step = strips[1].centres[0] - strips[0].centres[0];
            for (part, rows) in &fit.misruled[k] {
                let part = own.start + part.start..own.start + part.end;
                add(6, part, step * -*rows as f32);
            }
            if fit.ends[k] < SLIP_ENDS {
                add(2, own.clone(), step * -1.0);
                add(3, own.clone(), step);
            }
            // Within a block the strips are pushed together or pulled apart by about a row
            // over a few strips
            let along = along(block, &fit.strips[own.clone()], &fit.placement);
            let jump = |j: &usize| along[j + SLIP_SPAN] - along[*j];
            let at = (0..along.len() - SLIP_SPAN)
                .max_by(|a, b| jump(a).abs().total_cmp(&jump(b).abs()))?;
            if jump(&at).abs() >= SLIP_JUMP {
                let split = own.start + at + SLIP_SPAN / 2 + 1;
                let step = step * jump(&at).signum();
                add(4, own.start..split, step);
                add(5, split..own.end, step * -1.0);
            }
        }
        for (kind, moves) in together.into_iter().enumerate() {
            if moves.len() > 1 {
                let first = if kind == 6 { ANCHOR_ROUND } else { SLIP_ROUND };
                tries.push((first, moves));
            }
        }

        // a printed row or column that is no longer left over beside a block counts too
        let order = |fit: &GridFit| -> f32 {
            let columns = |c: &[f32; 2]| c[0].max(c[1]).max(0.0);
            fit.ends.iter().sum::<f32>() - 2.0 * fit.columns.iter().map(columns).sum::<f32>()
        };
        let mut best: Option<(f32, GridFit)> = None;
        for (first, moves) in tries {
            let mut strips = fit.strips.clone();
            for (part, by) in moves {
                for strip in &mut strips[part] {
                    strip.offset = strip.offset + by;
                }
            }
            let Some(moved) = self.settle(photo, fit.placement.clone(), strips, first, false)
            else {
                continue;
            };
            let back_in_step = fit.misruled_strips() as f32 - moved.misruled_strips() as f32;
            let gain = (moved.score / fit.score - 1.0) * fit.strips.len() as f32
                + SLIP_END * (order(&moved) - order(fit))
                + back_in_step;
            if gain > best.as_ref().map_or(SLIP_GAIN, |(most, _)| *most) && moved.edge >= 0.0 {
                best = Some((gain, moved));
            }
        }
        best.map(|(_, fit)| fit)
    }

    /// Where the paper bends sharply strips skip a printed row or two of them share one. Puts the
    /// strips on the rows that `trace` finds, block by block and all at once, and keeps that when
    /// more circles are found and fewer strips are left in doubt.
    fn retraced(
        &self,
        photo: &Pyramid,
        fit: &GridFit,
        traces: &Traces,
    ) -> Option<(GridFit, Traces)> {
        let mut tries = Vec::new();
        for (view, (placement, strips)) in traces.views.iter().enumerate() {
            let mut together = strips.clone();
            let mut from = 0;
            for (block, rows) in self.template.blocks.iter().zip(&traces.rows) {
                let own = from..from + block.strips.len();
                from = own.end;
                if let Some(rows) = rows {
                    let mut strips = strips.clone();
                    strips[own.clone()].clone_from_slice(&rows[view]);
                    together[own].clone_from_slice(&rows[view]);
                    tries.push((placement, strips));
                }
            }
            if traces.astray() > 1 {
                tries.push((placement, together));
            }
        }
        // strips whose answers would be withheld
        let withheld = |fit: &GridFit, traces: &Traces| -> usize {
            let blocks = self.template.blocks.iter().enumerate();
            blocks
                .filter(|(k, _)| fit.is_weak() || fit.is_loose(*k) || traces.rows[*k].is_some())
                .map(|(_, block)| block.strips.len())
                .sum()
        };
        let mut least = withheld(fit, traces);
        let mut best: Option<(GridFit, Traces)> = None;
        for (placement, strips) in tries {
            let settled = self.settle_beside(photo, placement.clone(), strips, traces);
            let Some((moved, traces)) = settled else {
                continue;
            };
            if moved.edge < 0.0 || moved.score <= fit.score {
                continue;
            }
            let left = withheld(&moved, &traces);
            let found = best.as_ref().map_or(f32::INFINITY, |(b, _)| b.score);
            if left < least || left == least && moved.score > found {
                least = left;
                best = Some((moved, traces));
            }
        }
        best
    }

    /// Settles strips that were put on other rows. The blocks that were in step may slip then: they
    /// are put back once, and if that does not hold they count as astray.
    fn settle_beside(
        &self,
        photo: &Pyramid,
        mut placement: Placement,
        mut strips: Vec<StripFit>,
        before: &Traces,
    ) -> Option<(GridFit, Traces)> {
        let mut again = true;
        loop {
            let mut moved = self.settle(photo, placement, strips, TRACE_ROUND, false)?;
            let traces = self.traces(photo, &moved.placement, &moved.flat, &moved.strips);
            let was = &before.views[0].1;
            (placement, strips) = traces.views[0].clone();
            let mut from = 0;
            for (k, block) in self.template.blocks.iter().enumerate() {
                let own = from..from + block.strips.len();
                from = own.end;
                let length = |p: Point| p.x.hypot(p.y);
                let centre = |k: usize| block.strips[k].centres[0];
                let across = (own.len() > 1).then(|| length(centre(1) - centre(0)));
                let pitch = across.unwrap_or(f32::INFINITY);
                let limit = pitch.min(length(column_step(block))) / 2.0;
                let mut pairs = strips[own.clone()].iter().zip(&was[own.clone()]);
                if before.rows[k].is_none()
                    && pairs.any(|(a, b)| a.offset.distance(b.offset) > limit)
                {
                    strips[own.clone()].clone_from_slice(&was[own]);
                    moved.astray[k] = true;
                }
            }
            if !again || !moved.astray.contains(&true) {
                return Some((moved, traces));
            }
            again = false;
        }
    }

    /// Follows the rows of every block. A wrong bend pushes rows together and pulls others apart,
    /// and without a bend they are uneven where the paper is sharply bent: strips that hold in one
    /// of the two views are in step.
    fn traces(
        &self,
        photo: &Pyramid,
        placement: &Placement,
        flat: &Flat,
        strips: &[StripFit],
    ) -> Traces {
        let bent = |fit: &StripFit, centres: &[Point]| {
            let count = centres.len();
            let by = |k: usize| {
                let p = fit.at(k, count);
                p + placement.bend_at(centres[k] + p)
            };
            let (first, last) = (by(0), by(count - 1));
            StripFit {
                offset: (first + last) * 0.5,
                tilt: (last - first) * 0.5,
                score: fit.score,
            }
        };
        let in_plane: Vec<StripFit> = (self.template.strips().zip(strips))
            .map(|((_, strip), fit)| bent(fit, &strip.centres))
            .collect();
        let plane = placement.unbent();
        let flat_plane = self.view(photo, &plane);
        let mut responses = [Responses::default(), Responses::default()];
        let mut from = 0;
        let blocks = self.template.blocks.iter().zip(&self.open);
        let rows = blocks
            .map(|(block, &open)| {
                let own = from..from + block.strips.len();
                from = own.end;
                let digits = block.values.len();
                let across = digits >= TRACE_LEAST && own.len() >= 3;
                if own.len() < TRACE_LEAST && !across {
                    return None;
                }
                let mut follow = |view: usize, flat: &Flat, strips: &[StripFit]| {
                    let response = responses[view].of(flat, block);
                    let strips = &strips[own.clone()];
                    let centres: Vec<Vec<Point>> =
                        block.strips.iter().map(|s| s.centres.clone()).collect();
                    if !across {
                        let ends = (open.before, open.after);
                        return trace(response, flat.scale, &centres, strips, ends, OFF_MARGIN);
                    }
                    // columns of digits: the same digit of all of them is a row
                    let rows: Vec<Vec<Point>> = (0..digits)
                        .map(|k| centres.iter().map(|c| c[k]).collect())
                        .collect();
                    let ends = (open.first, open.last);
                    let found = trace(
                        response,
                        flat.scale,
                        &rows,
                        &turned(strips, digits),
                        ends,
                        0.0,
                    )?;
                    Some(turned(&found, strips.len()))
                };
                let in_plane = follow(0, &flat_plane, &in_plane)?;
                Some([in_plane, follow(1, flat, strips)?])
            })
            .collect();
        Traces {
            views: [(plane, in_plane), (placement.clone(), strips.to_vec())],
            rows,
        }
    }

    fn fit_whole(&self, photo: &Pyramid, start: Start) -> Option<GridFit> {
        let rough = start.rough;
        let plain = self.refine(photo, start, false)?;
        if let Some(side) = plain.column_off {
            let step = self.column_step() * [-1.0, 1.0][side];
            let moved = Homography::shift(step);
            let start = self.start(photo, plain.placement.plane.after(&moved));
            let again = self.refine(photo, start, false)?;
            return Some(
                if again.column_off.is_none() || again.rank() > plain.rank() {
                    again
                } else {
                    plain
                },
            );
        }
        if plain.score < 0.02 || (plain.moved < CALM_MOVE && plain.edge > CALM_EDGE) {
            return Some(plain);
        }
        let turned = self.refine(photo, self.start_with(photo, rough, true), true)?;
        Some(if turned.rank() > plain.rank() + 0.005 {
            turned
        } else {
            plain
        })
    }

    fn sizes(&self) -> Vec<usize> {
        self.template
            .blocks
            .iter()
            .map(|b| b.strips.len())
            .collect()
    }

    /// From one bubble to the next in the strips of the largest block
    fn column_step(&self) -> Point {
        let largest = self.template.blocks.iter().max_by_key(|b| b.strips.len());
        largest.map_or(Point::default(), column_step)
    }

    fn refine(&self, photo: &Pyramid, start: Start, turning: bool) -> Option<GridFit> {
        if start.found < HOPELESS_SCORE {
            return None;
        }
        self.settle(photo, start.placement, start.strips, 0, turning)
    }

    /// Bends the placement round by round, from the given one on, and judges the result
    fn settle(
        &self,
        photo: &Pyramid,
        mut placement: Placement,
        mut strips: Vec<StripFit>,
        first: usize,
        turning: bool,
    ) -> Option<GridFit> {
        for (round, (stiffness, _)) in BEND_ROUNDS.iter().enumerate().skip(first) {
            if !self.bend(&mut placement, &strips, *stiffness) {
                break;
            }
            let Some((_, reach)) = BEND_ROUNDS.get(round + 1) else {
                break;
            };
            strips = self.align(&self.view(photo, &placement), *reach, turning).0;
        }
        let flat = self.view(photo, &placement);
        let (strips, ends) = self.align(&flat, FINE_REACH, turning);
        let count = strips.len().max(1) as f32;
        let score = mean_score(&strips);
        let moved = strips
            .iter()
            .map(|s| s.offset.x.abs() + s.offset.y.abs())
            .sum::<f32>()
            / count;
        let sizes = self.sizes();
        let columns = self.columns_off(&flat, &strips);
        let mut misruled = self.misruled(&flat, &strips);
        if misruled.iter().any(|parts| !parts.is_empty()) {
            // where the rows followed one by one are those of the strips it was no ruled line
            let traces = self.traces(photo, &placement, &flat, &strips).rows;
            for (parts, _) in misruled.iter_mut().zip(traces).filter(|(_, t)| t.is_none()) {
                parts.clear();
            }
        }
        // the sheet as a whole: only blocks whose columns lie side by side like the largest's
        let step = self.column_step();
        let column_off = (0..2).find(|&side| {
            let (mut total, mut count) = (0.0, 0.0);
            for (block, off) in self.template.blocks.iter().zip(&columns) {
                if off[side].is_finite() && column_step(block).distance(step) < 1.0 {
                    total += off[side] * block.strips.len() as f32;
                    count += block.strips.len() as f32;
                }
            }
            count > 0.0 && total > COLUMN_MARGIN * count
        });
        let mut edges: Vec<(f32, usize)> = ends.iter().copied().zip(sizes).collect();
        // the weakest end once the worst few strips are left out: a crumpled corner
        // costs its own block, not the sheet
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut spare = (SPARE_SHARE * strips.len() as f32) as usize;
        let mut edge = 1.0f32;
        for (weakest, size) in edges {
            if size > spare {
                edge = weakest.min(1.0);
                break;
            }
            spare -= size;
        }
        if column_off.is_some() {
            edge = -1.0;
        }
        (score.is_finite() && moved.is_finite()).then_some(GridFit {
            placement,
            strips,
            score,
            moved,
            edge,
            column_off,
            columns,
            ends,
            misruled,
            astray: vec![false; self.template.blocks.len()],
            hollow: Vec::new(),
            sizes: self.sizes(),
            flat,
        })
    }

    /// Where the lines ruled after every few strips are not in step with the grid. Inside a block
    /// this is the only sign of strips that sit on the neighbouring row: they are on circles.
    fn misruled(
        &self,
        flat: &Flat,
        strips: &[StripFit],
    ) -> Vec<Vec<(std::ops::Range<usize>, i32)>> {
        let mut from = 0;
        let blocks = self.template.blocks.iter().map(|block| {
            let fits = &strips[from..from + block.strips.len()];
            from += fits.len();
            let columns = block.values.len();
            if fits.len() < 2 * MAX_RULE_PERIOD || columns < 3 {
                return Vec::new();
            }
            // half way between two bubbles of a strip: no bubble is above or below
            let place = |v: f32| (v + 0.5) * flat.scale - 0.5;
            let gap = |strip: usize, k: usize| {
                let centre = |k: usize| block.strips[strip].centres[k] + fits[strip].at(k, columns);
                (centre(k) + centre(k + 1)) * 0.5
            };
            let darkness: Vec<f32> = (0..fits.len() - 1)
                .map(|strip| {
                    let brightest = (0..RULE_STEPS).map(|step| {
                        let t = step as f32 / RULE_STEPS as f32;
                        let values = (0..columns - 1).map(|k| {
                            let p = gap(strip, k) * (1.0 - t) + gap(strip + 1, k) * t;
                            flat.values.sample(place(p.x), place(p.y))
                        });
                        values.sum::<f32>() / (columns - 1) as f32
                    });
                    1.0 - brightest.fold(f32::INFINITY, f32::min)
                })
                .collect();
            out_of_step(&darkness)
        });
        blocks.collect()
    }

    /// Whether the grid sits a column off, and to which side. Question numbers beside the
    /// columns look a little like circles one by one, but not on average over the rows.
    fn columns_off(&self, flat: &Flat, strips: &[StripFit]) -> Vec<[f32; 2]> {
        let mut from = 0;
        let mut result = Vec::with_capacity(self.open.len());
        for (block, open) in self.template.blocks.iter().zip(&self.open) {
            let fits = &strips[from..from + block.strips.len()];
            from += fits.len();
            let columns = block.values.len();
            let mut off = [f32::NEG_INFINITY; 2];
            if fits.len() < COLUMN_ROWS || columns < 4 {
                result.push(off);
                continue;
            }
            let step = column_step(block);
            let size = Point::new(block.bubble.0, block.bubble.1) * (PATCH_REACH / 2.0);
            // the usual picture in a column, whatever is marked in single rows
            let picture = |column: usize, by: Point| -> Vec<f32> {
                let mut pixels = Vec::with_capacity(PATCH * PATCH);
                for at in 0..PATCH * PATCH {
                    let unit = |v: usize| 2.0 * v as f32 / (PATCH - 1) as f32 - 1.0;
                    let spot = Point::new(unit(at % PATCH) * size.x, unit(at / PATCH) * size.y);
                    let rows: Vec<f32> = block
                        .strips
                        .iter()
                        .zip(fits)
                        .map(|(strip, fit)| {
                            let c = strip.centres[column] + fit.at(column, columns) + by + spot;
                            let place = |v: f32| (v + 0.5) * flat.scale - 0.5;
                            flat.values.sample(place(c.x), place(c.y))
                        })
                        .collect();
                    pixels.push(omr_imaging::percentile(&rows, 0.5));
                }
                pixels
            };
            let mut usual = vec![0.0; PATCH * PATCH];
            for column in 1..columns - 1 {
                let own = picture(column, Point::default());
                usual.iter_mut().zip(own).for_each(|(u, v)| *u += v);
            }
            let like = |column, by| correlation(&usual, &picture(column, by));
            let still = Point::default();
            if open.first {
                off[0] = like(0, step * -1.0) - like(columns - 1, still);
            }
            if open.last {
                off[1] = like(columns - 1, step) - like(0, still);
            }
            result.push(off);
        }
        result
    }

    /// The grid where a position puts it, for sheets that the search could not confirm.
    /// Templates measured by hand are often some pixels off, so strips may still move to
    /// circles close by; where none are printed they stay.
    pub fn fixed(&self, photo: &Pyramid, plane: Homography) -> GridFit {
        let placement = Placement::new(plane, (self.template.width, self.template.height));
        let flat = self.view(photo, &placement);
        let mut strips = self.align(&flat, NEAR_REACH, false).0;
        let mut start = 0;
        for block in &self.template.blocks {
            let own = &mut strips[start..start + block.strips.len()];
            start += own.len();
            // A block moves as one: single strips could slip to their neighbours.
            let middle = |pick: fn(&StripFit) -> f32| {
                omr_imaging::percentile(&own.iter().map(pick).collect::<Vec<_>>(), 0.5)
            };
            let offset = if mean_score(own) < NEAR_SCORE {
                Point::default()
            } else {
                Point::new(middle(|s| s.offset.x), middle(|s| s.offset.y))
            };
            own.iter_mut().for_each(|s| s.offset = offset);
        }
        GridFit {
            flat,
            placement,
            strips,
            score: 0.0,
            moved: 0.0,
            edge: 0.0,
            column_off: None,
            columns: vec![[0.0; 2]; self.template.blocks.len()],
            ends: vec![1.0; self.template.blocks.len()],
            misruled: vec![Vec::new(); self.template.blocks.len()],
            astray: vec![false; self.template.blocks.len()],
            hollow: Vec::new(),
            sizes: self.sizes(),
        }
    }

    /// Bends the placement towards the strips' own positions; false when already there
    fn bend(&self, placement: &mut Placement, strips: &[StripFit], stiffness: f64) -> bool {
        let scores: Vec<f32> = strips.iter().map(|s| s.score).collect();
        let least = 0.5 * omr_imaging::percentile(&scores, 0.5);
        // Strips that found no circles have no say.
        let mut used: Vec<bool> = scores.iter().map(|s| *s >= least).collect();
        let furthest = strips
            .iter()
            .zip(&used)
            .filter(|(_, used)| **used)
            .map(|(s, _)| {
                let most = |a: f32, b: f32| a.abs() + b.abs();
                most(s.offset.x, s.tilt.x).max(most(s.offset.y, s.tilt.y))
            })
            .fold(0.0, f32::max);
        if used.iter().filter(|u| **u).count() < 8 || furthest * self.scale < 0.75 {
            return false;
        }
        // Where the middle of each strip has to go
        let middles: Vec<(Point, Point)> = self
            .template
            .strips()
            .zip(strips)
            .map(|((_, strip), fit)| {
                let c = strip.centres[strip.centres.len() / 2];
                (c, fit.offset + placement.bend_at(c + fit.offset))
            })
            .collect();
        let mut bent = placement.clone();
        for _ in 0..2 {
            let Some(bend) = self.solve_bend(placement, strips, &used, stiffness) else {
                return false;
            };
            bent.bend = Some(bend);
            // Strips that locked onto a neighbour disagree with the rest: once more
            // without them.
            let misses: Vec<f32> = middles
                .iter()
                .map(|(c, target)| bent.bend_at(*c).distance(*target))
                .collect();
            let limit = (4.0 * omr_imaging::percentile(&misses, 0.5)).max(12.0);
            let before = used.clone();
            for (u, miss) in used.iter_mut().zip(&misses) {
                *u &= *miss <= limit;
            }
            if used == before {
                break;
            }
        }
        *placement = bent;
        true
    }

    fn solve_bend(
        &self,
        placement: &Placement,
        strips: &[StripFit],
        used: &[bool],
        stiffness: f64,
    ) -> Option<Box<[Point; BEND_POINTS]>> {
        const N: usize = BEND_POINTS;
        let mut a = vec![0.0f64; N * N];
        let (mut bx, mut by) = (vec![0.0f64; N], vec![0.0f64; N]);
        for (((_, strip), fit), _) in self
            .template
            .strips()
            .zip(strips)
            .zip(used)
            .filter(|(_, used)| **used)
        {
            for (k, &c) in strip.centres.iter().enumerate() {
                let own = fit.at(k, strip.centres.len());
                let target = own + placement.bend_at(c + own);
                let weights = bend_weights(c, placement.size);
                for &(i, wi) in &weights {
                    for &(j, wj) in &weights {
                        a[i * N + j] += (wi * wj) as f64;
                    }
                    bx[i] += (wi * target.x) as f64;
                    by[i] += (wi * target.y) as f64;
                }
            }
        }
        let back = placement.plane.inverse()?;
        for &(page, seen) in self.anchors.iter().filter(|_| placement.anchored) {
            let target = back.apply(seen) - page;
            let weights = bend_weights(page, placement.size);
            for &(i, wi) in &weights {
                for &(j, wj) in &weights {
                    a[i * N + j] += ANCHOR_WEIGHT * (wi * wj) as f64;
                }
                bx[i] += ANCHOR_WEIGHT * (wi * target.x) as f64;
                by[i] += ANCHOR_WEIGHT * (wi * target.y) as f64;
            }
        }
        // Neighbouring control points on a line cost nothing: tilts and shifts are free.
        let mut straight = |i: usize, step: usize| {
            let line = [(i, 1.0), (i + step, -2.0), (i + 2 * step, 1.0)];
            for (p, u) in line {
                for (q, v) in line {
                    a[p * N + q] += stiffness * u * v;
                }
            }
        };
        for i in 0..N {
            if i % BEND_ACROSS + 2 < BEND_ACROSS {
                straight(i, 1);
            }
            if i + 2 * BEND_ACROSS < N {
                straight(i, BEND_ACROSS);
            }
        }
        for i in 0..N {
            a[i * N + i] += 1e-4;
        }
        let (x, y) = (solve(a.clone(), bx)?, solve(a, by)?);
        Some(Box::new(std::array::from_fn(|k| {
            Point::new(x[k] as f32, y[k] as f32)
        })))
    }
}

/// The movement of strips seen as that of the rows across them, `count` bubbles in each strip
fn turned(strips: &[StripFit], count: usize) -> Vec<StripFit> {
    let across = |k: usize| {
        let by = |strip: &StripFit| strip.at(k, count);
        let sum = strips.iter().fold(Point::default(), |sum, s| sum + by(s));
        let score = strips.iter().map(|s| s.score).sum::<f32>();
        let share = 1.0 / strips.len() as f32;
        StripFit {
            offset: sum * share,
            tilt: (by(&strips[strips.len() - 1]) - by(&strips[0])) * 0.5,
            score: score * share,
        }
    };
    (0..count).map(across).collect()
}

/// The rows of a block followed one by one, each from where the last ones were: over a sharp
/// bend the strips keep count of the rows, though the paper there is far from where the rest
/// of the page lets expect it. None when that ends at the rows where the strips are already.
fn trace(
    response: &GrayF,
    scale: f32,
    centres: &[Vec<Point>],
    fits: &[StripFit],
    (before, after): (bool, bool),
    margin: f32,
) -> Option<Vec<StripFit>> {
    let count = centres[0].len();
    let step = centres[1][0] - centres[0][0];
    let pitch = step.x.hypot(step.y);
    let (down, right) = (
        step * (1.0 / pitch),
        Point::new(step.y, -step.x) * (1.0 / pitch),
    );
    // strips are counted from 1 here: there is one more at either end, where a printed row
    // is left over when all are one off
    let last = fits.len();
    let row = |strip: usize, fit: &StripFit| -> f32 {
        let inside = strip.clamp(1, last);
        let beyond = step * (strip as f32 - inside as f32);
        let found = |(k, &c): (usize, &Point)| {
            let p = (c + beyond + fit.at(k, count) + Point::new(0.5, 0.5)) * scale;
            response.sample(p.x - 0.5, p.y - 0.5)
        };
        let bubbles = centres[inside - 1].iter().enumerate();
        bubbles.map(found).sum::<f32>() / count as f32
    };
    let reach = |share: f32| ((share * pitch * scale).round() as i32).min(MAX_REACH);
    let next = |strip: usize, from: &StripFit, change: Point| -> StripFit {
        let mut best = StripFit {
            score: f32::NEG_INFINITY,
            ..from.clone()
        };
        for turn in [0.0, TILTS[1], TILTS[2]] {
            for j in -reach(TRACE_REACH.0)..=reach(TRACE_REACH.0) {
                for i in -reach(TRACE_REACH.1)..=reach(TRACE_REACH.1) {
                    let by = (down * j as f32 + right * i as f32) * (1.0 / scale);
                    let mut fit = StripFit {
                        offset: from.offset + change + by,
                        tilt: from.tilt + down * (turn / scale),
                        score: 0.0,
                    };
                    fit.score = row(strip, &fit);
                    let cost = STEP_COST * (i.abs() + j.abs()) as f32 + TILT_COST * turn.abs();
                    fit.score -= cost;
                    if fit.score > best.score {
                        best = fit;
                    }
                }
            }
        }
        best
    };
    let follow = |seed: usize| -> Vec<StripFit> {
        let mut rows = vec![fits[seed - 1].clone(); last + 2];
        let mut change = Point::default();
        for strip in seed + 1..=last + 1 {
            rows[strip] = next(strip, &rows[strip - 1], change);
            change = (rows[strip].offset - rows[strip - 1].offset) * TRACE_KEEP;
        }
        change = Point::default();
        for strip in (0..seed).rev() {
            rows[strip] = next(strip, &rows[strip + 1], change);
            change = (rows[strip].offset - rows[strip + 1].offset) * TRACE_KEEP;
        }
        rows
    };
    let apart = |a: &StripFit, b: &StripFit| a.offset.distance(b.offset) > pitch / 2.0;
    let mut best: (f32, Vec<StripFit>) = (f32::NEG_INFINITY, Vec::new());
    for rows in (TRACE_SEEDS / 2..=last).step_by(TRACE_SEEDS).map(follow) {
        for (first, free) in [(1, true), (0, before), (2, after)] {
            let part = &rows[first..first + last];
            let mut found = part.iter().map(|r| r.score).sum::<f32>();
            if first != 1 {
                // something is found beyond the ends too
                found -= margin * found / last as f32;
            }
            if free && found > best.0 {
                let by = step * (first as f32 - 1.0);
                let moved = |r: &StripFit| StripFit {
                    offset: r.offset + by,
                    ..r.clone()
                };
                best = (found, part.iter().map(moved).collect());
            }
        }
    }
    let differs = best.1.iter().zip(fits).any(|(a, b)| apart(a, b));
    differs.then_some(best.1)
}

/// Runs of strips that are a row off, given how dark it is after each strip, on a sheet with a
/// line ruled after every so many strips, counted from the first one
fn out_of_step(darkness: &[f32]) -> Vec<(std::ops::Range<usize>, i32)> {
    let usual = omr_imaging::percentile(darkness, 0.5);
    let least = usual + RULE_CONTRAST;
    let at = |k: usize| darkness.get(k).copied().unwrap_or(0.0);
    let lines: Vec<usize> = (0..darkness.len())
        .filter(|&k| at(k) > least && at(k) >= at(k + 1) && (k == 0 || at(k) > at(k - 1)))
        .collect();
    let gaps: Vec<f32> = lines.windows(2).map(|w| (w[1] - w[0]) as f32).collect();
    // the commonest one: a crease that looks like a line splits a gap into two odd ones
    let often = |period: usize| gaps.iter().filter(|&&gap| gap as usize == period).count();
    let period = (3..=MAX_RULE_PERIOD).max_by_key(|&k| often(k)).unwrap_or(3);
    if lines.len() < MIN_RULES || often(period) == 0 {
        return Vec::new();
    }
    // on a sheet with a line after every strip some are printed or lit darker than others
    let shades: Vec<f32> = lines.iter().map(|&line| at(line)).collect();
    let regular = |gap: &&f32| (**gap - period as f32).abs() <= 1.0;
    if omr_imaging::percentile(&shades, 0.5) < 2.0 * usual
        || (gaps.iter().filter(regular).count() as f32) < REGULAR_RULES * gaps.len() as f32
    {
        return Vec::new();
    }
    // positive when the line shows after an earlier strip: the grid is too far on
    let rows = |line: usize| match (line + 1) % period {
        0 => Some(0),
        1 => Some(-1),
        rest if rest + 1 == period => Some(1),
        _ => None,
    };
    if !lines.iter().any(|&line| rows(line) == Some(0)) {
        return Vec::new();
    }
    let mut parts: Vec<(std::ops::Range<usize>, i32)> = Vec::new();
    for &line in &lines {
        let Some(rows @ (-1 | 1)) = rows(line) else {
            continue;
        };
        // the printed line is where it belongs too: this one is a crease beside it
        if at((line as i32 + rows) as usize) > least {
            continue;
        }
        let from = (line + 1).saturating_sub(period / 2);
        let to = (line + 1 + period.div_ceil(2)).min(darkness.len() + 1);
        match parts.last_mut() {
            Some((part, same)) if *same == rows && part.end + 1 >= from => part.end = to,
            _ => parts.push((from..to, rows)),
        }
    }
    parts
}

fn column_step(block: &Block) -> Point {
    match block.strips[0].centres.as_slice() {
        [a, b, ..] => *b - *a,
        _ => Point::default(),
    }
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let sum = |f: &dyn Fn(f32, f32) -> f32| -> f32 {
        a.iter().zip(b).map(|(x, y)| f(x - ma, y - mb)).sum()
    };
    sum(&|x, y| x * y) / (sum(&|x, _| x * x) * sum(&|_, y| y * y)).sqrt().max(1e-6)
}

/// Best smooth sequence of offsets for consecutive strips (dynamic programming over all
/// offsets in reach, neighbours at most `STRIP_STEP` apart).
///
/// A grid shifted by a whole row still sits on printed circles, except at its edges: one
/// strip hangs over the end and one printed row is left over on the other side. So
/// circles found one pitch beyond the block count against an offset.
fn align_strips(
    response: &GrayF,
    centres: &[Vec<Point>],
    reach: f32,
    turning: bool,
    open: Open,
) -> (Vec<StripFit>, f32) {
    let across = (centres.len() > 1).then(|| centres[1][0] - centres[0][0]);
    let along = (centres[0].len() > 1).then(|| centres[0][1] - centres[0][0]);
    let pitch = [across, along]
        .into_iter()
        .flatten()
        .map(|p| p.x.hypot(p.y))
        .fold(f32::INFINITY, f32::min);
    let reach = if pitch.is_finite() {
        ((reach * pitch) as i32).min(MAX_REACH)
    } else {
        0
    };
    let side = (2 * reach + 1) as usize;
    let (w, h) = (response.width as i32, response.height as i32);

    // Mean response under some points for every offset
    let mean_response = |points: &[Point]| -> Vec<f32> {
        let mut total = vec![0.0f32; side * side];
        for p in points {
            let (cx, cy) = (p.x.round() as i32, p.y.round() as i32);
            for (j, row) in total.chunks_exact_mut(side).enumerate() {
                let y = (cy + j as i32 - reach).clamp(0, h - 1) as usize;
                let source = response.row(y);
                let from = cx - reach;
                if from >= 0 && from + side as i32 <= w {
                    let from = from as usize;
                    for (t, s) in row.iter_mut().zip(&source[from..from + side]) {
                        *t += s;
                    }
                } else {
                    for (i, t) in row.iter_mut().enumerate() {
                        *t += source[(from + i as i32).clamp(0, w - 1) as usize];
                    }
                }
            }
        }
        let norm = 1.0 / points.len().max(1) as f32;
        total.iter_mut().for_each(|t| *t *= norm);
        total
    };
    // Best turn for every offset, and the movement of the strip's end it stands for
    let sideways = along.map_or(Point::default(), |a| {
        Point::new(-a.y, a.x) * (1.0 / a.x.hypot(a.y).max(1e-3))
    });
    let (mut scores, mut turns) = (Vec::new(), Vec::new());
    for strip in centres {
        let mut score = mean_response(strip);
        let mut turn = vec![0u8; side * side];
        for (t, tilt) in TILTS.iter().enumerate().skip(1) {
            if along.is_none() || strip.len() < 3 || !turning {
                break;
            }
            let turned: Vec<Point> = strip
                .iter()
                .enumerate()
                .map(|(k, &p)| p + sideways * (tilt * lever(k, strip.len())))
                .collect();
            let cost = TILT_COST * tilt.abs();
            for ((s, t0), r) in score.iter_mut().zip(&mut turn).zip(mean_response(&turned)) {
                if r - cost > *s {
                    (*s, *t0) = (r - cost, t as u8);
                }
            }
        }
        scores.push(score);
        turns.push(turn);
    }
    let mut gains = scores.clone();
    let subtract = |gain: &mut [f32], points: &[Point], weight: f32| {
        for (g, r) in gain.iter_mut().zip(mean_response(points)) {
            *g -= weight * r.max(0.0);
        }
    };
    for (gain, strip) in gains.iter_mut().zip(centres) {
        for (k, g) in gain.iter_mut().enumerate() {
            let (dx, dy) = ((k % side) as i32 - reach, (k / side) as i32 - reach);
            *g -= OFFSET_COST * (dx as f32).hypot(dy as f32);
        }
        if let Some(step) = along {
            let weight = 1.0 / strip.len() as f32;
            if open.first {
                subtract(gain, &[strip[0] - step], weight);
            }
            if open.last {
                subtract(gain, &[strip[strip.len() - 1] + step], weight);
            }
        }
    }
    if let Some(step) = across {
        let shifted =
            |strip: &[Point], by: Point| -> Vec<Point> { strip.iter().map(|&p| p + by).collect() };
        let last = centres.len() - 1;
        if open.before {
            subtract(&mut gains[0], &shifted(&centres[0], step * -1.0), 1.0);
        }
        if open.after {
            subtract(&mut gains[last], &shifted(&centres[last], step), 1.0);
        }
    }

    // A sharp fold moves the next strip by up to half a pitch at once.
    let step = if reach <= FOLD_REACH {
        reach
    } else {
        STRIP_STEP
    };
    // Forward: best sum up to each strip for each offset; then back along the best path
    let window = |values: &[f32], k: usize| -> (usize, f32) {
        let (i, j) = ((k % side) as i32, (k / side) as i32);
        let mut best = (k, f32::NEG_INFINITY);
        for y in (j - step).max(0)..=(j + step).min(side as i32 - 1) {
            for x in (i - step).max(0)..=(i + step).min(side as i32 - 1) {
                let at = y as usize * side + x as usize;
                let apart = (x - i).abs() + (y - j).abs();
                let value = values[at] - STEP_COST * apart as f32;
                if value > best.1 {
                    best = (at, value);
                }
            }
        }
        best
    };
    let mut sums: Vec<Vec<f32>> = Vec::with_capacity(gains.len());
    for gain in gains {
        let sum = match sums.last() {
            None => gain,
            Some(before) => gain
                .iter()
                .enumerate()
                .map(|(k, g)| g + window(before, k).1)
                .collect(),
        };
        sums.push(sum);
    }
    let mut fits = Vec::with_capacity(centres.len());
    let mut at = 0;
    for (k, sum) in sums.iter().enumerate().rev() {
        at = if k + 1 == sums.len() {
            (0..sum.len())
                .max_by(|&a, &b| sum[a].total_cmp(&sum[b]))
                .unwrap_or(0)
        } else {
            window(sum, at).0
        };
        let (i, j) = (at % side, at / side);
        // between the pixels: the top of a parabola through the neighbours
        let score = &scores[k];
        let top = |low: Option<f32>, mid: f32, high: Option<f32>| match (low, high) {
            (Some(l), Some(h)) if 2.0 * mid - l - h > 1e-6 => {
                (0.5 * (h - l) / (2.0 * mid - l - h)).clamp(-0.5, 0.5)
            }
            _ => 0.0,
        };
        let value = |i: usize, j: usize| (i < side && j < side).then(|| score[j * side + i]);
        let mid = score[at];
        let fx = top(value(i.wrapping_sub(1), j), mid, value(i + 1, j));
        let fy = top(value(i, j.wrapping_sub(1)), mid, value(i, j + 1));
        // The response was read at rounded centres: give back what rounding took.
        let strip = &centres[k];
        let rounding = strip.iter().fold(Point::default(), |sum, p| {
            sum + Point::new(p.x.round() - p.x, p.y.round() - p.y)
        }) * (1.0 / strip.len() as f32);
        fits.push(StripFit {
            offset: rounding
                + Point::new(i as f32 - reach as f32 + fx, j as f32 - reach as f32 + fy),
            tilt: sideways * TILTS[turns[k][at] as usize],
            score: mid,
        });
    }
    fits.reverse();
    let last = fits.len() - 1;
    let Some(step) = across.filter(|_| centres[0].len() >= 3) else {
        return (fits, 1.0);
    };
    let row = |fits: &[StripFit], strip: usize, by: Point| {
        let count = centres[strip].len();
        let found = |(k, &c): (usize, &Point)| {
            let p = c + fits[strip].at(k, count) + by;
            response.sample(p.x, p.y)
        };
        centres[strip].iter().enumerate().map(found).sum::<f32>() / count as f32
    };
    let own: Vec<f32> = fits.iter().map(|f| f.score).collect();
    let middle = omr_imaging::percentile(&own, 0.5);
    // Circles left out at one side and none under the other: the block is a row off. Next to
    // another block nothing can be said: its bubbles are there in any case.
    let slip = |fits: &[StripFit]| {
        let still = Point::default();
        let beyond = |open: bool, strip: usize, by: Point| {
            if open {
                row(fits, strip, by)
            } else {
                f32::NEG_INFINITY
            }
        };
        (
            beyond(open.before, 0, step * -1.0) - row(fits, last, still),
            beyond(open.after, last, step) - row(fits, 0, still),
        )
    };
    let (late, early) = slip(&fits);
    if late.max(early) > OFF_MARGIN * middle.max(0.02) {
        let by = if late > early { step * -1.0 } else { step };
        for strip in 0..=last {
            fits[strip].score = row(&fits, strip, by);
        }
        fits.iter_mut().for_each(|f| f.offset = f.offset + by);
    }
    let (late, early) = slip(&fits);
    let edge = if middle > 0.0 {
        -late.max(early) / middle.max(1e-3)
    } else {
        -1.0
    };
    (fits, edge.min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four columns of questions, laid over an empty photo
    fn fit_with(scores: [f32; 4]) -> (Template, impl Fn(&Template) -> GridFit) {
        let text = include_str!("../../../templates/tyt_v2.json");
        let template = Template::from_json(&serde_json::from_str(text).unwrap()).unwrap();
        let fit = move |template: &Template| {
            let photo = Pyramid::new(Gray::filled(600, 800, 200));
            let plane = Homography::shift(Point::default());
            let mut fit = Aligner::new(template).fixed(&photo, plane);
            let mut scores = scores.iter().flat_map(|s| [*s; 40]);
            for ((block, _), strip) in template.strips().zip(&mut fit.strips) {
                strip.score = 0.1;
                if block.values.len() == 5 {
                    strip.score = scores.next().unwrap();
                }
            }
            fit.score = mean_score(&fit.strips);
            fit
        };
        (template, fit)
    }

    #[test]
    fn a_column_between_the_circles_stands_out() {
        for (scores, faint) in [([0.1, 0.09, 0.07, 0.06], 0), ([0.1, 0.09, 0.04, 0.1], 1)] {
            let (template, fit) = fit_with(scores);
            let faint_blocks = Aligner::new(&template).faint_blocks(&fit(&template).strips);
            assert_eq!(faint_blocks.iter().filter(|f| **f).count(), faint);
        }
    }

    #[test]
    fn a_doubtful_phone_number_is_better_than_columns_between_the_circles() {
        let (template, fit) = fit_with([0.1; 4]);
        let good = fit(&template);
        let mut phone_off = fit(&template);
        let digits = template.blocks.iter().position(|b| b.values.len() == 10);
        phone_off.ends[digits.unwrap()] = -1.0;
        let (template, fit) = fit_with([0.04, 0.04, 0.1, 0.1]);
        let two_columns_faint = fit(&template);
        assert!(good.beats(&phone_off));
        assert!(phone_off.beats(&two_columns_faint));
        assert!(!two_columns_faint.beats(&phone_off));
    }

    #[test]
    fn a_block_with_two_places_that_fit_alike_is_doubted() {
        // circles in the other place, how far that is down in rows, circles here: doubted?
        for (circles, rows, own, doubted) in [
            (0.05, 1.0, 0.055, 4),
            (0.05, 0.1, 0.055, 0),
            (0.03, 1.0, 0.055, 0),
            (0.15, 1.0, 0.15, 0),
        ] {
            let (template, fit) = fit_with([circles; 4]);
            let mut other = fit(&template);
            for ((block, _), strip) in template.strips().zip(&mut other.strips) {
                if block.values.len() == 5 {
                    let pitch = block.strips[1].centres[0].y - block.strips[0].centres[0].y;
                    strip.offset.y += rows * pitch;
                }
            }
            let (_, fit) = fit_with([own; 4]);
            let mut best = fit(&template);
            best.score = own;
            best.compare(&[other.stand(&template)], &template);
            assert_eq!(best.astray.iter().filter(|a| **a).count(), doubted);
        }
    }

    #[test]
    fn a_fold_that_hides_a_row_shows() {
        // strips 0 to 9 a row too far up, the first one above the block
        let hidden = |k: usize| {
            if k < 10 {
                -0.02 * k as f32
            } else {
                0.4 / (k - 9) as f32
            }
        };
        let crease = |k: usize| if k == 10 { 0.4 } else { 0.0 };
        let strips = |first: f32| -> Vec<StripFit> {
            let score = |k| if k == 0 { first } else { 0.2 };
            let strip = |k| StripFit {
                offset: Point::default(),
                tilt: Point::default(),
                score: score(k),
            };
            (0..40).map(strip).collect()
        };
        let along = |by: &dyn Fn(usize) -> f32| (0..40).map(by).collect::<Vec<_>>();
        assert!(skips_a_row(&along(&hidden), &strips(0.05)));
        assert!(!skips_a_row(&along(&hidden), &strips(0.2)));
        assert!(!skips_a_row(&along(&crease), &strips(0.05)));
        assert!(!skips_a_row(&along(&|k| -hidden(k)), &strips(0.05)));
    }

    #[test]
    fn ruled_lines_show_strips_a_row_off() {
        let ruled = |lines: &[usize]| -> Vec<f32> {
            let dark = |k| if lines.contains(&k) { 0.4 } else { 0.05 };
            (0..39).map(dark).collect()
        };
        assert!(out_of_step(&ruled(&[4, 9, 14, 19, 24, 29, 34])).is_empty());
        assert!(out_of_step(&ruled(&[])).is_empty());
        assert!(out_of_step(&[0.4; 39]).is_empty());
        let uneven = [
            0.13, 0.17, 0.13, 0.25, 0.15, 0.12, 0.18, 0.23, 0.13, 0.12, 0.22, 0.13,
        ];
        assert!(out_of_step(&uneven.repeat(3)).is_empty());
        // creases that look like lines between the real ones
        assert!(out_of_step(&ruled(&[4, 9, 14, 19, 22, 24, 29, 31, 34])).is_empty());
        assert!(out_of_step(&ruled(&[4, 9, 14, 19, 24, 29, 33, 34])).is_empty());
        // strips 21 to 31 sit one row too far on: the lines come after a strip less
        let off = out_of_step(&ruled(&[4, 9, 14, 19, 23, 28, 34]));
        assert_eq!(off, [(22..32, 1)]);
        let off = out_of_step(&ruled(&[5, 9, 14, 19, 24, 29, 34]));
        assert_eq!(off, [(4..9, -1)]);
        // most of the block off
        let off = out_of_step(&ruled(&[0, 5, 10, 15, 20, 25, 29, 34]));
        assert_eq!(off, [(0..29, -1)]);
    }
}
