//! Rough positions of the sheet in a photo. They are only proposals: the printed bubbles
//! decide which one is right (`grid`).

use omr_imaging::{
    Gray, GrayF, Homography, Point, Pyramid, adaptive_ink, closing, convex_hull, correlate,
    gaussian, is_convex, polygon_area, reduce_polygon, regions, subtract_scaled,
};

use crate::grid::Placement;
use crate::template::{Locator, Template};

/// The 50 patterns of the ArUco dictionary 4X4_50, row by row, 1 is white
const ARUCO_4X4_50: [u16; 50] = [
    0xb532, 0x0f9a, 0x332d, 0x9946, 0x549e, 0x79cd, 0x9e2e, 0xc4f2, 0xfeda, 0xcf56, 0xf991, 0x11a7,
    0x0eb7, 0x2a0f, 0x24b1, 0x263e, 0x4665, 0x6600, 0x6c5e, 0x76af, 0x868b, 0xb02b, 0xccd5, 0xdd82,
    0xfe47, 0x9471, 0xace4, 0xa554, 0x2123, 0x346f, 0x4415, 0x57b2, 0x9ecf, 0xf0cb, 0x08ae, 0x0929,
    0x1875, 0x04ff, 0x0df6, 0x1c5a, 0x1718, 0x2a28, 0x328c, 0x38b2, 0x24e8, 0x2eeb, 0x2d3f, 0x4b64,
    0x502e, 0x5013,
];

/// Long side of the photo when looking for markers and frames
const SEARCH_LONG_SIDE: f32 = 1600.0;

/// A copy of the photo at search size, with the factor back to full size
pub struct SearchView {
    pub image: Gray,
    pub to_photo: f32,
}

impl SearchView {
    pub fn new(photo: &Pyramid) -> Self {
        let full = photo.full();
        let scale = SEARCH_LONG_SIDE / full.width.max(full.height) as f32;
        // small photos are enlarged at most twice: markers need a few pixels per cell
        let scale = scale.min(2.0);
        let size = |n: usize| ((n as f32 * scale).round() as usize).max(8);
        Self {
            image: full.resized(size(full.width), size(full.height)),
            to_photo: 1.0 / scale,
        }
    }

    fn photo(&self, p: Point) -> Point {
        Point::new(
            (p.x + 0.5) * self.to_photo - 0.5,
            (p.y + 0.5) * self.to_photo - 0.5,
        )
    }
}

/// An ArUco marker found in the photo
#[derive(Clone, Debug)]
pub struct Marker {
    pub id: usize,
    /// Clockwise from the marker's own top-left corner, in photo coordinates
    pub corners: [Point; 4],
}

/// Markers with a number below `count`. One number can be there several times: other sheets may
/// lie next to this one.
pub fn find_aruco(view: &SearchView, count: usize) -> Vec<Marker> {
    let plain = GrayF {
        width: view.image.width,
        height: view.image.height,
        data: view.image.data.iter().map(|&v| v as f32).collect(),
    };
    let mut found: Vec<Marker> = Vec::new();
    // Blur closes the white cells first: later passes sharpen more.
    for sigma in [0.0f32, 1.5, 3.0] {
        let sharp = if sigma > 0.0 {
            &subtract_scaled(&plain, &gaussian(&plain, sigma), 3.0)
        } else {
            &view.image
        };
        for (radius, offset) in [(20, 12.0), (9, 8.0)] {
            for region in regions(&adaptive_ink(sharp, radius, offset)) {
                let (w, h) = (region.width(), region.height());
                if w.min(h) < 9 || w.max(h) > 220 || w > 3 * h || h > 3 * w {
                    continue;
                }
                // border cells alone are 20 of 36
                if region.area * 4 < w * h {
                    continue;
                }
                let hull = convex_hull(&region.outline);
                let Some(quad) = reduce_polygon(&hull, 4) else {
                    continue;
                };
                if polygon_area(&hull) < 0.8 * polygon_area(&quad) {
                    continue;
                }
                let Some((id, corners)) = read_aruco(sharp, &quad) else {
                    continue;
                };
                let corners = corners.map(|p| view.photo(p));
                let size = corners[0].distance(corners[2]);
                let known = |m: &Marker| m.id == id && m.corners[0].distance(corners[0]) < size;
                if id < count && !found.iter().any(known) {
                    found.push(Marker { id, corners });
                }
            }
        }
        if different(&found) >= count {
            break;
        }
    }
    found
}

