use crate::{Gray, Point};

/// A connected group of set pixels
#[derive(Clone, Debug)]
pub struct Region {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
    pub area: usize,
    /// First and last pixel of the group in every row it touches: enough for its hull
    pub outline: Vec<Point>,
}

impl Region {
    pub fn width(&self) -> usize {
        self.right - self.left + 1
    }

    pub fn height(&self) -> usize {
        self.bottom - self.top + 1
    }
}

/// Groups of non-zero pixels that touch, corners included
pub fn regions(mask: &Gray) -> Vec<Region> {
    struct Run {
        start: usize,
        end: usize,
        y: usize,
    }
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let (mut runs, mut parent): (Vec<Run>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut above = 0..0;
    for y in 0..mask.height {
        let first = runs.len();
        let row = mask.row(y);
        let mut x = 0;
        let mut candidate = above.start;
        while let Some(offset) = row[x..].iter().position(|&v| v != 0) {
            let start = x + offset;
            let end = row[start..]
                .iter()
                .position(|&v| v == 0)
                .map_or(mask.width, |n| start + n)
                - 1;
            let id = runs.len();
            parent.push(id);
            while candidate < above.end && runs[candidate].end + 1 < start {
                candidate += 1;
            }
            let mut touching = candidate;
            while touching < above.end && runs[touching].start <= end + 1 {
                let (a, b) = (root(&mut parent, touching), root(&mut parent, id));
                parent[a.max(b)] = a.min(b);
                touching += 1;
            }
            runs.push(Run { start, end, y });
            x = end + 1;
            if x >= mask.width {
                break;
            }
        }
        above = first..runs.len();
    }
    let mut slot = vec![usize::MAX; runs.len()];
    let mut found: Vec<Region> = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let r = root(&mut parent, i);
        if slot[r] == usize::MAX {
            slot[r] = found.len();
            found.push(Region {
                left: run.start,
                top: run.y,
                right: run.end,
                bottom: run.y,
                area: 0,
                outline: Vec::new(),
            });
        }
        let region = &mut found[slot[r]];
        region.left = region.left.min(run.start);
        region.right = region.right.max(run.end);
        region.bottom = run.y;
        region.area += run.end - run.start + 1;
        region
            .outline
            .push(Point::new(run.start as f32, run.y as f32));
        region
            .outline
            .push(Point::new(run.end as f32, run.y as f32));
    }
    found
}

fn cross(o: Point, a: Point, b: Point) -> f32 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// Convex hull, clockwise on screen (y grows downwards), without points on its edges
pub fn convex_hull(points: &[Point]) -> Vec<Point> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let mut hull: Vec<Point> = Vec::new();
    for pass in 0..2 {
        let base = hull.len();
        let mut add = |p: Point| {
            while hull.len() >= base + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        };
        if pass == 0 {
            sorted.iter().copied().for_each(&mut add);
        } else {
            sorted.iter().rev().copied().for_each(&mut add);
        }
        hull.pop();
    }
    hull
}

/// Area of a polygon (positive whatever its direction)
pub fn polygon_area(corners: &[Point]) -> f32 {
    let n = corners.len();
    let twice: f64 = (0..n)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % n]);
            a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
        })
        .sum();
    (twice / 2.0).abs() as f32
}

/// A convex polygon with `corners` corners around a hull: edges are removed one by one,
/// each time the one whose neighbours meet closest outside it. A rounded or torn corner
/// thus comes back as the point where its two sides would meet.
pub fn reduce_polygon(hull: &[Point], corners: usize) -> Option<Vec<Point>> {
    let mut polygon = hull.to_vec();
    while polygon.len() > corners.max(3) {
        let n = polygon.len();
        let mut best: Option<(f32, usize, Point)> = None;
        for i in 0..n {
            let (a, b) = (polygon[(i + n - 1) % n], polygon[i]);
            let (c, d) = (polygon[(i + 1) % n], polygon[(i + 2) % n]);
            // where line a-b meets line d-c, beyond b and beyond c
            let (u, v) = (b - a, c - d);
            let denominator = u.x * v.y - u.y * v.x;
            if denominator.abs() < 1e-6 {
                continue;
            }
            let w = d - a;
            let t = (w.x * v.y - w.y * v.x) / denominator;
            let s = (w.x * u.y - w.y * u.x) / denominator;
            if t < 1.0 || s < 1.0 {
                continue;
            }
            let meet = a + u * t;
            let added = polygon_area(&[b, meet, c]);
            if best.is_none_or(|(least, _, _)| added < least) {
                best = Some((added, i, meet));
            }
        }
        let (_, i, meet) = best?;
        polygon[i] = meet;
        polygon.remove((i + 1) % n);
    }
    (polygon.len() == corners).then_some(polygon)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn regions_join_diagonals_and_late_merges() {
        // a U shape, a diagonal pair and a lone pixel
        let art = ["#...#..#", "#...#...", "#####.#.", ".......#"];
        let mask = Gray::from_fn(8, 4, |x, y| (art[y].as_bytes()[x] == b'#') as u8);
        let mut areas: Vec<usize> = regions(&mask).iter().map(|r| r.area).collect();
        areas.sort_unstable();
        assert_eq!(areas, [1, 2, 9]);
    }

    #[test]
    fn a_torn_corner_is_rebuilt() {
        let hull = [(0., 0.), (90., 0.), (100., 12.), (100., 100.), (0., 100.)]
            .map(|(x, y)| Point::new(x, y));
        let quad = reduce_polygon(&hull, 4).unwrap();
        assert!(
            quad.iter()
                .any(|p| p.distance(Point::new(100.0, 0.0)) < 0.01)
        );
        assert!(reduce_polygon(&quad[..3], 4).is_none());
    }

    proptest! {
        #[test]
        fn hull_contains_all_points(raw in proptest::collection::vec((0i32..50, 0i32..50), 3..40)) {
            let points: Vec<Point> = raw.iter().map(|&(x, y)| Point::new(x as f32, y as f32)).collect();
            let hull = convex_hull(&points);
            if hull.len() >= 3 {
                prop_assert!(crate::is_convex(&hull));
                for p in &points {
                    for i in 0..hull.len() {
                        prop_assert!(cross(hull[i], hull[(i + 1) % hull.len()], *p) >= -1e-3);
                    }
                }
            }
        }
    }
}
