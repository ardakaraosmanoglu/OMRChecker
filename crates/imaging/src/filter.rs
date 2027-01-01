use crate::{Gray, GrayF, Image};

/// Mean over a square window of `radius`; edge pixels are repeated outside the image
pub fn box_mean(image: &GrayF, radius: usize) -> GrayF {
    fn pass(image: &GrayF, radius: usize) -> GrayF {
        // Rows of the output are columns of the input, so two passes restore the layout
        // while every pass reads along rows.
        let (w, h) = (image.width, image.height);
        let norm = 1.0 / (2 * radius + 1) as f32;
        let mut out = GrayF::filled(w, h, 0.0);
        for y in 0..h {
            let row = image.row(y);
            let at = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
            let r = radius as isize;
            let mut sum: f64 = (-r..=r).map(|i| at(i) as f64).sum();
            for x in 0..w {
                out.data[y * w + x] = sum as f32 * norm;
                let x = x as isize;
                sum += (at(x + r + 1) - at(x - r)) as f64;
            }
        }
        out
    }
    if radius == 0 {
        return image.clone();
    }
    pass(&pass(image, radius).transposed(), radius).transposed()
}

fn window_extreme(image: &Gray, radius: usize, pick: impl Fn(u8, u8) -> u8 + Copy) -> Gray {
    // Extreme over 2r+1 samples by doubling the window: every step is one vectorisable
    // row operation.
    fn along_rows(image: &Gray, radius: usize, pick: impl Fn(u8, u8) -> u8 + Copy) -> Gray {
        let (w, size) = (image.width, 2 * radius + 1);
        let mut out = image.clone();
        let mut padded = vec![0u8; w + 2 * radius];
        let mut next = padded.clone();
        for y in 0..image.height {
            let row = image.row(y);
            padded[..radius].fill(row[0]);
            padded[radius..radius + w].copy_from_slice(row);
            padded[radius + w..].fill(row[w - 1]);
            let mut span = 1;
            let mut len = padded.len();
            while span < size {
                let step = span.min(size - span);
                let count = len - step;
                for ((n, a), b) in next[..count]
                    .iter_mut()
                    .zip(&padded[..count])
                    .zip(&padded[step..])
                {
                    *n = pick(*a, *b);
                }
                std::mem::swap(&mut padded, &mut next);
                len = count;
                span += step;
            }
            out.data[y * w..(y + 1) * w].copy_from_slice(&padded[..w]);
            // `swap` left both buffers at full length; only their contents matter
        }
        out
    }
    let rows = along_rows(image, radius, pick);
    along_rows(&rows.transposed(), radius, pick).transposed()
}

/// Fills everything dark that is narrower than `2 * radius + 1` pixels
pub fn closing(image: &Gray, radius: usize) -> Gray {
    if radius == 0 {
        return image.clone();
    }
    window_extreme(&window_extreme(image, radius, u8::max), radius, u8::min)
}

/// Correlation with a square kernel of odd size; edge pixels are repeated outside
pub fn convolve(image: &GrayF, kernel: &GrayF) -> GrayF {
    let (w, h, half) = (image.width, image.height, kernel.width / 2);
    // Repeated edges as real pixels: the inner loop needs no clamping.
    let padded = GrayF::from_fn(w + 2 * half, h + 2 * half, |x, y| {
        image.get(
            x.saturating_sub(half).min(w - 1),
            y.saturating_sub(half).min(h - 1),
        )
    });
    let taps: Vec<(usize, f32)> = (0..kernel.height)
        .flat_map(|ky| (0..kernel.width).map(move |kx| (ky, kx)))
        .map(|(ky, kx)| (ky * padded.width + kx, kernel.get(kx, ky)))
        .filter(|(_, weight)| *weight != 0.0)
        .collect();
    let mut out = GrayF::filled(w, h, 0.0);
    for (y, target) in out.data.chunks_exact_mut(w).enumerate() {
        weighted_sums(target, &padded.data[y * padded.width..], &taps);
    }
    out
}

