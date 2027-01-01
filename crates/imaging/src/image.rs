use crate::Point;

/// A single-channel image in row order.
#[derive(Clone, Debug, PartialEq)]
pub struct Image<T> {
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

pub type Gray = Image<u8>;
pub type GrayF = Image<f32>;

impl<T: Copy + Into<f32>> Image<T> {
    /// Bilinear value at a position; pixel centres are whole numbers. Positions outside
    /// the image take the nearest edge pixel.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        // `max` first also turns NaN into 0
        let x = x.max(0.0).min((self.width - 1) as f32);
        let y = y.max(0.0).min((self.height - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let x1 = (x0 + 1).min(self.width - 1);
        let top = y0 * self.width;
        let bottom = (y0 + 1).min(self.height - 1) * self.width;
        let at = |i: usize| -> f32 { self.data[i].into() };
        let a = at(top + x0) + (at(top + x1) - at(top + x0)) * fx;
        let b = at(bottom + x0) + (at(bottom + x1) - at(bottom + x0)) * fx;
        a + (b - a) * fy
    }
}

impl<T: Copy> Image<T> {
    pub fn filled(width: usize, height: usize, value: T) -> Self {
        Self {
            width,
            height,
            data: vec![value; width * height],
        }
    }

    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> T) -> Self {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                data.push(f(x, y));
            }
        }
        Self {
            width,
            height,
            data,
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> T {
        self.data[y * self.width + x]
    }

    #[inline]
    pub fn row(&self, y: usize) -> &[T] {
        &self.data[y * self.width..(y + 1) * self.width]
    }

    pub fn transposed(&self) -> Self {
        // Blocks keep both images in cache.
        const BLOCK: usize = 32;
        let mut out = Self::filled(self.height, self.width, self.data[0]);
        for by in (0..self.height).step_by(BLOCK) {
            for bx in (0..self.width).step_by(BLOCK) {
                for y in by..(by + BLOCK).min(self.height) {
                    for x in bx..(bx + BLOCK).min(self.width) {
                        out.data[x * self.height + y] = self.data[y * self.width + x];
                    }
                }
            }
        }
        out
    }

    pub fn mirrored(&self) -> Self {
        let mut out = self.clone();
        for row in out.data.chunks_exact_mut(self.width) {
            row.reverse();
        }
        out
    }

    /// Turned by 180 degrees
    pub fn turned(mut self) -> Self {
        self.data.reverse();
        self
    }
}

impl Gray {
    /// Half the size, each pixel the mean of 2x2
    pub fn halved(&self) -> Gray {
        let (w, h) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let mut data = Vec::with_capacity(w * h);
        for y in 0..h {
            let a = self.row((2 * y).min(self.height - 1));
            let b = self.row((2 * y + 1).min(self.height - 1));
            if self.width >= 2 {
                data.extend(
                    a.as_chunks::<2>()
                        .0
                        .iter()
                        .zip(b.as_chunks::<2>().0)
                        .map(|(p, q)| {
                            ((p[0] as u16 + p[1] as u16 + q[0] as u16 + q[1] as u16 + 2) / 4) as u8
                        }),
                );
            } else {
                data.push(((a[0] as u16 + b[0] as u16) / 2) as u8);
            }
        }
        Gray {
            width: w,
            height: h,
            data,
        }
    }

    /// A smoothly scaled copy, averaged first when it gets much smaller
    pub fn resized(&self, width: usize, height: usize) -> Gray {
        let mut source = std::borrow::Cow::Borrowed(self);
        while source.width >= 2 * width && source.height >= 2 * height {
            source = std::borrow::Cow::Owned(source.halved());
        }
        let sx = source.width as f32 / width as f32;
        let sy = source.height as f32 / height as f32;
        Gray::from_fn(width, height, |x, y| {
            source.sample((x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5) as u8
        })
    }
}

/// An image with its halved copies, to sample at any reduction without aliasing.
#[derive(Clone, Debug)]
pub struct Pyramid {
    levels: Vec<Gray>,
}

impl Pyramid {
    pub fn new(image: Gray) -> Self {
        let mut levels = vec![image];
        while levels.len() < 5 {
            let last = &levels[levels.len() - 1];
            if last.width.min(last.height) < 64 {
                break;
            }
            levels.push(last.halved());
        }
        Self { levels }
    }

    pub fn full(&self) -> &Gray {
        &self.levels[0]
    }

    /// The level to use when neighbouring samples lie `step` full-size pixels apart
    pub fn level(&self, step: f32) -> Level<'_> {
        let k = (step.max(1.0).log2() + 0.35) as usize;
        let k = k.min(self.levels.len() - 1);
        Level {
            image: &self.levels[k],
            scale: 1.0 / (1 << k) as f32,
        }
    }
}

/// One pyramid level addressed in full-size coordinates
#[derive(Clone, Copy)]
pub struct Level<'a> {
    pub image: &'a Gray,
    scale: f32,
}

impl Level<'_> {
    #[inline]
    pub fn sample(&self, p: Point) -> f32 {
        self.image.sample(
            (p.x + 0.5) * self.scale - 0.5,
            (p.y + 0.5) * self.scale - 0.5,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_interpolates_and_clamps() {
        let image = Gray {
            width: 2,
            height: 2,
            data: vec![0, 100, 100, 200],
        };
        assert_eq!(image.sample(0.5, 0.5), 100.0);
        assert_eq!(image.sample(-5.0, 9.0), 100.0);
        assert_eq!(image.sample(f32::NAN, 0.0), 0.0);
    }

    #[test]
    fn halving_and_levels_keep_positions() {
        let ramp = Gray::from_fn(200, 200, |x, _| x as u8);
        let pyramid = Pyramid::new(ramp);
        for step in [1.0, 2.0, 4.0] {
            let value = pyramid.level(step).sample(Point::new(100.0, 50.0));
            assert!((value - 100.0).abs() <= 1.0, "{step}: {value}");
        }
    }

    #[test]
    fn turning_twice_is_the_same_image() {
        let image = Gray::from_fn(37, 53, |x, y| (x * 7 + y * 3) as u8);
        assert_eq!(image.transposed().transposed(), image);
        assert_eq!(image.clone().turned().turned(), image);
        assert_eq!(image.mirrored().mirrored(), image);
    }
}