/// How many different numbers the markers have
pub fn different(found: &[Marker]) -> usize {
    let mut ids: Vec<usize> = found.iter().map(|m| m.id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.len()
}

fn read_aruco(image: &Gray, quad: &[Point]) -> Option<(usize, [Point; 4])> {
    let unit = [(0.0, 0.0), (6.0, 0.0), (6.0, 6.0), (0.0, 6.0)].map(|(x, y)| Point::new(x, y));
    let cells = Homography::fit(&unit, quad)?;
    let mut means = [0.0f32; 36];
    for (k, mean) in means.iter_mut().enumerate() {
        for i in 0..9 {
            let x = (k % 6) as f32 + 0.3 + 0.2 * (i % 3) as f32;
            let y = (k / 6) as f32 + 0.3 + 0.2 * (i / 3) as f32;
            let p = cells.apply(Point::new(x, y));
            *mean += image.sample(p.x, p.y) / 9.0;
        }
    }
    let border = |k: usize| !(1..5).contains(&(k % 6)) || !(1..5).contains(&(k / 6));
    let dark = (0..36)
        .filter(|&k| border(k))
        .map(|k| means[k])
        .sum::<f32>()
        / 20.0;
    let light = means.iter().copied().fold(0.0, f32::max);
    if light - dark < 25.0 {
        return None;
    }
    let middle = (dark + light) / 2.0;
    if (0..36).filter(|&k| border(k) && means[k] > middle).count() > 2 {
        return None;
    }
    let mut bits = [false; 16];
    for (k, bit) in bits.iter_mut().enumerate() {
        *bit = means[(k / 4 + 1) * 6 + k % 4 + 1] > middle;
    }
    for turn in 0..4 {
        let code = bits.iter().fold(0u16, |code, &b| code << 1 | b as u16);
        // the patterns differ in 4 bits or more: one wrong bit is still unique
        if let Some(id) = ARUCO_4X4_50
            .iter()
            .position(|known| (known ^ code).count_ones() <= 1)
        {
            let corner = |k: usize| quad[(k + turn) % 4];
            return Some((id, [corner(0), corner(1), corner(2), corner(3)]));
        }
        // the marker seen from its next corner
        let before = bits;
        for (k, bit) in bits.iter_mut().enumerate() {
            let (row, column) = (k / 4, k % 4);
            *bit = before[column * 4 + 3 - row];
        }
    }
    None
}

/// One rough position with a hint of how far it can be trusted
pub struct Proposal {
    pub plane: Homography,
    /// Enough numbered markers agree: the position is known to a fraction of a row
    pub trusted: bool,
}

impl Proposal {
    fn rough(plane: Homography) -> Self {
        Self {
            plane,
            trusted: false,
        }
    }
}

/// Position from the markers that were found (two or more)
pub fn from_aruco(found: &[Marker], printed: &[[Point; 4]]) -> Option<Proposal> {
    if found.len() < 2 {
        return None;
    }
    let (mut page, mut photo) = (Vec::new(), Vec::new());
    for marker in found {
        page.extend(printed.get(marker.id)?);
        photo.extend(marker.corners);
    }
    // a bent page is well off a plane
    let size = photo[0].distance(photo[1]).max(1.0);
    let (plane, agree) = omr_imaging::homography_ransac(&page, &photo, 0.25 * size, 300)?;
    Some(Proposal {
        plane,
        trusted: agree >= 16,
    })
}

/// Markers further than this many of their sides from where a flat page has them belong to
/// another sheet or were misread
const ANCHOR_REACH: f32 = 3.0;
/// With fewer the bend between them is a guess
const MIN_ANCHORS: usize = 6;

/// Where the corners of the markers are on the page and in the photo
pub fn anchors(found: &[Marker], template: &Template) -> Vec<(Point, Point)> {
    let Some(printed) = template.aruco() else {
        return Vec::new();
    };
    let Some(proposal) = from_aruco(found, printed) else {
        return Vec::new();
    };
    // how many of its sides a marker is from its place on a flat page
    let away = |marker: &Marker| {
        let expected = proposal.plane.apply(printed[marker.id][0]);
        expected.distance(marker.corners[0]) / marker.corners[0].distance(marker.corners[1])
    };
    let nearest = |id: usize| {
        let same = found.iter().filter(|m| m.id == id);
        same.min_by(|a, b| away(a).total_cmp(&away(b)))
            .filter(|m| away(m) < ANCHOR_REACH)
    };
    let used: Vec<&Marker> = (0..printed.len()).filter_map(nearest).collect();
    if used.len() < MIN_ANCHORS {
        return Vec::new();
    }
    used.iter()
        .flat_map(|m| printed[m.id].into_iter().zip(m.corners))
        .collect()
}

/// Whether a plane shows the page as a camera can: not mirrored, not folded over, of
/// some size and not squeezed beyond a steep view
fn believable(plane: &Homography, template: &Template, photo: &Gray) -> bool {
    let (w, h) = (template.width, template.height);
    let corners =
        [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| plane.apply(Point::new(x, y)));
    let turn = (corners[1].x - corners[0].x) * (corners[2].y - corners[1].y)
        - (corners[1].y - corners[0].y) * (corners[2].x - corners[1].x);
    if turn <= 0.0 || !is_convex(&corners) {
        return false;
    }
    let side = |a: usize, b: usize| corners[a].distance(corners[b]);
    let (across, down) = (
        (side(0, 1) + side(2, 3)) / (2.0 * w),
        (side(1, 2) + side(3, 0)) / (2.0 * h),
    );
    let photo_area = (photo.width * photo.height) as f32;
    let area = polygon_area(&corners);
    let ratio = across / down;
    area > 0.04 * photo_area && area < 6.0 * photo_area && (0.5..2.0).contains(&ratio)
}

/// Ink that may belong to the frame: how much darker than its surroundings it has to be, and
/// how wide the gaps between print are that count as ink, 0 to follow the lines instead
type FrameInk = (f32, usize);
const FRAME_INK: [FrameInk; 2] = [(12.0, 0), (6.0, 0)];
/// The same for photos in which nothing else was found: the table as one solid area shows its
/// corners even where its lines are pale or a crease, handwriting or a finger touches them
pub const SOLID_FRAME_INK: [FrameInk; 1] = [(3.0, 4)];
/// Anything narrower than twice this is no part of a solid table
const SOLID_REACH: usize = 12;

/// Positions in which the frame's corners lie on those of a large ruled box or sheet
/// edge, in every rotation
pub fn from_frame(
    view: &SearchView,
    template: &Template,
    frame: &[Point],
    inks: &[FrameInk],
) -> Vec<Proposal> {
    let mut proposals: Vec<(f32, Homography)> = Vec::new();
    // Print beside the frame may have run together with it: then both have the same four
    // sides around them.
    let mut print = frame.to_vec();
    print.extend(template.strips().flat_map(|(_, strip)| &strip.centres));
    let around = reduce_polygon(&convex_hull(&print), 4).unwrap_or_default();
    // half size is enough for boxes and joins broken lines
    let image = view.image.halved();
    let (w, h) = (image.width as f32, image.height as f32);
    for &(offset, gap) in inks {
        let ink = adaptive_ink(&image, 12, offset);
        let (mask, fullest, most) = if gap > 0 {
            (opening(&closing(&ink, gap), SOLID_REACH), 1.0, 3)
        } else {
            (widen(&ink), 0.85, 4)
        };
        let mut boxes: Vec<_> = regions(&mask)
            .into_iter()
            .filter(|r| {
                let (rw, rh) = (r.width() as f32, r.height() as f32);
                rw * rh > 0.06 * w * h && r.area as f32 <= fullest * rw * rh
            })
            .collect();
        boxes.sort_by_key(|r| std::cmp::Reverse(r.width() * r.height()));
        for found in boxes.iter().take(most) {
            let hull = convex_hull(&found.outline);
            let shapes = [frame, &around];
            for shape in &shapes[..if gap > 0 { 2 } else { 1 }] {
                let Some(corners) = reduce_polygon(&hull, shape.len()) else {
                    continue;
                };
                let corners: Vec<Point> = corners
                    .iter()
                    .map(|p| view.photo(Point::new(p.x * 2.0 + 0.5, p.y * 2.0 + 0.5)))
                    .collect();
                for turn in 0..corners.len() {
                    let mut turned = corners.clone();
                    turned.rotate_left(turn);
                    let Some(plane) = Homography::fit(shape, &turned) else {
                        continue;
                    };
                    // five corners do not fit any perspective exactly: the right rotation
                    // misses least
                    let miss = shape
                        .iter()
                        .zip(&turned)
                        .map(|(a, b)| plane.apply(*a).distance(*b))
                        .fold(0.0, f32::max);
                    let size = polygon_area(&turned).sqrt();
                    if miss < 0.06 * size {
                        proposals.push((miss / size, plane));
                    }
                }
            }
        }
    }
    let photo_size = Gray::filled((view.image.width as f32 * view.to_photo) as usize, 1, 0);
    let photo = Gray {
        height: (view.image.height as f32 * view.to_photo) as usize,
        ..photo_size
    };
    proposals.retain(|(_, plane)| believable(plane, template, &photo));
    proposals.sort_by(|a, b| a.0.total_cmp(&b.0));
    proposals
        .into_iter()
        .map(|(_, plane)| Proposal::rough(plane))
        .collect()
}

/// Removes set pixels from places narrower than `2 * radius + 1`
fn opening(mask: &Gray, radius: usize) -> Gray {
    let inverted = |m: &Gray| Gray {
        data: m.data.iter().map(|&v| 1 - v).collect(),
        ..m.clone()
    };
    inverted(&closing(&inverted(mask), radius))
}

/// Set pixels grown by one in all directions: closes hairline gaps
fn widen(mask: &Gray) -> Gray {
    let grow = |m: &Gray| {
        let mut out = m.clone();
        for (row, source) in out
            .data
            .chunks_exact_mut(m.width)
            .zip(m.data.chunks_exact(m.width))
        {
            for x in 0..m.width {
                let left = x.saturating_sub(1);
                let right = (x + 1).min(m.width - 1);
                row[x] = source[left] | source[x] | source[right];
            }
        }
        out
    };
    grow(&grow(mask).transposed()).transposed()
}

/// The paper as the largest bright four-cornered area, in every rotation
pub fn from_paper(view: &SearchView, template: &Template) -> Vec<Proposal> {
    let mut small = view.image.clone();
    while small.width.max(small.height) > 500 {
        small = small.halved();
    }
    let ratio = view.image.width as f32 / small.width as f32;
    let area = (small.width * small.height) as f32;
    let mut best: Option<(f32, Vec<Point>)> = None;
    // print on the paper is thin: close it before looking for bright areas
    let closed = closing(&small, 6);
    let mut levels: Vec<f32> = [0.3, 0.45, 0.6, 0.75]
        .map(|share| {
            let values: Vec<f32> = closed.data.iter().step_by(7).map(|&v| v as f32).collect();
            omr_imaging::percentile(&values, share)
        })
        .to_vec();
    levels.push(otsu(&closed));
    for level in levels {
        let mask = Gray {
            data: closed
                .data
                .iter()
                .map(|&v| (v as f32 > level) as u8)
                .collect(),
            ..closed.clone()
        };
        for region in regions(&mask) {
            if (region.area as f32) < 0.12 * area {
                continue;
            }
            let hull = convex_hull(&region.outline);
            let size = polygon_area(&hull);
            let Some(quad) = reduce_polygon(&hull, 4) else {
                continue;
            };
            let quad_area = polygon_area(&quad);
            if size > 0.97 * area || size < 0.88 * quad_area {
                continue;
            }
            let contrast = edge_contrast(&closed, &quad);
            let fullness = region.area as f32 / quad_area;
            let score = contrast * fullness * (quad_area / area).sqrt();
            if contrast > 12.0 && best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, quad));
            }
        }
    }
    let Some((_, quad)) = best else {
        return Vec::new();
    };
    let quad: Vec<Point> = quad
        .iter()
        .map(|p| {
            view.photo(Point::new(
                (p.x + 0.5) * ratio - 0.5,
                (p.y + 0.5) * ratio - 0.5,
            ))
        })
        .collect();
    corner_proposals(&quad, template)
}

