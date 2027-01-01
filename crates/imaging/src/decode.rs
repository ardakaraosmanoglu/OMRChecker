use std::io::Cursor;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_jpeg::JpegDecoder;

use crate::Gray;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("not a JPEG, PNG or PDF file")]
    UnknownFormat,
    #[error("the file is corrupt")]
    Corrupt,
    #[error("the image has {width}x{height} pixels, more than {limit}")]
    TooLarge {
        width: usize,
        height: usize,
        limit: usize,
    },
    #[error("the document has {pages} pages, more than {limit}")]
    TooManyPages { pages: usize, limit: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    Pdf,
}

impl Format {
    /// From the leading bytes; a file name proves nothing
    pub fn of(data: &[u8]) -> Option<Self> {
        if data.starts_with(b"\xff\xd8\xff") {
            Some(Self::Jpeg)
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if data.starts_with(b"%PDF-") {
            Some(Self::Pdf)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_pixels: usize,
    /// A JPEG may be decoded smaller, which is much faster, but never with a long side
    /// under this many pixels
    pub enough_long_side: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pixels: 50_000_000,
            enough_long_side: usize::MAX,
        }
    }
}

impl Limits {
    fn check(&self, width: usize, height: usize) -> Result<(), DecodeError> {
        if width == 0 || height == 0 {
            return Err(DecodeError::Corrupt);
        }
        if width.saturating_mul(height) > self.max_pixels {
            return Err(DecodeError::TooLarge {
                width,
                height,
                limit: self.max_pixels,
            });
        }
        Ok(())
    }
}

/// Width and height from the header, before any pixel is decoded; checks the limits
pub fn dimensions(data: &[u8], limits: &Limits) -> Result<(usize, usize), DecodeError> {
    let size = match Format::of(data) {
        Some(Format::Jpeg) => {
            let mut decoder = jpeg_decoder(data, None);
            decoder.decode_headers().map_err(|_| DecodeError::Corrupt)?;
            decoder.dimensions().ok_or(DecodeError::Corrupt)?
        }
        Some(Format::Png) => {
            let mut decoder = png::Decoder::new(Cursor::new(data));
            let info = decoder
                .read_header_info()
                .map_err(|_| DecodeError::Corrupt)?;
            (info.width as usize, info.height as usize)
        }
        _ => return Err(DecodeError::UnknownFormat),
    };
    limits.check(size.0, size.1)?;
    Ok(size)
}

/// A JPEG or PNG as an upright grayscale image, with the size it has at full resolution
pub fn decode(data: &[u8], limits: &Limits) -> Result<(Gray, (usize, usize)), DecodeError> {
    let (width, height) = dimensions(data, limits)?;
    if Format::of(data) == Some(Format::Png) {
        return Ok((decode_png(data)?, (width, height)));
    }
    if !is_complete_jpeg(data) {
        return Err(DecodeError::Corrupt);
    }
    let long = width.max(height);
    let scale = [(JpegScale::Quarter, 0.25), (JpegScale::Half, 0.5)]
        .into_iter()
        .find(|(_, share)| long as f32 * share >= limits.enough_long_side as f32)
        .map(|(scale, _)| scale);
    let mut decoder = jpeg_decoder(data, scale);
    let data = decoder.decode().map_err(|_| DecodeError::Corrupt)?;
    let (w, h) = decoder.output_dimensions().ok_or(DecodeError::Corrupt)?;
    if data.len() != w * h {
        return Err(DecodeError::Corrupt);
    }
    let image = Gray {
        width: w,
        height: h,
        data,
    };
    let orientation = decoder.exif().map_or(1, |exif| exif_orientation(exif));
    let image = match orientation {
        2 => image.mirrored(),
        3 => image.turned(),
        4 => image.turned().mirrored(),
        5 => image.transposed(),
        6 => image.transposed().mirrored(),
        7 => image.transposed().turned(),
        8 => image.mirrored().transposed(),
        _ => image,
    };
    let size = if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    };
    Ok((image, size))
}

/// Whether the picture has its end marker. The decoder fills what is missing with gray,
/// which on an answer sheet looks like questions left blank.
fn is_complete_jpeg(data: &[u8]) -> bool {
    let mut at = 2;
    // segments before the pixels, one of which may hold a complete thumbnail
    while let Some(&[0xff, kind, high, low]) = data.get(at..at + 4) {
        match kind {
            0xda => return data[at..].windows(2).any(|pair| pair == b"\xff\xd9"),
            0xff => at += 1,
            _ => at += 2 + u16::from_be_bytes([high, low]) as usize,
        }
    }
    false
}

fn jpeg_decoder(data: &[u8], scale: Option<JpegScale>) -> JpegDecoder<Cursor<&[u8]>> {
    // The caller limits the pixel count; the per-side limit only must not be stricter.
    let options = DecoderOptions::default()
        .set_max_width(65_535)
        .set_max_height(65_535)
        .jpeg_set_out_colorspace(ColorSpace::Luma)
        .jpeg_set_scale(scale);
    JpegDecoder::new_with_options(Cursor::new(data), options)
}

/// Tag 0x0112 of the first directory; 1 (upright) when absent or damaged
fn exif_orientation(exif: &[u8]) -> u16 {
    let read = || -> Option<u16> {
        let tiff = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
        let little = match tiff.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let short = |at: usize| -> Option<u16> {
            let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(if little {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            })
        };
        let b: [u8; 4] = tiff.get(4..8)?.try_into().ok()?;
        let start = if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        } as usize;
        let entries = short(start)? as usize;
        (0..entries)
            .map(|i| start + 2 + 12 * i)
            .find(|&at| short(at) == Some(0x0112))
            .and_then(|at| short(at + 8))
    };
    read().unwrap_or(1)
}