/// `target[x]` = sum of `source[x + offset] * weight` over all taps. A few pixels side by side
/// stay in registers until their sums are complete: going over the row once per tap instead
/// loads and stores every sum again, which costs three times as much where memory is slow.
fn weighted_sums(target: &mut [f32], source: &[f32], taps: &[(usize, f32)]) {
    let (blocks, rest) = target.as_chunks_mut::<32>();
    let done = 32 * blocks.len();
    for (k, block) in blocks.iter_mut().enumerate() {
        let source = &source[32 * k..];
        let mut sums = [0.0; 32];
        for &(offset, weight) in taps {
            if let Some(values) = source[offset..].first_chunk::<32>() {
                for (sum, value) in sums.iter_mut().zip(values) {
                    *sum += weight * value;
                }
            }
        }
        *block = sums;
    }
    for (x, value) in rest.iter_mut().enumerate() {
        *value = taps
            .iter()
            .fold(0.0, |sum, (offset, w)| sum + w * source[done + x + offset]);
    }
}

/// Gaussian blur
pub fn gaussian(image: &GrayF, sigma: f32) -> GrayF {
    let half = (3.0 * sigma).ceil().max(1.0) as isize;
    let mut kernel: Vec<f32> = (-half..=half)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let taps: Vec<(usize, f32)> = kernel.into_iter().enumerate().collect();
    let pass = |image: &GrayF| {
        let (w, half) = (image.width, half as usize);
        let mut out = GrayF::filled(w, image.height, 0.0);
        let mut padded = vec![0.0; w + 2 * half];
        for y in 0..image.height {
            let row = image.row(y);
            padded[..half].fill(row[0]);
            padded[half..half + w].copy_from_slice(row);
            padded[half + w..].fill(row[w - 1]);
            let target = &mut out.data[y * w..(y + 1) * w];
            weighted_sums(target, &padded, &taps);
        }
        out
    };
    pass(&pass(image).transposed()).transposed()
}

/// `image * (1 + amount) - blurred * amount`, limited to 0..=255: sharpens
pub fn subtract_scaled(image: &GrayF, blurred: &GrayF, amount: f32) -> Gray {
    Gray {
        width: image.width,
        height: image.height,
        data: image
            .data
            .iter()
            .zip(&blurred.data)
            .map(|(a, b)| (a + amount * (a - b)) as u8)
            .collect(),
    }
}

/// Median over a square window of odd size
pub fn median(image: &Gray, size: usize) -> Gray {
    let half = (size / 2) as isize;
    let (w, h) = (image.width as isize, image.height as isize);
    let mut out = image.clone();
    for y in 0..h {
        // Histogram that slides along the row
        let mut counts = [0u32; 256];
        let column = |counts: &mut [u32; 256], x: isize, add: bool| {
            for dy in -half..=half {
                let v = image.get(
                    x.clamp(0, w - 1) as usize,
                    (y + dy).clamp(0, h - 1) as usize,
                );
                let slot = &mut counts[v as usize];
                *slot = if add { *slot + 1 } else { *slot - 1 };
            }
        };
        for x in -half..=half {
            column(&mut counts, x, true);
        }
        let middle = (size * size) as u32 / 2;
        for x in 0..w {
            let mut seen = 0;
            let value = counts.iter().position(|c| {
                seen += c;
                seen > middle
            });
            out.data[(y * w + x) as usize] = value.unwrap_or(0) as u8;
            column(&mut counts, x - half, false);
            column(&mut counts, x + half + 1, true);
        }
    }
    out
}

/// 1 where a pixel is darker than the mean around it by more than `offset`
pub fn adaptive_ink(image: &Gray, radius: usize, offset: f32) -> Gray {
    let values = GrayF {
        width: image.width,
        height: image.height,
        data: image.data.iter().map(|&v| v as f32).collect(),
    };
    let mean = box_mean(&values, radius);
    Gray {
        width: image.width,
        height: image.height,
        data: values
            .data
            .iter()
            .zip(&mean.data)
            .map(|(v, m)| (*v < m - offset) as u8)
            .collect(),
    }
}