/// How much brighter it is just inside the corners' outline than just outside; sides along
/// the photo's own edge count as none
fn edge_contrast(image: &Gray, quad: &[Point]) -> f32 {
    const STEPS: usize = 24;
    const AWAY: f32 = 4.0;
    let middle = quad.iter().fold(Point::default(), |sum, &p| sum + p) * (1.0 / quad.len() as f32);
    let (w, h) = (image.width as f32, image.height as f32);
    let mut sum = 0.0;
    for (k, &a) in quad.iter().enumerate() {
        let b = quad[(k + 1) % quad.len()];
        let side = b - a;
        let mut out = Point::new(side.y, -side.x) * (AWAY / side.x.hypot(side.y).max(1.0));
        let away = a + side * 0.5 - middle;
        if out.x * away.x + out.y * away.y < 0.0 {
            out = out * -1.0;
        }
        for step in 0..STEPS {
            let p = a + side * ((step as f32 + 0.5) / STEPS as f32);
            let (inner, outer) = (p - out, p + out);
            if outer.x >= 0.0 && outer.y >= 0.0 && outer.x < w && outer.y < h {
                sum += image.sample(inner.x, inner.y) - image.sample(outer.x, outer.y);
            }
        }
    }
    sum / (STEPS * quad.len()) as f32
}