fn decode_png(data: &[u8]) -> Result<Gray, DecodeError> {
    let corrupt = |_| DecodeError::Corrupt;
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(corrupt)?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or(DecodeError::Corrupt)?];
    let info = reader.next_frame(&mut buffer).map_err(corrupt)?;
    buffer.truncate(info.buffer_size());
    let data = match info.color_type {
        png::ColorType::Grayscale => buffer,
        png::ColorType::GrayscaleAlpha => buffer.as_chunks::<2>().0.iter().map(|p| p[0]).collect(),
        png::ColorType::Rgb => buffer.as_chunks::<3>().0.iter().map(|p| luma(p)).collect(),
        png::ColorType::Rgba => buffer.as_chunks::<4>().0.iter().map(|p| luma(p)).collect(),
        png::ColorType::Indexed => return Err(DecodeError::Corrupt),
    };
    Ok(Gray {
        width: info.width as usize,
        height: info.height as usize,
        data,
    })
}

/// Rec. 601 luma, as in JPEG
fn luma(p: &[u8]) -> u8 {
    ((p[0] as u32 * 19_595 + p[1] as u32 * 38_470 + p[2] as u32 * 7_471 + 32_768) >> 16) as u8
}

/// The pages of a PDF, rendered one at a time
pub struct PdfPages {
    document: Pdf,
    long_side: f32,
}

impl PdfPages {
    /// `long_side`: pixels a rendered page gets along its longer side
    pub fn open(data: &[u8], max_pages: usize, long_side: usize) -> Result<Self, DecodeError> {
        let document = Pdf::new(data.to_vec()).map_err(|_| DecodeError::Corrupt)?;
        match document.pages().len() {
            0 => Err(DecodeError::Corrupt),
            pages if pages > max_pages => Err(DecodeError::TooManyPages {
                pages,
                limit: max_pages,
            }),
            _ => Ok(Self {
                document,
                long_side: long_side as f32,
            }),
        }
    }

    pub fn count(&self) -> usize {
        self.document.pages().len()
    }

    pub fn render(&self, index: usize) -> Result<Gray, DecodeError> {
        let pages = self.document.pages();
        let page = pages.get(index).ok_or(DecodeError::Corrupt)?;
        let (width, height) = page.render_dimensions();
        let scale = self.long_side / width.max(height);
        // also refuses NaN; a page thinner than a pixel has nothing to read
        if !(scale.is_finite() && width * scale >= 1.0 && height * scale >= 1.0) {
            return Err(DecodeError::Corrupt);
        }
        let pixmap = render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        Ok(Gray {
            width: pixmap.width() as usize,
            height: pixmap.height() as usize,
            data: pixmap
                .data()
                .iter()
                .map(|p| luma(&[p.r, p.g, p.b]))
                .collect(),
        })
    }
}

/// A grayscale PNG file
pub fn encode_png(image: &Gray) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width as u32, image.height as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&image.data));
    debug_assert!(written.is_ok(), "writing to memory cannot fail");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn png_round_trip() {
        let image = Gray::from_fn(31, 17, |x, y| (x * 8 + y) as u8);
        let (back, size) = decode(&encode_png(&image), &Limits::default()).unwrap();
        assert_eq!((back, size), (image, (31, 17)));
    }

    #[test]
    fn limits_apply_before_decoding() {
        let image = encode_png(&Gray::filled(40, 40, 255));
        let limits = Limits {
            max_pixels: 1000,
            ..Limits::default()
        };
        assert_eq!(
            decode(&image, &limits),
            Err(DecodeError::TooLarge {
                width: 40,
                height: 40,
                limit: 1000
            })
        );
    }

    #[test]
    fn cut_photos_are_corrupt() {
        let file = include_bytes!("../../../fixtures/images/v2_photo.jpg");
        assert!(decode(file, &Limits::default()).is_ok());
        for share in [30, 50, 85, 99] {
            let cut = &file[..file.len() * share / 100];
            assert_eq!(decode(cut, &Limits::default()), Err(DecodeError::Corrupt));
        }
    }

    #[test]
    fn orientation_is_read_in_both_byte_orders() {
        let mut big = b"Exif\0\0MM\0*\0\0\0\x08\0\x01".to_vec();
        big.extend(b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0");
        assert_eq!(exif_orientation(&big), 6);
        let mut little = b"II*\0\x08\0\0\0\x01\0".to_vec();
        little.extend(b"\x12\x01\x03\0\x01\0\0\0\x03\0\0\0");
        assert_eq!(exif_orientation(&little), 3);
        assert_eq!(exif_orientation(&little[..12]), 1);
    }

    proptest! {
        /// Damaged files end in an error or an image, never in a panic
        #[test]
        fn damaged_files_do_not_panic(at in 8usize..400, byte in any::<u8>(), cut in 0usize..400) {
            let mut data = encode_png(&Gray::from_fn(20, 20, |x, y| (x * y) as u8));
            let n = data.len();
            data[at % n] = byte;
            data.truncate(n - cut % n);
            let _ = decode(&data, &Limits::default());
            let mut jpeg = b"\xff\xd8\xff".to_vec();
            jpeg.extend(&data);
            prop_assert!(decode(&jpeg, &Limits::default()).is_err());
        }
    }
}
