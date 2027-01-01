/// A position in an image; pixel centres are whole numbers
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

impl std::ops::Add for Point {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }
}

impl std::ops::Sub for Point {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }
}

impl std::ops::Mul<f32> for Point {
    type Output = Self;
    fn mul(self, k: f32) -> Self {
        Self::new(self.x * k, self.y * k)
    }
}

/// Solves `a x = b` (n equations, row order) by elimination with pivoting; `None` when singular.
pub fn solve(mut a: Vec<f64>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for column in 0..n {
        let pivot = (column..n)
            .max_by(|&i, &j| a[i * n + column].abs().total_cmp(&a[j * n + column].abs()))?;
        if a[pivot * n + column].abs() < 1e-12 {
            return None;
        }
        if pivot != column {
            for k in 0..n {
                a.swap(pivot * n + k, column * n + k);
            }
            b.swap(pivot, column);
        }
        for row in column + 1..n {
            let factor = a[row * n + column] / a[column * n + column];
            if factor != 0.0 {
                for k in column..n {
                    a[row * n + k] -= factor * a[column * n + k];
                }
                b[row] -= factor * b[column];
            }
        }
    }
    for row in (0..n).rev() {
        let known: f64 = (row + 1..n).map(|k| a[row * n + k] * b[k]).sum();
        b[row] = (b[row] - known) / a[row * n + row];
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// Least squares: coefficients `c` that minimise `|terms * c - target|` over all rows.
/// A small ridge keeps poorly covered terms near zero.
pub fn fit_linear<const N: usize>(
    rows: impl Iterator<Item = ([f64; N], f64)>,
    ridge: f64,
) -> Option<[f64; N]> {
    let (mut a, mut b) = (vec![0.0; N * N], vec![0.0; N]);
    for (terms, target) in rows {
        for i in 0..N {
            for j in 0..N {
                a[i * N + j] += terms[i] * terms[j];
            }
            b[i] += terms[i] * target;
        }
    }
    for i in 0..N {
        a[i * N + i] += ridge;
    }
    solve(a, b)?.try_into().ok()
}

/// A projective map of the plane
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub [f64; 9]);

impl Homography {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    pub fn shift(by: Point) -> Self {
        Self([1.0, 0.0, by.x as f64, 0.0, 1.0, by.y as f64, 0.0, 0.0, 1.0])
    }

    pub fn scale(x: f64, y: f64) -> Self {
        Self([x, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 1.0])
    }

    /// The map that takes each `from` point closest to its `to` point (4 or more pairs)
    pub fn fit(from: &[Point], to: &[Point]) -> Option<Self> {
        if from.len() < 4 || from.len() != to.len() {
            return None;
        }
        // Normalising both sides keeps the equations well conditioned.
        let (na, nb) = (normaliser(from)?, normaliser(to)?);
        let rows = from.iter().zip(to).flat_map(|(&p, &q)| {
            let (p, q) = (na.apply64(p), nb.apply64(q));
            [
                ([p.0, p.1, 1.0, 0.0, 0.0, 0.0, -q.0 * p.0, -q.0 * p.1], q.0),
                ([0.0, 0.0, 0.0, p.0, p.1, 1.0, -q.1 * p.0, -q.1 * p.1], q.1),
            ]
        });
        let c = fit_linear::<8>(rows, 0.0)?;
        let core = Self([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], 1.0]);
        Some(nb.inverse()?.after(&core.after(&na)))
    }

    fn apply64(&self, p: Point) -> (f64, f64) {
        let m = &self.0;
        let (x, y) = (p.x as f64, p.y as f64);
        let w = m[6] * x + m[7] * y + m[8];
        (
            (m[0] * x + m[1] * y + m[2]) / w,
            (m[3] * x + m[4] * y + m[5]) / w,
        )
    }

    #[inline]
    pub fn apply(&self, p: Point) -> Point {
        let (x, y) = self.apply64(p);
        Point::new(x as f32, y as f32)
    }

    /// `self` applied after `first`
    pub fn after(&self, first: &Self) -> Self {
        let (a, b) = (&self.0, &first.0);
        let mut m = [0.0; 9];
        for r in 0..3 {
            for c in 0..3 {
                m[r * 3 + c] = (0..3).map(|k| a[r * 3 + k] * b[k * 3 + c]).sum();
            }
        }
        Self(m)
    }

    pub fn inverse(&self) -> Option<Self> {
        let m = &self.0;
        let c = [
            m[4] * m[8] - m[5] * m[7],
            m[2] * m[7] - m[1] * m[8],
            m[1] * m[5] - m[2] * m[4],
            m[5] * m[6] - m[3] * m[8],
            m[0] * m[8] - m[2] * m[6],
            m[2] * m[3] - m[0] * m[5],
            m[3] * m[7] - m[4] * m[6],
            m[1] * m[6] - m[0] * m[7],
            m[0] * m[4] - m[1] * m[3],
        ];
        let det = m[0] * c[0] + m[1] * c[3] + m[2] * c[6];
        (det.is_finite() && det.abs() > 1e-18).then(|| Self(c.map(|v| v / det)))
    }
}