/// Threshold that splits the values into the two most distinct groups
fn otsu(image: &Gray) -> f32 {
    let mut counts = [0f64; 256];
    image.data.iter().for_each(|&v| counts[v as usize] += 1.0);
    let n = image.data.len() as f64;
    let total: f64 = counts.iter().enumerate().map(|(v, c)| v as f64 * c).sum();
    let (mut below, mut sum, mut best) = (0.0, 0.0, (0.0, 127));
    for (v, count) in counts.iter().enumerate() {
        below += count;
        sum += v as f64 * count;
        if below == 0.0 || below == n {
            continue;
        }
        let gap = sum / below - (total - sum) / (n - below);
        let spread = below * (n - below) * gap * gap;
        if spread > best.0 {
            best = (spread, v);
        }
    }
    best.1 as f32
}

const TURNABLE_STRIPS: usize = 30;

/// Page corners on the four given ones, upright rotation first
fn corner_proposals(quad: &[Point], template: &Template) -> Vec<Proposal> {
    let (w, h) = (template.width - 1.0, template.height - 1.0);
    let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
    let start = (0..quad.len())
        .min_by(|&a, &b| (quad[a].x + quad[a].y).total_cmp(&(quad[b].x + quad[b].y)))
        .unwrap_or(0);
    // Upright; then lying on a side or upside down, unless the sheet has so few rows that
    // it looks alike from all sides
    let turns = if template.strips().count() < TURNABLE_STRIPS {
        &[0][..]
    } else {
        &[0, 2, 1, 3]
    };
    turns
        .iter()
        .filter_map(|turn| {
            let mut corners = quad.to_vec();
            corners.rotate_left((start + turn) % 4);
            Homography::fit(&page, &corners).map(Proposal::rough)
        })
        .collect()
}