/// Normalised correlation (-1..=1) of a pattern with every place it fits in the image.
/// The result is smaller than the image by the pattern size minus one.
pub fn correlate(image: &GrayF, pattern: &GrayF) -> Option<GrayF> {
    let (pw, ph) = (pattern.width, pattern.height);
    if image.width < pw || image.height < ph {
        return None;
    }
    let n = (pw * ph) as f32;
    let mean = pattern.data.iter().sum::<f32>() / n;
    let centred: Vec<f32> = pattern.data.iter().map(|v| v - mean).collect();
    let energy = centred.iter().map(|v| v * v).sum::<f32>().sqrt();
    if energy <= f32::EPSILON {
        return None;
    }
    let (w, h) = (image.width - pw + 1, image.height - ph + 1);
    let (iw, ih) = (image.width + 1, image.height + 1);
    let (mut sum, mut square) = (vec![0f64; iw * ih], vec![0f64; iw * ih]);
    for y in 0..image.height {
        let (mut a, mut b) = (0.0, 0.0);
        for (x, &v) in image.row(y).iter().enumerate() {
            a += v as f64;
            b += (v * v) as f64;
            sum[(y + 1) * iw + x + 1] = sum[y * iw + x + 1] + a;
            square[(y + 1) * iw + x + 1] = square[y * iw + x + 1] + b;
        }
    }
    let area = |table: &[f64], x: usize, y: usize| {
        table[(y + ph) * iw + x + pw] + table[y * iw + x]
            - table[y * iw + x + pw]
            - table[(y + ph) * iw + x]
    };
    let taps: Vec<(usize, f32)> = centred
        .iter()
        .enumerate()
        .map(|(k, &weight)| (k / pw * image.width + k % pw, weight))
        .collect();
    let mut out = Image::filled(w, h, 0.0f32);
    for y in 0..h {
        let target = &mut out.data[y * w..(y + 1) * w];
        weighted_sums(target, &image.data[y * image.width..], &taps);
        for (x, t) in target.iter_mut().enumerate() {
            let s = area(&sum, x, y);
            let variance = area(&square, x, y) - s * s / n as f64;
            // A flat place has no pattern; its tiny variance would blow up noise.
            *t = if variance > n as f64 * 1e-4 {
                *t / (energy * variance.sqrt() as f32)
            } else {
                0.0
            };
        }
    }
    Some(out)
}

/// The value below which `share` (0..=1) of the values lie; 0 for no values
pub fn percentile(values: &[f32], share: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    let position = share * (sorted.len() - 1) as f32;
    let (_, low, rest) = sorted.select_nth_unstable_by(position as usize, f32::total_cmp);
    let low = *low;
    let high = rest.iter().copied().fold(f32::INFINITY, f32::min);
    if high.is_finite() {
        low + (high - low) * position.fract()
    } else {
        low
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn naive_extreme(image: &Gray, r: isize, max: bool) -> Gray {
        Gray::from_fn(image.width, image.height, |x, y| {
            let mut best = image.get(x, y);
            for dy in -r..=r {
                for dx in -r..=r {
                    let v = image.get(
                        (x as isize + dx).clamp(0, image.width as isize - 1) as usize,
                        (y as isize + dy).clamp(0, image.height as isize - 1) as usize,
                    );
                    best = if max { best.max(v) } else { best.min(v) };
                }
            }
            best
        })
    }

    proptest! {
        #[test]
        fn closing_matches_its_definition(
            w in 1usize..24, h in 1usize..24, r in 1usize..6, seed in any::<u32>()
        ) {
            let mut s = seed | 1;
            let image = Gray::from_fn(w, h, |_, _| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s as u8 });
            let expected = naive_extreme(&naive_extreme(&image, r as isize, true), r as isize, false);
            prop_assert_eq!(closing(&image, r), expected);
        }

        #[test]
        fn percentile_stays_inside(values in proptest::collection::vec(-1e3f32..1e3, 1..50), p in 0f32..=1.0) {
            let v = percentile(&values, p);
            let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            prop_assert!(v >= lo - 1e-3 && v <= hi + 1e-3);
        }
    }

    #[test]
    fn blurs_keep_a_flat_image_flat() {
        let flat = GrayF::filled(30, 20, 7.0);
        for blurred in [box_mean(&flat, 4), gaussian(&flat, 1.5)] {
            assert!(blurred.data.iter().all(|v| (v - 7.0).abs() < 1e-3));
        }
    }

    #[test]
    fn median_removes_a_speck() {
        let mut image = Gray::filled(9, 9, 200);
        image.data[40] = 0;
        assert!(median(&image, 3).data.iter().all(|&v| v == 200));
    }

    #[test]
    fn correlation_peaks_on_the_pattern() {
        let mut state = 7u32;
        let image = GrayF::from_fn(60, 50, |_, _| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((state >> 16) & 255) as f32
        });
        let pattern = GrayF::from_fn(9, 7, |x, y| image.get(x + 20, y + 30) * 0.5 + 10.0);
        let scores = correlate(&image, &pattern).unwrap();
        let best = (0..scores.data.len())
            .max_by(|&a, &b| scores.data[a].total_cmp(&scores.data[b]))
            .unwrap();
        assert_eq!((best % scores.width, best / scores.width), (20, 30));
        assert!(scores.data[best] > 0.999);
        assert!(correlate(&pattern, &image).is_none());
    }
}