/// Shift and scale that centre the points at a mean distance of about 1
fn normaliser(points: &[Point]) -> Option<Homography> {
    let n = points.len() as f64;
    let cx = points.iter().map(|p| p.x as f64).sum::<f64>() / n;
    let cy = points.iter().map(|p| p.y as f64).sum::<f64>() / n;
    let spread = points
        .iter()
        .map(|p| (p.x as f64 - cx).hypot(p.y as f64 - cy))
        .sum::<f64>()
        / n;
    (spread > 1e-6 && spread.is_finite()).then(|| {
        let s = 1.0 / spread;
        Homography([s, 0.0, -s * cx, 0.0, s, -s * cy, 0.0, 0.0, 1.0])
    })
}

/// The homography most pairs agree on (within `tolerance`), refitted on those pairs.
/// Deterministic: the same input always gives the same result.
pub fn homography_ransac(
    from: &[Point],
    to: &[Point],
    tolerance: f32,
    rounds: usize,
) -> Option<(Homography, usize)> {
    let n = from.len();
    if n < 4 || n != to.len() {
        return None;
    }
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut pick = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let agreeing = |h: &Homography| -> Vec<usize> {
        (0..n)
            .filter(|&i| h.apply(from[i]).distance(to[i]) <= tolerance)
            .collect()
    };
    let mut best = Homography::fit(from, to)
        .map(|h| agreeing(&h))
        .unwrap_or_default();
    for _ in 0..rounds {
        if best.len() == n {
            break;
        }
        let s = [pick(), pick(), pick(), pick()];
        if (0..4).any(|i| (0..i).any(|j| s[i] == s[j])) {
            continue;
        }
        let Some(h) = Homography::fit(&s.map(|i| from[i]), &s.map(|i| to[i])) else {
            continue;
        };
        let found = agreeing(&h);
        if found.len() > best.len() {
            best = found;
        }
    }
    // Refit on the agreeing pairs; twice, since the better fit gathers more of them.
    let mut result = None;
    for _ in 0..2 {
        if best.len() < 4 {
            break;
        }
        let a: Vec<Point> = best.iter().map(|&i| from[i]).collect();
        let b: Vec<Point> = best.iter().map(|&i| to[i]).collect();
        let Some(h) = Homography::fit(&a, &b) else {
            break;
        };
        best = agreeing(&h);
        result = Some((h, best.len()));
    }
    result
}

/// Whether the corners turn the same way all around
pub fn is_convex(corners: &[Point]) -> bool {
    let n = corners.len();
    let turns = (0..n).map(|i| {
        let (a, b, c) = (corners[i], corners[(i + 1) % n], corners[(i + 2) % n]);
        (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x)
    });
    n >= 3 && (turns.clone().all(|t| t > 0.0) || turns.clone().all(|t| t < 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SQUARE: [Point; 4] = [
        Point::new(0.0, 0.0),
        Point::new(1000.0, 0.0),
        Point::new(1000.0, 1400.0),
        Point::new(0.0, 1400.0),
    ];

    proptest! {
        /// Any believable photo of a page: the fit hits its corners and its inverse undoes it.
        #[test]
        fn homography_fits_and_inverts(d in proptest::array::uniform8(-150.0f32..150.0)) {
            let to: Vec<Point> = SQUARE.iter().enumerate()
                .map(|(i, p)| *p + Point::new(d[2 * i] + 200.0, d[2 * i + 1] + 200.0)).collect();
            let h = Homography::fit(&SQUARE, &to).unwrap();
            let back = h.inverse().unwrap();
            for (p, q) in SQUARE.iter().zip(&to) {
                prop_assert!(h.apply(*p).distance(*q) < 0.05);
                prop_assert!(back.apply(*q).distance(*p) < 0.05);
            }
        }
    }

    #[test]
    fn ransac_ignores_wrong_pairs() {
        let truth = Homography([0.9, 0.05, 30.0, -0.04, 1.1, 12.0, 1e-5, -2e-5, 1.0]);
        let from: Vec<Point> = (0..60)
            .map(|i| Point::new((i % 8) as f32 * 90.0, (i / 8) as f32 * 120.0))
            .collect();
        let to: Vec<Point> = from
            .iter()
            .enumerate()
            .map(|(i, p)| truth.apply(*p) + Point::new(if i % 3 == 0 { 31.0 } else { 0.0 }, 0.0))
            .collect();
        let (h, agree) = homography_ransac(&from, &to, 2.0, 500).unwrap();
        assert_eq!(agree, 40);
        assert!(h.apply(from[1]).distance(to[1]) < 0.1);
    }

    #[test]
    fn degenerate_input_has_no_solution() {
        let line: Vec<Point> = (0..6).map(|i| Point::new(i as f32, i as f32)).collect();
        assert!(Homography::fit(&line, &SQUARE).is_none());
        assert!(Homography::fit(&[Point::default(); 4], &SQUARE).is_none());
        assert!(solve(vec![1.0, 1.0, 1.0, 1.0], vec![1.0, 2.0]).is_none());
        assert!(!is_convex(&line));
        assert!(is_convex(&SQUARE));
    }
}