struct Peak {
    score: f32,
    centre: Point,
    size: f32,
}

/// Weakest match worth a closer look, and how many are looked at
const COARSE_MATCH: f32 = 0.25;
const MAX_CANDIDATES: usize = 400;

/// The image divided by the light around each place
fn even_light(image: &Gray) -> GrayF {
    let values = GrayF {
        width: image.width,
        height: image.height,
        data: image.data.iter().map(|&v| v as f32).collect(),
    };
    let around = omr_imaging::box_mean(&values, image.width / 12);
    GrayF {
        data: values
            .data
            .iter()
            .zip(&around.data)
            .map(|(v, p)| v / p.max(1.0))
            .collect(),
        ..values
    }
}

/// Places that look like the corner marker, best first, in search view coordinates
fn find_markers(
    view: &SearchView,
    marker: &Gray,
    width_ratio: Option<f32>,
    threshold: f32,
) -> Vec<Peak> {
    // Candidates at half the search size, where even small rings are still apart; the full
    // size then tells markers from printed bubbles and letters.
    let image = view.image.halved();
    let flat = even_light(&image);
    let fine = even_light(&view.image);
    let expected = image.width.min(image.height) as f32 / width_ratio.unwrap_or(17.0);
    let mut peaks: Vec<Peak> = Vec::new();
    let mut factor = 0.4;
    while factor <= 1.4 {
        let size = expected * factor;
        factor *= 1.18;
        let pattern_size = size.round() as usize;
        if pattern_size < 7 {
            continue;
        }
        let Some(scores) = correlate(&flat, &pattern(marker, pattern_size)) else {
            continue;
        };
        let half = pattern_size as f32 / 2.0 - 0.5;
        // local maxima only
        let reach = pattern_size / 2;
        let mut found: Vec<(f32, usize, usize)> = Vec::new();
        for y in 0..scores.height {
            for (x, &s) in scores.row(y).iter().enumerate() {
                if s >= COARSE_MATCH {
                    found.push((s, x, y));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut taken: Vec<(usize, usize)> = Vec::new();
        for (score, x, y) in found {
            if taken
                .iter()
                .any(|t| t.0.abs_diff(x) <= reach && t.1.abs_diff(y) <= reach)
            {
                continue;
            }
            taken.push((x, y));
            peaks.push(Peak {
                score,
                centre: Point::new(x as f32 + half, y as f32 + half),
                size,
            });
            if taken.len() == 80 {
                break;
            }
        }
    }
    peaks.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut best: Vec<Peak> = Vec::new();
    for peak in peaks {
        if best
            .iter()
            .all(|b| b.centre.distance(peak.centre) > 0.6 * b.size)
        {
            best.push(peak);
        }
        if best.len() == MAX_CANDIDATES {
            break;
        }
    }
    for peak in &mut best {
        peak.centre = Point::new(peak.centre.x * 2.0 + 0.5, peak.centre.y * 2.0 + 0.5);
        peak.size *= 2.0;
        refine(&fine, marker, peak);
    }
    best.retain(|p| p.score >= threshold);
    best.sort_by(|a, b| b.score.total_cmp(&a.score));
    best
}

/// Page corners on the four best matching copies of the corner marker
pub fn from_corner_markers(
    view: &SearchView,
    template: &Template,
    marker: &Gray,
    width_ratio: Option<f32>,
    threshold: f32,
) -> Vec<Proposal> {
    let mut best = find_markers(view, marker, width_ratio, threshold);
    best.truncate(BEST_MARKERS);
    let mut quads: Vec<(f32, Vec<Point>)> = Vec::new();
    let n = best.len();
    for a in 0..n {
        for b in a + 1..n {
            for c in b + 1..n {
                for d in c + 1..n {
                    let four = [&best[a], &best[b], &best[c], &best[d]];
                    let score = four.iter().map(|p| p.score).sum::<f32>() / 4.0;
                    if score < threshold.max(0.4) {
                        continue;
                    }
                    let hull = convex_hull(&four.map(|p| p.centre));
                    if hull.len() != 4 || !marker_page(&hull, &four, template, width_ratio) {
                        continue;
                    }
                    quads.push((score, hull));
                }
            }
        }
    }
    quads.sort_by(|a, b| b.0.total_cmp(&a.0));
    let whole = quads.iter().take(3).flat_map(|(_, quad)| {
        let quad: Vec<Point> = quad.iter().map(|&p| view.photo(p)).collect();
        corner_proposals(&quad, template)
    });
    whole.collect()
}

const BEST_MARKERS: usize = 12;
/// Weaker matches, among which only the missing corners of a page are looked for
const MORE_MARKERS: usize = 40;
/// How far a missing corner may be from where two or three others put it, in page widths
const CORNER_REACH: f32 = 0.2;
/// A page may be turned this much against the photo: cosine
const UPRIGHT: f32 = 0.7;
const MAX_PAGES: usize = 24;
/// From the edges of the paper to the markers, in distances between the markers, and how well
/// a marker close to there has to match
const PAPER_MARGIN: (f32, f32) = (0.045, 0.08);
const PAPER_MATCH: f32 = 0.4;
/// How far a marker may be from the corner it proves, in page widths: a printed row is 0.021
const SEEN_REACH: f32 = 0.03;

/// Rough positions, and all places that look like a marker
pub struct Pages {
    pub planes: Vec<Homography>,
    markers: Vec<Point>,
}

impl Pages {
    /// Corners of the page with something like a marker on them
    pub fn corners_seen(&self, placement: &Placement, template: &Template) -> usize {
        let (w, h) = (template.width - 1.0, template.height - 1.0);
        let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
            .map(|(x, y)| placement.to_photo(Point::new(x, y)));
        let reach = SEEN_REACH * corners[0].distance(corners[1]);
        let seen = |c: &&Point| self.markers.iter().any(|m| m.distance(**c) < reach);
        corners.iter().filter(seen).count()
    }
}

/// Positions for a sheet of which not all four markers can be seen: they may be folded over,
/// covered, cut off or in a shadow. Any two that are as far apart as two corners of a page put it
/// down roughly; markers close to the other corners then make it exact. `near` are positions tried
/// before that nearly fitted.
pub fn from_some_markers(
    view: &SearchView,
    template: &Template,
    marker: &Gray,
    width_ratio: Option<f32>,
    threshold: f32,
    near: &[Homography],
) -> Pages {
    let mut all = find_markers(view, marker, width_ratio, threshold);
    all.truncate(MORE_MARKERS);
    let best = &all[..all.len().min(BEST_MARKERS)];
    let (w, h) = (template.width - 1.0, template.height - 1.0);
    let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
    // the markers lie a little inside the paper
    let inside = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .map(|(x, y)| Point::new(x * PAPER_MARGIN.0 * w, y * PAPER_MARGIN.1 * h));
    let margin = Homography::fit(&page, &[0, 1, 2, 3].map(|k| page[k] + inside[k]));
    let paper = margin.and_then(|m| Some(from_paper(view, template).first()?.plane.after(&m)));
    let snapped = near
        .iter()
        .map(|plane| snap_to_markers(view, template, best, plane, SURE_MATCH))
        .chain(paper.iter().map(|plane| {
            snap_to_markers(view, template, best, plane, PAPER_MATCH)
                .or(Some(Proposal::rough(*plane)))
        }))
        .flatten()
        .map(|p| p.plane);
    let ratio = width_ratio.unwrap_or(17.0);
    let mut pages: Vec<(f32, [Point; 4])> = Vec::new();
    for (i, a) in best.iter().enumerate() {
        for b in best.iter().skip(i + 1) {
            for (from, to) in [(0, 1), (3, 2), (0, 3), (1, 2), (0, 2), (1, 3)] {
                for (a, b) in [(a, b), (b, a)] {
                    let (printed, seen) = (page[to] - page[from], b.centre - a.centre);
                    let length = printed.x.hypot(printed.y);
                    let scale = seen.x.hypot(seen.y) / length;
                    let turned = (printed.x * seen.x + printed.y * seen.y) / (length * length);
                    let size = (a.size + b.size) / 2.0;
                    if turned < UPRIGHT * scale
                        || !(0.6..1.6).contains(&(size * ratio / (scale * w)))
                    {
                        continue;
                    }
                    let slant = (printed.x * seen.y - printed.y * seen.x) / (length * length);
                    let place = |p: Point| {
                        let p = p - page[from];
                        a.centre
                            + Point::new(turned * p.x - slant * p.y, slant * p.x + turned * p.y)
                    };
                    let mut corners = page.map(place);
                    let mut known = [false; 4];
                    (known[from], known[to]) = (true, true);
                    let mut score = a.score + b.score;
                    // the corner beside both known ones first: with three the last is a guess
                    // that needs no more than parallel sides
                    for _ in 0..2 {
                        let found = (0..4)
                            .filter(|&k| !known[k])
                            .filter_map(|k| {
                                all.iter()
                                    .map(|m| (m, m.centre.distance(corners[k]) / (scale * w)))
                                    .filter(|(m, off)| {
                                        *off < CORNER_REACH && (0.6..1.6).contains(&(m.size / size))
                                    })
                                    .map(|(m, off)| (m.score - off, k, m))
                                    .max_by(|a, b| a.0.total_cmp(&b.0))
                            })
                            .max_by(|a, b| a.0.total_cmp(&b.0));
                        let Some((_, k, m)) = found else { break };
                        (corners[k], known[k]) = (m.centre, true);
                        score += m.score;
                        if let (3, Some(last)) = (
                            known.iter().filter(|k| **k).count(),
                            known.iter().position(|k| !k),
                        ) {
                            corners[last] = corners[(last + 1) % 4] + corners[(last + 3) % 4]
                                - corners[(last + 2) % 4];
                        }
                    }
                    if is_convex(&corners)
                        && !pages
                            .iter()
                            .any(|(_, p)| p.iter().zip(&corners).all(|(p, c)| p.distance(*c) < 2.0))
                    {
                        pages.push((score, corners));
                    }
                }
            }
        }
    }
    pages.sort_by(|a, b| b.0.total_cmp(&a.0));
    let pages = pages
        .iter()
        .take(MAX_PAGES)
        .filter_map(|(_, corners)| Homography::fit(&page, &corners.map(|p| view.photo(p))));
    Pages {
        planes: snapped.chain(pages).collect(),
        markers: all.iter().map(|m| view.photo(m.centre)).collect(),
    }
}

/// A marker this well matched is one; one this far from where a page nearly fits, in
/// page widths, may still be its corner
const SURE_MATCH: f32 = 0.7;
const SNAP_REACH: f32 = 0.12;

/// A position that nearly fits, with its corners moved onto the markers close to them:
/// for sheets of which only some markers are visible
fn snap_to_markers(
    view: &SearchView,
    template: &Template,
    markers: &[Peak],
    plane: &Homography,
    least: f32,
) -> Option<Proposal> {
    let (w, h) = (template.width - 1.0, template.height - 1.0);
    let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Point::new(x, y));
    let corners = page.map(|p| plane.apply(p));
    let reach = SNAP_REACH * corners[0].distance(corners[1]);
    let mut snapped = 0;
    let moved = corners.map(|corner| {
        let nearest = markers
            .iter()
            .filter(|m| m.score >= least)
            .map(|m| view.photo(m.centre))
            .min_by(|a, b| a.distance(corner).total_cmp(&b.distance(corner)))
            .filter(|m| m.distance(corner) < reach);
        snapped += nearest.is_some() as usize;
        nearest.unwrap_or(corner)
    });
    (snapped > 0)
        .then(|| Homography::fit(&page, &moved).map(Proposal::rough))
        .flatten()
}

/// Whether four markers are the corners of one page: opposite sides alike, the proportions
/// of the page and markers as large as they should be
fn marker_page(
    quad: &[Point],
    markers: &[&Peak; 4],
    template: &Template,
    width_ratio: Option<f32>,
) -> bool {
    let side = |k: usize| quad[k].distance(quad[(k + 1) % 4]);
    let alike = |a: f32, b: f32| a / b < 1.8 && b / a < 1.8;
    if !alike(side(0), side(2)) || !alike(side(1), side(3)) {
        return false;
    }
    let (one, other) = ((side(0) + side(2)) / 2.0, (side(1) + side(3)) / 2.0);
    let ratio = one.max(other) / one.min(other);
    let page = template.width.max(template.height) / template.width.min(template.height);
    if !alike(ratio, page) {
        return false;
    }
    let width = if template.width <= template.height {
        one.min(other)
    } else {
        one.max(other)
    };
    let (mut least, mut most) = (f32::INFINITY, 0.0f32);
    for m in markers {
        least = least.min(m.size);
        most = most.max(m.size);
    }
    let mean = markers.iter().map(|m| m.size).sum::<f32>() / 4.0;
    most / least < 1.7 && width_ratio.is_none_or(|r| (0.5..2.0).contains(&(mean * r / width)))
}

fn pattern(marker: &Gray, size: usize) -> GrayF {
    let small = marker.resized(size, size);
    GrayF {
        width: size,
        height: size,
        data: small.data.iter().map(|&v| v as f32 / 255.0).collect(),
    }
}

/// Finds a match again at sizes in between, close to where it was
fn refine(image: &GrayF, marker: &Gray, peak: &mut Peak) {
    let mut best = (0.0f32, peak.centre, peak.size);
    for factor in [0.92, 1.0, 1.08] {
        let size = (peak.size * factor).round() as usize;
        let half = size as f32 / 2.0 - 0.5;
        let margin = 4;
        let left = (peak.centre.x - half) as isize - margin;
        let top = (peak.centre.y - half) as isize - margin;
        let span = size + 2 * margin as usize;
        let window = GrayF::from_fn(span, span, |x, y| {
            let x = (left + x as isize).clamp(0, image.width as isize - 1);
            let y = (top + y as isize).clamp(0, image.height as isize - 1);
            image.get(x as usize, y as usize)
        });
        let Some(scores) = correlate(&window, &pattern(marker, size)) else {
            continue;
        };
        for y in 0..scores.height {
            for (x, &s) in scores.row(y).iter().enumerate() {
                if s > best.0 {
                    let centre = Point::new(
                        (left + x as isize) as f32 + half,
                        (top + y as isize) as f32 + half,
                    );
                    best = (s, centre, size as f32);
                }
            }
        }
    }
    if best.0 > 0.0 {
        (peak.score, peak.centre, peak.size) = best;
    }
}

/// The photo is the page: a scan
pub fn whole_photo(photo: &Gray, template: &Template) -> Proposal {
    Proposal::rough(Homography::scale(
        photo.width as f64 / template.width as f64,
        photo.height as f64 / template.height as f64,
    ))
}

/// Proposals of one locator
pub fn propose(
    locator: &Locator,
    view: &SearchView,
    template: &Template,
    marker: Option<&Gray>,
    aruco: &[Marker],
) -> Vec<Proposal> {
    match locator {
        Locator::Aruco(printed) => from_aruco(aruco, printed).into_iter().collect(),
        Locator::TableFrame(frame) => from_frame(view, template, frame, &FRAME_INK),
        Locator::CornerMarkers {
            width_ratio,
            threshold,
        } => marker.map_or_else(Vec::new, |marker| {
            from_corner_markers(view, template, marker, *width_ratio, *threshold)
        }),
        Locator::Paper => from_paper(view, template),
    }
}
